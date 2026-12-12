//! Gemini CLI inventory commands (`05 §4.8`).

use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use sb_protocol::{InventoryItem, InventoryItemKind, InventoryScope};

use crate::inventory::{InventoryCommand, detail, item, parse_plugins, program_only, safe_url};

/// Shown before `gemini mcp list` runs (FR-902).
pub const MCP_NOTICE: &str =
    "Gemini will start each stdio MCP server and connect to each remote server.";

/// `extensions list -o json` and `skills list --all` are read-only; `mcp list` spawns servers.
/// `configured_servers` sets the `mcp list` limit to `10 s + 6 s × N`, at most 120 s.
#[must_use]
pub fn commands(configured_servers: usize) -> Vec<InventoryCommand> {
    let mut mcp = InventoryCommand::new("mcp_list", &["mcp", "list"], true);
    let secs = 10 + 6 * u64::try_from(configured_servers).unwrap_or(u64::MAX / 8);
    mcp.timeout = Duration::from_secs(secs.min(120));
    vec![
        InventoryCommand::new(
            "extensions_list",
            &["extensions", "list", "-o", "json"],
            false,
        ),
        InventoryCommand::new("skills_list", &["skills", "list", "--all"], false),
        mcp,
    ]
}

static MCP_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(\S+)\s+(.+?)(?: \(from (.+?)\))?: (.*) - (Connected|Connecting|Blocked|Disabled|Disconnected)$",
    )
    .expect("static regex")
});
static SKILL_HEAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\S+) \[(Enabled|Disabled)\]( \[Built-in\])?\s*$").expect("static regex")
});

/// Parses the output of command `id` (stdout and stderr together for `mcp list`).
///
/// # Errors
/// A message when the output is not in the expected shape.
pub fn parse(id: &str, stdout: &str, origin: &str) -> Result<Vec<InventoryItem>, String> {
    match id {
        "extensions_list" => parse_plugins(stdout, InventoryItemKind::Extension, origin),
        "skills_list" => Ok(parse_skills(stdout, origin)),
        "mcp_list" => Ok(parse_mcp(stdout, origin)),
        other => Err(format!("unknown command {other}")),
    }
}

fn parse_mcp(output: &str, origin: &str) -> Vec<InventoryItem> {
    let untrusted = output.contains("disabled because this folder is untrusted");
    output
        .lines()
        .filter_map(|line| {
            let caps = MCP_LINE.captures(line.trim())?;
            let mut it = item(
                InventoryItemKind::McpServer,
                &caps[2],
                InventoryScope::User,
                origin,
            );
            let status = &caps[5];
            it.status = Some(if untrusted {
                "not checked (folder untrusted)".to_owned()
            } else {
                status.to_owned()
            });
            if let Some(ext) = caps.get(3) {
                it.scope = InventoryScope::Extension;
                detail(&mut it, "extension", ext.as_str());
            }
            let target = caps[4].trim();
            let (target, transport) = match target.rsplit_once(" (") {
                Some((t, kind)) => (t, kind.trim_end_matches(')')),
                None => (target, ""),
            };
            detail(&mut it, "transport", transport);
            if target.contains("://") {
                detail(&mut it, "url", safe_url(target));
            } else {
                detail(&mut it, "command", program_only(target));
            }
            Some(it)
        })
        .collect()
}

fn parse_skills(stdout: &str, origin: &str) -> Vec<InventoryItem> {
    let mut items: Vec<InventoryItem> = Vec::new();
    for line in stdout.lines() {
        if let Some(caps) = SKILL_HEAD.captures(line.trim_end()) {
            let scope = if caps.get(3).is_some() {
                InventoryScope::System
            } else {
                InventoryScope::User
            };
            let mut it = item(InventoryItemKind::Skill, &caps[1], scope, origin);
            it.enabled = Some(&caps[2] == "Enabled");
            items.push(it);
            continue;
        }
        let Some(last) = items.last_mut() else {
            continue;
        };
        let trimmed = line.trim();
        if let Some(text) = trimmed.strip_prefix("Description:") {
            detail(last, "description", text.trim());
        } else if let Some(text) = trimmed.strip_prefix("Location:") {
            last.path = Some(text.trim().to_owned());
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    const MCP: &str = include_str!("../../fixtures/inventory/gemini_mcp_list_untrusted.txt");
    const SKILLS: &str = include_str!("../../fixtures/inventory/gemini_skills_list_all.txt");
    const EXTENSIONS: &str = include_str!("../../fixtures/inventory/gemini_extensions_list.json");

    #[test]
    fn golden_mcp_list_untrusted() {
        let items = parse("mcp_list", MCP, "gemini mcp list").expect("parse");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "demo");
        assert_eq!(
            items[0].status.as_deref(),
            Some("not checked (folder untrusted)")
        );
        let d = items[0].details.as_ref().expect("details");
        assert_eq!(d["command"], "cmd");
        assert_eq!(d["transport"], "stdio");
        let r = items[1].details.as_ref().expect("details");
        assert_eq!(r["url"], "http://127.0.0.1:9/mcp");
        assert_eq!(r["transport"], "http");
    }

    #[test]
    fn connected_lines_and_extensions() {
        let out = "✓ ctx (from tools-ext): npx (stdio) - Connected\n";
        let items = parse("mcp_list", out, "gemini mcp list").expect("parse");
        assert_eq!(items[0].status.as_deref(), Some("Connected"));
        assert_eq!(items[0].scope, InventoryScope::Extension);
    }

    #[test]
    fn golden_skills_list_all() {
        let items = parse("skills_list", SKILLS, "gemini skills list --all").expect("parse");
        assert_eq!(
            items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["antigravity-support", "skill-creator"]
        );
        assert!(
            items
                .iter()
                .all(|i| i.scope == InventoryScope::System && i.enabled == Some(true))
        );
        assert!(
            items[0]
                .path
                .as_deref()
                .is_some_and(|p| p.ends_with("SKILL.md"))
        );
    }

    #[test]
    fn golden_extensions_empty() {
        assert_eq!(
            parse("extensions_list", EXTENSIONS, "o").expect("parse"),
            Vec::new()
        );
    }

    #[test]
    fn mcp_limit_scales_with_servers() {
        let limit = |n| {
            commands(n)
                .into_iter()
                .find(|c| c.id == "mcp_list")
                .expect("mcp")
                .timeout
        };
        assert_eq!(limit(2), Duration::from_secs(22));
        assert_eq!(limit(40), Duration::from_secs(120));
    }
}
