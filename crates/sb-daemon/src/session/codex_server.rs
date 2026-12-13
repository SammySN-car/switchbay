//! Codex app-server job and transport ownership.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use sb_adapters::codex::{
    Plan, app_server, approvals as codex_approvals,
    lifecycle::{self, RETRY_INTERVAL, START_TIMEOUT},
    ws::{Client, Request},
};
use sb_protocol::CodexTransport;
use sb_pty::{JobHandle, OwnedHandle, PtySize, SpawnRequest};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use super::launch::{Resolved, build_launch};
use crate::paths::SwitchbayPaths;

pub(super) struct Server {
    job: JobHandle,
    process: OwnedHandle,
    transport: Transport,
    launcher: Launcher,
    home: PathBuf,
}

#[derive(Clone)]
enum Transport {
    Unix(PathBuf),
    Loopback { address: SocketAddr, token: String },
}

#[derive(Clone)]
struct Launcher {
    resolved: Resolved,
    cwd: PathBuf,
    env: BTreeMap<OsString, OsString>,
    path: String,
    shim_mode: sb_pty::shim::NpmShimMode,
}

pub(super) struct Started {
    pub server: Arc<Server>,
    pub tui: Vec<String>,
    pub unix_failed: bool,
}

pub(super) struct StartRequest<'a> {
    pub paths: &'a SwitchbayPaths,
    pub resolved: &'a Resolved,
    pub cwd: &'a Path,
    pub env: &'a BTreeMap<OsString, OsString>,
    pub path_env: &'a str,
    pub shim_mode: sb_pty::shim::NpmShimMode,
    pub flags: Plan<'a>,
    pub ws_first: bool,
}

impl Transport {
    fn addresses(&self) -> (String, String) {
        match self {
            Self::Unix(sock) => {
                let remote = format!("unix://{}", sock.to_string_lossy().replace('\\', "/"));
                (remote.clone(), remote)
            }
            Self::Loopback { address, .. } => {
                (format!("ws://{address}"), format!("ws://{address}/"))
            }
        }
    }

