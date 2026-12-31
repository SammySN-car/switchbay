//! The desktop window's side of the daemon connection: spawning, identity checks against pipe
//! squatting, JSON-RPC calls, notifications, and one binary channel per terminal stream (`U-01`).

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::frame::{Frame, read_frame, write_frame};
use crate::pipe::{IpcClient, IpcError};
use crate::security::current_user_sid;
use bytes::Bytes;
use sb_protocol::{
    ClientKind, JsonRpcError, JsonRpcNotification, JsonRpcRequest, JsonRpcResponse, PROTOCOL_MAJOR,
    PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::sync::{Mutex, mpsc, oneshot};

/// `DETACHED_PROCESS | CREATE_NO_WINDOW` — daemon runs detached with no console.
/// NEVER pass `CREATE_NEW_PROCESS_GROUP` (0x200) here: Windows inherits the implicit
/// ignore-Ctrl+C flag across child `ConPTY` spawns unless cleared (`docs/04-session-host.md §6`).
const DAEMON_DETACH_FLAGS: u32 = 0x0000_0008 | 0x0800_0000;

/// Deserialized `<data>\run\daemon.json` (`10 §6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonMetadataFile {
    pub pid: u32,
    pub version: String,
    pub protocol_version: String,
    pub pipe: String,
    pub token: String,
    pub started_at: i64,
}

/// Configuration for connecting to or spawning `switchbayd.exe`.
#[derive(Debug, Clone)]
pub struct DaemonUiConfig {
    pub data_dir: PathBuf,
    /// Optional explicit daemon binary path override (defaults to `<data>\bin\<version>\switchbayd.exe`).
    pub daemon_exe: Option<PathBuf>,
    /// Verify the named-pipe peer executable path equals `<data>\bin\<meta.version>\switchbayd.exe`
    /// and sits under `<data>\bin\`.
    pub verify_exe_match: bool,
    /// Auto-spawn daemon when not running.
    pub auto_spawn: bool,
    /// Extra environment variables passed only when spawning the daemon (used by isolated tests).
    pub spawn_env: Vec<(String, String)>,
    /// Topics subscribed automatically after `daemon.hello`.
    pub subscribe_topics: Vec<String>,
    /// Connect/spawn readiness timeout.
    pub timeout: Duration,
}

impl Default for DaemonUiConfig {
    fn default() -> Self {
        Self {
            data_dir: resolve_default_data_dir(),
            daemon_exe: None,
            verify_exe_match: true,
            auto_spawn: true,
            spawn_env: Vec::new(),
            subscribe_topics: vec![
                "sessions".to_string(),
                "approvals".to_string(),
                "quota".to_string(),
                "handoffs".to_string(),
                "notices".to_string(),
                "footprint".to_string(),
                "inventory".to_string(),
            ],
            timeout: Duration::from_secs(5),
        }
    }
}

/// Resolves `%LOCALAPPDATA%\Switchbay`, with a data directory override in debug builds.
#[must_use]
pub fn resolve_default_data_dir() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Ok(override_dir) = std::env::var("SWITCHBAY_DATA_DIR")
        && !override_dir.trim().is_empty()
    {
        return PathBuf::from(override_dir);
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .map_or_else(|| std::env::temp_dir().join("Switchbay"), PathBuf::from);
    local.join("Switchbay")
}

