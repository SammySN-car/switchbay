//! Inventory file scan (`11 §3.2`, FR-903, FR-905) and the "visible to" matrix (`11 §3.3`).
//!
//! Files are opened read-only with full sharing and at most 1 MiB is read. Credential files,
//! databases and transcripts are never opened (the footprint denylist, `12 §7.1` rule 2).
//! From JSON/TOML settings only `hooks`, `mcpServers` / `mcp_servers`, `enabledPlugins`,
//! `extraKnownMarketplaces`, `statusLine` (presence) and `permissions` (counts) are read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sb_adapters::inventory::{program_only, safe_url};
use sb_protocol::{AgentId, InventoryError, InventoryItem, InventoryItemKind, InventoryScope};
use serde_json::{Map, Value, json};

use crate::footprint::{denied, expand, read_capped};

const MAX_FILE: u64 = 1024 * 1024;
const AGENTS: [AgentId; 4] = [
    AgentId::Claude,
    AgentId::Codex,
    AgentId::Gemini,
    AgentId::Agy,
];

/// Where one profile's agents keep their files.
#[derive(Debug, Clone, Default)]
pub(crate) struct Roots {
    pub claude: PathBuf,
    pub claude_json: PathBuf,
    pub codex: PathBuf,
    /// `%USERPROFILE%`: `.agents\skills` and agy's `.gemini`.
    pub home: PathBuf,
    /// Parent of the profile's `.gemini` (`GEMINI_CLI_HOME`, else `%USERPROFILE%`).
    pub gemini_home: PathBuf,
    pub program_data: PathBuf,
    pub repo: Option<PathBuf>,
}

/// One item found on disk and the agents whose snapshot lists it.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub agents: Vec<AgentId>,
    pub item: InventoryItem,
}

#[derive(Debug, Default)]
pub(crate) struct Scan {
    pub found: Vec<Found>,
    pub errors: Vec<(Option<AgentId>, InventoryError)>,
    /// Gemini MCP servers configured in the scanned settings (sets the `mcp list` limit).
    pub gemini_mcp_servers: usize,
}

impl Scan {
    /// Items and errors for one agent's snapshot.
    pub(crate) fn for_agent(&self, agent: AgentId) -> (Vec<InventoryItem>, Vec<InventoryError>) {
        let items = self
            .found
            .iter()
            .filter(|f| f.agents.contains(&agent))
            .map(|f| f.item.clone())
            .collect();
        let errors = self
            .errors
            .iter()
            .filter(|(a, _)| a.is_none_or(|a| a == agent))
            .map(|(_, e)| e.clone())
            .collect();
        (items, errors)
    }
}

/// Visibility cell of `11 §3.3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Yes,
    No,
    Conditional(&'static str),
}

type Visibility = [Cell; 4];

fn agent_key(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Claude => "claude",
        AgentId::Codex => "codex",
        AgentId::Gemini => "gemini",
        AgentId::Agy => "agy",
        AgentId::Generic => "generic",
    }
}

fn only(agent: AgentId) -> Visibility {
    AGENTS.map(|a| if a == agent { Cell::Yes } else { Cell::No })
}

fn vis(claude: Cell, codex: Cell, gemini: Cell, agy: Cell) -> Visibility {
    [claude, codex, gemini, agy]
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Reads a file under the rules of `11 §3.2`; `None` when absent or not readable.
fn read(path: &Path, scan: &mut Scan, owner: Option<AgentId>) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    if denied(&name, false) {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() > MAX_FILE {
        scan.errors.push((
            owner,
            InventoryError {
                origin: path_text(path),
                message: "larger than 1 MiB: not read".into(),
            },
        ));
        return None;
    }
    match read_capped(path, MAX_FILE) {
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) => {
            scan.errors.push((
                owner,
                InventoryError {
                    origin: path_text(path),
                    message: format!("could not read: {e}"),
                },
            ));
            None
        }
    }
}

