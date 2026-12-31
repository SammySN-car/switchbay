//! Session manager (`03 §6.6–§6.11`, `04`, task C-09): launch, resume, list/get, stop, kill,
//! interrupt, rename, remove, markSeen, sendText; `session.*` notifications.
//!

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::quota::{self, QuotaBook};
use bytes::Bytes;
use sb_adapters::generic::GenericAdapterError;
use sb_adapters::generic::{
    HeuristicConfig, HeuristicEvaluator, expand_launch_args, expand_resume_args, is_resumable,
    map_generic_bell, map_generic_osc9, map_generic_osc777, map_generic_osc7501,
};
use sb_adapters::{agy as agy_adapter, claude, codex, detect, gemini as gemini_adapter};
use sb_config::{GenericPreset, SwitchbayConfig};
use sb_ipc::pipe::ConnectionHandle;
use sb_protocol::{
    AgentId, ApprovalCapability, ApprovalHistoryParams, ApprovalKind, ApprovalListParams,
    ApprovalListResult, ApprovalRespondResult, CodexMode, CodexTransport, ConptyHostKind,
    HandoffLastMessageSource, HooksCapability, InterruptKind, JsonRpcError, LaunchMode,
    NeedsYouKind, Osc7501Capability, QuotaCapability, RpcErrorKind, SelfCheckStatus, SendTextVia,
    SessionCapabilities, SessionExitInfo, SessionExitReason, SessionGetParams, SessionGetResult,
    SessionInterruptParams, SessionKillParams, SessionLaunchParams, SessionListParams,
    SessionListResult, SessionMarkSeenParams, SessionMarkSeenResult, SessionRemoveParams,
    SessionRenameParams, SessionResumeParams, SessionSendTextParams, SessionSendTextResult,
    SessionStopParams, SessionStopResult, SessionSummary, Source, StateClaimRecord, StateInfo,
    StateName, TermSize, TimelineEventKind, WorktreeCreatedBy, WorktreeInfo, WorktreeSpec,
};
use sb_protocol::{QuotaEntry, QuotaSource, SessionCostUsd, StatusCmdCapability};
use sb_pty::shim::NpmShimMode;
use sb_pty::{ConsoleHost, HostSelection, JobDrainOutcome, JobHandle, OwnedHandle, PtySize};
use sb_state::{ClaimInput, ParsedSignal, StateConfig, StateEngine, StateEvent};
use sb_store::{Store, WriteOp};
use sb_vt::{HostKind, HostTitleFilter, Osc7501Status, OscEvent, PipelineConfig, Theme, VtEvent};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::env::{
    AdapterEnv, DEFAULT_PROFILE_ID, EnvRequest, ProfileEnv, TerminalTheme, build_session_env,
    user_base_environment,
};
use super::launch::{
    MAX_INITIAL_PROMPT_CHARS, Resolved, build_launch, find_preset, invalid_params, launch_mode,
    redact_prompt, resolve_agent, resolve_command, rpc_err, search_env, spawn_error,
};
use super::linux::Guest;
use super::runtime::{self, HookConfig, LaunchRecord};
use crate::approvals::{Broker, HookDelivery};
use crate::paths::SwitchbayPaths;
use crate::selfcheck::{SelfCheckCache, SelfCheckScope};
use crate::term::{TerminalService, TerminalSession};
use crate::timeline::{
    NewTimelineEvent, append_timeline_event, get_state_history, persist_state_claim,
    persist_state_transition,
};
use crate::wsl::Place;

/// Scrollback lines replayed in a snapshot (`03 §8.3`, `term.replay_lines` default).
const REPLAY_LINES: u16 = 5000;
/// `session.sendText` limit (`03 §6.11`).
const MAX_SEND_TEXT_CHARS: usize = 8000;
/// `session.stop` default grace (`03 §6.9`).
const DEFAULT_GRACE_MS: u64 = 3000;
/// Grace cap so `session.stop` answers inside the 10 s request limit (`03 §4`).
const MAX_GRACE_MS: u64 = 8000;
/// Pause between the two Ctrl+C of a graceful stop (`04 §6`).
const STOP_CTRL_C_GAP: Duration = Duration::from_millis(500);
/// How long kill/remove/shutdown wait for a run to finish its exit bookkeeping.
const EXIT_WAIT: Duration = Duration::from_secs(5);
/// `switchbay-ctrl.exe` timeout (`04 §6`, `SC-H06`).
const CTRL_HELPER_TIMEOUT: Duration = Duration::from_secs(5);
/// `SC-H05`: wait for `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` after the direct child exits.
const JOB_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);
/// A repeated heuristic claim is re-submitted at most this often (keeps its TTL fresh).
const HEURISTIC_REFRESH_MS: i64 = 1000;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Current time in epoch milliseconds.
#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn enum_str<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, JsonRpcError> {
    serde_json::from_value(params).map_err(|e| {
        rpc_err(
            RpcErrorKind::InvalidParams,
            format!("invalid params: {e}"),
            json!({}),
        )
    })
}

fn to_value<T: Serialize>(v: &T) -> Result<Value, JsonRpcError> {
    serde_json::to_value(v)
        .map_err(|e| rpc_err(RpcErrorKind::InternalError, e.to_string(), json!({})))
}

fn not_found(session_id: &str) -> JsonRpcError {
    rpc_err(
        RpcErrorKind::SessionNotFound,
        "session not found",
        json!({ "sessionId": session_id }),
    )
}

fn not_running(session_id: &str) -> JsonRpcError {
    rpc_err(
        RpcErrorKind::SessionNotRunning,
        "session has no live run",
        json!({ "sessionId": session_id }),
    )
}

fn exit_code_i32(code: u32) -> i32 {
    i32::from_ne_bytes(code.to_ne_bytes())
}

/// Runs a blocking wait without stalling other tasks of a multi-thread runtime.
fn blocking<R>(f: impl FnOnce() -> R) -> R {
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(f)
        }
        _ => f(),
    }
}

/// Fixed inputs of the session manager.
pub struct ManagerConfig {
    pub paths: SwitchbayPaths,
    pub config: SwitchbayConfig,
    pub version: String,
    /// `SC-H01` result for this daemon.
    pub host: &'static HostSelection,
    /// `switchbay-ctrl.exe` next to `switchbayd.exe` (`04 §6`).
    pub ctrl_exe: PathBuf,
    /// Live-session count used by idle exit and `daemon.shutdown`.
    pub live_counter: Arc<AtomicU32>,
}

/// The exit code a finished run reported (`None` when it could not be read).
#[derive(Clone, Copy)]
struct RunExit {
    code: Option<i32>,
}

/// Exit bookkeeping finished for a run.
#[derive(Default)]
struct Finished {
    done: Mutex<Option<RunExit>>,
    cv: Condvar,
}

impl Finished {
    fn set(&self, code: Option<i32>) {
        *lock(&self.done) = Some(RunExit { code });
        self.cv.notify_all();
    }

    fn wait(&self, timeout: Duration) -> Option<RunExit> {
        let guard = lock(&self.done);
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, timeout, |d| d.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        *guard
    }
}

/// Handles `stop`, `kill` and `remove` use without holding the session lock.
struct RunControl {
    process: Arc<OwnedHandle>,
    job: Arc<JobHandle>,
    cause: Arc<Mutex<EndCause>>,
    finished: Arc<Finished>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndCause {
    Exit,
    Stopped,
    Killed,
    DaemonExit,
}

/// A live run (`00 §4`: one process lifetime).
struct RunHandle {
    run_id: String,
    kind: &'static str,
    pid: u32,
    program: String,
    args_json: String,
    started_at: i64,
    process: Arc<OwnedHandle>,
    job: Arc<JobHandle>,
    terminal: Arc<TerminalSession>,
    _hooks: sb_hookd::HookListener,
    next_git_poll: Option<Instant>,
    worktree_discovery: Option<crate::worktree::Discovery>,
    trust_deadline: Option<Instant>,
    http_arrival: Option<super::claude::HttpArrival>,
    startup_retry: Option<RunPlan>,
    registry: Option<super::claude::RegistryWatch>,
    codex: Option<super::codex::Run>,
    remote: Option<Arc<super::codex_server::Remote>>,
    gemini: Option<super::gemini::Run>,
    agy: Option<super::agy::Run>,
    cause: Arc<Mutex<EndCause>>,
    finished: Arc<Finished>,
}

struct SessionInner {
    summary: SessionSummary,
    preset: Option<GenericPreset>,
    launch_options: Value,
    engine: StateEngine,
    /// Whether `engine` holds this session's state (a run started in this daemon).
    engine_active: bool,
    transitions_seen: usize,
    /// VT-16b: a Codex session that answers from the inbox waits briefly for the app-server
    /// request before raising an alert-only card, so each prompt has one card.
    deferred_alert: Option<DeferredAlert>,
    run: Option<RunHandle>,
    /// `SC-H05`: processes left in the job after the direct child exited.
    lingering_job: Option<Arc<JobHandle>>,
    detached_codex: Option<Arc<super::codex_server::Remote>>,
    last_output_at: Option<i64>,
    last_heuristic: Option<(StateName, Option<NeedsYouKind>, i64)>,
    heuristic: Option<HeuristicEvaluator>,
    /// `SC-H06` failed for the current run: Ctrl+Break is hidden for it.
    ctrl_break_unavailable: bool,
    last_message: Option<crate::handoff::CapturedMessage>,
    startup_retry: Option<RunPlan>,
}

struct SessionEntry {
    id: String,
    inner: Mutex<SessionInner>,
    start_lock: Mutex<()>,
}

struct Subscriber {
    conn: ConnectionHandle,
    topics: HashSet<String>,
}

/// One notification to send to `sessions` subscribers after the entry lock is released.
type Outbox = Vec<(&'static str, Value)>;

const DEFAULT_PROFILE: &str = DEFAULT_PROFILE_ID;

/// A footprint operation run in the background (`03 §6.24`).
#[derive(Debug, Clone, Copy)]
enum FootprintOp {
    Baseline,
    Check(crate::footprint::Trigger),
}

/// The session manager.
pub struct SessionManager {
    cfg: ManagerConfig,
    approvals: Broker,
    handoffs: crate::handoff::Service,
    footprint: crate::footprint::Service,
    /// Profiles with an inventory scan running (`-32050`).
    inventory_busy: Mutex<HashSet<String>>,
    store: Arc<Store>,
    terminal: Arc<TerminalService>,
    sessions: Mutex<BTreeMap<String, Arc<SessionEntry>>>,
    subscribers: Mutex<HashMap<u64, Subscriber>>,
    weak_self: Weak<SessionManager>,
    version_cache: detect::VersionCache,
    shutting_down: AtomicBool,
    session_start_gate: RwLock<()>,
    agents_poll: Mutex<BTreeMap<(String, String), Instant>>,
    quota: Mutex<QuotaBook>,
    handoff_offers: Mutex<HashSet<(String, Option<i64>)>>,
}

/// What a run starts with.
#[derive(Clone)]
struct RunPlan {
    kind: &'static str,
    preset: Option<GenericPreset>,
    vendor: Option<VendorPlan>,
    args: Vec<String>,
    profile: ProfileEnv,
    cwd: PathBuf,
    size: TermSize,
    initial_prompt: Option<String>,
    detached_codex: Option<Arc<super::codex_server::Remote>>,
}

#[derive(Clone)]
struct VendorPlan {
    agent: AgentId,
    session_id: String,
    worktree: Option<String>,
    name: Option<String>,
    model: Option<String>,
    retry_with_fallback: bool,
    codex_profile: Option<String>,
    new_worktree: bool,
}

fn sideload_key(profile: &str) -> String {
    if profile == DEFAULT_PROFILE_ID {
        "sideload_disabled".into()
    } else {
        format!("sideload_disabled:{profile}")
    }
}

/// A started run plus what the summary needs.
struct Started {
    run: RunHandle,
    host: ConptyHostKind,
    launch_mode: LaunchMode,
    host_check: SelfCheckStatus,
    agent_version: Option<String>,
    hooks_active_by_design: bool,
    codex_worktree: Option<super::gemini::Worktree>,
    hook_events: tokio::sync::mpsc::Receiver<HookDelivery>,
    io: RunIo,
}

struct RunIo {
    reader: Box<dyn std::io::Read + Send>,
    writer: Arc<Mutex<Box<dyn std::io::Write + Send>>>,
    closer: Box<dyn FnOnce() + Send>,
}

fn state_config(cfg: &SwitchbayConfig) -> StateConfig {
    StateConfig {
        starting_timeout_s: cfg.state.starting_timeout_s,
        override_grace_ms: i64::try_from(cfg.state.override_grace_ms).unwrap_or(2000),
        hint_ttl_s: cfg.state.hint_ttl_s,
        heuristic_working_ttl_ms: cfg.state.heuristic_working_ttl_ms,
        heuristic_quiet_ms: cfg.state.heuristic_quiet_ms,
        working_unknown_after_s: cfg.state.working_unknown_after_s,
        stale_badge_after_s: cfg.state.stale_badge_after_s,
        ..StateConfig::default()
    }
}

fn theme(cfg: &SwitchbayConfig) -> TerminalTheme {
    if cfg.terminal.theme.to_ascii_lowercase().contains("light") {
        TerminalTheme::Light
    } else {
        TerminalTheme::Dark
    }
}

fn run_capabilities(
    agent: AgentId,
    preset: Option<&GenericPreset>,
    started: &Started,
) -> SessionCapabilities {
    let mut capabilities = base_capabilities(
        preset,
        started.host,
        started.launch_mode,
        started.host_check,
    );
    if agent == AgentId::Claude {
        capabilities.resume = true;
        capabilities.hooks = HooksCapability::Disabled;
        if started.hooks_active_by_design {
            capabilities.hooks = HooksCapability::Pending;
            capabilities.status_sources.insert(0, Source::Hook);
            capabilities.handoff_last_message = HandoffLastMessageSource::StopHook;
            capabilities.approvals = ApprovalCapability::Answer;
        }
    }
    if agent == AgentId::Codex {
        capabilities.status_sources = vec![
            Source::Osc7501,
            Source::Osc9,
            Source::Heuristic,
            Source::Process,
        ];
        capabilities.resume = true;
        capabilities.codex_mode = Some(CodexMode::Tui);
        capabilities.codex_transport = Some(CodexTransport::None);
        if let Some(remote) = &started.run.remote {
            capabilities.codex_mode = Some(CodexMode::AppServer);
            capabilities.handoff_last_message = HandoffLastMessageSource::AppServer;
            capabilities.codex_transport = Some(remote.server.kind());
            capabilities.status_sources.insert(0, Source::AppServer);
            capabilities.quota = QuotaCapability::Vendor;
        }
    }
    if let Some(agy) = &started.run.agy {
        capabilities.resume = true;
        capabilities.status_sources.insert(0, Source::StatusCmd);
        if agy.hooks_dir.is_some() {
            capabilities.status_sources.insert(0, Source::Hook);
        }
        capabilities.status_cmd = Some(if agy.settings.is_some() {
            StatusCmdCapability::Pending
        } else {
            StatusCmdCapability::Inactive
        });
        capabilities.quota = QuotaCapability::Vendor;
        capabilities.hooks = if agy.hooks_dir.is_some() {
            HooksCapability::Pending
        } else {
            HooksCapability::Disabled
        };
        capabilities.self_checks.insert(
            "SC-A08".into(),
            if agy.settings.is_some() {
                SelfCheckStatus::Pass
            } else {
                SelfCheckStatus::Fallback
            },
        );
    }
    if agent == AgentId::Gemini {
        capabilities.status_sources = vec![
            Source::Title,
            Source::Osc9,
            Source::Heuristic,
            Source::Process,
        ];
        capabilities.title_signal = Some(sb_protocol::TitleSignalCapability::Pending);
        capabilities.resume = started
            .agent_version
            .as_deref()
            .and_then(numeric_version)
            .is_some_and(|v| v >= (0, 55, 0));
        capabilities.hooks = HooksCapability::Disabled;
        if let Some(gemini) = &started.run.gemini {
            capabilities.self_checks.insert(
                "SC-G04".into(),
                if gemini.osc_notifications {
                    SelfCheckStatus::Pass
                } else {
                    SelfCheckStatus::Fallback
                },
            );
            capabilities.self_checks.insert(
                "SC-G07".into(),
                if gemini.consumer {
                    SelfCheckStatus::Fallback
                } else {
                    SelfCheckStatus::Pass
                },
            );
        }
        if started.hooks_active_by_design {
            capabilities.hooks = HooksCapability::Pending;
            capabilities.status_sources.insert(0, Source::Hook);
            capabilities.handoff_last_message = HandoffLastMessageSource::AfterAgentHook;
        }
    }
    capabilities
}

fn base_capabilities(
    preset: Option<&GenericPreset>,
    host: ConptyHostKind,
    mode: LaunchMode,
    check: SelfCheckStatus,
) -> SessionCapabilities {
    SessionCapabilities {
        status_sources: vec![
            Source::Osc7501,
            Source::Osc9,
            Source::Osc777,
            Source::Bell,
            Source::Heuristic,
            Source::Process,
        ],
        approvals: ApprovalCapability::Alert,
        quota: QuotaCapability::None,
        resume: preset.is_some_and(is_resumable),
        handoff_last_message: HandoffLastMessageSource::None,
        hooks: HooksCapability::Na,
        osc7501: Osc7501Capability::NotSeen,
        conpty_host: host,
        launch_mode: mode,
        codex_mode: None,
        codex_transport: None,
        status_cmd: None,
        title_signal: None,
        self_checks: BTreeMap::from([("SC-H01".to_string(), check)]),
    }
}

fn osc7501_capability(status: Osc7501Status) -> Osc7501Capability {
    match status {
        Osc7501Status::NotSeen => Osc7501Capability::NotSeen,
        Osc7501Status::QuerySeen => Osc7501Capability::QuerySeen,
        Osc7501Status::Active => Osc7501Capability::Active,
    }
}

fn numeric_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut nums = text.split('.').map(str::parse::<u64>);
    Some((nums.next()?.ok()?, nums.next()?.ok()?, nums.next()?.ok()?))
}

/// Rebuilds the `k=v:k=v` payload of an OSC 7501 record for the signal mappers.
fn osc7501_payload(fields: &[(String, String)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn starting_state(at: i64) -> StateInfo {
    StateInfo {
        state: StateName::Starting,
        needs_you_kind: None,
        error_kind: None,
        source: Source::Process,
        since: at,
        detail: None,
        seen: true,
        stale: None,
    }
}

impl SessionManager {
    /// Creates the manager and loads the non-removed sessions persisted by earlier runs.
    pub fn new(cfg: ManagerConfig, store: Arc<Store>, terminal: Arc<TerminalService>) -> Arc<Self> {
        let mgr = Arc::new_cyclic(|weak| Self {
            handoffs: crate::handoff::Service::new(Arc::clone(&store), cfg.config.handoff.clone()),
            footprint: crate::footprint::Service::new(
                Arc::clone(&store),
                cfg.paths.data_dir.clone(),
                cfg.config.footprint.clone(),
            ),
            inventory_busy: Mutex::new(HashSet::new()),
            approvals: Broker::new(
                Arc::clone(&store),
                &cfg.config.privacy.redact_patterns,
                cfg.config.approvals.hold_without_ui,
            ),
            cfg,
            store,
            terminal,
            sessions: Mutex::new(BTreeMap::new()),
            subscribers: Mutex::new(HashMap::new()),
            weak_self: weak.clone(),
            version_cache: detect::VersionCache::default(),
            shutting_down: AtomicBool::new(false),
            session_start_gate: RwLock::new(()),
            agents_poll: Mutex::new(BTreeMap::new()),
            quota: Mutex::default(),
            handoff_offers: Mutex::new(HashSet::new()),
        });
        mgr.load_persisted();
        if mgr.footprint.needs_startup_baseline() {
            mgr.footprint_op(FootprintOp::Baseline, DEFAULT_PROFILE.to_owned(), None);
        }
        mgr
    }

    /// Runs a footprint operation off the request thread and announces it with
    /// `footprint.completed` (`03 §6.24`). Returns the operation id.
    fn footprint_op(&self, op: FootprintOp, profile_id: String, run_id: Option<String>) -> String {
        let operation_id = format!("op_{}", super::ids::new_ulid());
        let id = operation_id.clone();
        let weak = self.weak_self.clone();
        let spawned = std::thread::Builder::new()
            .name("sb-footprint".into())
            .spawn(move || {
                let Some(mgr) = weak.upgrade() else {
                    return;
                };
                let payload = match op {
                    FootprintOp::Baseline => {
                        if let Err(error) = mgr.footprint.baseline(&profile_id) {
                            tracing::warn!(event = "footprint_baseline_failed", %error);
                        }
                        json!({ "operationId": id, "kind": "baseline" })
                    }
                    FootprintOp::Check(trigger) => {
                        match mgr.footprint.check(&profile_id, trigger, run_id.as_deref()) {
                            Ok(result) => {
                                json!({ "operationId": id, "kind": "check", "result": result })
                            }
                            Err(error) => {
                                tracing::warn!(event = "footprint_check_failed", %error);
                                json!({ "operationId": id, "kind": "check" })
                            }
                        }
                    }
                };
                mgr.broadcast(vec![("footprint.completed", payload)]);
            });
        if let Err(error) = spawned {
            tracing::warn!(event = "footprint_spawn_failed", %error);
        }
        operation_id
    }

    /// FR-1004: automatic check after a run exits, at most once per profile per 60 s.
    fn footprint_after_run(&self, profile_id: &str, run_id: &str) {
        if !self.footprint.auto_check()
            || self.shutting_down.load(Ordering::Acquire)
            || self.footprint.is_busy(profile_id)
            || !self.footprint.claim_auto(profile_id, now_ms())
        {
            return;
        }
        self.footprint_op(
            FootprintOp::Check(crate::footprint::Trigger::RunExit),
            profile_id.to_owned(),
            Some(run_id.to_owned()),
        );
    }

    /// `agents.<id>` settings: program name, executable names, configured path, env, node opts.
    fn agent_settings(
        config: &SwitchbayConfig,
        agent: AgentId,
    ) -> (
        &'static str,
        &'static [&'static str],
        &str,
        &BTreeMap<String, String>,
        bool,
    ) {
        let a = &config.agents;
        match agent {
            AgentId::Claude => (
                "claude",
                &["claude.exe"],
                a.claude.path.as_str(),
                &a.claude.env,
                a.claude.keep_node_options,
            ),
            AgentId::Codex => (
                "codex",
                &["codex.exe", "codex.cmd"],
                a.codex.path.as_str(),
                &a.codex.env,
                a.codex.keep_node_options,
            ),
            AgentId::Gemini => (
                "gemini",
                &["gemini.cmd", "gemini.exe"],
                a.gemini.path.as_str(),
                &a.gemini.env,
                a.gemini.keep_node_options,
            ),
            AgentId::Agy => ("agy", &["agy.exe"], a.agy.path.as_str(), &a.agy.env, false),
            AgentId::Generic => ("generic", &[], "", &a.claude.env, false),
        }
    }

    /// Resolves an agent CLI and the environment its inventory commands run with: the session
    /// environment of `04 §4` (profile variables, credential stripping, `agents.<id>.env`)
    /// without the per-session Switchbay variables. Gemini runs with
    /// `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` unset (`05 §4.8`).
    fn inventory_prepare(
        &self,
        agent: AgentId,
        profile: &ProfileEnv,
    ) -> Result<crate::inventory::Prepared, String> {
        let config = &self.cfg.config;
        let (name, names, path, user_env, keep_node_options) = Self::agent_settings(config, agent);
        if names.is_empty() {
            return Err("generic presets have no inventory commands".into());
        }
        let configured = (!path.is_empty()).then(|| Path::new(path));
        let exe = resolve_agent(name, names, configured, &search_env(config))
            .map_err(|e| format!("{name} is not installed or not found: {}", e.message))?;
        let base = user_base_environment()?;
        let mut adapter = AdapterEnv::default();
        match agent {
            AgentId::Codex => {
                adapter.remove = codex::ENV_REMOVE.iter().map(|v| (*v).to_owned()).collect();
            }
            AgentId::Gemini => {
                adapter.remove = super::gemini::ENV_REMOVE
                    .iter()
                    .map(|v| (*v).to_owned())
                    .chain(std::iter::once(
                        "GEMINI_CLI_SYSTEM_DEFAULTS_PATH".to_owned(),
                    ))
                    .collect();
            }
            _ => {}
        }
        let default_profile = ProfileEnv::default_profile();
        // agy has no per-pane profiles: it always uses the default account.
        let profile = if agent == AgentId::Agy && profile.agy_adc_file.is_none() {
            &default_profile
        } else {
            profile
        };
        let hook_cfg = PathBuf::new();
        let env = build_session_env(
            base,
            &EnvRequest {
                agent,
                version: &self.cfg.version,
                session_id: "inventory",
                run_id: "inventory",
                hook_cfg: &hook_cfg,
                theme: theme(config),
                keep_node_options,
                profile,
                adapter: &adapter,
                user_env,
            },
        )
        .map_err(|e| e.to_string())?;
        let mut env = env.into_block();
        env.retain(|key, _| {
            ![
                "SWITCHBAY_SESSION_ID",
                "SWITCHBAY_RUN_ID",
                "SWITCHBAY_AGENT",
                "SWITCHBAY_HOOK_CFG",
            ]
            .iter()
            .any(|n| key.eq_ignore_ascii_case(n))
        });
        Ok(crate::inventory::Prepared { exe, env })
    }

    fn inventory_roots(
        profile: &ProfileEnv,
        repo: Option<PathBuf>,
    ) -> crate::inventory::files::Roots {
        let var = |name: &str, fallback: &str| {
            std::env::var_os(name).map_or_else(|| PathBuf::from(fallback), PathBuf::from)
        };
        let home = var("USERPROFILE", "C:\\Users\\Default");
        let home_dir = |own: Option<&PathBuf>, name: &str, default: PathBuf| {
            crate::footprint::agent_home(own.map(PathBuf::as_path), name, default)
        };
        let (claude, explicit) = home_dir(
            profile.claude_config_dir.as_ref(),
            "CLAUDE_CONFIG_DIR",
            home.join(".claude"),
        );
        let claude_json = if explicit {
            claude.join(".claude.json")
        } else {
            home.join(".claude.json")
        };
        crate::inventory::files::Roots {
            claude,
            claude_json,
            codex: home_dir(
                profile.codex_home.as_ref(),
                "CODEX_HOME",
                home.join(".codex"),
            )
            .0,
            gemini_home: home_dir(
                profile.gemini_cli_home.as_ref(),
                "GEMINI_CLI_HOME",
                home.clone(),
            )
            .0,
            home,
            program_data: var("ProgramData", "C:\\ProgramData"),
            repo,
        }
    }

    fn handle_inventory(&self, method: &str, params: Value) -> Result<Value, JsonRpcError> {
        if method == "inventory.get" {
            let p: sb_protocol::InventoryGetParams = parse(params)?;
            let conn = self
                .store
                .read_conn()
                .map_err(|e| rpc_err(RpcErrorKind::InternalError, e.to_string(), json!({})))?;
            let repo = p.repo_path.as_deref().map(|r| {
                Self::canonical_cwd(r)
                    .map_or_else(|_| r.to_owned(), |c| c.to_string_lossy().into_owned())
            });
            let snapshots = sb_store::observe::latest_snapshots(
                &conn,
                p.agent,
                p.profile_id.as_deref(),
                repo.as_deref(),
            )
            .map_err(|e| rpc_err(RpcErrorKind::InternalError, e.to_string(), json!({})))?;
            return to_value(&sb_protocol::InventoryGetResult { snapshots });
        }
        let p: sb_protocol::InventoryScanParams = parse(params)?;
        let profile = self.load_profile(p.profile_id.as_deref())?;
        let repo = p
            .repo_path
            .as_deref()
            .map(Self::canonical_cwd)
            .transpose()?;
        let agents = match p.agent {
            Some(AgentId::Generic) => {
                return Err(invalid_params("agent", "generic presets have no inventory"));
            }
            Some(agent) => vec![agent],
            None => vec![
                AgentId::Claude,
                AgentId::Codex,
                AgentId::Gemini,
                AgentId::Agy,
            ],
        };
        if !lock(&self.inventory_busy).insert(profile.profile_id.clone()) {
            return Err(rpc_err(
                RpcErrorKind::OperationBusy,
                "an inventory scan is already running for this profile",
                json!({ "profileId": profile.profile_id }),
            ));
        }
        let operation_id = format!("op_{}", super::ids::new_ulid());
        let request = crate::inventory::Request {
            agents,
            profile_id: profile.profile_id.clone(),
            repo: repo.clone(),
            include_health_checks: p.include_health_checks.unwrap_or(false),
        };
        let roots = Self::inventory_roots(&profile, repo);
        let weak = self.weak_self.clone();
        let id = operation_id.clone();
        let spawned = std::thread::Builder::new()
            .name("sb-inventory".into())
            .spawn(move || {
                let Some(mgr) = weak.upgrade() else { return };
                let prepare = |agent| mgr.inventory_prepare(agent, &profile);
                let snapshots = crate::inventory::snapshots(&request, &roots, &prepare, now_ms());
                let mut outbox = Vec::new();
                for snapshot in snapshots {
                    if let Err(error) =
                        mgr.store.writer().commit(WriteOp::InsertInventorySnapshot {
                            snapshot: Box::new(snapshot.clone()),
                        })
                    {
                        tracing::warn!(event = "inventory_store_failed", %error);
                    }
                    outbox.push((
                        "inventory.updated",
                        json!({ "operationId": id, "snapshot": snapshot }),
                    ));
                }
                lock(&mgr.inventory_busy).remove(&profile.profile_id);
                mgr.broadcast(outbox);
            });
        if let Err(error) = spawned {
            lock(&self.inventory_busy)
                .remove(&p.profile_id.unwrap_or_else(|| DEFAULT_PROFILE.to_owned()));
            return Err(rpc_err(
                RpcErrorKind::InternalError,
                error.to_string(),
                json!({}),
            ));
        }
        to_value(&json!({ "operationId": operation_id }))
    }

    fn handle_footprint(&self, method: &str, params: Value) -> Result<Value, JsonRpcError> {
        if method == "footprint.list" {
            let p: sb_protocol::FootprintListParams = parse(params)?;
            let results = self
                .footprint
                .list(p.limit.unwrap_or(50))
                .map_err(|e| rpc_err(RpcErrorKind::InternalError, e, json!({})))?;
            return to_value(&sb_protocol::FootprintListResult { results });
        }
        let (profile_id, op, run_id) = if method == "footprint.baseline" {
            let p: sb_protocol::FootprintBaselineParams = parse(params)?;
            (p.profile_id, FootprintOp::Baseline, None)
        } else {
            let p: sb_protocol::FootprintCheckParams = parse(params)?;
            (
                p.profile_id,
                FootprintOp::Check(crate::footprint::Trigger::Manual),
                p.run_id,
            )
        };
        let profile_id = profile_id.unwrap_or_else(|| DEFAULT_PROFILE.to_owned());
        let known = self
            .store
            .read_conn()
            .ok()
            .and_then(|conn| sb_store::queries::query_profile(&conn, &profile_id).ok())
            .flatten()
            .is_some();
        if !known {
            return Err(rpc_err(
                RpcErrorKind::ProfileNotFound,
                "profile not found",
                json!({ "profileId": profile_id }),
            ));
        }
        if self.footprint.is_busy(&profile_id) {
            return Err(rpc_err(
                RpcErrorKind::OperationBusy,
                "a footprint operation is already running for this profile",
                json!({ "profileId": profile_id }),
            ));
        }
        let operation_id = self.footprint_op(op, profile_id, run_id);
        to_value(&json!({ "operationId": operation_id }))
    }

    #[allow(clippy::too_many_lines)]
    fn load_persisted(&self) {
        let rows = match self
            .store
            .read_conn()
            .and_then(|conn| sb_store::queries::query_sessions(&conn))
        {
            Ok(rows) => rows,
            Err(e) => {
                tracing::warn!(error = %e, "persisted sessions could not be loaded");
                return;
            }
        };
        tracing::info!(count = rows.len(), "persisted sessions loaded");
        let mut sessions = lock(&self.sessions);
        for row in rows {
            let Ok(agent) = serde_json::from_value::<AgentId>(json!(row.agent)) else {
                continue;
            };
            let launch_options: Value =
                serde_json::from_str(&row.launch_options_json).unwrap_or_else(|_| json!({}));
            let preset = row
                .preset_id
                .as_deref()
                .and_then(|id| find_preset(&self.cfg.config, id).ok());
            let state = serde_json::from_str::<StateInfo>(&row.state_json).unwrap_or(StateInfo {
                state: StateName::Exited,
                needs_you_kind: None,
                error_kind: None,
                source: Source::Daemon,
                since: row.updated_at,
                detail: None,
                seen: true,
                stale: None,
            });
            let capabilities = row
                .run
                .as_ref()
                .and_then(|r| serde_json::from_str(&r.capabilities_json).ok())
                .unwrap_or_else(|| {
                    base_capabilities(
                        preset.as_ref(),
                        ConptyHostKind::Inbox,
                        LaunchMode::Direct,
                        SelfCheckStatus::PendingCheck,
                    )
                });
            let exit = row.run.as_ref().map(|r| SessionExitInfo {
                code: r.exit_code.and_then(|c| i32::try_from(c).ok()),
                reason: super::restore::exit_reason(r.end_reason.as_deref(), &state),
                at: r.ended_at.unwrap_or(row.updated_at),
                detail: None,
            });
            let resumable = preset.as_ref().is_some_and(|preset| {
                expand_resume_args(preset, row.agent_session_id.as_deref(), None).is_ok()
            }) || matches!(agent, AgentId::Codex | AgentId::Agy)
                || matches!(agent, AgentId::Claude | AgentId::Gemini)
                    && row
                        .agent_session_id
                        .as_deref()
                        .is_some_and(claude::is_session_id);
            let summary = SessionSummary {
                session_id: row.session_id.clone(),
                name: row.name,
                agent,
                preset_id: row.preset_id,
                agent_version: row.run.as_ref().and_then(|r| r.agent_version.clone()),
                profile_id: row.profile_id,
                cwd: row.cwd,
                repo_root: row.repo_root,
                branch: None,
                head_commit: None,
                dirty_count: None,
                worktree: row.worktree_path.map(|path| WorktreeInfo {
                    path,
                    name: row.worktree_name,
                    created_by: if row.worktree_created_by_agent {
                        WorktreeCreatedBy::AgentFlag
                    } else {
                        WorktreeCreatedBy::Existing
                    },
                    is_main: false,
                }),
                state,
                agent_session_id: row.agent_session_id,
                current_run_id: row.run.as_ref().map(|r| r.run_id.clone()),
                pid: None,
                created_at: row.created_at,
                last_activity_at: row.last_activity_at.unwrap_or(row.updated_at),
                resumable,
                live: false,
                capabilities,
                pending_approvals: 0,
                exit,
            };
            sessions.insert(
                row.session_id.clone(),
                Arc::new(SessionEntry {
                    id: row.session_id,
                    start_lock: Mutex::new(()),
                    inner: Mutex::new(SessionInner {
                        summary,
                        preset,
                        launch_options,
                        engine: StateEngine::new(state_config(&self.cfg.config)),
                        engine_active: false,
                        transitions_seen: 0,
                        deferred_alert: None,
                        run: None,
                        lingering_job: None,
                        detached_codex: None,
                        last_output_at: None,
                        last_heuristic: None,
                        heuristic: None,
                        ctrl_break_unavailable: false,
                        last_message: None,
                        startup_retry: None,
                    }),
                }),
            );
        }
    }

    fn entry(&self, session_id: &str) -> Result<Arc<SessionEntry>, JsonRpcError> {
        lock(&self.sessions)
            .get(session_id)
            .cloned()
            .ok_or_else(|| not_found(session_id))
    }

    // ---------------------------------------------------------------- notifications

    /// Records the topics a connection subscribed to and sends the `sessions` initial sync.
    pub fn on_subscribe(&self, conn: &ConnectionHandle, topics: &[String]) {
        let topics: HashSet<String> = topics.iter().cloned().collect();
        let wants_quota = topics.contains("quota");
        let wants_sessions = topics.contains("sessions");
        self.approvals.subscribe(conn, topics.contains("approvals"));
        lock(&self.subscribers).insert(
            conn.id(),
            Subscriber {
                conn: conn.clone(),
                topics,
            },
        );
        if wants_quota {
            for entry in self.quota_entries() {
                conn.send_notification("quota.updated", json!({ "entry": entry }));
            }
        }
        if wants_sessions {
            for summary in self.summaries() {
                conn.send_notification("session.updated", json!({ "session": summary }));
            }
            conn.send_notification("daemon.synced", json!({ "topic": "sessions" }));
        }
    }

    /// Forgets a closed connection.
    pub fn on_disconnect(&self, conn: &ConnectionHandle) {
        self.approvals.subscribe(conn, false);
        lock(&self.subscribers).remove(&conn.id());
    }

    #[allow(clippy::needless_pass_by_value)]
    fn broadcast(&self, outbox: Outbox) {
        if outbox.is_empty() {
            return;
        }
        let subs = lock(&self.subscribers);
        for (method, params) in &outbox {
            let topic = match *method {
                "daemon.notice" => "notices",
                "quota.updated" => "quota",
                "handoff.updated" => "handoffs",
                "footprint.completed" => "footprint",
                "inventory.updated" => "inventory",
                _ => "sessions",
            };
            for sub in subs.values().filter(|s| s.topics.contains(topic)) {
                sub.conn.send_notification(method, params.clone());
            }
        }
    }

    fn summaries(&self) -> Vec<SessionSummary> {
        let entries: Vec<_> = lock(&self.sessions).values().cloned().collect();
        let mut out: Vec<SessionSummary> = entries
            .iter()
            .map(|e| lock(&e.inner).summary.clone())
            .collect();
        out.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then(a.session_id.cmp(&b.session_id))
        });
        out
    }

