//! Zero-footprint self-check (`11 §6`, FR-1001..1004, Z-01).
//!
//! Hashes the agents' config files that Switchbay must never change, then re-hashes and scans
//! changed files for Switchbay fingerprints. Files are opened read-only with full sharing
//! (FR-905) and the credential/transcript denylist of `12 §7.1` rule 2 is never opened.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sb_config::FootprintConfig;
use sb_protocol::{
    FootprintAttribution, FootprintChange, FootprintChangeKind, FootprintFingerprint,
    FootprintResult, FootprintVerdict,
};
use sb_store::observe::{self, BaselineRow};
use sb_store::{Store, WriteOp};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

const FILE_SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
const REPARSE_POINT: u32 = 0x400;
/// Files above this are recorded by size and mtime only.
const MAX_HASH_BYTES: u64 = 64 * 1024 * 1024;
/// Changed files above this are not scanned for fingerprints (`11 §6.2`).
const MAX_SCAN_BYTES: u64 = 1024 * 1024;
const MAX_WALK_DEPTH: usize = 12;
const MAX_WALK_ENTRIES: usize = 20_000;
const MAX_FINGERPRINTS: usize = 5;
/// Minimum spacing of automatic `run_exit` checks per profile (`11 §6.2`).
pub(crate) const AUTO_CHECK_SPACING_MS: i64 = 60_000;

/// How a watched file is turned into the bytes that are hashed and scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Normalise {
    Raw,
    /// `.claude.json`: only `mcpServers`, `hooks`, `projects.*.mcpServers`, `projects.*.hooks`.
    ClaudeJson,
}

/// Config roots for one profile (`11 §6.1`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Roots {
    pub claude: PathBuf,
    pub claude_json: PathBuf,
    pub codex: PathBuf,
    pub agents_home: PathBuf,
    /// Directory that contains `.gemini\` (the profile's `GEMINI_CLI_HOME`, else the user profile).
    pub gemini_home: PathBuf,
    /// `%USERPROFILE%\.gemini` for the default profile only: agy has no per-pane profiles.
    pub agy: Option<PathBuf>,
    pub program_data: PathBuf,
    pub program_files: PathBuf,
    pub repos: Vec<PathBuf>,
    pub extra: Vec<PathBuf>,
}

/// Names never opened or descended into (`12 §7.1` rule 2, `11 §6.1` ignore lists).
pub(crate) fn denied(name: &str, is_dir: bool) -> bool {
    let n = name.to_ascii_lowercase();
    if is_dir {
        return n.starts_with("antigravity")
            || matches!(
                n.as_str(),
                "sessions"
                    | "projects"
                    | "conversations_precompact"
                    | "brain"
                    | "history"
                    | "tmp"
                    | "log"
                    | "logs"
                    | "daemon"
                    | "jobs"
                    | "file-history"
                    | "shell-snapshots"
                    | "session-env"
                    | "paste-cache"
                    | "cache"
                    | "backups"
                    | "telemetry"
                    | "data"
                    | "node_modules"
                    | ".git"
            );
    }
    n.contains(".sqlite")
        || n.starts_with("credentials")
        || Path::new(&n)
            .extension()
            .is_some_and(|ext| ext == "key" || ext == "pem")
        || matches!(
            n.as_str(),
            "auth.json"
                | ".credentials.json"
                | "gemini-credentials.json"
                | "jetski-standalone-oauth-token"
                | "oauth_creds.json"
                | "google_accounts.json"
                | "history.jsonl"
                | "session_index.jsonl"
        )
}

fn glob_match(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
    match p.split_once('*') {
        None => p == n,
        Some((head, tail)) => {
            n.len() >= head.len() + tail.len() && n.starts_with(head) && n.ends_with(tail)
        }
    }
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & REPARSE_POINT != 0
}

