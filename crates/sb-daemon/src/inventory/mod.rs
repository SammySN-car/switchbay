//! Inventory scan (`11 §3`, I-01/I-02): the agents' own read-only list commands plus the file
//! scan, one [`InventorySnapshot`] per (agent, profile, repo).

pub(crate) mod files;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use sb_adapters::detect::{DetectedExe, launch_command};
use sb_adapters::inventory::{InventoryCommand, select};
use sb_protocol::{AgentId, InventoryError, InventoryItem, InventoryScope, InventorySnapshot};

/// A resolved agent CLI and the environment its inventory commands run with.
pub(crate) struct Prepared {
    pub exe: DetectedExe,
    pub env: BTreeMap<OsString, OsString>,
}

/// One scan request after validation.
pub(crate) struct Request {
    pub agents: Vec<AgentId>,
    pub profile_id: String,
    pub repo: Option<PathBuf>,
    pub include_health_checks: bool,
}

fn program_name(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Claude => "claude",
        AgentId::Codex => "codex",
        AgentId::Gemini => "gemini",
        AgentId::Agy => "agy",
        AgentId::Generic => "generic",
    }
}

fn commands(agent: AgentId, gemini_servers: usize) -> Vec<InventoryCommand> {
    match agent {
        AgentId::Claude => sb_adapters::claude::inventory::commands(),
        AgentId::Codex => sb_adapters::codex::inventory::commands(),
        AgentId::Gemini => sb_adapters::gemini::inventory::commands(gemini_servers),
        AgentId::Agy => sb_adapters::agy::inventory::commands(),
        AgentId::Generic => Vec::new(),
    }
}

fn parse(agent: AgentId, id: &str, out: &str, origin: &str) -> Result<Vec<InventoryItem>, String> {
    match agent {
        AgentId::Claude => sb_adapters::claude::inventory::parse(id, out, origin),
        AgentId::Codex => sb_adapters::codex::inventory::parse(id, out, origin),
        AgentId::Gemini => sb_adapters::gemini::inventory::parse(id, out, origin),
        AgentId::Agy => sb_adapters::agy::inventory::parse(id, out, origin),
        AgentId::Generic => Ok(Vec::new()),
    }
}

fn under(path: &str, dir: &Path) -> bool {
    let norm = |s: &str| s.replace('/', "\\").to_ascii_lowercase();
    let dir = norm(&dir.to_string_lossy());
    let dir = dir.trim_end_matches('\\');
    norm(path).starts_with(&format!("{dir}\\"))
}

/// Runs the commands of one agent sequentially (`11 §3.1`; some CLIs lock their config).
fn run_commands(
    agent: AgentId,
    prepared: &Prepared,
    cwd: &Path,
    list: &[InventoryCommand],
    items: &mut Vec<InventoryItem>,
    errors: &mut Vec<InventoryError>,
) {
    for command in list {
        let origin = command.origin(program_name(agent));
        let args: Vec<String> = command.args.iter().map(|a| (*a).to_owned()).collect();
        let fail = |message: String| InventoryError {
            origin: origin.clone(),
            message,
        };
        let (program, tail) = match launch_command(&prepared.exe, &args) {
            Ok(v) => v,
            Err(e) => {
                errors.push(fail(e));
                continue;
            }
        };
        let run = match sb_pty::winenv::run_captured_in(
            &program,
            &tail,
            Some(&prepared.env),
            cwd,
            command.timeout,
        ) {
            Ok(run) => run,
            Err(e) => {
                errors.push(fail(format!("could not start: {e}")));
                continue;
            }
        };
        if run.timed_out {
            errors.push(fail(format!(
                "timed out after {} s",
                command.timeout.as_secs()
            )));
            continue;
        }
        let mut output = String::from_utf8_lossy(&run.stdout).into_owned();
        if command.health_check {
            // `gemini mcp list` and friends print part of their report on stderr.
            output.push('\n');
            output.push_str(&String::from_utf8_lossy(&run.stderr));
        }
        if run.exit_code != Some(0) {
            errors.push(fail(format!(
                "exited with code {}",
                run.exit_code.map_or_else(|| "?".into(), |c| c.to_string())
            )));
            continue;
        }
        match parse(agent, command.id, &output, &origin) {
            Ok(found) => items.extend(found),
            Err(e) => errors.push(fail(format!("unexpected output: {e}"))),
        }
    }
}

/// Builds the snapshots for `req`. `prepare` resolves an agent CLI; agents that are not
/// installed still get their file-scan items and an error naming the missing CLI.
pub(crate) fn snapshots(
    req: &Request,
    roots: &files::Roots,
    prepare: &dyn Fn(AgentId) -> Result<Prepared, String>,
    now: i64,
) -> Vec<InventorySnapshot> {
    let scan = files::scan(roots);
    let cwd = req.repo.clone().unwrap_or_else(|| roots.home.clone());
    req.agents
        .iter()
        .map(|&agent| {
            let (mut items, mut errors) = scan.for_agent(agent);
            let list = select(
                commands(agent, scan.gemini_mcp_servers),
                req.include_health_checks,
            );
            match prepare(agent) {
                Ok(prepared) => {
                    let mut found = Vec::new();
                    run_commands(agent, &prepared, &cwd, &list, &mut found, &mut errors);
                    if let Some(repo) = &req.repo {
                        for item in &mut found {
                            if item.path.as_deref().is_some_and(|p| under(p, repo)) {
                                item.scope = InventoryScope::Project;
                            }
                        }
                    }
                    found.append(&mut items);
                    items = found;
                }
                Err(message) => errors.push(InventoryError {
                    origin: program_name(agent).to_owned(),
                    message,
                }),
            }
            InventorySnapshot {
                snapshot_id: format!("inv_{}", crate::session::ids::new_ulid()),
                agent,
                profile_id: req.profile_id.clone(),
                repo_path: req.repo.as_ref().map(|r| r.to_string_lossy().into_owned()),
                taken_at: now,
                items,
                errors,
            }
        })
        .collect()
}
