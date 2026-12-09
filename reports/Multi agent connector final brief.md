# Connect every coding agent, own none of them

**The product should be a Windows-native, open-source "connector deck".** It runs each coding agent's real TUI in a ConPTY pane and learns everything else through that agent's own official mechanisms: Claude Code hooks and `claude agents --json`, the Codex app-server, Gemini hooks and `--acp`, OSC 7501, and vendor telemetry. It writes nothing to the user's agent configs. This is now buildable because all three major CLIs expose official control points. A Claude `PermissionRequest` hook can *answer* a permission prompt. The Codex TUI is itself a client of a JSON-RPC app-server that sends approval requests. Claude Code and Codex both emit the OSC 7501 status protocol to any terminal that answers its feature query. The competitive opening is real but narrow. **Herdr** (Apache-2.0, ~54.8k stars, YC-backed, native Windows for "most core workflows") is the main threat, not Microsoft. **Microsoft Intelligent Terminal** already ships native agent tabs, OSC 7501 and an ACP pane on Windows. Every serious competitor still gets "which agent needs me?" wrong in public, and most of them get status by writing hooks into the user's global `~/.claude` or `~/.codex` config, which users resent and which competitors cannot undo without re-architecting. The recommended MVP has five parts: native session hosting; status that names its source and admits "Unknown"; a Claude-first approval inbox; a read-only "what can each agent see" inventory; and a cross-vendor quota strip built from vendor telemetry. It runs on a separate Rust session daemon, so sessions survive UI restarts and updates. Three decisions remain open: the name (the "Agent Deck" name collides with asheshgoplani/agent-deck), the shell stack (Tauri 2 recommended over Electron), and MVP scope sign-off.