fn json_file(path: &Path, scan: &mut Scan, owner: AgentId) -> Option<Value> {
    let text = read(path, scan, Some(owner))?;
    let parsed = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok();
    if parsed.is_none() {
        scan.errors.push((
            Some(owner),
            InventoryError {
                origin: path_text(path),
                message: "not valid JSON".into(),
            },
        ));
    }
    parsed
}

/// `SKILL.md` / agent front matter: `name` and `description` only.
fn front_matter(text: &str) -> BTreeMap<&'static str, String> {
    let mut out = BTreeMap::new();
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return out;
    }
    for line in lines {
        let line = line.trim_end();
        if line.trim() == "---" {
            break;
        }
        for key in ["name", "description"] {
            if let Some(value) = line.strip_prefix(key).and_then(|r| r.strip_prefix(':')) {
                let value = value.trim().trim_matches(['"', '\'']).trim();
                if !value.is_empty() {
                    out.insert(key, value.chars().take(300).collect());
                }
            }
        }
    }
    out
}

fn base_item(
    kind: InventoryItemKind,
    name: &str,
    scope: InventoryScope,
    path: &Path,
) -> InventoryItem {
    InventoryItem {
        kind,
        name: name.to_owned(),
        scope,
        enabled: None,
        status: None,
        path: Some(path_text(path)),
        origin: path_text(path),
        details: None,
    }
}

fn set(item: &mut InventoryItem, key: &str, value: Value) {
    item.details
        .get_or_insert_with(BTreeMap::new)
        .insert(key.to_owned(), value);
}

impl Scan {
    fn push(&mut self, visibility: Visibility, mut item: InventoryItem) {
        let mut matrix = Map::new();
        let mut notes = Map::new();
        for (agent, cell) in AGENTS.iter().zip(visibility) {
            let (text, note) = match cell {
                Cell::Yes => ("yes", None),
                Cell::No => ("no", None),
                Cell::Conditional(why) => ("conditional", Some(why)),
            };
            matrix.insert(agent_key(*agent).into(), text.into());
            if let Some(why) = note {
                notes.insert(agent_key(*agent).into(), why.into());
            }
        }
        set(&mut item, "visibleTo", Value::Object(matrix));
        if !notes.is_empty() {
            set(&mut item, "visibleNote", Value::Object(notes));
        }
        let agents = AGENTS
            .iter()
            .zip(visibility)
            .filter(|(_, c)| *c != Cell::No)
            .map(|(a, _)| *a)
            .collect();
        self.found.push(Found { agents, item });
    }

    fn owned(&mut self, agent: AgentId, item: InventoryItem) {
        self.found.push(Found {
            agents: vec![agent],
            item,
        });
    }

    fn skills(
        &mut self,
        root: &Path,
        pattern: &str,
        scope: InventoryScope,
        visibility: Visibility,
    ) {
        for path in expand(root, pattern) {
            let Some(text) = read(&path, self, None) else {
                continue;
            };
            let meta = front_matter(&text);
            let fallback = path
                .parent()
                .and_then(Path::file_name)
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let name = meta.get("name").cloned().unwrap_or(fallback);
            let mut item = base_item(InventoryItemKind::Skill, &name, scope, &path);
            if let Some(d) = meta.get("description") {
                set(&mut item, "description", d.clone().into());
            }
            self.push(visibility, item);
        }
    }

    fn markdown(
        &mut self,
        root: &Path,
        pattern: &str,
        kind: InventoryItemKind,
        scope: InventoryScope,
        visibility: Visibility,
    ) {
        for path in expand(root, pattern) {
            if !path.is_file() || std::fs::symlink_metadata(&path).is_err() {
                continue;
            }
            let name = if kind == InventoryItemKind::InstructionFile {
                path.file_name().map(|n| n.to_string_lossy().into_owned())
            } else {
                read(&path, self, None)
                    .and_then(|t| front_matter(&t).remove("name"))
                    .or_else(|| path.file_stem().map(|n| n.to_string_lossy().into_owned()))
            };
            let Some(name) = name else { continue };
            self.push(visibility, base_item(kind, &name, scope, &path));
        }
    }

