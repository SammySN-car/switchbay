use std::path::Path;

use sb_adapters::agy::{Flags, Plan, Title, settings, validate_extra};
use serde_json::json;

#[test]
fn vt11_agy_settings_argv_and_forbidden_arguments() {
    let command = r"C:\SB\switchbay-hook.exe agy title --cfg C:\SB\hook.json";
    assert_eq!(
        settings(command),
        format!(
            "{{\n  \"title\": {{\n    \"type\": \"command\",\n    \"command\": {},\n    \"enabled\": true\n  }}\n}}\n",
            json!(command)
        )
    );
    let flags = Flags::from_help("--settings --conversation --prompt-interactive");
    let argv = Plan {
        flags,
        settings: Some(Path::new(r"C:\SB\agy-settings.json")),
        hooks_dir: None,
        resume: Some(Some("01bf4e2c-c860-49ef-9eca-406754361cf5")),
        model: None,
        prompt: Some("continue the work"),
        extra: &[],
    }
    .argv();
    assert_eq!(
        argv,
        [
            "--conversation",
            "01bf4e2c-c860-49ef-9eca-406754361cf5",
            "--settings",
            r"C:\SB\agy-settings.json",
            "-i",
            "continue the work"
        ]
    );
    for arg in [
        "--settings",
        "--hub",
        "--approve-for-me",
        "--yolo",
        "--trust",
    ] {
        assert!(validate_extra(&[arg.into()]).is_err());
    }
    assert!(validate_extra(&["--mode".into(), "auto".into()]).is_err());
    assert!(validate_extra(&["--mode=accept-edits".into(), "--sandbox".into()]).is_ok());
}

#[test]
fn vt11_agy_title_quota_and_alert_only_state() {
    let payload = json!({
        "conversation_id": "01bf4e2c-c860-49ef-9eca-406754361cf5",
        "agent_state":"tool_use", "tool_confirmation_pending":true,
        "workspace":{"current_dir":r"C:\work"},
        "quota": {"daily":{"remaining_fraction":0.25,"reset_in_seconds":10},
                  "remaining_only":{"remaining_amount":97},
                  "hidden":{"remaining_amount":20,"disabled":true}},
        "context_window":{"used_percentage":5.0},
        "cost":{"total_usd":0.01}
    });
    let parsed = Title::parse(&payload, false, 1_000);
    let claim = parsed.claim.expect("approval hint");
    assert_eq!(claim.source, sb_protocol::Source::StatusCmd);
    assert_eq!(claim.state, sb_protocol::StateName::NeedsYou);
    assert!(claim.lock.is_none());
    assert_eq!(parsed.windows.len(), 1);
    assert_eq!(parsed.windows[0].used_percent, 75.0);
    assert_eq!(parsed.windows[0].resets_at, Some(11_000));
    assert_eq!(parsed.context_percent, Some(5.0));
    assert_eq!(parsed.list_price_usd, Some(0.01));
}
