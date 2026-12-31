//! Daemon startup, single-instance mutex, elevation check, idle exit, shutdown, and HKCU Run (`02 §5`, `C-02`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sb_config::SwitchbayConfig;
use sb_ipc::pipe::{ConnectionHandle, IpcError, NamedPipeServerListener, RpcHandler, ServerConfig};
use sb_ipc::security::{
    DaemonMutex, SecurityError, acquire_daemon_mutex, current_user_sid,
    is_current_process_elevated, running_process_images, sync_hkcu_run_value,
};
use sb_protocol::{
    DiagCollectParams, JsonRpcError, PROTOCOL_VERSION, RpcErrorKind, SessionTimelineParams,
};

use sb_store::Store;
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::watch;

use crate::logging::init_daemon_logging;
use crate::session::{ManagerConfig, SessionManager};

/// Session tick: heuristic tier and state timeouts (`05 §5`, `06 §6`).
const SESSION_TICK: Duration = Duration::from_millis(500);
/// Runtime-dir sweep period in ticks (hourly).
const SWEEP_EVERY_TICKS: u64 = 7200;
use crate::paths::{DaemonMetadata, PathsError, SwitchbayPaths};

/// Process exit codes specified in `02 §5` and `02 §7.1`.
pub const EXIT_OK: i32 = 0;
pub const EXIT_ALREADY_RUNNING: i32 = 3;
pub const EXIT_ELEVATED_REFUSED: i32 = 4;
pub const EXIT_FATAL: i32 = 70;

/// Registry subkey and value for `daemon.start_at_login` (`02 §5.1`).
pub const HKCU_RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const HKCU_RUN_VALUE_NAME: &str = "SwitchbayDaemon";

/// Maximum historical `<data>\bin\<v>\` directories retained on disk (`02 §6`).
pub const MAX_RETAINED_BIN_DIRS: usize = 3;

