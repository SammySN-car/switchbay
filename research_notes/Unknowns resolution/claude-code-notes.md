# Claude Code unknowns: resolution notes (U-11..U-16, U-19, U-26, U-29, HTTP hooks)

Date: 2026-12-09. Researcher: agent (no live Claude session was started; no login; no config written).

## 0. Sources and environment

- **Installed build.** `claude --version` → `2.1.340 (Claude Code)`. It is the native installer binary `%USERPROFILE%\.local\bin\claude.exe` (300 MB Bun single-file executable; versions dir `%USERPROFILE%\.local\share\claude\versions\{2.1.337,2.1.339,2.1.340}`). It auto-updated from 2.1.339 at 03:36 today. **`npm root -g`\@anthropic-ai is an empty directory**: there is no npm `cli.js`. Spec 05 §2.1 says `2.1.339`; the machine now runs 2.1.340.
- **Binary inspection.** I ran `grep -a -o` on a copy of the exe in the scratchpad. JS logic is stored as bytecode, so only string literals can be read. Those literals are quoted below as "binary:".
- **Docs.** I fetched the raw Markdown from `https://code.claude.com/docs/en/<page>.md`: hooks, hooks-guide, settings, settings-reference, statusline, plugins-reference, plugins/create, plugins/loading, plugins/cli-reference, cli-reference, authentication, terminal-config, interactive-mode, keybindings, env-vars, agent-view, permissions, claude-directory, setup. The CHANGELOG came from `raw.githubusercontent.com/anthropics/claude-code/main/CHANGELOG.md`; its top entry is 2.1.340.
- **Read-only local observation.** I listed `%USERPROFILE%\.claude\sessions\` and read only the key names and types of one entry, not its values. I checked that `%USERPROFILE%\.claude\.credentials.json` exists without opening it.
- **Not run.** `claude agents --json` was not executed (rule: `--help` only). The earlier saved `claude agents --help` output was used.

Notation: `hooks.md` = https://code.claude.com/docs/en/hooks, and so on. `CL 2.1.x` = CHANGELOG entry under that version.

---

## U-11 (S-05): PermissionRequest http hook vs the native dialog

**Verdict: PARTIAL.** The docs confirm the input and output JSON, the timeout and the failure semantics. **They do not settle whether the TUI dialog renders while a hook is still pending.**

### Evidence

- When it fires: "Runs when Claude Code is about to ask you for permission" (hooks.md §PermissionRequest). hooks-guide.md says of an allow: "shows 'Allowed by PermissionRequest hook' where the dialog would have appeared". Either ordering (hook first, or hook racing the dialog) fits these sentences.
- A race is documented **only for hosts**: "hooks run alongside your host, and whichever decides first applies" (hooks.md; this covers `--permission-prompt-tool` and `canUseTool`). The Notification section, for `canUseTool` sessions, says: "If you or a PermissionRequest hook answer sooner…". No sentence covers the TUI case.
- `permission_prompt` timing (TUI): "The timer starts when the permission prompt appears, and each keystroke defers it" (hooks.md Notification note). It "fires once you haven't typed for about six seconds". **So a `Notification(permission_prompt)` that arrives while our PermissionRequest is still held is documented proof that the dialog is on screen at the same time.** The probe below relies on this.
- Binary: the dialog strings `Do you want to proceed?`, `No, and tell Claude` and `Esc to cancel` are present.
- Timeout: "Defaults: 600 for `command`, `http`, and `mcp_tool`" (hooks.md Common fields). A hook that times out is canceled, "discarding the hook's output, so on most events a timed-out hook renders no decision" (hooks.md Timeouts).
- HTTP results (hooks.md "HTTP response handling"):
  - "2xx with an empty body: success, equivalent to exit code 0 with no output"
  - "Non-2xx status: non-blocking error"
  - "Connection failure: non-blocking error"
  - a non-JSON 2xx body is also a non-blocking error.
- `onFailure`: with `"block"`, a failure "denies the request" on PermissionRequest (hooks.md). Requires v2.1.295 (CL 2.1.295: "Added `onFailure: \"block\"` for command and HTTP hooks").
- Exit code 2 is not a decision: "Claude Code doesn't read exit code 2 as a decision on this event" (hooks.md).
- Supported hook types: "`PermissionRequest` supports `command`, `http`, `mcp_tool`, and `prompt` hooks but not `agent` hooks" (hooks.md). **http is allowed.**
- Not fired for sandboxed network requests: "doesn't run PermissionRequest hooks for a sandboxed command's network request" (hooks.md). Use `Notification(permission_prompt)` for those.
- The input has no `tool_use_id`: "receive `tool_name` and `tool_input` fields like PreToolUse hooks, but without `tool_use_id`" (hooks.md).
- Answering in the pane while the hook is pending: **undocumented.** No doc or changelog line says whether Claude aborts the HTTP request.

### Exact input (hooks.md example; `mcp_server` is added for MCP tools; `permission_suggestions` is optional)

