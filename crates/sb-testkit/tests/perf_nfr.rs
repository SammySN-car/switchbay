#![cfg(windows)]
//! V-01 performance suite, daemon side of NFR-001 … NFR-012 (`01 §5`). Each test prints one
//! `PERF <id> <value> <unit> target <target>` line and asserts the target.
//!
//! The tests are ignored in the normal run because they time real processes and a busy CI
//! runner can miss a target without a regression. Run them with `tests/perf/run.ps1`, which
//! also covers the UI side (NFR-003, NFR-006, NFR-012) through the E2E harness. NFR-005
//! (E2E-07), NFR-011 (IT-PTY-08) and NFR-012's daemon half (IT-PTY-07) are existing tests.

mod common;

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{
    Client, Daemon, Host, Preset, launch_params, notification_of, toml_lit, write_script,
};
use sb_daemon::paths::SwitchbayPaths;
use sb_ipc::frame::Frame;
use sb_store::{Store, WriteOp};
use serde_json::{Value, json};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const WAIT: Duration = Duration::from_secs(30);
const MIB: f64 = 1024.0 * 1024.0;

fn report(id: &str, value: f64, unit: &str, target: &str) {
    println!("PERF {id} {value:.2} {unit} target {target}");
}

/// Private working set of `pid` in bytes (Task Manager's "Memory" column).
fn private_working_set(pid: u32) -> f64 {
    // SAFETY: the handle is checked, the counters struct is sized by `cb`, and the handle is
    // closed before returning.
    unsafe {
        let handle =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).expect("open daemon");
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX2>()).expect("size"),
            ..Default::default()
        };
        GetProcessMemoryInfo(
            handle,
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
        .expect("memory info");
        let _ = CloseHandle(handle);
        #[allow(clippy::cast_precision_loss)]
        let bytes = counters.PrivateWorkingSetSize as f64;
        bytes
    }
}

/// Kernel + user CPU time of `pid`.
fn cpu_time(pid: u32) -> Duration {
    // SAFETY: as above; the FILETIME out-params are valid for the call.
    unsafe {
        let handle =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).expect("open daemon");
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        GetProcessTimes(
            handle,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
        .expect("process times");
        let _ = CloseHandle(handle);
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
    }
}

/// Settled private working set: the lowest of a few samples after a short pause, so a
/// transient allocation spike is not counted.
async fn settled_memory(pid: u32) -> f64 {
    let mut low = f64::MAX;
    for _ in 0..5 {
        tokio::time::sleep(Duration::from_millis(400)).await;
        low = low.min(private_working_set(pid));
    }
    low
}

