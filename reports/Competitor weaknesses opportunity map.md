# Competitor Weaknesses Opportunity Map (and Strengths to Borrow)

**Date:** 2026-12-08
**Product:** A Windows-first app that runs coding-agent CLIs (Claude Code, Codex, Gemini CLI, and others) side by side. It is a **pure connector**: it has no agent features of its own and uses only each agent's official mechanisms (hooks, skills, plugins, config, app-server, ACP, OSC 7501, telemetry).
**Builds on (not repeated here):** `research/competitive-landscape.md`, `reports/Connector layer for coding agents.md`, and `research_notes/Connector layer for coding agents/`. Those cover feature matrices, per-agent integration surfaces and Windows architecture. This report adds issue-tracker evidence about weaknesses and strengths, a full Herdr deep dive, theme scoring, wedges and positioning.

**How to read the evidence:**
- **"R/C"** means GitHub reactions / comments, collected with `gh api search/issues` on 2026-12-08.
- **"NP"** means the issue was closed as "not planned" (the competitor's own "won't fix").
- **HN numbers** are points / top-level comments, from the HN Algolia API on 2026-12-08.
- **[unverified]** marks claims from secondary sources or vendor self-description that I couldn't confirm in a primary source.

**Method limits:**
- **Reddit was not reachable.** reddit.com blocks both automated search and the JSON API from this environment, so I could not mine r/ClaudeAI, r/ChatGPTCoding or r/codex directly. Community demand comes from Hacker News and DEV instead, and Reddit-based claims are absent rather than guessed.
- **The DEV search connector needed re-authentication,** so I found DEV posts through web search restricted to dev.to.
- **Large repos skew comment counts.** In anthropics/claude-code, openai/codex, microsoft/vscode and warpdotdev/warp, CI bot threads dominate the comment rankings, so I used targeted title searches there.

---

## 1. Executive summary

1. **The category's biggest weakness is still "which agent needs me?", and every competitor gets it wrong in public.**
   - cmux: [#1027](https://github.com/manaflow-ai/cmux/issues/1027) (45/9, open).
   - Intelligent Terminal (IT): false "Waiting for input" in [#1425](https://github.com/microsoft/intelligent-terminal/issues/1425) and [#1466](https://github.com/microsoft/intelligent-terminal/issues/1466).
   - Herdr: status latches in [#198](https://github.com/herdrdev/herdr/issues/198) (0/23), [#1630](https://github.com/herdrdev/herdr/issues/1630), [#3871](https://github.com/herdrdev/herdr/issues/3871), [#4573](https://github.com/herdrdev/herdr/issues/4573) and [#5799](https://github.com/herdrdev/herdr/issues/5799), plus [#1217](https://github.com/herdrdev/herdr/issues/1217) closed NP.
   - wmux (openwong2kim): "N need you" disagrees with the panes in [#935](https://github.com/openwong2kim/wmux/issues/935).
   - Also affected: wmux (amirlehmam) [#151](https://github.com/amirlehmam/wmux/issues/151), ccmanager [#227](https://github.com/kbwo/ccmanager/issues/227) and Pane [#1028](https://github.com/greenfield-inc/Pane/issues/1028).
2. **Competitors get status by polluting the user's global agent config, and users notice.**
   - Orca writes 11–13 hook entries into `~/.claude/settings.json` without asking ([#15496](https://github.com/stablyai/orca/issues/15496)). Those hooks inflate every Claude session by about 100K tokens, and Orca closed that report as **not planned** ([#20845](https://github.com/stablyai/orca/issues/20845)).
   - IT's global hooks break agents used outside the terminal ([#1453](https://github.com/microsoft/intelligent-terminal/issues/1453), [#1448](https://github.com/microsoft/intelligent-terminal/issues/1448)).
   - Herdr's integrations write into every agent's global config directory, and the Codex `config.toml` change survives uninstall ([Herdr integrations docs](https://herdr.dev/docs/integrations/)). An HN user left Herdr because it "was causing errors/warnings in ordinary terminal sessions" ([HN 49203412](https://news.ycombinator.com/item?id=49203412)).
   - The connector principle (per-launch `--plugin-dir`, `--settings`, `-c` overrides, env vars) is the direct fix. That makes this the most defensible wedge, because competitors would have to re-architect to match it.
3. **Strong demand points at unserved cross-vendor problems:**
   - **Multiple accounts.** Claude [#18435](https://github.com/anthropics/claude-code/issues/18435) has 1,554/276. Orca has per-project Claude account [#23227](https://github.com/stablyai/orca/issues/23227) (49/13), multiple subscriptions [#11557](https://github.com/stablyai/orca/issues/11557) (46/11), and [#30567](https://github.com/stablyai/orca/issues/30567) closed NP.
   - **Usage and limits.** Claude [#16157](https://github.com/anthropics/claude-code/issues/16157) has 728/1,505, Codex [#28879](https://github.com/openai/codex/issues/28879) has 557/211, and [HN 47586176](https://news.ycombinator.com/item?id=47586176) has 331 points.
   - **Cross-agent handoff.** About 8 DEV how-to posts, [HN Ctx](https://news.ycombinator.com/item?id=47836740) (72) and [HN Skillsync](https://news.ycombinator.com/item?id=49743049) (68).
   - **A common view of skills, MCP and plugins.** Pane closed this as NP ([#152](https://github.com/greenfield-inc/Pane/issues/152)), Nimbalyst closed a related request as NP ([#43](https://github.com/nimbalyst/nimbalyst/issues/43)), and the AGENTS.md / `.agents/skills` requests have 6,696 and 689 reactions ([#6235](https://github.com/anthropics/claude-code/issues/6235), [#31005](https://github.com/anthropics/claude-code/issues/31005)).
4. **Windows is still neglected even by those who claim it.**
   - **Not available on Windows:** cmux ([#1012](https://github.com/manaflow-ai/cmux/issues/1012), 53/20) and Paradev ([#499](https://github.com/ParadevAI/Paradev/issues/499), [#3207](https://github.com/ParadevAI/Paradev/issues/3207), [#5209](https://github.com/ParadevAI/Paradev/issues/5209)).
   - **Herdr on Windows** is unsigned, has partial IME support, and used to flash console windows (an NP issue, [#1480](https://github.com/herdrdev/herdr/issues/1480)).
   - **The Codex app on Windows** freezes ([#20214](https://github.com/openai/codex/issues/20214), 87/114) and fails `.cmd` spawns ([#40752](https://github.com/openai/codex/issues/40752)).
   - **Claude Desktop on Windows** has an orphaned-process relaunch bug ([#42776](https://github.com/anthropics/claude-code/issues/42776), 97/208), and Claude's agent view has a ConPTY width bug ([#80123](https://github.com/anthropics/claude-code/issues/80123)).
5. **Users fear lock-in, accounts and churn.**
   - **Login walls:** Warp's "Login required" ([#900](https://github.com/warpdotdev/warp/issues/900), 506/199), the VS Code Agents window requiring GitHub ([#318578](https://github.com/microsoft/vscode/issues/318578), 43) and Paradev "make login non-required" ([#2685](https://github.com/ParadevAI/Paradev/issues/2685), 23).
   - **Shutdowns and churn:** Vibe Kanban "Bring back old UI" (NP, 33/39), the Claude Squad abandonment threads ([#214](https://github.com/smtg-ai/claude-squad/issues/214), [#250](https://github.com/smtg-ai/claude-squad/issues/250)), and "YC means VC means … enshittification" about Herdr ([HN 49201599](https://news.ycombinator.com/item?id=49201599)).
   - Herdr had to relicense from AGPL to Apache because companies banned AGPL ([#1340](https://github.com/herdrdev/herdr/issues/1340), 29/39).
6. **Top wedges, in ranked order** (section 6):
   1. honest cross-agent attention status;
   2. zero-footprint integration;
   3. Windows-native done right;
   4. a per-pane account/profile;
   5. a cross-vendor usage and quota board;
   6. an approval inbox that is safe by default;
   7. a "what can each agent see" inventory;
   8. file-based handoff;
   9. durable sessions;
   10. a local-first trust package;
   11. bring-any-agent presets;
   12. multi-repo workspaces.
7. **Strengths to borrow** (section 6A):
   - Herdr's strict Working/Blocked/Done/Idle model and its core that survives window close;
   - IT's native agent profiles;
   - Paradev's and Herdr's published integration-depth tables;
   - wmux's "jump to next waiting" shortcut;
   - Orca's and Paradev's quota cards;
   - line comments on diffs sent back to the agent.

   Herdr (Apache-2.0), IT (MIT), wmux (MIT), Orca (MIT) and ccmanager (MIT) code can be reused with attribution. Claude Squad, Warp and Pane (AGPL or AGPL plus terms) can only inspire ideas.
8. **Main threat: Herdr, not Microsoft.**
   - **Herdr** has 54.8k stars, YC backing, Apache-2.0, a GPU desktop app, 18 agent integrations and native Windows. It has the same "runs what you already run" pitch. Its gaps are global config writes, telemetry on by default, unsigned Windows builds, and agent-to-agent orchestration that drifts away from the pure-connector stance.
   - **IT** has the Windows brand and Store/winget distribution, but small traction (2.3k stars, top issue 7 reactions) and the same global-hook problems.

---

## 2. Herdr deep dive

### 2.1 Facts

| Item | Finding | Source |
|---|---|---|
| Repos | `herdrdev/herdr` (TUI plus server, Rust): 54,812 stars, 4,424 forks, 569 open, created 2026-03-22, pushed 2026-12-05. `herdrdev/herdr-app` (GPU desktop app, Rust): 4,014 stars, 1,064 open, created 2026-10-16. `herdrdev/herdr-core` ("terminals for coding agents"): 1,142 stars, created 2026-10-16 | `gh api` 2026-12-08 |
| License | **Apache-2.0** for all three. Originally AGPL-3.0 (described as dual-licensed in May 2026). Relicensed on 2026-07-22 after the author wrote that engineers "want to run herdr at work, and they can't. Their company's open-source policy rejects AGPL outright" | [#1340](https://github.com/herdrdev/herdr/issues/1340) (29/39); LICENSE commit history |
| Funding / business | Joined Y Combinator ("The runtime stays open", [HN 49201003](https://news.ycombinator.com/item?id=49201003), 281 pts). **No pricing page or paid tier found.** The site FAQ says the app, herdr-core and the TUI "are all open source". The README lists "enterprise / partnership: hey@herdr.dev". Third-party listings conflict, and one still cites AGPL ([aitoolsatlas](https://aitoolsatlas.ai/tools/herdr/pricing), stale) [paid plans unverified, likely future enterprise] | [herdr.dev](https://herdr.dev/), [README](https://github.com/herdrdev/herdr) |
| Architecture | "herdr doesn't wrap or replace them; it owns their terminals." A background **server/core** keeps terminals running when the client closes or SSH drops. After a reboot it restores the layout and can resume supported agents, but "the original processes do not survive". The app uses libghostty ([HN 50298958](https://news.ycombinator.com/item?id=50298958)) and is "one rust binary, no electron". Spaces → tabs → panes; JS "mods" draw panels; keyboard-first with mouse support | [README](https://github.com/herdrdev/herdr), [herdr-app README](https://github.com/herdrdev/herdr-app) |
| State detection | Each pane is marked working / blocked / idle (the app adds **Done**). It finds the agent process, then reads the screen using "detection manifests". "When an integration also reports state, Herdr uses those reports instead of reading the screen." Blocked is strict: only "when the live bottom-buffer snapshot matches known visible approval". It also takes self-reports over a socket (`herdr pane report-agent`) and supports OSC 7501 and OSC 7577 (resume) | [agents docs](https://herdr.dev/docs/agents/), [herdr-app README](https://github.com/herdrdev/herdr-app) |
| Integrations | **18 agents with an integration** (Claude Code, Codex, Copilot, Cursor, OpenCode, Pi, OMP, Droid, Devin, Kimi, Kilo, Hermes, Qoder, Qwen, Letta, MastraCode, Grok, Antigravity). State-only support for Amp, Kiro, Maki, Gemini ("less tested") and Cline. `herdr integration install <agent>` **writes into the agent's global config**: for Claude a script plus `settings.json` hook entries, for Codex `hooks.json` and "enables hooks in `config.toml`", and **uninstall leaves `config.toml` unchanged** | [integrations docs](https://herdr.dev/docs/integrations/) |
| Agent-native features | "agents drive herdr through the cli and socket api: they can spawn panes, prompt each other, and wait until another agent is genuinely blocked". It ships an agent skill (`herdr-app --skill`) and a plugin marketplace | [README](https://github.com/herdrdev/herdr) |
| Remote / mobile | Saved SSH machines in one window; mobile access "No account, and your terminals never pass through us" | [herdr.dev](https://herdr.dev/), herdr-app [#306](https://github.com/herdrdev/herdr-app/issues/306) (47/18) |
| Privacy | herdr-app: "Usage telemetry is on by default in releases." Auto-update defaults to Automatic (it could not be disabled until [#207](https://github.com/herdrdev/herdr-app/issues/207), 19/8). Mods are "trusted code, not sandboxed" | [herdr-app README](https://github.com/herdrdev/herdr-app) |

### 2.2 Windows status

The [Windows page](https://herdr.dev/docs/windows-beta/) says native Windows is supported for "most core workflows", with capabilities that "differ from Linux and macOS". The URL still says `windows-beta`.

- **Works:**
  - persistent local sessions;
  - ConPTY panes with a bundled app-local ConPTY;
  - attaching from Windows Terminal and PowerShell;
  - SSH remotes;
  - git and worktree detection;
  - notifications.
- **Partial:**
  - live cwd;
  - IME ("Windows does not use a drawn cursor to position IME composition");
  - image paste;
  - Kitty graphics;
  - plugins ("preview and best-effort").
- **Unsupported:** "Signed binary / SmartScreen avoidance", direct terminal attach and live server handoff.
- **Install:** `irm … | iex` with `-ExecutionPolicy Bypass`, plus a fallback for "endpoint-protected Windows".
- **Windows issues:**
  - a remote stall over named pipes ([#3701](https://github.com/herdrdev/herdr/issues/3701), 3/24);
  - multi-line paste into Claude submitting at the first newline ([#4251](https://github.com/herdrdev/herdr/issues/4251), 0/24);
  - the clipboard image bridge breaking ([#4314](https://github.com/herdrdev/herdr/issues/4314), 2/23);
  - curl console windows flashing ([#1468](https://github.com/herdrdev/herdr/issues/1468) 14/13, [#1480](https://github.com/herdrdev/herdr/issues/1480) **NP**);
  - no uninstall ([herdr-app #464](https://github.com/herdrdev/herdr-app/issues/464), 12/5);
  - no winget package ([herdr-app #128](https://github.com/herdrdev/herdr-app/issues/128));
  - Windows agent harnesses not restored on startup ([herdr-app #99](https://github.com/herdrdev/herdr-app/issues/99), **NP**).
- **WSL** was added as a default local profile ([herdr-app #172](https://github.com/herdrdev/herdr-app/issues/172), 44/8). WSL distros as separate machines are still open ([#1761](https://github.com/herdrdev/herdr-app/issues/1761)).

### 2.3 Herdr weaknesses (top 10)

| # | Weakness | Evidence (R/C) |
|---|---|---|
| 1 | Status errors across agents | [#198](https://github.com/herdrdev/herdr/issues/198) latches on working (0/23); [#1630](https://github.com/herdrdev/herdr/issues/1630) Claude always idle (3/9); [#3871](https://github.com/herdrdev/herdr/issues/3871) Antigravity permission shown idle (4/12); [#4573](https://github.com/herdrdev/herdr/issues/4573) AskUserQuestion shown idle (5/11); [#5799](https://github.com/herdrdev/herdr/issues/5799) Copilot idle during work (8/12); [#1217](https://github.com/herdrdev/herdr/issues/1217) "complete" while Claude waits, **NP** (7/10); [#4814](https://github.com/herdrdev/herdr/issues/4814) Codex reports go to stale panes (6/9, open); [#803](https://github.com/herdrdev/herdr/issues/803) nix-wrapped Claude not detected (15/20, open) |
| 2 | Global config writes; integrations persist outside Herdr | [integrations docs](https://herdr.dev/docs/integrations/) (Codex `config.toml` left changed; `.herdr-backup` files on Windows); [HN 49203412](https://news.ycombinator.com/item?id=49203412) "MCP auth state failing inside herdr… causing errors/warnings in ordinary terminal sessions" |
| 3 | Windows second-class | §2.2: unsigned, partial IME, `irm \| iex` with Bypass, NP console flashing |
| 4 | Resource use | [#4506](https://github.com/herdrdev/herdr/issues/4506) "Server burns 10+ CPU cores" with about 20 panes (2/19); [#1134](https://github.com/herdrdev/herdr/issues/1134) 60Hz limit (35/5, open) |
| 5 | Session loss across reboot | herdr-app [#406](https://github.com/herdrdev/herdr-app/issues/406) (41/11), [#974](https://github.com/herdrdev/herdr-app/issues/974) (19/14), [#429](https://github.com/herdrdev/herdr-app/issues/429) Pi restore **NP** (33/2). The README admits "the original processes do not survive" |
| 6 | Telemetry on by default; trust worries after YC | herdr-app README; [HN 49201599](https://news.ycombinator.com/item?id=49201599) "YC means VC means commercialization means enshitification"; [HN 49202041](https://news.ycombinator.com/item?id=49202041) the stagex packager will "patch out any corpo tracking" |
| 7 | Worktree and layout requests rejected | [#261](https://github.com/herdrdev/herdr/issues/261) worktree directory placeholders **NP** (24/13); [#323](https://github.com/herdrdev/herdr/issues/323) workspace reorder API **NP** (17/3); [#1282](https://github.com/herdrdev/herdr/issues/1282) wrapped links **NP** (18/8) |
| 8 | Product split and multi-window | TUI vs app agent sharing [#63](https://github.com/herdrdev/herdr-app/issues/63) (40/11); multiple windows [#475](https://github.com/herdrdev/herdr-app/issues/475) (34/0), [#948](https://github.com/herdrdev/herdr-app/issues/948) (28/11) |
| 9 | Steep learning curve | [HN 50301261](https://news.ycombinator.com/item?id=50301261) "had no idea how to close it… gave up and went back to tmux" |
| 10 | Scope drift into orchestration | Agents "spawn panes, prompt each other" ([README](https://github.com/herdrdev/herdr)). This is not a pure connector, and the extra API surface needs maintaining ([#4919](https://github.com/herdrdev/herdr/issues/4919)) |

### 2.4 Herdr strengths to borrow

| Strength | Evidence | Reuse |
|---|---|---|
| Strict blocked semantics plus a four-state model (Working/Blocked/Done/Idle, where "Done" means finished while you looked away) | [agents docs](https://herdr.dev/docs/agents/); [HN 48823618](https://news.ycombinator.com/item?id=48823618) praises the agent list with idle/blocked/working | Apache-2.0: detection manifests can be reused with attribution |
| A core that outlives the window and updates ("Your terminals keep running through an update") | herdr-app README; [#306](https://github.com/herdrdev/herdr-app/issues/306) | Pattern |
| Self-report protocol (`pane.report_agent`, OSC 7577 resume) as an open standard agents adopt | [add herdr support](https://herdr.dev/docs/add-herdr-support/); 5 agents self-report | Accept the same reports (Connector report N8) |
| Native renderer (libghostty, no Electron) | [HN 50298958](https://news.ycombinator.com/item?id=50298958) "switched … after a decade of using tmux" | Idea |
| Published per-agent support table | [agents docs](https://herdr.dev/docs/agents/) | Idea |
| Worktree management | [HN 48828063](https://news.ycombinator.com/item?id=48828063) "the killer feature is the git worktree management" | Idea |

---

## 3. Weaknesses and strengths for each competitor

Repo facts below are from `gh api` on 2026-12-08. Architecture details are in `competitive-landscape.md` §3 and are not repeated.

### 3.1 Microsoft Intelligent Terminal (MIT, 2,337 stars)

| # | Weakness | Evidence (R/C) |
|---|---|---|
| 1 | Global hooks break agents outside the terminal | [#1453](https://github.com/microsoft/intelligent-terminal/issues/1453) (1/1, open); [#1448](https://github.com/microsoft/intelligent-terminal/issues/1448) "Critical Bug: Hook breaks Antigravity"; [#1406](https://github.com/microsoft/intelligent-terminal/issues/1406) invalid JSON breaks all tool calls; [#1369](https://github.com/microsoft/intelligent-terminal/issues/1369) fails under the Copilot sandbox; [#1207](https://github.com/microsoft/intelligent-terminal/issues/1207) OpenCode V2 plugin fails (0/5) |
| 2 | False "Waiting for input" | [#1425](https://github.com/microsoft/intelligent-terminal/issues/1425) "most of the sidebar alerts are false" (0/4); [#1466](https://github.com/microsoft/intelligent-terminal/issues/1466) |
| 3 | Agent breadth gaps | Antigravity [#228](https://github.com/microsoft/intelligent-terminal/issues/228) (5/3); custom ACP agents missing from the picker [#1472](https://github.com/microsoft/intelligent-terminal/issues/1472); "Agent session management does not yet work for custom agents" (faq) |
| 4 | Defaults to Copilot, with GitHub login friction | Default agent is Copilot (README); [#215](https://github.com/microsoft/intelligent-terminal/issues/215) opens multiple Edge login tabs; GHE [#209](https://github.com/microsoft/intelligent-terminal/issues/209); BYOK [#192](https://github.com/microsoft/intelligent-terminal/issues/192) (4/3) |
| 5 | No SSH remote | [#333](https://github.com/microsoft/intelligent-terminal/issues/333) (3/0) |
| 6 | First-run experience | [#231](https://github.com/microsoft/intelligent-terminal/issues/231) (3/4) |
| 7 | "Too intelligent" / AI slop perception | [#1390](https://github.com/microsoft/intelligent-terminal/issues/1390); [#210](https://github.com/microsoft/intelligent-terminal/issues/210) "sloppification" **NP**; fork-not-upstream [#191](https://github.com/microsoft/intelligent-terminal/issues/191) |
| 8 | Low community traction | Top issue has only 7 reactions; most comment-heavy threads are bot "[aw]" CI runs (e.g. [#930](https://github.com/microsoft/intelligent-terminal/issues/930), 141 comments) |

**Strengths to borrow:**
- **Native agent profiles that keep the real TUI** (Microsoft-designed): `agentProfile.resumeArguments` and cmd shims with AutoRun disabled ([doc/agent-profiles.md](https://github.com/microsoft/intelligent-terminal)).
- **OSC 7501 support.** [#1096](https://github.com/microsoft/intelligent-terminal/issues/1096) was its second most-reacted issue.
- **Store and winget distribution**, which avoids SmartScreen problems.
- **WSL panes.** [#200](https://github.com/microsoft/intelligent-terminal/issues/200) is its top issue (7/11).
- **License:** MIT, so code can be reused.

### 3.2 wmux (openwong2kim, MIT, 474 stars)

Sources: gh issues; [DEV post](https://dev.to/wong2kim/i-tried-to-vibe-code-on-windows-it-broke-me-so-i-built-my-own-terminal-17a).

| # | Weakness | Evidence |
|---|---|---|
| 1 | Roster status disagrees with the panes | [#935](https://github.com/openwong2kim/wmux/issues/935) (0/11) |
| 2 | Updates break installs and sessions | [#537](https://github.com/openwong2kim/wmux/issues/537) restore after upgrade leaves panes blank and duplicates agents; [#502](https://github.com/openwong2kim/wmux/issues/502) updater crash; [#863](https://github.com/openwong2kim/wmux/issues/863) icons lost; [#1055](https://github.com/openwong2kim/wmux/issues/1055) |
| 3 | Shell-integration side effects | [#1267](https://github.com/openwong2kim/wmux/issues/1267) pwsh integration clobbers `$?` |
| 4 | Windows input to Claude | [#1930](https://github.com/openwong2kim/wmux/issues/1930) bare ESC ignored under win32-input-mode, **NP** |
| 5 | Scope sprawl (bots, A2A, MCP browser) and a heavy CI burden | Nightly-red threads ([#2450](https://github.com/openwong2kim/wmux/issues/2450), 0/31); [#922](https://github.com/openwong2kim/wmux/issues/922) browser caller scope unverified (0/11) |
| 6 | Signing | Only a SignPath test certificate (prior report) |

**Strengths to borrow:**
- **A Fleet attention list** with Needs you / Ready to review / Running / Idle.
- **A daemon that owns terminals.**
- **A phone approval app.**
- **Asks before installing hooks** (prior report).
- **Keeping Fleet open after a jump** ([#1542](https://github.com/openwong2kim/wmux/issues/1542)).
- **License:** MIT.

### 3.3 wmux (amirlehmam, MIT, 475 stars)

| # | Weakness | Evidence |
|---|---|---|
| 1 | Memory leaks | [#421](https://github.com/amirlehmam/wmux/issues/421) renderer reaches 6.2 GB after 92 h (0/15); [#139](https://github.com/amirlehmam/wmux/issues/139) crash loop leaves 251 orphaned MCP processes |
| 2 | ConPTY crashes | [#150](https://github.com/amirlehmam/wmux/issues/150) uncaught `conpty.node` error, 12 crashes (0/9) |
| 3 | Status inconsistency | [#151](https://github.com/amirlehmam/wmux/issues/151) (0/7); [#81](https://github.com/amirlehmam/wmux/issues/81) "Running state misleading" |
| 4 | Busy polling | [#141](https://github.com/amirlehmam/wmux/issues/141) `git diff` 10–42 times per second |
| 5 | Settings persistence and IME | [#19](https://github.com/amirlehmam/wmux/issues/19), [#5](https://github.com/amirlehmam/wmux/issues/5), [#12](https://github.com/amirlehmam/wmux/issues/12), [#1](https://github.com/amirlehmam/wmux/issues/1) Korean IME |
| 6 | Self-update permissions | [#167](https://github.com/amirlehmam/wmux/issues/167) |

**Strengths to borrow:**
- **Close to tray keeps sessions alive** ([#442](https://github.com/amirlehmam/wmux/issues/442)).
- **Ctrl+Shift+B jumps to the waiting agent.**
- **A workspace manifest committed to the repo** (prior report).
- **License:** MIT.

### 3.4 Orca (stablyai, MIT, 165,954 stars)

| # | Weakness | Evidence (R/C) |
|---|---|---|
| 1 | Global hook writes and token bloat | [#15496](https://github.com/stablyai/orca/issues/15496) "writes 11 managed hook entries… It does not ask" (5/0); [#20845](https://github.com/stablyai/orca/issues/20845) hooks add about 100K tokens per session, **NP**; [#1328](https://github.com/stablyai/orca/issues/1328) Windows backslash path breaks every hook |
| 2 | No per-project or multiple accounts | [#23227](https://github.com/stablyai/orca/issues/23227) (49/13); [#11557](https://github.com/stablyai/orca/issues/11557) (46/11); [#20512](https://github.com/stablyai/orca/issues/20512) failover on rate limit (16/28); [#30567](https://github.com/stablyai/orca/issues/30567) remember an account per project, **NP** |
| 3 | Can't add custom agents | [#2284](https://github.com/stablyai/orca/issues/2284) (40/39) |
| 4 | Performance and memory | [#6795](https://github.com/stablyai/orca/issues/6795) "suddenly VERY slow" (0/55); [#43246](https://github.com/stablyai/orca/issues/43246) "Performance 100x'd" (45/6); [#38108](https://github.com/stablyai/orca/issues/38108) 20 GB GPU leak; [#10928](https://github.com/stablyai/orca/issues/10928); [#9138](https://github.com/stablyai/orca/issues/9138) old daemons run forever (4/15) |
| 5 | Single window | [#6074](https://github.com/stablyai/orca/issues/6074) (131/51, open), its top issue |
| 6 | Multi-repo (fixed late) | [#1099](https://github.com/stablyai/orca/issues/1099) (124/30), [#21118](https://github.com/stablyai/orca/issues/21118) (43/16) |
| 7 | Scope creep into an IDE, and users want more | LSP [#3035](https://github.com/stablyai/orca/issues/3035) (54), [#961](https://github.com/stablyai/orca/issues/961), [#14872](https://github.com/stablyai/orca/issues/14872); embedded VS Code [#7754](https://github.com/stablyai/orca/issues/7754) (67). Out of scope for us |
| 8 | Windows enterprise blockers | [#43335](https://github.com/stablyai/orca/issues/43335) AMSI blocks runtime.ps1 (3/12); Kiro status **NP** [#7693](https://github.com/stablyai/orca/issues/7693) |
| 9 | Remote image paste | [#6364](https://github.com/stablyai/orca/issues/6364) (0/75) |

**Strengths to borrow:**
- **Usage and quota in the status bar plus an Accounts pane:** Copilot [#6892](https://github.com/stablyai/orca/issues/6892) (21) and Cursor [#15516](https://github.com/stablyai/orca/issues/15516).
- **Multi-repo project groups** ([#7568](https://github.com/stablyai/orca/issues/7568), 46).
- **Line notes on diffs sent back to the agent.**
- **License:** MIT.
- **Popularity:** 166k stars, the highest adoption in the category.
- **Asked for but not built:** "jump to next agent that needs input" ([#12577](https://github.com/stablyai/orca/issues/12577)) is still open.

### 3.5 Claude Squad (AGPL-3.0, 8,947 stars)

| # | Weakness | Evidence |
|---|---|---|
| 1 | Abandonment | [#214](https://github.com/smtg-ai/claude-squad/issues/214) "No more updates?" (16/1); [#250](https://github.com/smtg-ai/claude-squad/issues/250) "Project Seems Abandoned" (11/2) |
| 2 | Brittle tmux scraping | [#51](https://github.com/smtg-ai/claude-squad/issues/51) **NP** (9/18), [#216](https://github.com/smtg-ai/claude-squad/issues/216) (14/10), [#189](https://github.com/smtg-ai/claude-squad/issues/189) |
| 3 | Worktree and branch config rejected | [#86](https://github.com/smtg-ai/claude-squad/issues/86) **NP** (10), [#88](https://github.com/smtg-ai/claude-squad/issues/88) **NP** (7), [#260](https://github.com/smtg-ai/claude-squad/issues/260) env/port hook (8) |
| 4 | Multi-repo rejected | [#89](https://github.com/smtg-ai/claude-squad/issues/89) **NP** (7), [#56](https://github.com/smtg-ai/claude-squad/issues/56) (6/8) |
| 5 | Agent loses MCP | [#143](https://github.com/smtg-ai/claude-squad/issues/143) "spawns with no MCP servers", **NP** (0/9) |
| 6 | Slow TUI | [#215](https://github.com/smtg-ai/claude-squad/issues/215) **NP** |
| 7 | Broken autoyes | [#151](https://github.com/smtg-ai/claude-squad/issues/151) **NP** (4/7) |
| 8 | No Windows | [#275](https://github.com/smtg-ai/claude-squad/issues/275) (prior report) |

**Strengths to borrow:**
- **A simple worktree-per-session model.**
- **Pause and resume.**
- **License:** AGPL, so ideas only, no code.

### 3.6 asheshgoplani/agent-deck (MIT, 1,375 stars)

| # | Weakness | Evidence |
|---|---|---|
| 1 | Terminal input regressions | [#539](https://github.com/asheshgoplani/agent-deck/issues/539) (11/4), [#544](https://github.com/asheshgoplani/agent-deck/issues/544) (11/6), [#397](https://github.com/asheshgoplani/agent-deck/issues/397), [#585](https://github.com/asheshgoplani/agent-deck/issues/585), [#445](https://github.com/asheshgoplani/agent-deck/issues/445) |
| 2 | UI freezes and slow creation | [#39](https://github.com/asheshgoplani/agent-deck/issues/39) 2–11 s freeze; [#36](https://github.com/asheshgoplani/agent-deck/issues/36) |
| 3 | Watchdog kills sessions | [#3098](https://github.com/asheshgoplani/agent-deck/issues/3098) (0/13) |
| 4 | Fragile with agent upgrades | [#2511](https://github.com/asheshgoplani/agent-deck/issues/2511) OpenCode 2.x (0/11) |
| 5 | Cross-agent events rejected | [#6](https://github.com/asheshgoplani/agent-deck/issues/6) **NP** |
| 6 | WSL-only on Windows | [#277](https://github.com/asheshgoplani/agent-deck/issues/277) (prior report) |
| 7 | Wastes tokens | [#64](https://github.com/asheshgoplani/agent-deck/issues/64) `claude -p "."` to get a session id, **NP** |

**Strengths to borrow:**
- **A cost dashboard.**
- **An MCP and skills manager.**
- **Fork and resume.**
- **Name:** collision, rename needed (prior report).
- **License:** MIT.

### 3.7 cmux (manaflow-ai, GPL "NOASSERTION", 29,116 stars)

| # | Weakness | Evidence (R/C) |
|---|---|---|
| 1 | No Linux or Windows | [#330](https://github.com/manaflow-ai/cmux/issues/330) (221/62); [#1012](https://github.com/manaflow-ai/cmux/issues/1012) (53/20) |
| 2 | Flaky status | [#1027](https://github.com/manaflow-ai/cmux/issues/1027) (45/9, open) |
| 3 | Layout and session persistence | [#480](https://github.com/manaflow-ai/cmux/issues/480) (50/16); [#2086](https://github.com/manaflow-ai/cmux/issues/2086) (37/2); [#1663](https://github.com/manaflow-ai/cmux/issues/1663) (27/10); a #469 comment says workspaces are gone after reboot |
| 4 | Forced bypass permissions | [#3547](https://github.com/manaflow-ai/cmux/issues/3547) "Latest update forces Claude bypass permissions" (27/20) |
| 5 | Paid tier controversy | [#542](https://github.com/manaflow-ai/cmux/issues/542) "Founder's Edition", **NP** (28/10) |
| 6 | Worktrees not core | [#156](https://github.com/manaflow-ai/cmux/issues/156) **NP** |
| 7 | SSH typing and hangs | [#674](https://github.com/manaflow-ai/cmux/issues/674) **NP** (10/5); [#6130](https://github.com/manaflow-ai/cmux/issues/6130) **NP** |
| 8 | Huge bot and CI noise in the tracker | e.g. [#31381](https://github.com/manaflow-ai/cmux/issues/31381) (1,028 comments) |

**Strengths to borrow:**
- **Vertical tabs, notifications, and `cmux notify` from any hook.** "What's your favorite cmux feature?" [#469](https://github.com/manaflow-ai/cmux/issues/469) got 136 reactions. The Show HN got 198 points ([HN 47079718](https://news.ycombinator.com/item?id=47079718)).
- **OSC 9/777 notifications that "just work".**
- **License:** GPL, so ideas only.

### 3.8 Pane (greenfield-inc, AGPL plus 7(b), 721 stars)

| # | Weakness | Evidence |
|---|---|---|
| 1 | False "finished" notifications | [#1028](https://github.com/greenfield-inc/Pane/issues/1028) |
| 2 | Common MCP, skills and hooks layer rejected | [#152](https://github.com/greenfield-inc/Pane/issues/152) **NP**: "you end up in settings nightmare if you want to replicate/share same or subset of MCPs/Skills/Plugins/Hooks" |
| 3 | Repo config runs code without asking | [#376](https://github.com/greenfield-inc/Pane/issues/376) `pane.json` setup command runs after registration, **NP** |
| 4 | Restart loses sessions | [#1329](https://github.com/greenfield-inc/Pane/issues/1329) orchestrator relaunch uses `--session-id` instead of `--resume`, **NP** |
| 5 | Unclear orchestration cost | [#612](https://github.com/greenfield-inc/Pane/issues/612) "Orchestration cost is quadratic", **NP** |
| 6 | Hardcoded billing account in remote preview | [#719](https://github.com/greenfield-inc/Pane/issues/719) |
| 7 | Windows `.cmd` and orphaned processes | [#1433](https://github.com/greenfield-inc/Pane/issues/1433), [#1958](https://github.com/greenfield-inc/Pane/issues/1958) (prior report) |

**Strengths to borrow:**
- **Masked secrets.**
- **Port isolation.**
- **`@mention` terminals.**
- **Handoff.**
- **License:** ideas only.

### 3.9 Nimbalyst (MIT, 2,157 stars; free Individual tier, paid Teams per [pricing](https://nimbalyst.com/pricing/))

| # | Weakness | Evidence |
|---|---|---|
| 1 | Token-greedy manager | [#889](https://github.com/nimbalyst/nimbalyst/issues/889) (5/13) |
| 2 | Ignores user-level Claude config | [#43](https://github.com/nimbalyst/nimbalyst/issues/43) load `~/.claude/.mcp.json`, **NP** |
| 3 | Session loss and crashes | [#65](https://github.com/nimbalyst/nimbalyst/issues/65) (0/11), [#70](https://github.com/nimbalyst/nimbalyst/issues/70), [#71](https://github.com/nimbalyst/nimbalyst/issues/71) Windows resume, [#190](https://github.com/nimbalyst/nimbalyst/issues/190) exits on Windows (0/9) |
| 4 | No WSL or SSH | [#26](https://github.com/nimbalyst/nimbalyst/issues/26) (9/8), [#49](https://github.com/nimbalyst/nimbalyst/issues/49) (12/9) |
| 5 | GitHub-only | [#1488](https://github.com/nimbalyst/nimbalyst/issues/1488) |
| 6 | Own chat layer, so agent parity gaps | [#46](https://github.com/nimbalyst/nimbalyst/issues/46) **NP** |

**Strengths to borrow:**
- **Session kanban.**
- **iOS app.**
- **License:** MIT.

### 3.10 Vibe Kanban (Apache-2.0, 28,946 stars; company shut down, community-maintained)

| # | Weakness | Evidence |
|---|---|---|
| 1 | UI churn | [#2687](https://github.com/BloopAI/vibe-kanban/issues/2687) "Bring back old UI", **NP** (33/39); [#2509](https://github.com/BloopAI/vibe-kanban/issues/2509), [#2730](https://github.com/BloopAI/vibe-kanban/issues/2730), [#2288](https://github.com/BloopAI/vibe-kanban/issues/2288) (17/26) |
| 2 | Login and cloud migration | [#2952](https://github.com/BloopAI/vibe-kanban/issues/2952), [#2812](https://github.com/BloopAI/vibe-kanban/issues/2812), [#1374](https://github.com/BloopAI/vibe-kanban/issues/1374) (0/11) |
| 3 | Self-hosting and export | [#3396](https://github.com/BloopAI/vibe-kanban/issues/3396) (19/9); GitLab [#1697](https://github.com/BloopAI/vibe-kanban/issues/1697) (26/9) and [#268](https://github.com/BloopAI/vibe-kanban/issues/268) **NP** |
| 4 | Worktree cleanup | [#765](https://github.com/BloopAI/vibe-kanban/issues/765) (19/14); turning off worktrees [#2472](https://github.com/BloopAI/vibe-kanban/issues/2472) **NP** |
| 5 | Agent startup failures | [#1731](https://github.com/BloopAI/vibe-kanban/issues/1731) (1/31), [#2077](https://github.com/BloopAI/vibe-kanban/issues/2077) (13/14) |
| 6 | Arbitrary ACP agents | [#2365](https://github.com/BloopAI/vibe-kanban/issues/2365) (10) |
| 7 | Notifications rejected | [#1110](https://github.com/BloopAI/vibe-kanban/issues/1110) **NP**, [#2882](https://github.com/BloopAI/vibe-kanban/issues/2882) **NP** |

**Strengths to borrow:**
- **Kanban of tasks to agents.**
- **Inline diff comments.**
- **License:** Apache.

### 3.11 Warp (agent features; AGPL client, 66,243 stars)

| # | Weakness | Evidence |
|---|---|---|
| 1 | Login and cloud | [#900](https://github.com/warpdotdev/warp/issues/900) "Login required without a reason" (506/199). Warp Agent CLI requires signing in ([pricing](https://www.warp.dev/pricing)) |
| 2 | Usage-based paid AI | Build $20, Max $200, Factories with a per-agent-hour fee ([pricing](https://www.warp.dev/pricing)); BYO model [#4339](https://github.com/warpdotdev/warp/issues/4339) (1,453/145) |
| 3 | Third-party agent support is partial | Notifications are unsupported for Amp, Auggie, Gemini CLI, Droid and Pi, and Claude Code sessions don't appear in the Agent Management Panel ([docs](https://docs.warp.dev/agent-platform/cli-agents/overview)); custom wrappers [#8579](https://github.com/warpdotdev/warp/issues/8579); notifications broke after a Claude update [#10715](https://github.com/warpdotdev/warp/issues/10715) |
| 4 | Input breaks Claude | Shift+Enter [#6401](https://github.com/warpdotdev/warp/issues/6401) (80/104); image paste [#7069](https://github.com/warpdotdev/warp/issues/7069); mouse [#6868](https://github.com/warpdotdev/warp/issues/6868); scrolling [#8089](https://github.com/warpdotdev/warp/issues/8089) |
| 5 | No CLI-agent session restore | [#14960](https://github.com/warpdotdev/warp/issues/14960), [#14720](https://github.com/warpdotdev/warp/issues/14720) |
| 6 | No tab or status API for hooks | [#13895](https://github.com/warpdotdev/warp/issues/13895) |
| 7 | Opinionated UI, NP closures | [#3189](https://github.com/warpdotdev/warp/issues/3189) disable blocks **NP** (27/46); [#6629](https://github.com/warpdotdev/warp/issues/6629) **NP** (46/48); ACP [#7326](https://github.com/warpdotdev/warp/issues/7326) (92/34, open) |

**Strengths to borrow:**
- **Plugin-based Claude integration** through an official marketplace plugin ([docs](https://docs.warp.dev/agent-platform/cli-agents/claude-code.md)). This is the correct, connector-style mechanism.
- **Scale and reach:** "10 million Claude Code sessions" ([Anthropic case study](https://claude.com/customers/warp)) [vendor claim].
- **Vertical tabs** ([#2155](https://github.com/warpdotdev/warp/issues/2155), 236).
- **License:** AGPL, so ideas only.

### 3.12 ccmanager (MIT, 1,284 stars)

| # | Weakness | Evidence |
|---|---|---|
| 1 | State detection errors | [#227](https://github.com/kbwo/ccmanager/issues/227) idle while busy |
| 2 | Breaks agent resume and search | [#196](https://github.com/kbwo/ccmanager/issues/196) (0/6) |
| 3 | Worktree `.claude` and env copying | [#7](https://github.com/kbwo/ccmanager/issues/7), [#48](https://github.com/kbwo/ccmanager/issues/48); symlinked `node_modules` [#110](https://github.com/kbwo/ccmanager/issues/110) **NP** |
| 4 | Multi-repo | [#174](https://github.com/kbwo/ccmanager/issues/174), [#37](https://github.com/kbwo/ccmanager/issues/37) |
| 5 | Persistence like tmux | [#19](https://github.com/kbwo/ccmanager/issues/19) |
| 6 | Low demand signal | The top issue has only 4 reactions |

**Strengths to borrow:**
- **Per-agent state-detector classes with tests.**
- **`.worktreeinclude`.**
- **Filtering by state** ([#310](https://github.com/kbwo/ccmanager/issues/310)).
- **A per-worktree auto-approve toggle** ([#194](https://github.com/kbwo/ccmanager/issues/194)).
- **License:** MIT, so code can be reused.

### 3.13 Paradev (ex-Superset; MIT plus paid Pro, 17,289 stars)

| # | Weakness | Evidence (R/C) |
|---|---|---|
| 1 | No Windows or Linux | [#499](https://github.com/ParadevAI/Paradev/issues/499) (12), [#3207](https://github.com/ParadevAI/Paradev/issues/3207) "WINDOWS NEEDED PLEASE !!!" (9), [#5209](https://github.com/ParadevAI/Paradev/issues/5209), Linux [#405](https://github.com/ParadevAI/Paradev/issues/405) (23/12) |
| 2 | Login required | [#2685](https://github.com/ParadevAI/Paradev/issues/2685) (23/7); [#769](https://github.com/ParadevAI/Paradev/issues/769) "Cannot log in" (1/22) |
| 3 | Hardcoded bypass permissions | [#2419](https://github.com/ParadevAI/Paradev/issues/2419) (13/2) |
| 4 | Multi-repo rejected | [#2364](https://github.com/ParadevAI/Paradev/issues/2364) **NP** (22/6); [#1176](https://github.com/ParadevAI/Paradev/issues/1176) **NP**; [#4018](https://github.com/ParadevAI/Paradev/issues/4018) (6/16) |
| 5 | Upgrades lose workspaces | [#5537](https://github.com/ParadevAI/Paradev/issues/5537) (0/14); [#2731](https://github.com/ParadevAI/Paradev/issues/2731) (7/20) |
| 6 | No SSH | [#1513](https://github.com/ParadevAI/Paradev/issues/1513) (33/12) |
| 7 | Branch and worktree naming | [#7168](https://github.com/ParadevAI/Paradev/issues/7168) (16/5), [#7318](https://github.com/ParadevAI/Paradev/issues/7318) (12/7) |
| 8 | CJK rendering | [#4601](https://github.com/ParadevAI/Paradev/issues/4601) (9/13), [#4639](https://github.com/ParadevAI/Paradev/issues/4639) |
| 9 | Partial needs-input coverage | Its own [supported-agents table](https://docs.paradev.com/supported-agents) shows no needs-input state for 7 of 22 agents |

**Strengths to borrow:**
- **An honest per-agent capability table** covering status, resume, usage history and quota meter.
- **Quota cards for multiple Claude and Codex logins** ([compare page](https://paradev.com/compare/track-claude-code-and-codex-usage)).
- **"Continue with another agent."**
- **License:** MIT.

### 3.14 Built-in multi-agent views

| Built-in | Weaknesses (evidence) | Strengths to borrow |
|---|---|---|
| **Claude `claude agents` (agent view)** | ConPTY width stale on Windows [#80123](https://github.com/anthropics/claude-code/issues/80123) (14/10); `/model` and `/effort` mutate global settings and break the fleet view [#66402](https://github.com/anthropics/claude-code/issues/66402) (14/16); can't dismiss or complete sessions [#66202](https://github.com/anthropics/claude-code/issues/66202); sorting [#58243](https://github.com/anthropics/claude-code/issues/58243) (32/10); disabled on Bedrock, Vertex and Foundry [#58284](https://github.com/anthropics/claude-code/issues/58284); left arrow accidentally backgrounds sessions [#84068](https://github.com/anthropics/claude-code/issues/84068), [#75899](https://github.com/anthropics/claude-code/issues/75899); background worker crash loop [#74182](https://github.com/anthropics/claude-code/issues/74182); Claude-only; row summaries billed to you via a Haiku-class model ([docs](https://code.claude.com/docs/en/agent-view.md)) | State taxonomy (Working / Needs input / Idle / Completed / Failed / Stopped); `claude agents --json` as an official read API; a background supervisor |
| **Claude Desktop** | Orphaned-process lock on relaunch [#42776](https://github.com/anthropics/claude-code/issues/42776) (97/208); always-on-top on Windows [#85891](https://github.com/anthropics/claude-code/issues/85891) (292/123); bundled Cowork service that can't be disabled [#57371](https://github.com/anthropics/claude-code/issues/57371) (77/40); idle shown while a background task runs [#102690](https://github.com/anthropics/claude-code/issues/102690); multi-account switching [#18435](https://github.com/anthropics/claude-code/issues/18435) (1,554/276); WSL [#12506](https://github.com/anthropics/claude-code/issues/12506) (147), [#49933](https://github.com/anthropics/claude-code/issues/49933) (82) | Diff view with line comments; `.worktreeinclude`; notifications |
| **Codex app (Windows)** | Freezes [#20214](https://github.com/openai/codex/issues/20214) (87/114); `.cmd` spawn EINVAL after update [#40752](https://github.com/openai/codex/issues/40752) (52/87); MCP transport break [#40715](https://github.com/openai/codex/issues/40715) (81/71); ARM64 crash loop [#33381](https://github.com/openai/codex/issues/33381); Store-only installer [#21538](https://github.com/openai/codex/issues/21538) (40), [#13993](https://github.com/openai/codex/issues/13993) (271/87); WSL config and worktrees on `/mnt/c` [#13762](https://github.com/openai/codex/issues/13762) (62/28), [#13549](https://github.com/openai/codex/issues/13549); worktree location [#10599](https://github.com/openai/codex/issues/10599) (78); SQLite logs about 640 TB/yr [#28224](https://github.com/openai/codex/issues/28224) (617/157); Codex-only | Native Windows sandbox; worktrees; app-server API (official) |
| **VS Code Agents window** | No local or other agents [#318358](https://github.com/microsoft/vscode/issues/318358) (49/19); generic ACP [#340860](https://github.com/microsoft/vscode/issues/340860), [#265496](https://github.com/microsoft/vscode/issues/265496) (348/49); required GitHub auth [#318578](https://github.com/microsoft/vscode/issues/318578) (43, fixed); Claude bills Copilot quota instead of the Anthropic subscription [#314952](https://github.com/microsoft/vscode/issues/314952) (86, fixed); claude.ai login ignored [#341326](https://github.com/microsoft/vscode/issues/341326), [#104837](https://github.com/anthropics/claude-code/issues/104837) (37); SDKs 3 weeks behind [#337382](https://github.com/microsoft/vscode/issues/337382); WSL [#316564](https://github.com/microsoft/vscode/issues/316564); co-author added silently [#348208](https://github.com/microsoft/vscode/issues/348208); orphaned sessions [#305818](https://github.com/microsoft/vscode/issues/305818) (117) | Inbox triage; identifiable worktree names ([#299417](https://github.com/microsoft/vscode/issues/299417) shows demand) |

---

## 4. Unmet demand from the community

Reddit could not be accessed (see the method limits at the top). The table below uses HN and DEV.

| Demand | Evidence | Served today? |
|---|---|---|
| **Hand a task from Claude to Codex (and back) when limits hit** | DEV how-to posts: [4-command worktree handoff](https://dev.to/gabrielanhaia/claude-code-hit-its-usage-limit-mid-task-hand-the-same-worktree-to-codex-in-4-commands-3b5), [hand a session and back](https://dev.to/aaron_w_ef987250d3531be6d/how-i-hand-a-claude-code-session-to-codex-and-back-without-re-explaining-anything-2poe), [pick up in Codex or Cursor](https://dev.to/open-agentic-brain-and-memory/hit-your-claude-code-limit-mid-feature-how-to-pick-up-in-codex-or-cursor-without-re-explaining-1be), [hand work between](https://dev.to/kristophermr/how-i-hand-work-between-claude-code-and-codex-on-the-same-codebase-25b7), [local handoff workflow](https://dev.to/qingsongcui/continue-a-claude-code-task-in-codex-or-cursor-a-local-handoff-workflow-og7), [dotbabel /handoff](https://dev.to/kaiohenricunha/dotclaude-handoff-portable-context-across-claude-code-codex-copilot-cli-and-gemini-cli-3733), [5-hour limit](https://dev.to/bargan/claude-code-hit-its-5-hour-limit-heres-what-i-built-to-handle-it-12d6); HN [Ctx](https://news.ycombinator.com/item?id=47836740) (72), [Skillsync](https://news.ycombinator.com/item?id=49743049) (68), where one commenter warns a full transcript switch "is going to burn subscription limits" ([HN 47854602](https://news.ycombinator.com/item?id=47854602)) | Only single-purpose scripts and macOS tools exist. No multi-agent manager offers handoff based on files and git |
| **One place for Claude and Codex usage and limits** | [HN 47586176](https://news.ycombinator.com/item?id=47586176) (331/224 comments); Claude [#16157](https://github.com/anthropics/claude-code/issues/16157) (728/1,505), [#38335](https://github.com/anthropics/claude-code/issues/38335) (545/887); Codex [#28879](https://github.com/openai/codex/issues/28879) (557/211), [#14593](https://github.com/openai/codex/issues/14593) (307/630); guides noting "four numbers to watch" ([getfleet](https://getfleet.cloud/guides/claude-code-and-codex-usage-limits), [lidnight](https://lidnight.app/en/guides/codex-claude-code-rate-limits/)) [secondary] | Paradev and Orca (in-app); menu-bar utilities. Nothing Windows-first and connector-based reads it from official telemetry |
| **Several accounts side by side** | Claude [#18435](https://github.com/anthropics/claude-code/issues/18435) (1,554/276), [#36151](https://github.com/anthropics/claude-code/issues/36151) (1,096); Orca [#23227](https://github.com/stablyai/orca/issues/23227), [#11557](https://github.com/stablyai/orca/issues/11557), [#30567](https://github.com/stablyai/orca/issues/30567) **NP**; DEV [two Claude accounts side by side](https://dev.to/sebastian_balog_c88dc2913/run-two-claude-code-accounts-side-by-side-without-logging-out-mac-windows-vs-code-56md) | Partially (Paradev quota cards). Per-pane config-dir profiles are not productized |
| **One view of MCP, skills and plugins across agents** | DEV: [manage skills and MCP across agents](https://dev.to/ryanreh99/how-i-manage-skills-and-mcp-servers-across-ai-coding-agents-jbj), [tired of configuring MCP in every tool](https://dev.to/gonewx/i-got-tired-of-configuring-mcp-servers-in-every-ai-tool-separately-4aig), [stop hand-syncing configs](https://dev.to/maxx_l/stop-hand-syncing-claude-code-and-codex-configs-enk), [config paths across 15 agents](https://dev.to/qingsongcui/every-mcp-skills-rules-config-path-across-15-ai-coding-agents-2026-verified-reference-1c0p); Pane [#152](https://github.com/greenfield-inc/Pane/issues/152) **NP**; AGENTS.md [#6235](https://github.com/anthropics/claude-code/issues/6235) (6,696/410), [#31005](https://github.com/anthropics/claude-code/issues/31005) (689/41); Codex "Full Claude Code Hook Parity" [#21753](https://github.com/openai/codex/issues/21753) (54/35) | Sync scripts exist, but they write configs. No **read-only** cross-agent inventory exists |
| **Native Windows, no WSL or tmux** | DEV: [wmux side by side](https://dev.to/wong2kim/wmux-run-claude-code-codex-and-gemini-cli-side-by-side-on-windows-pkg), [parallel agents on Windows without WSL or tmux](https://dev.to/eliseomdq/running-several-coding-agents-in-parallel-on-windows-without-wsl-or-tmux-1onh); HN Corgi "Windows will be supported in the future?" answered "via WSL2" ([HN 50223767](https://news.ycombinator.com/item?id=50223767)); cmux [#1012](https://github.com/manaflow-ai/cmux/issues/1012); Claude agent teams' split panes need tmux or iTerm2 ([docs](https://code.claude.com/docs/en/agent-teams.md)) | wmux, IT, Herdr (with caveats) and CodeShellManager |
| **Status without building tmux duct tape** | [HN 49202939](https://news.ycombinator.com/item?id=49202939) "duct taping a lot of functionality onto tmux … feels like duct tape"; [HN 48717413](https://news.ycombinator.com/item?id=48717413); [HN 48839477](https://news.ycombinator.com/item?id=48839477) (DIY hook spinners) | Herdr, cmux and IT, all with reliability issues (§1) |
| **Don't burn my tokens or touch my config** | Orca [#20845](https://github.com/stablyai/orca/issues/20845); Nimbalyst [#889](https://github.com/nimbalyst/nimbalyst/issues/889); agent-deck [#64](https://github.com/asheshgoplani/agent-deck/issues/64); Orca [#15496](https://github.com/stablyai/orca/issues/15496) (dotfiles diff) | Not served |
| **Install trust (signed, no curl\|bash)** | HN Corgi thread on curl\|bash ([HN 50218387](https://news.ycombinator.com/item?id=50218387)); Herdr "unsigned"; Codex Store-only complaints | IT (Store) only |

---

## 4A. Community demand: Reddit (secondary sources only)

**Method and limits (2026-12-08):**
- Direct Reddit access was blocked on three routes: API app creation failed ("max clients reached"), the Claude in Chrome extension blocks reddit.com, and web search refuses the reddit.com domain.
- The findings below therefore come from secondary write-ups (blogs, DEV, guides) that describe the same discussions. They are **corroborating signals, not primary evidence**: no upvote counts and no thread links.

| Signal | What secondary sources report | Supports wedge | Source |
|---|---|---|---|
| Context-switching between agents is the main pain | Tracking each agent's state and switching to whichever one needs input is described as "brutal"; the author runs 1–3 agents at once | Wedge 1 (honest status), jump-to-next | [gijs.substack.com](https://gijs.substack.com/p/running-multiple-ai-agents-in-parallel) |
| Usage limits hit hard when running agents in parallel | One user ran 8 sessions for a week and hit the weekly limit twice; parallel agents mean paying for parallel context windows | Wedges 4–5 (quota view, per-pane accounts) | [MindStudio](https://www.mindstudio.ai/blog/claude-code-agent-teams-parallel-collaboration), [Anthropic support](https://support.anthropic.com/en/articles/11145838) (Pro and Max limits are shared across Claude and Claude Code, so parallel instances exhaust them faster) |
| Switching accounts or providers when limits hit is a real practice | Tools exist just for this (see below). Anthropic has said that selling or sharing login credentials violates its policy | Wedge 4, with a **ToS boundary**: support the user's *own* accounts only, never credential sharing | [Yahoo Tech](https://tech.yahoo.com/ai/articles/anthropic-were-glad-claude-code-164658123.html) |
| Windows pain is about native vs WSL | No sandbox on native Windows; slow `/mnt/c` I/O from WSL; MCP servers ignored on native Windows in some versions; the Chrome extension can't reach Claude inside WSL | Wedge 3 (Windows done right): detect where the project lives and launch native or WSL to match | [DEV](https://dev.to/aicoding-guide/claude-code-on-windows-native-or-wsl-and-what-trips-people-up-3em3), [Eggie](https://eggie.io/guides/claude-code-codex-windows), [MCP.Directory](https://mcp.directory/blog/claude-code-mcp-on-windows-native-wsl-2026-complete-fix-guide) |

**Account and limit tools found during this pass** (verified with `gh api` on 2026-12-08). They are direct prior art for wedges 4 and 5:

| Repo | Stars | License | Last push | What it does | Stance |
|---|---|---|---|---|---|
| [farion1231/cc-switch](https://github.com/farion1231/cc-switch) | 159,913 | MIT | 2026-12-08 | Cross-platform desktop manager for Claude Code, Codex, OpenCode and others (providers and config switching) | Already in §5A: **coexist**, detect its managed files, and never fight its config writes |
| [kaitranntt/ccs](https://github.com/kaitranntt/ccs) | 2,913 | MIT | 2026-12-04 | Switch Claude accounts and providers through an OAuth proxy (CLIProxyAPI), with a dashboard | **Learn only.** The proxy approach goes against the connector principle, and routing OAuth through a proxy may raise ToS questions |
| [RJain12/code-switcher](https://github.com/RJain12/code-switcher) | 1 | MIT | 2026-09-25 | Pick between multiple Claude Code and Codex accounts with live usage, a handoff picker on limit errors, and a separate config dir per account | **Learn.** Closest to wedges 4–5; validates the idea of a per-account config dir (`CLAUDE_CONFIG_DIR` / `CODEX_HOME`) |

**Takeaway:** these sources corroborate the top wedges (status, quota and accounts, Windows) and add no new themes. Multi-account demand is real, but tools that switch accounts already exist with large adoption (cc-switch), so our angle should be **per-pane accounts via the official config-dir environment variables, with no proxy and no credential handling**, plus the cross-vendor quota view. That combination doesn't appear in the tools above.

---

## 5. Theme clusters and scoring matrix

**Scoring scales:**
- **Fail #:** the number of the 17 tracked products (14 third-party plus 3 built-ins) with documented failure.
- **Demand:** H (≥200 reactions, or several threads with ≥40), M (20–200), L (<20).
- **Connector:** whether this can be solved only with agents' official mechanisms.
- **Effort:** S, M or L for us.
- **Defensibility:** how hard it is for Microsoft (IT) or Herdr to copy, from L (easy) to H (needs a re-architecture or a stance they won't take).

| # | Theme | Fail # | Demand | Connector? (mechanism) | Effort | Defensibility |
|---|---|---|---|---|---|---|
| T1 | Unreliable status | 12 (IT, Herdr, both wmux, cmux, Pane, ccmanager, Claude Squad, Paradev partial, Warp partial, Claude Desktop, agent-deck) | H (cmux 45; many 10–25 comment threads) | **Yes**: per-session hooks (Claude, Codex, Gemini), OSC 7501, `claude agents --json`, Codex app-server events, ACP | M | M (accuracy and tests are a moat; IT and Herdr can improve) |
| T2 | Global config and hook pollution | 6 (IT, Orca, Herdr, Claude `/model`, Pane, ccmanager) | M (NP on Orca; HN churn) | **Yes**: `--plugin-dir`, `--settings`, Codex `-c`, env, ACP; never write global files | M | **H** (IT and Herdr are built around global installs) |
| T3 | Unsafe permission defaults | 5 (cmux, Paradev, dmux, Claude Squad autoyes, agent teams inherit bypass) | M (cmux 27/20) | **Yes**: answer through `PermissionRequest`, app-server `requestApproval`, ACP `session/request_permission`; never inject bypass | M | M |
| T4 | No or weak Windows | 9 (cmux, Paradev, Claude Squad, agent-deck, Corgi, Herdr partial, Codex app bugs, Claude Desktop bugs, Nimbalyst WSL) | H (Warp WSL 1,039; Codex installer 271; cmux 53) | Yes (our PTY host; agents' own Windows builds) | L | L vs IT, M vs Herdr |
| T5 | Vendor lock-in or narrow agent set | 7 (all 3 built-ins, IT custom agents, Orca presets, Warp partial, Vibe Kanban ACP) | H (VS Code ACP 348; Orca #2284 40/39) | **Yes**: launch any CLI; ACP optional | S | M |
| T6 | Account or cloud required | 5 (Warp, Vibe Kanban, Paradev, VS Code, IT Copilot/Edge login) | H (Warp #900 506/199) | Yes (no account by design) | S | H vs Warp/Paradev, L vs Herdr |
| T7 | Paid core features | 4 (Paradev Pro, Warp, cmux Founder's, Nimbalyst Teams) | L–M (cmux 28) | Yes | S | M |
| T8 | Data, privacy, telemetry | 4 (Herdr telemetry on by default, Codex logs 640 TB, Claude UA privacy 1,133, wmux plaintext scrollback) | H | Yes (opt-in telemetry, local only) | S | M |
| T9 | Crashes and session loss (updates, reboot) | 10 (Orca, Herdr, both wmux, Paradev, Nimbalyst, Warp, cmux, Pane, Claude Desktop) | M–H (Herdr 41; cmux 50) | Yes (our PTY daemon plus each agent's `--resume` / `resume` / OSC 7577) | M | L–M |
| T10 | Resource use | 6 (wmux amirlehmam, Herdr, Orca, Codex app, Claude Desktop Cowork, agent-deck) | M (Orca 45; Codex 87/114) | Yes (native, no Electron; event-driven, not polling) | M | M |
| T11 | Poor customization visibility (MCP, skills, plugins, hooks) | 7 (Pane NP, Nimbalyst NP, Claude Squad NP, ccmanager, Claude worktree `.claude` not copied, every built-in single-vendor, IT) | H (AGENTS.md 6,696; DEV posts) | **Yes, read-only**: `claude plugin list --json`, `claude mcp list`, Codex app-server `skills/list`, `plugin/list`, `hooks/list`, `mcpServerStatus/list`, `gemini extensions list`, `gemini mcp list` | M | **H** (nobody does it; cross-vendor by nature) |
| T12 | No cross-agent cost/quota view | 10 (IT per-pane only, Herdr, cmux, both wmux, Claude Squad, ccmanager, Pane, built-ins single-vendor) | **H** (728/1,505; 557/211; HN 331) | **Yes**: Claude statusline JSON `rate_limits` and `cost`, OTel; Codex `account/rateLimits/read`, `thread/tokenUsage/updated`; Gemini `result` stats, OTel | M | M–H (Microsoft won't build a Claude-quota board; Herdr could) |
| T13 | No handoff | 13 (all except Paradev, Pane, Maestro, partly Orca) | M (≈8 DEV posts; HN 72 and 68) | **Yes**: write HANDOFF.md, commit or branch, launch the target with its official prompt argument and AGENTS.md | S–M | M |
| T14 | Setup friction and unsigned installs | 6 (Herdr, wmux, Codex Store-only, Orca AMSI, IT first run, Claude Squad install) | M (Codex 271) | Yes (signed MSIX/winget) | M | L vs IT |
| T15 | Abandonment, churn and rug-pull risk | 6 (Claude Squad, Vibe Kanban, Conductor, Herdr license/YC, cmux paid edition, VS Code UI churn 388) | M | Yes (permissive license, small scope) | S | M |
| T16 | Multi-account per project or pane | 4 (Orca NP, Claude Desktop, VS Code login, IT) | **H** (1,554/276; Orca 49 and 46) | **Yes**: per-pane `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, Gemini settings dir / env [Gemini env var name to verify] | S | M |
| T17 | Multi-repo | 5 (Claude Squad NP, Paradev NP, ccmanager, Orca late, Nimbalyst) | M–H (Orca 124) | Yes (workspace grouping; Claude `--add-dir`) | S–M | L |
| T18 | Worktree configuration (location, naming, cleanup) | 6 (Herdr NP, Claude Squad NP, Codex app, Vibe Kanban, Paradev, VS Code) | M (Codex 78) | Yes (call agents' own `--worktree` flags or plain git; never delete dirty trees) | M | L |
| T19 | Terminal input correctness (Shift+Enter, paste, IME) | 8 (Warp, Herdr, agent-deck, wmux, Orca, Paradev, Claude agent view, Codex) | M (Warp 80/104) | Yes (ConPTY, win32-input-mode) | M | L |

**Out of the connector principle (themes):** account auto-failover mid-task (Orca [#20512](https://github.com/stablyai/orca/issues/20512)) as an automatic swap; LSP and embedded editor (Orca); local LLMs or BYOK models (Warp [#4339](https://github.com/warpdotdev/warp/issues/4339)); orchestration and agent-to-agent prompting (Herdr, wmux bots, Pane overseer). See section 8.

---

## 6. Ranked wedge opportunities

Ranking weights demand, failure breadth and defensibility, then filters for connector compatibility.

| Rank | Wedge | Competitor failures exploited | Evidence | Connector mechanism | One-line pitch |
|---|---|---|---|---|---|
| **1** | **Honest attention status** (Working / Needs you / Done / Idle / **Unknown**), with "jump to next" | IT #1425/#1466; Herdr #198/#1630/#3871/#4573/#5799/#1217 NP; cmux #1027; wmux #935/#151; Pane #1028; ccmanager #227; Paradev 7 of 22 agents without needs-input | §3 tables; HN "duct tape" 49202939 | Priority order: official signals (Claude hooks loaded per session plus `claude agents --json`; Codex app-server or hooks; Gemini hooks; ACP), then OSC 7501, then OSC 9/777, then a debounced screen fallback labelled "inferred". Golden tests per agent version | "Know which agent needs you, and when we don't know, we say so." |
| **2** | **Zero-footprint integration** ("leave no trace") | Orca #15496 and #20845 NP (about 100K tokens); IT #1453/#1448/#1406; Herdr global writes and the Codex `config.toml` residue; HN 49203412; Claude #66402 | §3.1, §3.4, §2.3 | Claude plugin via `--plugin-dir` or `--settings` JSON per launch; Codex `-c hooks…` / `--remote` app-server; env vars for OTel; hooks short-circuit unless the connector's env var is set. Provide a "config diff = 0" self-check | "Uninstall us and your agents are exactly as you left them. Nothing written to `~/.claude`, `~/.codex` or `~/.gemini`." |
| **3** | **Windows-native done right** | cmux #1012; Paradev #499/#3207/#5209; Herdr unsigned, IME and console-flash NP; Codex #20214/#40752/#13762; Claude Desktop #42776; agent view #80123; Warp #6401 | §1 item 4; §3 | Our ConPTY host (bundled ConPTY), `.cmd` resolution with AutoRun disabled (IT pattern), Job Objects, win32-input-mode, WSL distro panes, signed winget/MSIX | "Built on Windows, for Windows: signed, no WSL needed, WSL welcome." |
| **4** | **Per-pane account/profile** | Claude #18435 (1,554); Orca #23227/#11557/#30567 NP; VS Code login issues | §4 | Launch each pane with `CLAUDE_CONFIG_DIR`, `CODEX_HOME` (and the Gemini equivalent [verify]); remember per project; never handle credentials ourselves (each CLI runs its own login) | "Work and personal Claude, two Codex plans: one deck, each pane its own profile." |
| **5** | **Cross-vendor usage and quota board** | IT per-pane only; Herdr, cmux, wmux and the built-ins have none or are single-vendor | Claude #16157, Codex #28879, HN 47586176 | Claude statusline JSON (`rate_limits`, `cost`) via a per-session statusline command, OTel; Codex `account/rateLimits/read` and `thread/tokenUsage/updated`; Gemini stream `result` stats and OTel. Label sources; no re-tokenizing | "Every plan's 5-hour and weekly window in one strip, from the agents' own numbers." |
| **6** | **Approval inbox, safe by default** | cmux #3547; Paradev #2419; dmux #7; Claude Squad #151 NP; IT approvals only in its ACP pane | §3 | Claude `PermissionRequest` http hook (with a timeout, falls back to the native prompt); Codex app-server `requestApproval`; ACP `session/request_permission`; Gemini: alert and jump only. Never add bypass flags; any "auto" mode is explicit, per pane and visible | "Answer every agent's permission prompt from one list, without ever turning permissions off." |
| **7** | **"What can each agent see?" inventory** (read-only) | Pane #152 NP; Nimbalyst #43 NP; Claude Squad #143 NP; ccmanager #48; Claude #28041 | AGENTS.md 6,696; 4+ DEV posts | `claude plugin list --json`, `claude mcp list`; Codex app-server `skills/list`, `plugin/list`, `hooks/list`, `mcpServerStatus/list`; `gemini extensions list`, `gemini mcp list`; file scan of AGENTS.md, CLAUDE.md and `.agents/skills`. No writes in v1 | "See every skill, MCP server, plugin and hook each agent will load in this folder, side by side." |
| **8** | **File-based handoff** | Most tools have none; agent-deck #6 NP; Pane #708 NP | §4 (≈8 DEV posts; Ctx and Skillsync on HN) | Write `HANDOFF.md` (the source agent can be asked via a shipped **skill** to write it; otherwise the template is filled from the git diff and status), commit or branch, then start the target CLI in the same worktree with its official initial-prompt argument. No transcript conversion | "Out of Claude quota? Hand the branch to Codex with one key, and nothing gets re-explained." |
| **9** | **Durable sessions** | Orca #8261/#9138; Herdr-app #406/#429 NP; wmux #537; Paradev #5537; Nimbalyst #65; Warp #14960; cmux #480 | §3 | Separate PTY-host process survives UI crash and update; after reboot, relaunch with each agent's resume (`claude --resume <id>`, `codex resume`, OSC 7577) | "Close it, update it, crash it: your agents keep running." |
| **10** | **Local-first trust package**: no account, telemetry off, permissive license, no paid core, light on resources | Warp #900; Paradev #2685; Vibe Kanban #2952; Herdr telemetry and YC worries; cmux #542 NP; wmux 6.2 GB; Herdr 10 cores | §1 item 5 | Not an agent mechanism, just product policy | "No login. No telemetry. MIT. Under X MB RAM per pane." |
| **11** | **Bring-any-agent presets** with a published capability table | Orca #2284 (40/39); IT #1472; Warp #8579; VS Code #318358/#340860; Vibe Kanban #2365 | §3 | Any command line, plus optional ACP; capabilities detected (OSC 7501 probe `ESC]7501;?ST`, hooks available or not) | "If it runs in a terminal, it runs here, and we tell you exactly how well we support it." |
| **12** | **Multi-repo workspaces** | Claude Squad #89 NP; Paradev #2364 NP; Orca #1099 (late); ccmanager #174 | §3 | Workspace grouping (ours); Claude `--add-dir` for cross-repo context | "One workspace, many repos, every agent." |

**Opportunities that conflict with the connector principle** (listed only, out of scope; details in section 8):
- automatic account failover with session migration;
- agent-to-agent prompting and orchestration;
- converting transcripts between agents;
- our own chat UI or summary model;
- AI auto-approval;
- LSP or an embedded editor;
- our own MCP tool layer for agents;
- local or BYOK model routing.

---

## 6A. Strengths to borrow (ranked)

**License rule:** ideas from AGPL or GPL projects (Claude Squad, Warp, Pane, cmux, Maestro) are fine, but not their code. MIT and Apache code (Herdr, IT, wmux, Orca, ccmanager, Paradev, Nimbalyst, Vibe Kanban, CodeShellManager) can be reused with attribution and NOTICE files.

| Rank | Strength | Who does it well | Why users like it (evidence) | How we achieve it as a connector | License constraint |
|---|---|---|---|---|---|
| 1 | **Agent sidebar with a clear state model, including "Done while you were away"** | Herdr, Claude agent view, wmux Fleet, cmux | The core praise in Herdr HN threads ([48823618](https://news.ycombinator.com/item?id=48823618)); cmux #469 (136) | Wedge 1 signals; the state names follow Claude agent view's taxonomy | Herdr Apache (manifests reusable); wmux MIT; cmux GPL (ideas only) |
| 2 | **Terminals that outlive the window and updates** | Herdr core, openwong2kim/wmux daemon, Claude supervisor | Herdr-app #306/#406; "terminals keep running through an update" | Our PTY host; resume via each agent's own resume flags | Herdr Apache; wmux MIT |
| 3 | **Native agent profiles: the real TUI, not a wrapper** | IT native profiles, CodeShellManager, Herdr ("doesn't wrap or replace them") | The cmux README says "GUI orchestrators lock you into their workflow"; [HN 50301490](https://news.ycombinator.com/item?id=50301490) | Launch the official CLI in ConPTY; per-profile args, model and resume args | IT MIT |
| 4 | **Jump to the next agent that needs you** | wmux (Ctrl+Shift+B); requested in Orca [#12577](https://github.com/stablyai/orca/issues/12577) | Removes the hunt ("never hunt for the stuck one", Herdr) | Driven by wedge 1 state | Idea |
| 5 | **Published per-agent integration-depth table** | Paradev, Herdr, Warp | Sets honest expectations; avoids "status not determined" reports (Orca #7693 NP) | Auto-generated from capability probes | Idea |
| 6 | **Quota and usage cards for multiple logins** | Paradev, Orca | Orca #6892 (21), #15516; Paradev compare page | Wedge 5 telemetry plus wedge 4 profiles | Paradev and Orca MIT |
| 7 | **Line comments on diffs, sent back to the agent** | Orca, Paradev, Claude Desktop, Vibe Kanban | Common praised workflow (prior report) | Git diff is ours (not an agent feature). Delivery as text into the agent's input via bracketed paste, or Codex app-server `turn/start`, or ACP `session/prompt` | Orca and Vibe Kanban permissive |
| 8 | **Notifications from any hook through a small CLI** (`cmux notify`) | cmux, Herdr socket | [HN 47080908](https://news.ycombinator.com/item?id=47080908) | Ship a `deck notify` CLI for users' own hooks. We never install it into agents | Idea (cmux GPL) |
| 9 | **Per-agent detectors with golden tests** | ccmanager | Reliability (prior report) | Fallback layer only | MIT, code reusable |
| 10 | **Install via winget or Store, signed** | IT | Avoids SmartScreen and AMSI pain (Herdr, Orca #43335) | Distribution only | n/a |
| 11 | **Workspace manifest in the repo** | wmux | Reproducible team layouts | Ours | MIT |
| 12 | **Free phone or remote access with no account** | Herdr ("No account"), wmux, Claude Remote Control | Herdr-app #306 (47/18) | Prefer each agent's own remote (Claude Remote Control, Codex remote) over building our own relay. Later phase | Idea |

**Strengths that require our own agent features (out of scope):**
- Herdr's agents spawning and prompting each other;
- wmux bots that start Claude workers;
- Orca's orchestrator and native chat;
- Pane's Approvals MCP tool and overseer;
- Maestro's group chat;
- Claude agent view's AI row summaries;
- ccmanager's AI auto-approve.

---

## 6B. Product thesis: borrow X + exploit Y

**Thesis:** *Borrow Herdr's state model and durable core, IT's native profiles, and Paradev's honesty and quota cards. Exploit everyone's global-config pollution, false status, single-vendor views, account walls and weak Windows support.*

| Layer | Borrow (proven, liked) | Exploit (competitor failure) | Result |
|---|---|---|---|
| **Runtime** | Herdr or wmux durable core (S2); IT native profiles (S3); signed winget (S10) | Windows neglect (T4, T14); session loss (T9); resource bloat (T10) | A native Windows PTY host that survives UI updates, runs the real CLIs, and is signed |
| **Integration** | Warp's plugin-based Claude hookup (§3.11) | Global hook pollution (T2), the strongest wedge | Everything injected per launch; a "zero diff" guarantee |
| **Attention** | Herdr's strict 4-state model, wmux jump-to-next, ccmanager tests (S1, S4, S9) | False status everywhere (T1) | Trustworthy status with an explicit "Unknown", plus jump-to-next |
| **Control** | Line comments on diffs to the agent (S7) | Bypass-by-default (T3) | An approval inbox through official channels; never bypass |
| **Accounts and cost** | Paradev and Orca quota cards (S6) | Multi-account demand (T16) and single-vendor usage views (T12) | Per-pane profiles plus one cross-vendor quota strip from vendor telemetry |
| **Knowledge** | Paradev and Herdr capability tables (S5) | No cross-agent visibility (T11); no handoff (T13) | A read-only "what each agent sees" inventory, plus file-based handoff when quota runs out |
| **Trust** | Herdr's Apache relicense lesson (#1340) | Accounts (T6), paywalls (T7), telemetry (T8), churn (T15) | MIT, no login, telemetry off, a small and stable scope |

**The core loop users get:**
1. See who needs you (wedge 1).
2. Answer without switching (wedge 6).
3. Watch quota across plans and accounts (wedges 4 and 5).
4. When one runs out, hand the branch to another agent (wedge 8).
5. The deck never touches your agent configs (wedge 2) and never dies on update (wedge 9).

No competitor does steps 3–5 across vendors, and none does step 5's guarantee.

---

## 7. Positioning

> **For developers who run several coding-agent CLIs on Windows,** [Product] is the **connector deck** that shows which agent needs you, what each one costs and can see, and lets you hand work between them. It does all of this through each agent's own official mechanisms. **Unlike** Microsoft Intelligent Terminal and Herdr, it never writes to your global agent configs, and it says "unknown" instead of guessing. **Unlike** the Claude, Codex and VS Code built-ins, it is vendor-neutral and covers every plan you pay for. **Unlike** Orca, Paradev and Warp, it needs no account, has no paid core and adds no agent of its own.

**Tagline options:**
- "Every agent. Your config untouched."
- "The deck for every coding agent. It changes nothing in them."

**What we deliberately don't do:**
1. We don't build our own agent, chat UI, model routing, or AI summaries of your sessions.
2. We don't orchestrate agents: no agent-to-agent prompting, no bots, no task planner.
3. We don't auto-approve, and we never inject `--dangerously-skip-permissions` or similar flags.
4. We don't silently edit `~/.claude`, `~/.codex`, `~/.gemini` or any agent config. Any optional persistent install is opt-in, shown as a diff, and reversible.
5. We don't convert or rewrite agents' private session transcripts.
6. We don't handle credentials. Each CLI logs itself in.
7. We don't host anything in the cloud, require an account, or turn telemetry on by default.
8. We don't build an IDE (no LSP, no embedded editor).
9. We don't estimate cost by re-tokenizing transcripts as a primary source. Where no vendor number exists, we say so.

---

## 8. Out of scope (connector conflicts)

| Opportunity | Demand evidence | Why it conflicts | Connector-compatible alternative (if any) |
|---|---|---|---|
| Automatic account failover mid-task | Orca [#20512](https://github.com/stablyai/orca/issues/20512) (16/28) | Swapping accounts inside a live session means managing credentials and session state ourselves; may also conflict with vendor terms [unverified] | Show "limit hit" from telemetry and offer a one-click **handoff** (wedge 8) or a relaunch under another profile (wedge 4) |
| Agent-to-agent prompting and orchestration | Herdr README; wmux bots; Pane overseer ([#612](https://github.com/greenfield-inc/Pane/issues/612) NP shows its cost) | Adds agent features | Agents can call each other through their own MCP or plugins, which the user configures |
| Session transcript conversion (Ctx, Skillsync style) | HN [47836740](https://news.ycombinator.com/item?id=47836740), [49743049](https://news.ycombinator.com/item?id=49743049) | Writes into agents' private stores; burns quota ([HN 47854602](https://news.ycombinator.com/item?id=47854602)) | File-based handoff |
| Our own chat pane or ACP-only UI | IT Agent Pane; Nimbalyst; Orca native chat | Replaces the native TUI | Optional ACP for approvals only |
| AI auto-approve | ccmanager (experimental) | Our own agent feature; unsafe | Per-pane explicit permission mode passed to the agent's own flag, shown visibly |
| LLM summaries of sessions | Claude agent view (billed Haiku); Nimbalyst #889 | Our own model calls and tokens | Show the agent's own titles or last message |
| LSP or embedded editor | Orca [#3035](https://github.com/stablyai/orca/issues/3035), [#7754](https://github.com/stablyai/orca/issues/7754) | Product creep, not a connector | "Open in editor" |
| Our own MCP tools for agents (browser, terminals, approvals) | Pane, wmux, Termexo | Adds agent capabilities | None |
| BYOK or local-model routing | Warp [#4339](https://github.com/warpdotdev/warp/issues/4339) (1,453) | A model or agent feature | Launch agents that support local models (e.g. OpenCode) |
| Writing shared skills and MCP config across agents (sync) | DEV sync posts; Pane #152 | Writing agent configs breaks the zero-footprint rule | Read-only inventory in v1; later an opt-in "apply" through each agent's own CLI (`claude mcp add`, `codex mcp add`) with an explicit diff |

---

## 9. Sources

**Primary: GitHub repositories and issues.** Fetched with `gh api` on 2026-12-08. Issue links are inline in sections 2–6.
- [herdrdev/herdr](https://github.com/herdrdev/herdr)
- [herdrdev/herdr-app](https://github.com/herdrdev/herdr-app)
- [herdrdev/herdr-core](https://github.com/herdrdev/herdr-core)
- [microsoft/intelligent-terminal](https://github.com/microsoft/intelligent-terminal)
- [openwong2kim/wmux](https://github.com/openwong2kim/wmux)
- [amirlehmam/wmux](https://github.com/amirlehmam/wmux)
- [stablyai/orca](https://github.com/stablyai/orca)
- [smtg-ai/claude-squad](https://github.com/smtg-ai/claude-squad)
- [asheshgoplani/agent-deck](https://github.com/asheshgoplani/agent-deck)
- [manaflow-ai/cmux](https://github.com/manaflow-ai/cmux)
- [greenfield-inc/Pane](https://github.com/greenfield-inc/Pane)
- [nimbalyst/nimbalyst](https://github.com/nimbalyst/nimbalyst)
- [BloopAI/vibe-kanban](https://github.com/BloopAI/vibe-kanban)
- [warpdotdev/warp](https://github.com/warpdotdev/warp)
- [kbwo/ccmanager](https://github.com/kbwo/ccmanager)
- [ParadevAI/Paradev](https://github.com/ParadevAI/Paradev)
- [anthropics/claude-code](https://github.com/anthropics/claude-code)
- [openai/codex](https://github.com/openai/codex)
- [microsoft/vscode](https://github.com/microsoft/vscode)
- [google-gemini/gemini-cli](https://github.com/google-gemini/gemini-cli)

**Primary: official docs and sites.**
- Herdr: [herdr.dev](https://herdr.dev/), [Windows](https://herdr.dev/docs/windows-beta/), [agents](https://herdr.dev/docs/agents/), [integrations](https://herdr.dev/docs/integrations/), [add herdr support](https://herdr.dev/docs/add-herdr-support/)
- Paradev: [supported agents](https://docs.paradev.com/supported-agents)
- Warp: [pricing](https://www.warp.dev/pricing), [third-party CLI agents](https://docs.warp.dev/agent-platform/cli-agents/overview), [Claude Code plugin](https://docs.warp.dev/agent-platform/cli-agents/claude-code.md)
- Nimbalyst: [pricing](https://nimbalyst.com/pricing/)
- Claude Code: [agent view](https://code.claude.com/docs/en/agent-view.md), [agent teams](https://code.claude.com/docs/en/agent-teams.md)
- Vendor claim: [Anthropic Warp case study](https://claude.com/customers/warp)

**Community: Hacker News** (points and comments from the Algolia API, 2026-12-08).
- Herdr threads:
  - [48756578](https://news.ycombinator.com/item?id=48756578) "One terminal to rule them all" (404)
  - [48714802](https://news.ycombinator.com/item?id=48714802) (166)
  - [49201003](https://news.ycombinator.com/item?id=49201003) "joining Y Combinator" (281)
  - [50298436](https://news.ycombinator.com/item?id=50298436) "native app" (368)
- Other threads:
  - cmux [47079718](https://news.ycombinator.com/item?id=47079718) (198)
  - Corgi [50214373](https://news.ycombinator.com/item?id=50214373) (142)
  - Ctx [47836740](https://news.ycombinator.com/item?id=47836740) (72)
  - Skillsync [49743049](https://news.ycombinator.com/item?id=49743049) (68)
  - Claude usage limits [47586176](https://news.ycombinator.com/item?id=47586176) (331)
  - Parallel agents with tmux [47218318](https://news.ycombinator.com/item?id=47218318) (189)
- Individual comments are cited inline.

**Community: DEV.** All links are inline in section 4. These are mostly author-written tool posts, so their claims are self-reported.

**Secondary (used for discovery only):**
- [paradev.com compare](https://paradev.com/compare/track-claude-code-and-codex-usage)
- [getfleet usage guide](https://getfleet.cloud/guides/claude-code-and-codex-usage-limits)
- [lidnight guide](https://lidnight.app/en/guides/codex-claude-code-rate-limits/)
- [aitoolsatlas Herdr pricing](https://aitoolsatlas.ai/tools/herdr/pricing) (stale and conflicting; not relied on)

**Unverified or not collected:**
- Reddit sentiment (blocked).
- Orca pricing (no official page found; third-party listings conflict or describe other products called "Orca").
- Herdr's future paid plans.
- The Gemini CLI env var for a per-pane config dir.
- Whether swapping accounts mid-task conflicts with vendor terms.
