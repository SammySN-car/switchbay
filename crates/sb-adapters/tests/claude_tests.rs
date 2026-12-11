use sb_adapters::claude::{self, HookTransport, Injection, Plan};
use sb_protocol::{NeedsYouKind, StateName};
use serde_json::json;

const BASE: &str = "http://127.0.0.1:12345/v1/test/claude";
const RELAY: &str = r"C:\Switchbay\switchbay-hook.exe";
const CFG: &str = r"C:\Switchbay\run\hook.json";

#[test]
fn claude_vt08_http_templates_match_spec() {
    let spec = include_str!("../../../docs/05-agent-adapters.md");
    let mut blocks = spec.split("```json\n").skip(1);
    let manifest = blocks
        .next()
        .expect("manifest source")
        .split("```")
        .next()
        .expect("manifest source");
    let hooks = blocks
        .next()
        .expect("hook template source")
        .split("```")
        .next()
        .expect("hook template source");
    let expected = hooks
        .replace("<RELAY>", r"C:\\Switchbay\\switchbay-hook.exe")
        .replace("<CFG>", r"C:\\Switchbay\\run\\hook.json")
        .replace("<BASE>", BASE)
        .replace("{T}", "150");
    assert_eq!(claude::files::MANIFEST, manifest);
    assert_eq!(
        claude::files::hooks(RELAY, CFG, BASE, 150, HookTransport::Http, true),
        expected
    );
    assert_eq!(
        claude::files::settings(Some("relay claude statusline"), 0, None, true, None),
        "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"relay claude statusline\",\n    \"padding\": 0\n  },\n  \"preferredNotifChannel\": \"terminal_bell\"\n}\n",
    );
}

#[test]
fn claude_vt08_transport_and_policy() {
    let effective = json!({});
    let restricted = json!({"allowedHttpHookUrls": ["https://example.test/*"]});
    let allowed = json!({"allowedHttpHookUrls": ["http://127.0.0.1:*/v1/*"]});
    assert_eq!(
        claude::transport(
            "auto",
            Some((2, 1, 340)),
            &[&restricted],
            &effective,
            BASE,
            false
        ),
        HookTransport::Command
    );
    assert_eq!(
        claude::transport(
            "auto",
            Some((2, 1, 340)),
            &[&allowed],
            &effective,
            BASE,
            false
        ),
        HookTransport::Http
    );
    assert_eq!(
        claude::transport(
            "auto",
            Some((2, 1, 340)),
            &[],
            &json!({"sandbox": {"enabled": true}}),
            BASE,
            false
        ),
        HookTransport::Command
    );
    assert_eq!(
        claude::transport("auto", Some((2, 1, 62)), &[], &effective, BASE, false),
        HookTransport::Command
    );
    assert_eq!(
        claude::transport("auto", Some((2, 1, 340)), &[], &effective, BASE, true),
        HookTransport::Command
    );
}

#[test]
fn claude_vt08_launch_resume_and_forbidden_args() {
    let run = tempfile::tempdir().expect("temporary directory");
    let mut plan = Plan {
        session_id: "db248471-43dc-40a3-9686-33ab1ddc8574",
        resume: false,
        worktree: Some("adapter-test"),
        injection: Injection::Plugin,
        runtime: run.path(),
        name: Some("Testing"),
        model: Some("sonnet"),
        extra: &[],
        prompt: Some("hello"),
    };
    let args = plan.argv().expect("Claude argv");
    assert_eq!(
        &args[..5],
        [
            "--session-id",
            plan.session_id,
            "--worktree",
            "adapter-test",
            "--plugin-dir"
        ]
    );
    assert_eq!(
        &args[8..],
        ["--name", "Testing", "--model", "sonnet", "hello"]
    );
    plan.resume = true;
    plan.injection = Injection::Settings;
    assert_eq!(
        &plan.argv().expect("Claude argv")[..5],
        [
            "--worktree",
            "adapter-test",
            "--resume",
            plan.session_id,
            "--settings"
        ]
    );
    for arg in [
        "--yolo",
        "--permission-mode=bypassPermissions",
        "--bare",
        "--print",
        "--plugin-dir",
        "--unknown",
    ] {
        assert!(claude::validate_extra(&[arg.to_owned()]).is_err());
    }
    assert!(
        claude::validate_extra(&["--model".into(), "--dangerously-skip-permissions".into()])
            .is_err()
    );
    assert!(plan.argv().is_ok());
    assert!(
        std::fs::read_dir(run.path())
            .expect("temporary config directory")
            .next()
            .is_none()
    );
}

#[test]
fn claude_vt08_hook_flow() {
    let id = "db248471-43dc-40a3-9686-33ab1ddc8574";
    let start = claude::on_hook(
        "SessionStart",
        &json!({"source":"startup","session_id":id,"cwd":r"C:\repo"}),
    );
    assert_eq!(
        start.claim.expect("mapped hook claim").state,
        StateName::Idle
    );
    assert_eq!(start.session_id.as_deref(), Some(id));
    let prompt = claude::on_hook("UserPromptSubmit", &json!({"prompt":"private"}));
    assert_eq!(
        prompt.claim.expect("mapped hook claim").state,
        StateName::Working
    );
    let permission = claude::on_hook(
        "PermissionRequest",
        &json!({"tool_name":"Bash","tool_input":{"command":"npm test"},"permission_suggestions":[{"type":"addRules","behavior":"allow","rules":[{"toolName":"Bash","ruleContent":"npm test:*"}]}]}),
    );
    assert_eq!(
        permission.claim.expect("mapped hook claim").needs_you_kind,
        Some(NeedsYouKind::Permission)
    );
    assert!(permission.hold);
    assert_eq!(
        permission
            .approval
            .expect("rendered approval")
            .session_option
            .as_deref(),
        Some("Allow `Bash(npm test:*)` for this session")
    );
    let question = claude::on_hook("PermissionRequest", &json!({"tool_name":"AskUserQuestion"}));
    assert!(!question.hold);
    assert_eq!(
        question.claim.expect("mapped hook claim").needs_you_kind,
        Some(NeedsYouKind::Question)
    );
    let stop = claude::on_hook(
        "Stop",
        &json!({"last_assistant_message":"Done","background_tasks":[],"session_crons":[]}),
    );
    assert_eq!(
        stop.claim.expect("mapped hook claim").state,
        StateName::Done
    );
    assert_eq!(stop.last_message.as_deref(), Some("Done"));
}
