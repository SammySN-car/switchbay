//! `IT-PTY-09` (`VT-06`): Real `ConPTY` `Ctrl+Break` / `Ctrl+C` delivery via out-of-proc group-0 helper (`s11.ps1`).

use sb_pty::probe::{ProbeConfig, ProbeSession};
use sb_pty::quote::{cmd_shim_command_line, quote_msvcrt};
use sb_pty::shim::{ParsedNpmShim, find_exe_on_path, parse_npm_shim};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-it09-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn run_ctrl_helper(
    pid: u32,
    event: &str,
    group: u32,
    real_handler: bool,
) -> std::process::ExitStatus {
    let probe = env!("CARGO_BIN_EXE_conpty-probe");
    Command::new(probe)
        .args([
            "ctrl",
            "--pid",
            &pid.to_string(),
            "--event",
            event,
            "--group",
            &group.to_string(),
            "--self-handler",
            if real_handler { "1" } else { "0" },
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
        .status()
        .expect("run conpty-probe ctrl helper")
}

#[test]
fn it_pty_09_ctrl_break_and_ctrl_c_via_group0_helper() {
    let dir = unique_temp_dir("it-pty-09");
    let fake_agent = env!("CARGO_BIN_EXE_fake-agent");

    // 1. Direct child + CTRL_BREAK + group 0 -> agent receives SIG:SIGBREAK, helper exits 0.
    {
        let mut session = ProbeSession::spawn(&ProbeConfig {
            command_line: format!("{} sig", quote_msvcrt(fake_agent)),
            conpty_flags: 2,
            suspended: true,
            new_group: false,
            ..ProbeConfig::default()
        })
        .expect("spawn fake-agent sig");

        assert!(session.wait_for_output(b"SIG_READY", Duration::from_secs(4)));
        let st = run_ctrl_helper(session.pid(), "break", 0, true);
        assert!(st.success(), "ctrl break group 0 helper exited {st:?}");
        let res = session.close_and_collect(Duration::from_secs(4));
        let out = String::from_utf8_lossy(&res.output);
        assert!(
            out.contains("SIG:SIGBREAK"),
            "expected SIG:SIGBREAK in {out:?}"
        );
    }

    // 2. Direct child + CTRL_C + group 0 -> agent receives SIG:SIGINT, helper exits 0.
    {
        let mut session = ProbeSession::spawn(&ProbeConfig {
            command_line: format!("{} sig", quote_msvcrt(fake_agent)),
            conpty_flags: 2,
            suspended: true,
            new_group: false,
            ..ProbeConfig::default()
        })
        .expect("spawn fake-agent sig");

        assert!(session.wait_for_output(b"SIG_READY", Duration::from_secs(4)));
        let st = run_ctrl_helper(session.pid(), "c", 0, true);
        assert!(st.success(), "ctrl c group 0 helper exited {st:?}");
        let res = session.close_and_collect(Duration::from_secs(4));
        let out = String::from_utf8_lossy(&res.output);
        assert!(out.contains("SIG:SIGINT"), "expected SIG:SIGINT in {out:?}");
    }

    // 3. Direct child WITHOUT CREATE_NEW_PROCESS_GROUP + CTRL_BREAK with group = pid -> helper fails (err 87).
    {
        let mut session = ProbeSession::spawn(&ProbeConfig {
            command_line: format!("{} sig", quote_msvcrt(fake_agent)),
            conpty_flags: 2,
            suspended: true,
            new_group: false,
            ..ProbeConfig::default()
        })
        .expect("spawn fake-agent sig");

        assert!(session.wait_for_output(b"SIG_READY", Duration::from_secs(4)));
        let pid = session.pid();
        let st = run_ctrl_helper(pid, "break", pid, true);
        assert!(
            !st.success(),
            "expected GenerateConsoleCtrlEvent(group=pid) to fail for non-leader"
        );
        session.terminate_job();
        let _ = session.close_and_collect(Duration::from_secs(2));
    }

    // 4. npm cmd shim (`cmd` mode -> node) + CTRL_BREAK + group 0 -> SIGBREAK reaches node.
    {
        let shim = repo_root().join("spikes/fake-agent/npm-prefix/fakeagent.cmd");
        let shim_text = std::fs::read_to_string(&shim).expect("read fakeagent.cmd");
        let path_env = std::env::var("PATH").unwrap_or_default();
        assert!(matches!(
            parse_npm_shim(&shim_text, &shim, &path_env),
            ParsedNpmShim::Node { .. }
        ));
        let _node = find_exe_on_path("node", &path_env).expect("node on PATH");
        let log_path = dir.join("shim-break.log");
        let cmd = cmd_shim_command_line(
            &shim,
            &[
                "sig".to_string(),
                log_path.to_string_lossy().into_owned(),
                "cooked".to_string(),
                "5".to_string(),
            ],
            false,
        )
        .expect("shim cmd");

        let mut session = ProbeSession::spawn(&ProbeConfig {
            command_line: cmd,
            conpty_flags: 2,
            suspended: true,
            new_group: false,
            ..ProbeConfig::default()
        })
        .expect("spawn shim sig");

        assert!(session.wait_for_output(b"READY", Duration::from_secs(4)));
        let st = run_ctrl_helper(session.pid(), "break", 0, true);
        assert!(st.success(), "shim ctrl break helper failed: {st:?}");
        let _ = session.close_and_collect(Duration::from_secs(4));
        let log_str = std::fs::read_to_string(&log_path).expect("read shim-break.log");
        assert!(
            log_str.contains("SIGBREAK"),
            "expected SIGBREAK in shim log: {log_str}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