    pub(crate) fn collect_diagnostics(
        &self,
        options: sb_protocol::DiagCollectParams,
    ) -> sb_protocol::DiagCollectResult {
        blocking(|| {
            crate::diag::collect(
                &self.cfg.paths,
                &self.cfg.config,
                &self.summaries(),
                &self.cfg.version,
                &options,
            )
        })
    }

    pub(crate) fn notify_handoff(&self, handoff: &sb_protocol::Handoff) {
        self.broadcast(vec![("handoff.updated", json!({ "handoff": handoff }))]);
    }

    fn handoff_limit_offer(&self, session: &SessionSummary, resets_at: Option<i64>) -> Outbox {
        if !lock(&self.handoff_offers).insert((session.session_id.clone(), resets_at)) {
            return Vec::new();
        }
        let agent = crate::handoff::agent_display(session.agent);
        vec![(
            "daemon.notice",
            json!({
                "level": "warn", "code": "handoff_limit_hit",
                "message": format!("{agent} hit its limit. Hand off?"),
                "sessionId": session.session_id,
            }),
        )]
    }

    pub(crate) fn handoff_source(
        &self,
        id: &str,
    ) -> Result<(SessionSummary, Option<crate::handoff::CapturedMessage>), JsonRpcError> {
        let entry = self.entry(id)?;
        let inner = lock(&entry.inner);
        Ok((inner.summary.clone(), inner.last_message.clone()))
    }

    pub(crate) fn handoff_profile_name(&self, id: &str) -> String {
        self.store
            .read_conn()
            .and_then(|conn| sb_store::queries::query_profile(&conn, id))
            .ok()
            .flatten()
            .map_or_else(|| "Default".to_owned(), |profile| profile.name)
    }

    pub(crate) fn handoff_target(
        &self,
        agent: AgentId,
        preset: Option<&str>,
        profile: Option<&str>,
    ) -> Result<String, JsonRpcError> {
        let cfg = &self.cfg.config;
        let search = search_env(cfg);
        let unavailable = || {
            rpc_err(
                RpcErrorKind::TargetAgentUnavailable,
                "target agent is unavailable",
                json!({ "agent": agent }),
            )
        };
        if agent == AgentId::Generic {
            let preset =
                find_preset(cfg, preset.ok_or_else(unavailable)?).map_err(|_| unavailable())?;
            resolve_command(&preset.command, &search).map_err(|_| unavailable())?;
        } else {
            let (id, names, path, enabled) = match agent {
                AgentId::Claude => (
                    "claude",
                    &["claude.exe"][..],
                    &cfg.agents.claude.path,
                    cfg.agents.claude.enabled,
                ),
                AgentId::Codex => (
                    "codex",
                    &["codex.exe", "codex.cmd"][..],
                    &cfg.agents.codex.path,
                    cfg.agents.codex.enabled,
                ),
                AgentId::Gemini => (
                    "gemini",
                    &["gemini.cmd", "gemini.exe"][..],
                    &cfg.agents.gemini.path,
                    cfg.agents.gemini.enabled,
                ),
                AgentId::Agy => (
                    "agy",
                    &["agy.exe"][..],
                    &cfg.agents.agy.path,
                    cfg.agents.agy.enabled,
                ),
                AgentId::Generic => unreachable!(),
            };
            if !enabled {
                return Err(unavailable());
            }
            resolve_agent(
                id,
                names,
                (!path.is_empty()).then(|| Path::new(path)),
                &search,
            )
            .map_err(|_| unavailable())?;
        }
        let loaded = self.load_profile(profile)?;
        if agent == AgentId::Agy && loaded.agy_adc_file.is_none() {
            return self.load_profile(None).map(|profile| profile.profile_id);
        }
        Ok(loaded.profile_id)
    }

    // ---------------------------------------------------------------- persistence

    fn persist_session(&self, inner: &SessionInner) {
        let _ = self.store.writer().try_send(Self::session_write(inner));
    }

    fn session_write(inner: &SessionInner) -> WriteOp {
        let s = &inner.summary;
        WriteOp::UpsertSession {
            session_id: s.session_id.clone(),
            name: s.name.clone(),
            agent: enum_str(&s.agent),
            preset_id: s.preset_id.clone(),
            profile_id: s.profile_id.clone(),
            cwd: s.cwd.clone(),
            repo_root: s.repo_root.clone(),
            worktree_path: s.worktree.as_ref().map(|w| w.path.clone()),
            worktree_name: s.worktree.as_ref().and_then(|w| w.name.clone()),
            worktree_created_by_agent: s
                .worktree
                .as_ref()
                .is_some_and(|tree| tree.created_by == WorktreeCreatedBy::AgentFlag),
            agent_session_id: s.agent_session_id.clone(),
            launch_options_json: inner.launch_options.to_string(),
            state: enum_str(&s.state.state),
            state_json: serde_json::to_string(&s.state).unwrap_or_else(|_| "{}".to_string()),
            live: s.live,
            created_at: s.created_at,
            updated_at: now_ms(),
            last_activity_at: Some(s.last_activity_at),
        }
    }

    fn persist_run(
        &self,
        inner: &SessionInner,
        run: &RunHandle,
        end: Option<(i64, Option<i32>, &str)>,
    ) {
        let _ = self
            .store
            .writer()
            .try_send(Self::run_write(inner, run, end));
    }

    fn run_write(
        inner: &SessionInner,
        run: &RunHandle,
        end: Option<(i64, Option<i32>, &str)>,
    ) -> WriteOp {
        WriteOp::UpsertRun {
            run_id: run.run_id.clone(),
            session_id: inner.summary.session_id.clone(),
            kind: run.kind.to_string(),
            agent_version: inner.summary.agent_version.clone(),
            program: run.program.clone(),
            args_json: run.args_json.clone(),
            pid: Some(run.pid),
            started_at: run.started_at,
            ended_at: end.map(|(at, _, _)| at),
            exit_code: end.and_then(|(_, code, _)| code),
            end_reason: end.map(|(_, _, reason)| reason.to_string()),
            hook_port: None,
            capabilities_json: serde_json::to_string(&inner.summary.capabilities)
                .unwrap_or_else(|_| "{}".to_string()),
        }
    }

    fn timeline(
        &self,
        session_id: &str,
        run_id: Option<&str>,
        kind: TimelineEventKind,
        summary: &str,
    ) {
        let _ = append_timeline_event(
            &self.store,
            NewTimelineEvent {
                session_id,
                run_id,
                at: now_ms(),
                kind,
                source: Source::Process,
                summary,
                data: None,
            },
        );
    }

    fn flush_store(&self) {
        if let Ok(handle) = tokio::runtime::Handle::try_current()
            && handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread
        {
            let writer = self.store.writer();
            tokio::task::block_in_place(|| {
                let _ = handle.block_on(writer.flush());
            });
        }
    }

    // ---------------------------------------------------------------- state

    /// Applies a state event; returns `session.stateChanged` when the state changed.
    #[allow(clippy::too_many_lines)]
    fn apply_state(
        &self,
        inner: &mut SessionInner,
        event: StateEvent,
        claim: Option<&ClaimInput>,
        at: i64,
    ) -> Outbox {
        if !inner.engine_active {
            return Vec::new();
        }
        let res = inner.engine.apply(event);
        let run_id = inner
            .run
            .as_ref()
            .map(|r| r.run_id.clone())
            .or_else(|| inner.summary.current_run_id.clone())
            .unwrap_or_default();
        let session_id = inner.summary.session_id.clone();
        if let Some(c) = claim {
            let accepted = res.source == c.source && res.state == c.state;
            let _ = persist_state_claim(&self.store, &session_id, &run_id, at, c, accepted);
        }
        let prev = inner.summary.state.clone();
        let changed_kind = prev.state != res.state || prev.needs_you_kind != res.needs_you_kind;
        let next = StateInfo {
            state: res.state,
            needs_you_kind: res.needs_you_kind,
            error_kind: res.error_kind,
            source: res.source,
            since: if changed_kind { at } else { prev.since },
            detail: res.detail.clone(),
            seen: res.seen,
            stale: res.stale.then_some(true),
        };
        let transitions = inner.engine.transitions();
        for record in transitions.iter().skip(inner.transitions_seen) {
            let kind = (record.to == StateName::NeedsYou)
                .then_some(res.needs_you_kind)
                .flatten();
            let _ = persist_state_transition(&self.store, &session_id, &run_id, record, kind);
        }
        inner.transitions_seen = transitions.len();
        if next == prev {
            return Vec::new();
        }
        inner.summary.state = next.clone();
        if let Some(run_id) = inner.summary.current_run_id.as_deref() {
            if next.state != StateName::NeedsYou {
                inner.deferred_alert = None;
                self.approvals.clear_alert(run_id);
            } else if changed_kind && claim.is_some_and(|claim| claim.lock.is_none()) {
                let kind = match next.needs_you_kind {
                    Some(NeedsYouKind::Question) => Some(ApprovalKind::Question),
                    Some(NeedsYouKind::Permission) => Some(ApprovalKind::Permissions),
                    _ => None,
                };
                if let Some(kind) = kind {
                    if inner.summary.capabilities.codex_mode == Some(CodexMode::AppServer) {
                        inner.deferred_alert = Some(DeferredAlert {
                            kind,
                            source: next.source,
                            detail: next.detail.clone(),
                            due: Instant::now() + CODEX_ALERT_GRACE,
                        });
                    } else {
                        self.approvals.alert(
                            &inner.summary.session_id,
                            run_id,
                            inner.summary.agent,
                            next.source,
                            kind,
                            next.detail.as_deref(),
                        );
                    }
                }
            }
        }
        self.persist_session(inner);
        let record = claim.map_or_else(
            || StateClaimRecord {
                state: next.state,
                needs_you_kind: next.needs_you_kind,
                source: next.source,
                at,
                accepted: true,
                detail: next.detail.clone(),
            },
            |c| StateClaimRecord {
                state: c.state,
                needs_you_kind: c.needs_you_kind,
                source: c.source,
                at,
                accepted: res.source == c.source && res.state == c.state,
                detail: c.detail.clone(),
            },
        );
        let mut outbox = vec![(
            "session.stateChanged",
            json!({
                "sessionId": session_id,
                "state": next,
                "previous": prev,
                "claim": record,
            }),
        )];
        if self.cfg.config.handoff.offer_on_done
            && prev.state != StateName::Done
            && next.state == StateName::Done
        {
            outbox.push((
                "daemon.notice",
                json!({
                    "level": "info",
                    "code": "handoff_task_done",
                    "message": "Hand off…",
                    "sessionId": session_id,
                }),
            ));
        }
        outbox
    }

    fn claim(&self, inner: &mut SessionInner, claim: &ClaimInput, at: i64) -> Outbox {
        self.apply_state(
            inner,
            StateEvent::Claim {
                at,
                claim: claim.clone(),
            },
            Some(claim),
            at,
        )
    }

