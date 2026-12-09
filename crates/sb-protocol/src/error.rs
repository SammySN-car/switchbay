use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Normative JSON-RPC error codes ([`03 §4.1`](../../../docs/03-ipc-protocol.md#41-error-codes-normative)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
pub enum RpcErrorKind {
    ParseError,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    InternalError,
    Unauthorized,
    VersionMismatch,
    NotSubscribed,
    SessionNotFound,
    SessionNotRunning,
    AgentNotFound,
    LaunchFailed,
    InvalidCwd,
    SessionsLive,
    ForbiddenArgument,
    UnsafeArgumentForShim,
    NotResumable,
    ApprovalNotFound,
    ApprovalAlreadyResolved,
    ApprovalOptionUnsupported,
    ApprovalChannelClosed,
    HandoffNotFound,
    HandoffInvalidState,
    DirtyTreeNotConfirmed,
    TargetAgentUnavailable,
    WorktreeMissing,
    ProfileNotFound,
    ProfileInUse,
    ProfilePathInvalid,
    OperationBusy,
    ConfigInvalid,
    StreamNotFound,
    AttachLimit,
    Timeout,
    Unavailable,
}

impl RpcErrorKind {
    /// Returns the numeric JSON-RPC error code for this error kind.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::ParseError => -32700,
            Self::InvalidRequest => -32600,
            Self::MethodNotFound => -32601,
            Self::InvalidParams => -32602,
            Self::InternalError => -32603,
            Self::Unauthorized => -32001,
            Self::VersionMismatch => -32002,
            Self::NotSubscribed => -32003,
            Self::SessionNotFound => -32010,
            Self::SessionNotRunning => -32011,
            Self::AgentNotFound => -32012,
            Self::LaunchFailed => -32013,
            Self::InvalidCwd => -32014,
            Self::SessionsLive => -32015,
            Self::ForbiddenArgument => -32016,
            Self::UnsafeArgumentForShim => -32017,
            Self::NotResumable => -32018,
            Self::ApprovalNotFound => -32020,
            Self::ApprovalAlreadyResolved => -32021,
            Self::ApprovalOptionUnsupported => -32022,
            Self::ApprovalChannelClosed => -32023,
            Self::HandoffNotFound => -32030,
            Self::HandoffInvalidState => -32031,
            Self::DirtyTreeNotConfirmed => -32032,
            Self::TargetAgentUnavailable => -32033,
            Self::WorktreeMissing => -32034,
            Self::ProfileNotFound => -32040,
            Self::ProfileInUse => -32041,
            Self::ProfilePathInvalid => -32042,
            Self::OperationBusy => -32050,
            Self::ConfigInvalid => -32060,
            Self::StreamNotFound => -32070,
            Self::AttachLimit => -32071,
            Self::Timeout => -32098,
            Self::Unavailable => -32099,
        }
    }

    /// Returns the symbolic name string used in `error.data.kind`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ParseError => "ParseError",
            Self::InvalidRequest => "InvalidRequest",
            Self::MethodNotFound => "MethodNotFound",
            Self::InvalidParams => "InvalidParams",
            Self::InternalError => "InternalError",
            Self::Unauthorized => "Unauthorized",
            Self::VersionMismatch => "VersionMismatch",
            Self::NotSubscribed => "NotSubscribed",
            Self::SessionNotFound => "SessionNotFound",
            Self::SessionNotRunning => "SessionNotRunning",
            Self::AgentNotFound => "AgentNotFound",
            Self::LaunchFailed => "LaunchFailed",
            Self::InvalidCwd => "InvalidCwd",
            Self::SessionsLive => "SessionsLive",
            Self::ForbiddenArgument => "ForbiddenArgument",
            Self::UnsafeArgumentForShim => "UnsafeArgumentForShim",
            Self::NotResumable => "NotResumable",
            Self::ApprovalNotFound => "ApprovalNotFound",
            Self::ApprovalAlreadyResolved => "ApprovalAlreadyResolved",
            Self::ApprovalOptionUnsupported => "ApprovalOptionUnsupported",
            Self::ApprovalChannelClosed => "ApprovalChannelClosed",
            Self::HandoffNotFound => "HandoffNotFound",
            Self::HandoffInvalidState => "HandoffInvalidState",
            Self::DirtyTreeNotConfirmed => "DirtyTreeNotConfirmed",
            Self::TargetAgentUnavailable => "TargetAgentUnavailable",
            Self::WorktreeMissing => "WorktreeMissing",
            Self::ProfileNotFound => "ProfileNotFound",
            Self::ProfileInUse => "ProfileInUse",
            Self::ProfilePathInvalid => "ProfilePathInvalid",
            Self::OperationBusy => "OperationBusy",
            Self::ConfigInvalid => "ConfigInvalid",
            Self::StreamNotFound => "StreamNotFound",
            Self::AttachLimit => "AttachLimit",
            Self::Timeout => "Timeout",
            Self::Unavailable => "Unavailable",
        }
    }
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub data: Option<serde_json::Value>,
}

impl JsonRpcError {
    /// Builds a `JsonRpcError` with `data.kind` set to `kind.as_str()`.
    #[must_use]
    pub fn new(kind: RpcErrorKind, message: impl Into<String>) -> Self {
        Self {
            code: kind.code(),
            message: message.into(),
            data: Some(serde_json::json!({ "kind": kind.as_str() })),
        }
    }

    /// Builds a `JsonRpcError` with additional fields merged into `data`.
    #[must_use]
    pub fn with_data(
        kind: RpcErrorKind,
        message: impl Into<String>,
        mut extra: serde_json::Map<String, serde_json::Value>,
    ) -> Self {
        extra.insert(
            "kind".to_string(),
            serde_json::Value::String(kind.as_str().to_string()),
        );
        Self {
            code: kind.code(),
            message: message.into(),
            data: Some(serde_json::Value::Object(extra)),
        }
    }
}
