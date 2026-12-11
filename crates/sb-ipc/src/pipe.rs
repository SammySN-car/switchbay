//! Named-pipe server listener (first instance, user-only SDDL, reject remote) & client (`03 §1–4`).

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use sb_protocol::{
    ClientKind, DaemonHelloParams, DaemonHelloResult, DaemonSubscribeParams, DaemonSubscribeResult,
    JsonRpcError, JsonRpcNotification, JsonRpcRequest, JsonRpcResponse, PROTOCOL_MAJOR,
    PROTOCOL_VERSION, RpcErrorKind,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;
use tokio::io::{WriteHalf, split};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, PipeMode, ServerOptions,
};
use tokio::sync::{Mutex, mpsc};
use windows::Win32::Foundation::HANDLE;

use crate::frame::{Frame, FrameError, read_frame, write_frame};
use crate::security::{
    OwnedSecurityAttributes, SecurityError, constant_time_eq, current_user_sid,
    inspect_handle_dacl_sddl, user_pipe_sddl, verify_pipe_server_exact,
};

/// Default client hello deadline (`03 §3`: 5 s).
pub const DEFAULT_HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum simultaneous pipe instances (`03 §1`: 16).
pub const MAX_PIPE_INSTANCES: usize = 16;
const TERMINAL_QUEUE_FRAMES: usize = 16;
static NEXT_CONNECTION_ID: AtomicU64 = AtomicU64::new(1);
/// `ERROR_PIPE_BUSY` Win32 code.
const ERROR_PIPE_BUSY: i32 = 231;

/// Returns the normative pipe name `\\.\pipe\switchbay-<user-sid>`.
///
/// # Errors
/// Returns [`SecurityError`] if querying the current user SID fails.
pub fn default_pipe_name() -> Result<String, SecurityError> {
    let sid = current_user_sid()?;
    Ok(format!(r"\\.\pipe\switchbay-{sid}"))
}