    fn mcp_servers(
        &mut self,
        agent: AgentId,
        servers: Option<&Value>,
        scope: InventoryScope,
        origin: &Path,
    ) {
        let Some(servers) = servers.and_then(Value::as_object) else {
            return;
        };
        if agent == AgentId::Gemini {
            self.gemini_mcp_servers += servers.len();
        }
        for (name, server) in servers {
            let mut item = base_item(InventoryItemKind::McpServer, name, scope, origin);
            item.path = None;
            if let Some(cmd) = server.get("command").and_then(Value::as_str) {
                set(&mut item, "command", program_only(cmd).into());
            }
            for key in ["url", "httpUrl", "serverUrl"] {
                if let Some(url) = server.get(key).and_then(Value::as_str) {
                    set(&mut item, "url", safe_url(url).into());
                }
            }
            if let Some(env) = server.get("env").and_then(Value::as_object) {
                set(&mut item, "envNames", json!(env.keys().collect::<Vec<_>>()));
            }
            if let Some(kind) = server.get("type").and_then(Value::as_str) {
                set(&mut item, "transport", kind.into());
            }
            if server.get("disabled").and_then(Value::as_bool) == Some(true) {
                item.enabled = Some(false);
            }
            self.owned(agent, item);
        }
    }

    /// `hooks: { Event: [ { matcher?, hooks: [ { command } ] } ] }` → one item per event.
    fn hooks(
        &mut self,
        agent: AgentId,
        hooks: Option<&Value>,
        scope: InventoryScope,
        origin: &Path,
    ) {
        let Some(events) = hooks.and_then(Value::as_object) else {
            return;
        };
        for (event, groups) in events {
            let Some(groups) = groups.as_array() else {
                continue;
            };
            let mut programs = Vec::new();
            for group in groups {
                let inner = group.get("hooks").and_then(Value::as_array);
                for hook in inner
                    .into_iter()
                    .flatten()
                    .chain(inner.is_none().then_some(group))
                {
                    if let Some(cmd) = hook.get("command").and_then(Value::as_str) {
                        programs.push(program_only(cmd));
                    }
                }
            }
            let mut item = base_item(InventoryItemKind::Hook, event, scope, origin);
            item.path = None;
            set(&mut item, "count", programs.len().into());
            set(&mut item, "programs", json!(programs));
            if let Some(m) = groups.iter().find_map(|g| g.get("matcher")?.as_str()) {
                set(&mut item, "matcher", m.into());
            }
            self.owned(agent, item);
        }
    }

    fn claude_settings(&mut self, path: &Path, scope: InventoryScope) {
        let Some(v) = json_file(path, self, AgentId::Claude) else {
            return;
        };
        self.hooks(AgentId::Claude, v.get("hooks"), scope, path);
        self.mcp_servers(AgentId::Claude, v.get("mcpServers"), scope, path);
        if let Some(plugins) = v.get("enabledPlugins").and_then(Value::as_object) {
            for (name, on) in plugins {
                let mut item = base_item(InventoryItemKind::Plugin, name, scope, path);
                item.path = None;
                item.enabled = on.as_bool();
                self.owned(AgentId::Claude, item);
            }
        }
        let mut notes = Map::new();
        if v.get("statusLine").is_some() {
            notes.insert("statusLine".into(), true.into());
        }
        if let Some(perms) = v.get("permissions").and_then(Value::as_object) {
            for (k, list) in perms {
                if let Some(list) = list.as_array() {
                    notes.insert(format!("permissions.{k}"), list.len().into());
                }
            }
        }
        if let Some(m) = v.get("extraKnownMarketplaces").and_then(Value::as_object) {
            notes.insert(
                "extraKnownMarketplaces".into(),
                json!(m.keys().collect::<Vec<_>>()),
            );
        }
        if !notes.is_empty() {
            self.settings_facts(AgentId::Claude, path, scope, notes);
        }
    }

