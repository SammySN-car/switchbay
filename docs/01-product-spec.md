# 01. Product specification

Related: [00 index](00-README.md) · [02 architecture](02-architecture.md) · [14 plan](14-implementation-plan.md) · binding decisions [DECISIONS.md](../DECISIONS.md)

## 1. Vision

**Switchbay is the switch bay for your coding agents.** Lines (agents) come in, you see every one of them, you patch them through, and nothing on the line is altered.

One sentence: *A free, open-source, Windows-first app that shows which coding agent needs you, what each one costs and can see, answers their approval prompts, and hands a task from one agent to another, using only each agent's official mechanisms and never touching your agent configs.*

Product principles (ordered; earlier wins on conflict):

1. **Connector, not agent.** Every capability names the official agent mechanism it uses (D1). If no mechanism exists, the feature does not exist.
2. **Zero footprint.** Uninstall Switchbay and the agents are exactly as you left them (§7).
3. **Honest status.** Show the source of every state; say `Unknown` instead of guessing ([06](06-state-machine.md)).
4. **Safe by default.** Never auto-approve; every timeout falls back to the agent's own prompt ([07](07-approval-inbox.md)).
5. **Durable.** Agents keep running when the UI closes, crashes or updates.
6. **Free and private.** Apache-2.0, no account, no cloud, no telemetry (D3).
7. **Windows done right.** ConPTY with a bundled console host, `.cmd` shims launched without cmd.exe where possible, Job Objects, verifiable builds (checksums, attestations, signing once available), winget and Scoop.
8. **A guest in the vendors' tools.** Follow each CLI's terms: unmodified binaries, documented mechanisms only, no credential access, a human behind every approval ([12 §7](12-security-privacy.md#7-vendor-terms-policy-normative)).

## 2. Personas

| ID | Persona | Context | Top jobs |
|---|---|---|---|
| P1 | **Fleet runner** ("Maya") | Senior dev on Windows 11, runs 3 to 8 agent sessions in parallel across 2 repos (Claude Max + Codex Plus + Google AI Pro via Antigravity CLI) | See who is blocked; answer prompts fast; never lose sessions on reboot or update |
| P2 | **Limit juggler** ("Dev") | Indie dev with Claude Pro and ChatGPT Plus; hits the Claude 5-hour limit mid-task twice a week | Notice the limit early; hand the branch to Codex in one action; come back to Claude later |
| P3 | **Multi-account pro** ("Sam") | Consultant with a work and a personal Claude account and two Codex plans | Run each pane under its own account; never mix them |
| P4 | **Config-careful engineer** ("Priya") | Works under a corporate policy; rejects tools that edit `~/.claude/settings.json` or add global hooks | Prove that Switchbay writes nothing to agent configs; see what each agent can see |
| P5 | **Keyboard-first / accessibility user** ("Lee") | Uses a screen reader part time; keyboard only | Navigate fleet, inbox and panes without a mouse; readable status |

## 3. User journeys

Each journey lists the steps, the system behaviour and the FRs it exercises.

### J1. Monitor a fleet (P1)

1. Maya opens Switchbay. The UI connects to `switchbayd.exe` (started on first use) over the named pipe ([03](03-ipc-protocol.md)). Existing sessions appear in the **Fleet grid** with state chips, each showing its source (e.g. `Working · hook`), last event, cwd, branch, agent and profile. (FR-201..FR-208)
2. She clicks **New session**, picks *Claude Code*, repo `C:\src\shop`, profile *Work*, "new worktree: `cart-fix`". The session starts in a ConPTY pane; the chip shows `Starting · process` and moves to `Idle · hook` when Claude's `SessionStart` hook arrives. (FR-101..FR-110, FR-801)
3. She launches Codex and Antigravity CLI sessions the same way. She types prompts in each pane. Chips move to `Working`.
4. A Claude session asks to run `npm install`. Its chip turns amber: `Needs you · permission · hook`, a Windows toast appears ("Claude in shop/cart-fix needs permission: Bash npm install"), and the inbox badge shows 1. (FR-206, FR-1101)
5. She presses **Ctrl+Shift+J** (jump to next waiting). Focus moves to the oldest waiting session. (FR-205)
6. Antigravity CLI finishes; its chip shows `Done · status_cmd` (bold, unseen). When she focuses that pane and types, it becomes `Idle`. (FR-203)
7. She closes the Switchbay window. Agents keep running. She reopens it: panes reattach with scrollback. (FR-111, NFR-005)

### J2. Answer an approval without switching panes (P1)

1. The inbox shows a card: agent, session, tool `Bash`, the full command `npm install left-pad`, cwd, the agent's suggested rule ("Always allow `Bash(npm install:*)` in this project" shown as "Allow for this session" only), and age. (FR-401, FR-402)
2. She presses `A` (Allow once). The daemon returns `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}` to Claude's `PermissionRequest` http hook. Claude proceeds. The card moves to History with "Allowed once by you · 4.2 s". (FR-403)
3. Another card arrives from Codex (default `app_server` mode). She chooses **Deny**. The daemon replies `{"decision":"decline"}` to `item/commandExecution/requestApproval`; the Codex TUI closes its own prompt. (FR-404)
4. An Antigravity CLI session shows `Needs you · permission · status_cmd`. Its card is **alert-only**: "Antigravity CLI can only be answered in its pane" with a **Jump to pane** button. (FR-406)
5. She ignores a Claude card. After 20 s (or as soon as she focuses that pane) the card shows "Answer in pane": the daemon answered the hook with an empty 2xx body, so Claude's native dialog handles it. (FR-405, [07 §3.5](07-approval-inbox.md#35-hold-policy-and-timeouts))

### J3. Handle a limit-hit handoff (P2)

1. Dev's Claude session ends a turn with a `StopFailure` hook, `error: "rate_limit"`. The chip shows `Error · rate limit · hook`; the quota strip shows Claude 5h at 100% (source: Claude statusline, 2 min ago). A banner offers **Hand off…**. (FR-601, FR-503)
2. He clicks it. The **Handoff dialog** opens with: source session, reason `limit_hit`, target agent picker (Codex preselected because it is installed and its quota is under threshold), target profile, and a preview of `HANDOFF.md` built from: Claude's last message (from the last `Stop` payload), `git status --porcelain=v1`, `git diff --stat`, branch, HEAD commit, links to `AGENTS.md`/`CLAUDE.md`, and the source session ID. (FR-602, FR-603)
3. The tree is dirty. The dialog says "Working tree has 7 uncommitted changes. They stay in place; the target agent works in the same worktree." He ticks "I understand". (FR-609)
4. He clicks **Launch Codex**. Switchbay writes `.switchbay/handoffs/hof_…/HANDOFF.md` and `meta.json` in the worktree and launches `codex "Read .switchbay/handoffs/hof_…/HANDOFF.md and continue the task it describes. First restate the task and the next step."` with cwd = the same worktree and the chosen profile. (FR-604)
5. The **Handoff board** shows the row `Claude → Codex · limit_hit · 14:02 · launched`. The chain view shows `Claude (ses_A) → Codex (ses_B)`. (FR-606, FR-607)

### J4. Resume back (P2)

1. Next morning the quota strip shows Claude 5h at 3%. Dev opens the handoff row and clicks **Resume source**. (FR-608)
2. Switchbay offers to first create a return handoff package from the Codex session (same flow, reversed, reason `resume_back`). He accepts.
3. Switchbay resumes the original Claude conversation with `claude --resume <uuid> --plugin-dir … --settings … "Read .switchbay/handoffs/hof_…/HANDOFF.md …"` in the same worktree. The chain view shows `Claude → Codex → Claude`.

### J5. Multi-account panes (P3)

1. Sam opens **Settings → Profiles**, creates *Personal* with Claude dir `%USERPROFILE%\.claude-personal`. Switchbay creates the empty directory after confirmation. (FR-701)
2. He launches Claude with profile *Personal*. Claude starts with `CLAUDE_CONFIG_DIR` set and asks him to log in (`/login`) inside the pane. Switchbay never sees credentials. (FR-702, FR-703)
3. The quota strip shows two Claude rows: *Work* and *Personal*, each from its own sessions' statusline data. (FR-504)

### J6. Prove zero footprint (P4)

1. Priya opens **Settings → Footprint**, clicks **Take baseline**. Switchbay hashes the watch set ([11 §6](11-quota-inventory-profiles.md#6-zero-footprint-self-check)).
2. She runs a day of sessions, then clicks **Check now**. Result: "0 changes attributable to Switchbay. 2 files changed by the agents or you: `~/.claude.json` (agent runtime state; excluded keys), `~/.gemini/trustedFolders.json` (you trusted a folder)." (FR-1001..FR-1004)
3. She opens **Inventory** and sees, per agent, the MCP servers, plugins, skills, hooks and instruction files it loads for repo `shop`, read through the agents' own list commands. (FR-901..FR-906)

## 4. Functional requirements

Priority: **M** = MVP (v0.1 to v0.5, see [14](14-implementation-plan.md)), **L** = later (v0.6+). "Mechanism" names the official agent mechanism used.

### 4.1 Session host (M1)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-101 | The daemon MUST detect installed agents by resolving `claude`, `codex`, `agy`, `gemini` (and generic preset names) on the user's `PATH` with `PATHEXT` restricted to `.exe;.cmd;.bat;.com`, plus configured extra paths, and read their versions with `--version`. | `--version` | M |
| FR-102 | The user MUST be able to launch a new session for any detected agent with: cwd, optional display name, optional profile, optional worktree, optional model, optional initial prompt, optional extra args from an allowlist per adapter. | Native CLI flags ([05](05-agent-adapters.md)) | M |
| FR-103 | `.exe` agents MUST be spawned directly; recognised npm `.cmd` shims MUST be launched node-direct (`node.exe <script>`) or as their target `.exe`; other `.cmd`/`.bat` shims MUST be spawned via `%SystemRoot%\System32\cmd.exe /d /v:off /s /c` with the validation rules of [04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch). | npm cmd-shim templates | M |
| FR-104 | Each run MUST be created suspended and placed in its own Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` before it runs ([04 §1.2](04-session-host.md#12-spawn-sequence-normative)); killing a session MUST terminate the whole process tree with no orphans. | Win32 Job Objects | M |
| FR-105 | Input MUST support the full keyboard including Ctrl+C (sent as `0x03`), bracketed paste, IME composition, and resize. | ConPTY | M |
| FR-106 | Each session MUST keep an in-memory scrollback (default 10,000 lines, configurable 1,000 to 100,000) and a VT mirror for reattach. | — | M |
| FR-107 | Sessions MUST be resumable with the agent's native resume (`claude --resume <uuid>`, `codex resume <id>`, `agy --conversation <id>`, `gemini --resume <uuid>`), re-passing all injection flags. | Native resume | M |
| FR-108 | After a daemon restart or reboot, the UI MUST list previous sessions that were live and offer **Resume all** / per-session resume using stored agent session IDs. | Native resume | M |
| FR-109 | The user MUST be able to rename, stop (graceful: Ctrl+C then wait), kill (job terminate), and remove (forget) a session. | — | M |
| FR-110 | Launching MUST NOT pass any flag on the forbidden list ([07 §8](07-approval-inbox.md#8-security-rules)). User-supplied extra args are checked against the same list and rejected. | — | M |
| FR-111 | Closing, crashing or updating the UI MUST NOT stop sessions. | Separate daemon | M |
| FR-112 | A generic agent preset MUST let the user run any command line (e.g. `opencode`, `aider`, `copilot`) in a pane with status from OSC 7501/9/777 and labelled heuristics only. | OSC 7501/9/777 | M |

### 4.2 Monitor dashboard (M2)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-201 | The Fleet grid MUST show every session with: name, agent + version, profile, state chip, state source, time in state, last event summary, cwd (shortened), git branch, worktree flag, quota mini-bar. | All status sources | M |
| FR-202 | States MUST be exactly those of [06](06-state-machine.md): Starting, Working, NeedsYou{permission, question, auth}, Idle, Done, Error, Unknown, Exited. | — | M |
| FR-203 | `Done` MUST mean "finished while you were not looking"; it becomes `Idle` when the user focuses the pane and sends input, or clicks "Mark seen". | Hook `Stop`, OSC 7501 `done` | M |
| FR-204 | Every state chip MUST show its source; hovering MUST show the last 5 state claims with source and time (provenance). | — | M |
| FR-205 | A "Jump to next waiting" command (default **Ctrl+Shift+J**, optional global hotkey) MUST focus the session that has been in `NeedsYou` longest; repeated presses cycle in that order, then through `Error`, then `Done`. | — | M |
| FR-206 | Windows toast notifications MUST fire on entering `NeedsYou`, `Error`, and (configurable, default on) `Done`, rate-limited per session ([09 §9](09-monitor-ui.md#9-windows-toast-notifications)). Toasts MUST NOT contain approve/deny buttons. | WinRT toasts | M |
| FR-207 | The grid MUST support sort (state priority, last activity, name), filter (agent, profile, repo, state), and group by repo. | — | M |
| FR-208 | Branch and dirty count MUST be read with `git` (read-only commands) at most every 5 s per session while visible, and on hook `Stop`/`PostToolUse` events. | git CLI | M |

### 4.3 Event timeline (M3)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-301 | The daemon MUST store a per-session timeline of normalized events: session start/end, prompt submitted, tool requested, approval requested/answered (who, how), tool completed/failed, stop, stop failure, notifications, state transitions with source, quota samples, handoffs. | Hooks, app-server, OSC | M |
| FR-302 | The timeline view MUST be filterable by event kind and searchable by text; it MUST show the raw payload on demand (redacted per [12 §5](12-security-privacy.md#5-handling-the-users-data)). | — | M |
| FR-303 | Prompt text MUST be stored only if `privacy.store_prompts = true` (default **false**; store length and hash only). | — | M |
| FR-304 | Retention MUST follow [10 §5](10-data-model.md#5-retention). | — | M |

### 4.4 Approval inbox (M4)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-401 | The inbox MUST list pending approvals across all sessions, oldest first, with agent, session, tool, full input, cwd, reason, suggestions and age. | Claude `PermissionRequest`; Codex `item/*/requestApproval` | M |
| FR-402 | Each answerable card MUST offer exactly: **Allow once**, **Allow for session** (only where the agent supports a session-scoped grant), **Deny**, **Deny with message** (Claude only), **Answer in pane**. | Same | M |
| FR-403 | Claude approvals MUST be answered via the `PermissionRequest` `http` hook response ([07 §3](07-approval-inbox.md#3-claude-code-flow)). | Claude hooks | M |
| FR-404 | Codex approvals MUST be answered via app-server `item/commandExecution/requestApproval` / `item/fileChange/requestApproval` responses when the session runs in `app_server` mode (default, [05 §3.2](05-agent-adapters.md#32-integration-modes)); in the `tui` fallback they are alert-only. | Codex app-server (per-pane, owned by Switchbay) | M |
| FR-405 | Every answerable approval MUST time out to the agent's native prompt (Claude: sequential-safe hold ≤ 20 s and release on pane focus unless SC-C04 proves concurrency; inbox timeout default 120 s, configurable 15 to 600 s); when no UI is attached the daemon MUST fall back immediately. | Hook "no decision" | M |
| FR-406 | Gemini CLI and Antigravity CLI approvals in native panes MUST be alert-only (Gemini `Notification(ToolPermission)` / title / OSC 9; agy title relay `tool_confirmation_pending` / OSC 7501). | Gemini hooks; agy `title` command | M |
| FR-407 | If the user answers in the pane first, the card MUST resolve as "Answered in pane" and any later inbox click MUST be rejected. | [07 §6](07-approval-inbox.md#6-races) | M |
| FR-408 | Switchbay MUST NOT auto-approve under any configuration. There is no rule engine, no "approve all", no approve from toast. | — | M |

### 4.5 Quota and cost strip (M5)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-501 | The strip MUST show, per (agent, profile): vendor-reported window usage and reset time, session cost where the vendor reports it, and the source + age of each number. | Claude statusline JSON; Codex `account/rateLimits/*`, `thread/tokenUsage/updated`; agy title JSON `quota`, `agy usage --json` | M |
| FR-502 | Where no vendor number exists the strip MUST show `unknown` with the reason ("Gemini CLI shows usage only when its daily limit is reached"). Switchbay MUST NOT estimate cost by re-tokenizing transcripts. | — | M |
| FR-503 | Crossing `quota.warn_percent` (default 80) MUST show a warning; crossing `quota.handoff_percent` (default 95) or a rate-limit stop MUST offer a handoff. | — | M |
| FR-504 | The Claude statusline relay MUST chain the user's own `statusLine` command so its output is unchanged ([11 §2](11-quota-inventory-profiles.md#2-claude-statusline-relay-and-chaining)). | Claude `statusLine` via `--settings` | M |

### 4.6 Handoff management (M6, D6)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-601 | Handoff triggers: manual (button, **Ctrl+Shift+H**), limit hit (Claude `StopFailure.error = rate_limit`, Codex `rateLimitReachedType` set, quota ≥ `handoff_percent`), task finished (`Stop`, offered not forced). | Hooks, app-server, statusline | M |
| FR-602 | The handoff package MUST be `.switchbay/handoffs/<hof_id>/HANDOFF.md` + `meta.json` in the source session's worktree, built from the template in [08 §4](08-handoff.md#4-handoffmd-template-normative) with no Switchbay-generated prose. | Stop payload, git | M |
| FR-603 | "Ask agent to write handoff" MUST send a user-visible, user-editable prompt to the source agent via its input channel; the agent's reply becomes the optional summary section. | PTY bracketed paste / app-server `turn/start` | M |
| FR-604 | The target MUST launch in the same worktree and branch, with its native initial-prompt argument pointing at HANDOFF.md, under the chosen profile. | `claude "<prompt>"`, `codex "<prompt>"`, `agy --settings <S> -i "<prompt>"`, `gemini -i "<prompt>"` | M |
| FR-605 | The source session MUST NOT be killed by a handoff; the user may stop it separately. | — | M |
| FR-606 | The Handoff board MUST list queued, launched, completed, failed and cancelled handoffs with source → target, reason, time, status. | — | M |
| FR-607 | The chain view MUST show the sequence of sessions linked by handoffs (e.g. Claude → Codex → Claude). | — | M |
| FR-608 | "Resume source" MUST resume the source agent's conversation natively in the same worktree, optionally with a return package. | Native resume | M |
| FR-609 | Dirty trees MUST be allowed only after explicit confirmation; Switchbay MUST NOT stash, commit, reset or clean. | — | M |
| FR-610 | Switchbay MUST NOT convert transcripts, share credentials, switch accounts mid-task automatically, or write summaries with a model. | — | M |

### 4.7 Profiles (M7)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-701 | Users MUST be able to create, edit and delete profiles mapping each agent to a config dir. Default profile = agent defaults (no env override). | — | M |
| FR-702 | Launching under a non-default profile MUST set exactly: Claude `CLAUDE_CONFIG_DIR`, Codex `CODEX_HOME`, Gemini `GEMINI_CLI_HOME` + `GEMINI_FORCE_FILE_STORAGE` + `GEMINI_CLI_TRUSTED_FOLDERS_PATH`, and remove inherited credential env vars not set by the profile ([04 §4](04-session-host.md#4-environment-construction)). Antigravity CLI runs only under the default account. | Documented env vars | M |
| FR-703 | Switchbay MUST NOT read, copy or store credentials; each CLI logs in by itself inside the pane, started from a button labelled "Open <CLI> to sign in". | — | M |
| FR-704 | Deleting a profile MUST NOT delete its directories unless the user ticks a separate confirmation showing the path. | — | M |

### 4.8 Worktree launch (M8)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-801 | Launch MUST offer "new worktree": Claude `claude --worktree <name>`; Gemini `gemini --worktree <name>` (or the same layout created with `git worktree add` when the flag is disabled); Codex `app_server` mode: Switchbay runs `git worktree add` under `.switchbay\worktrees\` (`--worktree` cannot be combined with `--remote`), `tui` mode: `codex --worktree`; not offered for Antigravity CLI ([11 §5](11-quota-inventory-profiles.md#5-worktrees)). | Native flags; git | M |
| FR-802 | Launch MUST offer "existing worktree" (any path from `git worktree list --porcelain`), launching the agent with that cwd and no worktree flag. | git | M |
| FR-803 | Switchbay MUST NEVER delete or prune a worktree. It MAY show a read-only "worktree has N uncommitted changes" badge. | — | M |

### 4.9 Read-only inventory (M9)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-901 | Per agent, per profile and per repo, list plugins/extensions, MCP servers, skills, hooks and instruction files. | `claude plugin list --json`, `claude mcp list`, `codex plugin list --json`, `codex mcp list --json`, `agy plugin list --json`, `agy mcp list`, `gemini extensions list`, `gemini mcp list`, `gemini skills list --all`, file scan | M |
| FR-902 | Commands that start or contact MCP servers to health-check them (`claude mcp list`, `gemini mcp list`, `agy mcp list`) MUST run only on explicit user action, with a notice. | — | M |
| FR-903 | Show a "visible to" matrix for skills (`.claude/skills`, `.agents/skills`, `.gemini/skills`). | Documented skill paths | M |
| FR-904 | The inventory MUST be strictly read-only in the MVP: no install, enable, disable or sync buttons. | — | M |
| FR-905 | Files MUST be opened read-only with `FILE_SHARE_READ|FILE_SHARE_WRITE|FILE_SHARE_DELETE`; credential files and Codex `*.sqlite` MUST never be opened. | — | M |
| FR-906 | Each item MUST show which command or file it came from. | — | M |

### 4.10 Zero-footprint self-check (M10)

| ID | Requirement | Mechanism | Pri |
|---|---|---|---|
| FR-1001 | Baseline: hash the watch set ([11 §6](11-quota-inventory-profiles.md#6-zero-footprint-self-check)) per profile. | — | M |
| FR-1002 | Check: rehash; report changed, added, removed files; scan changed files for Switchbay fingerprints. | — | M |
| FR-1003 | Any change containing a Switchbay fingerprint MUST be reported as a **failure** with the file and line. | — | M |
| FR-1004 | The check MUST run automatically after each session run exits when `footprint.auto_check = true` (default true) and show a non-intrusive result. | — | M |

### 4.11 Cross-cutting UI and settings

| ID | Requirement | Pri |
|---|---|---|
| FR-1101 | Global inbox badge, quota strip, and session list visible from every screen. | M |
| FR-1102 | All commands reachable by keyboard; full shortcut list in [09 §8](09-monitor-ui.md#8-keyboard-shortcuts). | M |
| FR-1103 | Light, dark and high-contrast themes; follow Windows theme by default. | M |
| FR-1104 | Settings UI edits `config.toml`; invalid values are rejected with the key name. | M |
| FR-1105 | An **About / Diagnostics** page shows versions, console host, agent capability table (auto-generated from probes and the runtime self-checks of [16](16-runtime-self-checks.md)), daemon status and log path, and offers **Copy diagnostics** (manual crash report). | M |
| FR-1106 | Update check against GitHub Releases (Tauri updater), on by default, can be turned off; nothing else contacts the network. | M |

## 5. Non-functional requirements

Measured on the reference machine: Windows 11 24H2, 4 performance cores, 16 GB RAM, SSD.

| ID | Requirement | Target | How measured |
|---|---|---|---|
| NFR-001 | Daemon idle RAM (no sessions) | ≤ 30 MB private working set | `tests/perf/ram.ps1` |
| NFR-002 | Daemon RAM per session (10k lines scrollback, idle) | ≤ 15 MB incremental | same |
| NFR-003 | UI RAM with 8 visible terminals | ≤ 300 MB total for `Switchbay.exe` + its WebView2 processes | same |
| NFR-004 | Daemon CPU, 8 idle sessions | ≤ 0.5% of one core averaged over 60 s | `typeperf` |
| NFR-005 | Sessions surviving UI exit/crash/update | 100% | e2e test E2E-07 |
| NFR-006 | UI cold start to interactive fleet grid (daemon already running) | ≤ 1.5 s p95 | e2e timing |
| NFR-007 | Daemon cold start to pipe listening | ≤ 300 ms p95 | integration timing |
| NFR-008 | Hook received → UI state chip updated | ≤ 150 ms p95, ≤ 400 ms p99 | integration test with fake agent + UI probe |
| NFR-009 | OSC 7501 byte received → UI chip updated | ≤ 100 ms p95 | same |
| NFR-010 | Keystroke → bytes written to ConPTY | ≤ 10 ms p95 inside the daemon | trace spans |
| NFR-011 | Terminal output throughput | ≥ 20 MB/s sustained per session without dropping bytes; UI may coalesce frames | `cat` of a 200 MB file in a pane |
| NFR-012 | Reattach (10k lines) → pane fully drawn | ≤ 400 ms p95 | e2e |
| NFR-013 | No orphaned processes after kill or daemon exit | 0 | integration test IT-PTY-04 |
| NFR-014 | Daemon crash recovery | UI shows "daemon restarted", previous live sessions offered for native resume within 3 s | e2e E2E-09 |
| NFR-015 | Installer size (NSIS) | ≤ 25 MB | CI artifact check |
| NFR-016 | Zero network traffic except update check | 0 other connections | CI test with a firewall log or `netstat` diff |
| NFR-017 | Accessibility | All interactive elements reachable by keyboard; names exposed via UIA through WebView2; WCAG 2.2 AA contrast | manual audit + axe in e2e |
| NFR-018 | Unicode | Correct rendering of CJK wide chars and emoji (Unicode 11 widths) | golden screenshot tests |
| NFR-019 | Hook relay overhead | `switchbay-hook.exe` process start to exit ≤ 50 ms p95 for non-blocking events | benchmark |
| NFR-020 | SQLite write latency | ≤ 5 ms p95 per event batch; WAL mode | benchmark |
| NFR-021 | Never read credential or token files ([12 §7.1](12-security-privacy.md#71-rules) rule 2); existence checks only | 0 code paths opening a denylisted name | VT-15 static test + inventory unit tests |
| NFR-022 | Profiles set only the documented config-location env vars ([12 §7.1](12-security-privacy.md#71-rules) rule 3) | exact env diff per agent | unit test on `session/env.rs` (VT-15) |
| NFR-023 | Login entry points use the wording "Open <CLI> to sign in"; never "Sign in with <vendor>" | 0 violations | UI string lint in VT-15 |
| NFR-024 | No automatic same-vendor account rotation; every quota-triggered handoff needs a user gesture | 0 code paths | unit tests on handoff triggers |
| NFR-025 | Every approval answer comes from a human click or key press in a focused window | 100% (gesture check) | IT-APR tests, [07 §8](07-approval-inbox.md#8-security-rules) |
| NFR-026 | No vendor logos and no vendor names in product, feature or package names | 0 violations | release checklist review |
| NFR-027 | CI runs vendor CLIs only with `--help`/`--version` on throwaway GitHub-hosted runners and never uploads vendor binaries | workflow lint | review of `nightly-agents.yml` (VT-17) |

## 6. Crash survival matrix

| Failure | Effect on agents | Effect on UI | Recovery |
|---|---|---|---|
| UI crash / close | None | Gone | Reopen; reattach |
| UI update | None | Restarts | Auto-reattach |
| Daemon crash | Agent processes are terminated (Job Object closes; ConPTY gone) | "Daemon restarted" banner | One-click native resume of each previously live session (FR-108) |
| Daemon update | Deferred until no live sessions, or user chooses "restart now" with native resume after | Banner | [02 §5.4](02-architecture.md#54-upgrade-without-killing-sessions) |
| Reboot / logoff | Agents end | — | FR-108 |
| Agent crash | That session → `Exited` (exit code shown) | — | Resume button |

## 7. The zero-footprint guarantee

**Statement (user-facing, normative):** *Switchbay never creates, modifies or deletes any file in your agents' configuration directories or your agents' global or project settings. Everything Switchbay adds to an agent lives in Switchbay's own folder and is passed to the agent only for the session Switchbay launches. Uninstall Switchbay and your agents are exactly as you left them.*

Scope of "agent configuration": `%USERPROFILE%\.claude\` (and any `CLAUDE_CONFIG_DIR`), `%USERPROFILE%\.claude.json`, `%USERPROFILE%\.codex\` (and any `CODEX_HOME`), `%USERPROFILE%\.gemini\` (including Antigravity CLI's `antigravity-cli\` and `config\`, and any `GEMINI_CLI_HOME\.gemini`), `%USERPROFILE%\.agents\`, `C:\ProgramData\gemini-cli\`, `%ProgramData%\OpenAI\Codex\`, and in every repo: `.claude\`, `.codex\`, `.gemini\`, `.agents\`, `.mcp.json`, `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md`, `GEMINI.md`.

Exceptions, each user-initiated and shown before it happens:

1. **Handoff packages** are written to `<worktree>\.switchbay\handoffs\` (Switchbay's own folder inside the repo); **Switchbay-created worktrees** for Codex `app_server` sessions live in `<repo>\.switchbay\worktrees\` and are created only when the user asks for a new worktree. Optionally `/.switchbay/` is appended to `<repo>\.git\info\exclude` (local, never committed) after a one-time prompt ([08 §3](08-handoff.md#3-folder-layout)).
2. **Profile directories** are created empty only when the user creates a profile and confirms the path. The agents then write into them themselves.
3. **Agents' own writes** (transcripts, history, caches, logins, trust decisions the user makes in the TUI, permission rules the user saves from the native dialog) are the agents' behaviour, not Switchbay's. The footprint check classifies them separately.
4. **Allow for session** answers use only `destination: "session"` (in-memory) permission updates; Switchbay never sends a persisting destination ([07 §3.4](07-approval-inbox.md#34-allow-for-session)).
5. **Codex app-server sockets** are created by Codex under `%LOCALAPPDATA%\Switchbay\cx\` (Switchbay's own folder).

How it is enforced: per-launch injection only ([05](05-agent-adapters.md)); a CI test that runs fake agents and asserts no writes outside `<data>` and the temp dir ([13 §6](13-repo-build-release.md#6-testing-strategy)); the runtime footprint check (M10).

## 8. Out of scope

From D7, binding. Anything here is rejected in review.

- Switchbay's own agent, chat UI, model routing, AI summaries, AI auto-approve.
- Orchestration: agent-to-agent prompting, task planners, bots, our own MCP tools for agents.
- Auto-approve of any kind; injecting `--dangerously-skip-permissions` or equivalents.
- Writing to global or project agent configs (any future optional install must be opt-in, shown as a diff, reversible, and done by shelling out to the agent's own command).
- Handling credentials, proxying OAuth, sharing accounts, automatic account failover mid-task.
- Cloud services, accounts, telemetry, analytics, crash auto-upload.
- An IDE: editor, LSP, diff editor with write-back.
- Transcript conversion between agents.
- In the MVP specifically (deferred to v0.6+ per D5): ACP structured mode, WSL sessions, local OTel receiver, guided installs, phone access, macOS and Linux builds. See [15 ADR-011 and ADR-024](15-risks-open-questions.md#4-architecture-decision-records) for why Gemini and Antigravity ACP approvals are deferred.