/// Expands `pattern` (segments separated by `\`, `**` = any depth, `*` within one segment)
/// below `root`. Literal patterns are returned even when absent so removals and additions show.
pub(crate) fn expand(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let segments: Vec<&str> = pattern.split(['\\', '/']).collect();
    if !pattern.contains('*') {
        return vec![segments.iter().fold(root.to_path_buf(), |p, s| p.join(s))];
    }
    let mut out = Vec::new();
    let mut budget = MAX_WALK_ENTRIES;
    walk(root, &segments, 0, &mut out, &mut budget);
    out.sort();
    out.dedup();
    out
}

fn walk(dir: &Path, segs: &[&str], depth: usize, out: &mut Vec<PathBuf>, budget: &mut usize) {
    let Some((first, rest)) = segs.split_first() else {
        return;
    };
    if depth > MAX_WALK_DEPTH || *budget == 0 {
        return;
    }
    if *first == "**" {
        // Zero directories…
        walk(dir, rest, depth, out, budget);
        // …or one more, keeping `**` for deeper levels.
        for (path, name, meta) in children(dir, budget) {
            if meta.is_dir() && !denied(&name, true) {
                walk(&path, segs, depth + 1, out, budget);
            }
        }
        return;
    }
    if !first.contains('*') {
        let next = dir.join(first);
        let Ok(meta) = fs::symlink_metadata(&next) else {
            return;
        };
        if is_reparse(&meta) {
            return;
        }
        if rest.is_empty() {
            if meta.is_file() && !denied(first, false) {
                out.push(next);
            }
        } else if meta.is_dir() {
            walk(&next, rest, depth + 1, out, budget);
        }
        return;
    }
    for (path, name, meta) in children(dir, budget) {
        if !glob_match(first, &name) {
            continue;
        }
        if rest.is_empty() {
            if meta.is_file() && !denied(&name, false) {
                out.push(path);
            }
        } else if meta.is_dir() && !denied(&name, true) {
            walk(&path, rest, depth + 1, out, budget);
        }
    }
}

fn children(dir: &Path, budget: &mut usize) -> Vec<(PathBuf, String, fs::Metadata)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse(&meta) {
            continue;
        }
        out.push((path, entry.file_name().to_string_lossy().into_owned(), meta));
    }
    out
}

/// The watch set of `11 §6.1`, deduplicated, with each file's normalisation.
#[allow(clippy::too_many_lines)] // one data table (11 §6.1)
pub(crate) fn watch_set(roots: &Roots) -> BTreeMap<PathBuf, Normalise> {
    let mut set = BTreeMap::new();
    let mut add = |root: &Path, patterns: &[&str]| {
        for pattern in patterns {
            for path in expand(root, pattern) {
                set.entry(path).or_insert(Normalise::Raw);
            }
        }
    };
    add(
        &roots.claude,
        &[
            "settings.json",
            "settings.local.json",
            "CLAUDE.md",
            "rules\\**\\*",
            "skills\\**\\SKILL.md",
            "agents\\**\\*",
            "commands\\**\\*",
            "plugins\\installed_plugins.json",
            "plugins\\known_marketplaces.json",
            "plugins\\config.json",
            "keybindings.json",
        ],
    );
    add(&roots.program_files, &["ClaudeCode\\managed-settings.json"]);
    add(
        &roots.codex,
        &[
            "config.toml",
            "*.config.toml",
            "hooks.json",
            "AGENTS.md",
            "rules\\**\\*",
            "skills\\**\\SKILL.md",
            "plugins\\**\\*.json",
        ],
    );
    add(&roots.agents_home, &[".agents\\skills\\**\\SKILL.md"]);
    add(
        &roots.gemini_home,
        &[
            ".gemini\\settings.json",
            ".gemini\\GEMINI.md",
            ".gemini\\extensions\\**\\gemini-extension.json",
            ".gemini\\skills\\**\\SKILL.md",
            ".gemini\\trustedFolders.json",
        ],
    );
    add(
        &roots.program_data,
        &[
            "gemini-cli\\settings.json",
            "gemini-cli\\system-defaults.json",
        ],
    );
    if let Some(agy) = &roots.agy {
        add(
            agy,
            &[
                "antigravity-cli\\settings.json",
                "GEMINI.md",
                "config\\hooks.json",
                "config\\mcp_config.json",
                "config\\plugins\\**\\plugin.json",
                "config\\agents\\**\\*",
                "antigravity-cli\\skills\\**\\SKILL.md",
                "skills\\**\\SKILL.md",
            ],
        );
    }
    for repo in &roots.repos {
        add(
            repo,
            &[
                ".claude\\settings.json",
                ".claude\\settings.local.json",
                ".mcp.json",
                ".codex\\config.toml",
                ".codex\\hooks.json",
                ".gemini\\settings.json",
                ".agents\\hooks.json",
                ".agents\\mcp_config.json",
                "AGENTS.md",
                "CLAUDE.md",
                "GEMINI.md",
            ],
        );
    }
    for extra in &roots.extra {
        if extra.is_dir() {
            add(extra, &["**\\*"]);
        } else if let Some(name) = extra.file_name() {
            let name = name.to_string_lossy().into_owned();
            add(
                extra.parent().unwrap_or_else(|| Path::new("")),
                &[name.as_str()],
            );
        }
    }
    drop(add);
    set.insert(roots.claude_json.clone(), Normalise::ClaudeJson);
    set
}