    fn allocate_loopback() -> Option<Self> {
        let address = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .ok()?
            .local_addr()
            .ok()?;
        let token = sb_ipc::security::random_token_bytes::<32>().ok()?;
        Some(Self::Loopback {
            address,
            token: hex(&token),
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

impl Launcher {
    fn spawn(
        &self,
        job: &JobHandle,
        args: &[String],
        piped: bool,
    ) -> io::Result<sb_pty::BackgroundChild> {
        let launch = build_launch(&self.resolved, args, self.shim_mode, &self.path)
            .map_err(|_| io::Error::other("invalid Codex launcher arguments"))?;
        let req = SpawnRequest {
            program: launch.program,
            cmdline: launch.cmdline.into(),
            cwd: self.cwd.clone(),
            env: self.env.clone(),
            size: PtySize { cols: 1, rows: 1 },
        };
        job.spawn_background(&req, piped).map_err(io::Error::other)
    }
}

impl Server {
    pub(super) async fn start(req: StartRequest<'_>) -> Option<Started> {
        let home = req
            .env
            .iter()
            .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case("CODEX_HOME"))
            .map(|(_, value)| PathBuf::from(value))
            .or_else(|| {
                req.env
                    .iter()
                    .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case("USERPROFILE"))
                    .map(|(_, value)| PathBuf::from(value).join(".codex"))
            })?;
        if !home.is_absolute() || !home.is_dir() {
            return None;
        }
        // Apply the remote-mode allowlist even when there is no socket or bind.
        app_server::remote_plan(&req.flags, "ws://127.0.0.1:1/", req.cwd, true)?;
        let launcher = Launcher {
            resolved: req.resolved.clone(),
            cwd: req.cwd.into(),
            env: req.env.clone(),
            path: req.path_env.into(),
            shim_mode: req.shim_mode,
        };
        let mut unix_failed = false;
        if !req.ws_first {
            if let Some(socket) = new_socket(&req.paths.data_dir)
                && let Some((server, tui)) = Self::try_start(
                    Transport::Unix(socket),
                    &launcher,
                    &home,
                    &req.flags,
                    START_TIMEOUT,
                )
                .await
            {
                return Some(Started {
                    server,
                    tui,
                    unix_failed,
                });
            }
            unix_failed = true;
        }
        let end = Instant::now() + START_TIMEOUT;
        for _ in 0..3 {
            let Some(transport) = Transport::allocate_loopback() else {
                break;
            };
            let remaining = end.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            if let Some((server, tui)) =
                Self::try_start(transport, &launcher, &home, &req.flags, remaining).await
            {
                return Some(Started {
                    server,
                    tui,
                    unix_failed,
                });
            }
        }
        None
    }

    async fn try_start(
        transport: Transport,
        launcher: &Launcher,
        home: &Path,
        plan: &Plan<'_>,
        budget: Duration,
    ) -> Option<(Arc<Self>, Vec<String>)> {
        let (listen, remote) = transport.addresses();
        let auth = matches!(transport, Transport::Loopback { .. });
        let plan = app_server::remote_plan(plan, &remote, &launcher.cwd, auth)?;
        let mut server_args = vec!["app-server".into(), "--listen".into(), listen];
        if let Transport::Loopback { token, .. } = &transport {
            server_args.extend([
                "--ws-auth".into(),
                "capability-token".into(),
                "--ws-token-sha256".into(),
                hex(&Sha256::digest(token.as_bytes())),
            ]);
        }
        server_args.extend(plan.server);
        let job = JobHandle::background().ok()?;
        let process = launcher.spawn(&job, &server_args, false).ok()?.process;
        let server = Arc::new(Self {
            job,
            process,
            transport,
            launcher: launcher.clone(),
            home: home.into(),
        });
        let end = Instant::now() + budget;
        while Instant::now() < end && !server.exited() {
            let attempt = end
                .saturating_duration_since(Instant::now())
                .min(RETRY_INTERVAL);
            if let Ok(Ok(_)) = timeout(attempt, server.connect()).await {
                return Some((server, plan.tui));
            }
            sleep(RETRY_INTERVAL).await;
        }
        None
    }

    pub(super) fn kind(&self) -> CodexTransport {
        match self.transport {
            Transport::Unix(_) => CodexTransport::Unix,
            Transport::Loopback { .. } => CodexTransport::Ws,
        }
    }

    pub(super) fn tui_environment(&self, block: &mut BTreeMap<OsString, OsString>) {
        if let Transport::Loopback { token, .. } = &self.transport {
            block.insert(app_server::WS_TOKEN_ENV.into(), token.into());
        }
    }

    fn exited(&self) -> bool {
        self.process.wait(Duration::ZERO).unwrap_or(true)
    }

    async fn connect(&self) -> io::Result<Client> {
        match &self.transport {
            Transport::Unix(socket) => {
                if !socket.exists() {
                    return Err(io::ErrorKind::NotFound.into());
                }
                let args = vec![
                    "app-server".into(),
                    "proxy".into(),
                    "--sock".into(),
                    socket.to_string_lossy().into_owned(),
                ];
                let child = self.launcher.spawn(&self.job, &args, true)?;
                let input = child
                    .stdin
                    .ok_or_else(|| io::Error::other("missing proxy stdin"))?;
                let output = child
                    .stdout
                    .ok_or_else(|| io::Error::other("missing proxy stdout"))?;
                Client::proxy(Proxy {
                    read: tokio::fs::File::from_std(output),
                    write: tokio::fs::File::from_std(input),
                    process: child.process,
                })
                .await
            }
            Transport::Loopback { address, token } => Client::loopback(*address, token).await,
        }
    }

    pub(super) async fn attach(&self, version: &str) -> Result<Client, lifecycle::AttachError> {
        let mut client = self
            .connect()
            .await
            .map_err(|_| lifecycle::AttachError::Transport)?;
        lifecycle::handshake(&mut client, &self.home, version).await?;
        Ok(client)
    }

    pub(super) fn terminate(&self) {
        let _ = self.job.terminate();
    }

    pub(super) async fn unsubscribe(client: &mut Client, thread: &str) {
        let _ = client
            .request(
                sb_adapters::codex::ws::Request::Unsubscribe,
                json!({ "threadId": thread }),
            )
            .await;
    }
}

struct Proxy {
    read: tokio::fs::File,
    write: tokio::fs::File,
    process: OwnedHandle,
}

impl AsyncRead for Proxy {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.read).poll_read(cx, buf)
    }
}

