//! Read-only choices for the new-session dialog (03 §6.5, §6.22–23).

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use sb_adapters::detect::{
    DetectOutcome, DetectedExe, VersionCache, VersionProbe, detect, probe_version,
};
use sb_config::SwitchbayConfig;
use sb_protocol::{AgentId, AgentInfo, AgentSupport, LaunchMode, WorktreeEntry};

use crate::selfcheck::{SelfCheckCache, build_agent_capabilities};

use super::launch::search_env;

pub(super) struct Vendor<'a> {
    pub agent: AgentId,
    pub id: &'static str,
    pub names: &'static [&'static str],
    pub path: &'a str,
    pub enabled: bool,
    pub min: &'static str,
}

pub(super) fn vendors(config: &SwitchbayConfig) -> [Vendor<'_>; 4] {
    let agents = &config.agents;
    [
        Vendor {
            agent: AgentId::Claude,
            id: "claude",
            names: &["claude.exe"],
            path: &agents.claude.path,
            enabled: agents.claude.enabled,
            min: "2.1.295",
        },
        Vendor {
            agent: AgentId::Codex,
            id: "codex",
            names: &["codex.exe", "codex.cmd"],
            path: &agents.codex.path,
            enabled: agents.codex.enabled,
            min: "0.174.0",
        },
        Vendor {
            agent: AgentId::Agy,
            id: "agy",
            names: &["agy.exe"],
            path: &agents.agy.path,
            enabled: agents.agy.enabled,
            min: "1.5.9",
        },
        Vendor {
            agent: AgentId::Gemini,
            id: "gemini",
            names: &["gemini.cmd", "gemini.exe"],
            path: &agents.gemini.path,
            enabled: agents.gemini.enabled,
            min: "0.55.0",
        },
    ]
}