    /// Handles everything the VT pipeline found in one output chunk (`04 §8`, `05 §5`).
    #[allow(clippy::too_many_lines)]
    fn on_output(&self, entry: &SessionEntry, events: &[sb_vt::StampedEvent], at: i64) {
        let mut outbox = Vec::new();
        let mut titles = Vec::new();
        {
            let mut inner = lock(&entry.inner);
            inner.last_output_at = Some(at);
            inner.summary.last_activity_at = at;
            outbox.extend(self.apply_state(&mut inner, StateEvent::Activity { at }, None, at));
            for ev in events {
                let claim = match &ev.event {
                    VtEvent::Osc(OscEvent::Title(title)) => {
                        titles.push(title.clone());
                        self.gemini_title(&mut inner, &mut outbox, title)
                    }
                    VtEvent::Osc(OscEvent::Osc7501(rec)) => {
                        if rec.is_root()
                            && rec
                                .fields
                                .iter()
                                .any(|(key, value)| key == "app" && value == "codex")
                            && let Some(remote) =
                                inner.run.as_ref().and_then(|run| run.remote.as_ref())
                        {
                            remote.root.notify_one();
                        }
                        if let Some(agy) = inner.run.as_mut().and_then(|run| run.agy.as_mut()) {
                            agy.osc_seen = true;
                            if rec.is_root()
                                && let Some((_, text)) =
                                    rec.fields.iter().find(|(key, _)| key == "msg")
                            {
                                agy.osc_message = Some((Instant::now(), text.clone()));
                            }
                        }
                        let payload = osc7501_payload(&rec.fields);
                        let signal = if let Some(codex) =
                            inner.run.as_mut().and_then(|run| run.codex.as_mut())
                        {
                            let signal = codex::osc7501(&payload, codex.root_seen);
                            if rec.is_root() {
                                codex.permission_overlay = matches!(&signal, ParsedSignal::Claim(claim)
                                    if claim.needs_you_kind == Some(NeedsYouKind::Permission));
                                codex.root_seen = true;
                            }
                            signal
                        } else if rec.is_root() {
                            map_generic_osc7501(&payload)
                        } else {
                            ParsedSignal::Ignored
                        };
                        match signal {
                            ParsedSignal::Claim(c) => {
                                if c.state == StateName::Working
                                    && let Some(probe) =
                                        inner.run.as_mut().and_then(|run| run.http_arrival.as_mut())
                                {
                                    probe.submitted(Instant::now());
                                }
                                if c.state == StateName::Working {
                                    if let Some(run) = &inner.run {
                                        self.approvals.working(&run.run_id);
                                    }
                                    self.codex_newline_result(&mut inner, &mut outbox, at);
                                }
                                Some(c)
                            }
                            _ => None,
                        }
                    }
                    VtEvent::Osc(OscEvent::Notification { osc: 9, body, .. }) => {
                        match inner.summary.agent {
                            AgentId::Gemini => gemini_adapter::osc9::parse(body),
                            agent => match if agent == AgentId::Codex {
                                codex::osc9(body)
                            } else {
                                map_generic_osc9(body)
                            } {
                                ParsedSignal::Claim(c) => Some(c),
                                _ => None,
                            },
                        }
                    }
                    VtEvent::Osc(OscEvent::Notification {
                        osc: 777,
                        title: Some(title),
                        body,
                    }) if inner.summary.agent == AgentId::Gemini => {
                        gemini_adapter::osc9::parse_777(title, body)
                    }
                    VtEvent::Osc(OscEvent::Notification { osc: 777, body, .. })
                        if inner.summary.agent == AgentId::Generic =>
                    {
                        Some(map_generic_osc777(body))
                    }
                    VtEvent::Bell if inner.summary.agent != AgentId::Codex => {
                        Some(map_generic_bell())
                    }
                    _ => None,
                };
                if let Some(c) = claim {
                    outbox.extend(self.claim(&mut inner, &c, ev.at_ms));
                }
            }
            // OSC 7501 handshake state (04 §8.2, SC-H03).
            if let Some(run) = &inner.run {
                let status = run
                    .terminal
                    .with_pipeline(sb_vt::VtPipeline::osc7501_status);
                let cap = osc7501_capability(status);
                if inner.summary.capabilities.osc7501 != cap {
                    inner.summary.capabilities.osc7501 = cap;
                    outbox.push((
                        "session.updated",
                        json!({ "session": inner.summary.clone() }),
                    ));
                }
            }
        }
        for title in titles {
            self.terminal.broadcast_title(&entry.id, &title);
        }
        self.broadcast(outbox);
    }

    fn on_user_input(&self, session_id: &str) {
        let Ok(entry) = self.entry(session_id) else {
            return;
        };
        let at = now_ms();
        let outbox = {
            let mut inner = lock(&entry.inner);
            self.apply_state(&mut inner, StateEvent::UserInput { at }, None, at)
        };
        self.broadcast(outbox);
    }

    fn gemini_title(
        &self,
        inner: &mut SessionInner,
        outbox: &mut Outbox,
        title: &str,
    ) -> Option<ClaimInput> {
        use super::gemini::TitleUpdate;
        let now = Instant::now();
        let previous = inner.summary.state.state;
        let run = inner.run.as_mut()?;
        let gemini = run.gemini.as_mut()?;
        gemini.first_title.get_or_insert(now);
        let effect = gemini.title.observe(title, previous, now);
        let dialog_open = gemini.dialog.is_some();
        if dialog_open {
            gemini.title.hold();
        }
        Self::set_gemini_title_cap(inner, outbox);
        match effect {
            // A dialog on screen outranks what the title says until it closes.
            TitleUpdate::Claim(_) if dialog_open => None,
            TitleUpdate::Claim(claim) => Some(claim),
            TitleUpdate::Cleared => {
                self.timeline(
                    &inner.summary.session_id,
                    inner.summary.current_run_id.as_deref(),
                    TimelineEventKind::Note,
                    "title cleared",
                );
                None
            }
            TitleUpdate::None => None,
        }
    }

    fn set_gemini_title_cap(inner: &mut SessionInner, outbox: &mut Outbox) {
        use sb_protocol::TitleSignalCapability;
        let Some(signal) = inner
            .run
            .as_ref()
            .and_then(|run| run.gemini.as_ref())
            .map(|g| g.title.signal)
        else {
            return;
        };
        if inner.summary.capabilities.title_signal != Some(signal) {
            inner.summary.capabilities.title_signal = Some(signal);
            let status = if signal == TitleSignalCapability::Active {
                SelfCheckStatus::Pass
            } else {
                SelfCheckStatus::Fallback
            };
            inner
                .summary
                .capabilities
                .self_checks
                .insert("SC-G03".into(), status);
            outbox.push(("session.updated", json!({ "session": inner.summary })));
        }
    }