/// Named-pipe transport and RPC errors.
#[derive(Debug, Error)]
pub enum IpcError {
    /// Win32 security or SID error.
    #[error("security error: {0}")]
    Security(#[from] SecurityError),
    /// Wire framing error.
    #[error("frame error: {0}")]
    Frame(#[from] FrameError),
    /// I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON serialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// Server rejected connection or timed out during hello.
    #[error("connection closed: {0}")]
    Closed(&'static str),
    /// Remote JSON-RPC error returned by daemon.
    #[error("RPC error {}: {}", .0.code, .0.message)]
    Rpc(JsonRpcError),
}

/// Trait implemented by daemon RPC dispatcher for incoming requests & terminal frames.
pub trait RpcHandler: Send + Sync + 'static {
    /// Dispatches a JSON-RPC request method (`id`, `method`, `params`) after `daemon.hello` & `daemon.subscribe`.
    ///
    /// # Errors
    /// Returns [`JsonRpcError`] for method-specific failures.
    fn handle_request(
        &self,
        conn: &ConnectionHandle,
        method: &str,
        params: Value,
    ) -> Result<Value, JsonRpcError>;

    /// Handles an incoming `TERM_INPUT` binary frame.
    fn on_term_input(&self, _conn: &ConnectionHandle, _stream_id: u32, _bytes: Bytes) {}

    /// Handles an incoming `TERM_ACK` binary frame.
    fn on_term_ack(&self, _conn: &ConnectionHandle, _stream_id: u32, _acked_seq: u64) {}

    /// Starts work whose first frame must follow a successful RPC reply.
    fn after_response(&self, _conn: &ConnectionHandle, _method: &str, _result: &Value) {}

    /// Releases all work owned by the authenticated connection.
    fn on_disconnect(&self, _conn: &ConnectionHandle) {}

    /// Runs after a successful `daemon.subscribe` reply was queued, with the now-active topic
    /// set (`03 §6.3`: the initial sync for `sessions` follows the reply).
    fn on_subscribe(&self, _conn: &ConnectionHandle, _topics: &[String]) {}
}

/// Queued priority writer handle (`JsonResponse` > `JsonNotification` > `TermFrame`, `03 §2`).
#[derive(Clone)]
pub struct ConnectionHandle {
    id: u64,
    client_kind: Arc<OnceLock<ClientKind>>,
    connected: Arc<AtomicBool>,
    tx_high: mpsc::UnboundedSender<Frame>,
    tx_mid: mpsc::UnboundedSender<Frame>,
    tx_low: mpsc::Sender<TerminalFrame>,
    subscriptions: Arc<Mutex<HashSet<String>>>,
}

impl ConnectionHandle {
    /// Identifies the authenticated pipe instance for connection-local stream IDs.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Returns whether the authenticated UI connection can still receive frames.
    #[must_use]
    pub fn is_ui(&self) -> bool {
        self.client_kind.get() == Some(&ClientKind::Ui)
            && self.connected.load(Ordering::Acquire)
            && !self.tx_high.is_closed()
    }

    /// Enqueues a JSON-RPC response at highest writer priority.
    pub fn send_response(&self, resp: &JsonRpcResponse) {
        if let Ok(bytes) = serde_json::to_vec(resp) {
            let _ = self.tx_high.send(Frame::Json(Bytes::from(bytes)));
        }
    }

    /// Enqueues a JSON-RPC notification at medium priority.
    pub fn send_notification(&self, method: &str, params: Value) {
        if let Some(frame) = notification_frame(method, params) {
            let _ = self.tx_mid.send(frame);
        }
    }

    /// Enqueues a `TERM_OUTPUT` or `TERM_SNAPSHOT` frame at terminal priority.
    pub fn send_term_frame(&self, frame: Frame) {
        let _ = self.tx_low.try_send(TerminalFrame {
            frame,
            cancelled: None,
        });
    }

    /// Creates an ordered terminal sender for one attachment.
    #[must_use]
    pub fn terminal_sender(&self) -> TerminalSender {
        TerminalSender {
            queue: self.tx_low.clone(),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns subscribed notification topics on this connection.
    pub async fn subscriptions(&self) -> HashSet<String> {
        self.subscriptions.lock().await.clone()
    }
}

struct TerminalFrame {
    frame: Frame,
    cancelled: Option<Arc<AtomicBool>>,
}

/// A single attachment's frames, ordered with its snapshot completion notification.
#[derive(Clone)]
pub struct TerminalSender {
    queue: mpsc::Sender<TerminalFrame>,
    cancelled: Arc<AtomicBool>,
}

impl TerminalSender {
    /// Queues a frame for this attachment, waiting only in its sender task.
    pub async fn send_frame(&self, frame: Frame) -> bool {
        if self.cancelled.load(Ordering::Relaxed) {
            return false;
        }
        self.queue
            .send(TerminalFrame {
                frame,
                cancelled: Some(Arc::clone(&self.cancelled)),
            })
            .await
            .is_ok()
    }

    /// Queues a terminal notification behind all previously queued frames for the attachment.
    pub async fn send_notification(&self, method: &str, params: Value) -> bool {
        let Some(frame) = notification_frame(method, params) else {
            return false;
        };
        self.send_frame(frame).await
    }

    /// Skips remaining queued frames when the attachment is detached.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn notification_frame(method: &str, params: Value) -> Option<Frame> {
    let note = JsonRpcNotification {
        jsonrpc: "2.0".to_string(),
        method: method.to_string(),
        params,
    };
    serde_json::to_vec(&note)
        .ok()
        .map(|bytes| Frame::Json(Bytes::from(bytes)))
}

/// Server configuration for [`NamedPipeServerListener`].
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Expected 43-char daemon token checked in constant time during `daemon.hello`.
    pub token: String,
    /// Deadline awaiting `daemon.hello` (`DEFAULT_HELLO_TIMEOUT` = 5 s).
    pub hello_timeout: Duration,
    /// Daemon version string returned in `DaemonHelloResult`.
    pub daemon_version: String,
    /// Features advertised in `DaemonHelloResult`.
    pub features: Vec<String>,
}

/// Bound Win32 named-pipe listener holding the first pipe instance (`anti-squatting`).
pub struct NamedPipeServerListener {
    pipe_name: String,
    first_instance: NamedPipeServer,
    sddl: String,
    active_clients: Arc<AtomicU32>,
}

impl NamedPipeServerListener {
    /// Binds `pipe_name` with `first_pipe_instance(true)`, `reject_remote_clients(true)`,
    /// and user-only SDDL `D:P(A;;GA;;;<user-sid>)`.
    ///
    /// # Errors
    /// Returns [`IpcError`] if binding fails (including if another instance already squats on `pipe_name`).
    pub fn bind(pipe_name: &str) -> Result<Self, IpcError> {
        let sid = current_user_sid()?;
        let sddl = user_pipe_sddl(&sid);
        let first_instance = create_pipe_instance(pipe_name, &sddl, true)?;
        Ok(Self {
            pipe_name: pipe_name.to_string(),
            first_instance,
            sddl,
            active_clients: Arc::new(AtomicU32::new(0)),
        })
    }

    /// Inspects the live Win32 DACL SDDL directly off the bound pipe handle.
    ///
    /// # Errors
    /// Returns [`IpcError`] if querying security info fails.
    pub fn inspect_dacl_sddl(&self) -> Result<String, IpcError> {
        use std::os::windows::io::AsRawHandle;
        let raw = self.first_instance.as_raw_handle();
        Ok(inspect_handle_dacl_sddl(HANDLE(raw))?)
    }

    /// Returns the expected SDDL string `D:P(A;;GA;;;<sid>)`.
    #[must_use]
    pub fn expected_sddl(&self) -> &str {
        &self.sddl
    }

    /// Returns a shared atomic counter tracking active connected clients (`C-02` idle exit).
    #[must_use]
    pub fn active_clients_counter(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.active_clients)
    }

    /// Runs the accept loop until `shutdown_rx` signals, serving each client concurrently.
    ///
    /// # Errors
    /// Returns [`IpcError`] if creating subsequent pipe instances fails.
    pub async fn run(
        self,
        cfg: Arc<ServerConfig>,
        handler: Arc<dyn RpcHandler>,
        mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    ) -> Result<(), IpcError> {
        let mut current = self.first_instance;
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        return Ok(());
                    }
                }
                res = current.connect() => {
                    res?;
                    let pipe = current;
                    current = create_pipe_instance(&self.pipe_name, &self.sddl, false)?;
                    let cfg_c = Arc::clone(&cfg);
                    let handler_c = Arc::clone(&handler);
                    let active = Arc::clone(&self.active_clients);
                    tokio::spawn(async move {
                        active.fetch_add(1, Ordering::SeqCst);
                        serve_connection(pipe, cfg_c, handler_c).await;
                        active.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            }
        }
    }
}

fn create_pipe_instance(
    pipe_name: &str,
    sddl: &str,
    first: bool,
) -> Result<NamedPipeServer, IpcError> {
    let mut sa = OwnedSecurityAttributes::from_sddl(sddl)?;
    let mut opts = ServerOptions::new();
    opts.pipe_mode(PipeMode::Byte)
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .in_buffer_size(65536)
        .out_buffer_size(65536)
        .max_instances(MAX_PIPE_INSTANCES);

    let sa_ptr = (&raw mut sa.attrs).cast();
    // SAFETY: `sa.attrs` and its underlying security descriptor remain valid for this synchronous call.
    let server = unsafe { opts.create_with_security_attributes_raw(pipe_name, sa_ptr) }?;
    Ok(server)
}

async fn spawn_priority_writer(
    mut writer: WriteHalf<NamedPipeServer>,
    mut rx_high: mpsc::UnboundedReceiver<Frame>,
    mut rx_mid: mpsc::UnboundedReceiver<Frame>,
    mut rx_low: mpsc::Receiver<TerminalFrame>,
) {
    loop {
        let next = tokio::select! {
            biased;
            f = rx_high.recv() => f,
            f = rx_mid.recv() => f,
            f = rx_low.recv() => match f {
                Some(item) if item.cancelled.as_ref().is_none_or(|flag| !flag.load(Ordering::Relaxed)) => Some(item.frame),
                Some(_) => continue,
                None => None,
            },
        };
        let Some(frame) = next else {
            break;
        };
        if write_frame(&mut writer, &frame).await.is_err() {
            break;
        }
    }
}

async fn serve_connection(
    pipe: NamedPipeServer,
    cfg: Arc<ServerConfig>,
    handler: Arc<dyn RpcHandler>,
) {
    let (mut reader, writer) = split(pipe);
    let (tx_high, rx_high) = mpsc::unbounded_channel();
    let (tx_mid, rx_mid) = mpsc::unbounded_channel();
    let (tx_low, rx_low) = mpsc::channel(TERMINAL_QUEUE_FRAMES);

    let writer_task = tokio::spawn(spawn_priority_writer(writer, rx_high, rx_mid, rx_low));
    let conn = ConnectionHandle {
        id: NEXT_CONNECTION_ID.fetch_add(1, Ordering::Relaxed),
        client_kind: Arc::new(OnceLock::new()),
        connected: Arc::new(AtomicBool::new(true)),
        tx_high,
        tx_mid,
        tx_low,
        subscriptions: Arc::new(Mutex::new(HashSet::new())),
    };

    let mut buf = bytes::BytesMut::with_capacity(8192);
    if !authenticate_hello(&mut reader, &mut buf, &cfg, &conn).await {
        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(conn);
        let _ = writer_task.await;
        return;
    }

    // Step 2: Authenticated message loop.
    loop {
        let Ok(Some(frame)) = read_frame(&mut reader, &mut buf).await else {
            break;
        };
        match frame {
            Frame::Json(raw) => match serde_json::from_slice::<JsonRpcRequest>(&raw) {
                Ok(rpc_req) => dispatch_authenticated_rpc(&conn, &handler, rpc_req).await,
                Err(_) => {
                    conn.send_response(&err_resp(-1, RpcErrorKind::ParseError, "invalid JSON-RPC"));
                }
            },
            Frame::TermInput { stream_id, bytes } => handler.on_term_input(&conn, stream_id, bytes),
            Frame::TermAck {
                stream_id,
                acked_seq,
            } => handler.on_term_ack(&conn, stream_id, acked_seq),
            Frame::TermOutput { .. } | Frame::TermSnapshot { .. } => {}
        }
    }

    conn.connected.store(false, Ordering::Release);
    handler.on_disconnect(&conn);
    writer_task.abort();
    let _ = writer_task.await;
}

async fn authenticate_hello(
    reader: &mut tokio::io::ReadHalf<NamedPipeServer>,
    buf: &mut bytes::BytesMut,
    cfg: &ServerConfig,
    conn: &ConnectionHandle,
) -> bool {
    let hello_res = tokio::time::timeout(cfg.hello_timeout, read_frame(reader, buf)).await;
    let Ok(Ok(Some(Frame::Json(hello_bytes)))) = hello_res else {
        tracing::warn!("ipc client closed before valid hello frame");
        return false;
    };

    let Ok(req) = serde_json::from_slice::<JsonRpcRequest>(&hello_bytes) else {
        conn.send_response(&err_resp(
            -1,
            RpcErrorKind::ParseError,
            "invalid hello JSON",
        ));
        return false;
    };
    if req.method != "daemon.hello" {
        conn.send_response(&err_resp(
            req.id,
            RpcErrorKind::Unauthorized,
            "first request must be daemon.hello",
        ));
        return false;
    }

    let Ok(hello_params) = serde_json::from_value::<DaemonHelloParams>(req.params) else {
        conn.send_response(&err_resp(
            req.id,
            RpcErrorKind::InvalidParams,
            "bad hello params",
        ));
        return false;
    };

    if !constant_time_eq(hello_params.token.as_bytes(), cfg.token.as_bytes()) {
        conn.send_response(&err_resp(
            req.id,
            RpcErrorKind::Unauthorized,
            "invalid token",
        ));
        return false;
    }

    let major_ok = hello_params
        .protocol_version
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        == Some(PROTOCOL_MAJOR);
    if !major_ok {
        conn.send_response(&err_resp(
            req.id,
            RpcErrorKind::VersionMismatch,
            "unsupported protocol major",
        ));
        return false;
    }

    let _ = conn.client_kind.set(hello_params.client_kind);
    let started_at = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis()),
    )
    .unwrap_or(0);
    let hello_reply = DaemonHelloResult {
        protocol_version: PROTOCOL_VERSION.to_string(),
        daemon_version: cfg.daemon_version.clone(),
        daemon_pid: std::process::id(),
        started_at,
        features: cfg.features.clone(),
    };
    conn.send_response(&ok_resp(
        req.id,
        serde_json::to_value(hello_reply).unwrap_or(Value::Null),
    ));
    true
}

