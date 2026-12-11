//! Byte-stable Claude plugin and settings templates (05 §2.5).

use super::HookTransport;

pub const MANIFEST: &str = include_str!("plugin.json");
const HOOKS: &str = include_str!("hooks.json.in");
pub(crate) const HTTP_EVENTS: &[&str] = &[
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PermissionDenied",
    "PostToolUse",
    "PostToolUseFailure",
    "Notification",
    "Stop",
    "StopFailure",
    "SessionEnd",
    "CwdChanged",
];

fn json(s: &str) -> String {
    serde_json::Value::String(s.to_owned()).to_string()
}

#[must_use]
pub fn hooks(
    relay: &str,
    cfg: &str,
    base: &str,
    timeout: u64,
    transport: HookTransport,
    on_failure: bool,
) -> String {
    let mut template = HOOKS.to_owned();
    if transport == HookTransport::Command {
        for event in HTTP_EVENTS {
            template = template.replace(
                &format!(r#""type": "http", "url": "<BASE>/{event}""#),
                &format!(r#""type": "command", "command": "<RELAY>", "args": ["claude", "{event}", "--cfg", "<CFG>"]"#),
            );
        }
    }
    if !on_failure {
        template = template.replace(r#", "onFailure": "continue""#, "");
    }
    let mut output = String::with_capacity(template.len());
    let mut rest = template.as_str();
    let replacements = [
        ("\"<RELAY>\"", json(relay)),
        ("\"<CFG>\"", json(cfg)),
        ("<BASE>", json(base).trim_matches('"').to_owned()),
        ("{T}", timeout.to_string()),
    ];
    while let Some((at, marker, value)) = replacements
        .iter()
        .filter_map(|(marker, value)| rest.find(marker).map(|at| (at, marker, value)))
        .min_by_key(|(at, _, _)| *at)
    {
        output.push_str(&rest[..at]);
        output.push_str(value);
        rest = &rest[at + marker.len()..];
    }
    output.push_str(rest);
    output
}

pub fn settings(
    command: Option<&str>,
    padding: u64,
    refresh: Option<u64>,
    bell: bool,
    hooks: Option<&str>,
) -> String {
    let mut fields = Vec::new();
    if let Some(command) = command {
        let refresh = refresh.map_or_else(String::new, |seconds| {
            format!(",\n    \"refreshInterval\": {seconds}")
        });
        fields.push(format!(
            "  \"statusLine\": {{\n    \"type\": \"command\",\n    \"command\": {},\n    \"padding\": {padding}{refresh}\n  }}",
            json(command),
        ));
    }
    if bell {
        fields.push("  \"preferredNotifChannel\": \"terminal_bell\"".into());
    }
    if let Some(hooks) = hooks {
        fields.push(
            hooks
                .strip_prefix("{\n")
                .and_then(|s| s.strip_suffix("\n}\n"))
                .unwrap_or(hooks)
                .to_owned(),
        );
    }
    if fields.is_empty() {
        return "{}\n".into();
    }
    format!("{{\n{}\n}}\n", fields.join(",\n"))
}