    fn translate_input(&self, session_id: &str, bytes: &Bytes) -> Option<&'static [u8]> {
        let entry = self.entry(session_id).ok()?;
        let mut inner = lock(&entry.inner);
        let working = inner.summary.state.state == StateName::Working;
        inner.run.as_mut()?.codex.as_mut()?.input(bytes, working)
    }

    fn codex_newline_result(&self, inner: &mut SessionInner, outbox: &mut Outbox, at: i64) {
        let Some((flag, newline)) = inner
            .run
            .as_mut()
            .and_then(|run| run.codex.as_mut())
            .and_then(super::codex::Run::on_working)
        else {
            return;
        };
        inner
            .summary
            .capabilities
            .self_checks
            .insert("SC-X12".into(), SelfCheckStatus::Fallback);
        if let Some(version) = &inner.summary.agent_version {
            let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                SelfCheckScope::Codex,
                version,
                "SC-X12",
                flag,
                Some(true),
                at,
                Some(&inner.summary.session_id),
                inner.summary.current_run_id.as_deref(),
                Some(&self.store),
            );
        }
        if newline == codex::Newline::Disabled {
            self.timeline(
                &inner.summary.session_id,
                inner.summary.current_run_id.as_deref(),
                TimelineEventKind::Note,
                "Codex: use Ctrl+J for newline",
            );
            outbox.push((
                "daemon.notice",
                json!({
                    "sessionId": inner.summary.session_id, "code": "codex_newline_disabled",
                    "level": "info", "message": "Codex: use Ctrl+J for newline",
                }),
            ));
        }
        outbox.push(("session.updated", json!({ "session": inner.summary })));
    }

    #[allow(clippy::too_many_lines)]
    fn dispatch_hook(&self, entry: &SessionEntry, run_id: &str, delivery: HookDelivery) {
        let HookDelivery { event, held } = delivery;
        let at = now_ms();
        if event.name == "statusline" {
            let inner = lock(&entry.inner);
            let session = &inner.summary;
            if session.agent == AgentId::Claude
                && inner.run.as_ref().is_some_and(|run| run.run_id == run_id)
                && session
                    .agent_session_id
                    .as_deref()
                    .is_some_and(|expected| event.payload["session_id"].as_str() == Some(expected))
            {
                let limit = lock(&self.quota).observe_claude(
                    &self.store,
                    &self.cfg.config.quota,
                    &entry.id,
                    &session.profile_id,
                    at,
                    &event.payload,
                );
                if let Some(limit) = limit {
                    self.broadcast(self.handoff_limit_offer(session, limit.resets_at));
                }
            }
            return;
        }
        let outbox = {
            let mut inner = lock(&entry.inner);
            let profile_id = inner.summary.profile_id.clone();
            let Some(run) = inner.run.as_mut().filter(|run| run.run_id == run_id) else {
                return;
            };
            run.trust_deadline = None;
            if let Some(registry) = &mut run.registry {
                registry.last_hook = Some(Instant::now());
            }
            if let Some(probe) = &mut run.http_arrival {
                probe.hook(&event.name);
            }
            if matches!(
                event.name.as_str(),
                "Stop"
                    | "PostToolUse"
                    | "PostToolUseFailure"
                    | "CwdChanged"
                    | "AfterAgent"
                    | "AfterTool"
            ) {
                run.next_git_poll = Some(Instant::now());
            }
            let is_gemini = run.gemini.is_some();
            let is_agy = run.agy.is_some();
            let mut worktree_mismatch = false;
            let mut approval = None;
            let mut quota_limit = None;
            let (mut claim, id, cwd, last_message, note) = if let Some(gemini) = &mut run.gemini {
                let outcome = gemini_adapter::on_hook(&event.name, &event.payload);
                if event.name == "AfterAgent" {
                    gemini.title.after_agent();
                }
                if event.name == "SessionStart" {
                    gemini.active = true;
                    if let (Some(tree), Some(cwd)) = (&gemini.tree, &outcome.cwd)
                        && !tree.confirms(cwd)
                    {
                        worktree_mismatch = true;
                    }
                }
                (
                    outcome.claim,
                    None,
                    outcome.cwd,
                    outcome.last_message,
                    outcome.note,
                )
            } else if let Some(agy) = run.agy.as_mut() {
                // 05 §4A: the title relay is the status_cmd source (priority 60) and carries
                // quota; tui+hooks events map per the opt-in hook table. agy approvals are
                // alert-only, so nothing here reaches the broker's answer path.
                if event.name == "title" {
                    agy.first_title.get_or_insert_with(Instant::now);
                    let title = agy_adapter::Title::parse(&event.payload, agy.last_working, at);
                    agy.list_price_usd = title.list_price_usd.or(agy.list_price_usd);
                    agy.context_percent = title.context_percent.or(agy.context_percent);
                    if let Some(claim) = &title.claim {
                        agy.last_working = claim.state == StateName::Working;
                    }
                    let quota = QuotaEntry {
                        agent: AgentId::Agy,
                        profile_id: profile_id.clone(),
                        status: quota::status(&title.windows, &self.cfg.config.quota),
                        windows: title.windows,
                        session_cost_usd: title.list_price_usd.map(|usd| {
                            vec![SessionCostUsd {
                                session_id: entry.id.clone(),
                                usd,
                            }]
                        }),
                        tokens: None,
                        source: QuotaSource::AgyTitle,
                        observed_at: Some(at),
                        unknown_reason: Some("Antigravity reported no rate-limit fractions".into()),
                        plan_type: None,
                    };
                    quota::persist_agy(&self.store, &quota, &entry.id, title.context_percent, at);
                    quota_limit = lock(&self.quota).record(quota, at);
                    (title.claim, title.conversation, title.cwd, None, None)
                } else {
                    agy.hooks_seen = true;
                    let conversation = (event.name == "SessionStart")
                        .then(|| event.payload["conversationId"].as_str())
                        .flatten()
                        .filter(|id| sb_adapters::claude::is_session_id(id))
                        .map(str::to_owned);
                    (
                        super::agy::hook_claim(&event.name, &event.payload),
                        conversation,
                        None,
                        None,
                        None,
                    )
                }
            } else {
                self.approvals
                    .native_hook(run_id, &event.name, &event.payload);
                let outcome = claude::on_hook(&event.name, &event.payload);
                approval = outcome.approval;
                (
                    outcome.claim,
                    outcome.session_id,
                    outcome.cwd,
                    outcome.last_message,
                    outcome.note,
                )
            };
            let recorded_approval = held.is_some() && approval.is_some();
            if let (Some((reply, deadline, duration, sequential)), Some(preview)) = (held, approval)
            {
                let session_rules = inner.summary.agent_version.as_ref().is_none_or(|version| {
                    SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
                        SelfCheckScope::Claude,
                        version,
                        "session_rules_ok",
                    ) != Some(false)
                });
                if let Some(claim) = &mut claim {
                    let (lock, ineffective) = self.approvals.claude(
                        &entry.id,
                        run_id,
                        &event.payload,
                        preview,
                        reply,
                        deadline,
                        duration,
                        sequential,
                        session_rules,
                    );
                    claim.lock = lock;
                    if ineffective {
                        self.record_approval_check(
                            &inner,
                            run_id,
                            "SC-C05",
                            "session_rules_ok",
                            false,
                        );
                    }
                }
            }
            if event.name == "Notification"
                && event.payload["notification_type"] == "permission_prompt"
            {
                self.probe_claude_dialog(&inner, true);
            }
            let mut changed = false;
            if is_agy
                && event.name == "title"
                && inner.summary.capabilities.status_cmd != Some(StatusCmdCapability::Active)
            {
                inner.summary.capabilities.status_cmd = Some(StatusCmdCapability::Active);
                inner
                    .summary
                    .capabilities
                    .self_checks
                    .insert("SC-A02".into(), SelfCheckStatus::Pass);
                changed = true;
            }
            if event.name == "SessionStart" {
                if !is_agy {
                    inner.summary.capabilities.hooks = HooksCapability::Active;
                }
                if is_gemini {
                    inner
                        .summary
                        .capabilities
                        .self_checks
                        .insert("SC-G02".into(), SelfCheckStatus::Pass);
                }
                changed = true;
            }
            if worktree_mismatch {
                inner.summary.worktree = None;
                inner
                    .summary
                    .capabilities
                    .self_checks
                    .insert("SC-G05".into(), SelfCheckStatus::Fallback);
            }
            if let Some(id) = id {
                inner.summary.agent_session_id = Some(id);
                changed = true;
            }
            let cwd = cwd.map(|cwd| crate::wsl::native(Path::new(&inner.summary.cwd), cwd));
            if let Some(cwd) = cwd.filter(|cwd| Path::new(cwd).is_absolute() && !cwd.contains('\0'))
            {
                inner.summary.cwd = cwd;
                changed = true;
            }
            if let Some(message) = last_message {
                inner.last_message = Some((message, at));
            }
            let note = match event.name.as_str() {
                "UserPromptSubmit" | "BeforeAgent" => {
                    Some((TimelineEventKind::Prompt, "Prompt submitted"))
                }
                "PermissionRequest" if !recorded_approval => Some((
                    TimelineEventKind::ApprovalRequested,
                    "Claude requests input in its pane",
                )),
                "Stop" => Some((TimelineEventKind::Stop, "Claude finished a turn")),
                "StopFailure" => Some((
                    TimelineEventKind::StopFailure,
                    "Claude reported a turn failure",
                )),
                "Notification" if is_gemini && claim.is_some() => Some((
                    TimelineEventKind::ApprovalRequested,
                    "Gemini requests approval in its pane",
                )),
                _ => note.map(|note| (TimelineEventKind::Notification, note)),
            };
            if let Some((kind, summary)) = note {
                let _ = append_timeline_event(
                    &self.store,
                    NewTimelineEvent {
                        session_id: &entry.id,
                        run_id: Some(run_id),
                        at,
                        kind,
                        source: Source::Hook,
                        summary,
                        data: None,
                    },
                );
            }
            let mut outbox = self.apply_approval_updates(&mut inner, at);
            if let Some(claim) = &claim {
                outbox.extend(self.claim(&mut inner, claim, at));
            }
            if let Some(limit) = quota_limit {
                outbox.extend(self.handoff_limit_offer(&inner.summary, limit.resets_at));
            }
            if inner.summary.agent == AgentId::Claude
                && event.name == "StopFailure"
                && event.payload["error"] == "rate_limit"
            {
                outbox.extend(self.handoff_limit_offer(&inner.summary, None));
            }
            outbox.extend(self.apply_approval_updates(&mut inner, at));
            if worktree_mismatch {
                outbox.push((
                    "daemon.notice",
                    json!({
                        "level":"warn", "code":"gemini_worktree_not_applied",
                        "message":"Gemini worktree not applied", "sessionId":entry.id,
                    }),
                ));
            }
            if (inner.summary.agent == AgentId::Gemini && event.name == "AfterAgent")
                || (inner.summary.agent == AgentId::Claude
                    && event.name == "Notification"
                    && event.payload["notification_type"] == "auth_success")
            {
                self.profile_login_check(&mut inner.summary, run_id, at);
                changed = true;
            }
            if changed {
                self.persist_session(&inner);
                outbox.push(("session.updated", json!({ "session": inner.summary })));
            }
            outbox
        };
        self.broadcast(outbox);
    }

    fn profile_login_check(&self, summary: &mut SessionSummary, run_id: &str, at: i64) {
        if summary.profile_id == DEFAULT_PROFILE_ID {
            return;
        }
        let Some(version) = &summary.agent_version else {
            return;
        };
        let (scope, check) = match summary.agent {
            AgentId::Claude => (SelfCheckScope::Claude, "SC-C12"),
            AgentId::Gemini => (SelfCheckScope::Gemini, "SC-G06"),
            _ => return,
        };
        let Some(on_disk) =
            crate::profiles::storage_check(&self.store, &summary.profile_id, summary.agent)
        else {
            return;
        };
        let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
            scope,
            version,
            check,
            &format!("loginStorage:{}", summary.profile_id),
            Some(on_disk),
            at,
            Some(&summary.session_id),
            Some(run_id),
            Some(&self.store),
        );
        summary.capabilities.self_checks.insert(
            check.into(),
            if on_disk {
                SelfCheckStatus::Pass
            } else {
                SelfCheckStatus::Fallback
            },
        );
    }

    fn record_approval_check(
        &self,
        inner: &SessionInner,
        run_id: &str,
        check: &str,
        key: &str,
        result: bool,
    ) {
        if let Some(version) = &inner.summary.agent_version {
            let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                SelfCheckScope::Claude,
                version,
                check,
                key,
                Some(result),
                now_ms(),
                Some(&inner.summary.session_id),
                Some(run_id),
                Some(&self.store),
            );
        }
    }

    fn probe_claude_dialog(&self, inner: &SessionInner, notification: bool) {
        if inner.summary.agent != AgentId::Claude {
            return;
        }
        let (Some(run), Some(version)) = (&inner.run, &inner.summary.agent_version) else {
            return;
        };
        if !self.approvals.has_held(&run.run_id) {
            return;
        }
        let visible = terminal_has(&run.terminal, "do you want to proceed?")
            || terminal_has(&run.terminal, "esc to cancel");
        self.approvals.dialog_visibility(&run.run_id, visible);
        if let Some(result) = self.approvals.native_dialog_sample(
            &run.run_id,
            version,
            visible,
            notification,
            inner.last_output_at,
        ) {
            self.record_approval_check(
                inner,
                &run.run_id,
                "SC-C04",
                "permissionDialogConcurrent",
                result,
            );
        }
    }

    fn apply_approval_updates(&self, inner: &mut SessionInner, at: i64) -> Outbox {
        let (resolved, count) = self.approvals.updates(&inner.summary.session_id);
        let mut outbox = Vec::new();
        for resolution in resolved {
            outbox.extend(self.apply_state(
                inner,
                StateEvent::ApprovalResolved {
                    at,
                    lock: resolution.id,
                    source: resolution.source,
                    outcome: resolution.outcome,
                },
                None,
                at,
            ));
        }
        if count != inner.summary.pending_approvals {
            inner.summary.pending_approvals = count;
            outbox.push(("session.updated", json!({ "session": inner.summary })));
        }
        outbox
    }

    /// Releases a sequential native prompt before pane input can be accepted.
    pub(crate) fn focus_approval_pane(&self, conn: &ConnectionHandle, session_id: &str) {
        if conn.is_ui() {
            self.approvals.focus(session_id);
        }
    }

    pub(crate) fn quota_entries(&self) -> Vec<QuotaEntry> {
        lock(&self.quota).entries().cloned().collect()
    }

    pub(crate) fn refresh_quota(&self, params: Value) -> Result<Value, JsonRpcError> {
        let params: SessionGetParams = parse(params)?;
        let entry = self.entry(&params.session_id)?;
        let (run_id, usage) = {
            let inner = lock(&entry.inner);
            let run = inner.run.as_ref().ok_or_else(|| {
                rpc_err(
                    RpcErrorKind::SessionNotRunning,
                    "Antigravity session is not running",
                    json!({}),
                )
            })?;
            if inner.summary.agent != AgentId::Agy {
                return Err(rpc_err(
                    RpcErrorKind::Unavailable,
                    "Quota refresh is available only for Antigravity CLI sessions",
                    json!({}),
                ));
            }
            let usage = run
                .agy
                .as_ref()
                .and_then(|agy| agy.usage.as_ref())
                .ok_or_else(|| {
                    rpc_err(
                        RpcErrorKind::Unavailable,
                        "Quota refresh requires Antigravity CLI 1.5.22 or newer",
                        json!({}),
                    )
                })?;
            (run.run_id.clone(), Arc::clone(usage))
        };
        let report = blocking(|| usage.read())
            .map_err(|error| rpc_err(RpcErrorKind::Unavailable, error, json!({})))?;
        let inner = lock(&entry.inner);
        if inner.run.as_ref().is_none_or(|run| run.run_id != run_id) {
            return Err(rpc_err(
                RpcErrorKind::SessionNotRunning,
                "Antigravity session has ended",
                json!({}),
            ));
        }
        let at = now_ms();
        let status = quota::status(&report.windows, &self.cfg.config.quota);
        let quota = QuotaEntry {
            agent: AgentId::Agy,
            profile_id: inner.summary.profile_id.clone(),
            status,
            windows: report.windows,
            session_cost_usd: report.estimated_cost_usd.map(|usd| {
                vec![SessionCostUsd {
                    session_id: entry.id.clone(),
                    usd,
                }]
            }),
            tokens: None,
            source: QuotaSource::AgyUsage,
            observed_at: Some(at),
            plan_type: None,
            unknown_reason: (status == sb_protocol::QuotaStatus::Unknown).then(|| {
                if report.api_key {
                    "Antigravity reports no quota for Gemini API key sign-in"
                } else {
                    "Antigravity reported no rate-limit fractions"
                }
                .into()
            }),
        };
        quota::persist_agy(&self.store, &quota, &entry.id, report.context_percent, at);
        let limit = lock(&self.quota).record(quota.clone(), at);
        if let Some(limit) = limit {
            self.broadcast(self.handoff_limit_offer(&inner.summary, limit.resets_at));
        }
        Ok(json!({"entry":quota}))
    }

    pub(crate) fn handle_approval(
        &self,
        conn: &ConnectionHandle,
        method: &str,
        params: Value,
    ) -> Result<Value, JsonRpcError> {
        match method {
            "approval.list" => {
                let p: ApprovalListParams = parse(params)?;
                to_value(&ApprovalListResult {
                    approvals: self.approvals.list(p.session_id.as_deref()),
                })
            }
            "approval.history" => {
                let p: ApprovalHistoryParams = parse(params)?;
                to_value(&ApprovalListResult {
                    approvals: self.approvals.history(&p)?,
                })
            }
            "approval.respond" => {
                let approval = self.approvals.respond(conn, &parse(params)?)?;
                if let Ok(entry) = self.entry(&approval.session_id) {
                    let outbox = self.apply_approval_updates(&mut lock(&entry.inner), now_ms());
                    self.broadcast(outbox);
                }
                to_value(&ApprovalRespondResult { approval })
            }
            _ => Err(crate::approvals::error(RpcErrorKind::MethodNotFound)),
        }
    }

    /// Periodic tick: heuristic tier (`05 §5`) and engine timeouts (`06 §6`).
    #[allow(clippy::too_many_lines)]
    pub fn tick(self: &Arc<Self>) {
        self.approvals.tick();
        blocking(|| self.handoffs.tick(self));
        let entries: Vec<_> = lock(&self.sessions).values().cloned().collect();
        let at = now_ms();
        let now = Instant::now();
        let quota = {
            let mut book = lock(&self.quota);
            book.expire_gemini(at);
            book.pending_notifications(at)
        };
        self.broadcast(
            quota
                .into_iter()
                .map(|entry| ("quota.updated", json!({"entry": entry})))
                .collect(),
        );
        for entry in entries {
            let outbox = {
                let mut inner = lock(&entry.inner);
                if inner.run.is_none() {
                    continue;
                }
                self.probe_claude_dialog(&inner, false);
                self.poll_worktree(&mut inner, now);
                self.poll_visible_git(&mut inner, now);
                self.poll_claude_agents(&inner, now);
                let mut outbox = self.apply_approval_updates(&mut inner, at);
                self.tick_agy(&mut inner, &mut outbox, at, now);
                if let Some(claim) = inner
                    .run
                    .as_mut()
                    .and_then(|r| r.gemini.as_mut())
                    .and_then(|g| g.title.tick(now))
                {
                    outbox.extend(self.claim(&mut inner, &claim, at));
                }
                self.tick_gemini_screen(&mut inner, &mut outbox, at);
                self.tick_deferred_alert(&mut inner, now);
                Self::set_gemini_title_cap(&mut inner, &mut outbox);
                let gemini_inactive = inner
                    .run
                    .as_ref()
                    .and_then(|r| r.gemini.as_ref())
                    .filter(|r| {
                        !r.active
                            && r.first_title
                                .is_some_and(|first| now - first >= Duration::from_secs(20))
                    })
                    .map(|r| r.hooks_inactive_reason);
                if let Some(mut message) = gemini_inactive
                    && inner.summary.capabilities.hooks == HooksCapability::Pending
                {
                    // VT-16b: Gemini 0.73 skips system settings files in folders an
                    // administrator does not own, which includes Switchbay's per-session file.
                    if inner.run.as_ref().is_some_and(|run| {
                        terminal_has(&run.terminal, "skipping system defaults file")
                    }) {
                        message = super::gemini::HOOKS_SETTINGS_SKIPPED;
                    }
                    inner.summary.capabilities.hooks = HooksCapability::Degraded;
                    inner.summary.capabilities.handoff_last_message =
                        HandoffLastMessageSource::None;
                    inner
                        .summary
                        .capabilities
                        .self_checks
                        .insert("SC-G02".into(), SelfCheckStatus::Fallback);
                    outbox.push(("session.updated", json!({ "session": inner.summary })));
                    outbox.push(("daemon.notice", json!({ "level":"info", "code":"gemini_hooks_inactive", "message":message, "sessionId":entry.id })));
                }
                if inner
                    .run
                    .as_mut()
                    .and_then(|run| run.http_arrival.as_mut())
                    .is_some_and(|probe| probe.expired(now))
                    && let Some(version) = &inner.summary.agent_version
                {
                    let key = super::claude::http_cache_key(&inner.summary.profile_id);
                    let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                        SelfCheckScope::Claude,
                        version,
                        "SC-C02",
                        &key,
                        Some(true),
                        at,
                        Some(&entry.id),
                        inner.summary.current_run_id.as_deref(),
                        Some(&self.store),
                    );
                    inner.summary.capabilities.hooks = HooksCapability::Degraded;
                    inner
                        .summary
                        .capabilities
                        .self_checks
                        .insert("SC-C02".into(), SelfCheckStatus::Fallback);
                    outbox.push(("session.updated", json!({ "session": inner.summary })));
                }
                if inner.run.as_mut().is_some_and(|run| {
                    run.trust_deadline.is_some_and(|deadline| deadline <= now)
                        && run.trust_deadline.take().is_some()
                }) {
                    outbox.extend(self.claim(
                        &mut inner,
                        &ClaimInput {
                            source: Source::Daemon,
                            state: StateName::NeedsYou,
                            needs_you_kind: Some(NeedsYouKind::Question),
                            error_kind: None,
                            detail: Some("Claude asks to trust this folder → Jump to pane".into()),
                            lock: None,
                            exit_code: None,
                        },
                        at,
                    ));
                }
                let heuristic_claim = match (&inner.heuristic, &inner.run) {
                    (Some(eval), Some(run)) => {
                        let rows: Vec<String> = run.terminal.with_pipeline(|p| {
                            let screen = p.screen();
                            let cols = screen.size().1.get();
                            screen.rows(0, cols).collect()
                        });
                        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
                        eval.evaluate(at, inner.last_output_at, &refs)
                    }
                    _ => None,
                };
                if let Some(c) = heuristic_claim {
                    let fresh = inner.last_heuristic.is_none_or(|(state, kind, last)| {
                        state != c.state
                            || kind != c.needs_you_kind
                            || at - last >= HEURISTIC_REFRESH_MS
                    });
                    if fresh {
                        inner.last_heuristic = Some((c.state, c.needs_you_kind, at));
                        outbox.extend(self.claim(&mut inner, &c, at));
                    }
                }
                outbox.extend(self.apply_state(&mut inner, StateEvent::Tick { at }, None, at));
                outbox
            };
            self.broadcast(outbox);
        }
    }

    /// Gemini dialogs that only show on screen: folder trust, auth choice and the daily
    /// usage limit of an API-key sign-in (VT-16 follow-up).
    /// Raises a held-back Codex alert once its grace has passed and no card is pending for
    /// the run, if the session still needs the user.
    fn tick_deferred_alert(&self, inner: &mut SessionInner, now: Instant) {
        if inner
            .deferred_alert
            .as_ref()
            .is_none_or(|alert| now < alert.due)
        {
            return;
        }
        let Some(mut alert) = inner.deferred_alert.take() else {
            return;
        };
        let Some(run_id) = inner.summary.current_run_id.clone() else {
            return;
        };
        if self.approvals.has_pending(&run_id) {
            // Wait while a card is open; leaving Needs you drops the alert.
            alert.due = now + CODEX_ALERT_GRACE;
            inner.deferred_alert = Some(alert);
            return;
        }
        if inner.summary.state.state != StateName::NeedsYou {
            return;
        }
        self.approvals.alert(
            &inner.summary.session_id,
            &run_id,
            inner.summary.agent,
            alert.source,
            alert.kind,
            alert.detail.as_deref(),
        );
    }

    fn tick_gemini_screen(&self, inner: &mut SessionInner, outbox: &mut Outbox, at: i64) {
        use sb_adapters::gemini::screen::{self, Dialog};
        let last_output = inner.last_output_at;
        let Some(run) = inner.run.as_mut() else {
            return;
        };
        let Some(gemini) = run.gemini.as_mut() else {
            return;
        };
        if gemini.scanned_output_at == last_output {
            return;
        }
        gemini.scanned_output_at = last_output;
        let rows: Vec<String> = run.terminal.with_pipeline(|p| {
            let screen = p.screen();
            let cols = screen.size().1.get();
            screen.rows(0, cols).collect()
        });
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        let dialog = screen::scan(&refs);
        if gemini.dialog == dialog {
            return;
        }
        let closed = gemini.dialog.is_some() && dialog.is_none();
        gemini.dialog.clone_from(&dialog);
        let claim = match &dialog {
            Some(found) => {
                gemini.title.hold();
                let reset = match found {
                    Dialog::UsageLimit { resets, .. } => {
                        let offset = sb_pty::winenv::local_clock(at)
                            .map_or(0, |clock| screen::local_offset_min(at, clock));
                        Some(screen::reset_at_ms(at, offset, *resets))
                    }
                    _ => None,
                };
                let label = reset.and_then(|ms| {
                    sb_pty::winenv::local_clock(ms)
                        .map(|[_, _, _, hour, minute, _]| format!("at {hour:02}:{minute:02}"))
                });
                if let Some(resets_at) = reset {
                    let session = inner.summary.clone();
                    let limit = lock(&self.quota).observe_gemini_limit(
                        &self.store,
                        &session.session_id,
                        &session.profile_id,
                        at,
                        resets_at,
                    );
                    if let Some(limit) = limit {
                        outbox.extend(self.handoff_limit_offer(&session, limit.resets_at));
                    }
                }
                Some(super::gemini::dialog_claim(found, label.as_deref()))
            }
            None if closed => gemini.title.restate(),
            None => None,
        };
        if let Some(claim) = claim {
            outbox.extend(self.claim(inner, &claim, at));
        }
    }

    #[allow(clippy::too_many_lines)]
    fn tick_agy(&self, inner: &mut SessionInner, outbox: &mut Outbox, at: i64, now: Instant) {
        let Some(run) = &mut inner.run else { return };
        let Some(agy) = &mut run.agy else { return };
        let version = inner.summary.agent_version.as_deref().unwrap_or("unknown");
        let mut cache = SelfCheckCache::load(&self.cfg.paths.cache_dir());
        let caps = &mut inner.summary.capabilities;
        let mut changed = false;
        if agy.settings.is_some()
            && (agy.first_title.is_some() || now - agy.started >= super::agy::TITLE_WAIT)
        {
            let result = if agy.first_title.is_some() {
                SelfCheckStatus::Pass
            } else {
                SelfCheckStatus::Fallback
            };
            changed |= caps.self_checks.insert("SC-A02".into(), result) != Some(result);
            if result == SelfCheckStatus::Fallback
                && caps.status_cmd != Some(StatusCmdCapability::Inactive)
            {
                caps.status_cmd = Some(StatusCmdCapability::Inactive);
                outbox.push((
                    "daemon.notice",
                    json!({
                        "level":"info", "code":"agy_title_inactive",
                        "message":"agy status: OSC 7501 (title relay inactive: no title POST)",
                        "sessionId": inner.summary.session_id,
                    }),
                ));
                changed = true;
            }
        }
        let osc_query_seen = run
            .terminal
            .with_pipeline(sb_vt::VtPipeline::osc7501_query_seen);
        if !agy.osc_checked && (agy.osc_seen || now - agy.started >= super::agy::OSC_WAIT) {
            agy.osc_checked = true;
            let usable =
                agy.osc_seen || (osc_query_seen && caps.conpty_host == ConptyHostKind::Openconsole);
            let result = if usable {
                SelfCheckStatus::Pass
            } else {
                SelfCheckStatus::Fallback
            };
            caps.self_checks.insert("SC-A03".into(), result);
            if !usable {
                let _ = cache.record_flag(
                    SelfCheckScope::Agy,
                    version,
                    "SC-A03",
                    "forceOsc7501",
                    Some(true),
                    at,
                    Some(&inner.summary.session_id),
                    Some(&run.run_id),
                    Some(&self.store),
                );
            }
            changed = true;
        }
        if agy.hooks_dir.is_some()
            && caps.hooks == HooksCapability::Pending
            && (agy.hooks_seen
                || agy
                    .first_title
                    .is_some_and(|first| now - first >= super::agy::TITLE_WAIT))
        {
            caps.hooks = if agy.hooks_seen {
                HooksCapability::Active
            } else {
                HooksCapability::Degraded
            };
            caps.self_checks.insert(
                "SC-A09".into(),
                if agy.hooks_seen {
                    SelfCheckStatus::Pass
                } else {
                    SelfCheckStatus::Fallback
                },
            );
            let _ = cache.record_flag(
                SelfCheckScope::Agy,
                version,
                "SC-A09",
                super::agy::HOOKS_CHECK,
                Some(agy.hooks_seen),
                at,
                Some(&inner.summary.session_id),
                Some(&run.run_id),
                Some(&self.store),
            );
            if !agy.hooks_seen {
                agy.hooks_dir = None;
            }
            changed = true;
        }
        if agy.prompt_probe {
            if agy.prompt_working
                || agy.last_working
                || inner.summary.state.state == StateName::Working
            {
                agy.prompt_working = true;
                agy.prompt_probe = false;
                let _ = cache.record_flag(
                    SelfCheckScope::Agy,
                    version,
                    "SC-A06",
                    super::agy::PROMPT_CHECK,
                    Some(true),
                    at,
                    Some(&inner.summary.session_id),
                    Some(&run.run_id),
                    Some(&self.store),
                );
            } else if now - agy.started >= Duration::from_secs(30) {
                agy.prompt_probe = false;
                let _ = run.job.terminate();
            }
        }
        if inner.summary.state.state == StateName::Idle
            && let Some(prompt) = agy.pending_prompt.take()
            && let Some(manager) = self.weak_self.upgrade()
        {
            let session_id = inner.summary.session_id.clone();
            tokio::task::spawn_blocking(move || {
                let _ = manager.send_text(&SessionSendTextParams {
                    session_id,
                    text: prompt,
                    submit: true,
                    via: None,
                });
            });
        }
        if changed {
            outbox.push(("session.updated", json!({ "session": inner.summary })));
        }
    }

    fn poll_worktree(self: &Arc<Self>, inner: &mut SessionInner, now: Instant) {
        if inner.summary.state.state == StateName::Starting {
            return;
        }
        let Some(run) = &mut inner.run else {
            return;
        };
        let Some(discovery) = &mut run.worktree_discovery else {
            return;
        };
        if now >= discovery.deadline {
            run.worktree_discovery = None;
            return;
        }
        if discovery.next.is_none_or(|at| at > now) {
            return;
        }
        discovery.next = None;
        let root = discovery.root.clone();
        let manager = Arc::clone(self);
        let session_id = inner.summary.session_id.clone();
        let run_id = run.run_id.clone();
        tokio::spawn(async move {
            let trees = crate::worktree::list(&root).await;
            let Ok(entry) = manager.entry(&session_id) else {
                return;
            };
            let summary = {
                let mut inner = lock(&entry.inner);
                let Some(run) = inner.run.as_mut().filter(|run| run.run_id == run_id) else {
                    return;
                };
                let Some(discovery) = &mut run.worktree_discovery else {
                    return;
                };
                let Some(tree) = discovery.finish_poll(trees, Instant::now()) else {
                    return;
                };
                run.worktree_discovery = None;
                run.next_git_poll = Some(Instant::now());
                inner.summary.cwd.clone_from(&tree.path);
                inner.summary.worktree = Some(tree);
                manager.persist_session(&inner);
                inner.summary.clone()
            };
            manager.broadcast(vec![("session.updated", json!({"session":summary}))]);
        });
    }

    fn poll_visible_git(self: &Arc<Self>, inner: &mut SessionInner, now: Instant) {
        let Some(run) = inner.run.as_mut() else {
            return;
        };
        if run.next_git_poll.is_none_or(|due| due > now)
            || !self.terminal.has_attachment(&run.terminal)
        {
            return;
        }
        run.next_git_poll = None;
        let manager = Arc::clone(self);
        let session = inner.summary.session_id.clone();
        let run_id = run.run_id.clone();
        let cwd = PathBuf::from(&inner.summary.cwd);
        tokio::spawn(async move {
            let result = crate::git::collect(&cwd).await;
            manager.update_git(&session, &run_id, &cwd, result, now);
        });
    }

    fn watch_claude_registry(&self, entry: &Arc<SessionEntry>, run_id: &str) {
        let (process, directory, pid) = {
            let inner = lock(&entry.inner);
            let Some(run) = inner.run.as_ref() else {
                return;
            };
            let Some(registry) = &run.registry else {
                return;
            };
            (
                Arc::clone(&run.process),
                registry.directory.clone(),
                run.pid,
            )
        };
        let path = directory.join(format!("{pid}.json"));
        let manager = self.weak_self.clone();
        let entry = Arc::downgrade(entry);
        let run_id = run_id.to_owned();
        let _ = std::thread::Builder::new()
            .name("sb-claude-registry".into())
            .spawn(move || {
                let mut previous = None;
                super::claude::watch(&directory, &process, || {
                    let (Some(manager), Some(entry)) = (manager.upgrade(), entry.upgrade()) else {
                        return false;
                    };
                    let Some((id, fallback)) = ({
                        let inner = lock(&entry.inner);
                        inner
                            .run
                            .as_ref()
                            .filter(|run| run.run_id == run_id)
                            .and_then(|run| {
                                Some((
                                    inner.summary.agent_session_id.clone()?,
                                    run.registry.as_ref()?.fallback,
                                ))
                            })
                    }) else {
                        return false;
                    };
                    if fallback {
                        if path.is_file() {
                            manager.record_registry(
                                &entry,
                                &run_id,
                                &id,
                                claude::registry::Record::Invalid,
                            );
                            return false;
                        }
                        return true;
                    }
                    let record = claude::registry::read(&path, pid, &id);
                    if let claude::registry::Record::Valid(claim) = &record {
                        if previous.as_ref() == Some(claim) {
                            return true;
                        }
                        previous = Some(claim.clone());
                    }
                    let invalid = matches!(record, claude::registry::Record::Invalid);
                    manager.record_registry(&entry, &run_id, &id, record);
                    !invalid
                });
            });
    }

    fn record_registry(
        &self,
        entry: &SessionEntry,
        run_id: &str,
        id: &str,
        record: claude::registry::Record,
    ) {
        let (valid, claim) = match record {
            claude::registry::Record::Missing => return,
            claude::registry::Record::Invalid => (false, None),
            claude::registry::Record::Valid(claim) => (true, claim),
        };
        let now = now_ms();
        let outbox = {
            let mut inner = lock(&entry.inner);
            if inner.summary.agent_session_id.as_deref() != Some(id) {
                return;
            }
            let Some(run) = inner.run.as_mut().filter(|run| run.run_id == run_id) else {
                return;
            };
            let Some(registry) = &mut run.registry else {
                return;
            };
            registry.file_present = true;
            registry.fallback = !valid;
            if claim
                .as_ref()
                .is_some_and(|c| c.state == StateName::Working)
                && let Some(probe) = &mut run.http_arrival
            {
                probe.submitted(Instant::now());
            }
            if let Some(version) = &inner.summary.agent_version {
                let mut cache = SelfCheckCache::load(&self.cfg.paths.cache_dir());
                if cache.flag(SelfCheckScope::Claude, version, "sessionsFile") != Some(valid) {
                    let _ = cache.record_flag(
                        SelfCheckScope::Claude,
                        version,
                        "SC-C06",
                        "sessionsFile",
                        Some(valid),
                        now,
                        Some(&entry.id),
                        Some(run_id),
                        Some(&self.store),
                    );
                }
            }
            let status = if valid {
                SelfCheckStatus::Pass
            } else {
                SelfCheckStatus::Fallback
            };
            let changed = inner
                .summary
                .capabilities
                .self_checks
                .insert("SC-C06".into(), status)
                != Some(status);
            let mut outbox = claim
                .as_ref()
                .map_or_else(Vec::new, |claim| self.claim(&mut inner, claim, now));
            if changed {
                inner
                    .summary
                    .capabilities
                    .status_sources
                    .push(Source::AgentsJson);
                inner.summary.capabilities.status_sources.dedup();
                outbox.push(("session.updated", json!({ "session": inner.summary })));
            }
            outbox
        };
        self.broadcast(outbox);
    }

    fn poll_claude_agents(self: &Arc<Self>, inner: &SessionInner, now: Instant) {
        let Some(run) = &inner.run else { return };
        let Some(registry) = &run.registry else {
            return;
        };
        let Some(version) = &inner.summary.agent_version else {
            return;
        };
        let settings = &self.cfg.config.agents.claude;
        if !settings.agents_json
            || !registry.fallback
            || registry
                .last_hook
                .is_some_and(|at| now - at < Duration::from_secs(15))
        {
            return;
        }
        let key = (inner.summary.profile_id.clone(), version.clone());
        let mut schedule = lock(&self.agents_poll);
        if schedule.get(&key).is_some_and(|due| *due > now) {
            return;
        }
        schedule.insert(
            key.clone(),
            now + Duration::from_secs(settings.agents_json_interval_s.max(10)),
        );
        let flag = super::claude::agents_cache_key(&key.0);
        let checked = SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
            SelfCheckScope::Claude,
            version,
            &flag,
        );
        if checked == Some(false) {
            return;
        }
        let manager = Arc::clone(self);
        let program = registry.program.clone();
        let env = Arc::clone(&registry.env);
        tokio::task::spawn_blocking(move || {
            let listing = sb_pty::winenv::run_claude_agents(&program, &env)
                .ok()
                .filter(|out| out.exit_code == Some(0) && !out.timed_out)
                .and_then(|out| claude::agents_json::parse(&out.stdout));
            manager.apply_agents_listing(&key, &flag, checked.is_none(), listing.as_deref());
        });
    }

    fn apply_agents_listing(
        &self,
        key: &(String, String),
        flag: &str,
        pending: bool,
        listing: Option<&[Value]>,
    ) {
        let entries: Vec<_> = lock(&self.sessions).values().cloned().collect();
        let mut registry_seen = false;
        let mut matched = false;
        let now = now_ms();
        for entry in entries {
            let outbox = {
                let mut inner = lock(&entry.inner);
                if inner.summary.profile_id != key.0
                    || inner.summary.agent_version.as_ref() != Some(&key.1)
                {
                    continue;
                }
                let Some(run) = &inner.run else { continue };
                let Some(registry) = &run.registry else {
                    continue;
                };
                if !registry.fallback {
                    continue;
                }
                registry_seen |= registry.file_present;
                let claim = listing.and_then(|list| {
                    claude::agents_json::find(
                        list,
                        run.pid,
                        inner.summary.agent_session_id.as_deref()?,
                    )
                });
                matched |= claim.is_some();
                claim
                    .and_then(|entry| entry.claim)
                    .map_or_else(Vec::new, |claim| self.claim(&mut inner, &claim, now))
            };
            self.broadcast(outbox);
        }
        if pending && registry_seen {
            let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                SelfCheckScope::Claude,
                &key.1,
                "SC-C07",
                flag,
                Some(matched),
                now,
                None,
                None,
                None,
            );
        }
    }

    fn update_git(
        &self,
        session_id: &str,
        run_id: &str,
        cwd: &Path,
        result: Option<crate::git::GitInfo>,
        polled_at: Instant,
    ) {
        let Ok(entry) = self.entry(session_id) else {
            return;
        };
        let summary = {
            let mut inner = lock(&entry.inner);
            let Some(run) = inner.run.as_mut().filter(|run| run.run_id == run_id) else {
                return;
            };
            run.next_git_poll = Some(polled_at + crate::git::POLL_PERIOD);
            if Path::new(&inner.summary.cwd) != cwd {
                return;
            }
            let (root, branch, head, dirty, worktree) =
                result.map_or((None, None, None, None, None), |info| {
                    (
                        Some(info.repo_root),
                        info.branch,
                        info.head,
                        Some(info.dirty_count),
                        info.linked_worktree,
                    )
                });
            let summary = &mut inner.summary;
            let discovered = summary.worktree.is_none() && worktree.is_some();
            if summary.repo_root == root
                && summary.branch == branch
                && summary.head_commit == head
                && summary.dirty_count == dirty
                && !discovered
            {
                return;
            }
            summary.repo_root = root;
            summary.branch = branch;
            summary.head_commit = head;
            summary.dirty_count = dirty;
            if discovered {
                summary.worktree = worktree;
            }
            let summary = summary.clone();
            self.persist_session(&inner);
            summary
        };
        self.broadcast(vec![("session.updated", json!({ "session": summary }))]);
    }

    /// Deletes expired runtime directories (`04 §9`, `10 §5`).
    pub fn sweep_runtime_dirs(&self) -> Vec<PathBuf> {
        let live: HashSet<String> = lock(&self.sessions)
            .values()
            .filter(|e| {
                let inner = lock(&e.inner);
                inner.run.is_some() || inner.detached_codex.is_some()
            })
            .map(|e| e.id.clone())
            .collect();
        runtime::sweep(&self.cfg.paths.sessions_run_dir(), &live, now_ms())
    }

    // ---------------------------------------------------------------- launch / resume

    fn load_profile(&self, profile_id: Option<&str>) -> Result<ProfileEnv, JsonRpcError> {
        let id = profile_id.unwrap_or(DEFAULT_PROFILE_ID);
        if id == DEFAULT_PROFILE_ID {
            return Ok(ProfileEnv::default_profile());
        }
        let missing = || {
            rpc_err(
                RpcErrorKind::ProfileNotFound,
                "profile not found",
                json!({ "profileId": id }),
            )
        };
        let conn = self
            .store
            .read_conn()
            .map_err(|e| rpc_err(RpcErrorKind::InternalError, e.to_string(), json!({})))?;
        let row = sb_store::queries::query_profile(&conn, id)
            .map_err(|e| rpc_err(RpcErrorKind::InternalError, e.to_string(), json!({})))?
            .ok_or_else(missing)?;
        Ok(ProfileEnv {
            profile_id: row.profile_id,
            claude_config_dir: row.claude_config_dir.map(PathBuf::from),
            codex_home: row.codex_home.map(PathBuf::from),
            gemini_cli_home: row.gemini_cli_home.map(PathBuf::from),
            agy_adc_file: row.agy_adc_file.map(PathBuf::from),
            gemini_share_trust: row.gemini_share_trust,
            env: row.env,
            keep_env: row.keep_env,
        })
    }

    fn check_size(size: TermSize) -> Result<(), JsonRpcError> {
        if (2..=1000).contains(&size.cols) && (1..=500).contains(&size.rows) {
            Ok(())
        } else {
            Err(invalid_params("size", "terminal size is out of range"))
        }
    }

    fn check_prompt(prompt: Option<&str>) -> Result<(), JsonRpcError> {
        if prompt.is_some_and(|p| p.chars().count() > MAX_INITIAL_PROMPT_CHARS) {
            return Err(invalid_params(
                "initialPrompt",
                "initialPrompt is longer than 2000 characters",
            ));
        }
        if prompt.is_some_and(|p| p.trim_start().starts_with('-')) {
            return Err(invalid_params(
                "initialPrompt",
                "initialPrompt cannot begin with an option prefix",
            ));
        }
        Ok(())
    }

    /// `04 §3.2`: the cwd must exist and be a directory; canonicalised, `\\?\` stripped when short.
    pub(crate) fn canonical_cwd(cwd: &str) -> Result<PathBuf, JsonRpcError> {
        let invalid = || {
            rpc_err(
                RpcErrorKind::InvalidCwd,
                "directory is missing or not a directory",
                json!({ "cwd": cwd }),
            )
        };
        let path = Path::new(cwd);
        if cwd.trim().is_empty() || !path.is_dir() {
            return Err(invalid());
        }
        if let Some(place) = Place::of(path) {
            return Ok(place.unc());
        }
        let canonical = std::fs::canonicalize(path).map_err(|_| invalid())?;
        let text = canonical.to_string_lossy();
        Ok(match text.strip_prefix(r"\\?\") {
            Some(short) if short.len() < 260 && !short.starts_with("UNC\\") => PathBuf::from(short),
            _ => canonical,
        })
    }

    fn forbidden(err: &GenericAdapterError) -> JsonRpcError {
        match err {
            GenericAdapterError::ForbiddenArgument(arg) => rpc_err(
                RpcErrorKind::ForbiddenArgument,
                "argument is forbidden by Switchbay policy",
                json!({ "arg": arg }),
            ),
            GenericAdapterError::NotResumable(preset) => rpc_err(
                RpcErrorKind::NotResumable,
                format!("preset `{preset}` has no resume_args"),
                json!({ "presetId": preset }),
            ),
        }
    }

    fn vendor_unavailable(agent: AgentId) -> JsonRpcError {
        rpc_err(
            RpcErrorKind::Unavailable,
            format!("the {} adapter is not available yet", enum_str(&agent)),
            json!({ "reason": "adapter_not_implemented", "agent": agent }),
        )
    }

    /// `session.launch` (`03 §6.6`).
    ///
    /// # Errors
    /// `-32012`, `-32013`, `-32014`, `-32016`, `-32017`, `-32040`, `-32060`, `-32099`, `-32602`.
    pub fn launch(&self, p: &SessionLaunchParams) -> Result<SessionSummary, JsonRpcError> {
        let _start = self
            .session_start_gate
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        self.launch_new(p, super::ids::new_session_id(), None)
    }

    pub(crate) fn launch_handoff(
        &self,
        p: &SessionLaunchParams,
        session_id: String,
        handoff_id: &str,
    ) -> Result<SessionSummary, JsonRpcError> {
        self.launch_new(p, session_id, Some(handoff_id))
    }

    #[allow(clippy::too_many_lines)]
    fn launch_new(
        &self,
        p: &SessionLaunchParams,
        session_id: String,
        handoff_id: Option<&str>,
    ) -> Result<SessionSummary, JsonRpcError> {
        if p.agent == AgentId::Claude && !self.cfg.config.agents.claude.enabled
            || p.agent == AgentId::Codex && !self.cfg.config.agents.codex.enabled
            || p.agent == AgentId::Gemini && !self.cfg.config.agents.gemini.enabled
            || p.agent == AgentId::Agy && !self.cfg.config.agents.agy.enabled
        {
            return Err(Self::vendor_unavailable(p.agent));
        }
        Self::check_size(p.size)?;
        Self::check_prompt(p.initial_prompt.as_deref())?;
        let preset = if p.agent == AgentId::Generic {
            let preset_id = p
                .preset_id
                .as_deref()
                .ok_or_else(|| invalid_params("presetId", "generic sessions need a presetId"))?;
            Some(find_preset(&self.cfg.config, preset_id)?)
        } else {
            if p.preset_id.is_some() {
                return Err(invalid_params(
                    "presetId",
                    "presetId applies to generic only",
                ));
            }
            None
        };
        if p.agent != AgentId::Codex && p.codex_config_profile.is_some() {
            return Err(invalid_params(
                "codexConfigProfile",
                "codexConfigProfile applies to Codex only",
            ));
        }
        let requested_profile = self.load_profile(p.profile_id.as_deref())?;
        // A profile with an ADC credentials file is its own Antigravity account (11 §4.5); any
        // other non-default profile runs agy under the default account.
        let agy_default_account = p.agent == AgentId::Agy
            && requested_profile.profile_id != DEFAULT_PROFILE_ID
            && requested_profile.agy_adc_file.is_none();
        let profile = if agy_default_account {
            self.load_profile(None)?
        } else {
            requested_profile
        };
        if p.model
            .as_deref()
            .is_some_and(|model| model.trim_start().starts_with('-') || model.contains('\0'))
        {
            return Err(invalid_params(
                "model",
                "model cannot begin with an option prefix or contain a NUL",
            ));
        }
        let (cwd_param, worktree, worktree_new) = match &p.worktree {
            None | Some(WorktreeSpec::None) => (p.cwd.clone(), None, None),
            Some(WorktreeSpec::Existing { path }) => (path.clone(), Some(path.clone()), None),
            Some(WorktreeSpec::New { name })
                if matches!(p.agent, AgentId::Claude | AgentId::Gemini) =>
            {
                (
                    p.cwd.clone(),
                    None,
                    Some(
                        name.clone()
                            .unwrap_or_else(|| super::ids::new_ulid().to_ascii_lowercase()),
                    ),
                )
            }
            Some(WorktreeSpec::New { name }) if p.agent == AgentId::Codex => (
                p.cwd.clone(),
                None,
                Some(
                    name.clone()
                        .unwrap_or_else(|| super::ids::new_ulid().to_ascii_lowercase()),
                ),
            ),
            Some(WorktreeSpec::New { .. }) => {
                return Err(rpc_err(
                    RpcErrorKind::Unavailable,
                    if p.agent == AgentId::Agy {
                        "Antigravity CLI has no worktree flag; pick an existing worktree"
                    } else {
                        "new worktrees for generic agents are not available yet"
                    },
                    json!({ "reason": "worktree_new_unsupported" }),
                ));
            }
        };
        let cwd = Self::canonical_cwd(&cwd_param)?;
        let existing_tree = if worktree.is_some() {
            let repo = Self::canonical_cwd(&p.cwd)?;
            let trees = blocking(|| {
                tokio::runtime::Handle::current().block_on(crate::worktree::list(&repo))
            });
            let selected = trees.into_iter().find(|tree| {
                !tree.prunable && crate::worktree::same_path(&tree.path, &cwd.to_string_lossy())
            });
            // Handoffs also use a validated plain folder as their shared working directory.
            if selected.is_none() && handoff_id.is_none() {
                return Err(rpc_err(
                    RpcErrorKind::WorktreeMissing,
                    "Selected worktree does not belong to this repository",
                    json!({}),
                ));
            }
            selected
        } else {
            None
        };
        if let Some(name) = &worktree_new
            && (!gemini_adapter::valid_worktree_name(name)
                || !blocking(|| {
                    tokio::runtime::Handle::current()
                        .block_on(crate::worktree::valid_branch(&cwd, name))
                }))
        {
            return Err(invalid_params("worktree.name", "Invalid Git worktree name"));
        }

        let extra = p.extra_args.clone().unwrap_or_default();
        let args = if let Some(preset) = &preset {
            expand_launch_args(preset, p.initial_prompt.as_deref(), &extra)
                .map_err(|e| Self::forbidden(&e))?
        } else {
            match p.agent {
                AgentId::Claude => claude::validate_extra(&extra),
                AgentId::Codex => codex::validate_extra(&extra),
                AgentId::Gemini => gemini_adapter::validate_extra(&extra),
                AgentId::Agy => agy_adapter::validate_extra(&extra),
                AgentId::Generic => unreachable!("supported vendor"),
            }
            .map_err(|arg| Self::forbidden(&GenericAdapterError::ForbiddenArgument(arg)))?;
            extra.clone()
        };

        let created_at = now_ms();
        let name = p
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                let leaf = cwd
                    .file_name()
                    .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
                let agent = preset.as_ref().map_or_else(
                    || match p.agent {
                        AgentId::Codex => "Codex",
                        AgentId::Agy => "Antigravity CLI",
                        AgentId::Gemini => {
                            "Gemini CLI (API key / Code Assist Standard & Enterprise)"
                        }
                        _ => "Claude Code",
                    },
                    |p| &p.display_name,
                );
                format!("{agent} · {leaf}")
            });
        let profile_id = profile.profile_id.clone();
        let plan = RunPlan {
            kind: if handoff_id.is_some() {
                "handoff_target"
            } else {
                "launch"
            },
            preset: preset.clone(),
            vendor: if p.agent == AgentId::Generic {
                None
            } else {
                Some(VendorPlan {
                    agent: p.agent,
                    session_id: if matches!(p.agent, AgentId::Claude | AgentId::Gemini) {
                        super::ids::new_vendor_uuid().map_err(|_| {
                            rpc_err(
                                RpcErrorKind::InternalError,
                                "could not generate session id",
                                json!({}),
                            )
                        })?
                    } else {
                        String::new()
                    },
                    worktree: worktree_new.clone(),
                    name: p.name.clone(),
                    model: p.model.clone(),
                    retry_with_fallback: false,
                    codex_profile: p.codex_config_profile.clone(),
                    new_worktree: matches!(p.worktree, Some(WorktreeSpec::New { .. })),
                })
            },
            args,
            profile,
            cwd: cwd.clone(),
            size: p.size,
            initial_prompt: p.initial_prompt.clone(),
            detached_codex: None,
        };
        let started = match self.start_run(&session_id, &plan) {
            Ok(s) => s,
            Err(err) => {
                let _ =
                    std::fs::remove_dir_all(self.cfg.paths.sessions_run_dir().join(&session_id));
                return Err(err);
            }
        };
        let capabilities = run_capabilities(p.agent, preset.as_ref(), &started);
        let preset_id = preset.as_ref().map(|p| p.id.clone());
        let resumable = capabilities.resume;
        let launch_options = json!({
            "parentHandoffId": handoff_id,
            "presetId": preset_id,
            "model": p.model,
            "extraArgs": extra,
            "launchMode": started.launch_mode,
            "conptyHost": started.host,
            "worktree": p.worktree,
            "worktreeName": worktree_new,
            "launchCwd": cwd,
        });
        let summary = SessionSummary {
            session_id: session_id.clone(),
            name,
            agent: p.agent,
            preset_id,
            agent_version: started.agent_version.clone(),
            profile_id,
            cwd: started
                .codex_worktree
                .as_ref()
                .or_else(|| started.run.gemini.as_ref().and_then(|g| g.tree.as_ref()))
                .map_or_else(
                    || cwd.to_string_lossy().into_owned(),
                    |tree| {
                        if tree.mode == gemini_adapter::WorktreeMode::B {
                            tree.target.to_string_lossy().into_owned()
                        } else {
                            tree.root.to_string_lossy().into_owned()
                        }
                    },
                ),
            repo_root: None,
            branch: None,
            head_commit: None,
            dirty_count: None,
            worktree: started
                .codex_worktree
                .as_ref()
                .or_else(|| started.run.gemini.as_ref().and_then(|g| g.tree.as_ref()))
                .map(super::gemini::Worktree::info)
                .or_else(|| {
                    existing_tree.map(|tree| WorktreeInfo {
                        path: tree.path,
                        name: tree.branch,
                        created_by: WorktreeCreatedBy::Existing,
                        is_main: tree.is_main,
                    })
                }),
            state: starting_state(created_at),
            agent_session_id: plan
                .vendor
                .as_ref()
                .filter(|v| !v.session_id.is_empty() && resumable)
                .map(|v| v.session_id.clone()),
            current_run_id: Some(started.run.run_id.clone()),
            pid: Some(started.run.pid),
            created_at,
            last_activity_at: created_at,
            resumable,
            live: true,
            capabilities,
            pending_approvals: 0,
            exit: None,
        };
        let entry = Arc::new(SessionEntry {
            id: session_id.clone(),
            start_lock: Mutex::new(()),
            inner: Mutex::new(SessionInner {
                summary,
                preset,
                launch_options,
                engine: StateEngine::new(state_config(&self.cfg.config)),
                engine_active: false,
                transitions_seen: 0,
                deferred_alert: None,
                run: None,
                lingering_job: None,
                detached_codex: None,
                last_output_at: None,
                last_heuristic: None,
                heuristic: None,
                ctrl_break_unavailable: false,
                last_message: None,
                startup_retry: None,
            }),
        });
        let writes = {
            let inner = lock(&entry.inner);
            [
                Self::session_write(&inner),
                Self::run_write(&inner, &started.run, None),
            ]
        };
        if blocking(|| self.store.writer().commit_batch(writes)).is_err() {
            let _ = started.run.job.terminate();
            drop(started.io.reader);
            (started.io.closer)();
            self.terminal.remove_session(&session_id);
            return Err(rpc_err(
                RpcErrorKind::LaunchFailed,
                "could not persist the new session",
                json!({"step":"store","win32Error":null}),
            ));
        }
        lock(&self.sessions).insert(session_id, Arc::clone(&entry));
        let summary = self.attach_run(&entry, started, true);
        if agy_default_account {
            self.broadcast(vec![(
                "daemon.notice",
                json!({
                    "level":"info", "code":"agy_default_account",
                    "message":"Antigravity: default account", "sessionId":summary.session_id,
                }),
            )]);
        }
        Ok(summary)
    }

    /// `session.resume` (`03 §6.7`): a new run of a non-live session.
    ///
    /// # Errors
    /// `-32010`, `-32018`, `-32602` (session live), plus the launch errors.
    #[allow(clippy::too_many_lines)]
    pub fn resume(&self, p: &SessionResumeParams) -> Result<SessionSummary, JsonRpcError> {
        let _launch = self
            .session_start_gate
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let entry = self.entry(&p.session_id)?;
        let _start = lock(&entry.start_lock);
        Self::check_size(p.size)?;
        Self::check_prompt(p.initial_prompt.as_deref())?;
        let (agent, preset, agent_session_id, cwd, profile_id, launch_options, detached_codex) = {
            let inner = lock(&entry.inner);
            if inner.run.is_some() {
                return Err(invalid_params("sessionId", "the session is live"));
            }
            (
                inner.summary.agent,
                inner.preset.clone(),
                inner.summary.agent_session_id.clone(),
                inner.summary.cwd.clone(),
                inner.summary.profile_id.clone(),
                inner.launch_options.clone(),
                inner.detached_codex.clone(),
            )
        };
        if detached_codex.is_some()
            && p.profile_id
                .as_deref()
                .is_some_and(|requested| requested != profile_id)
        {
            return Err(invalid_params(
                "profileId",
                "reattaching Codex uses its original profile",
            ));
        }
        let missing = || {
            rpc_err(
                RpcErrorKind::NotResumable,
                "the session's preset or native resume identifier is unavailable",
                json!({}),
            )
        };
        let mut cwd = cwd;
        let (args, vendor) = if agent == AgentId::Claude {
            let session_id = agent_session_id
                .filter(|id| claude::is_session_id(id))
                .ok_or_else(missing)?;
            let worktree = launch_options["worktreeName"].as_str().map(str::to_owned);
            if worktree.is_some()
                && let Some(root) = launch_options["launchCwd"].as_str()
            {
                root.clone_into(&mut cwd);
            }
            (
                vec![],
                Some(VendorPlan {
                    agent,
                    session_id,
                    worktree,
                    name: None,
                    model: None,
                    retry_with_fallback: false,
                    codex_profile: None,
                    new_worktree: false,
                }),
            )
        } else if matches!(agent, AgentId::Codex | AgentId::Gemini | AgentId::Agy) {
            if agent == AgentId::Gemini
                && p.profile_id
                    .as_deref()
                    .is_some_and(|requested| requested != profile_id)
            {
                return Err(invalid_params(
                    "profileId",
                    "Gemini resumes under its original profile",
                ));
            }
            let session_id = if agent == AgentId::Gemini {
                agent_session_id
                    .filter(|id| claude::is_session_id(id))
                    .ok_or_else(missing)?
            } else {
                agent_session_id.unwrap_or_default()
            };
            (
                vec![],
                Some(VendorPlan {
                    agent,
                    session_id,
                    worktree: None,
                    name: None,
                    model: None,
                    retry_with_fallback: false,
                    codex_profile: None,
                    new_worktree: false,
                }),
            )
        } else {
            let args = expand_resume_args(
                preset.as_ref().ok_or_else(missing)?,
                agent_session_id.as_deref(),
                p.initial_prompt.as_deref(),
            )
            .map_err(|e| Self::forbidden(&e))?;
            (args, None)
        };
        let profile = self.load_profile(Some(p.profile_id.as_deref().unwrap_or(&profile_id)))?;
        let profile = if agent == AgentId::Agy && profile.agy_adc_file.is_none() {
            self.load_profile(None)?
        } else {
            profile
        };
        let cwd = Self::canonical_cwd(&cwd)?;
        let plan = RunPlan {
            kind: "resume",
            preset,
            vendor,
            args,
            profile,
            cwd,
            size: p.size,
            initial_prompt: if detached_codex.is_some() {
                None
            } else {
                p.initial_prompt.clone()
            },
            detached_codex,
        };
        let started = self.start_run(&entry.id, &plan)?;
        {
            let mut inner = lock(&entry.inner);
            if inner.detached_codex.take().is_some() {
                self.cfg.live_counter.fetch_sub(1, Ordering::SeqCst);
            }
            inner
                .summary
                .profile_id
                .clone_from(&plan.profile.profile_id);
            inner
                .summary
                .agent_version
                .clone_from(&started.agent_version);
            inner.summary.capabilities = run_capabilities(agent, plan.preset.as_ref(), &started);
        }
        Ok(self.attach_run(&entry, started, false))
    }

    /// Spawns the agent for `plan` (`04 §1.2`, `§3`, `§4`, `§9`).
    #[allow(clippy::too_many_lines)]
    fn start_run(&self, session_id: &str, plan: &RunPlan) -> Result<Started, JsonRpcError> {
        if self.shutting_down.load(Ordering::Acquire) {
            return Err(rpc_err(
                RpcErrorKind::Unavailable,
                "daemon is shutting down",
                json!({}),
            ));
        }
        let config = &self.cfg.config;
        let search = search_env(config);
        let agent = plan.vendor.as_ref().map_or(AgentId::Generic, |v| v.agent);
        let claude_config = &config.agents.claude;
        let codex_config = &config.agents.codex;
        let gemini_config = &config.agents.gemini;
        let (agent_name, names, config_path, user_env, keep_node_options) = match agent {
            AgentId::Claude => (
                "claude",
                &["claude.exe"][..],
                claude_config.path.as_str(),
                &claude_config.env,
                claude_config.keep_node_options,
            ),
            AgentId::Codex => (
                "codex",
                &["codex.exe", "codex.cmd"][..],
                codex_config.path.as_str(),
                &codex_config.env,
                codex_config.keep_node_options,
            ),
            AgentId::Gemini => (
                "gemini",
                &["gemini.cmd", "gemini.exe"][..],
                gemini_config.path.as_str(),
                &gemini_config.env,
                gemini_config.keep_node_options,
            ),
            AgentId::Agy => (
                "agy",
                &["agy.exe"][..],
                config.agents.agy.path.as_str(),
                &config.agents.agy.env,
                false,
            ),
            AgentId::Generic => ("generic", &[][..], "", &claude_config.env, false),
        };
        let command = plan
            .preset
            .as_ref()
            .and_then(|preset| Path::new(&preset.command).file_stem())
            .map_or_else(|| agent_name.into(), std::ffi::OsStr::to_string_lossy);
        let data_dir = &self.cfg.paths.data_dir;
        let guest = blocking(|| Guest::find(&plan.cwd, data_dir, &command, agent == AgentId::Agy))?;
        if guest.is_some()
            && agent == AgentId::Gemini
            && plan.vendor.as_ref().is_some_and(|v| v.worktree.is_some())
        {
            return Err(rpc_err(
                RpcErrorKind::Unavailable,
                "Gemini CLI cannot start in a new worktree inside WSL. Create the worktree first, then choose it.",
                json!({}),
            ));
        }
        let configured = (!config_path.is_empty()).then(|| Path::new(config_path));
        let detected = (!names.is_empty() && guest.is_none())
            .then(|| resolve_agent(agent_name, names, configured, &search))
            .transpose()?;
        let resolved = if guest.is_some() {
            Resolved {
                path: crate::wsl::exe(),
                launch: detect::ShimLaunch::Direct,
            }
        } else if let Some(exe) = &detected {
            Resolved {
                path: exe.path.clone(),
                launch: exe.launch.clone(),
            }
        } else if let Some(preset) = &plan.preset {
            resolve_command(&preset.command, &search)?
        } else {
            return Err(Self::vendor_unavailable(agent));
        };

        let run_id = super::ids::new_run_id();
        let internal = |step: &str, e: &dyn std::fmt::Display| {
            rpc_err(
                RpcErrorKind::LaunchFailed,
                format!("{step}: {e}"),
                json!({ "step": step, "win32Error": null }),
            )
        };
        let dir = runtime::create(&self.cfg.paths.sessions_run_dir(), session_id)
            .map_err(|e| internal("runtime_dir", &e))?;
        let hook_cfg = dir.join("hook.json");
        let base = user_base_environment().map_err(|e| internal("environment", &e))?;
        let mut adapter = AdapterEnv::default();
        let gemini_base = (agent == AgentId::Gemini).then(|| base.clone());
        if agent == AgentId::Codex {
            adapter.remove = codex::ENV_REMOVE
                .iter()
                .copied()
                .map(str::to_owned)
                .collect();
        }
        if agent == AgentId::Agy && user_env.keys().any(|key| super::agy::forbidden_home(key)) {
            return Err(invalid_params(
                "agents.agy.env",
                "Antigravity account directories cannot be overridden",
            ));
        }
        // An administrator-installed copy of the hooks, when current, replaces the per-session
        // defaults file Gemini 0.73+ would skip (11 §4.6).
        let gemini_machine = (agent == AgentId::Gemini && guest.is_none())
            .then(|| {
                super::gemini::machine_install(
                    &base,
                    &self
                        .cfg
                        .paths
                        .bin_version_dir(&self.cfg.version)
                        .join("switchbay-hook.exe"),
                )
            })
            .flatten();
        // In a distribution Gemini skips a defaults file that root does not own, so it gets none.
        if agent == AgentId::Gemini && guest.is_none() {
            adapter.remove = super::gemini::ENV_REMOVE
                .iter()
                .copied()
                .map(str::to_owned)
                .collect();
            let defaults = gemini_machine.as_ref().map_or_else(
                || dir.join(super::gemini::DEFAULTS),
                |machine| machine.defaults.clone(),
            );
            adapter.set.push((
                "GEMINI_CLI_SYSTEM_DEFAULTS_PATH".into(),
                defaults.to_string_lossy().into_owned(),
            ));
        }
        let mut env = build_session_env(
            base.clone(),
            &EnvRequest {
                agent,
                version: &self.cfg.version,
                session_id,
                run_id: &run_id,
                hook_cfg: &hook_cfg,
                theme: theme(config),
                keep_node_options,
                profile: &plan.profile,
                adapter: &adapter,
                user_env: plan.preset.as_ref().map_or(user_env, |p| &p.env),
            },
        )
        .map_err(|e| {
            let super::env::EnvError::ConfigInvalid { key, reason } = &e;
            rpc_err(
                RpcErrorKind::ConfigInvalid,
                e.to_string(),
                json!({ "key": key, "reason": reason }),
            )
        })?;
        let mut vars = env.clone().into_block();
        let agent_version = detected.as_ref().and_then(|exe| {
            let probe =
                || detect::probe_version(agent_name, exe, Some(&vars), Duration::from_secs(3));
            let detected_version = if agent == AgentId::Agy {
                probe()
            } else {
                self.version_cache.get_or_probe(&exe.path, probe)
            };
            match detected_version {
                detect::VersionProbe::Version(version) => Some(version),
                _ => None,
            }
        });
        let agent_version = guest.as_ref().map_or(agent_version, |guest| {
            detect::parse_version(agent_name, &guest.agent().version)
        });
        let early_cache = SelfCheckCache::load(&self.cfg.paths.cache_dir());
        let agy_force = agent == AgentId::Agy
            && (config.agents.agy.osc7501 == "force"
                || agent_version.as_ref().is_some_and(|version| {
                    early_cache.flag(SelfCheckScope::Agy, version, "forceOsc7501") == Some(true)
                }));
        if agy_force {
            adapter.set.push(("AGY_CLI_OSC7501".into(), "on".into()));
            env = build_session_env(
                base,
                &EnvRequest {
                    agent,
                    version: &self.cfg.version,
                    session_id,
                    run_id: &run_id,
                    hook_cfg: &hook_cfg,
                    theme: theme(config),
                    keep_node_options,
                    profile: &plan.profile,
                    adapter: &adapter,
                    user_env,
                },
            )
            .map_err(|e| internal("agy_environment", &e))?;
            vars = env.clone().into_block();
        }
        let env_record = env.launch_record();
        if let Some(guest) = &guest {
            let user_env = plan.preset.as_ref().map_or(user_env, |p| &p.env);
            guest.share(&mut env, &mut vars, &plan.profile, user_env);
        }
        let path_env = env
            .get("PATH")
            .map_or_else(String::new, |v| v.to_string_lossy().into_owned());
        let comspec = env.get("COMSPEC").map(|v| v.to_string_lossy().into_owned());
        let (hook_tx, hook_events) = tokio::sync::mpsc::channel(64);
        let known_id = plan
            .vendor
            .as_ref()
            .filter(|v| !v.session_id.is_empty())
            .map(|v| v.session_id.clone());
        let concurrent = agent == AgentId::Claude
            && agent_version.as_ref().is_some_and(|version| {
                SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
                    SelfCheckScope::Claude,
                    version,
                    "permissionDialogConcurrent",
                ) == Some(true)
            });
        let seconds = if concurrent {
            config.approvals.timeout_s
        } else {
            config
                .approvals
                .timeout_s
                .min(config.approvals.sequential_hold_s)
        };
        let hooks = sb_hookd::HookListener::bind_with_hold(
            agent_name,
            known_id,
            Duration::from_secs(seconds),
            move |event, deadline| {
                let held = deadline.filter(|_| {
                    !matches!(
                        event.payload["tool_name"].as_str(),
                        Some("AskUserQuestion" | "ExitPlanMode")
                    )
                });
                let (held, rx) = held.map_or((None, None), |deadline| {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    (
                        Some((tx, deadline, Duration::from_secs(seconds), !concurrent)),
                        Some(rx),
                    )
                });
                hook_tx.try_send(HookDelivery { event, held }).ok()?;
                rx
            },
        )
        .map_err(|e| internal("hook_listener", &e))?;
        let version = agent_version.as_deref().and_then(numeric_version);
        let gemini_policy = gemini_base
            .as_ref()
            .map(|base| super::gemini::Policy::read(&env, base, &plan.cwd));
        let mut agy_cache = SelfCheckCache::load(&self.cfg.paths.cache_dir());
        let agy_version = agent_version.as_deref().unwrap_or("unknown");
        let agy_flags = detected
            .as_ref()
            .filter(|_| agent == AgentId::Agy)
            .map(|exe| super::agy::flags(exe, &vars, &mut agy_cache, agy_version, now_ms()))
            .or_else(|| {
                let guest = guest.as_ref().filter(|_| agent == AgentId::Agy)?;
                Some(agy_adapter::Flags::from_help(&guest.agent().help))
            });
        let agy_settings = (agent == AgentId::Agy && guest.is_none())
            .then(super::agy::settings_path)
            .flatten();
        let mut policy = (agent == AgentId::Claude).then(|| {
            let place = guest.as_ref().map(|guest| &guest.place);
            super::claude::Policy::read(&env, &plan.cwd, version, place)
        });
        if let Some(policy) = &mut policy
            && guest.as_ref().is_some_and(|guest| !guest.can_hook())
        {
            policy.injection = claude::Injection::None;
        }
        // VT-16: `claude --worktree` exits at once in a folder Claude never trusted.
        if policy.as_ref().is_some_and(|policy| !policy.trusted)
            && plan
                .vendor
                .as_ref()
                .is_some_and(|vendor| vendor.new_worktree && vendor.worktree.is_some())
        {
            return Err(rpc_err(
                RpcErrorKind::LaunchFailed,
                "Claude Code creates a worktree only in a folder it trusts. Start a Claude session in this folder once, accept its trust prompt, then create the worktree.",
                json!({}),
            ));
        }
        if let (Some(policy), Some(version)) = (&mut policy, &agent_version)
            && policy.injection == claude::Injection::Plugin
            && (plan.vendor.as_ref().is_some_and(|v| v.retry_with_fallback)
                || SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
                    SelfCheckScope::Claude,
                    version,
                    &sideload_key(&plan.profile.profile_id),
                ) == Some(true))
        {
            policy.injection = claude::Injection::Settings;
        }
        runtime::write_hook_json(
            &dir,
            &HookConfig {
                session_id: session_id.to_string(),
                run_id: run_id.clone(),
                agent: agent_name.to_string(),
                endpoint: Some(hooks.endpoint().to_owned()),
                statusline_chain: policy
                    .as_ref()
                    .and_then(super::claude::Policy::statusline_chain),
                title_chain: agy_settings.as_deref().and_then(super::agy::read_title),
                permission_timeout_s: (agent == AgentId::Claude)
                    .then(|| config.approvals.timeout_s + 30),
                strip_keys: if agent == AgentId::Agy {
                    vec!["email".into()]
                } else {
                    Vec::new()
                },
                daemon_pid: std::process::id(),
            },
        )
        .map_err(|e| internal("hook_json", &e))?;

        let mut hooks_active_by_design = false;
        let mut http_arrival = None;
        let mut gemini_runtime = None;
        let mut agy_runtime = None;
        let mut codex_worktree = None;
        let mut launch_cwd = plan.cwd.clone();
        let app_server = codex_config.integration == "app_server" && guest.is_none();
        let args = if let (Some(vendor), Some(policy)) = (&plan.vendor, &policy) {
            let relay = self
                .cfg
                .paths
                .bin_version_dir(&self.cfg.version)
                .join("switchbay-hook.exe");
            let relay = match &guest {
                Some(guest) => guest.data_path(&relay, data_dir),
                None => relay,
            };
            let http_broken = agent_version.as_ref().is_some_and(|version| {
                SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
                    SelfCheckScope::Claude,
                    version,
                    &super::claude::http_cache_key(&plan.profile.profile_id),
                ) == Some(true)
            });
            let transport = policy
                .write(super::claude::FileOptions {
                    dir: &dir,
                    relay: &relay,
                    endpoint: hooks.endpoint(),
                    version,
                    // The distribution may have a loopback address of its own.
                    transport: if guest.is_some() {
                        "command"
                    } else {
                        &claude_config.hooks_transport
                    },
                    timeout: config.approvals.timeout_s.saturating_add(30),
                    http_broken,
                })
                .map_err(|e| internal("claude_injection", &e))?;
            hooks_active_by_design = policy.injection != claude::Injection::None;
            if hooks_active_by_design && transport == claude::HookTransport::Http {
                http_arrival = Some(super::claude::HttpArrival::default());
            }
            claude::Plan {
                session_id: &vendor.session_id,
                resume: plan.kind == "resume",
                worktree: vendor.worktree.as_deref(),
                injection: policy.injection,
                runtime: &dir,
                name: vendor.name.as_deref(),
                model: vendor.model.as_deref(),
                extra: &plan.args,
                prompt: plan.initial_prompt.as_deref(),
            }
            .argv()
            .map_err(|e| invalid_params("extraArgs", e))?
        } else if let Some(vendor) = plan.vendor.as_ref().filter(|v| v.agent == AgentId::Codex) {
            let codex_plan = codex::Plan {
                resume: plan.kind == "resume",
                thread: Some(&vendor.session_id),
                worktree: vendor.new_worktree,
                model: vendor.model.as_deref(),
                config_profile: vendor.codex_profile.as_deref(),
                extra: &plan.args,
                prompt: plan.initial_prompt.as_deref(),
            };
            if let Some(name) = vendor.worktree.as_deref().filter(|_| {
                vendor.new_worktree
                    && !vendor.retry_with_fallback
                    && app_server
                    && codex::app_server::eligible(
                        agent_version.as_deref(),
                        codex_config.allow_unpinned_app_server,
                    )
                    && codex::app_server::remote_plan(
                        &codex::Plan {
                            worktree: false,
                            ..codex_plan
                        },
                        "ws://127.0.0.1:1/",
                        &launch_cwd,
                        true,
                    )
                    .is_some()
            }) {
                let git = resolve_command("git", &search)?;
                let tree = super::gemini::Worktree::prepare_codex(&git.path, &plan.cwd, name)?;
                launch_cwd.clone_from(&tree.target);
                codex_worktree = Some(tree);
            }
            codex::Plan {
                worktree: vendor.new_worktree && codex_worktree.is_none(),
                ..codex_plan
            }
            .argv()
            .map_err(|e| invalid_params("extraArgs", e))?
        } else if let (Some(vendor), Some(flags)) = (&plan.vendor, agy_flags) {
            let relay = self
                .cfg
                .paths
                .bin_version_dir(&self.cfg.version)
                .join("switchbay-hook.exe");
            let inject = guest.is_none()
                && version.is_some_and(|v| v >= (1, 5, 9))
                && flags.settings
                && agy_cache.flag(
                    SelfCheckScope::Agy,
                    agy_version,
                    super::agy::FOOTPRINT_CHECK,
                ) != Some(false);
            let hooks = config.agents.agy.integration == "tui+hooks"
                && agy_cache.flag(SelfCheckScope::Agy, agy_version, super::agy::HOOKS_CHECK)
                    != Some(false);
            let mut run =
                super::agy::Run::prepare(&dir, &relay, &hook_cfg, agy_settings, inject, hooks)
                    .map_err(|e| internal("agy_settings", &e))?;
            if guest.is_none()
                && version.is_some_and(|v| v >= (1, 5, 22))
                && let Ok(usage) = build_launch(
                    &resolved,
                    &["usage".into(), "--json".into()],
                    NpmShimMode::from_config(&config.launcher.npm_shim_mode),
                    &path_env,
                )
            {
                run.usage = Some(Arc::new(super::agy::Usage {
                    request: sb_pty::SpawnRequest {
                        program: usage.program,
                        cmdline: usage.cmdline.into(),
                        cwd: plan.cwd.clone(),
                        env: vars.clone(),
                        size: PtySize { cols: 1, rows: 1 },
                    },
                    gate: Mutex::default(),
                }));
            }
            let resume = (plan.kind == "resume")
                .then(|| (!vendor.session_id.is_empty()).then_some(vendor.session_id.as_str()));
            let prompt_result =
                agy_cache.flag(SelfCheckScope::Agy, agy_version, super::agy::PROMPT_CHECK);
            let fallback =
                resume.is_some() && (vendor.retry_with_fallback || prompt_result == Some(false));
            run.prompt_probe = resume.flatten().is_some()
                && plan.initial_prompt.is_some()
                && flags.prompt
                && !fallback
                && prompt_result.is_none();
            if fallback || !flags.prompt {
                run.pending_prompt.clone_from(&plan.initial_prompt);
            }
            let args = agy_adapter::Plan {
                flags,
                settings: run.settings.as_deref(),
                hooks_dir: run.hooks_dir.as_deref(),
                resume,
                model: vendor.model.as_deref(),
                prompt: (!fallback)
                    .then_some(plan.initial_prompt.as_deref())
                    .flatten(),
                extra: &plan.args,
            }
            .argv();
            agy_runtime = Some(run);
            args
        } else if let (Some(vendor), Some(policy)) = (&plan.vendor, gemini_policy.as_ref()) {
            let relay = self
                .cfg
                .paths
                .bin_version_dir(&self.cfg.version)
                .join("switchbay-hook.exe");
            let supported = version.is_some_and(|v| v >= (0, 55, 0));
            hooks_active_by_design = if guest.is_some() {
                false
            } else if gemini_machine.is_some() {
                supported
            } else {
                policy
                    .write(&dir, &relay, gemini_config.tool_hooks, supported)
                    .map_err(|e| internal("gemini_defaults", &e))?
            };
            let tree = if let Some(name) = vendor.worktree.as_deref() {
                let git = resolve_command("git", &search)?;
                let mode_a_disabled = agent_version.as_ref().is_some_and(|version| {
                    SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
                        SelfCheckScope::Gemini,
                        version,
                        "worktreeFlagRejected",
                    ) == Some(true)
                });
                let mode = if supported
                    && policy.worktree_a
                    && !vendor.retry_with_fallback
                    && !mode_a_disabled
                {
                    gemini_adapter::WorktreeMode::A
                } else {
                    gemini_adapter::WorktreeMode::B
                };
                let tree = super::gemini::Worktree::prepare(&git.path, &plan.cwd, name, mode)?;
                launch_cwd = if mode == gemini_adapter::WorktreeMode::A {
                    tree.root.clone()
                } else {
                    tree.target.clone()
                };
                Some(tree)
            } else {
                None
            };
            let args = gemini_adapter::Plan {
                id: supported.then_some(vendor.session_id.as_str()),
                resume: plan.kind == "resume",
                worktree: tree.as_ref().map(|tree| (tree.name.as_str(), tree.mode)),
                model: vendor.model.as_deref(),
                prompt: plan.initial_prompt.as_deref(),
                extra: &plan.args,
            }
            .argv()
            .map_err(|e| invalid_params("extraArgs", e))?;
            gemini_runtime = Some(super::gemini::Run::new(
                policy,
                hooks_active_by_design,
                tree,
            ));
            args
        } else {
            plan.args.clone()
        };
        let shim_mode = NpmShimMode::from_config(&config.launcher.npm_shim_mode);
        let mut args = args;
        let remote = plan
            .vendor
            .as_ref()
            .filter(|vendor| {
                vendor.agent == AgentId::Codex
                    && app_server
                    && !vendor.retry_with_fallback
                    && plan.detached_codex.is_none()
                    && codex::app_server::eligible(
                        agent_version.as_deref(),
                        codex_config.allow_unpinned_app_server,
                    )
            })
            .and_then(|vendor| {
                let version = agent_version.as_deref().unwrap_or("unknown");
                let socket_key = format!(
                    "unixSocket:{}",
                    sb_pty::winenv::windows_build_number()
                        .as_deref()
                        .unwrap_or("unknown")
                );
                let ws_first =
                    early_cache.flag(SelfCheckScope::Codex, version, &socket_key) == Some(false);
                let request = super::codex_server::StartRequest {
                    paths: &self.cfg.paths,
                    resolved: &resolved,
                    cwd: &launch_cwd,
                    env: &vars,
                    path_env: &path_env,
                    shim_mode,
                    flags: codex::Plan {
                        resume: plan.kind == "resume",
                        thread: Some(&vendor.session_id),
                        worktree: vendor.new_worktree && codex_worktree.is_none(),
                        model: vendor.model.as_deref(),
                        config_profile: vendor.codex_profile.as_deref(),
                        extra: &plan.args,
                        prompt: plan.initial_prompt.as_deref(),
                    },
                    ws_first,
                };
                let handle = tokio::runtime::Handle::try_current().ok()?;
                let started =
                    blocking(|| handle.block_on(super::codex_server::Server::start(request)))?;
                if started.unix_failed {
                    let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                        SelfCheckScope::Codex,
                        version,
                        "SC-X02",
                        &socket_key,
                        Some(false),
                        now_ms(),
                        None,
                        None,
                        Some(&self.store),
                    );
                }
                Some(started)
            });
        let remote = remote.map(|started| {
            args = started.tui;
            started.server.tui_environment(&mut vars);
            Arc::new(super::codex_server::Remote::new(started.server))
        });
        let remote = if let Some(detached) = &plan.detached_codex {
            let vendor = plan
                .vendor
                .as_ref()
                .ok_or_else(|| not_running(session_id))?;
            args = detached
                .remote_argv(
                    &codex::Plan {
                        resume: true,
                        thread: Some(&vendor.session_id),
                        worktree: false,
                        model: None,
                        config_profile: None,
                        extra: &[],
                        prompt: None,
                    },
                    &launch_cwd,
                )
                .ok_or_else(|| invalid_params("sessionId", "cannot reattach Codex"))?;
            detached.server.tui_environment(&mut vars);
            Some(Arc::clone(detached))
        } else {
            remote
        };
        let built = match &guest {
            Some(guest) => {
                let args =
                    guest.command(&args, data_dir, agent_name, &adapter.remove, &plan.profile);
                build_launch(&resolved, &args, shim_mode, &path_env)?
            }
            None => build_launch(&resolved, &args, shim_mode, &path_env)?,
        };
        let mode = launch_mode(&built.kind);
        let registry = if agent == AgentId::Claude && guest.is_none() {
            super::claude::config_dir(&env).map(|p| super::claude::RegistryWatch {
                directory: p.join("sessions"),
                program: built.program.clone(),
                env: Arc::new(vars.clone()),
                fallback: agent_version.as_deref().is_some_and(|version| {
                    SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
                        SelfCheckScope::Claude,
                        version,
                        "sessionsFile",
                    ) == Some(false)
                }),
                file_present: false,
                last_hook: None,
            })
        } else {
            None
        };

        let worktree_discovery = plan
            .vendor
            .as_ref()
            .filter(|vendor| {
                vendor.new_worktree
                    && (agent == AgentId::Claude
                        || (agent == AgentId::Codex
                            && remote.is_none()
                            && codex_worktree.is_none()))
            })
            .and_then(|vendor| vendor.worktree.as_ref())
            .and_then(|name| {
                let trees = blocking(|| {
                    tokio::runtime::Handle::current().block_on(crate::worktree::list(&plan.cwd))
                });
                let root = PathBuf::from(&trees.first()?.path);
                let expected = if agent == AgentId::Claude {
                    crate::worktree::Expected::Claude(
                        root.join(".claude").join("worktrees").join(name),
                    )
                } else {
                    crate::worktree::Expected::Codex(
                        env.get("CODEX_HOME")
                            .map(PathBuf::from)
                            .or_else(|| {
                                env.get("USERPROFILE")
                                    .map(|home| Path::new(home).join(".codex"))
                            })
                            .map(|home| home.join("worktrees")),
                    )
                };
                Some(crate::worktree::Discovery::new(
                    root,
                    name.clone(),
                    trees,
                    expected,
                ))
            });
        if worktree_discovery
            .as_ref()
            .is_some_and(crate::worktree::Discovery::target_exists)
        {
            return Err(invalid_params(
                "worktree.name",
                "The worktree path already exists",
            ));
        }
        let pty = sb_pty::spawn_with_host(
            sb_pty::SpawnRequest {
                program: built.program.clone(),
                cmdline: built.cmdline.clone().into(),
                // `wsl.exe` is told the folder in the distribution with `--cd`.
                cwd: if guest.is_some() {
                    dir.clone()
                } else {
                    launch_cwd.clone()
                },
                env: vars,
                size: PtySize {
                    cols: plan.size.cols,
                    rows: plan.size.rows,
                },
            },
            self.cfg.host,
        )
        .map_err(|e| spawn_error(&e))?;
        let started_at = now_ms();

        let prompt = plan.initial_prompt.as_deref();
        let host_str = pty.host.kind_str();
        let _ = runtime::write_launch_json(
            &dir,
            &LaunchRecord {
                session_id: session_id.to_string(),
                run_id: run_id.clone(),
                program: built.program.to_string_lossy().into_owned(),
                command_line: redact_prompt(&built.cmdline, prompt),
                cwd: launch_cwd.to_string_lossy().into_owned(),
                host: host_str.to_string(),
                launch_mode: enum_str(&mode),
                env_names: env_record.env_names,
                credential_env_stripped: env_record.credential_env_stripped,
                credential_env_kept: env_record.credential_env_kept,
                started_at,
            },
        );

        let (host, host_kind) = match &pty.host {
            ConsoleHost::OpenConsole { .. } => (ConptyHostKind::Openconsole, HostKind::OpenConsole),
            ConsoleHost::Inbox => (ConptyHostKind::Inbox, HostKind::Inbox),
        };
        let host_check = if self.cfg.host.is_openconsole() && host == ConptyHostKind::Openconsole {
            SelfCheckStatus::Pass
        } else {
            SelfCheckStatus::Fallback
        };
        let mut pipeline_cfg = PipelineConfig::new(plan.size.rows, plan.size.cols, host_kind);
        // V-01 / NFR-002: the mirror only needs the rows a snapshot replays (`03 §8.3`); the
        // UI's xterm.js keeps the pane's own scrollback. A vt100 row costs 32 bytes per
        // column, so 10,000 rows of a 100-column pane would be about 32 MB per session.
        pipeline_cfg.scrollback_lines = usize::try_from(config.terminal.scrollback_lines)
            .unwrap_or(10_000)
            .min(usize::from(REPLAY_LINES));
        pipeline_cfg.raw_ring_bytes = config.terminal.raw_ring_bytes;
        pipeline_cfg.theme = match theme(config) {
            TerminalTheme::Dark => Theme::dark(),
            TerminalTheme::Light => Theme::light(),
        };
        pipeline_cfg.title_filter = HostTitleFilter {
            child_image: Some(built.program.to_string_lossy().into_owned()),
            system_cmd: Some(
                sb_pty::shim::system_cmd_exe()
                    .to_string_lossy()
                    .into_owned(),
            ),
            comspec,
        };

        let writer = Arc::new(Mutex::new(pty.writer));
        let input_writer = Arc::clone(&writer);
        let weak = self.weak_self.clone();
        let sid = session_id.to_string();
        let resizer = pty.resizer;
        let terminal = Arc::new(TerminalSession::new(
            sb_vt::VtPipeline::new(pipeline_cfg),
            REPLAY_LINES,
            move |bytes: Bytes| {
                let manager = weak.upgrade();
                if manager
                    .as_ref()
                    .is_some_and(|mgr| mgr.approvals.focus(&sid))
                {
                    return Ok(());
                }
                let output = manager
                    .as_ref()
                    .and_then(|mgr| mgr.translate_input(&sid, &bytes))
                    .unwrap_or(&bytes);
                if output.is_empty() {
                    return Ok(());
                }
                {
                    let mut w = lock(&input_writer);
                    w.write_all(output)
                        .and_then(|()| w.flush())
                        .map_err(|e| e.to_string())?;
                }
                if let Some(mgr) = manager {
                    mgr.on_user_input(&sid);
                }
                Ok(())
            },
            move |size: TermSize| {
                resizer(PtySize {
                    cols: size.cols,
                    rows: size.rows,
                })
                .map_err(|e| e.to_string())
            },
        ));
        self.terminal
            .insert_session(session_id.to_string(), Arc::clone(&terminal));

        let args_json = serde_json::to_string(
            &args
                .iter()
                .map(|a| redact_prompt(a, prompt))
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".to_string());
        let run = RunHandle {
            run_id,
            kind: plan.kind,
            pid: pty.pid,
            program: built.program.to_string_lossy().into_owned(),
            args_json,
            started_at,
            process: Arc::new(pty.process),
            job: Arc::new(pty.job),
            terminal,
            _hooks: hooks,
            next_git_poll: Some(Instant::now()),
            worktree_discovery,
            trust_deadline: policy
                .as_ref()
                .filter(|p| !p.trusted)
                .map(|_| Instant::now() + Duration::from_secs(2)),
            http_arrival,
            startup_retry: policy
                .as_ref()
                .filter(|p| p.injection == claude::Injection::Plugin)
                .map(|_| plan.clone())
                .or_else(|| {
                    gemini_runtime
                        .as_ref()
                        .and_then(|r| r.tree.as_ref())
                        .filter(|tree| tree.mode == gemini_adapter::WorktreeMode::A)
                        .map(|_| plan.clone())
                })
                .or_else(|| {
                    remote.as_ref().map(|_| RunPlan {
                        detached_codex: None,
                        cwd: launch_cwd.clone(),
                        vendor: plan.vendor.clone().map(|vendor| VendorPlan {
                            new_worktree: false,
                            ..vendor
                        }),
                        ..plan.clone()
                    })
                })
                .or_else(|| {
                    agy_runtime
                        .as_ref()
                        .filter(|agy| agy.prompt_probe)
                        .map(|_| plan.clone())
                }),
            registry,
            codex: (agent == AgentId::Codex).then(|| {
                super::codex::Run::new(&env, &self.cfg.paths.cache_dir(), agent_version.as_deref())
            }),
            remote,
            gemini: gemini_runtime,
            agy: agy_runtime,
            cause: Arc::new(Mutex::new(EndCause::Exit)),
            finished: Arc::new(Finished::default()),
        };
        Ok(Started {
            run,
            host,
            launch_mode: mode,
            host_check,
            agent_version,
            hooks_active_by_design,
            codex_worktree,
            hook_events,
            io: RunIo {
                reader: pty.reader,
                writer,
                closer: pty.closer,
            },
        })
    }

    /// Reader (`04 §1.2` step 5) and waiter (step 12) threads of a run.
    #[allow(clippy::too_many_lines)]
    fn spawn_threads(&self, session_id: &str, run: &RunHandle, io: RunIo) {
        let RunIo {
            mut reader,
            writer,
            closer,
        } = io;
        let terminal = Arc::clone(&run.terminal);
        let weak = self.weak_self.clone();
        let sid = session_id.to_string();
        let reader_thread = std::thread::Builder::new()
            .name(format!("sb-session-reader-{sid}"))
            .spawn(move || {
                let mut buf = vec![0_u8; 64 * 1024];
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    let at = now_ms();
                    let events = terminal.ingest(&buf[..n], at);
                    // The responder's replies go to the ConPTY input in stream order, before
                    // the next output chunk is processed (04 §8.1).
                    for ev in &events {
                        if let VtEvent::Query {
                            reply: Some(reply), ..
                        } = &ev.event
                        {
                            let mut w = lock(&writer);
                            let _ = w.write_all(reply).and_then(|()| w.flush());
                        }
                    }
                    if let Some(mgr) = weak.upgrade()
                        && let Ok(entry) = mgr.entry(&sid)
                    {
                        mgr.on_output(&entry, &events, at);
                    }
                }
                terminal.mark_ended();
            })
            .ok();

        let process = Arc::clone(&run.process);
        let job = Arc::clone(&run.job);
        let weak = self.weak_self.clone();
        let sid = session_id.to_string();
        let run_id = run.run_id.clone();
        let early_exit_check = run.startup_retry.as_ref().map(|_| {
            if run.gemini.is_some() {
                (
                    Instant::now() + Duration::from_secs(15),
                    "the --worktree flag is only available when experimental.worktrees",
                )
            } else {
                (
                    Instant::now() + Duration::from_secs(3),
                    "disabled by your organization",
                )
            }
        });
        let codex_identity_failure = run
            .remote
            .as_ref()
            .map(|remote| Arc::clone(&remote.identity_failed));
        let agy_prompt_probe = run.agy.as_ref().is_some_and(|agy| agy.prompt_probe);
        let console = Arc::clone(&run.terminal);
        let executor = tokio::runtime::Handle::current();
        let _ = std::thread::Builder::new()
            .name(format!("sb-session-waiter-{session_id}"))
            .spawn(move || {
                let _ = process.wait(Duration::from_millis(u64::from(u32::MAX)));
                let code = process.process_exit_code().ok().map(exit_code_i32);
                let rejected_marker = early_exit_check
                    .filter(|(deadline, _)| {
                        code.is_some_and(|code| code != 0) && Instant::now() <= *deadline
                    })
                    .map(|(_, marker)| marker);
                let lingering = match job.drain_until_empty(JOB_DRAIN_TIMEOUT) {
                    JobDrainOutcome::Empty => false,
                    JobDrainOutcome::Remaining { active_processes } => {
                        tracing::info!(
                            check = "SC-H05",
                            active_processes,
                            "background processes still running after exit"
                        );
                        true
                    }
                };
                // Output EOF only arrives after ClosePseudoConsole (04 §1.3).
                closer();
                if let Some(t) = reader_thread {
                    let _ = t.join();
                }
                if let Some(mgr) = weak.upgrade() {
                    mgr.capture_codex_id(&sid, &run_id, &console);
                    let agy_retry = agy_prompt_probe
                        && mgr.entry(&sid).is_ok_and(|entry| {
                            let inner = lock(&entry.inner);
                            inner
                                .run
                                .as_ref()
                                .filter(|run| run.run_id == run_id)
                                .and_then(|run| run.agy.as_ref())
                                .is_some_and(|agy| !agy.prompt_working)
                        });
                    let rejected = rejected_marker
                        .is_some_and(|marker| terminal_has(&console, marker))
                        || agy_retry
                        || codex_identity_failure
                            .as_ref()
                            .is_some_and(|failed| failed.load(Ordering::Acquire));
                    let _runtime = executor.enter();
                    mgr.finish_run(&sid, &run_id, code, lingering, rejected);
                    if rejected {
                        mgr.retry_startup(&sid, &run_id);
                    }
                }
            });
    }

    #[allow(clippy::too_many_lines)]
    fn codex_update(
        &self,
        entry: &SessionEntry,
        owner: &Arc<super::codex_server::Remote>,
        update: super::codex_server::Update,
    ) {
        use super::codex_server::Update;
        let at = now_ms();
        let mut inner = lock(&entry.inner);
        let Some(run) = inner.run.as_ref().filter(|run| {
            run.remote
                .as_ref()
                .is_some_and(|remote| Arc::ptr_eq(remote, owner))
        }) else {
            if inner
                .detached_codex
                .as_ref()
                .is_some_and(|remote| Arc::ptr_eq(remote, owner))
            {
                let run_id = inner.summary.current_run_id.as_deref();
                if let Update::Thread(_) = update {
                    let _ = append_timeline_event(
                        &self.store,
                        NewTimelineEvent {
                            session_id: &entry.id,
                            run_id,
                            at,
                            kind: TimelineEventKind::Notification,
                            source: Source::AppServer,
                            summary: "Detached Codex thread updated",
                            data: None,
                        },
                    );
                }
            }
            return;
        };
        let run_id = run.run_id.clone();
        let mut outbox = Vec::new();
        match update {
            Update::IdentityMismatch => {
                if let Some(remote) = &run.remote {
                    remote.server.terminate();
                }
                let _ = run.job.terminate();
            }
            Update::ConnectionLost | Update::SubscribeFailed => {
                self.approvals.codex_unavailable(&run_id);
                inner.summary.capabilities.approvals = ApprovalCapability::Alert;
                let (id, message) = match update {
                    Update::ConnectionLost => {
                        ("SC-X09", "Codex approvals: alert-only (connection lost)")
                    }
                    _ => ("SC-X05", "Codex approvals: alert-only (subscribe failed)"),
                };
                inner
                    .summary
                    .capabilities
                    .self_checks
                    .insert(id.into(), SelfCheckStatus::Fallback);
                outbox.push((
                    "daemon.notice",
                    json!({
                        "level":"warn", "code":id, "message":message, "sessionId":entry.id,
                    }),
                ));
            }
            Update::Quota(limits) => {
                let limit = lock(&self.quota).observe_codex_limits(
                    &self.store,
                    &self.cfg.config.quota,
                    &entry.id,
                    &inner.summary.profile_id,
                    at,
                    limits,
                );
                if let Some(limit) = limit {
                    outbox.extend(self.handoff_limit_offer(&inner.summary, limit.resets_at));
                }
            }
            Update::Tokens(params) => {
                if inner
                    .summary
                    .agent_session_id
                    .as_deref()
                    .is_some_and(|thread| params["threadId"].as_str() == Some(thread))
                    && let Some(tokens) = codex::quota::tokens(&params, &entry.id)
                {
                    lock(&self.quota).observe_codex_tokens(
                        &self.store,
                        &inner.summary.profile_id,
                        at,
                        tokens,
                    );
                }
            }
            Update::Subscribed => {
                if self.codex_approval_available(&inner) {
                    inner.summary.capabilities.approvals = ApprovalCapability::Answer;
                    inner
                        .summary
                        .capabilities
                        .self_checks
                        .insert("SC-X05".into(), SelfCheckStatus::Pass);
                    inner
                        .summary
                        .capabilities
                        .self_checks
                        .insert("SC-X09".into(), SelfCheckStatus::Pass);
                }
            }
            Update::Approval(offer) => {
                if self.codex_approval_available(&inner)
                    && inner.summary.capabilities.approvals == ApprovalCapability::Answer
                {
                    let lock = self.approvals.codex(
                        &entry.id,
                        &run_id,
                        offer,
                        Duration::from_secs(self.cfg.config.approvals.timeout_s),
                    );
                    if let Some(lock) = lock {
                        inner.deferred_alert = None;
                        self.approvals.clear_alert(&run_id);
                        outbox.extend(self.claim(
                            &mut inner,
                            &ClaimInput {
                                source: Source::AppServer,
                                state: StateName::NeedsYou,
                                needs_you_kind: Some(NeedsYouKind::Permission),
                                error_kind: None,
                                detail: None,
                                lock: Some(lock),
                                exit_code: None,
                            },
                            at,
                        ));
                    }
                } else {
                    offer.withdraw();
                }
            }
            Update::Alert { kind } => {
                // VT-16b: Codex 0.177 sends a permissions request next to each answerable one;
                // hold it back so the answerable card stands alone.
                inner.deferred_alert = Some(DeferredAlert {
                    kind,
                    source: Source::AppServer,
                    detail: None,
                    due: Instant::now() + CODEX_ALERT_GRACE,
                });
            }
            Update::Resolved { thread, id } => {
                self.approvals.codex_resolved(&run_id, &thread, id);
            }
            Update::ApprovalRoutingFailed => {
                self.approvals.codex_unavailable(&run_id);
                inner.summary.capabilities.approvals = ApprovalCapability::Alert;
                inner
                    .summary
                    .capabilities
                    .self_checks
                    .insert("SC-X06".into(), SelfCheckStatus::Fallback);
                if let Some(version) = &inner.summary.agent_version {
                    let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                        SelfCheckScope::Codex,
                        version,
                        "SC-X06",
                        "approvalRouting",
                        Some(false),
                        at,
                        Some(&entry.id),
                        Some(&run_id),
                        Some(&self.store),
                    );
                }
                outbox.push(("daemon.notice", json!({
                    "level":"warn", "code":"SC-X06",
                    "message":"Codex approvals: alert-only (routing check failed)", "sessionId":entry.id,
                })));
            }
            Update::ApprovalWritten { thread, id } => {
                self.approvals.codex_written(&run_id, &thread, id);
            }
            Update::ApprovalUnconfirmed { thread, id } => {
                self.approvals.codex_unconfirmed(&run_id, &thread, id);
                inner
                    .summary
                    .capabilities
                    .self_checks
                    .insert("SC-X07".into(), SelfCheckStatus::Fallback);
                outbox.push((
                    "daemon.notice",
                    json!({
                        "level":"warn", "code":"SC-X07",
                        "message":"Codex approval sent – unconfirmed", "sessionId":entry.id,
                    }),
                ));
            }
            Update::DialogStillOpen => {
                if inner.summary.state.needs_you_kind == Some(NeedsYouKind::Permission)
                    || inner
                        .run
                        .as_ref()
                        .and_then(|run| run.codex.as_ref())
                        .is_some_and(|codex| codex.permission_overlay)
                {
                    tracing::info!(
                        event = "tui_dialog_not_dismissed",
                        session_id = entry.id,
                        "Codex pane still shows a prompt"
                    );
                    outbox.push(("daemon.notice", json!({
                        "level":"warn", "code":"SC-X08",
                        "message":"Codex still shows a prompt in the pane — press Esc there", "sessionId":entry.id,
                    })));
                }
            }
            Update::Thread(event) => {
                inner.summary.agent_session_id = Some(event.thread);
                if let Some(message) = event.last_message {
                    inner.last_message = Some((message, at));
                }
                if let Some(cwd) = event
                    .cwd
                    .filter(|cwd| Path::new(cwd).is_absolute() && !cwd.contains('\0'))
                {
                    inner.summary.cwd = cwd;
                }
                if let Some(claim) = event.claim {
                    outbox.extend(self.claim(&mut inner, &claim, at));
                }
                self.persist_session(&inner);
            }
        }
        outbox.extend(self.apply_approval_updates(&mut inner, at));
        outbox.push(("session.updated", json!({ "session": inner.summary })));
        drop(inner);
        self.broadcast(outbox);
    }

    fn codex_approval_available(&self, inner: &SessionInner) -> bool {
        inner.summary.agent_version.as_ref().is_some_and(|version| {
            SelfCheckCache::load(&self.cfg.paths.cache_dir()).flag(
                SelfCheckScope::Codex,
                version,
                "approvalRouting",
            ) != Some(false)
        })
    }

    fn capture_codex_id(&self, sid: &str, run_id: &str, terminal: &TerminalSession) {
        let Ok(entry) = self.entry(sid) else { return };
        let (home, cwd, launched) = {
            let inner = lock(&entry.inner);
            let Some(run) = inner.run.as_ref().filter(|run| run.run_id == run_id) else {
                return;
            };
            if run.remote.is_some() {
                return;
            }
            let Some(codex) = &run.codex else { return };
            (
                codex.home.clone(),
                inner.summary.cwd.clone(),
                run.started_at,
            )
        };
        let banner = terminal.with_pipeline(|pipeline| {
            let ring = pipeline.ring();
            let start = ring.end_seq().saturating_sub(8192).max(ring.start_seq());
            ring.read_from(start)
                .ok()
                .and_then(|tail| codex::exit_id(&tail))
        });
        // Codex records the folder as it sees it.
        let cwd = Place::of(Path::new(&cwd)).map_or(cwd, |place| place.path);
        let id = super::codex::native_id(home.as_deref(), &cwd, launched, banner, now_ms());
        if let Some(id) = id {
            let mut inner = lock(&entry.inner);
            if inner.run.as_ref().is_some_and(|run| run.run_id == run_id) {
                inner.summary.agent_session_id = Some(id);
            }
        }
    }

    /// Installs a started run in its entry and announces it.
    #[allow(clippy::too_many_lines)]
    fn attach_run(
        &self,
        entry: &Arc<SessionEntry>,
        mut started: Started,
        created: bool,
    ) -> SessionSummary {
        let at = now_ms();
        let mut outbox = Vec::new();
        let label = started.launch_mode_label();
        let hook_run_id = started.run.run_id.clone();
        self.cfg.live_counter.fetch_add(1, Ordering::SeqCst);
        let summary = {
            let mut inner = lock(&entry.inner);
            let run = started.run;
            inner.summary.current_run_id = Some(run.run_id.clone());
            inner.summary.pid = Some(run.pid);
            inner.summary.live = true;
            inner.summary.exit = None;
            inner.startup_retry = None;
            inner.summary.last_activity_at = at;
            inner.summary.state = starting_state(at);
            if run.trust_deadline.is_some() {
                inner.summary.state.detail = Some("Waiting for folder trust in pane".into());
            }
            inner.last_output_at = None;
            inner.last_heuristic = None;
            inner.ctrl_break_unavailable = false;
            let prompt_patterns = inner
                .preset
                .as_ref()
                .map(|p| p.prompt_patterns.clone())
                .or_else(|| {
                    (run.codex.is_some() || run.gemini.is_some() || run.agy.is_some())
                        .then(Vec::new)
                });
            if run.agy.is_some() && inner.summary.agent_session_id.is_none() && run.kind == "resume"
            {
                outbox.push(("daemon.notice", json!({
                    "level":"warn", "code":"agy_resume_latest",
                    "message":"may resume a different conversation in this folder", "sessionId":entry.id,
                })));
            }
            if let Some(gemini) = &run.gemini {
                for &(code, message) in &gemini.notices {
                    outbox.push((
                        "daemon.notice",
                        json!({
                            "level":"info", "code":code, "message":message, "sessionId":entry.id,
                        }),
                    ));
                }
            }
            inner.heuristic = prompt_patterns.and_then(|prompt_patterns| {
                HeuristicEvaluator::new(HeuristicConfig {
                    working_ttl_ms: i64::try_from(self.cfg.config.state.heuristic_working_ttl_ms)
                        .unwrap_or(1500),
                    quiet_ms: i64::try_from(self.cfg.config.state.heuristic_quiet_ms)
                        .unwrap_or(3000),
                    prompt_patterns,
                })
                .ok()
            });
            if let Some(job) = inner.lingering_job.take() {
                let _ = job.terminate();
            }
            inner.engine_active = true;
            inner.transitions_seen = inner.engine.transitions().len();
            self.persist_session(&inner);
            self.persist_run(&inner, &run, None);
            let run_id = run.run_id.clone();
            let _ = inner.engine.apply(StateEvent::RunStarted { at });
            inner.transitions_seen = inner.engine.transitions().len();
            self.timeline(
                &entry.id,
                Some(&run_id),
                TimelineEventKind::SessionStart,
                &format!("Run started ({label})"),
            );
            let summary = inner.summary.clone();
            self.spawn_threads(&entry.id, &run, started.io);
            if let Some(remote) = &run.remote {
                let manager = self.weak_self.clone();
                let entry = Arc::downgrade(entry);
                let owner = Arc::downgrade(remote);
                let version = self.cfg.version.clone();
                remote.drive(version, move |update| {
                    if let (Some(manager), Some(entry), Some(owner)) =
                        (manager.upgrade(), entry.upgrade(), owner.upgrade())
                    {
                        manager.codex_update(&entry, &owner, update);
                    }
                });
            }
            inner.run = Some(run);
            outbox.push((
                if created {
                    "session.created"
                } else {
                    "session.updated"
                },
                json!({ "session": summary }),
            ));
            summary
        };
        self.broadcast(outbox);
        self.watch_claude_registry(entry, &hook_run_id);
        let manager = self.weak_self.clone();
        let entry = Arc::downgrade(entry);
        tokio::spawn(async move {
            while let Some(event) = started.hook_events.recv().await {
                let (Some(manager), Some(entry)) = (manager.upgrade(), entry.upgrade()) else {
                    break;
                };
                manager.dispatch_hook(&entry, &hook_run_id, event);
            }
        });
        summary
    }

    fn retry_startup(&self, session_id: &str, finished_run: &str) {
        let _launch = self
            .session_start_gate
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let Ok(entry) = self.entry(session_id) else {
            return;
        };
        let _start = lock(&entry.start_lock);
        if self.shutting_down.load(Ordering::Acquire) || self.entry(session_id).is_err() {
            return;
        }
        let (mut plan, version) = {
            let mut inner = lock(&entry.inner);
            if inner.run.is_some() || inner.summary.current_run_id.as_deref() != Some(finished_run)
            {
                return;
            }
            let Some(plan) = inner.startup_retry.take() else {
                return;
            };
            (plan, inner.summary.agent_version.clone())
        };
        let Some(vendor) = &mut plan.vendor else {
            return;
        };
        vendor.retry_with_fallback = true;
        let agent = vendor.agent;
        let (scope, check, flag, flag_value) = if agent == AgentId::Codex {
            (
                SelfCheckScope::Codex,
                "SC-X04",
                "identityMatched".to_owned(),
                false,
            )
        } else if agent == AgentId::Agy {
            (
                SelfCheckScope::Agy,
                "SC-A06",
                super::agy::PROMPT_CHECK.to_owned(),
                false,
            )
        } else if agent == AgentId::Gemini {
            (
                SelfCheckScope::Gemini,
                "SC-G05",
                "worktreeFlagRejected".to_owned(),
                true,
            )
        } else {
            (
                SelfCheckScope::Claude,
                "SC-C03",
                sideload_key(&plan.profile.profile_id),
                true,
            )
        };
        if let Some(version) = &version {
            let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                scope,
                version,
                check,
                &flag,
                Some(flag_value),
                now_ms(),
                Some(session_id),
                Some(finished_run),
                Some(&self.store),
            );
        }
        if let Ok(started) = self.start_run(session_id, &plan) {
            {
                let mut inner = lock(&entry.inner);
                inner.summary.capabilities = run_capabilities(agent, None, &started);
                if let Some(tree) = started.run.gemini.as_ref().and_then(|g| g.tree.as_ref()) {
                    inner.summary.worktree = Some(tree.info());
                    inner.summary.cwd = tree.target.to_string_lossy().into_owned();
                    inner.summary.repo_root = Some(tree.root.to_string_lossy().into_owned());
                }
                inner
                    .summary
                    .capabilities
                    .self_checks
                    .insert(check.into(), SelfCheckStatus::Fallback);
            }
            self.attach_run(&entry, started, false);
        }
    }

    /// Exit bookkeeping (waiter thread): state, run row, `session.exited`.
    #[allow(clippy::too_many_lines)]
    fn finish_run(
        &self,
        session_id: &str,
        run_id: &str,
        code: Option<i32>,
        lingering: bool,
        retryable_exit: bool,
    ) {
        let Ok(entry) = self.entry(session_id) else {
            return;
        };
        let at = now_ms();
        let mut outbox = Vec::new();
        let (finished, detached, profile_id) = {
            let mut inner = lock(&entry.inner);
            let Some(run) = inner.run.take_if(|r| r.run_id == run_id) else {
                return;
            };
            self.approvals.end_run(run_id);
            outbox.extend(self.apply_approval_updates(&mut inner, at));
            let cause = *lock(&run.cause);
            let (reason, end_reason) = match cause {
                EndCause::Exit => (SessionExitReason::Exited, "exit"),
                EndCause::Stopped => (SessionExitReason::Exited, "stopped"),
                EndCause::Killed => (SessionExitReason::Killed, "killed"),
                EndCause::DaemonExit => (SessionExitReason::Killed, "daemon_exit"),
            };
            // Put the run back while the state engine records the exit under its run id.
            inner.run = Some(run);
            outbox.extend(self.apply_state(
                &mut inner,
                StateEvent::Exited {
                    at,
                    code: code.unwrap_or(-1),
                },
                None,
                at,
            ));
            let Some(mut run) = inner.run.take() else {
                return;
            };
            if inner.summary.agent == AgentId::Claude {
                self.profile_login_check(&mut inner.summary, &run.run_id, at);
            }
            if retryable_exit && matches!(cause, EndCause::Exit) {
                inner.startup_retry = run.startup_retry.take();
            }
            if let Some(agy) = &run.agy {
                if inner.summary.agent_session_id.is_none() {
                    let captured = run.terminal.with_pipeline(|pipeline| {
                        let screen = pipeline.screen();
                        let cols = screen.size().1.get();
                        let rows: Vec<_> = screen.rows(0, cols).collect();
                        super::agy::conversation_from_screen(&rows[rows.len().saturating_sub(10)..])
                    });
                    inner.summary.agent_session_id = captured;
                }
                if agy.settings.is_some() && !agy.footprint_ok() {
                    if let Some(version) = &inner.summary.agent_version {
                        let _ = SelfCheckCache::load(&self.cfg.paths.cache_dir()).record_flag(
                            SelfCheckScope::Agy,
                            version,
                            "SC-A04",
                            super::agy::FOOTPRINT_CHECK,
                            Some(false),
                            at,
                            Some(session_id),
                            Some(run_id),
                            Some(&self.store),
                        );
                    }
                    outbox.push(("daemon.notice", json!({
                        "level":"error", "code":"agy_footprint_failure",
                        "message":"agy injection: off (footprint failure)", "sessionId":session_id,
                    })));
                }
            }
            let detached = !retryable_exit
                && matches!(cause, EndCause::Exit)
                && run.remote.as_ref().is_some_and(|remote| remote.running());
            if let Some(remote) = run.remote.take() {
                if detached {
                    inner.detached_codex = Some(remote);
                } else if matches!(cause, EndCause::Exit) && !retryable_exit {
                    if let Some(thread) = inner.summary.agent_session_id.clone() {
                        remote.schedule_unsubscribe(thread);
                    }
                    tokio::runtime::Handle::try_current()
                        .map(|runtime| {
                            runtime.spawn(async move {
                                tokio::time::sleep(Duration::from_secs(5)).await;
                                drop(remote);
                            })
                        })
                        .ok();
                }
            }
            // VT-16: a CLI that fails at start shows why, not just `Exited`.
            let early = (matches!(cause, EndCause::Exit)
                && !retryable_exit
                && !detached
                && at - run.started_at < EARLY_EXIT_MS)
                .then(|| last_screen_line(&run.terminal))
                .flatten()
                .map(|line| format!("Exited at start: {line}"));
            if let Some(note) = &early {
                self.timeline(session_id, Some(run_id), TimelineEventKind::Note, note);
            }
            let exit = SessionExitInfo {
                code,
                reason,
                at,
                detail: if detached {
                    Some("Detached – running".into())
                } else {
                    early
                },
            };
            inner.summary.live = false;
            inner.summary.exit = Some(exit.clone());
            inner.summary.last_activity_at = at;
            if lingering {
                inner.lingering_job = Some(Arc::clone(&run.job));
                inner
                    .summary
                    .capabilities
                    .self_checks
                    .insert("SC-H05".to_string(), SelfCheckStatus::Fallback);
            }
            self.persist_run(&inner, &run, Some((at, code, end_reason)));
            self.persist_session(&inner);
            self.timeline(
                session_id,
                Some(run_id),
                TimelineEventKind::SessionEnd,
                &format!(
                    "Run ended ({end_reason}, exit code {})",
                    code.map_or_else(|| "unknown".to_string(), |c| c.to_string())
                ),
            );
            outbox.push((
                "session.exited",
                json!({
                    "sessionId": session_id,
                    "runId": run_id,
                    "exit": exit,
                    "resumable": inner.summary.resumable,
                }),
            ));
            (
                Arc::clone(&run.finished),
                detached,
                inner.summary.profile_id.clone(),
            )
        };
        if !detached {
            self.cfg.live_counter.fetch_sub(1, Ordering::SeqCst);
        }
        runtime::mark_ended(&self.cfg.paths.sessions_run_dir(), session_id, at);
        self.broadcast(outbox);
        finished.set(code);
        self.footprint_after_run(&profile_id, run_id);
    }

    // ---------------------------------------------------------------- live run control

    fn live_run<R>(
        &self,
        session_id: &str,
        f: impl FnOnce(&mut SessionInner) -> Result<R, JsonRpcError>,
    ) -> Result<R, JsonRpcError> {
        let entry = self.entry(session_id)?;
        let mut inner = lock(&entry.inner);
        if inner.run.is_none() {
            return Err(not_running(session_id));
        }
        f(&mut inner)
    }

    fn write_input(&self, session_id: &str, bytes: &[u8]) -> Result<(), JsonRpcError> {
        let terminal = self.live_run(session_id, |inner| {
            Ok(inner.run.as_ref().map(|r| Arc::clone(&r.terminal)))
        })?;
        let terminal = terminal.ok_or_else(|| not_running(session_id))?;
        terminal
            .write_input(Bytes::copy_from_slice(bytes))
            .map_err(|e| {
                rpc_err(
                    RpcErrorKind::InternalError,
                    format!("input could not be written: {e}"),
                    json!({}),
                )
            })
    }

    /// `session.interrupt` (`03 §6.9`, `04 §6`).
    ///
    /// # Errors
    /// `-32010`, `-32011`; `-32099` when `switchbay-ctrl.exe` failed (`SC-H06`).
    pub fn interrupt(&self, p: &SessionInterruptParams) -> Result<(), JsonRpcError> {
        match p.kind {
            InterruptKind::CtrlC => self.write_input(&p.session_id, b"\x03"),
            InterruptKind::CtrlBreak => self.ctrl_break(&p.session_id),
        }
    }

    fn ctrl_break(&self, session_id: &str) -> Result<(), JsonRpcError> {
        let (pid, unavailable) = self.live_run(session_id, |inner| {
            Ok((
                inner.run.as_ref().map_or(0, |r| r.pid),
                inner.ctrl_break_unavailable,
            ))
        })?;
        let undeliverable = |extra: Value| {
            rpc_err(
                RpcErrorKind::Unavailable,
                "Ctrl+Break could not be delivered",
                extra,
            )
        };
        if unavailable {
            return Err(undeliverable(
                json!({ "reason": "ctrl_break_unavailable_for_run" }),
            ));
        }
        let outcome = blocking(|| run_ctrl_helper(&self.cfg.ctrl_exe, pid, "break"));
        match outcome {
            Ok(0) => Ok(()),
            other => {
                let helper = match other {
                    Ok(code) => json!(code),
                    Err(e) => json!(e),
                };
                tracing::warn!(check = "SC-H06", %helper, "Ctrl+Break could not be delivered");
                let outbox = self.entry(session_id).map_or_else(
                    |_| Vec::new(),
                    |entry| {
                        let mut inner = lock(&entry.inner);
                        inner.ctrl_break_unavailable = true;
                        inner
                            .summary
                            .capabilities
                            .self_checks
                            .insert("SC-H06".to_string(), SelfCheckStatus::Fallback);
                        vec![(
                            "session.updated",
                            json!({ "session": inner.summary.clone() }),
                        )]
                    },
                );
                self.broadcast(outbox);
                Err(undeliverable(
                    json!({ "reason": "ctrl_helper_failed", "helper": helper }),
                ))
            }
        }
    }

    fn run_control(&self, session_id: &str) -> Result<RunControl, JsonRpcError> {
        self.live_run(session_id, |inner| {
            let run = inner.run.as_ref().ok_or_else(|| not_running(session_id))?;
            Ok(RunControl {
                process: Arc::clone(&run.process),
                job: Arc::clone(&run.job),
                cause: Arc::clone(&run.cause),
                finished: Arc::clone(&run.finished),
            })
        })
    }

    /// `session.stop` (`03 §6.9`): Ctrl+C twice 500 ms apart, wait `graceMs`, then kill.
    ///
    /// # Errors
    /// `-32010`, `-32011`.
    pub fn stop(&self, p: &SessionStopParams) -> Result<SessionStopResult, JsonRpcError> {
        if let Some(remote) = self.take_detached(&p.session_id) {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                blocking(|| runtime.block_on(remote.stop()));
            } else {
                remote.server.terminate();
            }
            return Ok(SessionStopResult {
                exit_code: None,
                killed: true,
            });
        }
        let RunControl {
            process,
            job,
            cause,
            finished,
        } = self.run_control(&p.session_id)?;
        let grace = Duration::from_millis(p.grace_ms.unwrap_or(DEFAULT_GRACE_MS).min(MAX_GRACE_MS));
        *lock(&cause) = EndCause::Stopped;
        let _ = self.write_input(&p.session_id, b"\x03");
        let exited = blocking(|| {
            if process.wait(STOP_CTRL_C_GAP).unwrap_or(false) {
                return true;
            }
            let _ = self.write_input(&p.session_id, b"\x03");
            process.wait(grace).unwrap_or(false)
        });
        let killed = if exited {
            false
        } else {
            *lock(&cause) = EndCause::Killed;
            let _ = job.terminate();
            true
        };
        let code = blocking(|| finished.wait(EXIT_WAIT)).and_then(|e| e.code);
        Ok(SessionStopResult {
            exit_code: code,
            killed,
        })
    }

    /// `session.kill` (`03 §6.9`): `TerminateJobObject(job, 1)`.
    ///
    /// # Errors
    /// `-32010`, `-32011`.
    pub fn kill(&self, session_id: &str) -> Result<(), JsonRpcError> {
        if let Some(remote) = self.take_detached(session_id) {
            remote.server.terminate();
            return Ok(());
        }
        let RunControl { job, cause, .. } = self.run_control(session_id)?;
        *lock(&cause) = EndCause::Killed;
        job.terminate().map_err(|e| {
            rpc_err(
                RpcErrorKind::InternalError,
                format!("TerminateJobObject failed: {e}"),
                json!({}),
            )
        })
    }

    fn take_detached(&self, session_id: &str) -> Option<Arc<super::codex_server::Remote>> {
        let entry = self.entry(session_id).ok()?;
        let mut inner = lock(&entry.inner);
        let remote = inner.detached_codex.take()?;
        self.cfg.live_counter.fetch_sub(1, Ordering::SeqCst);
        if let Some(exit) = &mut inner.summary.exit {
            exit.detail = None;
        }
        self.persist_session(&inner);
        let outbox = vec![("session.updated", json!({"session":inner.summary}))];
        drop(inner);
        self.broadcast(outbox);
        Some(remote)
    }

    /// Kills every live run (daemon shutdown) and waits for their exit bookkeeping.
    pub fn kill_all(&self, daemon_exit: bool) -> Vec<String> {
        if daemon_exit {
            self.shutting_down.store(true, Ordering::Release);
        }
        let entries: Vec<_> = lock(&self.sessions).values().cloned().collect();
        let mut waits = Vec::new();
        let mut detached = Vec::new();
        for entry in entries {
            let _start = lock(&entry.start_lock);
            if let Some(remote) = self.take_detached(&entry.id) {
                remote.server.terminate();
                detached.push(entry.id.clone());
            }
            let mut inner = lock(&entry.inner);
            if let Some(job) = inner.lingering_job.take() {
                let _ = job.terminate();
            }
            if let Some(run) = &inner.run {
                *lock(&run.cause) = if daemon_exit {
                    EndCause::DaemonExit
                } else {
                    EndCause::Killed
                };
                let _ = run.job.terminate();
                waits.push((entry.id.clone(), Arc::clone(&run.finished)));
            }
        }
        let deadline = Instant::now() + EXIT_WAIT;
        blocking(|| {
            for (_, finished) in &waits {
                let _ = finished.wait(deadline.saturating_duration_since(Instant::now()));
            }
        });
        detached.extend(waits.into_iter().map(|(id, _)| id));
        detached
    }

    /// Refuses an ordinary shutdown while sessions are live, including launches in progress.
    pub(crate) fn begin_shutdown(&self, force: bool) -> Result<(), JsonRpcError> {
        let _starts = self
            .session_start_gate
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let count = self.cfg.live_counter.load(Ordering::SeqCst);
        if !force && count > 0 {
            return Err(rpc_err(
                RpcErrorKind::SessionsLive,
                format!("{count} sessions are live"),
                json!({ "kind": RpcErrorKind::SessionsLive, "sessionIds": self.live_session_ids() }),
            ));
        }
        self.shutting_down.store(true, Ordering::Release);
        Ok(())
    }

    /// Session IDs with a live run.
    #[must_use]
    pub fn live_session_ids(&self) -> Vec<String> {
        lock(&self.sessions)
            .values()
            .filter(|e| {
                let inner = lock(&e.inner);
                inner.run.is_some() || inner.detached_codex.is_some()
            })
            .map(|e| e.id.clone())
            .collect()
    }

    /// `session.sendText` (`03 §6.11`): bracketed paste, then `\r` when `submit`.
    ///
    /// # Errors
    /// `-32010`, `-32011`, `-32602`, `-32099` for `via: app_server`.
    pub fn send_text(
        &self,
        p: &SessionSendTextParams,
    ) -> Result<SessionSendTextResult, JsonRpcError> {
        if p.text.chars().count() > MAX_SEND_TEXT_CHARS {
            return Err(invalid_params(
                "text",
                "text is longer than 8000 characters",
            ));
        }
        if p.via == Some(SendTextVia::AppServer) {
            let (remote, thread) = self.live_run(&p.session_id, |inner| {
                Ok((
                    inner.run.as_ref().and_then(|run| run.remote.clone()),
                    inner.summary.agent_session_id.clone(),
                ))
            })?;
            if let (Some(remote), Some(thread)) = (remote, thread)
                && p.submit
                && blocking(|| {
                    tokio::runtime::Handle::current()
                        .block_on(remote.start_turn(thread, p.text.clone()))
                })
            {
                return Ok(SessionSendTextResult {
                    via: SendTextVia::AppServer,
                });
            }
            return Err(rpc_err(
                RpcErrorKind::Unavailable,
                "this session has no app-server connection",
                json!({ "reason": "app_server_unavailable" }),
            ));
        }
        let (paste, enter) = paste_writes(&p.text, p.submit);
        self.write_input(&p.session_id, &paste)?;
        if let Some(enter) = enter {
            // VT-16b: Codex 0.177 and Gemini 0.73 treat an Enter that arrives with the paste
            // as part of it, so the text sat in the input box. Send Enter on its own, later.
            blocking(|| std::thread::sleep(SUBMIT_AFTER_PASTE));
            self.write_input(&p.session_id, &enter)?;
        }
        Ok(SessionSendTextResult {
            via: SendTextVia::Pty,
        })
    }

    // ---------------------------------------------------------------- fleet operations

    /// `session.list` (`03 §6.8`).
    #[must_use]
    pub fn list(&self, p: &SessionListParams) -> Vec<SessionSummary> {
        let filter = p.filter.clone().unwrap_or_default();
        self.summaries()
            .into_iter()
            .filter(|s| filter.live.is_none_or(|live| s.live == live))
            .filter(|s| filter.agent.is_none_or(|a| s.agent == a))
            .filter(|s| {
                filter
                    .profile_id
                    .as_ref()
                    .is_none_or(|p| &s.profile_id == p)
            })
            .filter(|s| {
                filter.resumable_after_loss.is_none_or(|want| {
                    let lost = !s.live
                        && s.resumable
                        && s.exit.as_ref().is_some_and(|e| {
                            matches!(
                                e.reason,
                                SessionExitReason::DaemonLost | SessionExitReason::OsShutdown
                            )
                        });
                    lost == want
                })
            })
            .collect()
    }

    /// `session.get` (`03 §6.8`): the summary plus the last 20 claims.
    ///
    /// # Errors
    /// `-32010`.
    pub fn get(&self, session_id: &str) -> Result<SessionGetResult, JsonRpcError> {
        let entry = self.entry(session_id)?;
        let session = lock(&entry.inner).summary.clone();
        self.flush_store();
        let state_history = get_state_history(&self.store, session_id, 20).unwrap_or_default();
        Ok(SessionGetResult {
            session,
            state_history,
        })
    }

    /// `session.rename` (`03 §6.10`).
    ///
    /// # Errors
    /// `-32010`, `-32602` for an empty or over-long name.
    pub fn rename(&self, p: &SessionRenameParams) -> Result<SessionSummary, JsonRpcError> {
        let name = p.name.trim();
        if name.is_empty() || name.chars().count() > 200 {
            return Err(invalid_params("name", "name must be 1 to 200 characters"));
        }
        let entry = self.entry(&p.session_id)?;
        let summary = {
            let mut inner = lock(&entry.inner);
            inner.summary.name = name.to_string();
            self.persist_session(&inner);
            inner.summary.clone()
        };
        self.broadcast(vec![("session.updated", json!({ "session": summary }))]);
        Ok(summary)
    }

    /// `session.markSeen` (`03 §6.10`): Done → Idle; Error stays Error with `seen = true`.
    ///
    /// # Errors
    /// `-32010`.
    pub fn mark_seen(&self, session_id: &str) -> Result<StateInfo, JsonRpcError> {
        let entry = self.entry(session_id)?;
        let at = now_ms();
        let (state, outbox) = {
            let mut inner = lock(&entry.inner);
            let outbox = if inner.engine_active {
                self.apply_state(&mut inner, StateEvent::MarkSeen { at }, None, at)
            } else {
                let prev = inner.summary.state.clone();
                inner.summary.state.seen = true;
                if prev == inner.summary.state {
                    Vec::new()
                } else {
                    self.persist_session(&inner);
                    let state = inner.summary.state.clone();
                    vec![(
                        "session.stateChanged",
                        json!({
                            "sessionId": session_id,
                            "state": state,
                            "previous": prev,
                            "claim": StateClaimRecord {
                                state: state.state,
                                needs_you_kind: state.needs_you_kind,
                                source: Source::User,
                                at,
                                accepted: true,
                                detail: None,
                            },
                        }),
                    )]
                }
            };
            (inner.summary.state.clone(), outbox)
        };
        self.broadcast(outbox);
        Ok(state)
    }

    /// `session.remove` (`03 §6.10`).
    ///
    /// # Errors
    /// `-32010`; `-32011` when live and `killIfLive` is not true.
    pub fn remove(&self, p: &SessionRemoveParams) -> Result<(), JsonRpcError> {
        let entry = self.entry(&p.session_id)?;
        let _start = lock(&entry.start_lock);
        let detached = lock(&entry.inner).detached_codex.is_some();
        if detached {
            if p.kill_if_live != Some(true) {
                return Err(rpc_err(
                    RpcErrorKind::SessionNotRunning,
                    "the Codex server is running; pass killIfLive to remove it",
                    json!({"sessionId":p.session_id}),
                ));
            }
            if let Some(remote) = self.take_detached(&p.session_id) {
                remote.server.terminate();
            }
        }
        let live = {
            let inner = lock(&entry.inner);
            inner.run.as_ref().map(|r| {
                (
                    Arc::clone(&r.cause),
                    Arc::clone(&r.job),
                    Arc::clone(&r.finished),
                )
            })
        };
        if let Some((cause, job, finished)) = live {
            if p.kill_if_live != Some(true) {
                return Err(rpc_err(
                    RpcErrorKind::SessionNotRunning,
                    "the session is live; pass killIfLive to remove it",
                    json!({ "sessionId": p.session_id }),
                ));
            }
            *lock(&cause) = EndCause::Killed;
            let _ = job.terminate();
            blocking(|| finished.wait(EXIT_WAIT));
        }
        if let Some(job) = lock(&entry.inner).lingering_job.take() {
            let _ = job.terminate();
        }
        lock(&self.sessions).remove(&p.session_id);
        let at = now_ms();
        let _ = self.store.writer().try_send(WriteOp::RemoveSession {
            session_id: p.session_id.clone(),
            at,
            purge: p.purge == Some(true),
        });
        self.terminal.remove_session(&p.session_id);
        runtime::mark_ended(&self.cfg.paths.sessions_run_dir(), &p.session_id, at);
        self.broadcast(vec![(
            "session.removed",
            json!({ "sessionId": p.session_id }),
        )]);
        Ok(())
    }

    /// `profile.authStatus` (`11 §4.4`): each agent's own read-only status command, run with the
    /// profile's environment. Only the state and a coarse method leave this function.
    fn handle_auth_status(&self, params: Value) -> Result<Value, JsonRpcError> {
        let p: sb_protocol::ProfileAuthStatusParams = parse(params)?;
        let profile = self.load_profile(p.profile_id.as_deref())?;
        let cwd = user_base_environment()
            .ok()
            .and_then(|base| {
                base.iter()
                    .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("USERPROFILE"))
                    .map(|(_, v)| PathBuf::from(v))
            })
            .unwrap_or_else(std::env::temp_dir);
        let statuses = [
            AgentId::Claude,
            AgentId::Codex,
            AgentId::Gemini,
            AgentId::Agy,
        ]
        .into_iter()
        .map(|agent| self.auth_status_for(agent, &profile, &cwd))
        .collect();
        to_value(&sb_protocol::ProfileAuthStatusResult {
            profile_id: profile.profile_id.clone(),
            statuses,
        })
    }

    fn auth_status_for(
        &self,
        agent: AgentId,
        profile: &ProfileEnv,
        cwd: &Path,
    ) -> sb_protocol::AuthStatus {
        use sb_protocol::AuthState;
        let unknown = |note: String| sb_protocol::AuthStatus {
            agent,
            state: AuthState::Unknown,
            method: None,
            note: Some(note),
        };
        let Some(command) = sb_adapters::auth::command(agent) else {
            return unknown(sb_adapters::auth::no_command_note(agent).to_owned());
        };
        if agent == AgentId::Agy && !profile.is_default() && profile.agy_adc_file.is_none() {
            return unknown(
                "Antigravity CLI uses the default account for this profile; add a credentials file to give it its own."
                    .to_owned(),
            );
        }
        let prepared = match self.inventory_prepare(agent, profile) {
            Ok(prepared) => prepared,
            Err(message) => return unknown(message),
        };
        let args: Vec<String> = command.args.iter().map(|a| (*a).to_owned()).collect();
        let (program, tail) = match sb_adapters::detect::launch_command(&prepared.exe, &args) {
            Ok(v) => v,
            Err(message) => return unknown(message),
        };
        let run = match sb_pty::winenv::run_captured_in(
            &program,
            &tail,
            Some(&prepared.env),
            cwd,
            command.timeout,
        ) {
            Ok(run) => run,
            Err(error) => return unknown(format!("could not start: {error}")),
        };
        if run.timed_out {
            return unknown("the status command timed out".to_owned());
        }
        match sb_adapters::auth::parse(
            agent,
            run.exit_code,
            &String::from_utf8_lossy(&run.stdout),
            &String::from_utf8_lossy(&run.stderr),
        ) {
            Some(parsed) => sb_protocol::AuthStatus {
                agent,
                state: parsed.state,
                method: parsed.method,
                note: None,
            },
            None => unknown("the status command printed something unexpected".to_owned()),
        }
    }

    fn handle_profile(&self, method: &str, params: Value) -> Result<Value, JsonRpcError> {
        match method {
            "profile.authStatus" => self.handle_auth_status(params),
            "profile.list" => {
                let cache = SelfCheckCache::load(&self.cfg.paths.cache_dir());
                let profiles = crate::profiles::list(&self.store)?
                    .into_iter()
                    .map(|profile| crate::profiles::with_checks(profile, &cache))
                    .collect();
                to_value(&sb_protocol::ProfileListResult { profiles })
            }
            "profile.create" | "profile.update" | "profile.delete" => {
                let _gate = self
                    .session_start_gate
                    .write()
                    .unwrap_or_else(PoisonError::into_inner);
                match method {
                    "profile.create" => {
                        let profile = crate::profiles::create(
                            &self.store,
                            &self.cfg.paths.data_dir,
                            parse(params)?,
                        )?;
                        to_value(&sb_protocol::ProfileResult { profile })
                    }
                    "profile.update" => {
                        let params: sb_protocol::ProfileUpdateParams = parse(params)?;
                        let live = self
                            .summaries()
                            .iter()
                            .any(|session| session.profile_id == params.profile_id && session.live);
                        let profile = crate::profiles::update(&self.store, params, live)?;
                        to_value(&sb_protocol::ProfileResult { profile })
                    }
                    _ => {
                        crate::profiles::delete(&self.store, parse(params)?)?;
                        Ok(json!({}))
                    }
                }
            }
            _ => unreachable!("profile handler called with an unrelated method"),
        }
    }

    /// Dispatches `session.*` methods other than `session.timeline`.
    ///
    /// # Errors
    /// The method's `03 §4.1` errors; `-32601` for an unknown method.
    pub fn handle(&self, method: &str, params: Value) -> Result<Value, JsonRpcError> {
        match method {
            "agents.list" | "agents.refresh" => blocking(|| {
                let cache = SelfCheckCache::load(&self.cfg.paths.cache_dir());
                to_value(&sb_protocol::AgentsListResult {
                    agents: super::choices::agents(
                        &self.cfg.config,
                        &cache,
                        &self.version_cache,
                        method == "agents.refresh",
                    ),
                })
            }),
            "profile.list" | "profile.create" | "profile.update" | "profile.delete"
            | "profile.authStatus" => self.handle_profile(method, params),
            "footprint.baseline" | "footprint.check" | "footprint.list" => {
                self.handle_footprint(method, params)
            }
            "inventory.scan" | "inventory.get" => self.handle_inventory(method, params),
            "worktree.list" => {
                let p: sb_protocol::WorktreeListParams = parse(params)?;
                let cwd = Self::canonical_cwd(&p.repo_path)?;
                let worktrees = blocking(|| {
                    tokio::runtime::Handle::current().block_on(crate::worktree::list(&cwd))
                });
                to_value(&sb_protocol::WorktreeListResult { worktrees })
            }
            "wsl.list" => to_value(&sb_protocol::WslListResult {
                distributions: crate::wsl::list(),
            }),
            "wsl.inspect" => {
                let p: sb_protocol::WslInspectParams = parse(params)?;
                let data_dir = &self.cfg.paths.data_dir;
                let found =
                    blocking(|| super::choices::inspect(&self.cfg.config, &p.name, data_dir))?;
                to_value(&found)
            }
            method if method.starts_with("handoff.") => {
                blocking(|| self.handoffs.handle(self, method, params))
            }
            "session.launch" => {
                let summary = self.launch(&parse(params)?)?;
                to_value(&json!({ "session": summary }))
            }
            "session.resume" => {
                let summary = self.resume(&parse(params)?)?;
                to_value(&json!({ "session": summary }))
            }
            "session.list" => {
                let p: SessionListParams = parse(params)?;
                to_value(&SessionListResult {
                    sessions: self.list(&p),
                })
            }
            "session.get" => to_value(&self.get(&parse::<SessionGetParams>(params)?.session_id)?),
            "session.stop" => to_value(&self.stop(&parse(params)?)?),
            "session.kill" => {
                self.kill(&parse::<SessionKillParams>(params)?.session_id)?;
                Ok(json!({}))
            }
            "session.interrupt" => {
                self.interrupt(&parse(params)?)?;
                Ok(json!({}))
            }
            "session.rename" => {
                let summary = self.rename(&parse(params)?)?;
                to_value(&json!({ "session": summary }))
            }
            "session.remove" => {
                self.remove(&parse(params)?)?;
                Ok(json!({}))
            }
            "session.markSeen" => {
                let state = self.mark_seen(&parse::<SessionMarkSeenParams>(params)?.session_id)?;
                to_value(&SessionMarkSeenResult { state })
            }
            "session.sendText" => to_value(&self.send_text(&parse(params)?)?),
            _ => Err(rpc_err(
                RpcErrorKind::MethodNotFound,
                format!("unknown method `{method}`"),
                json!({}),
            )),
        }
    }
}