#[derive(Debug, Error)]
pub enum LifecycleError {
    #[error("daemon cannot run elevated (UAC high integrity); refusing to start")]
    Elevated,
    #[error("another Switchbay daemon instance is already running for this user")]
    AlreadyRunning,
    #[error("paths or bootstrap failure: {0}")]
    Paths(#[from] PathsError),
    #[error("IPC transport error: {0}")]
    Ipc(#[from] IpcError),
    #[error("security error: {0}")]
    Security(#[from] SecurityError),
    #[error("store error: {0}")]
    Store(#[from] sb_store::StoreError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl LifecycleError {
    /// Maps a startup/lifecycle error to the normative exit code (`02 §5`).
    #[must_use]
    pub const fn exit_code(&self) -> i32 {
        match self {
            Self::AlreadyRunning => EXIT_ALREADY_RUNNING,
            Self::Elevated => EXIT_ELEVATED_REFUSED,
            Self::Paths(_) | Self::Ipc(_) | Self::Security(_) | Self::Store(_) | Self::Io(_) => {
                EXIT_FATAL
            }
        }
    }
}

/// Configuration knobs passed from CLI / tests into [`run_daemon`].
#[derive(Debug, Clone, Default)]
pub struct DaemonOptions {
    /// Source argument passed to `--started-by` (`ui`, `login`, `manual`).
    pub started_by: String,
    /// Optional forced elevation check result (for testing `EXIT_ELEVATED_REFUSED = 4`).
    pub force_elevated_for_test: Option<bool>,
    /// Override idle-exit timeout in milliseconds (`SWITCHBAY_IDLE_EXIT_MS`, default `daemon_idle_exit_s`).
    pub idle_exit_override: Option<Duration>,
    /// Initial live-session count (default 0; `SWITCHBAY_TEST_LIVE_SESSIONS` for shutdown tests).
    pub initial_live_sessions: u32,
    /// When `false`, skips writing the user's real `HKCU\...\Run` key (set in tests).
    pub sync_real_run_registry: bool,
    /// Skip installing global tracing subscriber (when already installed by test runner).
    pub skip_logging_init: bool,
}

/// Runs the preflight security checks: elevation refusal (`4`) and single-instance mutex (`3`).
///
/// # Errors
/// Returns [`LifecycleError::Elevated`] or [`LifecycleError::AlreadyRunning`].
pub fn run_preflight_checks(
    elevated_override: Option<bool>,
    mutex_name: &str,
) -> Result<DaemonMutex, LifecycleError> {
    let elevated = match elevated_override {
        Some(v) => v,
        None => is_current_process_elevated()?,
    };
    if elevated {
        return Err(LifecycleError::Elevated);
    }

    match acquire_daemon_mutex(mutex_name) {
        Ok(guard) => Ok(guard),
        Err(SecurityError::AlreadyRunning) => Err(LifecycleError::AlreadyRunning),
        Err(err) => Err(LifecycleError::Security(err)),
    }
}

/// Returns the normative daemon single-instance mutex name `Local\Switchbay.Daemon.<SID>`.
///
/// # Errors
/// Returns [`SecurityError`] if querying current user SID fails.
pub fn daemon_mutex_name() -> Result<String, SecurityError> {
    let sid = current_user_sid()?;
    Ok(format!(r"Local\Switchbay.Daemon.{sid}"))
}

/// Syncs `HKCU\<subkey>\SwitchbayDaemon` to `"<daemon_exe>" --started-by login` or removes it (`02 §5.1`).
///
/// # Errors
/// Returns [`SecurityError`] on registry access failure.
pub fn sync_login_autostart(
    enabled: bool,
    daemon_exe: &Path,
    subkey: &str,
) -> Result<(), SecurityError> {
    if enabled {
        let cmd = format!("\"{}\" --started-by login", daemon_exe.display());
        sync_hkcu_run_value(subkey, HKCU_RUN_VALUE_NAME, Some(&cmd))
    } else {
        sync_hkcu_run_value(subkey, HKCU_RUN_VALUE_NAME, None)
    }
}

/// Cleans up old `<data>\bin\<version>\` directories, preserving `current_version`,
/// any directory holding an active process image, and up to `max_keep` newest directories (`02 §6`).
#[must_use]
pub fn cleanup_old_bin_dirs(
    bin_dir: &Path,
    current_version: &str,
    running_images: &[(u32, PathBuf)],
    max_keep: usize,
) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(bin_dir) else {
        return Vec::new();
    };
    let running_lc: Vec<String> = running_images
        .iter()
        .map(|(_, p)| p.to_string_lossy().to_ascii_lowercase())
        .collect();

    let mut dirs: Vec<(PathBuf, std::time::SystemTime)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let mtime = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            (e.path(), mtime)
        })
        .collect();

    // Sort newest first so we retain the `max_keep` most recent versions.
    dirs.sort_by_key(|(_, m)| std::cmp::Reverse(*m));

    let mut kept = HashSet::new();
    let mut removed = Vec::new();
    for (dir, _) in &dirs {
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let dir_prefix = dir.to_string_lossy().to_ascii_lowercase();
        let has_running = running_lc.iter().any(|img| img.starts_with(&dir_prefix));
        if name == current_version || has_running || kept.len() < max_keep {
            kept.insert(dir.clone());
        }
    }

    for (dir, _) in dirs {
        if !kept.contains(&dir) && std::fs::remove_dir_all(&dir).is_ok() {
            removed.push(dir);
        }
    }
    removed
}

struct DaemonRpcHandler {
    version: String,
    settings: crate::settings::Settings,
    paths: SwitchbayPaths,
    started_at: i64,
    pipe: String,
    host: &'static sb_pty::host::HostSelection,
    clients: Arc<AtomicU32>,
    store: Arc<Store>,
    live_sessions: Arc<AtomicU32>,
    shutdown_tx: watch::Sender<bool>,
    terminal: Arc<crate::term::TerminalService>,
    sessions: Arc<SessionManager>,
}

/// `ui.state` keys (`03 §6.25`).
const UI_STATE_KEYS: [&str; 4] = ["layout", "fleet.sort", "fleet.filter", "windows"];
/// Largest stored `ui.state` value (serialized JSON).
const UI_STATE_MAX_BYTES: usize = 64 * 1024;

impl DaemonRpcHandler {
    /// `ui.state.get {key}` → `{value}`; `ui.state.set {key, value}` → `{}` (`03 §6.25`).
    fn ui_state(&self, method: &str, params: &Value) -> Result<Value, JsonRpcError> {
        let invalid = |m: String| rpc_error(RpcErrorKind::InvalidParams, m);
        let internal =
            |e: sb_store::StoreError| rpc_error(RpcErrorKind::InternalError, e.to_string());
        let key = params
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("invalid params: key".into()))?;
        if !UI_STATE_KEYS.contains(&key) {
            return Err(invalid(format!("unknown ui.state key `{key}`")));
        }
        if method == "ui.state.get" {
            let conn = self.store.read_conn().map_err(internal)?;
            let text = sb_store::queries::ui_state(&conn, key).map_err(internal)?;
            let value = text.and_then(|t| serde_json::from_str::<Value>(&t).ok());
            return Ok(json!({ "value": value }));
        }
        let value = params
            .get("value")
            .ok_or_else(|| invalid("invalid params: value".into()))?;
        let value_json = value.to_string();
        if value_json.len() > UI_STATE_MAX_BYTES {
            return Err(invalid("ui.state value is larger than 64 KiB".into()));
        }
        self.store
            .writer()
            .commit(sb_store::WriteOp::SetUiState {
                key: key.to_owned(),
                value_json,
                updated_at: epoch_ms_now(),
            })
            .map_err(internal)?;
        Ok(json!({}))
    }
}

