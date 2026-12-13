//! Fake Codex app-server supporting `ws://127.0.0.1`, Win32 `AF_UNIX`, and `proxy --sock <path>`.

use crate::TestkitError;
use futures_util::{SinkExt, StreamExt};
use sb_ipc::af_unix::{UnixSocketListener, UnixSocketStream, bridge_to_tokio};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, broadcast, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode};

/// Fake thread seeded into `thread/loaded/list`.
#[derive(Debug, Clone)]
pub struct FakeThread {
    /// Thread identifier.
    pub id: String,
    /// Thread working directory.
    pub cwd: String,
}

/// Listener transport mode for [`serve`].
#[derive(Debug, Clone)]
pub enum AppServerTransport {
    /// Loopback WebSocket listener with optional lowercase hex SHA-256 bearer check.
    Ws {
        bind_addr: SocketAddr,
        token_sha256: Option<String>,
    },
    /// Win32 `AF_UNIX` WebSocket listener (`unix://<path>`).
    Unix(PathBuf),
}

/// Configuration for the fake Codex app-server.
#[derive(Debug, Clone)]
pub struct AppServerConfig {
    /// WebSocket or `AF_UNIX` listener configuration.
    pub transport: AppServerTransport,
    /// Seed threads returned by `thread/loaded/list`.
    pub threads: Vec<FakeThread>,
    /// Emit an `item/commandExecution/requestApproval` right after `thread/resume`.
    pub emit_approval_on_resume: bool,
    /// Reply with rate limits on `account/rateLimits/read`.
    pub emit_rate_limits_on_read: bool,
    /// Codex 0.177: `thread/resume` fails with "no rollout found" until the thread's first
    /// turn, which the fake starts 6 s after the first failed resume (announced to other
    /// clients only as `thread/status/changed`).
    pub rollout_after_turn: bool,
}

#[derive(Default)]
struct ServerState {
    next_request_id: i64,
    pending_requests: HashMap<i64, String>,
    resolved_requests: HashSet<i64>,
    threads: HashMap<String, FakeThread>,
    rolled_out: HashSet<String>,
    turn_scheduled: HashSet<String>,
}

/// Starts the fake Codex app-server and serves clients until shutdown.
///
/// # Errors
/// Returns [`TestkitError`] if binding the configured transport fails.
pub async fn serve(
    config: AppServerConfig,
    ready_tx: Option<oneshot::Sender<Option<SocketAddr>>>,
) -> Result<(), TestkitError> {
    let mut threads = HashMap::new();
    for t in &config.threads {
        threads.insert(t.id.clone(), t.clone());
    }
    let state = Arc::new(Mutex::new(ServerState {
        next_request_id: 100,
        pending_requests: HashMap::new(),
        resolved_requests: HashSet::new(),
        threads,
        rolled_out: HashSet::new(),
        turn_scheduled: HashSet::new(),
    }));
    let (bcast_tx, _) = broadcast::channel::<String>(64);

    match config.transport.clone() {
        AppServerTransport::Ws {
            bind_addr,
            token_sha256,
        } => {
            let listener = TcpListener::bind(bind_addr).await?;
            let bound = listener.local_addr()?;
            if let Some(tx) = ready_tx {
                let _ = tx.send(Some(bound));
            }
            loop {
                let (tcp, _) = listener.accept().await?;
                let expected_hash = token_sha256.clone();
                let st = Arc::clone(&state);
                let tx = bcast_tx.clone();
                let cfg = config.clone();
                tokio::spawn(async move {
                    let ws_res = tokio_tungstenite::accept_hdr_async(
                        tcp,
                        move |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
                            check_bearer_token(req, resp, expected_hash.as_deref())
                        },
                    )
                    .await;
                    if let Ok(ws) = ws_res {
                        let _ = handle_ws_client(ws, cfg, st, tx).await;
                    }
                });
            }
        }
        AppServerTransport::Unix(sock_path) => {
            let listener = UnixSocketListener::bind(&sock_path)?;
            if let Some(tx) = ready_tx {
                let _ = tx.send(None);
            }
            let (conn_tx, mut conn_rx) = tokio::sync::mpsc::channel(16);
            std::thread::Builder::new()
                .name("sb-fake-codex-unix-accept".to_string())
                .spawn(move || {
                    while let Ok(stream) = listener.accept() {
                        if conn_tx.blocking_send(stream).is_err() {
                            break;
                        }
                    }
                })?;
            while let Some(stream) = conn_rx.recv().await {
                let duplex = bridge_to_tokio(stream);
                let st = Arc::clone(&state);
                let tx = bcast_tx.clone();
                let cfg = config.clone();
                tokio::spawn(async move {
                    if let Ok(ws) = tokio_tungstenite::accept_async(duplex).await {
                        let _ = handle_ws_client(ws, cfg, st, tx).await;
                    }
                });
            }
            Ok(())
        }
    }
}

