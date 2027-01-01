//! What each agent loads: its skills, servers, hooks and instruction files. Read only.

use sb_protocol::{
    AgentId, InventoryGetResult, InventoryItem, InventoryItemKind, InventoryScope,
    InventorySnapshot, InventoryUpdatedNotification, OperationResult,
};
use serde_json::{Value, json};

use crate::app::{App, read};
use crate::diagnostics::ALREADY_RUNNING;
use crate::launch::DEFAULT_PROFILE;
use crate::model::agent_id;

/// The agents a scan covers. Custom commands have nothing to list.
pub const SCANNED: [AgentId; 4] = [
    AgentId::Claude,
    AgentId::Codex,
    AgentId::Gemini,
    AgentId::Agy,
];

#[derive(Default)]
pub struct Stock {
    pub profile: Option<String>,
    /// The repository looked at besides the person's own files. Empty for none, and `None` for
    /// the first one there is.
    pub repo: Option<String>,
    pub snapshots: Vec<InventorySnapshot>,
    /// The agent whose list is open, or `None` for the files several agents read.
    pub agent: Option<AgentId>,
    /// The running scan and how many agents it still has to report on.
    pub scan: Option<(String, usize)>,
    pub asked: bool,
    pub error: Option<String>,
}

impl Stock {
    pub fn scanning(&self) -> bool {
        self.asked || self.scan.is_some()
    }

    pub fn of(&self, agent: AgentId) -> Option<&InventorySnapshot> {
        self.snapshots.iter().find(|s| s.agent == agent)
    }

    /// Files whose readers are known, once each.
    pub fn shared(&self) -> Vec<&InventoryItem> {
        let items = self.snapshots.iter().flat_map(|s| &s.items);
        let mut items: Vec<_> = items
            .filter(|i| i.path.is_some() && detail(i, "visibleTo").is_some())
            .collect();
        let place = |i: &InventoryItem| i.path.as_deref().unwrap_or_default().to_lowercase();
        items.sort_by_key(|i| (kind_label(i.kind), i.name.to_lowercase(), place(i)));
        items.dedup_by_key(|i| place(i));
        items
    }
}

fn detail<'a>(item: &'a InventoryItem, name: &str) -> Option<&'a Value> {
    item.details.as_ref()?.get(name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sees {
    Yes,
    No,
    /// Depends on something, named in the note.
    Maybe,
}

/// Whether an agent reads a shared file, and what that depends on.
pub fn sees(item: &InventoryItem, agent: AgentId) -> (Sees, Option<&str>) {
    let word = |name| detail(item, name)?.get(agent_id(agent))?.as_str();
    let sees = match word("visibleTo") {
        Some("yes") => Sees::Yes,
        Some("conditional") => Sees::Maybe,
        _ => Sees::No,
    };
    (sees, word("visibleNote"))
}

pub fn kind_label(kind: InventoryItemKind) -> &'static str {
    match kind {
        InventoryItemKind::Plugin => "Plugin",
        InventoryItemKind::Extension => "Extension",
        InventoryItemKind::McpServer => "MCP server",
        InventoryItemKind::Skill => "Skill",
        InventoryItemKind::Hook => "Hook",
        InventoryItemKind::InstructionFile => "Instruction file",
        InventoryItemKind::Subagent => "Subagent",
        InventoryItemKind::Command => "Command",
    }
}

fn scope_label(scope: InventoryScope) -> &'static str {
    match scope {
        InventoryScope::User => "yours",
        InventoryScope::Project => "project",
        InventoryScope::Local => "only here",
        InventoryScope::Plugin => "from a plugin",
        InventoryScope::Managed => "set by your organisation",
        InventoryScope::System => "built in",
        InventoryScope::Extension => "from an extension",
    }
}

/// Where an item belongs and how it is doing.
pub fn standing(item: &InventoryItem) -> String {
    let state = item.status.clone().or_else(|| {
        let on = item.enabled?;
        Some(if on { "enabled" } else { "disabled" }.into())
    });
    let about = [
        Some(kind_label(item.kind).to_owned()),
        Some(scope_label(item.scope).to_owned()),
        state,
    ];
    let about: Vec<_> = about.into_iter().flatten().collect();
    about.join(", ")
}

