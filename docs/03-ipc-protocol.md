# 03. UI ↔ daemon IPC protocol

Related: [02 architecture](02-architecture.md) · [04 session host](04-session-host.md) · [12 security](12-security-privacy.md) · [10 data model](10-data-model.md)

Protocol version: **1.0**. The protocol is implemented in crate `sb-protocol` (Rust types, `serde`) and exported to TypeScript with `ts-rs` 12.0.1 into `app/src/lib/protocol/generated/`. The Rust types are normative; this document mirrors them.

## 1. Transport

- **Endpoint:** Windows named pipe `\\.\pipe\switchbay-<user-sid>`, where `<user-sid>` is the string SID of the current user (e.g. `S-1-5-21-1004336348-1177238915-682003330-1001`), obtained with `GetTokenInformation(TokenUser)` + `ConvertSidToStringSidW`.
- **Server creation (daemon):** `tokio::net::windows::named_pipe::ServerOptions` with:
  - `first_pipe_instance(true)` for the first instance (anti-squatting),
  - `reject_remote_clients(true)` (`PIPE_REJECT_REMOTE_CLIENTS`),
  - `pipe_mode(PipeMode::Byte)`, `in_buffer_size(65536)`, `out_buffer_size(65536)`, `max_instances(16)`,
  - security attributes from SDDL `D:P(A;;GA;;;<user-sid>)` (protected DACL, generic-all for the user only; no SYSTEM, no Administrators) via `ConvertStringSecurityDescriptorToSecurityDescriptorW` and `create_with_security_attributes_raw`.
- **Client (UI shell):** `ClientOptions::new().open(name)`; on `ERROR_PIPE_BUSY` retry every 50 ms up to 2 s. Before sending anything, the client MUST call `GetNamedPipeServerProcessId`, open the process with `PROCESS_QUERY_LIMITED_INFORMATION`, and verify (a) its image path (`QueryFullProcessImageNameW`) is inside `<data>\bin\` and (b) its token user SID equals the client's. Otherwise abort with F-03.
- One connection carries control messages and all terminal streams (multiplexed). A UI process opens exactly one connection. Test tools MAY open more (max 16 instances).

## 2. Framing

Every message is a frame:

```
+----------------+--------+---------------------------+
| length: u32 LE | type:u8| payload: (length-1) bytes |
+----------------+--------+---------------------------+
```

- `length` counts the type byte plus payload. Maximum `length` = 1,048,576 (1 MiB). A larger length is a protocol error: the receiver closes the connection.
- Frame types:

| Type | Name | Direction | Payload |
|---|---|---|---|
| `0x01` | `JSON` | both | One UTF-8 JSON-RPC 2.0 message (request, response, or notification). No batches. |
| `0x10` | `TERM_OUTPUT` | daemon → UI | `stream_id: u32 LE`, `seq: u64 LE` (byte offset of the first payload byte in the session's output stream), `bytes` |
| `0x11` | `TERM_INPUT` | UI → daemon | `stream_id: u32 LE`, `bytes` (max 64 KiB per frame) |
| `0x12` | `TERM_ACK` | UI → daemon | `stream_id: u32 LE`, `acked_seq: u64 LE` (all output bytes `< acked_seq` were consumed by xterm.js) |
| `0x13` | `TERM_SNAPSHOT` | daemon → UI | `stream_id: u32 LE`, `seq: u64 LE` (output offset the snapshot corresponds to), `bytes` (VT byte stream that reproduces scrollback + screen + modes, see §8.3) |

- `stream_id` is allocated by the daemon in `term.attach` and is unique per connection.
- Writers MUST write whole frames atomically from one task (no interleaving). The daemon uses one writer task per connection with a priority queue: JSON responses > JSON notifications > terminal frames.

## 3. Connection handshake and authentication

1. Client connects. The daemon starts a 5 s timer.
2. The first frame MUST be a `JSON` request `daemon.hello`. Any other first frame, or timeout, closes the connection.
3. The token is a 32-byte random value (OS CSPRNG, `BCryptGenRandom`) generated at daemon start, base64url-encoded without padding (43 chars), stored in `<run>\daemon.json` whose DACL is `D:P(A;;FA;;;<user-sid>)`. The token rotates each daemon start.
4. The daemon compares tokens in constant time. Mismatch → error `-32001`, then close.
5. After a successful hello the connection is authenticated for its lifetime.

The pipe ACL already restricts access to the user; the token defends against other processes running as the same user that cannot read `<run>` (e.g. sandboxed AppContainer processes) and against stale clients after a daemon restart. See [12 §3.1](12-security-privacy.md#31-named-pipe).

## 4. JSON-RPC conventions

- JSON-RPC 2.0. Request `id` is a client-chosen integer (u53-safe). Notifications have no `id`.
- Method names: `<namespace>.<verb>` with camelCase verbs. Notification names: `<namespace>.<pastTenseOrNoun>`.
- All objects are camelCase. Unknown fields MUST be ignored by both sides (forward compatibility). Missing optional fields mean "absent", not null, unless the schema says `| null`.
- Timestamps: integer epoch ms.
- The daemon MUST answer every request within 10 s or reply with `-32098 Timeout`; long operations (inventory scan, footprint check) return immediately with an `operationId` and complete via notification.
- Errors use the standard JSON-RPC shape: `{"code": int, "message": string, "data": {...}}`. `data.kind` repeats the symbolic name.

### 4.1 Error codes (normative)

| Code | Name | Meaning |
|---|---|---|
| -32700 | ParseError | Invalid JSON |
| -32600 | InvalidRequest | Not a valid request object |
| -32601 | MethodNotFound | Unknown method |
| -32602 | InvalidParams | Schema violation; `data.field` names the field |
| -32603 | InternalError | Bug; `data.correlationId` points to the log |
| -32001 | Unauthorized | Bad or missing token |
| -32002 | VersionMismatch | Incompatible protocol major; `data.supported` lists daemon majors |
| -32003 | NotSubscribed | Topic operation without subscription |
| -32010 | SessionNotFound | |
| -32011 | SessionNotRunning | Operation needs a live run |
| -32012 | AgentNotFound | Executable could not be resolved; `data.agent`, `data.searched` |
| -32013 | LaunchFailed | Spawn failed; `data.win32Error`, `data.step` |
| -32014 | InvalidCwd | Directory missing or not a directory |
| -32015 | SessionsLive | Shutdown refused because sessions are live |
| -32016 | ForbiddenArgument | Extra arg is on the forbidden list ([07 §8](07-approval-inbox.md#8-security-rules)); `data.arg` |
| -32017 | UnsafeArgumentForShim | Argument cannot be safely passed through `cmd.exe` ([04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch)); `data.arg`, `data.char` |
| -32018 | NotResumable | No agent session ID or adapter cannot resume |
| -32020 | ApprovalNotFound | |
| -32021 | ApprovalAlreadyResolved | `data.resolution` |
| -32022 | ApprovalOptionUnsupported | Option not offered for this approval |
| -32023 | ApprovalChannelClosed | The agent connection is gone (agent timed out or exited) |
| -32030 | HandoffNotFound | |
| -32031 | HandoffInvalidState | `data.status` |
| -32032 | DirtyTreeNotConfirmed | `confirmDirty` must be true; `data.dirtyCount` |
| -32033 | TargetAgentUnavailable | |
| -32034 | WorktreeMissing | The source worktree path no longer exists |
| -32040 | ProfileNotFound | |
| -32041 | ProfileInUse | Live sessions use it |
| -32042 | ProfilePathInvalid | |
| -32050 | OperationBusy | Same long operation already running; `data.operationId` |
| -32060 | ConfigInvalid | `data.key`, `data.reason` |
| -32070 | StreamNotFound | |
| -32071 | AttachLimit | More than 32 streams on one connection |
| -32098 | Timeout | |
| -32099 | Unavailable | Service disabled or not ready; `data.reason` |

## 5. Shared types (normative, TypeScript notation)

```ts
type AgentId = "claude" | "codex" | "gemini" | "agy" | "generic";
type Source = "hook" | "app_server" | "status_cmd" | "agents_json" | "title" | "osc7501" | "osc9" | "osc777" | "bell"
            | "heuristic" | "process" | "user" | "daemon";
