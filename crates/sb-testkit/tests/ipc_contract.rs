//! IPC contract for every `session.*` method (`03 §6.6–§6.11`) against the real daemon,
//! including the `03 §4.1` error codes each method can return.

mod common;

use std::time::Duration;

use common::{DEADLINE, Daemon, Host, Preset, launch_params};
use serde_json::{Value, json};

async fn launch(ui: &mut common::Client, daemon: &Daemon, preset: &str) -> String {
    let launched = ui
        .rpc("session.launch", launch_params(preset, &daemon.work))
        .await;
    launched["session"]["sessionId"]
        .as_str()
        .expect("id")
        .to_string()
}

async fn wait_exited(ui: &mut common::Client, id: &str) -> Value {
    ui.wait_session(id, DEADLINE, |g| g["session"]["live"] == false)
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)]
async fn ipc_contract_session_methods() {
    let scratch = tempfile::Builder::new()
        .prefix("sb-c09-contract-")
        .tempdir()
        .expect("scratch");
    let shim = scratch.path().join("fake-shim.cmd");
    std::fs::write(&shim, "@echo off\r\necho SHIM\r\n").expect("cmd shim");
    let shim_s = shim.to_string_lossy().into_owned();
    let daemon = Daemon::start(
        Host::Inbox,
        &[
            Preset {
                id: "echo",
                command: "fake-agent",
                args: &["same"],
                resume_args: &["same"],
                initial_prompt_args: &[],
            },
            Preset {
                id: "quick",
                command: "fake-agent",
                args: &["argv", "QUICK_DONE"],
                resume_args: &[],
                initial_prompt_args: &[],
            },
            Preset {
                id: "missing",
                command: "sb-no-such-agent-c09",
                args: &[],
                resume_args: &[],
                initial_prompt_args: &[],
            },
            Preset {
                id: "shim",
                command: &shim_s,
                args: &[],
                resume_args: &[],
                initial_prompt_args: &[],
            },
        ],
    );
    let mut ui = daemon.client().await;
    let work = daemon.work.to_string_lossy().into_owned();
    let size = json!({ "cols": 100, "rows": 30 });

    // ---- session.launch errors (03 §6.6)
    ui.expect_code(
        "session.launch",
        json!({ "agent": "agy", "cwd": work, "size": size, "extraArgs": ["--hub"] }),
        -32016,
        "ForbiddenArgument",
    )
    .await;
    ui.expect_code(
        "session.launch",
        json!({ "agent": "generic", "cwd": work, "size": size }),
        -32602,
        "InvalidParams",
    )
    .await;
    ui.expect_code(
        "session.launch",
        json!({ "agent": "generic", "presetId": "echo", "cwd": work, "size": { "cols": 1, "rows": 30 } }),
        -32602,
        "InvalidParams",
    )
    .await;
    ui.expect_code(
        "session.launch",
        json!({ "agent": "generic", "presetId": "echo", "cwd": work, "size": size,
                "initialPrompt": "x".repeat(2001) }),
        -32602,
        "InvalidParams",
    )
    .await;
    ui.expect_code(
        "session.launch",
        json!({ "agent": "generic", "presetId": "nope", "cwd": work, "size": size }),
        -32012,
        "AgentNotFound",
    )
    .await;
    let missing = ui
        .expect_code(
            "session.launch",
            launch_params("missing", &daemon.work),
            -32012,
            "AgentNotFound",
        )
        .await;
    assert_eq!(missing["agent"], "generic");
    assert!(missing["searched"].is_array(), "{missing}");
    let bad_cwd = daemon.work.join("does-not-exist");
    ui.expect_code(
        "session.launch",
        launch_params("echo", &bad_cwd),
        -32014,
        "InvalidCwd",
    )
    .await;
    let forbidden = ui
        .expect_code(
            "session.launch",
            json!({ "agent": "generic", "presetId": "echo", "cwd": work, "size": size,
                    "extraArgs": ["--dangerously-skip-permissions"] }),
            -32016,
            "ForbiddenArgument",
        )
        .await;
    assert_eq!(forbidden["arg"], "--dangerously-skip-permissions");
    let unsafe_arg = ui
        .expect_code(
            "session.launch",
            json!({ "agent": "generic", "presetId": "shim", "cwd": work, "size": size,
                    "extraArgs": ["100%"] }),
            -32017,
            "UnsafeArgumentForShim",
        )
        .await;
    assert_eq!(unsafe_arg["arg"], "100%");
    let too_long = ui
        .expect_code(
            "session.launch",
            json!({ "agent": "generic", "presetId": "echo", "cwd": work, "size": size,
                    "extraArgs": ["a".repeat(40_000)] }),
            -32013,
            "LaunchFailed",
        )
        .await;
    assert_eq!(too_long["step"], "cmdline_too_long");
    ui.expect_code(
        "session.launch",
        json!({ "agent": "generic", "presetId": "echo", "cwd": work, "size": size,
                "profileId": "prf_missing" }),
        -32040,
        "ProfileNotFound",
    )
    .await;
    let worktree_new = ui
        .expect_code(
            "session.launch",
            json!({ "agent": "generic", "presetId": "echo", "cwd": work, "size": size,
                    "worktree": { "mode": "new", "name": "x" } }),
            -32099,
            "Unavailable",
        )
        .await;
    assert_eq!(worktree_new["reason"], "worktree_new_unsupported");
    // No failed launch left a session or a runtime directory behind.
    assert_eq!(
        ui.rpc("session.list", json!({})).await["sessions"],
        json!([])
    );
    let run_dir = daemon.data_dir().join("run").join("sessions");
    let leftovers = std::fs::read_dir(&run_dir).map_or(0, Iterator::count);
    assert_eq!(leftovers, 0, "runtime dirs left by failed launches");

    // ---- unknown session: -32010 for every per-session method
    let ghost = json!({ "sessionId": "ses_01AAAAAAAAAAAAAAAAAAAAAAAA" });
    for (method, extra) in [
        ("session.get", json!({})),
        ("session.stop", json!({})),
        ("session.kill", json!({})),
        ("session.interrupt", json!({ "kind": "ctrl_c" })),
        ("session.rename", json!({ "name": "x" })),
        ("session.remove", json!({})),
        ("session.markSeen", json!({})),
        ("session.sendText", json!({ "text": "x", "submit": false })),
        ("session.resume", json!({ "size": size })),
    ] {
        let mut params = ghost.clone();
        params
            .as_object_mut()
            .expect("obj")
            .extend(extra.as_object().expect("obj").clone());
        ui.expect_code(method, params, -32010, "SessionNotFound")
            .await;
    }
    ui.expect_code("session.bogus", json!({}), -32601, "MethodNotFound")
        .await;

    // ---- a live session: list / get / sendText / rename / markSeen / resume-while-live
    let id = launch(&mut ui, &daemon, "echo").await;
    ui.wait_screen(&id, "SAME_READY", DEADLINE).await;
    let got = ui.rpc("session.get", json!({ "sessionId": id })).await;
    assert_eq!(got["session"]["sessionId"], id);
    assert!(got["stateHistory"].is_array());
    // quota.refresh is Antigravity-only (03 §6.19): other agents get -32099 that says so,
    // not the Antigravity version message (VT-16 finding).
    let refresh = ui
        .rpc_err("quota.refresh", json!({ "sessionId": id }))
        .await;
    assert_eq!(refresh.code, -32099);
    assert!(
        refresh
            .message
            .contains("only for Antigravity CLI sessions"),
        "{}",
        refresh.message
    );
    assert_eq!(
        ui.rpc("session.list", json!({ "filter": { "live": true } }))
            .await["sessions"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        ui.rpc("session.list", json!({ "filter": { "agent": "claude" } }))
            .await["sessions"],
        json!([])
    );
    assert_eq!(
        ui.rpc(
            "session.list",
            json!({ "filter": { "profileId": "prf_default" } })
        )
        .await["sessions"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );

    let sent = ui
        .rpc(
            "session.sendText",
            json!({ "sessionId": id, "text": "hello", "submit": false }),
        )
        .await;
    assert_eq!(sent, json!({ "via": "pty" }));
    ui.wait_screen(&id, "hello", DEADLINE).await;
    ui.expect_code(
        "session.sendText",
        json!({ "sessionId": id, "text": "x".repeat(8001), "submit": false }),
        -32602,
        "InvalidParams",
    )
    .await;
    let app = ui
        .expect_code(
            "session.sendText",
            json!({ "sessionId": id, "text": "x", "via": "app_server", "submit": false }),
            -32099,
            "Unavailable",
        )
        .await;
    assert_eq!(app["reason"], "app_server_unavailable");

    ui.expect_code(
        "session.rename",
        json!({ "sessionId": id, "name": "   " }),
        -32602,
        "InvalidParams",
    )
    .await;
    let renamed = ui
        .rpc(
            "session.rename",
            json!({ "sessionId": id, "name": "Renamed" }),
        )
        .await;
    assert_eq!(renamed["session"]["name"], "Renamed");
    let seen = ui.rpc("session.markSeen", json!({ "sessionId": id })).await;
    assert!(seen["state"]["state"].is_string(), "{seen}");

    ui.expect_code(
        "session.resume",
        json!({ "sessionId": id, "size": size }),
        -32602,
        "InvalidParams",
    )
    .await;
    ui.expect_code(
        "session.remove",
        json!({ "sessionId": id }),
        -32011,
        "SessionNotRunning",
    )
    .await;

    // ---- stop a raw-mode agent that ignores Ctrl+C: killed after the grace period
    let stopped = ui
        .rpc("session.stop", json!({ "sessionId": id, "graceMs": 300 }))
        .await;
    // `same` echoes input in raw mode; Ctrl+C is input to it, not a signal.
    assert_eq!(stopped["killed"], true, "{stopped}");
    let exited = wait_exited(&mut ui, &id).await;
    assert_eq!(exited["session"]["exit"]["reason"], "killed");

    // ---- -32011 on an exited session
    for (method, extra) in [
        ("session.stop", json!({})),
        ("session.kill", json!({})),
        ("session.interrupt", json!({ "kind": "ctrl_c" })),
        ("session.interrupt", json!({ "kind": "ctrl_break" })),
        ("session.sendText", json!({ "text": "x", "submit": false })),
    ] {
        let mut params = json!({ "sessionId": id });
        params
            .as_object_mut()
            .expect("obj")
            .extend(extra.as_object().expect("obj").clone());
        ui.expect_code(method, params, -32011, "SessionNotRunning")
            .await;
    }

    // ---- resume: a new run of the same session
    let resumed = ui
        .rpc("session.resume", json!({ "sessionId": id, "size": size }))
        .await;
    assert_eq!(resumed["session"]["sessionId"], id);
    assert_eq!(resumed["session"]["live"], true);
    assert_ne!(
        resumed["session"]["currentRunId"],
        exited["session"]["currentRunId"]
    );
    assert_eq!(resumed["session"]["name"], "Renamed");
    ui.wait_screen(&id, "SAME_READY", DEADLINE).await;
    assert_eq!(
        ui.rpc("session.kill", json!({ "sessionId": id })).await,
        json!({})
    );
    wait_exited(&mut ui, &id).await;

    // ---- a preset without resume_args is not resumable (-32018)
    let quick = launch(&mut ui, &daemon, "quick").await;
    let done = wait_exited(&mut ui, &quick).await;
    assert_eq!(done["session"]["resumable"], false);
    assert_eq!(done["session"]["exit"]["reason"], "exited");
    assert_eq!(done["session"]["state"]["state"], "exited");
    ui.expect_code(
        "session.resume",
        json!({ "sessionId": quick, "size": size }),
        -32018,
        "NotResumable",
    )
    .await;
    // markSeen on an exited session from this daemon.
    let seen = ui
        .rpc("session.markSeen", json!({ "sessionId": quick }))
        .await;
    assert_eq!(seen["state"]["seen"], true);

    // ---- remove: exited session, then a live one with killIfLive, then purge
    assert_eq!(
        ui.rpc("session.remove", json!({ "sessionId": quick }))
            .await,
        json!({})
    );
    let live = launch(&mut ui, &daemon, "echo").await;
    ui.wait_screen(&live, "SAME_READY", DEADLINE).await;
    assert_eq!(
        ui.rpc(
            "session.remove",
            json!({ "sessionId": live, "killIfLive": true, "purge": true })
        )
        .await,
        json!({})
    );
    assert_eq!(
        ui.rpc("session.remove", json!({ "sessionId": id, "purge": true }))
            .await,
        json!({})
    );
    assert_eq!(
        ui.rpc("session.list", json!({})).await["sessions"],
        json!([])
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(ui);
    drop(daemon);
    drop(scratch);
}

/// `daemon.subscribe {topics:["sessions"]}` gets one `session.updated` per session, then
/// `daemon.synced` (03 §6.3); later changes arrive as `session.*` notifications.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ipc_contract_sessions_subscription_sync() {
    let daemon = Daemon::start(
        Host::Inbox,
        &[Preset {
            id: "echo",
            command: "fake-agent",
            args: &["same"],
            resume_args: &[],
            initial_prompt_args: &[],
        }],
    );
    let mut first = daemon.client().await;
    let id = launch(&mut first, &daemon, "echo").await;

    let mut ui = daemon.client().await;
    ui.rpc("daemon.subscribe", json!({ "topics": ["sessions"] }))
        .await;
    let updated = ui
        .notification("session.updated", DEADLINE, |p| {
            p["session"]["sessionId"] == id
        })
        .await;
    assert_eq!(updated["session"]["live"], true);
    ui.notification("daemon.synced", DEADLINE, |p| p["topic"] == "sessions")
        .await;

    // A client that did not subscribe gets no session notifications.
    first
        .rpc(
            "session.rename",
            json!({ "sessionId": id, "name": "Synced" }),
        )
        .await;
    let renamed = ui
        .notification("session.updated", DEADLINE, |p| {
            p["session"]["name"] == "Synced"
        })
        .await;
    assert_eq!(renamed["session"]["sessionId"], id);
    assert!(
        !first
            .pending
            .iter()
            .any(|f| common::notification_of(f, "session.updated").is_some()),
        "unsubscribed client got session.updated"
    );

    first.rpc("session.kill", json!({ "sessionId": id })).await;
    let state = ui
        .notification("session.stateChanged", DEADLINE, |p| {
            p["sessionId"] == id && p["state"]["state"] == "exited"
        })
        .await;
    assert_eq!(state["state"]["source"], "process");
    ui.notification("session.exited", DEADLINE, |p| p["sessionId"] == id)
        .await;
    first
        .rpc("session.remove", json!({ "sessionId": id }))
        .await;
    ui.notification("session.removed", DEADLINE, |p| p["sessionId"] == id)
        .await;
    drop(first);
    drop(ui);
    drop(daemon);
}

/// `ui.state.get` / `ui.state.set` (03 §6.25): round trip, survives a daemon restart, unknown
/// keys and oversized values are rejected, a missing key reads as `null`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ipc_contract_ui_state_round_trip_and_restart() {
    let daemon = Daemon::start(Host::Inbox, &[]);
    let mut ui = daemon.client().await;
    assert_eq!(
        ui.rpc("ui.state.get", json!({ "key": "layout" })).await,
        json!({ "value": null })
    );
    let layout = json!({ "mode": "split", "screen": "fleet", "focused": "ses_a", "split": ["ses_a", "ses_b"], "collapsed": [] });
    assert_eq!(
        ui.rpc("ui.state.set", json!({ "key": "layout", "value": layout }))
            .await,
        json!({})
    );
    assert_eq!(
        ui.rpc("ui.state.get", json!({ "key": "layout" })).await["value"],
        layout
    );
    ui.expect_code(
        "ui.state.set",
        json!({ "key": "secrets", "value": 1 }),
        -32602,
        "InvalidParams",
    )
    .await;
    ui.expect_code(
        "ui.state.set",
        json!({ "key": "windows", "value": "x".repeat(70_000) }),
        -32602,
        "InvalidParams",
    )
    .await;
    drop(ui);
    let data = daemon.take_data();
    let daemon = Daemon::start_in(data, Host::Inbox, &[]);
    let mut ui = daemon.client().await;
    assert_eq!(
        ui.rpc("ui.state.get", json!({ "key": "layout" })).await["value"],
        layout
    );
}
