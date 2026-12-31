//! Read-only choices for the new-session dialog (03 §6.5, §6.22–23).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use sb_adapters::detect::{
    DetectOutcome, DetectedExe, VERSION_PROBE_TIMEOUT, VersionCache, VersionProbe, detect,
    parse_version, probe_version,
};
use sb_config::{GenericPreset, SwitchbayConfig};
use sb_protocol::{
    AgentId, AgentInfo, AgentSupport, JsonRpcError, LaunchMode, RpcErrorKind, WslInspectResult,
};
use serde_json::json;

use crate::selfcheck::{SelfCheckCache, build_agent_capabilities};

use super::launch::{rpc_err, search_env};
use crate::wsl::{self, Place};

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

fn older(version: &str, vendor: &Vendor<'_>) -> bool {
    version_tuple(version) < version_tuple(vendor.min)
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
        older(v, vendor)
            || (vendor.agent == AgentId::Codex
                && v != sb_adapters::codex::app_server::PINNED_VERSION)
    }) {
        AgentSupport::Degraded
    } else {
        AgentSupport::Yes
    }
}

/// `SC-P01` for a generic preset: `--version` runs only on `agents.refresh` (10 s limit, `04 §2`
/// step 8); `agents.list` shows the last result while the executable is unchanged. The version
/// format is chosen by the command's file name, so a preset `oc` running `opencode` still parses.
fn preset_probe(
    preset: &GenericPreset,
    exe: &DetectedExe,
    versions: &VersionCache,
    refresh: bool,
) -> Option<VersionProbe> {
    if !refresh {
        return versions.cached(&exe.path);
    }
    let format = Path::new(&preset.command)
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().to_ascii_lowercase());
    let probe = probe_version(&format, exe, None, PRESET_PROBE_TIMEOUT);
    Some(versions.store(&exe.path, probe))
}

const PRESET_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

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
            // `04 §2` step 8: 10 s, like every other probe. Node-based CLIs need ~1.5 s on a
            // normal machine (Gemini CLI 0.55: 1.55 s), so a shorter limit marked them degraded.
            // The result is cached per executable until the file changes.
            let probe = || probe_version(vendor.id, exe, None, VERSION_PROBE_TIMEOUT);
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
        let probe = exe.and_then(|exe| preset_probe(preset, exe, versions, refresh));
        let (version, broken) = match &probe {
            Some(VersionProbe::Version(v)) => (Some(v.clone()), false),
            Some(VersionProbe::Unparsed { .. }) | None => (None, false),
            Some(_) => (None, true),
        };
        if let Some(probe) = &probe {
            capability_text.insert("detection".into(), probe.preset_text(&preset.display_name));
            if let VersionProbe::InstalledBroken {
                first_stderr_line, ..
            } = probe
                && !first_stderr_line.is_empty()
            {
                capability_text.insert("versionError".into(), first_stderr_line.clone());
            }
        }
        rows.push(AgentInfo {
            agent: AgentId::Generic,
            preset_id: Some(preset.id.clone()),
            display_name: preset.display_name.clone(),
            path: exe.map(|exe| exe.path.to_string_lossy().into_owned()),
            kind: exe.map(|exe| exe.kind),
            launch: exe.map(launch),
            source: exe.map(|_| {
                if command.is_absolute() {
                    "configured"
                } else {
                    "discovered"
                }
                .into()
            }),
            version,
            min_version: String::new(),
            // SC-P01: a failing `--version` is `installed_broken`; the preset stays launchable.
            supported: match (exe, broken) {
                (None, _) => AgentSupport::NotInstalled,
                (Some(_), true) => AgentSupport::Degraded,
                (Some(_), false) => AgentSupport::Yes,
            },
            capabilities,
            capability_text,
        });
    }
    rows
}

