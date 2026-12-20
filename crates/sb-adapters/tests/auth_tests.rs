use sb_adapters::auth::{command, parse};
use sb_protocol::{AgentId, AuthState};

#[test]
fn only_claude_and_codex_have_a_status_command() {
    assert_eq!(
        command(AgentId::Claude).expect("claude").args,
        ["auth", "status"]
    );
    assert_eq!(
        command(AgentId::Codex).expect("codex").args,
        ["login", "status"]
    );
    for agent in [AgentId::Gemini, AgentId::Agy, AgentId::Generic] {
        assert!(command(agent).is_none());
    }
}

#[test]
fn claude_signed_in_keeps_only_state_and_method() {
    let out =
        r#"{"loggedIn":true,"authMethod":"claude.ai","email":"someone@example.com","orgId":"abc"}"#;
    let parsed = parse(AgentId::Claude, out, "").expect("parsed");
    assert_eq!(parsed.state, AuthState::SignedIn);
    assert_eq!(parsed.method.as_deref(), Some("claude.ai"));
    assert!(!format!("{parsed:?}").contains("example.com"));
}

#[test]
fn claude_signed_out_and_garbage() {
    let parsed = parse(AgentId::Claude, r#"{"loggedIn":false}"#, "").expect("parsed");
    assert_eq!(parsed.state, AuthState::SignedOut);
    assert!(parse(AgentId::Claude, "not json", "").is_none());
    assert!(parse(AgentId::Claude, r#"{"other":1}"#, "").is_none());
}

#[test]
fn codex_lines_from_either_stream() {
    let a = parse(AgentId::Codex, "Logged in using ChatGPT\n", "").expect("a");
    assert_eq!(
        (a.state, a.method.as_deref()),
        (AuthState::SignedIn, Some("chatgpt"))
    );
    let b = parse(AgentId::Codex, "", "Logged in using an API key - sk-***\n").expect("b");
    assert_eq!(b.state, AuthState::SignedIn);
    assert!(!format!("{b:?}").contains("sk-"));
    let c = parse(AgentId::Codex, "Not logged in\n", "").expect("c");
    assert_eq!(c.state, AuthState::SignedOut);
    assert!(parse(AgentId::Codex, "hello", "").is_none());
}
