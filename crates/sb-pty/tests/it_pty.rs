//! Integration tests for `sb_pty::direct` (`DirectConptyBackend`, `C-03`, `IT-PTY-01..10`).

#![allow(missing_docs)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use sb_pty::direct::{ConsoleHost, JobDrainOutcome, JobHandle, PtySize, SpawnRequest, spawn};
use sb_pty::probe::list_descendant_pids;
use sb_pty::quote::{cmd_shim_command_line, quote_msvcrt};
use sb_pty::shim::find_exe_on_path;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn node_exe() -> PathBuf {
    let path_env = std::env::var("PATH").unwrap_or_default();
    find_exe_on_path("node", &path_env).expect("node.exe on PATH")
}

// Tear down the job before TempDir removes the child's current directory, including
// when an assertion unwinds before the test reaches its explicit close.
struct PtyCleanup<'a> {
    job: &'a JobHandle,
    closer: Option<Box<dyn FnOnce() + Send>>,
}

impl<'a> PtyCleanup<'a> {
    fn new(job: &'a JobHandle, closer: Box<dyn FnOnce() + Send>) -> Self {
        Self {
            job,
            closer: Some(closer),
        }
    }

    fn close(&mut self) {
        if let Some(closer) = self.closer.take() {
            closer();
        }
    }
}

impl Drop for PtyCleanup<'_> {
    fn drop(&mut self) {
        if self.job.drain_until_empty(Duration::ZERO) != JobDrainOutcome::Empty {
            let _ = self.job.terminate();
            let _ = self.job.drain_until_empty(Duration::from_secs(5));
        }
        self.close();
    }
}

fn wait_for_tree_pids(log_path: &Path, expected_kids: usize, timeout: Duration) -> Vec<u32> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(raw) = std::fs::read_to_string(log_path) {
            for line in raw.lines() {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                    continue;
                };
                if v.get("ev").and_then(serde_json::Value::as_str) == Some("tree")
                    && let Some(kids) = v.get("kids").and_then(serde_json::Value::as_array)
                    && kids.len() >= expected_kids
                {
                    let mut pids = Vec::with_capacity(1 + kids.len());
                    if let Some(root_pid) = v.get("pid").and_then(serde_json::Value::as_u64)
                        && let Ok(p) = u32::try_from(root_pid)
                    {
                        pids.push(p);
                    }
                    for k in kids {
                        if let Some(p) = k.as_u64().and_then(|n| u32::try_from(n).ok()) {
                            pids.push(p);
                        }
                    }
                    return pids;
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for tree with {expected_kids} kids in {}",
            log_path.display()
        );
        thread::sleep(Duration::from_millis(30));
    }
}

fn is_pid_alive(pid: u32) -> bool {
    let all = sb_pty::probe::list_descendant_pids(0);
    // Use `list_descendant_pids` snapshot? Wait — `0` returns direct children of Idle! Check via OpenProcess!
    let _ = all;
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()),
        Err(_) => false,
    }
}

#[test]
fn it_pty_01_direct_spawn_echo_exit_code_and_no_startup_cpr() {
    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty01-")
        .tempdir()
        .expect("create temp dir");
    let node = node_exe();
    let script = dir.path().join("echo.js");
    std::fs::write(
        &script,
        r#"
process.stdout.write("HELLO_DIRECT\r\n");
process.stdin.setEncoding("utf8");
process.stdin.on("data", (d) => {
  if (d.includes("PING")) {
    process.stdout.write("PONG_DIRECT\r\n");
    process.exit(42);
  }
});
setTimeout(() => process.exit(9), 5000);
"#,
    )
    .expect("write echo.js");

    let cmdline = format!(
        "{} {}",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(script.to_str().expect("utf8"))
    );
    let spawned = spawn(SpawnRequest {
        program: node,
        cmdline: OsString::from(cmdline),
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        size: PtySize { cols: 80, rows: 24 },
    })
    .expect("direct spawn");

    let mut cleanup = PtyCleanup::new(&spawned.job, spawned.closer);
    assert_eq!(spawned.host, ConsoleHost::Inbox);
    let mut reader = spawned.reader;
    let mut writer = spawned.writer;

    let reader_join = thread::spawn(move || {
        let mut all = Vec::new();
        let mut buf = [0_u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n]);
        }
        all
    });

    // Give child a moment to print banner, then send PING.
    thread::sleep(Duration::from_millis(250));
    writer.write_all(b"PING\r").expect("write PING");
    writer.flush().expect("flush");

    assert!(
        spawned.process.wait(Duration::from_secs(5)).expect("wait"),
        "child should exit"
    );
    assert_eq!(spawned.process.process_exit_code().expect("exit code"), 42);
    assert_eq!(
        spawned.job.drain_until_empty(Duration::from_millis(500)),
        JobDrainOutcome::Empty
    );

    cleanup.close();
    drop(writer);
    let output = reader_join.join().expect("reader join");
    let out_str = String::from_utf8_lossy(&output);
    assert!(out_str.contains("HELLO_DIRECT"), "output={out_str:?}");
    assert!(out_str.contains("PONG_DIRECT"), "output={out_str:?}");
    assert!(
        !out_str.contains("\x1b[6n"),
        "must not request startup CPR with flags 0x2: {out_str:?}"
    );
}

