<div align="center">

<img src="app/native/icons/128x128.png" width="72" alt="">

# Switchbay

**One window for all your coding agents.**

Run Claude Code, Codex, Antigravity, Gemini or any other terminal agent side by side.<br>
See which one needs you, answer it, and move the work on when one hits a limit.

Windows 11 and WSL 2 · Free and open source · No account, no telemetry

[Install](#install) · [What it does](#what-it-does) · [Supported agents](#supported-agents) · [Privacy](#privacy) · [Build from source](#build-from-source)

</div>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/fleet-light.png">
  <img src="docs/images/fleet-dark.png" alt="The fleet: two sessions need an answer, each shown with the end of its terminal, next to the quota of every account">
</picture>

Switchbay runs the agent CLIs you already have, unmodified, in real terminals. It adds no AI of its own, never calls a vendor's API and never touches your logins.

## Install

1. Download the setup file from the [latest release](https://github.com/SammySN-car/switchbay/releases/latest) and [verify it](#verifying-a-release).
2. Run it. It installs for your user only and needs no administrator rights.
3. Open Switchbay and choose **New session**. It finds the agents you have installed.

> [!NOTE]
> The window and WSL support shown here are version 0.2.0, which is not released yet. The release page has 0.1.0, with the earlier window. Until 0.2.0 is out, [build it from source](#build-from-source).

## What it does

### Answer every agent from one inbox

Approval prompts from Claude Code and Codex arrive in one list, with the command or the change they are about. Allow or deny them there, or open the terminal. For other agents you get an alert that takes you to the right terminal. Every approval is your decision: Switchbay never answers for you.

![The inbox: one request to change a file and one to run a command, each with its answers](docs/images/inbox-dark.png)

### Hand work over when a limit hits

Switchbay writes what the next agent needs to know into the worktree: the last message, the branch, the commit and the uncommitted changes. Then it starts that agent there. The first session can be resumed later.

![The handoff dialog: the next agent, the profile, a note, and what goes along](docs/images/handoff-dark.png)

### Run agents on Windows or inside WSL

Choose where a session runs. Agents in a WSL 2 distribution use the Linux tools and files you have there, and show up in the same fleet, inbox and handoffs. [What works in WSL](docs/04-session-host.md#15-agents-inside-wsl) differs a little for each agent.

![The new session dialog with Ubuntu in WSL chosen as the place to run](docs/images/launch-wsl.png)

### And the rest

- **Sessions outlive the window.** A background service owns the terminals. Close the window and the agents keep working. Open it again and everything is where it was.
- **Quota in view.** The usage numbers each vendor reports itself, with their source. Nothing is guessed.
- **Profiles.** Keep your own work and personal accounts apart, each with its own sign-in.
- **Worktrees.** Start a session in a fresh git worktree, so agents don't get in each other's way.
- **Notifications.** A Windows notification or a global shortcut takes you to the session that waits.
- **Chat windows.** Open Claude or ChatGPT on the web in a window of its own, and copy a redacted snapshot of your project to paste there.
- **Nothing left behind.** A built-in check compares the agents' own config files before and after a session and reports any change.

## Supported agents

| Agent | How its status is known | Approvals | Quota |
|---|---|---|---|
| Claude Code | Hooks, added for each session | In the inbox | From its status line |
| Codex CLI | Its app-server (0.177.1) | In the inbox. In WSL, in the terminal | From its rate limits |
| Antigravity CLI | Its title command | Alert, then in the terminal | From `agy usage` |
| Gemini CLI | Window title and screen | Alert, then in the terminal | Only when the daily limit is reached |
| Any other CLI | Terminal notifications and screen | Alert, then in the terminal | None |

The exact commands are in [docs/05](docs/05-agent-adapters.md), and the checks that choose each fallback in [docs/16](docs/16-runtime-self-checks.md).

## Privacy

- **No telemetry and no cloud.** Switchbay itself connects only to GitHub, to check for a new release. You can turn that off. Updates are installed only if their signature is valid.
- **No credentials.** Agent logins, tokens and keys are never read, stored or passed on. You sign in inside each vendor's own CLI.
- **Only on your machine.** The service listens on loopback and on a pipe that only your Windows user can open.
- **You approve.** Switchbay never approves by itself and refuses flags that would skip approvals.

The threat model is in [docs/12](docs/12-security-privacy.md). To report a vulnerability, see [SECURITY.md](SECURITY.md).

## How it fits together

```mermaid
flowchart LR
  W["Switchbay.exe<br>the window, can close"] <-- "named pipe" --> D["switchbayd.exe<br>the service, owns every session"]
  D --> T["Agents in Windows terminals"]
  D --> L["Agents in WSL"]
  T -- "hooks" --> D
  L -- "hooks" --> D
```

All of it is Rust. The window is drawn natively with [Rune](https://github.com/anomalyco/rune), without a browser. Only the two chat windows use WebView2. The design is in [docs/02](docs/02-architecture.md).

## Build from source

You need Windows 11, Rust 1.100.1 (picked up from `rust-toolchain.toml`), Visual Studio 2022 Build Tools with the C++ workload and a Windows 11 SDK, Git, and Node 22, which only runs the installer packager and one test.

```powershell
git clone https://github.com/SammySN-car/switchbay.git
cd switchbay
pwsh scripts/fetch-conpty.ps1   # the pinned terminal host from nuget.org, checked by hash
cargo fetch
pwsh scripts/build-nsis.ps1     # the service, the window and the installer
```

To run the checks:

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
cargo test --workspace --no-fail-fast -- --test-threads=1
```

The tests use fake agents and temporary folders. They never start a real agent and never write to your agents' own config.

To look at the window with sample data, on Linux too: `cargo run -p switchbay-native -- --scene fleet-dark`.

## Contributing

Issues and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md) and the [spec](docs/00-README.md). [DECISIONS.md](DECISIONS.md) says why things are the way they are, and [DEVIATIONS.md](docs/DEVIATIONS.md) where the code differs from the spec. Never put credentials or real agent config in an issue or a test.

## Verifying a release

> **Windows SmartScreen / Smart App Control.** Switchbay releases are not yet Authenticode-signed (we plan to apply for free open-source signing through SignPath Foundation after v0.2). Windows may show "Windows protected your PC". Before choosing **More info → Run anyway**, verify the download: `Get-FileHash .\Switchbay_X.Y.Z_x64-setup.exe -Algorithm SHA256` must match the line in `SHA256SUMS` on the same GitHub Release, and `gh attestation verify <file> --repo SammySN-car/switchbay` must succeed. If Smart App Control is on, Windows 11 may block unsigned apps outright. Only download from this repository's Releases page.

## License

Apache License 2.0. See [LICENSE](LICENSE), [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Not affiliated

> **Not affiliated with Anthropic, OpenAI or Google.** Switchbay is an independent, Apache-2.0-licensed terminal host. It launches the coding-agent CLIs **you** have installed (Claude Code, Codex CLI, Gemini CLI and others), unmodified, under your own accounts and plans. Switchbay never makes requests to any AI vendor, never sees, stores or forwards your passwords, API keys or login tokens, and never resells or shares access. You sign in inside each vendor's own CLI. Your use of each CLI remains governed by that vendor's terms (for example Anthropic's Consumer or Commercial Terms and Usage Policy, OpenAI's Terms of Use, Google's Gemini CLI terms). Profiles are for running separate accounts that you own, such as personal and work, side by side; they are not a way to share an account or exceed a plan's usage limits. Claude Code is a trademark of Anthropic PBC; Codex and ChatGPT are trademarks of OpenAI; Gemini is a trademark of Google LLC.