fn rpc_error(kind: RpcErrorKind, message: String) -> JsonRpcError {
    JsonRpcError {
        code: kind.code(),
        message,
        data: Some(json!({ "kind": kind })),
    }
}

impl RpcHandler for DaemonRpcHandler {
    fn handle_request(
        &self,
        conn: &ConnectionHandle,
        method: &str,
        params: Value,
    ) -> Result<Value, JsonRpcError> {
        match method {
            "config.get" => Ok(self.settings.get()),
            "config.set" => self.settings.set(params),
            "daemon.info" => {
                let open = self.host.is_openconsole();
                Ok(json!({
                    "daemonVersion": self.version, "protocolVersion": PROTOCOL_VERSION,
                    "pid": std::process::id(), "startedAt": self.started_at,
                    "dataDir": self.paths.data_dir, "logDir": self.paths.logs_dir(), "dbPath": self.paths.db_path(),
                    "liveSessions": self.live_sessions.load(Ordering::Relaxed),
                    "clients": self.clients.load(Ordering::Relaxed), "pipe": self.pipe,
                    "consoleHost": if open { format!("OpenConsole {}", sb_pty::host::OPENCONSOLE_VERSION) } else { "Windows inbox conhost".into() },
                    "checks": {"SC-H01": if open { "pass" } else { "fallback" }},
                }))
            }
            "ui.state.get" | "ui.state.set" => self.ui_state(method, &params),
            "daemon.ping" => Ok(json!({
                "ok": true,
                "version": self.version,
                "pid": std::process::id(),
            })),
            "daemon.shutdown" => {
                let force = params
                    .get("force")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.sessions.begin_shutdown(force)?;
                // `03 §6.4`: a forced shutdown stops every live session first.
                let stopped = self.sessions.kill_all(false);
                let _ = self.shutdown_tx.send(true);
                Ok(json!({ "stoppedSessions": stopped }))
            }
            "diag.collect" => {
                let options: DiagCollectParams = serde_json::from_value(params).map_err(|e| {
                    rpc_error(RpcErrorKind::InvalidParams, format!("invalid params: {e}"))
                })?;
                serde_json::to_value(self.sessions.collect_diagnostics(options))
                    .map_err(|e| rpc_error(RpcErrorKind::InternalError, e.to_string()))
            }
            "session.timeline" => {
                let p: SessionTimelineParams = serde_json::from_value(params).map_err(|e| {
                    rpc_error(RpcErrorKind::InvalidParams, format!("invalid params: {e}"))
                })?;
                let res = crate::timeline::get_session_timeline(&self.store, &p)
                    .map_err(|e| rpc_error(RpcErrorKind::InternalError, e.to_string()))?;
                serde_json::to_value(res)
                    .map_err(|e| rpc_error(RpcErrorKind::InternalError, e.to_string()))
            }
            "quota.get" => Ok(json!({ "entries": self.sessions.quota_entries() })),
            "quota.refresh" => self.sessions.refresh_quota(params),
            "approval.list" | "approval.history" | "approval.respond" => {
                self.sessions.handle_approval(conn, method, params)
            }
            "term.attach" | "term.detach" | "term.resize" | "term.snapshotText" => {
                self.terminal.handle_request(conn, method, params)
            }
            "session.markSeen" => {
                let result = self.sessions.handle(method, params.clone())?;
                if let Some(session) = params["sessionId"].as_str() {
                    self.sessions.focus_approval_pane(conn, session);
                }
                Ok(result)
            }
            m if m.starts_with("session.")
                || m.starts_with("handoff.")
                || m.starts_with("profile.")
                || m.starts_with("footprint.")
                || m.starts_with("inventory.")
                || m.starts_with("wsl.")
                || matches!(
                    m,
                    "agents.list" | "agents.refresh" | "profile.list" | "worktree.list"
                ) =>
            {
                self.sessions.handle(m, params)
            }
            _ => Err(rpc_error(
                RpcErrorKind::MethodNotFound,
                format!("unknown method `{method}`"),
            )),
        }
    }