impl AsyncWrite for Proxy {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.write).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.write).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.write).poll_shutdown(cx)
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        let _ = self.process.terminate_process();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.terminate();
        if let Transport::Unix(socket) = &self.transport {
            let _ = self.process.wait(Duration::from_secs(1));
            let _ = std::fs::remove_file(socket);
            if let Some(leaf) = socket.parent() {
                let _ = std::fs::remove_dir(leaf);
            }
        }
    }
}

fn new_socket(data: &Path) -> Option<PathBuf> {
    let id = hex(&sb_ipc::security::random_token_bytes::<4>().ok()?);
    let socket = app_server::socket_path(data, &id)?;
    std::fs::create_dir_all(data.join("cx")).ok()?;
    (!socket.parent()?.exists()).then_some(socket)
}

pub(super) enum Update {
    Thread(lifecycle::Event),
    Quota(sb_adapters::codex::quota::Limits),
    Tokens(Value),
    Approval(Offer),
    Alert { kind: sb_protocol::ApprovalKind },
    Resolved { thread: String, id: i64 },
    ApprovalRoutingFailed,
    Subscribed,
    ApprovalWritten { thread: String, id: i64 },
    ApprovalUnconfirmed { thread: String, id: i64 },
    DialogStillOpen,
    IdentityMismatch,
    SubscribeFailed,
    ConnectionLost,
}

/// Thread id and optional turn id of the thread the TUI is attached to.
type ActiveThread = (String, Option<String>);

pub(super) struct Remote {
    pub server: Arc<Server>,
    pub root: Arc<Notify>,
    pub identity_failed: Arc<AtomicBool>,
    task: Mutex<Option<JoinHandle<()>>>,
    active: Arc<Mutex<Option<ActiveThread>>>,
    commands: mpsc::Sender<Control>,
    receiver: Mutex<Option<mpsc::Receiver<Control>>>,
}

#[derive(Clone)]
pub(crate) struct Offer {
    pub request: codex_approvals::Request,
    live: Arc<AtomicBool>,
    commands: mpsc::Sender<Control>,
}

impl Offer {
    pub fn is_open(&self) -> bool {
        self.live.load(Ordering::Acquire) && !self.commands.is_closed()
    }

    pub fn withdraw(&self) {
        self.live.store(false, Ordering::Release);
    }

    pub fn queue(&self, decision: crate::approvals::CodexDecision) -> bool {
        self.is_open()
            && self
                .commands
                .try_send(Control::Approval {
                    thread: self.request.thread.clone(),
                    id: self.request.id,
                    live: Arc::clone(&self.live),
                    decision,
                })
                .is_ok()
    }
}

enum Control {
    Approval {
        thread: String,
        id: i64,
        live: Arc<AtomicBool>,
        decision: crate::approvals::CodexDecision,
    },
    Interrupt {
        thread: String,
        turn: String,
        sent: oneshot::Sender<()>,
    },
    Unsubscribe(String),
    StartTurn {
        thread: String,
        text: String,
        reply: oneshot::Sender<bool>,
    },
}

impl Remote {
    pub fn new(server: Arc<Server>) -> Self {
        let (commands, receiver) = mpsc::channel(8);
        Self {
            server,
            root: Arc::new(Notify::new()),
            identity_failed: Arc::new(AtomicBool::new(false)),
            task: Mutex::new(None),
            active: Arc::new(Mutex::new(None)),
            commands,
            receiver: Mutex::new(Some(receiver)),
        }
    }

