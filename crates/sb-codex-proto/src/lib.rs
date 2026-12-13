#![forbid(unsafe_code)]

//! Generated/pinned Codex app-server protocol types for `codex-cli` 0.177.1.
//!
//! Envelopes intentionally omit the `"jsonrpc"` field per the Codex 0.177.1
//! app-server WebSocket protocol ([05 §3.5](../../docs/05-agent-adapters.md#35-app-server-client)).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Exact pinned Codex CLI version matching the schemas under `schema/`.
pub const CODEX_PROTO_VERSION: &str = "0.177.1";

/// Notification methods suppressed on `initialize` for Switchbay's second-client connection.
pub const DEFAULT_OPT_OUT_NOTIFICATIONS: &[&str] = &[
    "item/agentMessage/delta",
    "item/commandExecution/outputDelta",
    "item/fileChange/outputDelta",
    "item/plan/delta",
    "item/reasoning/summaryTextDelta",
    "item/reasoning/textDelta",
    "command/exec/outputDelta",
    "process/outputDelta",
    "thread/realtime/item/transcript/delta",
    "thread/realtime/outputAudio/delta",
    "thread/realtime/transcript/delta",
    "thread/sample/textDelta",
];

/// JSON-RPC request/response ID (integer or string, echoed verbatim).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    /// Numeric request identifier.
    Int(i64),
    /// String request identifier.
    String(String),
}

/// Outbound JSON-RPC request envelope without `"jsonrpc"`.
#[derive(Debug, Clone, Serialize)]
pub struct OutboundRequest<'a, P> {
    /// Request identifier.
    pub id: RequestId,
    /// Target RPC method name.
    pub method: &'a str,
    /// Serialized request parameters.
    pub params: &'a P,
}

/// Outbound JSON-RPC response envelope without `"jsonrpc"`.
#[derive(Debug, Clone, Serialize)]
pub struct OutboundResponse<R> {
    /// Request identifier echoed from the server request.
    pub id: RequestId,
    /// Result payload.
    pub result: R,
}

/// Client metadata sent in `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    /// Machine client name (e.g. `"switchbay"`).
    pub name: String,
    /// Human-readable client title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Client semantic version.
    pub version: String,
}

/// Capabilities declared during `initialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeCapabilities {
    /// Whether experimental API methods/fields are requested (`false` for Switchbay).
    #[serde(default)]
    pub experimental_api: bool,
    /// Whether client opts into `attestation/generate` (`false` for Switchbay).
    #[serde(default)]
    pub request_attestation: bool,
    /// Exact notification methods to suppress on this connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opt_out_notification_methods: Option<Vec<String>>,
    /// Never enabled by Switchbay (`humanCommand` stays TUI-only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_human_approval: Option<bool>,
}

impl InitializeCapabilities {
    /// Default capability set required by [05 §3.5 C](../../docs/05-agent-adapters.md#35-app-server-client).
    #[must_use]
    pub fn switchbay_default() -> Self {
        Self {
            experimental_api: false,
            request_attestation: false,
            opt_out_notification_methods: Some(
                DEFAULT_OPT_OUT_NOTIFICATIONS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            ),
            required_human_approval: None,
        }
    }
}

/// Parameters for `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    /// Client identification.
    pub client_info: ClientInfo,
    /// Optional capability declaration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<InitializeCapabilities>,
}

/// Response from `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResponse {
    /// Server user agent string.
    pub user_agent: String,
    /// Absolute path to the server's `CODEX_HOME`.
    pub codex_home: String,
    /// Platform family (e.g. `"windows"` or `"unix"`).
    pub platform_family: String,
    /// Operating system (e.g. `"windows"`).
    pub platform_os: String,
}

/// Parameters for `thread/loaded/list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadLoadedListParams {
    /// Optional pagination cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Optional maximum count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Response from `thread/loaded/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadLoadedListResponse {
    /// Currently loaded thread identifiers.
    pub data: Vec<String>,
    /// Next page cursor, if any.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// Parameters for `thread/resume`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadResumeParams {
    /// Identifier of the thread to subscribe to.
    pub thread_id: String,
    /// Omit turn history replay (`true` for Switchbay pure rejoin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_turns: Option<bool>,
}

/// Response from `thread/resume`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadResumeResponse {
    /// Thread summary.
    pub thread: ThreadObject,
    /// Working directory of the thread.
    pub cwd: String,
    /// Active approval policy name/object.
    #[serde(default)]
    pub approval_policy: Value,
    /// Approvals reviewer configuration.
    #[serde(default)]
    pub approvals_reviewer: Value,
    /// Model identifier.
    #[serde(default)]
    pub model: String,
    /// Model provider identifier.
    #[serde(default)]
    pub model_provider: String,
    /// Active sandbox policy object.
    #[serde(default)]
    pub sandbox: Value,
}