```json
{"session_id":"…","transcript_path":"…\\.jsonl","cwd":"…","permission_mode":"default",
 "hook_event_name":"PermissionRequest","tool_name":"Bash",
 "tool_input":{"command":"rm -rf node_modules","description":"Remove node_modules directory"},
 "permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"rm -rf node_modules"}],"behavior":"allow","destination":"localSettings"}]}
```

### Exact output

```
{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"|"deny", …}}}
```

- `updatedInput`, allow only: "Replaces the entire input object". It is re-checked against deny and ask rules. CL: unknown keys are dropped.
- `updatedPermissions`, allow only: see U-12.
- `message`, deny only: "tells Claude why the permission was denied".
- `interrupt`, deny only: "if `true`, stops Claude".

The body formats in spec 05 §2.7 are correct as written.

### Design decision (correct under both behaviours)

1. **Keep the http PermissionRequest hook** with `"timeout": {T}` and `"onFailure": "continue"`, where `{T} = approvals.timeout_s + 30`. Never use `"block"`: a Switchbay failure must never deny.

2. **Capability probe `claude.permission_dialog_concurrent`**, cached per Claude version in `<data>\cache\claude-caps.json` as `{"version":"2.1.340","permissionDialogConcurrent":true|false|null}`.
   - **Values.** `null` means unknown. While it is `null`, use the "sequential-safe" hold policy described in step 3.
   - **When it runs.** On the first held PermissionRequest of a session whose Claude version has `null`.
   - **TRUE** if, while the request is held, either of these happens:
     - (a) the pane's ANSI-stripped screen buffer contains `Do you want to proceed?` or `Esc to cancel`, checked from 300 ms to 3000 ms after the request arrives; or
     - (b) a `Notification` with `notification_type=permission_prompt` arrives (documented to fire only once the prompt "appears").
   - **FALSE** if 3000 ms pass with no screen match, the pane rendered new output after the request (so it is not frozen), and no such Notification arrived.
   - **Writing the cache.** TRUE is written immediately. FALSE is written only after 2 independent sessions agree.

3. **Hold policy.**
   - `permissionDialogConcurrent == true`: hold up to `approvals.timeout_s` (default 120), as in spec 07 §3.5.
   - `false` or `null` (sequential-safe): the pane cannot answer while we hold, so:
     - hold at most `approvals.sequential_hold_s` (new key, default **20**, range 5–60);
     - answer with an **empty 200 immediately** when the user focuses or clicks into the Claude pane, or presses any key while the pane is focused. The keystroke is swallowed, so a stray `1`/`2`/`3` cannot pick a dialog option; the native dialog then renders;
     - the card shows "Answer in pane" after release.

4. **Pane answered while the hook is held (concurrent case).** Resolve the pending approval as `answered_in_pane` on the first of these:
   - (a) the receiver sees Claude close the socket (FIN or RST before we respond);
   - (b) `PostToolUse`/`PostToolUseFailure` with the same `tool_name` and `sha256(canonical tool_input)` (no `tool_use_id` exists);
   - (c) `PermissionDenied`, `UserPromptSubmit` or `Stop` for the session;
   - (d) the screen-probe dialog text disappears for more than 1 s.

   On (b), (c) or (d), still write an empty 200 to the held socket (Claude ignores it or has already closed). Record the closed-socket case as `withdrawn` only when no (b) or (c) arrives within 5 s.

5. **Fixtures.** S-05 still records allow, deny, message, interrupt, empty-200 and timeout bodies, now to set the cached flag. It no longer blocks the design.

---

## U-12: `updatedPermissions` shape and destinations

**Verdict: CONFIRMED.**

Evidence (hooks.md "Permission update entries"):

- Entry types:
  - `addRules`, `replaceRules`, `removeRules`, each with `rules`, `behavior`, `destination`;
  - `setMode`, with `mode` and `destination`;
  - `addDirectories`, `removeDirectories`, with `directories` and `destination`.
- `rules` is an array of `{toolName, ruleContent?}`.
- Destination table:

  | `destination` | Writes to |
  |---|---|
  | `session` | "in-memory only, discarded when the session ends" |
  | `localSettings` | `.claude/settings.local.json` |
  | `projectSettings` | `.claude/settings.json` |
  | `userSettings` | `~/.claude/settings.json` |

- Echoing is allowed: "A hook can echo one of the `permission_suggestions` it received as its own `updatedPermissions` output."
- `session` is accepted from a hook:
  - hooks-guide.md example: `updatedPermissions: [{type: "setMode", mode: "acceptEdits", destination: "session"}]`;
  - CL 2.1.319: "session-scoped deny and ask permission rules, such as those a PermissionRequest hook adds".
- MCP caveat: "Leave `ruleContent` out of an allow rule for an MCP tool. If you add it, the rule doesn't match any call."
- Not every dialog uses the array: "Some dialogs, such as the one for file edits, don't read the array at all".

Design decision: keep the spec 07 §3.4 algorithm, with these refinements:

- **Allow-for-session body**: `{"type":"addRules","rules":[…copied…],"behavior":"allow","destination":"session"}`.
- **MCP rules**: for any rule whose `toolName` starts with `mcp__`, delete `ruleContent`.
- **Edit-type tools** (`Edit`, `Write`, `MultiEdit`, `NotebookEdit`) with no `addRules` suggestion: if a suggestion `{"type":"setMode","mode":"acceptEdits"}` exists, offer "Allow edits for session" as `{"type":"setMode","mode":"acceptEdits","destination":"session"}`. This is the only `setMode` value ever forwarded; never `bypassPermissions` or `auto`.
- **Self-check that the session rule took effect without touching disk**: after an allow-for-session decision, the next identical call in that session should produce **no** PermissionRequest (PreToolUse fires, PermissionRequest does not, PostToolUse follows).
  - If a second PermissionRequest arrives within the session for a call matching the rule, set `claude.session_rules_ok=false` for that version and hide the button from then on.
  - The footprint check already proves nothing was written to disk.

---

## U-13 (S-06): OSC 7501 / OSC 9 / 777 / title

**Verdict: PARTIAL.**

- **Confirmed:**
  - Claude emits OSC 7501 (CL 2.1.295 "Added Program Status Protocol (OSC 7501) support").
  - It **probes first and stays silent unless the terminal replies**.
  - It reports while the folder-trust prompt is open (CL 2.1.326).
  - It uses child records with `id`.
- **Unconfirmed:** whether `kind=` and `msg=` are sent.
- **Denied by default:** no OSC 9 or 777 desktop notification is sent in an unknown terminal.

### Evidence

- terminal-config.md:
  - "There is nothing to turn on in Claude Code."
  - On `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`: "Claude Code doesn't check for support or report status".
