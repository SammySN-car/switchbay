# 13. Repository, build, test and release

Related: [02 architecture](02-architecture.md) · [12 security](12-security-privacy.md) · [14 plan](14-implementation-plan.md)

## 1. Toolchain (pinned 2026-12-08)

| Tool | Version | Notes |
|---|---|---|
| Rust | 1.100.1 stable (`rust-toolchain.toml`, components rustfmt, clippy; target `x86_64-pc-windows-msvc`; `aarch64-pc-windows-msvc` from v0.5) | Tauri 2.13 requires ≥ 1.92 |
| MSVC | Visual Studio 2022 Build Tools, "Desktop development with C++", Windows 11 SDK | |
| Node.js | 22 LTS (22.23.2 locally) | `.nvmrc` = `22` |
| pnpm | 12.26.0 | `packageManager` field in root `package.json` |
| WebView2 | Evergreen runtime (preinstalled on Windows 11) | installer uses `embedBootstrapper` for Windows 10 |
| NSIS | bundled by Tauri CLI | |
| git | ≥ 2.40 | runtime dependency for worktree features |

## 2. Monorepo layout

```
switchbay/
├─ Cargo.toml                    workspace, [workspace.dependencies] pins (§3)
├─ rust-toolchain.toml
├─ deny.toml                     cargo-deny config (licenses: MIT, Apache-2.0, BSD-*, ISC, Zlib, Unicode-3.0, MPL-2.0 allowed)
├─ package.json  pnpm-workspace.yaml  .npmrc
├─ LICENSE (Apache-2.0)  NOTICE  THIRD_PARTY_NOTICES.md  README.md  SECURITY.md  CONTRIBUTING.md
├─ docs/                         this specification (00–16)
├─ crates/
│  ├─ sb-protocol/               IPC types (serde, schemars 1.2.3, ts-rs 12.0.1) → generated/
│  ├─ sb-ipc/                    named-pipe server/client, framing, auth
│  ├─ sb-pty/                    DirectConptyBackend (only backend), console-host selection, shim launcher, quoting, Job Objects
│  ├─ sb-vt/                     VT pipeline: vt100 mirror, OSC router, query responder, ring buffer
│  ├─ sb-hookd/                  per-run loopback HTTP receiver (axum)
│  ├─ sb-adapters/               AgentAdapter + claude/codex/gemini/agy/generic, injection templates, Codex WS client
│  ├─ sb-codex-proto/            generated Codex app-server types for 0.177.1 (typify from JSON Schema)
│  ├─ sb-state/                  pure state engine + golden tests
│  ├─ sb-store/                  rusqlite, migrations, redaction
│  ├─ sb-config/                 config.toml schema, load/validate/write
│  ├─ sb-daemon/                 binary `switchbayd` (session manager, broker, quota, handoff, inventory, footprint)
│  ├─ sb-hook/                   binary `switchbay-hook` (relay, std only)
│  ├─ sb-ctrl/                   binary `switchbay-ctrl` (Ctrl+Break helper)
│  └─ sb-testkit/                fake agents + harness (binaries `fake-agent`, `fake-claude`, `fake-codex`, `fake-gemini`, `fake-agy`, `conpty-probe`, `fake-codex-app-server`)
├─ app/
│  ├─ package.json  vite.config.ts  svelte.config.js  tsconfig.json
│  ├─ src/                       Svelte 5 UI (lib/term, lib/inbox, lib/handoff, lib/fleet, lib/stores, styles/)
│  ├─ src-tauri/                 Tauri shell crate `switchbay-app` → `Switchbay.exe`
│  │  ├─ tauri.conf.json  capabilities/main.json  icons/
│  │  └─ resources/              daemon payload copied at build: switchbayd.exe, switchbay-hook.exe,
│  │                             switchbay-ctrl.exe, conpty.dll, OpenConsole.exe, payload-manifest.json
│  └─ tests/e2e/                 WebdriverIO specs
├─ tests/
│  ├─ fixtures/                  vt/*.bin, hooks/<agent>/<scenario>/*.json, screens/, db/
│  └─ perf/                      ram.ps1, throughput.ps1, latency harness
├─ spikes/                       research harnesses (conpty-probe, fake-agent, shim-launch, ctrl-break, xterm-suppress) and recorded results; ported into tests by F-08, not shipped
├─ scripts/                      fetch-conpty.ps1 (pinned NuGet download + SHA-256 check), policy-lint.ps1
└─ .github/workflows/            ci.yml, release.yml, nightly-agents.yml, fuzz.yml
```