/// How long a Codex Needs-you alert waits for the app-server's answerable request.
const CODEX_ALERT_GRACE: Duration = Duration::from_secs(2);

/// An alert-only card held back for [`CODEX_ALERT_GRACE`].
struct DeferredAlert {
    kind: ApprovalKind,
    source: Source,
    detail: Option<String>,
    due: Instant,
}

/// Pause between a bracketed paste and the Enter that submits it.
const SUBMIT_AFTER_PASTE: Duration = Duration::from_millis(250);

/// `session.sendText` over the PTY: the bracketed paste, then (when submitting) a lone Enter
/// written separately after [`SUBMIT_AFTER_PASTE`].
fn paste_writes(text: &str, submit: bool) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut paste = Vec::with_capacity(text.len() + 12);
    paste.extend_from_slice(b"\x1b[200~");
    paste.extend_from_slice(text.as_bytes());
    paste.extend_from_slice(b"\x1b[201~");
    (paste, submit.then(|| b"\r".to_vec()))
}

/// Exits this soon after start keep the last screen line as their reason.
const EARLY_EXIT_MS: i64 = 15_000;

/// The last non-empty row on screen, redacted and cut to 200 characters.
fn last_screen_line(terminal: &TerminalSession) -> Option<String> {
    static REDACTOR: std::sync::OnceLock<sb_store::redact::Redactor> = std::sync::OnceLock::new();
    let line = terminal.with_pipeline(|pipeline| {
        let screen = pipeline.screen();
        screen
            .rows(0, screen.size().1.get())
            .map(|row| row.trim().to_owned())
            .filter(|row| !row.is_empty())
            .last()
    })?;
    Some(
        REDACTOR
            .get_or_init(sb_store::redact::Redactor::default)
            .redact_truncated(&line, 200),
    )
}