#[test]
fn it_pty_03_direct_ctrl_c_cooked_and_raw() {
    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty03-")
        .tempdir()
        .expect("create temp dir");
    let shim = repo_root().join("spikes/fake-agent/npm-prefix/fakeagent.cmd");
    let sig_log = dir.path().join("sig.log");

    let cmdline = cmd_shim_command_line(
        &shim,
        &[
            "sig".to_string(),
            sig_log.to_string_lossy().into_owned(),
            "cooked".to_string(),
            "5".to_string(),
        ],
        false,
    )
    .expect("shim cmd");
    let cmd_exe =
        find_exe_on_path("cmd", &std::env::var("PATH").unwrap_or_default()).expect("cmd.exe");

    let spawned = spawn(SpawnRequest {
        program: cmd_exe,
        cmdline: OsString::from(cmdline),
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        size: PtySize { cols: 80, rows: 24 },
    })
    .expect("spawn shim");

    let mut cleanup = PtyCleanup::new(&spawned.job, spawned.closer);
    let mut reader = spawned.reader;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let rj = thread::spawn(move || {
        let mut all = Vec::new();
        let mut signaled = false;
        let mut buf = [0_u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n]);
            if !signaled && all.windows(5).any(|w| w == b"READY") {
                signaled = true;
                let _ = ready_tx.send(());
            }
        }
        all
    });

    ready_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("child reached READY");
    let mut writer = spawned.writer;
    writer.write_all(b"\x03").expect("send Ctrl+C");
    let _ = spawned.process.wait(Duration::from_secs(5)).expect("wait");
    cleanup.close();
    drop(writer);
    let _out = rj.join().expect("reader join");

    let log = std::fs::read_to_string(&sig_log).expect("read sig.log");
    assert!(log.contains("SIGINT"), "expected SIGINT in log: {log}");
}

#[test]
fn it_pty_03_direct_raw_mode_receives_ctrl_c_byte() {
    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty03-raw-")
        .tempdir()
        .expect("create temp dir");
    let raw_log = dir.path().join("raw.log");
    let node = node_exe();
    let fake_js = repo_root().join("spikes/fake-agent/fake-agent.js");
    let raw_cmd = format!(
        "{} {} sig {} raw 4",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(fake_js.to_str().expect("utf8")),
        quote_msvcrt(raw_log.to_str().expect("utf8")),
    );
    let raw_spawned = spawn(SpawnRequest {
        program: node,
        cmdline: OsString::from(raw_cmd),
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        size: PtySize { cols: 80, rows: 24 },
    })
    .expect("spawn raw sig");
    let mut cleanup = PtyCleanup::new(&raw_spawned.job, raw_spawned.closer);
    let mut raw_reader = raw_spawned.reader;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let reader_handle = thread::spawn(move || {
        let mut all = Vec::new();
        let mut signaled = false;
        let mut buf = [0_u8; 4096];
        while let Ok(n) = raw_reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n]);
            if !signaled && all.windows(5).any(|w| w == b"READY") {
                signaled = true;
                let _ = ready_tx.send(());
            }
        }
    });
    ready_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("raw reached READY");
    let mut raw_writer = raw_spawned.writer;
    raw_writer.write_all(b"\x03").expect("send 0x03");
    thread::sleep(Duration::from_millis(200));
    raw_spawned.job.terminate().expect("terminate raw");
    cleanup.close();
    drop(raw_writer);
    let _ = reader_handle.join();
    let raw_contents = std::fs::read_to_string(&raw_log).expect("read raw.log");
    assert!(
        raw_contents.contains("\"hex\":\"03\""),
        "raw mode must receive 0x03 verbatim: {raw_contents}"
    );
    assert!(
        !raw_contents.contains("SIGINT"),
        "raw mode must not turn 0x03 into SIGINT: {raw_contents}"
    );
}

