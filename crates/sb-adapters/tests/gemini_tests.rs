use std::path::Path;

use sb_adapters::gemini::{self, Plan, WorktreeMode, defaults};
use sb_protocol::{NeedsYouKind, StateName};
use serde_json::{Value, json};

const ID: &str = "db248471-43dc-40a3-9686-33ab1ddc8574";

#[test]
fn gemini_vt10_system_defaults_and_powershell_quoting() {
    let relay = Path::new(r"C:\A [test]\O'Neil\switchbay-hook.exe");
    let cfg = Path::new(r"C:\Run folder\hook.json");
    let generated = defaults::render(relay, cfg, None, false, true);
    assert!(generated.hooks_injected);
    let parsed: Value = serde_json::from_str(&generated.text).expect("valid generated defaults");
    assert_eq!(
        parsed["hooks"]["SessionStart"][0]["hooks"][0]["command"],
        r"& 'C:\A [test]\O''Neil\switchbay-hook.exe' gemini SessionStart --cfg 'C:\Run folder\hook.json'",
    );
    let spec = include_str!("../../../docs/05-agent-adapters.md");
    let template = spec
        .split_once("gemini-system-defaults.json` (normative template")
        .expect("Gemini defaults section")
        .1
        .split_once("```json\n")
        .expect("JSON template")
        .1
        .split_once("```")
        .expect("end of JSON template")
        .0;
    let expected = template
        .replace("<RELAY>", r"C:\\A [test]\\O''Neil\\switchbay-hook.exe")
        .replace("<CFG>", r"C:\\Run folder\\hook.json");
    assert_eq!(generated.text, expected);
    let unsafe_path = Path::new(r"C:\$profile\hook.json");
    assert!(!defaults::render(relay, unsafe_path, None, false, true).hooks_injected);
}

#[test]
fn gemini_vt10_admin_override_and_worktree_modes() {
    let admin = defaults::parse_settings(
        br#"{
      // admin policy stays ahead of the injected hook
      "ui":{"dynamicWindowTitle":false,},
      "experimental":{"worktrees":false},
      "hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"admin"}]}]},
      "literal":"// preserved $HOME",
    }"#,
    )
    .expect("JSON with comments");
    let result = defaults::render(
        Path::new(r"C:\relay.exe"),
        Path::new(r"C:\hook.json"),
        Some(admin),
        true,
        true,
    );
    let value: Value = serde_json::from_str(&result.text).expect("merged defaults");
    assert_eq!(value["ui"]["dynamicWindowTitle"], false);
    assert_eq!(value["experimental"]["worktrees"], false);
    assert_eq!(
        value["hooks"]["SessionStart"][0]["hooks"][0]["command"],
        "admin"
    );
    assert_eq!(value["literal"], "// preserved $HOME");
    assert!(value["hooks"]["BeforeTool"].is_array());
    let mut plan = Plan {
        id: Some(ID),
        resume: false,
        worktree: Some(("adapter", WorktreeMode::A)),
        model: Some("model"),
        prompt: Some("continue"),
        extra: &[],
    };
    assert_eq!(
        plan.argv().expect("mode A"),
        [
            "--session-id",
            ID,
            "--worktree",
            "adapter",
            "-m",
            "model",
            "-i",
            "continue"
        ]
    );
    plan.worktree = Some(("adapter", WorktreeMode::B));
    assert_eq!(
        plan.argv().expect("mode B"),
        ["--session-id", ID, "-m", "model", "-i", "continue"]
    );
    plan.resume = true;
    assert_eq!(&plan.argv().expect("native resume")[..2], ["--resume", ID]);
}

#[test]
fn gemini_vt10_hooks_report_input_without_a_decision() {
    assert_eq!(
        gemini::on_hook("BeforeAgent", &json!({}))
            .claim
            .expect("turn claim")
            .state,
        StateName::Working
    );
    let permission = gemini::on_hook(
        "Notification",
        &json!({
            "notification_type":"ToolPermission", "message":"Tool runner requires execution"
        }),
    );
    assert_eq!(
        permission.claim.expect("permission claim").needs_you_kind,
        Some(NeedsYouKind::Permission)
    );
    let done = gemini::on_hook("AfterAgent", &json!({"prompt_response":"Complete"}));
    assert_eq!(done.claim.expect("done claim").state, StateName::Done);
    assert_eq!(done.last_message.as_deref(), Some("Complete"));
    assert!(
        gemini::on_hook("SessionEnd", &json!({"reason":"exit"}))
            .claim
            .is_none()
    );
    for args in [
        vec!["--resume", ID],
        vec!["--approval-mode", "yolo"],
        vec!["--yolo"],
    ] {
        assert!(
            gemini::validate_extra(&args.into_iter().map(str::to_owned).collect::<Vec<_>>())
                .is_err()
        );
    }
}

#[test]
fn machine_defaults_name_no_session_and_read_the_hook_config_from_the_environment() {
    use sb_adapters::gemini::defaults;
    let relay = std::path::Path::new(r"C:\Program Files\Switchbay\bin\switchbay-hook.exe");
    let text = defaults::machine_defaults(relay).expect("rendered");
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let hooks = value["hooks"].as_object().expect("hooks");
    assert_eq!(hooks.len(), 6);
    for (event, entry) in hooks {
        let command = entry[0]["hooks"][0]["command"].as_str().expect("command");
        assert_eq!(
            command,
            format!(
                "& 'C:\\Program Files\\Switchbay\\bin\\switchbay-hook.exe' gemini {event} --cfg \"$env:SWITCHBAY_HOOK_CFG\""
            )
        );
        assert!(!command.contains("ses_"), "no session id in {command}");
    }
    assert_eq!(value["general"]["notificationMethod"], "osc9");
    // Paths that PowerShell would interpret are refused, as for the per-session file.
    for bad in [
        r"relative\hook.exe",
        r"C:\a$b\hook.exe",
        "C:\\a`b\\hook.exe",
    ] {
        assert!(
            defaults::machine_defaults(std::path::Path::new(bad)).is_none(),
            "{bad}"
        );
    }
}
