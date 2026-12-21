//! Gemini per-session defaults, including the read-only admin merge (05 §4.2, §4.5).

use std::path::Path;

use serde_json::{Value, json};

const TEMPLATE: &str = include_str!("system-defaults.json.in");

pub struct Rendered {
    pub text: String,
    pub hooks_injected: bool,
}

#[must_use]
pub fn safe_path(path: &Path) -> bool {
    path.is_absolute()
        && path.to_str().is_some_and(|path| {
            !path.contains(|ch: char| ch.is_control() || matches!(ch, '$' | '`' | '"'))
        })
}

/// The machine-wide defaults file (11 §4.6): the per-session hooks and settings, with commands
/// that do not name a session. Each hook reads the session from `SWITCHBAY_HOOK_CFG`, which
/// Switchbay sets in every Gemini session's environment; outside Switchbay the variable is unset
/// and the relay answers `{}`. `None` when `relay` is not a safe absolute path.
#[must_use]
pub fn machine_defaults(relay: &Path) -> Option<String> {
    if !safe_path(relay) {
        return None;
    }
    let text = TEMPLATE
        .replace("'<CFG>'", "\\\"$env:SWITCHBAY_HOOK_CFG\\\"")
        .replace("<RELAY>", &quote(relay));
    let value: Value = serde_json::from_str(&text).ok()?;
    Some(format!("{}\n", serde_json::to_string_pretty(&value).ok()?))
}

fn quote(path: &Path) -> String {
    Value::String(path.to_string_lossy().replace('\'', "''"))
        .to_string()
        .trim_matches('"')
        .to_owned()
}

pub fn render(
    relay: &Path,
    cfg: &Path,
    admin: Option<Value>,
    tool_hooks: bool,
    enable_hooks: bool,
) -> Rendered {
    let hooks_injected = enable_hooks && safe_path(relay) && safe_path(cfg);
    let relay = quote(relay);
    let cfg = quote(cfg);
    let mut text = String::new();
    // Substitute the two path placeholders in a single pass, without interpreting file names.
    for (index, piece) in TEMPLATE.split('<').enumerate() {
        if index == 0 {
            text.push_str(piece);
            continue;
        }
        if let Some(rest) = piece.strip_prefix("RELAY>") {
            text.push_str(&relay);
            text.push_str(rest);
        } else if let Some(rest) = piece.strip_prefix("CFG>") {
            text.push_str(&cfg);
            text.push_str(rest);
        }
    }
    if admin.is_some() || tool_hooks || !hooks_injected {
        let mut value: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
        if !hooks_injected {
            if let Some(object) = value.as_object_mut() {
                object.remove("hooks");
            }
        } else if tool_hooks {
            for (event, slug) in [("BeforeTool", "before-tool"), ("AfterTool", "after-tool")] {
                let cfg: String = serde_json::from_str(&format!("\"{cfg}\"")).unwrap_or_default();
                let relay: String =
                    serde_json::from_str(&format!("\"{relay}\"")).unwrap_or_default();
                value["hooks"][event] = json!([{ "hooks": [{
                    "type": "command", "name": format!("switchbay-{slug}"),
                    "command": format!("& '{relay}' gemini {event} --cfg '{cfg}'"),
                    "timeout": 10000,
                }] }]);
            }
        }
        if let Some(admin) = admin.filter(Value::is_object) {
            merge(&mut value, admin, 0, false);
        }
        text = format!(
            "{}\n",
            serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into())
        );
    }
    Rendered {
        text,
        hooks_injected,
    }
}

fn merge(default: &mut Value, admin: Value, depth: usize, hooks: bool) {
    match (default, admin) {
        (Value::Object(default), Value::Object(admin)) => {
            for (key, new) in admin {
                let hooks = hooks || depth == 0 && key == "hooks";
                merge(
                    default.entry(key).or_insert(Value::Null),
                    new,
                    depth + 1,
                    hooks,
                );
            }
        }
        (Value::Array(default), Value::Array(mut admin)) if hooks && depth == 2 => {
            admin.append(default);
            *default = admin;
        }
        (default, admin) => *default = admin,
    }
}

/// Parses JSONC without altering characters in strings or expanding environment references.
#[must_use]
pub fn parse_settings(input: &[u8]) -> Option<Value> {
    let mut clean = Vec::with_capacity(input.len());
    let mut input = input
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(input)
        .iter()
        .copied()
        .peekable();
    let mut inside_string = false;
    let mut possible_trailing_comma = None;
    while let Some(byte) = input.next() {
        if inside_string {
            clean.push(byte);
            match byte {
                b'\\' => clean.push(input.next()?),
                b'"' => inside_string = false,
                _ => (),
            }
            continue;
        }
        if byte == b'/' && input.next_if(|c| *c == b'/').is_some() {
            for next in input.by_ref() {
                if next == b'\n' {
                    break;
                }
            }
            clean.push(b' ');
            continue;
        }
        if byte == b'/' && input.next_if(|c| *c == b'*').is_some() {
            loop {
                if input.next()? == b'*' && input.next_if(|c| *c == b'/').is_some() {
                    break;
                }
            }
            clean.push(b' ');
            continue;
        }
        if matches!(byte, b'}' | b']')
            && let Some(index) = possible_trailing_comma
        {
            clean[index] = b' ';
        }
        if !byte.is_ascii_whitespace() {
            possible_trailing_comma = (byte == b',').then_some(clean.len());
        }
        inside_string = byte == b'"';
        clean.push(byte);
    }
    serde_json::from_slice::<Value>(&clean)
        .ok()
        .filter(Value::is_object)
}
