//! Agent executable detection and version probe (`04 §2`, `05 §4A.1`, `SC-P01`, `SC-H04`).
//!
//! Version probes run only `<exe> --version` (no PTY, `CREATE_NO_WINDOW`, stdin null, 10 s
//! timeout); detection never starts an agent session.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use regex::Regex;
use sb_protocol::{AgentKind, LaunchMode};
use sb_pty::quote::{cmd_shim_command_line, quote_msvcrt};
use sb_pty::shim::{ParsedNpmShim, parse_npm_shim};
use sb_pty::winenv::{CapturedRun, normalize_path, registry_path_dirs, run_captured};

/// Version probe timeout (`04 §2` step 8).
pub const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest shim file read for template recognition (`04 §3.3` step 1).
const MAX_SHIM_BYTES: u64 = 64 * 1024;
/// VS Code Copilot CLI installer stub marker (`04 §2` step 5, `SC-P01`).
pub const COPILOT_SHIM_MARKER: &str = r"\bin\copilot-shim\";
/// Text shown for an excluded VS Code launcher (`SC-P01`).
pub const COPILOT_SHIM_TEXT: &str = "Copilot CLI not installed (VS Code launcher found)";
/// Extension order tried in each directory (`04 §2` step 4).
pub const EXTENSION_ORDER: [&str; 4] = ["exe", "cmd", "bat", "com"];

/// Directories and environment used for a detection pass (`04 §2` step 3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchEnv {
    /// The user's `PATH` directories, in order.
    pub path_dirs: Vec<PathBuf>,
    /// `%USERPROFILE%`.
    pub user_profile: Option<PathBuf>,
    /// `%APPDATA%`.
    pub app_data: Option<PathBuf>,
    /// `%LOCALAPPDATA%`.
    pub local_app_data: Option<PathBuf>,
}

impl SearchEnv {
    /// Builds the search environment from the registry `PATH` (HKLM then HKCU, expanded) and the
    /// known-folder environment variables of the daemon's user.
    #[must_use]
    pub fn from_system() -> Self {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
        Self {
            path_dirs: registry_path_dirs(),
            user_profile: var("USERPROFILE"),
            app_data: var("APPDATA"),
            local_app_data: var("LOCALAPPDATA"),
        }
    }

    /// `PATH` value (`;`-joined) used to find `node.exe` for node-direct launches.
    #[must_use]
    pub fn path_value(&self) -> String {
        self.path_dirs
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(";")
    }

    /// Ordered search directories for `agent_id` (`04 §2` step 3): `PATH`, then the well-known
    /// dirs not already on `PATH`, then (agy only) `%LOCALAPPDATA%\agy\bin` and
    /// `%USERPROFILE%\.gemini\bin`.
    #[must_use]
    pub fn search_dirs(&self, agent_id: &str) -> Vec<SearchDir> {
        let mut out: Vec<SearchDir> = self
            .path_dirs
            .iter()
            .map(|d| SearchDir {
                dir: d.clone(),
                managed_by_ide: false,
            })
            .collect();
        let mut extra: Vec<(PathBuf, bool)> = Vec::new();
        if let Some(up) = &self.user_profile {
            extra.push((up.join(".local").join("bin"), false));
        }
        if let Some(ad) = &self.app_data {
            extra.push((ad.join("npm"), false));
        }
        if let Some(la) = &self.local_app_data {
            extra.push((la.join("Microsoft").join("WinGet").join("Links"), false));
            extra.push((la.join("pnpm"), false));
        }
        if let Some(up) = &self.user_profile {
            extra.push((up.join("scoop").join("shims"), false));
        }
        if agent_id == "agy" {
            if let Some(la) = &self.local_app_data {
                extra.push((la.join("agy").join("bin"), false));
            }
            if let Some(up) = &self.user_profile {
                extra.push((up.join(".gemini").join("bin"), true));
            }
        }
        for (dir, managed) in extra {
            let already = out.iter().any(|s| same_dir(&s.dir, &dir));
            if !already {
                out.push(SearchDir {
                    dir,
                    managed_by_ide: managed,
                });
            }
        }
        out
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

/// One search directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchDir {
    pub dir: PathBuf,
    /// `%USERPROFILE%\.gemini\bin` (agy copy managed by the Antigravity IDE extension).
    pub managed_by_ide: bool,
}

/// How a detected executable is launched (`04 §3`, `SC-H04`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShimLaunch {
    /// Native executable launched directly.
    Direct,
    /// Recognised npm *node* template: `node.exe <script> …`.
    NodeDirect { node: PathBuf, script: PathBuf },
    /// Recognised npm *exe* template: the target `.exe` launched directly.
    NpmExe { exe: PathBuf },
    /// Fallback: `cmd.exe /d /v:off /s /c ""<shim>" …"` with cmd-mode validation.
    Cmd { reason: String },
}

