//! Local diagnostic bundle. Export typed diagnostic facts and omit free-form values.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use sb_config::SwitchbayConfig;
use sb_protocol::{AgentId, DiagCollectParams, DiagCollectResult, SessionSummary};
use serde_json::{Value, json};

use crate::paths::SwitchbayPaths;
use crate::selfcheck::{ScopeCapsFile, SelfCheckCache, SelfCheckScope, build_agent_capabilities};

const MAX_CACHE_BYTES: u64 = 64 * 1024;
const LOG_TAIL_BYTES: u64 = 512 * 1024;
const LOG_LINES: usize = 200;
const AGENTS: [AgentId; 5] = [
    AgentId::Claude,
    AgentId::Codex,
    AgentId::Agy,
    AgentId::Gemini,
    AgentId::Generic,
];

fn safe_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn profile_key(suffix: &str) -> bool {
    suffix == "prf_default"
        || suffix.strip_prefix("prf_").is_some_and(|id| {
            id.len() == 26
                && id
                    .bytes()
                    .all(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b))
        })
}

fn cache_flag(scope: SelfCheckScope, name: &str) -> bool {
    use SelfCheckScope::{Agy, Claude, Codex, Gemini, Host};
    let (flag, suffix) = name
        .split_once(':')
        .map_or((name, None), |(key, val)| (key, Some(val)));
    match (scope, flag) {
        (Host, "openconsole" | "passthrough" | "osc7501")
        | (Claude, "session_rules_ok" | "sessionsFile" | "permissionDialogConcurrent")
        | (
            Codex,
            "approvalRouting" | "osc7501" | "osc9" | "win32NewlineBroken" | "escapeCrSubmits"
            | "ctrlEnter",
        )
        | (Gemini, "titleSignal" | "sessionId" | "hooks" | "worktree" | "shiftEnter")
        | (
            Agy,
            "injection"
            | "forceOsc7501"
            | "settingsFlag"
            | "conversationFlag"
            | "interactivePromptFlag"
            | "tuiHooks"
            | "resumePrompt"
            | "statusCmd",
        ) => suffix.is_none(),
        (Claude, "httpHooksBroken" | "sideload_disabled" | "agents_json") => {
            suffix.is_none_or(profile_key)
        }
        (Claude | Gemini, "loginStorage") => suffix.is_some_and(profile_key),
        (Codex, "unixSocket") => {
            suffix.is_none_or(|build| build == "unknown" || safe_version(build))
        }
        _ => false,
    }
}

fn regular_file(path: &Path) -> Option<fs::Metadata> {
    let parent = fs::symlink_metadata(path.parent()?).ok()?;
    if !parent.is_dir() || parent.file_attributes() & 0x400 != 0 {
        return None;
    }
    fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
}

fn append_caches(text: &mut String, cache_dir: &Path) -> SelfCheckCache {
    let mut scopes = BTreeMap::new();
    for scope in SelfCheckScope::all() {
        let path = SelfCheckCache::file_path(cache_dir, scope);
        let Some(_) = regular_file(&path).filter(|meta| meta.len() <= MAX_CACHE_BYTES) else {
            continue;
        };
        let Ok(contents) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut caps) = serde_json::from_str::<ScopeCapsFile>(&contents) else {
            continue;
        };
        let mut redacted = false;
        caps.retain(|version, entry| {
            let safe = safe_version(version) || version == "unknown";
            let before = entry.flags.len();
            entry.flags.retain(|k, _| cache_flag(scope, k));
            redacted |= !safe || entry.flags.len() != before;
            safe
        });
        let contents = if redacted {
            serde_json::to_string_pretty(&caps).unwrap_or_default()
        } else {
            contents
        };
        let _ = writeln!(text, "{}-caps.json\n{contents}\n", scope.as_str());
        scopes.insert(scope, caps);
    }
    SelfCheckCache::from_scopes(cache_dir, scopes)
}

fn log_record(raw: &str) -> Option<Value> {
    let source: Value = serde_json::from_str(raw).ok()?;
    let ts = source["ts"].as_i64()?;
    let level = source["level"].as_str()?;
    if !matches!(level, "TRACE" | "DEBUG" | "INFO" | "WARN" | "ERROR") {
        return None;
    }
    let mut fields = serde_json::Map::new();
    if let Some(input) = source["fields"].as_object() {
        for key in [
            "pid",
            "port",
            "size",
            "bytes",
            "count",
            "duration_ms",
            "code",
            "exit_code",
            "stream_id",
            "seq",
        ] {
            if let Some(value) = input.get(key).filter(|v| v.is_i64() || v.is_u64()) {
                fields.insert(key.into(), value.clone());
            }
        }
    }
    Some(json!({"ts":ts, "level":level, "fields":fields}))
}