    fn after_response(&self, conn: &ConnectionHandle, method: &str, result: &Value) {
        self.terminal.after_response(conn, method, result);
    }

    fn on_term_input(&self, conn: &ConnectionHandle, stream_id: u32, bytes: bytes::Bytes) {
        self.terminal.on_term_input(conn, stream_id, bytes);
    }

    fn on_term_ack(&self, conn: &ConnectionHandle, stream_id: u32, acked_seq: u64) {
        self.terminal.on_term_ack(conn, stream_id, acked_seq);
    }

    fn on_disconnect(&self, conn: &ConnectionHandle) {
        self.terminal.on_disconnect(conn);
        self.sessions.on_disconnect(conn);
    }

    fn on_subscribe(&self, conn: &ConnectionHandle, topics: &[String]) {
        self.sessions.on_subscribe(conn, topics);
    }
}

fn epoch_ms_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0_i64, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Runs the complete `switchbayd` lifecycle until clean shutdown (`0`) or startup refusal (`3`/`4`/`70`).
#[must_use]
pub fn run_daemon(opts: &DaemonOptions) -> i32 {
    sb_pty::reset_inherited_ctrl_c_ignore();

    let mutex_name = match daemon_mutex_name() {
        Ok(m) => m,
        Err(err) => {
            eprintln!("switchbayd SID resolution failed: {err}");
            return EXIT_FATAL;
        }
    };

    let _mutex_guard = match run_preflight_checks(opts.force_elevated_for_test, &mutex_name) {
        Ok(guard) => guard,
        Err(err) => {
            eprintln!("switchbayd preflight failed: {err}");
            return err.exit_code();
        }
    };

    match run_daemon_inner(opts) {
        Ok(()) => EXIT_OK,
        Err(err) => {
            eprintln!("switchbayd exited with error: {err}");
            err.exit_code()
        }
    }
}