The daemon payload ships inside the UI installer as resources; on first start (and after each update) the UI copies it to `<data>\bin\<version>\` if absent, verifies `payload-manifest.json` SHA-256s, and starts the daemon from there (ADR-015).

## 3. Dependency pins

Rust (`[workspace.dependencies]`, all verified on crates.io 2026-12-08):

```toml
tokio = { version = "1.54.1", features = ["rt-multi-thread", "macros", "net", "io-util", "sync", "time", "process", "fs"] }
tokio-util = "0.7.20"
bytes = "1.12.2"
tokio-tungstenite = { version = "0.30.0", default-features = false, features = ["handshake"] }   # verified 2026-12-09; client_async over proxy stdio or TcpStream (no TLS)
vt100 = "0.18.1"
vte = "0.15.0"
windows = { version = "0.101.0", features = ["Win32_System_JobObjects", "Win32_System_Console", "Win32_System_Threading", "Win32_Security", "Win32_Security_Authorization", "Win32_System_Pipes", "Win32_Storage_FileSystem", "Win32_System_Environment", "Win32_UI_Shell", "Win32_System_Diagnostics_ToolHelp", "Win32_System_IO", "Win32_System_LibraryLoader", "Win32_System_Pipes"] }
axum = { version = "0.8.9", default-features = false, features = ["http1", "json", "tokio"] }
hyper = "1.13.1"
rusqlite = { version = "0.43.0", features = ["bundled"] }
rusqlite_migration = "2.9.0"
serde = { version = "1.0.229", features = ["derive"] }
serde_json = "1.0.157"
toml = "1.2.3"
schemars = "1.2.3"
ts-rs = "12.0.1"
tracing = "0.1.44"
tracing-subscriber = { version = "0.3.23", features = ["env-filter", "json"] }
tracing-appender = "0.2.5"
uuid = { version = "1.29.3", features = ["v4"] }
ulid = "3.0.0"
thiserror = "2.0.21"
anyhow = "1.0.105"
directories = "6.0.0"
base64 = "0.23.1"
regex = "1.13.2"
semver = "1.0.28"
clap = { version = "4.6.10", features = ["derive"] }
similar = "3.2.1"
async-trait = "0.1"
# UI shell
tauri = { version = "2.13.0", features = ["tray-icon"] }
tauri-build = "2.8.0"
tauri-plugin-updater = "2.14.1"
tauri-plugin-notification = "2.8.1"
tauri-plugin-single-instance = "2.5.5"
tauri-plugin-dialog = "2.9.0"
tauri-plugin-autostart = "2.7.0"
tauri-plugin-global-shortcut = "2.4.1"
tauri-plugin-window-state = "2.5.1"
tauri-plugin-shell = "2.6.0"
# dev
insta = { version = "1.49.0", features = ["yaml"] }
proptest = "1.12.0"
```

Considered and not used: `portable-pty` 0.9.0 (no suspended start, no Job support, no raw command line, hard-coded `INHERIT_CURSOR`; ADR-018), `sqlx` 0.9.1 (async + compile-time checks unnecessary, heavier; ADR-003), `alacritty_terminal` 0.26.0 (heavier, GUI-oriented; vt100 has formatted-snapshot APIs), `interprocess` 2.4.11 (tokio named pipes suffice), `jsonrpsee` 0.26.2 (we need custom binary frames), `git2` 0.21.0 / `gix` 0.91.0 (git CLI with `GIT_OPTIONAL_LOCKS=0` matches what agents see), `notify` 9.0.0 (footprint uses hashing on demand, not watchers), `agent-client-protocol` 5.7.0 (ACP deferred, ADR-011), `sysinfo` 0.40.5 (Toolhelp snapshot via `windows` suffices), `which` 8.0.7 (tests only).

npm (`app/package.json`, verified on npmjs 2026-12-08):

```json
{
  "dependencies": {
    "@tauri-apps/api": "2.13.0",
    "@tauri-apps/plugin-updater": "2.14.1",
    "@tauri-apps/plugin-notification": "2.8.1",
    "@tauri-apps/plugin-dialog": "2.9.0",
    "@tauri-apps/plugin-global-shortcut": "2.4.1",
    "@tauri-apps/plugin-autostart": "2.7.0",
    "@xterm/xterm": "6.0.0",
    "@xterm/addon-webgl": "0.19.0",
    "@xterm/addon-fit": "0.11.0",
    "@xterm/addon-unicode11": "0.9.0",
    "@xterm/addon-search": "0.16.0",
    "@xterm/addon-web-links": "0.12.0",
    "@xterm/addon-serialize": "0.14.0"
  },
  "devDependencies": {
    "@tauri-apps/cli": "2.13.0",
    "svelte": "5.60.2",
    "@sveltejs/vite-plugin-svelte": "7.3.3",
    "svelte-check": "4.7.9",
    "vite": "8.4.2",
    "typescript": "6.0.3",
    "vitest": "5.1.2",
    "@testing-library/svelte": "5.4.2",
    "@xterm/headless": "6.0.0",
    "@wdio/cli": "10.2.0",
    "@wdio/local-runner": "10.2.0",
    "@wdio/mocha-framework": "10.2.0",
    "@playwright/test": "1.65.2",
    "eslint": "10.16.0",
    "prettier": "3.10.2"
  }
}
```

Console host (not a crate; fetched by `scripts/fetch-conpty.ps1` at build time from nuget.org and checked against a committed SHA-256):

| Package | Version | Files shipped | License |
|---|---|---|---|
| Microsoft.Windows.Console.ConPTY | **1.25.261109001** | `runtimes\win-x64\native\conpty.dll`, `build\native\runtimes\x64\OpenConsole.exe` (arm64 equivalents for the arm64 build) | MIT (Microsoft-signed binaries, shipped unchanged; notice in `THIRD_PARTY_NOTICES.md`) |

The pin changes only through a PR in which CI job `conpty-openconsole` (VT-02) passes; if it fails for a newer version, the pin stays on the previous version ([04 §1](04-session-host.md#1-dependencies-pinned)).

TypeScript is pinned to 6.0.3, not the latest 7.0.2, because `svelte-check` 4.7.9 declares a peer range of `^5 || ^6`. `@playwright/test` is used only for component screenshot tests in a browser (Tauri e2e uses WebdriverIO + `tauri-driver` 2.2.0, installed via `cargo install tauri-driver --locked --version 2.2.0`). Exact versions (no `^`) plus `pnpm-lock.yaml`; Renovate opens weekly grouped PRs.

## 4. Coding standards

- Rust: `#![forbid(unsafe_code)]` everywhere except `sb-pty` (DirectConptyBackend), `sb-ipc` (pipe security attributes), `sb-hook` (Job Object for chained commands, parent-process query) and `sb-ctrl`, where each `unsafe` block has a `// SAFETY:` comment; `clippy::pedantic` warnings on CI for new code; errors with `thiserror` in libraries, `anyhow` only in binaries; no `unwrap()` outside tests (`clippy::unwrap_used` deny).
- Logging: `tracing` spans per session/run; field allowlist (IDs, event names, sizes, durations); test asserts no field named `prompt`, `input`, `output`, `text`, `message` is logged.
- TS: `strict: true`, no `any` in `lib/`; ESLint flat config; Prettier.
- Commits: Conventional Commits; PRs need green CI and one review; docs updated when behaviour changes.