fn append_logs(text: &mut String, dir: &Path) {
    let mut records = Vec::new();
    for index in 0..32 {
        let name = if index == 0 {
            "switchbayd.log".to_owned()
        } else {
            format!("switchbayd.log.{index}")
        };
        let path = dir.join(name);
        let Some(meta) = regular_file(&path) else {
            continue;
        };
        let result = (|| -> std::io::Result<String> {
            let mut file = File::open(path)?;
            let start = meta.len().saturating_sub(LOG_TAIL_BYTES);
            file.seek(SeekFrom::Start(start))?;
            let mut bytes = Vec::new();
            file.take(LOG_TAIL_BYTES).read_to_end(&mut bytes)?;
            let skip = if start == 0 {
                0
            } else {
                bytes
                    .iter()
                    .position(|keep| *keep == b'\n')
                    .map_or(bytes.len(), |at| at + 1)
            };
            Ok(String::from_utf8_lossy(&bytes[skip..]).into_owned())
        })();
        let Ok(raw) = result else {
            continue;
        };
        records.extend(
            raw.lines()
                .rev()
                .filter_map(log_record)
                .take(LOG_LINES - records.len()),
        );
        if records.len() >= LOG_LINES {
            break;
        }
    }
    let _ = writeln!(text, "Recent daemon log records");
    for record in records.iter().rev() {
        let _ = writeln!(text, "{record}");
    }
}

fn redact_config(value: &Value, schema: &Value) -> Option<Value> {
    match (value, schema) {
        (Value::Object(actual), Value::Object(known)) => Some(Value::Object(
            known
                .iter()
                .filter_map(|(key, schema)| {
                    redact_config(actual.get(key)?, schema).map(|v| (key.clone(), v))
                })
                .collect(),
        )),
        (Value::Bool(_) | Value::Number(_), Value::Bool(_) | Value::Number(_)) => {
            Some(value.clone())
        }
        (Value::String(_), Value::String(_)) | (Value::Array(_), Value::Array(_)) => {
            Some(json!("<redacted>"))
        }
        _ => None,
    }
}

fn agent_table(text: &mut String, sessions: &[SessionSummary], cache: &SelfCheckCache) {
    let _ = writeln!(text, "Agent capabilities");
    for agent in AGENTS {
        let version = sessions
            .iter()
            .rev()
            .filter(|s| s.agent == agent)
            .find_map(|s| s.agent_version.as_deref().filter(|v| safe_version(v)));
        let (caps, _) = build_agent_capabilities(
            agent,
            version,
            Some(sb_pty::host::OPENCONSOLE_VERSION),
            cache,
        );
        let entry = json!({"agent":agent, "version":version, "capabilities":caps});
        let _ = writeln!(text, "{entry}");
    }
    text.push('\n');
}

/// Builds the clipboard-only diagnostic bundle from typed runtime data and bounded local files.
#[must_use]
pub fn collect(
    paths: &SwitchbayPaths,
    config: &SwitchbayConfig,
    sessions: &[SessionSummary],
    version: &str,
    options: &DiagCollectParams,
) -> DiagCollectResult {
    let version = if safe_version(version) {
        version
    } else {
        "unknown"
    };
    let os_build = sb_pty::winenv::windows_build_number()
        .filter(|build| safe_version(build))
        .unwrap_or_else(|| "unknown".into());
    let mut text = format!(
        "Switchbay daemon {version}\nProtocol {}\nWindows build {os_build}\n\n",
        sb_protocol::PROTOCOL_VERSION
    );
    let mut attachments = String::new();
    let cache = append_caches(&mut attachments, &paths.cache_dir());
    agent_table(&mut text, sessions, &cache);
    text.push_str(&attachments);
    if options.include_config {
        let config = serde_json::to_value(config).unwrap_or_default();
        let schema = serde_json::to_value(SwitchbayConfig::default()).unwrap_or_default();
        if let Some(config) = redact_config(&config, &schema) {
            let _ = writeln!(
                text,
                "Configuration\n{}\n",
                serde_json::to_string_pretty(&config).unwrap_or_default()
            );
        }
    }
    if options.include_logs {
        append_logs(&mut text, &paths.logs_dir());
    }
    DiagCollectResult { text }
}