/// Subset of `Thread` fields Switchbay tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadObject {
    /// Thread identifier.
    pub id: String,
    /// Working directory of the thread, when supplied.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Thread execution status, when supplied.
    #[serde(default)]
    pub status: Option<ThreadStatus>,
    /// Forward-compatible extra fields.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Notification payload for `thread/started`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStartedNotification {
    /// Started thread details.
    pub thread: ThreadObject,
}

/// Active sub-flags reported while a thread status is `"active"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThreadActiveFlag {
    /// Thread is blocked waiting on an approval request.
    WaitingOnApproval,
    /// Thread is blocked waiting on user input.
    WaitingOnUserInput,
}

/// Thread status tagged enum (`type` field).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ThreadStatus {
    /// Thread exists on disk/store but is not loaded in memory.
    NotLoaded,
    /// Thread is idle.
    Idle,
    /// Thread encountered a system error.
    SystemError,
    /// Thread is actively running with optional blocking flags.
    Active {
        /// Current blocking sub-flags.
        #[serde(rename = "activeFlags")]
        active_flags: Vec<ThreadActiveFlag>,
    },
}

/// Notification payload for `thread/status/changed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStatusChangedNotification {
    /// Thread identifier.
    pub thread_id: String,
    /// Updated thread status.
    pub status: ThreadStatus,
}

/// Classification of a `commandExecution` approval callback.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandExecutionApprovalKind {
    /// Regular command execution approval.
    #[default]
    Command,
    /// Input sent to an interactive terminal process (`writeStdin`).
    WriteStdin,
    /// Managed checkpoint requiring explicit human approval (TUI-only for Switchbay).
    HumanCommand,
}

/// Request parameters for `item/commandExecution/requestApproval`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandExecutionRequestApprovalParams {
    /// Parent thread identifier.
    pub thread_id: String,
    /// Parent turn identifier.
    pub turn_id: String,
    /// Command item identifier.
    pub item_id: String,
    /// Sub-callback identifier (`null` for standard commands).
    #[serde(default)]
    pub approval_id: Option<String>,
    /// Kind of command approval (`command` | `writeStdin` | `humanCommand`).
    #[serde(default)]
    pub kind: CommandExecutionApprovalKind,
    /// Unix timestamp in milliseconds when the request started.
    pub started_at_ms: i64,
    /// Optional environment ID.
    #[serde(default)]
    pub environment_id: Option<String>,
    /// Command string to execute.
    #[serde(default)]
    pub command: Option<String>,
    /// Parsed command actions summary.
    #[serde(default)]
    pub command_actions: Option<Vec<Value>>,
    /// Working directory.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Explanatory reason text.
    #[serde(default)]
    pub reason: Option<String>,
    /// Proposed execpolicy amendment (never sent by Switchbay).
    #[serde(default)]
    pub proposed_execpolicy_amendment: Option<Vec<String>>,
    /// Proposed network policy amendments (never sent by Switchbay).
    #[serde(default)]
    pub proposed_network_policy_amendments: Option<Vec<Value>>,
    /// Optional managed-network approval context.
    #[serde(default)]
    pub network_approval_context: Option<Value>,
}

/// Allowed Switchbay approval decisions for `item/commandExecution/requestApproval`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandExecutionApprovalDecision {
    /// Allow once.
    Accept,
    /// Allow for the remainder of the session.
    AcceptForSession,
    /// Deny and continue turn.
    Decline,
    /// Deny and interrupt turn.
    Cancel,
}

/// Response payload for `item/commandExecution/requestApproval`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandExecutionRequestApprovalResponse {
    /// Selected user decision.
    pub decision: CommandExecutionApprovalDecision,
}

/// Request parameters for `item/fileChange/requestApproval`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeRequestApprovalParams {
    /// Parent thread identifier.
    pub thread_id: String,
    /// Parent turn identifier.
    pub turn_id: String,
    /// Item identifier.
    pub item_id: String,
    /// Unix timestamp in milliseconds when the request started.
    pub started_at_ms: i64,
    /// Optional explanatory reason.
    #[serde(default)]
    pub reason: Option<String>,
    /// Optional extra write root requested.
    #[serde(default)]
    pub grant_root: Option<String>,
}

/// Decision variants for `item/fileChange/requestApproval`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileChangeApprovalDecision {
    /// Allow once.
    Accept,
    /// Allow for this session.
    AcceptForSession,
    /// Deny and continue turn.
    Decline,
    /// Deny and interrupt turn.
    Cancel,
}

/// Response payload for `item/fileChange/requestApproval`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeRequestApprovalResponse {
    /// Selected user decision.
    pub decision: FileChangeApprovalDecision,
}

/// Broadcast notification `serverRequest/resolved`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerRequestResolvedNotification {
    /// Thread identifier.
    pub thread_id: String,
    /// Resolved server request identifier.
    pub request_id: RequestId,
}