/// The home folder and the agents of a WSL distribution (03 §6.27).
///
/// # Errors
/// `-32099 Unavailable` when the distribution cannot be used.
pub(super) fn inspect(
    config: &SwitchbayConfig,
    distro: &str,
    data_dir: &Path,
) -> Result<WslInspectResult, JsonRpcError> {
    let vendors = vendors(config);
    let presets = config.generic.presets.iter().filter(|p| p.enabled);
    let presets: Vec<_> = presets
        .map(|p| {
            let stem = Path::new(&p.command).file_stem();
            (p, stem.unwrap_or_default().to_string_lossy())
        })
        .collect();
    let mut commands: Vec<&str> = vendors.iter().map(|v| v.id).collect();
    commands.extend(presets.iter().map(|(_, stem)| stem.as_ref()));
    let probe = wsl::probe(distro, data_dir, &commands, false)
        .map_err(|why| rpc_err(RpcErrorKind::Unavailable, why, json!({})))?;
    let (own, custom) = probe.found.split_at(vendors.len());

    let info = |agent, found: &wsl::Found, version| {
        let installed = !found.path.is_empty();
        AgentInfo {
            agent,
            preset_id: None,
            display_name: crate::handoff::agent_display(agent).to_owned(),
            path: installed.then(|| found.path.clone()),
            kind: None,
            launch: None,
            source: installed.then(|| "WSL".into()),
            version,
            min_version: String::new(),
            supported: if installed {
                AgentSupport::Yes
            } else {
                AgentSupport::NotInstalled
            },
            capabilities: BTreeMap::new(),
            capability_text: BTreeMap::new(),
        }
    };
    let mut agents = Vec::new();
    for (vendor, found) in vendors.iter().zip(own) {
        let version = parse_version(vendor.id, &found.version);
        let mut agent = info(vendor.agent, found, version);
        agent.min_version = vendor.min.into();
        if !vendor.enabled {
            agent.supported = AgentSupport::No;
        } else if agent.path.is_some() && agent.version.as_deref().is_none_or(|v| older(v, vendor))
        {
            agent.supported = AgentSupport::Degraded;
        }
        agents.push(agent);
    }
    for ((preset, stem), found) in presets.iter().zip(custom) {
        let version = parse_version(&stem.to_ascii_lowercase(), &found.version);
        let mut agent = info(AgentId::Generic, found, version);
        agent.preset_id = Some(preset.id.clone());
        agent.display_name.clone_from(&preset.display_name);
        agents.push(agent);
    }
    let root = Place {
        distro: distro.to_owned(),
        path: "/".into(),
    };
    Ok(WslInspectResult {
        home: root.windows(&probe.home).to_string_lossy().into_owned(),
        agents,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// X-01: Codex is fully supported only at the pinned app-server version, which is newer
    /// than the minimum (older versions still run in TUI mode).
    #[test]
    fn codex_is_supported_at_the_pin_and_degraded_elsewhere() {
        let config = SwitchbayConfig::default();
        let codex = vendors(&config)
            .into_iter()
            .find(|v| v.agent == AgentId::Codex)
            .expect("codex vendor");
        let exe = DetectedExe {
            path: "codex.exe".into(),
            kind: sb_protocol::AgentKind::Exe,
            launch: sb_adapters::detect::ShimLaunch::Direct,
            managed_by_ide: false,
        };
        let pin = sb_adapters::codex::app_server::PINNED_VERSION;
        assert_eq!(
            availability(&codex, Some(&exe), Some(pin)),
            AgentSupport::Yes
        );
        assert_eq!(
            availability(&codex, Some(&exe), Some(codex.min)),
            AgentSupport::Degraded
        );
        assert_eq!(
            availability(&codex, Some(&exe), None),
            AgentSupport::Degraded
        );
    }

    fn preset(id: &str, command: &Path) -> GenericPreset {
        GenericPreset {
            id: id.into(),
            display_name: id.to_uppercase(),
            command: command.to_string_lossy().into_owned(),
            enabled: true,
            ..GenericPreset::default()
        }
    }

    /// G-01 / SC-P01: presets are probed only on refresh; a failing `--version` is degraded
    /// (`installed_broken`) with its first stderr line, and the preset stays listed.
    #[test]
    fn g01_preset_version_and_installed_broken() {
        let dir = tempfile::tempdir().expect("temp dir");
        let good = dir.path().join("opencode.bat");
        let runs = dir.path().join("runs.txt");
        std::fs::write(
            &good,
            format!(
                "@echo off\r\necho %*>>\"{}\"\r\necho opencode v2.4.1\r\n",
                runs.display()
            ),
        )
        .expect("write");
        let ran = || {
            std::fs::read_to_string(&runs).map_or_else(
                |_| String::new(),
                |t| {
                    t.lines()
                        .map(|l| l.trim().trim_matches('"'))
                        .collect::<Vec<_>>()
                        .join(",")
                },
            )
        };
        let broken = dir.path().join("aider.bat");
        std::fs::write(
            &broken,
            "@echo off\r\necho No module named audioop 1>&2\r\nexit /b 1\r\n",
        )
        .expect("write");
        let mut config = SwitchbayConfig::default();
        config.generic.presets = vec![preset("oc", &good), preset("aider", &broken)];
        let cache_dir = tempfile::tempdir().expect("cache dir");
        let checks = SelfCheckCache::load(cache_dir.path());
        let versions = VersionCache::default();
        let presets = |refresh| {
            agents(&config, &checks, &versions, refresh)
                .into_iter()
                .filter(|a| a.agent == AgentId::Generic)
                .collect::<Vec<_>>()
        };

        let listed = presets(false);
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().all(|a| a.version.is_none()
            && a.supported == AgentSupport::Yes
            && !a.capability_text.contains_key("detection")));
        assert_eq!(ran(), "", "agents.list must not run a preset");

        let refreshed = presets(true);
        assert_eq!(refreshed[0].version.as_deref(), Some("2.4.1"));
        assert_eq!(refreshed[0].supported, AgentSupport::Yes);
        assert_eq!(refreshed[0].capability_text["detection"], "OC: 2.4.1");
        assert_eq!(refreshed[0].source.as_deref(), Some("configured"));
        assert_eq!(refreshed[1].version, None);
        assert_eq!(refreshed[1].supported, AgentSupport::Degraded);
        assert_eq!(
            refreshed[1].capability_text["detection"],
            "AIDER: installed but --version fails"
        );
        assert_eq!(
            refreshed[1].capability_text["versionError"],
            "No module named audioop"
        );

        // The next list shows the cached result without running anything.
        let again = presets(false);
        assert_eq!(again[0].version.as_deref(), Some("2.4.1"));
        assert_eq!(again[1].supported, AgentSupport::Degraded);
        assert_eq!(ran(), "--version");
    }
}
