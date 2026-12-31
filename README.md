# Switchbay

**One window for all your coding agents.** Switchbay is a free, open-source (Apache-2.0), Windows-first desktop app that runs the coding-agent CLIs you already use (Claude Code, Codex CLI, Antigravity CLI, Gemini CLI, or any other terminal agent) side by side, shows which one needs you, gathers their approval prompts into one inbox, and hands a task from one agent to another when you hit a limit.

It adds no AI of its own. It never calls a vendor API and never touches your logins. It only uses each agent's official hooks, plugins, settings flags and documented interfaces.

> **Status: v0.1.0, the first release.** The Windows installer is on the [Releases page](https://github.com/SammySN-car/switchbay/releases). The automated suite passes (500+ tests: 380 Rust, 146 UI), but the manual release checklist ([docs/release-checklist.md](docs/release-checklist.md)) is not finished, so expect rough edges. You can also [build it from source](#build-from-source).

## Install

1. Download `Switchbay_0.1.0_x64-setup.exe` from the [latest release](https://github.com/SammySN-car/switchbay/releases/latest).
2. [Verify it](#verifying-a-release) (SHA-256 and attestation). Windows may warn because the installer is not Authenticode-signed yet.
3. Run it. It installs for your user only, needs no administrator rights, and puts Switchbay in the Start menu. Your agents' logins stay where they are.
4. Install the agent CLIs you want to use; Switchbay finds them. Uninstalling keeps your data unless you tick the box to delete it.

Switchbay checks this repository's Releases page for updates (on by default; turn it off in Settings, Updates) and verifies each update's signature before installing.

## What it does

| | |
|---|---|
| **Run agents in real terminals** | Each agent's own TUI runs unmodified in a ConPTY pane (xterm.js), hosted by a background daemon. Close the window and the agents keep running; reopen and the panes reattach with scrollback. |
| **See who needs you** | A fleet view shows every session as `Working`, `Needs you`, `Idle`, `Done` or `Error`, with the source of that status (hook, app-server, window title, OSC) always visible. Windows toasts and a global shortcut jump you to the one that is waiting. |
| **One approval inbox** | Where the agent exposes an official approval channel (Claude Code hooks, the Codex app-server), you can allow or deny from the inbox. Where it does not (Antigravity, Gemini, generic CLIs), you get an alert that jumps to the pane. Approvals always need a human click: Switchbay never auto-approves and never passes bypass flags. |
| **See your quota** | A strip shows the usage numbers each vendor itself reports (Claude statusline, Codex rate limits, Antigravity usage), each labelled with its source. Nothing is guessed. |
| **Hand off between agents** | When a limit hits, Switchbay writes a `HANDOFF.md` package (last message, git status, diff stat, branch, commit) into the worktree and starts the next agent on it. You can resume the original session afterwards. |
| **Free chat windows** | **Open Claude chat** and **Open ChatGPT chat** open the websites in their own sign-in windows, with your own accounts and nothing shared with the agents. **Copy project context for chat** puts a redacted snapshot of the git-tracked files (small, standard or large) on the clipboard so you can paste it into either chat. Both are optional pages you open yourself. |
| **Profiles and worktrees** | Run separate accounts you own (work and personal) side by side through each CLI's own config-dir variable (Claude Code, Codex, Gemini CLI; Antigravity CLI through Google Application Default Credentials), see whether each is signed in, and start sessions in fresh git worktrees. |
| **Easy on the eyes** | A black-and-gold dark theme, plus light and high-contrast themes. Settings use plain titles, hints and units, and every screen works from the keyboard (Tab shows a visible focus, and a Skip to content link jumps past the sidebar). |
| **Zero footprint** | A built-in check hashes the agents' config files before and after sessions and reports anything Switchbay changed. The answer should be "0 changes". |

## Supported agents

| Agent | Status source | Approvals from the inbox | Quota source |
|---|---|---|---|
| Claude Code | Hooks (injected per session with `--plugin-dir`/`--settings`) | Yes | Claude statusline |
| Codex CLI | `codex app-server` (pinned to 0.177.1) | Yes, with a TUI fallback that alerts only | Codex rate limits |
| Antigravity CLI (`agy`) | `status_cmd` title command | Alert only | `agy usage` and title |
| Gemini CLI | Window title, screen dialogs and OSC 9 (hooks need the optional `scripts\gemini-hooks.ps1 install` on 0.73+, see [DEVIATIONS](docs/DEVIATIONS.md)) | Alert only | Daily-limit dialog only |
| Any other CLI (`opencode`, `aider`, ...) | OSC 7501, 9 and 777, plus labelled heuristics | Alert only | None |

Details, exact argv templates and the runtime self-checks that decide each fallback are in [docs/05](docs/05-agent-adapters.md) and [docs/16](docs/16-runtime-self-checks.md).

## How it fits together

```
 Switchbay.exe (Tauri 2 + Svelte + xterm.js)        <- stateless window, can close
        |   named-pipe JSON-RPC  (\\.\pipe\switchbay-<SID>)
        v
 switchbayd.exe (Rust daemon: tokio, SQLite)        <- owns every session
   |-- ConPTY panes (OpenConsole host, inbox conhost fallback), one Job Object per run
   |-- hook receivers on 127.0.0.1 (per session)  <-- switchbay-hook.exe, run by the agent
   |-- Codex app-server client (answers approvals)
   `-- quota, inventory, handoff and footprint services
```

The helpers are `switchbay-hook.exe` (forwards agent hooks to the daemon) and `switchbay-ctrl.exe` (sends Ctrl+C or Ctrl+Break to a session). The full design is in [docs/02-architecture.md](docs/02-architecture.md).

## Privacy and safety

- **No telemetry, no account, no cloud.** The only network use by Switchbay itself is the update check against this repository's GitHub Releases, verified with a minisign signature. The optional **Open Claude chat** and **Open ChatGPT chat** actions show claude.ai or chatgpt.com in a separate window that you sign in to yourself; Switchbay never reads or drives it.
- **No credentials.** Switchbay never reads, stores or forwards agent logins, tokens or API keys. Profiles keep only the *names* of environment variables to pass through and, for an Antigravity account, the path of a Google credentials file that you create (Switchbay never opens it). You sign in inside each vendor's own CLI.
- **Local only.** Hook receivers listen on loopback; the daemon pipe is restricted to your Windows user and needs a per-run token.
- **Human approval only.** No auto-approve, no `--dangerously-skip-permissions`, `--yolo` or similar flags; user-supplied extra arguments are checked against a forbidden list.

The threat model is in [docs/12-security-privacy.md](docs/12-security-privacy.md). To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Build from source

Requirements: Windows 11, Rust 1.100.1 (pinned by `rust-toolchain.toml`), Visual Studio 2022 Build Tools with the C++ workload and Windows 11 SDK, Node 22, pnpm 12.26 (via Corepack) and Git. Installed agent CLIs are only needed to use Switchbay, not to build or test it.

```powershell
git clone https://github.com/SammySN-car/switchbay.git
cd switchbay

pnpm -C app install --frozen-lockfile
pwsh scripts/fetch-conpty.ps1        # pinned OpenConsole payload from nuget.org, SHA-512/SHA-256 checked, never committed
cargo fetch
pwsh scripts/build-nsis.ps1          # builds the daemon and helpers, the UI and the NSIS installer
```

Run the checks the project uses:

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
cargo test --workspace --no-fail-fast -- --test-threads=1   # real ConPTY and named-pipe tests: run unsandboxed
pnpm -C app test
```

The tests use fake agents from `sb-testkit` and temporary directories. They never start a real agent CLI and never write to your real `~/.claude`, `~/.codex` or `~/.gemini`.

## Repository layout

| Path | What is in it |
|---|---|
| `crates/` | The Rust workspace: `sb-daemon`, `sb-pty` and `sb-vt` (terminal host), `sb-adapters` (one module per agent), `sb-state`, `sb-store` (SQLite), `sb-ipc` and `sb-protocol` (named-pipe JSON-RPC), `sb-hook`, `sb-ctrl`, `sb-codex-proto` and `sb-testkit` (fake agents and test harness) |
| `app/` | The Tauri 2 + Svelte desktop UI |
| `docs/` | The engineering spec (start at [docs/00-README.md](docs/00-README.md)), [DEVIATIONS.md](docs/DEVIATIONS.md) and the [release checklist](docs/release-checklist.md) |
| `research_notes/`, `spikes/` | The evidence behind the design decisions and the original measurement harnesses |
| `packaging/`, `scripts/` | Installer, winget and Scoop manifests, and the build scripts |

[DECISIONS.md](DECISIONS.md) holds the product decisions. [AGENTS.md](AGENTS.md) lists the standing rules for coding agents working in this repo.

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: behaviour changes update the matching doc in the same PR, and a change is done when its test passes. Never include credentials or real agent config in an issue or a test.

## Verifying a release

> **Windows SmartScreen / Smart App Control.** Switchbay releases are not yet Authenticode-signed (we plan to apply for free open-source signing through SignPath Foundation after v0.2). Windows may show "Windows protected your PC". Before choosing **More info → Run anyway**, verify the download: `Get-FileHash .\Switchbay_X.Y.Z_x64-setup.exe -Algorithm SHA256` must match the line in `SHA256SUMS` on the same GitHub Release, and `gh attestation verify <file> --repo SammySN-car/switchbay` must succeed. If Smart App Control is on, Windows 11 may block unsigned apps outright. Only download from this repository's Releases page.

## License

Apache License 2.0. See [LICENSE](LICENSE), [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Not affiliated

> **Not affiliated with Anthropic, OpenAI or Google.** Switchbay is an independent, Apache-2.0-licensed terminal host. It launches the coding-agent CLIs **you** have installed (Claude Code, Codex CLI, Gemini CLI and others), unmodified, under your own accounts and plans. Switchbay never makes requests to any AI vendor, never sees, stores or forwards your passwords, API keys or login tokens, and never resells or shares access. You sign in inside each vendor's own CLI. Your use of each CLI remains governed by that vendor's terms (for example Anthropic's Consumer or Commercial Terms and Usage Policy, OpenAI's Terms of Use, Google's Gemini CLI terms). Profiles are for running separate accounts that you own, such as personal and work, side by side; they are not a way to share an account or exceed a plan's usage limits. Claude Code is a trademark of Anthropic PBC; Codex and ChatGPT are trademarks of OpenAI; Gemini is a trademark of Google LLC.