/// Plan tier values emitted inside `RateLimitSnapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanType {
    Free,
    Go,
    Plus,
    Pro,
    Prolite,
    Promax,
    Team,
    SelfServeBusinessProlite,
    SelfServeBusinessUsageBased,
    Business,
    Ent26,
    EnterpriseCbpAutomation,
    EnterpriseCbpUsageBased,
    Enterprise,
    Edu,
    EduPlus,
    EduPro,
    Sci,
    SciPlus,
    #[serde(other)]
    Unknown,
}

/// Rate limit exhaustion reason reported in `RateLimitSnapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateLimitReachedType {
    RateLimitReached,
    WorkspaceOwnerCreditsDepleted,
    WorkspaceMemberCreditsDepleted,
    WorkspaceOwnerUsageLimitReached,
    WorkspaceMemberUsageLimitReached,
    #[serde(other)]
    Unknown,
}

/// Single sliding-window usage snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitWindow {
    /// Percentage of window limit used (0..100).
    pub used_percent: i32,
    /// Window duration in minutes, if supplied.
    #[serde(default)]
    pub window_duration_mins: Option<i64>,
    /// Unix timestamp (seconds) when window resets.
    #[serde(default)]
    pub resets_at: Option<i64>,
}

/// Credits summary in a rate-limit snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditsSnapshot {
    /// Optional remaining credit balance string.
    #[serde(default)]
    pub balance: Option<String>,
    /// Whether credits are enabled/present.
    pub has_credits: bool,
    /// Whether credits are unlimited.
    pub unlimited: bool,
}

/// Multi-window rate-limit snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitSnapshot {
    /// Metered limit identifier (e.g. `"codex"`).
    #[serde(default)]
    pub limit_id: Option<String>,
    /// Human-readable limit name.
    #[serde(default)]
    pub limit_name: Option<String>,
    /// Primary limit window.
    #[serde(default)]
    pub primary: Option<RateLimitWindow>,
    /// Secondary limit window.
    #[serde(default)]
    pub secondary: Option<RateLimitWindow>,
    /// Optional credits status.
    #[serde(default)]
    pub credits: Option<CreditsSnapshot>,
    /// Plan tier.
    #[serde(default)]
    pub plan_type: Option<PlanType>,
    /// Present when usage limit was hit.
    #[serde(default)]
    pub rate_limit_reached_type: Option<RateLimitReachedType>,
    /// Optional spend-control state.
    #[serde(default)]
    pub spend_control_reached: Option<bool>,
}

/// Response from `account/rateLimits/read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetAccountRateLimitsResponse {
    /// Default single-bucket rate limit snapshot.
    pub rate_limits: RateLimitSnapshot,
    /// Optional map of metered rate limits keyed by `limit_id`.
    #[serde(default)]
    pub rate_limits_by_limit_id: Option<BTreeMap<String, RateLimitSnapshot>>,
    /// Associated account identifier.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Whether ordinary usage is allowed.
    #[serde(default)]
    pub ordinary_usage_allowed: Option<bool>,
}

/// Notification `account/rateLimits/updated`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRateLimitsUpdatedNotification {
    /// Updated snapshot.
    pub rate_limits: RateLimitSnapshot,
}

/// Token counts breakdown reported by `thread/tokenUsage/updated`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsageBreakdown {
    #[serde(default)]
    pub cache_write_input_tokens: i64,
    pub cached_input_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub reasoning_output_tokens: i64,
    pub total_tokens: i64,
}

/// Thread token usage block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadTokenUsage {
    /// Last turn usage.
    pub last: TokenUsageBreakdown,
    /// Cumulative thread usage.
    pub total: TokenUsageBreakdown,
    /// Model context window size, if known.
    #[serde(default)]
    pub model_context_window: Option<i64>,
}

/// Notification `thread/tokenUsage/updated`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadTokenUsageUpdatedNotification {
    /// Thread identifier.
    pub thread_id: String,
    /// Turn identifier.
    pub turn_id: String,
    /// Token usage counts.
    pub token_usage: ThreadTokenUsage,
}

/// Notification `item/completed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCompletedNotification {
    /// Thread identifier.
    pub thread_id: String,
    /// Turn identifier.
    pub turn_id: String,
    /// Unix timestamp in ms when item completed.
    pub completed_at_ms: i64,
    /// Completed thread item JSON object (checked for `type == "agentMessage"`).
    pub item: Value,
}

/// Notification `turn/completed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnCompletedNotification {
    /// Thread identifier.
    pub thread_id: String,
    /// Completed turn payload.
    pub turn: Value,
}

/// Parameters for `turn/interrupt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnInterruptParams {
    /// Thread identifier.
    pub thread_id: String,
    /// Optional turn identifier to interrupt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
}

/// Parameters for `thread/unsubscribe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadUnsubscribeParams {
    /// Thread identifier to unsubscribe from.
    pub thread_id: String,
}