fn open_shared(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_ALL)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN)
        .open(path)
}

pub(crate) fn read_capped(path: &Path, cap: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_shared(path)?.take(cap).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Sorts object keys recursively so the hash does not depend on key order.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<_, _> =
                map.iter().map(|(k, v)| (k.clone(), canonical(v))).collect();
            Value::Object(sorted.into_iter().collect::<Map<_, _>>())
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// `.claude.json` reduced to the hashed keys, as pretty canonical JSON.
fn claude_json(bytes: &[u8]) -> Option<String> {
    let full: Value = serde_json::from_slice(bytes).ok()?;
    let mut kept = Map::new();
    for key in ["mcpServers", "hooks"] {
        if let Some(v) = full.get(key) {
            kept.insert(key.to_owned(), v.clone());
        }
    }
    if let Some(projects) = full.get("projects").and_then(Value::as_object) {
        let mut out = Map::new();
        for (name, project) in projects {
            let mut entry = Map::new();
            for key in ["mcpServers", "hooks"] {
                if let Some(v) = project.get(key) {
                    entry.insert(key.to_owned(), v.clone());
                }
            }
            if !entry.is_empty() {
                out.insert(name.clone(), Value::Object(entry));
            }
        }
        if !out.is_empty() {
            kept.insert("projects".to_owned(), Value::Object(out));
        }
    }
    serde_json::to_string_pretty(&canonical(&Value::Object(kept))).ok()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// The scannable text of a watched file: normalised `.claude.json`, or the raw bytes.
fn content(path: &Path, normalise: Normalise, cap: u64) -> Option<Vec<u8>> {
    let bytes = read_capped(path, cap).ok()?;
    match normalise {
        Normalise::Raw => Some(bytes),
        Normalise::ClaudeJson => claude_json(&bytes).map(String::into_bytes),
    }
}

/// Hashes one watched path. Absent (or reparse-point) files produce a row without a hash.
pub(crate) fn record(path: &Path, normalise: Normalise) -> BaselineRow {
    let display = path.to_string_lossy().into_owned();
    let absent = BaselineRow {
        path: display.clone(),
        sha256: None,
        size: None,
        mtime: None,
    };
    let Ok(meta) = fs::symlink_metadata(path) else {
        return absent;
    };
    if !meta.is_file() || is_reparse(&meta) {
        return absent;
    }
    let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
    let mtime = i64::try_from(meta.last_write_time()).unwrap_or(i64::MAX);
    let sha256 = if meta.len() > MAX_HASH_BYTES {
        Some(format!("large:{size}:{mtime}"))
    } else {
        content(path, normalise, MAX_HASH_BYTES)
            .map(|bytes| hex(&Sha256::digest(&bytes)))
            .or_else(|| (normalise == Normalise::ClaudeJson).then(|| "unparsed".to_owned()))
    };
    BaselineRow {
        path: display,
        sha256,
        size: Some(size),
        mtime: Some(mtime),
    }
}

/// Needles that identify Switchbay writes (`11 §6.2`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Needles {
    pub ports: Vec<u16>,
    pub data_dir: Option<PathBuf>,
}

impl Needles {
    fn list(&self) -> Vec<String> {
        let mut out = vec!["switchbay".to_owned()];
        out.extend(self.ports.iter().map(|p| format!("127.0.0.1:{p}")));
        if let Some(dir) = &self.data_dir {
            let text = dir.to_string_lossy().to_ascii_lowercase();
            out.push(text.replace('\\', "\\\\"));
            out.push(text.replace('\\', "/"));
            out.push(text);
        }
        out.retain(|n| !n.is_empty());
        out
    }
}

/// Fingerprint hits in `text`, first `MAX_FINGERPRINTS` lines, with a short context snippet
/// (never the whole line, which may hold unrelated user settings).
pub(crate) fn scan(text: &str, needles: &Needles) -> Vec<FootprintFingerprint> {
    let needles = needles.list();
    let mut hits = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        let Some(at) = needles.iter().filter_map(|n| lower.find(n.as_str())).min() else {
            continue;
        };
        let start = lower[..at]
            .char_indices()
            .rev()
            .nth(39)
            .map_or(0, |(i, _)| i);
        let end = line[at..]
            .char_indices()
            .nth(80)
            .map_or(line.len(), |(i, _)| at + i);
        hits.push(FootprintFingerprint {
            line: u32::try_from(index + 1).unwrap_or(u32::MAX),
            text: line[start..end].trim().to_owned(),
        });
        if hits.len() == MAX_FINGERPRINTS {
            break;
        }
    }
    hits
}

