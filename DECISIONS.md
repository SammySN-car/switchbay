# Switchbay: project decisions

Status: **decided** (2026-12-08; updated 2026-12-09 after the unknowns research, see `docs/15-risks-open-questions.md` §3). The user delegated every open decision. This file is the source of truth, and it overrides the "Decisions pending" section of `reports/Multi agent connector final brief.md`.

## D1. What it is
**Switchbay is a free, open-source monitor and connector for coding-agent CLIs, built Windows-first.**
1. **Monitor first:** see every running agent (Claude Code, Codex, Antigravity CLI, Gemini CLI and others), what state it's in, what it costs, and what it's waiting for.
2. **Connector:** answer approvals, launch and resume sessions, and **manage handoffs** between agents.

It adds **no agent features of its own**. Every capability comes from each agent's official mechanisms (hooks, Claude's session registry and `claude agents --json`, the Codex app-server, Gemini hooks and window titles, Antigravity CLI's `title` command, OSC 7501, native resume and worktree flags).

## D2. Name: **Switchbay**
- Checked 2026-12-08: npm `switchbay` free; crates.io free (404); winget has no package; GitHub has 4 tiny unrelated repos (max 1★); a quick web/trademark search found no "Switchbay" mark (the closest is SWITCHBASE, a pending Class 9/42 filing for event-planning apps). This is not a legal clearance.
- Rejected: **Plugboard** (crates.io name taken, and `plugboard-dev/plugboard` is an existing framework), Patchbay and Agentbay (taken), and the rest listed in the brief.
- Metaphor: a switch bay, where lines (agents) are monitored and patched through without being altered.
- The project folder was renamed `agent-deck/` → `switchbay/` on 2026-12-08.
- **Repository home:** GitHub organisation `switchbay-app` (the `switchbay` organisation belongs to an unrelated owner). Reserve the crates `switchbay*` and the npm name `switchbay` before announcement; do a manual trademark check (USPTO, WIPO, EUIPO; classes 9 and 42) before publicity (2026-12-09).

## D3. Free forever
- **License: Apache-2.0** (changed from MIT on 2026-12-13 by the maintainer). No paid tier, no "Pro" features, no account, no cloud, no license keys.
- **Telemetry: none.** Not even opt-out telemetry. Crash reports are opt-in and copied manually.
- **Funding:** GitHub Sponsors only, optional, and it never gates features.
- **Signing:** ship unsigned releases with `SHA256SUMS`, GitHub build attestations, the minisign updater signature and the README SmartScreen text. Apply to SignPath Foundation (free code signing for open source) after v0.2 (≥ 2 releases, ≥ 2 independent mentions), meeting its rules (GitHub-hosted runners, no cache in the release workflow, code-signing policy page, MFA, roles). Paid fallbacks (Microsoft Artifact Signing, Certum Open Source) only if SignPath declines. Release order: build exes → sign → `tauri bundle --no-binary-patching` → sign installers → updater `.sig` + `SHA256SUMS`. The uninstaller is fully silent under `/S` (winget). (Updated 2026-12-09, ADR-025.)
- **Distribution:** GitHub Releases, winget and Scoop first; Chocolatey later.
- **Rationale:** competitors' paywalls (Paradev), required accounts (Orca, Warp) and telemetry-on defaults (Herdr) are documented weaknesses, and Herdr moved away from AGPL because companies ban it. MIT removes every adoption blocker.

