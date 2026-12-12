//! Claude Code inventory commands (`05 §2.9`).

use sb_protocol::{InventoryItem, InventoryItemKind};

use crate::inventory::{InventoryCommand, parse_mcp_lines, parse_plugins};

/// `plugin list --json` always; `mcp list` health-checks servers: explicit click only.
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
    use sb_protocol::InventoryScope;

    const PLUGINS: &str = include_str!("../../fixtures/inventory/claude_plugin_list.json");
    const MCP: &str = include_str!("../../fixtures/inventory/claude_mcp_list_untrusted.txt");

    #[test]
    fn golden_plugin_list_json() {
        let items = parse("plugin_list", PLUGINS, "claude plugin list --json").expect("parse");
        assert_eq!(items.len(), 5);
        let first = &items[0];
        assert_eq!(first.name, "cc-plugin-agents-md@builtin");
        assert_eq!(first.kind, InventoryItemKind::Plugin);
        assert_eq!(first.scope, InventoryScope::User);
        assert_eq!(first.enabled, Some(true));
        let details = first.details.as_ref().expect("details");
        assert_eq!(details["displayName"], "AGENTS.md");
        assert_eq!(details["version"], "unknown");
        assert!(
            items
                .iter()
                .all(|i| i.origin == "claude plugin list --json")
        );
    }

    #[test]
    fn golden_mcp_list_untrusted() {
        let items = parse("mcp_list", MCP, "claude mcp list").expect("parse");
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].name, "demo");
        assert!(
            items[0]
                .status
                .as_deref()
                .is_some_and(|s| s.starts_with("Not checked"))
        );
        let details = items[0].details.as_ref().expect("details");
        assert_eq!(details["command"], "cmd", "arguments are dropped");
    }

    #[test]
    fn health_check_is_opt_in() {
        let quiet = crate::inventory::select(commands(), false);
        assert_eq!(
            quiet.iter().map(|c| c.id).collect::<Vec<_>>(),
            ["plugin_list"]
        );
        assert_eq!(crate::inventory::select(commands(), true).len(), 2);
    }
}