async fn dispatch_authenticated_rpc(
    conn: &ConnectionHandle,
    handler: &Arc<dyn RpcHandler>,
    req: JsonRpcRequest,
) {
    if req.method == "daemon.subscribe" {
        if let Ok(p) = serde_json::from_value::<DaemonSubscribeParams>(req.params) {
            {
                let mut subs = conn.subscriptions.lock().await;
                subs.clear();
                for t in &p.topics {
                    subs.insert(t.clone());
                }
            }
            let res = DaemonSubscribeResult {
                topics: p.topics.clone(),
            };
            conn.send_response(&ok_resp(
                req.id,
                serde_json::to_value(res).unwrap_or(Value::Null),
            ));
            handler.on_subscribe(conn, &p.topics);
        } else {
            conn.send_response(&err_resp(
                req.id,
                RpcErrorKind::InvalidParams,
                "invalid daemon.subscribe params",
            ));
        }
        return;
    }

    match handler.handle_request(conn, &req.method, req.params) {
        Ok(result) => {
            let response = ok_resp(req.id, result);
            conn.send_response(&response);
            if let Some(result) = &response.result {
                handler.after_response(conn, &req.method, result);
            }
        }
        Err(err) => conn.send_response(&JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: req.id,
            result: None,
            error: Some(err),
        }),
    }
}

