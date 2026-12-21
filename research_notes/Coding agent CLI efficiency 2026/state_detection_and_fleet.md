# State detection, hook reliability and multi-session fleet monitoring for coding agents (as of Dec 2026)

Scope note: ~17 tool calls. Mostly official docs plus search-result summaries of GitHub/forum issues; several issue pages were not opened directly (search summaries only) and are flagged. No Reddit/HN threads on complaints were found beyond a cmux HN mention.

## 1. Hook/event systems per tool and known reliability gaps

### Takeaway
Claude Code has by far the richest hook surface (36 events, 14 notification types) but its `Notification(permission_prompt/idle_prompt)` path is the least reliable part (VS Code/Desktop/Windows reports, ~6 s delay, phantom and missed events). Codex `notify` exposes only `agent-turn-complete`; Cursor CLI and OpenCode hooks have documented version/mode-specific gaps; Gemini CLI, Antigravity CLI and Cline have hooks but little reliability data. Robust monitors combine hooks (primary) with a screen/process fallback.

### Cited Findings
**Claude Code**
- 36 hook events including `PermissionRequest`, `PermissionDenied`, `Notification`, `Stop`, `StopFailure` (matcher = error type e.g. `rate_limit`, `billing_error`), `Interrupt` (`user/session/system`), `SubagentStart/Stop`, `SessionStart/End`, `TeammateIdle`. — [Hooks reference](https://code.claude.com/docs/en/hooks)
- Notification types: `permission_prompt, idle_prompt, auth_success, elicitation_dialog, agent_needs_input, agent_completed, quota_auto_resume_*` etc. — [Hooks reference](https://code.claude.com/docs/en/hooks)
- Timeouts: command/http hooks default 600 s; `SessionEnd` hooks share only a 1.5 s budget; stdout must be pure JSON for JSON output; unredirected background processes can delay hook completion up to 10 s. — [Hooks reference](https://code.claude.com/docs/en/hooks)
- Windows: without Git Bash, command hooks run in PowerShell; on PreToolUse/PermissionRequest any exit code other than 0/2 counts as failure and can block the call; `.cmd/.bat` shims can't be spawned in exec form; a command consisting only of quoted strings is printed not run. Fixes: `onFailure: "continue"`, install Git for Windows / `CLAUDE_CODE_GIT_BASH_PATH`, `"shell":"powershell"`. — [Hooks reference](https://code.claude.com/docs/en/hooks)
- Hooks can't write to /dev/tty (mac/Linux); `terminalSequence` output is ignored in `-p` mode, SDK and background hooks; tmux ≥3.3 needs `allow-passthrough on`. — [Hooks reference](https://code.claude.com/docs/en/hooks)
- Reliability reports (search-result summaries; issue pages not opened): `permission_prompt` not firing in 2.1.141 while thinking (2.1.139 fine); not firing in VS Code extension (several issues, some closed); not firing on Windows 11 while Stop works (issue 56936); inconsistent ~25% firing (old issue 9575); phantom `permission_prompt` with no dialog (issue 16102). Docs say permission_prompt fires only after the prompt has waited ~6 s and timing differs by host. — [search summary of issues](https://claudeissues.com/issue/56936-notification-hook-does-not-fire-on-permission-prompts-windows-11), [issue 9575](https://claudeissues.com/issue/9575-bug-notification-hook-only-fires-inconsistently-25-for-permission-prompts), [issue 16102](https://claudeissues.com/issue/16102-bug-notification-hook-receives-phantom-permission-prompt-events-with-no-visible)
- `idle_prompt` fired ~60 s after turn end while background subagents were still running (issue 93672, listed fixed; fix details unverified); Stop fired after each intermediate message in a 3-subagent run (issue 43507, feature request for true "task complete" event); Stop payload includes a `background_tasks` array usable to filter. — [issue 93672](https://claudeissues.com/issue/93672-bug-notification-idle-prompt-fires-while-background-subagents-are-still-running), [issue 43507](https://claudeissues.com/issue/43507-feature-request-hook-event-for-actual-task-completion-not-every-response)
- Hooks fire inside subagents with `agent_id/agent_type` populated, so monitors should filter. — [Agent SDK hooks](https://code.claude.com/docs/en/agent-sdk/hooks)
- Practical workaround reported: use `PreToolUse`/`PermissionRequest` + `Stop` as fallbacks since they fired reliably where Notification did not. — [search summary](https://code.claude.com/docs/en/hooks-guide)

**Codex CLI**
- `notify = [...]` in config.toml: only supported event is `agent-turn-complete`; JSON argument with `type, thread-id, turn-id, cwd, input-messages, last-assistant-message`. — [Codex config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced)
- Separate lifecycle hooks via `hooks.json`/`[hooks]` in config.toml (user and trusted-project layers; project hooks ignored if project untrusted). Event list is on a separate page I did not read. — [Codex config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced)
- `tui.notifications` (in-TUI, filterable incl. `approval-requested`), `tui.notification_method = auto|osc9|bel`, `tui.notification_condition = unfocused|always`; auto uses OSC 9 if supported else BEL. — [Codex config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced)
- App-server (JSON-RPC): `turn/started`, `turn/completed` (final status incl. interrupted, token usage), `item/started|completed`, `item/commandExecution/requestApproval` server request with thread/turn/item IDs. This is the structured route for approval inbox. Details from PR discussion and docs.rs crates, may lag current release. — [Codex App Server docs](https://developers.openai.com/codex/app-server), [PR 7105](https://github.com/openai/codex/pull/7105/files)

**Gemini CLI**
- Hooks enabled by default since v0.26.0; events include BeforeTool (regex matcher), AfterAgent (fires once per agent loop, can retry/halt), AfterModel (every LLM call), Notification (advisory; idle/awaiting input/tool confirmation). — [Gemini hooks reference](https://geminicli.com/docs/hooks/reference/), [Google blog](https://developers.googleblog.com/en/tailor-gemini-cli-to-your-workflow-with-hooks/)
- Conflict: a third-party Rust SDK marks Notification unsupported; Mintlify mirror has mislabelled sections. Treat as unverified. — [docs.rs gemini-cli-sdk](https://docs.rs/crate/gemini-cli-sdk/0.1.0/source/src/hooks.rs)

**Antigravity CLI**
- hooks.json at `.agents/hooks.json` (project) or `~/.gemini/config/hooks.json` (global); `~/.gemini/antigravity-cli/settings.json` hooks NOT loaded. Events: PreToolUse, PostToolUse, PreInvocation, PostInvocation, Stop. 30 s default timeout; execution failures are logged and ignored. — [Antigravity hooks docs](https://antigravity.google/docs/hooks.md)
- Agent-deck treats Antigravity CLI as screen-only (no hook integration). — [agent-deck README](https://raw.githubusercontent.com/asheshgoplani/agent-deck/main/README.md)

**Cursor CLI**
- hooks.json (`version:1`) at `.cursor/hooks.json` or home dir; events incl. beforeShellExecution (JSON `permission` allow/deny), afterShellExecution, afterFileEdit, postToolUse, stop, sessionStart. — [Cursor hooks docs](https://cursor.com/docs/hooks)
- Forum reports: CLI sent only shell hooks (not all events); CLI 2026.11.05 macOS: user-level `~/.cursor/hooks.json` never loaded, project-level works, `stop` didn't fire in `-p` mode; Windows report of user-level hooks not firing interactively. — [forum: not all events](https://forum.cursor.com/t/cursor-cli-doesnt-send-all-events-defined-in-hooks/148316), [forum: 2026.11.05](https://forum.cursor.com/t/cursor-cli-2026-11-05-macos-user-level-cursor-hooks-json-is-never-loaded-project-level-cursor-hooks-json-works/177989)

**OpenCode**
- Events (via plugin `event` catch-all): `session.idle` (reported to fire once per idle transition), `permission.asked` (renamed from `permission.updated` in v1.1.1). One third-party page claims the `permission.ask` hook has been dead since v1.3.0 (issue #47654, unverified); another issue reports named plugin hooks not dispatching bus events. — [v1.1.1 changelog](https://opencode.ai/changelog/v1.1.1.md), [caveman issue 418](https://github.com/JuliusBrussee/caveman/issues/418), [opencode-nudge issue](https://gh.r-mj.com/tbrandenburg/opencode-nudge/issues/4)

**Cline**
- Hooks incl. PreToolUse, TaskComplete (success), TaskCancel. Current docs: Windows hooks run via PowerShell (`PreToolUse.ps1`), toggling not supported on Windows; wrong-platform files silently ignored; launch post (v3.36) said mac/Linux only. — [Cline hooks docs](https://docs.cline.bot/features/hooks), [v3.36 post](https://cline.bot/blog/cline-v3-36-hooks)

### Inferences
- Hook-reliable approach: treat `Stop`/`StopFailure`/`PermissionRequest`/`PreToolUse` as primary Claude signals; treat `Notification` as best-effort; add a watchdog timeout (e.g. mark "possibly stuck" if state=working but no event/transcript growth).
- Hook installation on Windows is a first-class risk (shell choice, exit codes); a monitor should write hook commands as a real `.exe`/`node` exec form or `curl.exe` and set `onFailure: continue` so the monitor can never block the agent.
- Codex needs two channels (notify for done; app-server or TUI OSC for approvals) since `notify` has one event.

### Gaps
- Codex hooks event list (separate page not read); Codex Windows-specific issues not researched.
- Gemini/Antigravity/Cline reliability issues: no data found.
- Whether issue 93672's fix shipped and in which version: unverified.
- OpenCode #47654 not opened.

## 2. Alternative signals (title, OSC, process, transcript, statusline) and accuracy

### Takeaway
No published accuracy/false-positive benchmarks were found for any signal. Evidence is anecdotal: screen-pattern detection works per-agent-version and breaks silently; OSC 9;4/title carry little state for most agents; statusline JSON is cheap, event-driven and carries cost/context/rate-limit data but is not a state signal.

### Cited Findings
- Claude Code statusline: script gets JSON on stdin (`session_id`, `cost.total_cost_usd`, `cost.total_duration_ms`, `exceeds_200k_tokens`, `rate_limits.five_hour/seven_day.used_percentage` + `resets_at`, only for subscribers and only after first API response). Updates are event-driven, debounced 300 ms, in-flight script cancelled on new update; optional `refreshInterval` ≥1 s; triggers can go quiet when main session idle (e.g. waiting on subagents). — [Statusline docs](https://code.claude.com/docs/en/statusline)
- Screen-based detection (herdr): per-agent "screen manifest" rules on the pane buffer — composer glyph (`…` busy vs `>` ready), spinner/animated line; blocked state from approval prompts; checked only against a few versions/sessions; OSC 9 rules added for an agent that never emits them (silent failure); shell mode shows idle though input goes to shell. — [herdr discussion 2018](https://github.com/herdrdev/herdr/discussions/2018)
- Detector in `swimmers` uses OSC 133 when available, regex fallback, and output-silence detection for idle on TUI agents. — [swimmers detector.rs](https://docs.rs/crate/swimmers/0.1.3/source/src/state/detector.rs)
- OSC 9;4 progress used by an extension to mark agent start (indeterminate) / end (clear). — [pi-terminal-signals](https://pi.dev/packages/pi-terminal-signals?page=100) (search summary)
- Codex built-in: OSC 9 or BEL notifications, `unfocused` condition. — [Codex config-advanced](https://learn.chatgpt.com/docs/config-file/config-advanced)
- cmux: notifications from OSC 9/99/777 or `cmux notify` wired to agent hooks; `cmux hooks setup`. — [cmux README](https://github.com/manaflow-ai/cmux)
- agent-deck two-tier: hooks where available (Claude, Codex notify, Gemini, Cursor, Pi, others), screen reading otherwise (OpenCode, Antigravity, Copilot CLI, Crush…); README gives no accuracy numbers and admits weaker accuracy for screen-only. — [agent-deck README](https://raw.githubusercontent.com/asheshgoplani/agent-deck/main/README.md)
- ccmonitor/claudectl: claudectl auto-discovers sessions without hooks (transcript/process based); others use hook-written state files. — [claudectl](https://docs.rs/crate/claudectl/0.19.0/source/README.md), [ccmonitor](https://pkg.go.dev/github.com/martinwickman/ccmonitor)

### Inferences
- Best cost/accuracy combo (my synthesis, not measured): hooks for transitions → transcript file mtime/size (stat only, no parse) as liveness heartbeat → process existence (PID) for crash/"errored" detection → statusline JSON for cost/quota. Screen scraping only for hookless agents, with output-silence + per-version regex.
- stat-based polling of a handful of files at 1–2 s intervals is negligible CPU; avoid full transcript parsing except on transitions.

### Gaps
- No empirical false-positive/accuracy data for any approach.
- Whether Claude Code emits OSC title/9;4 for its spinner: not documented in anything found.
- Windows ConPTY OSC pass-through behaviour not researched.
- Transcript tailing format/latency not researched.

## 3. Existing multi-agent monitors/managers

### Takeaway
Landscape splits into tmux TUIs (agent-deck, agent-manager, ccmux, Agent of Empires, clideck), a macOS-native terminal (cmux), kanban/worktree orchestrators (vibe-kanban, now orphaned), and a small set of Windows-capable hook dashboards. Native-Windows, hook-based, multi-agent tooling is thin.

### Cited Findings
- agent-deck: Go single binary, Bubble Tea TUI + CLI + web UI (127.0.0.1:8420 with token); each agent in own tmux session; states running/waiting/idle/error; conductor reporting to Telegram/Slack/Discord; worktrees, forks, handoff between harnesses; macOS/Linux/WSL only, native Windows unsupported; "research preview". — [agent-deck README](https://raw.githubusercontent.com/asheshgoplani/agent-deck/main/README.md)
- cmux: native Swift/AppKit on libghostty, blue ring + sidebar highlight, notification panel, jump-to-unread, iOS beta; macOS only; peaked #2 on HN; session restore doesn't keep live processes. — [cmux README](https://github.com/manaflow-ai/cmux), [YC launch](https://www.ycombinator.com/launches/PbB-cmux-the-open-source-terminal-built-for-coding-agents)
- Other tmux tools: agent-manager (Claude/Codex/Gemini in persistent tmux sessions), ccmux (discovers agents already in panes), Agent of Empires (TUI + browser dashboard). Self-promotional sources. — [DEV post](https://dev.to/asheshgoplani/how-to-manage-multiple-claude-code-gemini-and-codex-sessions-in-one-terminal-1dci), [ccmux](https://raw.githubusercontent.com/epilande/ccmux/v1.3.2/README.md), [Agent of Empires](https://raw.githubusercontent.com/njbrake/agent-of-empires/main/README.md)
- Vibe Kanban: Bloop shut down 10 Apr 2026, cloud features disabled ~30 days later, repo continues as Apache-2.0 open source (~27.5k stars July 2026); a self-host user reported OAuth already failing. — [vibekanban.com/shutdown](https://vibekanban.com/shutdown), [Nimbalyst](https://nimbalyst.com/blog/vibe-kanban-after-bloop-whats-next/)
- Windows-capable hook dashboards: ittop (Win/mac, localhost HTTP server receiving Notification+Stop hook POSTs; warns Git Bash can break PowerShell variable expansion → use `curl.exe`), cc-director (PowerShell relay, ConPTY, named pipes; installs hooks into global settings), ccboard (TUI+web, Running/WaitingInput/Stopped, Windows best-effort), ccmonitor (Go, jumps to Windows Terminal tab), Agent Recon (Windows dashboard fed by WSL Claude), Claudia (localhost SSE from hooks). — [ittop](https://github.com/pottz91/ittop), [cc-director](https://github.com/gnarr87/cc-director), [ccboard](https://docs.rs/ccboard), [ccmonitor](https://pkg.go.dev/github.com/martinwickman/ccmonitor), [Agent Recon](https://cdn.jsdelivr.net/npm/agent-recon@1.2.1/README.md)
- herdr: screen-manifest based pane monitor with a separate integrations/hooks path. — [herdr](https://github.com/herdrdev/herdr/discussions/2018)
- Duplicate notifications when Claude-compatible hooks run alongside Cursor (Cursor loads Claude hooks via third-party-hooks). — [Cursor forum](https://forum.cursor.com/t/duplicate-notifications-when-using-claude-hooks-alongside-cursor/158420)

### Inferences
- Open niche: Windows-native, agent-agnostic, hook+fallback monitor with an approval inbox; WSL/tmux dependence excludes many Windows users.
- User complaints inferred from issues: missed/duplicate/phantom notifications, hook install breakage, version drift in screen parsers.

### Gaps
- Conductor (conductor.build) features/complaints: not found. 
- Reddit/HN complaint threads: not found (only cmux HN mention). GitHub issues of agent-deck/cmux not read.
- Star counts/maturity for most tools unverified.

## 4. Cost of running many sessions; notification and approval-inbox design

### Takeaway
Little primary data. What exists: hooks/statusline are event-driven (cost ≈ process spawn per event); the main design lessons are dedup, filter subagents, and delay/escalate notifications.

### Cited Findings
- Claude Code hook process spawn per event; 300 ms statusline debounce; `refreshInterval` is opt-in. — [Hooks](https://code.claude.com/docs/en/hooks), [Statusline](https://code.claude.com/docs/en/statusline)
- Codex `notification_condition=unfocused` avoids notifying when terminal is focused. — [Codex config](https://learn.chatgpt.com/docs/config-file/config-advanced)
- Approval-queue pattern: OpenCode `permission.asked` events used to build a mobile approval queue instead of polling. — [codeongrass blog](https://codeongrass.com/blog/opencode-permission-events-mobile-approval-queue/) (vendor blog; not opened)
- Codex app-server requestApproval carries thread/turn/item IDs and command details, enabling a central inbox. — [PR 7105](https://github.com/openai/codex/pull/7105/files)
- cmux unread/jump-to-latest and agent-deck remote messaging (Telegram/Slack) are the fleet-view patterns shipped. — [cmux](https://github.com/manaflow-ai/cmux), [agent-deck](https://raw.githubusercontent.com/asheshgoplani/agent-deck/main/README.md)

### Inferences
- Fleet view needs: per-session state badge, "needs me" queue sorted by wait time, jump-to-terminal, quota/cost rollup (statusline `rate_limits`), dedup across hook sources.

### Gaps
- No measured idle polling cost, no user survey on desired fleet-view features, no published token cost of monitoring (hooks-only monitors cost zero model tokens by design; unmeasured).

## 5. Security and safety lessons

### Takeaway
Auto-approval classifiers are bypassable by prompt injection, and terminal output can deceive users; a monitor that auto-approves or renders agent output must treat it as untrusted.

### Cited Findings
- Claude Code Auto Mode: Rehberger (Embrace The Red) disclosed an RCE chain against Opus 5 in Auto Mode (26 Aug 2026), claimed 60–80% success; Anthropic's system card reports 0% on 129 browser prompt-injection scenarios with Auto Mode — conflicting vendor vs researcher claims. Per CSA, process-kill by the agent was itself gated by the classifier. — [Simon Willison](https://simonwillison.net/2026/Aug/27/breaking-claude-code-opus-5-auto-mode), [CSA note](https://labs.cloudsecurityalliance.org/research/csa-research-note-claude-code-automode-prompt-injection-2026/)
- Trail of Bits (Apr 2025): Claude Code (v0.2.76) did not sanitize ANSI escape sequences in tool output/descriptions, allowing hidden text; fix suggestion: replace ESC (0x1b). — [Trail of Bits](https://blog.trailofbits.com/2025/04/29/deceiving-users-with-ansi-terminal-codes-in-mcp/)
- Trust-dialog issues: CVE-2025-59536 (code injection via startup trust dialog before 1.0.111); 2026 "TrustFall" write-up on auto-approving MCP servers after folder trust. — [Tenable](https://www.tenable.com/cve/CVE-2025-59536), [Dark Reading](https://www.darkreading.com/application-security/trustfall-exposes-claude-code-execution-risk%250A)
- agent-deck web UI/remotes/bot tokens are user's responsibility to secure. — [agent-deck README](https://raw.githubusercontent.com/asheshgoplani/agent-deck/main/README.md)
- Hook config trust: Codex ignores project hooks in untrusted repos; Claude `allowManagedHooksOnly` exists. — [Codex](https://learn.chatgpt.com/docs/config-file/config-advanced), [Hooks](https://code.claude.com/docs/en/hooks)

### Inferences
- A monitor should: never auto-approve by default; strip/escape control sequences from any agent text it displays or forwards to notifications/phones; bind local servers to 127.0.0.1 with tokens; authenticate hook POSTs (a localhost listener can be spoofed by any local process).

### Gaps
- No found incident where escape sequences in output bypassed auto-approval in 2026; secondary outlets disagree on Auto Mode dates; Rehberger success rates are researcher claims, not independently verified.
