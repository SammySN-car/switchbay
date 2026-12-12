//! Read-only inventory commands and shared parsing helpers (`11 §3`, FR-901, FR-902, FR-906).
//!
//! Parsers never keep secrets that list commands can print: MCP `env` / header **values**,
//! command arguments and URL query strings are dropped; only names, the program and the
//! URL without its query survive.

use std::collections::BTreeMap;
use std::time::Duration;

use sb_protocol::{InventoryItem, InventoryItemKind, InventoryScope};
use serde_json::Value;

/// Default limit for one inventory command (`11 §3.1`).
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);

/// One read-only CLI invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryCommand {
    /// Parser key, e.g. `plugin_list`.
    pub id: &'static str,
    /// Arguments after the program.
    pub args: Vec<&'static str>,
    /// Starts or contacts MCP servers or remote marketplaces: explicit click only (FR-902).
    pub health_check: bool,
    pub timeout: Duration,
}

impl InventoryCommand {
    pub(crate) fn new(id: &'static str, args: &[&'static str], health_check: bool) -> Self {
        Self {
            id,
            args: args.to_vec(),
            health_check,
            timeout: COMMAND_TIMEOUT,
        }
    }

    /// The `origin` shown with each item (FR-906), e.g. `claude plugin list --json`.
    #[must_use]
    pub fn origin(&self, program: &str) -> String {
        std::iter::once(program)
            .chain(self.args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Keeps the commands allowed for this scan.
#[must_use]
pub fn select(all: Vec<InventoryCommand>, include_health_checks: bool) -> Vec<InventoryCommand> {
    all.into_iter()
        .filter(|c| include_health_checks || !c.health_check)
        .collect()
}

pub(crate) fn item(
    kind: InventoryItemKind,
    name: impl Into<String>,
    scope: InventoryScope,
    origin: &str,
) -> InventoryItem {
    InventoryItem {
        kind,
        name: name.into(),
        scope,
        enabled: None,
        status: None,
        path: None,
        origin: origin.to_owned(),
        details: None,
    }
}

pub(crate) fn detail(item: &mut InventoryItem, key: &str, value: impl Into<Value>) {
    let value = value.into();
    if value.is_null() || value.as_str() == Some("") {
        return;
    }
    item.details
        .get_or_insert_with(BTreeMap::new)
        .insert(key.to_owned(), value);
}

pub(crate) fn scope_of(text: Option<&str>) -> InventoryScope {
    match text.map(str::to_ascii_lowercase).as_deref() {
        Some("project") => InventoryScope::Project,
        Some("local") => InventoryScope::Local,
        Some("managed" | "enterprise" | "policy") => InventoryScope::Managed,
        Some("system" | "builtin" | "built-in") => InventoryScope::System,
        Some("plugin") => InventoryScope::Plugin,
        Some("extension") => InventoryScope::Extension,
        _ => InventoryScope::User,
    }
}

/// `http(s)://host/path` without user info, query or fragment.
#[must_use]
pub fn safe_url(url: &str) -> String {
    let cut = url.find(['?', '#']).map_or(url, |i| &url[..i]);
    match cut.split_once("://") {
        Some((scheme, rest)) => {
            let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
            format!("{scheme}://{rest}")
        }
        None => cut.to_owned(),
    }
}

/// The program of a command line, without its arguments (which can carry tokens).
#[must_use]
pub fn program_only(command: &str) -> String {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return rest.split('"').next().unwrap_or_default().to_owned();
    }
    command
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// A JSON array, or the first array under one of `keys` in an object.
pub(crate) fn array<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Vec<Value>> {
    value
        .as_array()
        .or_else(|| keys.iter().find_map(|k| value.get(*k)?.as_array()))
}

pub(crate) fn text<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| value.get(*k)?.as_str())
}

pub(crate) fn boolean(value: &Value, keys: &[&str]) -> Option<bool> {
    keys.iter().find_map(|k| value.get(*k)?.as_bool())
}

/// Parses tolerant plugin/extension JSON (`[{name|id, enabled|isActive, version, …}]`).
pub(crate) fn parse_plugins(
    stdout: &str,
    kind: InventoryItemKind,
    origin: &str,
) -> Result<Vec<InventoryItem>, String> {
    let value: Value = serde_json::from_str(stdout.trim()).map_err(|e| format!("not JSON: {e}"))?;
    let list = array(&value, &["plugins", "extensions", "items"])
        .ok_or_else(|| "expected a JSON array".to_owned())?;
    Ok(list
        .iter()
        .filter_map(|entry| {
            let name = text(entry, &["id", "name"])?;
            let mut it = item(
                kind,
                name,
                scope_of(text(entry, &["scope", "source"])),
                origin,
            );
            it.enabled = boolean(entry, &["enabled", "isActive", "installed"]);
            for (key, from) in [
                ("version", &["version"][..]),
                ("displayName", &["displayName", "display_name"]),
                ("description", &["summary", "description"]),
                ("marketplace", &["marketplace"]),
            ] {
                if let Some(v) = text(entry, from) {
                    detail(&mut it, key, v);
                }
            }
            it.path = text(entry, &["path", "installPath"]).map(str::to_owned);
            Some(it)
        })
        .collect())
}

/// Lines like `name: target - status` (`claude mcp list`, and the agy fallback).
pub(crate) fn parse_mcp_lines(stdout: &str, origin: &str) -> Vec<InventoryItem> {
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (name, rest) = line.split_once(": ")?;
            if name.is_empty() || name.contains(char::is_whitespace) {
                return None;
            }
            let (target, status) = rest.rsplit_once(" - ")?;
            let target = target.trim().trim_end_matches(" -").trim();
            let mut it = item(
                InventoryItemKind::McpServer,
                name,
                InventoryScope::User,
                origin,
            );
            it.status = Some(status.trim().to_owned());
            if target.contains("://") {
                detail(&mut it, "url", safe_url(program_only(target).as_str()));
            } else {
                detail(&mut it, "command", program_only(target));
            }
            Some(it)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_commands_lose_secrets() {
        assert_eq!(
            safe_url("https://u:pw@example.com/mcp?token=abc#x"),
            "https://example.com/mcp"
        );
        assert_eq!(program_only("npx -y server --api-key sk-123"), "npx");
        assert_eq!(
            program_only("\"C:\\Program Files\\x.exe\" --k v"),
            "C:\\Program Files\\x.exe"
        );
    }
}
