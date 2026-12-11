//! C-09 session manager through the real `switchbayd.exe` on both console hosts: the
//! launch → output → attach → stop → remove cycle, VT-06 (Ctrl+Break via `switchbay-ctrl.exe`),
//! the OSC 7501 handshake on `OpenConsole`, no orphans after kill or daemon shutdown, and runtime
//! directories only under the test data dir.

mod common;

use std::path::Path;
use std::time::Duration;

use common::{DEADLINE, Daemon, Host, Preset, launch_params, wait_all_dead, write_script};
use sb_ipc::frame::Frame;
use sb_protocol::TermAttachResult;
use serde_json::{Value, json};

fn find(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Reads terminal frames of `stream` until `needle` appeared, acking as it goes.
async fn read_until(client: &mut common::Client, stream: u32, needle: &[u8]) -> Vec<u8> {
    let mut seen = Vec::new();
    loop {
        let frame = client
            .next_matching(DEADLINE, |f| {
                matches!(f, Frame::TermOutput { stream_id, .. } | Frame::TermSnapshot { stream_id, .. } if *stream_id == stream)
            })
            .await
            .unwrap_or_else(|| {
                panic!(
                    "{:?} never arrived; got {:?}",
                    String::from_utf8_lossy(needle),
                    String::from_utf8_lossy(&seen)
                )
            });
        match frame {
            Frame::TermOutput { seq, bytes, .. } => {
                seen.extend_from_slice(&bytes);
                let next = seq + u64::try_from(bytes.len()).expect("len");
                client.ipc.send_term_ack(stream, next).await.expect("ack");
            }
            Frame::TermSnapshot { bytes, .. } => seen.extend_from_slice(&bytes),
            _ => unreachable!(),
        }
        if find(&seen, needle) {
            return seen;
        }
    }
}

fn assert_under(path: &Path, root: &Path) {
    let p = path.to_string_lossy().to_ascii_lowercase();
    let r = root.to_string_lossy().to_ascii_lowercase();
    assert!(p.starts_with(&r), "{p} is not under {r}");
}

/// The real `%LOCALAPPDATA%\Switchbay\run\sessions\<id>` must never be created by tests.
fn assert_not_in_real_data_dir(session_id: &str) {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let real = Path::new(&local)
            .join("Switchbay")
            .join("run")
            .join("sessions")
            .join(session_id);
        assert!(!real.exists(), "{} exists", real.display());
    }
}