fn ok_resp(id: i64, result: Value) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: Some(result),
        error: None,
    }
}

fn err_resp(id: i64, kind: RpcErrorKind, message: &str) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: None,
        error: Some(JsonRpcError {
            code: kind.code(),
            message: message.to_string(),
            data: Some(serde_json::json!({ "kind": kind })),
        }),
    }
}

/// Async Win32 named-pipe IPC client with anti-squatting server verification (`03 §1`).
pub struct IpcClient {
    pipe: NamedPipeClient,
    read_buf: bytes::BytesMut,
    next_id: AtomicI64,
}

impl IpcClient {
    /// Opens `pipe_name` (retrying `ERROR_PIPE_BUSY` every 50 ms up to `timeout`) and runs
    /// anti-squatting server PID + SID + optional `expected_bin_dir` verification BEFORE sending any frame.
    ///
    /// # Errors
    /// Returns [`IpcError`] on timeout, connection failure, or squatter identity rejection.
    pub async fn connect_with_retry(
        pipe_name: &str,
        expected_bin_dir: Option<&Path>,
        timeout: Duration,
    ) -> Result<Self, IpcError> {
        Self::connect_verified(pipe_name, None, expected_bin_dir, None, timeout).await
    }

    /// Opens `pipe_name` and verifies peer SID, optional exact PID, `expected_bin_dir`, and
    /// optional exact server executable path (`03 §1`, `U-01`) BEFORE sending any frame.
    ///
    /// # Errors
    /// Returns [`IpcError`] on timeout, connection failure, or server identity mismatch.
    pub async fn connect_verified(
        pipe_name: &str,
        expected_pid: Option<u32>,
        expected_bin_dir: Option<&Path>,
        expected_exe: Option<&Path>,
        timeout: Duration,
    ) -> Result<Self, IpcError> {
        use std::os::windows::io::AsRawHandle;

        let deadline = Instant::now() + timeout;
        let client = loop {
            match ClientOptions::new().open(pipe_name) {
                Ok(c) => break c,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    if Instant::now() >= deadline {
                        return Err(IpcError::Io(e));
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => {
                    if e.kind() == std::io::ErrorKind::NotFound && Instant::now() < deadline {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                    return Err(IpcError::Io(e));
                }
            }
        };

        let my_sid = current_user_sid()?;
        let _server_pid = verify_pipe_server_exact(
            HANDLE(client.as_raw_handle()),
            expected_pid,
            expected_bin_dir,
            expected_exe,
            &my_sid,
        )?;

        Ok(Self {
            pipe: client,
            read_buf: bytes::BytesMut::with_capacity(8192),
            next_id: AtomicI64::new(1),
        })
    }

    /// Sends `daemon.hello` with the bearer token and verifies acceptance.
    ///
    /// # Errors
    /// Returns [`IpcError`] on rejection or transport failure.
    pub async fn hello(
        &mut self,
        token: &str,
        client_kind: ClientKind,
    ) -> Result<DaemonHelloResult, IpcError> {
        let params = DaemonHelloParams {
            protocol_version: PROTOCOL_VERSION.to_string(),
            client_name: "switchbay-client".to_string(),
            client_version: env!("CARGO_PKG_VERSION").to_string(),
            client_kind,
            token: token.to_string(),
            pid: std::process::id(),
        };
        self.call("daemon.hello", &params).await
    }

    /// Sends a typed JSON-RPC 2.0 request and waits for the matching response frame.
    ///
    /// # Errors
    /// Returns [`IpcError`] if serialization, transport, or RPC fails.
    pub async fn call<P: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: &P,
    ) -> Result<R, IpcError> {
        let val = self.call_raw(method, serde_json::to_value(params)?).await?;
        Ok(serde_json::from_value(val)?)
    }

    /// Sends a JSON-RPC request with arbitrary JSON `params` and returns the JSON `result`.
    ///
    /// # Errors
    /// Returns [`IpcError`] on transport closure or remote JSON-RPC error.
    pub async fn call_raw(&mut self, method: &str, params: Value) -> Result<Value, IpcError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id,
            method: method.to_string(),
            params,
        };
        let bytes = serde_json::to_vec(&req)?;
        write_frame(&mut self.pipe, &Frame::Json(Bytes::from(bytes))).await?;