#[test]
fn it_pty_04_kill_tree_with_detached_grandchild_zero_orphans() {
    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty04-tree-")
        .tempdir()
        .expect("create temp dir");
    let node = node_exe();
    let fake_js = repo_root().join("spikes/fake-agent/fake-agent.js");
    let tree_log = dir.path().join("tree.log");
    let cmdline = format!(
        "{} {} tree {} 3",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(fake_js.to_str().expect("utf8")),
        quote_msvcrt(tree_log.to_str().expect("utf8")),
    );

    let spawned = spawn(SpawnRequest {
        program: node,
        cmdline: OsString::from(cmdline),
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        size: PtySize { cols: 80, rows: 24 },
    })
    .expect("spawn tree");

    let mut cleanup = PtyCleanup::new(&spawned.job, spawned.closer);
    let mut reader = spawned.reader;
    let rj = thread::spawn(move || {
        let mut buf = [0_u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
        }
    });

    // `fake-agent.js tree` emits an `"ev":"tree","kids":[...]` JSON line with 3 child PIDs (1 detached).
    let pids = wait_for_tree_pids(&tree_log, 3, Duration::from_secs(5));
    let before = list_descendant_pids(spawned.pid);
    assert!(!before.is_empty(), "expected descendants before kill");

    spawned.job.terminate().expect("terminate job");
    assert_eq!(
        spawned.job.drain_until_empty(Duration::from_secs(2)),
        JobDrainOutcome::Empty
    );
    cleanup.close();
    drop(spawned.writer);
    let _ = rj.join();

    thread::sleep(Duration::from_millis(150));
    assert!(
        list_descendant_pids(spawned.pid).is_empty(),
        "0 descendants may survive job termination"
    );
    for pid in pids {
        assert!(!is_pid_alive(pid), "detached/child PID {pid} survived");
    }
}

#[test]
fn it_pty_04_daemon_crash_mid_session_closes_job_and_tree() {
    if let Ok(log_str) = std::env::var("SB_CRASH_DAEMON_LOG") {
        let dir = PathBuf::from(std::env::var("SB_CRASH_DAEMON_DIR").expect("dir"));
        let node = node_exe();
        let fake_js = repo_root().join("spikes/fake-agent/fake-agent.js");
        let tree_log = PathBuf::from(log_str);
        let cmdline = format!(
            "{} {} tree {} 3",
            quote_msvcrt(node.to_str().expect("utf8")),
            quote_msvcrt(fake_js.to_str().expect("utf8")),
            quote_msvcrt(tree_log.to_str().expect("utf8")),
        );
        let spawned = spawn(SpawnRequest {
            program: node,
            cmdline: OsString::from(cmdline),
            cwd: dir,
            env: BTreeMap::new(),
            size: PtySize { cols: 80, rows: 24 },
        })
        .expect("spawn inside crashing daemon");
        let _reader = spawned.reader;
        // Wait until root + 3 children (incl. detached) are running, then abort process abruptly!
        let _pids = wait_for_tree_pids(&tree_log, 3, Duration::from_secs(5));
        // Abrupt crash without calling terminate() or closer(): OS closes job handle -> KILL_ON_JOB_CLOSE.
        std::process::abort();
    }

    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty04-crash-")
        .tempdir()
        .expect("create temp dir");
    let tree_log = dir.path().join("crash-tree.log");
    let exe = std::env::current_exe().expect("current test exe");
    let out = Command::new(exe)
        .args([
            "--exact",
            "it_pty_04_daemon_crash_mid_session_closes_job_and_tree",
        ])
        .env("SB_CRASH_DAEMON_LOG", &tree_log)
        .env("SB_CRASH_DAEMON_DIR", dir.path())
        .output()
        .expect("spawn crash daemon helper");
    assert!(
        !out.status.success(),
        "helper daemon must terminate via abort()"
    );

    let pids = wait_for_tree_pids(&tree_log, 3, Duration::from_secs(2));
    thread::sleep(Duration::from_millis(250));
    for pid in pids {
        assert!(
            !is_pid_alive(pid),
            "process PID {pid} leaked after simulated daemon crash"
        );
    }
}

#[test]
fn it_pty_resize_during_heavy_output() {
    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty-resize-")
        .tempdir()
        .expect("create temp dir");
    let node = node_exe();
    let script = dir.path().join("flood.js");
    std::fs::write(
        &script,
        r#"
for (let i = 0; i < 6000; i++) {
  process.stdout.write(`LINE_${i}_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\r\n`);
}
process.stdout.write("FLOOD_COMPLETE\r\n");
"#,
    )
    .expect("write flood.js");

    let cmdline = format!(
        "{} {}",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(script.to_str().expect("utf8"))
    );
    let spawned = spawn(SpawnRequest {
        program: node,
        cmdline: OsString::from(cmdline),
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        size: PtySize { cols: 80, rows: 24 },
    })
    .expect("spawn flood");

    let mut cleanup = PtyCleanup::new(&spawned.job, spawned.closer);
    let mut reader = spawned.reader;
    let rj = thread::spawn(move || {
        let mut all = Vec::new();
        let mut buf = vec![0_u8; 65_536];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n]);
        }
        all
    });

    for step in 0..20_u16 {
        let cols = 80 + (step % 5) * 10;
        let rows = 24 + (step % 4) * 5;
        (spawned.resizer)(PtySize { cols, rows }).expect("resize during heavy output");
        thread::sleep(Duration::from_millis(10));
    }

    assert!(spawned.process.wait(Duration::from_secs(10)).expect("wait"));
    assert_eq!(spawned.process.process_exit_code().expect("code"), 0);
    cleanup.close();
    drop(spawned.writer);
    let out = rj.join().expect("reader join");
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("FLOOD_COMPLETE"), "missing end marker");
}

