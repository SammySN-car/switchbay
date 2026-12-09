# Codex unknowns resolution (codex-cli 0.174.0)

Scope: U-01, U-02 (S-22), U-03 (S-16), U-17 (S-10), U-20 (S-14), U-23 (S-19), U-29 (Codex part), plus `notify` and Codex hooks.
All findings below come from reading the source and from offline `--help` and schema-generator output. No interactive Codex session was started, no login was performed, and `~/.codex` was not touched.

## 0. Evidence base

| Item | Value |
|---|---|
| Installed binary | `codex --version` → `codex-cli 0.174.0` (global npm `@openai/codex`) |
| Source | `openai/codex`, tag `rust-v0.174.0`, peeled commit `2d42293d1d32079068f1e4ed8aa70fdbf146ec01` (tag object `1aa9d8b4…`). Shallow sparse clone (`codex-rs/`, `docs/`) at `C:\Users\samar\AppData\Local\Temp\claude\s\941811401693\scratchpad\codex-src` |
| Help captures | `…\scratchpad\help\*.txt` (`codex --help`, `codex app-server --help`, `proxy`, `daemon`, `generate-*`, `resume`) |
| Schema output | `codex app-server generate-json-schema --out …\scratchpad\schema` (stable, 39 files), `--experimental --out …\scratchpad\schema-exp`, `codex app-server generate-ts --experimental --out …\scratchpad\ts`. The generators ran with `CODEX_HOME=…\scratchpad\fakehome`, so the user's home was not touched. |
| Stable surface (0.174.0, non-experimental) | 110 client methods, 87 server notifications, 10 server requests: `account/chatgptAuthTokens/refresh, applyPatchApproval, attestation/generate, execCommandApproval, item/commandExecution/requestApproval, item/fileChange/requestApproval, item/permissions/requestApproval, item/tool/call, item/tool/requestUserInput, mcpServer/elicitation/request` |

All file paths below are relative to `codex-src/codex-rs/` at that commit.

---

## U-01: Can a second app-server client receive and answer approvals for a thread the TUI is driving?

### Verdict: CONFIRMED, with three conditions

The second client must (1) connect to the same app-server process, (2) subscribe to the thread with `thread/resume {threadId}`, and (3) not be the only thing the approval targets for `kind:"humanCommand"`. Server requests are not broadcast to every connection. They go to the thread's subscribed connections, and the first response wins.

### Routing trace

1. **Per-event target list = the thread's subscribers.** For each core event, the thread listener builds a `ThreadScopedOutgoingMessageSender` from `thread_state_manager.subscribed_connection_ids(conversation_id)`: `app-server/src/request_processors/thread_lifecycle.rs:588-594`. `subscribed_connection_ids` returns `thread_entry.subscriptions.keys()`: `app-server/src/thread_state.rs:596-603`.
2. **Approval requests use that sender.** `EventMsg::ExecApprovalRequest` → `outgoing.send_request(ServerRequestPayload::CommandExecutionRequestApproval(params))`: `app-server/src/bespoke_event_handling.rs:687-799` (send at 778-782). `EventMsg::ApplyPatchApprovalRequest` → `FileChangeRequestApproval`: same file, 657-686. `ThreadScopedOutgoingMessageSender::send_request` calls `send_request_to_connections(Some(self.connection_ids), …, Some(thread_id))`: `app-server/src/outgoing_message.rs:241-252`.
3. **Fan-out.** `send_request_to_connections` (`outgoing_message.rs:497-632`) allocates one integer request id, registers one callback, and sends the same request to every target connection with `OutgoingEnvelope::ToConnection` (lines 592-616). Only `connection_ids == None` broadcasts (lines 593-598). The thread path always passes `Some(subscribers)`.
4. **Human-only gate.** If `requires_human_approval(&request)` is true, the targets are filtered to connections in `human_approval_connections` (lines 526-540). If none remain, the request is not sent at all. `requires_human_approval` is true only for `CommandExecutionRequestApproval` with `kind == HumanCommand` (lines 1195-1198). A connection joins that set only when `initialize` has `capabilities.experimentalApi && capabilities.requiredHumanApproval` (`app-server/src/request_processors/initialize_processor.rs:143-147`). The TUI always connects with `required_human_approval: true, experimental_api: true` (`tui/src/lib.rs:457-470`).
5. **Any target may answer, and the first answer wins.** `notify_client_response` → `take_connection_callback` (`outgoing_message.rs:706-733`, `800-829`) does `callbacks.remove_entry(id)`. It rejects a connection only for humanCommand (not eligible or not a recipient) or for user-verification ownership. A later answer finds no callback; the server logs `could not find callback` and sends nothing back to that client (lines 727-731).
6. **The answer is applied.** `on_command_execution_request_approval_response` / `on_file_change_request_approval_response` await the oneshot, call `resolve_server_request_on_thread_listener`, then submit `Op::ExecApproval` / `Op::PatchApproval` to core (`bespoke_event_handling.rs:1975-2015` and following).
7. **Every subscriber is told.** `resolve_pending_server_request` builds a scoped sender from the current subscribers and calls `resolve_server_request`, which emits `serverRequest/resolved {threadId, requestId}` (`thread_lifecycle.rs:1433-1447`; `outgoing_message.rs:290-299`).
8. **How a second connection subscribes.** `thread/resume` on a thread that is already running (`app-server/src/request_processors/thread_processor.rs:4809-…`, "rejoin semantics" comment at 4943) ends in `try_add_connection_to_thread(conversation_id, connection_id)` (`thread_lifecycle.rs:1253-1263`). Overrides that differ from the running config are ignored with a warning; the thread is not rebuilt (thread_processor.rs 4890-4950). Pending requests for that thread are then **replayed** to the new subscriber (`thread_lifecycle.rs:1369-1378`; `outgoing_message.rs:634-704`).
9. **Global notifications.** `thread/started` (`thread_processor.rs:1827-1830`) and `thread/status/changed` (`app-server/src/thread_status.rs:246`) go through `OutgoingMessageSender::send_server_notification`, which uses an empty target list, and an empty list means **broadcast** (`outgoing_message.rs:990-1003`, `1045-1055`). An unsubscribed client therefore sees thread creation and status (`waitingOnApproval`), but no `item/*`, `turn/*` or approval requests.
10. **Experimental fields.** A connection with `experimentalApi:false` still receives the approval request, with experimental fields (`additionalPermissions`, `availableDecisions`) removed (`app-server/src/transport.rs:200-210`). Experimental notifications are dropped (`transport.rs:117-120`).