- Binary: `7501;?`, `probe: no reply to OSC 7501 ; ? (from 0)`, `attach: OSC 7501 reply`, `9;4;0;` + `7501;state=clear`, `state=clear:id=`. The literals `state=working`, `state=blocked`, `kind=permission` and `:msg=` are **not** present; values are built at runtime, so kind/msg support is unproven.
- Protocol (superlogical.com/rex/docs/build/program-status):
  - query `ESC]7501;?ST`; the terminal "MUST reply with `?`" and may list `states`/`kinds`;
  - reports are `ESC]7501;key=val(:key=val)*ST`;
  - `msg` and `title` are **base64 UTF-8**;
  - ST = `ESC\` or BEL;
  - the program also sends DA1 (`CSI c`) after the query, and a DA1 reply arriving first means "unsupported".
- Child records: CL 2.1.326 says "background commands, monitors and MCP tasks are listed". Binary `state=clear:id=` means Claude sends **per-task child records with `id=`**.
- `9;4;0;` in the binary is the ConEmu/WT progress-clear sequence `OSC 9;4;0`. **OSC 9;4 is progress, not a notification**; never treat it as attention.
- Notification channels (settings-reference.md `preferredNotifChannel`):
  - values: `auto`, `terminal_bell`, `iterm2`, `iterm2_with_bell`, `kitty`, `ghostty`, `notifications_disabled`;
  - `auto` "sends a desktop notification when it detects iTerm2, Ghostty, or Kitty … and does nothing elsewhere".
  - So in a Switchbay ConPTY, OSC 9, 777 and 99 notifications and BEL are **not emitted by default**.
- Title: `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` "disable[s] automatic terminal title updates". terminal-config.md: in non-7501 terminals Claude puts a "status glyph in front of the title"; with 7501 support the glyph is omitted.
- Hook `terminalSequence` is restricted to OSC `0/1/2/9/99/777` and BEL (hooks.md). It is irrelevant here; Switchbay never uses it.

### Design decision

1. **Answer the probe.** Switchbay's terminal emulator answers `ESC]7501;?` (BEL- or ST-terminated) within 50 ms with exactly:
   `ESC ] 7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth ESC \`
   It must also answer DA1 normally, after the 7501 reply.

2. **Parser rules.** Strip whitespace; split on `:` then on the first `=`; base64-decode `msg` and `title` (padding optional; reject control characters); cap at 4096 bytes.
   - **Only the record without `id` sets session state.** Records with `id=` are child tasks: store them for detail text ("background tasks: N") and never let them change state.
   - `state=clear` with an `id` deletes that child; without an `id` it deletes the root record (no claim).
   - `blocked` without `kind` maps to `NeedsYou{question}` (unchanged).

3. **ConPTY pass-through is the real risk.** Inbox `conhost` may drop unknown OSC on output, or the reply on input. Two rules:
   - Ship Microsoft's redistributable `conpty.dll` + `OpenConsole.exe` (NuGet `Microsoft.Windows.Console.ConPTY`, MIT) and load it in preference to `kernel32!CreatePseudoConsole`.
   - Self-check per session: if no 7501 query is seen within 10 s of process start, or no 7501 report within 5 s after the first hook-derived `Working`, set capability `osc7501=unavailable` for the session and rely on hooks and agents status.

4. **Bell as a cheap extra signal.** In `<ses>\claude-settings.json`, add `"preferredNotifChannel":"terminal_bell"` **only when** the user's effective value is unset or `"auto"`. In Switchbay's ConPTY `auto` sends nothing anyway, so the user's experience does not change. Switchbay swallows the BEL and does not sound it.
   - Never override `notifications_disabled` or explicit channels.
   - BEL maps to the existing `bell` source (priority as spec 06).

5. **Title.** OSC 0/2 titles are display-only. The status glyph is not parsed unless S-06 records the glyph set. Never set `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`, because it also disables 7501.

6. **`OSC 9;4;*`** maps to an optional progress indicator only.

---

## U-14 (S-07): `claude agents --json`

**Verdict: PARTIAL.** The schema is CONFIRMED by docs. That ConPTY-hosted Windows sessions are listed is **very likely, from local evidence**; it is not run-verified.

### Evidence

- Schema (agent-view.md "List sessions as JSON"):
  - `cwd`, `kind` (`interactive`|`background`) and `startedAt` (Unix ms) are always present;
  - `id` and `state` (`working|blocked|done|failed|stopped`) are present for background sessions;
  - `pid` and `status` (`busy|waiting|idle`) are present "While the process is alive";
  - `waitingFor` appears when `status` is `waiting`: `permission prompt`, `input needed`, `sandbox request`, `worker request` or `dialog open`;
  - `sessionId` and `name` appear "When set".
- `--help`: "Print active sessions (interactive and background) as a JSON array and exit (for scripts; works without a terminal)". Also `--all` and `--cwd <path>`.
- Per config dir: "If you set `CLAUDE_CONFIG_DIR`, the supervisor uses that directory … and runs as a separate instance" (agent-view.md).
- Local evidence on this Windows machine: a running interactive session wrote `%USERPROFILE%\.claude\sessions\27664.json` with keys `pid, sessionId, cwd, startedAt, procStart, version, kind:"interactive", entrypoint:"cli", status:"busy", statusUpdatedAt, updatedAt, name, messagingSocketPath, …`. The live-session registry is therefore a per-PID file under the config dir. It is written by the process itself, independent of terminal type, so a ConPTY-hosted session will register the same way.
- History:
  - CL 2.1.145 "Added `claude agents --json`";
  - CL 2.1.162 added `waitingFor`;
  - CL "Fixed `claude agents --json` briefly switching the terminal to raw mode": run it with stdin = NUL and no console.
- Unknown: whether `--json` starts the background supervisor (which writes `daemon.log` and `daemon/roster.json` under the config dir). The docs say the supervisor starts "the first time you background a session or open agent view".

### Design decision

1. **Primary (cheap) source: the session registry file**, read-only.
   - Watch `<CLAUDE_CONFIG_DIR or %USERPROFILE%\.claude>\sessions\<ourPid>.json` with `ReadDirectoryChangesW`, debounced by 250 ms.
   - Accept it only if it parses, `pid == ourPid` and `sessionId == our UUID`. If `sessionId` differs after `/clear`, adopt it only when the SessionStart hook agrees.
   - Map `status` and `waitingFor` exactly as the spec 05 §2.4 `agents_json` row; source label `agents_json`.
   - **This file is undocumented.** On any schema mismatch (missing `pid` or `status`, or an unknown `status` value), disable this path for this Claude version (`claude-caps.json: sessionsFile=false`) and fall back to step 2.
2. **Fallback: `claude agents --json`** under the profile env. Run it with stdin NUL, `CREATE_NO_WINDOW` and a DETACHED_PROCESS-style launch (no console), a 10 s timeout, and the existing 15 s cadence rules. Match entries on `pid == ourPid || sessionId == our UUID`.
3. **Zero-footprint exclusion.** Add `daemon.log`, `daemon\**`, `jobs\**` and `sessions\**` to the footprint ignore list. They are agent-owned runtime state, not configuration.
4. **S-07 self-check at runtime.** If the first `--json` run lists none of our live sessions while the registry file exists, set `claude.agents_json=false` automatically (it adds nothing).

---

## U-15 (S-08): statusline on Windows

**Verdict: PARTIAL.**

- **Confirmed:** the shell choice, the stdin schema (including `rate_limits`), `COLUMNS`/`LINES`, the cadence and cancellation, the trust gating, and that `--settings` can set it.
- **Not confirmed:** the exact bash/PowerShell argv, and whether a plugin can define statusLine (the docs give no plugin `statusLine`; **treat as NO**).

### Evidence

- Shell: "On Windows, Claude Code runs status line commands through Git Bash when Git Bash is installed, or through PowerShell when Git Bash is absent" (statusline.md "Windows configuration"). Command hooks without Git Bash: "Claude Code auto-detects `pwsh.exe` … falls back to `powershell.exe`" (hooks.md). CL: "System32's `powershell.exe` now wins over one earlier on PATH".
- Quoting: "Git Bash treats unquoted backslashes as escape characters … Write file paths … with forward slashes" (statusline.md).
- Env: "Claude Code puts the width in the `COLUMNS` environment variable and the height in `LINES`". `CLAUDE_CODE_SHELL_PREFIX` wraps statusline commands (env-vars.md).
- Cadence:
  - "debounces updates at 300ms";
  - "If a new update triggers while your script is still running, Claude Code cancels the in-flight script";
  - triggers include a new assistant message, `/compact`, a permission-mode change, `refreshInterval` (minimum 1), and a rate-limit `resets_at` passing.
- Quota fields:
  - `rate_limits.five_hour|seven_day.{used_percentage,resets_at}`;
  - `rate_limits.spend_limit.{used_percentage,resets_at}` (v2.1.251+);
  - `{used_usd,limit_usd,period}` (v2.1.284+);
  - `rate_limits` "appears only for claude.ai Pro, Max, and Ultra subscribers, or behind a Claude apps gateway … only after the first API response", and "Claude Code drops a window once its `resets_at` time passes".
  - Also `cost.total_cost_usd`, `context_window.used_percentage` (may be `null` early), `session_id`, `version`, `model.id`.
- Trust: "Until you accept the workspace trust dialog, the status line stays blank" (statusline.md).
- Gates (settings-reference.md "Status line and file suggestion gates"):
  - **off** when managed `disableAllHooks` is set or the folder is untrusted;
  - **narrowed to managed** under `allowManagedHooksOnly`, under non-managed `disableAllHooks: true`, or with `--safe-mode`.
- `--settings` can set it: `statusLine` scope is "Any file"; `--settings` "Values you set here override the same keys in your `settings.json` files for this session" (cli-reference.md).

### Design decision

1. **Injected command string must be valid in BOTH shells**, because detection could differ from Claude's.
   - Format: `<RELAY_FWD> claude statusline --cfg <CFG_FWD>`, unquoted, with forward slashes. Bash and PowerShell both run an unquoted bare path. (The PowerShell "started no program" failure applies only to a *quoted* path.)
   - If either path contains a space or any of ``'"`$&;|()<>{}[]%!^`` and the backtick, use its 8.3 short path (`GetShortPathNameW`).
   - If short names are disabled (the result still contains a space), fall back to per-shell quoting from spec 05 §2.5, chosen by the detection in step 3.
