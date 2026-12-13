# 15. Risks, open questions, resolved unknowns and ADRs

Related: [14 §2 verification tests](14-implementation-plan.md#2-verification-and-regression-tests) · [16 runtime self-checks](16-runtime-self-checks.md) · [DECISIONS D8](../DECISIONS.md)

Evidence notes live in [`research_notes/Unknowns resolution/`](../research_notes/Unknowns%20resolution/) (`codex.md`, `gemini.md`, `claude-code-notes.md`, `windows-conpty.md`, `antigravity.md`, `signing-and-terms.md`), and the measurement harnesses in `spikes/` (ported into CI as VT-xx tests, [14 §2](14-implementation-plan.md#2-verification-and-regression-tests)).

## 1. Risks

| ID | Risk | Likelihood | Impact | Mitigation | Owner/Trigger |
|---|---|---|---|---|---|
| R-01 | Codex app-server is experimental; methods or semantics change between releases | High | Medium | Pin 0.174.0 types, generate per release, nightly drift probe (VT-17); unpinned versions run in `tui` mode (SC-X01); every attach step has a self-check and falls back to `tui` (ADR-021) | nightly-agents issue |
| R-02 | Second-client approvals stop working in a later Codex release | Low | Medium | Routing/apply self-checks SC-X06/SC-X07 switch to alert-only automatically; fake app-server IT VT-09 | VT-09, SC-X06 |
| R-03 | A console host drops or reorders OSC/queries | Low | High | OpenConsole primary with passthrough (ADR-019), inbox fallback with measured behaviour; VT-01/VT-02 run on every PR | VT-02 failure → keep previous pin |
| R-04 | npm shim launching fragile (quoting, Ctrl+C, orphans) | Low | High | node-direct default, validated cmd-mode fallback, Job Objects with suspended start (ADR-020); VT-04/VT-05 | VT-04 |
| R-05 | Claude changes hook semantics (e.g. PermissionRequest with native dialog) | Medium | High | Version matrix, `compat()` gating, fixtures per release (VT-08), sequential-safe hold, empty-200 fallback keeps native dialog, SC-C04/SC-C05 | release checklist |
| R-06 | Agents add their own dashboards (Claude agent view, Herdr, Microsoft) | High | Medium | Edges: cross-agent, zero footprint, honest Unknown, Windows-first, free (D8) | — |
| R-07 | Vendor terms change and restrict wrapping | Low | High | Policy rules [12 §7](12-security-privacy.md#7-vendor-terms-policy-normative): only the user's own CLI with documented flags, no credential access, human approvals; re-review on each terms update | terms change |
| R-08 | Gemini per-session injection via `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` changes or is removed | Medium | Low | Adapter is maintenance-only (ADR-023); title + OSC 9 status work without hooks (SC-G02/SC-G03) | nightly probe |
| R-09 | Hook latency (PowerShell per Gemini hook, ~0.3 s measured) degrades agent UX | Low | Low | Only six low-frequency events by default; tool hooks opt-in with warning | VT-13 |
| R-10 | Same-user malware drives the pipe or reads scrollback | Low | High | Documented residual risk; gesture checks; future DPAPI token (12 T6) | — |
| R-11 | WebView2 memory with many terminals | Medium | Medium | Max 8 live xterms; thumbnails; detach after 30 s | NFR-003 |
| R-12 | Unsigned binaries trigger SmartScreen; adoption friction | High (until SignPath) | Medium | SHA256SUMS + build attestations + README text; SignPath application after v0.2 (ADR-025); winget/Scoop distribution | v0.2 release |
| R-13 | Daemon crash kills all sessions (by design) | Low | High | Native resume restore flow; crash-free target; fuzzing | NFR-014 |
| R-14 | Claude's undocumented `sessions/<pid>.json` changes | Medium | Low | Strict validation SC-C06 → `claude agents --json` polling; hooks stay primary | SC-C06 |
| R-15 | Statusline chaining differs from Claude's runner | Low | Low | Parent-shell replication (SC-C10); fallback minimal line | SC-C10 |
| R-16 | Redaction misses secrets in stored approvals | Medium | Medium | Store minimal data; patterns + user patterns; clear history | — |
| R-17 | Users expect auto-approve/orchestration; scope creep | High | Low | D7 out-of-scope list in README; ADRs | — |
| R-18 | Google ends Gemini CLI for API-key/Code Assist users too | Medium | Low | agy is the default Google agent; the Gemini adapter is maintenance-only and removable without affecting others (ADR-023) | Google deprecation notice |
| R-19 | agy (closed source) changes undocumented behaviour (title command, `--settings` merge, OSC 7501) | Medium | Medium | Self-checks SC-A01…SC-A09 with automatic fallbacks; nightly help probe | SC-A02 failures |
| R-20 | OpenConsole package stops shipping, or a pinned version regresses | Low | Medium | Inbox fallback (SC-H01); VT-02 pin rule | VT-02 |

## 2. Open questions (product defaults; none blocks implementation)

| ID | Question | Default (implemented as written) |
|---|---|---|
| Q-01 | Should Codex `tui` sessions share Codex's background daemon? | **Resolved:** never; `tui` mode always passes `--no-daemon` (ADR-022) |
| Q-02 | Should `Done` toasts be on by default (noise vs value)? | On (`notifications.on_done = true`) |
| Q-03 | Keep closed sessions' scrollback opt-in or offer per-session "keep"? | Global opt-in only |
| Q-04 | Offer handoff on `task_done` by default? | Off |
| Q-05 | Detach-pane-to-window in v0.1 or later? | v0.3 |
| Q-06 | Support Windows 10 22H2 officially? | Best effort (WebView2 bootstrapper); Windows 11 is the target |
| Q-07 | ws:// fallback for the Codex app-server | **Resolved:** ws loopback with capability token is the automatic fallback after the unix socket (SC-X02/SC-X03) |

## 3. Resolved unknowns

Every item that the first spec marked for verification has a verdict. *Partial → resolved by design* means the research proved part of it and the design is correct under both outcomes of the rest, guarded by the runtime self-check in the last column ([16](16-runtime-self-checks.md)). Rows keep their old `U-xx` IDs so earlier references stay traceable.

| ID | Question | Verdict | Evidence | Binding decision | Runtime self-check & fallback |
|---|---|---|---|---|---|
| U-01 | Does a second app-server client receive `item/*/requestApproval` for a TUI-driven thread, and is its answer applied? | Confirmed (one server per pane, Switchbay subscribed via `thread/resume`) | [codex.md U-01](../research_notes/Unknowns%20resolution/codex.md#u-01-can-a-second-app-server-client-receive-and-answer-approvals-for-a-thread-the-tui-is-driving) | [05 §3.5](05-agent-adapters.md#35-app-server-client), [07 §4](07-approval-inbox.md#4-codex-flow) | SC-X05, SC-X06, SC-X07 → alert-only |
| U-02 | Does the Codex TUI close its dialog when another client answers? | Confirmed (`serverRequest/resolved` dismisses it silently) | [codex.md U-02](../research_notes/Unknowns%20resolution/codex.md#u-02-s-22-what-does-the-tui-do-when-another-client-answers) | [07 §4](07-approval-inbox.md#4-codex-flow) | SC-X08 → hint "press Esc there" |
| U-03 | Does `unix://` work on Windows (`--listen`, `--remote`, `proxy --sock`)? | Confirmed | [codex.md U-03](../research_notes/Unknowns%20resolution/codex.md#u-03-s-16-unix-on-windows-ws-loopback-details) | [05 §3.5 B](05-agent-adapters.md#35-app-server-client) | SC-X02 → ws loopback (SC-X03) → `tui` |
| U-04 | Does `GEMINI_CLI_HOME` isolate login per pane? | Partial → resolved by design (OAuth file isolated; keychain items need `GEMINI_FORCE_FILE_STORAGE`; env auth stripped) | [gemini.md §1](../research_notes/Unknowns%20resolution/gemini.md#1-u-04-gemini_cli_home) | [05 §4.3](05-agent-adapters.md#43-launch-argv-templates), [11 §4](11-quota-inventory-profiles.md#4-per-pane-profiles) | SC-G06 → "env-based" label |
| U-05 | Do `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` hooks fire interactively on Windows and CONCAT with user hooks? | Confirmed for trusted folders with `hooksConfig.enabled` | [gemini.md §2](../research_notes/Unknowns%20resolution/gemini.md#2-u-05-system-defaults-injection-precedence-hook-merge-enablement) | [05 §4.2](05-agent-adapters.md#42-injection-mechanism-no---settings-flag) | SC-G01, SC-G02 → title + OSC 9 |
| U-06 | Do Gemini `Notification(ToolPermission)` and `AfterAgent` fire interactively? | Confirmed (`AfterAgent` not on cancel; no hook can allow) | [gemini.md §3](../research_notes/Unknowns%20resolution/gemini.md#3-u-06--s-21-hook-events-payloads-decision-power) | [05 §4.4](05-agent-adapters.md#44-hooks-and-status-mapping), [05 §4.6](05-agent-adapters.md#46-approval-channel) | SC-G02; title rules cover cancel |
| U-07 | Do Gemini OSC 9 bodies distinguish permission vs completion? | Confirmed (exact strings) | [gemini.md §4](../research_notes/Unknowns%20resolution/gemini.md#4-u-07--s-12-osc-9--osc-777-notifications) | [05 §4.4.2](05-agent-adapters.md#442-osc-9-rules-normative) | SC-G04 (OSC 9 never required) |
| U-08 | Does Gemini `--worktree` work with injected `experimental.worktrees`? | Partial → resolved by design (works unless a higher layer sets it false) | [gemini.md §5](../research_notes/Unknowns%20resolution/gemini.md#5-u-08--s-18---worktree) | [05 §4.3](05-agent-adapters.md#43-launch-argv-templates) | SC-G05 → Mode B (Switchbay `git worktree add`) |
| U-09 | Do npm `.cmd` shims launch correctly in ConPTY; Ctrl+C; no orphans? | Confirmed (node-direct and validated cmd mode byte-exact) | [windows-conpty.md S-02](../research_notes/Unknowns%20resolution/windows-conpty.md#s-02--u-09-npm-cmd-shims-inside-conpty) | [04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch) | SC-H04 → cmd mode |
| U-10 | Do OSC 7501/9/777 and terminal queries pass through ConPTY unaltered and in order? | Partial → resolved by design (output OSC passes; inbox answers or swallows several queries and drops input OSC) | [windows-conpty.md S-01](../research_notes/Unknowns%20resolution/windows-conpty.md#s-01--u-10-osc-passthrough-and-terminal-queries-through-conpty) | [04 §1](04-session-host.md#1-dependencies-pinned), [04 §8](04-session-host.md#8-terminal-query-answering) | SC-H01, SC-H02, SC-H03; VT-01, VT-02 |
| U-11 | Does Claude show its native dialog while a `PermissionRequest` http hook is pending? | Partial → resolved by design (sequential-safe hold ≤ 20 s, released on pane focus) | [claude-code-notes.md U-11](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-11-s-05-permissionrequest-http-hook-vs-the-native-dialog) | [07 §3.5](07-approval-inbox.md#35-hold-policy-and-timeouts) | SC-C04 → longer hold only when proven concurrent |
| U-12 | Does Claude accept `updatedPermissions` with `destination: "session"`? | Confirmed | [claude-code-notes.md U-12](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-12-updatedpermissions-shape-and-destinations) | [07 §3.4](07-approval-inbox.md#34-allow-for-session) | SC-C05 → hide "Allow for session" |
| U-13 | Does Claude emit OSC 7501 in our ConPTY? | Partial → resolved by design (only after a handshake reply reaches it: OpenConsole passthrough yes, inbox no) | [claude-code-notes.md U-13](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-13-s-06-osc-7501--osc-9--777--title) | [04 §8.2](04-session-host.md#82-osc-7501-handshake), [05 §2.4](05-agent-adapters.md#24-status-sources-and-mapping) | SC-H03 → hooks + `sessions/<pid>.json` |
| U-14 | Does `claude agents --json` list ConPTY sessions with matching pid/sessionId? | Confirmed; plus `<CONFIG>\sessions\<pid>.json` registry | [claude-code-notes.md U-14](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-14-s-07-claude-agents---json) | [05 §2.4](05-agent-adapters.md#24-status-sources-and-mapping) | SC-C06, SC-C07 |
| U-15 | Does the relay run the user's statusline like Claude's own runner? | Partial → resolved by design (replicate the parent shell argv) | [claude-code-notes.md U-15](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-15-s-08-statusline-on-windows) | [11 §2](11-quota-inventory-profiles.md#2-claude-statusline-relay-and-chaining) | SC-C09, SC-C10 |
| U-16 | Does per-launch injection leave no trace in agent config dirs? | Confirmed (`--plugin-dir` loads in place; `--settings` never written) with a documented ignore list | [claude-code-notes.md U-16](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-16-s-09---plugin-dir----settings-footprint-and-merge) | [11 §6](11-quota-inventory-profiles.md#6-zero-footprint-self-check) | SC-R01, SC-A04; VT-12 |
| U-17 | Does Codex print a parseable session id on exit in TUI mode? | Confirmed (exit banner + rollout file name + first line) | [codex.md U-17](../research_notes/Unknowns%20resolution/codex.md#u-17-s-10-session-id-without-app-server) | [04 §13](04-session-host.md#13-resuming-via-the-agents-native-resume), [05 §3.8](05-agent-adapters.md#38-inventory-commands) | SC-X10 |
| U-18 | Does `AttachConsole` + `GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT)` work against ConPTY processes? | Confirmed (helper with a real handler, group 0) | [windows-conpty.md S-11](../research_notes/Unknowns%20resolution/windows-conpty.md#s-11--u-18-ctrlbreak--ctrlc-into-a-conpty-hosted-process-from-a-helper) | [04 §6](04-session-host.md#6-ctrlc-and-ctrlbreak) | SC-H06; VT-06 |
| U-19 | Does Claude hold all hooks until workspace trust is accepted? | Confirmed | [claude-code-notes.md U-19](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-19-s-13-hooks-and-workspace-trust) | [05 §2.3](05-agent-adapters.md#23-hook-transport-choice), [06 §5](06-state-machine.md#5-transition-table) | SC-C08 → alert-only trust card |
| U-20 | Does Codex emit OSC 7501 and OSC 9 through ConPTY? | Partial → resolved by design (OSC 7501 always; OSC 9 only with `notification_condition=always`) | [codex.md U-20](../research_notes/Unknowns%20resolution/codex.md#u-20-s-14-osc-7501--osc-9--osc-777) | [05 §3.3](05-agent-adapters.md#33-launch-argv-templates), [05 §3.4](05-agent-adapters.md#34-status-mapping) | SC-X11 |
| U-21 | Will SignPath Foundation accept the project? | Partial → resolved by design (not before v0.2; ship unsigned with checksums and attestations until then) | [signing-and-terms.md §1](../research_notes/Unknowns%20resolution/signing-and-terms.md#1-u-21--s-15-authenticode-signing) | [13 §9](13-repo-build-release.md#9-signing), ADR-025 | VT-14 release gate (signing step skipped when no certificate) |
| U-22 | Is portable-pty 0.9.0 safe (write failures, post-spawn job race)? | Refuted (race measured; no suspended start; no raw command line) | [windows-conpty.md S-17](../research_notes/Unknowns%20resolution/windows-conpty.md#s-17--u-22-job-assignment-race-and-portable-pty) | [04 §1.2](04-session-host.md#12-spawn-sequence-normative), ADR-018 | VT-03 |
| U-23 | Where does Codex `--worktree` put worktrees, and on which branch? | Confirmed (`<CODEX_HOME>\worktrees\<4hex>\<repo>`, detached HEAD) | [codex.md U-23](../research_notes/Unknowns%20resolution/codex.md#u-23-s-19---worktree-location-and-naming) | [05 §3.3](05-agent-adapters.md#33-launch-argv-templates), [11 §5](11-quota-inventory-profiles.md#5-worktrees) | SC-X13 |
| U-24 | Do vendor terms allow hosting the CLIs in a third-party terminal and CI help probes? | Confirmed with conditions (policy rules) | [signing-and-terms.md §2](../research_notes/Unknowns%20resolution/signing-and-terms.md#2-u-24--s-20-vendor-terms) | [12 §7](12-security-privacy.md#7-vendor-terms-policy-normative), [01 §3](01-product-spec.md#5-non-functional-requirements) | VT-15 (denylist static test), VT-17 rules |
| U-25 | Can xterm.js 6 replies be fully suppressed? | Confirmed (`suppressReplies()`) | [windows-conpty.md S-23](../research_notes/Unknowns%20resolution/windows-conpty.md#s-23--u-25-suppressing-xtermjs-6-replies) | [03 §8.5](03-ipc-protocol.md#85-who-answers-terminal-queries) | VT-07 |
| U-26 | Are Claude credentials isolated per `CLAUDE_CONFIG_DIR` on Windows? | Partial → resolved by design (file per dir when the file store is used; credential env stripped for profiles) | [claude-code-notes.md U-26](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-26-credentials-on-windows) | [04 §4](04-session-host.md#4-environment-construction), [11 §4](11-quota-inventory-profiles.md#4-per-pane-profiles) | SC-C12 (existence only) |
| U-27 | PowerShell start cost per Gemini hook | Confirmed: ~0.3 s warm, 2.8 s cold | [gemini.md §7](../research_notes/Unknowns%20resolution/gemini.md#7-u-27-hook-relay-cost) | [05 §4.4](05-agent-adapters.md#44-hooks-and-status-mapping) | VT-13 |
| U-28 | Does `gemini mcp list` connect to servers? | Confirmed (spawns/connects each, sequentially) | [gemini.md §8](../research_notes/Unknowns%20resolution/gemini.md#8-u-28-gemini-mcp-list) | [05 §4.8](05-agent-adapters.md#48-inventory-commands) | explicit click only |
| U-29 | Which bytes insert a newline for Shift+Enter? | Confirmed: Claude LF, Codex ESC CR | [claude-code-notes.md U-29](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-29-claude-part-newline-key), [codex.md U-29](../research_notes/Unknowns%20resolution/codex.md#u-29-codex-part-newline-insertion-what-should-shiftenter-send) | [04 §7](04-session-host.md#7-keyboard-ime-and-paste) | SC-C11, SC-X12 |
| U-30 | Generic preset commands and flags | Confirmed: names only, no flags; exclude VS Code copilot stub | [windows-conpty.md U-30](../research_notes/Unknowns%20resolution/windows-conpty.md#u-30-generic-preset-commands) | [05 §5](05-agent-adapters.md#5-generic-adapter) | SC-P01 |
| U-31 | Can Antigravity CLI be hosted with status, resume and quota, and can approvals be answered? | Partial → resolved by design (settings-only injection, title relay; approvals alert-only) | [antigravity.md §A](../research_notes/Unknowns%20resolution/antigravity.md#a-verdicts-with-evidence), [§B](../research_notes/Unknowns%20resolution/antigravity.md#b-paste-ready-spec-section) | [05 §4A](05-agent-adapters.md#4a-antigravity-cli-adapter-agy) | SC-A01 … SC-A09 |

## 4. Architecture decision records

Format: context → decision → consequences. Status: **Accepted** (2026-12-08) unless noted; ADR-018 … ADR-026 accepted 2026-12-09.

**ADR-001 Separate Rust daemon.** Context: sessions must survive UI close/crash/update (FR-111). Decision: `switchbayd.exe` owns ConPTYs, hooks, state, store; Tauri UI is a client. Consequences: IPC protocol needed (03); daemon crash still kills sessions (ADR-014).

**ADR-002 Tauri 2 + Svelte 5 + xterm.js.** Context: D4 stack; small installer, WebView2 on Windows 11. Decision: Tauri 2.13, Svelte 5, xterm.js 6 with WebGL. Consequences: WebView2 memory limits live terminals (R-11); e2e via tauri-driver.

**ADR-003 rusqlite, not sqlx.** Context: single local writer, no async DB needed. Decision: rusqlite 0.43 bundled + rusqlite_migration. Consequences: blocking calls on a dedicated writer task/thread.

**ADR-004 Named pipe with JSON-RPC + binary frames.** Context: local only, per-user ACL, high-throughput terminal data. Decision: one pipe, length-prefixed frames, JSON-RPC 2.0 for control, binary frames for terminal streams. Consequences: custom codec; no HTTP server for the UI.

**ADR-005 Per-launch injection only.** Context: zero-footprint guarantee (D7, M10). Decision: `--plugin-dir`, `--settings`, `-c`, per-session env/defaults files; never write agent configs. Consequences: re-pass on resume; cannot use features that need persistent trust (Codex hooks, ADR-010).

**ADR-006 Provenance and honest Unknown.** Context: competitors show false states. Decision: every state carries its source; heuristics labelled; `Unknown` when nothing is trustworthy. Consequences: more UI detail; golden vectors define behaviour.

**ADR-007 vt100 mirror and daemon as sole query responder.** Context: multiple UIs/thumbnails, reattach, ordering of OSC 7501 `?` before DA1. Decision: daemon parses all output once, answers the queries that reach it, UI suppresses replies (`suppressReplies()`, VT-07). Consequences: daemon must know theme colours.

**ADR-008 portable-pty with own-backend fallback.** **Superseded by ADR-018.**

**ADR-009 Codex tiers, tui-only default.** **Superseded by ADR-021 and ADR-022.**

**ADR-010 No Codex hooks in MVP.** Context: Codex hooks require a trusted hash persisted under `~/.codex` (or the forbidden bypass flag), and a `PermissionRequest` hook blocks the TUI's own dialog until it returns. Decision: do not inject Codex hooks; do not use `notify`. Consequences: status from OSC and app-server; approvals via the app-server (ADR-021).

**ADR-011 Gemini ACP deferred to v0.6+.** Context: ACP mode replaces the native TUI with a client-rendered chat, which conflicts with D7 ("no chat UI") and the native-pane principle. Decision: Gemini approvals are alert-only in the MVP; ACP structured mode is evaluated in v0.6+ together with "ACP for more agents" (D5 later list) and agy ACP (ADR-024). Consequences: Gemini "answer from inbox" missing in MVP; documented in the capability table and in DECISIONS D5 M4.

**ADR-012 Gemini injection via system-defaults path.** Context: no `--settings` flag in Gemini 0.55.1. Decision: per-session `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` file (merged with admin system defaults), never the system-settings override. Consequences: user settings still win for scalar keys; hooks only in trusted folders (SC-G02).

**ADR-013 Claude http hooks + relay fallback.** Context: per-event process spawn costs; SessionStart needs command hooks; managed URL allowlists; sandbox. Decision: http hooks to `http://127.0.0.1` for all events except SessionStart (exec-form relay); automatic command-transport fallback (SC-C01/SC-C02); hooks in `--settings` when sideload is disabled (SC-C03). Consequences: per-run loopback listener; generated plugin per session.

**ADR-014 Daemon crash kills sessions.** Context: Job Objects with KILL_ON_JOB_CLOSE guarantee no orphans; orphaned agents would be unmanageable. Decision: accept; recover via native resume. Consequences: daemon reliability is critical (fuzzing, tests).

**ADR-015 Versioned bin dir upgrades.** Context: UI updates must not kill sessions; Windows locks running executables. Decision: daemon runs from `<data>\bin\<version>\`; UI supports protocol MAJOR and MAJOR-1; daemon restarts only when idle or by user choice. Consequences: payload copy + manifest verification; ≤ 3 versions kept, never one referenced by a live session.

**ADR-016 Apache-2.0 (was MIT), no telemetry.** Context: D3. Decision: Apache-2.0 license (changed from MIT by the maintainer on 2026-12-13); no telemetry/analytics; manual diagnostics only; update check the only network use. Consequences: no usage data; rely on issues.

**ADR-017 npm shims via cmd.exe with strict quoting.** **Superseded by ADR-020.**

**ADR-018 DirectConptyBackend is the only PTY backend** (supersedes ADR-008). Context: portable-pty 0.9.0 has no `CREATE_SUSPENDED` (measured: up to 50/50 grandchildren escape the job), no Job support, no raw command line (cmd-shim injection), hard-coded `INHERIT_CURSOR` (startup hang). Decision: own ≈ 500-line backend on `windows` 0.101 with the exact sequence of [04 §1.2](04-session-host.md#12-spawn-sequence-normative); no backend trait. Consequences: more `unsafe` code, covered by IT-PTY tests on both hosts.

**ADR-019 Bundled OpenConsole is the primary console host.** Context: the inbox conhost answers or swallows many queries and drops every OSC written to input, so Claude's OSC 7501 handshake can never complete. Decision: ship `conpty.dll` + `OpenConsole.exe` from Microsoft.Windows.Console.ConPTY (MIT, pinned in 13), created with `PSEUDOCONSOLE_PASSTHROUGH_MODE`; inbox conhost is the automatic fallback (SC-H01/SC-H02); OSC 7501 is active only after a valid root record (SC-H03); no env-var signalling. Passthrough is verified by CI regression test VT-02, and a failing new version keeps the previous pin. Consequences: ~1.5 MB more payload; two hosts in CI.

**ADR-020 node-direct launch for npm shims** (supersedes ADR-017). Context: cmd.exe quoting cannot carry `"` or `%`; npm cmd-shims have two fixed templates. Decision: parse recognised npm shims and launch `node.exe <script>` (or the target `.exe`) directly; cmd mode with banned characters is the fallback for other shims ([04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch)). Consequences: the session PID is the agent; prompts are unrestricted in node-direct mode; adapters still keep args cmd-safe.

**ADR-021 Codex: one app-server per pane, approvals answerable** (supersedes ADR-009). Context: source trace proves second-client approvals and TUI dismissal. Decision: Switchbay owns `codex app-server --listen unix://<private path>` per pane, the pane runs `codex --remote`, Switchbay attaches over WebSocket (tokio-tungstenite via `app-server proxy`), answers only command and file-change approvals; ws loopback with capability token, then plain TUI, as automatic fallbacks. Consequences: Codex approvals, quota and last message in the MVP (DECISIONS M4); `--add-dir`/`-p` sessions use `tui` mode; Switchbay-created worktrees for Codex.

**ADR-022 No `shared_daemon` mode; `tui` always `--no-daemon`.** Context: Codex's auto-started shared daemon runs outside Switchbay's Job Object and env, outlives panes, and mixes profiles. Decision: drop the mode; pass `--no-daemon` in every plain-TUI launch. Consequences: each `tui` pane has its own embedded server.

**ADR-023 Gemini CLI repositioned; Antigravity CLI is the default Google agent.** Context: Google stopped serving Gemini CLI to personal accounts on 2026-06-18 and directs users to Antigravity CLI. Decision: rename the Gemini adapter "Gemini CLI (API key / Code Assist Standard & Enterprise)", maintenance-only; add the `agy` adapter ([05 §4A](05-agent-adapters.md#4a-antigravity-cli-adapter-agy)) and make it the default in presets and handoff targets. Consequences: five adapters; Gemini consumer-login banner (SC-G07).

**ADR-024 Antigravity CLI approvals alert-only; ACP later.** Context: no agy hook fires on, or can answer, the native prompt; `agy acp` would replace the native pane. Decision: alert-only with Jump to pane; status via an injected `title` command (`status_cmd`, priority 60) and OSC 7501; no profiles, no worktree option; ACP evaluated in v0.6+. Consequences: no inbox answers for agy in the MVP.

**ADR-025 Release signing path.** Context: SignPath Foundation needs an established project; paid certificates conflict with "free". Decision: ship unsigned with SHA256SUMS, GitHub build attestations and the Tauri updater signature until accepted; apply to SignPath after v0.2 (≥ 2 releases, ≥ 2 independent mentions) and meet its rules (GitHub-hosted runners, no cache in release, signing policy page, MFA, roles); paid fallbacks (Microsoft Artifact Signing, Certum Open Source) only if SignPath declines. Release order: build exes → sign → `tauri bundle --no-binary-patching` → sign installers → updater `.sig` + SHA256SUMS ([13 §9](13-repo-build-release.md#9-signing)). Consequences: SmartScreen warning text in README until signed.

**ADR-026 Vendor-terms policy is normative.** Context: Switchbay hosts third-party CLIs under their own terms. Decision: the rules in [12 §7](12-security-privacy.md#7-vendor-terms-policy-normative) are requirements (NFR-021 … NFR-027) enforced by tests (VT-15, VT-17). Consequences: no credential-file access, no account rotation, no auto-approval, no vendor names in product naming.