fn version_tuple(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn availability(
    vendor: &Vendor<'_>,
    det: Option<&DetectedExe>,
    version: Option<&str>,
) -> AgentSupport {
    if !vendor.enabled {
        return AgentSupport::No;
    }
    if det.is_none() {
        return AgentSupport::NotInstalled;
    }
    if version.is_none_or(|v| {
        version_tuple(v) < version_tuple(vendor.min)
            || (vendor.agent == AgentId::Codex && v != vendor.min)
    }) {
        AgentSupport::Degraded
    } else {
        AgentSupport::Yes
    }
}

#[allow(clippy::too_many_lines)]
pub(super) fn agents(
    config: &SwitchbayConfig,
    cache: &SelfCheckCache,
    versions: &VersionCache,
    refresh: bool,
) -> Vec<AgentInfo> {
    let search = search_env(config);
    let launch = |exe: &DetectedExe| {
        if config.launcher.npm_shim_mode == "cmd" && exe.launch.launch_mode() != LaunchMode::Direct
        {
            LaunchMode::Cmd
        } else {
            exe.launch.launch_mode()
        }
    };
    let mut rows = Vec::new();
    for vendor in vendors(config) {
        let path = (!vendor.path.is_empty()).then(|| Path::new(vendor.path));
        let detection = detect(vendor.id, vendor.names, path, &search);
        let exe = match &detection {
            DetectOutcome::Found(exe) => Some(exe),
            _ => None,
        };
        let version = exe.filter(|_| vendor.enabled).and_then(|exe| {
            let probe = || probe_version(vendor.id, exe, None, Duration::from_millis(1500));
            let result = if refresh {
                probe()
            } else {
                versions.get_or_probe(&exe.path, probe)
            };
            match result {
                VersionProbe::Version(version) => Some(version),
                _ => None,
            }
        });
        let (capabilities, mut capability_text) = build_agent_capabilities(
            vendor.agent,
            version.as_deref(),
            Some(sb_pty::host::OPENCONSOLE_VERSION),
            cache,
        );
        if let Some(message) = detection.excluded_text() {
            capability_text.insert("detection".into(), message.into());
        }
        let agent = vendor.agent;
        rows.push(AgentInfo {
            agent,
            preset_id: None,
            display_name: crate::handoff::agent_display(agent).to_owned(),
            path: exe.map(|exe| exe.path.to_string_lossy().into_owned()),
            kind: exe.map(|exe| exe.kind),
            launch: exe.map(launch),
            source: exe.map(|exe| {
                if exe.managed_by_ide {
                    "managed by Antigravity IDE"
                } else if path.is_some() {
                    "configured"
                } else {
                    "discovered"
                }
                .into()
            }),
            supported: availability(&vendor, exe, version.as_deref()),
            version,
            min_version: vendor.min.into(),
            capabilities,
            capability_text,
        });
    }
    for preset in config
        .generic
        .presets
        .iter()
        .filter(|preset| preset.enabled)
    {
        let command = Path::new(&preset.command);
        let detection = detect(
            "generic",
            &[&preset.command],
            command.is_absolute().then_some(command),
            &search,
        );
        let exe = match &detection {
            DetectOutcome::Found(exe) => Some(exe),
            _ => None,
        };
        let (capabilities, mut capability_text) = build_agent_capabilities(
            AgentId::Generic,
            None,
            Some(sb_pty::host::OPENCONSOLE_VERSION),
            cache,
        );
        if let Some(message) = detection.excluded_text() {
            capability_text.insert("detection".into(), message.into());
        }
        rows.push(AgentInfo {
            agent: AgentId::Generic,
            preset_id: Some(preset.id.clone()),
            display_name: preset.display_name.clone(),
            path: exe.map(|exe| exe.path.to_string_lossy().into_owned()),
            kind: exe.map(|exe| exe.kind),
            launch: exe.map(launch),
            source: None,
            version: None,
            min_version: String::new(),
            supported: if exe.is_some() {
                AgentSupport::Yes
            } else {
                AgentSupport::NotInstalled
            },
            capabilities,
            capability_text,
        });
    }
    rows
}

pub(super) async fn worktrees(cwd: &Path) -> Vec<WorktreeEntry> {
    let output = tokio::time::timeout(
        Duration::from_secs(3),
        crate::git::query(
            OsStr::new("git"),
            cwd,
            &["worktree", "list", "--porcelain", "-z"],
        ),
    )
    .await
    .ok()
    .flatten()
    .unwrap_or_default();
    parse_worktrees(&output)
}

fn parse_worktrees(bytes: &[u8]) -> Vec<WorktreeEntry> {
    let mut worktrees: Vec<WorktreeEntry> = Vec::new();
    for record in bytes
        .split(|byte| *byte == 0)
        .filter_map(|line| std::str::from_utf8(line).ok())
    {
        if let Some(path) = record.strip_prefix("worktree ") {
            worktrees.push(WorktreeEntry {
                path: path.replace('/', "\\"),
                branch: None,
                head: String::new(),
                is_main: worktrees.is_empty(),
                locked: false,
                prunable: false,
                dirty_count: None,
            });
        } else if let Some(tree) = worktrees.last_mut() {
            if let Some(head) = record.strip_prefix("HEAD ") {
                head.clone_into(&mut tree.head);
            } else if let Some(branch) = record.strip_prefix("branch refs/heads/") {
                tree.branch = Some(branch.to_owned());
            } else if record == "locked" || record.starts_with("locked ") {
                tree.locked = true;
            } else if record == "prunable" || record.starts_with("prunable ") {
                tree.prunable = true;
            }
        }
    }
    worktrees.retain(|tree| !tree.head.is_empty());
    worktrees
}

#[cfg(test)]
mod tests {
    use super::parse_worktrees;

    #[test]
    fn parses_linked_and_detached_worktrees_without_shell_quoting() {
        let output = b"worktree C:/src/shop\0HEAD 012\0branch refs/heads/main\0\0worktree C:/src/shop fix\0HEAD 123\0detached\0locked locked by user\0\0";
        let trees = parse_worktrees(output);
        assert_eq!(trees[0].branch.as_deref(), Some("main"));
        assert!(trees[0].is_main);
        assert_eq!(trees[1].path, "C:\\src\\shop fix");
        assert_eq!(trees[1].branch, None);
        assert!(trees[1].locked);
    }
}
