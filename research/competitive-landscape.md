# Agent Deck: Competitive Landscape of Multi-Agent Coding Managers

**Date:** 2026-12-08
**Prepared for:** the planned open-source "Agent Deck" project, a terminal/desktop app that runs several AI coding-agent CLIs (Claude Code, Codex CLI, Gemini CLI, OpenCode, Aider, Amp and others) side by side.
**Builder context:** Windows 11. Windows support is weighted heavily throughout.

## Scope

This report covers tools whose main job is running and supervising several coding-agent sessions at once: TUIs, desktop apps, web UIs and agent-aware terminals. It also covers the baselines (tmux, Zellij, psmux) and the built-in multi-agent features of Claude Code, Codex, VS Code and Cursor (now Grok Build). Single-agent IDEs and pure cloud agent platforms are mentioned only where they compete for the same user.

## Methodology

- **Primary sources first.** Repo metadata (stars, last push, license, latest release, open issues) was pulled live from the GitHub API with `gh` on 2026-12-08. Feature claims come from each project's README, official docs or official site. Weaknesses come from each project's issue tracker; issues are cited by URL.
- **Secondary sources** (news articles, comparison blogs) were used only to find tool names and to corroborate events such as acquisitions. Where a claim rests only on a secondary source, it is marked **(secondary)**. Claims that could not be checked are marked **unverified**.
- **Caveats.**
  - The GitHub "open issues" count includes open pull requests.
  - Some repos show unusual numbers. stablyai/orca reports 165,867 stars and issue numbers above #60,000. Those are the API's values, but they are far above everything else in the category, so treat them with caution (see [Open questions](#9-open-questions--things-to-verify)).
  - Several sites (conductor.build, the Codex app page, the Paradev agent docs) were read through a summarizing fetcher. Pricing details that were not on the fetched page are marked unknown.
  - Feature-matrix cells reflect what the primary docs say. "?" means the docs didn't say, not that the feature is missing.

---

## 1. Executive summary

### Key findings

