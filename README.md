# Switchbay

A free (Apache-2.0), Windows-first desktop monitor and connector for coding-agent CLIs (Claude Code, Codex CLI, Antigravity CLI `agy`, Gemini CLI, and generic CLIs).

Switchbay runs each agent's real TUI in a ConPTY pane hosted by a background Rust daemon (`switchbayd.exe`), learns state only through each agent's official mechanisms, answers approvals through the agent's own approval channels, shows vendor-reported quota numbers, and manages file-based handoffs between agents.

> **Not affiliated with Anthropic, OpenAI or Google.** Switchbay is an independent, Apache-2.0-licensed terminal host. It launches the coding-agent CLIs **you** have installed (Claude Code, Codex CLI, Gemini CLI and others), unmodified, under your own accounts and plans. Switchbay never makes requests to any AI vendor, never sees, stores or forwards your passwords, API keys or login tokens, and never resells or shares access. You sign in inside each vendor's own CLI. Your use of each CLI remains governed by that vendor's terms (for example Anthropic's Consumer or Commercial Terms and Usage Policy, OpenAI's Terms of Use, Google's Gemini CLI terms). Profiles are for running separate accounts that you own, such as personal and work, side by side; they are not a way to share an account or exceed a plan's usage limits. Claude Code is a trademark of Anthropic PBC; Codex and ChatGPT are trademarks of OpenAI; Gemini is a trademark of Google LLC.

## Verification & SmartScreen

> **Windows SmartScreen / Smart App Control.** Switchbay releases are not yet Authenticode-signed (we plan to apply for free open-source signing through SignPath Foundation after v0.2). Windows may show "Windows protected your PC". Before choosing **More info → Run anyway**, verify the download: `Get-FileHash .\Switchbay_X.Y.Z_x64-setup.exe -Algorithm SHA256` must match the line in `SHA256SUMS` on the same GitHub Release, and `gh attestation verify <file> --repo switchbay-app/switchbay` must succeed. If Smart App Control is on, Windows 11 may block unsigned apps outright; install via `winget install Switchbay.Switchbay` or wait for a signed release. Only download from this repository's Releases page.

## License

Apache License 2.0 — see [LICENSE](LICENSE), [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