fn run_daemon_inner(opts: &DaemonOptions) -> Result<(), LifecycleError> {
    let paths = SwitchbayPaths::resolve()?;
    paths.bootstrap_dirs()?;

    let cfg = match std::fs::read_to_string(paths.config_path()) {
        Ok(raw) => sb_config::load_with_recovery(&raw).0,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => SwitchbayConfig::default(),
        Err(err) => return Err(LifecycleError::Io(err)),
    };

    let _log_guard = if opts.skip_logging_init {
        None
    } else {
        init_daemon_logging(
            &paths.logs_dir(),
            &cfg.logging.level,
            usize::try_from(cfg.logging.max_files).unwrap_or(10),
        )
        .ok()
    };

    // `04 §10.1`: a windowless daemon may be put in efficiency mode (EcoQoS), which halves
    // terminal throughput on hybrid CPUs (NFR-011). Opt out; failure is non-fatal.
    if let Err(err) = sb_pty::power::opt_out_of_power_throttling() {
        tracing::warn!(event = "power_throttling_opt_out_failed", error = %err);
    }

    let version = env!("CARGO_PKG_VERSION").to_string();

    // SC-H01: select the console host once per daemon (bundled OpenConsole next to
    // switchbayd.exe, else inbox) and cache the result (16 §2).
    let host = sb_pty::default_host();
    let mut caps_cache = crate::selfcheck::SelfCheckCache::load(&paths.cache_dir());
    let _ = crate::selfcheck::record_host_selection(&mut caps_cache, host, epoch_ms_now(), None);

    if opts.sync_real_run_registry
        && let Ok(exe) = std::env::current_exe()
    {
        let _ = sync_login_autostart(cfg.general.start_daemon_at_login, &exe, HKCU_RUN_SUBKEY);
    }

    if let Ok(images) = running_process_images() {
        let _ = cleanup_old_bin_dirs(&paths.bin_dir(), &version, &images, MAX_RETAINED_BIN_DIRS);
    }

    let pipe_name = DaemonMetadata::user_pipe_name()?;
    let token = DaemonMetadata::generate_token()?;

    let worker_threads = std::thread::available_parallelism()
        .map_or(2, std::num::NonZeroUsize::get)
        .min(4);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .enable_all()
        .build()?;

    let idle_timeout = opts
        .idle_exit_override
        .unwrap_or_else(|| Duration::from_secs(cfg.general.daemon_idle_exit_s.max(1)));

    let live_sessions = Arc::new(AtomicU32::new(opts.initial_live_sessions));
    rt.block_on(run_async_loop(
        LoopInputs {
            paths,
            config: cfg,
            version,
            pipe_name,
            token,
            host,
        },
        live_sessions,
        idle_timeout,
    ))
}

struct LoopInputs {
    paths: SwitchbayPaths,
    config: SwitchbayConfig,
    version: String,
    pipe_name: String,
    token: String,
    host: &'static sb_pty::HostSelection,
}

/// `switchbay-ctrl.exe` next to the running `switchbayd.exe` (`04 §6`).
fn ctrl_helper_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("switchbay-ctrl.exe")))
        .unwrap_or_else(|| PathBuf::from("switchbay-ctrl.exe"))
}