fn fingerprints(path: &Path, normalise: Normalise, needles: &Needles) -> Vec<FootprintFingerprint> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Vec::new();
    };
    if !meta.is_file() || is_reparse(&meta) || meta.len() > MAX_SCAN_BYTES {
        return Vec::new();
    }
    let Some(bytes) = content(path, normalise, MAX_SCAN_BYTES) else {
        return Vec::new();
    };
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Vec::new();
    }
    scan(&String::from_utf8_lossy(&bytes), needles)
}

/// Compares a baseline with the current state (`11 §6.2`). Returns the changes and the rows
/// that become the next baseline.
pub(crate) fn compare(
    base: &[BaselineRow],
    set: &BTreeMap<PathBuf, Normalise>,
    needles: &Needles,
) -> (Vec<FootprintChange>, Vec<BaselineRow>, u32) {
    let base: HashMap<&str, &BaselineRow> = base.iter().map(|r| (r.path.as_str(), r)).collect();
    let mut paths: BTreeSet<PathBuf> = set.keys().cloned().collect();
    paths.extend(base.keys().map(PathBuf::from));
    let mut changes = Vec::new();
    let mut now = Vec::with_capacity(paths.len());
    for path in &paths {
        let normalise = set.get(path).copied().unwrap_or(Normalise::Raw);
        let current = record(path, normalise);
        let before = base
            .get(current.path.as_str())
            .and_then(|r| r.sha256.as_deref());
        let change = match (before, current.sha256.as_deref()) {
            (None, Some(_)) => Some(FootprintChangeKind::Added),
            (Some(_), None) => Some(FootprintChangeKind::Removed),
            (Some(a), Some(b)) if a != b => Some(FootprintChangeKind::Modified),
            _ => None,
        };
        if let Some(change) = change {
            let hits = if change == FootprintChangeKind::Removed {
                Vec::new()
            } else {
                fingerprints(path, normalise, needles)
            };
            changes.push(FootprintChange {
                path: current.path.clone(),
                change,
                attribution: if hits.is_empty() {
                    FootprintAttribution::AgentOrUser
                } else {
                    FootprintAttribution::Switchbay
                },
                fingerprints: (!hits.is_empty()).then_some(hits),
            });
        }
        // Keep absent literal paths in the baseline so a later creation shows as `added`.
        if set.contains_key(path) || current.sha256.is_some() {
            now.push(current);
        }
    }
    let checked =
        u32::try_from(now.iter().filter(|r| r.sha256.is_some()).count()).unwrap_or(u32::MAX);
    (changes, now, checked)
}