fn terminal_has(terminal: &TerminalSession, marker: &str) -> bool {
    terminal.with_pipeline(|pipeline| {
        let screen = pipeline.screen();
        screen
            .rows(0, screen.size().1.get())
            .collect::<String>()
            .to_ascii_lowercase()
            .contains(marker)
    })
}

impl Started {
    fn launch_mode_label(&self) -> String {
        format!("{}, {}", enum_str(&self.launch_mode), enum_str(&self.host))
    }
}

/// Runs `switchbay-ctrl.exe --pid <pid> --event <event>` without a console (`04 §6`).
fn run_ctrl_helper(exe: &Path, pid: u32, event: &str) -> Result<i32, String> {
    use std::os::windows::process::CommandExt;
    if !exe.is_file() {
        return Err(format!("{} is missing", exe.display()));
    }
    let mut child = std::process::Command::new(exe)
        .args(["--pid", &pid.to_string(), "--event", event])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + CTRL_HELPER_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(status.code().unwrap_or(-1));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("timeout".to_string());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VT-16b: the Enter that submits a paste is a separate write, after a pause.
    #[test]
    fn send_text_writes_the_enter_apart_from_the_paste() {
        let (paste, enter) = paste_writes("fix the cart", true);
        assert_eq!(paste, b"\x1b[200~fix the cart\x1b[201~".to_vec());
        assert_eq!(enter.as_deref(), Some(&b"\r"[..]));
        assert!(SUBMIT_AFTER_PASTE >= Duration::from_millis(200));

        let (paste, enter) = paste_writes("draft", false);
        assert!(!paste.contains(&b'\r'));
        assert_eq!(enter, None);
    }
}
