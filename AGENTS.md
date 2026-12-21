# AGENTS.md: standing instructions for any coding agent working in this repo

## What this project is
Switchbay is a free (Apache-2.0), Windows-first desktop **monitor and connector** for coding-agent CLIs: Claude Code, Codex CLI, Antigravity CLI (`agy`), Gemini CLI and generic CLIs. It hosts the user's own installed CLIs in terminal panes (ConPTY), shows live status for each session, gathers approval prompts into one inbox, manages handoffs between agents, and shows quotas. It integrates **only** through each agent's official mechanisms: hooks, plugins, `--settings` files, documented env vars, and the Codex app-server. It never adds its own AI features, never calls vendor APIs and never handles credentials.

Architecture: a Rust daemon `switchbayd.exe` (tokio, a custom DirectConptyBackend on ConPTY/OpenConsole, SQLite, named-pipe JSON-RPC), a Tauri 2 + Svelte + xterm.js UI `Switchbay.exe`, and the helpers `switchbay-hook.exe` and `switchbay-ctrl.exe`.

## The spec is binding
- `DECISIONS.md`: product decisions D1–D8.
- `docs/00-README.md`: index, glossary, ID conventions, non-negotiables. Read it first.
- `docs/01`–`docs/16`: full spec. `14-implementation-plan.md` holds the tasks, VT tests and milestones. `16-runtime-self-checks.md` lists every runtime check and its fallback. `15-risks-open-questions.md` §3 records why each decision was made.
- `research_notes/Unknowns resolution/*.md`: the evidence behind the decisions. Read it when you need the why; don't reopen decisions.
- `spikes/`: original C#/node harnesses. Their measured results are ground truth, already ported to Rust tests in F-08.
- `docs/DEVIATIONS.md`: every place the code differs from the spec. Read it before starting, and append to it whenever you deviate (task ID, spec reference, what you did, why).

Use exact names, IDs, paths, JSON shapes, argv templates, error codes and config keys from the spec. If the spec is contradictory, choose the option most consistent with DECISIONS.md and the 00-README non-negotiables, log it in DEVIATIONS.md, and continue.

## How to work
- Branch `feat/v0.1`. One commit per task, with the task ID in the message (`feat(C-24): ...`, `fix(C-03/VT-05): ...`).
- Follow the task order and dependencies in doc 14. A task is done only when its acceptance test passes.
- Write the test first. Tests must exercise real behaviour (real ConPTY, real named pipes, real files in temp dirs). Never weaken a test to make it pass: if reality differs from the spec, record what you measured and log a deviation.
- Before reporting, run all of these and paste the real totals:
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets --offline -- -D warnings` (0 warnings)
  - `cargo deny --offline check`
  - `cargo test --workspace --offline --no-fail-fast -- --test-threads=1`, run from **both PowerShell and Git Bash**. A suite that passes only in one shell is not passing.
  - `pnpm -C app test`
- **Minimum gate for every commit, even when told to skip full verification:** `cargo build --workspace --all-targets --offline` succeeds, `cargo clippy --workspace --all-targets --offline -- -D warnings` is clean, and the tests of the crates you touched pass (`cargo test -p <crate> --offline -- --test-threads=1`). Never commit code that does not compile. Wave 8 was committed unbuilt and needed a repair commit (b0b86ae).
- The authoritative test run is unsandboxed: registry, process-group and ConPTY timing tests don't run reliably inside an agent sandbox.
- Report after each wave: tasks and commits, test commands with pass/fail/ignored counts for both shells, warnings, new deviations, and what's next.

## Hard rules (never break these)
- Never read, copy, log or transmit agent credential or token files or values: `.credentials.json`, `oauth_creds.json`, `google_accounts.json`, `auth.json`, `jetski-standalone-oauth-token`, Windows Credential Manager entries. Profiles store only the **names** of inherited credential variables to keep (`keep_env`), never their values.
- Zero footprint: never write to the user's real `~/.claude`, `~/.codex`, `~/.gemini`, agy config or `%LOCALAPPDATA%\Switchbay`. Tests use temp dirs. Never write the real `HKCU\...\Run\SwitchbayDaemon` value in tests.
- Never start a real agent CLI session (claude, codex, agy, gemini) against real config. Automated tests use the fakes in `sb-testkit`. Running `--help` or `--version`, or a schema generator with a throwaway home dir, is fine. Any live-agent test needs the user's explicit OK and a throwaway `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GEMINI_CLI_HOME`.
- Approvals always need a human click. Never auto-approve, and never pass bypass flags (`--dangerously-skip-permissions`, `--yolo`, `--full-auto`, approval-policy `never`, and the like).
- No telemetry and no network calls other than those the spec lists.
- Test-only overrides (env vars like `SWITCHBAY_*_MS`) must be compiled out of release builds (`#[cfg(debug_assertions)]` or a non-default `test-hooks` feature).
- Ask the user before: installing or downloading anything not pre-approved below, anything needing admin/UAC, pushing to any remote, publishing, or creating accounts.
- No local-model routes: do not use Ollama or any local LLM (for example Codex `--oss`) in tests, docs, presets or code. The maintainer decided this on 2026-12-21; it does not touch anything installed on their machine.

## Environment (Windows 11)
Installed: Rust 1.100.1 (rustup, MSVC target, rustfmt, clippy), cargo-deny, VS 2022 Build Tools (C++ and Windows 11 SDK), Node 22, pnpm 12.26.0 (via corepack), Python 3.13, .NET, and git.
Pre-approved downloads: the Microsoft.Windows.Console.ConPTY 1.25.261109001 NuGet package from nuget.org (verify SHA-512 and never commit the binaries), WebdriverIO, and `tauri-driver` 2.2.0 at the versions pinned in doc 13, from official registries only. `jsdom` 31.0.1 is installed as the vitest DOM environment for component tests (approved by the user).

## Known gotchas (learned the hard way)
- The Windows "ignore Ctrl+C" flag is inherited by child processes. The daemon and the sb-pty spawn path call `SetConsoleCtrlHandler(NULL, FALSE)` before any ConPTY spawn, and the UI never spawns the daemon with `CREATE_NEW_PROCESS_GROUP`. Regression test: `vt05_recovers_from_inherited_ctrl_c_ignore`.
- The job-race test (VT-03) needs `--test-threads=1`. Parallel ConPTY launches slow cmd.exe startup enough to hide the race.
- Inbox conhost answers or swallows most terminal queries and drops OSC replies written to its input. That is why OpenConsole is the primary host (doc 04 §8, ADR-019).
- Don't create files named `claude.md` (any case) in the repo: on Windows, Claude Code treats one as `CLAUDE.md` and loads it as instructions.