type StateName = "starting" | "working" | "needsYou" | "idle" | "done" | "error" | "unknown" | "exited";
type NeedsYouKind = "permission" | "question" | "auth";
type ErrorKind = "rate_limit" | "auth" | "billing" | "api" | "max_output_tokens" | "agent_crash"
               | "pty" | "internal" | "unknown";

interface StateInfo {
  state: StateName;
  needsYouKind?: NeedsYouKind;      // only when state = needsYou
  errorKind?: ErrorKind;            // only when state = error
  source: Source;
  since: number;                    // epoch ms when this state began
  detail?: string;                  // short, plain text (≤ 200 chars), e.g. tool name or OSC msg
  seen: boolean;                    // false for unseen done/error
  stale?: boolean;                  // true when the claim is older than its freshness window (06 §6)
}

interface StateClaimRecord { state: StateName; needsYouKind?: NeedsYouKind; source: Source; at: number; accepted: boolean; detail?: string }

interface SessionCapabilities {
  statusSources: Source[];                       // sources active for this session
  approvals: "answer" | "alert" | "none";
  quota: "vendor" | "none";
  resume: boolean;
  handoffLastMessage: "stop_hook" | "app_server" | "after_agent_hook" | "none";   // agy: "none"
  hooks: "active" | "pending" | "degraded" | "blocked" | "disabled" | "n/a";
  osc7501: "active" | "query_seen" | "not_seen";  // 04 §8.2: active only after a valid root record
  conptyHost: "openconsole" | "inbox";             // 04 §1, SC-H01
  launchMode: "direct" | "node_direct" | "cmd";     // 04 §3.3
  codexMode?: "app_server" | "tui";                // Codex only (05 §3.2)
  codexTransport?: "unix" | "ws" | "none";         // Codex only (SC-X02/SC-X03)
  statusCmd?: "active" | "inactive" | "pending";   // agy title relay (SC-A02)
  titleSignal?: "active" | "unavailable" | "pending"; // Gemini window title (SC-G03)
  selfChecks: Record<string, "pass" | "fallback" | "pending_check">; // SC-xx results relevant to this session (16)
}

interface WorktreeInfo { path: string; name?: string; createdBy: "agent_flag" | "existing" | "none"; isMain: boolean }

interface SessionSummary {
  sessionId: string;              // ses_...
  name: string;
  agent: AgentId;
  presetId?: string;              // generic agents
  agentVersion?: string;
  profileId: string;              // prf_default for agent defaults
  cwd: string;
  repoRoot?: string;
  branch?: string;
  headCommit?: string;            // short SHA
  dirtyCount?: number;
  worktree?: WorktreeInfo;
  state: StateInfo;
  agentSessionId?: string;        // Claude UUID / Codex thread id / agy conversation id / Gemini UUID
  currentRunId?: string;          // run_...
  pid?: number;
  createdAt: number;
  lastActivityAt: number;
  resumable: boolean;
  live: boolean;
  capabilities: SessionCapabilities;
  pendingApprovals: number;
  exit?: { code: number | null; reason: "exited" | "killed" | "daemon_lost" | "os_shutdown" | "launch_failed"; at: number };
}

interface TimelineEvent {
  eventId: number; sessionId: string; runId?: string; at: number;
  kind: "session_start" | "session_end" | "prompt" | "tool_request" | "tool_done" | "tool_failed"
      | "approval_requested" | "approval_resolved" | "stop" | "stop_failure" | "notification"
      | "state" | "quota" | "handoff" | "osc" | "process" | "note";
  source: Source;
  summary: string;              // ≤ 300 chars, redacted
  data?: Record<string, unknown>; // redacted payload subset; full raw only if privacy.store_raw_payloads
}

type ApprovalOption = "allow_once" | "allow_session" | "deny" | "deny_with_message" | "cancel_turn" | "answer_in_pane";
type ApprovalStatus = "pending" | "allowed" | "allowed_session" | "denied" | "cancelled_turn"
                    | "timeout_native" | "answered_in_pane" | "expired" | "withdrawn";

interface Approval {
  approvalId: string;            // apr_...
  sessionId: string;
  agent: AgentId;
  channel: "claude_hook" | "codex_app_server" | "alert_only";
  kind: "command" | "file_change" | "permissions" | "mcp_tool" | "tool" | "question" | "auth";
  toolName?: string;
  input?: unknown;               // full tool input as the agent sent it (redacted for display only, 12 §5)
  cwd?: string;
  reason?: string;
  suggestions?: unknown[];       // Claude permission_suggestions verbatim
  options: ApprovalOption[];
  status: ApprovalStatus;
  createdAt: number;
  expiresAt?: number;            // absent for alert_only
  resolvedAt?: number;
  resolvedBy?: "inbox" | "pane" | "timeout" | "agent" | "daemon";
  message?: string;              // deny message the user sent
}

interface QuotaWindow { id: "five_hour" | "seven_day" | "spend_limit" | "primary" | "secondary" | string /* agy bucket id */;
  usedPercent: number; resetsAt?: number; windowMinutes?: number; usedUsd?: number; limitUsd?: number }