## D4. Stack
| Layer | Choice | Why |
|---|---|---|
| Session daemon | **Rust**: own `DirectConptyBackend` on the `windows` crate (suspended start → Job Object → resume), `tokio`, local named-pipe IPC. `portable-pty` dropped (no suspended start, no Job Object, no raw command line, injection risk; ADR-018) | Sessions survive UI restarts and updates; low RAM; no orphans; avoids node-pty's Windows leaks and crash on exit |
| Console host | **Bundled OpenConsole** (`conpty.dll` + `OpenConsole.exe` from the MIT NuGet package Microsoft.Windows.Console.ConPTY, pinned) in passthrough mode; inbox conhost as automatic fallback (ADR-019) | Inbox conhost answers or drops terminal queries and drops every OSC sent to the agent, which breaks OSC 7501 handshakes |
| UI | **Rust with Rune** (`app/native`), one binary that draws itself; WebView2 only for the two chat windows (ADR-027, replaces Tauri 2 + xterm.js) | One language and one toolchain, no web view in memory, and the same terminal parser as the daemon |
| Storage | **SQLite** (local, in `%LOCALAPPDATA%\Switchbay`) | Event timeline, handoff history and settings |
| Hook bridge | A tiny bundled plugin dir plus a localhost HTTP endpoint per session | Claude `--plugin-dir` hooks post to the daemon; nothing is written to `~/.claude` |
| Codex | **One `codex app-server` per pane owned by Switchbay** (private unix socket); the pane runs `codex --remote`; Switchbay attaches as a second client over WebSocket (`tokio-tungstenite` via `codex app-server proxy`), with ws-loopback (capability token) and plain TUI (`--no-daemon`, alert-only) as automatic fallbacks. Types generated with `codex app-server generate-json-schema`. No shared-daemon mode (ADR-021, ADR-022) | The official structured channel; approvals answerable |
| Antigravity CLI | Native TUI + per-session `--settings` with an injected `title` command (status, quota, conversation id), OSC 7501 backup; approvals alert-only; ACP later (ADR-023, ADR-024) | Google's successor to Gemini CLI for personal accounts |
| Gemini CLI | Maintenance-only adapter for API-key / Code Assist Standard & Enterprise users: hooks via a per-session system-defaults file (trusted folders), window-title status, OSC 9; alert-only approvals; ACP later | Consumer logins ended 2026-06-18 |
| Platforms | **Windows 11 first**, macOS and Linux after v1.0 | The documented gap is Windows |

Rejected: Electron (RAM use, node-pty issues), native WinUI (locks us to Windows), and forking Windows Terminal or Intelligent Terminal (a head-on fight with Microsoft and a heavy C++ merge burden).