2. **Chained user command: run it with the same shell Claude used.**
   - The relay reads its **parent process** (Toolhelp32 snapshot, then `QueryFullProcessImageNameW`).
   - If the parent is `bash.exe`, `sh.exe`, `pwsh.exe` or `powershell.exe`, the relay reads the parent's command line (`NtQueryInformationProcess(ProcessCommandLineInformation)`). It takes every argument **before** the argument that contains `switchbay-hook` as the *shell prefix*, and runs `<parent image> <prefix…> <user command>`. This reproduces Claude's own argv exactly.
   - It writes the result to `<data>\cache\claude-statusline-shell.json` (`{claudeVersion, image, prefix}`) for the daemon to display.
   - If the parent is `claude.exe` (direct spawn) or unreadable, use spec 11 §2.3 detection (`CLAUDE_CODE_GIT_BASH_PATH` → Git for Windows `bin\bash.exe` → `pwsh.exe` on PATH → `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`) with `-c` (bash) or `-NoProfile -NonInteractive -Command` (PowerShell).
3. **Cancellation-safe.**
   - POST first, fire-and-forget: 200 ms connect, 300 ms total.
   - Run the chained child inside a Job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so when Claude kills the relay the user's script dies too.
   - The chain timeout stays 5 s.
4. **Plugin statusLine:** not supported (no doc). Inject only through `--settings`.
5. **Skip statusline injection when:**
   - managed settings define `statusLine`;
   - `allowManagedHooksOnly` is set;
   - the effective `disableAllHooks` is true.

   Quota is then `unknown (statusline blocked by policy|disabled by user)`.
6. **Quota parser.**
   - Each window is optional.
   - A window missing after it was present means "reset passed": clear it and do not mark it as an error.
   - `used_percentage` is a float from 0 to 100.
   - `resets_at` is epoch seconds.

---

## U-16 (S-09): `--plugin-dir` / `--settings` footprint and merge

**Verdict: CONFIRMED (docs)**, with two caveats the spec lacks: `disableSideloadFlags`, and `.claude.json` placement.

### Evidence

- In place, no copy:
  - plugins/loading.md "In-place and copied plugins": "`--plugin-dir` and skills-directory plugins: on your machine, the directory loads in place";
  - plugins/cli-reference.md: "load a plugin for one session only, without installing it". A session plugin appears as `<name>@inline`, scope `session`.
  - The `.zip` form "is extracted into a session temp directory", so use a directory, not a zip.
- Data dir: created only "on first reference" of `${CLAUDE_PLUGIN_DATA}` (spec already avoids it). Mod type files are written only for mods (CL: "Fixed generated type files being written into a `--plugin-dir` plugin's folder in `-p` and SDK sessions").
- **Managed kill-switch:** "An administrator can reject both flags … with the managed `disableSideloadFlags` setting. Claude Code then prints that the flag is disabled … and exits `1` without starting." **The spec does not handle this, and it is a hard launch failure.**
- `--settings` precedence:
  - "Values you set here override the same keys … but most lists merge … Keys you omit keep their file-based values" (cli-reference.md);
  - "`--settings` lasts one session and doesn't write to any file" (settings.md);
  - precedence "managed settings, command line, project local, shared project, user" (settings.md).