    pub fn drive(&self, version: String, mut update: impl FnMut(Update) + Send + 'static) {
        let Some(mut commands) = self
            .receiver
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        else {
            return;
        };
        let active = Arc::clone(&self.active);
        let sender = self.commands.clone();
        let server = Arc::clone(&self.server);
        let root = Arc::clone(&self.root);
        let identity_failed = Arc::clone(&self.identity_failed);
        let task = tokio::spawn(async move {
            let _ = timeout(START_TIMEOUT, root.notified()).await;
            let mut reconnect_by = None;
            let mut threads = lifecycle::Threads::default();
            loop {
                let first = reconnect_by.is_none();
                let budget = reconnect_by.map_or(START_TIMEOUT, |end: Instant| {
                    end.saturating_duration_since(Instant::now())
                });
                if budget.is_zero() || server.exited() {
                    update(Update::ConnectionLost);
                    return;
                }
                match timeout(budget.min(START_TIMEOUT), server.attach(&version)).await {
                    Ok(Ok(client)) => {
                        let subscribed = drive_connection(
                            client,
                            &mut threads,
                            &mut commands,
                            &sender,
                            |event| {
                                if let Update::Thread(event) = &event {
                                    let mut current = active
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    if event.active {
                                        *current = Some((event.thread.clone(), event.turn.clone()));
                                    } else if current
                                        .as_ref()
                                        .is_some_and(|(thread, _)| thread == &event.thread)
                                    {
                                        *current = None;
                                    }
                                }
                                update(event);
                            },
                        )
                        .await;
                        update(Update::ConnectionLost);
                        if subscribed {
                            reconnect_by = None;
                        }
                    }
                    Ok(Err(lifecycle::AttachError::Identity)) => {
                        identity_failed.store(true, Ordering::Release);
                        update(Update::IdentityMismatch);
                        return;
                    }
                    _ if first => update(Update::ConnectionLost),
                    _ => {}
                }
                reconnect_by.get_or_insert_with(|| Instant::now() + lifecycle::RECONNECT_TIMEOUT);
                sleep(lifecycle::RECONNECT_INTERVAL).await;
            }
        });
        *self
            .task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(task);
    }

    pub fn remote_argv(&self, plan: &Plan<'_>, cwd: &Path) -> Option<Vec<String>> {
        let (_, address) = self.server.transport.addresses();
        app_server::remote_plan(
            plan,
            &address,
            cwd,
            self.server.kind() == CodexTransport::Ws,
        )
        .map(|plan| plan.tui)
    }

    pub fn running(&self) -> bool {
        self.active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
            && !self.server.exited()
    }

    pub fn schedule_unsubscribe(&self, thread: String) {
        let _ = self.commands.try_send(Control::Unsubscribe(thread));
    }

    pub async fn start_turn(&self, thread: String, text: String) -> bool {
        let (reply, result) = oneshot::channel();
        self.commands
            .try_send(Control::StartTurn {
                thread,
                text,
                reply,
            })
            .is_ok()
            && timeout(Duration::from_secs(4), result)
                .await
                .is_ok_and(|r| r.unwrap_or(false))
    }

    pub async fn stop(&self) {
        let active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some((thread, Some(turn))) = active {
            let (sent, done) = oneshot::channel();
            if self
                .commands
                .try_send(Control::Interrupt { thread, turn, sent })
                .is_ok()
            {
                let _ = timeout(Duration::from_secs(2), done).await;
            }
        }
        self.server.terminate();
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.server.terminate();
        if let Some(task) = self
            .task
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
    }
}

type RequestKey = (String, i64);

struct Requests {
    running: HashMap<RequestKey, Arc<AtomicBool>>,
    awaiting: HashMap<RequestKey, Instant>,
    waiting: HashMap<String, Instant>,
    dialog_watch: HashMap<String, Instant>,
    files: HashMap<(String, String), Value>,
    subscribed: HashSet<String>,
    unconfirmed: usize,
    disabled: bool,
}

impl Requests {
    fn new() -> Self {
        Self {
            running: HashMap::new(),
            awaiting: HashMap::new(),
            waiting: HashMap::new(),
            dialog_watch: HashMap::new(),
            files: HashMap::new(),
            subscribed: HashSet::new(),
            unconfirmed: 0,
            disabled: false,
        }
    }

    fn disable(&mut self) {
        self.disabled = true;
        for (_, live) in self.running.drain() {
            live.store(false, Ordering::Release);
        }
        self.awaiting.clear();
        self.waiting.clear();
        self.dialog_watch.clear();
    }