#[allow(clippy::result_large_err)]
fn check_bearer_token(
    req: &Request,
    resp: Response,
    expected_sha256: Option<&str>,
) -> Result<Response, ErrorResponse> {
    let Some(expected) = expected_sha256 else {
        return Ok(resp);
    };
    let provided = req
        .headers()
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));
    if let Some(token) = provided
        && sb_ipc::security::sha256_hex(token.as_bytes()).eq_ignore_ascii_case(expected)
    {
        return Ok(resp);
    }
    let mut reject = ErrorResponse::new(Some("unauthorized".to_string()));
    *reject.status_mut() = StatusCode::UNAUTHORIZED;
    reject
        .headers_mut()
        .insert("WWW-Authenticate", HeaderValue::from_static("Bearer"));
    Err(reject)
}

async fn handle_ws_client<S>(
    ws: tokio_tungstenite::WebSocketStream<S>,
    config: AppServerConfig,
    state: Arc<Mutex<ServerState>>,
    bcast_tx: broadcast::Sender<String>,
) -> Result<(), TestkitError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sink, mut stream) = ws.split();
    let mut bcast_rx = bcast_tx.subscribe();
    let (direct_tx, mut direct_rx) = tokio::sync::mpsc::channel::<String>(32);

    let writer = tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(msg) = direct_rx.recv() => {
                    if sink.send(Message::Text(msg.into())).await.is_err() {
                        break;
                    }
                }
                Ok(msg) = bcast_rx.recv() => {
                    if sink.send(Message::Text(msg.into())).await.is_err() {
                        break;
                    }
                }
                else => break,
            }
        }
    });

    while let Some(frame) = stream.next().await {
        let Ok(msg) = frame else { break };
        let Message::Text(text) = msg else { continue };
        let Ok(val) = serde_json::from_str::<Value>(&text) else {
            continue;
        };

        if let Some(method) = val.get("method").and_then(Value::as_str) {
            let id = val.get("id").cloned();
            let params = val.get("params").cloned().unwrap_or(Value::Null);
            handle_method(method, id, &params, &config, &state, &direct_tx, &bcast_tx).await;
        } else if let Some(resp_id) = val.get("id").and_then(Value::as_i64) {
            #[cfg(debug_assertions)]
            log_approval_response(resp_id, &val["result"]["decision"]);
            // Client responding to a pending server request (first answer wins).
            let resolved_thread = {
                let mut guard = state.lock().await;
                if guard.resolved_requests.contains(&resp_id) {
                    None
                } else if let Some(thread_id) = guard.pending_requests.remove(&resp_id) {
                    guard.resolved_requests.insert(resp_id);
                    Some(thread_id)
                } else {
                    None
                }
            };
            if let Some(thread_id) = resolved_thread {
                let resolved_note = json!({
                    "method": "serverRequest/resolved",
                    "params": { "threadId": thread_id, "requestId": resp_id }
                });
                let _ = bcast_tx.send(resolved_note.to_string());
            }
        }
    }

    writer.abort();
    Ok(())
}

