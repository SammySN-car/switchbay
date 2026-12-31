# 14. Implementation plan

> The UI parts of this page describe the web window of v0.1.0. The native window that replaced it is in [09](09-monitor-ui.md) (ADR-027).

Related: all docs; risks, resolved unknowns and ADRs in [15](15-risks-open-questions.md); runtime self-checks in [16](16-runtime-self-checks.md).

Each task has an ID, what to build, where, dependencies, acceptance criteria (AC) and the test that proves it. Estimates are for one experienced Rust/TS engineer (or agent) working full time; "d" = days. Every design question is already decided ([15 §3](15-risks-open-questions.md#3-resolved-unknowns)); nothing in this plan waits for an experiment.

## 1. Order of work

```
Week 1      repo skeleton F-01 + port spikes/ harnesses into Rust/TS integration tests (VT-01..VT-07, F-08)
Week 1-2    foundation F-*                         ─┐
Week 2-7    core C-*, Codex app-server X-01..X-03,  ├─► v0.1 (week 7): host + monitor + Claude & Codex approvals + agy + handoff
            UI U-*                                 ─┘
Week 8-9    v0.2 quota, profiles, worktrees, resume, distribution, first public release pair
Week 10-11  v0.3 handoff board/chain, resume back, summary request
Week 12-13  v0.4 inventory, footprint UI, generic presets, MSI
Week 14-15  v0.5 hardening, accessibility, performance, SignPath (if accepted), arm64
```

## 2. Verification and regression tests

The week-1 spikes of the first plan were run as research ([15 §3](15-risks-open-questions.md#3-resolved-unknowns)); their harnesses live in `spikes/` (`conpty-probe`, `fake-agent`, `shim-launch`, `ctrl-break`, `xterm-suppress`, recorded `results/`). They become permanent **verification tests (VT-xx)**: each maps to a ported harness or a CI job, runs automatically, and guards a decision that is already made. **No VT blocks design**; a failing VT is a regression bug, and the listed action applies. Behaviour that can only be observed on the user's machine is covered by runtime self-checks ([16](16-runtime-self-checks.md)) instead.

Rules for VT-16 (the only manual one): run on a Windows 11 VM snapshot or a throwaway Windows user with **separate test accounts**; the tester's real `~/.claude`, `~/.codex`, `~/.gemini` are never touched (profiles point at temp dirs).

| ID | Verifies | Origin harness (`spikes/`) | Test / CI job | Runs | On failure |
|---|---|---|---|---|---|
| VT-01 | Inbox ConPTY OSC passthrough and query matrix ([04 §8](04-session-host.md#8-terminal-query-answering)): which queries reach the daemon, titles, OSC ordering, no startup CPR with flags 0x2, stdio isolation | `conpty-probe` + `fake-agent` (`seq`, `q2`, `fd`, `order`) | IT-PTY-01, IT-PTY-05, IT-PTY-06, IT-PTY-10; CI job `conpty-golden` (windows-2022 and windows-2025) | every PR | Update the per-host golden and the responder table in the same PR |
| VT-02 | OpenConsole passthrough with the pinned package: the OSC 7501 query reaches the daemon, a reply written to input reaches the agent, root record arrives | `conpty-probe --host openconsole` + `fake-agent fd` | CI job `conpty-openconsole` | every PR; weekly against the newest package version | Keep the previous pin ([04 §1](04-session-host.md#1-dependencies-pinned)); open an issue |
| VT-03 | Suspended-start job assignment: zero escapes in 200 launches with a 20 ms injected delay | `conpty-probe race` | IT-PTY-04 (race variant) | every PR | Release blocker |
| VT-04 | Shim argv matrix: node-direct and cmd mode byte-exact; banned characters rejected | `shim-launch/s02-argv.js`, `shimlaunch.js` | IT-PTY-02 + proptest on `quote.rs`/`shim.rs` | every PR | Release blocker |
| VT-05 | Ctrl+C reaches node (direct and via shim, no batch prompt); kill tree leaves zero processes | `shim-launch` signal runs | IT-PTY-03, IT-PTY-04 | every PR | Release blocker |
| VT-06 | Ctrl+Break / Ctrl+C via `switchbay-ctrl.exe` (group 0, real handler) | `ctrl-break/s11.ps1` | IT-PTY-09 | every PR | Release blocker |
| VT-07 | xterm.js reply suppression: `onData` emits no reply for any query in the matrix | `xterm-suppress/s23-test.ts` | vitest `suppressReplies.test.ts` (@xterm/headless) | every PR | Release blocker |
| VT-08 | Claude adapter goldens: plugin/settings files byte-exact, hook mapping, transport selection, `sessions/<pid>.json` validation, statusline parsing | recorded fixtures from claude-code-notes.md | `cargo test -p sb-adapters claude` | every PR | Fix adapter |
| VT-09 | Codex app-server: fake server over unix socket and ws, initialize/subscribe/approve/resolved, reconnect, schema drift | `sb-testkit` fake app-server | IT-APR-06, IT-CX-01..04; nightly `codex-schema-drift` | every PR; nightly | Fix client; drift → issue |
| VT-10 | Gemini goldens: defaults JSON, title rules, OSC 9 parse, worktree Mode A/B | recorded strings from gemini.md | `cargo test -p sb-adapters gemini` | every PR | Fix adapter |
| VT-11 | agy goldens: settings file, title-relay mapping, quota parsing, forbidden args | recorded payloads from antigravity.md | `cargo test -p sb-adapters agy` | every PR | Fix adapter |
| VT-12 | Zero footprint with fake agents and per-launch injection | `sb-testkit` | CI job `footprint` (UT-FP-01, IT-FP-02) | every PR | Release blocker |
| VT-13 | Relay start-up and round-trip latency (NFR-019) | — | bench `relay_latency` | every PR (perf box nightly) | Perf regression issue |
| VT-14 | Release pipeline dry run: build → (sign if configured) → `tauri bundle --no-binary-patching` → (sign) → updater `.sig` + SHA256SUMS + attestations; silent uninstall `/S` | — | `release.yml` with `dry_run: true` | weekly and before each tag | Release blocker |
| VT-15 | Vendor-terms static rules: no code path opens a denylisted credential file; profile env sets only documented variables; forbidden-arg lists complete | — | `cargo test -p sb-daemon policy` + grep lint `scripts/policy-lint.ps1` | every PR | Release blocker |
| VT-16 | Real-agent release matrix: J1–J6 with Claude, Codex, agy, Gemini (API key) and the capability table texts of [16](16-runtime-self-checks.md) | — | manual checklist `docs/release-checklist.md` | each release | Release blocker |
| VT-17 | Agent help probes: flags in 05 still exist in the latest CLI releases (`--help`/`--version` only) | — | nightly `nightly-agents` ([13 §5](13-repo-build-release.md#5-ci-github-actions)) on GitHub-hosted runners | nightly | Issue labelled `agent-drift` |
| VT-18 | Generic preset detection: copilot-shim exclusion, `installed_broken`, opencode version parse | — | unit tests in `sb-adapters/src/detect.rs` | every PR | Fix detection |

## 3. Milestones

| Milestone | Scope (D5 features) | Exit criteria |
|---|---|---|
| **v0.1** (week 7) | M1 host (launch, resume, kill) on DirectConptyBackend with OpenConsole, M2 monitor (states, provenance, jump, toasts), M3 timeline, M4 approvals for Claude and Codex (`app_server` mode) + alert-only for agy/Gemini/generic, M6 handoff (manual + limit hit, package, launch), agy adapter, Gemini adapter, NSIS installer with silent uninstall, updater | J1, J2, J3 pass with real agents (VT-16); all CI tests green; NFR-005/008/013 met |
| **v0.2** (week 9) | M5 quota strip (Claude statusline relay, Codex app-server, agy title relay), M7 profiles, M8 worktree launch, restore banner + Resume all, winget + Scoop, crate/npm name reservation done before announcement | J4, J5; footprint CI test with profiles; second public release (SignPath application prerequisite) |
| **v0.3** (week 11) | Handoff board + chain + resume back, summary request | J6; real-agent checklist |
| **v0.4** (week 13) | M9 inventory, M10 footprint self-check UI + auto check, generic presets, MSI | FR-901..906, FR-1001..1004 |
| **v0.5** (week 15) | Hardening: accessibility audit, perf targets, security checklist, SignPath signing once accepted (ADR-025), arm64 build, docs | All NFRs; security checklist ([12 §6](12-security-privacy.md#6-security-checklist-for-releases)) |

## 4. Tasks

### 4.1 Foundation (F)

| ID | Task | Crates / files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| F-01 | Repo skeleton, workspace pins, toolchain, licenses, CI skeleton | root, `.github/workflows/ci.yml`, `deny.toml` | — | `cargo build` and `pnpm -C app build` pass on `windows-latest`; cargo-deny passes | CI |
| F-02 | `sb-protocol` types for all of [03 §5](03-ipc-protocol.md#5-shared-types-normative-typescript-notation) + method params/results; TS + JSON Schema generation | `crates/sb-protocol` | F-01 | Generated TS compiles in app; schema golden committed | `cargo test -p sb-protocol`; CI schema diff |
| F-03 | `sb-config`: schema, defaults, validation, atomic write, merge patch | `crates/sb-config` | F-01 | All keys of [10 §7](10-data-model.md#7-configtoml-schema) parse; invalid values give key name | unit tests per key range |
| F-04 | `sb-store`: migrations 0001, writer task with batching, retention job, redaction module | `crates/sb-store` | F-01 | DDL of [10 §3](10-data-model.md#3-ddl-normative) applied; batch ≤ 50 ms; redaction table passes | unit + `redact.rs`; NFR-020 bench |
| F-05 | Logging setup (tracing, rolling files, field allowlist) | `sb-daemon/src/logging.rs` | F-01 | Logs in `<data>\logs`; allowlist test | unit |
| F-06 | Data dir bootstrap with ACLs; `daemon.json`; versioned bin dir copy + manifest verification (SC-H08) | `sb-daemon/src/paths.rs`, `app/src-tauri/src/payload.rs` | F-01 | Dirs created with `D:P(A;OICI;FA;;;<sid>)`; tampered payload refused | integration |
| F-07 | `sb-testkit` fake agents (script runner, personas, argv/env recorder, fake app-server over unix socket and ws, fake title relay payloads) | `crates/sb-testkit` | F-01 | Can emulate every hook/OSC/title/app-server flow in [06 §8](06-state-machine.md#8-test-vectors) | self-tests |
| F-08 | Port `spikes/` harnesses: `conpty-probe` and `fake-agent` into `sb-testkit` binaries, `s02-argv.js` matrix into Rust tests, `s11.ps1` into IT-PTY-09, `s23-test.ts` into vitest; CI jobs `conpty-golden`, `conpty-openconsole` | `crates/sb-testkit`, `crates/sb-pty/tests/`, `app/src/lib/term/*.test.ts`, `.github/workflows/ci.yml` | F-01, F-07 | VT-01…VT-07 run in CI (initially against a minimal spawn helper, then against C-03) | VT-01…VT-07 |

### 4.2 Core daemon (C)

| ID | Task | Crates / files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| C-01 | Named-pipe server: SDDL, first instance, reject remote, framing, hello/token, subscribe, dispatch, notifications | `crates/sb-ipc` | F-02 | [03 §1–4, §7](03-ipc-protocol.md); squatting check client-side | IPC-01..05 |
| C-02 | Daemon lifecycle: single instance mutex, elevated refusal, idle exit, shutdown, HKCU Run option | `sb-daemon/src/main.rs`, `lifecycle.rs` | C-01, F-06 | Exit codes 3/4; idle exit after 300 s | integration |
| C-03 | `sb-pty` **DirectConptyBackend**: spawn sequence of [04 §1.2](04-session-host.md#12-spawn-sequence-normative) (suspended start, job + completion port, `STARTF_USESTDHANDLES`, flags), reader-before-spawn, waiter, resize, kill, threaded close | `crates/sb-pty/src/direct/` | F-08 | IT-PTY-01, 03, 04, 07, 08, 10 pass on both hosts; no orphans | VT-01, VT-03, VT-05 |
| C-24 | **OpenConsole bundling and host selection**: NuGet fetch of the pinned package in build, payload manifest entries, `LoadLibraryExW` resolution, passthrough flag, SC-H01/SC-H02 fallback, `launch.json` host field | `crates/sb-pty/src/host.rs`, `app/src-tauri/build.rs`, `scripts/fetch-conpty.ps1` | C-03 | Host reported in `SpawnedPty.host`; inbox fallback works with the DLL removed | VT-02, unit |
| C-04 | Executable detection + version probe (incl. agy paths, `--hub` exclusion, copilot-shim exclusion) | `sb-adapters/src/detect.rs` | C-03 | [04 §2](04-session-host.md#2-agent-executable-detection) incl. HKCU/HKLM PATH, extension order | unit with temp dirs; VT-18 |
| C-05 | **Shim launcher**: npm template parser, node-direct and npm-exe launch, cmd-mode fallback with validation (`-32017`), cmdline length checks, `launcher.npm_shim_mode` | `sb-pty/src/shim.rs`, `sb-pty/src/quote.rs` | C-03 | IT-PTY-02 | VT-04, proptest |
| C-06 | Environment construction (COLORFGBG, proxy bypass, credential stripping) | `sb-daemon/src/session/env.rs` | C-03 | [04 §4](04-session-host.md#4-environment-construction) steps 1–10 | unit + fake argv/env record |
| C-07 | `sb-vt` pipeline: vt100 mirror, raw ring, OSC router (0/2/7/9/777/7501/133; host-title filter; child-record handling), query responder per host, OSC 7501 handshake state | `crates/sb-vt` | C-03 | IT-PTY-05/06; OSC parse fuzz | unit, proptest, VT-01 |
| C-08 | Terminal stream protocol: attach/detach/resize/snapshot/ack/flow control | `sb-ipc`, `sb-daemon/src/term.rs` | C-01, C-07 | [03 §8](03-ipc-protocol.md#8-terminal-byte-stream-channel); NFR-011/012 | IPC-04, IT-PTY-07/08 |
| C-09 | Session manager: launch, resume, stop, kill, rename, remove, sendText; per-session runtime dir; Ctrl+Break helper `switchbay-ctrl.exe` | `sb-daemon/src/session/`, `crates/sb-ctrl` | C-03..C-08, F-04 | All `session.*` methods per 03 | ipc_contract, VT-06 |
| C-10 | `sb-hookd` receiver: per-run listener on 127.0.0.1, validation rules, held responses, `/agy/title` route | `crates/sb-hookd` | C-09 | [12 §3.2](12-security-privacy.md#32-hook-receiver) rejections | security tests |
| C-11 | `switchbay-hook` relay (std only): Claude/Gemini/agy events, statusline, agy title (email strip, chained command in a job) | `crates/sb-hook` | C-10 | [05 §2.6](05-agent-adapters.md#26-hook-relay-contract-switchbay-hookexe); NFR-019 | integration + VT-13 |
| C-12 | `sb-state` engine with new sources (`status_cmd`, `title`), priorities and goldens V01..V62 (V51–V62 adapter-level) | `crates/sb-state` | F-02 | All vectors pass | golden |
| C-13 | Claude adapter: launch/resume plans, plugin + settings generation, transport selection (SC-C01…SC-C03), hook mapping, trust prediction, credential stripping, approval rendering, last message | `sb-adapters/src/claude/` | C-09..C-12 | Fixture flows produce expected transitions; files match templates byte-for-byte | VT-08 |
| C-14 | Claude **`sessions/<pid>.json` reader** (watch, validate, SC-C06) + `claude agents --json` fallback poller (SC-C07) | `sb-adapters/src/claude/registry.rs`, `agents_json.rs` | C-13 | Rules of [05 §2.4](05-agent-adapters.md#24-status-sources-and-mapping) | fake files + fake CLI |
| C-15 | Codex adapter (`tui` mode): argv with `-c` overrides and `--no-daemon`, OSC mapping, exit-banner/rollout id, Shift+Enter self-check | `sb-adapters/src/codex/` | C-09, C-12 | Fixtures produce transitions; cmd-safe args | adapter goldens, IT via fake-codex.cmd |
| C-16 | Gemini adapter: defaults file generation (admin merge), profile env table, hook mapping, path safety, `--session-id`, `-i`, worktree Mode A/B, consumer banner | `sb-adapters/src/gemini/` | C-09..C-12 | Fixtures; PowerShell command quoting | VT-10, IT via fake-gemini.cmd |
| C-25 | **Gemini title parser** (rules of [05 §4.4.1](05-agent-adapters.md#441-window-title-rules-normative), SC-G03) and OSC 9 parser | `sb-adapters/src/gemini/title.rs`, `osc9.rs` | C-16 | Golden titles and OSC payloads | VT-10 |
| C-26 | **agy adapter**: detection, `agy-settings.json`, argv templates, forbidden args, title-relay mapping, quota, resume, SC-A01…SC-A09, optional `tui+hooks` | `sb-adapters/src/agy/` | C-09..C-12, C-11 | [05 §4A](05-agent-adapters.md#4a-antigravity-cli-adapter-agy) | VT-11 |
| C-27 | **`status_cmd` source** plumbing: receiver route → adapter → `sb-state` claim at priority 60; capability `statusCmd` | `sb-hookd`, `sb-state`, `sb-protocol` | C-10, C-12 | Vectors V43–V46 | golden |
| C-17 | Generic adapter + heuristic detector (name-only presets) | `sb-adapters/src/generic/` | C-12 | [05 §5](05-agent-adapters.md#5-generic-adapter) | screen goldens |
| C-18 | Approval broker: lifecycle, options, hold policy, timeouts, races, gesture check | `sb-daemon/src/approvals.rs` | C-10, C-12, C-13 | [07](07-approval-inbox.md) §2–§8 | IT-APR-02..05 |
| C-19 | Timeline + provenance persistence | `sb-daemon/src/timeline.rs` | F-04, C-12 | FR-301; claims/transitions stored | integration |
| C-20 | Git collector (branch, dirty, HEAD) with 5 s visible-poll | `sb-daemon/src/git.rs` | C-09 | FR-208; `GIT_OPTIONAL_LOCKS=0` | integration with temp repo |
| C-21 | Handoff service: prepare/preview/update/launch/cancel/list/get; template; exclude prompt | `sb-daemon/src/handoff/` | C-09, C-13..C-16, C-26, C-20 | [08](08-handoff.md) §2–§6 | UT-HOF-01..02, IT-HOF-03..04 |
| C-22 | Restore after daemon restart: mark live sessions, offer resume | `sb-daemon/src/session/restore.rs` | C-09 | FR-108; NFR-014 | E2E-09 |
| C-23 | `diag.collect` (incl. self-check cache files) | `sb-daemon/src/diag.rs` | C-09 | Redacted; no secrets | unit |
| C-28 | Runtime self-check framework: cache files, `pending_check`, capability merge for `agents.list` | `sb-daemon/src/selfcheck.rs` | C-12 | [16 §1, §9](16-runtime-self-checks.md#1-rules-for-all-checks) | unit |

### 4.3 Codex app-server (X), part of v0.1

| ID | Task | Files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| X-01 | `sb-codex-proto` generation from `codex app-server generate-json-schema` (0.174.0) | `crates/sb-codex-proto/`, `.github/workflows/nightly-agents.yml` | F-01 | types compile; drift check | nightly `codex-schema-drift` |
| X-02 | **App-server owner + WS client**: per-pane server in the server job, socket path rules, `proxy --sock` + tokio-tungstenite, ws loopback fallback with token, initialize/loaded-list/resume/`thread/started`, attach trigger, status mapping, detached lifecycle, SC-X01…SC-X05, SC-X09 | `sb-adapters/src/codex/app_server.rs`, `ws.rs`, `lifecycle.rs` | X-01, C-15 | [05 §3.5](05-agent-adapters.md#35-app-server-client) | VT-09 (IT-CX-01..04) |
| X-03 | Codex approvals through broker (two methods only, decisions, resolved handling, SC-X06…SC-X08) | `sb-adapters/src/codex/approvals.rs`, `sb-daemon/src/approvals.rs` | X-02, C-18 | [07 §4](07-approval-inbox.md#4-codex-flow) | IT-APR-06 |

### 4.4 UI (U)

| ID | Task | Files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| U-01 | Tauri shell: pipe client, server PID check, daemon spawn, rpc command, event relay, binary channels | `app/src-tauri/src/` | C-01, F-06 | UI connects/reconnects; daemon started if absent | integration |
| U-02 | Stores + generated types + notification handling | `app/src/lib/stores/` | U-01, F-02 | All notifications update stores | vitest |
| U-03 | Terminal component: xterm.js + addons, attach/ack, `suppressReplies()`, paste, Ctrl+C copy logic, per-agent Shift+Enter | `app/src/lib/term/` | U-01, C-08 | [04 §6–7](04-session-host.md#6-ctrlc-and-ctrlbreak), [09 §12](09-monitor-ui.md#12-performance-rules) | VT-07; E2E-02 |
| U-04 | Layout: sidebar, focus/split/grid, title-bar quota placeholder, status bar | `app/src/routes/`, `lib/layout/` | U-02 | Wireframes [09 §2–3](09-monitor-ui.md#2-main-window-layout) | E2E-01 |
| U-05 | State chips, tooltips (provenance), timers | `lib/fleet/Chip.svelte` | U-02, C-12 | FR-202..204 | component tests |
| U-06 | Fleet grid: cards, thumbnails, sort/filter/group | `lib/fleet/` | U-05 | FR-201, FR-207 | E2E-01 |
| U-07 | New session dialog (agent incl. agy first among Google agents, folder, worktree rules per agent, profile, prompt, extra args validation) | `lib/launch/` | U-02, C-09 | FR-102, FR-110 | component + E2E-01 |
| U-08 | Approval inbox + cards + keyboard + arming + history | `lib/inbox/` | U-02, C-18 | [07 §7](07-approval-inbox.md#7-inbox-ui-rules), [09 §5](09-monitor-ui.md#5-approval-inbox) | E2E-03/04 |
| U-09 | Jump to next waiting + shortcuts + command palette | `lib/commands/` | U-06 | FR-205, [09 §8](09-monitor-ui.md#8-keyboard-shortcuts) | E2E-05 |
| U-10 | Toasts + tray + rate limiting | `app/src-tauri/src/notify.rs` | U-02 | [09 §9](09-monitor-ui.md#9-windows-toast-notifications) | E2E-11 |
| U-11 | Timeline drawer | `lib/timeline/` | C-19 | FR-301 | component |
| U-12 | Handoff dialog (preview, validation, dirty confirm, summary request) | `lib/handoff/Dialog.svelte` | C-21 | [09 §6](09-monitor-ui.md#6-handoff-dialog-and-board) | E2E-06 |
| U-13 | Settings (schema-driven), About/Diagnostics, capability table with self-check texts ([16](16-runtime-self-checks.md)) | `lib/settings/` | F-03, C-23, C-28 | FR-1104/1105 | component |
| U-14 | Themes + accessibility baseline | `styles/`, all components | U-04 | FR-1103, NFR-017 | E2E-12 |
| U-15 | Restore banner | `lib/restore/` | C-22 | FR-108 | E2E-09 |

### 4.5 Packaging (P)

| ID | Task | Files | Deps | AC | Test |
|---|---|---|---|---|---|
| P-01 | NSIS bundle, AUMID shortcut, payload resources (incl. `conpty.dll`, `OpenConsole.exe`, `switchbay-ctrl.exe`), uninstall flow | `tauri.conf.json`, NSIS hooks | U-01, C-24 | Installs per user without admin; ≤ 25 MB | CI artifact check |
| P-05 | **Silent uninstaller**: `/S` shows no dialog, stops the daemon, keeps user data unless `/PURGE`, exit code 0 | NSIS hooks `packaging/nsis/uninstall.nsh` | P-01 | [13 §7](13-repo-build-release.md#7-packaging) winget rules | VT-14 (silent install/uninstall on a clean runner) |
| P-02 | Updater: keys, `latest.json`, UI flow, daemon version handoff | `release.yml`, `app/src-tauri/src/update.rs` | P-01 | Update keeps sessions alive (ADR-015) | manual + E2E-07 |
| P-03 | Release workflow: order of [13 §11](13-repo-build-release.md#11-release-process), `--no-binary-patching`, SHA256SUMS, build attestations, optional signing step | `.github/workflows/release.yml` | P-01 | Draft release with all artifacts | VT-14 |

### 4.6 v0.2 tasks

| ID | Task | Files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| Q-01 | Claude statusline resolution + relay chaining (shell detection, job) + daemon parsing | `sb-adapters/src/claude/statusline.rs`, `sb-hook/src/statusline.rs`, `sb-daemon/src/quota.rs` | C-11, C-13 | [11 §2](11-quota-inventory-profiles.md#2-claude-statusline-relay-and-chaining) | fake statusline e2e |
| Q-02 | Quota aggregation, thresholds, limit-hit trigger, strip UI | `sb-daemon/src/quota.rs`, `app/src/lib/quota/` | Q-01, U-04 | [11 §1](11-quota-inventory-profiles.md#1-quota-display); FR-503 | E2E quota |
| X-04 | Codex quota and tokens | `sb-adapters/src/codex/quota.rs`, `sb-daemon/src/quota.rs` | X-02, Q-02 | strip shows Codex windows | fake app-server |
| Q-03 | agy quota from the title relay + `agy usage --json` on demand | `sb-adapters/src/agy/quota.rs` | C-26, Q-02 | [05 §4A.8](05-agent-adapters.md#4a8-quota-and-cost-source) | VT-11 |
| R-01 | Profiles CRUD + env application (Claude, Codex, Gemini table) + "Open <CLI> to sign in" + delete confirm | `sb-daemon/src/profiles.rs`, `app/src/lib/profiles/` | C-06, U-13 | FR-701..704 | E2E-08 |
| W-01 | Worktree list, new-worktree per agent (Claude flag, Codex Switchbay-created / tui flag, Gemini Mode A/B), discovery, badges | `sb-daemon/src/worktree.rs`, `sb-daemon/src/git.rs`, `app/src/lib/launch/` | C-20, C-13..C-16, X-02 | FR-801..803 | IT with temp repo |
| D-01 | winget + Scoop automation | `.github/workflows/release.yml`, `packaging/winget/`, `switchbay-app/scoop-bucket` repo | P-03, P-05 | manifests validated | `winget validate` in CI |
| D-02 | Name reservation before announcement: crates `switchbay`, `switchbay-daemon`, `switchbay-hook` (placeholder 0.0.0), npm `switchbay`; manual trademark check recorded in `docs/release-checklist.md` | crates.io, npmjs | — | names owned by the `switchbay-app` maintainers | checklist |

### 4.7 v0.3 tasks

| ID | Task | Files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| H-01 | Handoff board + chain view | `app/src/lib/handoff/Board.svelte`, `Chain.svelte` | C-21, U-12 | FR-606/607 | E2E-06 |
| H-02 | Resume source + return package; summary request flow | `sb-daemon/src/handoff/resume.rs`, `app/src/lib/handoff/` | C-21, C-22 | FR-603, FR-608 | E2E J6 |

### 4.8 v0.4 tasks

| ID | Task | Files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| I-01 | Inventory commands + parsers per agent | `sb-adapters/src/*/inventory.rs`, `sb-daemon/src/inventory.rs` | C-13..C-16, C-26 | FR-901, FR-902, FR-906 | parser goldens from recorded outputs |
| I-02 | File scan with denylist and share modes; visible-to matrix | `sb-daemon/src/inventory/files.rs` | I-01 | FR-903, FR-905 | unit with fixture trees; VT-15 |
| I-03 | Inventory UI (read-only) | `app/src/lib/inventory/` | I-01, I-02 | FR-904 | E2E-10 |
| Z-01 | Footprint baseline/check/auto-check + UI | `sb-daemon/src/footprint.rs`, `app/src/lib/footprint/` | F-04, R-01 | [11 §6](11-quota-inventory-profiles.md#6-zero-footprint-self-check) | VT-12 |
| G-01 | Generic presets UI + heuristic goldens | `sb-adapters/src/generic/`, `app/src/lib/settings/Presets.svelte` | C-17 | FR-112 | screen goldens, VT-18 |
| P-04 | MSI bundle | `app/src-tauri/tauri.conf.json` (wix) | P-01 | installs per machine | CI |

### 4.9 v0.5 tasks

| ID | Task | Files | Deps | Acceptance criteria | Test |
|---|---|---|---|---|---|
| V-01 | Performance pass against NFR-001..012 | `tests/perf/`, hot paths in `sb-vt`, `sb-ipc`, `app/src/lib/term/` | all | all perf NFRs met | `tests/perf` |
| V-02 | Accessibility audit and fixes | `app/src/**` | U-* | NFR-017 | E2E-12 + manual |
| V-03 | Security checklist, fuzzing of frame codec, OSC parser, hook bodies, title JSON (`cargo fuzz` on nightly) | `fuzz/` (cargo-fuzz targets), `.github/workflows/fuzz.yml` | C-01, C-07, C-10 | no crashes in 1 h per target | fuzz CI job |
| V-04 | SignPath integration (after acceptance; application filed after v0.2) | `.github/workflows/release.yml`, `docs/code-signing-policy.md` | P-03 | signed artifacts | VT-14 |
| V-05 | arm64 build (arm64 OpenConsole files) | `rust-toolchain.toml`, `release.yml` | P-01, C-24 | installer runs on arm64 Windows | manual |

## 5. Definition of done (every task)

- Code + tests merged with green CI; docs updated if behaviour differs from this spec (spec change in the same PR).
- No new network access, no writes outside `<data>`/temp/handoff folders (footprint CI test).
- Logs follow the field allowlist; user-visible strings are plain text and labelled with their source where they show agent data.
- Every new behaviour that can differ per machine or agent version has a runtime self-check row in [16](16-runtime-self-checks.md).
