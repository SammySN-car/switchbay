# 11. Quota, inventory, profiles, worktrees and zero-footprint

Related: [05 adapters](05-agent-adapters.md) · [10 data model](10-data-model.md) · [12 security](12-security-privacy.md)

Modules: `sb-daemon::quota`, `sb-daemon::inventory`, `sb-daemon::profiles`, `sb-daemon::worktree`, `sb-daemon::footprint`.

## 1. Quota display

Principle (D2, brief wedge 3): show only numbers the agents themselves report, labelled with source and age; anything else is `unknown` with a reason. No price tables, no estimates, no scraping of `/usage` screens, no calls to undocumented endpoints.

| Agent | Source | Windows shown | Cost / tokens | When unknown |
|---|---|---|---|---|
| Claude Code | statusline JSON via relay (§2) | `rate_limits.five_hour`, `rate_limits.seven_day` (`used_percentage`, `resets_at` epoch s), `rate_limits.spend_limit` (`used_percentage`, `used_usd`, `limit_usd`, `period`) | `cost.total_cost_usd` per session (Claude's own client-side estimate, labelled "Claude's estimate"), `context_window.used_percentage` | API-key or non-subscriber accounts ("rate_limits … only for claude.ai Pro, Max and Ultra subscribers", statusline.md); before the first response; statusline injection skipped by SC-C09 (managed `statusLine`, `allowManagedHooksOnly`, `disableAllHooks`) |
| Codex | app-server `account/rateLimits/read` + `account/rateLimits/updated` (`primary`/`secondary` `usedPercent`, `windowDurationMins`, `resetsAt`; `planType`; `credits`), `thread/tokenUsage/updated` | primary/secondary per `limitId` | tokens only | `tui` mode (fallback, [05 §3.2](05-agent-adapters.md#32-integration-modes)) |
| Antigravity CLI | title-command JSON via relay (`quota` map: `remaining_fraction`/`remaining_amount`, `reset_time`, `disabled`); on-demand `agy usage --json` (≥ 1.5.22) | one segment per bucket id, `used = 1 − remaining_fraction` | `context_window.used_percentage`; `cost.total_usd` labelled "list-price estimate" | Gemini-API-key sign-in; title relay inactive (SC-A02) |
| Gemini CLI (API key) | the daily usage-limit dialog read from the screen (`gemini_screen`, [05 §4.4.3](05-agent-adapters.md#443-on-screen-dialogs-normative)) | one `daily` window at 100 % (`windowMinutes` 1440) until its reset, then `unknown` again | — | until the first limit and after each reset (reason "Gemini CLI shows usage only when its daily limit is reached") |
| Generic | none | — | — | always |

Aggregation: quota is per **(agent, profile)** because limits belong to the account. The latest sample of any session under that profile wins (`observedAt` shown as "2 min ago"). Status: `warn` at `quota.warn_percent` (80), `limit` at ≥ `quota.handoff_percent` (95) or on a rate-limit stop, otherwise `ok`.

UI: quota strip in the title area (FR-1101): one segment per (agent, profile) with bar, percent, reset time (`↺14:30` local) and a tooltip "Source: Claude statusline · session checkout-fix · 2 min ago". Session cards show the mini-bar of their profile.

## 2. Claude statusline relay and chaining

Goal: receive the statusline JSON without taking the user's statusline away.

### 2.1 Resolving the user's statusline (read-only)

At launch, the Claude adapter reads, in Claude's precedence order (settings.md: managed > CLI flags > local > project > user), the first `statusLine` object it finds in:

1. Managed settings (`C:\Program Files\ClaudeCode\managed-settings.json` and `managed-settings.d\*.json`): if present, Switchbay cannot override it (managed wins over CLI flags); the adapter does **not** pass a statusLine in `--settings` and marks quota `unknown (statusline managed by policy)`.
2. `<cwd>\.claude\settings.local.json`
3. `<cwd>\.claude\settings.json`
4. `<CLAUDE_CONFIG_DIR or %USERPROFILE%\.claude>\settings.json`

Plugins cannot define `statusLine` (not documented for plugins; treated as unsupported), so plugin settings are not considered.

Injection is skipped (SC-C09) when managed settings define `statusLine`, set `allowManagedHooksOnly`, or the effective `disableAllHooks` is true; quota is then `unknown (statusline blocked by policy)` or `unknown (statusline disabled by user)`. Until the user accepts workspace trust, Claude keeps the statusline blank, so no samples arrive (SC-C08).

The found object (`type`, `command`, `padding`, `refreshInterval`) is copied into `hook.json` `statuslineChain = { command, fallbackShell }`, where `fallbackShell` is used only when the relay cannot read its parent shell (§2.3 step 4): `CLAUDE_CODE_GIT_BASH_PATH`, else Git for Windows `bin\bash.exe`, else `pwsh.exe` on PATH, else `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`.

### 2.2 The injected statusLine

`<ses>\claude-settings.json` sets `statusLine.command` to the relay ([05 §2.5](05-agent-adapters.md#25-injected-files)) and copies `padding` and `refreshInterval` from the user's object so the user sees the same behaviour.

### 2.3 Relay behaviour for `statusline`

1. Read stdin JSON (≤ 1 MiB).
2. Fire-and-forget POST to `<endpoint>/claude/statusline` with 200 ms connect timeout and 300 ms total budget (non-blocking for the user's output).
3. If `statuslineChain` is null: print a minimal default line built only from fields in the JSON: `<model.display_name> · <context_window.used_percentage>% ctx` (no Switchbay branding), exit 0.
4. Else run the chained command with the **same stdin bytes**, same env (incl. `COLUMNS`/`LINES`, which Claude sets), cwd = the JSON's `workspace.current_dir` or the process cwd, **in the same shell and argv prefix Claude used** (SC-C10, [claude-code-notes.md, statusline on Windows](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-15-s-08-statusline-on-windows)):
   - The relay finds its **parent process** (Toolhelp32 snapshot → `QueryFullProcessImageNameW`). If the parent image is `bash.exe`, `sh.exe`, `pwsh.exe` or `powershell.exe`, it reads the parent's command line (`NtQueryInformationProcess(ProcessCommandLineInformation)`), takes every argument **before** the one containing `switchbay-hook` as the shell prefix, and runs `<parent image> <prefix…> <user command>`. This reproduces Claude's argv exactly. The result is written to `<data>\cache\claude-statusline-shell.json` (`{claudeVersion, image, prefix}`) for About/Diagnostics.
   - If the parent is `claude.exe` or unreadable: use `fallbackShell` with `-c "<command>"` (bash) or `-NoProfile -NonInteractive -Command <command>` (PowerShell).
   - The child runs in a Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so when Claude cancels the relay (it cancels in-flight scripts on a new update) the user's script dies too. Timeout 5 s (then kill and print nothing; Claude keeps the previous line).
   - Copy its stdout to our stdout unchanged; exit with its exit code.
5. Total added latency target ≤ 50 ms beyond the user's command (VT-13).

### 2.4 Daemon side

`POST /v1/<nonce>/claude/statusline` → validate `session_id` equals the session's UUID → extract fields → `QuotaSample` rows for `five_hour`, `seven_day`, `spend_limit` (only when present), session cost and context % → `quota.updated` notification (debounced 1 s per profile).

## 3. Inventory

Read-only, on demand (FR-901..906), result is an `InventorySnapshot` per (agent, profile, repo).

### 3.1 Sources

Commands and file lists per agent: [05 §2.9](05-agent-adapters.md#29-inventory-commands), [§3.8](05-agent-adapters.md#38-inventory-commands), [§4.8](05-agent-adapters.md#48-inventory-commands). All commands: profile env applied, cwd = repo, `CREATE_NO_WINDOW`, stdin null, 20 s timeout, output ≤ 4 MiB, run sequentially per agent (some CLIs lock their config). Commands that start or contact servers (`claude mcp list`, `gemini mcp list`, `codex plugin list` remote marketplaces) run only after the user clicks **Check MCP servers** / **Include marketplaces** with a notice (FR-902).

### 3.2 File reading rules

- `CreateFileW` with `GENERIC_READ`, share mode `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`, `FILE_FLAG_SEQUENTIAL_SCAN`; max 1 MiB per file.
- Denylist (never opened, FR-905; normative list in [12 §7.1](12-security-privacy.md#71-rules) rule 2): `*.sqlite*`, `auth.json`, `.credentials.json`, `credentials*`, `gemini-credentials.json`, `jetski-standalone-oauth-token`, `*.key`, `*.pem`, `oauth_creds.json`, `google_accounts.json`, `history.jsonl`, `session_index.jsonl`, `sessions/` (except: Codex rollout file **names**, and line 1 of a rollout file for session-id resolution, [05 §3.8](05-agent-adapters.md#38-inventory-commands); Claude `sessions/<pid>.json` registry files, [05 §2.4](05-agent-adapters.md#24-status-sources-and-mapping)), `projects/` (Claude transcripts), `antigravity*/`, `conversations_precompact/`, `brain/`, `history/`, `tmp/`, `log/`.
- JSON settings files: only the keys `hooks`, `mcpServers`, `enabledPlugins`, `extraKnownMarketplaces`, `statusLine` (presence only), `permissions` (counts only) are extracted; everything else is dropped before storage.
- Skills: parse `SKILL.md` YAML front matter `name`, `description` only.

### 3.3 "Visible to" matrix (FR-903)

| Location | Claude Code | Codex | Gemini CLI | Antigravity CLI | Basis |
|---|---|---|---|---|---|
| `~/.claude/skills/*`, `<repo>/.claude/skills/*` | yes | no | no | no | Claude skills docs |
| `~/.agents/skills/*`, `<repo>/.agents/skills/*` | no (not documented) | yes | yes | repo `.agents/skills` yes | Codex skills docs; Gemini skills docs (`.agents` alias, wins over `.gemini`); antigravity.google/docs |
| `~/.gemini/skills/*`, `<repo>/.gemini/skills/*` | no | no | yes | `~/.gemini/skills` and `~/.gemini/antigravity-cli/skills` yes | Gemini skills docs; antigravity.google/docs |
| `AGENTS.md` | yes if no `CLAUDE.md` (≥ 2.1.277) | yes | only if listed in `context.fileName` | yes | memory.md; Codex docs; Gemini configuration; antigravity.google/docs |
| `CLAUDE.md` | yes | no | no | no | |
| `GEMINI.md` | no | no | yes | yes | |

The matrix is recomputed per repo from the files present; cells use "yes", "no", "conditional" with tooltip.

## 4. Per-pane profiles

A profile maps each agent to a config directory (FR-701..704):

| Agent | Env var set at launch | Verified by |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR=<dir>` | env-vars.md ("Useful for running multiple accounts side by side") |
| Codex | `CODEX_HOME=<dir>` (must exist; created by Switchbay at profile creation if `createDirs`) | `utils/home-dir/src/lib.rs` (error if not a directory) |
| Gemini CLI | `GEMINI_CLI_HOME=<dir>` — the **parent** of `.gemini` (Gemini creates `<dir>\.gemini\`) — plus `GEMINI_FORCE_FILE_STORAGE=true`, `GEMINI_CLI_TRUSTED_FOLDERS_PATH` (shared trust, default on), removal of `GEMINI_FORCE_ENCRYPTED_FILE_STORAGE` and the auth env vars ([05 §4.3](05-agent-adapters.md#43-launch-argv-templates)) | `packages/core/src/utils/paths.ts`; [gemini.md §1](../research_notes/Unknowns%20resolution/gemini.md#1-u-04-gemini_cli_home) |
| Antigravity CLI | default account (keyring login) unless the profile has a credentials file: then `AGY_ADC_AUTH=true` and `GOOGLE_APPLICATION_CREDENTIALS=<file>` ([§4.5](#45-antigravity-accounts-through-adc), [05 §4A.9](05-agent-adapters.md#4a9-profiles)) | no documented relocation variable for the keyring login; ADC variables measured on agy 1.5.30 |

Rules:

- `prf_default` sets and removes nothing ([04 §4](04-session-host.md#4-environment-construction)).
- Non-default profiles remove the agent's inherited credential variables unless their names are in the profile's `keep_env` list ([04 §4](04-session-host.md#4-environment-construction) step 6; [12 §7.1](12-security-privacy.md#71-rules) rule 3). The profile editor shows "Credential env vars: stripped / kept from your environment (names listed)".
- Profiles are for separate accounts the user owns. Switchbay never rotates a session or handoff to another profile of the same vendor ([12 §7.1](12-security-privacy.md#71-rules) rule 5).
- Creating a profile creates empty dirs under `<data>\profiles\<name>\{claude,codex,gemini}` by default (or user-chosen paths). Switchbay writes nothing inside them.
- **Open <CLI> to sign in** ("Open Claude Code to sign in", "Open Codex to sign in", "Open Gemini CLI to sign in") launches the agent under the profile in a normal pane; the user logs in with the agent's own flow (FR-703). Switchbay never sees credentials.
- Footprint baselines are per profile (§6).
- Changing a profile's paths is refused while sessions use it (`-32041 ProfileInUse`).
- Profile colour shows on session cards, quota strip segments and the pane header.
- Caveats shown in the profile editor (from [claude-code-notes.md, credentials on Windows](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-26-credentials-on-windows) and [gemini.md §1](../research_notes/Unknowns%20resolution/gemini.md#1-u-04-gemini_cli_home)): Claude keeps `.credentials.json` and `.claude.json` (trust, remembered API-key approval) per config dir, while `%APPDATA%\Anthropic` profiles are shared; the login-storage result of SC-C12 is shown. Gemini keeps `oauth_creds.json` and (with file storage) `gemini-credentials.json` per profile; workspace `.env` files and gcloud ADC are shared; SC-G06 result shown.

### 4.4 Sign-in status

`profile.authStatus` answers "is this profile signed in?" for each agent through the CLI's **own** read-only status command, run with the profile's environment (the same one inventory commands use): Claude Code `claude auth status` (JSON, `loggedIn`, `authMethod`) and Codex `codex login status` (one line, "Logged in using ChatGPT" or "Not logged in"). Gemini CLI and Antigravity CLI have no status command, so they report `unknown` with a note to open the CLI. Each command has a 15 s limit and runs only on an explicit click, never on a timer.

Only the state and a coarse method label (`claude.ai`, `chatgpt`, `api key`) are kept. Claude's output also contains an email address, an organisation name and ids: they are not parsed into any value that leaves the parser, and nothing is stored or logged. Credential files are never opened (12 §7.1). Tests: `auth_tests`, `p01_auth_status` (the fake Claude prints an email and the test proves it never reaches the client).

### 4.5 Antigravity accounts through ADC

`agy`'s default sign-in is one Google account per Windows user, kept in Windows Credential Manager. Measured on agy 1.5.30 with a throwaway `USERPROFILE`/`HOME`: `agy login --status` still reported the same account, so relocating the home folder does not separate accounts (and `AGY_ACCOUNT`, `ANTIGRAVITY_CONFIG_REL_DIR` and `CLOUDSDK_CONFIG` had no effect either). Switchbay does not copy, swap or read any credential file or keyring entry to emulate accounts.

The documented per-process alternative is Application Default Credentials (antigravity.google/docs/install, "Application Default Credentials"): with `AGY_ADC_AUTH=true`, `agy` ignores the keyring login and uses the Google credentials file named by the standard `GOOGLE_APPLICATION_CREDENTIALS`. Measured: with the variable set to a missing file `agy` reports it by path, and with a dummy file it reaches the token exchange, so the per-profile path is honoured. A profile may therefore carry **one path** (`agyAdcFile`, absolute local `.json`, must exist when saved; an empty string clears it). Switchbay stores the path only and never opens the file; the user creates it (`gcloud auth application-default login`, or a service account key) and keeps it private.

- Launching `agy` under such a profile sets the two variables for that pane (and its `--help`/`--version` probes and `login --status` checks). Other non-default profiles still launch `agy` under the default account, with the "default account" badge.
- ADC applies to Google Cloud and Gemini Enterprise deployments (the documented requirement is a Google Cloud project with the Gemini platform API enabled). It is not the personal "Continue with Google" login; users of that login stay on one account per Windows user.
- Quota: `agy usage` is account-scoped, so its rows are recorded under the profile that launched the session.
- Changing the file while sessions use the profile is refused (`-32041`), like the directory paths.

### 4.4 Sign-in status addendum

`agy login --status` (exit 0 signed in, 1 not) provides Antigravity's sign-in state; for a non-default profile without a credentials file the answer is `unknown` with a note that the profile uses the default account.

### 4.6 Gemini hooks on 0.73+ (optional administrator install)

Gemini CLI loads a system settings file only when the file and every folder above it are owned by an administrator or SYSTEM and no ordinary user can write them (measured, [DEVIATIONS](DEVIATIONS.md) C-16). The per-session file in `%LOCALAPPDATA%\Switchbay` cannot pass, so by default Gemini runs without Switchbay's hooks and its state comes from the window title.

`scripts\gemini-hooks.ps1 install` is the opt-in fix. It asks for administrator rights once (UAC) and writes only:

- `%ProgramFiles%\Switchbay\bin\switchbay-hook.exe`, a copy of the hook relay.
- `%ProgramFiles%\Switchbay\gemini\system-defaults.json`, rendered by `switchbayd --print-gemini-machine-defaults <relay>` with the same hook list as the per-session file. Its commands name no session: they pass `--cfg "$env:SWITCHBAY_HOOK_CFG"`, the variable Switchbay already sets in every session.

It then applies Gemini's own owner and write-permission rule to the new files and their parents, and removes everything again if that fails. `status` shows the result; `uninstall` removes both files.

Behavior:

- **Scope.** Gemini reads the file only through `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`, which the daemon sets for Switchbay sessions. Gemini started anywhere else is unaffected, and the relay answers `{}` when `SWITCHBAY_HOOK_CFG` is unset or empty.
- **When the daemon uses it.** Only while the installed relay answers `switchbay-hook --protocol` with the same protocol line as the relay this daemon ships and the installed settings equal what this build would render. Rebuilding or updating Switchbay does not change the answer, so the install stays valid; it goes stale only when the relay protocol is bumped (a change the old relay could not serve) or the rendered settings change. The daemon then logs `gemini.machine_hooks.stale`, ignores the machine copy and uses the per-session file again until `install` is rerun. A relay installed before this check existed does not answer `--protocol`, so it needs one reinstall.
- **Zero footprint.** Nothing is written to `~/.gemini`, the profile's `GEMINI_CLI_HOME` or the project. The daemon never writes to `Program Files` and never asks for elevation itself.
- **Admin settings.** An administrator's own `system-defaults.json` or `settings.json` under `%ProgramData%\gemini-cli` is not merged into the machine file; Gemini still layers its own system settings over the defaults.

## 5. Worktrees

- **List:** `git -C <repo> worktree list --porcelain` (read-only), parsed into `{path, head, branch, locked, prunable}`; shown in the New session dialog and on cards (FR-802).
- **New worktree** (FR-801), per agent:
  - Claude: `--worktree <name>` (`.claude/worktrees/<name>`, branch `worktree-<name>`).
  - Gemini: Mode A `--worktree <name>` (`<projectRoot>\.gemini\worktrees\<name>`, branch `worktree-<name>`, `experimental.worktrees` set by the defaults file); Mode B (SC-G05) Switchbay runs `git -C <projectRoot> worktree add "<projectRoot>\.gemini\worktrees\<name>" -b "worktree-<name>"` with the same result.
  - Codex `app_server` mode (default): `--worktree` cannot be combined with `--remote`, so **Switchbay creates the worktree**: `git -C <repoRoot> worktree add "<repoRoot>\.switchbay\worktrees\<name>" -b "worktree-<name>"`, then launches with `-C <that path>`. `.switchbay\` is the folder Switchbay already uses for handoffs (an allowed footprint exception); the "Add to `.git/info/exclude`" offer covers it. Codex `tui` mode: `--no-daemon --worktree` (Codex creates `<CODEX_HOME>\worktrees\<4 hex>\<repo>`, detached HEAD; discovery SC-X13).
  - Antigravity CLI: not offered (no flag); existing worktrees only.
  - Name validation: `^[a-z0-9][a-z0-9._-]{0,62}$` plus `git check-ref-format --branch worktree-<name>`; the target path must not exist.
- **Discovery after launch:** compare `git worktree list --porcelain` before launch and after `SessionStart`/first `Working` (max 30 s, polling every 2 s); the new entry becomes `worktree.path`; the session cwd is updated from hook `cwd` when available.
- **Never delete or prune** (FR-803). Card badge "worktree has N uncommitted changes" from `git status --porcelain=v1` (5 s poll while visible, FR-208).
- git is invoked as `git.exe` from PATH with `GIT_OPTIONAL_LOCKS=0` (prevents index lock contention with the agents) and `-c core.fsmonitor=false`.

## 6. Zero-footprint self-check

Proves FR/D-requirement "Switchbay leaves no trace in agent config" ([01 §7](01-product-spec.md#7-the-zero-footprint-guarantee)).

### 6.1 Watch set per profile

| Agent | Files and dirs (relative to the profile's config root; default roots `%USERPROFILE%\.claude`, `%USERPROFILE%\.codex`, `%USERPROFILE%\.gemini`) |
|---|---|
| Claude | `settings.json`, `settings.local.json`, `CLAUDE.md`, `rules\**`, `skills\**\SKILL.md`, `agents\**`, `commands\**`, `plugins\installed_plugins.json`, `plugins\known_marketplaces.json`, `plugins\config.json`, `keybindings.json`; plus `.claude.json` (only keys `mcpServers`, `hooks`, `projects.*.mcpServers`, `projects.*.hooks` are hashed, because the file also holds frequently changing state) — `%USERPROFILE%\.claude.json` for the Default profile, `<CLAUDE_CONFIG_DIR>\.claude.json` for other profiles; managed `C:\Program Files\ClaudeCode\managed-settings.json` (read-only). **Ignored** (agent-owned state): `sessions\**`, `daemon\**`, `jobs\**`, `daemon.log`, `projects\**`, `file-history\**`, `shell-snapshots\**`, `session-env\**`, `paste-cache\**`, `cache\**`, `backups\**`, `stats-cache.json`, `history.jsonl`, `telemetry\**`, `plugins\data\**` (alert only if `plugins\data\switchbay-bridge*` appears) |
| Codex | `config.toml`, `*.config.toml`, `hooks.json`, `AGENTS.md`, `rules\**`, `skills\**\SKILL.md`, `plugins\**\*.json`; `%USERPROFILE%\.agents\skills\**\SKILL.md` |
| Gemini | `.gemini\settings.json`, `.gemini\GEMINI.md`, `.gemini\extensions\**\gemini-extension.json`, `.gemini\skills\**\SKILL.md`, `.gemini\trustedFolders.json`; `C:\ProgramData\gemini-cli\settings.json`, `system-defaults.json` |
| Antigravity CLI (root `%USERPROFILE%\.gemini`) | `antigravity-cli\settings.json` (SC-A04 fingerprint check), `GEMINI.md`, `config\hooks.json`, `config\mcp_config.json`, `config\plugins\**\plugin.json`, `config\agents\**`, `antigravity-cli\skills\**\SKILL.md`, `skills\**\SKILL.md`. Never hashed: `jetski-standalone-oauth-token`, `antigravity*\`, `conversations_precompact\`, `brain\`, `history\`, `tmp\`, `bin\` |
| Repo (each repo with a session) | `.claude\settings.json`, `.claude\settings.local.json`, `.mcp.json`, `.codex\config.toml`, `.codex\hooks.json`, `.gemini\settings.json`, `.agents\hooks.json`, `.agents\mcp_config.json`, `AGENTS.md`, `CLAUDE.md`, `GEMINI.md` |
| Extra | `footprint.extra_watch_paths` |

Never hashed: credentials, transcripts, histories, caches, sqlite DBs (same denylist as §3.2).

### 6.2 Algorithm

```
baseline(profile):
  for path in expand(watch_set(profile)):
      rec = { path, sha256(normalised(path)) or NULL if absent, size, mtime }
      upsert footprint_baselines
  normalised(.claude.json) = canonical JSON of only the listed keys

check(profile, trigger, run?):
  base = load baselines(profile); if empty → verdict no_baseline
  now  = hash the same expansion (+ new files matching the globs)
  for each path in base ∪ now:
      classify: unchanged | changed | added | removed
  for each changed/added file (≤ 1 MiB, text):
      scan for fingerprints:
        - case-insensitive "switchbay"
        - "127.0.0.1:<any hook port recorded in runs.hook_port>" and "/v1/<any nonce of the profile's runs>"
        - "switchbay-hook", "switchbay-bridge"
        - the absolute path of <data>
      fingerprint hit → change.attribution = "switchbay", change.line = first hit line
      else → change.attribution = "agent_or_user"
  verdict = fail if any attribution == "switchbay" else pass
  store footprint_checks; notify `footprint.completed`
  rebaseline (so the next check compares against now), unless verdict == fail
```

- Trigger `run_exit` (FR-1004): after each run of a session under the profile ends, if `footprint.auto_check`; at most one check per profile per 60 s.
- Trigger `startup`: first daemon start after install → baseline only.
- Result UI: status bar "footprint ok (14:01)" or red "Switchbay changed settings.json line 12" with the file and line; changes attributed to agent/user are listed neutrally ("changed by Claude Code or you").
- Exceptions not counted as violations (documented in 01): `.switchbay\handoffs\` and `.switchbay\worktrees\` in repos, `.git\info\exclude` line after consent, profile dirs Switchbay created, agents' own writes, session-scoped permission updates (in memory, not on disk).

### 6.3 Tests

- UT-FP-01 classification and fingerprint scan on fixture trees.
- IT-FP-02 full run with fake agents: launch, hook events, exit → verdict pass, and a deliberately planted `"switchbay"` string → fail with line.
- VT-12 runs UT-FP-01/IT-FP-02 in CI; VT-16 runs the check around real `claude --plugin-dir … --settings …`, `codex --remote …`, `agy --settings …` and `gemini` launches on each release, using the ignore lists above ([claude-code-notes.md, plugin-dir and settings footprint](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-16-s-09---plugin-dir----settings-footprint-and-merge)).

## 7. Spending fewer tokens

Switchbay cannot change how an agent summarizes or what it sends; it sets nothing here by default and edits no agent config. What it does:

- **Shows cache health (Claude Code).** The statusline's `context_window.current_usage` fills the per-session token line of the quota strip: fresh input (new input plus cache writes), cache reads, output, and the share of the latest request the prompt cache served. A low share after an idle gap means the cache expired (Anthropic's default TTL is 5 minutes, or 1 hour for subscription sessions within plan usage); a drop mid-task usually means the model, effort level, tool set or system prompt changed. The values describe the latest request, not a running total.
- **Forecasts the limit.** For a quota window with a reset time (Claude 5 h and 7 d, Antigravity, Codex) the strip adds "on pace to hit the limit about HH:MM" when the pace so far would reach 100% before the reset. It is a linear estimate from the start of the window, shown only past 10 % of the window and from 1 % used, and it says nothing about bursts.
- **Lets the user opt in to savings** through `[agents.<id>.env]` in `config.toml`, which applies to every session of that agent and leaves the user's own agent config alone. Variables that Switchbay reserves (`SWITCHBAY_*`, credentials) are still refused. A conservative Claude Code preset, using names from Anthropic's environment-variable reference, that is not expected to change answer quality:

```toml
[agents.claude.env]
DISABLE_TELEMETRY = "1"                         # no usage telemetry
CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY = "1"       # no survey prompts
CLAUDE_CODE_DISABLE_AGENT_PROGRESS_SUMMARIES = "1"  # no extra summary requests for subagents
CLAUDE_CODE_GOAL_CHECKIN_MINUTES = "0"          # no idle goal check-ins that re-read a cold cache
```

  Do not set `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`: it also switches off the title status Switchbay reads (04 §4 warns when it is set). Levers that can change quality, such as `CLAUDE_CODE_EFFORT_LEVEL`, `MAX_THINKING_TOKENS`, model choice, output caps and the auto-compact window, are left to the user. On an API key, `CLAUDE_CODE_PROMPT_CACHE_TTL = "1h"` trades a higher cache-write price for fewer cold re-reads; it pays only when pauses of 5 to 60 minutes are common.
- **Output caps are opt-in too.** `BASH_MAX_OUTPUT_LENGTH` (Claude Code's cap on one shell command's output) can be set the same way. It can hide the part of a failing test run that matters, so it is not in the preset. Switchbay does not rewrite commands (for example to pipe test output through `tail`): that would change what the agent ran and can drop the failing lines.
- **Evidence.** The variable names and cache behaviour come from Anthropic's documentation (reviewed December 2026); the claim that this preset saves tokens is untested here. The research is in `reports/Coding agent CLI efficiency 2026.md`.