        loop {
            let frame = read_frame(&mut self.pipe, &mut self.read_buf)
                .await?
                .ok_or(IpcError::Closed("eof waiting for rpc response"))?;
            if let Frame::Json(raw) = frame
                && let Ok(resp) = serde_json::from_slice::<JsonRpcResponse>(&raw)
                && resp.id == id
            {
                if let Some(err) = resp.error {
                    return Err(IpcError::Rpc(err));
                }
                return Ok(resp.result.unwrap_or(Value::Null));
            }
        }
    }

    /// Sends a `TERM_INPUT` binary frame.
    ///
    /// # Errors
    /// Returns [`IpcError`] on limit violation or I/O error.
    pub async fn send_term_input(&mut self, stream_id: u32, bytes: Bytes) -> Result<(), IpcError> {
        write_frame(&mut self.pipe, &Frame::TermInput { stream_id, bytes }).await?;
        Ok(())
    }

    /// Sends a `TERM_ACK` binary frame.
    ///
    /// # Errors
    /// Returns [`IpcError`] on I/O error.
    pub async fn send_term_ack(&mut self, stream_id: u32, acked_seq: u64) -> Result<(), IpcError> {
        write_frame(
            &mut self.pipe,
            &Frame::TermAck {
                stream_id,
                acked_seq,
            },
        )
        .await?;
        Ok(())
    }

    /// Sends a raw binary or JSON frame directly (primarily for conformance testing).
    ///
    /// # Errors
    /// Returns [`IpcError`] on I/O error.
    pub async fn send_raw_frame(&mut self, frame: &Frame) -> Result<(), IpcError> {
        write_frame(&mut self.pipe, frame).await?;
        Ok(())
    }

    /// Reads the next incoming frame (`Ok(None)` on EOF).
    ///
    /// # Errors
    /// Returns [`IpcError`] on frame decode or I/O failure.
    pub async fn recv_frame(&mut self) -> Result<Option<Frame>, IpcError> {
        Ok(read_frame(&mut self.pipe, &mut self.read_buf).await?)
    }

    /// Splits the authenticated client into `(read_half, write_half, residual_buf, next_id)`
    /// for concurrent UI multiplexing (`U-01`).
    #[must_use]
    pub fn into_split(
        self,
    ) -> (
        tokio::io::ReadHalf<NamedPipeClient>,
        WriteHalf<NamedPipeClient>,
        bytes::BytesMut,
        AtomicI64,
    ) {
        let (r, w) = split(self.pipe);
        (r, w, self.read_buf, self.next_id)
    }
}