## 5. CI (GitHub Actions)

`ci.yml` on push/PR, `runs-on: windows-latest` (Windows Server 2025 image as of 2026; ConPTY present):

1. `actions/checkout`, Rust toolchain from `rust-toolchain.toml`, `Swatinem/rust-cache`, `pnpm/action-setup` + `actions/setup-node` (22).
2. `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
3. `cargo deny check`, `cargo audit`.
4. `cargo test --workspace` (unit, golden, integration with fake agents; nextest optional).
5. Protocol schema golden: regenerate TS types and JSON Schema from `sb-protocol`; `git diff --exit-code app/src/lib/generated` (fails if changed without protocol bump, [03 §9](03-ipc-protocol.md#9-versioning)).
6. `pnpm -C app install --frozen-lockfile`, `pnpm -C app lint`, `svelte-check`, `vitest run`.
7. `pnpm -C app tauri build --debug --no-bundle` then WebdriverIO e2e with `tauri-driver` and `msedgedriver` matching the runner's WebView2 version.
8. Zero-footprint CI test (fake agents with temporary `USERPROFILE`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME` pointing into the runner temp dir; asserts no writes outside `<data>` and temp).
9. Perf smoke (throughput 200 MB, hook latency p95) with relaxed thresholds on CI; full thresholds run nightly on a self-hosted Windows 11 box when available (never for releases).
10. `conpty-golden` (VT-01): IT-PTY suite against the inbox host on `windows-2022` and `windows-2025` (matrix), with per-image query goldens.
11. `conpty-openconsole` (VT-02): the same suite against the pinned OpenConsole package with passthrough; asserts the OSC 7501 handshake completes end-to-end with `fake-agent fd`.
12. `policy` (VT-15): static test that no code path opens a denylisted credential file name, profile env contains only the allowed variables, and the forbidden-argument lists match [05 §1](05-agent-adapters.md#1-the-agentadapter-trait).

`nightly-agents.yml` (VT-17; scheduled, secrets-free, GitHub-hosted runners only) follows the vendor-terms rule of [12 §7.1](12-security-privacy.md#71-rules) rule 10: it installs the latest `@openai/codex`, `@google/gemini-cli` and `@anthropic-ai/claude-code` from the npm registry into a temp prefix, and `agy` via its official install script into the runner's temp profile, then runs **only** `--help` / `--version` (plus `codex app-server generate-json-schema` diffed against `sb-codex-proto`, job `codex-schema-drift`) with empty temporary config dirs and `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`. It never logs in, never starts a session, never passes secrets, and never uploads vendor binaries or `node_modules` as artifacts or caches; only the help-text diff is kept, and drift opens an issue labelled `agent-drift`.

## 6. Testing strategy

| Layer | What | Tools | Location |
|---|---|---|---|
| Unit | pure logic: state engine, quoting/validation, template rendering, redaction, config | `cargo test`, `insta`, `proptest` | per crate |
| Golden state machine | vectors V01..V62 ([06 §8](06-state-machine.md#8-test-vectors)) + adapter fixtures | YAML goldens, `insta` | `crates/sb-state/tests/golden/`, `crates/sb-adapters/tests/fixtures/` |
| Property | ring buffer seq math, frame codec, cmd quoting never produces unsafe output | `proptest` | sb-vt, sb-ipc, sb-pty |
| Integration | real ConPTY (inbox and OpenConsole) + fake agents: spawn, I/O, Ctrl+C/Break, kill tree, query answers, hook POSTs, title relay, approvals, Codex app-server, handoff launch through `.cmd` shim (node-direct and cmd mode) | `cargo test -p sb-daemon --test it_*` | IT-PTY-*, IT-APR-*, IT-CX-*, IT-HOF-*, IT-FP-* |
| IPC contract | a test client drives every method in 03 with example payloads from the doc | `sb-testkit::client` | `crates/sb-daemon/tests/ipc_contract.rs` |
| UI component | Svelte components | vitest + @testing-library/svelte | `app/src/**/*.test.ts` |
| UI e2e | journeys J1–J6 with fake agents | WebdriverIO + tauri-driver | `app/tests/e2e/` (E2E-01..E2E-12) |
| Perf | NFR-001..020 | PowerShell scripts + tracing timings | `tests/perf/` |
| Manual agent matrix | real Claude/Codex/agy/Gemini per release (VT-16) | `docs/release-checklist.md` | release checklist |

### 6.1 Fake agent CLIs (`sb-testkit`)

- `fake-agent.exe`: scriptable TUI stand-in. Reads a YAML script (`--script <file>`) of steps: `print <text>`, `osc7501 <pairs>`, `osc9 <text>`, `bell`, `query da1|cpr|osc7501`, `expect_input <regex>`, `sleep <ms>`, `spawn_children <n>`, `raw_mode on|off`, `exit <code>`, `http_hook <event> <json-file>` (POSTs to the URL found in `--plugin-dir`'s hooks.json, emulating Claude), `gemini_hook <event>` (runs the command from `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` through PowerShell, emulating Gemini), `statusline <json-file>` (runs the statusLine command from `--settings`).
- `fake-claude.exe`, `fake-codex.cmd` (npm-template shim → `node fake-codex.js` → `fake-agent.exe --persona codex`), `fake-gemini.cmd`, `fake-agy.exe` (posts title JSON by running the `title` command from `--settings`): accept the real CLIs' flags used by adapters (`--session-id`, `--plugin-dir`, `--settings`, `--resume`, `--worktree`, `-c`, `-i`, `resume <id>`, `--remote`, `--no-daemon`, `--conversation`), record argv/env/cwd to a JSON file for assertions, and run a persona script.
- `fake-codex-app-server.exe`: WebSocket JSON-RPC server on a unix socket or `ws://127.0.0.1` (capability token), plus a `proxy --sock` mode, replaying recorded app-server sessions (`initialize`, `thread/loaded/list`, `thread/resume`, `thread/started`, `thread/status/changed`, both approval methods, `serverRequest/resolved`, rate limits, disconnects).
- `conpty-probe.exe`: port of `spikes/conpty-probe` (host selection, query matrix, race mode).
- Fixtures are the payloads recorded in the research notes ([15 §3](15-risks-open-questions.md#3-resolved-unknowns)), replayed by these fakes, so CI never needs real agents or accounts.

### 6.2 Golden state-machine test

`cargo test -p sb-state golden` loads every YAML in `tests/golden/`, feeds steps, and compares final state, source, seen flag and transition list ([06 §9](06-state-machine.md#9-golden-test-format)). Adding a new signal mapping requires adding a vector.

### 6.3 UI e2e list

E2E-01 launch + Working→Done chip; E2E-02 reattach after UI restart with scrollback; E2E-03 approve from inbox (fake Claude hook); E2E-04 deny with message; E2E-05 jump to next waiting order; E2E-06 handoff J3 with fake agents; E2E-07 UI kill keeps sessions (NFR-005); E2E-08 profile launch sets env (via fake argv/env record); E2E-09 daemon kill → restore banner → resume (fake resume args); E2E-10 inventory read-only scan of fixture dirs; E2E-11 toast click focuses session (toast stubbed); E2E-12 accessibility axe pass on each screen.

Run `cargo build --workspace --all-targets --offline` to build the daemon and fake agents, then `pnpm -C app e2e` to build and test the packaged debug webview. This requires an interactive Windows desktop, the pinned ConPTY payload, tauri-driver 2.2.0 and an Edge WebDriver that matches the installed WebView2 runtime. Use `SB_WDIO_EDGE_DRIVER` and `SB_WDIO_TAURI_DRIVER` to supply driver paths. Close any running Switchbay app and daemon first because they share a per-user pipe and single-instance identifiers with the harness. The harness puts the app, drivers, daemon, agent fixtures and profiles in a disposable directory. It replaces OS toast delivery with a local stub.

### 6.4 Cost budgets

- **Hook latency.** `crates/sb-hook/tests/relay.rs` runs the relay 30 times and fails above a loose p50 of 300 ms or p95 of 1.5 s. It guards against order-of-magnitude regressions on shared runners; it is not a benchmark.
- **Idle cost.** `scripts\idle-cost.ps1` samples the running `switchbayd` for 30 s and fails above 5 % of one core or 50 MB of working-set growth. It starts nothing: run it with Switchbay open and the sessions you care about. It is not part of CI, which has no stable Windows desktop session; run it by hand before a release. First measurement (2026-12-21, no live sessions): 0 % CPU, 19.5 MB.

## 7. Packaging

- Tauri bundler targets: **NSIS** (primary; `bundle.windows.nsis.installMode = "currentUser"`, install to `%LOCALAPPDATA%\Programs\Switchbay`, no admin) and **MSI** (WiX, per-machine, for managed environments; same payload; daemon still runs per user).
- Installer tasks: Start-menu shortcut with AppUserModelID `dev.switchbay.app` (toasts), uninstall entry, optional "Start Switchbay daemon at login" checkbox (HKCU Run, default off), WebView2 bootstrapper.
- Uninstall (interactive): stops the daemon (`daemon.shutdown{force:false}`; if sessions are live, asks), removes install dir, HKCU Run value; asks about `%LOCALAPPDATA%\Switchbay` (default unticked).
- **Silent uninstall `/S` (winget, Scoop):** no dialog of any kind; `daemon.shutdown{force:true}` after live sessions get the normal graceful stop; keeps `%LOCALAPPDATA%\Switchbay` unless `/PURGE` is also given; exit code 0. A silent install never starts the app. (P-05, VT-14.)
- Payload includes `conpty.dll` and `OpenConsole.exe` from the pinned package, unmodified.
- Size budget ≤ 25 MB NSIS (NFR-015): release profile `lto = "thin"`, `codegen-units = 1`, `strip = true`, `opt-level = "s"` for `switchbay-hook`.

`scripts/build-nsis.ps1` builds the helpers, stages the versioned payload with SHA-256s, embeds its manifest in `Switchbay.exe` and bundles the installer. Run `scripts/fetch-conpty.ps1` first if the verified ConPTY cache is missing. The bundle check reads the generated MakeNSIS file list and measures the installer without executing it.

## 8. Distribution channels

| Channel | How | When |
|---|---|---|
| GitHub Releases | NSIS `.exe`, MSI, `latest.json`, `.sig`, `SHA256SUMS`, provenance | every release |
| winget | manifest PR to `microsoft/winget-pkgs` (`Switchbay.Switchbay`), installer type `nullsoft`, scope user, `InstallerUrl` = the GitHub Releases asset URL (no redirect); automated with `vedantmgoyal9/winget-releaser` action; unsigned installers are accepted | from v0.2 |
| Scoop | own bucket `switchbay-app/scoop-bucket` with `switchbay.json` (portable NSIS extraction is not used; manifest runs installer silently `/S`) and autoupdate block | from v0.2 |
| Tauri updater | `latest.json` on GitHub Releases, minisign-signed | from v0.1 |

**Repository home and names.** GitHub organisation **`switchbay-app`** (repository `switchbay-app/switchbay`); the `switchbay` organisation name belongs to an unrelated owner. Before the first public announcement (task D-02): publish placeholder crates for the `switchbay*` names (`switchbay`, `switchbay-daemon`, `switchbay-hook`) and reserve the npm name `switchbay`; do a manual trademark check (USPTO, WIPO Global Brand Database, EUIPO; classes 9 and 42) and record the result in the release checklist. Evidence: [signing-and-terms.md §3](../research_notes/Unknowns%20resolution/signing-and-terms.md#3-name-availability-switchbay-checked-2026-12-09).

## 9. Signing

- **Updater signature:** `tauri signer generate`; private key in GitHub Actions secret `TAURI_SIGNING_PRIVATE_KEY` (+ password); public key in `tauri.conf.json` `plugins.updater.pubkey`. Mandatory for every release.
- Before the first signed release, a maintainer runs `pnpm -C app tauri signer generate -w <private-key-path-outside-the-repo>`. Store that private key in the repository's `TAURI_SIGNING_PRIVATE_KEY` Actions secret and its password in `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Replace `SWITCHBAY_RELEASE_PUBLIC_KEY_PLACEHOLDER` with the generated public key. The placeholder build skips update requests. Release signatures must include `--app-version` so the installer signature authenticates the version advertised by `latest.json`.
- **Until Authenticode is live (v0.1 onward):** releases are unsigned and ship `SHA256SUMS`, GitHub build attestations (`actions/attest-build-provenance`) and the updater signature; the README contains the text below. Never sign with a self-signed certificate.
- **SignPath Foundation (primary, free for OSS):** apply after v0.2, once there are ≥ 2 tagged releases, a public download page and ≥ 2 independent mentions (article, listing, forum thread, awesome-list). Requirements to meet before applying: release builds only on **GitHub-hosted runners**; **no cache** in the release workflow (no `Swatinem/rust-cache`, never the self-hosted perf box); a **code-signing policy page** (`CODE_SIGNING.md`, linked as "Code signing policy" from the README and every release page); **MFA** on GitHub for all maintainers; **roles** (Author, Approver; a Reviewer once there are outside committers); a ruleset protecting `main` and `v*` tags; an artifact configuration that signs only Switchbay's own PE files and excludes Microsoft's `conpty.dll`/`OpenConsole.exe` (they keep Microsoft's signatures). Evidence: [signing-and-terms.md §1](../research_notes/Unknowns%20resolution/signing-and-terms.md#1-u-21--s-15-authenticode-signing).
- **Paid fallbacks** (only if SignPath declines twice or Smart App Control blocks too many users, and only after the maintainer accepts having their name on the certificate): Microsoft Artifact Signing (eligible individuals/organisations), else Certum Open Source code signing (about €49/year).
- **Signing order** (normative, ADR-025): build exes (`tauri build --no-bundle`) → sign exes → `tauri bundle --no-binary-patching` (NSIS + MSI) → sign installers → `tauri signer sign` on the final NSIS → `latest.json` → `SHA256SUMS` over final files → attestations. The two signing steps are gated by `vars.SIGNPATH_ENABLED == 'true'`; when off, the same pipeline runs without them. VT-14 checks that `--no-binary-patching` exists in the pinned tauri-cli and that the dry run produces every artifact.

README text (exact wording, until signing is live):

> **Windows SmartScreen / Smart App Control.** Switchbay releases are not yet Authenticode-signed (we have applied for free open-source signing through SignPath Foundation). Windows may show "Windows protected your PC". Before choosing **More info → Run anyway**, verify the download: `Get-FileHash .\Switchbay_X.Y.Z_x64-setup.exe -Algorithm SHA256` must match the line in `SHA256SUMS` on the same GitHub Release, and `gh attestation verify <file> --repo switchbay-app/switchbay` must succeed. If Smart App Control is on, Windows 11 may block unsigned apps outright; install via `winget install Switchbay.Switchbay` or wait for a signed release. Only download from this repository's Releases page.

Until the SignPath application is filed, the README uses the same text with the parenthesis "(we plan to apply for free open-source signing through SignPath Foundation after v0.2)". The README also carries the vendor disclaimer of [12 §7.2](12-security-privacy.md#72-readme-disclaimer-exact-wording).
- Binaries in `<data>\bin\` are verified against `payload-manifest.json` before execution (T11).

## 10. Versioning

- **App:** SemVer `MAJOR.MINOR.PATCH`; pre-1.0 minor = milestone (v0.1 … v0.5, [14 §3](14-implementation-plan.md#3-milestones)). All crates and the app share one version (workspace `version`), tag `vX.Y.Z`.
- **IPC protocol:** `MAJOR.MINOR` string in `sb-protocol::PROTOCOL_VERSION`; minor = additive (new optional fields/methods/notifications), major = breaking. UI supports MAJOR and MAJOR-1 ([03 §9](03-ipc-protocol.md#9-versioning)).
- **DB schema:** `user_version` migration number ([10 §4](10-data-model.md#4-migrations)).
- **Handoff package:** `meta.json` `schema: "switchbay.handoff/1"`.
- **Config:** `schema = 1` key in `config.toml`; migrations in `sb-config`.
- **Agent compatibility matrix** ([05 §6](05-agent-adapters.md#6-capability-table-published)) is part of release notes.
- **Spec:** docs live in the repo; a behaviour change PR must update the relevant doc; `docs/CHANGELOG` section in release notes.

## 11. Release process

1. Bump version (`cargo set-version` + `app/package.json` + `tauri.conf.json`), update CHANGELOG.
2. Tag `vX.Y.Z` → `release.yml` on GitHub-hosted runners without caches: full tests, then the signing order of §9 (exes → [sign] → `tauri bundle --no-binary-patching` → [sign] → updater `.sig` + `latest.json` → `SHA256SUMS` → attestations), upload to a draft release.
3. Manual agent matrix (VT-16) on a clean Windows 11 VM with test accounts and real Claude Code, Codex, Antigravity CLI and Gemini CLI (API key) (latest at release time): launch, status chips, approvals (Claude and Codex), alert-only cards (agy, Gemini), handoff Claude→Codex and Claude→agy, capability table texts, footprint pass, silent install/uninstall.
4. Publish release → `latest.json` live → winget/Scoop automation PRs.

The release workflow signs the daemon and helpers before embedding their final SHA-256s in the UI, then signs the UI before bundling. Set `SIGNPATH_ENABLED=true` only after configuring the SignPath organization, project, signing policy and artifact configurations for helpers, UI and installers. The helper artifact contains only Switchbay executables. Run `python scripts/test-release-workflow.py` with PyYAML available to check the workflow structure and order. Manual workflow dispatch defaults to `dry_run`. A keyless dry run builds and attests the installers and checksums. A run with the release key also produces the signed updater artifacts.
