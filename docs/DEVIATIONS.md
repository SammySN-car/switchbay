# Switchbay Spec Deviations Log

Each entry records the task ID, normative spec reference, what was done instead, and why, following `DECISIONS.md` and `docs/00-README.md` non-negotiables.

## Entries

### WSL-1 — Agents inside WSL distributions

- **Spec references.** `DECISIONS.md` D5, [03](03-ipc-protocol.md) §6.27, [04](04-session-host.md) §15.
- **Current behavior.** Sessions run in WSL distributions as 04 §15 describes. D5 had planned this for v0.6 or later. The maintainer of this fork asked for it now.
- **Codex.** Runs without its app-server in WSL, so its approvals are answered in the terminal and not in the inbox.
- **Self-checks.** Results are kept per agent version and shared between Windows and WSL.
- **Trust file.** Without `CLAUDE_CONFIG_DIR`, Claude Code keeps `.claude.json` in the home folder and not in `.claude`. SC-C08 now reads it there, on Windows too.

### UI-R6 — The native window is the only window

- **Spec references.** `DECISIONS.md` D4, ADR-027 in [15](15-risks-open-questions.md), [09](09-monitor-ui.md), [13](13-repo-build-release.md).
- **Current behavior.** The Tauri and Svelte window is gone, with its npm packages and its WebDriver suite. Entries below that name `app/src`, `app/src-tauri` or WebDriver describe v0.1.0.
- **Node.** Still used twice: `npx @tauri-apps/cli` packs and signs the installers, and `it_pty_09` runs a node program in a terminal.
- **Tests.** The journeys E2E-01 to E2E-12 have no WebDriver run any more. Unit tests press the same controls, and the Window workflow installs and works the real app once.
- **Settings that did nothing.** Seven keys are read by no code: `general.language`, `terminal.font_family`, `terminal.persist_scrollback`, `terminal.max_live_terminals`, `privacy.store_prompts`, `privacy.store_raw_payloads` and `retention.scrollback_days`. The settings page no longer offers them. The file may still hold them.
- **Release workflow.** Changed for the native window and checked by `scripts/test-release-workflow.py`. It has not published a release yet.

### UI-R5 — Tray, notifications, updates, installer and chat windows in the native window

- **Spec references.** [09](09-monitor-ui.md) §9, §14, [02](02-architecture.md) §5.4, [12](12-security-privacy.md) §3.6, [13](13-repo-build-release.md) §7.
- **Current behavior.** The native window has its tray icon, toasts, updater and installer, and opens the Claude and ChatGPT chat windows.
- **Tray badge.** The icon has no number on it. Its tooltip says how many sessions wait.
- **Chat windows.** Each runs in a process of its own, so a page has no connection to the daemon at all.
- **Updates.** Same feed and same key as v0.1.0, so an installed v0.1.0 can update to this window. A build of a fork follows that feed too.
- **Links in a terminal.** Open without a question. The address that opens is the text on the screen, so there is no hidden target to confirm.

### UI-R1 — Native window in Rust (first phase)

- **Spec references.** `DECISIONS.md` D4, [02](02-architecture.md), [09](09-monitor-ui.md).
- **Current behavior.** `app/native` draws the window in Rust with Rune. It replaced the Tauri and Svelte app in UI-R6.
- **Layout differences from 09.** Screens are listed in the sidebar, not in title-bar tabs. The sidebar groups running sessions by repository. The status line sits at the foot of the sidebar. Ended sessions share one Fleet tile.
- **Dependency.** Rune is not on crates.io, so it is pinned to one git commit and allowed by name in `deny.toml`. Its `rune-text-fonts` crate carries the Inter font, so that crate alone may use OFL-1.1. Icons come from Lucide 0.460.0.

### UI-R2 — Live sessions in the native window

- **Spec references.** [03](03-ipc-protocol.md) §2, [04](04-session-host.md) §8, [09](09-monitor-ui.md) §8.
- **Current behavior.** The native window connects to the daemon, shows its sessions, and draws a live terminal with input, paste, selection, search and scrollback.
- **Next and previous.** Ctrl+Tab goes round the sidebar in the order it lists sessions. The order of last use is gone, so the key always lands where the list says.
- **Terminal size.** Every session on screen is resized to the room it has. No other window can hold it at another size.
- **`terminal.font_family`.** Not read. The window draws with the fixed-width font it finds on the machine.

### UI-R4 — Handoffs, timeline, profiles, inventory, settings and diagnostics in the native window

- **Spec references.** [09](09-monitor-ui.md) §3, §6, §7, [08](08-handoff.md) §3, [11](11-quota-inventory-profiles.md).
- **Current behavior.** The native window hands tasks over, follows a session's timeline, and edits profiles, presets and settings.
- **Settings.** Only changed values are sent to the daemon. The theme and the shortcuts are kept in `<data>\ui.json`, because no other client needs them.
- **Screen reader mode.** Has no setting. The window always describes itself to screen readers.
- **Handoff board.** Filters by all, open and finished instead of by each state.
- **Global shortcut.** Set through `notifications.global_jump_hotkey` alone. An empty value turns it off.
- **Signing in.** "Open Claude" on a profile opens the new session form for that profile, so the agent's own sign-in runs in a normal session.

### UI-R3 — Inbox, new session, commands and split view in the native window

- **Spec references.** [09](09-monitor-ui.md) §2, §4, §5, §8.
- **Current behavior.** The native window answers requests, starts sessions, runs commands from the palette and shows up to four sessions side by side.
- **Answer keys.** The letters that answer a request work only in the inbox. In a session every letter goes to the agent.
- **History.** Lists the latest answered requests without the date and session filters. The palette finds a session faster than a filter does.
- **Wide session rules.** "Allow for session" shows the exact rule first and takes a second press when the rule covers more than the request.
- **Links.** A web address that wraps to a second line opens only up to the line's end.
- **Daemon files.** The daemon ships in a `payload` folder beside the window and is copied to `<data>\bin\<version>` on start, with the hash checks of SC-H08.

### E2E-12 — Desktop accessibility audit (resolved)

- Wave 12 pins `axe-core` 4.14.1 as an app dev dependency from the npm registry. Lockfile integrity is `sha512-FHfa+lmNjQZfJz1q8wKqIDwC6DExcHt/pkjNQb09a3NPjCKg2rhu5qb2S4r76ASyFNNtuFooJpZe37OgudVGtQ==`.
- WebDriver audits nine views in light and dark themes. The fix gives terminal thumbnails an image role, names state chips from their visible text with a separate spoken description, and uses a keyboard-focusable read-only field for the handoff preview. The audit uses the full axe rule set and fails on serious or critical violations.

### R-01 — Profile deletion retains CLI directories

- The editor confirms removal of the Switchbay profile and leaves its config directories and login data in place. This implementation rejects `deleteDirs: true`. Saved sessions or handoffs that still reference a profile block removal of its metadata.

### X-04 — Codex quota bucket key

- **Resolved (05 §3.5E / 11 §1).** Prefer the reported `limitId`, then the enclosing `rateLimitsByLimitId` key, then `codex` for an unnamed standalone snapshot. Each bucket retains separate primary and secondary windows. The app-server fake verifies the initial read, limit update, and thread token totals.

### X-03 — Codex approval confirmation UI

