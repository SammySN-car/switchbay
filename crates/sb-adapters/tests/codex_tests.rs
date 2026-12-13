use sb_adapters::codex::{self, Newline, Plan};
use sb_protocol::{NeedsYouKind, StateName};
use sb_state::ParsedSignal;

const ID: &str = "01935fea-223d-7433-8430-04dbad4c5001";

#[test]
fn codex_tui_argv_goldens_are_cmd_safe() {
    let mut plan = Plan {
        resume: false,
        thread: None,
        worktree: true,
        model: Some("gpt-5"),
        config_profile: Some("work"),
        extra: &[],
        prompt: Some("keep going"),
    };
    let args = plan.argv().expect("new worktree");
    assert_eq!(
        args,
        [
            "--no-daemon",
            "--worktree",
            "-c",
            "tui.notification_method=osc9",
            "-c",
            "tui.notification_condition=always",
            "-c",
            "tui.notifications=['approval-requested','plan-mode-prompt','async-question']",
            "-c",
            "approvals_reviewer=user",
            "-m",
            "gpt-5",
            "-p",
            "work",
            "keep going",
        ]
    );
    assert!(
        args.iter()
            .all(|a| !a.contains(['"', '%', '\r', '\n', '\0']))
    );
    plan.resume = true;
    plan.thread = Some(ID);
    assert_eq!(
        &plan.argv().expect("resume id")[9..],
        ["resume", ID, "keep going"]
    );
    plan.thread = None;
    plan.prompt = None;
    assert_eq!(&plan.argv().expect("resume picker")[9..], ["resume"]);
    for extra in [
        vec!["-a", "never"],
        vec!["-c", "approval_policy=never"],
        vec!["--sandbox=danger-full-access"],
        vec!["-c", "sandbox_mode = 'danger-full-access'"],
        vec!["--no-daemon"],
        vec!["exec"],
    ] {
        assert!(
            codex::validate_extra(&extra.into_iter().map(str::to_owned).collect::<Vec<_>>())
                .is_err()
        );
    }
}

#[test]
fn codex_exit_banner_and_osc_goldens() {
    let banner = format!("usage\r\n\x1b]7501;state=done\x07\x1b[1mcodex resume {ID}\x1b[0m\r\n");
    assert_eq!(codex::exit_id(banner.as_bytes()).as_deref(), Some(ID));
    assert_eq!(
        codex::exit_id(format!("Session ID: {ID}\n").as_bytes()).as_deref(),
        Some(ID)
    );
    assert!(codex::exit_id(b"codex resume garbage").is_none());
    let ParsedSignal::Claim(startup) =
        codex::osc7501("state=blocked:id=startup/trust:kind=permission", false)
    else {
        panic!("startup dialog");
    };
    assert_eq!(startup.needs_you_kind, Some(NeedsYouKind::Permission));
    assert_eq!(
        codex::osc7501("state=blocked:id=startup/trust:kind=permission", true),
        ParsedSignal::Ignored
    );
    let ParsedSignal::Claim(done) = codex::osc7501("state=done:app=codex", false) else {
        panic!("root state");
    };
    assert_eq!(done.state, StateName::Done);
    for (body, expected) in [
        ("Approval requested: tool", NeedsYouKind::Permission),
        ("Codex wants to edit file", NeedsYouKind::Permission),
        ("Question: proceed?", NeedsYouKind::Question),
        ("Plan mode prompt: wait", NeedsYouKind::Question),
        ("Unrecognized notification", NeedsYouKind::Permission),
    ] {
        let ParsedSignal::Claim(claim) = codex::osc9(body) else {
            panic!("notification state")
        };
        assert_eq!(claim.needs_you_kind, Some(expected));
    }
}

#[test]
fn codex_shift_enter_falls_back_without_submitting_a_third_time() {
    assert_eq!(Newline::EscapeCr.bytes(), b"\x1b\r");
    let next = Newline::EscapeCr.on_submission();
    assert_eq!(next.bytes(), b"\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_");
    assert_eq!(next.on_submission().bytes(), b"");
}
