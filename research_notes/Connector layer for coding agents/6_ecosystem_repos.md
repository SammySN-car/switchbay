# Workstream 6: Ecosystem - reusable tools and repos (2026-12-08)

Method: `gh search repos` (sorted by stars) for "claude code codex manager", "multi agent terminal", "ACP client", "agent orchestrator windows", "claude code hooks dashboard", "agent skills manager", "ccusage", "claude code usage tracker", "claude code statusline", "claude code notification hook", "codex app-server client", awesome-lists, "herdr"; direct `gh api repos/...` for known names; npm registry search (`agent-client-protocol`, `claude-code-hooks`, `codex app-server`); crates.io (`agent-client-protocol`); Hacker News Algolia (2026 stories). All metrics from these APIs on 2026-12-08. Reddit/DEV not searched in depth (time); HN used instead. "Last update" = GitHub `pushed_at`.

Verdict key: **Reuse** = depend on it / embed (license-compatible); **Integrate** = interoperate with it as a peer (read its output, speak its protocol); **Learn** = study only (license or scope mismatch).

## A. Major competitor missed by the first pass: Herdr
| Repo | License | Stars | Updated | What it does | Verdict |
|---|---|---|---|---|---|
| herdrdev/herdr | Apache-2.0 | 54,811 | 2026-12-05 (v0.9.5 2026-10-14 + previews) | Rust "runtime your coding agents live on": background server keeps terminals alive, working/blocked/idle per pane (screen "detection manifests" + agent self-reports via `herdr pane report-agent` / socket `pane.report_agent`, env `HERDR_PANE_ID`, `HERDR_SOCKET_PATH`), multi-machine over SSH, plugins marketplace; "herdr doesn't wrap or replace them; it owns their terminals"; Windows install script + "windows beta" doc (README; https://herdr.dev/docs/agents/, /docs/add-herdr-support/). HN: 404 pts "Herdr: One terminal to rule them all" (2026-07-02), "joining Y Combinator. The runtime stays open" (2026-08-06), "released native app" (2026-10-30) | **Integrate/Learn** - closest philosophical match (connector), strong momentum; Windows is beta |
| herdrdev/herdr-app | Apache-2.0 | 4,014 | 2026-12-08 | Desktop app for herdr; Windows x64 installer (`irm .../install.ps1 | iex`, Win10 1803+) | Learn; direct competitor on Windows |
| sheprd-labs/sheprd | Apache-2.0 | 2,415 | 2026-12-08 | Native Rust/GPUI client for Herdr on macOS/Linux/Windows; worktrees, chat, review | Learn |
| ovis-sh/ovis | MIT | 2,370 | 2026-12-08 | Desktop/phone/browser chat with local Claude Code/Codex; answer with a tap; requires herdr 0.9+ | Learn |
| AltanS/collie | MIT | 1,744 | 2026-12-08 | Mobile app for Herdr and Rex | Learn |

## B. Protocol building blocks (ACP, app-server)
| Repo / package | License | Stars | Updated | What | Verdict |
|---|---|---|---|---|---|
| agentclientprotocol/agent-client-protocol | Apache-2.0 | 4,839 | 2026-12-08 | Spec + schema (v1.36.1; v2.0.0-beta.5) | **Reuse** (schema) |
| agentclientprotocol/typescript-sdk (`@agentclientprotocol/sdk` 2.13.2 on npm) | Apache-2.0 | 279 | 2026-12-08 | ACP client/agent SDK | **Reuse** |
| agentclientprotocol/rust-sdk (crate `agent-client-protocol`, crates.io max_version 5.7.0, 7.3M downloads; GitHub release tag says "Rust Crate v1.23.1" - version numbering mismatch, unverified) | Apache-2.0 | 257 | 2026-12-07 | Rust SDK | **Reuse** (if Rust daemon) |
| agentclientprotocol/python-sdk, kotlin-sdk, java-sdk | Apache-2.0 | 357/102/86 | 2026-11/12 | SDKs | - |
| agentclientprotocol/claude-agent-acp | Apache-2.0 | 2,846 | 2026-12-08 | Claude Agent SDK -> ACP; Windows binaries; `/plugin`, `/mcp` shims | **Reuse** (spawn as subprocess) - mind Anthropic SDK auth terms |
| agentclientprotocol/codex-acp | NOASSERTION | 618 | 2026-12-08 | Codex app-server -> ACP | **Integrate** (spawn); check license file before bundling |
| agentclientprotocol/acp-tck | Apache-2.0 | 8 | 2026-12-07 | Test compatibility kit | Reuse in CI |
| agentclientprotocol/registry | Apache-2.0 | 493 | 2026-12-08 | Agent registry (launch commands) | **Integrate** (agent discovery list) |
| openclaw/acpx (npm `acpx` 0.23.0) | MIT | 3,517 | 2026-12-08 | "Headless CLI client for the Agent Client Protocol" | Learn / reuse pieces |
| batrachianai/toad | AGPL-3.0 | 3,527 | 2026-05-26 | Textual multi-agent ACP TUI | Learn only (AGPL) |
| @pwrdrvr/codex-app-server-protocol (npm 0.174.0, 2026-12-07) | (npm) | - | 2026-12-07 | TS types generated from `codex app-server generate-ts` per Codex version | Learn - better to generate types yourself from the installed `codex` |
| @pushary/codex-app-server (npm 0.5.0) | - | - | 2026-12-07 | "Partner approvals for live Codex app-server sessions" | Learn (validates the approval-inbox idea) |
| jamestut/codex-multiplexer | none | 1 | 2026-11-19 | Lets multiple local app-server clients share one Codex | Learn |
| openai/codex-plugin-cc | Apache-2.0 | 35,801 | 2026-07-08 | Use Codex from inside Claude Code (official OpenAI plugin) | Integrate (shows vendors already bridge each other via plugins) |

## C. Session/transcript viewers and search
| Repo | License | Stars | Updated | What | Verdict |
|---|---|---|---|---|---|
| kenn-io/agentsview | MIT | 6,656 | 2026-12-08 | Local-first session search, analytics, token/cost across many agents, worktree mapping (v0.50.0) | **Integrate** (link out / import) or Learn |
| jazzyalex/agent-sessions | MIT | 967 | 2026-12-04 | macOS app to browse/search/resume sessions of several agents | Learn (macOS) |
| daaain/claude-code-log | MIT | 1,284 | 2026-12-06 | Claude JSONL -> HTML/Markdown | Learn (parses an "internal" format) |
| d-kimuson/claude-code-viewer | MIT | 1,306 | 2026-08-18 | Web Claude Code client/viewer | Learn |
| furkankly/zoetrope | MIT | 1,238 | 2026-11-03 | Live flow graph of a Claude Code/Codex session | Learn |
| disler/claude-code-hooks-multi-agent-observability | none | 1,587 | 2026-02-08 | Hook events -> server -> dashboard | Learn (canonical hook-bridge pattern; no license -> no code reuse) |

## D. Cost / usage trackers
| Repo | License | Stars | Updated | What | Verdict |
|---|---|---|---|---|---|
| ccusage/ccusage (`npx ccusage`) | MIT | 19,785 | 2026-12-08 | Token/cost reports from local agent logs | **Integrate** (offer "open in ccusage"; or reuse its parsers as optional dependency) |
| Piebald-AI/splitrail | MIT | 235 | 2026-12-05 | Cross-platform real-time token tracker for Gemini/Qwen, Claude, Codex, Cline, Copilot... | Reuse/Learn (multi-agent parsers) |
| cobra91/better-ccusage | MIT | 96 | 2026-11-23 | ccusage variant for more agents | Learn |
| Maciek-roboblog/Claude-Code-Usage-Monitor | MIT | 8,834 | 2026-07-05 | Real-time usage + predictions | Learn |
| itvincent-git/codex-usage-desktop | MIT | 69 | 2026-12-08 | Codex quota monitor macOS+Windows | Learn |
| sculptdotfun/viberank | MIT | 121 | 2026-12-01 | Usage leaderboard | Not relevant |
Note: these mostly parse transcript files that vendors call internal. Prefer official numbers (Claude statusline `cost`/`rate_limits`, OTel `claude_code.cost.usage`; Codex `thread/tokenUsage/updated`, `account/rateLimits/read`; Gemini `result` stats) and offer ccusage-style history as optional.

## E. Statusline tools (Claude)
| Repo | License | Stars | Updated | Verdict |
|---|---|---|---|---|
| sirmalloc/ccstatusline | MIT | 13,757 | 2026-12-07 | **Integrate**: users already run these; connector must *chain* the user's statusLine rather than replace it |
| Haleclipse/CCometixLine (Rust) | none in API | 3,584 | 2026-11-01 | Integrate (chain) |
| nilbuild/claude-statusline, GaoSSR/best-claude-hud, leeguooooo/claude-code-usage-bar, Astro-Han/claude-pace | MIT/Apache | 1,400 / 1,000 / 397 / 248 | 2026 | Integrate (chain) |

## F. Skills / plugins / config managers
| Repo | License | Stars | Updated | What | Verdict |
|---|---|---|---|---|---|
| farion1231/cc-switch | MIT | 159,912 | 2026-12-08 | "All-in-One Manager for Claude Code, Claude Desktop, Codex, Gemini CLI, Grok Build, OpenCode..." - switch API providers, manage MCP, Skills, Prompts across agents (edits each agent's own config files) | **Learn / coexist** - huge install base; a connector must not fight it (read-only inventory first, detect cc-switch-managed files) |
| vercel-labs/skills (`npx skills`) | MIT | 42,819 | 2026-12-07 | CLI for the open skills ecosystem; installs to OpenCode, Claude Code, Codex, Cursor and "75 more" | **Integrate** (shell out for install/sync; don't reinvent) |
| anthropics/claude-plugins-official | Apache-2.0 | 49,424 | 2026-12-08 | Official Claude plugin directory | Integrate (marketplace browsing via `claude plugin list --available --json`) |
| oliwier-xiao/agent-skills-manager | MIT | 10 | 2026-10-05 | "Every skill, plugin and MCP server Claude Code, OpenCode and Codex load, in one searchable" view | Learn (exact "unified inventory" idea, tiny) |
| beautyfree/skiller, umutbozdag/agent-skills-manager, lasoons/AgentSkillsManager | other/MIT | 56/45/90 | 2026 | Skill sync dashboards | Learn |
| Awesome lists: hesreallyhim/awesome-claude-code (59,651), VoltAgent/awesome-agent-skills (37,914), VoltAgent/awesome-claude-code-subagents (27,012), composio-community/awesome-codex-skills (17,548), hashgraph-online/awesome-codex-plugins (1,657), karanb192/awesome-claude-code-mods (1,137), RoggeOhta/awesome-codex-cli (599) | various | - | 2026 | Discovery sources | Link from UI |

## G. Hook / notification bridges
| Repo / package | License | Stars | What | Verdict |
|---|---|---|---|---|
| cc-hooks-ts (npm 2.1.337, 2026-12-08) | - | - | Type-safe Claude hook authoring, versioned with Claude Code | **Reuse** for hook payload types |
| eyalzh/claude-code-toast, kmio11/cc-notification, jiunbae/aily | MIT/none | 18/6/6 | Notification-hook scripts (macOS/Discord) | Learn |
| microsoft/intelligent-terminal `wt-agent-hooks@wt-local` | MIT | (2,337) | Claude plugin + hooks for session tracking; see IT issues #1453/#1448/#1425 | **Learn** (what not to do: global install, `.*` matcher) |
| magent (`magent hooks install`, AGPL-3.0, PyPI 3.24.1) | AGPL-3.0 | - | Hook-written state records | Learn only |

## H. Multi-agent terminals and managers (beyond prior report)
| Repo | License | Stars | Updated | Notes | Verdict |
|---|---|---|---|---|---|
| openwong2kim/wmux | MIT | 474 | 2026-12-08 | Electron + daemon, Fleet attention list, iOS approvals | Learn / competitor |
| umage-ai/CodeShellManager | MIT | 27 | 2026-12-08 | WPF + xterm.js + bundled ConPTY, pure connector | Learn (closest in spirit) |
| gemron/Termexo | MIT | 125 | 2026-12-07 | Tauri 2, MCP control of agent terminals | Learn |
| NekoApocalypse/Vibe99, GeronimoDiClemente/raven-nest, butterlatte-zhang/vigil, yyhezkel/ymux | other/GPL | 60/33/26/10 | 2026 | Small multi-agent terminals | Ignore |
| winfunc/opcode (ex-claudia) | AGPL-3.0 | 22,495 | 2026-11-06 | Claude Code GUI with its own agents | Learn only |
| kbwo/ccmanager | MIT | 1,284 | 2026-12-03 | Per-agent screen state detectors with tests | **Reuse** (MIT detectors as fallback) |
| Superlogical Rex (terminal; author of OSC 7501 Program Status Protocol) | n/a (no public repo found) | - | spec rev 0.4 2026-10-10 | https://www.superlogical.com/rex/docs/build/program-status | **Integrate** (implement OSC 7501 in our emulator) |

## Shortlist to actually use
1. `@agentclientprotocol/sdk` or Rust `agent-client-protocol` + `claude-agent-acp` + `codex-acp` (ACP mode).
2. Types generated from the installed `codex app-server generate-ts` (Codex observer mode).
3. `cc-hooks-ts` types for Claude hook payloads.
4. ccmanager's MIT detector logic as last-resort screen fallback.
5. OSC 7501 (implement), OSC 9/777 (implement) in the xterm.js host.
6. Shell out to `npx skills`, `claude plugin ...`, `codex plugin ...`, `gemini extensions ...` for any install action; link out to ccusage/agentsview for deep history.