1. **The name "Agent Deck" is already taken by an active project in this exact category.** [asheshgoplani/agent-deck](https://github.com/asheshgoplani/agent-deck) is an MIT-licensed Go/Bubble Tea + tmux TUI with 1,375 stars. Its tagline is "Terminal session manager for AI coding agents. One TUI for Claude, Gemini, OpenCode, Codex, and more." It released v1.16.44 on 2026-12-06, and its README says it works on Windows only through WSL. **Rename before launch, or at least decide deliberately.**
2. **The category is consolidating and churning quickly.**
   - **Conductor**, the best-known Mac app, was acquired by Meta on 2026-11-04. Conductor Cloud shut down on 2026-11-20, and the desktop app's core features are only promised "until early next year" ([TechCrunch](https://techcrunch.com/2026/11/04/meta-acquires-ai-coding-startup-conductor/)).
   - **Vibe Kanban**'s company (bloop) shut down. Since April 2026 the project has been community-maintained and local-only ([announcement](https://www.vibekanban.com/blog/shutdown)).
   - **Crystal** was deprecated in Feb 2026 in favour of **Nimbalyst** ([README](https://github.com/stravu/crystal)).
   - **Superset** was renamed **Paradev**, **Mux** became **Xum** after a trademark complaint, **Auto-Claude** became **Aperant**, **Emdash** moved new work to a cloud "Emdash 2.0", and **1Code** was archived.
   - **Cursor** was acquired by SpaceX/xAI and renamed **Grok Build** on 2026-11-30 (secondary: [The New Stack](https://thenewstack.io/spacex-cursor-grok-build/)). Cursor's worktree docs now redirect to [docs.grok.com](https://docs.grok.com/build/agents-window/configuration/worktrees).
3. **The commercial leaders are Electron desktop apps with paid tiers.** Orca, Paradev, Nimbalyst, Emdash and Pane all share the same feature set: worktree per task, sidebar status, diff review with line comments sent back to the agent, in-app browser, and mobile companion. Paradev puts mobile, remote access and automations behind Pro ([README](https://github.com/ParadevAI/Paradev)).
4. **Windows is still the weakest platform in the category.**
   - **WSL-only or none:** the tmux-based TUIs (Claude Squad, dmux, Agent Deck (asheshgoplani), tmux-ide, dux, WaitAgent's tmux path), cmux (macOS only), Conductor (macOS only), Paradev ("Windows: not yet available") and Sculptor.
   - **Native Windows:** Orca, Emdash Classic, Nimbalyst, Pane, wmux, CodexFlow, Maestro, Aperant, agent-manager (via psmux) and WaitAgent (via ConPTY and a bundled MSYS2).
   - **Even native apps have a long tail of Windows bugs:** `.cmd` shim spawning, Ctrl+V paste, orphaned child processes, WSL path translation, unsigned binaries flagged by antivirus, and auto-updaters.
5. **"Which agent needs me?" is the core value, and nobody does it reliably.** There are two methods. Screen-scraping is used by Claude Squad and ccmanager. Agent hooks are used by Paradev, Emdash, wmux, Agent Deck (asheshgoplani) and tmux-ide. Both produce false or missed states: [cmux #1027](https://github.com/manaflow-ai/cmux/issues/1027) (45 upvotes), [Pane #1028](https://github.com/greenfield-inc/Pane/issues/1028), and [Paradev's own agent table](https://docs.paradev.com/supported-agents), which lists agents with no "needs input" state.
6. **The built-in options are now serious competitors, but each covers only one vendor.**
   - **Claude Code:** `claude agents` (agent view) has Needs-input/Working/Completed states, a background supervisor and automatic worktrees ([docs](https://code.claude.com/docs/en/agent-view.md)). The Desktop app runs natively on Windows with worktrees and diff review ([docs](https://code.claude.com/docs/en/desktop.md)).
   - **Codex:** the Codex app runs natively on Windows with a Windows sandbox and worktrees ([docs](https://learn.chatgpt.com/docs/windows/windows-app)).
   - **VS Code:** the Agents window runs Copilot, Claude or Codex harnesses ([docs](https://code.visualstudio.com/docs/copilot/agents/overview)).
   - **The gap left for Agent Deck:** cross-vendor, local-first, no account, and Windows-first.

### Top 5 gaps Agent Deck can target

1. **A Windows-native, terminal-first, no-tmux, no-WSL multi-agent manager that also handles WSL agents well.** Today you choose between Electron "IDE-like" apps (Orca, Pane, wmux) and Unix-only TUIs. A fast native TUI or light desktop app on ConPTY with first-class PowerShell, Git Bash and WSL panes is barely served. wmux is the closest, but it is Windows-only, Electron, and has 474 stars.
2. **Reliable attention detection across agents.** Combine hooks (Claude Code hooks, the Codex `notify` hook, OpenCode plugins) with a parsed virtual screen (xterm headless) and explicit per-agent detectors with tests, as ccmanager does in [`src/services/stateDetector/`](https://github.com/kbwo/ccmanager/tree/main/src/services/stateDetector). Show the user a confidence level. This is the #1 complaint in the category.
3. **Safe permission handling by default.** Several tools hardcoded `--dangerously-skip-permissions` and drew complaints: [dmux #7](https://github.com/standardagents/dmux/issues/7), [Paradev #2419](https://github.com/ParadevAI/Paradev/issues/2419), [cmux #3547](https://github.com/manaflow-ai/cmux/issues/3547). A unified "approval inbox" that answers a prompt without attaching, while respecting each agent's own permission model, is a clear differentiator. agent-manager and Pane are moving this way.
4. **Cross-agent handoff and context sharing that are agent-neutral.** Only a few tools (Paradev "Continue with another agent", Pane "Hand off a task", Maestro "@agent mentions", Orca chat↔terminal) do anything here, and most are tied to their own chat layer. A simple, file-based handoff (summary, diff and branch), and an `@pane` mechanism like Pane's "@mention Terminals", would be valued.
5. **Local-first, no login, no telemetry by default, and stable.**
   - **Login and cloud migration** drew complaints: [Vibe Kanban #2952](https://github.com/BloopAI/vibe-kanban/issues/2952), [#2812](https://github.com/BloopAI/vibe-kanban/issues/2812), [Paradev #2685](https://github.com/ParadevAI/Paradev/issues/2685).
   - **UI churn:** [Vibe Kanban #2687](https://github.com/BloopAI/vibe-kanban/issues/2687) "Bring back old UI".
   - **Abandonment:** [Claude Squad #214](https://github.com/smtg-ai/claude-squad/issues/214), [#250](https://github.com/smtg-ai/claude-squad/issues/250).
   - **Sudden shutdowns:** Conductor and Vibe Kanban.
   - A small, durable, permissively licensed tool that stays out of the way has a real audience.

---

## 2. Feature comparison matrix

Legend: ✅ yes · ❌ no · ⚠️ partial or limited · ? unknown or not documented.
Columns:
- **Win:** N = native, W = WSL only, ✗ = none.
- **tmux:** whether tmux is required.
- **WT:** git worktree isolation.
- **Attn:** needs-attention state.
- **Perm:** permission-prompt handling beyond plain passthrough.
- **Diff:** diff review.
- **Restore:** session persistence or restore.
- **Cost:** cost or token tracking.
- **Handoff:** cross-agent context sharing or handoff.
- **Remote:** remote or mobile access.
- **Secrets:** secret masking.

| Tool | Form | License | Win | tmux | Multi-agent | WT | Attn | Perm | Diff | Restore | Cost | Handoff | Remote | Secrets | Status (2026-12-08) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Claude Squad | TUI (Go) | AGPL-3.0 | ✗ (binary broken, [#275](https://github.com/smtg-ai/claude-squad/issues/275)) | ✅ | ✅ | ✅ | ⚠️ | ⚠️ autoyes | ✅ | ⚠️ pause/resume | ❌ | ❌ | ❌ | ❌ | Slow maintenance |
| Conductor | Desktop (Mac) | Closed | ✗ | ❌ | ✅ | ✅ | ✅ | ? | ✅ | ✅ | ? | ? | ❌ (cloud shut) | ? | Acquired by Meta, winding down |
| Crystal → Nimbalyst | Desktop (Electron) | MIT | N | ❌ | ⚠️ Codex/Claude (+alpha) | ✅ | ✅ | ✅ (in-app) | ✅ | ✅ | ? | ❌ | ✅ iOS | ? | Crystal deprecated; Nimbalyst active |
| Vibe Kanban | Web UI (Rust+TS, npx) | Apache-2.0 | ⚠️ N (buggy) | ❌ | ✅ 10+ | ✅ | ⚠️ | ? | ✅ inline comments | ✅ | ? | ❌ | ⚠️ tunnel | ? | Company shut down; community |
| dux | TUI (Rust) | MIT | W | ❌ | ✅ | ✅ | ? | ? | ✅ | ⚠️ opt crash recovery | ? | ❌ | ❌ | ? | Small, active |
| dmux | TUI (Node+tmux) | MIT | ✗ ([#85](https://github.com/standardagents/dmux/issues/85)) | ✅ | ✅ 11 | ✅ | ✅ (macOS notif) | ⚠️ | ⚠️ file browser diffs | ✅ | ❌ | ❌ | ❌ | ? | Active (last release Aug) |
| agent-manager | TUI (Go+tmux) | Apache-2.0 | N via psmux / W | ✅ (psmux on Win) | ✅ 14 | ✅ | ✅ | ✅ answer without attaching | ✅ + line comments | ✅ revive | ❌ (stated) | ✅ MCP delegation | ⚠️ SSH | ? | Very active |
| ccmanager | TUI (TS/Ink, Bun) | MIT | ? (unstated; WSL suggested) | ❌ | ✅ 9 | ✅ | ✅ | ✅ AI auto-approve (exp.) | ❌ | ✅ | ❌ | ⚠️ copies Claude session data | ❌ | ❌ | Active |
| MulmoTerminal | Web grid (Vue+node-pty) | MIT | N (psmux for persistence) | ⚠️ recommended | ✅ 7 | ✅ | ✅ | ? | ✅ | ✅ | ? | ❌ | ✅ browser + phone push | ? | Very active |
| cmux | Native mac terminal (Swift, libghostty) | GPL ("NOASSERTION") | ✗ ([#1012](https://github.com/manaflow-ai/cmux/issues/1012)) | ❌ | ✅ any | ❌ (not core) | ⚠️ flaky ([#1027](https://github.com/manaflow-ai/cmux/issues/1027)) | ❌ | ❌ | ✅ | ? | ❌ | ⚠️ SSH, cloud | ? | Very active |
| Warp | Agentic terminal (Rust) | AGPL client; cloud closed | N | ❌ | ✅ 16 CLIs | ? | ⚠️ (notif. Claude/Codex/OpenCode only) | ? | ✅ code review comments | ? | ? | ❌ | ✅ Remote Control | ? | Active |
| tmux-ide | TUI/GUI over tmux (TS) | MIT | W | ✅ (bundled 3.7c) | ✅ | ? | ✅ hooks + screen | ? | ? | ✅ | ? | ? | ⚠️ SSH | ? | Active |
| Orca | Desktop (Electron) + mobile | MIT | N | ❌ | ✅ 30+ | ✅ | ✅ | ? | ✅ line notes | ✅ | ✅ quota/est. cost | ⚠️ chat↔terminal, orchestrator | ✅ | ? | Very active, high issue churn |
| Paradev (ex-Superset) | Desktop (Electron) + mobile | MIT + paid plans | ✗ ("not yet available") | ❌ | ✅ | ✅ | ✅ | ✅ chat approve | ✅ | ✅ | ✅ usage page | ✅ "Continue with another agent" | ✅ (Pro) | ? | Very active |
| WaitAgent | TUI (Rust, ratatui) | ? (unset in API) | N (ConPTY + MSYS2) | ✅ on Unix | ✅ | ? | ✅ badges | ? | ? | ? | ? | ❌ | ⚠️ alpha remote | ? | Public alpha, 24 stars |
| Agent Deck (asheshgoplani) | TUI (Go+tmux) + web | MIT | W | ✅ | ✅ 15+ | ✅ | ✅ hooks | ✅ quick-approve | ? | ✅ fork/resume | ✅ cost dashboard | ⚠️ MCP/skills mgr | ✅ web UI, phone | ? | Very active, **name collision** |
| Emdash Classic | Desktop (Electron) | Apache-2.0 | N | ❌ (optional) | ✅ 9+ | ✅ | ✅ hooks | ⚠️ | ✅ + PR/CI | ✅ | ? | ❌ | ⚠️ SSH | ⚠️ keychain creds | Fixes only; new work is cloud 2.0 |
| Pane | Desktop (Electron) + phone | "NOASSERTION" | N | ❌ | ✅ any | ✅ | ✅ | ✅ Approvals via MCP | ✅ | ✅ | ? | ✅ handoff, @mention terminals | ✅ self-hosted | ✅ | Very active |
| wmux | Desktop (Electron), Windows-first | MIT | N (Windows+macOS) | ❌ | ✅ 7 integrated | ⚠️ | ✅ | ⚠️ answer from phone | ⚠️ Git view | ⚠️ layouts; opt-in agent restore | ? | ❌ | ✅ Remote Console | ❌ | Active |
| CodexFlow | Desktop (Electron) | Apache-2.0 | N + WSL | ❌ | ✅ 5 + custom | ✅ | ⚠️ completion notif. | ? | ✅ | ✅ one-click resume | ✅ usage/quota | ⚠️ history center | ❌ | ? | Active, 84 stars |
| Maestro | Desktop (Electron) | AGPL-3.0 | N | ❌ | ✅ 7 | ✅ | ✅ | ? | ✅ | ✅ | ✅ dashboard | ✅ @agent mentions, group chat | ✅ QR web | ? | Active |
| Xum (ex-Mux, Coder) | Desktop + server | AGPL-3.0 | ⚠️ (README lists mac/Linux; Windows issues exist) | ❌ | ⚠️ own agent loop, multi-model | ✅ | ✅ | ? | ✅ | ? | ✅ | ❌ | ⚠️ server mode | ? | Active |
| Sculptor (Imbue) | Desktop | MIT | ✗ | ❌ | ⚠️ Claude, Pi + any terminal | ✅ | ? | ? | ✅ | ? | ? | ⚠️ add agent to workspace | ⚠️ container (exp.) | ? | Research preview |
| Happy | CLI + mobile + desktop | MIT | N (desktop) | ❌ | ⚠️ Claude/Codex/Grok (+ACP) | ? | ✅ push | ✅ from phone | ? | ✅ | ? | ⚠️ subagents any model | ✅ E2E mobile | ? | Active |
| CloudCLI (claudecodeui) | Web/desktop UI | AGPL-3.0 | N (download) | ❌ | ⚠️ Claude/Cursor/Codex/OpenCode | ❌ | ? | ? | ⚠️ git explorer | ✅ | ? | ❌ | ✅ | ? | Active |
| Aperant (ex-Auto-Claude) | Desktop (Electron) | AGPL-3.0 | N | ❌ | ⚠️ Claude-centric | ✅ | ? | ? | ✅ | ? | ? | ❌ | ❌ | ? | 2.x maintenance; 3.0 private |
| workmux | CLI (Rust) over tmux/Zellij | MIT | ✗ | ✅ | ✅ | ✅ | ⚠️ status view | ❌ | ❌ | ✅ resurrect | ❌ | ❌ | ❌ | ❌ | Active |
| Toad | TUI (Python/Textual, ACP) | AGPL-3.0 | W ("on the roadmap") | ❌ | ✅ via ACP | ❌ | ? | ✅ ACP permission UI | ⚠️ | ? | ? | ❌ | ❌ | ? | Stale since May 2026 |
| tmux / Zellij / psmux | Multiplexers | ISC-style / MIT / MIT | tmux ✗; Zellij N since v0.44; psmux N | n/a | any | ❌ | ❌ | ❌ | ❌ | ✅ | ❌ | ❌ | ⚠️ SSH | ❌ | Active |
| Claude Code (agent view / teams / Desktop) | Built-in | Proprietary | N (CLI, Desktop) | ⚠️ teams split panes need tmux/iTerm2 | ❌ Claude only (+ shell jobs) | ✅ | ✅ | ✅ native | ✅ Desktop | ✅ | ✅ (own usage) | ⚠️ cross-session messaging | ✅ Remote Control, web | ? | Active |
| Codex app / cloud | Built-in | Proprietary (CLI is open source) | N (+WSL2 mode) | ❌ | ❌ Codex only | ✅ | ✅ | ✅ sandbox | ✅ | ✅ | ⚠️ | ❌ | ✅ cloud | ? | Active |
| VS Code Agents window | Built-in | MIT core / Copilot proprietary | N | ❌ | ⚠️ Copilot, Claude, Codex harnesses | ✅ | ✅ inbox triage | ✅ | ✅ | ✅ | ? | ⚠️ | ✅ via GitHub | ? | Active |
| Grok Build (ex-Cursor) | Built-in IDE + TUI | Proprietary | N | ❌ | ⚠️ own harness, multi-model | ✅ (cap 25) | ✅ | ✅ | ✅ | ✅ | ? | ❌ | ? | ? | Just renamed (2026-11-30) |

---

## 3. Per-tool deep dives

> Repo numbers are from the GitHub API on 2026-12-08: stars, last push (`pushed_at`), latest release and open issues (which include PRs).

### 3.1 Claude Squad (`smtg-ai/claude-squad`)

- **What it is:** A terminal app ("`cs`") that "manages multiple Claude Code, Codex, Gemini (and other local agents including Aider) in separate workspaces" ([README](https://github.com/smtg-ai/claude-squad)).
- **Stack:** Go, Bubble Tea TUI, `creack/pty`, tmux and git worktrees ([go.mod](https://github.com/smtg-ai/claude-squad/blob/main/go.mod), "How It Works" in the README).
- **License and price:** AGPL-3.0, free.
- **OS:** macOS and Linux. It requires tmux and `gh` (README "Prerequisites"). A Windows build is published, but on native Windows it **fails on the first `n new`** because `creack/pty` is unsupported there ([#275](https://github.com/smtg-ai/claude-squad/issues/275), open). There is also messy output in Windows Terminal ([#243](https://github.com/smtg-ai/claude-squad/issues/243)). In practice it is WSL only.
- **Agents:** Any program passed with `-p`. It has profiles for claude, codex, aider and gemini.
- **Features:**
  - Worktree per session.
  - Preview and diff tabs.
  - Commit-and-push (`s`), checkout/pause (`c`) and resume (`r`).
  - Experimental `--autoyes` auto-accept for Claude and Aider.
  - Background ("yolo") tasks.
- **Detection:** It hashes `tmux capture-pane` output to detect "updated". It finds prompts with string matches, such as `"No, and tell Claude what to do differently"` for Claude and `"Yes, allow once"` ([session/tmux/tmux.go](https://github.com/smtg-ai/claude-squad/blob/main/session/tmux/tmux.go)).
- **Maintenance:** 8,947 stars. Last push 2026-11-13. Latest release v1.0.20 (2026-08-20). 51 open. Users asked "No more updates?" ([#214](https://github.com/smtg-ai/claude-squad/issues/214), 16 upvotes) and "Project Seems Abandoned" ([#250](https://github.com/smtg-ai/claude-squad/issues/250)). A maintainer replied that both maintainers have full-time jobs and will focus on bug fixes and top requests.
- **Strengths:** The category's originator, so it has mindshare. Simple keyboard model. Agent-agnostic.
- **Weaknesses:**
  - Fragile tmux pane capture: "Error capturing pane content" ([#216](https://github.com/smtg-ai/claude-squad/issues/216), [#189](https://github.com/smtg-ai/claude-squad/issues/189), [#51](https://github.com/smtg-ai/claude-squad/issues/51)).
  - Startup timeouts ([#132](https://github.com/smtg-ai/claude-squad/issues/132)).
  - Slow TUI ([#215](https://github.com/smtg-ai/claude-squad/issues/215)).
  - No worktree environment setup hook for deps, `.env` or ports ([#260](https://github.com/smtg-ai/claude-squad/issues/260), open).
  - Multi-repo support was requested ([#89](https://github.com/smtg-ai/claude-squad/issues/89)).
  - ccmanager's README criticizes it for not showing session state in the menu, and argues that AutoYes bypasses safety.

### 3.2 Conductor (conductor.build)

- **What it is:** A Mac app to "Create parallel Claude Code, Codex, and Cursor agents in isolated workspaces" and then "review and merge their changes" ([site](https://www.conductor.build/)). Its docs list Claude Code, Codex, Cursor, OpenCode, Muse Code and Antigravity ([docs](https://www.conductor.build/docs/)).
- **Stack:** Closed source; stack unverified.
- **Worktrees:** Each workspace is a git worktree on a new branch from `origin/<base>` ([workspaces docs](https://www.conductor.build/docs/concepts/workspaces-and-branches)).
- **OS:** macOS only ("Run parallel coding agents on your Mac"). No Windows.
- **Pricing:** A Free tier ($0) and a Pro tier ($50/mo) were reported in search snippets of conductor.build/pricing **(unverified)**. The fetched pricing page showed no tiers.
- **Status:** **Acquired by Meta on 2026-11-04.** Conductor Cloud shut down on 2026-11-20, after which cloud data was deleted. Core features keep working "until early next year" ([TechCrunch](https://techcrunch.com/2026/11/04/meta-acquires-ai-coding-startup-conductor/), [TNW](https://thenextweb.com/news/meta-acquires-conductor-ai-coding-agents-superintelligence-labs)). New signups and downloads were reportedly halted (secondary: [Let's Data Science](https://letsdatascience.com/news/meta-acquires-conductor-ending-sign-ups-and-shutting-conduct-b7a47664)). The conductor.build blog listing fetched today showed no acquisition post (latest: "Sign in with ChatGPT", 2026-09-29), so the founder's announcement may live elsewhere **(unverified)**.
- **Strengths:** Polished UX that set the benchmark. Diff viewer, checks and PR flow.
- **Weaknesses:** Mac-only and closed. Now end-of-life, which leaves its user base looking for a replacement. **This is an opportunity.**

### 3.3 Crystal → Nimbalyst (`stravu/crystal` → `nimbalyst/nimbalyst`)

- **Crystal status:** "Crystal is deprecated and replaced by Nimbalyst. Deprecated: February 2026" ([Crystal README](https://github.com/stravu/crystal)). Crystal: MIT, 3,131 stars, last release v0.3.5 (2026-02-26).
- **Nimbalyst:**
  - **What it is:** An "open-source visual workspace for Claude Code, Codex, and OpenCode" ([README](https://github.com/nimbalyst/nimbalyst)).
  - **Stack:** Electron. Monaco, an embedded Ghostty terminal, Excalidraw, RevoGrid and an extension SDK.
  - **License, OS and size:** MIT, free. macOS, **Windows (native .exe)** and Linux. 2,157 stars. Release v0.85.2 (2026-12-07). 825 open.
  - **Agents:** Codex and Claude Code. OpenCode and Copilot are alpha, plus a Gemini provider.
  - **Features:**
    - Worktree per session.
    - Session kanban.
    - Red/green diff review with accept or reject.
    - Task tracking.
    - MCP client.
    - iOS companion with push and replies.
- **Strengths:** A unique "visual editing" angle (markdown, mockups, diagrams). Native Windows build. MIT.
- **Weaknesses:**
  - Not terminal-first; the agent chat runs inside the app.
  - "Extremely token-greedy" ([#889](https://github.com/nimbalyst/nimbalyst/issues/889)).
  - No native WSL execution ([#26](https://github.com/nimbalyst/nimbalyst/issues/26), [#653](https://github.com/nimbalyst/nimbalyst/issues/653) "Unable to launch subprocess" under WSL).
  - Windows crash in fs.opendir ([#2058](https://github.com/nimbalyst/nimbalyst/issues/2058)).
  - Unsigned binary deleted by Kaspersky ([#888](https://github.com/nimbalyst/nimbalyst/issues/888)).
  - `.cmd` wrapper detection failures ([#1261](https://github.com/nimbalyst/nimbalyst/issues/1261)).
  - No Remote SSH ([#49](https://github.com/nimbalyst/nimbalyst/issues/49)).
  - GitHub-only, no GitLab ([#1488](https://github.com/nimbalyst/nimbalyst/issues/1488)).

### 3.4 Vibe Kanban (`BloopAI/vibe-kanban`)

- **What it is:** A kanban board plus workspaces where agents run. Each workspace gets "a branch, a terminal, and a dev server". It has diff review with inline comments, a built-in browser and PR creation ([README](https://github.com/BloopAI/vibe-kanban)).
- **Stack:** Rust backend and a web UI, launched with `npx vibe-kanban`.
- **License:** Apache-2.0. 28,946 stars. Last push 2026-12-05. 472 open.
- **Agents:** "10+": Claude Code, Codex, Gemini CLI, Copilot, Amp, Cursor, OpenCode, Droid, CCR and Qwen Code.
- **Status:** **The company shut down.** The announcement (2026-04-10) says "The Vibe Kanban project will live on, open source and community maintained". Remote services ended after 30 days and the app moved to a fully local architecture ([shutdown post](https://www.vibekanban.com/blog/shutdown)). The README carries a "Vibe Kanban is sunsetting" banner.
- **OS:** Runs on Windows via npx, with many Windows bugs:
  - 8.3 short-path worktree failure ([#1598](https://github.com/BloopAI/vibe-kanban/issues/1598)).
  - Base command override broken ([#2713](https://github.com/BloopAI/vibe-kanban/issues/2713)).
  - File browser "Not Found" ([#2433](https://github.com/BloopAI/vibe-kanban/issues/2433)).
  - Claude Code connection errors in npx mode ([#2390](https://github.com/BloopAI/vibe-kanban/issues/2390)).
  - Install loop popping cmd windows ([#3035](https://github.com/BloopAI/vibe-kanban/issues/3035)).
- **Strengths:** Large user base. Planning plus review in one place. Broad agent support. Self-hostable.
- **Weaknesses:**
  - UI churn alienated users: "Bring back old UI" ([#2687](https://github.com/BloopAI/vibe-kanban/issues/2687), 33 upvotes) and "please keep the Kanban board" ([#2509](https://github.com/BloopAI/vibe-kanban/issues/2509)).
  - Forced login and cloud migration ([#2952](https://github.com/BloopAI/vibe-kanban/issues/2952), [#2812](https://github.com/BloopAI/vibe-kanban/issues/2812)).
  - No GitLab ([#1697](https://github.com/BloopAI/vibe-kanban/issues/1697)).
  - Now without a funded team.

### 3.5 dux (`patrickdappollonio/dux`)

- **What it is:** A Rust TUI that runs several agents side by side, "each in its own git worktree". It has companion terminals, macros, commit generation and a command palette ([repo](https://github.com/patrickdappollonio/dux), [site](https://getdux.app/)).
- **How it runs agents:** It runs the real CLI in a PTY, so existing subscriptions and MCP settings apply. Diffs are computed in-process (similar and syntect).
- **License and size:** MIT. 72 stars. Release v0.6.0 (2026-05-25). Last push 2026-12-04.
- **OS:** macOS, Linux and WSL. Native Windows is not listed.
- **Agents:** Claude, Codex and OpenCode by default. Any CLI can be added through TOML.
- **Strengths:** Single binary, no tmux, fast, and a clean three-pane layout. Optional crash recovery.
- **Weaknesses:** Small community. No native Windows. Attention detection undocumented.

### 3.6 dmux (`standardagents/dmux`)

- **What it is:** "A dev agent multiplexer for git worktrees and coding agents." It creates a tmux pane per task, each with its own worktree and branch, and merges or opens a PR from a menu ([README](https://github.com/standardagents/dmux)).
- **Stack:** Node 18+, tmux 3.0+ and Git 2.20+.
- **License and size:** MIT. 1,826 stars. Release v5.11.1 (2026-08-16). 40 open.
- **Agents:** Claude Code, Codex, OpenCode, Cline, Gemini, Qwen, Amp, pi, Cursor, Copilot and Crush. Multi-select launches the same prompt to several agents.
- **Features:**
  - AI naming of branches and commits.
  - "Durable terminals" that resume agent conversations.
  - macOS attention notifications.
  - File browser with diff preview.
  - Lifecycle hooks.
  - Multi-project.
- **OS:** Requires tmux, so no native Windows. On Windows it "silently exits 1 because process.env.HOME is undefined" ([#85](https://github.com/standardagents/dmux/issues/85)). A contributor offered to own Windows support, but it stalled.
- **Weaknesses:**
  - Hardcoded `--dangerously-skip-permissions` was criticized ([#7](https://github.com/standardagents/dmux/issues/7)).
  - Hook races ([#63](https://github.com/standardagents/dmux/issues/63)).
  - Copilot argument errors ([#42](https://github.com/standardagents/dmux/issues/42)).

### 3.7 agent-manager (`wainmann/agent-manager`, agent-manager.dev)

- **What it is:** A "Terminal multiplexer for AI coding agents". It is a Go TUI on tmux ([repo](https://github.com/wainmann/agent-manager), [site](https://agent-manager.dev/)).
- **License and size:** Apache-2.0 (MIT before v0.19.0). Free. 727 stars. Nightly 2026-12-08. 163 open.
- **OS:** macOS and Linux. **Windows runs natively on psmux 3.4+ with PowerShell 7.3+**, and also in WSL2.
- **Agents:** 14 as of v0.50.0: Claude Code, OpenCode, Codex, Grok Build, Gemini CLI, Antigravity, Pi, Command Code, Hermes, Muse Code, Oh My Pi, Cursor CLI, Kiro and Copilot CLI.
- **Features:**
  - Live status: working, waiting, finished, errored, idle or dead.
  - Quick prompts that answer a blocked agent without attaching.
  - Worktrees.
  - Kill to free RAM, then revive on the same conversation.
  - Fork.
  - Review mode (`ctrl+r`) with line comments sent back to the agent.
  - Agent-to-agent delegation over MCP.
  - SSH.
  - The site says cost tracking is **not** included.
- **Strengths:** The best example of the "tmux-model TUI that also works on native Windows" approach, through psmux. Very fast release cadence.
- **Weaknesses:**
  - Input-delivery edge cases: Claude Code "[Pasted text #N]" left unsubmitted ([#1186](https://github.com/wainmann/agent-manager/issues/1186), a regression).
  - Wide-character duplication ([#1029](https://github.com/wainmann/agent-manager/issues/1029)).
  - IME cursor placement ([#266](https://github.com/wainmann/agent-manager/issues/266)).
  - Cannot steer a working agent mid-turn ([#739](https://github.com/wainmann/agent-manager/issues/739)).

### 3.8 CCManager (`kbwo/ccmanager`)

- **What it is:** A CLI/TUI for "managing multiple AI coding assistant sessions ... across Git worktrees and projects" ([README](https://github.com/kbwo/ccmanager)).
- **Stack:** TypeScript and Ink. It uses Bun's built-in Terminal API wrapped to look like node-pty ([src/services/bunTerminal.ts](https://github.com/kbwo/ccmanager/blob/main/src/services/bunTerminal.ts)) and `@xterm/headless` for screen state.
- **License and size:** MIT. 1,284 stars. Release v4.4.11 (2026-10-27). 7 open.
- **tmux:** Not required ("No tmux dependency").
- **Agents:** Claude Code, Gemini, Codex, Cursor Agent, Copilot CLI, Cline, OpenCode, Kimi and MiniMax MCode, with "tailored state detection for each".
- **Features:**
  - Busy/waiting/idle indicators.
  - Restore sessions after restart.
  - Copies Claude session data between worktrees.
  - `.worktreeinclude`.
  - Status-change hooks for notifications.
  - Devcontainer integration.
  - Experimental AI-verified auto-approval.
- **OS:** Windows is not mentioned. A user asked ([#164](https://github.com/kbwo/ccmanager/issues/164)) and the maintainer implied WSL. The README mentions Windows once.
- **Strengths:** The best-engineered per-agent state detection in the category. It has per-agent detector classes with tests ([src/services/stateDetector/](https://github.com/kbwo/ccmanager/tree/main/src/services/stateDetector)), and the Claude detector parses spinner glyphs and debounces false idles ([claude.ts](https://github.com/kbwo/ccmanager/blob/main/src/services/stateDetector/claude.ts)). Small open-issue count.
- **Weaknesses:**
  - No diff view.
  - No "open terminal for worktree" ([#229](https://github.com/kbwo/ccmanager/issues/229)).
  - Multi-repo view was requested ([#174](https://github.com/kbwo/ccmanager/issues/174)).
  - Screen-parsing breaks whenever an agent's UI changes.

### 3.9 MulmoTerminal (`receptron/mulmoterminal`)

- **What it is:** "A browser terminal grid that shows which agent needs you". Each cell is a real PTY, coloured working, done or needs-you ([README](https://github.com/receptron/mulmoterminal)).
- **Stack:** Vue front end, a Node server, `node-pty` and xterm.js.
- **License and size:** MIT. 289 stars. Release 15.23.0 (2026-12-08). Created 2026-06.
- **Agents:** Claude Code by default. Codex, Antigravity, Grok, Muse, Copilot CLI and Cursor CLI are "first-class".
- **Features:**
  - Git worktree isolation.
  - Roster line per session (what you asked, what came back).
  - Phone push notifications.
  - tmux-backed persistence.
- **Windows:** It documents psmux as the native Windows tmux for persistence ("Windows has no native tmux. psmux ... gives the same persistence"). Some lifecycle features are "Not on Windows" because "Node has no real signals there".
- **Strengths:** Thoughtful attention UX (the roster plus colour). Works on Windows.
- **Weaknesses:**
  - Small and mostly Japanese-language issue tracker.
  - A browser UI rather than a terminal.
  - The README is very long (240 KB), a sign of feature sprawl.

### 3.10 cmux (`manaflow-ai/cmux`)

- **What it is:** A "Ghostty-based macOS terminal with vertical tabs and notifications for AI coding agents" ([README](https://github.com/manaflow-ai/cmux)).
- **Stack:** Swift/AppKit and libghostty.
- **License and size:** GPL (the API reports NOASSERTION). Free. 29,116 stars. 14,581 open issues and PRs.
- **Features:**
  - Notification rings and a notification panel, driven by OSC 9/99/777 sequences.
  - In-app scriptable browser.
  - Sidebar with branch, PR, ports and latest notification.
  - `cmux ssh`.
  - `cmux claude-teams`, which runs Claude Code agent teams as native splits "No tmux required".
  - CLI and socket API.
  - Cloud workspaces.
- **OS:** macOS only. "Linux support?" ([#330](https://github.com/manaflow-ai/cmux/issues/330), 169 upvotes) and "Please bring a windows version" ([#1012](https://github.com/manaflow-ai/cmux/issues/1012), 52 upvotes) are both open. In that thread, Windows users are pointed to Orca and to "Crosswalk", a paid Windows terminal manager **(unverified)**.
- **Philosophy:** "cmux is a primitive, not a solution." It is deliberately not opinionated about worktrees or workflow.
- **Strengths:** Native performance. Huge mindshare. Agent-friendly programmability.
- **Weaknesses:**
  - Unreliable status indicators ([#1027](https://github.com/manaflow-ai/cmux/issues/1027), 45 upvotes, "5 open PRs. Still no fixes?").
  - An update that forced Claude bypass permissions ([#3547](https://github.com/manaflow-ai/cmux/issues/3547)).
  - Layout persistence was a top request ([#480](https://github.com/manaflow-ai/cmux/issues/480)).
  - Mac-only.

### 3.11 Warp (agent features)

- **What it is:** An "agentic development environment, born out of the terminal" ([repo](https://github.com/warpdotdev/warp)).
- **License:** The client was open-sourced under AGPL in April 2026; the UI crates are MIT, and the Oz cloud orchestration stays closed ([Warp blog](https://www.warp.dev/blog/warp-is-now-open-source); secondary: [Help Net Security](https://www.helpnetsecurity.com/2026/04/30/warp-open-source-client/)).
- **Size:** 66,240 stars. 5,651 open.
- **Third-party CLI agents:** Claude Code, Codex, OpenCode, Amp, Auggie, Copilot CLI, Cursor CLI, Gemini CLI, Droid, Pi, Goose, Antigravity, Hermes, Mistral Vibe, Grok Build and Kiro. It adds a rich input editor, code review comments, Remote Control and vertical tabs ([docs](https://docs.warp.dev/agent-platform/cli-agents/overview)).
- **Notifications:** Only for Claude Code and OpenCode (through a Warp plugin) and Codex (through a config change).
- **Limitation:** Third-party sessions "don't appear in the Conversation Panel or Agent Management Panel".
- **OS:** Warp ships for Windows. Windows was not stated on the fetched pages, so treat it as **verify**.
- **Strengths:** A polished terminal with broad agent detection and remote control.
- **Weaknesses:**
  - Third-party agents are second-class next to Warp's own agent.
  - Account and cloud orientation.
  - No worktree management for CLI agents documented.

### 3.12 tmux-ide (`wavyrai/tmux-ide`)

- **What it is:** "The open-source tmux workspace for coding agents" ([README](https://github.com/wavyrai/tmux-ide)). It has Home (all agents across local and SSH machines, with Needs-attention filters) and Terminals (a mirrored tmux session).
- **Agent status:** "from Claude Code hooks or any agent's one-line self-report, and falls back to reading the screen."
- **Other features:** Notifications, SSH remotes, and restore after a crash including Claude Code, Codex and Cursor.
- **Stack and license:** TypeScript (OpenTUI). It bundles tmux 3.7c and Node. MIT. 580 stars. Release v2.9.31 (2026-12-07).
- **OS:** macOS and glibc Linux. "use WSL on Windows".
- **Weaknesses:** Platform-specific packaging bugs ([#76](https://github.com/wavyrai/tmux-ide/issues/76) EBADPLATFORM). Tied to tmux 3.7+.

### 3.13 Orca (`stablyai/orca`, orca.dev)

- **What it is:** "Bots inside your agent IDE" ([README](https://github.com/stablyai/orca)). It is a desktop app on macOS, **Windows (.exe, SignPath-signed)** and Linux, with iOS and Android apps.
- **Stack:** Electron 45, node-pty and xterm.js 6 ([package.json](https://github.com/stablyai/orca/blob/main/package.json)).
- **License:** MIT.
- **Agents:** "Works with any CLI agent", with 30+ listed.
- **Features:**
  - Chat or terminal view, and moving a conversation between them "without losing context".
  - An orchestrator agent that starts workers in their own workspaces.
  - Remote server, SSH and cloud VM per worktree.
  - Mobile pings.
  - Line-level diff notes sent back to the agent.
  - GitHub and Linear integration.
  - Design mode browser.
  - Automations.
  - Usage and accounts: quota windows, credits, and estimated cost from "a local price table, not a live bill" ([usage docs](https://orca.dev/docs/agents/usage-tracking)).
- **Maintenance:** Very active (daily releases). The GitHub API reports 165,867 stars and 12,084 open issues and PRs, with issue numbers above #60,000. That suggests heavy automated issue and PR traffic; verify before citing star counts.
- **Strengths:** The most complete free and open-source desktop competitor, and native on Windows. Paradev's own FAQ concedes "Orca is also open source and runs on Windows".
- **Weaknesses:**
  - Heavy, IDE-like scope: users request LSP, an embedded VS Code and multiple windows ([#6074](https://github.com/stablyai/orca/issues/6074) 108 upvotes, [#3035](https://github.com/stablyai/orca/issues/3035), [#14872](https://github.com/stablyai/orca/issues/14872)).
  - Daemon generations leak memory after updates ([#9138](https://github.com/stablyai/orca/issues/9138)).
  - Auto-update silently quits and kills PTY sessions ([#8261](https://github.com/stablyai/orca/issues/8261)).
  - Windows: Defender AMSI blocks ([#43335](https://github.com/stablyai/orca/issues/43335)), multi-GB staging directories not cleaned ([#7725](https://github.com/stablyai/orca/issues/7725)), WSL terminal create failures ([#53572](https://github.com/stablyai/orca/issues/53572)), WSL history scan freezes ([#60825](https://github.com/stablyai/orca/issues/60825)).
  - Flagged by Intune ([#17625](https://github.com/stablyai/orca/issues/17625)).

### 3.14 Paradev, formerly Superset (`ParadevAI/Paradev`)

- **What it is:** "The open-source workspace for Claude Code, Codex, and any coding agent". It is a desktop app, and "Paradev was previously named Superset" ([README](https://github.com/ParadevAI/Paradev)).
- **License, pricing and size:** MIT. The Free plan covers local workspaces. **Pro** adds remote access, automations, the iOS and Android apps, and the Linear and Slack integrations. **Team and Ultra** add cloud workspaces. 17,288 stars. 1,354 open.
- **OS:** macOS, an experimental Linux AppImage, and "**Windows: not yet available**".
- **Agents:** Amp, Antigravity, Claude Code, Codex, Cursor Agent, Gemini, OpenCode and more, plus any CLI. Integration depth varies per agent ([supported agents](https://docs.paradev.com/supported-agents)). Mistral Vibe and Antigravity have no "needs input" state, and Kiro has no status at all.
- **Features:**
  - Worktree per workspace.
  - Sidebar status, chime and dock badge.
  - Diff viewer with line selection sent to an agent.
  - PR checks and merge.
  - In-app browser with Design mode.
  - CLI, SDK and MCP server.
  - Chat-or-terminal toggle.
  - "Continue with another agent" (cross-agent handoff).
  - Terminals survive app restarts through a background process.
- **Strengths:** The most complete feature set. Explicit cross-agent review flow.
- **Weaknesses:**
  - No Windows.
  - Login was required ([#2685](https://github.com/ParadevAI/Paradev/issues/2685)).
  - Hardcoded `--dangerously-skip-permissions` ([#2419](https://github.com/ParadevAI/Paradev/issues/2419)).
  - Input-lag regressions ([#2861](https://github.com/ParadevAI/Paradev/issues/2861)).
  - Cannot name the branch or worktree at creation in v2 ([#7168](https://github.com/ParadevAI/Paradev/issues/7168), [#7318](https://github.com/ParadevAI/Paradev/issues/7318)).
  - SSH use requested ([#1513](https://github.com/ParadevAI/Paradev/issues/1513)).
  - Key features are paywalled.

### 3.15 WaitAgent (`kikakkz/wait-agent`)

- **What it is:** "One Terminal Workspace for Local and Remote AI Agents". It is a ratatui TUI with a session catalog, "task-state badges for input, running, confirm, and unknown states", and "one stable main slot that receives input" ([README](https://github.com/kikakkz/wait-agent)).
- **Status:** Public alpha. 24 stars. Last push 2026-11-14. License not detected by the API.
- **Windows:** A PowerShell installer. It downloads a ~50 MB MSYS2 runtime "so local sessions get a modern OpenSSH/git with correct Ctrl+C handling over ConPTY".
- **Strengths:** It shows that Ctrl+C semantics over ConPTY are a real problem worth solving. Remote multi-machine design.
- **Weaknesses:** Alpha quality. Tiny community.

### 3.16 Agent Deck (`asheshgoplani/agent-deck`): name collision

- **What it is:** "Agent Deck runs all your AI coding agents (Claude Code, Codex, Gemini CLI, Antigravity CLI, OpenCode and more) in one terminal and shows which ones are working, waiting, or done" ([README](https://github.com/asheshgoplani/agent-deck)).
- **Stack:** Go, Bubble Tea and tmux.
- **License and size:** MIT. 1,375 stars. Release v1.16.44 (2026-12-06).
- **OS:** macOS, Linux and **Windows only via WSL** ("run the command below inside WSL, not in PowerShell"). Native Windows via psmux was requested and closed as "not on the near-term roadmap" ([#277](https://github.com/asheshgoplani/agent-deck/issues/277)).
- **Agents:** 15+, with integration levels documented. Hook-driven status for Claude, Codex (through Codex's `notify` hook), Cursor, Hermes, pi and Kimi ([docs/guide/tools.md](https://github.com/asheshgoplani/agent-deck/blob/main/docs/guide/tools.md)).
- **Features:**
  - Worktrees and a Docker sandbox.
  - Cost dashboard and `agent-deck usage`.
  - MCP and skills manager.
  - Fork and resume.
  - A web UI and a "Conductor" mode to run the fleet from your phone.
  - Quick-approve key.
- **Weaknesses (and things to learn from):**
  - Terminal-input bugs dominate its tracker: arrow keys broken ([#539](https://github.com/asheshgoplani/agent-deck/issues/539), [#544](https://github.com/asheshgoplani/agent-deck/issues/544)), the Shift key broken in Ghostty ([#397](https://github.com/asheshgoplani/agent-deck/issues/397)), escape sequences leaking into input ([#585](https://github.com/asheshgoplani/agent-deck/issues/585)), and DA1/DA2 replies leaking in Windows Terminal ([#2356](https://github.com/asheshgoplani/agent-deck/issues/2356)).
  - Quick-approve only targets the active window ([#1369](https://github.com/asheshgoplani/agent-deck/issues/1369)).
- **Implication:** Pick a different name, or contact the maintainer. Its feature set is close to what "Agent Deck" planned, except native Windows.

### 3.17 Emdash Classic (`generalaction/emdash`)

- **What it is:** "the open-source desktop app for running coding agents in parallel ... in separate Git worktrees, on your machine or over SSH" ([README](https://github.com/generalaction/emdash)).
- **License and size:** Apache-2.0. 6,360 stars. Release v1.2.17 (2026-12-08).
- **OS:** macOS, **Windows installer** and Linux.
- **Agents:** Auto-detects Claude Code, Codex, Cursor, OpenCode, Amp, Devin, Qwen, Droid and Copilot.
- **Status detection:** "For agents that support lifecycle hooks, the app adds marked entries to the agent's user config. These hooks track status, enable notifications, and support resuming sessions."
- **Other features:**
  - Issue intake from Linear, GitHub, Jira, GitLab and others.
  - PR, CI and merge.
  - SSH/SFTP with keychain credentials.
  - Local SQLite.
  - Optional telemetry.
- **Status:** "Classic ... stays available and keeps getting fixes" but new development moved to cloud-based Emdash 2.0 in early access ([emdash.com/classic](https://emdash.com/classic)).
- **Windows bugs (closed, which shows what to expect):**
  - node-pty cannot spawn extensionless or `.cmd` files, error 193 ([#1703](https://github.com/generalaction/emdash/issues/1703)).
  - cmd.exe received bash flags ([#1688](https://github.com/generalaction/emdash/issues/1688)).
  - Ctrl+V paste into Claude Code ([#1648](https://github.com/generalaction/emdash/issues/1648)).
  - WSL agents not detected ([#2140](https://github.com/generalaction/emdash/issues/2140)).
  - Updater issues ([#3698](https://github.com/generalaction/emdash/issues/3698), [#3583](https://github.com/generalaction/emdash/issues/3583)).
- **Strengths:** Its internal design notes are worth reading ([agents/risky-areas/pty.md](https://github.com/generalaction/emdash/blob/main/agents/risky-areas/pty.md), [agents/workflows/worktrees.md](https://github.com/generalaction/emdash/blob/main/agents/workflows/worktrees.md)).
- **Weaknesses:** The vendor's focus has left this open-source app.

### 3.18 Pane (`greenfield-inc/Pane`, formerly `dcouple/Pane`)

- **What it is:** "Terminal-first, open-source AI agent manager for any CLI agent, any OS (mac, windows, linux)". The tagline is "Vim for agent management" ([README](https://github.com/greenfield-inc/Pane)).
- **Stack:** Electron and `@lydell/node-pty` with bundled ConPTY ([package.json](https://github.com/greenfield-inc/Pane/blob/main/package.json)).
- **License and size:** NOASSERTION (custom). 720 stars. 205 open.
- **Windows:** A PowerShell installer (`irm https://runpane.com/install.ps1 | iex`).
- **Features:**
  - Invisible worktree management.
  - Status cues.
  - **Approvals:** agents ask through a `notify` MCP tool, and a sidebar Approvals row collects them.
  - **Pane secrets:** "An agent asks you for an API key on a masked card ... the value never enters chat". This is the only secret-masking feature found in the category.
  - Auto-copies `.env` into worktrees.
  - **Isolated port ranges per pane**.
  - `@mention` another terminal's last 500 lines.
  - Task handoff between machines.
  - Self-hosted Remote Pane plus a phone app.
  - Loops (cron).
  - It patches "Claude Code's scroll-jump bug".
- **Weaknesses:**
  - Windows process cleanup: "killing an agent's shell leaves its child processes running (use job objects)" ([#1958](https://github.com/greenfield-inc/Pane/issues/1958)).
  - False or duplicate "finished" notifications ([#1028](https://github.com/greenfield-inc/Pane/issues/1028)).
  - WSL chat tabs lose their conversation ([#1972](https://github.com/greenfield-inc/Pane/issues/1972)).
  - WSL launch fails ([#1063](https://github.com/greenfield-inc/Pane/issues/1063)).
  - Linux/WSL daemon OOM kills every agent ([#822](https://github.com/greenfield-inc/Pane/issues/822)).
  - No code signing ([#9](https://github.com/greenfield-inc/Pane/issues/9)).
  - Very broad scope (game controllers, smart glasses).

### 3.19 wmux (`amirlehmam/wmux`)

- **What it is:** "A Windows terminal for running several coding agents at once". Its tagline is "Six agents. Which one needs you?" ([README](https://github.com/amirlehmam/wmux)).
- **Stack:** Electron 43, node-pty and xterm.js.
- **License and size:** MIT. 474 stars. 1 open.
- **Install:** Installer, portable ZIP or Scoop.
- **Shells:** PowerShell, cmd, Git Bash or WSL.
- **Features:**
  - Sidebar with agent activity, folders, branches and ports.
  - Agent navigator (Ctrl+Shift+B jumps to the waiting agent).
  - Browser panel that agents drive.
  - Git view.
  - `wmux` CLI on PATH.
  - Workspace manifest (`wmux.workspace.json`).
  - Optional phone Remote Console over Tailscale or SSH.
- **Integrations:** Claude Code (hooks, including inside running WSL distros), Codex (launcher-based restore), OpenCode, Qwen, Kiro, pi and omp. "How much wmux can report depends on the agent".
- **Restore:** Layouts and folders come back, but "running processes do not survive a restart".
- **Weaknesses:**
  - Unsigned (SmartScreen).
  - Crash-loop leaked MCP processes, 251 processes and 3.3 GB ([#139](https://github.com/amirlehmam/wmux/issues/139)).
  - Ctrl+V paste semantics ([#453](https://github.com/amirlehmam/wmux/issues/453)).
  - Korean IME ([#1](https://github.com/amirlehmam/wmux/issues/1)).
  - WSL restore issues ([#428](https://github.com/amirlehmam/wmux/issues/428)).
- **Relevance:** **The closest existing analog to a Windows-first Agent Deck.**

### 3.20 CodexFlow (`lulu-sk/CodexFlow`)

- **What it is:** A "Unified Workbench" for Codex, Claude, Gemini, Antigravity and Grok Build ([README](https://github.com/lulu-sk/CodexFlow)).
- **Stack:** Electron, React, node-pty and xterm.
- **Windows:** "Windows 11 + WSL and Windows 11 + PowerShell 7 are both recommended".
- **Features:**
  - A cross-engine history center that indexes native session records on both Windows and WSL paths.
  - Worktree parallel workflow.
  - Git panel.
  - Usage and quota monitoring.
  - Taskbar badges.
- **License and size:** Apache-2.0. 84 stars.
- **Strengths:** Real Windows+WSL path handling. Cross-agent history.
- **Weaknesses:** Small and Chinese-first community; GUI input layer rather than raw terminal.

### 3.21 Maestro (`RunMaestro/Maestro`)

- **What it is:** A cross-platform Electron "Agent Orchestration Command Center" ([README](https://github.com/RunMaestro/Maestro)).
- **License and size:** AGPL-3.0. 3,669 stars.
- **Agents:** Claude Code, Codex, OpenCode, Droid, Copilot CLI, Qwen and Oh My Pi.
- **Features:**
  - Worktrees.
  - Auto Run playbooks.
  - Group chat with a moderator agent.
  - **Cross-agent @mentions**.
  - Mobile remote via a QR web server.
  - CLI.
  - Message queueing.
  - Retry on 529 or exhausted quota.
  - Usage dashboard.
- **Windows bugs (fixed):**
  - Tab respawn loop crash ([#1974](https://github.com/RunMaestro/Maestro/issues/1974)).
  - cmd.exe 8191-char limit ([#1971](https://github.com/RunMaestro/Maestro/issues/1971)).
  - Trailing CR in the binary path ([#1718](https://github.com/RunMaestro/Maestro/issues/1718)).
  - Linux paths mangled to `C:\home` ([#1940](https://github.com/RunMaestro/Maestro/issues/1940)).

### 3.22 Other tools found (shorter notes)

- **Xum, formerly Mux (`coder/xum`):** Renamed "after Mux.com raised a trademark concern". It is AGPL, with a custom agent loop (not a CLI wrapper), workspaces (local, worktree, SSH), and cost and token display. The README lists macOS and Linux binaries; its Windows issues include agent bash calls opening visible windows ([#891](https://github.com/coder/xum/issues/891)) and Git Bash `/c/` path confusion ([#8275](https://github.com/coder/xum/issues/8275)) ([README](https://github.com/coder/xum)).
- **Sculptor (`imbue-ai/sculptor`):** MIT desktop app, labelled an "experimental research preview". Mac and Linux only. Integrated Claude Code and Pi, plus "any terminal-based agents" ([README](https://github.com/imbue-ai/sculptor)).
- **Happy (`slopus/happy`):** MIT. A mobile app, CLI and relay, with end-to-end encrypted mobile control of Claude, Codex and Grok. Desktop app for macOS, Windows and Linux ([happy-desktop](https://github.com/slopus/happy-desktop)). 25,002 stars ([README](https://github.com/slopus/happy)).
- **CloudCLI / Claude Code UI (`siteboon/claudecodeui`):** AGPL web and desktop UI for Claude Code, Cursor CLI, Codex and OpenCode, with a hosted cloud upsell. Has a Windows download ([README](https://github.com/siteboon/claudecodeui)).
- **Aperant, formerly Auto Claude (`AndyMik90/Aperant`):** AGPL. 2.x is in maintenance mode and "Pull requests are paused" while 3.0 is built in a separate repo. Last push 2026-06-14 ([README](https://github.com/AndyMik90/Aperant)).
- **1Code (`21st-dev/1code`):** Apache-2.0. **Archived** (last push 2026-03-06).
- **workmux (`raine/workmux`):** MIT Rust CLI, "git worktrees + tmux windows", with Zellij support and `resurrect` ([README](https://github.com/raine/workmux)). No Windows.
- **Toad (`batrachianai/toad`):** AGPL Textual TUI using the Agent Client Protocol. "Native Windows support is currently lacking (but on the roadmap)". Last push 2026-05-26 ([README](https://github.com/batrachianai/toad)).
- **VibeTunnel (`amantus-ai/vibetunnel`):** Browser terminal access. "Windows is not yet supported (#252)". Last push 2026-08-05 ([README](https://github.com/amantus-ai/vibetunnel)).
- **CodexMonitor (`Dimillian/CodexMonitor`):** Tauri, Codex-focused. Windows builds are opt-in. Last push 2026-03-26 ([README](https://github.com/Dimillian/CodexMonitor)).
- **container-use (`dagger/container-use`):** Containerized environments for agents. Last release 2025-08 ([repo](https://github.com/dagger/container-use)).
- **Smaller Windows-oriented projects** found through search, verified only for metadata:
  - ittop ([pottz91/ittop](https://github.com/pottz91/ittop), 7 stars).
  - Pitwall ([quanticstudios/pitwall](https://github.com/quanticstudios/pitwall), 24 stars, MIT, phone approvals).
  - vibe-tree ([sahithvibudhi/vibe-tree](https://github.com/sahithvibudhi/vibe-tree), 273 stars).
  - FleetCode ([built-by-as/FleetCode](https://github.com/built-by-as/FleetCode), 426 stars, last push 2026-03).
  - Daintree ([daintreehq/daintree](https://github.com/daintreehq/daintree), 91 stars).
  - magent (magent.now, mentioned in [claude-squad #275](https://github.com/smtg-ai/claude-squad/issues/275)). It "never owns the terminal": it tiles Windows Terminal windows and reads Claude Code state. **Unverified.**

### 3.23 Baselines: tmux, Zellij, psmux

- **tmux:** The de facto backend for TUI managers. No native Windows ([tmux/tmux](https://github.com/tmux/tmux), 50,925 stars).
- **psmux (`psmux/psmux`):** "The real tmux for Windows ... uses Windows ConPTY directly, speaks the tmux command language, reads your .tmux.conf". It ships `tmux.exe` and `pmux.exe` aliases. MIT, Rust, 3,958 stars, v3.4.0 (2026-10-13). Install through winget, scoop, choco or cargo ([README](https://github.com/psmux/psmux)). agent-manager and MulmoTerminal already rely on it. There is an open Claude Code bug with `claude attach` in a psmux pane ([anthropics/claude-code#104688](https://github.com/anthropics/claude-code/issues/104688)).
- **Zellij:** "**Native Windows Support.** Zellij now runs natively on Windows(!!)" (v0.44.0, 2026-03-23). v0.46.0 added a `zellij terminal` desktop mode on Linux, macOS and Windows ([releases](https://github.com/zellij-org/zellij/releases)). MIT, 36,616 stars. A Windows Terminal mouse-flicker workaround shipped in v0.44.1. Only workmux integrates it among agent managers.

---

## 4. Built-in alternatives

| Built-in | What it gives you | Windows | Limits |
|---|---|---|---|
| **Claude Code agent view** (`claude agents`, `claude --bg`) | One screen for all background sessions. States: Working / Needs input / Idle / Completed / Failed / Stopped. A background supervisor keeps sessions alive without a terminal. Each dispatched session moves into its own worktree under `.claude/worktrees/`. `claude agents --json` for scripts ([docs](https://code.claude.com/docs/en/agent-view.md)) | Windows appears in troubleshooting (`taskkill`); full support not stated on the page | Research preview. Claude-only (plus shell jobs). Idle sessions stop after about an hour |
| **Claude Code agent teams** | A lead plus teammates with a shared task list and mailboxes. Hooks: TeammateIdle, TaskCreated, TaskCompleted ([docs](https://code.claude.com/docs/en/agent-teams.md)) | In-process mode works anywhere. Split panes "Requires tmux, or iTerm2". Open requests: Windows Terminal backend ([#24384](https://github.com/anthropics/claude-code/issues/24384)), teams in Desktop including Windows ([#114140](https://github.com/anthropics/claude-code/issues/114140)) | Experimental. No resume of in-process teammates. One team per session. Orphaned tmux sessions |
| **Claude Code Desktop** | Parallel sessions, opt-in worktrees, `.worktreeinclude`, diff view with line comments, OS notifications, SSH, WSL and cloud environments ([docs](https://code.claude.com/docs/en/desktop.md), [WSL](https://code.claude.com/docs/en/desktop-wsl.md)) | Native x64 and ARM64 | Claude only. Archiving can lose uncommitted worktree work |
| **Claude Code cross-session messaging, Remote Control, cloud** | Sessions message each other. Continue from phone or browser. Cloud sessions with `--teleport` ([docs index](https://code.claude.com/docs/llms.txt)) | Yes | Claude only |
| **Codex app (ChatGPT desktop) and Codex cloud** | Worktrees, scheduled tasks, Git review panel, browser, plugins and skills. "Run coding tasks in parallel cloud environments" ([Windows docs](https://learn.chatgpt.com/docs/windows/windows-app), [app](https://learn.chatgpt.com/docs/app)) | **Native**: "uses the Windows-native Codex agent" with a native Windows sandbox, or a WSL2 mode. Windows release 2026-03-04 (secondary: [Engadget](https://www.engadget.com/ai/openai-brings-its-codex-coding-app-to-windows-195345429.html)) | Codex/ChatGPT only. `\\wsl$` projects lose Git detection. Config is not shared between Windows and WSL by default |
| **VS Code Agents window** | "Designed for parallel sessions, Inbox triage, worktrees, and PR review". Choose "Copilot, Claude, or Codex". Experimental cloud sessions ([docs](https://code.visualstudio.com/docs/copilot/agents/overview)) | Native | Only harnesses VS Code supports. No Gemini, Aider or Amp CLI. Tied to the editor and the Copilot account. "A Git worktree ... isn't a security boundary" |
| **Grok Build (formerly Cursor)** | Agents Window, worktrees (default cap of 25 per machine), `/best-of-n` across models, Windows setup scripts ([docs](https://docs.grok.com/build/agents-window/configuration/worktrees)) | Native | Proprietary, single vendor. The cleanup "does not check git status", so unpushed work can be deleted. Ownership changed (SpaceX; secondary: [The New Stack](https://thenewstack.io/spacex-cursor-grok-build/)) |

### Why someone would still want Agent Deck

1. **Cross-vendor in one view.** Every built-in shows only its own vendor's agent. Users running Claude Code, Codex, Gemini, OpenCode, Aider and Amp at once have no single view. Even VS Code covers only three harnesses.
2. **Subscription arbitrage.** Users keep several subscriptions and route tasks by quota. Orca and Paradev build usage pages for this, and Maestro retries on an exhausted quota. Built-ins won't help you use a competitor's quota.
3. **Terminal-native and raw CLI.** Built-ins wrap agents in GUIs. Many power users want the real TUI of each agent with all its slash commands, MCP and skills. The cmux README says "GUI orchestrators lock you into their workflow".
4. **Vendor-risk hedge.** Conductor (acquired), Vibe Kanban (shut down) and Cursor (renamed and re-owned) show the risk. An open-source local tool is durable.
5. **Windows parity.** Agent teams' split panes need tmux or iTerm2, and agent view's Windows story is thin.

---

## 5. Common user pain points (from issue trackers)

1. **Unreliable "needs input / running / done" state.**
   - cmux [#1027](https://github.com/manaflow-ai/cmux/issues/1027).
   - Pane [#1028](https://github.com/greenfield-inc/Pane/issues/1028).
   - Paradev's table of agents without a needs-input state ([docs](https://docs.paradev.com/supported-agents)).
   - Warp notifies only for three agents ([docs](https://docs.warp.dev/agent-platform/cli-agents/overview)).
   - Agent Deck needs Codex's notify hook because "Without the hook, turn-level running/waiting status cannot converge reliably" ([tools.md](https://github.com/asheshgoplani/agent-deck/blob/main/docs/guide/tools.md)).
2. **Unsafe permission defaults.**
   - Hardcoded `--dangerously-skip-permissions`: dmux [#7](https://github.com/standardagents/dmux/issues/7), Paradev [#2419](https://github.com/ParadevAI/Paradev/issues/2419).
   - Forced bypass after an update: cmux [#3547](https://github.com/manaflow-ai/cmux/issues/3547).
   - Agent-team teammates inherit bypass mode ([Claude docs](https://code.claude.com/docs/en/agent-teams.md)).
3. **Windows process spawning and terminal semantics.**
   - `.cmd` and extensionless shims fail under node-pty: Emdash [#1703](https://github.com/generalaction/emdash/issues/1703), Nimbalyst [#1261](https://github.com/nimbalyst/nimbalyst/issues/1261), Pane [#1433](https://github.com/greenfield-inc/Pane/issues/1433).
   - cmd.exe length limits: Maestro [#1971](https://github.com/RunMaestro/Maestro/issues/1971).
   - `HOME` undefined: dmux [#85](https://github.com/standardagents/dmux/issues/85).
   - Unix-only PTY library: Claude Squad [#275](https://github.com/smtg-ai/claude-squad/issues/275).
   - Ctrl+V and Ctrl+C semantics: Emdash [#1648](https://github.com/generalaction/emdash/issues/1648), wmux [#453](https://github.com/amirlehmam/wmux/issues/453), Pane [#1805](https://github.com/greenfield-inc/Pane/issues/1805), and WaitAgent bundling MSYS2 for Ctrl+C over ConPTY.
4. **Orphaned processes and memory leaks.**
   - Pane [#1958](https://github.com/greenfield-inc/Pane/issues/1958) (no job objects).
   - wmux [#139](https://github.com/amirlehmam/wmux/issues/139).
   - Orca [#9138](https://github.com/stablyai/orca/issues/9138).
   - Leftover `claude-swarm` tmux sessions ([Claude docs](https://code.claude.com/docs/en/agent-teams.md)).
5. **Updates killing live sessions.**
   - Orca [#8261](https://github.com/stablyai/orca/issues/8261).
   - Emdash [#3698](https://github.com/generalaction/emdash/issues/3698).
6. **Worktree friction: env files, deps and ports.**
   - Claude Squad [#260](https://github.com/smtg-ai/claude-squad/issues/260).
   - ccmanager [#7](https://github.com/kbwo/ccmanager/issues/7) and [#48](https://github.com/kbwo/ccmanager/issues/48) (copy `.claude`).
   - Paradev's FAQ says it "does not assign port ranges".
   - Branch naming control: Paradev [#7168](https://github.com/ParadevAI/Paradev/issues/7168), Claude Squad [#88](https://github.com/smtg-ai/claude-squad/issues/88).
   - Monorepo worktree visibility: Orca [#6357](https://github.com/stablyai/orca/issues/6357).
   - Cleanup that deletes unpushed work (the [Grok Build docs](https://docs.grok.com/build/agents-window/configuration/worktrees) warn about this).
7. **Multi-repo projects.**
   - Claude Squad [#89](https://github.com/smtg-ai/claude-squad/issues/89).
   - Orca [#1099](https://github.com/stablyai/orca/issues/1099), [#21118](https://github.com/stablyai/orca/issues/21118).
   - Paradev [#2364](https://github.com/ParadevAI/Paradev/issues/2364).
   - ccmanager [#174](https://github.com/kbwo/ccmanager/issues/174).
8. **Accounts, cloud and lock-in.**
   - Vibe Kanban [#2952](https://github.com/BloopAI/vibe-kanban/issues/2952), [#2812](https://github.com/BloopAI/vibe-kanban/issues/2812).
   - Paradev [#2685](https://github.com/ParadevAI/Paradev/issues/2685).
   - Shutdowns: Conductor, Vibe Kanban.
9. **Maintainer bandwidth and churn.**
   - Claude Squad [#214](https://github.com/smtg-ai/claude-squad/issues/214), [#250](https://github.com/smtg-ai/claude-squad/issues/250).
   - Vibe Kanban "Bring back old UI" [#2687](https://github.com/BloopAI/vibe-kanban/issues/2687).
   - Aperant pausing PRs.
10. **Platform coverage.**
    - cmux Linux [#330](https://github.com/manaflow-ai/cmux/issues/330) and Windows [#1012](https://github.com/manaflow-ai/cmux/issues/1012).
    - Paradev Linux [#405](https://github.com/ParadevAI/Paradev/issues/405).
    - Agent Deck native Windows [#277](https://github.com/asheshgoplani/agent-deck/issues/277).
    - Nimbalyst WSL [#26](https://github.com/nimbalyst/nimbalyst/issues/26).
11. **Unsigned binaries and enterprise security.**
    - Nimbalyst [#888](https://github.com/nimbalyst/nimbalyst/issues/888) (Kaspersky).
    - Pane [#9](https://github.com/greenfield-inc/Pane/issues/9).
    - Orca [#17625](https://github.com/stablyai/orca/issues/17625) (Intune), [#43335](https://github.com/stablyai/orca/issues/43335) (AMSI).
    - wmux SmartScreen note.
12. **Terminal input correctness** (escape sequences, IME, Shift, paste).
    - Agent Deck [#539](https://github.com/asheshgoplani/agent-deck/issues/539), [#585](https://github.com/asheshgoplani/agent-deck/issues/585), [#2356](https://github.com/asheshgoplani/agent-deck/issues/2356).
    - agent-manager [#1186](https://github.com/wainmann/agent-manager/issues/1186), [#266](https://github.com/wainmann/agent-manager/issues/266).
    - wmux [#1](https://github.com/amirlehmam/wmux/issues/1).
13. **Token cost of the manager itself.** Nimbalyst [#889](https://github.com/nimbalyst/nimbalyst/issues/889). Claude agent view row summaries use a Haiku-class model billed to you ([docs](https://code.claude.com/docs/en/agent-view.md)).

---

## 6. Gap analysis and opportunities for Agent Deck

### 6.1 Weaknesses to exploit (prioritized)

| # | Gap | Who leaves it open | Opportunity |
|---|---|---|---|
| P0 | **Native Windows terminal-first manager** with no tmux, no WSL requirement, and first-class WSL panes | Claude Squad, dmux, Agent Deck (asheshgoplani), tmux-ide, dux, cmux, Paradev, Conductor | Build directly on ConPTY: Go (`aymanbagabas/go-pty`, suggested in [#275](https://github.com/smtg-ai/claude-squad/issues/275)), Rust (`portable-pty`) or Node (`node-pty`). Make PowerShell 7, Git Bash, cmd and WSL distros first-class shells per pane, and handle `.cmd`/PATHEXT resolution and Job Objects from day one |
| P0 | **Name** | `asheshgoplani/agent-deck` exists | Rename now (check npm, crates, winget and scoop names) |
| P1 | **Trustworthy attention state** | cmux, Pane, Paradev (partial agents), Warp (3 agents) | Layered detection: (1) agent hooks (Claude Code hooks, Codex `notify`, OpenCode plugin, Gemini hooks); (2) a headless-xterm screen parser with per-agent detectors and golden tests (ccmanager pattern); (3) OSC 9/99/777 sequences (cmux pattern); (4) idle debounce. Show "unknown" honestly, like WaitAgent |
| P1 | **Approval inbox without attaching**, safe by default | dmux, Paradev, cmux forced bypass; Agent Deck's active-window-only approve | Never inject bypass flags. Answer the native prompt from a queue (agent-manager "quick prompts", Pane Approvals). Per-agent permission presets |
| P1 | **Durable sessions that survive UI restart and updates** | Orca #8261, wmux (processes don't survive), Emdash updater | A separate session daemon (like Paradev's "background process" or Claude's supervisor). The UI can crash or update without killing PTYs. Explicit, deferred update prompts |
| P2 | **Worktree ergonomics:** env and secret copy, port isolation, branch naming, safe cleanup | Claude Squad #260, Paradev #7168, Grok cleanup | `.worktreeinclude` compatibility (Claude Code, ccmanager), per-pane port ranges (Pane), setup hooks, never delete dirty worktrees (`claude rm` behaviour) |
| P2 | **Cross-agent handoff** | Most tools | "Send to agent X": a summary, the diff and the branch written to a handoff file, then launch the target agent with it. `@pane` context pulls (Pane). Reviewer-agent pattern (Paradev) |
| P2 | **Usage and quota across vendors** | dux, ccmanager, Claude Squad, agent-manager (explicitly none) | Read local session logs (Claude `~/.claude`, Codex `~/.codex`) for tokens. Show quota windows like Orca, labelled "estimate" |
| P3 | **Secret masking** | Everyone except Pane | Redact known secret patterns in the scrollback and logs Agent Deck stores. wmux warns that scrollback "is stored locally as unencrypted text" |
| P3 | **Multi-repo sessions** | Orca, Paradev, Claude Squad, ccmanager requests | Group panes across repos in one "project" |
| P3 | **Remote and phone** | Many charge for it (Paradev Pro) | Free, self-hosted, loopback-only by default, Tailscale-friendly (the wmux model). Use Claude Code Remote Control where it exists rather than reinventing it |

### 6.2 Strengths to copy

- **ccmanager:** per-agent `StateDetector` classes with unit tests; `.worktreeinclude`; status-change hooks; session restore.
- **agent-manager:** psmux-based native Windows; "answer a blocked agent without attaching"; kill-to-free-RAM, then revive; review mode with line comments back to the agent.
- **cmux:** OSC-sequence notifications; a CLI and socket API so agents can drive the manager; the "primitive, not a solution" philosophy for power users.
- **Pane:** masked secrets; port isolation; `@mention` terminals; job-object awareness (as an open issue); Windows installer via `irm | iex`.
- **wmux:** Windows-first UX (Ctrl+Shift+B jumps to the waiting agent); asks before installing any hook; workspace manifest committed to the repo.
- **Paradev and Orca:** line-level diff comments sent to an agent; "Continue with another agent"; per-agent integration-depth table published honestly.
- **Emdash:** marked, reversible hook entries in the agent's config; a documented PTY risk list.
- **Claude Code agent view:** a clear state taxonomy (Working / Needs input / Idle / Completed / Failed / Stopped) and grouping ("Ready for review", "Needs input"); a `--json` interface for scripting.

### 6.3 Suggested positioning

> "The open-source, Windows-first deck for every coding-agent CLI. Real terminals, real agents, no tmux, no account. See who needs you, answer without switching, hand work from one agent to another."

---

## 7. Windows-specific landscape

### 7.1 What works natively today (2026-12-08)

| Tool | Native Windows? | Mechanism and notes |
|---|---|---|
| Orca | ✅ signed .exe | Electron + node-pty (ConPTY). WSL support exists, with bugs ([#53572](https://github.com/stablyai/orca/issues/53572)) |
| Emdash Classic | ✅ installer | Electron + node-pty. WSL agent detection was fixed ([#2140](https://github.com/generalaction/emdash/issues/2140)) |
| Nimbalyst | ✅ .exe (unsigned) | No native WSL execution ([#26](https://github.com/nimbalyst/nimbalyst/issues/26)) |
| Pane | ✅ PowerShell installer, x64 and ARM64 | @lydell/node-pty with bundled ConPTY. WSL bridge |
| wmux | ✅ Windows-first | Electron + node-pty. PowerShell, cmd, Git Bash and WSL shells. Claude hooks inside WSL distros |
| CodexFlow | ✅ | Windows + WSL paths handled. PowerShell 7 recommended |
| Maestro, Aperant, Happy desktop, CloudCLI | ✅ | Electron-class apps |
| agent-manager | ✅ via psmux 3.4+ and PowerShell 7.3+ | tmux command language on ConPTY |
| MulmoTerminal | ✅ (psmux recommended) | Some lifecycle features are "Not on Windows" |
| WaitAgent | ✅ alpha | Bundles MSYS2 for Ctrl+C over ConPTY |
| Zellij | ✅ since v0.44.0 | General multiplexer; not agent-aware |
| psmux | ✅ | Native tmux-compatible multiplexer |
| Claude Code Desktop, Codex app, VS Code, Grok Build | ✅ | Single-vendor |
| Claude Squad | ❌ (binary ships but `creack/pty` is unsupported) | WSL |
| dmux, tmux-ide, dux, workmux, Agent Deck (asheshgoplani), Toad | ❌ | WSL only |
| cmux, Conductor, Paradev, Sculptor, VibeTunnel | ❌ | macOS-only or no Windows build |

### 7.2 Windows technical pitfalls seen in the wild (design checklist)

1. **Shim resolution.** Agent CLIs installed through npm are `.cmd` or `.ps1` shims. node-pty cannot exec extensionless or `.cmd` files directly (error 193) ([Emdash #1703](https://github.com/generalaction/emdash/issues/1703)). Resolve through PATHEXT restricted to `.com/.exe/.bat/.cmd` ([Pane #1433](https://github.com/greenfield-inc/Pane/issues/1433)), or run through `cmd /c`, keeping the 8,191-char limit in mind ([Maestro #1971](https://github.com/RunMaestro/Maestro/issues/1971)).
2. **Process trees.** Killing the shell leaves children running. Use Job Objects ([Pane #1958](https://github.com/greenfield-inc/Pane/issues/1958)). Node lacks real signals on Windows ([MulmoTerminal README](https://github.com/receptron/mulmoterminal)).
3. **Ctrl+C and Ctrl+V.** Ctrl+C semantics over ConPTY need care (WaitAgent bundles MSYS2). Ctrl+V into Claude Code needs special handling ([Emdash #1648](https://github.com/generalaction/emdash/issues/1648), [wmux #453](https://github.com/amirlehmam/wmux/issues/453)).
4. **Terminal query replies.** DA1/DA2 responses leak into the prompt ([Agent Deck #2356](https://github.com/asheshgoplani/agent-deck/issues/2356)). Emdash answers DA queries on the host ([pty.md](https://github.com/generalaction/emdash/blob/main/agents/risky-areas/pty.md)). Windows Terminal mouse any-event flicker ([Zellij v0.44.1 release notes](https://github.com/zellij-org/zellij/releases)).
5. **Paths.**
   - `HOME` is undefined; use `USERPROFILE` ([dmux #85](https://github.com/standardagents/dmux/issues/85)).
   - 8.3 short paths when a username contains dots ([Vibe Kanban #1598](https://github.com/BloopAI/vibe-kanban/issues/1598)).
   - Case-insensitive paths and backslashes ([Xum #6421](https://github.com/coder/xum/issues/6421), [#6485](https://github.com/coder/xum/issues/6485)).
   - Git Bash `/c/...` paths ([Xum #8275](https://github.com/coder/xum/issues/8275)).
   - Trailing CR in resolved binary paths ([Maestro #1718](https://github.com/RunMaestro/Maestro/issues/1718)).
6. **WSL boundary.**
   - Git isn't detected on `\\wsl$` projects ([Codex Windows docs](https://learn.chatgpt.com/docs/windows/windows-app)).
   - Separate config homes (`%USERPROFILE%\.codex` vs the Linux home; `CODEX_HOME`).
   - Hooks must be installed inside each distro (wmux does this).
   - WSLENV and CRLF problems ([wmux #428](https://github.com/amirlehmam/wmux/issues/428)).
   - Legacy WSL ([Orca #53572](https://github.com/stablyai/orca/issues/53572)); Codex dropped WSL1 at 0.115.
7. **Index lock contention** under parallel git on Windows ([Nimbalyst #1799](https://github.com/nimbalyst/nimbalyst/issues/1799)).
8. **Signing and AV.** Unsigned binaries trigger SmartScreen and Kaspersky. Orca uses SignPath Foundation's free OSS signing (README), which is a realistic option for Agent Deck.
9. **IME and keyboard layouts** ([wmux #1](https://github.com/amirlehmam/wmux/issues/1), [agent-manager #266](https://github.com/wainmann/agent-manager/issues/266)).
10. **PowerShell execution policy** can block npm scripts ([Codex Windows docs](https://learn.chatgpt.com/docs/windows/windows-app)).

### 7.3 Strategic options for Windows

- **(a) Own the PTYs directly (ConPTY).** Simplest UX, no dependency. Persistence across UI restarts requires a separate daemon process.
- **(b) Drive psmux on Windows and tmux elsewhere.** One code path for "send-keys / capture-pane / persist", as agent-manager does. It adds a dependency, and psmux is young (one maintainer org, 3.4.0). There is also an open Claude Code bug with `claude attach` in psmux panes ([#104688](https://github.com/anthropics/claude-code/issues/104688)).
- **(c) A hybrid.** A small session daemon owns ConPTY handles, and the UI (TUI or desktop) attaches over a local socket. This is what Paradev's background process, Claude's supervisor and Orca's daemon converge on. **Recommended.**

---

## 8. Technical notes for building (from source code)

### 8.1 How tools spawn agents (PTY layer)

| Tool | PTY mechanism | Source |
|---|---|---|
| Claude Squad | `tmux new-session -d -s <name> -c <dir> <program>`, then attach through `creack/pty` (Unix-only) | [session/tmux/tmux.go](https://github.com/smtg-ai/claude-squad/blob/main/session/tmux/tmux.go), [session/tmux/pty.go](https://github.com/smtg-ai/claude-squad/blob/main/session/tmux/pty.go); a Windows file only polls window size: [tmux_windows.go](https://github.com/smtg-ai/claude-squad/blob/main/session/tmux/tmux_windows.go) |
| ccmanager | Bun's built-in Terminal API behind an `IPty`-compatible wrapper ("replaces @skitee3000/bun-pty to avoid native library issues"), plus `@xterm/headless` for a virtual screen | [src/services/bunTerminal.ts](https://github.com/kbwo/ccmanager/blob/main/src/services/bunTerminal.ts), [package.json](https://github.com/kbwo/ccmanager/blob/main/package.json) |
| Orca | `node-pty` ^1.1.0, `@xterm/headless` and `@xterm/xterm` 6.1 betas; a Windows PTY smoke test script | [package.json](https://github.com/stablyai/orca/blob/main/package.json) (`smoke:windows-pty-native-capability`) |
| Pane | `@lydell/node-pty` 1.2.0-beta (prebuilt ConPTY binaries bundled), a `ptyHost` process | [package.json](https://github.com/greenfield-inc/Pane/blob/main/package.json) |
| wmux | `node-pty` 1.1.0 + xterm.js 6 (WebGL addon) | [package.json](https://github.com/amirlehmam/wmux/blob/main/package.json) |
| MulmoTerminal | `node-pty` 1.2.0-beta, with a `fix-pty-perms.js` postinstall for macOS `spawn-helper` | [package.json](https://github.com/receptron/mulmoterminal/blob/main/package.json), README |
| Emdash | `node-pty`; a PTY "plane" in `packages/core/src/services/pty/`, optionally wrapped in tmux; env values kept out of argv (passed through env and a private FIFO) | [agents/risky-areas/pty.md](https://github.com/generalaction/emdash/blob/main/agents/risky-areas/pty.md) |
| agent-manager, Agent Deck (asheshgoplani), dmux, tmux-ide | tmux sessions/panes (psmux on Windows for agent-manager) | READMEs |
| WaitAgent | Rust; ConPTY on Windows with an MSYS2 runtime for OpenSSH and git Ctrl+C semantics | [README](https://github.com/kikakkz/wait-agent) |
| dux | Rust; real CLI in a PTY; in-process diffs (similar + syntect) | [site](https://getdux.app/) |

**Takeaway:** In the TypeScript world, `node-pty` with ConPTY and xterm.js is the standard; Bun's Terminal API is an emerging option. In Go, `creack/pty` does **not** support Windows, so use a ConPTY-capable library (for example `aymanbagabas/go-pty`, as suggested in [Claude Squad #275](https://github.com/smtg-ai/claude-squad/issues/275); verify its maturity). In Rust, `portable-pty` (from WezTerm) is the usual choice (not verified in these repos).

### 8.2 How tools detect "waiting for input"

1. **Screen hashing plus string matching (simplest, most fragile).** Claude Squad hashes `tmux capture-pane -p -e -J` output each tick to detect activity. It flags prompts by substring, such as `"No, and tell Claude what to do differently"` and `"Yes, allow once"` ([tmux.go `HasUpdated`](https://github.com/smtg-ai/claude-squad/blob/main/session/tmux/tmux.go)).
2. **A virtual screen plus per-agent detectors (robust parsing).** ccmanager keeps an `@xterm/headless` terminal per session and runs per-agent detectors: `claude.ts`, `codex.ts`, `gemini.ts`, `cursor.ts`, `github-copilot.ts`, `opencode.ts`, `cline.ts`, `kimi.ts`, `grok.ts` and `mcode.ts`, each with tests. The Claude detector:
   - extracts content above the `─`-bordered prompt box;
   - matches spinner glyph lines (`^[✱✲…] \S+ing.*…`) and token-stat lines (`(… tokens)`) as busy;
   - debounces idle for `IDLE_DEBOUNCE_MS = 1500` because "Claude Code sometimes appears idle in terminal output while still actively processing".

   ([src/services/stateDetector/claude.ts](https://github.com/kbwo/ccmanager/blob/main/src/services/stateDetector/claude.ts))
3. **Agent lifecycle hooks (most accurate where available).**
   - Emdash adds "marked entries to the agent's user config" for status, notifications and resume.
   - wmux installs hooks and plugins and asks first.
   - Agent Deck uses Claude hooks (`internal/session/claude_hooks*.go`) and Codex's `notify` hook (`agent-deck codex-hooks install`), plus hook commands for Gemini, Cursor and Hermes ([tools.md](https://github.com/asheshgoplani/agent-deck/blob/main/docs/guide/tools.md), [cmd/agent-deck/](https://github.com/asheshgoplani/agent-deck/tree/main/cmd/agent-deck)).
   - tmux-ide uses Claude Code hooks or "any agent's one-line self-report", and falls back to screen reading.
   - Warp uses a notification plugin for Claude Code and OpenCode, and a config change for Codex.
4. **Terminal notification escape sequences.** cmux "picks up terminal sequences (OSC 9/99/777)" ([README](https://github.com/manaflow-ai/cmux)).
5. **Agent-initiated MCP calls.** Pane's agents call a `notify` MCP tool to ask for approval; agent-manager offers MCP delegation.
6. **Official state APIs.** Claude Code exposes `claude agents --json` and states that the `~/.claude/jobs/` files "aren't a stable interface" ([agent view docs](https://code.claude.com/docs/en/agent-view.md)).

**Recommendation:** Prefer hooks, then `--json` APIs, then OSC sequences, then a headless-xterm parser with per-agent golden-file tests, and finally a hash/debounce fallback. Record which source produced the state so the UI can show confidence.

### 8.3 How tools use worktrees

- **Claude Squad:** `session/git/worktree*.go` handles create, branch and cleanup per instance; "c" commits and pauses, "r" resumes ([tree](https://github.com/smtg-ai/claude-squad/tree/main/session/git)).
- **Emdash:**
  - Pipeline `inspect → resolve-base → add-worktree → verify`.
  - `git worktree add --no-track`.
  - Configurable branch prefix (default `emdash`) with a random suffix.
  - `git worktree prune` on stale registrations.
  - Copies `preservePatterns` gitignored files with copy-on-write (`cp -c` on APFS, `--reflink=auto` on Linux).
  - Never deletes worktree files it did not create; shows uncommitted changes before deletion.

  ([agents/workflows/worktrees.md](https://github.com/generalaction/emdash/blob/main/agents/workflows/worktrees.md))
- **Conductor:** fetches `origin` first and branches from `origin/<base>` ([docs](https://www.conductor.build/docs/concepts/workspaces-and-branches)).
- **Claude Code:** worktrees under `<repo>/.claude/worktrees/`, `.worktreeinclude` for gitignored files, `worktree.bgIsolation` to opt out, and `claude rm` keeps dirty worktrees ([desktop docs](https://code.claude.com/docs/en/desktop.md), [agent view docs](https://code.claude.com/docs/en/agent-view.md)). **Being compatible with `.worktreeinclude` is cheap and valuable**, and ccmanager already supports it.
- **Grok Build:** `.cursor/worktrees.json` with a `setup-worktree-windows` PowerShell key; cap of 25 worktrees per machine; cleanup that ignores git status (an anti-pattern to avoid) ([docs](https://docs.grok.com/build/agents-window/configuration/worktrees)).
- **Pane:** auto-copies `.env` and secrets into worktrees; per-pane port ranges ([README](https://github.com/greenfield-inc/Pane)).
- **Caveat to surface in the UI:** "A Git worktree keeps code changes separate, but isn't a security boundary" ([VS Code docs](https://code.visualstudio.com/docs/copilot/agents/overview)); "worktrees do not sandbox processes" (Paradev README).

---

## 9. Verification log (2026-12-08 follow-up)

Follow-up pass on the open questions below. GitHub data comes from live `gh api` calls. Web findings are labelled with their source quality.

| # | Question | Result | Status |
|---|---|---|---|
| 1 | Name / packages | `asheshgoplani/agent-deck` confirmed (MIT, 1,375★, created 2025-12-03, pushed today). npm: `agent-deck` and `agent-deck-cli` are **free**, but `agentdeck` is **taken**. crates.io, winget, scoop and Homebrew not checked. | ✅ Confirmed: rename recommended |
| 2 | Orca metrics | Real per the GitHub API: 165,904★, 10,652 forks, **471 contributors**, 17,557 issues and 42,856 PRs since 2026-03-17, latest issue #60913 today, MIT. The figures are internally consistent, so the repo is genuinely huge and active. Star quality (bots) can't be judged from the API. | ✅ Verified (anomalous but real) |
| 3 | Conductor EOL | Secondary news is consistent: acquisition reported by Axios on 2026-11-04, then sign-ups and downloads stopped on 11-04, cloud read-only on 11-13, and cloud shut down on 11-20. The Mac app gets fixes until **early 2027**, then winds down. No primary Conductor post was fetched. ([freewares.org](https://freewares.org/news/meta-buys-conductor-cloud-shutdown-november-20), [tech-insider](https://tech-insider.org/conductor-cloud-read-only-nov-13-meta-msl-migration-2026/), [techjacksolutions](https://techjacksolutions.com/ai-brief/meta-acquires-conductor-agentic-coding-startup-november-2026/)) | ⚠️ Consistent secondary sources |
| 4 | Conductor pricing | The "$50 Pro" figure was **not found** again. Sources only call it a free Mac app. Downloads have stopped anyway, so this is moot. | ❌ Unverified; drop the claim |
| 5 | Warp on Windows | **Yes.** Warp launched on Windows with PowerShell, WSL and Git Bash ([Warp blog](https://www.warp.dev/blog/launching-warp-on-windows), [2025 review](https://www.warp.dev/blog/2025-in-review)). It runs Claude Code, Codex and OpenCode with notifications ([docs](https://docs.warp.dev/_llms-txt/agents.txt)). Pricing has a free tier, and cloud "factory" agent-hours cost about $3.50/hr ([pricing](https://www.warp.dev/pricing)). | ✅ Verified (Windows); ⚠️ pricing details partial |
| 6 | Claude agent view on native Windows | Installed Claude Code 2.1.339 on Windows: `claude agents --help` runs natively and lists the background-agent options. Actually launching the view was **not run** (tool permission denied in this session). | ⚠️ CLI present; user to test `claude agents` |
| 7 | ccmanager on native Windows | npm `ccmanager@4.4.11` ships a Node bin (`bin/cli.js`), so it doesn't need Bun to run. The run test was **not executed** (permission denied). | ⚠️ User to test `npx ccmanager` |
| 8 | Licenses | **Pane = AGPL-3.0 plus Section 7(b) additional terms** requiring visible attribution to Dcouple Inc. GitHub reports it as NOASSERTION. Don't copy its code into a permissively licensed project. **WaitAgent has no LICENSE file** (root listing checked), so it's all rights reserved by default: don't reuse its code. ccmanager, Orca, psmux, go-pty and agent-deck are all MIT. | ✅ Verified |
| 9 | go-pty / psmux | go-pty: MIT, 91★, v0.2.3 (2026-05-17); the previous release was in 2024, so maturity is low. psmux: MIT, 3,958★, v3.4.0 (2026-10-13), active. Stability under load is untested. | ✅ Metrics; ⚠️ stability untested |
| 10 | Grok Build and third-party models | The Cursor desktop app became Grok Build on 2026-11-30. **Anthropic and Google models stay supported**, now billed at API list price on higher tiers ([Cursor models page](https://cursor.com/help/models-and-usage/available-models)). **OpenAI's status is contested**: reports conflict ([letsdatascience](https://letsdatascience.com/blog/cursor-is-now-grok-build-openai-models-on-a-countdown), [InfoWorld](https://www.infoworld.com/article/4216503/cursor-customers-will-lose-access-to-openai-coding-models-in-november.html), [The New Stack](https://thenewstack.io/openai-spacex-grok-build/)). | ⚠️ Partially resolved |
| 11 | Crosswalk / magent | **magent is real:** PyPI `magent-multi-ai-agents-manager` (v3.x). It launches each project's agent in its own terminal, auto-tiled across monitors, and has phone access ([PyPI](https://pypi.org/project/magent-multi-ai-agents-manager/3.8.0/)). **"Crosswalk": no evidence found.** | ✅ magent; ❌ Crosswalk |
| 12 | Hooks for "waiting for approval" | **Codex:** `notify` fires only on `agent-turn-complete`. Approvals come through the `PermissionRequest` hook or TUI `notifications = ["approval-requested"]`, and `notify` is slated for deprecation in favour of hooks (openai/codex issue 19921; [secondary write-up](https://codex.danielvaughan.com/2026/04/13/codex-cli-notification-pipeline-osc9-hooks-alerts/)). **Gemini CLI:** the `Notification` hook fires with `notification_type: "ToolPermission"` when a tool confirmation is shown. It is observe-only and can't approve ([official reference](https://geminicli.com/docs/hooks/reference/), via search snippet). **Conclusion:** all three major CLIs (Claude, Codex, Gemini) now expose a hook for "waiting for approval". Use hooks as the primary signal and screen parsing as a fallback for other agents. Local versions: codex-cli 0.174.0, gemini 0.55.1. | ✅ Mostly verified |

### Competitors missed in the first pass (found during verification)

- **Microsoft Intelligent Terminal:** **the most important addition.** An open-source experimental fork of Windows Terminal by Microsoft with native agent integration. It works with any ACP-compatible agent, and Copilot is the default. Releases: v0.1 (June 2026); v0.2 (Aug 2026), which added local models, a `/agent` command for a different agent per tab (Copilot, Claude, Codex), OpenCode, and WSL agents; v0.3, which added a sidebar for managing tabs and agents; and v0.3.33 (2026-12-02). ([announcement](https://devblogs.microsoft.com/commandline/announcing-intelligent-terminal-version-0-1/), [0.2](https://devblogs.microsoft.com/commandline/intelligent-terminal-0-2-is-here-with-local-model-support/), [product page](https://developer.microsoft.com/en-us/windows/intelligent-terminal)). It's a direct threat to the "Windows-first multi-agent terminal" position. Differentiate on worktree isolation, an approval inbox, cost tracking and cross-agent handoff, and check which of these it already has.
- **CodeShellManager:** a Windows desktop app that runs multiple AI coding agents in tabs or a grid ([AlternativeTo](https://alternativeto.net/software/codeshellmanager/about/)). Not deeply researched.
- **Termexo:** lets an AI operate Claude Code, Codex, OpenCode, Grok Build and other terminals through MCP ([README](https://raw.githubusercontent.com/gemron/Termexo/HEAD/README.md)). Not deeply researched.

### Open questions (original list)

1. **Name.** Confirm whether to rename, given the existing `asheshgoplani/agent-deck`. Also check package names (npm, crates.io, winget, scoop, Homebrew).
2. **Orca's metrics.** 165,867 stars and issue numbers above #60k look anomalous next to its peers. Verify on GitHub's web UI and star-history before citing.
3. **Conductor's exact end-of-life date** for the desktop app ("early next year"), and whether downloads are actually closed. The conductor.build blog listing fetched today did not show the acquisition post.
4. **Conductor pricing.** Free / $50 Pro came only from search snippets **(unverified)**.
5. **Warp on Windows** and Warp pricing for third-party agent features. Not covered on the fetched pages.
6. **Claude Code agent view on native Windows.** The docs mention `taskkill` in troubleshooting but no explicit support statement. Test it locally.
7. **ccmanager on native Windows.** Bun's Terminal API Windows support is undocumented in the repo. Test it.
8. **WaitAgent license** (the API shows none) and Pane's custom license (NOASSERTION). Read the LICENSE files before borrowing code.
9. **`aymanbagabas/go-pty`** maturity, if Go is chosen. **psmux** stability under heavy agent output.
10. **Grok Build's continued support for OpenAI models and third-party CLIs** after the rename (secondary sources disagree).
11. **"Crosswalk"** (paid Windows terminal manager) and **magent** were mentioned only in issue comments. Not verified.
12. Whether **Codex's `notify` hook** and **Gemini CLI hooks** expose a "waiting for approval" event or only a turn-complete event. This determines how far hooks alone can go.

---

## 10. Sources

### Primary: repositories and READMEs
- https://github.com/smtg-ai/claude-squad · [tmux.go](https://github.com/smtg-ai/claude-squad/blob/main/session/tmux/tmux.go) · [tmux_windows.go](https://github.com/smtg-ai/claude-squad/blob/main/session/tmux/tmux_windows.go) · [go.mod](https://github.com/smtg-ai/claude-squad/blob/main/go.mod)
- https://github.com/stravu/crystal
- https://github.com/nimbalyst/nimbalyst
- https://github.com/BloopAI/vibe-kanban
- https://github.com/patrickdappollonio/dux
- https://github.com/standardagents/dmux
- https://github.com/wainmann/agent-manager
- https://github.com/kbwo/ccmanager · [stateDetector/claude.ts](https://github.com/kbwo/ccmanager/blob/main/src/services/stateDetector/claude.ts) · [bunTerminal.ts](https://github.com/kbwo/ccmanager/blob/main/src/services/bunTerminal.ts)
- https://github.com/receptron/mulmoterminal
- https://github.com/manaflow-ai/cmux
- https://github.com/warpdotdev/warp
- https://github.com/wavyrai/tmux-ide
- https://github.com/stablyai/orca · [package.json](https://github.com/stablyai/orca/blob/main/package.json)
- https://github.com/ParadevAI/Paradev
- https://github.com/kikakkz/wait-agent
- https://github.com/asheshgoplani/agent-deck · [docs/guide/tools.md](https://github.com/asheshgoplani/agent-deck/blob/main/docs/guide/tools.md)
- https://github.com/generalaction/emdash · [pty.md](https://github.com/generalaction/emdash/blob/main/agents/risky-areas/pty.md) · [worktrees.md](https://github.com/generalaction/emdash/blob/main/agents/workflows/worktrees.md)
- https://github.com/greenfield-inc/Pane · [package.json](https://github.com/greenfield-inc/Pane/blob/main/package.json)
- https://github.com/amirlehmam/wmux · [package.json](https://github.com/amirlehmam/wmux/blob/main/package.json)
- https://github.com/lulu-sk/CodexFlow
- https://github.com/RunMaestro/Maestro
- https://github.com/coder/xum
- https://github.com/imbue-ai/sculptor
- https://github.com/slopus/happy · https://github.com/slopus/happy-desktop
- https://github.com/siteboon/claudecodeui
- https://github.com/AndyMik90/Aperant
- https://github.com/21st-dev/1code
- https://github.com/raine/workmux
- https://github.com/batrachianai/toad
- https://github.com/amantus-ai/vibetunnel
- https://github.com/Dimillian/CodexMonitor
- https://github.com/dagger/container-use
- https://github.com/psmux/psmux
- https://github.com/zellij-org/zellij · https://github.com/zellij-org/zellij/releases
- https://github.com/tmux/tmux
- https://github.com/pottz91/ittop · https://github.com/quanticstudios/pitwall · https://github.com/sahithvibudhi/vibe-tree · https://github.com/built-by-as/FleetCode · https://github.com/daintreehq/daintree

### Primary: official sites and docs
- https://www.conductor.build/ · https://www.conductor.build/docs/ · https://www.conductor.build/docs/concepts/workspaces-and-branches · https://www.conductor.build/blog · https://conductor.build/pricing
- https://www.vibekanban.com/blog/shutdown
- https://getdux.app/
- https://agent-manager.dev/
- https://emdash.com/classic
- https://orca.dev/docs/agents/usage-tracking
- https://docs.paradev.com/supported-agents
- https://docs.warp.dev/agent-platform/ · https://docs.warp.dev/agent-platform/cli-agents/overview · https://www.warp.dev/blog/warp-is-now-open-source
- https://code.claude.com/docs/en/agent-teams.md · https://code.claude.com/docs/en/agent-view.md · https://code.claude.com/docs/en/desktop.md · https://code.claude.com/docs/en/desktop-wsl.md · https://code.claude.com/docs/llms.txt
- https://learn.chatgpt.com/docs/app · https://learn.chatgpt.com/docs/windows/windows-app · https://openai.com/index/introducing-the-codex-app/
- https://code.visualstudio.com/docs/copilot/agents/overview
- https://docs.grok.com/build/agents-window/configuration/worktrees

### Primary: issues cited
- Claude Squad: [#51](https://github.com/smtg-ai/claude-squad/issues/51) [#88](https://github.com/smtg-ai/claude-squad/issues/88) [#89](https://github.com/smtg-ai/claude-squad/issues/89) [#132](https://github.com/smtg-ai/claude-squad/issues/132) [#189](https://github.com/smtg-ai/claude-squad/issues/189) [#214](https://github.com/smtg-ai/claude-squad/issues/214) [#215](https://github.com/smtg-ai/claude-squad/issues/215) [#216](https://github.com/smtg-ai/claude-squad/issues/216) [#243](https://github.com/smtg-ai/claude-squad/issues/243) [#250](https://github.com/smtg-ai/claude-squad/issues/250) [#260](https://github.com/smtg-ai/claude-squad/issues/260) [#275](https://github.com/smtg-ai/claude-squad/issues/275)
- Vibe Kanban: [#1598](https://github.com/BloopAI/vibe-kanban/issues/1598) [#1697](https://github.com/BloopAI/vibe-kanban/issues/1697) [#2390](https://github.com/BloopAI/vibe-kanban/issues/2390) [#2433](https://github.com/BloopAI/vibe-kanban/issues/2433) [#2509](https://github.com/BloopAI/vibe-kanban/issues/2509) [#2687](https://github.com/BloopAI/vibe-kanban/issues/2687) [#2713](https://github.com/BloopAI/vibe-kanban/issues/2713) [#2812](https://github.com/BloopAI/vibe-kanban/issues/2812) [#2952](https://github.com/BloopAI/vibe-kanban/issues/2952) [#3035](https://github.com/BloopAI/vibe-kanban/issues/3035)
- dmux: [#7](https://github.com/standardagents/dmux/issues/7) [#42](https://github.com/standardagents/dmux/issues/42) [#63](https://github.com/standardagents/dmux/issues/63) [#85](https://github.com/standardagents/dmux/issues/85)
- ccmanager: [#7](https://github.com/kbwo/ccmanager/issues/7) [#48](https://github.com/kbwo/ccmanager/issues/48) [#164](https://github.com/kbwo/ccmanager/issues/164) [#174](https://github.com/kbwo/ccmanager/issues/174) [#229](https://github.com/kbwo/ccmanager/issues/229)
- cmux: [#330](https://github.com/manaflow-ai/cmux/issues/330) [#480](https://github.com/manaflow-ai/cmux/issues/480) [#1012](https://github.com/manaflow-ai/cmux/issues/1012) [#1027](https://github.com/manaflow-ai/cmux/issues/1027) [#1664](https://github.com/manaflow-ai/cmux/issues/1664) [#3547](https://github.com/manaflow-ai/cmux/issues/3547)
- Orca: [#1099](https://github.com/stablyai/orca/issues/1099) [#3035](https://github.com/stablyai/orca/issues/3035) [#6074](https://github.com/stablyai/orca/issues/6074) [#6357](https://github.com/stablyai/orca/issues/6357) [#7725](https://github.com/stablyai/orca/issues/7725) [#8261](https://github.com/stablyai/orca/issues/8261) [#9138](https://github.com/stablyai/orca/issues/9138) [#14872](https://github.com/stablyai/orca/issues/14872) [#17625](https://github.com/stablyai/orca/issues/17625) [#21118](https://github.com/stablyai/orca/issues/21118) [#43335](https://github.com/stablyai/orca/issues/43335) [#53572](https://github.com/stablyai/orca/issues/53572) [#60825](https://github.com/stablyai/orca/issues/60825)
- Paradev: [#405](https://github.com/ParadevAI/Paradev/issues/405) [#1513](https://github.com/ParadevAI/Paradev/issues/1513) [#2364](https://github.com/ParadevAI/Paradev/issues/2364) [#2419](https://github.com/ParadevAI/Paradev/issues/2419) [#2685](https://github.com/ParadevAI/Paradev/issues/2685) [#2861](https://github.com/ParadevAI/Paradev/issues/2861) [#7168](https://github.com/ParadevAI/Paradev/issues/7168) [#7318](https://github.com/ParadevAI/Paradev/issues/7318)
- Agent Deck (asheshgoplani): [#277](https://github.com/asheshgoplani/agent-deck/issues/277) [#397](https://github.com/asheshgoplani/agent-deck/issues/397) [#539](https://github.com/asheshgoplani/agent-deck/issues/539) [#544](https://github.com/asheshgoplani/agent-deck/issues/544) [#585](https://github.com/asheshgoplani/agent-deck/issues/585) [#1369](https://github.com/asheshgoplani/agent-deck/issues/1369) [#2356](https://github.com/asheshgoplani/agent-deck/issues/2356)
- Emdash: [#1648](https://github.com/generalaction/emdash/issues/1648) [#1688](https://github.com/generalaction/emdash/issues/1688) [#1703](https://github.com/generalaction/emdash/issues/1703) [#2140](https://github.com/generalaction/emdash/issues/2140) [#3583](https://github.com/generalaction/emdash/issues/3583) [#3698](https://github.com/generalaction/emdash/issues/3698)
- Nimbalyst: [#26](https://github.com/nimbalyst/nimbalyst/issues/26) [#49](https://github.com/nimbalyst/nimbalyst/issues/49) [#653](https://github.com/nimbalyst/nimbalyst/issues/653) [#888](https://github.com/nimbalyst/nimbalyst/issues/888) [#889](https://github.com/nimbalyst/nimbalyst/issues/889) [#1261](https://github.com/nimbalyst/nimbalyst/issues/1261) [#1488](https://github.com/nimbalyst/nimbalyst/issues/1488) [#1799](https://github.com/nimbalyst/nimbalyst/issues/1799) [#2058](https://github.com/nimbalyst/nimbalyst/issues/2058)
- agent-manager: [#266](https://github.com/wainmann/agent-manager/issues/266) [#739](https://github.com/wainmann/agent-manager/issues/739) [#1029](https://github.com/wainmann/agent-manager/issues/1029) [#1186](https://github.com/wainmann/agent-manager/issues/1186)
- Pane: [#9](https://github.com/greenfield-inc/Pane/issues/9) [#822](https://github.com/greenfield-inc/Pane/issues/822) [#1028](https://github.com/greenfield-inc/Pane/issues/1028) [#1063](https://github.com/greenfield-inc/Pane/issues/1063) [#1433](https://github.com/greenfield-inc/Pane/issues/1433) [#1805](https://github.com/greenfield-inc/Pane/issues/1805) [#1958](https://github.com/greenfield-inc/Pane/issues/1958) [#1972](https://github.com/greenfield-inc/Pane/issues/1972)
- wmux: [#1](https://github.com/amirlehmam/wmux/issues/1) [#139](https://github.com/amirlehmam/wmux/issues/139) [#428](https://github.com/amirlehmam/wmux/issues/428) [#453](https://github.com/amirlehmam/wmux/issues/453)
- Maestro: [#1718](https://github.com/RunMaestro/Maestro/issues/1718) [#1940](https://github.com/RunMaestro/Maestro/issues/1940) [#1971](https://github.com/RunMaestro/Maestro/issues/1971) [#1974](https://github.com/RunMaestro/Maestro/issues/1974)
- Xum: [#891](https://github.com/coder/xum/issues/891) [#6421](https://github.com/coder/xum/issues/6421) [#6485](https://github.com/coder/xum/issues/6485) [#8275](https://github.com/coder/xum/issues/8275)
- tmux-ide: [#76](https://github.com/wavyrai/tmux-ide/issues/76)
- Claude Code: [#24384](https://github.com/anthropics/claude-code/issues/24384) [#104688](https://github.com/anthropics/claude-code/issues/104688) [#114140](https://github.com/anthropics/claude-code/issues/114140)

### Secondary (used for discovery or corroboration only)
- https://techcrunch.com/2026/11/04/meta-acquires-ai-coding-startup-conductor/
- https://thenextweb.com/news/meta-acquires-conductor-ai-coding-agents-superintelligence-labs
- https://letsdatascience.com/news/meta-acquires-conductor-ending-sign-ups-and-shutting-conduct-b7a47664
- https://thenewstack.io/spacex-cursor-grok-build/
- https://dealroom.co/news/177300-spacex-folds-cursor-into-grok-build-after-60b-deal/
- https://www.helpnetsecurity.com/2026/04/30/warp-open-source-client/
- https://www.engadget.com/ai/openai-brings-its-codex-coding-app-to-windows-195345429.html
- https://www.techrepublic.com/fr/article/news-openai-codex-windows-app-launch/
- https://awesome.ecosyste.ms/projects/github.com%2Fkikakkz%2Fwait-agent (WaitAgent discovery)
- https://dev.to/wong2kim/wmux-a-workspace-multiplexer-for-ai-coding-agents-2ali (wmux discovery)
- https://hashnode.com/blog/conductor-alternatives (first mention of the Meta deal, later confirmed by TechCrunch)
- https://www.codeagentswarm.com/en/guides/conductor-vs-codeagentswarm (discovery only; vendor-written)
