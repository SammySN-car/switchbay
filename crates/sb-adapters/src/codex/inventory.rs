//! Codex CLI inventory commands (`05 §3.8`).

use sb_protocol::{InventoryItem, InventoryItemKind, InventoryScope};
use serde_json::Value;

use crate::inventory::{
    InventoryCommand, array, boolean, detail, item, parse_plugins, program_only, safe_url, text,
};

/// `mcp list --json` reads config only; `plugin list --json` contacts remote marketplaces,
/// so it runs only with the explicit "Check MCP servers / include marketplaces" click.
#[must_use]
pub fn commands() -> Vec<InventoryCommand> {
    vec![
        InventoryCommand::new("mcp_list", &["mcp", "list", "--json"], false),
        InventoryCommand::new("plugin_list", &["plugin", "list", "--json"], true),
    ]
}

/// Parses the output of command `id`.
///
/// # Errors
/// A message when the output is not in the expected shape.
pub fn parse(id: &str, stdout: &str, origin: &str) -> Result<Vec<InventoryItem>, String> {
    match id {
        "mcp_list" => parse_mcp(stdout, origin),
        "plugin_list" => parse_plugins(stdout, InventoryItemKind::Plugin, origin),
        other => Err(format!("unknown command {other}")),
    }
}

fn names(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Object(map)) => map.keys().cloned().collect(),
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_mcp(stdout: &str, origin: &str) -> Result<Vec<InventoryItem>, String> {
    let value: Value = serde_json::from_str(stdout.trim()).map_err(|e| format!("not JSON: {e}"))?;
    let list = array(&value, &["servers"]).ok_or_else(|| "expected a JSON array".to_owned())?;
    Ok(list
        .iter()
        .filter_map(|server| {
            let name = text(server, &["name"])?;
            let mut it = item(
                InventoryItemKind::McpServer,
                name,
                InventoryScope::User,
                origin,
            );
            it.enabled = boolean(server, &["enabled"]);
            it.status = text(server, &["disabled_reason"]).map(str::to_owned);
            let transport = server.get("transport").unwrap_or(&Value::Null);
            if let Some(kind) = text(transport, &["type"]) {
                detail(&mut it, "transport", kind);
            }
            if let Some(command) = text(transport, &["command"]) {
                detail(&mut it, "command", program_only(command));
            }
            if let Some(url) = text(transport, &["url"]) {
                detail(&mut it, "url", safe_url(url));
            }
            // Values can be secrets: keep variable and header names only.
            let mut env = names(transport.get("env"));
            env.extend(names(transport.get("env_vars")));
            if !env.is_empty() {
                detail(&mut it, "envNames", env);
            }
            let headers = names(transport.get("http_headers"));
            if !headers.is_empty() {
                detail(&mut it, "headerNames", headers);
            }
            if let Some(auth) = text(server, &["auth_status"]) {
                detail(&mut it, "auth", auth);
            }
            Some(it)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MCP: &str = include_str!("../../fixtures/inventory/codex_mcp_list.json");

    #[test]
    fn golden_mcp_list_json_keeps_names_not_values() {
        let items = parse("mcp_list", MCP, "codex mcp list --json").expect("parse");
        assert_eq!(
            items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["demo", "remote"]
        );
        let demo = items[0].details.as_ref().expect("details");
        assert_eq!(demo["transport"], "stdio");
        assert_eq!(demo["command"], "cmd");
        assert_eq!(demo["envNames"], serde_json::json!(["LOG"]));
        let remote = items[1].details.as_ref().expect("details");
        assert_eq!(remote["url"], "http://127.0.0.1:9/mcp");
        assert_eq!(items[0].enabled, Some(true));
        let all = serde_json::to_string(&items).expect("json");
        assert!(!all.contains("\"1\""), "env values never stored: {all}");
        assert!(!all.contains("/c"), "arguments never stored: {all}");
    }

    #[test]
    fn marketplace_listing_is_opt_in() {
        let quiet = crate::inventory::select(commands(), false);
        assert_eq!(quiet.iter().map(|c| c.id).collect::<Vec<_>>(), ["mcp_list"]);
    }
}