### Which processes can host the shared app-server

| Option | Works? | Evidence | Decision |
|---|---|---|---|
| Embedded (TUI default when no daemon) | No second client possible: in-process server, no listener | `tui/src/lib.rs:1079-1124` (`AppServerTarget::Embedded`) | `tui` mode only |
| Codex shared daemon (`$CODEX_HOME/app-server-control/app-server-control.sock`) | Technically yes (same server code). But the TUI **auto-starts** the daemon (`Feature::DaemonAutoStart` stable/default-on, `features/src/lib.rs:1237-1241`; `tui/src/startup_orchestration.rs:602-606`). The daemon runs outside Switchbay's Job Object and environment and outlives the pane. It is disabled for elevated Windows sessions (`startup_orchestration.rs:43-51`). | | **Rejected** |
| **Switchbay-owned `codex app-server --listen …` + TUI `--remote …`** | Yes. The TUI is just another subscriber. | Above trace | **Chosen (`app_server` mode)** |

### DESIGN DECISION (U-01)

**A. Topology: one app-server per Codex pane, owned by Switchbay.**

1. Create the session runtime directory `%LOCALAPPDATA%\Switchbay\cx\` with a normal `create_dir_all`. **Do not** create the per-session leaf. Socket path: `%LOCALAPPDATA%\Switchbay\cx\<8 lowercase hex>\s.sock`. Codex creates the leaf itself with a protected user-only DACL (`uds/src/windows_security.rs:24-90`). If the path is longer than 100 bytes UTF-8, use the ws fallback (U-03).
2. Spawn (inside the session's Job Object, cwd = session cwd, env = session env incl. `CODEX_HOME`):
   `codex app-server --listen unix://<sock> [-c <each user -c except tui.*>] [--enable/--disable …]`
   Readiness: every 100 ms for up to 15 s, attempt the transport handshake (B below). On timeout, or if the process exits, use the fallback (U-03 ws).
3. Launch the TUI in the pane:
   `codex --remote unix://<sock> -C <absolute session cwd> <N-overrides> [-m …] [-a …] [-s …] [resume <id>] [<prompt>]`
   - `-C` is **mandatory**. In Remote mode the TUI sends a thread `cwd` only from `-C` (`tui/src/startup_orchestration.rs:404-407`, `app_server_session.rs:3157-3159`). Without it, the thread uses the server's cwd and the TUI may ask for a cwd.
   - **Never** pass `--no-daemon`, `--add-dir` or `--worktree` with `--remote`. Codex rejects all three (`startup_orchestration.rs:33-41`, `56-61`, `299-305`). If the user's extraArgs contain `--add-dir`, start that session in `tui` mode and show the notice "Codex --add-dir is not supported with app-server attach". For `--worktree`, see U-23.
4. **Attach Switchbay** only after the TUI's app-server connection exists. Trigger: the first OSC 7501 **root** record from the pane (`ESC]7501;state=…:app=codex` with no `:id=`; it is emitted only by `ChatWidget`, which is created after the TUI connects). If no such record arrives within 15 s of spawn, attach anyway. This keeps the TUI's `clientInfo.name` as the process-global originator (`set_default_originator` is first-wins, `login/src/auth/default_client.rs:85-98`; initialize_processor.rs:129,168-185).

**B. Transport: WebSocket text frames, never newline-delimited JSON.**
The UDS listener performs a WebSocket upgrade (`app-server-transport/src/transport/unix_socket.rs:182-238`, `accept_hdr_async_with_config`). `codex app-server proxy` copies raw bytes only (`cli/src/app_server_proxy.rs:14-48`).
**This corrects 05 §3.5**, which says the proxy carries "newline-delimited JSON-RPC". It does not.
Switchbay spawns `codex app-server proxy --sock <sock>` (in the Job Object) and runs a `tokio-tungstenite` **client** over the child's stdin/stdout. The handshake URL is `ws://localhost/rpc`, which is what Codex's own client uses (`app-server-remote-client/src/remote.rs:72`). Send no `Origin` header. Each JSON-RPC message is one Text frame. The envelope has no `jsonrpc` field (schema `JSONRPCRequest` requires only `id`, `method`).