async fn handle_method(
    method: &str,
    id: Option<Value>,
    params: &Value,
    config: &AppServerConfig,
    state: &Arc<Mutex<ServerState>>,
    direct_tx: &tokio::sync::mpsc::Sender<String>,
    bcast_tx: &broadcast::Sender<String>,
) {
    match method {
        "initialize" => {
            if let Some(id) = id {
                let reply = json!({
                    "id": id,
                    "result": {
                        "userAgent": "fake-codex/0.177.1",
                        "codexHome": std::env::var("CODEX_HOME").unwrap_or_else(|_| "C:\\temp\\codex".to_string()),
                        "platformFamily": "windows",
                        "platformOs": "windows"
                    }
                });
                let _ = direct_tx.send(reply.to_string()).await;
            }
        }
        "initialized" => {}
        "thread/loaded/list" => {
            if let Some(id) = id {
                let guard = state.lock().await;
                let mut ids: Vec<String> = guard.threads.keys().cloned().collect();
                ids.sort();
                let reply = json!({
                    "id": id,
                    "result": { "data": ids, "nextCursor": Value::Null }
                });
                let _ = direct_tx.send(reply.to_string()).await;
            }
        }
        "thread/resume" => {
            handle_thread_resume(id, params, config, state, direct_tx, bcast_tx).await;
        }
        "account/rateLimits/read" => {
            if let Some(id) = id
                && config.emit_rate_limits_on_read
            {
                let reply = json!({
                    "id": id,
                    "result": {
                        "rateLimits": {
                            "limitId": "codex",
                            "limitName": "Codex",
                            "primary": { "usedPercent": 12, "windowDurationMins": 300, "resetsAt": 1_800_000_000_i64 },
                            "secondary": Value::Null,
                            "credits": Value::Null,
                            "planType": "plus",
                            "rateLimitReachedType": Value::Null
                        }
                    }
                });
                let _ = direct_tx.send(reply.to_string()).await;
                #[cfg(debug_assertions)]
                if std::env::var_os("SB_TESTKIT_CODEX_QUOTA_UPDATES").is_some() {
                    let thread = config.threads.first().map(|thread| thread.id.clone());
                    let notify = direct_tx.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                        let limit = json!({"method":"account/rateLimits/updated", "params":{"rateLimits":{
                            "limitId":"codex", "primary":{"usedPercent":96,"windowDurationMins":300}, "planType":"plus",
                        }}});
                        let _ = notify.send(limit.to_string()).await;
                        if let Some(thread) = thread {
                            let usage = json!({"method":"thread/tokenUsage/updated", "params":{
                                "threadId":thread, "turnId":"turn_1", "tokenUsage":{"total":{
                                    "inputTokens":300,"cachedInputTokens":80,"outputTokens":123,
                                }},
                            }});
                            let _ = notify.send(usage.to_string()).await;
                        }
                    });
                }
            }
        }
        _ => {
            if let Some(id) = id {
                let reply = json!({ "id": id, "result": {} });
                let _ = direct_tx.send(reply.to_string()).await;
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
async fn handle_thread_resume(
    id: Option<Value>,
    params: &Value,
    config: &AppServerConfig,
    state: &Arc<Mutex<ServerState>>,
    direct_tx: &tokio::sync::mpsc::Sender<String>,
    bcast_tx: &broadcast::Sender<String>,
) {
    let thread_id = params
        .get("threadId")
        .and_then(Value::as_str)
        .unwrap_or("thr_01")
        .to_string();
    let thread = {
        let guard = state.lock().await;
        guard
            .threads
            .get(&thread_id)
            .cloned()
            .unwrap_or(FakeThread {
                id: thread_id.clone(),
                cwd: "C:\\repo".to_string(),
            })
    };
    if config.rollout_after_turn {
        let mut guard = state.lock().await;
        if !guard.rolled_out.contains(&thread.id) {
            if guard.threads.contains_key(&thread.id)
                && guard.turn_scheduled.insert(thread.id.clone())
            {
                let state = Arc::clone(state);
                let bcast = bcast_tx.clone();
                let thread_id = thread.id.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                    state.lock().await.rolled_out.insert(thread_id.clone());
                    // Measured on 0.177.1: a client not subscribed to the thread gets
                    // `thread/status/changed`, never `turn/started`.
                    let started = json!({"method":"thread/status/changed", "params":{
                        "threadId": thread_id, "status": {"type":"active", "activeFlags":[]},
                    }});
                    let _ = bcast.send(started.to_string());
                    // A second thread with no turn: its subscription keeps failing, which
                    // must not undo the working one.
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    let empty = json!({"method":"thread/started", "params":{"thread":{
                        "id": "01bf4e2c-c860-49ef-9eca-406754361cf6", "cwd": "C:\\repo",
                    }}});
                    let _ = bcast.send(empty.to_string());
                });
            }
            drop(guard);
            if let Some(id) = id {
                let reply = json!({"id": id, "error": {
                    "code": -32600,
                    "message": format!("no rollout found for thread id {}", thread.id),
                }});
                let _ = direct_tx.send(reply.to_string()).await;
            }
            return;
        }
    }
    if let Some(id) = id {
        let reply = json!({
            "id": id,
            "result": {
                "thread": {
                    "id": thread.id,
                    "cwd": thread.cwd,
                    "status": { "type": "active", "activeFlags": [] }
                },
                "cwd": thread.cwd
            }
        });
        let _ = direct_tx.send(reply.to_string()).await;
    }
    if config.emit_approval_on_resume {
        let req_id = {
            let mut guard = state.lock().await;
            let req_id = guard.next_request_id;
            guard.next_request_id += 1;
            guard.pending_requests.insert(req_id, thread.id.clone());
            req_id
        };
        let status_note = json!({
            "method": "thread/status/changed",
            "params": {
                "threadId": thread.id,
                "status": { "type": "active", "activeFlags": ["waitingOnApproval"] }
            }
        });
        let _ = direct_tx.send(status_note.to_string()).await;
        if std::env::var_os("SB_TESTKIT_CODEX_PERMISSIONS_ONLY").is_some() {
            // A lone permissions request: Switchbay can only point at the pane.
            let permissions = json!({"id":req_id,"method":"item/permissions/requestApproval",
                "params":{"threadId":thread.id, "turnId":"turn_1","itemId":"fake_permission"}});
            let _ = direct_tx.send(permissions.to_string()).await;
            return;
        }
        let approval_req = json!({
            "id": req_id,
            "method": "item/commandExecution/requestApproval",
            "params": {
                "kind": "command",
                "threadId": thread.id,
                "turnId": "turn_1",
                "itemId": "call_1",
                "startedAtMs": 1_765_300_000_000_u64,
                "environmentId": Value::Null,
                "reason": "Run unit tests",
                "command": "cargo test",
                "cwd": thread.cwd,
                "commandActions": []
            }
        });
        let _ = direct_tx.send(approval_req.to_string()).await;
        #[cfg(debug_assertions)]
        if std::env::var_os("SB_TESTKIT_CODEX_APPROVAL_LOG").is_some() {
            let file_id = fixture_approval(state, &thread.id).await;
            let item = json!({
                "method":"item/started", "params":{"threadId":thread.id,"item":{
                    "type":"fileChange","id":"fake_file","changes":[{"path":"temp.txt","kind":"add"}],
                }}
            });
            let _ = direct_tx.send(item.to_string()).await;
            let file = json!({"id":file_id,"method":"item/fileChange/requestApproval","params":{
                "threadId":thread.id,"turnId":"turn_1","itemId":"fake_file","reason":"fake file change",
            }});
            let _ = direct_tx.send(file.to_string()).await;
            let stdin_id = fixture_approval(state, &thread.id).await;
            let stdin = json!({"id":stdin_id,"method":"item/commandExecution/requestApproval","params":{
                "threadId":thread.id,"turnId":"turn_1","itemId":"fake_stdin","kind":"writeStdin",
                "command":"fake stdin",
            }});
            let _ = direct_tx.send(stdin.to_string()).await;
            let permissions_id = fixture_approval(state, &thread.id).await;
            let permissions = json!({"id":permissions_id,"method":"item/permissions/requestApproval",
                "params":{"threadId":thread.id, "turnId":"turn_1","itemId":"fake_permission"}});
            let _ = direct_tx.send(permissions.to_string()).await;
            if let Some(path) = std::env::var_os("SB_TESTKIT_CODEX_NATIVE_RESULT") {
                let bcast = bcast_tx.clone();
                let state = Arc::clone(state);
                let thread = thread.id.clone();
                tokio::spawn(async move {
                    for _ in 0..500 {
                        if Path::new(&path).is_file() {
                            let mut state = state.lock().await;
                            if state.pending_requests.remove(&stdin_id).is_some() {
                                state.resolved_requests.insert(stdin_id);
                                let note = json!({"method":"serverRequest/resolved",
                                    "params":{"threadId":thread,"requestId":stdin_id}});
                                let _ = bcast.send(note.to_string());
                            }
                            return;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                });
            }
        }
    }
}

#[cfg(debug_assertions)]
async fn fixture_approval(state: &Arc<Mutex<ServerState>>, thread: &str) -> i64 {
    let mut guard = state.lock().await;
    let id = guard.next_request_id;
    guard.next_request_id += 1;
    guard.pending_requests.insert(id, thread.into());
    id
}

#[cfg(debug_assertions)]
fn log_approval_response(id: i64, decision: &Value) {
    use std::io::Write as _;
    if let Some(path) = std::env::var_os("SB_TESTKIT_CODEX_APPROVAL_LOG")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(file, "{}", json!({"id":id,"decision":decision}));
    }
}

/// Bridges stdin/stdout to an `AF_UNIX` app-server socket (`codex app-server proxy --sock <path>`).
///
/// # Errors
/// Returns [`TestkitError`] if connecting to `sock_path` or spawning the proxy thread fails.
pub fn run_proxy_sync(sock_path: &Path) -> Result<(), TestkitError> {
    let stream = UnixSocketStream::connect(sock_path)?;
    let mut sock_in = stream.clone();
    let mut sock_out = stream.clone();

    let t_in = std::thread::Builder::new()
        .name("sb-proxy-stdin".to_string())
        .spawn(move || {
            let mut stdin = std::io::stdin().lock();
            let mut buf = [0_u8; 8192];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = sock_in.shutdown_both();
                        break;
                    }
                    Ok(n) => {
                        if sock_in.write_all(&buf[..n]).is_err() {
                            let _ = sock_in.shutdown_both();
                            break;
                        }
                    }
                }
            }
        })?;

    let mut stdout = std::io::stdout().lock();
    let mut buf = [0_u8; 8192];
    loop {
        match sock_out.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if stdout.write_all(&buf[..n]).is_err() || stdout.flush().is_err() {
                    break;
                }
            }
        }
    }
    let _ = stream.shutdown_both();
    let _ = t_in.join();
    Ok(())
}