## D5. MVP scope (v0.1 to v0.5): monitor plus handoff in the first release
| # | Feature | Agent mechanism used |
|---|---|---|
| M1 | **Session host:** launch and resume any installed agent in ConPTY panes (npm shims launched node-direct; cmd.exe fallback with strict validation) | `claude -r`, `codex resume`, `agy --conversation`, `gemini -r` |
| M2 | **Monitor dashboard:** a fleet grid of every session with state (Working / Needs you / Idle / Done / Error / **Unknown**), the source of each state, last event, cwd, branch and agent. "Jump to next waiting" hotkey. Windows toast notifications | Hooks, Claude `sessions/<pid>.json` and `claude agents --json`, agy `title` command, Gemini window title, OSC 7501/9, app-server `thread/status/changed` |
| M3 | **Event timeline per session:** prompts submitted, tools requested and approved, stops and errors, stored locally | The same hook and app-server events, written to SQLite |
| M4 | **Approval inbox:** answer permission prompts without switching panes; on timeout, fall back to the native prompt; never auto-approve | Claude `PermissionRequest`; **Codex app-server `item/commandExecution/requestApproval` and `item/fileChange/requestApproval` are answerable in the MVP** (per-pane app-server; first answer wins and `serverRequest/resolved` closes the TUI dialog; alert-only only in the automatic `tui` fallback; updated 2026-12-09, ADR-021). **Antigravity CLI is alert-only** (no hook can answer its prompt; ACP later, ADR-024). **Gemini is alert-only in the MVP** ("Jump to pane"), because its hooks can only observe and ACP mode would replace its native TUI with a chat view, which D7 rules out. Optional Gemini ACP mode comes in v0.6+ (ADR-011, decided 2026-12-09). |
| M5 | **Quota and cost strip:** vendor numbers only, each labelled with its source; "unknown" where none exists | Claude statusline relay (chained with the user's own statusline), Codex app-server `account/rateLimits/*` and `tokenUsage`, Antigravity CLI title JSON `quota` and `agy usage --json`; Gemini CLI: unknown in interactive mode |
| M6 | **Handoff management** (see D6) | Stop payload, git, native CLI prompt args, AGENTS.md |
| M7 | **Per-pane profiles**, for several of the user's own accounts | `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME` (+ `GEMINI_FORCE_FILE_STORAGE`); Antigravity CLI: default account only |
| M8 | **Worktree launch**; never delete a dirty worktree | `claude -w` + `.worktreeinclude`, `gemini -w` (git fallback), Codex: Switchbay-created worktree with `--remote` (`codex --worktree` in `tui` mode); not offered for Antigravity CLI |
| M9 | **Read-only inventory:** the skills, plugins, MCP servers and instruction files each agent sees | `claude plugin list --json`, `claude mcp list`, `codex plugin list`, `codex mcp list`, `agy plugin list --json`, `agy mcp list`, `gemini extensions list`, `gemini mcp list` |
| M10 | **Zero-footprint self-check:** prove a diff of 0 across `~/.claude`, `~/.codex`, `~/.gemini` after any session | Per-launch `--plugin-dir`, `--settings`, `-c` overrides |

Later (v0.6+): ACP structured mode for more agents, an opt-in local OTel receiver, guided plugin and skill installs (shelling out with a diff preview), phone access by linking to the agents' own remote features, and macOS and Linux.

## D6. Handoff management: how it works without adding agent features
1. **Triggers:** manual (a hotkey or button), a "limit hit" event (StopFailure, a rate-limit signal, or the quota strip passing a threshold), or a finished task (Stop).
2. **Handoff package:** `.switchbay/handoffs/<id>/HANDOFF.md` in the worktree. It contains:
   - the source agent's **own** last message (from the Stop payload)
   - optionally, a summary written by the source agent itself, if the user clicks "Ask agent to write handoff". This sends the agent's own prompt; Switchbay generates no text.
   - `git status`, a diff stat, the branch and commit
   - the source session ID, so you can resume back
   - links to AGENTS.md and the task notes
3. **Launch the target:** the chosen agent starts in the **same worktree and branch**, with its native initial-prompt argument pointing at HANDOFF.md, under the chosen per-pane profile.
4. **Handoff board:** queue and history of handoffs (source → target, reason, time, status), one-click "resume source", and the chain view (Claude → Codex → Claude).
5. **Never:** convert transcripts, share credentials, auto-switch accounts mid-task, or write summaries with our own model.

## D7. Explicitly out of scope
- Our own agent, chat UI, model routing or AI summaries.
- Orchestration (agent-to-agent prompting, task planners, bots).
- Auto-approve, and injecting `--dangerously-skip-permissions`.
- Writing to global agent configs (any optional install is opt-in, shown as a diff, and reversible).
- Handling credentials, proxying OAuth, or sharing accounts (each CLI logs itself in).
- Cloud services, accounts or telemetry.
- An IDE (no editor, no LSP).

## D8. Biggest risks we accept and track
- The Codex app-server is labelled experimental. Pin the version (0.174.0), generate types per release, run a nightly drift probe, and fall back automatically to the plain TUI plus OSC.
- Vendor terms: we only launch the user's own, unmodified CLI with documented flags, never read credentials, never rotate accounts, and require a human for every approval (normative rules in `docs/12-security-privacy.md` §7).
- Herdr or Microsoft could copy features. Our edges are zero footprint, honest Unknown status, Windows-first, and being free and Apache-2.0 licensed.
- **Resolved (2026-12-09):** the three week-1 questions are answered: a second app-server client can answer Codex approvals (per-pane server, ADR-021); `GEMINI_CLI_HOME` isolates the Gemini login file (with `GEMINI_FORCE_FILE_STORAGE` for keychain items); npm `.cmd` shims launch correctly (node-direct, ADR-020). Every remaining machine- or version-dependent behaviour has a runtime self-check with an automatic fallback (`docs/16-runtime-self-checks.md`) and a regression test (`docs/14-implementation-plan.md` §2).