/// Daemon-side footprint service: baseline, check, list, and the `run_exit` trigger.
pub(crate) struct Service {
    store: Arc<Store>,
    data_dir: PathBuf,
    config: FootprintConfig,
    last_auto: Mutex<HashMap<String, i64>>,
    busy: Mutex<BTreeSet<String>>,
}

/// Why a check ran (`footprint_checks.trigger`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    Manual,
    RunExit,
}

impl Trigger {
    fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::RunExit => "run_exit",
        }
    }
}

/// An agent's config folder: the profile's own value, else the variable the agent itself reads
/// from the user's environment (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`), else
/// `default`. The flag says whether it was set explicitly.
pub(crate) fn agent_home(own: Option<&Path>, var: &str, default: PathBuf) -> (PathBuf, bool) {
    if let Some(dir) = own {
        return (dir.to_path_buf(), true);
    }
    match std::env::var_os(var).filter(|v| !v.is_empty()) {
        Some(dir) => (PathBuf::from(dir), true),
        None => (default, false),
    }
}

fn env_dir(name: &str, fallback: &str) -> PathBuf {
    std::env::var_os(name).map_or_else(|| PathBuf::from(fallback), PathBuf::from)
}

impl Service {
    pub(crate) fn new(store: Arc<Store>, data_dir: PathBuf, config: FootprintConfig) -> Self {
        Self {
            store,
            data_dir,
            config,
            last_auto: Mutex::new(HashMap::new()),
            busy: Mutex::new(BTreeSet::new()),
        }
    }

    pub(crate) fn auto_check(&self) -> bool {
        self.config.auto_check
    }

    /// Whether a `run_exit` check may run now for `profile_id` (at most one per 60 s).
    pub(crate) fn claim_auto(&self, profile_id: &str, now: i64) -> bool {
        let mut last = self
            .last_auto
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match last.get(profile_id) {
            Some(at) if now - at < AUTO_CHECK_SPACING_MS => false,
            _ => {
                last.insert(profile_id.to_owned(), now);
                true
            }
        }
    }

