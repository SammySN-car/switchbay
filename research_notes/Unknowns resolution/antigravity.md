# Antigravity CLI (`agy`): research verdicts and Switchbay adapter design

Researched 2026-12-09. Sources: official Google pages (antigravity.google/docs/*, antigravity.google/terms, developers.googleblog.com, developers.google.com), plus read-only inspection of the local install: `agy.exe --help` and `agy.exe help <subcommand>` (version **1.5.9**, the copy the Antigravity IDE installed), and string or JS greps of the IDE bundle. No agy session was started, nothing was logged in or installed, and no user config file was read except for directory listings. The agy source is **not open source** (see V-2), so nothing was cloned.

Evidence tags: **[docs]** = official page (URL + quote), **[help]** = local `agy.exe` 1.5.9 help output, **[bin]** = string in the local binary or IDE bundle (weak: internal, undocumented), **(unverified, S-AGY-nn)** = needs the spike listed in §C.

---

## A. Verdicts with evidence

### V-1. The consumer transition (context)

| Fact | Evidence |
|---|---|
| Personal accounts lost Gemini CLI on 2026-06-18 | [docs] developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/: "On June 18, 2026, Gemini CLI and Gemini Code Assist IDE extensions will stop serving requests for Google AI Pro and Ultra" (also covers free Code Assist for individuals) |
| Gemini CLI stays for paid API keys | same post: "Gemini CLI will remain accessible via paid Gemini and Gemini Enterprise Agent Platform API keys." |
| Standard/Enterprise keep it **for now** | developers.google.com/gemini-code-assist/docs/deprecations/code-assist-individuals: "Gemini Code Assist Standard and Enterprise subscriptions are subject to a separate deprecation schedule." |
| agy keeps hooks, skills, subagents, extensions (now called plugins) | blog: "won't be 1:1 feature parity", but keeps Agent Skills, Hooks, Subagents and Extensions ("now called Antigravity plugins") |
| agy is written in Go and shares its harness with the Antigravity 2.0 app | blog (Go; "shares its agent harness" with the desktop app) |

### V-2. Install, Windows support, binary name, open source?

| Question | Verdict | Evidence |
|---|---|---|
| Windows supported? | **Yes, natively** (x64 and ARM64 app; CLI via PowerShell or CMD script) | [docs] antigravity.google/docs/cli (install): `irm https://antigravity.google/cli/install.ps1 \| iex`; CMD: `curl -fsSL https://antigravity.google/cli/install.cmd -o install.cmd && install.cmd …` |
| Binary / shim | **`agy.exe`, a native Go executable. No npm shim, so no `cmd.exe` wrapper is needed** | [docs] "Default binary location: `C:\Users\<username>\AppData\Local\agy\bin`"; [help] `Usage of agy.exe:` |
| Official install dir | `%LOCALAPPDATA%\agy\bin\agy.exe` | [docs] /docs/cli/troubleshooting: "`%LOCALAPPDATA%\agy\bin`"; user needs write access there for updates |
| IDE-bundled CLI? | **Not inside the IDE folder.** The IDE's `agy` extension **downloads** agy to `%USERPROFILE%\.gemini\bin\agy.exe` and runs it as a background `--hub` server | [bin] `…\Antigravity IDE\resources\app\extensions\agy\vscode\extension.js`: `join(homedir,".gemini","bin","agy"+(win32?".exe":""))`; spawn args `["--hub","--hub-port=…","--app_data_dir=antigravity",…]`. Observed: `C:\Users\samar\.gemini\bin\agy.exe` (231 MB) + `agy.version.json` `"version": "1.5.9"`, not on PATH. `%LOCALAPPDATA%\agy` does not exist on this machine. |
| Version command | `agy --version` → `1.5.9` (prints and exits, no session) | [docs] "Verify CLI install: `agy --version`"; observed |
| Auto-update | Yes, built in. Disable with env `AGY_CLI_DISABLE_AUTO_UPDATE=true`. State lives in `~/.gemini/antigravity-cli/updater/` | [docs] /docs/cli/troubleshooting: "Set the `AGY_CLI_DISABLE_AUTO_UPDATE` environment variable to `true`" |
| Open source? | **No.** github.com/google-antigravity/antigravity-cli holds a README, CHANGELOG, examples and the issue tracker, with no source and no LICENSE | [docs] blog calls the repo the "community forum"; repo page shows no source directories |

### V-3. Flags (from `agy.exe --help`, 1.5.9)

| Need | Flag | Evidence |
|---|---|---|
| Resume by id | `--conversation <id>` | [help] "Resume a previous conversation by ID". The docs also list `agy -r <id>` ([docs] /docs/cli/conversations), but 1.5.9 help has no `-r`, so **use `--conversation`** |
| Resume latest | `-c` / `--continue` | [help] "Continue the most recent conversation"; [docs] "resume within the current workspace" |
| Session id up front | **None.** There is no `--session-id` | [help] (absent). The id is a UUID that agy assigns ([docs] /docs/cli/conversations: "IDs are full UUIDs") |
| Initial prompt, interactive | `-i` / `--prompt-interactive <prompt>` | [help] "Run an initial prompt interactively and continue the session" |
| Worktree | **No CLI flag** | [help] (absent); [docs] /docs/cli/settings: worktree "appears only in App project settings"; subagents can use `workspace: branch` ("create an isolated Git worktree", /docs/subagents) |
| Non-interactive | `-p/--print/--prompt`, `--output-format text\|json\|stream-json`, `--input-format stream-json`, `--json-schema`, `--print-timeout` | [help]; [docs] /docs/cli/headless: stream-json `init` event carries `"conversation_id"`; unapproved actions are "soft-denied: the run continues, exits `0`" |
| ACP | subcommand `agy acp` (stdio JSON-RPC) | [help] "Start the Agent Client Protocol (ACP) stdio server"; `agy acp --help` lists `--login`, `--process-per-session`, `--gemini-dir`, `--app-data-dir`, `--cli_dir_name`, `--dangerously-skip-permissions` |
| Per-session settings | **`--settings <json-or-file>`** | [help] "Settings for this session only, never saved: a JSON object of settings.json keys, inline or as a file path" (not on the docs pages fetched) |
| Mode | `--mode accept-edits\|auto\|plan` | [help]; [docs] /docs/permissions: `auto` = edits auto-approved, commands sandboxed, "risky commands outside it still ask" |
| Bypass | `--dangerously-skip-permissions` | [help] "Auto-approve all tool permission requests without prompting" |
| Others | `--model`, `--effort low..max`, `--agent`, `--add-dir` (repeatable), `--sandbox`, `--project`, `--new-project`, `--remote-agent`, `--remote-control`, `--log-file`, `--disable-slash-commands` | [help] |
| Subcommands | `acp, agent(s), changelog, help, install, mcp, mic-serve, models, plugin(s), remote-control, update`. The docs also list `conversations` and `usage` (`agy usage` needs **v1.5.22+**) | [help]; [docs] /docs/cli/reference, /docs/cli/commands/usage: "`agy usage` (CLI v1.5.22 and later)" |

### V-4. Config dir, relocation env var, settings precedence, per-launch injection

| Question | Verdict | Evidence |
|---|---|---|
| CLI settings | `~/.gemini/antigravity-cli/settings.json` (+ `keybindings.json`). "Sparse persistence": only non-default values are written | [docs] /docs/settings: "writing only values to disk that differ from their system defaults" |
| Shared config root | `~/.gemini/config/` (`hooks.json`, `mcp_config.json`, `config.json`, `plugins/<p>/`, `agents/`), shared by App, CLI and IDE | [docs] /docs/settings, /docs/hooks, /docs/subagents |
| App data dir per product | `~/.gemini/antigravity` (App), `~/.gemini/antigravity-cli` (CLI), `~/.gemini/antigravity-ide` (IDE) | [docs] /docs/hooks: "`<app_data_dir>`, which resolves to `~/.gemini/antigravity` (App), `~/.gemini/antigravity-cli` (CLI)…" |
| Workspace config | `<repo>/.agents/{hooks.json, mcp_config.json, plugins/, skills/, agents/}`; `GEMINI.md` and `AGENTS.md` are read | [docs] /docs/settings; /docs/cli/gcli-migration: "`AGENTS.md` … Read as a workspace rule file" |
| **Env var to relocate config (profiles)** | **None documented** | [docs] /docs/settings and /docs/cli/reference: "No environment variable for relocating the config directory is documented." Undocumented hints: `agy acp` has `--gemini-dir` "Path where Gemini files are stored (default .gemini)" and `--app-data-dir` [help]; the binary contains `ANTIGRAVITY_CONFIG_REL_DIR`, `AGY_ACCOUNT` [bin]; the IDE overrides `HOME`/`USERPROFILE` when it spawns agy [bin]. None of these is documented for the interactive CLI. |
| Settings precedence | **Not documented.** Only permission precedence is ("Deny > Ask > Allow") and "Flag overrides apply only to the current session and aren't saved" | [docs] /docs/settings, /docs/permissions |
| System/managed defaults path env var (Gemini's `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` analogue) | **None documented.** Instead there is `--settings` (V-3), which covers per-launch injection of settings keys | [help] |
| Can `--settings` inject hooks? | **No.** "Hooks don't go in `settings.json`: the CLI keeps a `hooks` key there but never loads it." Plugins are not a settings key either | [docs] /docs/cli/settings |

### V-5. Hooks

| Question | Verdict | Evidence |
|---|---|---|
| Locations | `~/.gemini/config/hooks.json` (global), `<workspace>/.agents/hooks.json`, plugin `hooks.json`. **No per-launch location, flag or env var** | [docs] /docs/hooks |
| Events | `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation`, `Stop`. **No `PermissionRequest` and no `Notification` event** (both strings appear in the binary [bin] but are undocumented) | [docs] /docs/hooks |
| Handler type | `command` only (no http); `timeout` in seconds, default 30 | [docs] "only `"command"` is supported" |
| Matcher | regex on tool name, only for `PreToolUse`/`PostToolUse`. Tool names include `run_command`, `write_file`, `edit_file`, `call_mcp_tool`, `invoke_subagent`, `ask_question` | [docs] |
| Payload (stdin, camelCase) | common: `conversationId, workspacePaths, transcriptPath, artifactDirectoryPath, modelName, lastUserInput, hookEventName, cwd`; `PreToolUse`: `toolCall{id,name,args}, stepIdx`; `PostToolUse`: + `error`; `Pre/PostInvocation`: `invocationNum, initialNumSteps`; `Stop`: `executionNum, terminationReason, error, fullyIdle, continuationActive` | [docs] /docs/hooks |
| **Can a hook allow or deny a tool?** | **Yes, but only before the tool runs.** `PreToolUse` must return `decision` ∈ `allow` (delegate to default policy), `auto_approve`, `deny`, `ask`, `force_ask`, `deny_unless_prior_grant`, plus `reason`, `overwrite`, `permissionOverrides`. There is **no hook that fires when the native permission prompt is shown**, so a hook cannot answer the prompt the user sees | [docs] `{"decision": "ask", "reason": "Requires confirmation for test execution.", …}` |
| Stop control | `Stop` can return `decision: "continue"` | [docs] |
| No last-message field | `Stop` has no assistant text; only `transcriptPath` | [docs] field list |

### V-6. Skills, plugins, subagents, MCP

- **Skills**: workspace `.agents/skills/`; global `~/.gemini/skills/` or `~/.gemini/antigravity-cli/skills/` ([docs] /docs/cli/gcli-migration table).
- **Plugins** (the old extensions): a `plugin.json` manifest (or `.antigravity-plugin/plugin.json`). Locations are `~/.gemini/config/plugins/<p>/` (global) and `.agents/plugins/<p>/` (workspace). They bundle skills, MCP servers, agents, rules and hooks. **There is no per-session `--plugin-dir`** ([docs] /docs/plugins; [help]). Commands: `agy plugin list [--json] | import [gemini|claude] | install | validate …` ([help]).
- **Subagents**: `.agents/agents/<name>.md` or `~/.gemini/config/agents/`, Markdown with YAML frontmatter. They run asynchronously in the background. Their permission requests "bubble up to the main UI" (Ctrl+K approves, Alt+J jumps) ([docs] /docs/subagents).
- **MCP**: `~/.gemini/config/mcp_config.json` and `.agents/mcp_config.json` (the remote key is `serverUrl`); `agy mcp add|remove|list|enable|disable` ([help], [docs]).

### V-7. Notifications, terminal title, OSC

| Channel | Verdict | Evidence |
|---|---|---|
| **OSC 7501** | **Emitted** in 1.5.9 after a feature-detection query (`ESC]7501;?`). States: working, waiting for input, done, failed. Env `AGY_CLI_OSC7501=off|on`; `AGY_CLI_OSC7501_MESSAGES=brief` hides details such as "the pending command or question" | [bin] changelog text embedded in agy.exe 1.5.9: "Added terminal status reporting over OSC 7501 … The CLI checks for support first … Set `AGY_CLI_OSC7501=off` to turn it off, `AGY_CLI_OSC7501=on` for a terminal that supports it but doesn't answer the check"; query string `]7501;?` present. Not yet on a docs page. Switchbay already answers the 7501 query (04 §… "OSC 7501 rev 0.4 feature detection") |
| Bell / desktop notification | setting `notifications` (bool, **default off**): "rings the terminal bell and shows a desktop notification" when input is needed or the turn finishes | [docs] /docs/cli/settings. The mechanism of the desktop notification on Windows (OSC 9 vs. a native toast) is **unverified (S-AGY-06)**. The binary contains `]9;` [bin] |
| Terminal title | Only when a `title` command is configured. It runs "with `sh -c` (`cmd /c` on Windows)" "whenever agent state changes", and it "pipes the session state as JSON to its stdin" | [docs] /docs/cli/title |
| Title/statusline JSON | `conversation_id` (+ `session_id` alias), `agent_state` ∈ `idle, working, tool_use, reviewing, authenticating, initializing, error`, `tool_confirmation_pending`, `pending_input_count`, `subagents[{name,role,status}]`, `task_count`, `transcript_path`, `workspace{current_dir,project_dir}`, `model{id,display_name,effort}`, `quota{<bucket>:{remaining_fraction|remaining_amount, reset_time, reset_in_seconds, disabled}}`, `context_window{…used_percentage…}`, `cost{total_usd, subagent_usd, estimated}`, `plan_tier`, **`email`** | [docs] /docs/cli/statusline field table: `agent_state` "Current state: `idle`, `working`, `tool_use`, `reviewing`, `authenticating`, `initializing`, or `error`." Statusline runs "at most once every 300 ms" and is stopped after 5 s |

### V-8. Session storage (history and handoff)

- Conversations live under the CLI app-data dir `~/.gemini/antigravity-cli/` in **SQLite** ("idle SQLite conversations", WAL files). Pre-compaction backups go to `conversations_precompact/` ([docs] /docs/cli/conversations). Transcript path: `transcriptPath` / `transcript_path` (format undocumented).
- Management: `/resume`, `/fork`. `agy conversations list|clean|compact` (docs; not in 1.5.9 help) has no `--json`.
- On exit the CLI "automatically prints the exact command needed to resume that specific session" ([docs] /docs/cli/using).
- **Switchbay never opens these files** (they are on the denylist). The last assistant message is **not available** from any official non-transcript channel in pane mode.

### V-9. Quota and usage

- Interactive `/usage` (alias `/quota`): model groups share "a weekly limit and a five-hour limit" ([docs] /docs/cli/commands/usage). `/credits` shows AI credits.
- **Title/statusline JSON `quota` map** (per-bucket remaining fraction and reset), `cost` (list-price estimate), `context_window` ([docs] statusline). This is the best passive source.
- `agy usage --json` (≥ 1.5.22) prints quota without a session. It is "Not available when signed in with a Gemini API key" ([docs]). It contacts the backend, so Switchbay runs it on demand only.

### V-10. Login flow and tokens

- Personal account: "silent sign-in from the OS keyring", otherwise "opens a browser". Over SSH it prints a URL and the user pastes back "a unique alphanumeric authorization code" ([docs] /docs/install).
- Tokens are kept in the OS keyring, which is **Windows Credential Manager** on Windows ([docs] /docs/cli/troubleshooting). Alternatives: `GEMINI_API_KEY` + `modelProvider: "gemini"`; ADC via `AGY_ADC_AUTH=true`; business SSO ([docs] /docs/install).
- On-disk token file used by the IDE extension: `~/.gemini/jetski-standalone-oauth-token` ([bin] `STANDALONE_TOKEN_DIR=".gemini"; STANDALONE_TOKEN_FILE="jetski-standalone-oauth-token"`). **Add this file to Switchbay's never-open denylist** together with `oauth_creds.json` and `google_accounts.json`.
- `agy acp --login`: "Log in with Google interactively, then exit (ACP terminal auth)" ([help]).

### V-11. Terms for third-party hosting

[docs] antigravity.google/terms §6 (and /docs/faq):
- **Allowed**: "running the unmodified Antigravity harness through its supported interfaces". Examples given: "wrapping it with a third-party user interface (e.g., via agent client protocol)" and "using the Antigravity CLI in headless mode".
- **Prohibited**: "(a) using entitlements or credentials (such as OAuth tokens) provided by the Antigravity service directly within third-party software"; "(b) modifying or bypassing the Antigravity runtime…"; "(c) sharing, pooling, or reselling individual entitlements across multiple users."
- Enforcement: "suspension of your Antigravity access with an appeal path".

**Verdict:** hosting the unmodified `agy.exe` TUI in a ConPTY pane, with documented flags, `--settings` and env vars, is consistent with §6. Switchbay must never read or forward tokens and never offer cross-user account pooling. No clause names terminal hosts explicitly, so the closest permitted examples are "third-party UI" and ACP.

---

## B. Paste-ready spec section

> ## 4A. Antigravity CLI adapter (`agy`)
>
> Crate module `sb-adapters/src/agy/`. `AgentId::Agy`, display name "Antigravity CLI". Verified against the local `agy.exe --help` / `agy.exe help <sub>` of **agy 1.5.9** (2026-12-09), antigravity.google/docs (fetched 2026-12-09) and antigravity.google/terms. agy is closed source, so there are no source citations. Anything else is marked **(unverified)** with its spike (S-AGY-nn, §4A.12).

### 4A.1 Detection and version check

- Executable: `agy.exe`, a native Go binary, `kind=exe`. **No `cmd.exe` wrapper** (unlike Gemini/Codex npm shims). The handoff-prompt character rules in 08 §6 still apply because the prompt is shared with other agents.
- Search order (first hit wins; the source is shown in About → Agent capabilities):
  1. `PATH`
  2. `%LOCALAPPDATA%\agy\bin\agy.exe` (official installer default, /docs/cli/troubleshooting)
  3. `%USERPROFILE%\.gemini\bin\agy.exe`, the copy that the Antigravity IDE extension downloads and auto-updates (extension.js; observed). It is labelled "managed by Antigravity IDE".
- Version: `agy --version` → `1.5.9`. The regex `^(\d+\.\d+\.\d+)` parses it.
- agy self-updates (`~/.gemini/antigravity-cli/updater/`), so the version is re-probed at **every launch** (cached by exe mtime+size). Switchbay never sets `AGY_CLI_DISABLE_AUTO_UPDATE` (that is the user's choice; it is allowed in `agents.agy.env`).
- Minimum supported: **1.5.9** (`--settings`, `--conversation`, `-i`, OSC 7501). Older: Degraded (OSC/heuristic only, no `--settings`). `agy usage` needs ≥ 1.5.22 (docs).
- Help-flag probe per version (S-AGY-SC1): run `agy --help` once and confirm that `--settings`, `--conversation` and `--prompt-interactive` are present. If any is missing, mark the matching capability Degraded.
- Process exclusion: agy processes started with `--hub` (spawned by the Antigravity IDE) are never treated as sessions.

### 4A.2 Integration modes

| Mode (`agy.integration`) | How | Status | Approvals | Default |
|---|---|---|---|---|
| `tui` | Native TUI in the pane + per-launch `--settings <ses>\agy-settings.json` | `status_cmd` (title relay) > `osc7501` > `bell`/`osc9` > heuristic | alert-only | **yes** |
| `tui+hooks` | as `tui` + workspace hooks via `--add-dir <ses>\agyws` | + `hook` | alert-only (hooks cannot answer the native prompt, §4A.7) | after S-AGY-03, opt-in |
| `acp` | Daemon runs `agy acp` and renders its own chat | ACP `session/update` | answerable via `session/request_permission` | deferred v0.6+ (same as Gemini ADR-011) |

### 4A.3 Injection mechanism

There is no hooks injection without writing into the user's config (hooks load only from `~/.gemini/config/hooks.json`, `<workspace>/.agents/hooks.json` or installed plugins, /docs/hooks; `--settings` cannot carry hooks, /docs/cli/settings). The MVP therefore injects **settings only**, through the documented per-session flag:

`--settings <ses>\agy-settings.json` ("Settings for this session only, never saved: a JSON object of settings.json keys, inline or as a file path", `agy --help`). How it merges with `~/.gemini/antigravity-cli/settings.json` (per-key overlay assumed) and the "never saved" promise are **unverified (S-AGY-01)**. The footprint check (§4A.10) proves the second after every run.

The overlay sets only a `title` command (the Switchbay title relay). It never sets `agentMode`, `toolPermission`, `permissions`, `trustedWorkspaces`, `allowNonWorkspaceAccess`, `modelProvider`, `useG1Credits` or `notifications` (§4A.5 explains the last).

### 4A.4 Launch argv templates

Direct `CreateProcessW` of `agy.exe` (no shell). `<S>` = `<ses>\agy-settings.json`.

| Case | argv (after `agy.exe`) |
|---|---|
| New | `--settings <S> [--model <m>] [--effort <e>] [-i <initialPrompt>]` |
| New in worktree | **not offered.** agy has no worktree flag (`agy --help`; worktrees are an App project setting, /docs/cli/settings). FR-801 allows new worktrees only via the agent's own flag, so the New-session dialog greys out "New worktree" for agy with the tooltip "Antigravity CLI has no worktree flag; pick an existing worktree". |
| Existing worktree | as New, cwd = worktree |
| Resume (id known) | `--conversation <id> --settings <S> [-i <prompt>]`. Whether `-i` combines with `--conversation` is **unverified (S-AGY-07)**; if it fails, the prompt is pasted after the first `idle` |
| Resume (id unknown) | `--continue --settings <S>` (resumes "the most recent conversation" in the current workspace). The card warns "may resume a different conversation in this folder" |
| Handoff target | New/Existing template with `-i <handoff prompt>` (`-i, --prompt-interactive`: "Run an initial prompt interactively and continue the session") |
| Profile | **only `prf_default`** (§4A.9) |

`--settings` (like Claude's `--settings`) is **not remembered across resume**, so it MUST be re-passed every time.

Adapter env: none by default. If `agy.osc7501 = "force"` (auto-set by self-check SC3), env `AGY_CLI_OSC7501=on`.

Allowed user `extraArgs`: `--model`, `--effort`, `--agent`, `--add-dir`, `--mode plan|accept-edits`, `--sandbox`, `--project`, `--new-project`, `--log-file`. Everything else is rejected.

Additions to the shared forbidden-argument list (§1), agy only:
- the bypass and auto modes `--dangerously-skip-permissions` (already listed) and `--mode auto` / `--mode=auto` (the same class as Claude `--permission-mode auto`)
- the headless and remote flags, which do not create a pane: `-p`, `--print`, `--prompt`, `--output-format`, `--input-format`, `--json-schema`, `--print-timeout`, `--disable-slash-commands`, `--remote-agent`, `--remote-control`
- the flags Switchbay owns: `--settings`, `--conversation`, `-c`, `--continue`
- the subcommands `acp`, `remote-control`, `mic-serve`, `update`, `install`, `plugin(s)`, `mcp`

Note: when no `--mode` is given, agy may itself start in `auto` "where it's available" (/docs/permissions). That is the user's own default; Switchbay never selects it.

### 4A.5 Status sources and mapping

Priority: `hook` (tui+hooks only, 80) > **`status_cmd` (new source, 60, same rank as `agents_json`; overridable per 06 §4.2)** > `osc7501` (50) > `osc9` (30) > `bell` (20) > `heuristic` (10). **06 §3 needs one new row: `status_cmd` | 60 | yes.**

**Title relay (`status_cmd`).** The `title` command "pipes the session state as JSON to its stdin" "whenever agent state changes" (/docs/cli/title). The payload is the statusline schema (/docs/cli/statusline). The relay POSTs it to `<BASE>/agy/title`.

| Payload | Claim / effect |
|---|---|
| `tool_confirmation_pending: true` | `NeedsYou{permission}`, alert-only card; detail = tool from OSC 7501 `msg` if seen within 2 s, else "Antigravity is waiting for approval". Subagent requests "bubble up to the main UI" (/docs/subagents), so they count too |
| `agent_state = authenticating` | `NeedsYou{auth}` |
| `agent_state = working` / `tool_use` | `Working` (detail `tool_use`) |
| `agent_state = reviewing` | `NeedsYou{question}`, detail "review pending". Meaning is **unverified (S-AGY-08)**; until confirmed it is a hint (expiring like osc9) |
| `agent_state = idle` after `working`/`tool_use` | `Done`, or `Working` with detail "background: N" when `subagents[].status=running` or `task_count>0` |
| `agent_state = idle` otherwise | `Idle` |
| `agent_state = initializing` | no claim (stays `Starting`) |
| `agent_state = error` | `Error{unknown}` |
| `conversation_id` non-empty and changed | Effect `AgentSessionId(conversation_id)` (latest wins, e.g. after `/resume` or `/fork`) |
| `workspace.current_dir` | Effect `Cwd` |
| `quota`, `context_window`, `cost` | Effect `Quota` (§4A.8) |
| `email` | **stripped by the relay before POST**; never stored (12 §5) |

**OSC 7501.** agy 1.5.9 sends the feature query `ESC]7501;?` and reports working / waiting for input / done / failed. Details "such as the pending command or question" are included unless `AGY_CLI_OSC7501_MESSAGES=brief` (changelog text embedded in the binary). The mapping is generic as in §2.4. The exact `app=` value and `kind` usage are **unverified (S-AGY-04)**. Through ConPTY: S-01.

**Bell / OSC 9.** Switchbay does **not** turn on `notifications` (default off). If the user has turned it on, BEL/OSC 9 are hints at their normal priority. Whether agy's desktop notification on Windows is a native toast (which would duplicate Switchbay's toast) or OSC 9 is **unverified (S-AGY-06)**.

**Heuristic**: generic §5. **Process exit**: `Exited`.

### 4A.6 Injected files

`<ses>\agy-settings.json` (normative). `<RELAY>` = `<data>\bin\<version>\switchbay-hook.exe`, `<CFG>` = `<ses>\hook.json`:

```json
{
  "title": {
    "type": "command",
    "command": "C:\\Users\\maya\\AppData\\Local\\Switchbay\\bin\\0.1.0\\switchbay-hook.exe agy title --cfg C:\\Users\\maya\\AppData\\Local\\Switchbay\\run\\sessions\\ses_01JF3ZA0M1N2P3Q4R5S6T7V8W9\\hook.json",
    "enabled": true
  }
}
```

Quoting rule: agy runs the command with `cmd /c` on Windows (/docs/cli/title). How a Go program builds that command line is unknown, and embedded quotes are a classic failure point. The command is therefore written **without quotes**. Both paths MUST contain no spaces and none of `& | < > ^ % "`. If `<data>` contains a space (e.g. a username with a space), the adapter substitutes `GetShortPathNameW` 8.3 forms. If short names are disabled on the volume, the title relay is disabled for agy (status falls back to OSC 7501) and About shows "agy status relay unavailable: data path contains spaces". **(S-AGY-02)**

`<ses>\hook.json` additions for agy:
- `titleChain`: the user's own `title.command`, read read-only from `~/.gemini/antigravity-cli/settings.json` (`title` object, `enabled != false`), or null.
- `stripKeys: ["email"]`

Relay behaviour for `switchbay-hook.exe agy title`:
1. Read stdin (≤ 1 MiB) and drop `email`.
2. POST to `<BASE>/agy/title` (connect timeout 200 ms, read timeout 1 s; agy kills slow statusline scripts after 5 s, /docs/cli/statusline).
3. If `titleChain` is set, run it via `cmd /c` with the **original** stdin and print its first line. Otherwise print `<session name> · <agent_state>`.
4. Exit 0 always.

Env guard: the daemon accepts the POST only with the run's nonce path. A nested `agy` started by the agent inherits `SWITCHBAY_*` env but not `--settings`, so it never invokes the relay.

**Optional `tui+hooks` mode (off by default; only after S-AGY-03 passes).** The adapter writes `<ses>\agyws\.agents\hooks.json` and adds `--add-dir <ses>\agyws`. This works only if agy loads `.agents/hooks.json` from added workspace directories, which is **unverified**; the docs only say "workspace root". Side effect: the agent can see that folder. `<CMD E>` = `<RELAY> agy <E> --cfg <CFG>` (same unquoted rule):

```json
{
  "switchbay-bridge": {
    "enabled": true,
    "SessionStart":   [ { "type": "command", "command": "<CMD SessionStart>",   "timeout": 5 } ],
    "PreInvocation":  [ { "type": "command", "command": "<CMD PreInvocation>",  "timeout": 5 } ],
    "PostToolUse":    [ { "matcher": "*", "hooks": [ { "type": "command", "command": "<CMD PostToolUse>", "timeout": 5 } ] } ],
    "Stop":           [ { "type": "command", "command": "<CMD Stop>",           "timeout": 5 } ]
  }
}
```

The relay prints `{}` for every agy event (PostToolUse "returns `{}`"; for Stop, any value other than `continue` allows the stop, /docs/hooks).

`PreToolUse` is **never registered**. Returning anything other than `allow` would change agy's permission policy, and holding the call would put Switchbay in the path of every tool call.

Hook mapping:

| Event | Claim / effect |
|---|---|
| `SessionStart` | bind `conversationId` |
| `PreInvocation` | `Working` |
| `PostToolUse` | `Working`; clears an alert-only permission card as `answered_in_pane` |
| `Stop` with `fullyIdle: true` | `Done` |
| `Stop` with `fullyIdle` false | `Working` ("background") |
| `Stop` with non-empty `error` | `Error{api}` |

### 4A.7 Approval channel

**Alert-only** in `tui` and `tui+hooks` (07 §5). agy's documented hook decision (`PreToolUse.decision`) is a *policy* decision taken **before** agy decides whether to prompt. No event fires when the native prompt is shown, and no output answers that prompt (/docs/hooks). Answering would require intercepting every tool call and replacing agy's policy, which conflicts with 07 §1.1 and §1.3. The card offers **Jump to pane**. In the pane the user approves natively; for subagents agy has Ctrl+K "Approve the pending subagent action" and Alt+J (/docs/cli/using).

Answerable approvals are planned only through `agy acp` (`session/request_permission`), which the terms explicitly allow ("wrapping it with a third-party user interface (e.g., via agent client protocol)"). Deferred to v0.6+ with Gemini ACP (ADR-011); **S-AGY-09**.

### 4A.8 Quota and cost source

From the title relay `quota` map, one `QuotaSample` per bucket id:
- `used = 1 - remaining_fraction`, or the raw `remaining_amount`
- `resets_at = reset_time`
- `disabled` → hidden

`context_window.used_percentage` → session context %. `cost.total_usd` is shown only with the label "list-price estimate" (the docs say "not billed amounts"). Label: `Antigravity title relay · <age>`.

On-demand refresh (button only, ≥ 1.5.22): `agy usage --json` with cwd = repo, `CREATE_NO_WINDOW`, 20 s timeout. The schema is undocumented, so it is parsed tolerantly and the raw output kept. It is unavailable for API-key sign-in ("Not available when signed in with a Gemini API key"). API-key users therefore show `unknown (Antigravity reports no quota for Gemini API key sign-in)`.

### 4A.9 Profiles

**No per-pane profile for agy.** No env var or flag relocates the interactive CLI's config (/docs/settings, /docs/cli/reference). Account tokens live in Windows Credential Manager, not in a directory (/docs/cli/troubleshooting). A `USERPROFILE`/`HOME` override is rejected: it would redirect git, ssh and npm for every tool the agent runs, and it is not an official mechanism.

The profile editor shows agy as "default account only". Launching agy under a non-default profile runs it with no profile env and a card badge "Antigravity: default account". The ACP-only `--gemini-dir` / `--app-data-dir` flags (`agy acp --help`) are evaluated for ACP mode in **S-AGY-05**.

Login: the **Log in** button opens a pane running plain `agy` (browser OAuth, or a URL plus pasted code over SSH, /docs/install). Switchbay never reads the keyring or `~/.gemini/jetski-standalone-oauth-token`.

### 4A.10 Inventory, instruction files, watch set

| Command | Notes |
|---|---|
| `agy plugin list --json` | `list [--json]` "List installed plugins" (help); read-only |
| `agy mcp list` | text; whether it starts servers is unknown, so on demand only |
| `agy agents` | "List available agents"; may need sign-in/network, so on demand only |

File scan (read-only), relative to `%USERPROFILE%\.gemini`:
- `GEMINI.md`
- `antigravity-cli\settings.json` (only the keys `permissions`, `title`, `statusLine`, `agentMode`, `toolPermission`, `modelProvider`)
- `antigravity-cli\skills\*\SKILL.md`, `skills\*\SKILL.md`
- `config\{hooks.json, mcp_config.json}`, `config\plugins\*\plugin.json`, `config\plugins\*\.antigravity-plugin\plugin.json`, `config\agents\**\*.md`

and in the repo: `GEMINI.md`, `AGENTS.md`, `.agents\{hooks.json, mcp_config.json}`, `.agents\skills\*\SKILL.md`, `.agents\plugins\*\plugin.json`, `.agents\agents\**`.

**Never open** `jetski-standalone-oauth-token`, `oauth_creds.json`, `google_accounts.json`, `antigravity*\` conversation DBs, `conversations_precompact\`, `brain\`, `history\`, `tmp\`.

Watch set (11 §6.1, new row "Antigravity CLI"; root `%USERPROFILE%\.gemini`):
- `antigravity-cli\settings.json`, `antigravity-cli\keybindings.json`
- `config\hooks.json`, `config\mcp_config.json`, `config\config.json`
- `config\plugins\**\plugin.json`, `config\agents\**`
- `GEMINI.md`, `skills\**\SKILL.md`, `antigravity-cli\skills\**\SKILL.md`
- repo `.agents\hooks.json`, `.agents\mcp_config.json`, `.agents\plugins\**\plugin.json`

`antigravity-cli\settings.json` is the critical one: it proves `--settings` is "never saved". This overlaps the Gemini CLI row (both use `~/.gemini`), and the union is hashed once.

### 4A.11 Handoff support

- Initial-prompt argument: `-i <prompt>`.
- Last message: **none** (no official channel carries assistant text: `Stop` has no message field and transcripts are on the denylist). `lastMessageUnavailableReason` = `the agent does not report messages to Switchbay`.
- Resume source later: `--conversation <id> -i "<prompt>"` (S-AGY-07), id from the title relay.
- Ask-agent-to-write: PTY bracketed paste.

### 4A.12 Runtime self-checks and fallbacks

| Id | Check | When | Fallback |
|---|---|---|---|
| SC1 | `agy --help` contains `--settings`, `--conversation`, `--prompt-interactive` | once per version | missing `--settings` → no title relay (OSC 7501 only); missing `--conversation` → resume via `--continue` |
| SC2 | first `/agy/title` POST within 15 s of spawn | every run | `status_cmd=inactive` with a reason (path quoting, `--settings` ignored, or the user's `title.enabled=false` overriding). Falls back to OSC 7501/heuristic; About shows the reason |
| SC3 | OSC 7501 query or state seen within 10 s | first 3 runs per version | set `agy.osc7501 = "force"` → env `AGY_CLI_OSC7501=on` from the next launch |
| SC4 | footprint check after run exit: `antigravity-cli\settings.json` contains no Switchbay fingerprint | every run exit (11 §6) | on fail: disable `--settings` injection for agy, red footprint banner, file a bug |
| SC5 | `conversation_id` captured before exit | every run | resume uses `--continue` + warning. Optional labelled heuristic: regex `--conversation[ =]([0-9a-f-]{36})` on the last 10 screen rows after exit (agy "prints the exact command needed to resume") |
| SC6 | `-i` together with `--conversation` | first resume per version | paste the prompt after the first `idle` |

Spikes:
- **S-AGY-01** `--settings` file merge and never-saved behaviour
- **S-AGY-02** title command under `cmd /c`: rate, env inheritance, unquoted short paths
- **S-AGY-03** `.agents/hooks.json` loaded from `--add-dir` directories
- **S-AGY-04** OSC 7501 fields (`app`, `kind`, `msg`) through ConPTY
- **S-AGY-05** profile isolation (ACP `--gemini-dir`; `AGY_ACCOUNT`; Credential Manager keying)
- **S-AGY-06** what `notifications:true` emits on Windows
- **S-AGY-07** `--conversation` + `-i`; is resume cwd/project-scoped?
- **S-AGY-08** semantics of `agent_state=reviewing`
- **S-AGY-09** ACP permission flow

### 4A.13 Version compatibility matrix (agy)

| Capability | Mechanism | Status at 1.5.9 |
|---|---|---|
| Per-session settings | `--settings` | verified (help); merge **S-AGY-01** |
| State JSON on change | `title` command | verified (docs); Windows quoting **S-AGY-02** |
| Resume by id | `--conversation <id>` | verified (help) |
| Session id up front | — | not available; learned from title JSON |
| Initial prompt | `-i` | verified (help) |
| Worktree | — | not available |
| OSC 7501 | built in | verified (binary changelog); fields **S-AGY-04** |
| Hooks | `.agents/hooks.json` via `--add-dir` | documented events; injection path **S-AGY-03** |
| Hook decision on native prompt | — | not available (PreToolUse is pre-policy only) |
| ACP | `agy acp` | verified (help); deferred |
| Quota | title JSON `quota`; `agy usage --json` | verified (docs); `usage` needs ≥ 1.5.22 |
| Per-pane profile | — | not available |

### 4A.14 Capability-table column (add to §6)

| | Antigravity CLI ≥ 1.5.9 |
|---|---|
| Native TUI pane | yes (`agy.exe`, no shim) |
| Status: structured | title-command relay (`status_cmd`); hooks opt-in (S-AGY-03) |
| Status: OSC 7501 | yes (S-AGY-04) |
| Status: OSC 9/777 | only if the user turned on `notifications` (S-AGY-06) |
| Answer approvals | **alert-only** (ACP later) |
| Quota | title relay `quota` (5-hour/weekly buckets); `agy usage --json` on demand |
| Last message for handoff | none |
| Native resume | `--conversation <id>` (id from the title relay); fallback `--continue` |
| Worktree flag | — (existing worktree only) |
| Per-pane profile | — (default account only) |
| Handoff launch | `agy.exe --settings <S> -i "<prompt>"`, cwd = worktree |
| Inventory | plugin list --json / mcp list / agents / files |

---

## C. Repositioning the Gemini CLI adapter

1. **Keep the Gemini adapter unchanged** (05 §4). Rename its display name to **"Gemini CLI (API key / Code Assist Standard & Enterprise)"**. Google keeps Gemini CLI for "paid Gemini and Gemini Enterprise Agent Platform API keys" and for Code Assist Standard/Enterprise (blog). Note that Standard/Enterprise are "subject to a separate deprecation schedule" (developers.google.com), so the adapter should be treated as **maintenance-only**: no new Gemini-only features, and ACP work is shared with agy where possible.
2. **Default preset.** When both are installed, the New-session dialog and handoff target list put **Antigravity CLI first** as the default Google agent. Gemini CLI is listed second, or hidden behind "More agents" when the detection in point 3 says personal OAuth.
3. **Consumer-account warning, without touching credentials.** Read `security.auth.selectedType` from `<GEMINI_CLI_HOME or %USERPROFILE%>\.gemini\settings.json`. This is a settings file already in the Gemini inventory scan; it is not a credentials file. If the value is `oauth-personal` (or absent with `oauth_creds.json` present, judged by **existence only**), show a dismissible banner on Gemini launch: "Google stopped serving Gemini CLI for personal Google accounts on 18 June 2026. Use Antigravity CLI, or sign Gemini CLI in with a paid API key or a Code Assist Standard/Enterprise licence." Keep the launch allowed.
4. **Error mapping.** A Gemini turn that fails with an auth or eligibility error under a personal account maps to `Error{billing}` with that hint, and offers a handoff to agy (08 trigger "limit/error").
5. **Profiles.** `GEMINI_CLI_HOME` profiles remain valid for API-key users. They do **not** affect agy, which always uses `%USERPROFILE%\.gemini`. The profile editor says so.
6. **Shared `~/.gemini`.** Both agents read `GEMINI.md`. The footprint watch sets overlap and are unioned. The inventory "Visible to" matrix marks `GEMINI.md` as visible to both, and `.agents/skills` as visible to agy (and to Gemini/Codex per their rules).
7. **Migration helper (read-only).** The About page links to agy's own `agy plugin import gemini` (it converts extensions to plugins and migrates MCP to `mcp_config.json`, /docs/cli/gcli-migration). Switchbay never runs it.
8. **01/15 docs to update:** README agent list, 05 §6 table (add column), 06 §3 (`status_cmd` source), 11 §4 (agy: no profile), 11 §6.1 (agy watch row), 12 (denylist `jetski-standalone-oauth-token`), 15 (ADR: "agy approvals alert-only; ACP later"), 08 §4 `lastMessageSource` list (no agy value).

---

## D. Summary (10 lines)

1. Antigravity CLI is `agy.exe`, a native, closed-source Go binary. Windows install: `irm https://antigravity.google/cli/install.ps1 | iex` → `%LOCALAPPDATA%\agy\bin`; it auto-updates.
2. The IDE does not bundle agy. Its extension downloads it to `%USERPROFILE%\.gemini\bin\agy.exe` (found here, v1.5.9, not on PATH) and runs it as `--hub`.
3. Key flags (1.5.9 help): `--settings` (per-session, "never saved"), `--conversation <id>`, `-c`, `-i <prompt>`, `-p` + `--output-format stream-json`, `agy acp`. There is no `--session-id` and no worktree flag.
4. Config lives in `~/.gemini/antigravity-cli/settings.json` and `~/.gemini/config/{hooks,mcp_config}.json`. No env var relocates it, so agy panes are limited to the default account.
5. Hooks: SessionStart, Pre/PostToolUse, Pre/PostInvocation and Stop, command-only, from global, workspace or plugin files. They cannot be injected per launch, and none can answer the native permission prompt.
6. Status therefore comes from a per-session `title` command, injected via `--settings`, which gets JSON with `agent_state`, `tool_confirmation_pending`, `conversation_id` and `quota` on every state change. OSC 7501 is the backup.
7. Approvals are alert-only in panes. Answerable approvals are possible later via ACP `session/request_permission`, which the terms explicitly allow.
8. Quota: the title JSON `quota` buckets (5-hour/weekly) plus `agy usage --json` (≥ 1.5.22). Tokens live in Windows Credential Manager and are never read; add `jetski-standalone-oauth-token` to the denylist.
9. Terms §6 allow running the unmodified harness behind a third-party UI. They forbid using its OAuth tokens in third-party software and pooling accounts, and Switchbay does neither.
10. Gemini CLI adapter: keep it as maintenance-only for API-key and Standard/Enterprise users, make agy the default Google preset, and warn personal-OAuth Gemini users using settings.json only.
