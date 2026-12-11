//! Claude's native per-process session registry (SC-C06).

use std::io::Read as _;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use sb_protocol::{NeedsYouKind, Source, StateName};
use sb_state::ClaimInput;
use serde_json::Value;

const MAX_RECORD_BYTES: u64 = 64 * 1024;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

pub enum Record {
    Missing,
    Invalid,
    Valid(Option<ClaimInput>),
}

/// Reads only the expected PID file in the selected profile's sessions directory.
#[must_use]
pub fn read(path: &Path, pid: u32, session_id: &str) -> Record {
    let name = format!("{pid}.json");
    if path.file_name().is_none_or(|part| part != name.as_str())
        || path
            .parent()
            .and_then(Path::file_name)
            .is_none_or(|part| part != "sessions")
    {
        return Record::Invalid;
    }
    if path
        .parent()
        .and_then(|parent| parent.symlink_metadata().ok())
        .is_some_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    {
        return Record::Invalid;
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    else {
        return Record::Missing;
    };
    let Ok(metadata) = file.metadata() else {
        return Record::Invalid;
    };
    if !metadata.is_file()
        || metadata.len() > MAX_RECORD_BYTES
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Record::Invalid;
    }
    let mut bytes = Vec::new();
    if file
        .take(MAX_RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_RECORD_BYTES
    {
        return Record::Invalid;
    }
    let Ok(raw) = serde_json::from_slice::<Value>(&bytes) else {
        return Record::Invalid;
    };
    if !matches_identity(&raw, pid, session_id, true) {
        return Record::Invalid;
    }
    status(&raw)
}

pub(super) fn matches_identity(raw: &Value, pid: u32, session_id: &str, strict: bool) -> bool {
    let same_pid = raw["pid"].as_u64() == Some(u64::from(pid));
    let same_session = raw["sessionId"].as_str() == Some(session_id);
    if strict {
        same_pid && same_session
    } else {
        same_pid || same_session
    }
}

pub(super) fn status(raw: &Value) -> Record {
    let (state, attention) = match raw["status"].as_str() {
        Some("busy") => (StateName::Working, None),
        Some("idle") => (StateName::Idle, None),
        Some("waiting") => match raw["waitingFor"].as_str() {
            Some("permission prompt" | "sandbox request") => {
                (StateName::NeedsYou, Some(NeedsYouKind::Permission))
            }
            Some("input needed" | "worker request" | "dialog open") => {
                (StateName::NeedsYou, Some(NeedsYouKind::Question))
            }
            _ => return Record::Valid(None),
        },
        _ => return Record::Invalid,
    };
    Record::Valid(Some(ClaimInput {
        source: Source::AgentsJson,
        state,
        needs_you_kind: attention,
        error_kind: None,
        detail: None,
        lock: None,
        exit_code: None,
    }))
}
