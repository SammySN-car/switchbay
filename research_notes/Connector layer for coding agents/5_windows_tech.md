# Workstream 5: Windows technical foundation for a connector (2026-12-08)

Repo metrics via gh api 2026-12-08.

## 1. ConPTY and PTY libraries
| Library | Facts | Known Windows issues |
|---|---|---|
| microsoft/node-pty | license "Other" (MIT-style; API reports NOASSERTION), 2,068 stars, pushed 2026-12-05; 1.2.0-beta.19 (2026-12-01) pre-release; ConPTY only, "Support for the `winpty` library has been removed. Windows 10 version 1809 (build 18309) or later is now required" (README) | open: #437 unable to kill pty process on Windows; #965 pseudoconsole never closed on natural exit -> leaks one conhost.exe per pty; #1025 ConoutConnection worker never disposed (~12 MB/PTY leak); #1007 concurrent spawn/kill crashes `conpty_console_list_agent` "AttachConsole failed"; #689 platform difference for non-existent commands; #904 crash on Electron exit (gh search) |
| @lydell/node-pty | MIT, 34 stars, pushed 2026-10-24; prebuilt binaries incl. bundled ConPTY (used by Pane, prior report) | small maintainer base |
| wezterm portable-pty (in wezterm/wezterm, license reported NOASSERTION - wezterm is MIT per its repo, verify) | 29,872 stars, 2,017 open | #4206 "portable-pty windows failed to write to pty" (open); #4784 terminal cleared while streaming (closed) |
| aymanbagabas/go-pty | MIT, 91 stars, pushed 2026-12-08, 6 open | maturity low (prior report: v0.2.3, sparse releases) |
| Windows Terminal (microsoft/terminal) | MIT, 105,618 stars | the reference ConPTY implementation; IT is a fork |
- **Bundled vs inbox ConPTY:** CodeShellManager ships "a bundled, current Microsoft ConPTY, so terminal replies reach your programs intact" (README) - i.e. the inbox conhost on older Windows builds mishandles terminal query replies; ship a current `conpty.dll` + `OpenConsole.exe` (from microsoft/terminal releases) rather than relying on the OS copy. node-pty exposes a `useConptyDll` option in recent versions (not re-verified this pass).
- **.cmd shims:** `codex` and `gemini` install as `%APPDATA%\npm\*.cmd` shims (observed locally); Claude's native installer gives `claude.exe`. IT's approach: "npm `.cmd` shims use the Windows system `cmd.exe` with AutoRun and delayed expansion disabled" (i.e. `cmd.exe /d /v:off /c ...`) (https://github.com/microsoft/intelligent-terminal/blob/main/doc/agent-profiles.md). Mind the 8,191-char cmd.exe limit (prior report, Maestro #1971) - pass long config via files/env, not argv.
- **Ctrl+C / process trees:** put every agent process tree in a **Job Object** with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`; Ctrl+C is delivered by writing `\x03` to the ConPTY input (ConPTY translates to CTRL_C_EVENT for the attached console); Pane #1958 and node-pty #437 show what happens without job objects (prior report + gh).
- **Terminal query replies leaking:** DA1/DA2/OSC color queries answered late appear as garbage in the agent's prompt (Agent Deck #2356, prior report). Mitigation: answer queries in the host emulator synchronously (xterm.js does), use current ConPTY, and do not run two emulators (headless + UI) that both answer. NEW: the **OSC 7501 feature-detection query** (`ESC ] 7501 ; ? ST` followed by `CSI c`) must be answered *before* the DA1 reply or programs conclude it is unsupported (https://www.superlogical.com/rex/docs/build/program-status).

## 2. Embedding terminals
- **xterm.js** (MIT, 21,406 stars, 6.0.0 latest 2025-12-22): standard in Electron/Tauri/WPF-WebView hosts (wmux, Orca, CodeShellManager, MulmoTerminal). Supports custom OSC handlers (`parser.registerOscHandler`) - needed for OSC 7501/9/777/133. `@xterm/headless` for a daemon-side mirror (screen state for detection and reattach).
- **Native rendering:** Windows Terminal's DX renderer (C++/WinUI) - only practical by forking WT/IT; libghostty (cmux, macOS) not on Windows.
- Recommendation: daemon keeps `@xterm/headless` (or Rust `vt100`/`alacritty_terminal`) as source of truth for screen snapshots; UI uses xterm.js WebGL.

## 3. App shell options
| Option | Pros | Cons |
|---|---|---|
| Electron (MIT, 124,369 stars) | node-pty + xterm.js ecosystem; every competitor uses it; Agent SDK (TS) and ACP TS SDK in-process | size/RAM; Electron-exit crash with node-pty (#904); auto-update must not kill PTYs (prior report Orca #8261) |
| Tauri 2 (Apache-2.0, 113,654 stars; tauri-cli v2.13.0 2026-11-28) | small, Rust daemon natural (portable-pty, ACP rust-sdk, `codex` protocol is Rust); WebView2 is inbox on Win11 | portable-pty Windows issues; TS SDKs need a Node sidecar if used |
| Fork Windows Terminal / Intelligent Terminal (both MIT) | best rendering, native ConPTY, Store/winget path; IT already has OSC 7501, sidebar, agent profiles | C++/WinUI complexity; competing head-on with Microsoft's own fork; merge burden from a fast-moving upstream |
| WT extension | WT has no general extension API for this (unverified; none documented in IT/WT docs seen) | - |
| WPF/WinUI + WebView2 xterm.js (CodeShellManager) | native Windows feel, small | Windows-only |
Recommendation: **Rust core daemon + Tauri 2 UI with xterm.js**, or Electron if speed-to-market and the TS SDKs matter more; keep the daemon process separate in either case.

## 4. Background daemon
- Precedents: Claude Code supervisor ("keeps working after you close agent view or your terminal"; roster `~/.claude/daemon/roster.json`) (https://code.claude.com/docs/en/agent-view.md); Codex shared app-server daemon (`codex app-server daemon start|stop|version`, TUI `--no-daemon`) (local help); openwong2kim/wmux "A standalone daemon owns every terminal" (README); CodeShellManager lacks it (#149).
- Design: per-user daemon (no admin), owns ConPTY handles + Job Objects, `@xterm/headless`/vt mirror + scrollback ring buffer, local IPC over a named pipe with an ACL restricted to the user SID plus a random token (wmux uses token-authenticated IPC). Also hosts: local HTTP endpoint for `http` hooks (Claude), OTLP receiver (Claude/Codex/Gemini telemetry), ACP client connections, Codex app-server client. UI attaches/detaches; updates swap UI first and only restart the daemon when no session is live (or hand sessions to the agents' own supervisors: `claude --bg`, Codex daemon).
- Delegate durability to agents where they provide it: for Claude, `claude --bg` + `claude attach` in a pane survives even a connector daemon crash; for Codex, the app-server daemon holds threads.

## 5. Reading agent files safely on Windows
| Agent | Windows paths |
|---|---|
| Claude | `%USERPROFILE%\.claude\` (settings.json, CLAUDE.md, skills, agents, commands, plugins, projects\<encoded>\<id>.jsonl, jobs, daemon), `%USERPROFILE%\.claude.json` (user MCP + state), project `.claude\`, `.mcp.json`; `CLAUDE_CONFIG_DIR` overrides (https://code.claude.com/docs/en/setup.md, sessions.md) |
| Codex | `%USERPROFILE%\.codex\` (`CODEX_HOME`): config.toml, hooks.json, AGENTS.md, rules, skills, plugins, sessions, *.sqlite; system `%ProgramData%\OpenAI\Codex\hooks.json`; skills `%USERPROFILE%\.agents\skills` |
| Gemini | `%USERPROFILE%\.gemini\settings.json`, `.gemini\skills`, extensions; `C:\ProgramData\gemini-cli\settings.json` and `system-defaults.json` |
| WSL | `\\wsl.localhost\<distro>\home\<user>\...` - separate homes; run discovery commands inside the distro (`wsl.exe -d <distro> -- claude plugin list --json`) rather than parsing over 9P |
Rules: prefer official CLI/JSON interfaces (`claude agents --json`, `claude plugin list --json`, `claude mcp list`, Codex app-server `*/list`, `gemini extensions list`) over parsing; open files read-only with share flags (`FILE_SHARE_READ|WRITE|DELETE`) so you never lock an agent's file (SQLite WAL DBs especially: never open Codex `*.sqlite` directly); treat JSONL as internal and tolerate schema drift; never read `auth.json`/`.credentials` files; normalize case and slashes; handle 8.3 paths; `HOME` unset -> use `USERPROFILE`.

## 6. Code signing for OSS
- **SignPath Foundation:** free for OSS; "SignPath verifies that the binary was built from your open source repository"; key in HSM; certificate issued by the Foundation (https://signpath.org/). Detailed eligibility on its Terms/Apply pages (not read). Real-world: openwong2kim/wmux and Termexo are *waiting* on Foundation approval (README), Orca uses it (prior report) - plan for weeks-months lead time and ship via winget/choco meanwhile (wmux: package managers "skip the SmartScreen prompt").
- Smart App Control can block unsigned binaries outright (openwong2kim/wmux README, issue #200).
- Microsoft's own option (Azure Trusted Signing / Artifact Signing) is paid; eligibility for individuals not verified here.