impl ShimLaunch {
    /// `SessionCapabilities.launchMode` value (`03 §5`).
    #[must_use]
    pub fn launch_mode(&self) -> LaunchMode {
        match self {
            Self::Direct | Self::NpmExe { .. } => LaunchMode::Direct,
            Self::NodeDirect { .. } => LaunchMode::NodeDirect,
            Self::Cmd { .. } => LaunchMode::Cmd,
        }
    }

    /// `SC-H04` capability-table text (doc 16 §2), or `None` for a plain native exe.
    #[must_use]
    pub fn capability_text(&self) -> Option<String> {
        match self {
            Self::Direct => None,
            Self::NodeDirect { script, .. } => {
                Some(format!("Launch: node-direct ({})", script.display()))
            }
            Self::NpmExe { .. } => Some("Launch: native exe via npm shim".to_string()),
            Self::Cmd { .. } => {
                Some("Launch: cmd.exe shim mode (prompt characters restricted)".to_string())
            }
        }
    }
}

/// A resolved agent executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedExe {
    /// Normalised path of the file found (the shim for `.cmd`/`.bat`).
    pub path: PathBuf,
    /// `exe` for native executables and npm exe-template shims (`U-30`), else `cmd_shim`/`bat_shim`.
    pub kind: AgentKind,
    pub launch: ShimLaunch,
    /// Found in `%USERPROFILE%\.gemini\bin` ("managed by Antigravity IDE").
    pub managed_by_ide: bool,
}

/// Outcome of [`detect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectOutcome {
    Found(DetectedExe),
    /// Only the VS Code Copilot CLI launcher stub was found (never executed, `SC-P01`).
    ExcludedCopilotShim {
        path: PathBuf,
    },
    /// `agents.<id>.path` is set but invalid (`04 §2` step 2).
    ConfiguredPathInvalid {
        path: PathBuf,
        reason: String,
    },
    NotInstalled,
}

impl DetectOutcome {
    /// User-visible text for the excluded VS Code launcher.
    #[must_use]
    pub fn excluded_text(&self) -> Option<&'static str> {
        matches!(self, Self::ExcludedCopilotShim { .. }).then_some(COPILOT_SHIM_TEXT)
    }
}

fn is_copilot_shim(path: &Path) -> bool {
    path.to_string_lossy()
        .to_ascii_lowercase()
        .contains(COPILOT_SHIM_MARKER)
}

/// File names tried for `name` in `dir`. A name that already ends in one of
/// [`EXTENSION_ORDER`] (the daemon's vendor lists: `claude.exe`, `gemini.cmd`, …) is tried
/// as-is, so the listed order wins. Any other name (bare, or dotted like `agy.ps1`) gets each
/// extension appended, so a `.ps1` or extensionless file is never a candidate.
fn candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    let has_ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSION_ORDER.contains(&e.to_ascii_lowercase().as_str()));
    if has_ext {
        vec![dir.join(name)]
    } else {
        EXTENSION_ORDER
            .iter()
            .map(|ext| dir.join(format!("{name}.{ext}")))
            .collect()
    }
}

/// Detects `names` for `agent_id` (`04 §2` steps 1–7). `configured` is `agents.<id>.path`.
#[must_use]
pub fn detect(
    agent_id: &str,
    names: &[&str],
    configured: Option<&Path>,
    env: &SearchEnv,
) -> DetectOutcome {
    if let Some(cfg) = configured {
        let ext_ok = cfg
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| ["exe", "cmd", "bat"].contains(&e.to_ascii_lowercase().as_str()));
        if !ext_ok {
            return DetectOutcome::ConfiguredPathInvalid {
                path: cfg.to_path_buf(),
                reason: "must end in .exe, .cmd or .bat".to_string(),
            };
        }
        if !cfg.is_file() {
            return DetectOutcome::ConfiguredPathInvalid {
                path: cfg.to_path_buf(),
                reason: "file does not exist".to_string(),
            };
        }
        return DetectOutcome::Found(classify(&normalize_path(cfg), false, env));
    }

    let mut excluded: Option<PathBuf> = None;
    for sd in env.search_dirs(agent_id) {
        for name in names {
            for candidate in candidates(&sd.dir, name) {
                if !candidate.is_file() {
                    continue;
                }
                let normalized = normalize_path(&candidate);
                if is_copilot_shim(&normalized) || is_copilot_shim(&candidate) {
                    excluded.get_or_insert(normalized);
                    continue;
                }
                return DetectOutcome::Found(classify(&normalized, sd.managed_by_ide, env));
            }
        }
    }
    match excluded {
        Some(path) => DetectOutcome::ExcludedCopilotShim { path },
        None => DetectOutcome::NotInstalled,
    }
}