async fn run_async_loop(
    inputs: LoopInputs,
    live_sessions: Arc<AtomicU32>,
    idle_timeout: Duration,
) -> Result<(), LifecycleError> {
    let LoopInputs {
        paths,
        config,
        version,
        pipe_name,
        token,
        host,
    } = inputs;
    let store = Arc::new(Store::open(&paths.db_path())?);
    crate::session::restore::mark_lost(&store, epoch_ms_now())?;

    let listener = match NamedPipeServerListener::bind(&pipe_name) {
        Ok(l) => l,
        Err(IpcError::Io(io_err)) if io_err.raw_os_error() == Some(5) => {
            // `ERROR_ACCESS_DENIED` on `first_pipe_instance(true)` means another instance/squatter holds the pipe.
            return Err(LifecycleError::AlreadyRunning);
        }
        Err(err) => return Err(LifecycleError::Ipc(err)),
    };
    let active_clients = listener.active_clients_counter();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let meta = DaemonMetadata {
        pid: std::process::id(),
        version: version.clone(),
        protocol_version: PROTOCOL_VERSION.to_string(),
        pipe: pipe_name,
        token: token.clone(),
        started_at: epoch_ms_now(),
    };
    paths.write_daemon_json(&meta)?;

    let server_cfg = Arc::new(ServerConfig {
        token,
        hello_timeout: sb_ipc::pipe::DEFAULT_HELLO_TIMEOUT,
        daemon_version: version.clone(),
        features: vec!["lifecycle".to_string()],
    });
    let terminal = Arc::new(crate::term::TerminalService::default());
    let settings = crate::settings::Settings::new(paths.config_path(), config.clone());
    let sessions = SessionManager::new(
        ManagerConfig {
            paths: paths.clone(),
            config,
            version: version.clone(),
            host,
            ctrl_exe: ctrl_helper_path(),
            live_counter: Arc::clone(&live_sessions),
        },
        Arc::clone(&store),
        Arc::clone(&terminal),
    );
    let _ = sessions.sweep_runtime_dirs();
    let handler: Arc<dyn RpcHandler> = Arc::new(DaemonRpcHandler {
        terminal,
        sessions: Arc::clone(&sessions),
        version,
        settings,
        paths: paths.clone(),
        started_at: meta.started_at,
        pipe: meta.pipe,
        host,
        clients: Arc::clone(&active_clients),
        store: Arc::clone(&store),
        live_sessions: Arc::clone(&live_sessions),
        shutdown_tx: shutdown_tx.clone(),
    });
    let tick_task = spawn_session_tick(Arc::clone(&sessions));

    let server_task = tokio::spawn(listener.run(server_cfg, handler, shutdown_rx));
    let idle_tx = shutdown_tx.clone();
    let idle_clients = Arc::clone(&active_clients);
    let idle_live = Arc::clone(&live_sessions);
    let idle_task = tokio::spawn(async move {
        monitor_idle_exit(idle_timeout, idle_clients, idle_live, idle_tx).await;
    });

    let mut term_rx = shutdown_tx.subscribe();
    tokio::select! {
        res = tokio::signal::ctrl_c() => {
            if res.is_ok() {
                tracing::info!(event = "daemon_ctrl_c", "shutting down on console signal");
                let _ = crate::session::restore::mark_exited(&store, epoch_ms_now(), "os_shutdown");
                let _ = shutdown_tx.send(true);
            }
        }
        () = async {
            while !*term_rx.borrow() {
                if term_rx.changed().await.is_err() {
                    break;
                }
            }
        } => {}
    }

    // `NFR-013`: no orphans. Kill every live run before the store closes.
    tick_task.abort();
    let killer = Arc::clone(&sessions);
    let _ = tokio::task::spawn_blocking(move || killer.kill_all(true)).await;
    let _ = store.writer().flush().await;
    idle_task.abort();
    let _ = server_task.await;
    let _ = std::fs::remove_file(paths.daemon_json_path());
    Ok(())
}

/// Session tick and the hourly runtime-dir sweep.
fn spawn_session_tick(sessions: Arc<SessionManager>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(SESSION_TICK);
        let mut ticks: u64 = 0;
        loop {
            interval.tick().await;
            sessions.tick();
            ticks += 1;
            if ticks.is_multiple_of(SWEEP_EVERY_TICKS) {
                let _ = sessions.sweep_runtime_dirs();
            }
        }
    })
}

async fn monitor_idle_exit(
    idle_timeout: Duration,
    active_clients: Arc<AtomicU32>,
    live_sessions: Arc<AtomicU32>,
    shutdown_tx: watch::Sender<bool>,
) {
    let mut idle_since: Option<Instant> = None;
    // NFR-004: a tenth of the idle timeout, so an idle daemon wakes about once a second
    // instead of 40 times; short test overrides still exit promptly.
    let poll = (idle_timeout / 10).clamp(Duration::from_millis(25), Duration::from_secs(1));
    loop {
        tokio::time::sleep(poll).await;
        if *shutdown_tx.borrow() {
            return;
        }
        let busy =
            active_clients.load(Ordering::SeqCst) > 0 || live_sessions.load(Ordering::SeqCst) > 0;
        if busy {
            idle_since = None;
        } else {
            let start = *idle_since.get_or_insert_with(Instant::now);
            if start.elapsed() >= idle_timeout {
                tracing::info!(
                    event = "daemon_idle_exit",
                    "exiting cleanly after idle timeout"
                );
                let _ = shutdown_tx.send(true);
                return;
            }
        }
    }
}