- Hooks merge: "Hook entries merge across settings levels rather than replacing each other" (hooks.md). Plugin hooks are additive (plugins-reference: same shape as settings `hooks`).
- With `CLAUDE_CONFIG_DIR`, `.claude.json` moves into that directory: "use a different directory for your personal settings, session history, plugins, and `.claude.json` file" (claude-directory.md).

### Design decision

1. **Pre-launch policy read** (read-only) of managed settings: `C:\Program Files\ClaudeCode\managed-settings.json` + `managed-settings.d\*.json`. Server/MDM-delivered managed settings cannot be read, so the step 4 self-check covers them.
   - If `disableSideloadFlags` is true, do **not** pass `--plugin-dir` (and do not use `CLAUDE_CODE_PLUGIN_DIRS`). Put the same `hooks` object into `<ses>\claude-settings.json` under `"hooks"`; `--settings` hooks merge with the user's.
   - The `--settings` file is then the only injection vector.
2. **Always use a directory** for `--plugin-dir`, never a zip.
3. **Footprint watch-set fix (spec 11 §6.1):**
   - for a profile with `CLAUDE_CONFIG_DIR=<dir>`, hash `<dir>\.claude.json` (same key subset), not `%USERPROFILE%\.claude.json`;
   - add to the ignore list `sessions\**`, `daemon\**`, `jobs\**`, `daemon.log`, `projects\**`, `file-history\**`, `shell-snapshots\**`, `session-env\**`, `paste-cache\**`, `cache\**`, `backups\**`, `stats-cache.json`, `history.jsonl`, `telemetry\**`, `plugins\data\**` (alert only if `plugins\data\switchbay-bridge*` appears).
4. **Launch self-check.**
   - If the process exits with code 1 within 3 s and the PTY output contains `disabled by your organization`, relaunch once in `--settings`-only mode and cache `claude.sideload_disabled=true` for the profile.
   - Never retry more than once.

---

## U-19 (S-13): hooks and workspace trust

**Verdict: CONFIRMED** for settings-file hooks. Plugin (`--plugin-dir`) hooks are **unverified but implied**.

### Evidence

- hooks.md "Workspace trust":
  - "Claude Code checks workspace trust before it runs any hook from a settings file";
  - "Interactive session: Claude Code holds back hooks from every settings file, including your own `~/.claude/settings.json`, until you accept the workspace trust dialog".
- statusline.md: the status line "stays blank" until trust is accepted.
- CL 2.1.326: OSC 7501 now reports waiting "while the folder trust prompt is open".
- CL 2.1.329: "Added a trust dialog warning that says where a folder's hooks are declared".
- Trust storage: "set `projects["<path>"].hasTrustDialogAccepted` to `true` in `~/.claude.json`, where `<path>` is the repository root" (permissions.md).
- Home directory: "When you start in your home directory, Claude Code holds the trust for the current session only and doesn't write it to disk".

### Design decision (correct whether or not plugin hooks are held)

1. **Predict trust before launch.** Read-only parse `<CONFIG>\.claude.json` → `projects[<git root of cwd, or cwd>].hasTrustDialogAccepted`. Check parent keys too: a parent's trust extends outside git repos. **Never write it.**
2. **Untrusted prediction.**
   - Run state: `Starting` with detail "Waiting for folder trust in pane".
   - Emit `NeedsYou{question}` (source `daemon`, priority = heuristic) after 2 s if no hook has arrived; or immediately on OSC `blocked`.
   - Show an inbox alert-only card "Claude asks to trust this folder → Jump to pane".
   - The first hook event (SessionStart) clears it.
3. **Never auto-accept trust** and never send keys for it. If cwd = `%USERPROFILE%`, always expect the dialog.
4. Spec 06 §5 row "Starting → OSC blocked (Claude workspace trust)" stays as it is.

---

## U-26: credentials on Windows

**Verdict: CONFIRMED (docs).** Login is per `CLAUDE_CONFIG_DIR` file. **Caveat:** the binary contains a Windows Credential Manager backend, and env/API-key/profile credentials are **not** isolated.

### Evidence

- authentication.md "Credential management":
  - "On Windows, credentials are stored in `%USERPROFILE%\.claude\.credentials.json`";
  - "If you've set the `CLAUDE_CONFIG_DIR` environment variable, Claude Code keeps the `.credentials.json` file under that directory instead".
  - Locally, `%USERPROFILE%\.claude\.credentials.json` exists (not opened).
- Binary: `windows-credman-with-plaintext-fallback`, `[windows-credman] store failed`, `CredWriteW/CredReadW`, and "Windows Credential Manager (or in the credentials file in your Claude configuration folder)". It is used at least for plugin `sensitive` userConfig secrets (plugins-reference: "stored in secure storage"); possibly for logins in future builds.
- Precedence (authentication.md):
  1. cloud provider;
  2. `ANTHROPIC_AUTH_TOKEN`;
  3. `ANTHROPIC_API_KEY` ("prompted once to approve … your choice is remembered");
  4. `apiKeyHelper`;
  5. `CLAUDE_CODE_OAUTH_TOKEN`;
  6. Anthropic profiles (`%APPDATA%\Anthropic`, shared across config dirs);
  7. `/login` OAuth.