interface QuotaEntry {
  agent: AgentId; profileId: string;
  status: "ok" | "warn" | "limit" | "unknown";
  windows: QuotaWindow[];
  sessionCostUsd?: { sessionId: string; usd: number }[];   // Claude cost.total_cost_usd per live session
  tokens?: { sessionId: string; input: number; output: number; cached: number }[];
  source: "claude_statusline" | "codex_app_server" | "agy_title" | "agy_usage" | "gemini_screen" | "none";
  observedAt?: number;
  unknownReason?: string;
  planType?: string;            // Codex plan_type when reported
}

type HandoffReason = "manual" | "limit_hit" | "task_done" | "resume_back";
type HandoffStatus = "draft" | "awaiting_summary" | "ready" | "launching" | "launched" | "completed" | "failed" | "cancelled";

interface Handoff {
  handoffId: string; parentHandoffId?: string;
  sourceSessionId: string; sourceAgent: AgentId; sourceAgentSessionId?: string;
  targetAgent: AgentId; targetPresetId?: string; targetProfileId: string; targetSessionId?: string;
  reason: HandoffReason; status: HandoffStatus;
  worktreePath: string; branch?: string; headCommit?: string; dirtyCount: number;
  packageDir: string;            // absolute path of .switchbay/handoffs/<id>
  launchPrompt: string;
  summaryRequested: boolean; summaryCaptured: boolean;
  createdAt: number; launchedAt?: number; completedAt?: number; error?: string;
}

interface Profile { profileId: string; name: string; color: string;
  claudeConfigDir?: string; codexHome?: string; geminiCliHome?: string; agyAdcFile?: string;
  keepEnv?: string[]; claudeLoginStorage?: string; geminiLoginStorage?: string;
  isDefault: boolean; createdAt: number }

interface AgentInfo {
  agent: AgentId; presetId?: string; displayName: string;
  path?: string; kind?: "exe" | "cmd_shim" | "bat_shim";
  version?: string; minVersion: string; supported: "yes" | "degraded" | "no" | "not_installed";
  capabilities: Record<string, "yes" | "no" | "degraded" | "pending_check">;  // the published capability table (05 §6 merged with 16 self-check results)
  capabilityText: Record<string, string>;   // user-visible texts from 16 for each capability
}
```

## 6. Methods

Each method shows params, result and a full example exchange. `→` is client to daemon, `←` daemon to client.

### 6.1 `daemon.hello`

Params `{ protocolVersion: string; clientName: string; clientVersion: string; clientKind: "ui" | "cli" | "test"; token: string; pid: number }` (only `clientKind: "ui"` connections may call `approval.respond`, [07 §8](07-approval-inbox.md#8-security-rules)) · Result `{ protocolVersion: string; daemonVersion: string; daemonPid: number; startedAt: number; features: string[] }` · Errors `-32001`, `-32002`.

```json
→ {"jsonrpc":"2.0","id":1,"method":"daemon.hello","params":{"protocolVersion":"1.0","clientName":"Switchbay.exe","clientVersion":"0.1.0","clientKind":"ui","token":"q3V0Yk9xU0R5cWx2bmJ4d0p6Q2tZV0p3dEZZcFRqbVc","pid":14820}}
← {"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"1.0","daemonVersion":"0.1.0","daemonPid":9932,"startedAt":1765180800000,"features":["codex_app_server","gemini_hooks","claude_http_hooks","agy_title_relay","conpty:openconsole"]}}
```

Error example:

```json
← {"jsonrpc":"2.0","id":1,"error":{"code":-32002,"message":"protocol 2.0 not supported","data":{"kind":"VersionMismatch","supported":["1"]}}}
```

### 6.2 `daemon.info`

Params `{}` · Result `{ daemonVersion, protocolVersion, pid, startedAt, dataDir, logDir, dbPath, liveSessions: number, clients: number, pendingUpgrade?: { installedVersion: string } }`.

```json
→ {"jsonrpc":"2.0","id":2,"method":"daemon.info","params":{}}
← {"jsonrpc":"2.0","id":2,"result":{"daemonVersion":"0.1.0","protocolVersion":"1.0","pid":9932,"startedAt":1765180800000,"dataDir":"C:\\Users\\maya\\AppData\\Local\\Switchbay","logDir":"C:\\Users\\maya\\AppData\\Local\\Switchbay\\logs","dbPath":"C:\\Users\\maya\\AppData\\Local\\Switchbay\\switchbay.db","liveSessions":3,"clients":1}}
```

### 6.3 `daemon.subscribe` / `daemon.unsubscribe`

Params `{ topics: string[] }`. Topics: `sessions`, `approvals`, `quota`, `handoffs`, `inventory`, `footprint`, `agents`, `notices`, `timeline:<sessionId>`, `timeline:*`. Result `{ topics: string[] }` (the now-active set). After subscribing to `sessions` the daemon immediately sends one `session.updated` per existing session (initial sync) followed by `daemon.synced {topic:"sessions"}`.

```json
→ {"jsonrpc":"2.0","id":3,"method":"daemon.subscribe","params":{"topics":["sessions","approvals","quota","handoffs","notices"]}}
← {"jsonrpc":"2.0","id":3,"result":{"topics":["sessions","approvals","quota","handoffs","notices"]}}
```

### 6.4 `daemon.shutdown`

Params `{ force: boolean; reason: "user" | "upgrade" | "test" }` · Result `{ stoppedSessions: string[] }` · Errors `-32015`.

```json
→ {"jsonrpc":"2.0","id":4,"method":"daemon.shutdown","params":{"force":false,"reason":"upgrade"}}
← {"jsonrpc":"2.0","id":4,"error":{"code":-32015,"message":"3 sessions are live","data":{"kind":"SessionsLive","sessionIds":["ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","ses_01JF3Z9A1B2C3D4E5F6G7H8J9K","ses_01JF3ZA0M1N2P3Q4R5S6T7V8W9"]}}}
```

### 6.5 `agents.list` / `agents.refresh`

`agents.list` Params `{}` · Result `{ agents: AgentInfo[] }`. `agents.refresh` re-runs detection (PATH resolution + `--version`) and returns the same shape.

```json
→ {"jsonrpc":"2.0","id":5,"method":"agents.list","params":{}}
← {"jsonrpc":"2.0","id":5,"result":{"agents":[
  {"agent":"claude","displayName":"Claude Code","path":"C:\\Users\\maya\\.local\\bin\\claude.exe","kind":"exe","version":"2.1.340","minVersion":"2.1.295","supported":"yes",
   "capabilities":{"hooks":"yes","approvals":"yes","osc7501":"yes","agentsJson":"yes","statusline":"yes","resume":"yes","worktree":"yes","profile":"yes","allowForSession":"pending_check"},
   "capabilityText":{"hooks":"Hooks: http (127.0.0.1)","osc7501":"OSC 7501: active","allowForSession":"Allow for session: available"}},
  {"agent":"codex","displayName":"Codex","path":"C:\\Users\\maya\\AppData\\Roaming\\npm\\codex.cmd","kind":"cmd_shim","launch":"node_direct","version":"0.174.0","minVersion":"0.174.0","supported":"yes",
   "capabilities":{"appServer":"yes","approvals":"yes","osc7501":"yes","osc9":"yes","resume":"yes","worktree":"yes","profile":"yes"},
   "capabilityText":{"appServer":"Codex mode: app-server (pinned 0.174.0)","approvals":"Codex approvals: answer from inbox"}},
  {"agent":"agy","displayName":"Antigravity CLI","path":"C:\\Users\\maya\\.gemini\\bin\\agy.exe","kind":"exe","source":"managed by Antigravity IDE","version":"1.5.9","minVersion":"1.5.9","supported":"yes",
   "capabilities":{"statusCmd":"yes","approvals":"no","osc7501":"yes","resume":"yes","worktree":"no","profile":"no","quota":"yes"},
   "capabilityText":{"statusCmd":"agy status: title relay","approvals":"alert-only (ACP later)"}},
  {"agent":"gemini","displayName":"Gemini CLI (API key / Code Assist Standard & Enterprise)","path":"C:\\Users\\maya\\AppData\\Roaming\\npm\\gemini.cmd","kind":"cmd_shim","launch":"node_direct","version":"0.55.1","minVersion":"0.55.0","supported":"yes",
   "capabilities":{"hooks":"yes","approvals":"no","title":"yes","osc9":"yes","resume":"yes","worktree":"yes","profile":"yes"},
   "capabilityText":{"hooks":"Gemini status: hooks + title"}}]}}
```

### 6.6 `session.launch`

Params:

```ts
{
  agent: AgentId; presetId?: string;
  cwd: string;
  name?: string;
  profileId?: string;                 // default prf_default
  worktree?: { mode: "none" } | { mode: "new"; name?: string } | { mode: "existing"; path: string };
  model?: string;
  initialPrompt?: string;             // ≤ 2000 chars
  extraArgs?: string[];               // checked against adapter allowlist and forbidden list
  codexConfigProfile?: string;        // Codex -p
  size: { cols: number; rows: number };
}
```

Result `{ session: SessionSummary }` · Errors `-32012`, `-32013`, `-32014`, `-32016`, `-32017`, `-32040`.

```json
→ {"jsonrpc":"2.0","id":6,"method":"session.launch","params":{"agent":"claude","cwd":"C:\\src\\shop","name":"cart fix","profileId":"prf_01JF3Y0000000000000000WORK","worktree":{"mode":"new","name":"cart-fix"},"size":{"cols":120,"rows":34}}}
← {"jsonrpc":"2.0","id":6,"result":{"session":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","name":"cart fix","agent":"claude","agentVersion":"2.1.340","profileId":"prf_01JF3Y0000000000000000WORK","cwd":"C:\\src\\shop","repoRoot":"C:\\src\\shop","branch":"main","worktree":{"path":"C:\\src\\shop\\.claude\\worktrees\\cart-fix","name":"cart-fix","createdBy":"agent_flag","isMain":false},"state":{"state":"starting","source":"process","since":1765181000000,"seen":true},"agentSessionId":"6f1c2b8e-3d0a-4c55-9a1e-2b7c9d4e8f10","currentRunId":"run_01JF3Z8Q50000000000000000A","pid":22112,"createdAt":1765181000000,"lastActivityAt":1765181000000,"resumable":true,"live":true,"pendingApprovals":0,
   "capabilities":{"statusSources":["hook","agents_json","osc7501","process"],"approvals":"answer","quota":"vendor","resume":true,"handoffLastMessage":"stop_hook","hooks":"pending","osc7501":"not_seen","conptyHost":"openconsole","launchMode":"direct","selfChecks":{"SC-C01":"pass","SC-C08":"pass"}}}}}