/// Errors returned by UI daemon bridge operations.
#[derive(Debug, Error)]
pub enum UiClientError {
    #[error("daemon identity verification failed (refusing untrusted pipe peer): {0}")]
    IdentityMismatch(String),
    #[error("protocol major mismatch with daemon `{0}`")]
    VersionMismatch(String),
    #[error("IPC transport failure: {0}")]
    Ipc(#[from] IpcError),
    #[error("RPC error {}: {}", .0.code, .0.message)]
    Rpc(JsonRpcError),
    #[error("daemon spawn or readiness timed out: {0}")]
    Spawn(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Callback receiving JSON-RPC notifications from the daemon (`sb://notify`).
pub type NotificationCallback = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// Callback receiving binary terminal frames (`[tag, seq u64 LE, ...bytes]`) per `stream_id`.
pub type TerminalFrameCallback = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

struct PendingRpc {
    response: oneshot::Sender<Result<Value, JsonRpcError>>,
    term_sink: Option<TerminalFrameCallback>,
}

type PendingRpcMap = Arc<Mutex<HashMap<i64, PendingRpc>>>;

struct ActiveConnection {
    generation: u64,
    out_tx: mpsc::UnboundedSender<Frame>,
    pending: PendingRpcMap,
    next_id: AtomicI64,
    reader_task: tokio::task::JoinHandle<()>,
    writer_task: tokio::task::JoinHandle<()>,
}

impl ActiveConnection {
    fn is_alive(&self) -> bool {
        !self.reader_task.is_finished() && !self.writer_task.is_finished()
    }
}

/// Multiplexed, auto-reconnecting named-pipe bridge owned by the window (`U-01`, `09 §1`).
pub struct DaemonBridge {
    cfg: DaemonUiConfig,
    conn: Mutex<Option<ActiveConnection>>,
    notify_cb: Arc<Mutex<Option<NotificationCallback>>>,
    term_sinks: Arc<Mutex<HashMap<u32, TerminalFrameCallback>>>,
}

impl DaemonBridge {
    /// Creates a new bridge configured by `cfg`.
    #[must_use]
    pub fn new(cfg: DaemonUiConfig) -> Self {
        Self {
            cfg,
            conn: Mutex::new(None),
            notify_cb: Arc::new(Mutex::new(None)),
            term_sinks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Sets or replaces the `sb://notify` event sink.
    pub async fn set_notification_callback(&self, cb: NotificationCallback) {
        let mut guard = self.notify_cb.lock().await;
        *guard = Some(cb);
    }

    /// Registers a raw binary stream callback (`tauri::ipc::Channel<Vec<u8>>` adapter) for `stream_id`.
    pub async fn open_term_channel(&self, stream_id: u32, cb: TerminalFrameCallback) {
        let mut sinks = self.term_sinks.lock().await;
        sinks.insert(stream_id, cb);
    }

    /// Unregisters the binary callback for `stream_id`.
    pub async fn close_term_channel(&self, stream_id: u32) {
        let mut sinks = self.term_sinks.lock().await;
        sinks.remove(&stream_id);
    }

    /// Ensures an authenticated, identity-verified connection to `switchbayd`, spawning if absent.
    ///
    /// # Errors
    /// Returns [`UiClientError::IdentityMismatch`] immediately if an untrusted process squats on the pipe
    /// or `daemon.json` PID/exe disagrees with the peer process.
    pub async fn ensure_connected(&self) -> Result<(), UiClientError> {
        let mut guard = self.conn.lock().await;
        if let Some(ref c) = *guard
            && c.is_alive()
        {
            return Ok(());
        }
        if let Some(stale) = guard.take() {
            stale.reader_task.abort();
            stale.writer_task.abort();
            let _ = stale.reader_task.await;
            self.term_sinks.lock().await.clear();
        }
        let active = self.connect_or_spawn_inner().await?;
        *guard = Some(active);
        Ok(())
    }

    /// The live connection's number. It changes with every reconnect, and streams belong to one.
    pub async fn generation(&self) -> Option<u64> {
        let guard = self.conn.lock().await;
        guard
            .as_ref()
            .filter(|c| c.is_alive())
            .map(|c| c.generation)
    }

    /// Drops the active connection cleanly (e.g., for testing reconnect).
    pub async fn disconnect(&self) {
        let mut guard = self.conn.lock().await;
        if let Some(c) = guard.take() {
            c.reader_task.abort();
            c.writer_task.abort();
            let _ = c.reader_task.await;
        }
        self.term_sinks.lock().await.clear();
    }

    /// Sends a JSON-RPC 2.0 request over the verified pipe connection, auto-reconnecting once if EOF.
    ///
    /// # Errors
    /// Returns [`UiClientError`] on identity rejection, transport error, or daemon JSON-RPC error.
    pub async fn rpc(&self, method: &str, params: Value) -> Result<Value, UiClientError> {
        match self.rpc_once(method, params.clone(), None, None).await {
            Ok(v) => Ok(v),
            Err(UiClientError::Ipc(IpcError::Closed(_) | IpcError::Io(_))) => {
                self.disconnect().await;
                self.rpc_once(method, params, None, None).await
            }
            Err(e) => Err(e),
        }
    }

    /// Attaches a stream and installs its binary sink before reading its first frame.
    ///
    /// # Errors
    ///
    /// Returns a transport or daemon RPC error when attaching fails.
    pub async fn attach_terminal(
        &self,
        params: Value,
        sink: TerminalFrameCallback,
    ) -> Result<Value, UiClientError> {
        self.rpc_once("term.attach", params, Some(sink), None).await
    }

    /// Resizes or detaches a stream on the connection that owns it.
    ///
    /// # Errors
    ///
    /// Returns a transport or daemon RPC error if the connection or stream is closed.
    pub async fn terminal_control(
        &self,
        stream_id: u32,
        generation: u64,
        size: Option<sb_protocol::TermSize>,
    ) -> Result<(), UiClientError> {
        if let Some(size) = size {
            self.rpc_once(
                "term.resize",
                json!({
                    "streamId": stream_id, "cols": size.cols, "rows": size.rows
                }),
                None,
                Some(generation),
            )
            .await?;
        } else {
            let result = self
                .rpc_once(
                    "term.detach",
                    json!({ "streamId": stream_id }),
                    None,
                    Some(generation),
                )
                .await;
            {
                let connection = self.conn.lock().await;
                if connection
                    .as_ref()
                    .is_some_and(|active| active.generation == generation)
                {
                    self.term_sinks.lock().await.remove(&stream_id);
                }
            }
            result?;
        }
        Ok(())
    }

    async fn rpc_once(
        &self,
        method: &str,
        params: Value,
        term_sink: Option<TerminalFrameCallback>,
        generation: Option<u64>,
    ) -> Result<Value, UiClientError> {
        if generation.is_none() {
            self.ensure_connected().await?;
        }
        let (out_tx, id, rx) = {
            let guard = self.conn.lock().await;
            let active = guard
                .as_ref()
                .filter(|active| {
                    active.is_alive() && generation.is_none_or(|id| id == active.generation)
                })
                .ok_or_else(|| UiClientError::Ipc(IpcError::Closed("not connected")))?;
            let id = active.next_id.fetch_add(1, Ordering::SeqCst);
            let (tx, rx) = oneshot::channel();
            active.pending.lock().await.insert(
                id,
                PendingRpc {
                    response: tx,
                    term_sink,
                },
            );
            (active.out_tx.clone(), id, rx)
        };

        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id,
            method: method.to_string(),
            params,
        };
        let payload = serde_json::to_vec(&req)?;
        if out_tx.send(Frame::Json(Bytes::from(payload))).is_err() {
            return Err(UiClientError::Ipc(IpcError::Closed("writer closed")));
        }

        match rx.await {
            Ok(Ok(val)) => Ok(val),
            Ok(Err(rpc_err)) => Err(UiClientError::Rpc(rpc_err)),
            Err(_) => Err(UiClientError::Ipc(IpcError::Closed(
                "eof waiting for rpc response",
            ))),
        }
    }

    /// Sends a `TERM_INPUT` binary frame for `stream_id` (`03 §2`).
    ///
    /// # Errors
    /// Returns [`UiClientError`] if not connected or frame send fails.
    pub async fn send_term_input(
        &self,
        stream_id: u32,
        data: Vec<u8>,
        generation: u64,
    ) -> Result<(), UiClientError> {
        let guard = self.conn.lock().await;
        let active = guard
            .as_ref()
            .filter(|active| active.is_alive() && active.generation == generation)
            .ok_or_else(|| UiClientError::Ipc(IpcError::Closed("not connected")))?;
        active
            .out_tx
            .send(Frame::TermInput {
                stream_id,
                bytes: Bytes::from(data),
            })
            .map_err(|_| UiClientError::Ipc(IpcError::Closed("writer closed")))
    }

    /// Sends a `TERM_ACK` binary frame for `stream_id` (`03 §2`).
    ///
    /// # Errors
    /// Returns [`UiClientError`] if not connected or frame send fails.
    pub async fn send_term_ack(
        &self,
        stream_id: u32,
        acked_seq: u64,
        generation: u64,
    ) -> Result<(), UiClientError> {
        let guard = self.conn.lock().await;
        let active = guard
            .as_ref()
            .filter(|active| active.is_alive() && active.generation == generation)
            .ok_or_else(|| UiClientError::Ipc(IpcError::Closed("not connected")))?;
        active
            .out_tx
            .send(Frame::TermAck {
                stream_id,
                acked_seq,
            })
            .map_err(|_| UiClientError::Ipc(IpcError::Closed("writer closed")))
    }

    async fn connect_or_spawn_inner(&self) -> Result<ActiveConnection, UiClientError> {
        let daemon_json = self.cfg.data_dir.join("run").join("daemon.json");
        if let Ok(bytes) = std::fs::read(&daemon_json)
            && let Ok(meta) = serde_json::from_slice::<DaemonMetadataFile>(&bytes)
        {
            match self.connect_verified_metadata(&meta).await {
                Ok(active) => return Ok(active),
                Err(
                    err @ (UiClientError::IdentityMismatch(_) | UiClientError::VersionMismatch(_)),
                ) => {
                    return Err(err);
                }
                Err(_) => {
                    // Dead daemon or stale daemon.json -> fall through to spawn if enabled.
                }
            }
        }

        if !self.cfg.auto_spawn {
            return Err(UiClientError::Spawn(
                "daemon not running and auto_spawn disabled".to_string(),
            ));
        }

        let version = env!("CARGO_PKG_VERSION");
        let exe_path = self.cfg.daemon_exe.clone().unwrap_or_else(|| {
            self.cfg
                .data_dir
                .join("bin")
                .join(version)
                .join("switchbayd.exe")
        });
        if !exe_path.is_file() {
            return Err(UiClientError::Spawn(format!(
                "daemon executable not found at {}",
                exe_path.display()
            )));
        }

        spawn_daemon_detached(&exe_path, &self.cfg.data_dir, &self.cfg.spawn_env)?;
        let deadline = Instant::now() + self.cfg.timeout;
        loop {
            if let Ok(bytes) = std::fs::read(&daemon_json)
                && let Ok(meta) = serde_json::from_slice::<DaemonMetadataFile>(&bytes)
            {
                match self.connect_verified_metadata(&meta).await {
                    Ok(active) => return Ok(active),
                    Err(
                        err @ (UiClientError::IdentityMismatch(_)
                        | UiClientError::VersionMismatch(_)),
                    ) => {
                        return Err(err);
                    }
                    Err(_) => {}
                }
            }
            if Instant::now() >= deadline {
                return Err(UiClientError::Spawn(format!(
                    "daemon failed to publish verified pipe at {}",
                    daemon_json.display()
                )));
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    async fn connect_verified_metadata(
        &self,
        meta: &DaemonMetadataFile,
    ) -> Result<ActiveConnection, UiClientError> {
        let my_sid = current_user_sid().map_err(IpcError::Security)?;
        let expected_pipe = format!(r"\\.\pipe\switchbay-{my_sid}");
        if !meta.pipe.eq_ignore_ascii_case(&expected_pipe) {
            return Err(UiClientError::IdentityMismatch(format!(
                "daemon.json pipe `{}` does not match expected `{expected_pipe}`",
                meta.pipe
            )));
        }

        let bin_dir = self.cfg.data_dir.join("bin");
        let version_exe = bin_dir.join(&meta.version).join("switchbayd.exe");
        let expected_bin = self.cfg.verify_exe_match.then_some(bin_dir.as_path());
        let expected_exe = if self.cfg.verify_exe_match {
            Some(
                self.cfg
                    .daemon_exe
                    .as_deref()
                    .unwrap_or(version_exe.as_path()),
            )
        } else {
            None
        };

        let mut client = IpcClient::connect_verified(
            &meta.pipe,
            Some(meta.pid),
            expected_bin,
            expected_exe,
            Duration::from_secs(2),
        )
        .await
        .map_err(|e| match &e {
            IpcError::Security(sec) => UiClientError::IdentityMismatch(sec.to_string()),
            _ => UiClientError::Ipc(e),
        })?;

        let hello = client
            .hello(&meta.token, ClientKind::Ui)
            .await
            .map_err(|e| match &e {
                IpcError::Rpc(rpc) if rpc.code == -32001 || rpc.code == -32002 => {
                    UiClientError::IdentityMismatch(rpc.message.clone())
                }
                _ => UiClientError::Ipc(e),
            })?;

        let major = hello
            .protocol_version
            .split('.')
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        if major != PROTOCOL_MAJOR && major + 1 != PROTOCOL_MAJOR {
            return Err(UiClientError::VersionMismatch(hello.protocol_version));
        }

        if !self.cfg.subscribe_topics.is_empty() {
            let _: Value = client
                .call_raw(
                    "daemon.subscribe",
                    json!({ "topics": self.cfg.subscribe_topics }),
                )
                .await?;
        }

        Ok(spawn_mux_tasks(
            client,
            Arc::clone(&self.notify_cb),
            Arc::clone(&self.term_sinks),
        ))
    }
}

/// Spawns `switchbayd.exe` detached (`DETACHED_PROCESS | CREATE_NO_WINDOW`, **never** `CREATE_NEW_PROCESS_GROUP`).
///
/// # Errors
/// Returns [`UiClientError::Io`] if launching the process fails.
pub fn spawn_daemon_detached(
    daemon_exe: &Path,
    debug_data_dir: &Path,
    extra_env: &[(String, String)],
) -> Result<(), UiClientError> {
    let mut cmd = Command::new(daemon_exe);
    #[cfg(debug_assertions)]
    cmd.env("SWITCHBAY_DATA_DIR", debug_data_dir);
    #[cfg(not(debug_assertions))]
    let _ = debug_data_dir;
    cmd.args(["--started-by", "ui"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DAEMON_DETACH_FLAGS);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let _child = cmd.spawn()?;
    Ok(())
}

fn spawn_mux_tasks(
    client: IpcClient,
    notify_cb: Arc<Mutex<Option<NotificationCallback>>>,
    term_sinks: Arc<Mutex<HashMap<u32, TerminalFrameCallback>>>,
) -> ActiveConnection {
    static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
    let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
    let (read_half, write_half, read_buf, next_id) = client.into_split();
    let (out_tx, out_rx) = mpsc::unbounded_channel::<Frame>();
    let pending: PendingRpcMap = Arc::new(Mutex::new(HashMap::new()));

    let writer_task = tokio::spawn(run_writer(write_half, out_rx));
    let reader_task = tokio::spawn(run_reader(
        read_half,
        read_buf,
        Arc::clone(&pending),
        notify_cb,
        term_sinks,
        generation,
    ));

    ActiveConnection {
        generation,
        out_tx,
        pending,
        next_id,
        reader_task,
        writer_task,
    }
}

async fn run_writer(
    mut write_half: WriteHalf<NamedPipeClient>,
    mut rx: mpsc::UnboundedReceiver<Frame>,
) {
    while let Some(frame) = rx.recv().await {
        if write_frame(&mut write_half, &frame).await.is_err() {
            break;
        }
        let _ = write_half.flush().await;
    }
}

async fn run_reader(
    mut read_half: ReadHalf<NamedPipeClient>,
    mut buf: bytes::BytesMut,
    pending: PendingRpcMap,
    notify_cb: Arc<Mutex<Option<NotificationCallback>>>,
    term_sinks: Arc<Mutex<HashMap<u32, TerminalFrameCallback>>>,
    generation: u64,
) {
    loop {
        match read_frame(&mut read_half, &mut buf).await {
            Ok(Some(Frame::Json(raw))) => {
                if let Ok(resp) = serde_json::from_slice::<JsonRpcResponse>(&raw) {
                    if let Some(waiter) = pending.lock().await.remove(&resp.id) {
                        let mut outcome = match resp.error {
                            Some(err) => Err(err),
                            None => Ok(resp.result.unwrap_or(Value::Null)),
                        };
                        if let (Some(sink), Ok(Value::Object(value))) =
                            (waiter.term_sink, &mut outcome)
                            && let Some(stream_id) = value
                                .get("streamId")
                                .and_then(Value::as_u64)
                                .and_then(|id| u32::try_from(id).ok())
                        {
                            term_sinks.lock().await.insert(stream_id, sink);
                            value.insert("connectionGeneration".to_string(), json!(generation));
                        }
                        let _ = waiter.response.send(outcome);
                    }
                    continue;
                }
                if let Ok(note) = serde_json::from_slice::<JsonRpcNotification>(&raw)
                    && let Some(cb) = notify_cb.lock().await.clone()
                {
                    cb(&note.method, note.params);
                }
            }
            Ok(Some(Frame::TermOutput {
                stream_id,
                seq,
                bytes,
            })) => {
                dispatch_term_binary(&term_sinks, 0x10, stream_id, seq, &bytes).await;
            }
            Ok(Some(Frame::TermSnapshot {
                stream_id,
                seq,
                bytes,
            })) => {
                dispatch_term_binary(&term_sinks, 0x13, stream_id, seq, &bytes).await;
            }
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                break;
            }
        }
    }

    // Wake any waiters when pipe disconnects so RPC callers can fail/reconnect immediately.
    let mut map = pending.lock().await;
    for (_, waiter) in map.drain() {
        let _ = waiter.response.send(Err(JsonRpcError {
            code: -32099,
            message: "daemon pipe disconnected".to_string(),
            data: None,
        }));
    }
}

async fn dispatch_term_binary(
    sinks: &Arc<Mutex<HashMap<u32, TerminalFrameCallback>>>,
    kind_tag: u8,
    stream_id: u32,
    seq: u64,
    bytes: &[u8],
) {
    let cb = sinks.lock().await.get(&stream_id).cloned();
    if let Some(handler) = cb {
        // Packet format passed across `tauri::ipc::Channel<Vec<u8>>`:
        // `[tag: u8 (0x10=output, 0x13=snapshot), seq: u64 LE, ...vt_bytes]`.
        let mut packet = Vec::with_capacity(9 + bytes.len());
        packet.push(kind_tag);
        packet.extend_from_slice(&seq.to_le_bytes());
        packet.extend_from_slice(bytes);
        handler(packet);
    }
}

/// Checks expected `PROTOCOL_VERSION` sanity.
#[must_use]
pub fn client_protocol_version() -> &'static str {
    PROTOCOL_VERSION
}