/// `04 §2` step 7: classify `kind` and, for `.cmd` shims, run the npm template parser.
#[must_use]
pub fn classify(path: &Path, managed_by_ide: bool, env: &SearchEnv) -> DetectedExe {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, str::to_ascii_lowercase);
    let (kind, launch) = match ext.as_str() {
        "cmd" => match read_shim(path) {
            Some(text) => match parse_npm_shim(&text, path, &env.path_value()) {
                ParsedNpmShim::Node { program, script } => (
                    AgentKind::CmdShim,
                    ShimLaunch::NodeDirect {
                        node: program,
                        script,
                    },
                ),
                ParsedNpmShim::Exe { program } => {
                    (AgentKind::Exe, ShimLaunch::NpmExe { exe: program })
                }
                ParsedNpmShim::Unknown { reason } => {
                    (AgentKind::CmdShim, ShimLaunch::Cmd { reason })
                }
            },
            None => (
                AgentKind::CmdShim,
                ShimLaunch::Cmd {
                    reason: "shim unreadable or larger than 64 KiB".to_string(),
                },
            ),
        },
        "bat" => (
            AgentKind::BatShim,
            ShimLaunch::Cmd {
                reason: "batch file".to_string(),
            },
        ),
        _ => (AgentKind::Exe, ShimLaunch::Direct),
    };
    DetectedExe {
        path: path.to_path_buf(),
        kind,
        launch,
        managed_by_ide,
    }
}

fn read_shim(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_SHIM_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(match String::from_utf8(bytes) {
        Ok(s) => s,
        // ANSI fallback: the template lines are ASCII, so a lossy decode keeps them intact.
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    })
}

/// Version regex of an agent or preset (`04 §2` step 8), `None` when no format is known.
#[must_use]
pub fn version_regex(id: &str) -> Option<Regex> {
    let pat = match id {
        "claude" => r"^(\d+\.\d+\.\d+) \(Claude Code\)",
        "codex" => r"^codex-cli (\d+\.\d+\.\d+)",
        "gemini" => r"^(\d+\.\d+\.\d+)$",
        "agy" => r"^(\d+\.\d+\.\d+)",
        "opencode" => r"^opencode v(\d+)\.(\d+)\.(\d+)",
        _ => return None,
    };
    Regex::new(pat).ok()
}

/// Extracts the version from probe output with the agent's regex.
#[must_use]
pub fn parse_version(id: &str, output: &str) -> Option<String> {
    let re = version_regex(id)?;
    output.lines().map(str::trim).find_map(|line| {
        let caps = re.captures(line)?;
        if caps.len() == 4 {
            Some(format!("{}.{}.{}", &caps[1], &caps[2], &caps[3]))
        } else {
            caps.get(1).map(|m| m.as_str().to_string())
        }
    })
}

/// Result of a `--version` probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionProbe {
    /// Exit 0 and the regex matched.
    Version(String),
    /// Exit 0 but no regex match (or no regex for this id); first output line kept.
    Unparsed {
        first_line: String,
    },
    /// Non-zero exit: `installed_broken` for generic presets (`SC-P01`), first stderr line kept.
    InstalledBroken {
        exit_code: u32,
        first_stderr_line: String,
    },
    TimedOut,
    SpawnFailed(String),
}

impl VersionProbe {
    /// `SC-P01` capability-table text for a generic preset.
    #[must_use]
    pub fn preset_text(&self, preset: &str) -> String {
        match self {
            Self::Version(v) => format!("{preset}: {v}"),
            Self::Unparsed { first_line } => format!("{preset}: {first_line}"),
            Self::InstalledBroken { .. } | Self::TimedOut | Self::SpawnFailed(_) => {
                format!("{preset}: installed but --version fails")
            }
        }
    }
}