#[allow(clippy::too_many_lines)]
async fn lifecycle_cycle(host: Host) {
    let scratch = tempfile::Builder::new()
        .prefix("sb-c09-script-")
        .tempdir()
        .expect("scratch");
    let script = write_script(
        scratch.path(),
        "cycle.json",
        &json!([
            { "raw_mode": false },
            { "osc0": "c09 title" },
            { "print": "C09_HELLO" },
            { "expect_input": { "regex": "^go$", "timeout_ms": 30_000 } },
            { "print": "C09_GOT_GO" },
            { "expect_input": { "regex": "^never$", "timeout_ms": 60_000 } },
        ]),
    );
    let script_s = script.to_string_lossy().into_owned();
    let daemon = Daemon::start(
        host,
        &[Preset {
            id: "cycle",
            command: "fake-agent",
            args: &["--script", &script_s],
            resume_args: &[],
            initial_prompt_args: &[],
        }],
    );
    let git = std::process::Command::new("git")
        .args(["init", "-b", "c20-test"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", scratch.path().join("no-global-config"))
        .current_dir(&daemon.work)
        .output()
        .expect("initialize isolated git repo");
    assert!(
        git.status.success(),
        "{}",
        String::from_utf8_lossy(&git.stderr)
    );
    std::fs::write(daemon.work.join("untracked.txt"), "one untracked file").expect("git test file");
    let mut ui = daemon.client().await;
    ui.rpc("daemon.subscribe", json!({ "topics": ["sessions"] }))
        .await;
    ui.notification("daemon.synced", DEADLINE, |p| p["topic"] == "sessions")
        .await;

    // Launch.
    let launched = ui
        .rpc("session.launch", launch_params("cycle", &daemon.work))
        .await;
    let session = &launched["session"];
    let id = session["sessionId"].as_str().expect("id").to_string();
    assert!(id.starts_with("ses_") && id.len() == 30, "{id}");
    assert_eq!(session["agent"], "generic");
    assert_eq!(session["presetId"], "cycle");
    assert_eq!(session["live"], true);
    assert_eq!(session["state"]["state"], "starting");
    assert_eq!(session["capabilities"]["conptyHost"], host.kind_str());
    assert_eq!(session["capabilities"]["launchMode"], "direct");
    assert_eq!(session["capabilities"]["approvals"], "alert");
    assert!(session.get("branch").is_none());
    let run_id = session["currentRunId"].as_str().expect("run").to_string();
    assert!(run_id.starts_with("run_"));
    let created = ui
        .notification("session.created", DEADLINE, |p| {
            p["session"]["sessionId"] == id
        })
        .await;
    assert_eq!(created["session"]["currentRunId"], run_id);

    // Runtime dir (04 §9) only under the test data dir; launch.json has the host field.
    let ses_dir = daemon.data_dir().join("run").join("sessions").join(&id);
    assert_under(&ses_dir, daemon.data_dir());
    let launch: Value =
        serde_json::from_slice(&std::fs::read(ses_dir.join("launch.json")).expect("launch.json"))
            .expect("launch.json json");
    assert_eq!(launch["host"], host.kind_str());
    assert_eq!(launch["runId"], run_id);
    assert_eq!(launch["launchMode"], "direct");
    assert!(
        launch["envNames"]
            .as_array()
            .expect("names")
            .iter()
            .any(|n| n == "SWITCHBAY_SESSION_ID")
    );
    assert!(
        launch.get("env").is_none(),
        "launch.json holds names, not values"
    );
    let hook: Value =
        serde_json::from_slice(&std::fs::read(ses_dir.join("hook.json")).expect("hook.json"))
            .expect("hook.json json");
    assert_eq!(hook["sessionId"], id);
    assert_eq!(hook["runId"], run_id);
    let endpoint = hook["endpoint"].as_str().expect("hook endpoint");
    let (addr, nonce) = endpoint
        .strip_prefix("http://")
        .and_then(|url| url.split_once("/v1/"))
        .expect("loopback hook URL");
    let addr: std::net::SocketAddrV4 = addr.parse().expect("IPv4 hook address");
    assert_eq!(*addr.ip(), std::net::Ipv4Addr::LOCALHOST);
    assert_eq!(nonce.len(), 22);
    tokio::net::TcpStream::connect(addr)
        .await
        .expect("live hook listener");
    assert_not_in_real_data_dir(&id);

    // Output reaches the VT mirror.
    ui.wait_screen(&id, "C09_HELLO", DEADLINE).await;

    // Attach: snapshot then live output; input goes to the agent.
    let attach: TermAttachResult = serde_json::from_value(
        ui.rpc(
            "term.attach",
            json!({ "sessionId": id, "size": { "cols": 100, "rows": 30 }, "resize": true }),
        )
        .await,
    )
    .expect("attach result");
    assert_eq!(attach.title.as_deref(), Some("c09 title"));
    let git = ui
        .notification("session.updated", DEADLINE, |params| {
            params["session"]["sessionId"] == id && params["session"]["branch"] == "c20-test"
        })
        .await;
    assert_eq!(git["session"]["dirtyCount"], 1);
    let stream = attach.stream_id;
    read_until(&mut ui, stream, b"C09_HELLO").await;
    let thumbnail = ui
        .rpc(
            "term.attach",
            json!({ "sessionId": id, "mode": "thumbnail" }),
        )
        .await;
    let thumbnail_id = u32::try_from(thumbnail["streamId"].as_u64().expect("thumbnail stream ID"))
        .expect("u32 stream ID");
    let preview = read_until(&mut ui, thumbnail_id, b"C09_HELLO").await;
    assert!(
        !preview.contains(&0x1b),
        "thumbnail frames contain plain text"
    );
    assert!(String::from_utf8_lossy(&preview).lines().count() <= 8);
    ui.rpc("term.detach", json!({ "streamId": thumbnail_id }))
        .await;
    ui.ipc
        .send_term_input(stream, bytes::Bytes::from_static(b"go\r"))
        .await
        .expect("input");
    read_until(&mut ui, stream, b"C09_GOT_GO").await;

    // Stop: Ctrl+C reaches the cooked-mode agent, which exits before the grace period.
    let stopped = ui.rpc("session.stop", json!({ "sessionId": id })).await;
    assert_eq!(stopped["killed"], false, "{stopped}");
    assert!(stopped["exitCode"].is_i64(), "{stopped}");
    let closed = ui
        .notification("term.closed", DEADLINE, |p| p["streamId"] == stream)
        .await;
    assert_eq!(closed["reason"], "exited");
    tokio::time::timeout(Duration::from_secs(6), async {
        while tokio::net::TcpStream::connect(addr).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("hook listener closes when its run exits");
    let exited = ui
        .notification("session.exited", DEADLINE, |p| p["sessionId"] == id)
        .await;
    assert_eq!(exited["runId"], run_id);
    assert_eq!(exited["exit"]["reason"], "exited");
    let got = ui.rpc("session.get", json!({ "sessionId": id })).await;
    assert_eq!(got["session"]["live"], false);
    assert_eq!(got["session"]["state"]["state"], "exited");
    assert_eq!(got["session"]["state"]["source"], "process");
    assert!(ses_dir.join("ended-at").is_file());

    // Timeline has the run start and end.
    let timeline = ui
        .rpc("session.timeline", json!({ "sessionId": id, "limit": 50 }))
        .await;
    let kinds: Vec<&str> = timeline["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|e| e["kind"].as_str())
        .collect();
    assert!(
        kinds.contains(&"session_start") && kinds.contains(&"session_end"),
        "{kinds:?}"
    );

    // Remove.
    assert_eq!(
        ui.rpc("session.remove", json!({ "sessionId": id })).await,
        json!({})
    );
    ui.notification("session.removed", DEADLINE, |p| p["sessionId"] == id)
        .await;
    ui.expect_code(
        "session.get",
        json!({ "sessionId": id }),
        -32010,
        "SessionNotFound",
    )
    .await;
    let listed = ui.rpc("session.list", json!({})).await;
    assert_eq!(listed["sessions"], json!([]));
    drop(daemon);
    drop(scratch);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c09_launch_output_attach_stop_remove_inbox() {
    lifecycle_cycle(Host::Inbox).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c09_launch_output_attach_stop_remove_openconsole() {
    lifecycle_cycle(Host::OpenConsole).await;
}

/// VT-06 (IT-PTY-09 through the daemon): `session.interrupt` Ctrl+Break spawns
/// `switchbay-ctrl.exe` (group 0, real handler) and the agent receives SIGBREAK; Ctrl+C writes
/// `0x03` and a cooked-mode agent receives SIGINT. Both hosts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vt06_ctrl_break_and_ctrl_c_via_session_interrupt() {
    for host in [Host::Inbox, Host::OpenConsole] {
        let daemon = Daemon::start(
            host,
            &[Preset {
                id: "sig",
                command: "fake-agent",
                args: &["sig"],
                resume_args: &[],
                initial_prompt_args: &[],
            }],
        );
        let mut ui = daemon.client().await;
        for (kind, expect) in [("ctrl_break", "SIG:SIGBREAK"), ("ctrl_c", "SIG:SIGINT")] {
            let launched = ui
                .rpc("session.launch", launch_params("sig", &daemon.work))
                .await;
            let id = launched["session"]["sessionId"]
                .as_str()
                .expect("id")
                .to_string();
            ui.wait_screen(&id, "SIG_READY", DEADLINE).await;
            assert_eq!(
                ui.rpc(
                    "session.interrupt",
                    json!({ "sessionId": id, "kind": kind })
                )
                .await,
                json!({}),
                "{kind} on {host:?}"
            );
            ui.wait_screen(&id, expect, DEADLINE).await;
            let got = ui
                .wait_session(&id, DEADLINE, |g| g["session"]["live"] == false)
                .await;
            assert!(
                got["session"]["capabilities"]["selfChecks"]
                    .get("SC-H06")
                    .is_none(),
                "SC-H06 passed: {got}"
            );
            ui.rpc("session.remove", json!({ "sessionId": id })).await;
        }
        drop(daemon);
    }
}

/// The OSC 7501 handshake through the real daemon path on `OpenConsole` (04 §8.2, VT-02): the
/// daemon's reply reaches the agent before the DA1 reply, the agent then sends a root record,
/// and `capabilities.osc7501` becomes `active` with an `osc7501` claim. On the inbox host the
/// reply is dropped by conhost, so only `query_seen` is reached.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c09_osc7501_handshake_through_daemon() {
    for host in [Host::OpenConsole, Host::Inbox] {
        let daemon = Daemon::start(
            host,
            &[Preset {
                id: "fd",
                command: "fake-agent",
                args: &["fd"],
                resume_args: &[],
                initial_prompt_args: &[],
            }],
        );
        let mut ui = daemon.client().await;
        let launched = ui
            .rpc("session.launch", launch_params("fd", &daemon.work))
            .await;
        let id = launched["session"]["sessionId"]
            .as_str()
            .expect("id")
            .to_string();
        if host == Host::OpenConsole {
            ui.wait_screen(&id, "HANDSHAKE:OK", DEADLINE).await;
            let screen = ui.wait_screen(&id, "ROOT_SENT", DEADLINE).await;
            assert!(screen.contains("FD_FIRST:7501 before DA1"), "{screen}");
            let got = ui
                .wait_session(&id, DEADLINE, |g| {
                    g["session"]["capabilities"]["osc7501"] == "active"
                        && g["stateHistory"].as_array().is_some_and(|h| {
                            h.iter()
                                .any(|c| c["source"] == "osc7501" && c["state"] == "working")
                        })
                })
                .await;
            assert_eq!(got["session"]["capabilities"]["conptyHost"], "openconsole");
        } else {
            ui.wait_screen(&id, "HANDSHAKE:TIMEOUT", DEADLINE).await;
            ui.wait_session(&id, DEADLINE, |g| {
                g["session"]["capabilities"]["osc7501"] == "query_seen"
            })
            .await;
        }
        drop(daemon);
    }
}

fn children_script(dir: &Path) -> String {
    write_script(
        dir,
        "tree.json",
        &json!([
            { "raw_mode": false },
            { "spawn_children": { "count": "3", "hold_ms": "60_000" } },
            { "print": "C09_CHILDREN" },
            { "expect_input": { "regex": "^never$", "timeout_ms": 120_000 } },
        ]),
    )
    .to_string_lossy()
    .into_owned()
}

async fn launch_tree(daemon: &Daemon, ui: &mut common::Client) -> (String, Vec<u32>) {
    let launched = ui
        .rpc("session.launch", launch_params("tree", &daemon.work))
        .await;
    let id = launched["session"]["sessionId"]
        .as_str()
        .expect("id")
        .to_string();
    let pid = u32::try_from(launched["session"]["pid"].as_u64().expect("pid")).expect("pid");
    ui.wait_screen(&id, "C09_CHILDREN", DEADLINE).await;
    let mut pids = vec![pid];
    let deadline = std::time::Instant::now() + DEADLINE;
    loop {
        let tree: Vec<u32> = sb_pty::probe::list_descendant_pids(pid)
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        if tree.len() >= 3 {
            pids.extend(tree);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "children never appeared"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    (id, pids)
}

/// NFR-013 / IT-PTY-04 through the daemon: `session.kill`, a forced `daemon.shutdown` and a
/// daemon crash each leave none of the agent's processes running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c09_no_orphans_after_kill_shutdown_or_daemon_crash() {
    let scratch = tempfile::Builder::new()
        .prefix("sb-c09-script-")
        .tempdir()
        .expect("scratch");
    let script = children_script(scratch.path());
    let presets = [Preset {
        id: "tree",
        command: "fake-agent",
        args: &["--script", &script],
        resume_args: &[],
        initial_prompt_args: &[],
    }];

    // session.kill
    {
        let daemon = Daemon::start(Host::Inbox, &presets);
        let mut ui = daemon.client().await;
        ui.rpc("daemon.subscribe", json!({ "topics": ["sessions"] }))
            .await;
        let (id, pids) = launch_tree(&daemon, &mut ui).await;
        assert_eq!(
            ui.rpc("session.kill", json!({ "sessionId": id })).await,
            json!({})
        );
        let exited = ui
            .notification("session.exited", DEADLINE, |p| p["sessionId"] == id)
            .await;
        assert_eq!(exited["exit"]["reason"], "killed");
        assert_eq!(
            wait_all_dead(&pids, Duration::from_secs(10)),
            Vec::<u32>::new()
        );
        drop(daemon);
    }

    // daemon.shutdown {force: true}
    {
        let mut daemon = Daemon::start(Host::OpenConsole, &presets);
        let mut ui = daemon.client().await;
        let (id, pids) = launch_tree(&daemon, &mut ui).await;
        let refused = ui
            .expect_code(
                "daemon.shutdown",
                json!({ "force": false, "reason": "test" }),
                -32015,
                "SessionsLive",
            )
            .await;
        assert_eq!(refused["sessionIds"], json!([id]));
        let res = ui
            .rpc(
                "daemon.shutdown",
                json!({ "force": true, "reason": "test" }),
            )
            .await;
        assert_eq!(res["stoppedSessions"], json!([id]));
        drop(ui);
        assert_eq!(daemon.wait_exit(Duration::from_secs(20)), Some(0));
        assert_eq!(
            wait_all_dead(&pids, Duration::from_secs(10)),
            Vec::<u32>::new()
        );
        drop(daemon);
    }

    // Daemon crash: KILL_ON_JOB_CLOSE (04 §5.3).
    {
        let mut daemon = Daemon::start(Host::Inbox, &presets);
        let mut ui = daemon.client().await;
        let (_id, pids) = launch_tree(&daemon, &mut ui).await;
        drop(ui);
        daemon.kill_process();
        assert_eq!(
            wait_all_dead(&pids, Duration::from_secs(10)),
            Vec::<u32>::new()
        );
        drop(daemon);
    }
    drop(scratch);
}

/// A session that survives a daemon restart is listed as exited (`daemon_lost`), and runtime
/// directories exist only under the test data dir.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c09_sessions_persist_across_daemon_restart() {
    let presets = [Preset {
        id: "echo",
        command: "fake-agent",
        args: &["same"],
        resume_args: &[],
        initial_prompt_args: &[],
    }];
    let daemon = Daemon::start(Host::Inbox, &presets);
    let mut ui = daemon.client().await;
    let launched = ui
        .rpc("session.launch", launch_params("echo", &daemon.work))
        .await;
    let id = launched["session"]["sessionId"]
        .as_str()
        .expect("id")
        .to_string();
    ui.wait_screen(&id, "SAME_READY", DEADLINE).await;
    // Writes are batched (50 ms); `session.get` flushes them before the simulated crash.
    ui.rpc("session.get", json!({ "sessionId": id })).await;
    drop(ui);
    // Crash the daemon, then start a new one on the same data dir.
    let data = daemon.take_data();
    let restarted = Daemon::start_in(data, Host::Inbox, &presets);
    let mut ui = restarted.client().await;
    let listed = ui.rpc("session.list", json!({})).await;
    let sessions = listed["sessions"].as_array().expect("sessions");
    assert_eq!(sessions.len(), 1, "{listed}");
    assert_eq!(sessions[0]["sessionId"], id);
    assert_eq!(sessions[0]["live"], false);
    assert_eq!(sessions[0]["state"]["state"], "exited");
    assert_eq!(sessions[0]["exit"]["reason"], "daemon_lost");
    assert_eq!(sessions[0]["capabilities"]["conptyHost"], "inbox");
    let live = ui
        .rpc("session.list", json!({ "filter": { "live": true } }))
        .await;
    assert_eq!(live["sessions"], json!([]));
    let lost = ui
        .rpc(
            "session.list",
            json!({ "filter": { "resumableAfterLoss": false } }),
        )
        .await;
    assert_eq!(lost["sessions"].as_array().map(Vec::len), Some(1));
    assert_not_in_real_data_dir(&id);
    drop(ui);
    drop(restarted);
}
