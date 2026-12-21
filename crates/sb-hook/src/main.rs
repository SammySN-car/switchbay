//! `switchbay-hook` — std-only hook, statusline, and agy title relay binary.

mod http;
#[cfg(windows)]
mod job;
mod json;
#[cfg(windows)]
mod parent;
mod statusline;

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use http::Endpoint;
use json::Json;

const MIB: usize = 1024 * 1024;

fn main() {
    let output = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let Some(bytes) = run(&output) {
        let _ = io::stdout().write_all(&bytes);
    }
}

/// Version of the arguments and answers this relay speaks. Bump it whenever the daemon's hook
/// settings would no longer work with an older relay. The daemon compares it with the relay it
/// ships, so rebuilding Switchbay does not make an installed copy stale (11 §4.6).
const PROTOCOL: &str = "switchbay-hook-protocol 1\n";

fn run(args: &[OsString]) -> Option<Vec<u8>> {
    if let [flag] = args
        && flag == "--protocol"
    {
        return Some(PROTOCOL.as_bytes().to_vec());
    }
    // The machine-wide Gemini hooks (11 §4.6) pass `--cfg "$env:SWITCHBAY_HOOK_CFG"`. Outside a
    // Switchbay session the variable is unset and Windows PowerShell 5.1 drops the empty value,
    // leaving `--cfg` without a path: answer like any other unusable config, with `{}`.
    if let [agent, event, flag] = args
        && agent == "gemini"
        && flag == "--cfg"
        && event
            .to_str()
            .is_some_and(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Some(b"{}".to_vec());
    }
    let [agent, event, flag, path] = args else {
        return None;
    };
    let (agent, event) = (agent.to_str()?, event.to_str()?);
    if !matches!(agent, "claude" | "gemini" | "agy")
        || flag != "--cfg"
        || event.is_empty()
        || !event.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    let fallback = || matches!(agent, "gemini" | "agy").then(|| b"{}".to_vec());
    let Some((cfg_path, root)) = config_location(Path::new(path)) else {
        return fallback();
    };
    let config_bytes = File::open(cfg_path).and_then(|file| read_limit(file, MIB));
    let config =
        config_bytes.as_ref().ok().and_then(
            |(bytes, too_long)| {
                if *too_long { None } else { Json::parse(bytes) }
            },
        );
    let Some(config) = config else {
        report(&root, "config_unreadable");
        return fallback();
    };
    if field(&config, "agent") != Some(agent) || foreign_session(agent, &config) {
        return (agent == "gemini").then(|| b"{}".to_vec());
    }
    let statusline = agent == "claude" && event == "statusline";
    let title = agent == "agy" && event == "title";
    let limit = if agent == "claude" && !statusline {
        4 * MIB
    } else {
        MIB
    };
    let Ok((input, truncated)) = read_limit(io::stdin().lock(), limit) else {
        report(&root, "stdin_unreadable");
        return fallback();
    };
    if statusline {
        statusline::relay(&config, &input, &root, truncated);
        return None;
    }
    let parsed = title.then(|| Json::parse(&input)).flatten();
    let formatted_title;
    let body = if title {
        formatted_title = clean_title(&config, parsed.as_ref(), input.len());
        formatted_title.as_bytes()
    } else {
        &input
    };
    let budget = if title {
        Duration::from_millis(300)
    } else if agent == "gemini" {
        Duration::from_secs(1)
    } else if agent == "claude" && event == "PermissionRequest" {
        let seconds = match config.get("permissionTimeoutS") {
            Some(Json::Atom(value)) => value.parse::<u64>().ok().filter(|s| (45..=630).contains(s)),
            _ => None,
        };
        Duration::from_secs(seconds.unwrap_or(150))
    } else {
        Duration::from_secs(2)
    };
    let reply = field(&config, "endpoint")
        .and_then(Endpoint::parse)
        .and_then(|endpoint| {
            endpoint
                .post(agent, event, body, truncated && agent == "claude", budget)
                .ok()
        });
    if reply.is_none() {
        report(&root, "post_failed");
    }
    match (agent, event) {
        ("agy", "title") => title_output(&config, parsed.as_ref(), &input),
        ("claude", _) => reply,
        _ => fallback(),
    }
}

