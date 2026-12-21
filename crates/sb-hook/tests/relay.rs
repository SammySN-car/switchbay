use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sb_hookd::HookListener;
use serde_json::{Value, json};
use tempfile::TempDir;

fn cfg(root: &Path, agent: &str, endpoint: &str, mut extra: Value) -> PathBuf {
    let run = root.join("run/sessions/ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X");
    std::fs::create_dir_all(&run).expect("create test run directory");
    let path = run.join("hook.json");
    let mut config = json!({
        "sessionId": "ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X",
        "agent": agent,
        "endpoint": endpoint,
        "stripKeys": ["email"],
    });
    config
        .as_object_mut()
        .expect("config object")
        .extend(std::mem::take(
            extra.as_object_mut().expect("extra config fields"),
        ));
    std::fs::write(&path, config.to_string()).expect("write hook.json");
    path
}

fn relay(path: &Path, agent: &str, event: &str, body: &[u8]) -> Vec<u8> {
    let mut relay = Command::new(env!("CARGO_BIN_EXE_switchbay-hook"))
        .args([agent, event, "--cfg"])
        .arg(path)
        .env("SWITCHBAY_SESSION_ID", "ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start test relay");
    relay
        .stdin
        .take()
        .expect("open relay stdin pipe")
        .write_all(body)
        .expect("write relay input");
    let output = relay.wait_with_output().expect("collect relay output");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    output.stdout
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_agents_forward_events_with_official_output() {
    let root = TempDir::new().expect("create isolated test data dir");
    for (agent, event, body, expected) in [
        (
            "claude",
            "Stop",
            br#"{"session_id":"test"}"#.as_slice(),
            b"".as_slice(),
        ),
        (
            "gemini",
            "SessionStart",
            br#"{"session_id":"test"}"#.as_slice(),
            b"{}".as_slice(),
        ),
        (
            "agy",
            "SessionStart",
            br#"{"conversationId":"test"}"#.as_slice(),
            b"{}".as_slice(),
        ),
    ] {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let listener = HookListener::bind(agent, None, move |hook| {
            tx.send(hook).expect("send validated hook");
            None
        })
        .expect("bind hook receiver");
        let path = cfg(root.path(), agent, listener.endpoint(), json!({}));
        assert_eq!(relay(&path, agent, event, body), expected);
        let hook = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("hook arrives within one second")
            .expect("receive hook event");
        assert_eq!(hook.name, event);
        assert_eq!(
            hook.payload,
            serde_json::from_slice::<Value>(body).expect("decode test fixture")
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agy_title_strips_email_and_claude_statusline_has_native_default() {
    let root = TempDir::new().expect("create isolated test data dir");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let listener = HookListener::bind("agy", None, move |hook| {
        tx.send(hook).expect("send validated title");
        None
    })
    .expect("bind agy receiver");
    let path = cfg(root.path(), "agy", listener.endpoint(), json!({}));
    let title = relay(
        &path,
        "agy",
        "title",
        br#"{
        "session_name":"Project","agent_state":"idle","email":"canary@example.invalid"
    }"#,
    );
    assert_eq!(
        String::from_utf8(title).expect("title is UTF-8").trim_end(),
        "Project · idle"
    );
    let hook = tokio::time::timeout(Duration::from_secs(1), rx.recv())
        .await
        .expect("title arrives within one second")
        .expect("receive title event");
    assert!(hook.payload.get("email").is_none());

    let listener = HookListener::bind("claude", None, |_| None).expect("bind Claude receiver");
    let path = cfg(root.path(), "claude", listener.endpoint(), json!({}));
    let status = relay(
        &path,
        "claude",
        "statusline",
        br#"{
        "model":{"display_name":"Example"},"context_window":{"used_percentage":25}
    }"#,
    );
    assert_eq!(
        String::from_utf8(status)
            .expect("statusline is UTF-8")
            .trim_end(),
        "Example · 25% ctx"
    );
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chains_receive_original_stdin_and_title_keeps_only_first_line() {
    let root = TempDir::new().expect("create isolated test data dir");
    let listener = HookListener::bind("agy", None, |_| None).expect("bind agy receiver");
    let path = cfg(
        root.path(),
        "agy",
        listener.endpoint(),
        json!({
            "titleChain": r#"findstr /C:"canary@example.invalid" >nul && (echo first & echo second)"#
        }),
    );
    assert_eq!(
        relay(
            &path,
            "agy",
            "title",
            b"{\"email\":\"canary@example.invalid\"}\r\n"
        ),
        b"first\n"
    );

    let listener = HookListener::bind("claude", None, |_| None).expect("bind Claude receiver");
    let shell = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows system directory"))
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let path = cfg(
        root.path(),
        "claude",
        listener.endpoint(),
        json!({
            "statuslineChain": {
                "command": "[Console]::Out.Write([Console]::In.ReadToEnd())",
                "fallbackShell": shell,
            }
        }),
    );
    let input = b"{\"cost\": {}}\r\n";
    // The statusline chain has a 300 ms budget (11 §2.3) and a cold PowerShell start can overrun
    // it on a busy runner, which yields empty output. This test is about stdin passing, so the
    // first runs only warm PowerShell up; the last one must match.
    let mut out = Vec::new();
    for _ in 0..3 {
        out = relay(&path, "claude", "statusline", input);
        if out == input {
            break;
        }
    }
    assert_eq!(out, input);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "VT-13: run on an idle performance host"]
async fn relay_latency() {
    let root = TempDir::new().expect("create isolated test data dir");
    let listener = HookListener::bind("gemini", None, |_| None).expect("bind benchmark receiver");
    let path = cfg(root.path(), "gemini", listener.endpoint(), json!({}));
    let mut times = Vec::new();
    for _ in 0..60 {
        let start = Instant::now();
        assert_eq!(
            relay(&path, "gemini", "SessionStart", br#"{"session_id":"test"}"#),
            b"{}"
        );
        times.push(start.elapsed());
    }
    times.sort_unstable();
    let p95 = times[56];
    println!("VT-13 relay process start to exit p95: {p95:?}");
    assert!(p95 <= Duration::from_millis(50));
}

#[test]
fn gemini_hook_without_a_config_path_answers_empty_json() {
    // Outside a Switchbay session the machine-wide hook has no SWITCHBAY_HOOK_CFG (11 §4.6).
    for args in [
        vec!["gemini", "SessionStart", "--cfg"],
        vec!["gemini", "SessionStart", "--cfg", ""],
        vec!["gemini", "SessionStart", "--cfg", "relative/hook.json"],
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_switchbay-hook"))
            .args(&args)
            .env_remove("SWITCHBAY_SESSION_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start relay");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(b"{}")
            .expect("write");
        let out = child.wait_with_output().expect("collect");
        assert!(out.status.success(), "{args:?}");
        assert_eq!(out.stdout, b"{}", "{args:?}");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{args:?}");
    }
}

#[test]
fn protocol_flag_reports_the_relay_protocol() {
    // The daemon compares this answer with the installed relay's instead of comparing bytes, so a
    // rebuild does not make the machine-wide Gemini hooks stale (11 §4.6).
    let out = Command::new(env!("CARGO_BIN_EXE_switchbay-hook"))
        .arg("--protocol")
        .output()
        .expect("run relay");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "switchbay-hook-protocol 1\n"
    );
}

#[test]
fn relay_latency_stays_within_a_loose_budget() {
    // Every agent hook pays this cost, so a regression here slows every tool call. The ceilings are
    // deliberately loose for shared CI runners; they catch order-of-magnitude regressions only.
    let mut times = Vec::new();
    for _ in 0..30 {
        let start = std::time::Instant::now();
        let out = Command::new(env!("CARGO_BIN_EXE_switchbay-hook"))
            .args(["gemini", "SessionStart", "--cfg"])
            .stdin(Stdio::null())
            .output()
            .expect("run relay");
        assert!(out.status.success());
        times.push(start.elapsed());
    }
    times.sort();
    let (p50, p95) = (times[times.len() / 2], times[times.len() * 95 / 100]);
    assert!(p50 < Duration::from_millis(300), "relay p50 {p50:?}");
    assert!(p95 < Duration::from_millis(1500), "relay p95 {p95:?}");
}