/// What an item says about itself.
pub fn described(item: &InventoryItem) -> String {
    let names = ["description", "command", "url", "transport", "version"];
    let words = names.iter().filter_map(|name| detail(item, name)?.as_str());
    let mut parts: Vec<_> = words.map(str::to_owned).collect();
    if let Some(names) = detail(item, "envNames").and_then(Value::as_array) {
        let names: Vec<_> = names.iter().filter_map(Value::as_str).collect();
        parts.push(format!("Variables: {}", names.join(", ")));
    }
    if let Some(count) = detail(item, "count").and_then(Value::as_i64) {
        parts.push(format!(
            "{count} {}",
            if count == 1 { "hook" } else { "hooks" }
        ));
    }
    parts.join("\n")
}

impl App {
    #[must_use]
    pub fn stock_profile(&self) -> &str {
        self.stock.profile.as_deref().unwrap_or(DEFAULT_PROFILE)
    }

    /// The repository the page is about, unless it is only about the person's own files.
    #[must_use]
    pub fn stock_repo(&self) -> Option<String> {
        let first = || self.model.recent_folders().into_iter().next();
        let repo = self.stock.repo.clone().or_else(first);
        repo.filter(|repo| !repo.is_empty())
    }

    fn stock_params(&self) -> Value {
        let mut params = json!({ "profileId": self.stock_profile() });
        if let Some(repo) = self.stock_repo() {
            params["repoPath"] = repo.into();
        }
        params
    }

    /// Shows the last scan of the chosen profile and repository.
    pub fn take_stock(&mut self) {
        self.stock.snapshots.clear();
        self.stock.error = None;
        let params = self.stock_params();
        let about = params.clone();
        self.ask("inventory.get", params, move |app, answer, _| {
            if app.stock_params() != about {
                return;
            }
            match read::<InventoryGetResult>(answer) {
                Ok(mut result) => {
                    // The daemon looks for the repository by its real path. Without one, scans of
                    // a repository would show things that belong to it alone.
                    if about.get("repoPath").is_none() {
                        result.snapshots.retain(|s| s.repo_path.is_none());
                    }
                    app.stock.snapshots = result.snapshots;
                }
                Err(why) => app.stock.error = Some(why),
            }
        });
    }

    /// `servers` starts every configured MCP server to see whether it answers, so it needs a yes
    /// from a person first.
    pub fn scan(&mut self, servers: bool) {
        if self.stock.scanning() {
            return;
        }
        self.stock.asked = true;
        self.stock.error = None;
        let mut params = self.stock_params();
        if servers {
            params["includeHealthChecks"] = true.into();
        }
        self.ask("inventory.scan", params, |app, answer, _| {
            app.stock.asked = false;
            let running = matches!(&answer, Err(f) if f.code == Some(ALREADY_RUNNING));
            match read::<OperationResult>(answer) {
                Ok(started) => app.stock.scan = Some((started.operation_id, SCANNED.len())),
                Err(_) if running => {
                    app.stock.error = Some("A scan is already running for this profile.".into());
                }
                Err(why) => app.stock.error = Some(why),
            }
        });
    }

    pub fn scanned(&mut self, params: Value) {
        let Ok(event) = serde_json::from_value::<InventoryUpdatedNotification>(params) else {
            return;
        };
        let Some((scan, left)) = &mut self.stock.scan else {
            return;
        };
        if *scan != event.operation_id {
            return;
        }
        *left -= 1;
        if *left == 0 {
            self.stock.scan = None;
        }
        let agent = event.snapshot.agent;
        self.stock.snapshots.retain(|s| s.agent != agent);
        self.stock.snapshots.push(event.snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_several_agents_read_is_listed_once() {
        let stock = crate::sample::stock(0);
        let shared = stock.shared();
        let names: Vec<_> = shared.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["AGENTS.md", "review-notes"]);
        assert_eq!(sees(shared[0], AgentId::Codex), (Sees::Yes, None));
        assert_eq!(sees(shared[0], AgentId::Claude).0, Sees::No);
        let (sees, note) = sees(shared[0], AgentId::Gemini);
        assert_eq!(sees, Sees::Maybe);
        assert!(note.is_some());
    }

    #[test]
    fn a_scan_is_over_once_every_agent_reported() {
        let mut app = App::default();
        app.stock.scan = Some(("op_1".into(), SCANNED.len()));
        for snapshot in crate::sample::stock(0).snapshots {
            assert!(app.stock.scanning());
            app.scanned(json!({ "operationId": "op_0", "snapshot": &snapshot }));
            app.scanned(json!({ "operationId": "op_1", "snapshot": &snapshot }));
        }
        assert!(!app.stock.scanning());
        assert_eq!(app.stock.snapshots.len(), SCANNED.len());
    }
}
