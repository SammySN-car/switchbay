#![cfg(windows)]
//! V-03 / NFR-016 (`12 §6` "netstat diff"): with updates off, a daemon hosting a Claude
//! session with a live hook receiver opens no socket beyond IPv4/IPv6 loopback. The test
//! samples `netstat -ano` (read-only) while the session runs and inspects every TCP and UDP
//! endpoint owned by the daemon's PID.

mod common;

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::process::Command;
use std::time::Duration;

use common::{Daemon, Host, toml_lit};
use sb_daemon::paths::SwitchbayPaths;
use sb_store::{Store, WriteOp};
use serde_json::json;

const WAIT: Duration = Duration::from_secs(10);
const PROFILE: &str = "prf_01JF3Z8Q4W5N6P7R8S9T0V1W2Y";

#[derive(Debug)]
struct Endpoint {
    proto: String,
    local: String,
    foreign: String,
    state: String,
}

fn is_loopback(addr: &str) -> bool {
    addr.starts_with("127.") || addr.starts_with("[::1]:")
}

fn is_unconnected(addr: &str) -> bool {
    matches!(addr, "0.0.0.0:0" | "[::]:0" | "*:*")
}

/// Endpoints of `pid` from one `netstat -ano` sample.
fn sample(pid: u32) -> Vec<Endpoint> {
    let out = Command::new("netstat")
        .arg("-ano")
        .output()
        .expect("run netstat");
    assert!(out.status.success(), "netstat failed");
    let text = String::from_utf8_lossy(&out.stdout);
    let pid = pid.to_string();
    text.lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            match cols.as_slice() {
                [proto @ "TCP", local, foreign, state, owner] if *owner == pid => Some(Endpoint {
                    proto: (*proto).into(),
                    local: (*local).into(),
                    foreign: (*foreign).into(),
                    state: (*state).into(),
                }),
                [proto @ "UDP", local, foreign, owner] if *owner == pid => Some(Endpoint {
                    proto: (*proto).into(),
                    local: (*local).into(),
                    foreign: (*foreign).into(),
                    state: String::new(),
                }),
                _ => None,
            }
        })
        .collect()
}

/// A daemon with updates off, a fake Claude and a profile whose config dir is in temp.
async fn start_daemon() -> Daemon {
    let temp = tempfile::Builder::new()
        .prefix("sb-v03-net-")
        .tempdir()
        .expect("temp data dir");
    let home = temp.path().join("home");
    let config_dir = temp.path().join("claude-config");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&config_dir).expect("claude config");
    let script = temp.path().join("script.json");
    std::fs::write(&script, r#"[{"sleep":90000}]"#).expect("script");
    {
        let store = Store::open(&SwitchbayPaths::from_data_dir(temp.path().to_owned()).db_path())
            .expect("store");
        store
            .writer()
            .try_send(WriteOp::UpsertProfile {
                profile_id: PROFILE.into(),
                name: "Net".into(),
                color: "#123456".into(),
                claude_config_dir: Some(config_dir.to_string_lossy().into_owned()),
                codex_home: None,
                gemini_cli_home: None,
                agy_adc_file: None,
                gemini_share_trust: false,
                env_json: "{}".into(),
                keep_env_json: "[]".into(),
                created_at: 0,
                updated_at: 0,
            })
            .expect("profile");
        store.writer().flush().await.expect("flush");
    }
    let config = format!(
        "\n[updates]\ncheck = false\n\n[agents.claude]\npath = {}\n[agents.claude.env]\nSB_TESTKIT_CLAUDE_SCRIPT = {}\nSB_TESTKIT_CLAUDE_AGENTS_JSON = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-claude")),
        toml_lit(&script.to_string_lossy()),
        toml_lit(&temp.path().join("agents.json").to_string_lossy()),
    );
    Daemon::start_configured_with_env(temp, Host::Inbox, &[], &config, &[("USERPROFILE", &home)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nfr016_daemon_opens_only_loopback_sockets_with_updates_off() {
    let daemon = start_daemon().await;
    let mut ui = daemon.client().await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"claude","cwd":daemon.work,"profileId":PROFILE,"size":{"cols":100,"rows":30}}),
        )
        .await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("sid")
        .to_owned();
    let native = launched["session"]["agentSessionId"]
        .as_str()
        .expect("Claude session id")
        .to_owned();
    let cfg: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            daemon
                .data_dir()
                .join("run/sessions")
                .join(&sid)
                .join("hook.json"),
        )
        .expect("hook.json"),
    )
    .expect("hook cfg");
    let endpoint = cfg["endpoint"].as_str().expect("endpoint").to_owned();
    let rest = endpoint.strip_prefix("http://").expect("http endpoint");
    let (authority, path) = rest.split_once('/').expect("path");
    assert!(authority.starts_with("127.0.0.1:"), "{endpoint}");

    // Drive the hook receiver so the sample covers an accepted loopback connection.
    let body = json!({"session_id":native,"source":"startup","cwd":daemon.work}).to_string();
    let mut stream = TcpStream::connect(authority).expect("connect hook receiver");
    write!(
        stream,
        "POST /{path}/claude/SessionStart HTTP/1.1\r\nHost: {authority}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("post");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("reply");
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    ui.wait_session(&sid, WAIT, |v| v["session"]["state"]["state"] == "idle")
        .await;
    ui.rpc("footprint.check", json!({"profileId":"prf_default"}))
        .await;

    let mut seen = Vec::new();
    for _ in 0..5 {
        seen.extend(sample(daemon.pid()));
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    assert!(
        seen.iter()
            .any(|e| e.proto == "TCP" && e.state == "LISTENING" && e.local == authority),
        "the sample must see the hook receiver on {authority}: {seen:?}"
    );
    let outside: Vec<&Endpoint> = seen
        .iter()
        .filter(|e| {
            !is_loopback(&e.local) || !(is_loopback(&e.foreign) || is_unconnected(&e.foreign))
        })
        .collect();
    assert!(outside.is_empty(), "non-loopback sockets: {outside:?}");
    ui.rpc("session.kill", json!({"sessionId":sid})).await;
}
