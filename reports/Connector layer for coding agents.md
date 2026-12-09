# Connector Layer for Coding Agents: Research Report

**Date:** 2026-12-08
**Product:** the Windows-first multi-agent app currently called "Agent Deck" (a rename is needed; see [competitive-landscape.md](../research/competitive-landscape.md)).
**Core principle:** the app adds **no agent functionality of its own**. It launches, observes and coordinates each agent through that agent's own official mechanisms, and builds on shared standards (ACP, MCP, AGENTS.md, Agent Skills).
**Versions checked locally:** Claude Code 2.1.339, codex-cli 0.174.0, gemini 0.55.1. Only read-only `--help` commands were run; no agent sessions were started.
**Working notes** (each claim there has a citation): `research_notes/Connector layer for coding agents/` files `1_claude_code.md`, `2_codex.md`, `3_gemini_others_protocols.md`, `4_competitors.md`, `5_windows_tech.md`, `6_ecosystem_repos.md`.
**Evidence conventions:** "(unverified)" means I couldn't confirm the claim from a primary source. "(inferred)" means it's my reasoning from cited facts. GitHub metrics come from `gh api` on 2026-12-08.

---

## 1. Executive summary

1. **A pure connector is now technically feasible for the three big agents, because each one exposes official control points.**
   - **Claude Code:** hooks can *answer* permission prompts. `PermissionRequest` returns `decision.behavior` allow/deny ([hooks](https://code.claude.com/docs/en/hooks.md)). HTTP hooks can POST to a local daemon. `claude agents --json` is "the supported way to read session state from outside Claude Code" ([agent view](https://code.claude.com/docs/en/agent-view.md)). The statusline JSON carries cost and rate limits ([statusline](https://code.claude.com/docs/en/statusline.md)).
   - **Codex:** the 0.174 TUI is itself a client of an app-server, which runs as a shared background daemon by default (`--remote`, `--no-daemon`; local `codex --help`). The app-server protocol has server→client approval requests (`item/commandExecution/requestApproval`, `item/fileChange/requestApproval`), `thread/tokenUsage/updated`, `skills/list`, `plugin/list` and `hooks/list` ([source](https://github.com/openai/codex/tree/main/codex-rs/app-server-protocol)). Codex also has a Claude-shaped `PermissionRequest` hook ([hooks](https://learn.chatgpt.com/docs/hooks)).
   - **Gemini CLI:** native ACP mode (`gemini --acp`) and an observe-only `Notification` hook with `notification_type: "ToolPermission"` ([hooks](https://geminicli.com/docs/hooks/reference/)).
2. **New zero-install status signal: OSC 7501.** Claude Code (2.1.295+) and the Codex TUI (0.163+) emit the **OSC 7501 Program Status Protocol** (idle, working, blocked with kinds permission/question/auth, done, error), but only when the terminal answers a feature query ([Claude terminal-config](https://code.claude.com/docs/en/terminal-config.md), [spec](https://www.superlogical.com/rex/docs/build/program-status), [Intelligent Terminal doc](https://github.com/microsoft/intelligent-terminal/blob/main/doc/program-status.md)). A connector that implements OSC 7501 in its own emulator gets state for these two agents without installing anything.
3. **ACP can't be the *only* connector.** It is the best structured channel: per-session permission requests, slash-command advertisement, usage updates, and one protocol for about 30 agents ([agents](https://agentclientprotocol.com/overview/agents)). But it replaces the agent's native TUI with the host's chat UI. For Claude it also runs through the Agent SDK, and Anthropic says third parties may not "offer claude.ai login or rate limits ... including agents built on the Claude Agent SDK" ([SDK overview](https://code.claude.com/docs/en/agent-sdk/overview.md)).
   - **Recommendation: a hybrid.**
     - **Native PTY sessions by default.** Each agent's real TUI, skills, plugins and slash commands stay untouched.
     - **Per-session, per-agent sidecar signals:** hooks, OSC 7501/9/777, `claude agents --json`, and the Codex app-server.
     - **ACP as an opt-in "structured mode"** for agents without hooks and for background tasks.
4. **Microsoft Intelligent Terminal (IT) already does much of this.** It is an MIT fork of Windows Terminal, at v0.3.3301 (2026-12-01), with 2,337 stars ([repo](https://github.com/microsoft/intelligent-terminal)).
   - It offers an ACP agent pane, plus native agent profiles that "start the native interactive CLI directly in a normal ConPTY" ([agent-profiles.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/agent-profiles.md)).
   - It has a sidebar status fed by hooks and OSC 7501, and Store/winget distribution.
   - **Its weak spots:**
     - Its globally installed hooks leak into agent use outside the terminal and cause false states ([#1453](https://github.com/microsoft/intelligent-terminal/issues/1453), [#1448](https://github.com/microsoft/intelligent-terminal/issues/1448), [#1425](https://github.com/microsoft/intelligent-terminal/issues/1425), [#1466](https://github.com/microsoft/intelligent-terminal/issues/1466)).
     - No worktree management.
     - No cross-agent approval inbox for native tabs (unverified).
     - No unified inventory of skills, plugins and MCP servers.
     - No cross-agent cost view.
5. **Herdr is the most important competitor the first report missed.** herdrdev/herdr is Apache-2.0 with 54,811 stars, joined YC, has a native app since 2026-10-30, and Windows is in "beta" ([repo](https://github.com/herdrdev/herdr), [HN](https://news.ycombinator.com/item?id=50298436)). Its stance matches the connector principle: "herdr doesn't wrap or replace them; it owns their terminals." openwong2kim/wmux (MIT, with a daemon and phone approvals) is a separate project from amirlehmam/wmux, and both are active.
6. **Open, connector-shaped gaps on Windows:**
   - **(a)** An approval inbox for *native TUI* sessions that answers through each agent's official channel.
   - **(b)** A read-only, unified inventory of each agent's skills, plugins, MCP servers, hooks and instruction files, including which agents can see which skill.
   - **(c)** A cost and quota view built only from vendor telemetry.
   - **(d)** Hook hygiene: per-session, opt-in, and a no-op outside the app.
   - **(e)** Worktree and handoff flows that call the agents' own `--worktree` and resume features and use AGENTS.md.
7. **The biggest risks:**
   - **Churn:** the Codex app-server is "experimental", `codex mcp-server` was removed, and `notify` is being deprecated. Claude says its transcripts and `~/.claude/jobs` files are not stable. ACP v2 is in beta.
   - **Terms:** the Claude Agent SDK can't use subscription login, and Codex says enterprise integrations should register as known clients.
   - **Microsoft's lead on Windows.**

---

## 2. The connector principle in concrete terms

| The connector DOES | The connector DOES NOT |
|---|---|
| Launch the user's installed `claude`, `codex`, `gemini` and others with their own flags, profiles and resume IDs | Ship its own model loop, prompts, agents, "bots" or MCP tools for agents to call |
| Inject *per-session* observation through official extension points: a Claude plugin via `--plugin-dir`, `--settings` JSON, env vars for OTel, Codex `-c` overrides and `--remote`, ACP | Edit `~/.claude/settings.json`, `~/.codex/config.toml` or `~/.gemini/settings.json` silently, or install global hooks |
| Answer approvals through the agent's own approval API (PermissionRequest hook, app-server `requestApproval`, ACP `session/request_permission`) | Inject `--dangerously-skip-permissions` or auto-approve by default |
| Display skills, plugins, MCP servers, CLAUDE.md/AGENTS.md/GEMINI.md and settings layers, read through official commands | Define its own skill, plugin or rules format |
| Install or sync by *shelling out* to the agent's command (`claude plugin install`, `codex plugin add`, `gemini extensions install`, `npx skills`) | Copy files into agent config directories itself |
| Show cost and quota from vendor telemetry (statusline JSON, OTel, `thread/tokenUsage/updated`, `result` stats) | Estimate cost by re-tokenizing transcripts as the primary source |
| Hand off between agents through files the agents already read (AGENTS.md, a handoff markdown, a git branch) plus each agent's native resume | Build a shared memory or chat layer |
| Use agent-provided worktree features (`claude -w`, `codex --worktree`, `gemini -w`, `.worktreeinclude`, Claude's WorktreeCreate hook) | Invent its own worktree layout when an agent has one |

**Acceptance test for any feature:** can you name the agent's official mechanism it calls? If not, the feature is out of scope.

---

## 3. Per-agent integration surface tables

### 3.1 Claude Code (2.1.339)

| Facet | Official mechanism | Notes / sources |
|---|---|---|
| **Launch / control** | Interactive PTY `claude`. Flags: `-n`, `--session-id <uuid>`, `-w/--worktree`, `--add-dir`, `--agent(s)`, `--settings <file-or-json>`, `--setting-sources`, `--mcp-config`, `--plugin-dir`, `--permission-mode acceptEdits\|auto\|bypassPermissions\|manual\|dontAsk\|plan`, `--allowedTools`. Headless: `-p --output-format stream-json --input-format stream-json --include-hook-events`. Resume: `-r <id\|name\|path.jsonl>`, `-c`, `--fork-session`. Background: `--bg`, `attach`, `logs`, `stop`, `respawn`, `rm` | Local `claude --help`; [headless](https://code.claude.com/docs/en/headless.md); [sessions](https://code.claude.com/docs/en/sessions.md). `--mcp-config`, `--plugin-dir`, `--settings` and `--add-dir` are **not** restored on resume; pass them again |
| **Observe state** | **(1)** Hooks: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest`, `Notification` (`permission_prompt`, `idle_prompt`, `agent_needs_input`...), `Stop` (`last_assistant_message`), `StopFailure`, `SubagentStart/Stop`, `SessionEnd` and 25 more, as `command`, `http`, `mcp_tool`, `prompt` or `agent` handlers. **(2)** `claude agents --json`: `state` working/blocked/done/failed/stopped, `status` busy/waiting/idle, `waitingFor`. Covers interactive *and* background sessions. **(3)** OSC 7501 in the terminal. **(4)** stream-json in `-p` | [hooks](https://code.claude.com/docs/en/hooks.md), [agent view](https://code.claude.com/docs/en/agent-view.md), [terminal-config](https://code.claude.com/docs/en/terminal-config.md). `idle_prompt` fires about 60 s after a finished turn. Don't treat it as "needs input" (IT [#1425](https://github.com/microsoft/intelligent-terminal/issues/1425)) |
| **Approvals** | The `PermissionRequest` hook fires when the dialog would show, with `tool_name`, `tool_input` and `permission_suggestions`. It returns `hookSpecificOutput.decision.behavior` = allow/deny, with optional `updatedInput`, `updatedPermissions` (incl. session-scoped rules), `message` and `interrupt`. If the hook returns no decision, the normal TUI prompt shows, so the user can still answer in the pane. SDK: `canUseTool` is the last step after hooks, deny, ask, mode and allow | [hooks](https://code.claude.com/docs/en/hooks.md); [SDK permissions](https://code.claude.com/docs/en/agent-sdk/permissions.md) |
| **Discoverable customizations** | `claude plugin list --json [--available]`, `claude plugin details <name>` (inventory and token cost), `claude plugin marketplace list`, `claude mcp list/get`, `claude doctor`. Files: skills `~/.claude/skills`, `.claude/skills`, plugin `skills/`; agents; `.claude/commands` (now part of skills); CLAUDE.md and rules, and **AGENTS.md read natively since v2.1.277** when no CLAUDE.md exists; settings precedence managed > CLI > local > project > user. Stream `system/init` lists the loaded `plugins`, `mcp_servers` and errors | [skills](https://code.claude.com/docs/en/skills.md), [plugins](https://code.claude.com/docs/en/plugins/overview.md), [memory](https://code.claude.com/docs/en/memory.md), [settings](https://code.claude.com/docs/en/settings.md) |
| **Cost / telemetry** | Statusline stdin JSON: `cost.total_cost_usd`, `context_window.*`, `rate_limits.five_hour/seven_day/spend_limit`, `prompt_cache.*`. Only one `statusLine` per scope, so **chain** the user's command. OTel: `CLAUDE_CODE_ENABLE_TELEMETRY=1`, metrics `claude_code.cost.usage`, `.token.usage`, events `claude_code.api_request` and others, set per session through env. `-p` `result.total_cost_usd` | [statusline](https://code.claude.com/docs/en/statusline.md), [monitoring](https://code.claude.com/docs/en/monitoring-usage.md) |
| **Transcripts** | `~/.claude/projects/<cwd, non-alphanumerics→'->/<id>.jsonl`. The docs say "The entry format is internal ... changes between versions". Use the `transcript_path` from hooks only for display | [sessions](https://code.claude.com/docs/en/sessions.md) |
| **Windows notes** | Native `claude.exe` (Authenticode "Anthropic, PBC"). Git for Windows is **optional**: Bash tool if present, PowerShell tool if not. Hooks support `"shell":"powershell"`; match `Bash\|PowerShell`. Sandboxing requires WSL2. Agent view on native Windows has only troubleshooting mentions (unverified) | [setup](https://code.claude.com/docs/en/setup.md); [hooks](https://code.claude.com/docs/en/hooks.md) |
| **Non-invasive install** | Ship a connector **plugin** (`hooks/hooks.json` with `http` hooks to `127.0.0.1`, guarded by an env var the connector sets) and load it **per launch** with `--plugin-dir`. Or pass `--settings '<json>'`. Nothing is written to the user's settings. `--bare` and `--safe-mode` disable hooks, so detect them and degrade | [headless](https://code.claude.com/docs/en/headless.md), [hooks](https://code.claude.com/docs/en/hooks.md) |

### 3.2 Codex CLI (0.174.0)

| Facet | Official mechanism | Notes / sources |
|---|---|---|
| **Launch / control** | TUI `codex`. Flags: `-p/--profile`, `-c key=value` (TOML), `--enable/--disable`, `-s` sandbox, `-a` approval, `--worktree`, `--add-dir`, `--no-alt-screen`, **`--remote unix://...\|ws://...`**, **`--no-daemon`**. Also `codex resume\|fork [id\|--last]`, `codex queue --thread --message`, `codex exec --json` (JSONL `thread.started` ... `turn.completed{usage}`), `codex exec resume` | Local help; [non-interactive](https://learn.chatgpt.com/docs/non-interactive-mode.md) |
| **Programmatic** | **App-server** JSON-RPC over stdio, unix socket or ws ("experimental and unsupported" for ws). `initialize`, `thread/start\|resume\|fork\|list\|read`, `turn/start\|steer\|interrupt`. Notifications `thread/status/changed`, `item/*`, `turn/diff/updated`, `thread/tokenUsage/updated`, `account/rateLimits/updated`. Daemon commands: `codex app-server daemon start\|stop\|version`. TS types via `codex app-server generate-ts`. SDKs: `@openai/codex-sdk`, Python `openai-codex` (over app-server). **`codex mcp-server` has been removed** | [app-server](https://learn.chatgpt.com/docs/app-server), [protocol source](https://github.com/openai/codex/tree/main/codex-rs/app-server-protocol), [mcp-server removal](https://learn.chatgpt.com/docs/mcp-server.md), [SDK](https://learn.chatgpt.com/docs/codex-sdk.md) |
| **Observe state** | **(1)** App-server notifications (best). **(2)** OSC 7501 from the TUI (0.163+). **(3)** `[tui] notifications=["approval-requested","plan-mode-prompt"]` with `notification_method="osc9"`, settable per launch with `-c`. **(4)** Hooks `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest`, `PostToolUse`, `Stop`, `Interrupt`, `SubagentStart/Stop`. **(5)** The legacy `notify` handles only `agent-turn-complete` and "will soon be deprecated" | [hooks](https://learn.chatgpt.com/docs/hooks), [config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md), [issue #19921](https://github.com/openai/codex/issues/19921), [IT program-status.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/program-status.md) |
| **Approvals** | App-server sends server→client `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval`, `item/tool/requestUserInput`, `mcpServer/elicitation/request`, then `serverRequest/resolved`. The `PermissionRequest` hook returns allow/deny in the same shape as Claude's ("any deny wins"). **Hooks need user trust** (`/hooks`, bound to a hash), or `--dangerously-bypass-hook-trust` | Protocol source; [hooks](https://learn.chatgpt.com/docs/hooks) |
| **Discoverable** | App-server `skills/list`, `plugin/list\|read\|installed`, `hooks/list`, `mcpServerStatus/list`, `config/read`, `configRequirements/read`, `model/list`. CLI `codex plugin list`, `codex mcp list`. Files: `~/.codex/config.toml`, `.codex/config.toml` (trusted projects only), profiles `$CODEX_HOME/<name>.config.toml`, AGENTS.md (`project_doc_*`), skills `~/.agents/skills` and `$REPO/.agents/skills`, plugins `name@marketplace`, rules. Custom prompts are deprecated in favour of skills | [config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md), [skills](https://learn.chatgpt.com/docs/build-skills.md), [custom prompts](https://learn.chatgpt.com/docs/custom-prompts.md) |
| **Cost / telemetry** | `thread/tokenUsage/updated`, `account/usage/read`, `account/rateLimits/read`. exec `turn.completed.usage`. `otel.exporter` and `otel.metrics_exporter` (otlp-http/otlp-grpc) | Protocol source; config reference |
| **Transcripts / state** | `~/.codex/sessions` (legacy rollouts) is being migrated to paginated thread history (`codex migrate-rollouts`). Plus `state_*.sqlite` and `logs_*.sqlite` (local listing). Don't open these directly; use `thread/list\|read` | Local help |
| **Windows notes** | Native Windows. Sandbox `windows.sandbox = "mxc"` (recommended; Win11 24H2 26100.9278+, no admin), `elevated` or `unelevated`. npm install gives `%APPDATA%\npm\codex.cmd` (shim). Config is split between Windows and WSL (`CODEX_HOME`). System hooks at `%ProgramData%\OpenAI\Codex\hooks.json`; `commandWindows` per hook | [windows-sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox.md); local `where.exe` |
| **ACP** | `agentclientprotocol/codex-acp` (built on the app-server; the old zed-industries repo is archived) | [zed codex-acp README](https://github.com/zed-industries/codex-acp) |

### 3.3 Gemini CLI (0.55.1)

| Facet | Official mechanism | Notes / sources |
|---|---|---|
| **Launch / control** | `gemini` (interactive). Flags: `-i` (prompt, then interactive), `-p` + `-o json\|stream-json` (events `init`, `message`, `tool_use`, `tool_result`, `error`, `result`), `-r latest\|<n>`, `--session-id`, `--list-sessions`, `-w/--worktree`, `--approval-mode default\|auto_edit\|yolo\|plan`, `--policy`, **`--acp`**, `-e` | Local help; [headless](https://geminicli.com/docs/cli/headless) |
| **Observe state** | Hooks: `BeforeTool`, `AfterTool`, `BeforeAgent`, `AfterAgent` (turn end), `SessionStart/End`, `Notification` (`ToolPermission`), `PreCompress`; command handlers only. Terminal: `general.enableNotifications` + `notificationMethod osc9\|osc777\|bell` | [hooks](https://geminicli.com/docs/hooks/reference/), [configuration](https://geminicli.com/docs/reference/configuration) |
| **Approvals** | **No hook can grant a confirmation** ("Notification ... observability only"). An official remote answer exists only through **ACP** `session/request_permission` (`--acp`). In a native PTY the inbox can only alert and jump to the pane | Same |
| **Discoverable** | `gemini extensions list`, `gemini mcp list`, `gemini skills`. Skills `~/.gemini/skills` or `~/.agents/skills`, `.agents/skills` (`.agents` wins). GEMINI.md (`context.fileName` can list AGENTS.md). Settings: CLI > env > system `C:\ProgramData\gemini-cli\settings.json` > project > user > system-defaults. `gemini hooks migrate` imports Claude hooks | [skills](https://geminicli.com/docs/cli/skills), [extensions](https://geminicli.com/docs/extensions), [configuration](https://geminicli.com/docs/reference/configuration) |
| **Cost / telemetry** | stream `result` has per-model tokens. `telemetry.enabled/target/otlpEndpoint/outfile` | Same |
| **Windows notes** | npm `%APPDATA%\npm\gemini.cmd` shim (local). Sandbox docs exist; no Windows-specific page found | [sandbox](https://geminicli.com/docs/cli/sandbox) |

### 3.4 Other agents (brief)

| Agent | Launch / observe | Approvals | Customization | ACP |
|---|---|---|---|---|
| OpenCode (MIT, 231,807 stars) | `opencode serve` HTTP API, sessions, prompt, live log ([server](https://opencode.ai/docs/server/), "experimental") | `POST /api/session/{id}/permission/{requestID}/reply` | plugins `.opencode/plugins/`, `~/.config/opencode/plugins/`; AGENTS.md | native `opencode acp` |
| GitHub Copilot CLI | `copilot -p`; hooks `.github/hooks/*.json`, `~/.copilot/hooks/*.json` ([reference](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-hooks-reference)) | preToolUse allow/deny/modify (search snippet, partly verified) | skills, MCP, AGENTS.md | native `copilot --acp --stdio` |
| Amp | `amp -x --stream-json` (Claude-compatible schema implied) ([docs](https://ampcode.com/docs/cli/streaming-json)) | n/a found | AGENTS.md | not listed |
| Aider (last push 2026-05-22) | `--message`; notification command (not re-verified) | in-TUI only | `.aider.conf.yml`, AGENTS.md | not listed |
| Grok Build CLI | `grok agent stdio` | via ACP | `.cursor/` | native |
| Qwen Code | Gemini CLI fork | via ACP | QWEN.md (unverified) | setup guide |

---

## 4. Cross-agent standards and the ACP vs PTY vs hooks decision

### 4.1 Standards status

| Standard | State (2026-12-08) | Agents | Use in connector |
|---|---|---|---|
| **ACP** | Schema v1.36.1 stable and v2.0.0-beta.5. SDKs in TS, Rust, Python, Kotlin and Java ([repo](https://github.com/agentclientprotocol/agent-client-protocol)). v1 methods: `session/new\|load\|list\|resume\|close\|prompt\|cancel\|set_mode\|set_config_option`, client `session/request_permission`, `fs/*`, `terminal/*`, `elicitation/*`. Update variants include `available_commands_update`, `usage_update`, `plan`, `tool_call(_update)`, `subagent_update` | ~30 native (Gemini, Copilot, OpenCode, Grok Build, Kiro, Junie...) and adapters (Claude, Codex, Pi) ([agents](https://agentclientprotocol.com/overview/agents)) | Structured mode, approvals for hookless agents, background tasks |
| **MCP** | Each CLI manages it with its own command | All | Inventory only. The connector does not become an MCP server for agents (that would be new agent functionality) |
| **AGENTS.md** | Stewarded by the Agentic AI Foundation (Linux Foundation) ([agents.md](https://agents.md/)) | Codex, Gemini (via config), OpenCode, Copilot, Amp, Aider, Cursor..., and **Claude Code natively since 2.1.277** ([memory](https://code.claude.com/docs/en/memory.md)) | Handoff and shared instructions |
| **Agent Skills** | Open standard originated by Anthropic ([agentskills.io](https://agentskills.io/)) | Claude (`.claude/skills`), Codex (`.agents/skills`), Gemini (`.gemini/skills` or `.agents/skills`), and 75+ agents via `npx skills` ([vercel-labs/skills](https://github.com/vercel-labs/skills)) | Inventory and visibility matrix |
| **Hooks** | No formal standard, but converging on Claude's shape: Codex uses the same `PermissionRequest` output and exports `CLAUDE_PLUGIN_ROOT` "for compatibility"; Gemini has `hooks migrate`; Copilot accepts PascalCase names | Claude, Codex, Gemini, Copilot, OpenCode (plugins) | One hook-receiver schema with small per-agent mappers |
| **OSC 7501 / OSC 9 / OSC 777** | 7501: revision 0.4 (2026-10-10), feature-detected with `ESC]7501;?ST` ([spec](https://www.superlogical.com/rex/docs/build/program-status)) | 7501: Claude 2.1.295+, Codex 0.163+. OSC 9/777: Codex and Gemini notifications | Zero-install status from the terminal stream |
| **Transcripts** | No shared format. Claude and Codex call theirs internal | - | Display only, never a source of truth |

### 4.2 The decision

| Criterion | Raw PTY + screen parsing | PTY + hooks/OSC/native APIs (**sidecar**) | ACP only |
|---|---|---|---|
| Native TUI, slash commands, skills, plugins, statusline, themes, `/plugin` UI | ✅ all | ✅ all | ⚠️ the host renders chat. Skills and custom commands carry over (`available_commands_update`). TUI-only commands (`/login`, `/config` UI, `/plugin` UI, agent view, vim mode, statusline) are lost or need adapter shims ([claude-agent-acp README](https://github.com/agentclientprotocol/claude-agent-acp)) |
| Loads user's config | ✅ | ✅ | ✅ mostly. The SDK default `settingSources` is user+project+local ([SDK features](https://code.claude.com/docs/en/agent-sdk/claude-code-features.md)). Codex app-server reads `CODEX_HOME` |
| State accuracy | ❌ fragile (prior report §8.2) | ✅ for Claude and Codex. Gemini: approvals are observe-only | ✅ explicit |
| Remote approval | ❌ keystroke injection | ✅ Claude (hook), Codex (app-server or hook). ⚠️ Gemini (alert only) | ✅ all ACP agents |
| Auth / ToS | ✅ the user runs their own CLI | ✅ same | ⚠️ the Claude path is the Agent SDK: no claude.ai login for third parties unless approved |
| Quota | normal | normal | possible higher quota burn for `sdk-cli` ([#97074](https://github.com/anthropics/claude-code/issues/97074), user report) |
| Churn exposure | UI text changes | hook schemas (versioned and documented) | ACP v1 stable; adapters change fast |

**Recommendation: a hybrid with three tiers per session.**

1. **Native tier (default):** the agent's real TUI in ConPTY.
   - Status, in order of priority: hooks or the agent's native API (Claude hooks + `claude agents --json`; the Codex app-server), then OSC 7501, then OSC 9/777, then a debounced screen heuristic as a last resort (ccmanager-style, MIT).
   - Each status shows which source produced it.
2. **Approval tier:** route through the strongest official channel the session has.
   - **Claude:** `PermissionRequest` http hook. The hook waits for the inbox until a timeout, then returns no decision so the native prompt still works.
   - **Codex:** app-server `requestApproval` when the TUI runs with `--remote` to a connector-attached app-server. This is a spike item: I haven't verified that two clients can share one thread's approvals. The fallback is the `PermissionRequest` hook, which needs one-time trust.
   - **Gemini and others:** the alert comes from the Notification hook or OSC; the answer happens in the pane.
3. **Structured tier (opt-in per session):** ACP via the official or registry adapters for agents without hooks, for headless and background work, and for users who prefer a chat view. Clearly label it "runs through <adapter>; some TUI features unavailable". For Claude, default to API-key auth as Anthropic's SDK terms require, unless that policy is clarified.

Why not ACP-only? It breaks the user's principle "use each agent's own UI and customizations" at the presentation layer. It also adds a ToS question for Claude. And IT, Zed and JetBrains already own that experience.

Why not PTY-only? Hooks and native APIs are the only reliable way to detect state and answer approvals remotely. Screen parsing is the category's #1 complaint (prior report §5).

---

## 5. Competitors through the connector lens, and the remaining gaps

| Product | Integration style | Native TUI kept? | State source | Remote approvals | Adds own agent layer? |
|---|---|---|---|---|---|
| **Microsoft Intelligent Terminal** (MIT, 2,337 stars, v0.3.3301) | ACP pane, plus native agent profiles in ConPTY (npm `.cmd` launched with `cmd.exe` "AutoRun and delayed expansion disabled"); `/agent` per tab; sidebar; recent-session resume | ✅ (profiles) | Hooks (`wt-agent-hooks@wt-local` plugin, `wta hooks install`), OSC 7501, file-watcher | ACP pane only (native tabs: unverified/none) | Partly: error-detection `/fix`, command-palette delegation, BYOK |
| **Herdr** (Apache-2.0, 54,811 stars; app 4,014) | Owns terminals; background server; multi-machine | ✅ | Screen "detection manifests" plus agent self-report via `herdr pane report-agent`/socket | ? | Plugins; "agent-native" CLI so agents can spawn and prompt each other |
| **openwong2kim/wmux** (MIT, 474 stars, v4.18.0) | Electron + daemon | ✅ | Hooks (Claude, Codex full; others partial) | ✅ iOS, Fleet list | Yes: bots, MCP browser/A2A tools |
| **amirlehmam/wmux** (MIT, 474 stars, v2.72.0) | Electron | ✅ | Hooks | phone console | Some |
| **CodeShellManager** (MIT, 27 stars) | WPF + xterm.js + bundled ConPTY | ✅ ("nothing lost") | Waiting/approval detection; no working/idle (#154) | ❌ | No (purest connector) |
| **Termexo** (MIT, 125 stars) | Tauri 2 | ✅ | Status panel | phone via relay | Yes: MCP lets an AI drive terminals |
| **magent** (AGPL-3.0, PyPI 3.24.1) | Tiles Windows Terminal windows | ✅ | Hook-written records | ❌ | No |
| **Pane** (AGPL+7(b)) | Electron | ✅ | Hooks/notify MCP | Approvals via its own MCP tool | Yes |
| **Zed / JetBrains** | ACP clients (claude-agent-acp, codex-acp; JetBrains "AIR" extensions) | ❌ (own panel) | ACP | ✅ ACP | Editor-native UI |
| **Built-ins** (Claude agent view, Codex `agents` and app, VS Code Agents) | Single vendor | ✅ | Native | Native | n/a |

Sources: [IT README](https://github.com/microsoft/intelligent-terminal), [agent-profiles.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/agent-profiles.md), [faq.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/faq.md); [herdr](https://github.com/herdrdev/herdr), [herdr agents](https://herdr.dev/docs/agents/); [openwong2kim/wmux](https://github.com/openwong2kim/wmux); [amirlehmam/wmux](https://github.com/amirlehmam/wmux); [CodeShellManager](https://github.com/umage-ai/CodeShellManager); [Termexo](https://github.com/gemron/Termexo); [magent](https://pypi.org/project/magent-multi-ai-agents-manager/); [ACP clients](https://agentclientprotocol.com/overview/clients). The wmux disambiguation: two independent MIT projects with the same name and the same star count on 2026-12-08 (82 vs 101 forks). kevmtt/wmux is a stale fork of amirlehmam.

**What's already covered on Windows:**
- Real-TUI tabs and panes.
- Sidebar status from hooks and OSC 7501.
- ACP chat panes.
- Session resume.
- Phone approvals (wmux, Termexo).
- Daemon survival (openwong2kim/wmux, herdr; Claude's and Codex's own daemons).

**Still open, and connector-shaped:**
1. **A cross-agent approval inbox for native sessions**, using official channels only (Claude hook, Codex app-server or hook, ACP). Today no one covers Claude, Codex, Gemini *and* ACP agents in one queue on Windows. IT covers only its ACP pane; wmux covers Claude and Codex through its own app.
2. **A unified, read-only customization inventory**: per agent and scope, the skills, plugins, marketplaces, MCP servers (with health from `claude mcp list` and `mcpServerStatus/list`), hooks, instruction files and settings layers, plus a "visible to" matrix for each skill (`.agents/skills` reaches Codex and Gemini but not Claude). cc-switch (159,912 stars) *edits* configs; a read-first inventory doesn't exist.
3. **A cost and quota dashboard from vendor telemetry only**: Claude statusline `rate_limits` and `cost`, OTel; Codex `account/rateLimits`, `tokenUsage`; Gemini `result` stats. IT shows per-pane context and cost.
4. **Hook hygiene as a product feature**: per-session injection, an env-var guard, specific matchers, and nothing written globally. This answers IT's top hook issues.
5. **Worktree-plus-handoff flows that call agent-native features**: `claude -w`, `codex --worktree`, `gemini -w`, `.worktreeinclude`, a handoff file, and the target agent's resume.

---

## 5A. Ecosystem: reusable tools and repos

Full table with licenses, stars, last update and verdicts: `research_notes/.../6_ecosystem_repos.md`. Highlights:

| Need | Reuse (embed or depend) | Integrate (interoperate) | Learn only |
|---|---|---|---|
| ACP | `@agentclientprotocol/sdk` (npm 2.13.2), Rust `agent-client-protocol`, [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) (Apache-2.0, 2,846 stars), [acp-tck](https://github.com/agentclientprotocol/acp-tck) | [codex-acp](https://github.com/agentclientprotocol/codex-acp) (license NOASSERTION: check before bundling), [ACP registry](https://github.com/agentclientprotocol/registry), [acpx](https://github.com/openclaw/acpx) (MIT, 3,517 stars) | [Toad](https://github.com/batrachianai/toad) (AGPL) |
| Codex app-server | Types generated from the installed `codex app-server generate-ts` | [@pushary/codex-app-server](https://www.npmjs.com/package/@pushary/codex-app-server) ("Partner approvals for live Codex app-server sessions") validates the inbox idea | jamestut/codex-multiplexer |
| Claude hooks | `cc-hooks-ts` (npm, versioned with Claude Code) | - | [disler/claude-code-hooks-multi-agent-observability](https://github.com/disler/claude-code-hooks-multi-agent-observability) (no license), IT `wt-agent-hooks` (anti-patterns) |
| Status | Implement OSC 7501/9/777; [ccmanager](https://github.com/kbwo/ccmanager) MIT detectors as fallback | [herdr](https://github.com/herdrdev/herdr) report protocol (`pane.report_agent`), as a possible compatibility target | - |
| Cost | - | [ccusage](https://github.com/ccusage/ccusage) (MIT, 19,785 stars), [agentsview](https://github.com/kenn-io/agentsview) (MIT, 6,656 stars), [splitrail](https://github.com/Piebald-AI/splitrail) (MIT) | Claude-Code-Usage-Monitor |
| Statusline | Chain, don't replace: [ccstatusline](https://github.com/sirmalloc/ccstatusline) (MIT, 13,757 stars), CCometixLine | - | - |
| Skills / plugins | Shell out to [`npx skills`](https://github.com/vercel-labs/skills) (MIT, 42,819 stars) and each agent's plugin CLI | [cc-switch](https://github.com/farion1231/cc-switch) (MIT, 159,912 stars): coexist; detect its managed files | oliwier-xiao/agent-skills-manager, skiller |
| Sessions | - | agentsview, [claude-code-log](https://github.com/daaain/claude-code-log) | jazzyalex/agent-sessions, zoetrope |
| Discovery lists | - | [awesome-claude-code](https://github.com/hesreallyhim/awesome-claude-code) (59,651 stars), [awesome-agent-skills](https://github.com/VoltAgent/awesome-agent-skills), [awesome-codex-skills](https://github.com/composio-community/awesome-codex-skills), [awesome-codex-plugins](https://github.com/hashgraph-online/awesome-codex-plugins) | - |

---

## 6. Recommended connector feature set

Every feature names the agent mechanism it uses.

### MVP (v0.1–0.3)

| # | Feature | Mechanisms used |
|---|---|---|
| M1 | **Native session host:** launch any installed agent in ConPTY with correct shim handling; per-session cwd, profile and model flags; a resume button that runs the agent's own resume | `claude -r <id>`, `codex resume <id>`, `gemini -r`, IT-style `cmd.exe /d /v:off /c` for `.cmd` shims |
| M2 | **Status with provenance:** working / needs-you (permission, question, auth) / idle / done / error, and the source of each | Claude hooks (`PermissionRequest`, `Notification` excluding `idle_prompt`, `Stop`, `StopFailure`, `SessionStart/End`) via a per-launch `--plugin-dir` plugin with `http` hooks; `claude agents --json`; OSC 7501 (answer the `?` query); Codex OSC 7501 + `-c tui.notifications=[...] -c tui.notification_method=osc9`; Gemini Notification hook / OSC 9 |
| M3 | **Approval inbox (Claude first):** show tool, input and suggested rules; Allow once / Allow for session / Deny with message; timeout falls back to the native prompt | Claude `PermissionRequest` → `decision.behavior`, `updatedPermissions` with `destination: session`, `message` |
| M4 | **Customization inventory (read-only)** | `claude plugin list --json`, `claude plugin details`, `claude mcp list`, file scan of skills, agents, CLAUDE.md/AGENTS.md; `codex plugin list`, `codex mcp list`, `~/.agents/skills`; `gemini extensions list`, `gemini mcp list`, skills dirs; skill "visible to" matrix |
| M5 | **Cost and quota strip** | Claude statusline chaining (wrap the user's `statusLine` command, forward the JSON to the daemon); Codex `turn.completed.usage` / app-server `tokenUsage` when available; Gemini `-o stream-json` result stats for headless runs |
| M6 | **Worktree launch** | `claude -w <name>` (+ `.worktreeinclude`), `codex --worktree`, `gemini -w`; never delete a dirty worktree (follow `claude rm` semantics) |
| M7 | **Daemon and UI split** so sessions survive UI restarts and updates | Own ConPTY daemon; optionally delegate to `claude --bg` + `claude attach` and the Codex app-server daemon |

### Next (v0.4–1.0)

| # | Feature | Mechanisms |
|---|---|---|
| N1 | Codex inbox and structured status through the app-server (TUI `--remote` to a connector-attached daemon); fallback to the `PermissionRequest` hook with guided trust | App-server `requestApproval`, `thread/status/changed`, `hooks/list` |
| N2 | ACP structured mode for any registry agent; inbox via `session/request_permission`; slash-command palette from `available_commands_update`; `usage_update` into the cost view | ACP SDK, claude-agent-acp, codex-acp, `gemini --acp`, `opencode acp`, `copilot --acp` |
| N3 | Handoff: write `HANDOFF.md` (summary from `last_assistant_message` / `Stop` payload or agent output, diff, branch), then launch the target agent in the same worktree with a prompt that references it; AGENTS.md stays the shared instruction file | Stop hook payload, git, target agent CLI, AGENTS.md |
| N4 | Guided install and sync actions that shell out (never write configs directly) | `claude plugin install/enable/disable`, `codex plugin add`, `gemini extensions install`, `npx skills add` |
| N5 | OTel receiver (opt-in) for Claude and Codex, giving per-prompt cost and tool decisions | `CLAUDE_CODE_ENABLE_TELEMETRY` + OTLP env per session; Codex `-c otel.*` |
| N6 | WSL sessions: run the same discovery inside the distro (`wsl.exe -d <d> -- claude plugin list --json`) and inject per-session hooks there | Same mechanisms inside WSL |
| N7 | Remote and phone: link to the agents' own remote features rather than building a relay | `claude --remote-control`, `codex remote-control` |
| N8 | Herdr report-protocol compatibility (optional): accept `pane.report_agent`-style self-reports so agents that support Herdr also work here | Herdr socket API (verify license and terms) |

**Explicitly out of scope:** own bots or orchestrators, agent-to-agent MCP tools, auto-approve classifiers, global config editing, and transcript-derived "estimated" costs as the primary number.

---

## 7. Windows technical architecture recommendation

```
UI process (Tauri 2 + xterm.js WebGL; or Electron)  <-- named pipe (user-SID ACL + token) -->
Session daemon (Rust preferred; per-user, no admin, autostart optional)
  ├─ ConPTY host (bundled current conpty.dll/OpenConsole.exe) + Job Object per session (KILL_ON_JOB_CLOSE)
  ├─ VT mirror per session (alacritty_terminal / vt100 or @xterm/headless) → reattach + snapshots
  ├─ OSC router: 7501 (answer "?" before DA1), 9, 777, 133, 0/2 titles
  ├─ Hook receiver: 127.0.0.1 HTTP (random port + per-session token in env) for Claude http hooks; command-hook shim for Codex/Gemini
  ├─ Agent adapters: Claude (claude agents --json poller, statusline relay), Codex (app-server JSON-RPC client), ACP client (SDK), Gemini (hooks/OSC)
  ├─ Inventory service: runs official list commands, watches config dirs read-only
  └─ Optional OTLP receiver (localhost)
```

**Key decisions:**
1. **PTY layer.**
   - **Rust** with `portable-pty`, but verify that open issue [wezterm#4206](https://github.com/wezterm/wezterm/issues/4206) is not hit. If needed, write a thin direct ConPTY wrapper with `windows-rs`.
   - **Node** with `node-pty` 1.2 beta. It has known Windows leaks and kill issues ([#965](https://github.com/microsoft/node-pty/issues/965), [#1025](https://github.com/microsoft/node-pty/issues/1025), [#437](https://github.com/microsoft/node-pty/issues/437), [#1007](https://github.com/microsoft/node-pty/issues/1007)).
   - Either way, ship a current ConPTY, as CodeShellManager does "so terminal replies reach your programs intact".
2. **Shims.** Resolve PATHEXT.
   - Run `.exe` directly. Run `.cmd` through `cmd.exe /d /v:off /c` (IT's approach).
   - Keep long arguments out of argv because of cmd's 8,191-character limit. Put settings JSON in a temp file and pass `--settings <file>`.
3. **Process lifetime.** Use one Job Object per session. Deliver Ctrl+C as `\x03` into ConPTY. Close the pseudoconsole explicitly on exit, which works around the node-pty #965 class of leak.
4. **Emulator.** Use xterm.js with custom OSC handlers. Run exactly one component that answers terminal queries.
5. **Shell choice.**
   - **Tauri 2** gives a Rust daemon, small binaries and WebView2. The ACP Rust SDK and the Codex protocol are both Rust.
   - **Electron** is the speed path: the TS Agent SDK, ACP TS SDK and node-pty run in-process.
   - **Don't fork Windows Terminal or IT** (both MIT). That means competing head-on with Microsoft's fork and carrying a heavy C++/WinUI merge burden.
6. **Durability.** The daemon outlives the UI. Updates restart the UI first and restart the daemon only when idle (lesson from Orca #8261 in the prior report). For Claude, offer "run as Claude background session" (`--bg` + `attach`) so even a daemon crash doesn't lose work.
7. **Safe file access.** Prefer official commands. Open files read-only with full share flags. Never open SQLite DBs (`~/.codex/*.sqlite`) or credential files.
   - **Paths:** `%USERPROFILE%\.claude`, `%USERPROFILE%\.claude.json`, `%USERPROFILE%\.codex` (`CODEX_HOME`), `%USERPROFILE%\.agents\skills`, `%USERPROFILE%\.gemini`, `%ProgramData%\OpenAI\Codex`, `C:\ProgramData\gemini-cli`, and `\\wsl.localhost\<distro>\home\<user>\...` for WSL.
   - **Robustness:** use `USERPROFILE` when `HOME` is unset, and handle 8.3 short paths.
8. **Signing.** Apply to the SignPath Foundation early ([signpath.org](https://signpath.org/)). Peers report a long wait: openwong2kim/wmux and Termexo are still pending. Ship through winget and Chocolatey meanwhile, because package managers avoid the SmartScreen prompt (wmux README). Watch for Smart App Control blocks.

---

## 8. Risks

| Risk | Evidence | Mitigation |
|---|---|---|
| **API churn: Codex** | App-server is "[experimental]" (CLI help) and its ws transport is "experimental and unsupported"; `codex mcp-server` removed; `notify` "will soon be deprecated" ([#19921](https://github.com/openai/codex/issues/19921)); rollouts migrating to thread history | Generate types from the installed binary at runtime; feature-detect methods; keep the OSC 7501 and hook fallbacks |
| **API churn: Claude** | Transcript format "internal ... changes between versions"; `~/.claude/jobs` "not a stable interface"; fast release cadence (2.1.3xx) | Use only documented interfaces (hooks, `agents --json`, statusline, `plugin list --json`, stream-json `capabilities`) |
| **API churn: ACP** | v2 beta in flux; adapters ship daily (claude-agent-acp needs Claude ≥ 2.1.328) | Pin adapter versions; run acp-tck in CI |
| **ToS: Claude Agent SDK** | "Anthropic does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK"; Commercial Terms apply; no "Claude Code" branding ([overview](https://code.claude.com/docs/en/agent-sdk/overview.md)) | Native-PTY mode runs the user's own `claude` (inferred: not "offering login"). Claude ACP/SDK mode defaults to API key. Name the integration "Claude" or "Claude Agent", not "Claude Code" |
| **ToS: Codex app-server** | "Enterprise integrations should contact OpenAI to be added to a known clients list"; set `clientInfo.name` ([app-server](https://learn.chatgpt.com/docs/app-server)); the separate "Sign in with ChatGPT" program is for apps that *use a plan* ([SIWC](https://learn.chatgpt.com/docs/sign-in-with-chatgpt.md)) | Spawn the user's own `codex` (their `auth.json`); set an honest `clientInfo`; ask OpenAI before public launch |
| **Hook side effects** | IT #1453 (hooks break other harnesses), #1448 (crash in Antigravity), #1425 and #1466 (false states) | Per-launch injection only; env-guarded no-op; precise matchers; uninstall-free design |
| **Licensing** | Pane AGPL+7(b), Toad AGPL, opcode AGPL, magent AGPL: don't copy code. codex-acp NOASSERTION: review. node-pty license "Other" (MIT-style). Herdr and IT are permissive (Apache-2.0 and MIT) | Pick a permissive license (MIT or Apache-2.0); keep adapters as spawned subprocesses, not vendored code |
| **Competition** | Microsoft IT (Store, Windows-native, ACP + hooks + OSC 7501); Herdr (YC, 55k stars, Windows beta); wmux | Differentiate on the inbox, inventory, telemetry cost, hook hygiene, worktree/handoff and pure-connector stance; consider interoperating with herdr's report protocol |
| **Quota** | `-p` / SDK may cost more quota per token ([#97074](https://github.com/anthropics/claude-code/issues/97074), user report) | Default to interactive PTY for subscription users |

---

## 9. Open questions

1. Can a connector attach a second app-server client to the Codex **shared daemon** and receive or answer `requestApproval` for a thread the user drives in the TUI (`--remote`)? Needs a spike with 0.174. Check `codex app-server proxy` and `thread/loaded/list`.
2. Does Anthropic consider a third-party app that launches the user's installed `claude` in a PTY and injects hooks via `--plugin-dir` compliant? I believe yes, since nothing is "offered" (inferred). Ask Anthropic, and also ask whether Zed and JetBrains' claude-agent-acp subscription use is "previously approved".
3. OSC 7501 adoption: does Claude emit `blocked:kind=permission` and `msg`? IT notes the release notes "do not establish `msg`, blocking kinds or all five states". Gemini support is unknown.
4. `claude agents --json` and the supervisor on **native Windows**: is this fully supported? The docs show only a `taskkill` troubleshooting line.
5. Is there a timeout cap for a `PermissionRequest` http hook that waits on a human (hook `timeout` maximum)? I didn't read this in the excerpt.
6. Does `gemini --acp` load extensions, GEMINI.md and skills identically to interactive mode? (inferred yes; unverified)
7. Copilot CLI hook payloads and whether `preToolUse` can *approve* (partly verified via search snippets).
8. Herdr's Windows maturity and the license and terms of its report protocol. Is compatibility worth it?
9. ACP Rust crate versioning (crates.io 5.7.0 vs the GitHub "Rust Crate v1.23.1" tag) and which crate is canonical.
10. SignPath Foundation's current eligibility rules and queue time (terms page not read).
11. Product name: still blocked by asheshgoplani/agent-deck. An "AgentDeck" mobile app is also listed among ACP clients ([clients](https://agentclientprotocol.com/overview/clients)).

---

## 10. Sources

**Claude Code (official):**
- [docs index](https://code.claude.com/docs/llms.txt)
- [hooks](https://code.claude.com/docs/en/hooks.md)
- [headless](https://code.claude.com/docs/en/headless.md)
- [sessions](https://code.claude.com/docs/en/sessions.md)
- [agent view](https://code.claude.com/docs/en/agent-view.md)
- [statusline](https://code.claude.com/docs/en/statusline.md)
- [monitoring](https://code.claude.com/docs/en/monitoring-usage.md)
- [terminal-config](https://code.claude.com/docs/en/terminal-config.md)
- [skills](https://code.claude.com/docs/en/skills.md)
- [plugins](https://code.claude.com/docs/en/plugins/overview.md)
- [memory](https://code.claude.com/docs/en/memory.md)
- [setup](https://code.claude.com/docs/en/setup.md)
- [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview.md)
- [SDK permissions](https://code.claude.com/docs/en/agent-sdk/permissions.md)
- [SDK Claude Code features](https://code.claude.com/docs/en/agent-sdk/claude-code-features.md)
- [issue #97074](https://github.com/anthropics/claude-code/issues/97074)
- Local `claude --help`, `claude agents|plugin|mcp --help` (2.1.339)

**Codex (official):**
- [app-server](https://learn.chatgpt.com/docs/app-server)
- [hooks](https://learn.chatgpt.com/docs/hooks)
- [config reference](https://learn.chatgpt.com/docs/config-file/config-reference.md)
- [non-interactive](https://learn.chatgpt.com/docs/non-interactive-mode.md)
- [mcp-server removal](https://learn.chatgpt.com/docs/mcp-server.md)
- [SDK](https://learn.chatgpt.com/docs/codex-sdk.md)
- [skills](https://learn.chatgpt.com/docs/build-skills.md)
- [custom prompts](https://learn.chatgpt.com/docs/custom-prompts.md)
- [Windows sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox.md)
- [Sign in with ChatGPT](https://learn.chatgpt.com/docs/sign-in-with-chatgpt.md)
- [openai/codex](https://github.com/openai/codex), including `codex-rs/app-server-protocol/src/protocol/common.rs`
- [issue #19921](https://github.com/openai/codex/issues/19921)
- [zed-industries/codex-acp](https://github.com/zed-industries/codex-acp)
- [agentclientprotocol/codex-acp](https://github.com/agentclientprotocol/codex-acp)
- Local `codex --help` and subcommand help (0.174.0)

**Gemini CLI (official):**
- [hooks reference](https://geminicli.com/docs/hooks/reference/)
- [headless](https://geminicli.com/docs/cli/headless)
- [configuration](https://geminicli.com/docs/reference/configuration)
- [extensions](https://geminicli.com/docs/extensions)
- [skills](https://geminicli.com/docs/cli/skills)
- [google-gemini/gemini-cli](https://github.com/google-gemini/gemini-cli)
- Local `gemini --help` (0.55.1)

**Other agents:**
- [OpenCode server](https://opencode.ai/docs/server/)
- [OpenCode plugins](https://opencode.ai/docs/plugins/)
- [Copilot CLI hooks reference](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-hooks-reference)
- [Amp streaming JSON](https://ampcode.com/docs/cli/streaming-json)
- [Amp execute mode](https://ampcode.com/docs/cli/execute-mode)
- [Aider](https://github.com/Aider-AI/aider)
- [Qwen Code](https://github.com/QwenLM/qwen-code)

**Standards:**
- [ACP repo](https://github.com/agentclientprotocol/agent-client-protocol), including `schema/v1/meta.json`, `meta.unstable.json` and `schema.json`
- [ACP overview](https://agentclientprotocol.com/protocol/overview)
- [ACP agents](https://agentclientprotocol.com/overview/agents)
- [ACP clients](https://agentclientprotocol.com/overview/clients)
- [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp)
- [agents.md](https://agents.md/)
- [agentskills.io](https://agentskills.io/)
- [OSC 7501 Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status)

**Competitors:**
- [microsoft/intelligent-terminal](https://github.com/microsoft/intelligent-terminal): [agent-profiles.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/agent-profiles.md), [program-status.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/program-status.md), [osc-7501-quickstart.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/osc-7501-quickstart.md), [faq.md](https://github.com/microsoft/intelligent-terminal/blob/main/doc/faq.md)
- Intelligent Terminal issues: [#1096](https://github.com/microsoft/intelligent-terminal/issues/1096), [#1369](https://github.com/microsoft/intelligent-terminal/issues/1369), [#1425](https://github.com/microsoft/intelligent-terminal/issues/1425), [#1448](https://github.com/microsoft/intelligent-terminal/issues/1448), [#1453](https://github.com/microsoft/intelligent-terminal/issues/1453), [#1466](https://github.com/microsoft/intelligent-terminal/issues/1466), [#1472](https://github.com/microsoft/intelligent-terminal/issues/1472)
- [herdrdev/herdr](https://github.com/herdrdev/herdr), [herdr agents](https://herdr.dev/docs/agents/), [add herdr support](https://herdr.dev/docs/add-herdr-support/), [herdr-app](https://github.com/herdrdev/herdr-app)
- Herdr on Hacker News: [48756578](https://news.ycombinator.com/item?id=48756578), [49201003](https://news.ycombinator.com/item?id=49201003), [50298436](https://news.ycombinator.com/item?id=50298436)
- [openwong2kim/wmux](https://github.com/openwong2kim/wmux), [amirlehmam/wmux](https://github.com/amirlehmam/wmux), [kevmtt/wmux](https://github.com/kevmtt/wmux)
- [umage-ai/CodeShellManager](https://github.com/umage-ai/CodeShellManager)
- [gemron/Termexo](https://github.com/gemron/Termexo)
- [magent on PyPI](https://pypi.org/project/magent-multi-ai-agents-manager/)
- [greenfield-inc/Pane](https://github.com/greenfield-inc/Pane)
- [stablyai/orca](https://github.com/stablyai/orca)

**Windows tech:**
- [microsoft/node-pty](https://github.com/microsoft/node-pty) and issues [#437](https://github.com/microsoft/node-pty/issues/437), [#965](https://github.com/microsoft/node-pty/issues/965), [#1007](https://github.com/microsoft/node-pty/issues/1007), [#1025](https://github.com/microsoft/node-pty/issues/1025)
- [wezterm/wezterm](https://github.com/wezterm/wezterm) and issue [#4206](https://github.com/wezterm/wezterm/issues/4206)
- [aymanbagabas/go-pty](https://github.com/aymanbagabas/go-pty)
- [xtermjs/xterm.js](https://github.com/xtermjs/xterm.js)
- [tauri-apps/tauri](https://github.com/tauri-apps/tauri)
- [electron/electron](https://github.com/electron/electron)
- [microsoft/terminal](https://github.com/microsoft/terminal)
- [signpath.org](https://signpath.org/)

**Ecosystem:** see `6_ecosystem_repos.md`. The key repos are ccusage, agentsview, splitrail, ccstatusline, cc-switch, vercel-labs/skills, claude-plugins-official, acpx and cc-hooks-ts, plus npm registry and crates.io searches.

**Prior research:** `research/competitive-landscape.md`, §§3, 5, 7, 8, 9.