#[test]
fn it_pty_close_on_separate_thread_never_deadlocks_sc_h07() {
    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty-close-sc-h07-")
        .tempdir()
        .expect("create temp dir");
    let node = node_exe();
    let script = dir.path().join("noisy.js");
    std::fs::write(
        &script,
        r#"
setInterval(() => {
  process.stdout.write("NOISY_TICK_0123456789\r\n");
}, 15);
setTimeout(() => process.exit(0), 2000);
"#,
    )
    .expect("write noisy.js");

    let cmdline = format!(
        "{} {}",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(script.to_str().expect("utf8"))
    );
    let spawned = spawn(SpawnRequest {
        program: node,
        cmdline: OsString::from(cmdline),
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        size: PtySize { cols: 80, rows: 24 },
    })
    .expect("spawn noisy");

    let mut cleanup = PtyCleanup::new(&spawned.job, spawned.closer);
    let mut reader = spawned.reader;
    let rj = thread::spawn(move || {
        let mut total = 0_usize;
        let mut buf = [0_u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            total += n;
        }
        total
    });

    thread::sleep(Duration::from_millis(150));
    // Close ConPTY while child is still emitting & reader drains concurrently (`04 §1.3`).
    let t0 = Instant::now();
    cleanup.close();
    let close_elapsed = t0.elapsed();
    assert!(
        close_elapsed < Duration::from_secs(5),
        "ClosePseudoConsole deadlocked / took {close_elapsed:?}"
    );
    spawned.job.terminate().expect("terminate after close");
    drop(spawned.writer);
    let bytes = rj.join().expect("reader reached clean EOF");
    assert!(bytes > 0, "expected streamed bytes before close EOF");
}

#[test]
fn it_pty_10_stdio_isolation_parent_stdout_untouched() {
    if let Ok(cwd_str) = std::env::var("SB_STDIO_ISO_DIR") {
        let dir = PathBuf::from(cwd_str);
        let node = node_exe();
        let script = dir.join("marker.js");
        std::fs::write(
            &script,
            r#"process.stdout.write("CONPTY_ONLY_MARKER_771\r\n"); setTimeout(() => process.exit(0), 100);"#,
        )
        .expect("write marker.js");
        let cmdline = format!(
            "{} {}",
            quote_msvcrt(node.to_str().expect("utf8")),
            quote_msvcrt(script.to_str().expect("utf8"))
        );
        let spawned = spawn(SpawnRequest {
            program: node,
            cmdline: OsString::from(cmdline),
            cwd: dir,
            env: BTreeMap::new(),
            size: PtySize { cols: 80, rows: 24 },
        })
        .expect("spawn isolated");
        let mut cleanup = PtyCleanup::new(&spawned.job, spawned.closer);
        let mut reader = spawned.reader;
        let rj = thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = reader.read_to_end(&mut buf);
            buf
        });
        assert!(spawned.process.wait(Duration::from_secs(5)).expect("wait"));
        cleanup.close();
        drop(spawned.writer);
        let bytes = rj.join().expect("reader join");
        let s = String::from_utf8_lossy(&bytes);
        assert!(s.contains("CONPTY_ONLY_MARKER_771"), "pty={s:?}");
        return;
    }

    let dir = tempfile::Builder::new()
        .prefix("sb-itpty-itpty10-stdio-")
        .tempdir()
        .expect("create temp dir");
    let redirected_out = dir.path().join("parent_stdout.txt");
    let out_file = std::fs::File::create(&redirected_out).expect("create out");
    let err_file = out_file.try_clone().expect("clone err");

    let exe = std::env::current_exe().expect("test exe");
    let status = Command::new(exe)
        .args([
            "--exact",
            "it_pty_10_stdio_isolation_parent_stdout_untouched",
        ])
        .env("SB_STDIO_ISO_DIR", dir.path())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file))
        .status()
        .expect("run stdio child");
    assert!(status.success(), "child isolation test failed: {status}");

    let leaked = std::fs::read_to_string(&redirected_out).unwrap_or_default();
    assert!(
        !leaked.contains("CONPTY_ONLY_MARKER_771"),
        "ConPTY child output leaked into parent redirected stdout/stderr: {leaked:?}"
    );
}