    /// Marks a profile busy for the duration of one operation; `None` when one is running.
    fn begin(&self, profile_id: &str) -> Option<BusyGuard<'_>> {
        let mut busy = self
            .busy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        busy.insert(profile_id.to_owned()).then(|| BusyGuard {
            service: self,
            profile_id: profile_id.to_owned(),
        })
    }

    pub(crate) fn is_busy(&self, profile_id: &str) -> bool {
        self.busy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(profile_id)
    }

    fn roots(&self, profile_id: &str) -> Result<Roots, String> {
        let conn = self.store.read_conn().map_err(|e| e.to_string())?;
        let profile = sb_store::queries::query_profile(&conn, profile_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "profile not found".to_owned())?;
        let home = env_dir("USERPROFILE", "C:\\Users\\Default");
        let (claude, explicit) = agent_home(
            profile.claude_config_dir.as_deref().map(Path::new),
            "CLAUDE_CONFIG_DIR",
            home.join(".claude"),
        );
        let claude_json = if explicit {
            claude.join(".claude.json")
        } else {
            home.join(".claude.json")
        };
        let repos = observe::session_folders(&conn, profile_id)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect();
        Ok(Roots {
            claude,
            claude_json,
            codex: agent_home(
                profile.codex_home.as_deref().map(Path::new),
                "CODEX_HOME",
                home.join(".codex"),
            )
            .0,
            agents_home: home.clone(),
            gemini_home: agent_home(
                profile.gemini_cli_home.as_deref().map(Path::new),
                "GEMINI_CLI_HOME",
                home.clone(),
            )
            .0,
            agy: profile.is_default.then(|| home.join(".gemini")),
            program_data: env_dir("ProgramData", "C:\\ProgramData"),
            program_files: env_dir("ProgramFiles", "C:\\Program Files"),
            repos,
            extra: self
                .config
                .extra_watch_paths
                .iter()
                .map(PathBuf::from)
                .collect(),
        })
    }

    /// FR-1001: hashes the watch set and replaces the profile's baseline.
    pub(crate) fn baseline(&self, profile_id: &str) -> Result<usize, String> {
        let _guard = self
            .begin(profile_id)
            .ok_or_else(|| "a footprint operation is already running".to_owned())?;
        let roots = self.roots(profile_id)?;
        let rows: Vec<BaselineRow> = watch_set(&roots)
            .iter()
            .map(|(path, normalise)| record(path, *normalise))
            .collect();
        let count = rows.len();
        self.store
            .writer()
            .commit(WriteOp::ReplaceFootprintBaseline {
                profile_id: profile_id.to_owned(),
                taken_at: crate::session::manager::now_ms(),
                rows,
            })
            .map_err(|e| e.to_string())?;
        Ok(count)
    }

    /// FR-1002/1003: re-hashes, classifies changes, scans for fingerprints, stores the result
    /// and re-baselines unless the verdict is `fail`.
    pub(crate) fn check(
        &self,
        profile_id: &str,
        trigger: Trigger,
        run_id: Option<&str>,
    ) -> Result<FootprintResult, String> {
        let _guard = self
            .begin(profile_id)
            .ok_or_else(|| "a footprint operation is already running".to_owned())?;
        let at = crate::session::manager::now_ms();
        let check_id = format!("fpc_{}", crate::session::ids::new_ulid());
        let (base, ports) = {
            let conn = self.store.read_conn().map_err(|e| e.to_string())?;
            (
                observe::baseline(&conn, profile_id).map_err(|e| e.to_string())?,
                observe::hook_ports(&conn, profile_id).map_err(|e| e.to_string())?,
            )
        };
        let mut result = FootprintResult {
            check_id,
            profile_id: profile_id.to_owned(),
            at,
            baseline_at: 0,
            verdict: FootprintVerdict::NoBaseline,
            files_checked: 0,
            changes: Vec::new(),
        };
        let mut rebaseline = None;
        if let Some((baseline_at, rows)) = base {
            let roots = self.roots(profile_id)?;
            let needles = Needles {
                ports,
                data_dir: Some(self.data_dir.clone()),
            };
            let (changes, now, checked) = compare(&rows, &watch_set(&roots), &needles);
            result.baseline_at = baseline_at;
            result.files_checked = checked;
            result.verdict = if changes
                .iter()
                .any(|c| c.attribution == FootprintAttribution::Switchbay)
            {
                FootprintVerdict::Fail
            } else {
                FootprintVerdict::Pass
            };
            result.changes = changes;
            if result.verdict == FootprintVerdict::Pass {
                rebaseline = Some(now);
            }
        }
        let mut ops = vec![WriteOp::InsertFootprintCheck {
            result: Box::new(result.clone()),
            trigger: trigger.as_str(),
            run_id: run_id.map(str::to_owned),
        }];
        if let Some(rows) = rebaseline {
            ops.push(WriteOp::ReplaceFootprintBaseline {
                profile_id: profile_id.to_owned(),
                taken_at: at,
                rows,
            });
        }
        self.store
            .writer()
            .commit_batch(ops)
            .map_err(|e| e.to_string())?;
        Ok(result)
    }

    pub(crate) fn list(&self, limit: u32) -> Result<Vec<FootprintResult>, String> {
        let conn = self.store.read_conn().map_err(|e| e.to_string())?;
        observe::list_checks(&conn, limit.clamp(1, 500)).map_err(|e| e.to_string())
    }

    /// `startup` trigger: the first daemon start with no baseline at all baselines the
    /// default profile (`11 §6.2`).
    pub(crate) fn needs_startup_baseline(&self) -> bool {
        self.config.auto_check
            && self
                .store
                .read_conn()
                .ok()
                .and_then(|conn| observe::any_baseline(&conn).ok())
                == Some(false)
    }
}

