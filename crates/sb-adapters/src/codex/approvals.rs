//! Codex second-client approval request and decision mapping (07 §4).

use sb_protocol::{ApprovalKind, ApprovalOption};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct Request {
    pub thread: String,
    pub id: i64,
    pub kind: ApprovalKind,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    pub input: Value,
    pub session_allowed: bool,
}

impl Request {
    #[must_use]
    pub fn parse(message: &Value, files: Option<&Value>) -> Option<Self> {
        let p = &message["params"];
        let thread = p["threadId"]
            .as_str()
            .filter(|id| crate::claude::is_session_id(id))?;
        let id = message["id"].as_i64()?;
        let (kind, input) = match message["method"].as_str()? {
            "item/commandExecution/requestApproval" if p["kind"] != "humanCommand" => (
                ApprovalKind::Command,
                json!({
                    "kind":p["kind"], "command":p["command"],
                    "networkApprovalContext":p["networkApprovalContext"],
                }),
            ),
            "item/fileChange/requestApproval" => (
                ApprovalKind::FileChange,
                json!({"grantRoot":p["grantRoot"], "files":files}),
            ),
            _ => return None,
        };
        Some(Self {
            thread: thread.into(),
            id,
            kind,
            cwd: p["cwd"].as_str().map(str::to_owned),
            reason: p["reason"].as_str().map(str::to_owned),
            input,
            session_allowed: p["kind"] != "writeStdin",
        })
    }
}

#[derive(Clone, Copy)]
pub enum Choice {
    Accept,
    AcceptForSession,
    Decline,
    Cancel,
}

impl Choice {
    #[must_use]
    pub fn from_approval(option: ApprovalOption, session_allowed: bool) -> Option<Self> {
        match option {
            ApprovalOption::AllowOnce => Some(Self::Accept),
            ApprovalOption::AllowSession if session_allowed => Some(Self::AcceptForSession),
            ApprovalOption::Deny => Some(Self::Decline),
            ApprovalOption::CancelTurn => Some(Self::Cancel),
            _ => None,
        }
    }

    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::AcceptForSession => "acceptForSession",
            Self::Decline => "decline",
            Self::Cancel => "cancel",
        }
    }
}

#[must_use]
pub fn resolved(message: &Value) -> Option<(&str, i64)> {
    let p = &message["params"];
    (message["method"] == "serverRequest/resolved").then_some(())?;
    Some((p["threadId"].as_str()?, p["requestId"].as_i64()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_approval_options_exclude_unsupported_methods_and_write_stdin_session_allow() {
        let mut request = json!({"id":3,"method":"item/commandExecution/requestApproval","params":{
            "kind":"writeStdin","threadId":"01bf4e2c-c860-49ef-9eca-406754361cf5"
        }});
        let parsed = Request::parse(&request, None).expect("command request");
        assert!(!parsed.session_allowed);
        assert!(
            Choice::from_approval(ApprovalOption::AllowSession, parsed.session_allowed).is_none()
        );
        assert_eq!(
            Choice::from_approval(ApprovalOption::Deny, false).map(Choice::as_str),
            Some("decline")
        );
        request["method"] = json!("item/permissions/requestApproval");
        assert!(Request::parse(&request, None).is_none());
        request["method"] = json!("item/fileChange/requestApproval");
        assert!(Request::parse(&request, Some(&json!(["test.txt"]))).is_some());
    }
}
