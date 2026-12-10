//! C-06: a session environment built by `sb_daemon::session::env` launches the real fake-agent
//! in a real `ConPTY`, and the startup Ctrl+C reset (`04 §6`) is unaffected: `\x03` written to
//! the input still reaches the agent as `CTRL_C_EVENT`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sb_daemon::session::env::{
    AdapterEnv, EnvRequest, ProfileEnv, TerminalTheme, build_session_env,
};
use sb_protocol::AgentId;
use sb_pty::quote::quote_msvcrt;
use sb_pty::{HostSelection, PtySize, SpawnRequest, spawn_with_host};

fn wait_for(rx: &mpsc::Receiver<Vec<u8>>, all: &mut Vec<u8>, needle: &[u8], t: Duration) -> bool {
    let deadline = Instant::now() + t;
    while Instant::now() < deadline {
        if all.windows(needle.len()).any(|w| w == needle) {
            return true;
        }
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(50)) {
            all.extend_from_slice(&chunk);
        }
    }
    all.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn c06_constructed_env_spawns_agent_and_ctrl_c_still_delivers_sigint() {
    sb_pty::reset_inherited_ctrl_c_ignore();
    let profile = ProfileEnv {
        profile_id: "prf_01WORK".into(),
        claude_config_dir: Some(PathBuf::from(r"C:\nonexistent\claude-work")),
        ..ProfileEnv::default()
    };
    let user_env = BTreeMap::new();
    let base: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    let env = build_session_env(
        base,
        &EnvRequest {
            agent: AgentId::Claude,
            version: "0.1.0",
            session_id: "ses_c06",
            run_id: "run_c06",
            hook_cfg: Path::new(r"C:\nonexistent\hook.json"),
            theme: TerminalTheme::Dark,
            keep_node_options: false,
            profile: &profile,
            adapter: &AdapterEnv::default(),
            user_env: &user_env,
        },
    )
    .expect("build env");

    let fake = env!("CARGO_BIN_EXE_fake-agent");
    let spawned = spawn_with_host(
        SpawnRequest {
            program: PathBuf::from(fake),
            cmdline: format!("{} sig", quote_msvcrt(fake)).into(),
            cwd: std::env::temp_dir(),
            env: env.into_block(),
            size: PtySize {
                cols: 120,
                rows: 30,
            },
        },
        &HostSelection::inbox(None),
    )
    .expect("spawn fake-agent in ConPTY");
    let mut reader = spawned.reader;
    let (tx, rx) = mpsc::channel();
    let pump = std::thread::spawn(move || {
        let mut buf = [0_u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut out = Vec::new();
    assert!(
        wait_for(&rx, &mut out, b"SIG_READY", Duration::from_secs(10)),
        "agent did not start: {:?}",
        String::from_utf8_lossy(&out)
    );
    let mut writer = spawned.writer;
    writer.write_all(b"\x03").expect("write ctrl+c");
    writer.flush().expect("flush");
    assert!(
        wait_for(&rx, &mut out, b"SIG:SIGINT", Duration::from_secs(10)),
        "Ctrl+C not delivered: {:?}",
        String::from_utf8_lossy(&out)
    );
    let _ = spawned.process.wait(Duration::from_secs(5));
    drop(writer);
    (spawned.closer)();
    let _ = pump.join();
}