**Date:** 2026-12-08. **Versions checked locally:** Claude Code 2.1.339, codex-cli 0.174.0, gemini 0.55.1. Only `--help` commands were run; no agent sessions were started. **Markers:** "(unverified)" means no primary source confirmed it. "(inferred)" means reasoning from cited facts. "(secondary)" means non-primary sources. **R/C** means GitHub reactions/comments and **NP** means closed "not planned"; both come from `gh api` on 2026-12-08, as do all repo metrics. This brief supersedes the three earlier documents listed in the [document map](#document-map). Where they disagree, it follows the later verification passes ([reconciliation log](#reconciliation-log-what-changed-from-the-earlier-documents)).

---

## The connector principle turns "no agent features" into an acceptance test

The product's defining constraint is that it **adds no agent functionality of its own**. It launches, observes and coordinates agents only through mechanisms each vendor documents, and it builds on shared standards (ACP, MCP, AGENTS.md, Agent Skills). That constraint is also the commercial wedge, because the most resented competitor behaviour is exactly what the principle forbids: silently editing global agent config, injecting bypass flags, adding orchestration bots, and estimating costs by re-tokenizing transcripts. The rule for every feature is simple: **if you can't name the agent's official mechanism that a feature calls, the feature is out of scope.**

| The connector DOES | The connector DOES NOT |
|---|---|
| Launch the user's installed `claude`, `codex`, `gemini` and others with their own flags, profiles and resume IDs | Ship its own model loop, prompts, agents, bots or MCP tools for agents to call |
| Inject *per-session* observation through official extension points: a Claude plugin via `--plugin-dir`, `--settings` JSON, OTel env vars, Codex `-c` overrides and `--remote`, ACP | Edit `~/.claude/settings.json`, `~/.codex/config.toml` or `~/.gemini/settings.json` silently, or install global hooks |
| Answer approvals through the agent's own API (`PermissionRequest` hook, app-server `requestApproval`, ACP `session/request_permission`) | Inject `--dangerously-skip-permissions` or auto-approve by default |
| Display skills, plugins, MCP servers, CLAUDE.md/AGENTS.md/GEMINI.md and settings layers, read through official commands | Define its own skill, plugin or rules format |
| Install or sync by *shelling out* to the agent's own command (`claude plugin install`, `codex plugin add`, `gemini extensions install`, `npx skills`) | Copy files into agent config directories itself |
| Show cost and quota from vendor telemetry (statusline JSON, OTel, `thread/tokenUsage/updated`, `result` stats) | Treat transcript re-tokenizing as the primary cost source |
| Hand off between agents through files the agents already read (AGENTS.md, a handoff markdown, a git branch) plus each agent's native resume | Build a shared memory, chat layer or transcript converter |
| Use agent-provided worktree features (`claude -w`, `codex --worktree`, `gemini -w`, `.worktreeinclude`, Claude's WorktreeCreate hook) | Invent its own worktree layout where an agent has one |

## Each major agent now exposes an official control point

### Claude Code has the richest surface, and hooks can answer prompts

Claude Code supports three observation channels, so a connector can get accurate state without parsing the screen. First, **hooks**: 35 events, with handlers of type `command`, `http`, `mcp_tool`, `prompt` or `agent`. The `PermissionRequest` hook fires when a permission dialog would appear and can return `hookSpecificOutput.decision.behavior` = allow or deny, plus `updatedInput`, `updatedPermissions` (including session-scoped rules), `message` and `interrupt` ([hooks](https://code.claude.com/docs/en/hooks.md)). If the hook returns no decision, the native prompt shows as usual. That makes it the basis of a remote approval inbox that degrades safely. Second, **`claude agents --json`**, which the docs call "the supported way to read session state from outside Claude Code". It covers interactive *and* background sessions and reports `state` (working/blocked/done/failed/stopped), `status` (busy/waiting/idle) and `waitingFor` ([agent view](https://code.claude.com/docs/en/agent-view.md)). Third, **OSC 7501**: Claude Code 2.1.295+ reports working/waiting/done whenever the terminal advertises support ([terminal-config](https://code.claude.com/docs/en/terminal-config.md)).

Hooks can be injected without touching user files. A connector can ship a plugin containing `hooks/hooks.json` with `http` hooks to `127.0.0.1` and load it **per launch** with `--plugin-dir`, or pass `--settings '<json>'`. Plugin hooks merge with the user's own hooks ([hooks](https://code.claude.com/docs/en/hooks.md)).

Several constraints shape the design. `--bare` and `--safe-mode` disable hooks. `--mcp-config`, `--plugin-dir`, `--settings` and `--add-dir` are **not restored on resume** and must be passed again ([sessions](https://code.claude.com/docs/en/sessions.md)). The `idle_prompt` notification fires about 60 s after a finished turn and must not be read as "needs input" (Intelligent Terminal's false-state bug [#1425](https://github.com/microsoft/intelligent-terminal/issues/1425)). Only one `statusLine` exists per settings scope, so a connector must **chain** the user's existing statusline command rather than replace it ([statusline](https://code.claude.com/docs/en/statusline.md)).

Cost and quota come from vendor numbers. The statusline JSON carries `cost.total_cost_usd`, `context_window.*` and `rate_limits.five_hour/seven_day/spend_limit` ([statusline](https://code.claude.com/docs/en/statusline.md)). OTel, enabled per session through env vars, emits `claude_code.cost.usage` and `claude_code.token.usage` ([monitoring](https://code.claude.com/docs/en/monitoring-usage.md)).

Customizations can be listed through official commands: `claude plugin list --json`, `claude plugin details` (which includes projected token cost), `claude mcp list` (with health checks), skills directories, and CLAUDE.md files. **AGENTS.md is read natively since v2.1.277** when no CLAUDE.md exists ([memory](https://code.claude.com/docs/en/memory.md)).

Transcripts at `~/.claude/projects/<encoded-cwd>/<id>.jsonl` are explicitly "internal ... changes between versions", and `~/.claude/jobs` is "not a stable interface" ([sessions](https://code.claude.com/docs/en/sessions.md), [agent view](https://code.claude.com/docs/en/agent-view.md)). Treat both as display-only.

On Windows, `claude.exe` is native and Authenticode-signed. Git for Windows is optional: Claude uses the Bash tool if Git Bash is present and the PowerShell tool otherwise. Hooks accept `"shell": "powershell"`. Sandboxing requires WSL2 ([setup](https://code.claude.com/docs/en/setup.md)). Native Windows support for agent view is only partly confirmed. The CLI runs and lists its background-agent options, and the docs mention Windows only in troubleshooting (`taskkill`), but launching the view itself has not been tested **(unverified)**.

### Codex is now an app-server client, and approvals travel over JSON-RPC

The 0.174 Codex TUI connects by default to a **shared background app-server daemon**. The TUI help lists `--no-daemon` ("Run without the shared background server") and `--remote <ws://|unix://PATH>` ("Connect the TUI to a remote app server endpoint"). The daemon is managed with `codex app-server daemon start|stop|version` (local help).

The app-server speaks JSON-RPC over stdio, a unix socket or ws; the ws transport is "experimental and unsupported". It is "the interface Codex uses to power rich clients, such as the Codex VS Code extension" ([app-server](https://learn.chatgpt.com/docs/app-server)). Its protocol includes **server→client approvals** (`item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval`, `item/tool/requestUserInput`, `mcpServer/elicitation/request`, then `serverRequest/resolved`). It also emits status and usage notifications (`thread/status/changed`, `thread/tokenUsage/updated`, `account/rateLimits/updated`) and offers discovery methods (`skills/list`, `plugin/list`, `hooks/list`, `mcpServerStatus/list`, `config/read`) ([protocol source](https://github.com/openai/codex/tree/main/codex-rs/app-server-protocol)). Version-matched TypeScript types come from `codex app-server generate-ts`.

**`codex mcp-server` has been removed** ([mcp-server](https://learn.chatgpt.com/docs/mcp-server.md)), and the official ACP adapter has moved to `agentclientprotocol/codex-acp`, which is "built on the new Codex App Server" ([zed codex-acp](https://github.com/zed-industries/codex-acp)).

Codex hooks include a **`PermissionRequest` hook with Claude's output shape** ("any deny wins"). Non-managed hooks must be trusted by the user through `/hooks`, and that trust is bound to the hook's hash ([hooks](https://learn.chatgpt.com/docs/hooks)). So a connector-installed hook needs one consent step. That is good for trust but adds friction.

The legacy `notify` handles only `agent-turn-complete` and "will soon be deprecated in favor of our new hooks implementation" ([#19921](https://github.com/openai/codex/issues/19921)). For terminal-level signals, `[tui] notifications = ["approval-requested", ...]` with `notification_method = "osc9"` can be set per launch with `-c` ([config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md)). The TUI has emitted OSC 7501 since 0.163 ([IT program-status.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/program-status.md)).

On Windows, the recommended sandbox is `windows.sandbox = "mxc"` (Win11 24H2 26100.9278+, no admin) ([windows-sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox.md)). An npm install produces a `%APPDATA%\npm\codex.cmd` shim. Rollouts are migrating to thread history, and the `*.sqlite` state files must never be opened directly.

A key mechanism is **unproven**. Can a second client attach to the shared daemon and answer approvals for a thread the user drives in the TUI? Nobody has tested this; it needs a spike.

### Gemini CLI can signal approval but not answer it outside ACP

Gemini CLI 0.55.1 has hooks (BeforeTool, AfterTool, BeforeAgent, AfterAgent, SessionStart/End, PreCompress, and others). Its `Notification` hook fires with `notification_type: "ToolPermission"` but is **observability only**: no hook can grant a confirmation, and only `command` handlers are supported ([hooks reference](https://geminicli.com/docs/hooks/reference/)). The only official way to answer remotely is **ACP** through `gemini --acp` (`session/request_permission`). In a native PTY pane, the inbox can alert the user and jump to the pane, nothing more.

Terminal notifications use `general.enableNotifications` plus `notificationMethod osc9|osc777|bell` ([configuration](https://geminicli.com/docs/reference/configuration)). Headless `-o stream-json` ends with a `result` event that carries per-model token stats ([headless](https://geminicli.com/docs/cli/headless)). Skills live in `~/.gemini/skills` or `~/.agents/skills`, and `.agents` wins ([skills](https://geminicli.com/docs/cli/skills)). `gemini hooks migrate` imports Claude Code hooks. Whether `gemini --acp` loads extensions, GEMINI.md and skills the same way interactive mode does is **(inferred yes; unverified)**.

### Other agents mostly reach the connector through ACP

| Agent | Launch / observe | Approvals | Customization | ACP |
|---|---|---|---|---|
| OpenCode (MIT, 231,807★) | `opencode serve` HTTP API, "experimental" ([server](https://opencode.ai/docs/server/)) | `POST /api/session/{id}/permission/{requestID}/reply` | plugins ([docs](https://opencode.ai/docs/plugins/)); AGENTS.md | native `opencode acp` |
| GitHub Copilot CLI | `copilot -p`; hooks in `.github/hooks/*.json` and `~/.copilot/hooks/*.json` ([reference](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-hooks-reference)) | preToolUse allow/deny/modify **(partly verified, search snippets)** | skills, MCP, AGENTS.md | native `copilot --acp --stdio` |
| Amp | `amp -x --stream-json`; schema implied Claude-compatible ([docs](https://ampcode.com/docs/cli/streaming-json)) | none found | AGENTS.md | not listed |
| Aider (last push 2026-05-22) | `--message`; notification command **(not re-verified)** | in-TUI only | `.aider.conf.yml`, AGENTS.md | not listed |
| Grok Build (ex-Cursor) | `grok agent stdio` | via ACP | `.cursor/` | native |
| Qwen Code ([repo](https://github.com/QwenLM/qwen-code)) | Gemini CLI fork | via ACP | QWEN.md **(unverified)** | setup guide |

### Shared standards are converging, but ACP cannot be the only channel

**ACP** is at schema v1.36.1 (stable) and v2.0.0-beta.5, with SDKs in TS, Rust, Python, Kotlin and Java ([repo](https://github.com/agentclientprotocol/agent-client-protocol)). About 30 agents support it, natively or through adapters ([agents](https://agentclientprotocol.com/overview/agents)). It is the only *cross-agent* approval protocol, and it carries `available_commands_update` (agent slash commands) and `usage_update`.

ACP has two problems as the sole channel. First, it replaces the native TUI with the host's chat UI. TUI-only features such as `/login`, the `/plugin` UI, agent view and the statusline are lost or need adapter shims ([claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp), [headless](https://code.claude.com/docs/en/headless.md)). Second, for Claude it runs through the Agent SDK, and Anthropic says it "does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK" ([SDK overview](https://code.claude.com/docs/en/agent-sdk/overview.md)).

The other standards are converging. **AGENTS.md** is stewarded by the Agentic AI Foundation and read by Codex, Gemini (via `context.fileName`), OpenCode, Copilot, Amp, Aider and now Claude ([agents.md](https://agents.md/)). **Agent Skills** is an open standard ([agentskills.io](https://agentskills.io/)), but the folders split by vendor: `.agents/skills` reaches Codex and Gemini, while Claude needs `.claude/skills` ([Codex skills](https://learn.chatgpt.com/docs/build-skills.md)). **Hooks** have no formal standard, but they are converging on Claude's shape. Codex reuses the `PermissionRequest` output and exports `CLAUDE_PLUGIN_ROOT` "for compatibility", Gemini ships `hooks migrate`, and Copilot accepts PascalCase names. **OSC 7501** (revision 0.4, 2026-10-10) is feature-detected with `ESC]7501;?ST`, and that query must be answered *before* the DA1 reply ([spec](https://www.superlogical.com/rex/docs/build/program-status)).

| Criterion | Raw PTY + screen parsing | PTY + hooks/OSC/native APIs (**sidecar**) | ACP only |
|---|---|---|---|
| Native TUI, slash commands, skills, plugins, statusline | ✅ | ✅ | ⚠️ host chat UI; TUI-only commands lost |
| Loads user's config | ✅ | ✅ | ✅ mostly (SDK default `settingSources` = user+project+local, [SDK features](https://code.claude.com/docs/en/agent-sdk/claude-code-features.md)) |
| State accuracy | ❌ fragile | ✅ Claude, Codex; Gemini approvals observe-only | ✅ explicit |
| Remote approval | ❌ keystroke injection | ✅ Claude hook, Codex app-server/hook; ⚠️ Gemini alert only | ✅ all ACP agents |
| Auth / ToS | ✅ user runs own CLI | ✅ same | ⚠️ Claude path = Agent SDK terms |
| Quota | normal | normal | possibly higher burn for `sdk-cli` ([#97074](https://github.com/anthropics/claude-code/issues/97074), user report, unverified by Anthropic) |

**Decision: a three-tier hybrid per session.** The **native tier** is the default: the real TUI in ConPTY. Its status sources, in priority order, are hooks and native APIs, then OSC 7501, then OSC 9/777, then a debounced screen heuristic labelled "inferred", and the UI always shows which source produced the state. The **approval tier** routes each prompt through the strongest official channel the session has: Claude's `PermissionRequest` http hook, which falls back to the native prompt on timeout; Codex's app-server `requestApproval` (a spike item) or its trusted `PermissionRequest` hook; and for Gemini, an alert plus jump-to-pane. The **structured tier** is opt-in ACP through the official or registry adapters, for agents without hooks, for headless work, and for users who prefer a chat view. It is clearly labelled, and for Claude it defaults to API-key auth as Anthropic's SDK terms require.

## Twenty-plus competitors, and none answers "which agent needs me?" honestly

### The category churns fast, and Windows remains its weakest platform

The market has consolidated and broken up within a year. **Conductor** was acquired by Meta on 2026-11-04 and its cloud shut down on 2026-11-20. The Mac app gets fixes only until about early 2027 ([TechCrunch](https://techcrunch.com/2026/11/04/meta-acquires-ai-coding-startup-conductor/); timeline consistent across secondary sources such as [freewares.org](https://freewares.org/news/meta-buys-conductor-cloud-shutdown-november-20) and [tech-insider](https://tech-insider.org/conductor-cloud-read-only-nov-13-meta-msl-migration-2026/)). **Vibe Kanban**'s company shut down, and the project has been community-maintained and local-only since April 2026 ([shutdown](https://www.vibekanban.com/blog/shutdown)). **Crystal** was deprecated in favour of **Nimbalyst** ([README](https://github.com/stravu/crystal)). Several tools were renamed: Superset became **Paradev**, Mux became **Xum** after a trademark complaint, and Auto-Claude became **Aperant**. **Cursor** became **Grok Build** under SpaceX/xAI on 2026-11-30 ((secondary) [The New Stack](https://thenewstack.io/spacex-cursor-grok-build/)). Grok Build keeps Anthropic and Google models ([Cursor models page](https://cursor.com/help/models-and-usage/available-models)), but whether it keeps OpenAI models is contested across sources.

The commercial leaders (Orca, Paradev, Nimbalyst, Emdash, Pane) are Electron apps with convergent features: a worktree per task, sidebar status, diff review with line comments sent back to the agent, and a mobile companion.

Windows is the weakest platform. Many tools are WSL-only: Claude Squad (its binary fails on the first `n new`, [#275](https://github.com/smtg-ai/claude-squad/issues/275)), dmux, tmux-ide, dux, workmux, Toad, and asheshgoplani/agent-deck ([#277](https://github.com/asheshgoplani/agent-deck/issues/277)). Others don't run on Windows at all: cmux ([#1012](https://github.com/manaflow-ai/cmux/issues/1012), 53/20), Paradev ("Windows: not yet available", [#3207](https://github.com/ParadevAI/Paradev/issues/3207)), Conductor and Sculptor. Native apps carry a long tail of Windows bugs: `.cmd` shims failing under node-pty ([Emdash #1703](https://github.com/generalaction/emdash/issues/1703)), orphaned child processes without Job Objects ([Pane #1958](https://github.com/greenfield-inc/Pane/issues/1958)), DA1/DA2 replies leaking into prompts ([agent-deck #2356](https://github.com/asheshgoplani/agent-deck/issues/2356)), the cmd.exe 8,191-character limit ([Maestro #1971](https://github.com/RunMaestro/Maestro/issues/1971)), and unsigned binaries flagged by antivirus ([Nimbalyst #888](https://github.com/nimbalyst/nimbalyst/issues/888)). **Warp does run on Windows** ([Warp blog](https://www.warp.dev/blog/launching-warp-on-windows)), but third-party agents are second-class there. Third-party sessions don't appear in its Agent Management Panel, and notifications are unsupported for Gemini CLI, Amp, Droid and others ([docs](https://docs.warp.dev/agent-platform/cli-agents/overview)).

### Herdr and Microsoft define the threat; built-ins cover one vendor each

| Product | Integration style | Native TUI? | State source | Remote approvals | Own agent layer? | Windows |
|---|---|---|---|---|---|---|
| **Herdr** (Apache-2.0, 54,812★; app 4,014★) | Owns terminals; background server; SSH multi-machine ([repo](https://github.com/herdrdev/herdr)) | ✅ | Screen "detection manifests" + agent self-reports (`pane.report_agent`), OSC 7501, OSC 7577 resume ([agents](https://herdr.dev/docs/agents/)) | ? | Yes: agents "spawn panes, prompt each other"; plugins | Native for "most core workflows"; unsigned; partial IME ([Windows page](https://herdr.dev/docs/windows-beta/)) |
| **Microsoft Intelligent Terminal** (MIT, 2,337★, v0.3.3301.0 on 2026-12-01) | Windows Terminal fork; ACP Agent Pane + native agent profiles in ConPTY ([repo](https://github.com/microsoft/intelligent-terminal), [agent-profiles.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/agent-profiles.md)) | ✅ (profiles) | Global hooks (`wt-agent-hooks@wt-local`), OSC 7501, file-watcher | ACP pane only; none found for native tabs **(unverified)** | Partly (`/fix`, BYOK, delegation) | Native; Store and winget |
| **openwong2kim/wmux** (MIT, 474★, v4.18.0) | Electron + daemon that "owns every terminal" ([repo](https://github.com/openwong2kim/wmux)) | ✅ | Hooks (Claude and Codex full) | ✅ iOS app | Yes: bots, MCP browser, A2A | Windows-first; SignPath *test* cert only |
| **amirlehmam/wmux** (MIT, 475★, v2.72.0) | Electron + node-pty ([repo](https://github.com/amirlehmam/wmux)) | ✅ | Claude hooks (incl. WSL) | Phone console | Some | Windows-first; unsigned |
| **Orca** (MIT, ~166k★, 471 contributors) | Electron, 30+ agents, orchestrator ([repo](https://github.com/stablyai/orca)) | ✅ | Global hooks | Mobile | Yes: orchestrator, chat | Native, SignPath-signed |
| **CodeShellManager** (MIT, 27★) | WPF + xterm.js + bundled ConPTY: "The real CLI, nothing lost" ([repo](https://github.com/umage-ai/CodeShellManager)) | ✅ | Waiting/approval dot; no working/idle (#154) | ❌ | **No: purest connector found** | Native; agents die with the window (#149) |
| **Termexo** (MIT, 125★) | Tauri 2; MCP lets an AI drive terminals ([repo](https://github.com/gemron/Termexo)) | ✅ | HUD | Phone relay | Yes | Native; SignPath pending |
| **magent** (AGPL-3.0, PyPI 3.24.1) | Tiles Windows Terminal windows; never owns the terminal ([PyPI](https://pypi.org/project/magent-multi-ai-agents-manager/)) | ✅ | Hook-written records | ❌ | No | Native |
| **Paradev** (MIT + paid Pro, 17,289★) | Electron; published per-agent support table ([docs](https://docs.paradev.com/supported-agents)) | ✅ | Hooks | Chat approve | Partly | ❌ |
| **asheshgoplani/agent-deck** (MIT, 1,375★) | Go + tmux TUI ([repo](https://github.com/asheshgoplani/agent-deck)) | ✅ | Hooks (Codex via `notify`) | Quick-approve (active window only, [#1369](https://github.com/asheshgoplani/agent-deck/issues/1369)) | Partly | WSL only |
| **Zed / JetBrains** | ACP clients using claude-agent-acp and codex-acp ([clients](https://agentclientprotocol.com/overview/clients)) | ❌ own panel | ACP | ✅ | Editor UI | Native |
| **Built-ins:** Claude agent view and Desktop, Codex app, VS Code Agents window | Single vendor ([agent view](https://code.claude.com/docs/en/agent-view.md), [Codex Windows app](https://learn.chatgpt.com/docs/windows/windows-app), [VS Code](https://code.visualstudio.com/docs/copilot/agents/overview)) | ✅ / GUI | Native | Native | n/a | Native |

**Herdr is the main threat.** It has the same "runs what you already run" pitch ("herdr doesn't wrap or replace them; it owns their terminals"), plus momentum: an HN launch at 404 points, YC backing ([HN 49201003](https://news.ycombinator.com/item?id=49201003)) and a native GPU app ([HN 50298436](https://news.ycombinator.com/item?id=50298436)). It integrates 18 agents and is permissively licensed after relicensing from AGPL, because companies' open-source policies "reject AGPL outright" ([#1340](https://github.com/herdrdev/herdr/issues/1340), 29/39). No Herdr pricing page or paid tier was found; future enterprise plans are **(unverified)**.

**Intelligent Terminal** has Microsoft's brand and Store distribution, and it already keeps native TUIs. But its traction is small: its top issue has 7 reactions. Its globally installed hooks break agents outside the terminal ([#1453](https://github.com/microsoft/intelligent-terminal/issues/1453), [#1448](https://github.com/microsoft/intelligent-terminal/issues/1448)) and produce false states ([#1425](https://github.com/microsoft/intelligent-terminal/issues/1425), [#1466](https://github.com/microsoft/intelligent-terminal/issues/1466)).

### Weaknesses to exploit cluster around status, config pollution and Windows

| Competitor | Weaknesses to exploit (evidence) |
|---|---|
| Herdr | Status errors: latches ([#198](https://github.com/herdrdev/herdr/issues/198), 0/23), Claude always idle ([#1630](https://github.com/herdrdev/herdr/issues/1630)), permission shown idle ([#3871](https://github.com/herdrdev/herdr/issues/3871)), AskUserQuestion shown idle ([#4573](https://github.com/herdrdev/herdr/issues/4573)), Copilot idle during work ([#5799](https://github.com/herdrdev/herdr/issues/5799)), "complete" while Claude waits **NP** ([#1217](https://github.com/herdrdev/herdr/issues/1217)), Codex reports to stale panes ([#4814](https://github.com/herdrdev/herdr/issues/4814)). **Global config writes**, with the Codex `config.toml` change surviving uninstall ([integrations](https://herdr.dev/docs/integrations/)); a user left because of "errors/warnings in ordinary terminal sessions" ([HN 49203412](https://news.ycombinator.com/item?id=49203412)). Windows: unsigned, `irm \| iex` with Bypass, console flashing **NP** ([#1480](https://github.com/herdrdev/herdr/issues/1480)), multi-line paste into Claude ([#4251](https://github.com/herdrdev/herdr/issues/4251)), no uninstall ([app #464](https://github.com/herdrdev/herdr-app/issues/464)), no winget ([app #128](https://github.com/herdrdev/herdr-app/issues/128)). CPU burn ([#4506](https://github.com/herdrdev/herdr/issues/4506)); session loss across reboot ([app #406](https://github.com/herdrdev/herdr-app/issues/406), 41/11; [#429](https://github.com/herdrdev/herdr-app/issues/429) **NP**); telemetry on by default and post-YC trust worries ([HN 49201599](https://news.ycombinator.com/item?id=49201599)); worktree placeholders **NP** ([#261](https://github.com/herdrdev/herdr/issues/261)); steep learning curve ([HN 50301261](https://news.ycombinator.com/item?id=50301261)); scope drift into orchestration |
| Intelligent Terminal | Global hooks break other harnesses ([#1453](https://github.com/microsoft/intelligent-terminal/issues/1453), [#1448](https://github.com/microsoft/intelligent-terminal/issues/1448), [#1406](https://github.com/microsoft/intelligent-terminal/issues/1406), [#1369](https://github.com/microsoft/intelligent-terminal/issues/1369)); false "Waiting for input" ([#1425](https://github.com/microsoft/intelligent-terminal/issues/1425), [#1466](https://github.com/microsoft/intelligent-terminal/issues/1466)); custom ACP agents missing ([#1472](https://github.com/microsoft/intelligent-terminal/issues/1472)); Copilot default and GitHub login friction ([#215](https://github.com/microsoft/intelligent-terminal/issues/215)); no SSH ([#333](https://github.com/microsoft/intelligent-terminal/issues/333)); "sloppification" perception ([#210](https://github.com/microsoft/intelligent-terminal/issues/210) **NP**); no worktrees, no cross-agent cost view, no unified inventory |
| openwong2kim/wmux | Roster disagrees with panes ([#935](https://github.com/openwong2kim/wmux/issues/935)); upgrades break restore ([#537](https://github.com/openwong2kim/wmux/issues/537), [#502](https://github.com/openwong2kim/wmux/issues/502)); pwsh integration clobbers `$?` ([#1267](https://github.com/openwong2kim/wmux/issues/1267)); bare ESC ignored **NP** ([#1930](https://github.com/openwong2kim/wmux/issues/1930)); scope sprawl and red nightlies ([#2450](https://github.com/openwong2kim/wmux/issues/2450)) |
| amirlehmam/wmux | Renderer reaches 6.2 GB ([#421](https://github.com/amirlehmam/wmux/issues/421)); 251 orphaned MCP processes ([#139](https://github.com/amirlehmam/wmux/issues/139)); `conpty.node` crashes ([#150](https://github.com/amirlehmam/wmux/issues/150)); status inconsistency ([#151](https://github.com/amirlehmam/wmux/issues/151)); busy `git diff` polling ([#141](https://github.com/amirlehmam/wmux/issues/141)) |
| Orca | Writes 11 hook entries without asking ([#15496](https://github.com/stablyai/orca/issues/15496)); hooks add ~100K tokens per session **NP** ([#20845](https://github.com/stablyai/orca/issues/20845)); no per-project accounts ([#23227](https://github.com/stablyai/orca/issues/23227) 49/13, [#11557](https://github.com/stablyai/orca/issues/11557), [#30567](https://github.com/stablyai/orca/issues/30567) **NP**); no custom agents ([#2284](https://github.com/stablyai/orca/issues/2284) 40/39); single window ([#6074](https://github.com/stablyai/orca/issues/6074) 131/51); performance ([#43246](https://github.com/stablyai/orca/issues/43246)); update kills PTYs ([#8261](https://github.com/stablyai/orca/issues/8261)); AMSI blocks ([#43335](https://github.com/stablyai/orca/issues/43335)) |
| cmux | macOS only ([#330](https://github.com/manaflow-ai/cmux/issues/330) 221/62, [#1012](https://github.com/manaflow-ai/cmux/issues/1012)); flaky status ([#1027](https://github.com/manaflow-ai/cmux/issues/1027) 45/9); forced bypass permissions ([#3547](https://github.com/manaflow-ai/cmux/issues/3547)); "Founder's Edition" **NP** ([#542](https://github.com/manaflow-ai/cmux/issues/542)) |
| Paradev | No Windows ([#499](https://github.com/ParadevAI/Paradev/issues/499), [#3207](https://github.com/ParadevAI/Paradev/issues/3207), [#5209](https://github.com/ParadevAI/Paradev/issues/5209)); login required ([#2685](https://github.com/ParadevAI/Paradev/issues/2685)); hardcoded bypass ([#2419](https://github.com/ParadevAI/Paradev/issues/2419)); multi-repo **NP** ([#2364](https://github.com/ParadevAI/Paradev/issues/2364)); 7 of 22 agents lack needs-input ([table](https://docs.paradev.com/supported-agents)) |
| Claude Squad (AGPL, 8,947★) | Abandonment ([#214](https://github.com/smtg-ai/claude-squad/issues/214), [#250](https://github.com/smtg-ai/claude-squad/issues/250)); tmux scraping errors ([#216](https://github.com/smtg-ai/claude-squad/issues/216)); spawns with no MCP **NP** ([#143](https://github.com/smtg-ai/claude-squad/issues/143)); no Windows |
| asheshgoplani/agent-deck | Input regressions ([#539](https://github.com/asheshgoplani/agent-deck/issues/539), [#544](https://github.com/asheshgoplani/agent-deck/issues/544)); watchdog kills sessions ([#3098](https://github.com/asheshgoplani/agent-deck/issues/3098)); `claude -p "."` wastes tokens **NP** ([#64](https://github.com/asheshgoplani/agent-deck/issues/64)); cross-agent events **NP** ([#6](https://github.com/asheshgoplani/agent-deck/issues/6)) |
| Pane (AGPL-3.0 + 7(b)) | False "finished" ([#1028](https://github.com/greenfield-inc/Pane/issues/1028)); common MCP/skills layer **NP**: "settings nightmare" ([#152](https://github.com/greenfield-inc/Pane/issues/152)); `pane.json` runs code **NP** ([#376](https://github.com/greenfield-inc/Pane/issues/376)) |
| Nimbalyst, Vibe Kanban, Warp, ccmanager | Token-greedy ([Nimbalyst #889](https://github.com/nimbalyst/nimbalyst/issues/889)); ignores user MCP **NP** ([#43](https://github.com/nimbalyst/nimbalyst/issues/43)); "Bring back old UI" **NP** ([VK #2687](https://github.com/BloopAI/vibe-kanban/issues/2687)); forced login ([VK #2952](https://github.com/BloopAI/vibe-kanban/issues/2952), [Warp #900](https://github.com/warpdotdev/warp/issues/900) 506/199); Shift+Enter breaks Claude ([Warp #6401](https://github.com/warpdotdev/warp/issues/6401)); idle while busy ([ccmanager #227](https://github.com/kbwo/ccmanager/issues/227)) |
| Built-ins | Claude agent view: stale ConPTY width ([#80123](https://github.com/anthropics/claude-code/issues/80123)), `/model` mutates global settings ([#66402](https://github.com/anthropics/claude-code/issues/66402)), AI row summaries billed to the user ([docs](https://code.claude.com/docs/en/agent-view.md)). Claude Desktop orphan lock ([#42776](https://github.com/anthropics/claude-code/issues/42776), 97/208). Codex app on Windows: freezes ([#20214](https://github.com/openai/codex/issues/20214), 87/114), `.cmd` EINVAL ([#40752](https://github.com/openai/codex/issues/40752)), Store-only installer ([#13993](https://github.com/openai/codex/issues/13993)). VS Code: no generic ACP ([#265496](https://github.com/microsoft/vscode/issues/265496), 348/49), Claude billed to Copilot quota ([#314952](https://github.com/microsoft/vscode/issues/314952)). All single-vendor |

Nineteen themes were scored on failure breadth, demand, connector fit, effort and defensibility. Three stand out on defensibility. **Global config pollution** (T2) scores high because IT and Herdr are built around global installs. **Customization visibility** (T11) scores high because nobody offers it and it is cross-vendor by nature. **Cross-agent cost and quota** (T12) is high demand ([Claude #16157](https://github.com/anthropics/claude-code/issues/16157) 728/1,505, [Codex #28879](https://github.com/openai/codex/issues/28879) 557/211, [HN 47586176](https://news.ycombinator.com/item?id=47586176) 331 points). Microsoft will not build a Claude-quota board. Windows support alone (T4) scores low on defensibility against Microsoft.

### Strengths to borrow, filtered by license

Ideas are free to borrow from any project, but code can only come from permissive licenses. Herdr (Apache-2.0), IT, both wmux projects, Orca, ccmanager, Paradev, Nimbalyst and CodeShellManager (MIT) can be reused with attribution. Claude Squad, Pane, Warp, cmux, Maestro, Toad and magent (AGPL or GPL) can inspire ideas only. WaitAgent has **no LICENSE file**, so its code is all rights reserved.

| Rank | Strength | Who | Connector implementation |
|---|---|---|---|
| 1 | Strict four-state model (Working/Blocked/Done/Idle, where "Done" means finished while you looked away) | Herdr ([agents](https://herdr.dev/docs/agents/)), Claude agent view, wmux Fleet | Official signals; state names follow Claude agent view's taxonomy; add an explicit **Unknown** |
| 2 | Terminals that outlive the window and updates | Herdr core, openwong2kim/wmux daemon, Claude supervisor | Separate session daemon; each agent's own resume |
| 3 | Native agent profiles: the real TUI, not a wrapper | IT (`agentProfile.resumeArguments`, `.cmd` via `cmd.exe` with AutoRun disabled), CodeShellManager | Launch official CLIs in ConPTY |
| 4 | Jump to the next agent that needs you | wmux (Ctrl+Shift+B); requested in Orca [#12577](https://github.com/stablyai/orca/issues/12577) | Driven by state |
| 5 | Published per-agent capability table | Paradev, Herdr, Warp | Auto-generated from capability probes |
| 6 | Quota cards for multiple logins | Paradev ([compare](https://paradev.com/compare/track-claude-code-and-codex-usage)), Orca ([#6892](https://github.com/stablyai/orca/issues/6892)) | Vendor telemetry plus per-pane profiles |
| 7 | Line comments on diffs, sent back to the agent | Orca, Paradev, Claude Desktop, Vibe Kanban | Bracketed paste, Codex `turn/start` or ACP `session/prompt` |
| 8 | Notify CLI for users' own hooks | cmux (`cmux notify`, [HN 47080908](https://news.ycombinator.com/item?id=47080908)) | Ship a `notify` CLI; never install it into agents |
| 9 | Per-agent detectors with golden tests | ccmanager ([stateDetector](https://github.com/kbwo/ccmanager/tree/main/src/services/stateDetector)) | Fallback layer only (MIT) |
| 10 | Signed Store/winget distribution | IT | Distribution |
| 11 | Workspace manifest in the repo; close-to-tray keeps sessions | wmux ([#442](https://github.com/amirlehmam/wmux/issues/442)) | Ours |
| 12 | Plugin-based Claude integration | Warp ([docs](https://docs.warp.dev/agent-platform/cli-agents/claude-code.md)) | Per-launch `--plugin-dir`, never global |

### Community demand confirms four unserved cross-vendor jobs

Primary evidence comes from GitHub, HN and DEV; Reddit was unreachable directly. Four jobs are unserved across vendors.

1. **Handing a task between Claude and Codex when limits hit.** About eight DEV how-to posts describe this workflow, for example [4-command worktree handoff](https://dev.to/gabrielanhaia/claude-code-hit-its-usage-limit-mid-task-hand-the-same-worktree-to-codex-in-4-commands-3b5) and [dotbabel /handoff](https://dev.to/kaiohenricunha/dotclaude-handoff-portable-context-across-claude-code-codex-copilot-cli-and-gemini-cli-3733). On HN, [Ctx](https://news.ycombinator.com/item?id=47836740) (72) and [Skillsync](https://news.ycombinator.com/item?id=49743049) (68) drew interest, and one commenter warns that full transcript switching "is going to burn subscription limits" ([HN 47854602](https://news.ycombinator.com/item?id=47854602)).
2. **One place for usage and limits.** The evidence is the issues and HN thread cited for T12 above.
3. **Several accounts side by side.** [Claude #18435](https://github.com/anthropics/claude-code/issues/18435) has 1,554/276 and [#36151](https://github.com/anthropics/claude-code/issues/36151) has 1,096.
4. **One view of MCP, skills and plugins.** DEV posts such as [config paths across 15 agents](https://dev.to/qingsongcui/every-mcp-skills-rules-config-path-across-15-ai-coding-agents-2026-verified-reference-1c0p) show the need, AGENTS.md support drew 6,696 reactions ([#6235](https://github.com/anthropics/claude-code/issues/6235)), and Pane closed the request NP ([#152](https://github.com/greenfield-inc/Pane/issues/152)).

Reddit was reached only through secondary write-ups, so those findings are **corroboration, not primary evidence**. They report context-switching between agents as "brutal" ([gijs.substack](https://gijs.substack.com/p/running-multiple-ai-agents-in-parallel)), and limits that hit hard when agents run in parallel, because Pro and Max limits are shared across Claude and Claude Code ([Anthropic support](https://support.anthropic.com/en/articles/11145838), [MindStudio](https://www.mindstudio.ai/blog/claude-code-agent-teams-parallel-collaboration)). They also show Windows confusion between native and WSL setups ([DEV](https://dev.to/aicoding-guide/claude-code-on-windows-native-or-wsl-and-what-trips-people-up-3em3), [Eggie](https://eggie.io/guides/claude-code-codex-windows), [MCP.Directory](https://mcp.directory/blog/claude-code-mcp-on-windows-native-wsl-2026-complete-fix-guide)). Anthropic has said that selling or sharing login credentials violates its policy ([Yahoo Tech](https://tech.yahoo.com/ai/articles/anthropic-were-glad-claude-code-164658123.html)), so multi-account support must cover only the user's *own* accounts.

Prior art for account switching exists. [cc-switch](https://github.com/farion1231/cc-switch) (MIT, 159,913★) edits configs. [kaitranntt/ccs](https://github.com/kaitranntt/ccs) (2,913★) routes OAuth through a proxy, which is **learn-only** and may raise ToS questions. [RJain12/code-switcher](https://github.com/RJain12/code-switcher) (1★) validates the per-account config-dir idea.

## Twelve wedges collapse into one product thesis

| Rank | Wedge | Connector mechanism | Pitch |
|---|---|---|---|
| 1 | **Honest attention status** (Working / Needs you / Done / Idle / **Unknown**) + jump-to-next | Per-session Claude hooks + `claude agents --json`; Codex app-server or hooks; Gemini hooks; ACP; then OSC 7501, OSC 9/777, and a labelled screen fallback; golden tests per agent version | "Know which agent needs you, and when we don't know, we say so." |
| 2 | **Zero-footprint integration** | `--plugin-dir` / `--settings` per launch, Codex `-c` and `--remote`, env vars; hooks no-op unless a connector env var is set; a "config diff = 0" self-check | "Uninstall us and your agents are exactly as you left them." |
| 3 | **Windows-native done right** | Bundled ConPTY, `.cmd` via `cmd.exe /d /v:off /c`, Job Objects, win32-input-mode, WSL distro panes, signed winget/MSIX | "Built on Windows, for Windows: signed, no WSL needed, WSL welcome." |
| 4 | **Per-pane account/profile** | `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, Gemini equivalent **(env var unverified)**; each CLI does its own login; no proxy, no credential handling | "Work and personal Claude, two Codex plans: each pane its own profile." |
| 5 | **Cross-vendor quota board** | Claude statusline `rate_limits`/`cost` + OTel; Codex `account/rateLimits/read`, `thread/tokenUsage/updated`; Gemini `result` stats + OTel; sources labelled | "Every plan's 5-hour and weekly window in one strip, from the agents' own numbers." |
| 6 | **Approval inbox, safe by default** | Claude `PermissionRequest` (timeout falls back to the native prompt); Codex `requestApproval`; ACP `session/request_permission`; Gemini alert and jump | "Answer every agent's prompt from one list, without ever turning permissions off." |
| 7 | **"What can each agent see?" inventory** | `claude plugin list --json`, `claude mcp list`; Codex `skills/list`, `plugin/list`, `hooks/list`, `mcpServerStatus/list`; `gemini extensions list`, `gemini mcp list`; file scan; no writes | "Every skill, MCP server, plugin and hook each agent loads here, side by side." |
| 8 | **File-based handoff** | `HANDOFF.md` from the Stop payload or git diff; branch; target CLI launched with its initial-prompt argument; AGENTS.md | "Out of Claude quota? Hand the branch to Codex with one key." |
| 9 | **Durable sessions** | Separate daemon; `claude --resume`, `codex resume`, OSC 7577 after reboot | "Close it, update it, crash it: your agents keep running." |
| 10 | **Local-first trust package** | Product policy: no account, telemetry off, permissive license, no paid core | "No login. No telemetry. MIT." |
| 11 | **Bring-any-agent presets** with a published capability table | Any command line; optional ACP; capability probes (`ESC]7501;?ST`) | "If it runs in a terminal, it runs here, and we tell you how well." |
| 12 | **Multi-repo workspaces** | Workspace grouping; Claude `--add-dir` | "One workspace, many repos, every agent." |

**Thesis: borrow Herdr's state model and durable core, IT's native profiles, and Paradev's honesty and quota cards, then exploit everyone's global-config pollution, false status, single-vendor views, login walls and weak Windows support.** The core loop the user gets has five steps. See who needs you. Answer without switching. Watch quota across plans and accounts. When one plan runs out, hand the branch to another agent. Throughout, the deck never touches your agent configs and never dies on update. No competitor delivers steps three to five across vendors, and none offers step five's guarantee.

**Positioning:** for developers who run several coding-agent CLIs on Windows, [Product] is the connector deck. It shows which agent needs you and what each one costs and can see, and it lets you hand work between agents, all through each agent's own official mechanisms. Unlike Intelligent Terminal and Herdr, it never writes to your global agent configs, and it says "unknown" instead of guessing. Unlike the built-ins, it is vendor-neutral. Unlike Orca, Paradev and Warp, it needs no account, has no paid core and adds no agent of its own.

**Out of scope, because each conflicts with the connector principle:**

- Automatic account failover mid-task. The alternative is a "limit hit" notice plus handoff, or a relaunch under another profile.
- Agent-to-agent prompting, bots and orchestrators.
- Transcript conversion between agents.
- Our own chat pane or summary model.
- AI auto-approve.
- LSP or an embedded editor.
- Our own MCP tools for agents.
- BYOK or local-model routing.
- Writing shared skills or MCP config. The inventory is read-only in v1; a later opt-in "apply" can shell out to each agent's own CLI and show an explicit diff.

## Reuse the ecosystem instead of rebuilding it

| Need | Reuse (embed or depend) | Integrate (interoperate) | Learn only |
|---|---|---|---|
| ACP | `@agentclientprotocol/sdk` (npm 2.13.2) or Rust `agent-client-protocol`; [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) (Apache-2.0, 2,846★, Windows binaries, spawned as a subprocess; mind Anthropic SDK terms); [acp-tck](https://github.com/agentclientprotocol/acp-tck) in CI | [codex-acp](https://github.com/agentclientprotocol/codex-acp) (license NOASSERTION: review before bundling); [ACP registry](https://github.com/agentclientprotocol/registry) for discovery; [acpx](https://github.com/openclaw/acpx) (MIT, 3,517★) | [Toad](https://github.com/batrachianai/toad) (AGPL) |
| Codex app-server | Types generated from the *installed* `codex app-server generate-ts` | [@pushary/codex-app-server](https://www.npmjs.com/package/@pushary/codex-app-server) ("Partner approvals for live Codex app-server sessions") validates the inbox idea | jamestut/codex-multiplexer; [openai/codex-plugin-cc](https://github.com/openai/codex-plugin-cc) (35,801★) shows vendors bridging each other through plugins |
| Claude hooks | `cc-hooks-ts` (npm, versioned with Claude Code) for payload types | n/a | [disler/claude-code-hooks-multi-agent-observability](https://github.com/disler/claude-code-hooks-multi-agent-observability) (no license); IT `wt-agent-hooks` (anti-patterns) |
| Status | Implement OSC 7501/9/777 in the emulator; [ccmanager](https://github.com/kbwo/ccmanager) MIT detectors as fallback | [herdr](https://github.com/herdrdev/herdr) report protocol (`pane.report_agent`) as an optional compatibility target ([add herdr support](https://herdr.dev/docs/add-herdr-support/)) | n/a |
| Cost / sessions | n/a | [ccusage](https://github.com/ccusage/ccusage) (MIT, 19,785★), [agentsview](https://github.com/kenn-io/agentsview) (MIT, 6,656★), [splitrail](https://github.com/Piebald-AI/splitrail) (MIT); "open in" links for deep history | Claude-Code-Usage-Monitor, [claude-code-log](https://github.com/daaain/claude-code-log), agent-sessions, zoetrope |
| Statusline | Chain, don't replace: [ccstatusline](https://github.com/sirmalloc/ccstatusline) (MIT, 13,757★), CCometixLine | n/a | n/a |
| Skills / plugins | Shell out to [`npx skills`](https://github.com/vercel-labs/skills) (MIT, 42,819★) and each agent's plugin CLI; browse [claude-plugins-official](https://github.com/anthropics/claude-plugins-official) | [cc-switch](https://github.com/farion1231/cc-switch): coexist, detect its managed files, never fight its writes | oliwier-xiao/agent-skills-manager (the exact "unified inventory" idea, 10★), skiller |
| Discovery | n/a | [awesome-claude-code](https://github.com/hesreallyhim/awesome-claude-code) (59,651★), [awesome-agent-skills](https://github.com/VoltAgent/awesome-agent-skills), [awesome-codex-skills](https://github.com/composio-community/awesome-codex-skills), [awesome-codex-plugins](https://github.com/hashgraph-online/awesome-codex-plugins) | n/a |

## The MVP: a Rust daemon, native TUIs, and nothing written to agent configs

The MVP covers wedges 1–7 for Claude first, with Codex and Gemini at status level. Every feature names the mechanism it uses. Compared with the earlier connector report, this list adds **per-pane profiles** and the **zero-footprint self-check**, because the opportunity analysis ranks them high-demand and low-effort.

| # | MVP feature (v0.1–0.3) | Mechanisms |
|---|---|---|
| M1 | **Native session host:** launch any installed agent in ConPTY with correct shim handling; per-session cwd, profile and model flags; resume button | `claude -r <id>`, `codex resume <id>`, `gemini -r`; `.exe` direct, `.cmd` via `cmd.exe /d /v:off /c` |
| M2 | **Status with provenance, explicit Unknown, jump-to-next** | Per-launch `--plugin-dir` plugin with `http` hooks (`PermissionRequest`, `Notification` excluding `idle_prompt`, `Stop`, `StopFailure`, `SessionStart/End`); `claude agents --json`; OSC 7501 (answer `?` before DA1); Codex OSC 7501 + `-c tui.notifications=[...] -c tui.notification_method=osc9`; Gemini Notification hook / OSC 9 |
| M3 | **Approval inbox (Claude first):** tool, input, suggested rules; Allow once / Allow for session / Deny with message; timeout falls back to native prompt | `PermissionRequest` → `decision.behavior`, `updatedPermissions` (`destination: session`), `message` |
| M4 | **Zero-footprint guarantee:** env-guarded hooks, precise matchers, "config diff = 0" self-check over `~/.claude`, `~/.codex`, `~/.gemini` | `--plugin-dir`, `--settings <file>`, `-c` overrides, env |
| M5 | **Read-only customization inventory** with a skill "visible to" matrix | `claude plugin list --json`, `claude plugin details`, `claude mcp list`; `codex plugin list`, `codex mcp list`, `~/.agents/skills`; `gemini extensions list`, `gemini mcp list`; file scan |
| M6 | **Cost and quota strip** from vendor numbers, sources labelled | Chained Claude statusline relay; Codex `turn.completed.usage` / app-server `tokenUsage`; Gemini `result` stats |
| M7 | **Per-pane profile** | `CLAUDE_CONFIG_DIR`, `CODEX_HOME` per pane; Gemini **(verify env var)** |
| M8 | **Worktree launch**; never delete a dirty worktree | `claude -w` + `.worktreeinclude`, `codex --worktree`, `gemini -w` |
| M9 | **Daemon/UI split** so sessions survive UI restarts and updates | Own ConPTY daemon; optional `claude --bg` + `claude attach`; Codex app-server daemon |
| M10 | **Signed distribution** | winget/Chocolatey immediately; SignPath Foundation application filed on day one |

| # | Next (v0.4–1.0) | Mechanisms |
|---|---|---|
| N1 | Codex inbox and structured status via the app-server, or `PermissionRequest` with guided trust | `requestApproval`, `thread/status/changed`, `hooks/list` |
| N2 | ACP structured mode for registry agents; slash palette; usage into the cost view | ACP SDK, claude-agent-acp, codex-acp, `gemini --acp`, `opencode acp`, `copilot --acp` |
| N3 | ~~File-based handoff~~: **moved into the MVP as M6 (handoff management); see DECISIONS.md D6** | Stop payload, git, target CLI, AGENTS.md |
| N4 | Guided install/sync by shelling out, with explicit diffs | `claude plugin install`, `codex plugin add`, `gemini extensions install`, `npx skills add` |
| N5 | Opt-in local OTLP receiver | `CLAUDE_CODE_ENABLE_TELEMETRY` + OTLP env; Codex `-c otel.*` |
| N6 | WSL sessions with in-distro discovery and hooks | `wsl.exe -d <d> -- claude plugin list --json` |
| N7 | Remote/phone via the agents' own features | `claude --remote-control`, `codex remote-control` |
| N8 | Herdr report-protocol compatibility (optional) | `pane.report_agent` (license and terms to verify) |
| N9 | Multi-repo workspaces; line comments on diffs sent to the agent | `--add-dir`; bracketed paste / `turn/start` / `session/prompt` |

```
UI process (Tauri 2 + xterm.js WebGL)  <-- named pipe (user-SID ACL + random token) -->
Session daemon (Rust; per-user, no admin)
  ├─ ConPTY host (bundled current conpty.dll/OpenConsole.exe) + Job Object per session (KILL_ON_JOB_CLOSE)
  ├─ VT mirror per session (alacritty_terminal / vt100) → reattach + snapshots
  ├─ OSC router: 7501 (answer "?" before DA1), 9, 777, 133, titles
  ├─ Hook receiver: 127.0.0.1 HTTP (random port + per-session token in env); command-hook shim for Codex/Gemini
  ├─ Agent adapters: Claude (agents --json poller, statusline relay), Codex (app-server JSON-RPC), ACP client, Gemini (hooks/OSC)
  ├─ Inventory service: official list commands; read-only watches of config dirs
  └─ Optional OTLP receiver (localhost)
```

The engineering rules follow from bugs competitors have already hit:

- **Ship a current ConPTY** rather than relying on the inbox copy. CodeShellManager bundles one "so terminal replies reach your programs intact" ([README](https://github.com/umage-ai/CodeShellManager)).
- **Put each session in its own Job Object** and close the pseudoconsole explicitly. This avoids node-pty's leak and kill problems ([#965](https://github.com/microsoft/node-pty/issues/965), [#1025](https://github.com/microsoft/node-pty/issues/1025), [#437](https://github.com/microsoft/node-pty/issues/437), [#1007](https://github.com/microsoft/node-pty/issues/1007)).
- **Deliver Ctrl+C as `\x03`** into the ConPTY input.
- **Keep long arguments out of argv** because of the 8,191-character cmd.exe limit. Write settings JSON to a temp file and pass `--settings <file>`.
- **Run exactly one component that answers terminal queries.**
- **Have updates restart the UI first** and restart the daemon only when no session is live (lesson from [Orca #8261](https://github.com/stablyai/orca/issues/8261)).
- **Prefer official commands to file parsing.** Open any file read-only with full share flags, never open `~/.codex/*.sqlite` or credential files, use `USERPROFILE` when `HOME` is unset, and handle 8.3 short paths.
- **Apply for SignPath Foundation signing early** ([signpath.org](https://signpath.org/)). openwong2kim/wmux and Termexo are still waiting. Ship via winget and Chocolatey meanwhile, because package managers avoid the SmartScreen prompt, and watch for Smart App Control blocks.

## Risks concentrate in churn, vendor terms, and competitors' next release

| Risk | Evidence | Mitigation |
|---|---|---|
| **Codex churn** | App-server "[experimental]"; ws "experimental and unsupported"; `codex mcp-server` removed; `notify` to be deprecated ([#19921](https://github.com/openai/codex/issues/19921)); rollouts migrating | Generate types from the installed binary; feature-detect methods; keep OSC 7501 and hook fallbacks |
| **Claude churn** | Transcript format "internal"; `~/.claude/jobs` "not a stable interface"; 2.1.3xx release cadence | Only documented interfaces (hooks, `agents --json`, statusline, `plugin list --json`, stream-json `capabilities`) |
| **ACP churn** | v2 beta; adapters ship daily (claude-agent-acp needs Claude ≥ 2.1.328) | Pin adapter versions; acp-tck in CI |
| **Claude ToS** | No claude.ai login or rate limits for third-party products built on the Agent SDK; no "Claude Code" branding ([overview](https://code.claude.com/docs/en/agent-sdk/overview.md)) | Native PTY runs the user's own `claude` (inferred: nothing is "offered"); ACP/SDK mode defaults to API key; integration named "Claude" |
| **Codex terms** | "Enterprise integrations should contact OpenAI to be added to a known clients list"; set `clientInfo.name` ([app-server](https://learn.chatgpt.com/docs/app-server)); [Sign in with ChatGPT](https://learn.chatgpt.com/docs/sign-in-with-chatgpt.md) is a separate program | Spawn the user's own `codex`; honest `clientInfo`; ask OpenAI before public launch |
| **Account ToS** | Credential sharing prohibited ([Yahoo Tech](https://tech.yahoo.com/ai/articles/anthropic-were-glad-claude-code-164658123.html)); whether mid-task account swapping conflicts with vendor terms is **(unverified)** | User's own accounts only, via config-dir env vars; no proxy; no failover |
| **Hook side effects** | IT #1453/#1448/#1425/#1466; Orca #15496/#20845 | Per-launch injection only; env-guarded no-op; precise matchers; self-check |
| **Competition** | Herdr (YC, ~55k★, native Windows for core workflows) could fix status and stop writing global config; IT could add an inbox and worktrees | Speed on wedges 1, 2, 5 and 7; pure-connector stance as a moat; optional Herdr protocol interop |
| **Licensing** | Pane, Toad, opcode, magent, Claude Squad AGPL; WaitAgent no license; codex-acp NOASSERTION; node-pty "Other" (MIT-style) | MIT or Apache-2.0 for us; adapters spawned, not vendored |
| **Quota** | `-p` / SDK may burn more quota ([#97074](https://github.com/anthropics/claude-code/issues/97074), user report) | Interactive PTY by default for subscription users |
| **Signing lead time** | SignPath queues; Smart App Control blocks unsigned binaries | Early application; package managers first |

## Open questions

| # | Question | Why it matters |
|---|---|---|
| 1 | Can a second client attach to the Codex shared daemon and answer `requestApproval` for a TUI-driven thread (`--remote`, `thread/loaded/list`, `app-server proxy`)? | Decides whether the Codex inbox needs the trusted hook instead |
| 2 | Does Anthropic consider launching the user's own `claude` in a PTY with a `--plugin-dir` hook plugin compliant? Is Zed's and JetBrains' subscription use of claude-agent-acp "previously approved"? | Claude ToS boundary |
| 3 | Does Claude emit OSC 7501 `blocked:kind=permission` and `msg`? IT notes the release notes "do not establish `msg`, blocking kinds or all five states". Gemini support unknown | Zero-install status depth |
| 4 | Is `claude agents --json` and the supervisor fully supported on native Windows? (The CLI runs; the view itself is untested) | M2 and M9 on Windows |
| 5 | What is the maximum `timeout` for a `PermissionRequest` http hook that waits on a human? | Inbox UX |
| 6 | Does `gemini --acp` load extensions, GEMINI.md and skills the same way interactive mode does? | ACP tier fidelity |
| 7 | Copilot CLI hook payloads, and whether `preToolUse` can *approve* (partly verified) | Copilot inbox |
| 8 | Herdr's Windows maturity, and the license and terms of its report protocol | N8 |
| 9 | ACP Rust crate versioning (crates.io 5.7.0 vs GitHub "Rust Crate v1.23.1") | Dependency choice |
| 10 | SignPath Foundation eligibility and queue time (terms page not read) | Distribution plan |
| 11 | Gemini CLI env var for a per-pane config dir | M7 for Gemini |
| 12 | Does ccmanager run on native Windows via its Node bin (untested)? Is portable-pty affected by [wezterm#4206](https://github.com/wezterm/wezterm/issues/4206)? | Fallback detectors; PTY layer |
| 13 | Herdr's future paid plans; Orca pricing (no official page found) | Positioning |

## Decisions pending

> **Resolved on 2026-12-08: see [`DECISIONS.md`](../DECISIONS.md), which overrides this section.** Summary:
> - **Name:** **Switchbay** (npm, crates.io and winget free; Plugboard was rejected because its crates.io name is taken).
> - **Model:** free forever, MIT, no account, no telemetry, optional GitHub Sponsors.
> - **Product:** **monitor first, then connector**. The MVP adds a fleet monitor dashboard and an event timeline, and **handoff management (formerly N3) moves into the MVP** as M6.
> - **Stack:** Rust ConPTY daemon + Tauri 2 + xterm.js + SQLite, Windows 11 first.
>
> The text below records the options as they were evaluated.

**1. Product name.** "Agent Deck" collides with [asheshgoplani/agent-deck](https://github.com/asheshgoplani/agent-deck), an active MIT tool in this exact category (1,375★). The ACP client list also includes a mobile "AgentDeck" ([clients](https://agentclientprotocol.com/overview/clients)). On npm, `agent-deck` and `agent-deck-cli` are free but `agentdeck` is taken, and the GitHub collision alone justifies a rename. A spot-check on 2026-12-08 (`npm view`, and `gh api search/repositories` by name, sorted by stars) gave these results:

| Candidate | npm | GitHub (top hits by name) | Verdict |
|---|---|---|---|
| **Plugboard** | free | 80 repos; top: plugboard-dev/plugboard (35★, Python modelling framework), a Clojure HTTP lib (23★); none in this category | **Recommended.** The metaphor fits: a plugboard connects lines without altering them |
| **Switchbay** | free | 4 repos; benjsmith/switchbay (1★, "agentic workbench over knowledge bases") is loosely adjacent | Viable alternate |
| **PlugRack** | free | 1 hit: an empty `PlugRack` profile org (0★) | Viable alternate; check whether that org is squatted |
| Jackfield | free | Tiny repos *in this category* ("patchbay for AI agents", "control plane for AI coding-agent skills") | Reject: same-category confusion |
| Patchbay | taken (v8.0.1) | 338 repos (ssbc/patchbay 392★) | Reject |
| Switchyard, Crossbar, Paddock, Gantry, Lanyard, Muster, Termhub, Agentbay | taken | Large or same-space collisions (NVIDIA-NeMo/Switchyard 3,858★; vakovalskii/paddock is an AI-agent cockpit; agentbay is an agent memory tool) | Reject |

Before committing, check crates.io, winget, Scoop, Chocolatey, the Microsoft Store, the domain and trademarks; none of these were checked here.

**2. Stack.** The options are Tauri 2, Electron, or native Windows UI.

- **Tauri 2 with a Rust session daemon and an xterm.js UI (recommended).** It produces small binaries, uses WebView2 (inbox on Win11), and matches the Rust ACP SDK and the Codex protocol. It also serves the trust and resource wedge, since competitors' Electron memory problems are documented: wmux reaches 6.2 GB ([#421](https://github.com/amirlehmam/wmux/issues/421)) and Orca leaks ([#38108](https://github.com/stablyai/orca/issues/38108)). The risks are portable-pty's open Windows write issue, which can be mitigated with a thin `windows-rs` ConPTY wrapper, and the need for a Node sidecar if the TypeScript Agent SDK is ever used ([tauri](https://github.com/tauri-apps/tauri)).
- **Electron with node-pty** is the speed path. Every competitor uses it, and the TS SDKs run in-process. The costs are RAM use, node-pty's open Windows leaks, and an Electron-exit crash ([#904](https://github.com/microsoft/node-pty/issues/904)) ([electron](https://github.com/electron/electron)).
- **Native WPF/WinUI with an xterm.js WebView2**, as CodeShellManager does, feels most Windows-native but locks the product to Windows.
- **Forking Windows Terminal or Intelligent Terminal** is rejected. It means competing head-on with Microsoft's own fork and carrying a heavy C++/WinUI merge burden.

Whichever shell is chosen, the daemon stays a separate process.

**3. MVP scope sign-off.** Four calls need sign-off:

- Approve M1–M10 as listed.
- Decide whether **file-based handoff (N3)** moves into the MVP. It completes the core loop and has strong DEV/HN demand, but it depends on reliable Stop payloads.
- Confirm that Codex approvals wait for the app-server spike (open question 1).
- Confirm that the inventory stays strictly read-only in v1.

## Reconciliation log: what changed from the earlier documents

| Earlier claim | Superseded by | Source of correction |
|---|---|---|
| Codex `notify` hook as a status source (landscape §6.1, §8.2) | `notify` handles only `agent-turn-complete` and is being deprecated; use the app-server, the `PermissionRequest` hook, `tui.notifications` with OSC 9, and OSC 7501 | Landscape §9 #12; [#19921](https://github.com/openai/codex/issues/19921) |
| Gemini hooks may expose only turn-complete | `Notification` with `ToolPermission` exists but is observe-only | Landscape §9 #12 |
| Status priority: hooks → JSON → OSC → screen parser (landscape §8.2) | Hooks/native APIs → OSC 7501 → OSC 9/777 → labelled screen fallback, plus explicit Unknown | Connector report §4.2; opportunity map wedge 1 |
| Cost from parsing local session logs, labelled "estimate" (landscape §6.1) | Vendor telemetry only; ccusage-style history optional | Connector report §2, §5A |
| Orca star count "anomalous, treat with caution" | Verified real (471 contributors; 17,557 issues, 42,856 PRs) | Landscape §9 #2 |
| Pane license "NOASSERTION" | AGPL-3.0 + Section 7(b) attribution terms | Landscape §9 #8 |
| Conductor "Free / $50 Pro" | Dropped (not found again); EOL timeline from consistent secondary sources | Landscape §9 #3–4 |
| Warp on Windows "verify" | Verified native Windows | Landscape §9 #5 |
| magent and "Crosswalk" unverified | magent real (AGPL, PyPI); Crosswalk: no evidence, dropped | Landscape §9 #11; notes 4 |
| Intelligent Terminal "v0.3.33 (2026-12-02)" | v0.3.3301.0, 2026-12-01 (gh releases) | Notes 4 |
| Herdr Windows "beta" | Native for "most core workflows"; unsigned; partial IME | Opportunity map §2.2 |
| cmux #330 169, #1012 52, Orca #6074 108 upvotes | 221/62, 53/20, 131/51 (later pull) | Opportunity map |
| Reddit demand "absent" | Secondary corroboration only (§4A); no new themes | Opportunity map §4A |
| Multi-account not in connector MVP | Per-pane profile added to MVP (M7) | Opportunity map wedge 4 |

## Document map

This brief is the canonical summary. The earlier files are its detailed appendices, holding full tables and issue-level citations.

| Appendix | File | Holds |
|---|---|---|
| A | `research/competitive-landscape.md` | Full 34-tool feature matrix (§2), per-tool deep dives (§3), built-ins (§4), pain-point catalogue (§5), Windows landscape and pitfalls checklist (§7), PTY/detection/worktree source-code notes (§8), **verification log (§9)** |
| B | `reports/Connector layer for coding agents.md` | Per-agent integration tables (§3), standards and the ACP-vs-PTY decision (§4), competitors through the connector lens (§5), ecosystem (§5A), feature set (§6), architecture (§7), risks (§8) |
| C | `reports/Competitor weaknesses opportunity map.md` | Herdr deep dive (§2), per-competitor weakness and strength tables with R/C counts (§3), demand evidence (§4), Reddit secondary signals and account-switcher prior art (§4A), 19-theme scoring matrix (§5), wedges (§6), strengths to borrow (§6A), thesis (§6B), positioning (§7), out of scope (§8) |
| D | `research_notes/Connector layer for coding agents/1_claude_code.md` … `6_ecosystem_repos.md` | Raw cited notes: Claude, Codex, Gemini and other agents and protocols, competitors, Windows technology, and ecosystem repos |

## Conclusion

The research changes the question from "can a multi-agent terminal exist on Windows?" to "can one stay trustworthy?". Real TUIs in tabs, sidebar status and phone approvals are already covered by at least three competitors. What nobody combines is accurate status that admits uncertainty, a footprint of zero in the user's agent configs, and a cross-vendor view of quota and customizations. All three are reachable *only* through each vendor's official surfaces, and those surfaces matured in the last few months: per-launch plugins, hooks that answer prompts, `agents --json`, the app-server, and OSC 7501. The product's restraint is therefore its moat. Herdr and Intelligent Terminal would have to unwind their global-install architectures to match it, and the built-ins will never show a rival vendor's quota.

The biggest uncertainty is not technical. It is vendor policy: Anthropic's SDK-login rule, OpenAI's known-clients guidance, and the account-sharing boundary. The safest design is the one recommended here. The user runs their own CLIs under their own accounts, and the connector only listens and relays. Getting written confirmation from both vendors before public launch is worth more than any single feature on the roadmap.

## Sources

**Claude Code:** [docs index](https://code.claude.com/docs/llms.txt) · [hooks](https://code.claude.com/docs/en/hooks.md) · [headless](https://code.claude.com/docs/en/headless.md) · [sessions](https://code.claude.com/docs/en/sessions.md) · [agent view](https://code.claude.com/docs/en/agent-view.md) · [agent teams](https://code.claude.com/docs/en/agent-teams.md) · [desktop](https://code.claude.com/docs/en/desktop.md) · [statusline](https://code.claude.com/docs/en/statusline.md) · [monitoring](https://code.claude.com/docs/en/monitoring-usage.md) · [terminal-config](https://code.claude.com/docs/en/terminal-config.md) · [skills](https://code.claude.com/docs/en/skills.md) · [plugins](https://code.claude.com/docs/en/plugins/overview.md) · [sub-agents](https://code.claude.com/docs/en/sub-agents.md) · [memory](https://code.claude.com/docs/en/memory.md) · [settings](https://code.claude.com/docs/en/settings.md) · [setup](https://code.claude.com/docs/en/setup.md) · [worktrees](https://code.claude.com/docs/en/worktrees.md) · [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview.md) · [SDK permissions](https://code.claude.com/docs/en/agent-sdk/permissions.md) · [SDK features](https://code.claude.com/docs/en/agent-sdk/claude-code-features.md) · [issue #97074](https://github.com/anthropics/claude-code/issues/97074) · local `claude --help` (2.1.339).

**Codex:** [app-server](https://learn.chatgpt.com/docs/app-server) · [hooks](https://learn.chatgpt.com/docs/hooks) · [config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md) · [non-interactive](https://learn.chatgpt.com/docs/non-interactive-mode.md) · [mcp-server removal](https://learn.chatgpt.com/docs/mcp-server.md) · [SDK](https://learn.chatgpt.com/docs/codex-sdk.md) · [skills](https://learn.chatgpt.com/docs/build-skills.md) · [custom prompts](https://learn.chatgpt.com/docs/custom-prompts.md) · [AGENTS.md](https://learn.chatgpt.com/docs/agent-configuration/agents-md.md) · [Windows sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox.md) · [WSL](https://learn.chatgpt.com/docs/windows/wsl.md) · [Windows app](https://learn.chatgpt.com/docs/windows/windows-app) · [worktrees](https://learn.chatgpt.com/docs/environments/git-worktrees.md) · [Sign in with ChatGPT](https://learn.chatgpt.com/docs/sign-in-with-chatgpt.md) · [openai/codex](https://github.com/openai/codex) and [app-server-protocol](https://github.com/openai/codex/tree/main/codex-rs/app-server-protocol) · [#19921](https://github.com/openai/codex/issues/19921) · [zed codex-acp](https://github.com/zed-industries/codex-acp) · [codex-acp](https://github.com/agentclientprotocol/codex-acp) · local `codex --help` (0.174.0).

**Gemini and others:** [hooks reference](https://geminicli.com/docs/hooks/reference/) · [headless](https://geminicli.com/docs/cli/headless) · [configuration](https://geminicli.com/docs/reference/configuration) · [extensions](https://geminicli.com/docs/extensions) · [skills](https://geminicli.com/docs/cli/skills) · [custom commands](https://geminicli.com/docs/cli/custom-commands) · [GEMINI.md](https://geminicli.com/docs/cli/gemini-md) · [checkpointing](https://geminicli.com/docs/cli/checkpointing) · [sandbox](https://geminicli.com/docs/cli/sandbox) · [gemini-cli](https://github.com/google-gemini/gemini-cli) · [OpenCode server](https://opencode.ai/docs/server/) · [OpenCode plugins](https://opencode.ai/docs/plugins/) · [Copilot CLI hooks](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-hooks-reference) · [Amp streaming JSON](https://ampcode.com/docs/cli/streaming-json) · [Amp execute mode](https://ampcode.com/docs/cli/execute-mode) · [Aider](https://github.com/Aider-AI/aider) · [Qwen Code](https://github.com/QwenLM/qwen-code).

**Standards:** [ACP repo](https://github.com/agentclientprotocol/agent-client-protocol) · [ACP overview](https://agentclientprotocol.com/protocol/overview) · [ACP agents](https://agentclientprotocol.com/overview/agents) · [ACP clients](https://agentclientprotocol.com/overview/clients) · [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) · [agents.md](https://agents.md/) · [agentskills.io](https://agentskills.io/) · [OSC 7501 spec](https://www.superlogical.com/rex/docs/build/program-status).

**Competitors (repos and docs):** [intelligent-terminal](https://github.com/microsoft/intelligent-terminal) ([agent-profiles](https://github.com/microsoft/intelligent-terminal/blob/main/doc/agent-profiles.md), [program-status](https://github.com/microsoft/intelligent-terminal/blob/main/doc/program-status.md), [osc-7501-quickstart](https://github.com/microsoft/intelligent-terminal/blob/main/doc/osc-7501-quickstart.md), [faq](https://github.com/microsoft/intelligent-terminal/blob/main/doc/faq.md), [announcement](https://devblogs.microsoft.com/commandline/announcing-intelligent-terminal-version-0-1/), [0.2](https://devblogs.microsoft.com/commandline/intelligent-terminal-0-2-is-here-with-local-model-support/)) · [herdr](https://github.com/herdrdev/herdr), [herdr-app](https://github.com/herdrdev/herdr-app), [herdr-core](https://github.com/herdrdev/herdr-core), [herdr.dev](https://herdr.dev/) · [openwong2kim/wmux](https://github.com/openwong2kim/wmux) · [amirlehmam/wmux](https://github.com/amirlehmam/wmux) · [kevmtt/wmux](https://github.com/kevmtt/wmux) · [CodeShellManager](https://github.com/umage-ai/CodeShellManager) · [Termexo](https://github.com/gemron/Termexo) · [Pane](https://github.com/greenfield-inc/Pane) · [Orca](https://github.com/stablyai/orca) ([usage docs](https://orca.dev/docs/agents/usage-tracking)) · [Paradev](https://github.com/ParadevAI/Paradev) · [cmux](https://github.com/manaflow-ai/cmux) · [Claude Squad](https://github.com/smtg-ai/claude-squad) · [asheshgoplani/agent-deck](https://github.com/asheshgoplani/agent-deck) ([tools.md](https://github.com/asheshgoplani/agent-deck/blob/main/docs/guide/tools.md)) · [Nimbalyst](https://github.com/nimbalyst/nimbalyst) ([pricing](https://nimbalyst.com/pricing/)) · [Vibe Kanban](https://github.com/BloopAI/vibe-kanban) · [Warp](https://github.com/warpdotdev/warp) ([pricing](https://www.warp.dev/pricing), [Windows launch](https://www.warp.dev/blog/launching-warp-on-windows)) · [ccmanager](https://github.com/kbwo/ccmanager) · [Emdash](https://github.com/generalaction/emdash) ([pty.md](https://github.com/generalaction/emdash/blob/main/agents/risky-areas/pty.md)) · [Maestro](https://github.com/RunMaestro/Maestro) · [agent-manager](https://github.com/wainmann/agent-manager) · [MulmoTerminal](https://github.com/receptron/mulmoterminal) · [WaitAgent](https://github.com/kikakkz/wait-agent) · [CodexFlow](https://github.com/lulu-sk/CodexFlow) · [Toad](https://github.com/batrachianai/toad) · [psmux](https://github.com/psmux/psmux) · [Zellij releases](https://github.com/zellij-org/zellij/releases) · [Grok Build worktrees](https://docs.grok.com/build/agents-window/configuration/worktrees) · [VS Code Agents](https://code.visualstudio.com/docs/copilot/agents/overview). Issue-level links are cited inline above and in Appendices A and C.

**Windows technology:** [node-pty](https://github.com/microsoft/node-pty) · [wezterm](https://github.com/wezterm/wezterm) · [go-pty](https://github.com/aymanbagabas/go-pty) · [xterm.js](https://github.com/xtermjs/xterm.js) · [tauri](https://github.com/tauri-apps/tauri) · [electron](https://github.com/electron/electron) · [microsoft/terminal](https://github.com/microsoft/terminal) · [signpath.org](https://signpath.org/).

**Community and secondary:** HN [48756578](https://news.ycombinator.com/item?id=48756578), [49201003](https://news.ycombinator.com/item?id=49201003), [50298436](https://news.ycombinator.com/item?id=50298436), [47079718](https://news.ycombinator.com/item?id=47079718), [47586176](https://news.ycombinator.com/item?id=47586176), [47836740](https://news.ycombinator.com/item?id=47836740), [49743049](https://news.ycombinator.com/item?id=49743049) (individual comments inline) · DEV posts inline · [TechCrunch](https://techcrunch.com/2026/11/04/meta-acquires-ai-coding-startup-conductor/) · [TNW](https://thenextweb.com/news/meta-acquires-conductor-ai-coding-agents-superintelligence-labs) · [The New Stack](https://thenewstack.io/spacex-cursor-grok-build/) · [Help Net Security](https://www.helpnetsecurity.com/2026/04/30/warp-open-source-client/) · [Engadget](https://www.engadget.com/ai/openai-brings-its-codex-coding-app-to-windows-195345429.html) · [getfleet](https://getfleet.cloud/guides/claude-code-and-codex-usage-limits) · [lidnight](https://lidnight.app/en/guides/codex-claude-code-rate-limits/) · Reddit-derived write-ups cited in the demand section (secondary only).
