//! Read-only Claude statusline chaining metadata and injected relay command.

use std::path::Path;

use serde_json::{Value, json};

#[must_use]
pub fn chain(statusline: &Value, shell: &Path) -> Option<Value> {
    if statusline["type"] != "command" {
        return None;
    }
    Some(json!({
        "command": statusline.get("command")?.as_str()?,
        "fallbackShell": shell,
    }))
}

#[must_use]
pub fn relay_command(relay: &Path, cfg: &Path, bash: bool) -> String {
    let safe = |path: &str| {
        !path.contains(|c: char| c.is_whitespace() || "'\"`$&;|()<>{}[]%!^".contains(c))
    };
    let forward = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let unquoted = |p: &Path| {
        let full = forward(p);
        if safe(&full) {
            Some(full)
        } else {
            sb_pty::winenv::short_path(p)
                .map(|p| forward(&p))
                .filter(|s| safe(s))
        }
    };
    if let (Some(relay), Some(cfg)) = (unquoted(relay), unquoted(cfg)) {
        return format!("{relay} claude statusline --cfg {cfg}");
    }
    if bash {
        let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        return format!(
            "{} claude statusline --cfg {}",
            quote(&forward(relay)),
            quote(&forward(cfg))
        );
    }
    let quote = |path: &Path| format!("'{}'", path.to_string_lossy().replace('\'', "''"));
    format!("& {} claude statusline --cfg {}", quote(relay), quote(cfg))
}