- `CLAUDE_CONFIG_DIR` is ignored in project and local settings `env` (env-vars.md).

### Design decision

1. **Profile isolation env.** For any non-default profile, the launch env **removes** these unless the profile explicitly sets them: `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_PROFILE`, `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX`, `CLAUDE_CODE_USE_FOUNDRY`, `ANTHROPIC_BASE_URL`.
   - Otherwise the inherited key outranks the profile's login, and isolation is fake.
   - `prf_default` inherits everything (unchanged).
   - The profile editor shows "Credential env vars: stripped / set by profile".
2. **Isolation self-check** after "Log in" completes (Notification `auth_success`, or the pane exits):
   - if `<dir>\.credentials.json` **exists** (existence check only, never opened), the profile shows "login stored in this profile (file)";
   - if it does not exist and `auth_success` was seen, show "login stored in OS credential store; isolation per profile unverified" (yellow).
   - Never read or copy credential contents.
3. **Also isolated per dir:** the per-dir `.claude.json`. This holds the remembered API-key approval and trust.
4. **Shared:** `%APPDATA%\Anthropic` profiles. Document this as a shared caveat.

---

## U-29 (Claude part): newline key

**Verdict: PARTIAL.** Ctrl+J (LF) is CONFIRMED universal. Shift+Enter depends on the keyboard protocol. ESC CR (Option/Alt+Enter) is documented only for macOS Option-as-Meta.

### Evidence

- terminal-config.md: "press Ctrl+J, or type `\` and then press Enter. Both work in every terminal with no setup."
- keybindings.md: default `chat:newline` = `Ctrl+J`.
- Shift+Enter works in "Windows Terminal 1.25 or later". It is "Not available" in "Windows Terminal before 1.25", where `/terminal-setup` does nothing useful.
- CL 2.1.282: "terminals that send it [Ctrl+Enter] as a newline (Windows Terminal before 1.25)". So **LF (0x0A) through ConPTY inserts a newline on Windows.**
- Binary: `CSI ? u` probing (kitty keyboard query) and `[?9001` (win32-input-mode).

### Design decision

- In a Claude pane, Switchbay maps **Shift+Enter, Ctrl+Enter and Alt+Enter to the single byte `0x0A`**.
- Plain Enter sends `0x0D`.
- `session.sendText` multi-line content uses bracketed paste (unchanged).
- Do not depend on the kitty keyboard protocol or `ESC CR`.
- **Self-check:** if the user's `<CONFIG>\keybindings.json` (read-only) rebinds `ctrl+j` away from `chat:newline`, send `\` + `0x0D` instead, and show a one-time hint.
- Replace "ESC CR" in U-29 and spec 04 §7 with "LF (Ctrl+J)" for Claude.

---

## HTTP hook config shape, allowlists and Notification types

**Verdict: CONFIRMED**, with a new proxy/sandbox caveat.

- **Fields** (hooks.md "HTTP hook fields"):
  - `url` (required);
  - `headers`: "Values support environment variable interpolation using `$VAR_NAME` or `${VAR_NAME}` … Only variables listed in `allowedEnvVars` are resolved";
  - `allowedEnvVars`;
  - `onFailure` (v2.1.295+);
  - plus the common `type`, `if`, `timeout` (default 600) and `statusMessage`.
  - It POSTs the JSON with `Content-Type: application/json`. CL 2.1.339 ignores `Content-Length`/`Transfer-Encoding` in `headers`.
- **Allowlists**: `allowedHttpHookUrls` ("when defined, … runs an HTTP hook handler only if its URL matches the merged allowlist"; arrays merge; `*` wildcard) and `httpHookAllowedEnvVars`. Under `allowManagedHooksOnly`, "Your user, project, local, and plugin hooks are blocked".
- **Proxy and sandbox:**
  - CL 2.1.339: "Changed how HTTP hooks are sent behind a company proxy with the Bash sandbox on; list each hook's host in `sandbox.network.allowedDomains`";
  - CL 2.1.340: "Fixed HTTP hooks at `localhost` being refused on some computers".
- **Notification `notification_type` values** (hooks.md): `permission_prompt`, `idle_prompt`, `auth_success`, `auth_storage_failure` (v2.1.288), `elicitation_dialog`, `elicitation_url_dialog`, `elicitation_complete`, `elicitation_response`, `agent_needs_input`, `agent_completed`, `quota_auto_resume_fired|stale|disabled` (v2.1.234), `plugin_notification`. The spec's matcher list is valid; matcher chars "letters, digits, `_`, `-`, spaces, `,`, and `|`" mean an exact list.

### Design decision