- **Spec references.** [07 §4](07-approval-inbox.md#4-codex-flow), [16 §4](16-runtime-self-checks.md#4-codex).
- **Current behavior.** The broker and app-server client record a failed confirmation and publish a notice for SC-X07. The dedicated per-card confirmation and TUI dismissal hints belong to the inbox UI task (U-08). A locally accepted response is audited as `responded` before socket write, with a later audit event required for confirmed delivery.

### X-02 — Readiness and remaining Codex app-server integration

- **Spec references.** [05 §3.5](05-agent-adapters.md#35-app-server-client), [16 §4](16-runtime-self-checks.md#4-codex).
- **Current behavior.** Startup probes the WebSocket upgrade. The secondary client sends `initialize` after the first root OSC record or the 15-second attach deadline, preserving Codex's first-initializer identity. SC-X04 validates the selected profile at that point and relaunches in TUI mode on mismatch. Startup does not send a pre-TUI `initialize`.
- **Remaining.** VT-09 covers both transport paths and the detached/reattach cycle in fixtures. The full reconnect, identity and late-attach matrix still needs acceptance coverage.

### C-16 — Gemini status and consumer-login follow-up

- **Spec references.** [05 §4.1–4.5](05-agent-adapters.md#4-gemini-cli-adapter), [SC-G06 and SC-G07](16-runtime-self-checks.md#5-gemini-cli).
- **Current behavior.** Gemini launches with native hooks and alert-only approval claims. The consumer-account check issues the specified launch notice and allows the session to start. Eligibility-error classification and the handoff action remain open. The per-profile file-storage environment is applied. R-01 reports SC-G06 after `AfterAgent` through existence checks and profile diagnostics.

### C-15 — Codex TUI mode and follow-up checks

- **Spec references.** [05 §3.2–3.4](05-agent-adapters.md#32-integration-modes), [04 §13](04-session-host.md#13-resuming-via-the-agents-native-resume), [SC-X10–X13](16-runtime-self-checks.md#4-codex).
- **Current behavior.** X-02 adds app-server startup for eligible Codex panes and retains TUI fallback. X-03 wires the two answerable app-server methods to the approval broker. OpenConsole can place an OSC record on the same line as the exit banner, so banner parsing strips OSC and CSI controls from the bounded tail. SC-X10 scans rollout files at process exit. Waiting up to two seconds for late files, SC-X11 absence caching, and the Codex worktree owner-file fallback remain open. W-01 implements SC-X13 discovery from the worktree list and its single-new-entry fallback.

### C-13 — Claude approvals wait for C-18 (resolved)

- **Spec references.** [05 §2.4–2.7](05-agent-adapters.md#24-status-sources-and-mapping), [07 §3](07-approval-inbox.md#3-claude-code-flow).
- **Current behavior.** C-18 wires the Claude hook to the approval broker. The broker records native fallback when the hold ends and accepts decisions through gesture-checked UI RPCs. Question tools remain alert-only. Last messages are captured in memory for C-21. Q-01 resolves daemon quota parsing and tests the relay with a fake Claude session.

### U-06 — Fleet E2E and profile names

- **Spec references.** [FR-201 and FR-207](01-product-spec.md#42-monitor-dashboard-m2), [U-06](14-implementation-plan.md#44-ui-u).
- **Status.** Wave 11 resolved E2E-01. R-01 resolves custom grid profile labels through `profile.list`. The default profile is labelled Default.

### E2E-02 — deferred

- **Spec reference.** [U-03](14-implementation-plan.md#44-ui-u).
- **Status.** E2E-02 deferred until the E2E harness task. VT-07 and terminal input and flow-control tests run in Vitest.

### U-03 — Terminal settings and Codex fallback

- **Spec references.** [04 §7](04-session-host.md#7-keyboard-ime-and-paste), [09 §11–12](09-monitor-ui.md#12-performance-rules).
- **Current behavior.** The panes use the specified defaults for the font, scrollback and per-agent newline keys. The Claude rebound-key fallback uses the self-check entry. C-15 resolves the Codex newline fallback with the Win32 sequence and a Ctrl+J hint if both probes submit. The settings bridge still needs to supply user-configured terminal overrides.
- **Resolved in U-14.** The pane applies font, scrollback, paste threshold and newline preferences from settings. Component coverage exercises attachment, live-output ACK, selection-sensitive Ctrl+C and teardown. E2E-02 stays deferred.

### C-20 — Hook-triggered Git refresh pending adapter wiring

- **Spec reference.** [FR-208](01-product-spec.md#42-monitor-dashboard-m2).
- **Current behavior.** The daemon polls Git every five seconds while a session has a live pane or thumbnail attachment. C-13 also requests an immediate visible refresh on Claude `Stop`, `PostToolUse`, `PostToolUseFailure` and `CwdChanged`. The generic adapter has no such hooks.

### C-11 — Relay exit status and Windows CRT

- **Spec references.** [05 §2.6](05-agent-adapters.md#26-hook-relay-contract-switchbay-hookexe) and [11 §2.3](11-quota-inventory-profiles.md#23-relay-behaviour-for-statusline).
- **Exit status.** The relay follows the cross-agent contract in 05 §2.6 and always exits 0. It copies completed statusline stdout even when the chained script exits nonzero.
- **Windows CRT.** Build the distribution relay with `cargo rustc -p sb-hook --bin switchbay-hook -- -C target-feature=+crt-static` and the bundle's Cargo profile. Workspace tests use the default target settings. The C-11 debug build with the distribution CRT flag was verified offline. Wiring the command into the installer build remains part of packaging.

### F-04 — NFR-020 batch write latency benchmark uses `std::time::Instant` (`harness = false` bench + `#[test] #[ignore]`) without `criterion`

- **Spec reference:** [14-implementation-plan.md §4.1 F-04](14-implementation-plan.md#41-foundation-f) (`NFR-020 bench`)
- **What we did:** Added `crates/sb-store/benches/nfr020_write_latency.rs` (`harness = false`) and `nfr020_batch_write_latency_under_5ms_p95` (`#[test] #[ignore]`) measuring WAL-mode 200-row batch flush latency (`p50`/`p95`/`p99`/`max` against the `<= 5 ms` p95 target) with `std::time::Instant` instead of pulling `criterion`.
- **Why:** `criterion` is not in the pinned dependency table of [13-repo-build-release.md §3](13-repo-build-release.md#3-pinned-dependencies) or `Cargo.lock`; native `Instant` timing in a `[[bench]]` binary plus an ignored test runs fully offline with zero extra dependencies.

### X-01 — Checked-in `sb-codex-proto` types generated from `codex-cli 0.174.0` JSON schemas (no unpinned `typify` build-script dependency)

- **Spec reference:** [05-agent-adapters.md §3.5 G](05-agent-adapters.md#35-app-server-client) ("for pinned 0.174.0 → crate `sb-codex-proto` via `typify` at build time")
- **What we did:** Committed the full JSON schema bundle emitted by `codex app-server generate-json-schema` (`codex-cli 0.174.0` under a temporary `CODEX_HOME`) into `crates/sb-codex-proto/schema/`, implemented exact matching `serde` Rust types in `crates/sb-codex-proto/src/lib.rs`, and added `crates/sb-codex-proto/tests/schema_drift.rs` to assert required schema properties, enum variants, and wire serialization match the committed 0.174.0 schemas.
- **Why:** `typify` is not listed in the pinned dependency table of [13-repo-build-release.md §3](13-repo-build-release.md#3-pinned-dependencies) or `Cargo.lock`, and offline/locked workspace builds (`cargo build --offline`, `cargo deny check`) cannot fetch unpinned crates inside `build.rs`. Keeping the 0.174.0 schema bundle checked in preserves exact protocol fidelity and allows `.github/workflows/nightly-agents.yml` (`codex-schema-drift`) to diff upstream schema output directly against `crates/sb-codex-proto/schema/`.

### C-12 — Hints (`priority < 50`) do not escalate over higher-priority `NeedsYou` sources via `§4.6`

- **Spec reference:** [06-state-machine.md §4.2, §4.6, and §8 V32](06-state-machine.md#46-needsyou-kinds)
- **What we did:** Applied `§4.6` (`auth > permission > question`) only when the candidate `NeedsYou` claim has `source_priority >= 50` (a first-class/structured signal, e.g. `V36` where `Osc7501` `auth` outranks `Hook` `permission`) or `source_priority >= best_priority`.
- **Why:** In `V32` (`3000 X NeedsYou{permission}; 4000 B NeedsYou{question}`), the spec states `NeedsYou{question}(B): bell (20) outranks heuristic (10)`, whereas unconditional `§4.6` across all priorities would let `Heuristic` (`permission`, priority `10`) override `Bell` (`question`, priority `20`), contradicting both `V32` and `§4.2` ("Hints never override a higher source"). Also added unit/YAML runner coverage in `crates/sb-state/tests/golden.rs` using `serde_json` + a zero-dependency §9 YAML subset parser instead of an unpinned YAML crate.

### C-03 / VT-05 — Normative `SetConsoleCtrlHandler(NULL, FALSE)` startup reset before ConPTY spawn

- **Spec reference:** [04-session-host.md §6](04-session-host.md#6-ctrlc-and-ctrlbreak)
- **What we did:** Added a normative step in [04-session-host.md §6](04-session-host.md#6-ctrlc-and-ctrlbreak) requiring `SetConsoleCtrlHandler(NULL, FALSE)` at daemon startup and before ConPTY spawns (`sb_pty::reset_inherited_ctrl_c_ignore`), and prohibiting `CREATE_NEW_PROCESS_GROUP` when the UI spawns `switchbayd.exe`.
- **Why:** When a parent runner launches the test suite or daemon with `CREATE_NEW_PROCESS_GROUP` or an inherited `ignore Ctrl+C` bit (such as Git Bash under a wrapper), ConPTY child processes inherit the flag and silently drop `CTRL_C_EVENT` (`SIGINT` never reaches Node). Calling `SetConsoleCtrlHandler(NULL, FALSE)` clears the inherited flag before spawning children.

### VT-03 — Deterministic Job Object escape control

- **Spec reference:** [14-implementation-plan.md §2, VT-03](14-implementation-plan.md#2-verification-and-regression-tests).
- **What we did:** The control fake spawns a grandchild and reports its PID before the probe assigns the parent to a job. The test kills the job, verifies that the parent exited and the grandchild survived, then checks that grandchild cleanup finished. The original timing measurement remains an ignored diagnostic. The release-blocking assertion still requires zero escapes in 200 suspended launches with a 20 ms injected assignment delay.
- **Why:** The previous control assumed `cmd.exe` would spawn a child within 20 ms. Both sandboxed shell runs observed zero of ten expected control escapes and stopped before the 200-launch test. This changes the test design only.

### C-28 — Capability cache attachments in `diag.collect`

- **Spec reference:** [03 §6.26](03-ipc-protocol.md#626-diagcollect) and [16 §1.6](16-runtime-self-checks.md#1-rules-for-all-checks).
- **Current behavior.** `diag.collect` returns the complete contents of each available, valid capability cache file. The daemon and OS metadata, agent table, and optional redacted log and config sections are pending under C-23.
- **Reason.** C-28 needs the named-pipe entry point to verify that diagnostics include the capability cache files.

### C-24 — OpenConsole payload fetched by an explicit script, not by `app/src-tauri/build.rs`

- **Spec reference:** [14 §4.2 C-24](14-implementation-plan.md#42-core-daemon-c) ("NuGet fetch of the pinned package in build", files `app/src-tauri/build.rs`, `scripts/fetch-conpty.ps1`) and [13 §3](13-repo-build-release.md#3-pinned-dependencies).
- **What we did:** `scripts/fetch-conpty.ps1` downloads `Microsoft.Windows.Console.ConPTY 1.25.261109001` from nuget.org only, checks the nupkg SHA-512 against both nuget.org's published `packageHash` (catalog leaf) and the hash pinned in the script, extracts `conpty.dll` and `OpenConsole.exe` unchanged (Authenticode must be valid and signed by Microsoft), checks each file's SHA-256 against the pins in the script, and writes `payload-manifest.json` next to them. Default output: `.cache\conpty\<version>\<arch>\` (gitignored). `build.rs` is unchanged. CI runs the script before the workspace tests and in `conpty-openconsole`. The manifest's `version` field holds the package version for this dev payload; the host check (SC-H01) reads only the `files` entries for `conpty.dll` and `OpenConsole.exe`.
- **Why:** a network download inside `build.rs` breaks `cargo build --offline` and `cargo clippy --offline`, and would run on every clean build. Packaging the files into the installer payload is P-01.

### C-24 — VT-02 tests require the fetched payload

- **Spec reference:** [14 §2 VT-02](14-implementation-plan.md#2-verification-and-regression-tests).
- **What we did:** `crates/sb-testkit/tests/vt02_openconsole.rs` runs in the normal `cargo test --workspace` and fails (it does not skip) when the payload from `scripts/fetch-conpty.ps1` is missing; `SWITCHBAY_CONPTY_DIR` can point at another payload dir.
- **Why:** a silently skipped VT-02 would hide a host regression. A fresh clone needs one `scripts/fetch-conpty.ps1` run before `cargo test`.

### C-24 — `launch.json` `host` field pending C-09 (resolved)

- **Spec reference:** [04 §1.2 step 2, §9](04-session-host.md#9-per-session-runtime-directory).
- **What we did:** the host is reported in `SpawnedPty.host` and recorded in `host-caps.json` (SC-H01 `openconsole`, SC-H02 `passthrough`) at daemon start. `ConsoleHost::kind_str()` gives the `launch.json` / `conptyHost` value (`openconsole` / `inbox`); `launch.json` itself is written by the session manager (C-09), which does not exist yet.
- **Why:** C-24 depends only on C-03; the per-session runtime directory is C-09.
- **Status:** resolved by `feat(C-09): session manager, runtime dirs and switchbay-ctrl`. `launch.json` carries `host` from `SpawnedPty.host.kind_str()`; `c09_sessions.rs` asserts it on both hosts.

### C-04 — Registry `PATH` order is machine then user; VT-18 tests live in `tests/detect_tests.rs`

- **Spec reference:** [04 §2](04-session-host.md#2-agent-executable-detection) step 3 (`HKCU\Environment\Path` + `HKLM\…\Session Manager\Environment\Path`) and [14 §2 VT-18](14-implementation-plan.md#2-verification-and-regression-tests) ("unit tests in `sb-adapters/src/detect.rs`").
- **What we did:** `sb_pty::winenv::registry_path_dirs` returns the HKLM entries first, then HKCU, each expanded with `ExpandEnvironmentStringsW`. The VT-18 tests (`vt18_copilot_shim_is_excluded_and_never_executed`, `vt18_failing_version_probe_is_installed_broken_with_first_stderr_line`, `vt18_opencode_version_parse`) are in `crates/sb-adapters/tests/detect_tests.rs` with the other C-04 temp-dir tests.
- **Why:** Windows builds a new process's `PATH` as machine then user, and 04 §2 asks for the `PATH` "as Explorer would provide it"; the spec's `+` does not state an order. The tests need temp dirs and real `--version` runs, which fit an integration test file better than inline unit tests; they run in the same `cargo test -p sb-adapters`.
- **Also:** the cmd-mode program now comes from `GetSystemDirectoryW` (`sb_pty::shim::system_cmd_exe`) instead of `%SystemRoot%`, as 04 §3.3 step 3 requires; this adds the `Win32_System_SystemInformation` feature to the pinned `windows` 0.101.0 crate.

### C-05 — Non-UTF-8 shims are decoded lossily instead of with the ANSI code page

- **Spec reference:** [04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch) step 1 ("UTF-8, else ANSI code page").
- **What we did:** `sb_pty::shim::read_shim_text` (and detection) decode a shim that is not valid UTF-8 with `String::from_utf8_lossy`. The npm template lines are ASCII, so recognition is unchanged; a script or exe name with non-ASCII ANSI bytes then fails the existence check and the launch falls back to validated cmd mode, which is the safe path.
- **Why:** a correct ANSI decode needs `MultiByteToWideChar` (`Win32_Globalization`), and the only effect of the lossy decode is the safe cmd-mode fallback for such shims. The VT-04 proptests (`crates/sb-pty/tests/shim_launch.rs`, `crates/sb-testkit/tests/it_pty_02.rs`) use `proptest` 1.12.0 as pinned in [13 §3](13-repo-build-release.md#3-pinned-dependencies).

### C-06 — Environment construction is a library; the launch path wires it in C-09 (resolved)

- **Spec reference:** [04 §4](04-session-host.md#4-environment-construction), [11 §4](11-quota-inventory-profiles.md#4-per-pane-profiles), [12 §7.1](12-security-privacy.md).
- **What we did:**
  - `sb_daemon::session::env::build_session_env` implements steps 2–10 over a base map. Step 1 is `user_base_environment()`, which calls `CreateEnvironmentBlock(own token, FALSE)` through `sb_pty::winenv::user_environment_block`.
  - Variable names are case-insensitive: `NO_PROXY`/`no_proxy` are one variable, so step 8 appends `127.0.0.1` once and keeps the user's spelling.
  - Credential names come from `sb_config::{CLAUDE_CREDENTIAL_VARS, GEMINI_CREDENTIAL_VARS, is_credential_var}`. Besides the listed names, the env-map check also rejects any `*_API_KEY` / `*_OAUTH_TOKEN` name.
  - `sb-store` gains `WriteOp::UpsertProfile` so the `keep_env` no-store test runs against the real `profiles` table.
- **Why:** session spawning (C-09) is not in this wave. The Ctrl+C test (`crates/sb-testkit/tests/c06_env_spawn.rs`) spawns the real fake-agent with the constructed block to show the startup Ctrl+C reset still works.
- **Status:** resolved by `feat(C-09): session manager, runtime dirs and switchbay-ctrl`. `session.launch` / `session.resume` build the block with `user_base_environment()` + `build_session_env` (preset `env` as `user_env`, `hook.json` path, theme from config) and pass it to `spawn_with_host`; `launch.json` records only the names.

### C-07 — The sb-vt pipeline is a library; daemon wiring comes with C-09 (resolved)

- **Spec reference:** [04 §8](04-session-host.md#8-terminal-query-answering), [04 §10](04-session-host.md#10-output-pipeline-scrollback-and-vt-mirror).
- **What we did:**
  - **Query detection.** `sb_vt::VtPipeline` detects queries with its own streaming ECMA-48 scanner instead of `vt100::Callbacks::unhandled_csi`/`unhandled_osc`. One scanner sees every CSI, OSC and DCS in stream order, including the ones vt100 handles internally (for example DA1). The mirror advances to each query's position before the query is answered.
  - **Mode tracking.** DECRQM reads vt100 for modes 1, 25, 47/1049, 1000/1002/1003, 1006 and 2004. vt100 does not expose modes 7 and 1004, so the pipeline tracks them itself; RIS resets them.
  - **Colour replies.** OSC colour replies always end with ST, as the 04 §8.1 table writes them.
  - **UTF-8 at chunk ends.** The mirror holds back an incomplete UTF-8 sequence at the end of a read chunk until the next chunk arrives. vte 0.15.0 handles a C1 character such as U+0080 differently when it is split across two `advance` calls (it drops the following byte; the chunking proptest found this). Without the hold-back, the screen would depend on read boundaries.
- **Why:** session spawning, the daemon reader thread and `term.*` notifications are C-09. IT-PTY-05/06 run the real pipeline as the responder in the reader loop of a real `ConPTY`, on both hosts. The `OpenConsole` query-matrix golden is the VT-02 measurement for 1.25.261109001 (`windows-conpty.md`, OpenConsole measurements item 9).
- **Status:** resolved by `feat(C-09): session manager, runtime dirs and switchbay-ctrl`. Each run's reader thread feeds output through the C-08 `TerminalSession` (`ingest`), writes every responder reply to the ConPTY input in stream order before the next chunk, and emits `term.output` / `term.titleChanged` / `term.closed {reason:"exited"}`. The OSC 7501 handshake completes through this path on `OpenConsole` (`c09_osc7501_handshake_through_daemon`).

### U-02 — The notification method map is hand-written over the generated types

- **Spec reference:** [03 §7](03-ipc-protocol.md#7-notifications-daemon--client), [14 U-02](14-implementation-plan.md).
- **What we did:**
  - `sb-protocol` generates every params type (`app/src/lib/protocol/generated/`) but no method-name → type map. `app/src/lib/protocol/notifications.ts` therefore declares `NotificationMap` and `NOTIFICATION_METHODS` (the 03 §7 table, in document order) over the generated types.
  - The handler table in `app/src/lib/stores/dispatch.ts` is typed as a mapped type over `NotificationMap`, so a method without a handler does not compile.
  - Stores use `svelte/store` (writable/derived), so plain `.ts` modules can use them and vitest can test them without a component. Unknown methods are ignored, and `handleNotification` returns `false` for them, so an older UI keeps working with a newer daemon.
- **Why:** this adds no new generator output. Vitest checks that the list has all 18 methods and that each has a handler.

### C-08 — Terminal ordering and replay verification

- **Spec reference:** [03 §2, §6.13, §8.2 and §10](03-ipc-protocol.md#8-terminal-byte-stream-channel), [04 §10](04-session-host.md#10-scrollback-and-reattach) and [01 §5, NFR-012](01-product-spec.md#5-non-functional-requirements).
- **What we did:** Stop output at exactly 2 MiB outstanding, including when a frame must be split to fit the remaining credit. Queue `term.snapshotDone` with terminal frames. IT-PTY-07 uses the original recorded VT fixture in `spikes/results` and times 10,000-line reattachment through frame receipt and VT replay. Measuring the xterm.js draw requires U-03 and E2E-02.
- **Why:** The IPC-04 ceiling in §10 takes precedence over the overshoot implied by §8.2. Moving `term.snapshotDone` to the general notification priority would let it overtake the snapshot bytes. The tracked spike fixture already contains the measured stream.

### C-08 — NFR-011 throughput: met (resolved)

- **Spec reference:** [01 §5, NFR-011](01-product-spec.md#5-non-functional-requirements), [04 IT-PTY-08](04-session-host.md#14-tests) and [14 §4.2 C-08](14-implementation-plan.md#42-core-daemon-c).
- **Status:** resolved. IT-PTY-08 passes unchanged: the full 20 MB/s threshold (200 MB in 10 s or less) and the exact source checksum.
- **Measurement:** debug test profile, with sb-vt, vt100, vte and unicode-width at opt-level 3. Full workspace run with `--test-threads=1`, in both shells:

  | Host | Git Bash | PowerShell | VT ingestion |
  |---|---|---|---|
  | Inbox conhost | 7.98 s | 7.36 s | 4.8–4.9 s |
  | OpenConsole | 5.52 s | 5.62 s | 4.7 s |

  - The reader thread made 82k `ReadFile` calls on inbox conhost (about 2.4 KB each) and 43k on OpenConsole (about 4.7 KB each). OpenConsole's larger reads are why it is faster.
  - The pipeline alone parses plain record text at about 49 MB/s in the debug profile and about 78 MB/s in release.
  - Inbox conhost inserts no escape sequences into this payload beyond about 0.3 per MB.
- **Why the earlier WIP numbers were slow (root cause found):** the WIP and baseline runs measured 15–20 s, with 12–15 s of ingestion. The runner had started the processes in Windows efficiency mode (EcoQoS), which on this hybrid CPU means efficiency cores.
  - Forcing EcoQoS on in IT-PTY-08 reproduces it exactly: 13.1–13.3 s of ingestion and 15.3–15.5 s in total.
  - Fix, a spec addition: the daemon opts out of execution-speed power throttling at startup (04 §10.1, `sb_pty::power`). IT-PTY-08 does the same, because the test process plays the daemon.
  - A power cut during the run (the laptop on battery) may have added to the slowdown.
- **Remaining margin and follow-up:** inbox conhost has about 20–25 % headroom. Parsing runs inline on the ConPTY reader thread, so read time and parse time add up. If a later task needs more headroom, move the vt100 mirror to its own thread fed in stream order. The responder already keys replies to stream position, so that move is safe.

### C-09 — Antigravity CLI adapter is pending

- **Spec reference:** [03 §6.6–§6.7](03-ipc-protocol.md), [05 §2–§4](05-agent-adapters.md), [14 §4.2 C-09](14-implementation-plan.md#42-core-daemon-c).
- **Current behavior:** Resolved by C-26. Antigravity CLI launches and resumes using its per-run settings overlay. Q-03 adds on-demand `agy usage --json` for supported versions. The undocumented response is reduced to quota and cost fields in memory. Raw JSON is discarded after parsing to keep unclassified fields out of Switchbay storage and diagnostics.
- **Why:** the vendor adapters are separate tasks; C-09 is tested with the generic adapter and the sb-testkit fakes only.

### C-09 — `hook.json` is written with `endpoint: null` (resolved)

- **Spec reference:** [04 §9](04-session-host.md#9-per-session-runtime-directory), [05 §2.3](05-agent-adapters.md).
- **What we did:** every run gets `run\sessions\<id>\hook.json` (user-only ACL) with `sessionId`, `runId`, `agent`, `daemonPid` and `endpoint: null`; `SWITCHBAY_HOOK_CFG` points at it.
- **Why:** the hook receiver (C-10) does not exist yet; generic agents do not use hooks (`capabilities.hooks = "n/a"`).
- **Status:** resolved by C-10. Each run writes its loopback endpoint and closes the listener when the run ends.

### C-09 — `launch.json` is written right after spawn

- **Spec reference:** [04 §1.2](04-session-host.md), [04 §9](04-session-host.md#9-per-session-runtime-directory).
- **What we did:** `launch.json` is written immediately after `spawn_with_host` returns instead of before it.
- **Why:** SC-H02 can fall back to the inbox host at spawn time, so the `host` field is only known after the spawn. The file holds env names only (no values), and the initial prompt is redacted to `<prompt:N chars>` in `commandLine` and in `runs.args_json`.

### C-09 — `worktree: {mode:"new"}` and `session.resume` of a live session

- **Spec reference:** [03 §6.6–§6.7](03-ipc-protocol.md), [08](08-handoff.md).
- **What we did:** `worktree.mode = "new"` returns `-32099 Unavailable {reason:"worktree_new_unsupported"}` (`existing` is accepted as the cwd). `session.resume` of a session that is still live returns `-32602 InvalidParams` (`sessionId`), because 03 §4.1 has no dedicated code for it.
- **Why:** worktree creation belongs to the worktree/handoff tasks; the spec defines no error code for resuming a live session.

### C-09 — `session.interrupt {kind:"ctrl_c"}` always writes `0x03`

- **Spec reference:** [04 §6](04-session-host.md).
- **What we did:** Ctrl+C is written as `0x03` to the ConPTY input. The `switchbay-ctrl.exe --event c` path for agents that disabled processed input is not used by the daemon yet (the helper supports it). Ctrl+Break always goes through `switchbay-ctrl.exe` (group 0, real handler); a failure or 5 s timeout returns `-32099 {reason:"ctrl_helper_failed"}` and sets `SC-H06 = fallback` for the run.
- **Additional finding:** after `GenerateConsoleCtrlEvent`, the agent can exit and the daemon close the pseudoconsole while the helper is still attached; Windows then sends `CTRL_CLOSE_EVENT` and ends the helper with `0xC000013A` even though its handler returns TRUE. The helper's handler therefore exits with the delivery result (0 once the event was generated) on `CTRL_CLOSE_EVENT`. VT-06 through the daemon (`vt06_ctrl_break_and_ctrl_c_via_session_interrupt`) covers both hosts.
- **Why:** the generic fakes keep processed input on; the cooked-mode fallback is needed only for vendor agents.

### C-09 — `daemon.shutdown` result shape

- **Spec reference:** [03 §6.4](03-ipc-protocol.md).
- **What we did:** the result is now `{stoppedSessions: [...]}` as specified (was the placeholder `{ok: true}`); a non-forced shutdown with live sessions returns `-32015` with `data.sessionIds`. `lifecycle_tests.rs` assertions were updated to the spec shape.
- **Why:** the earlier placeholder predates the session manager.

### E2E-01 / E2E-11 — deferred

- **Spec reference:** [14 §4.2 C-09](14-implementation-plan.md#42-core-daemon-c), [09](09-monitor-ui.md).
- **What we did:** E2E-01/E2E-11 deferred until the E2E harness task. The C-09 daemon behaviour they exercise is covered by the sb-testkit integration tests (`c09_sessions.rs`, `ipc_contract.rs`) against the real `switchbayd.exe`.
- **Why:** they need the WebdriverIO harness, which does not exist yet.

### U-10 — Tray badge, toast click and settings source

- **Spec reference:** [09 §9](09-monitor-ui.md#9-windows-toast-notifications), [14 §4.4 U-10](14-implementation-plan.md).
- **What we did:**
  - `app/src-tauri/src/notify.rs` holds the pure logic: toast triggers (entry into `NeedsYou` of any kind, `Error`, `Done` when `on_done`), title/body text (detail sanitised, credential-looking values redacted, capped at 80 chars), the rate limiter (one toast per state entry, one per session per 10 s, five per minute globally, then one "N more sessions need you" summary), "Pause notifications 1 h", and the tray tooltip. `lib.rs` feeds every daemon notification through it and shows the result with `tauri-plugin-notification` (no action buttons, FR-206).
  - **Badge:** the Windows tray has no badge API, so the pending count is shown in the tray tooltip ("Switchbay: 3 sessions need you"); an icon overlay needs icon artwork (U-14).
  - **Toast click → focus session:** each toast gets a notification ID that the notifier maps to its session; the plugin's `on_action` `tap` brings the window forward and emits `sb://focus-session {sessionId}` to the webview. On Windows the plugin reports a click only while the toast is on screen, not from the Action Center. The end-to-end click (E2E-11) is deferred with the E2E harness.
  - **Settings:** `notifications.enabled` / `on_done` use their defaults until the UI reads config (U-13). The focused session comes from the webview (`notify_set_focus`), window foreground from `WindowEvent::Focused`.
  - **Tray "Jump to next waiting" / "Quit Switchbay":** emitted to the webview as `sb://tray {action}`; the webview owns the session list and the confirm dialog that lists live sessions (U-09 / U-04).
- **Why:** no new packages; tests never build the Tauri app, so no real toast fires and no system notification setting is touched.

### U-04 — Layout frames before terminals and fleet cards

- **Spec reference:** [09 §2–3](09-monitor-ui.md#2-main-window-layout), [14 §4.4 U-04](14-implementation-plan.md).
- **What we did:**
  - `app/src/routes/Main.svelte` composes the title bar (screen tabs, Inbox count), the quota strip placeholder, the sidebar (groups by repo root or cwd, fleet order, glyph + text state, collapsible groups), the workspace and the status bar (`daemon ok · N sessions · N needs you · footprint ok (HH:MM)` + version).
  - Layout state (`app/src/lib/layout/layout.ts`): Focus / Split (up to 4, Space in the grid) / Grid (double-click or Enter opens focus). It is persisted with `ui.state.set {key:"layout"}` and restored with `ui.state.get`; the value also holds the current screen and the collapsed sidebar groups.
  - Panes render the session header and state plus an empty terminal host (`data-session-id`); xterm.js is U-03 (not started). Grid cells are minimal cards until U-06. The quota strip shows one text label per (agent, profile) until Q-02.
  - Component tests use jsdom per file (`// @vitest-environment jsdom`); store and logic tests stay in the node environment.
- **Why:** U-03, U-06 and Q-02 own those parts; this task provides the frame and the state they plug into.
- **Wave 6 status:** U-03 replaced the empty terminal host and U-06 replaced the grid cells. The title-bar quota strip is still awaiting Q-02.

### Wave 8 — Post-review fixes (verification was skipped when the wave was committed)

- **Build:** `codex_server::Update::ApprovalWritten` was used but never declared, so sb-daemon did not compile. Added the variant. It records the `channel_written` audit after a Codex decision reaches the app-server.
- **agy title relay (C-26/C-27):** the daemon routed every agy event to the Claude hook mapper. Title-relay posts therefore produced no `status_cmd` claim and no quota entry, and `first_title`/`hooks_seen` were never set, so SC-A02/SC-A09 would have marked working agy sessions inactive. Fixed:
  - `title` → `agy::Title::parse` (status_cmd claim at priority 60, conversation id, cwd, quota windows, context %, list-price estimate);
  - `tui+hooks` events → `session::agy::hook_claim` (05 §4A table), with `SessionStart` binding `conversationId`.
  - The quota entry is `agy_title`; its status is `limit` when a bucket is fully used, otherwise `ok`.
- **Resolved by Q-02 (05 §4A.8 / 11 §1):** `remaining_amount` is an absolute balance. Without a reported total, used percentage is unknown and the bucket cannot cross a percentage threshold. The strip uses `100 × (1 − remaining_fraction)` when the title payload provides a fraction. VT-11 covers an amount-only bucket whose balance would otherwise look like a limit hit.
- **Tests:**
  - `c26_agy`: `session.kill` is asynchronous (03 §6.9), so the test now waits for `live == false` before resuming. The resume check also accepts cmd-mode quoting (`"--conversation" "<id>"`).
  - `x02_codex_server`: the seeded `codex-caps.json` lacked the required `checkedAt` (16 §1.3), so the whole cache was rejected and the WebSocket path never ran.
  - `fake-codex-app-server`: it reported a hard-coded `C:\repo` thread cwd, so resume failed with -32014. It now reports its working directory, which is the session cwd, as a real app-server does.
- **Lint:** 19 clippy errors fixed. Size and structure lints (`too_many_lines`, `too_many_arguments`, `struct_excessive_bools`, `struct_field_names`, `similar_names`) are allowed per item, following existing practice. The rest were fixed in code.
- **Approval safety review (manual):**
  - Allow-type decisions start only from `approval.respond`, which requires a subscribed UI connection and a click timestamp from the last 5 s.
  - Claude decisions are built only in `Held::encode_decision`. Codex decisions are built only as `CodexDecision`, whose fields are private, and the decision expires with the click window.
  - Timeouts and releases send an empty body (no decision).

### C-21 — Handoff persistence and UI follow-ups

- **Spec reference:** [08 §2–6](08-handoff.md), [12 T17](12-security-privacy.md#2-trust-boundaries-and-threat-model), [10 §3](10-data-model.md#3-ddl-normative).
- `handoffs.launch_prompt` stays empty. The daemon keeps the editable prompt in memory, and migration `0002` adds `meta_sha256` to bind a locally created package to its DB row. Unlaunched drafts remain visible in history after a restart, but their in-memory preview and edits are lost. Prepare a new draft to launch.
- The Git exclusion marker is written on a separate comment line immediately before `/.switchbay/`, since Git treats a trailing comment as part of the exclusion pattern.
- The daemon publishes limit-hit and opt-in task-done notices. The banner, dismissal UI, per-repo exclude consent, note entry and target picker are U-12. Optional summary capture is H-02.
- The agy `idle` mapping now uses the prior status-command claim for the `working` → `idle` decision. The baseline PowerShell run at `1387805` saw one VT-11 failure when startup terminal output triggered a Working heuristic before the first `idle` title.
- E2E-06 is deferred until the E2E harness task.

### C-22 — Restart restoration

- **Resolved:** A successful `session.launch` now commits the session and first run together before publishing them, closing the C-09 50 ms batch window. Startup reconciles the saved live sessions and runs before accepting IPC.
- E2E-09 is deferred until the E2E harness task. Its daemon-side integration test crashes and restarts the daemon, then resumes isolated generic and Claude fixtures.

### C-23 — Diagnostic text fields

- **Spec reference:** [03 §6.26](03-ipc-protocol.md#626-diagcollect), [12 §5](12-security-privacy.md#5-handling-the-users-data).
- Diagnostics retain typed log metadata and numeric fields, withhold free-form log and config values, and filter unknown self-check keys from attachments. Agent versions reflect observed sessions. This keeps arbitrary prompt, environment and hook text out of the clipboard bundle even when it does not match a credential pattern.

### U-07 — Launch picker and argv validation

- The dialog reads detected agents, saved profiles, and Git worktrees from the daemon. The agent list shows configured generic presets. Generic version and preset health labels are deferred to the preset inventory work.
- The launch form and daemon reject a prompt beginning with an option prefix, and reject Codex `trust_level` overrides. The restriction prevents positional prompt text from being interpreted as a CLI flag and keeps workspace trust in the agent's own UI.
- E2E-01 remains deferred until the E2E harness task.

### U-08 — Approval inbox

- E2E-03 is deferred until the E2E harness task.
- E2E-04 is deferred until the E2E harness task.

### U-09 — Command routing

- E2E-05 is deferred until the E2E harness task. The palette exposes navigation and terminal commands. Approval decision gestures stay in the inbox.

### U-12 — Handoff dialog

- E2E-06 stays deferred until the E2E harness task.
- The dialog submits the optional task note and pasted agent summary through `handoff.update` as `userNote` and `summaryText`. Both stay in draft memory until package creation. Return packages and the chain board remain later tasks.

### U-13 — Settings and capability data

- Settings render controls from the typed F-03 configuration and save validated merge patches. Daemon startup settings take effect after restart. Keyboard preferences are local to the webview.
- About renders the check descriptions and capability text from doc 16. It uses reported daemon and session results and shows pending check where a result is unavailable.

### U-14 — Themes and accessibility

- Wave 12 resolves E2E-12. jsdom exercises named controls, navigation order, theme resolution and contrast token ratios. Fleet coverage includes keyboard split selection and opening a session, resolving the thin U-06 component coverage.
- xterm follows the selected visual theme and exposes a screen-reader control. Daemon OSC theme replies still use the daemon's terminal configuration.

### U-15 — Restore banner

- E2E-09's UI side stays deferred until the E2E harness task. The banner refreshes from the daemon's session snapshot and notifications. Resume is available per session through a trusted click. The UI remembers dismissals for the current window and run.
- History applies agent, state and date filters to fetched pages. The existing daemon contract supports a session filter and a created-time paging cursor.

### Wave 11 — Desktop harness tools

- crates.io `tauri-driver` 2.2.0, installed with `cargo install tauri-driver --locked --version 2.2.0`. The crate SHA-256 is `e30cb8c0fed79ad2b125538070ab988296d72dfb67db7acfb2c53a020b26ad31`. The local executable SHA-256 is `8b93cd6f5c272e5f0c793548a467359db7b2d41abcb3604afcae459999b4bbd7`.
- Microsoft's Edge WebDriver 158.0.4370.61 x64 archive SHA-256 is `97ef03912a1308fe860711490bf71a03cb0c03e3aefc51c59f938f9b74677ed2`. The extracted executable SHA-256 is `09cd6c6d566746efbe2b32413d22a499c9811095b687e71010f37a993fbaf60b`.
- `@wdio/cli`, `@wdio/local-runner` and `@wdio/mocha-framework` were already installed at the specified 10.2.0 versions. The offline lockfile check required no changes.
- The harness resolves the deferrals for E2E-01 (launch and states), E2E-02 (terminal reattach), E2E-03/04 (trusted approval and denial, synthetic and missing-gesture rejection, alert-only card), E2E-05 (waiting order), E2E-06 (handoff), E2E-09 (restore and resume) and E2E-11 (toast click routing with stubbed transport).
- E2E-07 covers the UI crash path in 13 §6.3. It verifies the same daemon and fake agent processes survive a UI kill and that the restarted UI reattaches. Signed update installation requires release keys and remains a release-runner check.
- The packaged webview exposed an unbound `requestAnimationFrame` call in U-03. The terminal now schedules with the browser window as the receiver. Tauri also needs an updater configuration at startup, so the harness build supplies the release public-key placeholder with no endpoints until P-02.
- Wave 11 deferred E2E-12 until axe could be pinned. Wave 12 resolves the audit for the nine v0.2 views in both themes.

### P-01 — NSIS verification and tool downloads

- The x64 release installer was 9,238,707 bytes. The generated MakeNSIS input confirms current-user installation, a Start-menu shortcut with `dev.switchbay.app`, and the daemon, both helpers, both Microsoft console binaries and their manifest. Install and uninstall were left to a clean runner. Start-at-login remains opt-in from Settings.
- Tauri downloaded NSIS 3.13 from the Tauri binary releases repository. SHA-256 of `makensis.exe` is `4ec390d0f96f9728507fbc2f4e91311dd90bfc6c8ddfe2159357b3651ae151c0`. SHA-256 of `Bin/makensis.exe` is `65343c225ec88393cc4453b0963caf63f763f42f48cb55736d51893ff2e29d4a`.
- Tauri downloaded `nsis_tauri_utils` 0.6.1 from the Tauri project. SHA-256s are `fc918620b9b0cf5166bf2d341e961c60a10b27161f668225e6bff41e5371a8b9` for x86 Unicode, `f4987cf181a1b52dcdce0fc0ce5e1674bee9b6d10bda9bfd69e136b36d517014` for x86 ANSI and `5dc24f5ceb783d7e90bfbe62548cfbb059b1cb9ad7618cbdbfa28fa5d3b992d6` for amd64 Unicode.
- Microsoft WebView2 bootstrapper 1.3.327.23 was approved separately. Its Microsoft signature is valid and its SHA-256 is `73a3c800e8f46029116bebd78e617a8036510fadb4d09f0285535b6b009ebcac`.
- `fetch-conpty.ps1` rechecked the pinned 1.25.261109001 NuGet SHA-512, both Microsoft signatures and both extracted SHA-256s before staging.

### P-05 — Silent uninstaller verification

- `scripts/test-nsis-uninstall.ps1` checks the silent shutdown, opt-in purge, preserved daemon on update and success exit code in the active NSIS hooks. VT-14 silent execution stays deferred to a clean runner because running an install or uninstall here would modify the real user profile and registry.

### P-02 — Update feed and verification

- Placeholder builds skip GitHub requests until the maintainer installs the release public key in `tauri.conf.json`. The stable feed is the GitHub Releases `latest.json` asset. The beta feed reads the same asset from the `beta` tag when a beta feed is published.
- A loopback integration test exercises the Tauri metadata check with a synthetic `latest.json`. E2E-07 covers survival across a UI kill. Installing an actual signed update remains a release-runner check and requires the release key.

### P-03 — Workflow verification

- The release YAML and signing order were checked locally. Optional SignPath signing handles helpers before the UI build so the embedded helper hashes describe the signed bytes. The two Microsoft PE files stay unchanged.
- A manual keyless dry run omits the updater signature and feed. A draft release requires the configured updater key and tag. Hosted attestation, a signed end-to-end run, MSI bundling and VT-14 clean-machine install/uninstall remain release-runner checks. No workflow was dispatched and no draft was created locally.

## VT-05 orphan check: PID reuse (post-Wave 12 review)
- **What:** `vt05_ctrl_c_via_npm_shim_no_batch_prompt_and_kill_tree_leaves_zero_orphans` walked the parent-PID tree from the dead root after the job kill. Windows can reuse the root's PID, so unrelated processes (two OneDrive processes on the reference machine) appeared as "surviving descendants" and failed the test intermittently.
- **Fix:** the test now checks only the PIDs it saw before the kill, matched by PID **and** image name (`sb_pty::probe::process_alive_with_name`). Processes spawned after the snapshot are still covered by the `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` assertion. The assertion was not weakened: every process the test spawned must be gone.

## H-01 / H-02: handoff board, chain view and resume source (v0.3)
- **Committed together.** H-01 and H-02 share `handoff/mod.rs` and `Board.svelte`, so they land as one commit tagged with both IDs instead of one commit per task.
- **`handoff.deletePackage` (new method).** 08 §3 and §8 put a "Delete package" action on the board, but 03 §6 listed no method for it. Added `handoff.deletePackage { handoffId } → { handoff }` and documented it in 03. It removes only the five file names Switchbay writes (08 §3), only from a folder named after the handoff under `.switchbay/handoffs/`, only when `meta.json` still matches the committed hash, and never follows reparse points. If the user added files of their own, those and the folder stay, and the call reports `-32031`. The DB row stays, so the board keeps its history.
- **`handoff.resumeSource` takes optional `confirmDirty`.** FR-609 requires explicit confirmation before a package is written from a dirty tree, but 03 had no parameter for it on resume. The daemon checks the tree *before* creating the `resume_back` draft, so a refusal (`-32032`, `data.dirtyCount`) leaves no stray board row. `confirmDirty: true` retries.
- **Allowed statuses.** Resume source is allowed only for `launched`, `completed` and `failed` handoffs. A cancelled draft never handed the source off. A return package needs a started target (`launched` or `completed`). The source must be stopped and natively resumable (`-32018` otherwise), and it resumes under its original profile.
- **Return package without the full dialog.** J4 step 2 ("Switchbay offers to first create a return handoff package… He accepts") is a checkbox in the board's resume panel, on by default. The return package uses the default launch prompt and no task note. Edit a package via the normal Handoff dialog if you need to.
- **Chain fallback link.** 08 §8 walks `parentHandoffId`. Handoffs prepared without a parent (for example, a manual handoff from a session that was itself a handoff target) are linked through the session they started from. Only started handoffs (`launching`, `launched`, `completed`) link sessions.
- **Startup-failure check.** `tick()` now counts only an exit that happened after this handoff's launch, so a resumed source's previous exit can never mark a `resume_back` handoff `failed`.
- **Test names.** Doc 14 names "E2E J6" for H-02, but J6 is the footprint journey; the resume-back journey is J4. Added `J4 resumes the source with a return package from the handoff board` to the desktop E2E suite (it runs after E2E-09 so it does not change the session E2E-07 inspects), extended E2E-06 with the board row and chain, added the board and chain to the E2E-12 axe scan, and added the integration test `h02_resume_back.rs`.

## Z-01: zero-footprint self-check (v0.4)
- **Fingerprints.** 11 §6.2 lists `/v1/<nonce of the profile's runs>`, but run nonces are not stored (`runs` has `hook_port` only). The scan uses case-insensitive `switchbay` (which also covers `switchbay-hook` and `switchbay-bridge`), `127.0.0.1:<hook port>` for every port in the profile's runs, and the data-dir path in `\`, `\\` and `/` forms. The hook URL always contains the port, so every hook endpoint is still caught.
- **Stored text.** A hit stores the line number and a snippet trimmed to about 40 characters before and 80 after the match, never the whole line, because watched files can hold unrelated user settings.
- **`.claude.json`.** It is hashed and scanned as canonical pretty JSON of only `mcpServers`, `hooks` and `projects.*.{mcpServers,hooks}`. A fingerprint line number therefore refers to that normalised text, not the raw file. A repo whose own path contains "switchbay" (for example, this one) can produce a false hit when its project entry changes. This is accepted: false failures are safer than missed ones.
- **Literal vs wildcard paths.** Literal watch paths stay in the baseline even when absent, so creating one later reports `added`. Wildcard matches walk at most 12 levels and 20 000 entries, skip reparse points, and never open or enter names on the 12 §7.1 rule 2 denylist or the 11 §6.1 ignore lists. agy's explicit `antigravity-cli\settings.json` and `antigravity-cli\skills\**` paths are watched; other `antigravity*` dirs are not entered.
- **Extra watch paths.** A directory in `footprint.extra_watch_paths` is watched recursively, and a file is watched as a literal path.
- **Large files.** Files over 64 MiB are recorded by size and mtime only.
- **`startup` trigger.** On a daemon start with no baseline rows at all (with `auto_check` on), the default profile is baselined in the background. Every test daemon therefore hashes its `USERPROFILE` config once. It only reads and hashes the file; nothing is written outside the test data dir.
- **Busy profiles.** A profile runs one operation at a time. `footprint.baseline` and `footprint.check` return `-32050` while one is running. An unknown profile returns `-32040`.
- **UI.** The footprint panel sits on About / Diagnostics: profile picker, Take baseline, Check now, and the last 20 results. Switchbay-attributed changes show their file and line, and agent or user changes are listed neutrally. The status bar shows `Switchbay changed <file> line <n>` in the error colour on failure, per 11 §6.2. The UI now subscribes to the `footprint` and `inventory` topics.
- **Tests.** UT-FP-01 (four unit tests in `footprint.rs`) and IT-FP-02 (`z01_footprint.rs`) make up VT-12.

## I-01/I-02: inventory commands, parsers and file scan (v0.4)
- **One commit.** I-01 and I-02 share one snapshot path (commands and file items go into the same `InventorySnapshot`), so they are committed together.
- **No trait methods.** The 05 §1 trait methods `inventory_commands` / `parse_inventory` / `instruction_files` are not on the code's adapter trait. Each adapter instead has free functions `<agent>::inventory::{commands, parse}` in `sb-adapters`, plus `sb-adapters/src/inventory.rs` for the shared helpers. The daemon's `inventory/` module runs them.
- **Recorded goldens.** The parser goldens are real outputs recorded on 2026-12-13 from Claude Code 2.1.346, codex-cli 0.177.1 and Gemini CLI 0.55.1, run against throwaway `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GEMINI_CLI_HOME` in a deleted temp dir, from an untrusted folder (no server was started). See `crates/sb-adapters/fixtures/inventory/README.md`. agy is not installed, so its parsers accept the usual JSON shapes and the `name: target - status` lines. The fake CLIs answer with the same recorded texts.
- **Commands run.** Claude runs `plugin list --json` on every scan, and `mcp list` only with `includeHealthChecks`. Codex runs `mcp list --json` on every scan, and `plugin list --json` only with `includeHealthChecks`: its help says it lists remote marketplaces, and the protocol has one flag for both of 11 §3.1's clicks. Gemini runs `extensions list -o json` (a JSON mode exists in 0.55.1, so the text form is not parsed) and `skills list --all` on every scan, and `mcp list` only with `includeHealthChecks`, with a limit of 10 s + 6 s × N (at most 120 s). N counts the servers in the Gemini settings files found by the scan. agy runs `plugin list --json` on every scan, and `mcp list` only with `includeHealthChecks`.
- **Skipped commands.** These are not run: `claude agents --json` (it lists running sessions, not configuration, and it is already the status fallback), `claude plugin details`, `agy agents`, and the Codex app-server listing methods.
- **Environment.** Commands use the session environment of 04 §4 (profile variables, credential stripping, `agents.<id>.env`) without the four per-session `SWITCHBAY_*` variables. Gemini runs with `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` unset. agy always uses the default profile.
- **Secrets.** `codex mcp list --json` prints MCP `env` values and header values, and command lines can carry tokens. Items keep env and header **names** only, the program without its arguments, and URLs without user info, query or fragment. Raw text of `claude mcp list` / `agy mcp list` is not kept, contrary to 05 §2.9's "raw text kept", because it can carry the same secrets. Unparseable output becomes an `errors[]` entry.
- **Scope.** A command item whose `path` lies under the scanned repo gets scope `project`. Items found by a command and by the file scan both appear, each with its own origin (FR-906).
- **Visibility.** The matrix lives in each skill or instruction-file item as `details.visibleTo` (`{claude,codex,gemini,agy}` → `yes|no|conditional`) and `details.visibleNote`. An item appears in the snapshot of every agent that can see it. Claude sees `AGENTS.md` only when the repo has no `CLAUDE.md` / `.claude/CLAUDE.md` (the version condition is not checked). For Gemini it is `yes` or `no` when `context.fileName` is set in the scanned settings, else `conditional`. agy sees `~/.gemini/GEMINI.md` and `~/.gemini/skills` through the profile's Gemini home only when that home is `%USERPROFILE%`; otherwise they are scanned separately for agy.
- **Settings facts.** `statusLine` presence, `permissions.*` counts, `extraKnownMarketplaces` names and Codex `profiles` names go on an `instruction_file` item with `status: "settings"`, because the protocol has no settings kind.
- **Denylist.** The file scan reuses the footprint walker and denylist (no reparse points; depth and entry caps). Files over 1 MiB and unparseable JSON or TOML become `errors[]` entries.
- **Test hook.** The test-only `SB_TESTKIT_INVENTORY_LOG` (debug builds of the fakes only) records argv, cwd and env facts. Tests: parser goldens in `sb-adapters` (12), file-scan fixture trees in `sb-daemon` (3), and IT-INV-01 (`i01_inventory.rs`).

## I-03: read-only inventory screen (v0.4)
- **Agent folders from the environment.** For a profile with no own folder (the default profile), the inventory roots and the footprint roots (Z-01) now use the variable the agent itself reads from the user's environment (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`) before falling back to `%USERPROFILE%\.claude`, `%USERPROFILE%\.codex` and `%USERPROFILE%`. Without this, a user who moved an agent's folder with that variable would see (and baseline) a folder the agent never reads. When `CLAUDE_CONFIG_DIR` comes from the environment, `.claude.json` is read from inside it, as Claude Code does. Shared helper: `footprint::agent_home`.
- **Test daemons.** `sb-testkit` test daemons remove those three variables from their environment, so a developer's own value can never point a test daemon at a real agent folder.
- **One health-check button.** 11 §3.1 names **Check MCP servers** / **Include marketplaces**. The protocol has one flag (`includeHealthChecks`), so the screen has one button, "Check MCP servers…". It opens a notice (FR-902) that also names the Codex marketplace contact, and the scan starts only from a trusted click on "Start servers and check" (`gestureAt`), like approvals. A script click is ignored (E2E-10).
- **Matrix display.** The "Visible to" matrix is one table above the per-agent sections, with a row per skill or instruction file found by the file scan (deduplicated by path) and the columns Claude Code, Codex, Gemini CLI, Antigravity CLI. Cells read Yes, No or Conditional; a conditional cell carries the reason from `details.visibleNote` as its tooltip.
- **Repository and profile.** The screen offers the profile list and the repositories of known sessions (worktree path, else repo root, else cwd), plus "No repository (user files only)". Snapshots load from `inventory.get` and are replaced per agent as `inventory.updated` notifications for the running operation arrive.
- **Details shown.** The Details column shows only description, program (never its arguments), URL (already stripped of user info and query), transport, version, env variable names and the hook count. Source shows the command or file path (FR-906).
- **E2E-10.** The fixture adds a user skill (`claude-home\skills\e2e-skill\SKILL.md`) and a Gemini MCP server whose command line carries a fake `--token` argument; the test checks the token never reaches the page. E2E-12 audits the Inventory screen in both themes.

## G-01: generic presets UI and heuristic goldens (v0.4)
- **Editor.** `app/src/lib/settings/Presets.svelte` sits on the Settings screen and replaces the raw `generic.presets` JSON field of the generated settings form. It lists each preset with its command, executable status, features (Resume, Handoff prompt, prompt patterns) and an Enabled switch, and offers Add (empty, or one of the five built-ins by name only), Edit and Delete (with a confirm step). It saves the whole list with the existing `config.set` (a merge patch replaces arrays), so no new RPC was added. Like every `config.set` change, a new or changed preset is used after the daemon restarts; the screen says so.
- **Built-in presets.** 05 §5 says the five built-ins are "disabled until the executable is found". They are offered as name-only templates (`args`, `resume_args`, `initial_prompt_args` and `prompt_patterns` empty) instead of being added to `agents.list` automatically: listing them automatically would run unknown third-party executables' `--version` without the user asking. The default config still ships the enabled `aider` preset of 10 §7.
- **Stricter validation.** `config.set` now also rejects forbidden flags in `resume_args` and `initial_prompt_args` (10 §7 names only `args`; the launch path already rejected them), duplicate preset ids (case-insensitive), and ids with characters other than letters, digits, `-`, `_`, `.` (the id names the agent as `generic:<id>`). The editor runs the same flag check as the launch dialog before saving, and requires `{prompt}` in non-empty initial prompt arguments. Regex syntax is checked only by the daemon (Rust `regex` syntax such as `(?i)` differs from JavaScript), and its `-32060` message is shown.
- **SC-P01 in `agents.list`.** A preset's `--version` runs only on `agents.refresh` (the editor's "Check executables" button), with the 10 s limit of 04 §2 step 8; `agents.list` shows the last result while the executable's mtime and size are unchanged (`VersionCache::cached` / `store`). A failing probe sets `supported: "degraded"` (the preset stays launchable), `capabilityText.detection` = `<display name>: installed but --version fails` and `capabilityText.versionError` = the first stderr line. The version format follows the command's file name, so a preset with another id that runs `opencode` still parses `opencode vX.Y.Z`. The protocol has no `installed_broken` support value, so `degraded` plus the text stands for it.
- **Screen goldens are hand-written.** 05 §5 asks for recorded screens per preset. Tests never run third-party CLIs, so the screens in `sb-adapters/tests/fixtures/screens/<preset>/` are hand-written shapes (prompt in the bottom six rows, prompt just above them, trailing spaces, idle input box), listed with their expected claims in `goldens.json` (test `g01_screen_goldens`; it fails if a screen is unlisted or a built-in preset has none). Built-in presets ship no prompt patterns, so on their own they never claim `NeedsYou`.
- **VT-18.** The three VT-18 tests already existed in `tests/detect_tests.rs` (see C-04 above). G-01 adds `vt18_version_cache_peek_never_probes_and_expires_on_change` there and `g01_preset_version_and_installed_broken` in `sb-daemon/src/session/choices.rs`, which checks that `agents.list` never runs a preset and `agents.refresh` runs it once.

## V-03: security checklist (12 §6)
- **VT-15 placement.** 14 names `cargo test -p sb-daemon policy`. The tests live in the unit module `sb-daemon/src/policy_tests.rs` (all named `policy_*`), because the denylist they check (`footprint::denied`) is crate-private. They cover: credential-store names appear in shipped Rust only inside `fn denied` and in `Path::is_file` existence checks (`profiles.rs`, `session/gemini.rs`; the test also fails if it stops seeing those); the denylist covers every 12 §7.1 rule 2 name in any case; the exact per-agent env diff of a non-default and the default profile; adapters add only `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` and `AGY_CLI_OSC7501`; every 05 §1 forbidden argument (including the value pairs) is rejected by all five adapters; no "Sign in with"/"Log in with" wording in the UI; and the README carries the 12 §7.2 disclaimer verbatim (read from the spec, not copied).
- **`scripts/policy-lint.ps1`.** The grep half of VT-15, run in CI after cargo deny. It checks credential-store names, bypass flags outside the forbidden lists (`sb-config` and the launch dialog's mirror in `app/src/lib/launch/validation.ts`), sign-in wording, vendor names in product and package names (NFR-026), and the nightly vendor probe (no uploads or caches, only `--help`/`--version` and the Codex schema generator, no login or secrets: NFR-027).
- **`publish = false`.** Every workspace crate and the Tauri crate now say `publish = false`, so none can be published by mistake; the D-02 name reservations are separate placeholder crates. Unpublished crates (for example the internal `sb-codex-proto`) are outside the NFR-026 package-name rule.
- **Capability set.** 12 §3.5 lists `updater:default`. The updater runs from Rust commands only (`update.rs`), so the webview gets no updater permission. The set adds `core:window:allow-is-fullscreen` / `allow-set-fullscreen` for the fullscreen toggle. `app/src/lib/security/capabilities.test.ts` pins the exact permission list, the single capability file, the 09 §1 CSP, the absence of `dangerousDisableAssetCspModification` and `withGlobalTauri`, and the absence of shell, fs, http, process and opener plugins.
- **NFR-016 test.** `sb-testkit/tests/v03_network.rs` runs a daemon with `updates.check = false` hosting a fake Claude session, posts to its hook receiver, runs a footprint check, then samples `netstat -ano` five times and requires every TCP/UDP endpoint of the daemon's PID to be loopback (and the sample to include the hook listener). The UI's update check is covered by `update.rs` (`only_enabled_settings_select_the_official_release_channel`).
- **`cargo audit`.** Not installed and not added: `cargo deny check advisories` reads the same RustSec database and already gates CI. `pnpm audit --prod` contacts the npm registry, so it runs in CI (`ci.yml`, after install) and is not run on the development machine.
- **Already covered.** Hook receiver rejections (wrong nonce, Origin, wrong Host, oversize, non-JSON: `sb-hookd/src/tests.rs`); pipe bad token, no hello, oversized frame and squatter (`sb-ipc/tests/ipc_conformance.rs` IPC-01/02/05); footprint (IT-FP-02); log field allowlist (`logging.rs`); release signing, SHA256SUMS and attestations (`release.yml`, `scripts/test-release-workflow.py`).

## V-01: performance pass (v0.5)
- **Suite.** `tests/perf/run.ps1` runs the daemon-side tests in `crates/sb-testkit/tests/perf_nfr.rs` and, with `-Ui`, the UI-side spec `app/tests/e2e/perf.spec.mjs` (E2E harness, `SB_E2E_PERF=1`). It writes `target/perf-report/report.md`. `tests/perf/ram.ps1` (the name 01 §5 uses) runs the memory and CPU test. The Rust perf tests are `#[ignore]`d in the normal run: they time real processes, and a busy CI runner can miss a target without a regression. NFR-005 (E2E-07), NFR-011 (IT-PTY-08) and NFR-012's daemon half (IT-PTY-07) stay where they were.
- **`perf` cargo profile.** The daemon-side suite builds with `--profile perf` (release code generation plus debug assertions), not `--release`. Test-only overrides such as `SWITCHBAY_DATA_DIR` exist only with debug assertions (AGENTS.md). A first run with `--release` started a daemon that ignored the override and created the real `%LOCALAPPDATA%\Switchbay`. That folder held nothing older than the run; it was removed, and no Run value was written. The test harness now refuses to start a test daemon from a build without debug assertions (`common::assert_test_overrides_compiled_in`). The UI-side spec uses the debug Tauri build of `pnpm -C app e2e`; its timings are dominated by WebView2.
- **Results** (this machine, Windows 11 26300, 2026-12-13):

  | NFR | Target | Measured |
  |---|---|---|
  | NFR-001 daemon idle RAM | ≤ 30 MB | 7.3 MiB |
  | NFR-002 RAM per idle session, 10k lines at 100 columns | ≤ 15 MB | 13.5 MiB (25.3 MiB before the fix below) |
  | NFR-003 UI RAM | ≤ 300 MB | 262 MiB with 4 split terminals; 128 MiB with the 8-card grid |
  | NFR-004 daemon CPU, 8 idle sessions, 60 s | ≤ 0.5 % | 0.29 % |
  | NFR-006 UI cold start to fleet grid | ≤ 1.5 s p95 | 605 ms |
  | NFR-007 daemon start to pipe listening | ≤ 300 ms p95 | 56 ms (first hello 87 ms) |
  | NFR-008 hook → state published | ≤ 150 / 400 ms p95/p99 | 0.42 / 0.59 ms |
  | NFR-009 OSC 7501 → state | ≤ 100 ms p95 | 0.21 ms (keystroke, agent and OSC included) |
  | NFR-010 keystroke → ConPTY write | ≤ 10 ms p95 | 0.03 ms (`session.sendText` round trip) |
  | NFR-012 reattach → pane drawn | ≤ 400 ms p95 | 83 ms |
- **NFR-002 fix: mirror scrollback capped at the replay length.** 04 §10 sizes the VT mirror at `terminal.scrollback_lines` (10,000). A vt100 cell is 32 bytes, so 10,000 rows of a 100-column pane cost about 32 MB per session, twice NFR-002. The mirror only feeds snapshots, which replay at most `term.replay_lines` (5,000, 03 §8.3), and `persist_scrollback` is not implemented. The mirror is now `min(terminal.scrollback_lines, 5000)` rows. The UI's xterm.js keeps the pane's own scrollback at `terminal.scrollback_lines`. When `persist_scrollback` is implemented it will need its own store for the older rows.
- **NFR-004 change.** The idle-exit monitor polled every 25 ms. It now polls at a tenth of the idle timeout, clamped to 25 ms … 1 s, so an idle daemon wakes about once a second; short test overrides still exit promptly.
- **NFR-003 has 4 terminals, not 8.** 09 §3 caps split view at 4 panes and the grid shows cards, so 8 visible terminals cannot happen. The spec measures the 4-pane split and the grid with 8 live sessions (10k lines each), summing the private working set of `Switchbay.exe` and all its descendants (the WebView2 processes).
- **How the UI timings are taken.** The app sets three `performance` marks (no other effect): `switchbay:attach` before `term.attach`, `switchbay:snapshot-drawn` after each drawn snapshot batch (next animation frame), and `switchbay:fleet-ready` on the first frame that shows session cards. NFR-012 is the last drawn mark minus the attach mark, once no batch has arrived for 300 ms. NFR-006 is `timeOrigin + fleet-ready` minus the process start time; the first of six starts loads WebView2 from disk and is not counted. NFR-007 likewise skips one warm-up start: the first run of a newly written exe waits about 2 s for the antivirus scan, which is install-time cost.
- **NFR-009/010 method.** NFR-009 is timed end to end: a key on the terminal stream, the fake Codex (OpenConsole, TUI mode) answers with an OSC 7501 record, and the clock stops at `session.stateChanged` with source `osc7501`; this bounds OSC-to-state from above. NFR-010 is the `session.sendText` round trip, which returns after the daemon's `WriteFile` to the ConPTY input pipe.
- **`ui.state.get` / `ui.state.set` were missing.** U-04 says the layout is persisted with `ui.state.set` (see above), but the daemon answered `-32601`, and the UI swallowed the error, so the layout never persisted. The daemon now implements both (03 §6.25): keys `layout`, `fleet.sort`, `fleet.filter` and `windows`; values up to 64 KiB; unknown key or oversized value → `-32602`; stored in `ui_state`. Test: `ipc_contract_ui_state_round_trip_and_restart`.

## V-02: accessibility audit (v0.5, NFR-017)
- **Spec reference:** [09 §10](09-monitor-ui.md#10-accessibility), [01 NFR-017](01-requirements.md), [14 V-02](14-implementation-plan.md).
- **Audit.** Checked against 09 §10: native buttons and inputs with labels (no clickable `div`/`span`, no `svelte-ignore a11y`), state chips spoken through `aria-describedby` with glyphs `aria-hidden`, the polite live region, the xterm screen-reader toggle, a 2 px `--sb-focus` ring, reduced motion and forced colours.
- **What changed:**
  - **Keyboard trap fixed.** A focused terminal sent every key to the agent, including the app's Ctrl+Shift chords, Ctrl+K and Ctrl+Tab. xterm also takes Tab, so the keyboard could not leave a pane. App chords now reach the window's shortcut handler from inside a terminal, unless listed in `terminal.passthrough_chords`. The terminal keeps its own chords (copy, paste, find, font size). 09 §8 already reserves Ctrl+Shift chords for the app. Tests: `commands.test.ts` and E2E `NFR-017 app shortcuts leave a focused terminal`.
  - **Inbox count changes announced.** 09 §10 asks for this. Before, the count was announced only while the Inbox screen was open. Now a rising pending count is announced from any screen. The live region is cleared before each message, so a repeated identical message is read again.
  - **ARIA fixes:** the Inbox tab's count badge was a `span` with `aria-label`, which screen readers ignore on a generic element. The digit is now `aria-hidden`, with a visually hidden ", N pending" in the button name. The fleet filter bar has `role="group"`, so its label is exposed.
- **Automated coverage.** E2E-12 now runs axe 4.14.1 in the high-contrast theme as well as light and dark. It also covers About / Diagnostics and the focused-session view with a live terminal. It fails on serious and critical violations.
- **Left to the release checklist:** a screen-reader pass with NVDA and Narrator, keyboard-only use, Windows forced colours and 200 % zoom are manual steps in `docs/release-checklist.md`; they need a person.

## V-03 (fuzzing): cargo-fuzz targets
- **Spec reference:** [14 V-03](14-implementation-plan.md) ("frame codec, OSC parser, hook bodies, title JSON (`cargo fuzz` on nightly) … no crashes in 1 h per target").
- **What we did:**
  - `fuzz/` is a standalone cargo-fuzz crate (excluded from the workspace, so the pinned stable toolchain, clippy and cargo deny are unaffected). It has four targets:
    - `frame_codec`: decode arbitrary bytes; every decoded frame round-trips.
    - `osc_parser`: the VT scanner, `parse_7501` and the whole `VtPipeline` on both hosts, input split at a chosen point.
    - `hook_bodies`: the Claude and Gemini hook mappers for every event name.
    - `title_json`: agy title-relay JSON, Gemini titles, OSC 9 and OSC 777.
  - `fuzz/run-all.ps1` runs the targets in parallel. libFuzzer runs with AddressSanitizer through the MSVC ASan runtime.
  - `.github/workflows/fuzz.yml` runs weekly for 900 s per target; dispatch it with `seconds=3600` for the release gate. The release checklist has the gate.
- **Why not 1 h weekly in CI:** on a private repository, Windows runner minutes count double. A weekly 4 × 1 h run would use most of the free monthly allowance. The 1 h acceptance run is a release gate (local or dispatched).
- **Hook bodies are fuzzed at the adapter mappers, not through HTTP.** The receiver's HTTP checks (nonce, Origin, Host, size, non-JSON) are covered by `sb-hookd` tests; after them the body goes to `serde_json` and then to these mappers.

## P-04: MSI bundle
- **What we did:**
  - `bundle.windows.wix` pins `upgradeCode` 57c50a74-76aa-561a-8b5a-e229e4eacf63 (a UUIDv5 of `dev.switchbay.app.msi`), so future MSIs upgrade in place, and sets `language` en-US.
  - `scripts/build-msi.ps1` builds the MSI with the same staged payload as NSIS. `scripts/test-msi-bundle.ps1` opens the MSI database read-only. It checks all payload files, the per-machine scope (`ALLUSERS=1`), the upgrade code and the Start-menu shortcut's AppUserModelID. `release.yml` runs that check after bundling.
  - The MSI was never installed.
- **Differences from the NSIS installer:** the MSI has no silent-uninstall daemon stop and no "Start daemon at login" checkbox (P-05 and 13 §7 describe NSIS hooks; WiX custom actions are not written). Uninstalling the MSI while the daemon runs leaves the daemon running until its idle exit; Windows Installer reports files in use and asks for a restart. 13 §7 makes NSIS the primary installer and the MSI the one for managed machines.

## D-01: winget and Scoop
- **What we did:**
  - Manifest templates: `packaging/winget/` (manifest 1.10.0, `Switchbay.Switchbay`, nullsoft, user scope, `/S`) and `packaging/scoop/switchbay.json` (runs the NSIS installer silently into the Scoop app folder, with a silent uninstall and an autoupdate block).
  - `scripts/render-distribution.ps1` fills them from a release installer (hashed, never run) and runs `winget validate`. Validated locally on 2026-12-13.
  - `.github/workflows/distribute.yml` runs when a release is published. It renders and validates the manifests and uploads them as an artifact. It submits to winget-pkgs (`vedantmgoyal9/winget-releaser`) only when `vars.WINGET_SUBMIT == 'true'` and `secrets.WINGET_TOKEN` exist. It updates a Scoop bucket only when `vars.SCOOP_BUCKET` and `secrets.SCOOP_BUCKET_TOKEN` exist. Pre-releases are not submitted.
- **Why opt-in:** the repository is currently private (`SammySN-car/switchbay`), so release assets are not downloadable by winget or Scoop users. The spec's `switchbay-app` organisation and `switchbay-app/scoop-bucket` repository do not exist yet. The workflow uses `github.repository`, so it works unchanged after a move.

## D-02: names and trademark
- **What we did:** re-checked name availability and searched the web for trademarks (2026-12-13), and recorded both in `docs/release-checklist.md` §5. No placeholder packages were published. The crates.io usage policy prohibits name-squatting with empty crates, and a published crate cannot be deleted. The user chose to check only. The manual searches of the USPTO, WIPO and EUIPO registers (JavaScript-only sites) and the go/rename decision stay with the maintainer. The web search found unregistered prior use of the same name by SwitchBay B.V. (NL, second-hand electronics marketplace).

## License: Apache-2.0 instead of MIT (maintainer decision, 2026-12-13)
- **Spec reference:** [DECISIONS.md D3](../DECISIONS.md), [15 ADR-016](15-risks-open-questions.md), [13 §2](13-repo-build-release.md), the [12 §7.2](12-security-privacy.md) disclaimer.
- **What changed:** the maintainer chose the Apache License 2.0.
  - `LICENSE` now holds the canonical Apache-2.0 text, and a new `NOTICE` file was added.
  - Changed to Apache-2.0: the workspace `license` (every crate inherits it), `app/package.json`, the fuzz crate, the Claude plugin manifest (`plugin.json`, and its copy in 05), and the winget and Scoop manifests.
  - Updated the README (including the 12 §7.2 disclaimer, which the policy test checks word for word against spec 12) and the license wording in AGENTS.md, DECISIONS.md and docs 00, 01, 13 and 15.
  - Mentions of the MIT-licensed OpenConsole/ConPTY package are unchanged.
- **Why:** owner's choice. It is still free and permissive with no paid tier (D3 unchanged otherwise). Apache-2.0 adds an explicit patent grant. Every dependency licence allowed by `deny.toml` is compatible with it.

## P-01 fix: NSIS default install folder (VT-16 finding, 2026-12-13)
- **Found in VT-16:** the first interactive install of the release NSIS installer put `Switchbay.exe` into `%LOCALAPPDATA%\Switchbay`, the data folder, then failed on `payload\OpenConsole.exe` ("Error opening file for writing").
  - Cause: Tauri's Install section calls `SetOutPath $INSTDIR` before `NSIS_HOOK_PREINSTALL`. Our hook moved `$INSTDIR` to `%LOCALAPPDATA%\Programs\Switchbay` but not the output path, so files went to the old folder, and the payload folder was created in the new one.
  - CI's silent install passes `/D=…` and never takes this branch. The install was aborted; it had written only that exe and an empty folder, which were removed. No registry values or shortcuts were created.
- **Fix:** the hook now calls `SetOutPath $INSTDIR` after changing the folder. `scripts/test-nsis-bundle.ps1` checks for that.
- **Still open:** the directory page shows Tauri's default (`%LOCALAPPDATA%\Switchbay`) until install time, because Tauri offers no hook before that page. An explicit choice of exactly that folder is also redirected to `Programs\Switchbay`, which keeps the install out of the data folder.

## C-04 fix: vendor agents were never detected (VT-16 finding, 2026-12-13)
- **Found in VT-16:** the installed release showed Claude Code, Codex, agy and Gemini as "not installed", although all four are on the user `PATH` (agy is in `~/.gemini/bin`). A generic preset (`aider`) in the same folder as `claude.exe` was found.
  - Cause: the daemon's vendor lists name files with their extension (`claude.exe`, `codex.exe`/`codex.cmd`, `agy.exe`, `gemini.cmd`/`gemini.exe`), and `detect()` appended another (`claude.exe.exe`).
  - The C-04 tests used bare names, and every integration and E2E test sets `agents.<id>.path` to a fake, so no test took the search path with a vendor list.
- **Fix:** a name that already ends in `.exe`, `.cmd`, `.bat` or `.com` is tried as-is, in the listed order, so Gemini's `.cmd` still wins over `.exe`. Other names get each extension appended, as before. Test: `detect_tests::names_with_an_extension_match_exactly_and_keep_their_listed_order`.

## VT-16 run 2026-12-13: fixes and open findings
- **C-18 fix, alert-only cards after the first:** `Approvals::alert` skipped a new card whenever *any* alert card for the run existed. `resolve()` keeps resolved cards in the map, so after the first alert of a run (for example Codex's startup trust dialog or agy's setup screen), later prompts in that run produced no card; the chip still showed `Needs you · permission`. Seen live for Codex 0.177.1 (TUI) and agy 1.5.9. Now only a **pending** alert card suppresses a new one. Regression test: `c15_codex::codex_tui_command_prompt_after_osc9_raises_an_alert_card` (startup card, then a command prompt with OSC 9 + OSC 7501 in one write, as real Codex sent them).
- **C-26 fix, quota refresh message:** `quota.refresh` ([03 §6.19](03-ipc-protocol.md)) is Antigravity-only, but a Codex session got "requires Antigravity CLI 1.5.22 or newer". Non-agy sessions now get `-32099` "Quota refresh is available only for Antigravity CLI sessions". Test: in `ipc_contract_session_methods`.
- **C-04 fix, version probe timeout:** the vendor `--version` probe used 1.5 s; `gemini --version` takes about 1.55 s on the test machine, so Gemini showed no version and was treated as degraded. The probe now uses the existing `VERSION_PROBE_TIMEOUT` (10 s).
- **Fixed later the same day (C-13):** Claude worktree before trust; see "C-13 fix" below.
- **Fixed later the same day (C-16):** Gemini trust question; see "C-16: Gemini CLI with an API key" below.
- **Not tested, Gemini CLI:** Google sign-in for individuals now ends with "This client is no longer supported for Gemini Code Assist for individuals… migrate to Antigravity". The maintainer dropped Gemini from this run and tested agy instead. The adapter stays for API-key and Vertex users.
- **Process note:** throwaway agent homes must come from a Switchbay profile, not launcher environment variables (sessions get a fresh user environment block). One Claude session ran against the real `~/.claude` for about 4 minutes before this was caught (idle, no prompt sent); the footprint check showed 0 Switchbay changes. The checklist §4.1 now says this.
- Results: [release-checklist §4.2.1](release-checklist.md).

## P-06: deleting a profile with only removed sessions (2026-12-21)

- **Was:** `profile.delete` answered `ProfileInUse` while any session row, including one already removed from the fleet, still pointed at the profile, so a profile that had ever been used could never be deleted.
- **Now:** only live (not removed) sessions and handoffs aimed at the profile block the delete. Removed sessions of that profile are purged with it (their runs, events and approvals cascade, and handoffs sourced from them go too). Config directories are still never deleted by the daemon (`deleteDirs: true` is refused).

## Q-02: burn-rate forecast and cost budgets (2026-12-21)

- **Added:** the quota strip shows "on pace to hit the limit about HH:MM" from a linear pace estimate (11 §7), a hook-latency budget test and `scripts\idle-cost.ps1` (13 §6.4). These are items 4, 9 and part of 11 of `reports/Coding agent CLI efficiency 2026.md`.
- **Not built, on purpose:** rewriting agent commands to pipe output through `tail` (item 11). It changes what the agent ran and can drop the failing lines; `BASH_MAX_OUTPUT_LENGTH` stays an opt-in env setting.

## C-17: Gemini machine hooks survive rebuilds (2026-12-21)

- **Was:** the daemon used the administrator-installed Gemini hooks only while the installed relay was byte-identical to the shipped one, so every rebuild or update made the install stale and needed another UAC prompt.
- **Now:** the daemon compares `switchbay-hook --protocol` answers (a protocol line in `sb-hook`, currently 1). A rebuild keeps the install valid; bumping the protocol, or a change to the rendered settings, makes it stale as before. The installed relay is still administrator-owned and the settings are still compared in full.
- **One-time cost:** a relay installed before this change has no `--protocol` answer, so `scripts\gemini-hooks.ps1 install` must be run once more.

## C-16: Gemini CLI with an API key, on-screen dialogs and the daily limit (2026-12-13)
- **Spec reference:** [05 §4](05-agent-adapters.md) (new §4.4.3, §4.7), [11 §1](11-quota-inventory-profiles.md), [03 QuotaEntry](03-ipc-protocol.md), [10 quota_samples](10-data-model.md), FR-502.
- **Maintainer decision:** Google sign-in for personal accounts no longer works in Gemini CLI, so Switchbay supports Gemini CLI signed in with a **Gemini API key** (chosen in the pane with Gemini's own "Use Gemini API Key"). Switchbay still never calls the Gemini API and never sees the key: the spec already strips `GEMINI_API_KEY` and friends from the session environment, and Gemini keeps the key in the profile's own `gemini-credentials.json`. The launch banner now says this, and that free keys have a daily limit that resets at midnight Pacific time.
- **What changed:**
  - `sb_adapters::gemini::screen` recognises three dialogs that only show on screen: folder trust, auth choice, and the daily usage limit (`Usage limit reached for <model>` / `Access resets at <time>`).
  - The daemon scans the screen when new output arrives. While a dialog is open it claims `NeedsYou{permission}`, `NeedsYou{auth}` or `Error{rate_limit}`, ignores title claims, and drops a pending Ready → Done. When the dialog closes, it restates what the title says. This fixes the VT-16 finding where the trust question showed as `Done · title`.
  - The usage limit records a quota row: new `QuotaSource::gemini_screen`, one `daily` window at 100 % with the reset time, status `limit`, and it raises the **Hand off…** offer. The row returns to `unknown` after the reset.
  - Migration `0003_quota_gemini_screen.sql` rebuilds `quota_samples` so its CHECK constraint allows the new source (schema version 3).
  - The UI quota strip labels the source and the `Daily` window.
- **Why the title channel:** these claims come from the screen, not from Gemini's title. But a `heuristic` claim (priority 10) can never beat the title's own `Idle` claim (55), and the title is exactly what is wrong while the dialog is open. So the claim replaces the title's, and its detail starts with `On screen:` so the source stays honest in the UI.
- **Reset time:** Gemini prints only a local time of day, so Switchbay uses the next occurrence of that time (the UTC offset comes from the local wall clock). If no time is shown, it uses the next midnight US Pacific time, when Gemini API per-day quotas reset.
- **Tests:** `gemini_screen_tests` (8: scanner, reset maths, DST), `store_tests::gemini_screen_quota_samples_are_stored`, `c16_gemini_screen` (real daemon with the fake Gemini: trust → Needs you held past the Ready → Done delay, back to Idle, usage limit → Error · rate limit plus the quota row). Each test failed before its change.

## C-13 fix: Claude worktree before trust, and early exits (VT-16 finding, 2026-12-13)
- **Found in VT-16:** `claude --worktree` in a folder Claude has never trusted exits at once with "Error creating worktree: Workspace trust not yet accepted". Switchbay showed only `Exited`.
- **Fix 1 (prevent):** a Claude launch that asks for a **new** worktree in a folder the profile's `.claude.json` does not trust is refused with `-32013 LaunchFailed`: "Claude Code creates a worktree only in a folder it trusts. Start a Claude session in this folder once, accept its trust prompt, then create the worktree." Test: `c13_claude::claude_new_worktree_needs_a_trusted_folder`.
- **Fix 2 (explain):** when any session exits within 15 s of starting (not a retryable or detached exit), the last non-empty screen line (redacted, at most 200 characters) becomes `exit.detail` ("Exited at start: …") and a timeline note, which the fleet card shows. Test: `c13_claude::early_exit_keeps_the_last_screen_line`.

## X-01: Codex re-pinned from 0.174.0 to 0.177.1 (2026-12-13)
- **Why:** VT-16 ran Codex 0.177.1, which the 0.174.0 pin put in TUI-only mode: no inbox Allow/Deny and no quota for Codex.
- **What we did:**
  - Generated the schema with the installed `codex app-server generate-json-schema` and a throwaway `CODEX_HOME`.
  - Copied it into `crates/sb-codex-proto/schema/`.
  - Set `PINNED_VERSION` / `CODEX_PROTO_VERSION` to 0.177.1. The SC-X01 self-check now uses the constant instead of a literal.
  - Updated the fakes and tests to report 0.177.1. The minimum supported Codex version (TUI mode) stays 0.174.0.
- **What changed between the versions (all additive):**
  - New plan types.
  - A spend-control `unit`, and `limit` may be `"unlimited"`, with `remainingPercent` 100 "for compatibility". Switchbay reads only the primary/secondary windows, so this does not show as a full quota.
  - A new `thread/sample/textDelta` notification. It is added to the `initialize` opt-out list with the other delta streams.
  - Number-format annotations dropped in `ServerRequest`.
- **Not changed:** the command-execution and file-change approval schemas are identical. Every flag Switchbay passes still exists (`app-server --listen`, `--ws-auth capability-token`, `--ws-token-sha256`, `app-server proxy --sock`, `--remote`, `--no-daemon`, `-c`).
- **Still to do:** a real-agent pass of Codex in app-server mode (inbox Allow/Deny, quota) before release, per the checklist §4.2.
- Doc examples in 03 and 09 that show `0.174.0` are illustrations and were left as they are.

## X-01 follow-up: Codex "supported" checked the minimum, not the pin (2026-12-13)
- Found while preparing the real-agent pass: after the re-pin, the installed Codex 0.177.1 was listed as `degraded`. `availability()` treated Codex as fully supported only when its version equalled `min` (0.174.0). It now compares with `PINNED_VERSION`. App-server eligibility was already correct, so only the label was wrong. Test: `choices::tests::codex_is_supported_at_the_pin_and_degraded_elsewhere`.

## C-16: Gemini CLI 0.73 ignores the injected system defaults file (VT-16b, 2026-12-13)
- **Measured:** Gemini CLI 0.73.0 prints "Security Warning: Skipping system defaults file '…\\run\\sessions\\<id>\\gemini-system-defaults.json': … is not owned by a trusted administrator or SYSTEM account". Its settings loader (`loadSystemFile`) checks owner and ACLs for both `GEMINI_CLI_SYSTEM_SETTINGS_PATH` and `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`, with no way to opt out. A per-user folder cannot pass that check without admin rights, so Switchbay's Gemini hooks (05 §4.5) do not load on 0.73+.
- **Why there is no workaround:** the only other places Gemini reads hooks from are the user settings (`<GEMINI_CLI_HOME>\\.gemini\\settings.json`, which is the user's real `~/.gemini` for the default profile) and the project's `.gemini/settings.json`. Writing either breaks zero footprint.
- **What Switchbay does:** the existing SC-G02 fallback already applies (hooks `degraded`, status from the window title, OSC 9 and the heuristic; the run showed Idle → Working → Needs you · permission → Done from the title). The reason now names the cause when the warning is on screen, and `handoffLastMessage` drops to `none`, because the AfterAgent hook never fires. Test: `c16_gemini_screen::gemini_skipped_settings_file_is_named_as_the_hooks_reason`.
- **Opt-in fix (2026-12-21):** `scripts\gemini-hooks.ps1 install` puts a copy of the relay and a session-independent defaults file under `%ProgramFiles%\Switchbay` (one UAC prompt), and the daemon points `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` at it while it matches this build (11 §4.6). `C:\ProgramData\gemini-cli` was rejected: its parent allows ordinary users to write, which Gemini's check refuses. The relay answers `{}` when `SWITCHBAY_HOOK_CFG` is empty (Windows PowerShell 5.1 drops an empty argument). Tests: `gemini_machine_hooks_are_used_only_when_they_match_this_build`, `machine_defaults_name_no_session_…`, `gemini_hook_without_a_config_path_answers_empty_json`. **Live check (2026-12-21, Gemini 0.73.0, file installed from a debug build):** Gemini printed no security warning for the Program Files file and still skipped a per-user copy; in a Switchbay session the daemon wrote no per-session defaults file, and the session went from hooks `pending` to `active` with the state coming from the `SessionStart` hook (so `SWITCHBAY_HOOK_CFG` reaches the hook process). The run then stopped at Gemini's own sign-in screen (it had updated itself to 0.74.1), so `AfterAgent` and the handoff last message were not exercised.
- **Full live check (2026-12-21, installed release build, Gemini 0.74.1 with an API key):** a prompt took the session working → done with the state coming from the hooks, and `handoffLastMessage` reported `after_agent_hook` instead of `none`. Gemini's default model returned 503 (high demand) during the run and `gemini-2.5-flash` is closed to new users; `gemini-3-flash-preview` answered, so the check used that model. That is Google's availability, not Switchbay's.
- **Open:** without the install, handoff summaries from Gemini 0.73 need another source (for example the screen), which is a later change.

## C-09 fix: `session.sendText` submit sends Enter apart from the paste (VT-16b, 2026-12-13)
- **Measured:** with `submit: true`, Codex 0.177.1 and Gemini 0.73.0 left the pasted text in their input box. Both took the `\r` that arrived in the same write as `ESC[201~` as part of the paste. A lone Enter sent afterwards submitted it. Handoff summary requests and agy's queued prompt use the same path, so they were affected too.
- **Fix:** 03 §6.11 still sends a bracketed paste. When submitting, the daemon now writes the Enter as its own write, 250 ms after the paste. Unit test: `session::manager::tests::send_text_writes_the_enter_apart_from_the_paste`. Checked on the real CLIs after reinstalling.

## C-15: Codex 0.177 `individualLimit` and the missing Codex quota (VT-16b, 2026-12-13)
- **Measured:** with a ChatGPT (free plan) sign-in, Codex 0.177.1's `/status` showed "Monthly limit: 100% left (resets … 12 Jan)", but Switchbay stored no Codex quota sample.
- **First guess, wrong:** I assumed that limit came in the new `RateLimitSnapshot.individualLimit` field, and added parsing for it. A numeric cap becomes window `<bucket>:individual` ("Monthly limit"); `"unlimited"` is skipped; USD amounts are used when `unit` is `usd`. That parsing follows the 0.177 schema and stays (tests: `codex::quota::tests::codex_individual_limit_becomes_a_window_unless_unlimited`, `app/src/lib/quota/labels.test.ts`). It was not the cause.
- **Checked against the real server:** I started `codex app-server` (stdio) on the throwaway `CODEX_HOME` and sent `account/rateLimits/read`. The monthly limit is `primary` (`windowDurationMins: 43200`, `usedPercent: 0`); `individualLimit` is `null`. Switchbay already parses that shape.
- **Real cause:** the thread subscription failed (SC-X05 fallback), so the rate-limit read, which follows a successful subscription, was never sent. See "C-15 fix: subscribe to a Codex thread after its first turn" below.

## C-15 fix: subscribe to a Codex thread after its first turn (VT-16b, 2026-12-13)
- **Measured:** Codex 0.177.1 answers `thread/resume` for a thread that has no turn yet with `-32600 "no rollout found for thread id …"`. After one turn, the same call answers in 0.02 s; I checked both against the real server, with the throwaway `CODEX_HOME`. Switchbay subscribes when it first sees the thread, tried twice within about 4 s, and gave up. The session then stayed `approvals: alert` (SC-X05 fallback), and no rate-limit read or token update arrived.
- **Fix:** a thread whose subscription fails is subscribed again when its `thread/status/changed` (or `turn/started`) arrives (at most 3 tries, at most 32 threads tracked). Measured with two loopback clients on the real 0.177.1 server: a client that is not subscribed gets `thread/started` and `thread/status/changed` but not `turn/started`, and its `thread/resume` succeeds after the first turn. The first version of this fix waited for `turn/started` and therefore did not work on the real CLI. On success, SC-X05 passes, inbox answering turns on, and the rate-limit read runs. Test: `x02_codex_server::codex_subscribes_again_when_the_first_turn_starts` (the fake app-server's new `SB_TESTKIT_CODEX_ROLLOUT_AFTER_TURN` mode reproduces the 0.177 behaviour).
- **Not changed:** approvals raised during that first turn, before the subscription succeeds, stay in the pane.
- **Noted, not acted on:** the 0.177 schema says "eligible OpenAI sessions default to `auto_review`" (a Codex subagent reviews approvals). Switchbay passes no approval or reviewer settings. In this run Codex still asked the human.
- **Follow-up, same day:** on the real CLI the retry worked (the quota row appeared: `codex:primary`, 0 % of 43 200 min, plan `free`), but approvals went back to `alert`. A second thread with no turn failed its own subscription afterwards, and any failure downgraded the whole session. A failed subscription now reports SC-X05 fallback only while no thread is subscribed. The fake app-server reproduces it by announcing an empty second thread after the first turn.

## C-15: Codex sessions always use a human reviewer (2026-12-13)
- The Codex 0.177 schema says "eligible OpenAI sessions default to `auto_review`", where a Codex subagent decides approvals. Switchbay now passes `-c approvals_reviewer=user` to the TUI and to the app-server, so a person always decides. This is spec-consistent hardening (00-README: approvals need a human) and adds a key to 05 §3.3's argv. Measured on 0.177.1 with a throwaway `CODEX_HOME`: the `-c` key sets `approvalsReviewer` in `thread/start`'s reply. Tests: `codex_tests::codex_tui_argv_goldens_are_cmd_safe`, `codex_app_server::vt09_codex_server_path_and_remote_options_are_scoped`, `c15_codex`.

## C-15/VT-16: one card per Codex prompt in app-server mode (2026-12-13)
- VT-16b found every inbox card for Codex 0.177 paired with an alert-only "permissions" card that closed as `answered_in_pane` a moment later. Measured with a direct app-server probe: Codex raises `thread/status/changed` `waitingOnApproval` just before `item/commandExecution/requestApproval`, and Switchbay turned that status into an alert card first. In Codex app-server mode, Switchbay now holds back an alert from the status, or from `item/permissions/requestApproval` and the other alert-only requests, for 2 s (`CODEX_ALERT_GRACE`). It waits while any card for the run is pending and drops it when the session leaves Needs you. A lone permissions prompt still gets its alert, about 2 s later than before (07 alert-only path). Tests: `it_apr_06_*` (no alert-only twin), `codex_lone_permissions_request_keeps_its_alert_after_the_grace` (fake mode `SB_TESTKIT_CODEX_PERMISSIONS_ONLY`).

## P-02/D-01: the repository lives at `SammySN-car/switchbay`, not `switchbay-app` (2026-12-16)
- DECISIONS.md and docs 13/14 name the GitHub organisation `switchbay-app` as the home (updater endpoints, `gh attestation verify --repo`, security advisories, Scoop bucket). That organisation was never created (GitHub returns 404 for it), and the project went public from the maintainer's account. Every runtime and public reference now says `SammySN-car/switchbay`: the workspace `repository` field, the updater URLs in `app/src-tauri/src/update.rs`, the Claude plugin manifest, `SECURITY.md`, docs 05 and 12, and the release checklist. The updater still accepts only artifacts signed with the committed minisign public key, so the move does not change what an update may contain. The `switchbay-app` text left in DECISIONS.md and docs 13/14 is the original plan; Scoop and winget distribution (D-01) stay unstarted and the README makes no claim about them. If the organisation is created later, move the repository there (GitHub redirects the old URL) and revert this entry.

## P-03: CI runs the workspace tests on GitHub-hosted runners (2026-12-16)
- Hosted Windows runners differ from a developer machine in four ways, each handled in the tests rather than by weakening them. (1) The runner account is the built-in Administrator, which is always elevated, and the daemon refuses to run elevated (04 §preflight). A debug-only `SWITCHBAY_TEST_ALLOW_ELEVATED` environment variable (compiled out of release builds, like `SWITCHBAY_TEST_ELEVATED`) makes the daemon skip that check; the CI test step sets it, and `--test-elevated` still wins so the refusal test passes. (2) Windows prints that account's SID (RID 500) as the SDDL alias `LA`; the ACL tests compare against `sb_ipc::security::sddl_sid_form(sid)`. The ACLs themselves are unchanged. (3) The runner's temp dir is an 8.3 short name (`RUNNER~1`), so the detection and worktree fixtures start from the long form of the temp dir. (4) `it_pty_08` (200 MB sustained throughput, NFR-002) measured 12.6 s on a hosted runner against the 10 s budget set for the reference machine; under `GITHUB_ACTIONS` the limit is 30 s, locally and in the release checklist it stays 10 s.

## P-04: sign-in status per profile (2026-12-20)
- Issue #1 asks the profile screen to show whether each CLI is signed in "only through the CLI's own status command". Added `profile.authStatus` (03 §6.22, 11 §4.4): Claude `auth status` and Codex `login status` are run on an explicit click with the profile's environment; Gemini and Antigravity have no status command and show "Unknown". Checked once on the real CLIs (read-only, with the maintainer's approval): Claude prints JSON with an email and org ids, Codex prints "Logged in using ChatGPT"; only the state and the method label are kept. The Antigravity multi-account limitation is unchanged (05 §4A.9): its docs list no relocation variable, and the undocumented `AGY_ACCOUNT`, `ANTIGRAVITY_CONFIG_REL_DIR` and `acp --gemini-dir` found in the binary are not used. Antigravity accounts (issue #1): measured on agy 1.5.30 that its keyring login is one account per Windows user (a throwaway `USERPROFILE`/`HOME`, `AGY_ACCOUNT`, `ANTIGRAVITY_CONFIG_REL_DIR` and `CLOUDSDK_CONFIG` all left `agy login --status` on the same account), so 05 §4A.9's "default account only" stays true for the personal login. The documented ADC sign-in is per process, though: `AGY_ADC_AUTH=true` makes agy ignore the keyring and read the file named by `GOOGLE_APPLICATION_CREDENTIALS` (verified with a dummy file that agy reads the per-profile path). A profile may now carry `agyAdcFile` (migration 0004, path only, never opened), which launches agy with those two variables; this extends 05 §4A.9 / 11 §4.5 and adds Antigravity to `profile.authStatus` through `agy login --status`. It covers Google Cloud and Gemini Enterprise sign-in, not the personal Google login. The same entry covers the rest of issue #1's UI: a profile filter on the inbox and the handoff board, and a "New in another profile" button in the pane header (09 §3, §5).

## C-15: the nightly Codex schema check reports only breaking drift (2026-12-20)
- The nightly probe (13 §5) compared the latest Codex schema to the committed 0.177.1 snapshot byte for byte, so any release raised an issue. Codex 0.179.0 differed only by additions (22 new definitions for automations, browser and site tools, thread-turn metadata, one new `CodexErrorInfo` value, new optional fields); nothing was removed, and the approval requests, `ServerRequest` and `CommandExecutionRequestApprovalParams` were identical. `scripts/schema-breaking-diff.py` now flags only removed files, definitions, properties or enum values, and properties that became required, and the probe opens an issue only for those (and only one open `agent-drift` issue at a time). The pin stays 0.177.1, the version verified live (VT-16); moving it needs a live approval run on the new version. Two nightly bugs were fixed on the way: the shims live in `node_modules\.bin`, and the step no longer fails on the diff exit code.

## U-10: project context for the chat windows (2026-12-21)

- **What was built:** palette action **Copy project context for chat** (`app/src-tauri/src/chat_bundle.rs`, command `build_chat_bundle`). It reads the git project of the focused session's folder with `git ls-files` / `status` / `diff`, includes tracked text files up to a 60 000-character budget (changed files, then top-level docs, then shallow small files), skips secret-looking names and binaries, redacts with `sb_store::redact::Redactor`, and copies the result to the clipboard with a visible summary.
- **Why not a live connection:** ChatGPT and Claude custom connectors need a server reachable from the internet (a tunnel), are plan-limited, and the community bridges work by injecting into or driving the page. Both break the rule that Switchbay never scripts these pages and keeps files on the machine. A bundle the user pastes keeps the user in control of what leaves the machine.
- **Sizes (added the same day):** the action has small (16 000 characters), standard (60 000) and large (240 000) variants with matching per-file and diff caps. Projects over 300 tracked files get a folder summary instead of a path list, and files under the session's own folder rank ahead of the rest.
- **Limits:** one-way and a snapshot; the chat cannot ask for more files itself (the bundle says to ask by name, and the user can paste more).

## U-09: optional ChatGPT chat window (2026-12-21)

- **What was built:** palette action **Open ChatGPT chat**, a second window of the U-08 kind on `https://chatgpt.com/`. It shares the window-building code (`claude_chat::open_site`) and differs only in its label (`chatgpt-chat`, not in `capabilities/main.json`, so no app access), its own storage folder and its host list: chatgpt.com, openai.com and the Google, Apple and Microsoft sign-in hosts. Navigation and popups are HTTPS-only and allow-listed, with the same tests (look-alike hosts, credentials in the URL and other schemes are refused).
- **Not done on purpose:** reading the page, typing into it, or using its login for Codex. Codex signs in through its own pane (a profile), separately.

## U-08: optional Claude chat window (2026-12-21)
- **Request:** a way to reach the free claude.ai chat from Switchbay. A version where the chat drives the machine would mean automating the consumer website, which Anthropic's terms do not allow and which would break whenever the page changes, so it was not built. Claude Code on a free account is not available (Anthropic offers it on Pro, Max, Ultra and Console billing).
- **What was built:** palette actions **Open Claude chat** (a separate window on `https://claude.ai/new`) and **Copy focused screen for chat** (clipboard). 09 §14.
- **Deviation from 12 §7 rule 8 and AGENTS.md ("no network calls other than the spec's"):** the window is the system web view loading a page the user opened. Switchbay itself makes no request to it. Guards: no capability for the window label (no app commands), a navigation allow-list (HTTPS, Anthropic and the sign-in providers it offers), separate web storage, and no script injection.
- **Not done on purpose:** reading the chat, sending text into it, a bridge that runs commands for it.
- **Live check (2026-12-21, installed build):** the palette action opens the window and it shows claude.ai's sign-in page (Google, Apple and e-mail options). The first build had a synchronous command, which left the page blank (no request to claude.ai at all); `open_claude_chat` is now `async`, because creating a window from a synchronous command runs on the main thread, where the new web view cannot start on Windows. Switchbay did not sign in or interact with the page.
- **Sign-in popup (2026-12-21):** "Continue with Google" opens the provider in a popup, which the window blocked (Claude showed "Google didn't open"). `on_new_window` now allows a popup only when its address passes the same allow-list and denies every other one. Checked live: the user signed in with Google in the window and the chat page loaded (Free plan).