/// Program and raw argument tail that run `<exe> <args>` with the `04 §3` launch rules.
///
/// # Errors
/// Returns a message when cmd-mode validation rejects an argument.
pub fn launch_command(det: &DetectedExe, args: &[String]) -> Result<(PathBuf, String), String> {
    let join = |v: &[String]| {
        v.iter()
            .map(|a| quote_msvcrt(a))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match &det.launch {
        ShimLaunch::Direct => Ok((det.path.clone(), join(args))),
        ShimLaunch::NpmExe { exe } => Ok((exe.clone(), join(args))),
        ShimLaunch::NodeDirect { node, script } => {
            let mut all = vec![script.to_string_lossy().into_owned()];
            all.extend_from_slice(args);
            Ok((node.clone(), join(&all)))
        }
        ShimLaunch::Cmd { .. } => {
            let line = cmd_shim_command_line(&det.path, args, false).map_err(|e| e.to_string())?;
            let cmd = sb_pty::shim::system_cmd_exe();
            // `run_captured` passes the program separately; keep only the tail after it.
            let prefix = format!("\"{}\" ", cmd.display());
            let tail = line.strip_prefix(&prefix).unwrap_or(&line).to_string();
            Ok((cmd, tail))
        }
    }
}

/// `04 §2` step 8: runs `<resolved> --version` and parses it for `id`.
#[must_use]
pub fn probe_version(
    id: &str,
    det: &DetectedExe,
    env: Option<&BTreeMap<OsString, OsString>>,
    timeout: Duration,
) -> VersionProbe {
    if is_copilot_shim(&det.path) {
        return VersionProbe::SpawnFailed(COPILOT_SHIM_TEXT.to_string());
    }
    let (program, tail) = match launch_command(det, &["--version".to_string()]) {
        Ok(v) => v,
        Err(e) => return VersionProbe::SpawnFailed(e),
    };
    match run_captured(&program, &tail, env, timeout) {
        Ok(run) => interpret_probe(id, &run),
        Err(e) => VersionProbe::SpawnFailed(e.to_string()),
    }
}

fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

fn interpret_probe(id: &str, run: &CapturedRun) -> VersionProbe {
    if run.timed_out {
        return VersionProbe::TimedOut;
    }
    match run.exit_code {
        Some(0) => {
            let out = String::from_utf8_lossy(&run.stdout);
            match parse_version(id, &out) {
                Some(v) => VersionProbe::Version(v),
                None => VersionProbe::Unparsed {
                    first_line: first_line(&run.stdout),
                },
            }
        }
        Some(code) => VersionProbe::InstalledBroken {
            exit_code: code,
            first_stderr_line: first_line(&run.stderr),
        },
        None => VersionProbe::TimedOut,
    }
}

/// Probe cache keyed by exe path + mtime + size (agy is re-probed at every launch, `04 §2` step 8;
/// the cache avoids re-running `--version` when the file did not change).
#[derive(Debug, Default)]
pub struct VersionCache {
    entries: Mutex<BTreeMap<PathBuf, (SystemTime, u64, VersionProbe)>>,
}

impl VersionCache {
    /// Returns the cached probe for `path` if its mtime and size are unchanged, without running
    /// anything (generic presets are probed only on `agents.refresh`, G-01).
    #[must_use]
    pub fn cached(&self, path: &Path) -> Option<VersionProbe> {
        let (mtime, size) = std::fs::metadata(path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())))?;
        let map = self.entries.lock().ok()?;
        let (m, s, v) = map.get(path)?;
        (*m == mtime && *s == size).then(|| v.clone())
    }

    /// Records `probe` as the result for `path` at its current mtime and size, and returns it.
    pub fn store(&self, path: &Path, probe: VersionProbe) -> VersionProbe {
        let stamp = std::fs::metadata(path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if let (Some((mtime, size)), Ok(mut map)) = (stamp, self.entries.lock()) {
            map.insert(path.to_path_buf(), (mtime, size, probe.clone()));
        }
        probe
    }

    /// Returns the cached probe for `path` if its mtime and size are unchanged, else runs `probe`.
    pub fn get_or_probe(&self, path: &Path, probe: impl FnOnce() -> VersionProbe) -> VersionProbe {
        let stamp = std::fs::metadata(path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if let (Some((mtime, size)), Ok(map)) = (stamp, self.entries.lock())
            && let Some((m, s, v)) = map.get(path)
            && *m == mtime
            && *s == size
        {
            return v.clone();
        }
        let result = probe();
        if let (Some((mtime, size)), Ok(mut map)) = (stamp, self.entries.lock()) {
            map.insert(path.to_path_buf(), (mtime, size, result.clone()));
        }
        result
    }
}

/// `04 §2` step 10: agy processes started with `--hub` (the IDE's background server) are never
/// sessions.
#[must_use]
pub fn is_agy_hub_process(argv: &[String]) -> bool {
    argv.iter()
        .skip(1)
        .any(|a| a == "--hub" || a.starts_with("--hub="))
}