struct BusyGuard<'a> {
    service: &'a Service,
    profile_id: String,
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.service
            .busy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.profile_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        fs::write(path, text).expect("write fixture");
    }

    fn roots(root: &Path) -> Roots {
        let home = root.join("home");
        Roots {
            claude: home.join(".claude"),
            claude_json: home.join(".claude.json"),
            codex: home.join(".codex"),
            agents_home: home.clone(),
            gemini_home: home.clone(),
            agy: Some(home.join(".gemini")),
            program_data: root.join("programdata"),
            program_files: root.join("programfiles"),
            repos: vec![root.join("repo")],
            extra: Vec::new(),
        }
    }

    #[test]
    fn ut_fp_01_watch_set_follows_globs_and_never_includes_denied_files() {
        let tmp = tempfile::tempdir().expect("fixture root");
        let r = roots(tmp.path());
        let claude = &r.claude;
        write(&claude.join("settings.json"), "{}");
        write(&claude.join("rules").join("a").join("style.md"), "rule");
        write(&claude.join("skills").join("x").join("SKILL.md"), "---");
        write(
            &claude.join("skills").join("x").join("notes.md"),
            "not a skill file",
        );
        write(&claude.join(".credentials.json"), "secret");
        write(&claude.join("projects").join("t.jsonl"), "transcript");
        write(
            &claude.join("agents").join("sessions").join("x.md"),
            "denied dir",
        );
        write(&r.codex.join("work.config.toml"), "x=1");
        write(&r.codex.join("auth.json"), "secret");
        write(&r.codex.join("plugins").join("p").join("plugin.json"), "{}");
        write(
            &r.codex.join("plugins").join("p").join("state.sqlite"),
            "db",
        );
        let agy = r.agy.clone().expect("agy root");
        write(&agy.join("antigravity-cli").join("settings.json"), "{}");
        write(&agy.join("jetski-standalone-oauth-token"), "secret");
        write(&agy.join("antigravity").join("x.json"), "ide state");
        let set = watch_set(&r);
        let has = |p: &Path| set.contains_key(p);
        assert!(has(&claude.join("settings.json")));
        assert!(
            has(&claude.join("settings.local.json")),
            "literal paths stay even when absent"
        );
        assert!(has(&claude.join("rules").join("a").join("style.md")));
        assert!(has(&claude.join("skills").join("x").join("SKILL.md")));
        assert!(!has(&claude.join("skills").join("x").join("notes.md")));
        assert!(has(&r.codex.join("work.config.toml")));
        assert!(has(&r.codex.join("plugins").join("p").join("plugin.json")));
        assert!(has(&agy.join("antigravity-cli").join("settings.json")));
        assert_eq!(set.get(&r.claude_json), Some(&Normalise::ClaudeJson));
        for path in set.keys() {
            let text = path.to_string_lossy().to_ascii_lowercase();
            for bad in [
                "credentials",
                "auth.json",
                "sqlite",
                "jetski",
                "projects",
                "sessions",
                "\\antigravity\\",
            ] {
                assert!(
                    !text.contains(bad),
                    "{} must not be watched",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn ut_fp_01_claude_json_hash_ignores_runtime_state() {
        let a = br#"{"numStartups":1,"mcpServers":{"x":{"command":"a"}},"projects":{"C:\\r":{"history":[1],"hooks":{}}}}"#;
        let b = br#"{"projects":{"C:\\r":{"hooks":{},"history":[1,2,3]}},"mcpServers":{"x":{"command":"a"}},"numStartups":9}"#;
        assert_eq!(claude_json(a), claude_json(b));
        let c = br#"{"mcpServers":{"x":{"command":"b"}}}"#;
        assert_ne!(claude_json(a), claude_json(c));
    }

    #[test]
    fn ut_fp_01_classifies_changes_and_attributes_fingerprints() {
        let tmp = tempfile::tempdir().expect("fixture root");
        let r = roots(tmp.path());
        let settings = r.claude.join("settings.json");
        let removed = r.claude.join("keybindings.json");
        let rule = r.claude.join("rules").join("style.md");
        write(&settings, "{\n  \"theme\": \"dark\"\n}\n");
        write(&removed, "[]");
        let base: Vec<BaselineRow> = watch_set(&r).iter().map(|(p, n)| record(p, *n)).collect();
        let needles = Needles {
            ports: vec![49152],
            data_dir: Some(PathBuf::from("C:\\Users\\u\\AppData\\Local\\Switchbay")),
        };

        let (changes, _, _) = compare(&base, &watch_set(&r), &needles);
        assert!(changes.is_empty(), "nothing changed: {changes:?}");

        // An agent or user edit, a new rule, and a removal: neutral attribution.
        write(&settings, "{\n  \"theme\": \"light\"\n}\n");
        write(&rule, "be brief");
        fs::remove_file(&removed).expect("remove");
        let (changes, next, _) = compare(&base, &watch_set(&r), &needles);
        let kinds: BTreeMap<_, _> = changes
            .iter()
            .map(|c| (PathBuf::from(&c.path), (c.change, c.attribution)))
            .collect();
        assert_eq!(
            kinds.get(&settings),
            Some(&(
                FootprintChangeKind::Modified,
                FootprintAttribution::AgentOrUser
            ))
        );
        assert_eq!(
            kinds.get(&rule),
            Some(&(
                FootprintChangeKind::Added,
                FootprintAttribution::AgentOrUser
            ))
        );
        assert_eq!(
            kinds.get(&removed),
            Some(&(
                FootprintChangeKind::Removed,
                FootprintAttribution::AgentOrUser
            ))
        );

        // A planted Switchbay hook line is attributed to Switchbay with its line number.
        write(
            &settings,
            "{\n  \"theme\": \"light\",\n  \"hooks\": {\"Stop\": [{\"command\": \"C:\\\\x\\\\Switchbay-Hook.exe\"}]}\n}\n",
        );
        let (changes, _, _) = compare(&next, &watch_set(&r), &needles);
        let hit = changes
            .iter()
            .find(|c| Path::new(&c.path) == settings)
            .expect("settings change");
        assert_eq!(hit.attribution, FootprintAttribution::Switchbay);
        let prints = hit.fingerprints.as_ref().expect("fingerprints");
        assert_eq!(prints[0].line, 3);
        assert!(
            prints[0]
                .text
                .to_ascii_lowercase()
                .contains("switchbay-hook")
        );
    }

    #[test]
    fn ut_fp_01_scan_finds_ports_and_data_dir_and_trims_context() {
        let needles = Needles {
            ports: vec![50111],
            data_dir: Some(PathBuf::from("C:\\Data\\Switch")),
        };
        let long = format!("{}{}", "x".repeat(300), "http://127.0.0.1:50111/v1/abc");
        let text = format!("ok\n{long}\npath C:/data/switch/run\nnothing\n");
        let hits = scan(&text, &needles);
        assert_eq!(hits.iter().map(|h| h.line).collect::<Vec<_>>(), [2, 3]);
        assert!(
            hits[0].text.len() < 140,
            "context is trimmed: {}",
            hits[0].text
        );
        assert!(hits[0].text.contains("127.0.0.1:50111"));
        assert_eq!(scan("port 127.0.0.1:50112 only", &needles), Vec::new());
    }
}