fn field<'a>(object: &'a Json<'_>, key: &str) -> Option<&'a str> {
    object.get(key)?.text()
}

fn foreign_session(agent: &str, config: &Json<'_>) -> bool {
    match std::env::var("SWITCHBAY_SESSION_ID") {
        Ok(value) => field(config, "sessionId") != Some(value.as_str()),
        Err(std::env::VarError::NotPresent) => agent == "claude",
        Err(std::env::VarError::NotUnicode(_)) => true,
    }
}

fn config_location(path: &Path) -> Option<(PathBuf, PathBuf)> {
    if !path.is_absolute() || path.file_name()? != "hook.json" {
        return None;
    }
    let parent = path.parent()?.canonicalize().ok()?;
    let name = parent.file_name()?.to_str()?.strip_prefix("ses_")?;
    if name.len() != 26
        || !name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    let sessions = parent.parent()?;
    let run = sessions.parent()?;
    if sessions.file_name()? != "sessions" || run.file_name()? != "run" {
        return None;
    }
    let cfg = parent.join("hook.json");
    if cfg.canonicalize().is_ok_and(|resolved| resolved != cfg) {
        return None;
    }
    Some((cfg, run.parent()?.to_owned()))
}

fn read_limit(input: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    input.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() > limit;
    bytes.truncate(limit);
    Ok((bytes, truncated))
}

fn report(root: &Path, code: &str) {
    let logs = root.join("logs");
    if fs::create_dir_all(&logs).is_err() {
        return;
    }
    let file = logs.join("hook-relay.log");
    if fs::metadata(&file).is_ok_and(|meta| meta.len() >= MIB as u64) {
        let rotated = logs.join("hook-relay.log.1");
        let _ = fs::remove_file(&rotated);
        let _ = fs::rename(&file, rotated);
    }
    if let Ok(mut log) = OpenOptions::new().append(true).create(true).open(file) {
        let _ = writeln!(log, "{code}");
    }
}

fn clean_title(config: &Json<'_>, value: Option<&Json<'_>>, raw_len: usize) -> String {
    let Some(value) = value else {
        return format!(r#"{{"raw_len":{raw_len},"parse_error":"invalid JSON"}}"#);
    };
    let mut exclude = vec!["email"];
    if let Some(Json::Array(keys)) = config.get("stripKeys") {
        exclude.extend(keys.iter().filter_map(Json::text));
    }
    let mut out = String::new();
    value.encode_without(&exclude, &mut out);
    out
}

fn title_output(config: &Json<'_>, parsed: Option<&Json<'_>>, input: &[u8]) -> Option<Vec<u8>> {
    let output = if let Some(command) = field(config, "titleChain") {
        let output = job::title(command, input)?;
        String::from_utf8_lossy(&output).lines().next()?.to_owned()
    } else {
        let payload = parsed?;
        let name = field(payload, "session_name").unwrap_or("Antigravity");
        let state = field(payload, "agent_state").unwrap_or("unknown");
        format!("{name} · {state}")
    };
    let words: Vec<_> = output
        .split_inclusive(char::is_whitespace)
        .filter(|word| !word.contains('@'))
        .collect();
    Some(format!("{}\n", words.concat().trim_end()).into_bytes())
}

#[cfg(not(windows))]
mod job {
    use std::path::Path;

    pub(super) fn title(_: &str, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
    pub(super) fn statusline(
        _: &str,
        _: Option<&str>,
        _: Option<&str>,
        _: &Path,
        _: Option<&str>,
        _: &[u8],
    ) -> Option<Vec<u8>> {
        None
    }
}