1. **URL.** Always use the literal `http://127.0.0.1:<port>/v1/<nonce>/claude/<Event>` (never `localhost`). Bind IPv4 loopback only.
2. **No `headers` and no `allowedEnvVars`.** The nonce in the path is the secret. Env interpolation is off by design, so the `httpHookAllowedEnvVars` policy can never break us.
3. **Transport auto-selection** before each launch (`claude.hooks_transport="auto"`). Use exec-form **command** transport for every event if any of these holds; otherwise use http:
   - (a) any readable settings source (managed, user `<CONFIG>\settings.json`, project, local) defines `allowedHttpHookUrls` and **no** entry matches our URL. Matching uses `*` wildcards, case-insensitive host. We never add our own entry: defining the list would restrict the user's other http hooks;
   - (b) the effective `sandbox.enabled` is true. Adding `127.0.0.1` to `sandbox.network.allowedDomains` would let sandboxed Bash reach every loopback port, a security loosening we refuse;
   - (c) the Claude version is below 2.1.63 (http hooks were added in 2.1.63);
   - (d) the cached runtime flag `httpHooksBroken` is set for this profile and version.
4. **NO_PROXY.** If `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY` (any case) is set in the launch env, append `127.0.0.1` to `NO_PROXY` and `no_proxy`, creating them if absent. env-vars.md: `NO_PROXY` lists hosts "to which requests will be directly issued, bypassing proxy".
5. **Runtime self-check.** SessionStart is exec-form, so it always arrives. If after SessionStart the pane shows a submitted prompt (OSC `working`, or the registry `status=busy`) and **no http event** arrives within 20 s:
   - set `httpHooksBroken=true` in `claude-caps.json` for the profile+version;
   - show the session's hooks as `degraded`;
   - use command transport on the next launch;
   - never switch mid-session.
6. **Managed allowlist note.** The docs say a managed allowlist "cover[s] hooks your organization deploys". Whether a managed list also covers plugin hooks is ambiguous, so rule 3(a) treats **any** defined list conservatively.

---

## Spec edits implied (for the spec owner; docs/ was not edited)

1. **05 §2.1**
   - Detected version is now 2.1.340.
   - There is no npm package on this machine.
   - Add "http hooks require ≥ 2.1.63".
2. **05 §2.3**
   - Transport selection rules (a)–(d) above.
   - `NO_PROXY` append.
   - `disableSideloadFlags`: fall back to `--settings` `hooks`.
3. **05 §2.4**
   - OSC 7501 probe reply and child `id=` records.
   - The sessions-registry fast path.
   - `OSC 9;4` is progress, not attention.
4. **05 §2.5**
   - Dual-shell-safe statusLine command (8.3 paths).
   - Conditional `preferredNotifChannel:"terminal_bell"`.
5. **07 §3.4 / §3.5 / §6**
   - `permissionDialogConcurrent` probe.
   - `approvals.sequential_hold_s=20`.
   - Release on pane focus.
   - Drop `ruleContent` for MCP.
   - `setMode acceptEdits` session option.
6. **06 §5**: the Starting-trust prediction from `.claude.json`.
7. **11 §2.3**
   - Parent-process shell replication.
   - Job object for the chained child.
8. **11 §4**: credential env stripping for non-default profiles.
9. **11 §6.1**
   - Per-dir `.claude.json`.
   - The extended ignore list.
10. **04 §7 / U-29**: Claude newline = `0x0A`.
11. **15**: update the U-11..U-29 statuses per the verdicts below.

## Verdict summary

| ID | Verdict | One-line decision |
|---|---|---|
| U-11 | PARTIAL | The dialog/hook race is undocumented for the TUI. Probe per version (screen text / `permission_prompt` while held). Sequential-safe hold of 20 s, released on pane focus. |
| U-12 | CONFIRMED | `destination:"session"` is valid. Copy the addRules suggestion, drop `ruleContent` for MCP. Self-check: no repeat PermissionRequest. |
| U-13 | PARTIAL | Claude probes `OSC 7501;?` and is silent unless answered. Reply with the states/kinds list, use only the root record, base64 `msg`. No OSC 9/777 by default. |
| U-14 | PARTIAL | Schema confirmed. Read `<CONFIG>\sessions\<pid>.json` first (validated), `agents --json` as fallback. |
| U-15 | PARTIAL | Git Bash, else PowerShell; schema includes `rate_limits`. Dual-shell-safe command; chain through the parent shell's exact argv. No plugin statusLine. |
| U-16 | CONFIRMED | `--plugin-dir` loads in place; `--settings` merges and persists nothing. Handle `disableSideloadFlags` by moving hooks into `--settings`. |
| U-19 | CONFIRMED | Settings hooks and the statusline are held until trust. Predict trust from `.claude.json` (read-only); alert-only card; never auto-trust. |
| U-26 | CONFIRMED | `.credentials.json` lives under `CLAUDE_CONFIG_DIR`. Strip credential env vars for non-default profiles; existence check only. |
| U-29 | PARTIAL | LF (Ctrl+J, 0x0A) is the universal newline. Map Shift/Ctrl/Alt+Enter to 0x0A in Claude panes. |
| HTTP hooks | CONFIRMED | Allowed on PermissionRequest; fields url, headers, allowedEnvVars, timeout (600 s), onFailure. Use 127.0.0.1 with no headers; auto-fall back to command hooks for an allowlist, sandbox or broken http. |
