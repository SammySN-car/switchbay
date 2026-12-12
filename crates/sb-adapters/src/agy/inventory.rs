//! Antigravity CLI inventory commands (`research_notes/Unknowns resolution/antigravity.md`).
//!
//! agy is not installed on the development machine, so no output was recorded: the plugin
//! parser accepts the common JSON shapes and `mcp list` uses the tolerant line parser.

use sb_protocol::{InventoryItem, InventoryItemKind};

use crate::inventory::{InventoryCommand, parse_mcp_lines, parse_plugins};

/// `plugin list --json` always; `mcp list` may start servers: explicit click only.
#[must_use]
pub fn commands() -> Vec<InventoryCommand> {
    vec![
        InventoryCommand::new("plugin_list", &["plugin", "list", "--json"], false),
        InventoryCommand::new("mcp_list", &["mcp", "list"], true),
    ]
}

/// Parses the output of command `id`.
///
/// # Errors
/// A message when the output is not in the expected shape.
pub fn parse(id: &str, stdout: &str, origin: &str) -> Result<Vec<InventoryItem>, String> {
    match id {
        "plugin_list" => parse_plugins(stdout, InventoryItemKind::Plugin, origin),
        "mcp_list" => Ok(parse_mcp_lines(stdout, origin)),
        other => Err(format!("unknown command {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_wrapped_plugin_lists() {
        let out = r#"{"plugins":[{"name":"review","enabled":false,"version":"1.0.0"}]}"#;
        let items = parse("plugin_list", out, "agy plugin list --json").expect("parse");
        assert_eq!(items[0].name, "review");
        assert_eq!(items[0].enabled, Some(false));
        assert!(parse("plugin_list", "not json", "o").is_err());
    }
}
