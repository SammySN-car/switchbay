# 02. Architecture

Related: [01 product](01-product-spec.md) · [03 IPC](03-ipc-protocol.md) · [04 session host](04-session-host.md) · [05 adapters](05-agent-adapters.md) · [06 state machine](06-state-machine.md) · [13 repo](13-repo-build-release.md)

## 1. System context

```mermaid
flowchart LR
  user([Developer])
  sb[Switchbay<br/>UI + daemon]
  claude[Claude Code CLI<br/>claude.exe]
  codex[Codex CLI<br/>codex.cmd → node]
  agy[Antigravity CLI<br/>agy.exe]
  gemini[Gemini CLI<br/>gemini.cmd → node]
  other[Other CLIs<br/>opencode, aider, copilot…]
  git[(git repos and worktrees)]
  gh[GitHub Releases<br/>update check only]
  wn[Windows notifications]
  user -- keyboard, mouse --> sb
  sb -- ConPTY, argv, env, per-session files --> claude & codex & agy & gemini & other
  claude -- http hooks, statusline relay, sessions/pid.json, OSC 7501 --> sb
  codex -- OSC 7501/9, app-server JSON-RPC over WebSocket --> sb
  agy -- title command via relay, OSC 7501 --> sb
  gemini -- command hooks via relay, window title, OSC 9 --> sb
  other -- OSC 7501/9/777 --> sb
  sb -- read-only git commands, handoff files --> git
  sb -- toasts --> wn
  sb -- GET latest.json --> gh
  claude & codex & agy & gemini -- their own network, their own login --> vendors[(Vendor APIs)]
```

Switchbay never talks to vendor APIs. Agents talk to their vendors themselves with their own credentials.

## 2. Containers

```mermaid
flowchart TB
  subgraph UIproc["Switchbay.exe (Tauri 2, per user, 0..n windows, 1 process)"]
    web["WebView2: Svelte 5 + xterm.js 6<br/>(app/src)"]
    tauri["Rust shell (app/src-tauri)<br/>pipe client, toasts, updater, hotkeys"]
    web <-- Tauri commands/events --> tauri
  end
  subgraph D["switchbayd.exe (per user, single instance)"]
    ipc[IPC server<br/>\\.\pipe\switchbay-SID]
    sm[Session manager]
    pty[PTY host<br/>DirectConptyBackend + Job Objects]
    vt[VT mirror + OSC router<br/>+ query responder]
    hk[Hook receivers<br/>127.0.0.1:port per session]
    ad[Agent adapters<br/>claude, codex, agy, gemini, generic]
    st[State engine]
    ap[Approval broker]
    q[Quota service]
    ho[Handoff service]
    inv[Inventory service]
    fp[Footprint service]
    db[(SQLite<br/>switchbay.db)]
  end
  relay["switchbay-hook.exe<br/>(spawned by agents per hook)"]
  ctrl["switchbay-ctrl.exe<br/>(spawned on demand: Ctrl+Break)"]
  con["OpenConsole.exe<br/>(console host per session; inbox conhost fallback)"]
  cas["codex app-server<br/>(one per Codex pane, in the session's server job)"]
  tauri <-- named pipe: JSON-RPC + binary terminal frames --> ipc
  relay -- HTTP POST loopback --> hk
  ad -- WebSocket JSON-RPC via app-server proxy / ws loopback --> cas
  pty -- pseudoconsole pipes --> con
  pty --> vt --> st
  hk --> ad --> st
  st --> ap & q & db
  sm --> pty
```