**C. Handshake and subscription (exact messages).**
```json
→ {"id":1,"method":"initialize","params":{"clientInfo":{"name":"switchbay","title":"Switchbay","version":"0.1.0"},
   "capabilities":{"experimentalApi":false,"requestAttestation":false,
   "optOutNotificationMethods":["item/agentMessage/delta","item/commandExecution/outputDelta","item/fileChange/outputDelta",
     "item/plan/delta","item/reasoning/summaryTextDelta","item/reasoning/textDelta","command/exec/outputDelta",
     "process/outputDelta","thread/realtime/item/transcript/delta","thread/realtime/outputAudio/delta","thread/realtime/transcript/delta"]}}}
← {"id":1,"result":{"userAgent":"…","codexHome":"C:\\…","platformFamily":"windows","platformOs":"windows"}}
→ {"method":"initialized"}
→ {"id":2,"method":"thread/loaded/list","params":{}}
← {"id":2,"result":{"data":["<threadId>",…],"nextCursor":null}}
→ {"id":3,"method":"thread/resume","params":{"threadId":"<threadId>","excludeTurns":true}}
← {"id":3,"result":{"thread":{"id":"<threadId>","cwd":"C:\\repo","path":"…rollout-….jsonl","status":{"type":"active","activeFlags":[]},…},"cwd":"C:\\repo",…}}
```
(`InitializeCapabilities.requestAttestation`/`experimentalApi` are `#[serde(default)]`, `app-server-protocol/src/protocol/v1.rs:46-73`. `thread/resume` with only `threadId` + `excludeTurns:true` = pure rejoin, no history payload, no paginated-history deprecation notice.)
- Subscribe to every id from `thread/loaded/list`. After that, on each broadcast `{"method":"thread/started","params":{"thread":{"id":…}}}` send `thread/resume` for the new id. This covers threads the TUI creates later (`/new`, resume, fork).
- Map thread → session by `thread.cwd` == session cwd (case-insensitive, normalised). With one server per pane, all threads belong to the pane anyway.

**D. Approvals (only these two methods are answered).**
```json
← {"id":0,"method":"item/commandExecution/requestApproval","params":{"kind":"command","threadId":"…","turnId":"…","itemId":"call_…",
    "startedAtMs":1765300000000,"environmentId":null,"reason":"…","command":"New-Item foo.txt","cwd":"C:\\repo","commandActions":[…]}}
→ {"id":0,"result":{"decision":"accept"}}          // or "acceptForSession" | "decline" | "cancel"
← {"method":"serverRequest/resolved","params":{"threadId":"…","requestId":0}}
← {"id":5,"method":"item/fileChange/requestApproval","params":{"threadId":"…","turnId":"…","itemId":"…","startedAtMs":…,"reason":null,"grantRoot":null}}
→ {"id":5,"result":{"decision":"accept"}}          // FileChangeApprovalDecision: accept|acceptForSession|decline|cancel
```
- The request `id` is an integer chosen by the server (`outgoing_message.rs:493-495`). Echo it back exactly.
- `kind:"writeStdin"`: offer Allow once (`accept`), Deny (`decline`) and Cancel turn (`cancel`) only. `kind:"humanCommand"` never reaches Switchbay because it does not request `requiredHumanApproval`. That is intended: these requests stay TUI-only.
- **Never respond** to `item/permissions/requestApproval`, `item/tool/requestUserInput`, `mcpServer/elicitation/request`, `item/tool/call`, `account/chatgptAuthTokens/refresh`, `attestation/generate`, `applyPatchApproval`, `execCommandApproval`. Show the first three alert-only. Ignore the others silently. The TUI answers them.
- Never send `acceptWithExecpolicyAmendment` or `applyNetworkPolicyAmendment`.

**E. Runtime self-checks and automatic fallback** (per session; failures are recorded in the version capability cache keyed by `codex --version`):

| Check | Failure → action |
|---|---|
| A2 readiness or B handshake fails, or `initialize` errors | Kill the server and relaunch the pane in `tui` mode (alert-only). Codex is never left without a server. |
| `initialize.result.platformOs != "windows"` or `codexHome` ≠ profile `CODEX_HOME` | Same as above. |
| `codex --version` ≠ `0.174.0` and `codex.allow_unpinned_app_server = false` | Do not try app_server mode. Use `tui`. |
| `thread/resume` returns an error | Retry once after 1 s. If it fails again, run the session alert-only (status still comes from `thread/status/changed`). |
| **Routing probe:** `thread/status/changed` contains `waitingOnApproval` for a subscribed thread, but no `item/commandExecution/requestApproval` / `item/fileChange/requestApproval` / `item/permissions/requestApproval` for that thread arrives within 3 s | Mark `approvalRouting=broken` for this Codex version and make cards alert-only from then on. Leave status and quota attached. |
| **Apply probe:** after Switchbay responds, no `serverRequest/resolved` with the same `requestId` arrives within 5 s | Card shows "sent – unconfirmed". After 2 occurrences in a session, mark `approvalRouting=broken` (as above). |
| WebSocket closes unexpectedly | Reconnect every 2 s for up to 30 s (`initialize` → `thread/loaded/list` → `thread/resume`, which replays pending requests). If that fails, alert-only. |

**F. Lifecycle.** When the TUI exits in Remote mode, it prints "Disconnected from this task. Any running work continues." (`tui/src/app/exit_summary.rs:119-131`), and the thread **keeps running in the server**.
- If the last `thread/status/changed` is `active`, keep the server alive. Show the session as **Detached – running** with two buttons:
  - **Reattach**: relaunch the TUI with `--remote … -C … resume <threadId>`.
  - **Stop**: send `turn/interrupt {threadId, turnId}`, then kill the Job.