fn percentile(samples: &mut [Duration], pct: usize) -> Duration {
    samples.sort();
    let index = (samples.len() * pct).div_ceil(100).saturating_sub(1);
    samples[index.min(samples.len() - 1)]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// NFR-001 (idle RAM ≤ 30 MB), NFR-002 (≤ 15 MB per idle session with 10k lines of
/// scrollback) and NFR-004 (8 idle sessions ≤ 0.5 % of one core over 60 s).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "perf suite: tests/perf/run.ps1"]
async fn perf_nfr001_002_004_daemon_memory_and_idle_cpu() {
    let temp = tempfile::Builder::new()
        .prefix("sb-perf-ram-")
        .tempdir()
        .expect("temp");
    let lines = temp.path().join("lines.txt");
    let mut text = String::new();
    for i in 0..10_000 {
        let _ = write!(
            text,
            "scrollback line {i:05} the quick brown fox jumps over the lazy dog 0123456789\r\n"
        );
    }
    text.push_str("SCROLLBACK_DONE\r\n");
    std::fs::write(&lines, text).expect("lines");
    let script = write_script(
        temp.path(),
        "idle.json",
        &json!([
            {"type":"print_file","path":lines.to_string_lossy()},
            {"type":"sleep","ms":600_000},
        ]),
    );
    let script_s = script.to_string_lossy().into_owned();
    let presets = [Preset {
        id: "idle",
        command: "fake-agent",
        args: &["--script", &script_s],
        resume_args: &[],
        initial_prompt_args: &[],
    }];
    let daemon = Daemon::start_configured(temp, Host::OpenConsole, &presets, "");
    let pid = daemon.pid();
    let mut ui = daemon.client().await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let idle = settled_memory(pid).await;
    report("NFR-001", idle / MIB, "MiB", "<=30");

    let mut ids = Vec::new();
    for _ in 0..8 {
        let launched = ui
            .rpc("session.launch", launch_params("idle", &daemon.work))
            .await;
        ids.push(
            launched["session"]["sessionId"]
                .as_str()
                .expect("id")
                .to_owned(),
        );
    }
    for id in &ids {
        ui.wait_screen(id, "SCROLLBACK_DONE", WAIT).await;
    }
    let loaded = settled_memory(pid).await;
    let per_session = (loaded - idle) / 8.0;
    report("NFR-002", per_session / MIB, "MiB/session", "<=15");

    let before = cpu_time(pid);
    let window = Duration::from_secs(60);
    tokio::time::sleep(window).await;
    let used = cpu_time(pid).saturating_sub(before);
    let share = used.as_secs_f64() / window.as_secs_f64() * 100.0;
    report("NFR-004", share, "%core", "<=0.5");

    for id in &ids {
        ui.rpc("session.kill", json!({"sessionId": id})).await;
    }
    assert!(idle <= 30.0 * MIB, "NFR-001: idle {:.1} MiB", idle / MIB);
    assert!(
        per_session <= 15.0 * MIB,
        "NFR-002: {:.1} MiB per session",
        per_session / MIB
    );
    assert!(share <= 0.5, "NFR-004: {share:.3} % of one core");
}

/// NFR-007: daemon cold start to pipe listening ≤ 300 ms p95 over 20 starts. The clock runs
/// from process spawn to `daemon.json`, which the daemon writes after the pipe is bound; the
/// first authenticated hello is reported alongside. Each start uses a fresh data directory.
/// One warm-up start runs first and is not counted: the first execution of a newly written
/// exe is held by the antivirus scan (about 2 s here), which is install-time cost, not
/// daemon start-up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "perf suite: tests/perf/run.ps1"]
// The lock only serialises daemons across tests in this binary, like `Daemon`'s own guard.
#[allow(clippy::await_holding_lock)]
async fn perf_nfr007_daemon_cold_start() {
    common::assert_test_overrides_compiled_in();
    let _guard = common::DAEMON_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = tempfile::Builder::new()
        .prefix("sb-perf-start-")
        .tempdir()
        .expect("temp");
    let exe = temp.path().join("switchbayd.exe");
    std::fs::copy(common::workspace_bin("sb-daemon", "switchbayd"), &exe).expect("copy daemon");
    let mut listening = Vec::new();
    let mut hello = Vec::new();
    for run in 0..21 {
        let data = temp.path().join(format!("run{run}"));
        std::fs::create_dir_all(&data).expect("data dir");
        let paths = SwitchbayPaths::from_data_dir(data.clone());
        let spawned = Instant::now();
        let mut child = std::process::Command::new(&exe)
            .env("SWITCHBAY_DATA_DIR", &data)
            .args(["--started-by", "manual"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn switchbayd");
        let meta = loop {
            if let Ok(meta) = paths.read_daemon_json() {
                break meta;
            }
            assert!(spawned.elapsed() < WAIT, "daemon.json never appeared");
            std::thread::sleep(Duration::from_millis(1));
        };
        let ready = spawned.elapsed();
        let mut client = sb_ipc::pipe::IpcClient::connect_with_retry(
            &meta.pipe,
            None,
            sb_ipc::pipe::DEFAULT_HELLO_TIMEOUT,
        )
        .await
        .expect("connect");
        client
            .hello(&meta.token, sb_protocol::ClientKind::Ui)
            .await
            .expect("hello");
        let greeted = spawned.elapsed();
        drop(client);
        let _ = child.kill();
        let _ = child.wait();
        if run > 0 {
            listening.push(ready);
            hello.push(greeted);
        }
    }
    let p95 = percentile(&mut listening, 95);
    report("NFR-007", ms(p95), "ms p95", "<=300");
    report(
        "NFR-007-hello",
        ms(percentile(&mut hello, 95)),
        "ms p95",
        "(info)",
    );
    assert!(p95 <= Duration::from_millis(300), "NFR-007: p95 {p95:?}");
}

async fn subscribe_sessions(ui: &mut Client) {
    ui.rpc("daemon.subscribe", json!({"topics":["sessions"]}))
        .await;
    ui.pending.clear();
}

/// Waits for a `session.stateChanged` of `sid` to `state` (`03 §6.3`).
async fn state_update(ui: &mut Client, sid: &str, state: &str) -> Value {
    ui.notification("session.stateChanged", WAIT, |p| {
        p["sessionId"] == sid && p["state"]["state"] == state
    })
    .await
}

fn post_hook(endpoint: &str, event: &str, payload: &Value) {
    let (addr, path) = endpoint
        .strip_prefix("http://")
        .and_then(|r| r.split_once('/'))
        .expect("endpoint");
    let body = payload.to_string();
    let mut socket = TcpStream::connect(addr).expect("hook connect");
    write!(
        socket,
        "POST /{path}/claude/{event} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("hook post");
    let mut reply = String::new();
    socket.read_to_string(&mut reply).expect("hook reply");
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
}

async fn store_profile(data: &Path, profile: &str, claude: Option<&Path>, codex: Option<&Path>) {
    let store =
        Store::open(&SwitchbayPaths::from_data_dir(data.to_owned()).db_path()).expect("store");
    store
        .writer()
        .try_send(WriteOp::UpsertProfile {
            profile_id: profile.into(),
            name: "Perf".into(),
            color: "#123456".into(),
            claude_config_dir: claude.map(|p| p.to_string_lossy().into_owned()),
            codex_home: codex.map(|p| p.to_string_lossy().into_owned()),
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

/// NFR-008: hook received → state change published to the UI ≤ 150 ms p95, ≤ 400 ms p99
/// (daemon side: HTTP POST sent → `session.stateChanged` received on the pipe; 100 samples).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "perf suite: tests/perf/run.ps1"]
async fn perf_nfr008_hook_to_session_update() {
    let temp = tempfile::Builder::new()
        .prefix("sb-perf-hook-")
        .tempdir()
        .expect("temp");
    let config_dir = temp.path().join("claude-config");
    std::fs::create_dir_all(&config_dir).expect("config dir");
    let script = temp.path().join("script.json");
    std::fs::write(&script, r#"[{"sleep":600000}]"#).expect("script");
    let profile = "prf_01JF3Z8Q4W5N6P7R8S9T0PERF1";
    store_profile(temp.path(), profile, Some(&config_dir), None).await;
    let config = format!(
        "\n[agents.claude]\npath = {}\n[agents.claude.env]\nSB_TESTKIT_CLAUDE_SCRIPT = {}\nSB_TESTKIT_CLAUDE_AGENTS_JSON = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-claude")),
        toml_lit(&script.to_string_lossy()),
        toml_lit(&temp.path().join("agents.json").to_string_lossy()),
    );
    let daemon = Daemon::start_configured(temp, Host::OpenConsole, &[], &config);
    let mut ui = daemon.client().await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"claude","cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30}}),
        )
        .await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("sid")
        .to_owned();
    let native = launched["session"]["agentSessionId"]
        .as_str()
        .expect("native")
        .to_owned();
    let cfg: Value = serde_json::from_slice(
        &std::fs::read(
            daemon
                .data_dir()
                .join("run/sessions")
                .join(&sid)
                .join("hook.json"),
        )
        .expect("hook.json"),
    )
    .expect("cfg");
    let endpoint = cfg["endpoint"].as_str().expect("endpoint").to_owned();
    subscribe_sessions(&mut ui).await;
    post_hook(
        &endpoint,
        "SessionStart",
        &json!({"session_id":native,"source":"startup","cwd":daemon.work}),
    );
    state_update(&mut ui, &sid, "idle").await;

    let mut samples = Vec::new();
    for _ in 0..50 {
        for (event, state) in [("UserPromptSubmit", "working"), ("Stop", "done")] {
            ui.pending.clear();
            let sent = Instant::now();
            post_hook(
                &endpoint,
                event,
                &json!({"session_id":native,"prompt":"p","last_assistant_message":"m"}),
            );
            state_update(&mut ui, &sid, state).await;
            samples.push(sent.elapsed());
        }
    }
    let p95 = percentile(&mut samples, 95);
    let p99 = percentile(&mut samples, 99);
    report("NFR-008", ms(p95), "ms p95", "<=150");
    report("NFR-008-p99", ms(p99), "ms p99", "<=400");
    ui.rpc("session.kill", json!({"sessionId": sid})).await;
    assert!(p95 <= Duration::from_millis(150), "NFR-008 p95 {p95:?}");
    assert!(p99 <= Duration::from_millis(400), "NFR-008 p99 {p99:?}");
}

/// NFR-009 (OSC 7501 → state ≤ 100 ms p95) and NFR-010 (keystroke → `ConPTY` write ≤ 10 ms p95
/// inside the daemon). NFR-009 is measured end to end and so includes the keystroke, the
/// agent's read and its OSC write: a key goes in on the terminal stream, the fake Codex
/// answers with an OSC 7501 record, and the clock stops at `session.stateChanged`. NFR-010 is the
/// `session.sendText` round trip, which returns after the daemon's `WriteFile` to the
/// `ConPTY` input pipe, so it bounds the in-daemon time from above.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "perf suite: tests/perf/run.ps1"]
async fn perf_nfr009_010_osc7501_and_keystroke_latency() {
    const ROUNDS: usize = 40;
    let temp = tempfile::Builder::new()
        .prefix("sb-perf-osc-")
        .tempdir()
        .expect("temp");
    let home = temp.path().join("codex-home");
    std::fs::create_dir(&home).expect("codex home");
    let mut steps = vec![json!({"osc7501":{"state":"idle","app":"codex"}})];
    for i in 0..ROUNDS {
        steps.push(json!({"expect_input":{"regex":format!("w{i}x"),"timeout_ms":60_000}}));
        steps.push(json!({"osc7501":{"state":"working","app":"codex"}}));
        steps.push(json!({"expect_input":{"regex":format!("i{i}x"),"timeout_ms":60_000}}));
        steps.push(json!({"osc7501":{"state":"idle","app":"codex"}}));
    }
    steps.push(json!({"sleep":600_000}));
    let script = write_script(temp.path(), "osc.json", &Value::Array(steps));
    let profile = "prf_01JF3Z8Q4W5N6P7R8S9T0PERF2";
    store_profile(temp.path(), profile, None, Some(&home)).await;
    let config = format!(
        "\n[agents.codex]\nintegration = \"tui\"\npath = {}\n[agents.codex.env]\nSB_TESTKIT_CODEX_SCRIPT = {}\n",
        toml_lit(env!("CARGO_BIN_EXE_fake-codex")),
        toml_lit(&script.to_string_lossy()),
    );
    let daemon = Daemon::start_configured(temp, Host::OpenConsole, &[], &config);
    let mut ui = daemon.client().await;
    let launched = ui
        .rpc(
            "session.launch",
            json!({"agent":"codex","cwd":daemon.work,"profileId":profile,"size":{"cols":100,"rows":30}}),
        )
        .await;
    let sid = launched["session"]["sessionId"]
        .as_str()
        .expect("sid")
        .to_owned();
    let attach = ui
        .rpc(
            "term.attach",
            json!({"sessionId":sid,"size":{"cols":100,"rows":30},"resize":true}),
        )
        .await;
    let stream = u32::try_from(attach["streamId"].as_u64().expect("stream")).expect("u32");
    subscribe_sessions(&mut ui).await;
    ui.wait_session(&sid, WAIT, |v| v["session"]["state"]["state"] == "idle")
        .await;

    let mut osc = Vec::new();
    for i in 0..ROUNDS {
        for (token, state) in [
            (format!("w{i}x\r"), "working"),
            (format!("i{i}x\r"), "idle"),
        ] {
            ui.pending
                .retain(|f| notification_of(f, "session.stateChanged").is_none());
            let sent = Instant::now();
            ui.ipc
                .send_term_input(stream, token.into_bytes().into())
                .await
                .expect("term input");
            let got = state_update(&mut ui, &sid, state).await;
            osc.push(sent.elapsed());
            assert_eq!(got["state"]["source"], "osc7501", "{got}");
            // Keep the output window open (flow control) and drop output frames.
            ui.pending
                .retain(|f| !matches!(f, Frame::TermOutput { .. }));
        }
    }
    let osc_p95 = percentile(&mut osc, 95);
    report("NFR-009", ms(osc_p95), "ms p95", "<=100");

    let mut input = Vec::new();
    for _ in 0..200 {
        let sent = Instant::now();
        ui.rpc(
            "session.sendText",
            json!({"sessionId":sid,"text":"k","submit":false}),
        )
        .await;
        input.push(sent.elapsed());
    }
    let input_p95 = percentile(&mut input, 95);
    report("NFR-010", ms(input_p95), "ms p95", "<=10");
    ui.rpc("session.kill", json!({"sessionId": sid})).await;
    assert!(
        osc_p95 <= Duration::from_millis(100),
        "NFR-009 p95 {osc_p95:?}"
    );
    assert!(
        input_p95 <= Duration::from_millis(10),
        "NFR-010 p95 {input_p95:?}"
    );
}