```

Error example:

```json
← {"jsonrpc":"2.0","id":6,"error":{"code":-32016,"message":"argument is forbidden by Switchbay policy","data":{"kind":"ForbiddenArgument","arg":"--dangerously-skip-permissions"}}}
```

### 6.7 `session.resume`

Params `{ sessionId: string; size: {cols, rows}; initialPrompt?: string; profileId?: string }` (profile defaults to the session's). Resumes a non-live session using its `agentSessionId`. Creates a new run. Result `{ session: SessionSummary }` · Errors `-32010`, `-32018`, plus launch errors.

```json
→ {"jsonrpc":"2.0","id":7,"method":"session.resume","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","size":{"cols":120,"rows":34}}}
← {"jsonrpc":"2.0","id":7,"result":{"session":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","currentRunId":"run_01JF40AA00000000000000000B","live":true,"state":{"state":"starting","source":"process","since":1765210000000,"seen":true},"...":"(other fields as in session.launch)"}}}
```

### 6.8 `session.list` / `session.get`

`session.list` Params `{ filter?: { live?: boolean; resumableAfterLoss?: boolean; agent?: AgentId; profileId?: string } }` · Result `{ sessions: SessionSummary[] }`.
`session.get` Params `{ sessionId }` · Result `{ session: SessionSummary; stateHistory: StateClaimRecord[] }` (last 20 claims, provenance) · Errors `-32010`.

```json
→ {"jsonrpc":"2.0","id":8,"method":"session.get","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X"}}
← {"jsonrpc":"2.0","id":8,"result":{"session":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","state":{"state":"needsYou","needsYouKind":"permission","source":"hook","since":1765181200000,"detail":"Bash: npm install","seen":true},"...":"…"},
  "stateHistory":[{"state":"working","source":"hook","at":1765181100000,"accepted":true,"detail":"UserPromptSubmit"},{"state":"working","source":"osc7501","at":1765181100040,"accepted":true},{"state":"needsYou","needsYouKind":"permission","source":"hook","at":1765181200000,"accepted":true,"detail":"Bash: npm install"},{"state":"needsYou","needsYouKind":"permission","source":"osc7501","at":1765181200030,"accepted":true}]}}
```

### 6.9 `session.stop` / `session.kill` / `session.interrupt`

- `session.interrupt` Params `{ sessionId; kind: "ctrl_c" | "ctrl_break" }` → writes `0x03`, or spawns `switchbay-ctrl.exe --event break` for Ctrl+Break (group 0) ([04 §6](04-session-host.md#6-ctrlc-and-ctrlbreak)). Result `{}`.
- `session.stop` Params `{ sessionId; graceMs?: number }` → Ctrl+C twice 500 ms apart, wait `graceMs` (default 3000), then kill. Result `{ exitCode: number | null; killed: boolean }`.
- `session.kill` Params `{ sessionId }` → `TerminateJobObject(job, 1)`. Result `{}`.
Errors `-32010`, `-32011`.

```json
→ {"jsonrpc":"2.0","id":9,"method":"session.stop","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X"}}
← {"jsonrpc":"2.0","id":9,"result":{"exitCode":0,"killed":false}}
```

### 6.10 `session.rename` / `session.remove` / `session.markSeen`

- `session.rename` `{ sessionId, name }` → `{ session }`.
- `session.remove` `{ sessionId, killIfLive?: boolean }` → `{}`; errors `-32011` if live and `killIfLive` not true. Removes from the fleet; timeline rows are kept until retention unless `purge: true`.
- `session.markSeen` `{ sessionId }` → `{ state: StateInfo }` (Done → Idle, Error stays Error with `seen=true`).

```json
→ {"jsonrpc":"2.0","id":10,"method":"session.markSeen","params":{"sessionId":"ses_01JF3Z9A1B2C3D4E5F6G7H8J9K"}}
← {"jsonrpc":"2.0","id":10,"result":{"state":{"state":"idle","source":"user","since":1765181300000,"seen":true}}}
```

### 6.11 `session.sendText`

Sends text to the agent's input as a bracketed paste followed by Enter (`\r`). Used **only** for the handoff "Ask agent to write handoff" flow and for the user's explicit "Send to pane" action; the UI MUST show the exact text before sending. Params `{ sessionId; text: string (≤ 8000 chars); submit: boolean; via?: "pty" | "app_server" }` · Result `{ via: "pty" | "app_server" }` · Errors `-32011`.

```json
→ {"jsonrpc":"2.0","id":11,"method":"session.sendText","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","text":"Write a handoff note…","submit":true}}
← {"jsonrpc":"2.0","id":11,"result":{"via":"pty"}}
```

### 6.12 `session.timeline`

Params `{ sessionId; beforeEventId?: number; limit?: number (default 200, max 1000); kinds?: string[]; text?: string }` · Result `{ events: TimelineEvent[]; hasMore: boolean }`.

```json
→ {"jsonrpc":"2.0","id":12,"method":"session.timeline","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","limit":2}}
← {"jsonrpc":"2.0","id":12,"result":{"events":[{"eventId":981,"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","at":1765181200000,"kind":"approval_requested","source":"hook","summary":"Bash: npm install (apr_01JF3ZC…)"},{"eventId":980,"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","at":1765181100000,"kind":"prompt","source":"hook","summary":"Prompt submitted (412 chars)"}],"hasMore":true}}
```

### 6.13 `term.attach`

Params `{ sessionId; size?: {cols, rows}; resize?: boolean (default false); fromSeq?: number; mode?: "live" | "thumbnail" (default "live", see §8.2) }`.
Result `{ streamId: number; snapshotSeq: number; outputSeq: number; cols: number; rows: number; title?: string }`.

Semantics: the daemon allocates `streamId`, sends exactly one `TERM_SNAPSHOT` frame (or several if > 1 MiB, each continuing the byte stream, the last followed by a `term.snapshotDone` notification), then `TERM_OUTPUT` frames starting at `snapshotSeq`. If `fromSeq` is given and still inside the raw ring, the daemon skips the snapshot and replays raw output from `fromSeq` (fast reattach after a brief disconnect). If `resize` is true, the daemon resizes the ConPTY to `size` (the "last attached wins" policy, §8.4).

```json
→ {"jsonrpc":"2.0","id":13,"method":"term.attach","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","size":{"cols":120,"rows":34},"resize":true}}
← {"jsonrpc":"2.0","id":13,"result":{"streamId":3,"snapshotSeq":1843221,"outputSeq":1843221,"cols":120,"rows":34,"title":"✳ cart fix"}}
(then frame 0x13 stream 3 seq 1843221 <VT bytes>, notification term.snapshotDone, then 0x10 frames)
```

### 6.14 `term.detach`

Params `{ streamId }` · Result `{}` · Errors `-32070`. Detaching never affects the session.

### 6.15 `term.resize`

Params `{ streamId; cols: number (2..1000); rows: number (1..500) }` · Result `{ cols, rows }`. Calls `ResizePseudoConsole` and resizes the VT mirror. Debounced by the UI (100 ms after the last window resize event).

```json
→ {"jsonrpc":"2.0","id":14,"method":"term.resize","params":{"streamId":3,"cols":140,"rows":40}}
← {"jsonrpc":"2.0","id":14,"result":{"cols":140,"rows":40}}
```

### 6.16 `term.snapshotText`

Plain-text screen contents for thumbnails and screen readers. Params `{ sessionId; lines?: number (default rows) }` · Result `{ text: string; cursor: {row, col} }`.

### 6.17 `approval.list` / `approval.history`

`approval.list` Params `{ sessionId?: string }` · Result `{ approvals: Approval[] }` (pending only). `approval.history` Params `{ sessionId?: string; limit?: number; beforeCreatedAt?: number }` · Result `{ approvals: Approval[] }`.

### 6.18 `approval.respond`

Params `{ approvalId; option: ApprovalOption; message?: string (≤ 1000 chars, deny_with_message only); suggestionIndex?: number (allow_session for Claude: which permission_suggestions entry to apply; default the first `addRules` allow entry); gestureAt: number (epoch ms of the user's click or key press; rejected with `-32602` if older than 5 s) }`.
Result `{ approval: Approval }` · Errors `-32020`, `-32021`, `-32022`, `-32023`.

```json
→ {"jsonrpc":"2.0","id":15,"method":"approval.respond","params":{"approvalId":"apr_01JF3ZC4D5E6F7G8H9J0K1M2N3","option":"deny_with_message","message":"Use pnpm, not npm, in this repo.","gestureAt":1765181209800}}
← {"jsonrpc":"2.0","id":15,"result":{"approval":{"approvalId":"apr_01JF3ZC4D5E6F7G8H9J0K1M2N3","sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","agent":"claude","channel":"claude_hook","kind":"command","toolName":"Bash","status":"denied","resolvedBy":"inbox","resolvedAt":1765181210000,"message":"Use pnpm, not npm, in this repo.","options":["allow_once","allow_session","deny","deny_with_message","cancel_turn","answer_in_pane"],"createdAt":1765181200000,"expiresAt":1765181320000}}}
```

Race example (already answered in pane):

```json
← {"jsonrpc":"2.0","id":15,"error":{"code":-32021,"message":"approval already resolved","data":{"kind":"ApprovalAlreadyResolved","resolution":"answered_in_pane"}}}
```

### 6.19 `quota.get`

Params `{}` · Result `{ entries: QuotaEntry[] }`.

```json
→ {"jsonrpc":"2.0","id":16,"method":"quota.get","params":{}}
← {"jsonrpc":"2.0","id":16,"result":{"entries":[
 {"agent":"claude","profileId":"prf_01JF3Y0000000000000000WORK","status":"warn","windows":[{"id":"five_hour","usedPercent":83.5,"resetsAt":1765195200000},{"id":"seven_day","usedPercent":41.2,"resetsAt":1765584000000}],"sessionCostUsd":[{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","usd":1.42}],"source":"claude_statusline","observedAt":1765181205000},
 {"agent":"gemini","profileId":"prf_default","status":"unknown","windows":[],"source":"none","unknownReason":"Gemini CLI reports no usage to Switchbay in interactive mode"}]}}
```

`quota.refresh` takes `{ sessionId }` and returns `{ entry: QuotaEntry }` for a live Antigravity CLI 1.5.22 or newer session. The desktop calls it only from the user’s Refresh Antigravity quota action. A missing session returns `-32010`, an ended session returns `-32011`, and unavailable usage returns `-32099`.

### 6.20 Handoff methods

| Method | Params | Result | Errors |
|---|---|---|---|
| `handoff.prepare` | `{ sourceSessionId; targetAgent; targetPresetId?; targetProfileId?; reason: HandoffReason; parentHandoffId? }` | `{ handoff: Handoff; preview: string /* rendered HANDOFF.md */ }` (status `draft`; nothing written to disk yet) | -32010, -32033, -32034 |
| `handoff.requestSummary` | `{ handoffId; promptText: string }` | `{ handoff }` (status `awaiting_summary`; sends text via `session.sendText` semantics) | -32030, -32031, -32011 |
| `handoff.update` | `{ handoffId; targetAgent?; targetProfileId?; launchPrompt?; includeSummary?: boolean }` | `{ handoff; preview }` | -32030, -32031 |
| `handoff.launch` | `{ handoffId; confirmDirty: boolean; size: {cols, rows} }` | `{ handoff; targetSession: SessionSummary }` (writes package, launches target) | -32030, -32031, -32032, -32033, -32034, launch errors |
| `handoff.cancel` | `{ handoffId }` | `{ handoff }` | -32030, -32031 |
| `handoff.list` | `{ status?: HandoffStatus[]; limit?: number }` | `{ handoffs: Handoff[] }` | |
| `handoff.get` | `{ handoffId }` | `{ handoff; packageMarkdown?: string }` | -32030 |
| `handoff.chain` | `{ sessionId }` | `{ nodes: {sessionId, agent, profileId, name, state: StateInfo}[]; edges: {handoffId, from, to, reason, at}[] }` | -32010 |
| `handoff.resumeSource` | `{ handoffId; createReturnPackage: boolean; size: {cols, rows}; confirmDirty?: boolean }` | `{ handoff /* new resume_back handoff if createReturnPackage */; session: SessionSummary }` | -32030, -32031, -32032, -32018 |
| `handoff.deletePackage` | `{ handoffId }` | `{ handoff }` (removes only the files Switchbay wrote in `.switchbay/handoffs/<hof_id>/`; the DB row stays) | -32030, -32031 |

```json
→ {"jsonrpc":"2.0","id":17,"method":"handoff.prepare","params":{"sourceSessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","targetAgent":"codex","targetProfileId":"prf_default","reason":"limit_hit"}}
← {"jsonrpc":"2.0","id":17,"result":{"handoff":{"handoffId":"hof_01JF41B2C3D4E5F6G7H8J9K0M1","sourceSessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","sourceAgent":"claude","sourceAgentSessionId":"6f1c2b8e-3d0a-4c55-9a1e-2b7c9d4e8f10","targetAgent":"codex","targetProfileId":"prf_default","reason":"limit_hit","status":"draft","worktreePath":"C:\\src\\shop\\.claude\\worktrees\\cart-fix","branch":"worktree-cart-fix","headCommit":"a1b2c3d","dirtyCount":7,"packageDir":"C:\\src\\shop\\.claude\\worktrees\\cart-fix\\.switchbay\\handoffs\\hof_01JF41B2C3D4E5F6G7H8J9K0M1","launchPrompt":"Read .switchbay/handoffs/hof_01JF41B2C3D4E5F6G7H8J9K0M1/HANDOFF.md and continue the task it describes. First restate the task and the next step.","summaryRequested":false,"summaryCaptured":false,"createdAt":1765188000000},
 "preview":"# Handoff hof_01JF41B2C3D4E5F6G7H8J9K0M1\n\n…"}}
→ {"jsonrpc":"2.0","id":18,"method":"handoff.launch","params":{"handoffId":"hof_01JF41B2C3D4E5F6G7H8J9K0M1","confirmDirty":false,"size":{"cols":120,"rows":34}}}
← {"jsonrpc":"2.0","id":18,"error":{"code":-32032,"message":"working tree has uncommitted changes; confirm to continue","data":{"kind":"DirtyTreeNotConfirmed","dirtyCount":7}}}
```

### 6.21 Inventory

- `inventory.scan` Params `{ agent?: AgentId; profileId?: string; repoPath?: string; includeHealthChecks?: boolean }` → `{ operationId }`. Completion via `inventory.updated`. Errors `-32050`.
- `inventory.get` Params `{ agent?; profileId?; repoPath? }` → `{ snapshots: InventorySnapshot[] }` where

```ts
interface InventoryItem { kind: "plugin" | "extension" | "mcp_server" | "skill" | "hook" | "instruction_file" | "subagent" | "command";
  name: string; scope: "user" | "project" | "local" | "plugin" | "managed" | "system" | "extension";
  enabled?: boolean; status?: string; path?: string; origin: string /* command or file it came from */; details?: Record<string, unknown> }
interface InventorySnapshot { snapshotId: string; agent: AgentId; profileId: string; repoPath?: string; takenAt: number;
  items: InventoryItem[]; errors: { origin: string; message: string }[] }
```

### 6.22 Profiles

| Method | Params | Result | Errors |
|---|---|---|---|
| `profile.list` | `{}` | `{ profiles: Profile[] }` | |
| `profile.create` | `{ name; color?; claudeConfigDir?; codexHome?; geminiCliHome?; agyAdcFile?; keepEnv?: string[]; createDirs: boolean }` | `{ profile }` | -32042 |
| `profile.update` | `{ profileId; name?; color?; claudeConfigDir?; codexHome?; geminiCliHome?; agyAdcFile? ("" clears); keepEnv?: string[] }` | `{ profile }` | -32040, -32041 (path change while live), -32042 |
| `profile.delete` | `{ profileId; deleteDirs: boolean; confirmPaths?: string[] }` | `{}` | -32040, -32041 |
| `profile.authStatus` | `{ profileId? }` | `{ profileId; statuses: { agent; state: 'signed_in'\|'signed_out'\|'unknown'; method?; note? }[] }` | -32040 |

`deleteDirs: true` requires `confirmPaths` to equal exactly the set of dirs that would be deleted (UI shows them).

### 6.23 `worktree.list`

Params `{ repoPath }` · Result `{ worktrees: { path, branch?, head, isMain, locked: boolean, prunable: boolean, dirtyCount?: number }[] }` from `git worktree list --porcelain` + `git status --porcelain=v1` per entry (lazy, ≤ 20 entries).

### 6.24 Footprint

- `footprint.baseline` `{ profileId? }` → `{ operationId }`; completion `footprint.completed{kind:"baseline"}`.
- `footprint.check` `{ profileId?; runId? }` → `{ operationId }`; completion `footprint.completed{kind:"check", result: FootprintResult}`.
- `footprint.list` `{ limit? }` → `{ results: FootprintResult[] }`.

```ts
interface FootprintChange { path: string; change: "added" | "modified" | "removed"; attribution: "switchbay" | "agent_or_user" | "excluded";
  fingerprints?: { line: number; text: string }[] }
interface FootprintResult { checkId: string; profileId: string; at: number; baselineAt: number; verdict: "pass" | "fail" | "no_baseline";
  filesChecked: number; changes: FootprintChange[] }
```

### 6.25 Config and UI state

- `config.get` `{}` → `{ config: object /* full config.toml as JSON */; path: string }`.
- `config.set` `{ patch: object }` → `{ config }` · Errors `-32060`. Patch is a JSON merge patch (RFC 7396) on the config object; the daemon validates the merged result and writes `config.toml` atomically (write temp + `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`), preserving comments where possible (`toml_edit` is NOT used; comments in user-edited files are not preserved: documented).
- `ui.focus` `{ sessionId: string | null; windowForeground: boolean }` → `{}`: the UI reports which session is focused in a foreground window (sent on every focus change); the state engine uses it for Done/Idle seen-ness ([06 §4.5](06-state-machine.md#45-done-vs-idle-seen-ness)).
- `ui.state.get` `{ key }` → `{ value: unknown | null }`; `ui.state.set` `{ key; value }` → `{}`. Keys: `layout`, `fleet.sort`, `fleet.filter`, `windows`.

### 6.26 `diag.collect`

Params `{ includeLogs: boolean; includeConfig: boolean }` → `{ text: string }`: versions, OS build, agent table, capability flags, last 200 log lines (redacted), config (redacted). The UI puts it on the clipboard; nothing is uploaded (D3).

### 6.27 WSL ([04 §15](04-session-host.md#15-agents-inside-wsl))

- `wsl.list` `{}` → `{ distributions: { name: string; isDefault: boolean }[] }`, the default one first. Empty without WSL. Starts nothing.
- `wsl.inspect` `{ name: string }` → `{ home: string; agents: AgentInfo[] }`. `home` is the home folder as a Windows path (`\\wsl.localhost\…`). Starts the distribution, which can take up to a minute. Fails with `-32099` when it cannot start.

`session.launch` takes such a folder as `cwd`.

## 7. Notifications (daemon → client)

Sent only for subscribed topics.

| Notification | Topic | Params |
|---|---|---|
| `daemon.synced` | any | `{ topic }` after initial sync |
| `daemon.notice` | notices | `{ level: "info" \| "warn" \| "error"; code: string; message: string; sessionId? }` e.g. `hooks_blocked`, `upgrade_pending`, `db_unavailable` |
| `agents.updated` | agents | `{ agents: AgentInfo[] }` |
| `session.created` | sessions | `{ session: SessionSummary }` |
| `session.updated` | sessions | `{ session: SessionSummary }` (any field change other than state) |
| `session.stateChanged` | sessions | `{ sessionId; state: StateInfo; previous: StateInfo; claim: StateClaimRecord }` |
| `session.exited` | sessions | `{ sessionId; runId; exit: {code, reason, at}; resumable: boolean }` |
| `session.removed` | sessions | `{ sessionId }` |
| `timeline.appended` | `timeline:<id>` / `timeline:*` | `{ events: TimelineEvent[] }` |
| `approval.created` | approvals | `{ approval: Approval }` |
| `approval.resolved` | approvals | `{ approval: Approval }` |
| `quota.updated` | quota | `{ entry: QuotaEntry }` |
| `handoff.updated` | handoffs | `{ handoff: Handoff }` |
| `inventory.updated` | inventory | `{ operationId; snapshot: InventorySnapshot }` |
| `footprint.completed` | footprint | `{ operationId; kind: "baseline" \| "check"; result?: FootprintResult }` |
| `term.snapshotDone` | (stream) | `{ streamId; seq }` |
| `term.closed` | (stream) | `{ streamId; reason: "exited" \| "removed" \| "detached" }` |
| `term.titleChanged` | (stream) | `{ streamId; title }` (OSC 0/2, sanitized) |

Example:

```json
← {"jsonrpc":"2.0","method":"session.stateChanged","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","state":{"state":"needsYou","needsYouKind":"permission","source":"hook","since":1765181200000,"detail":"Bash: npm install","seen":true},"previous":{"state":"working","source":"hook","since":1765181100000,"seen":true},"claim":{"state":"needsYou","needsYouKind":"permission","source":"hook","at":1765181200000,"accepted":true,"detail":"Bash: npm install"}}}
```

## 8. Terminal byte-stream channel

### 8.1 Attach / detach

Up to 32 streams per connection; multiple streams MAY target the same session (e.g. a grid thumbnail and a focused pane). Each stream has its own flow control.

### 8.2 Flow control

- Per stream, the daemon tracks `sent_seq` and `acked_seq`. It stops sending `TERM_OUTPUT` when `sent_seq - acked_seq > 2 MiB` (window). It resumes when acked.
- The UI acks after xterm.js `write(data, callback)` completes, batched at most every 50 ms.
- While a stream is paused, output continues into the daemon ring (the agent is never blocked by a slow UI). If the stream falls more than the ring size behind, the daemon drops pending output for that stream and sends a fresh `TERM_SNAPSHOT` (resync), followed by live output.
- Background thumbnails SHOULD attach with a low-rate mode: `term.attach{..., mode:"thumbnail"}` sends a UTF-8 plain-text snapshot of up to the last eight populated screen rows in `TERM_SNAPSHOT`. Updates occur at most once per two seconds, with no `TERM_OUTPUT` frames. Live attachments receive VT snapshots as described below.

### 8.3 Snapshot format (scrollback replay)

The snapshot is a VT byte stream generated from the daemon's `vt100` mirror that, written into a fresh xterm.js terminal of the same size, reproduces:

1. `ESC c` (RIS) then `ESC [ ? 1049 l` (ensure primary screen).
2. Scrollback lines (oldest first, up to `term.replay_lines`, default 5000), each rendered with SGR attributes (`vt100::Screen::rows_formatted` over the scrollback), separated by `\r\n`.
3. If the alternate screen is active: `ESC [ ? 1049 h` then the alternate screen contents (`contents_formatted`).
4. Otherwise the primary visible screen (`contents_formatted`).
5. Mode restoration (`input_mode_formatted`): application cursor keys (DECCKM `?1`), application keypad, bracketed paste `?2004`, mouse tracking modes `?1000/1002/1003/1006`, focus reporting `?1004`, cursor visibility `?25`.
6. Cursor position (`CUP`) and SGR state (`attributes_formatted`).
7. Title via `OSC 0` (sanitized).

The snapshot MUST NOT contain any query sequence (DA, DSR, OSC `?`), so replaying it into xterm.js cannot trigger replies (and the UI swallows replies anyway, §8.5).

### 8.4 Resize policy

ConPTY has one size. Policy: **last focused attachment wins**. The UI sends `term.resize` only from the focused pane (or when a pane becomes focused). Thumbnails never resize. When a pane is focused at a different size, xterm.js is resized locally first, then `term.resize` is sent.

### 8.5 Who answers terminal queries

Exactly one component answers terminal queries: the **daemon's VT pipeline** ([04 §8](04-session-host.md#8-terminal-query-answering)). The UI MUST suppress xterm.js's built-in replies by registering parser handlers that swallow query sequences:

```ts
// app/src/lib/term/suppressReplies.ts (normative; verbatim from spikes/xterm-suppress, verified against @xterm/xterm 6.0.0)
import type { Terminal, IDisposable } from '@xterm/xterm';
export function suppressReplies(term: Terminal): IDisposable {
  const p = term.parser;
  const swallow = () => true;
  const ds: IDisposable[] = [
    p.registerCsiHandler({ final: 'c' }, swallow),                                   // DA1
    p.registerCsiHandler({ prefix: '>', final: 'c' }, swallow),                      // DA2
    p.registerCsiHandler({ prefix: '=', final: 'c' }, swallow),                      // DA3
    p.registerCsiHandler({ final: 'n' }, swallow),                                   // DSR 5n, CPR 6n
    p.registerCsiHandler({ prefix: '?', final: 'n' }, swallow),                      // DECXCPR, ?996n
    p.registerCsiHandler({ intermediates: '$', final: 'p' }, swallow),               // DECRQM (ANSI)
    p.registerCsiHandler({ prefix: '?', intermediates: '$', final: 'p' }, swallow),  // DECRQM (private)
    p.registerCsiHandler({ prefix: '>', final: 'q' }, swallow),                      // XTVERSION
    p.registerCsiHandler({ prefix: '?', final: 'u' }, swallow),                      // kitty keyboard query
    p.registerCsiHandler({ final: 't' }, (ps) => [11, 13, 14, 15, 16, 18, 19, 20, 21].includes(ps[0] as number)),
    p.registerCsiHandler({ prefix: '?', final: 'h' }, (ps) => ps.length === 1 && ps[0] === 2031),
    p.registerDcsHandler({ intermediates: '$', final: 'q' }, swallow),               // DECRQSS
    p.registerDcsHandler({ intermediates: '+', final: 'q' }, swallow),               // XTGETTCAP
    ...[4, 10, 11, 12, 17, 19].map((id) => p.registerOscHandler(id, (d) => d.split(';').includes('?'))),
    p.registerOscHandler(52, (d) => d.split(';')[1] === '?'),
  ];
  return { dispose: () => ds.forEach((d) => d.dispose()) };
}
```

Rules that go with it: never set the xterm.js `windowOptions` option (window-report replies stay off); keep `vtExtensions.kittyKeyboard` off; register **no** OSC 7501 handler in the UI (OSC 7501 is consumed by the daemon; xterm.js ignores unknown OSCs). The theme reaches agents through `COLORFGBG` ([04 §4](04-session-host.md#4-environment-construction)) and the daemon's OSC 10/11 answers. Regression test VT-07 (`suppressReplies.test.ts`, port of `spikes/xterm-suppress/s23-test.ts`) asserts that `onData` emits nothing for every query in the matrix. Evidence: [windows-conpty.md, xterm.js reply suppression](../research_notes/Unknowns%20resolution/windows-conpty.md#s-23--u-25-suppressing-xtermjs-6-replies).

### 8.6 Input encoding

Bytes from xterm.js `onData` (UTF-8 string → bytes) and `onBinary` (latin1 → bytes) are sent verbatim in `TERM_INPUT`. The daemon does not translate keys (win32-input-mode is not used by the host, except the Codex Shift+Enter fallback of SC-X12; see [04 §7](04-session-host.md#7-keyboard-ime-and-paste)). Shift+Enter / Ctrl+Enter / Alt+Enter are mapped by the UI per agent (`terminal.shift_enter`, [04 §7](04-session-host.md#7-keyboard-ime-and-paste)) before sending.

## 9. Versioning

- `protocolVersion` is `MAJOR.MINOR`. MINOR adds optional fields, methods or notifications (backward compatible). MAJOR changes break.
- The daemon supports exactly one MAJOR. The UI supports its own MAJOR and MAJOR-1 (so a new UI can talk to an old daemon during upgrade, [02 §5.4](02-architecture.md#54-upgrade-without-killing-sessions)).
- Feature detection: `daemon.hello` result `features` lists optional capabilities; clients MUST check features rather than versions for optional behaviour.
- Generated TS types and a JSON Schema (`schemars` 1.2.3) are produced from `sb-protocol` in CI; a golden test fails if the schema changes without a protocol version bump ([13 §6](13-repo-build-release.md#6-testing-strategy)).

## 10. Conformance tests

`crates/sb-ipc/tests/`:

- IPC-01 framing: oversize frame closes connection; split frames across reads reassemble.
- IPC-02 hello timeout 5 s; wrong token; wrong first frame.
- IPC-03 every method in this document round-trips with the example params (examples are extracted from this markdown by a test helper and validated against the JSON Schema).
- IPC-04 flow control: daemon stops at 2 MiB unacked; resync snapshot after ring overflow.
- IPC-05 squatting: a fake server not under `<data>\bin` is rejected by the client.