- If the status is idle or notLoaded, send `thread/unsubscribe`, then terminate the server after 5 s.

**G. `tui` mode (fallback and default until enabled):** always add `--no-daemon`. Otherwise Codex 0.174 auto-starts or reuses the shared daemon (`DaemonAutoStart` default-on). That breaks Job-Object kill, env isolation and pane-scoped lifetime. (`daemon_startup.rs:62-87`: `--no-daemon` is an exclusion. Switchbay's `-c tui.*` overrides would also force embedded mode via `config_exclusion`, but the explicit flag is what we rely on.)
**Drop the `shared_daemon` mode from 05 §3.2.**

---

## U-02 (S-22): What does the TUI do when another client answers?

### Verdict: CONFIRMED. The TUI dialog closes silently.

- When Switchbay's answer wins, the server emits `serverRequest/resolved` to **all** subscribers, the TUI included (U-01 trace, step 7).
- TUI handler: `tui/src/app/app_server_events.rs:406-434`. It removes the request from buffered events and agent-overview queues, calls `pending_app_server_requests.resolve_notification(threadId, requestId)`, then `chat_widget.dismiss_app_server_request(…)`.
- The overlay drops the matching queued or current request and moves to the next one (`tui/src/bottom_pane/approval_overlay.rs:228-243`).
- Test `resolved_request_dismisses_overlay_without_emitting_abort` (approval_overlay.rs:1612-1640) asserts that the overlay closes **and no approval op is emitted**.
- The TUI's OSC 7501 then stops reporting `blocked:kind=permission`, because the blocked state comes from the bottom pane (`chatwidget/status_surfaces.rs:303-317`).
- The command then shows as running in the transcript (normal `item/started`). No "approved elsewhere" line is printed.
- Reverse race: if the TUI answers first, Switchbay receives `serverRequest/resolved` for a request it is showing. A late Switchbay answer is silently dropped by the server (`outgoing_message.rs:727-731`).

### DESIGN DECISION (U-02)

- On `serverRequest/resolved`:
  - If Switchbay's answer for that `requestId` was sent, the card goes to `decided`.
  - Otherwise it goes to `answered_in_pane`.
  - Either way, release the lock and clear `NeedsYou{permission}` once `thread/status/changed` no longer has `waitingOnApproval`.
- No "answer appears after refresh" note is needed.
- Self-check: after Switchbay answers, the pane must report OSC 7501 ≠ `blocked:kind=permission` (or `thread/status/changed` without `waitingOnApproval`) within 3 s. If not, log `tui_dialog_not_dismissed` and show the hint "Codex still shows a prompt in the pane — press Esc there". Approvals are not disabled for this.

---

## U-03 (S-16): `unix://` on Windows; ws loopback details

### Verdict: CONFIRMED. `unix://` is supported on Windows for `--listen`, `--remote` and `proxy --sock`.

- Not `cfg(unix)`-gated.
  - `codex-uds` has a Windows backend built on the `uds_windows` crate (AF_UNIX): `uds/Cargo.toml` target `cfg(windows)` deps; `uds/src/lib.rs:200-240` (bind/accept/connect).
  - Listener bind on Windows: `prepare_private_socket_directory(parent)` + `validate_private_socket_path` (`app-server-transport/src/transport/unix_socket.rs:114-121`).
- The parent directory must be **newly created by Codex**, or already have owner = current user, a protected DACL, and exactly one ACE `(A;OICI;FA;;;<user SID>)` (`uds/src/windows_security.rs:24-90`; `uds/src/windows_socket_validation.rs:47-55, 110-140`). Otherwise the error is "socket directory is not private to the current user".
- `--listen unix://` with an empty path means `$CODEX_HOME/app-server-control/app-server-control.sock`. With `unix://PATH`, the path is made absolute against cwd (`app-server-transport/src/transport/mod.rs:56-73, 128-153`). The same rule applies to `--remote` (`app-server-client/src/remote_addr.rs:39-49`).
- A unix listener takes `$CODEX_HOME/app-server-control/app-server-startup.lock` during startup only (`app-server/src/lib.rs:675-682`, dropped at 895). Concurrent starts in one CODEX_HOME are serialised, not blocked.
- The wire protocol over UDS is a WebSocket upgrade (see U-01 B).
- Explicit `--remote unix://` performs **no** elevated-peer check (`SocketPeerPolicy::ExplicitEndpoint`, `app-server-remote-client/src/remote.rs:804-834`). Only the implicit default-daemon probe does (`tui/src/lib.rs:474-510`).
- The AF_UNIX `sun_path` limit is 108 bytes (Windows SDK `UNIX_PATH_MAX`). This is a platform fact, not Codex code.

**ws:// semantics (fallback):**
- `--listen ws://IP:PORT` (`transport/mod.rs:159-164`). An unauthenticated **non-loopback** listener is flagged (`websocket-auth/src/lib.rs:279-284`). Requests carrying an `Origin` header are rejected (`app-server-transport/src/transport/websocket.rs:99-107,184`).
- Auth flags (`websocket-auth/src/lib.rs:156-235`):
  - `--ws-auth capability-token` needs exactly one of `--ws-token-file <abs path>` or `--ws-token-sha256 <64 hex>`.
  - The server compares SHA-256(bearer) in constant time (lines 288-304).
  - The header is `Authorization: Bearer <token>` (lines 383-399).
- `--remote-auth-token-env <VAR>` (`app-server-client/src/remote_addr.rs:79-131`):
  - Requires `--remote`.
  - Allowed only for `wss://`, or `ws://` to `localhost`, an IPv4 loopback or an IPv6 loopback (`remote.rs:126-134`). Using it with `unix://` is an error.
  - The value is read from the env var and trimmed. An unset or empty variable is an error.
  - The value is sent as `Authorization: Bearer <value>` (`remote.rs:768-776`).
  - `ws://` remote addresses must include an explicit port and path `/` (`remote_addr.rs:57-66`).

### DESIGN DECISION (U-03)

1. **Primary:** `unix://` as in U-01 (sock path as above, leaf directory not pre-created, path ≤ 100 bytes).
2. **Self-check:** run the readiness handshake (U-01 A2/B). If the server exits with a message containing `socket`, `AF_UNIX`, `not private` or `AddrInUse`, or the handshake fails for 15 s, go to step 3 automatically for this session. Record `unixSocket=broken` for this Codex version + OS build and use ws first on later launches.
3. **Fallback ws loopback (exact):**
   - Generate a 32-byte random token. Use its lowercase hex as `T` and its lowercase SHA-256 hex as `H`.
   - Pick a port: bind `127.0.0.1:0`, read the port `P`, close the socket.
   - Server: `codex app-server --listen ws://127.0.0.1:P --ws-auth capability-token --ws-token-sha256 H`. If the bind fails, retry with a new port up to 3 times.
   - TUI: env `SWITCHBAY_CODEX_WS_TOKEN=T`, argv `--remote ws://127.0.0.1:P --remote-auth-token-env SWITCHBAY_CODEX_WS_TOKEN -C <cwd> …`. The token lives only in the TUI's environment. Agent commands run inside the server process, not the TUI, so they never inherit it.
   - Switchbay: WebSocket client to `ws://127.0.0.1:P/` with header `Authorization: Bearer T`, no `Origin`.
   - Never log `T`. `H` may appear in the process list.
4. If ws also fails, use `tui` mode (alert-only).

---

## U-17 (S-10): Session id without app-server

### Verdict: CONFIRMED. Exact exit text, plus two disk sources.

Exit summary (`tui/src/app/exit_summary.rs:110-180`; snapshot tests `cli/src/main.rs:3930-4000`). It is printed with `println!` after the terminal is restored (alt screen left), so it lands in the PTY stream:

- **Embedded / `--no-daemon` (Switchbay `tui` mode)**, rollout file exists and is non-empty (`tui/src/app.rs:545-560`):
  ```
  Token usage: total=… input=… output=…          (only if non-zero)
  To continue this session, run:
    codex resume 123e4567-e89b-12d3-a456-426614174000
  Or run codex resume and select <name>.          (only if the thread has a name)
  ```
  With colour, the command is wrapped as `ESC[36m…ESC[39m`.
- No resumable rollout: `Session ID: <uuid>`.
- **Remote / daemon mode** (Switchbay `app_server` mode):
  ```
  Disconnected from this task. Any running work continues.   (or "...Work may still be running." / "...The current turn was stopped.")
  To reconnect, run:
    codex --remote unix://C:\…\s.sock resume <uuid>
  Stop the current turn: run codex --remote … agents, select this task, and press <key>.
  ```

Disk sources:
- **Rollout files.** Path: `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-YYYY-MM-DDThh-mm-ss-<threadUuid>.jsonl` (local time) (`rollout/src/recorder.rs:1668-1690`; `rollout/src/rollout_file_name.rs:62-75`; `SESSIONS_SUBDIR="sessions"` `rollout/src/lib.rs:88`).
  - Reverted threads use `…-<threadUuid>_<rolloutUuid>.jsonl`.
  - Files may be compressed later to `.jsonl.zst` (`rollout/src/compression.rs:26,1394-1398`).
  - Archived files move to `$CODEX_HOME/archived_sessions/`.
  - The first line is `session_meta` with `payload.id` (= thread id), `payload.cwd` and `payload.timestamp` (`protocol/src/protocol.rs:3562-3590`). That payload can also hold `creator_user_id`/`creator_account_id`, so read only `id`, `cwd` and `timestamp` and drop the rest.
  - Index file: `$CODEX_HOME/session_index.jsonl` (`rollout/src/session_index.rs:23`).
- **Managed worktree owner file** (U-23): `codex-thread.json` = `{"version":1,"ownerThreadId":"<uuid>"}`.

### DESIGN DECISION (U-17)

Resolve `agent_session_id` in this order and stop at the first hit:

1. `app_server` mode: `thread.id` from `thread/resume` or `thread/started`.
2. PTY exit parse. Strip SGR (`\x1b\[[0-9;]*m`) from the last 8 KiB of output, then match the regex `(?m)^\s*codex(?:\s+--remote\s+\S+)?\s+resume\s+([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\s*$` or `(?m)^Session ID: ([0-9a-f-]{36})\s*$`.
3. Disk, by **listing file names only**:
   - Look at `$CODEX_HOME/sessions/<today and yesterday local>/` for `rollout-*.jsonl[.zst]` files whose embedded timestamp is ≥ launch time − 5 s.
   - If exactly one matches, take the uuid from the name.
   - If several match, read **only the first line** (≤ 64 KiB, plain `.jsonl` only) of each and pick the one whose `payload.cwd` equals the session cwd.
   - This is a narrow exception to 05 §3.8's "never open sessions/". **Amend the spec** to allow reading the `session_meta` first line only.
4. Worktree sessions: `git -C <worktree> rev-parse --git-path codex-thread.json` → read `ownerThreadId`.
5. Otherwise `unknown`. Resume falls back to `codex resume` (picker).

Self-check: if the id from (2) does not match a file found by (3) within 2 s of exit, prefer (3) and log `exit_banner_mismatch`.

---

## U-20 (S-14): OSC 7501 / OSC 9 / OSC 777

### Verdict: PARTIAL

Emission and config are confirmed in source. Windows has a hard gate (focus). ConPTY pass-through of unknown OSC remains a runtime check.

**OSC 7501** (`tui/src/terminal_program_status.rs`):
- Root record: `ESC]7501;state=<idle|working|blocked|done|error>:app=codex[:kind=<permission|question|auth>][:id=<id>]ESC\` (lines 186-196, 285-310).
- Clear: `ESC]7501;state=clear[:id=…]ESC\` (330-340).
- Child dialog ids: `startup/trust`, `startup/hooks` (permission) and `startup/update` (question) (lines 111-114).
- Gate: `osc_7501 = stdout_is_terminal && (no VTE backend || VTE_VERSION ≥ 5400)` (`tui/src/terminal_capabilities.rs:356-384`).
- On Windows the command forces ANSI (`is_ansi_code_supported() = true`, terminal_program_status.rs:312-322).
- Status derivation: `chatwidget/status_surfaces.rs:303-327`. Blocked comes from bottom-pane dialogs. Working = turn running. `done`/`error` fall back to `idle` once acknowledged.

**OSC 9 / OSC 777 / BEL** (`tui/src/notifications/`):
- `notification_method` (lowercase): `auto|osc9|osc777|bel` (`config/src/types.rs:778-797`).
  - `auto` picks OSC 9 only for Ghostty, iTerm2, Kitty, Warp or WezTerm, and BEL otherwise. `WindowsTerminal`, VS Code and Unknown get **BEL** (`notifications/mod.rs:18-32`; `terminal_capabilities.rs:446-474`).
- Sequences (`notifications/osc.rs:54-79`):
  - OSC 9: `ESC]9;<body>BEL`.
  - OSC 777: `ESC]777;notify;Codex;<body>ESC\`, with `;` in the body replaced by `；`.
  - Control characters in the body become spaces.
  - When `TMUX` is set, output is wrapped in DCS passthrough (`terminal_capabilities.rs:46-62,470`).
  - ANSI is forced on Windows (osc.rs:80-90).
- `notifications`: `true|false|["type",…]` (`config/src/types.rs:765-776`). Types and bodies (`tui/src/chatwidget/notifications.rs:26-88`):

  | type | body |
  |---|---|
  | `agent-turn-complete` (priority 0) | **the first ≤200 graphemes of the agent's reply**, or "Agent turn complete" |
  | `approval-requested` (priority 1) | "Approval requested: <subject>", "Codex wants to edit <file \| N files>", "Approval requested by <mcp server>" |
  | `plan-mode-prompt` | "Plan mode prompt: <title>" |
  | `async-question` | "Question: <title>" |

- `notification_condition`: `unfocused` (default) | `always` (`config/src/types.rs:799-807`). `Tui::notify` suppresses the notification when `unfocused` and the terminal is focused (`tui/src/tui.rs:128-132,1165-1190`).
- **Windows gate:** on Windows the TUI sends `DisableFocusChange` (`tui.rs:268-273`) and `terminal_focused` starts as `true` (`tui.rs:834`). The TUI therefore always believes it is focused, and with the default `unfocused` **no notification is ever emitted on Windows**.
- `tui.*` keys are read from the client config layers, `-c` included (`tui/src/local_settings.rs:41-67`).

### DESIGN DECISION (U-20)

1. Overrides for every Codex launch (`tui` and `app_server` modes; the TUI reads them locally in both):
   ```
   -c tui.notification_method=osc9
   -c tui.notification_condition=always
   -c tui.notifications=['approval-requested','plan-mode-prompt','async-question']
   ```
   **Drop `agent-turn-complete`.** Its body is model output: it cannot be classified and it leaks response text into the notification stream. "Done" comes from OSC 7501 `done` (`tui` mode) or `turn/completed` (`app_server` mode).
2. Every OSC 9 from Codex maps to `NeedsYou`:
   - `{permission}` if the body starts with `Approval requested` or `Codex wants to edit`.
   - `{question}` if it starts with `Plan mode prompt:` or `Question:`.
   - `{permission}` otherwise.
   - OSC 7501 wins on conflict (higher priority, structured).
3. Env hygiene for the Codex child: remove `TMUX`, `TMUX_PANE`, `STY`, `VTE_VERSION`, `TERM_PROGRAM`, `WT_SESSION` and `ZELLIJ*`. Do not set `TERM=dumb`. This avoids the DCS wrapping, VTE gating and terminal-name heuristics above.
4. Runtime self-check:
   - If no OSC 7501 record is seen within 20 s of the first PTY output, mark `osc7501=absent` for this host+version and use the heuristic.
   - If an approval is observed by any other source (`app_server` request, or OSC 7501 `blocked:permission`) and no OSC 9 arrives within 3 s, mark `osc9=absent` and rely on OSC 7501.
   - These flags cover a ConPTY build that drops unknown OSC sequences. ConPTY behaviour is the only unverified part; it is not Codex code.

---

## U-23 (S-19): `--worktree` location and naming

### Verdict: CONFIRMED. Deterministic root, random 4-hex bucket, detached HEAD, no branch.

- **Root:** `$CODEX_HOME/worktrees`, or `[desktop] git-worktree-root` in user config.toml (must be absolute; empty falls back to the default) (`worktree/src/settings.rs:28-60`). CLI auto-cleanup is off.
- **Checkout path:** `<root>/<first 4 hex of a uuid v4>/<repository root directory name>`. The bucket is created with `create_dir`, retrying on collision (`worktree/src/paths.rs:13-40`).
- **Creation** (`worktree/src/lib.rs:62-170`):
  1. `git rev-parse --verify HEAD^{commit}`.
  2. `git worktree add --detach --no-checkout <path> <sha>`.
  3. Write `core.worktree` into that worktree's `config.worktree`.
  4. `git --work-tree=. reset --hard --no-recurse-submodules <sha>`.
  - Result: **detached HEAD, no branch** (`branch: None`).
  - Session cwd = `<checkout>/<same path relative to the source repo root>`.
- **Owner binding:** `<git-dir of worktree>/codex-thread.json` = `{"version":1,"ownerThreadId":"<uuid>"}`. Locate it with `git rev-parse --git-path codex-thread.json` (`worktree/src/metadata.rs:19-27,49-91`). It is written after the thread is created (`tui/src/worktree_startup.rs:16-23`).
- **Refused:**
  - from a source explicitly marked untrusted (worktree_startup.rs:220-225);
  - with `--remote` or a remote environment (`startup_orchestration.rs:56-61,299-305`);
  - with `resume` (`cli/src/main.rs:2384-2388`);
  - with review (`cli/src/main.rs:2389-2391`).
- **Allowed:** new interactive sessions, `fork <id>`, `exec`, `exec fork` (main.rs:2358-2396).

### DESIGN DECISION (U-23)

- **`tui` mode, "New in worktree":** `codex --no-daemon --worktree <N> …` from the source repo.
  - Discovery: snapshot `git worktree list --porcelain` before launch, then poll every 500 ms for up to 30 s for a new entry under `<CODEX_HOME>/worktrees/` (or the configured root) whose last path component equals the source repo directory name.
  - Session cwd = entry + the relative subdir.
  - Thread id comes from `codex-thread.json` once it appears.
  - Badge: "Codex worktree (detached)".
- **`app_server` mode:** never pass `--worktree`. Switchbay creates the worktree itself with its existing W-01 flow, then launches with `-C <worktree cwd>`.
- **Self-check:** if no new worktree appears within 30 s and the process is still running, treat the session cwd as unknown and use the existing "discovery by diff" fallback. If Codex exits with "`--worktree` …" on stderr, surface the message and do not retry.
- Never delete Codex-managed worktrees. Codex prints its own recovery hint if binding fails (worktree_startup.rs:60-70).

---

## U-29 (Codex part): newline insertion; what should Shift+Enter send?

### Verdict: CONFIRMED. `ESC CR` (Alt+Enter) inserts a newline. Send `ESC CR` for Shift+Enter.

- Default `editor.insert_newline` = `Ctrl+J`, `Ctrl+M`, `Enter`, `Shift+Enter`, `Alt+Enter` (`tui/src/keymap.rs:1978-1985`; test 4523-4535). The composer's `submit` is **plain** `Enter` only (keymap.rs:1967), and modified Enter falls through to the textarea (`bottom_pane/chat_composer.rs:3700-3714`; `bottom_pane/textarea.rs:677`).
- On Windows the TUI reads **console input records**, not VT input. It clears `ENABLE_VIRTUAL_TERMINAL_INPUT` (`tui/src/tui/windows_console.rs:9-11,45-66`; `tui.rs:262-266`). Bytes written to the ConPTY input pipe are therefore translated by ConPTY into KEY_EVENTs. `ESC` followed by `CR` in one write becomes Enter with `LEFT_ALT_PRESSED`, which crossterm reports as `alt(Enter)`.
- Kitty keyboard flags and modifyOtherKeys are not ANSI-emitted on Windows (`terminal_capabilities/keyboard_modes.rs:43-49,321-380`), so Shift+Enter cannot be expressed as `CSI 13;2u`.
- The exact Shift+Enter alternative is ConPTY win32-input-mode: `ESC[13;28;13;1;16;1_` (down) + `ESC[13;28;13;0;16;1_` (up). ConPTY parses it. It is a ConPTY feature, not Codex code.

### DESIGN DECISION (U-29)

- Codex panes: map Shift+Enter (and Alt+Enter) to the single write `\x1b\r`. Never send `\n` (on ConPTY it is translated ambiguously, possibly as Ctrl+Enter, which is not bound).
- **Self-check:** after a Switchbay-injected `\x1b\r`, if within 400 ms the pane reports OSC 7501 `state=working` and no `working` was reported before (meaning the prompt was submitted instead of getting a newline), switch this session's Shift+Enter mapping to the win32-input-mode pair above. Persist the choice per Codex version. If that also submits, disable the mapping (send nothing) and show "Codex: use Ctrl+J for newline".
- Users who rebind `editor.insert_newline` in their keymap are covered by the same check.

---

## `notify` (legacy) and Codex hooks

### `notify`: CONFIRMED legacy, still functional, slated for removal, no runtime warning

- `notify: Option<Vec<String>>` in config.toml (`config/src/config_toml.rs:256-258`).
- It is implemented as hook `legacy_notify`, fired on `AfterAgent` (turn complete) only. It spawns argv + one JSON arg:
  `{"type":"agent-turn-complete","thread-id","turn-id","cwd","client"?,"input-messages":[…],"last-assistant-message"}`
  (`hooks/src/legacy_notify.rs:13-71`).
- The source carries `TODO: Remove … when legacy notify support is removed` (legacy_notify.rs:44; `hooks/src/registry.rs:66,422`). No deprecation notice is emitted.
- **Decision:** Switchbay does not use `notify`. It carries model and user text, fires only on completion, and is on a removal path.

### Hooks: CONFIRMED native, Claude-compatible, including `PermissionRequest` allow/deny. Not used in MVP.

- Feature `hooks` (legacy key `codex_hooks`) is stable and default-on (`features/src/lib.rs:1659-1663`; `features/src/legacy.rs:49`).
- **Events:** `PreToolUse, PermissionRequest, PostToolUse, PreCompact, PostCompact, PreModelRequest, PostModelRequest, SessionStart, SessionEnd, UserPromptSubmit, SubagentStart, SubagentStop, Stop, Interrupt` (`hooks/src/lib.rs:106-123`).
- **Sources:**
  - `hooks.json` in each config layer's folder (`$CODEX_HOME/hooks.json`, `<repo>/.codex/hooks.json`) or `[hooks]` in that layer's config.toml (`hooks/src/engine/discovery.rs:158-221,393-397`);
  - managed requirements;
  - plugins.
- **`PermissionRequest` behaviour.** It runs in the approval path **before** the guardian or user approval UI (`hooks/src/events/permission_request.rs:1-15`).
  - Stdin: `{session_id, turn_id, agent_id?, agent_type?, transcript_path, cwd, hook_event_name:"PermissionRequest", model, permission_mode, tool_name, tool_input}` (`hooks/src/schema.rs:302-318`).
  - Stdout: `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"|"deny","message"?}}}` (schema.rs:160-226). Setting `updatedInput`, `updatedPermissions` or `interrupt:true` fails closed.
  - Folding: any deny wins, otherwise the last allow. No decision means the normal UI is shown.
  - Default handler timeout is 600 s (discovery.rs ~1040).
- **Trust.**
  - Managed sources (System/MDM/enterprise/legacy managed) are `Managed`.
  - User, Project and **SessionFlags (`-c`)** hooks are non-managed and need a trusted hash (`discovery.rs:1072-1117`).
  - Trust state `hooks.state.<key>.trusted_hash` is read from the **User and SessionFlags layers** (`hooks/src/config_rules.rs:15-30`).
  - The hash is a TOML-normalised identity hash (`discovery.rs:1044-1070`). The key includes the source path and indices (`hooks/src/lib.rs:125-131`).
  - `--dangerously-bypass-hook-trust` skips trust entirely.

**Decision:**
- Do **not** use Codex hooks for approvals in the MVP. The app-server channel (U-01) already gives non-blocking, two-sided approvals with TUI dismissal. A `PermissionRequest` hook would instead **block the TUI's own dialog** until it returns. Making a `-c` hook trusted would mean replicating Codex's internal key and hash scheme, or using the forbidden bypass flag (ADR-010 stands).
- Keep 05 §3.3's "no Codex hooks injected". Inventory may list hooks via file scan or app-server `hooks/list`.
- Record `PermissionRequest` as a **post-MVP option** for `tui` mode: a managed-trust or user-approved hook that returns "no decision" after ≤ 1 s when Switchbay is not attached.

---

## Spec corrections to apply (summary for the editor)

1. 05 §3.5 Transport: the UDS and proxy carry **WebSocket frames** (`GET /rpc`, Text frames), not newline-delimited JSON. Use a tungstenite client over `codex app-server proxy` stdio. Add the `thread/resume {threadId, excludeTurns:true}` subscribe step and the `thread/loaded/list` / `thread/started` discovery.
2. 05 §3.2: drop `shared_daemon`. `app_server` mode = one Switchbay-owned server per pane. The `tui` mode argv must add `--no-daemon`.
3. 05 §3.3:
   - `app_server` mode argv = `--remote <addr> -C <cwd>`.
   - Forbid `--add-dir` (fall back to `tui`), `--worktree` and `--no-daemon` with `--remote`.
   - Notification list without `agent-turn-complete`.
4. 05 §3.4:
   - OSC 9 bodies per U-20 (the "agent-turn-complete" row is removed).
   - `notification_condition=always` is **required** on Windows (focus reporting disabled).
5. 05 §3.8: allow reading only the `session_meta` first line of a rollout for id resolution.
6. 07 §4: Codex approvals are confirmed (S-03 and S-22 resolved by source). Keep the runtime probes in U-01 E.
7. 04 §13: Codex id sources per U-17 (exit banner text, rollout filename, `codex-thread.json`).
8. 14: S-03, S-10, S-14 (Codex side), S-16, S-19 and S-22 are resolved by source analysis. S-14 keeps a 0.25 d runtime check for ConPTY OSC pass-through only.