| Container | Binary | Language | Lifetime | Owns |
|---|---|---|---|---|
| UI | `Switchbay.exe` | Rust (Tauri 2.13) + TypeScript/Svelte 5 + xterm.js 6 | While a window is open (closing the last window exits the process unless "keep in tray" is on) | Nothing durable; view state cached in daemon (`ui_state` table) |
| Daemon | `switchbayd.exe` | Rust (tokio 1.54) | Started by the UI or at login; exits after `daemon.idle_exit_s` with no sessions and no clients | ConPTYs, Job Objects, hook listeners, SQLite, per-session runtime files |
| Hook relay | `switchbay-hook.exe` | Rust (no tokio; blocking `ureq`-free minimal HTTP over `std::net`) | One process per hook/statusline invocation | Nothing |
| Ctrl helper | `switchbay-ctrl.exe` | Rust | Milliseconds; spawned to deliver `CTRL_BREAK_EVENT` / `CTRL_C_EVENT` | Nothing |
| Console host | `OpenConsole.exe` (bundled, MIT) or inbox `conhost.exe` | (Microsoft) | One per session, started by `CreatePseudoConsole` | The pseudoconsole buffer |
| Codex app-server | `codex app-server --listen unix://…` (+ `codex app-server proxy --sock …` for Switchbay's connection) | (vendor) | One per Codex pane in `app_server` mode (`codex.integration = "app_server"`, default), in the session's server job; kept while a thread is still running after the TUI exits | Codex threads for that pane's TUI (`--remote`) |

**Per-session helpers** in the process model are therefore: the agent process tree itself (in its Job Object), short-lived `switchbay-hook.exe` relays spawned by the agent, optional `switchbay-ctrl.exe`, the console host, and for Codex in `app_server` mode that pane's own `codex app-server` (plus its `proxy` child). There is no long-lived Switchbay process per session; the daemon hosts all sessions in one process for low RAM (NFR-002).

## 3. Daemon components

```mermaid
flowchart LR
  subgraph IO[Tokio runtime: io threads]
    pipe[ipc::server]
    hook[hookd::listener × N]
    codexc[adapters::codex::client]
  end
  subgraph PTYT[Dedicated OS threads per session]
    rd[pty reader thread]
    wr[pty writer thread]
  end
  rd -- bytes --> vtp[vt::Pipeline task]
  vtp -- OscEvent, QueryReply --> wr
  vtp -- OutputChunk --> fan[term::Fanout]
  fan --> pipe
  hook -- HookEnvelope --> adr[adapters::*::on_hook]
  codexc -- AppServerMsg --> adr
  vtp -- OscEvent --> adr
  adr -- StateClaim --> eng[state::Engine]
  adr -- ApprovalRequest --> brk[approval::Broker]
  brk <-- oneshot reply --> hook
  eng -- StateChanged --> bus[(events::Bus broadcast)]
  brk --> bus
  bus --> pipe
  bus --> store[store::Writer task]
  store --> sqlite[(SQLite WAL)]
```

| Crate (see [13 §2](13-repo-build-release.md#2-monorepo-layout)) | Component | Responsibility |
|---|---|---|
| `sb-ipc` | ipc::server | Accept pipe clients, authenticate, decode frames, dispatch JSON-RPC, fan out notifications and terminal frames |
| `sb-pty` | pty | ConPTY create/resize/close, process spawn, Job Objects, reader/writer threads |
| `sb-vt` | vt::Pipeline | Single parse point: OSC 7501/9/777/133/0/2 extraction, terminal query answering, `vt100` mirror, scrollback ring |
| `sb-hookd` | hookd | Per-session loopback HTTP listener; validates nonce; parses envelopes; holds blocking requests for approvals |
| `sb-adapters` | adapters | `AgentAdapter` trait; claude/codex/gemini/generic; launch specs; injection file generation; event normalisation |
| `sb-state` | state::Engine | Pure state machine with source priority ([06](06-state-machine.md)) |
| `sb-daemon` | approval::Broker, quota, handoff, inventory, footprint, session manager, store writer | Orchestrates services; owns lifecycle |
| `sb-store` | store | SQLite schema, migrations, queries (rusqlite 0.43, bundled) |
| `sb-protocol` | — | IPC types shared by daemon, UI shell and tests; generates TS types |
| `sb-config` | — | `config.toml` load/validate/write |

## 4. Process model details

### 4.1 Daemon

- One instance per Windows user per session (logon). Single-instance enforced by (a) a named mutex `Local\Switchbay.Daemon.<SID>` taken at startup and (b) creating the first pipe instance with `FILE_FLAG_FIRST_PIPE_INSTANCE`. If either fails, the new process exits with code 3 (`AlreadyRunning`).
- Runs as the user, no elevation. If launched elevated, it MUST refuse to start (exit code 4) because hooks and the pipe would cross integrity levels.
- Started with `CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB` (breakaway ignored if not permitted) so it outlives the UI.
- Executable location: `<data>\bin\<version>\switchbayd.exe` (versioned copy, see §5.4).
- Writes `<run>\daemon.json` (ACL: user only) with `{ "pid", "version", "protocolVersion", "pipe", "token", "startedAt" }`.

### 4.2 UI

- `Switchbay.exe` is a normal Tauri 2 app installed per user (NSIS `currentUser`). Single instance via `tauri-plugin-single-instance` 2.5.5: a second launch focuses the existing window and forwards CLI args (e.g. `Switchbay.exe --focus ses_…` from a toast click).
- It contains no session logic. All state comes from the daemon via `daemon.subscribe` notifications.
- Multiple windows are supported (detach a pane into its own window); all windows share one pipe connection in the Rust shell.

### 4.3 Hook relay

`switchbay-hook.exe <agent> <event-or-mode> --cfg <path>`; reads stdin JSON; POSTs to the session's receiver; prints the response body to stdout; exit 0. Full contract in [05 §2.6](05-agent-adapters.md#26-hook-relay-contract-switchbay-hookexe).

## 5. Lifecycle

### 5.1 First run

1. Installer puts `Switchbay.exe`, `switchbayd.exe`, `switchbay-hook.exe`, `switchbay-ctrl.exe`, `conpty.dll`, `OpenConsole.exe` in `%LOCALAPPDATA%\Programs\Switchbay\` (NSIS default for per-user Tauri).
2. On first UI start: create `<data>` tree ([10 §6](10-data-model.md#6-file-locations)); copy the four Rust binaries + `conpty.dll` + `OpenConsole.exe` into `<data>\bin\<version>\` (verify SHA-256 against a manifest embedded in the UI binary); write default `config.toml` if absent; start the daemon from the versioned dir.
3. UI shows the onboarding card: detected agents and versions, the zero-footprint statement, and "Take a footprint baseline now" (recommended).

### 5.2 Daemon start (autostart)

- **On demand (default):** the UI tries to connect to `\\.\pipe\switchbay-<SID>`. If absent (`ERROR_FILE_NOT_FOUND`), it starts `<data>\bin\<version>\switchbayd.exe --started-by ui` and retries for 3 s with backoff 50, 100, 200, 400 … ms.
- **At login (opt-in):** `daemon.start_at_login = true` writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\SwitchbayDaemon = "<data>\bin\<version>\switchbayd.exe --started-by login"`. This is Switchbay's own registry value, not agent config. Default **false**.
- Startup order inside the daemon: load config → open SQLite (run migrations) → mark sessions whose `state != Exited` from a previous daemon instance as `Exited{reason: daemon_lost}` and set `resumable = true` where an agent session ID exists → create pipe → write `daemon.json` → detect agents (async) → ready.

### 5.3 Shutdown

- Idle exit: no live sessions AND no connected clients for `daemon.idle_exit_s` (default 300 s) → exit 0.
- `daemon.shutdown` IPC: if live sessions exist and `force=false` → error `-32015 SessionsLive`. With `force=true`: send Ctrl+C to each session, wait `session.graceful_stop_ms` (default 3000), then close ConPTYs and Job Objects.
- Logoff/shutdown: handle `CTRL_LOGOFF_EVENT`/`CTRL_SHUTDOWN_EVENT` (and `WM_QUERYENDSESSION` via a hidden message-only window): flush SQLite, mark live sessions `Exited{reason: os_shutdown}` with `resumable=true`.

### 5.4 Upgrade without killing sessions

Problem: the installer cannot replace a running `switchbayd.exe`, and ConPTY handles cannot move between processes.

Design:

1. The daemon always runs from `<data>\bin\<daemonVersion>\`, never from the install dir. The installer only replaces files in `%LOCALAPPDATA%\Programs\Switchbay\`, which no daemon locks.
2. Tauri updater (NSIS, passive mode) updates and restarts only the UI.
3. New UI starts, copies its bundled binaries into `<data>\bin\<newVersion>\`, connects to the running (old) daemon and calls `daemon.hello`.
4. Compatibility: the UI supports daemon protocol majors `[current, current-1]` ([03 §9](03-ipc-protocol.md#9-versioning)). If compatible, it uses the old daemon and shows "Daemon update pending (N live sessions)". New sessions still run on the old daemon.
5. When the old daemon has zero live sessions, the UI calls `daemon.shutdown{reason:"upgrade"}` and starts the new daemon. If the user clicks **Restart daemon now**, the UI shows the list of live sessions, and on confirm: each session is gracefully stopped, then marked resumable; the new daemon starts; the UI offers **Resume all** (native resume, FR-108).
6. Old `<data>\bin\<v>\` dirs are deleted by the daemon at startup when no process is running from them (check via `QueryFullProcessImageNameW` over a process snapshot) and they are not the current version. Keep at most 3.
7. Running sessions keep referencing the old `switchbay-hook.exe` path inside their per-session plugin files; that is why old bin dirs stay until no daemon uses them.

### 5.5 Session lifecycle

```mermaid
sequenceDiagram
  participant UI
  participant D as Daemon
  participant A as Adapter
  participant P as PTY host
  participant Ag as Agent process
  UI->>D: session.launch {agent, cwd, profile, worktree, prompt}
  D->>A: build_launch(spec) → LaunchPlan (argv, env, files)
  A-->>D: LaunchPlan
  D->>D: write <ses> files (plugin dir, settings, hook cfg), start hook receiver
  D->>P: spawn(argv, env, cwd, size) in Job Object
  P->>Ag: CreateProcessW via ConPTY
  D-->>UI: result {sessionId, runId}; notification session.created
  Ag-->>P: output bytes (incl. OSC 7501 ? query)
  P->>D: vt pipeline answers query, mirrors screen
  Ag->>D: hook SessionStart (via relay) → state Idle
  UI->>D: term.attach {sessionId}
  D-->>UI: snapshot + live frames
  Ag-->>D: process exit (code)
  D->>D: state Exited; close ConPTY; job close; footprint auto-check
  D-->>UI: session.exited
```

## 6. Threading and async model

- **Tokio multi-thread runtime**, worker threads = `min(4, num_cpus)`. All networking (pipe, hook HTTP, Codex client) runs here.
- **PTY I/O uses dedicated OS threads**, two per session (reader: blocking `ReadFile` on the ConPTY output pipe in 64 KiB chunks; writer: drains an `std::sync::mpsc` channel into `WriteFile`). Reason: ConPTY pipes are synchronous anonymous pipes; blocking reads on tokio workers would starve the runtime. Reader threads forward chunks into a bounded `tokio::sync::mpsc` (capacity 256 chunks) to the session's `vt::Pipeline` task. When full, the reader blocks (backpressure to the agent, which is correct terminal behaviour).
- **One `vt::Pipeline` task per session** processes bytes strictly in order: (1) query responder (writes replies to the writer channel before processing later bytes, guaranteeing OSC 7501 `?` reply precedes DA1 reply), (2) OSC extraction → `OscEvent`s to the adapter, (3) `vt100::Parser::process`, (4) append to raw ring, (5) fan out `OutputChunk{seq, bytes}` to attached clients.
- **State engine** is a single task owning all session state (actor). It receives `StateClaim`s via an mpsc and emits `StateChanged` on a `tokio::sync::broadcast` bus (capacity 4096). Rationale: deterministic ordering, easy golden tests.
- **Store writer** is a single task batching inserts every 50 ms or 200 rows inside one transaction, using `spawn_blocking` for the rusqlite calls. Reads for IPC queries use a separate read-only connection pool (r2d2-free: a `Mutex<Vec<Connection>>` of 2 connections).
- **Approval broker** keeps `HashMap<ApprovalId, oneshot::Sender<Decision>>`. Hook HTTP handlers await the oneshot with a timeout.
- **Child processes** for inventory, git and version probes run via `tokio::process::Command` with `CREATE_NO_WINDOW`, a timeout (default 20 s), and kill-on-drop.
- **Panics:** `panic = "abort"` is NOT used; each task is wrapped so a panic in one session's pipeline marks that session `Error{reason: internal}` and is logged; the daemon continues. A panic in the state engine or IPC server is fatal (process exits code 70) so the UI can surface it.

## 7. Data flows per event type

### 7.1 Terminal output

`Agent → ConPTY → reader thread → vt::Pipeline (answer queries; extract OSC; mirror; ring) → term::Fanout → pipe frame 0x10 TERM_OUTPUT → UI Rust shell → Tauri event (Uint8Array) → xterm.js write()`.

UI-side coalescing: the shell batches frames per session per animation frame (≤ 16 ms) before emitting to the webview.

### 7.2 Keystrokes and paste

`xterm.js onData/onBinary → Tauri command term_input → pipe frame 0x11 TERM_INPUT → daemon writer channel → WriteFile`. Ctrl+C arrives as byte `0x03` from xterm.js and is written as-is ([04 §6](04-session-host.md#6-ctrlc-and-ctrlbreak)). Paste goes through xterm.js `paste()`, which wraps in bracketed-paste markers when the app enabled mode 2004.

### 7.3 Claude hook (non-blocking event, e.g. `Stop`)

`claude.exe → HTTP POST http://127.0.0.1:<port>/v1/<nonce>/claude/Stop (JSON body) → hookd validates → adapters::claude::on_hook → (StateClaim{Done, source: hook}, TimelineEvent{stop, last_assistant_message_len}, HandoffContext update) → engine → bus → UI notification session.stateChanged; store writer`. HTTP response: `200` with empty body within 5 ms.

### 7.4 Claude `PermissionRequest` (blocking)

`claude.exe → POST …/claude/PermissionRequest → adapter creates ApprovalRequest → broker registers apr_ and oneshot → bus approval.created → UI inbox → user clicks → approval.respond IPC → broker resolves oneshot → hookd responds 200 with decision JSON`. Timeout path: broker timer fires → respond `200` empty body → native dialog. See [07](07-approval-inbox.md).

### 7.5 Claude statusline (quota)

`claude.exe runs statusLine command → switchbay-hook.exe claude statusline --cfg … → POST …/claude/statusline (body = statusline JSON) → quota service updates (agent, profile) → bus quota.updated → relay then runs the user's chained statusline command with the same stdin and prints its stdout` ([11 §2](11-quota-inventory-profiles.md#2-claude-statusline-relay-and-chaining)).

### 7.6 Gemini hook

`gemini (node) → PowerShell (pwsh -NoProfile -Command or powershell -NoProfile -NonInteractive -Command) "& '<relay>' gemini <Event> --cfg '<ses>\hook.json'" → relay POST …/gemini/<Event> → adapter → claims/timeline → relay prints "{}"`. In parallel, Gemini's OSC 0 window title → `vt::Pipeline` → `adapter.on_title` → `StateClaim{source: title}`.

### 7.6a Antigravity CLI title command

`agy.exe (on each state change) → cmd /c <relay> agy title --cfg <ses>\hook.json (stdin = state JSON) → relay deletes "email", POST …/agy/title (fire-and-forget) → adapter → StateClaim{source: status_cmd} + quota + conversation id → relay runs the user's own title command (if any) with the original stdin and prints its first line`.

### 7.7 Codex app-server (`app_server` mode)

`daemon adapters::codex::client (tokio-tungstenite) ⇄ codex app-server proxy --sock (stdio bytes) ⇄ unix socket ⇄ codex app-server` (WebSocket text frames, one JSON-RPC message each): notifications `thread/status/changed`, `turn/*`, `item/*`, `thread/tokenUsage/updated`, `account/rateLimits/updated` → claims/timeline/quota; server requests `item/commandExecution/requestApproval` / `item/fileChange/requestApproval` → broker → response (first answer wins; `serverRequest/resolved` closes both UIs). The TUI in the pane is the other client of the same app-server (`--remote`).

### 7.8 OSC status

`vt::Pipeline` emits `OscEvent::ProgramStatus{state, kind, id, app, msg}` / `OscEvent::Notify{title, body, kind: osc9|osc777}` / `OscEvent::Bell` → adapter maps → `StateClaim{source: osc7501|osc9|osc777|bell}`.

### 7.9 Process exit

`pty waiter (WaitForSingleObject on process handle, on a blocking thread) → ExitStatus → engine StateClaim{Exited, source: process} (overrides all) → close ConPTY (ClosePseudoConsole) → close Job handle → stop hook receiver after 2 s grace (late SessionEnd hooks) → footprint auto-check`.

### 7.10 Inventory, git, quota polls

Timers and watchers inside the daemon: git status per visible session (5 s, FR-208); `ReadDirectoryChangesW` on Claude's `<CONFIG>\sessions\` (250 ms debounce) and, only when SC-C06 disabled that, `claude agents --json` reconciliation (15 s, only while Claude sessions are live and no hook event in the last 15 s; [05 §2.4](05-agent-adapters.md#24-status-sources-and-mapping)); inventory on demand only.

## 8. Failure modes and recovery

| ID | Failure | Detection | Behaviour | Recovery |
|---|---|---|---|---|
| F-01 | UI cannot connect, daemon absent | Pipe `ERROR_FILE_NOT_FOUND` | UI starts daemon | Retry 3 s; then show "Daemon failed to start" with log path |
| F-02 | Pipe exists but token rejected | `-32001` | UI re-reads `daemon.json` once | If still rejected: show "Another Switchbay instance (different version or user) owns the pipe" |
| F-03 | Pipe server is not ours (squatting) | Server PID image path not under `<data>\bin\` or owner SID ≠ user | UI refuses to send the token | Shows security warning ([12 §3.1](12-security-privacy.md#31-named-pipe)) |
| F-04 | Daemon crash | Pipe EOF, PID gone | UI shows banner, restarts daemon | FR-108 resume offer |
| F-05 | Agent not found at launch | Resolution fails | `-32012 AgentNotFound` | UI offers "Set path…" |
| F-06 | Agent version below adapter minimum | Version probe | Launch allowed with warning; capabilities degraded per matrix ([05](05-agent-adapters.md)) | — |
| F-07 | Hook receiver port bind fails | `bind` error | Retry with another random port (5 attempts) | Else session launches with hooks disabled; state sources degrade to OSC; chip shows "hooks unavailable" |
| F-08 | Claude policy blocks our http hook (`allowedHttpHookUrls`, sandbox) or all non-managed hooks (`allowManagedHooksOnly`), or sideload flags are disabled | Pre-launch policy read (SC-C01, SC-C03) and arrival check SC-C02 | Command transport / `--settings`-only mode chosen automatically; mark capability `hooks=degraded` or `blocked` | If all hooks blocked: `sessions/<pid>.json` + OSC only |
| F-09 | Hook relay cannot reach daemon | Connect refused | Relay prints agent-neutral output (`{}` or chained statusline) and exits 0 | Never blocks the agent |
| F-10 | Approval reply after Claude timed out the hook | Broker sees closed connection | Card marked "expired" | — |
| F-11 | ConPTY input write failure | `WriteFile` error on the input pipe | Session `Error{reason: pty_write}`; input disabled | Offer restart via resume |
| F-12 | SQLite locked/corrupt | rusqlite error | Daemon keeps running in memory; banner | On startup: integrity_check; if corrupt, rename to `switchbay.db.corrupt-<ts>` and recreate |
| F-13 | Disk full | write error | Stop timeline writes; keep sessions | Banner |
| F-14 | A pane's Codex app-server dies | Server-job child exit / WebSocket close | That session's pending Codex approvals become "answer in pane"; the TUI (connected via `--remote`) shows Codex's own error and exits | Offer resume (new server + TUI `resume <threadId>`); reconnect attempts per SC-X09 when only the WebSocket dropped |
| F-19 | Bundled console host missing or tampered | Manifest check SC-H01 / SC-H08 | Inbox conhost used for new sessions; capability text shows the fallback | Re-copy payload from the install dir once |
| F-15 | Output flood | ring/channel full | Backpressure via blocked reader thread; UI coalesces | — |
| F-16 | Clock jump | Monotonic clock for timers | All timeouts use `tokio::time::Instant` | — |
| F-17 | Two UI versions connect | `daemon.hello` version | Older UI with incompatible protocol is refused with `-32002` | Ask user to update |
| F-18 | Elevated agent requested | — | Not supported; Switchbay never elevates | — |