    fn settings_facts(
        &mut self,
        agent: AgentId,
        path: &Path,
        scope: InventoryScope,
        facts: Map<String, Value>,
    ) {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        // The protocol has no settings kind: the file is listed as an instruction file with
        // status `settings`, carrying presence and counts only.
        let mut item = base_item(InventoryItemKind::InstructionFile, &name, scope, path);
        item.status = Some("settings".into());
        for (k, v) in facts {
            set(&mut item, &k, v);
        }
        self.owned(agent, item);
    }

    fn json_config(&mut self, agent: AgentId, path: &Path, scope: InventoryScope) -> Option<Value> {
        let v = json_file(path, self, agent)?;
        self.hooks(agent, v.get("hooks"), scope, path);
        self.mcp_servers(agent, v.get("mcpServers"), scope, path);
        Some(v)
    }

    fn codex_toml(&mut self, path: &Path, scope: InventoryScope) {
        let Some(text) = read(path, self, Some(AgentId::Codex)) else {
            return;
        };
        let Ok(table) = text.parse::<toml::Table>() else {
            self.errors.push((
                Some(AgentId::Codex),
                InventoryError {
                    origin: path_text(path),
                    message: "not valid TOML".into(),
                },
            ));
            return;
        };
        let to_json = |v: &toml::Value| serde_json::to_value(v).ok();
        let servers = table.get("mcp_servers").and_then(to_json);
        self.mcp_servers(AgentId::Codex, servers.as_ref(), scope, path);
        let hooks = table.get("hooks").and_then(to_json);
        self.hooks(AgentId::Codex, hooks.as_ref(), scope, path);
        if let Some(profiles) = table.get("profiles").and_then(toml::Value::as_table) {
            let mut facts = Map::new();
            facts.insert(
                "profiles".into(),
                json!(profiles.keys().collect::<Vec<_>>()),
            );
            self.settings_facts(AgentId::Codex, path, scope, facts);
        }
    }

    fn plugin_manifests(
        &mut self,
        agent: AgentId,
        kind: InventoryItemKind,
        root: &Path,
        pattern: &str,
        scope: InventoryScope,
    ) {
        for path in expand(root, pattern) {
            let Some(v) = json_file(&path, self, agent) else {
                continue;
            };
            let fallback = path
                .ancestors()
                .nth(if pattern.contains(".antigravity-plugin") {
                    2
                } else {
                    1
                })
                .and_then(Path::file_name)
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let name = v
                .get("name")
                .and_then(Value::as_str)
                .map_or(fallback, str::to_owned);
            let mut item = base_item(kind, &name, scope, &path);
            if let Some(ver) = v.get("version").and_then(Value::as_str) {
                set(&mut item, "version", ver.into());
            }
            if let Some(d) = v.get("description").and_then(Value::as_str) {
                set(
                    &mut item,
                    "description",
                    d.chars().take(300).collect::<String>().into(),
                );
            }
            self.owned(agent, item);
        }
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/']))
}

/// `context.fileName` of the Gemini settings in effect: whether `AGENTS.md` is listed.
fn gemini_reads_agents_md(settings: &[Value]) -> Option<bool> {
    settings.iter().rev().find_map(|s| {
        let names = s.get("context")?.get("fileName")?;
        Some(match names {
            Value::String(one) => one.eq_ignore_ascii_case("AGENTS.md"),
            Value::Array(list) => list.iter().any(|n| {
                n.as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case("AGENTS.md"))
            }),
            _ => false,
        })
    })
}

fn claude_project_key(key: &str, repo: &Path) -> bool {
    let norm = |s: &str| {
        s.replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase()
    };
    norm(key) == norm(&repo.to_string_lossy())
}