    fn event(
        &mut self,
        value: &Value,
        sender: &mpsc::Sender<Control>,
        update: &mut impl FnMut(Update),
    ) {
        if let Some((thread, id)) = codex_approvals::resolved(value) {
            let key = (thread.to_owned(), id);
            if let Some(live) = self.running.remove(&key) {
                live.store(false, Ordering::Release);
            }
            self.awaiting.remove(&key);
            update(Update::Resolved {
                thread: thread.into(),
                id,
            });
            return;
        }
        let p = &value["params"];
        let (Some(thread), Some(method)) = (p["threadId"].as_str(), value["method"].as_str())
        else {
            return;
        };
        if !self.subscribed.contains(thread) || self.disabled {
            return;
        }
        if method == "thread/status/changed" {
            if p["status"]["activeFlags"]
                .as_array()
                .is_some_and(|flags| flags.iter().any(|flag| flag == "waitingOnApproval"))
            {
                if !self.running.keys().any(|(t, _)| t == thread) && self.waiting.len() < 32 {
                    self.waiting
                        .entry(thread.to_owned())
                        .or_insert(Instant::now());
                }
            } else {
                self.waiting.remove(thread);
                self.dialog_watch.remove(thread);
            }
        }
        if matches!(
            method,
            "item/permissions/requestApproval"
                | "item/tool/requestUserInput"
                | "mcpServer/elicitation/request"
        ) {
            self.waiting.remove(thread);
            let kind = if method == "item/permissions/requestApproval" {
                sb_protocol::ApprovalKind::Permissions
            } else {
                sb_protocol::ApprovalKind::Question
            };
            update(Update::Alert { kind });
            return;
        }
        if method == "item/started"
            && p["item"]["type"] == "fileChange"
            && let Some(item_id) = p["item"]["id"].as_str()
            && self.files.len() < 64
        {
            let paths: Vec<_> = p["item"]["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|change| change["path"].as_str())
                .take(100)
                .collect();
            self.files
                .insert((thread.into(), item_id.into()), json!(paths));
        }
        let files = (method == "item/fileChange/requestApproval")
            .then(|| p["itemId"].as_str())
            .flatten()
            .and_then(|id| self.files.remove(&(thread.into(), id.into())));
        let Some(request) = codex_approvals::Request::parse(value, files.as_ref()) else {
            return;
        };
        self.waiting.remove(thread);
        let key = (request.thread.clone(), request.id);
        if self.running.len() < 64 && !self.running.contains_key(&key) {
            let live = Arc::new(AtomicBool::new(true));
            self.running.insert(key, Arc::clone(&live));
            update(Update::Approval(Offer {
                request,
                live,
                commands: sender.clone(),
            }));
        }
    }

    fn tick(&mut self, update: &mut impl FnMut(Update)) {
        let now = Instant::now();
        if self
            .waiting
            .values()
            .any(|at| now - *at >= Duration::from_secs(3))
        {
            self.disable();
            update(Update::ApprovalRoutingFailed);
            return;
        }
        self.awaiting.retain(|(thread, id), at| {
            if now - *at < Duration::from_secs(5) {
                return true;
            }
            self.unconfirmed += 1;
            update(Update::ApprovalUnconfirmed {
                thread: thread.clone(),
                id: *id,
            });
            false
        });
        self.dialog_watch.retain(|_, at| {
            if now - *at < Duration::from_secs(3) {
                return true;
            }
            update(Update::DialogStillOpen);
            false
        });
        self.running.retain(|_, live| live.load(Ordering::Acquire));
        if self.unconfirmed >= 2 {
            self.disable();
            update(Update::ApprovalRoutingFailed);
        }
    }
}

impl Drop for Requests {
    fn drop(&mut self) {
        self.disable();
    }
}

#[allow(clippy::too_many_lines)]
async fn drive_connection(
    mut client: Client,
    threads: &mut lifecycle::Threads,
    commands: &mut mpsc::Receiver<Control>,
    sender: &mpsc::Sender<Control>,
    mut update: impl FnMut(Update) + Send,
) -> bool {
    let mut pending = Vec::new();
    let mut requests = Requests::new();
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let Ok(Ok(ids)) = timeout(
        Duration::from_secs(5),
        lifecycle::loaded(&mut client, |event| pending.push(event.clone())),
    )
    .await
    else {
        return false;
    };
    let mut subscribe_queue: std::collections::VecDeque<_> = ids.into();
    // VT-16b: Codex 0.177 cannot resume a thread before its first turn ("no rollout found").
    // A failed thread is subscribed again when its status changes (at most 3 times).
    let mut retry_on_turn: std::collections::HashMap<String, u8> = std::collections::HashMap::new();
    let mut quota_read = None;
    loop {
        for v in pending.drain(..) {
            requests.event(&v, sender, &mut update);
            if v["method"] == "account/rateLimits/updated"
                && let Some(limits) = sb_adapters::codex::quota::Limits::parse(&v["params"], false)
            {
                update(Update::Quota(limits));
            } else if quota_read.is_some_and(|id| v["id"].as_u64() == Some(id))
                && v.get("method").is_none()
                && let Some(limits) = sb_adapters::codex::quota::Limits::parse(&v["result"], true)
            {
                update(Update::Quota(limits));
            } else if v["method"] == "thread/tokenUsage/updated"
                && v["params"]["threadId"]
                    .as_str()
                    .is_some_and(|thread| requests.subscribed.contains(thread))
            {
                update(Update::Tokens(v["params"].clone()));
            }
            // Measured on 0.177.1: a client not subscribed to a thread gets its
            // `thread/status/changed`, not `turn/started`.
            if matches!(
                v["method"].as_str(),
                Some("thread/status/changed" | "turn/started")
            ) && let Some(id) = v["params"]["threadId"].as_str()
                && retry_on_turn.get(id).is_some_and(|tries| *tries < 3)
                && !subscribe_queue.iter().any(|queued| queued == id)
            {
                subscribe_queue.push_back(id.to_owned());
            }
            if v["method"] == "thread/started"
                && let Some(id) = v["params"]["thread"]["id"].as_str()
                && sb_adapters::claude::is_session_id(id)
            {
                subscribe_queue.push_back(id.into());
            }
            if let Some(event) = threads.event(&v) {
                update(Update::Thread(event));
            }
        }
        if let Some(id) = subscribe_queue.pop_front() {
            if let Ok(result) =
                lifecycle::subscribe(&mut client, &id, |event| pending.push(event.clone())).await
            {
                retry_on_turn.remove(&id);
                requests.subscribed.insert(id.clone());
                if quota_read.is_none() {
                    quota_read = client
                        .request(Request::RateLimitsRead, json!({}))
                        .await
                        .ok();
                }
                update(Update::Subscribed);
                let status = &result["thread"]["status"];
                let cwd = result["thread"]["cwd"]
                    .as_str()
                    .or_else(|| result["cwd"].as_str());
                if let Some(event) = threads.status(&id, status, cwd) {
                    update(Update::Thread(event));
                }
            } else {
                if retry_on_turn.len() < 32 {
                    *retry_on_turn.entry(id).or_default() += 1;
                }
                // An empty thread that cannot be resumed yet must not undo a subscribed one.
                if requests.subscribed.is_empty() {
                    update(Update::SubscribeFailed);
                }
            }
        } else {
            tokio::select! {
                biased;
                value = client.receive() => match value {
                    Ok(v) => pending.push(v),
                    Err(_) => return true,
                },
                _ = tick.tick() => requests.tick(&mut update),
                command = commands.recv() => match command {
                    Some(Control::Approval {thread, id, live, decision}) => {
                        let key = (thread.clone(), id);
                        if requests.running.get(&key).is_some_and(|gate| Arc::ptr_eq(gate, &live))
                            && live.swap(false, Ordering::AcqRel)
                        {
                            requests.running.remove(&key);
                            let Some(choice) = decision.choice() else {
                                update(Update::ApprovalUnconfirmed { thread, id });
                                continue;
                            };
                            if client.approval_result(id, choice).await.is_err() {
                                update(Update::ApprovalUnconfirmed { thread, id });
                                return true;
                            }
                            update(Update::ApprovalWritten { thread: thread.clone(), id });
                            let now = Instant::now();
                            requests.awaiting.insert(key, now);
                            requests.dialog_watch.insert(thread, now);
                        }
                    }
                    Some(Control::Interrupt { thread, turn, sent }) => {
                        let _ = client.request(sb_adapters::codex::ws::Request::Interrupt,
                            json!({ "threadId": thread, "turnId": turn })).await;
                        let _ = sent.send(());
                    }
                    Some(Control::Unsubscribe(thread)) => {
                        Server::unsubscribe(&mut client, &thread).await;
                    }
                    Some(Control::StartTurn { thread, text, reply }) => {
                        if !reply.is_closed() && requests.subscribed.contains(&thread) {
                            let result = client.request(sb_adapters::codex::ws::Request::StartTurn,
                                json!({"threadId": thread, "input":[{"type":"text", "text":text, "text_elements":[]}]})).await;
                            let _ = reply.send(result.is_ok());
                        }
                    }
                    None => return true,
                },
            }
        }
    }
}
