use std::path::Path;

use sb_adapters::codex::{Plan, app_server};

#[test]
fn vt09_codex_server_path_and_remote_options_are_scoped() {
    assert_eq!(
        app_server::socket_path(Path::new(r"C:\SB"), "01ab23cd").expect("short socket"),
        Path::new(r"C:\SB\cx\01ab23cd\s.sock"),
    );
    assert!(app_server::socket_path(Path::new(r"C:\SB"), "../test").is_none());
    let extras = [
        "-c".into(),
        "tui.some_setting=true".into(),
        "-c".into(),
        "model_reasoning_effort=low".into(),
        "--enable".into(),
        "some_feature".into(),
    ];
    let plan = Plan {
        resume: true,
        thread: Some("01bf4e2c-c860-49ef-9eca-406754361cf5"),
        worktree: false,
        model: None,
        config_profile: None,
        extra: &extras,
        prompt: None,
    };
    let remote =
        app_server::remote_plan(&plan, "ws://127.0.0.1:41414/", Path::new(r"C:\work"), true)
            .expect("remote plan");
    assert!(remote.tui.windows(2).any(|a| a == ["-C", r"C:\work"]));
    assert!(
        remote
            .tui
            .windows(2)
            .any(|a| a == ["--remote-auth-token-env", "SWITCHBAY_CODEX_WS_TOKEN"])
    );
    assert!(remote.tui.contains(&"tui.some_setting=true".into()));
    assert!(!remote.tui.contains(&"--no-daemon".into()));
    assert!(remote.server.contains(&"model_reasoning_effort=low".into()));
    // A human reviews approvals: Codex 0.177 may default eligible sessions to `auto_review`.
    assert!(
        remote
            .server
            .windows(2)
            .any(|pair| pair == ["-c", "approvals_reviewer=user"])
    );
    assert!(!remote.server.contains(&"tui.some_setting=true".into()));
}

#[test]
fn vt09_codex_unpinned_and_unsafe_remote_launches_use_tui() {
    assert!(!app_server::eligible(Some("0.175.0"), false));
    assert!(app_server::eligible(Some("0.177.1"), false));
    assert!(app_server::eligible(Some("0.175.0"), true));

    let extras = ["--add-dir".into(), r"C:\other".into()];
    let plan = Plan {
        resume: false,
        thread: None,
        worktree: false,
        model: None,
        config_profile: None,
        extra: &extras,
        prompt: None,
    };
    assert!(
        app_server::remote_plan(
            &plan,
            "unix://C:/SB/cx/01ab23cd/s.sock",
            Path::new(r"C:\work"),
            false,
        )
        .is_none()
    );
}