/// Scans every location of `05 §2.9`, `§3.8`, `§4.8` and the agy notes for one profile/repo.
#[allow(clippy::too_many_lines)] // one table of locations
pub(crate) fn scan(roots: &Roots) -> Scan {
    use AgentId::{Agy, Claude, Codex, Gemini};
    use InventoryItemKind::{Command, InstructionFile, Subagent};
    use InventoryScope::{Local, Managed, Project, System, User};
    let mut s = Scan::default();
    let gem_user = roots.gemini_home.join(".gemini");
    let agy_home = roots.home.join(".gemini");
    let agy_shares_gemini = same_dir(&roots.gemini_home, &roots.home);

    // Claude user files.
    let c = &roots.claude;
    s.markdown(c, "CLAUDE.md", InstructionFile, User, only(Claude));
    s.markdown(c, "rules\\**\\*.md", InstructionFile, User, only(Claude));
    s.skills(c, "skills\\*\\SKILL.md", User, only(Claude));
    s.markdown(c, "agents\\*.md", Subagent, User, only(Claude));
    s.markdown(c, "commands\\*.md", Command, User, only(Claude));
    s.claude_settings(&c.join("settings.json"), User);
    if let Some(v) = roots
        .claude_json
        .is_file()
        .then(|| json_file(&roots.claude_json, &mut s, Claude))
        .flatten()
    {
        s.mcp_servers(Claude, v.get("mcpServers"), User, &roots.claude_json);
        if let (Some(repo), Some(projects)) =
            (&roots.repo, v.get("projects").and_then(Value::as_object))
            && let Some((_, p)) = projects.iter().find(|(k, _)| claude_project_key(k, repo))
        {
            s.mcp_servers(Claude, p.get("mcpServers"), Local, &roots.claude_json);
        }
    }

    // Codex user files.
    let x = &roots.codex;
    s.markdown(x, "AGENTS.md", InstructionFile, User, only(Codex));
    s.markdown(x, "rules\\*", InstructionFile, User, only(Codex));
    s.skills(x, "skills\\*\\SKILL.md", User, only(Codex));
    s.codex_toml(&x.join("config.toml"), User);
    s.json_config(Codex, &x.join("hooks.json"), User);
    s.json_config(
        Codex,
        &roots.program_data.join("OpenAI\\Codex\\hooks.json"),
        Managed,
    );
    s.skills(
        &roots.home,
        ".agents\\skills\\*\\SKILL.md",
        User,
        vis(Cell::No, Cell::Yes, Cell::Yes, Cell::No),
    );

    // Gemini user and system files.
    let mut gemini_settings = Vec::new();
    for (path, scope) in [
        (
            roots.program_data.join("gemini-cli\\system-defaults.json"),
            System,
        ),
        (gem_user.join("settings.json"), User),
        (roots.program_data.join("gemini-cli\\settings.json"), System),
    ] {
        if let Some(v) = s.json_config(Gemini, &path, scope) {
            gemini_settings.push(v);
        }
    }
    let agy_too = if agy_shares_gemini {
        Cell::Yes
    } else {
        Cell::No
    };
    s.markdown(
        &gem_user,
        "GEMINI.md",
        InstructionFile,
        User,
        vis(Cell::No, Cell::No, Cell::Yes, agy_too),
    );
    s.skills(
        &gem_user,
        "skills\\*\\SKILL.md",
        User,
        vis(Cell::No, Cell::No, Cell::Yes, agy_too),
    );
    s.plugin_manifests(
        Gemini,
        InventoryItemKind::Extension,
        &gem_user,
        "extensions\\*\\gemini-extension.json",
        User,
    );

    // Antigravity CLI (always %USERPROFILE%\.gemini).
    if !agy_shares_gemini {
        s.markdown(&agy_home, "GEMINI.md", InstructionFile, User, only(Agy));
        s.skills(&agy_home, "skills\\*\\SKILL.md", User, only(Agy));
    }
    s.skills(
        &agy_home,
        "antigravity-cli\\skills\\*\\SKILL.md",
        User,
        only(Agy),
    );
    s.json_config(Agy, &agy_home.join("config\\hooks.json"), User);
    s.json_config(Agy, &agy_home.join("config\\mcp_config.json"), User);
    s.plugin_manifests(
        Agy,
        InventoryItemKind::Plugin,
        &agy_home,
        "config\\plugins\\*\\plugin.json",
        User,
    );
    s.plugin_manifests(
        Agy,
        InventoryItemKind::Plugin,
        &agy_home,
        "config\\plugins\\*\\.antigravity-plugin\\plugin.json",
        User,
    );
    s.markdown(
        &agy_home,
        "config\\agents\\**\\*.md",
        Subagent,
        User,
        only(Agy),
    );

    let Some(repo) = roots.repo.clone() else {
        return s;
    };
    let r = repo.as_path();
    // Repo files.
    s.markdown(r, "CLAUDE.md", InstructionFile, Project, only(Claude));
    s.markdown(r, "CLAUDE.local.md", InstructionFile, Local, only(Claude));
    s.markdown(
        r,
        ".claude\\CLAUDE.md",
        InstructionFile,
        Project,
        only(Claude),
    );
    s.markdown(
        r,
        ".claude\\rules\\**\\*.md",
        InstructionFile,
        Project,
        only(Claude),
    );
    s.skills(r, ".claude\\skills\\*\\SKILL.md", Project, only(Claude));
    s.markdown(r, ".claude\\agents\\*.md", Subagent, Project, only(Claude));
    s.markdown(r, ".claude\\commands\\*.md", Command, Project, only(Claude));
    s.claude_settings(&r.join(".claude\\settings.json"), Project);
    s.claude_settings(&r.join(".claude\\settings.local.json"), Local);
    s.json_config(Claude, &r.join(".mcp.json"), Project);

    s.codex_toml(&r.join(".codex\\config.toml"), Project);
    s.json_config(Codex, &r.join(".codex\\hooks.json"), Project);
    s.skills(
        r,
        ".agents\\skills\\*\\SKILL.md",
        Project,
        vis(Cell::No, Cell::Yes, Cell::Yes, Cell::Yes),
    );

    if let Some(v) = s.json_config(Gemini, &r.join(".gemini\\settings.json"), Project) {
        gemini_settings.push(v);
    }
    s.skills(r, ".gemini\\skills\\*\\SKILL.md", Project, only(Gemini));
    s.markdown(
        r,
        "GEMINI.md",
        InstructionFile,
        Project,
        vis(Cell::No, Cell::No, Cell::Yes, Cell::Yes),
    );

    s.json_config(Agy, &r.join(".agents\\hooks.json"), Project);
    s.json_config(Agy, &r.join(".agents\\mcp_config.json"), Project);
    s.plugin_manifests(
        Agy,
        InventoryItemKind::Plugin,
        r,
        ".agents\\plugins\\*\\plugin.json",
        Project,
    );
    s.markdown(r, ".agents\\agents\\**\\*.md", Subagent, Project, only(Agy));

    // AGENTS.md: Claude reads it only without a CLAUDE.md (≥ 2.1.277); Gemini only when
    // `context.fileName` lists it.
    let has_claude_md = r.join("CLAUDE.md").is_file() || r.join(".claude\\CLAUDE.md").is_file();
    let claude = if has_claude_md { Cell::No } else { Cell::Yes };
    let gemini = match gemini_reads_agents_md(&gemini_settings) {
        Some(true) => Cell::Yes,
        Some(false) => Cell::No,
        None => Cell::Conditional("only if listed in context.fileName"),
    };
    s.markdown(
        r,
        "AGENTS.md",
        InstructionFile,
        Project,
        vis(claude, Cell::Yes, gemini, Cell::Yes),
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(path, text).expect("fixture");
    }

    fn roots(root: &Path) -> Roots {
        let home = root.join("home");
        Roots {
            claude: home.join(".claude"),
            claude_json: home.join(".claude.json"),
            codex: home.join(".codex"),
            home: home.clone(),
            gemini_home: home,
            program_data: root.join("pd"),
            repo: Some(root.join("repo")),
        }
    }

    fn visible(item: &InventoryItem) -> BTreeMap<String, String> {
        item.details.as_ref().expect("details")["visibleTo"]
            .as_object()
            .expect("matrix")
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().expect("cell").to_owned()))
            .collect()
    }

    fn find<'a>(scan: &'a Scan, kind: InventoryItemKind, name: &str) -> &'a Found {
        scan.found
            .iter()
            .find(|f| f.item.kind == kind && f.item.name == name)
            .unwrap_or_else(|| panic!("{name} not found in {:#?}", scan.found))
    }

    #[test]
    #[allow(clippy::too_many_lines)] // one fixture tree, many assertions
    fn fixture_tree_matrix_and_settings_keys() {
        let tmp = tempfile::tempdir().expect("root");
        let r = roots(tmp.path());
        let home = &r.home;
        let repo = r.repo.clone().expect("repo");
        write(
            &home.join(".claude\\skills\\tidy\\SKILL.md"),
            "---\nname: tidy\ndescription: Keeps it tidy\n---\nbody",
        );
        write(
            &home.join(".agents\\skills\\shared\\SKILL.md"),
            "---\nname: shared\n---\n",
        );
        write(
            &repo.join(".agents\\skills\\repo-skill\\SKILL.md"),
            "---\nname: \"repo-skill\"\n---\n",
        );
        write(
            &home.join(".gemini\\skills\\gem\\SKILL.md"),
            "---\nname: gem\n---\n",
        );
        write(&repo.join("AGENTS.md"), "# agents");
        write(&repo.join("GEMINI.md"), "# gemini");
        write(
            &home.join(".claude\\settings.json"),
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"notify.exe --token abc"}]}]},
               "enabledPlugins":{"fmt@market":true},"statusLine":{"command":"x"},
               "permissions":{"allow":["a","b"]},"apiKeyHelper":"secret-helper"}"#,
        );
        write(
            &repo.join(".mcp.json"),
            r#"{"mcpServers":{"docs":{"command":"npx -y docs --key k1","env":{"DOCS_TOKEN":"t-123"}}}}"#,
        );
        write(
            &home.join(".codex\\config.toml"),
            "[mcp_servers.search]\ncommand = \"search.exe\"\nargs = [\"--secret\", \"s3\"]\n[profiles.fast]\nmodel = \"m\"\n",
        );
        write(
            &home.join(".gemini\\settings.json"),
            r#"{"context":{"fileName":["GEMINI.md","AGENTS.md"]},"mcpServers":{"g":{"httpUrl":"https://h/mcp?key=q"}}}"#,
        );
        write(&home.join(".claude\\.credentials.json"), "never");
        write(&home.join(".codex\\auth.json"), "never");
        write(&home.join(".codex\\state_5.sqlite"), "never");
        write(&home.join(".gemini\\oauth_creds.json"), "never");

        let scan = scan(&r);
        let all = format!("{:?}", scan.found);
        for secret in [
            "abc",
            "k1",
            "t-123",
            "s3",
            "key=q",
            "secret-helper",
            "never",
            "credentials",
            "auth.json",
            "sqlite",
            "oauth",
        ] {
            assert!(!all.contains(secret), "{secret} leaked: {all}");
        }
        let cells = |name: &str| visible(&find(&scan, InventoryItemKind::Skill, name).item);
        let m = |c: &str, x: &str, g: &str, a: &str| {
            BTreeMap::from(
                [("claude", c), ("codex", x), ("gemini", g), ("agy", a)]
                    .map(|(k, v)| (k.to_owned(), v.to_owned())),
            )
        };
        assert_eq!(cells("tidy"), m("yes", "no", "no", "no"));
        assert_eq!(cells("shared"), m("no", "yes", "yes", "no"));
        assert_eq!(cells("repo-skill"), m("no", "yes", "yes", "yes"));
        assert_eq!(cells("gem"), m("no", "no", "yes", "yes"));
        let agents_md = find(&scan, InventoryItemKind::InstructionFile, "AGENTS.md");
        assert_eq!(visible(&agents_md.item), m("yes", "yes", "yes", "yes"));
        let gemini_md = find(&scan, InventoryItemKind::InstructionFile, "GEMINI.md");
        assert_eq!(gemini_md.agents, [AgentId::Gemini, AgentId::Agy]);
        let tidy = &find(&scan, InventoryItemKind::Skill, "tidy").item;
        assert_eq!(
            tidy.details.as_ref().expect("d")["description"],
            "Keeps it tidy"
        );

        let hook = find(&scan, InventoryItemKind::Hook, "Stop");
        assert_eq!(
            hook.item.details.as_ref().expect("d")["programs"],
            json!(["notify.exe"])
        );
        assert_eq!(
            find(&scan, InventoryItemKind::Plugin, "fmt@market")
                .item
                .enabled,
            Some(true)
        );
        let docs = &find(&scan, InventoryItemKind::McpServer, "docs").item;
        assert_eq!(docs.scope, InventoryScope::Project);
        assert_eq!(
            docs.details.as_ref().expect("d")["envNames"],
            json!(["DOCS_TOKEN"])
        );
        let search = find(&scan, InventoryItemKind::McpServer, "search");
        assert_eq!(search.agents, [AgentId::Codex]);
        let g = &find(&scan, InventoryItemKind::McpServer, "g").item;
        assert_eq!(g.details.as_ref().expect("d")["url"], "https://h/mcp");
        assert_eq!(scan.gemini_mcp_servers, 1);
        let facts = scan
            .found
            .iter()
            .find(|f| f.item.status.as_deref() == Some("settings"))
            .expect("settings facts");
        let d = facts.item.details.as_ref().expect("d");
        assert_eq!(d["statusLine"], true);
        assert_eq!(d["permissions.allow"], 2);

        let (codex_items, _) = scan.for_agent(AgentId::Codex);
        assert!(codex_items.iter().all(|i| i.name != "tidy"));
    }

    #[test]
    fn claude_md_hides_agents_md_from_claude_and_gemini_is_conditional() {
        let tmp = tempfile::tempdir().expect("root");
        let r = roots(tmp.path());
        let repo = r.repo.clone().expect("repo");
        write(&repo.join("CLAUDE.md"), "x");
        write(&repo.join("AGENTS.md"), "x");
        write(&repo.join("big.md"), "x");
        let scan = scan(&r);
        let item = &find(&scan, InventoryItemKind::InstructionFile, "AGENTS.md").item;
        let v = visible(item);
        assert_eq!(v["claude"], "no");
        assert_eq!(v["gemini"], "conditional");
        assert!(item.details.as_ref().expect("d")["visibleNote"]["gemini"].is_string());
    }

    #[test]
    fn oversized_and_invalid_files_are_errors_not_reads() {
        let tmp = tempfile::tempdir().expect("root");
        let r = roots(tmp.path());
        write(&r.claude.join("settings.json"), "{not json");
        let big = "x".repeat(1024 * 1024 + 1);
        write(&r.repo.clone().expect("repo").join(".mcp.json"), &big);
        let scan = scan(&r);
        let messages: Vec<_> = scan
            .errors
            .iter()
            .map(|(_, e)| e.message.as_str())
            .collect();
        assert!(messages.contains(&"not valid JSON"), "{messages:?}");
        assert!(
            messages.contains(&"larger than 1 MiB: not read"),
            "{messages:?}"
        );
    }
}
