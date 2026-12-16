//! C-04: executable detection and version probe (`04 §2`) with temp directories.
//! Only `--version` runs, against fake shims written here; no agent session is started.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sb_adapters::detect::{
    COPILOT_SHIM_TEXT, DetectOutcome, SearchEnv, ShimLaunch, VERSION_PROBE_TIMEOUT, VersionCache,
    VersionProbe, classify, detect, is_agy_hub_process, parse_version, probe_version,
};
use sb_protocol::{AgentKind, LaunchMode};

const NPM_NODE_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\SCRIPT\" %*\r\n";
const NPM_EXE_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\@opencode\\cli\\bin\\opencode.exe\"   %*\r\n";

fn temp_root(label: &str) -> tempfile::TempDir {
    // The runner's temp dir is an 8.3 short name (`RUNNER~1`); the code under test returns
    // long paths, so the fixtures start from the long form too.
    tempfile::Builder::new()
        .prefix(&format!("sb-detect-{label}-"))
        .tempdir_in(sb_pty::winenv::normalize_path(&std::env::temp_dir()))
        .expect("create detection fixture")
}

fn touch(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir parent");
    std::fs::write(path, content).expect("write file");
}

fn env_with_path(dirs: Vec<PathBuf>) -> SearchEnv {
    SearchEnv {
        path_dirs: dirs,
        ..SearchEnv::default()
    }
}

fn node_dir() -> PathBuf {
    let path = std::env::var("PATH").unwrap_or_default();
    sb_pty::shim::find_exe_on_path("node", &path)
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .expect("node.exe on PATH")
}

fn found(outcome: DetectOutcome) -> sb_adapters::detect::DetectedExe {
    match outcome {
        DetectOutcome::Found(d) => d,
        other => panic!("expected Found, got {other:?}"),
    }
}

#[test]
fn extension_order_exe_cmd_bat_com_and_ignores_extensionless_and_ps1() {
    let fixture = temp_root("ext");
    let root = fixture.path();
    let dir = root.join("bin");
    touch(&dir.join("codex"), "#!/bin/sh\n");
    touch(&dir.join("codex.ps1"), "Write-Output 1");
    let env = env_with_path(vec![dir.clone()]);
    assert_eq!(
        detect("codex", &["codex"], None, &env),
        DetectOutcome::NotInstalled
    );

    touch(&dir.join("codex.com"), "x");
    assert!(
        found(detect("codex", &["codex"], None, &env))
            .path
            .ends_with("codex.com")
    );
    touch(&dir.join("codex.bat"), "@echo off\r\n");
    assert!(
        found(detect("codex", &["codex"], None, &env))
            .path
            .ends_with("codex.bat")
    );
    touch(&dir.join("codex.cmd"), "@echo off\r\n");
    assert!(
        found(detect("codex", &["codex"], None, &env))
            .path
            .ends_with("codex.cmd")
    );
    touch(&dir.join("codex.exe"), "MZ");
    let d = found(detect("codex", &["codex"], None, &env));
    assert!(d.path.ends_with("codex.exe"));
    assert_eq!(d.kind, AgentKind::Exe);
    assert_eq!(d.launch, ShimLaunch::Direct);
}

#[test]
fn path_dirs_come_before_well_known_dirs_which_are_searched_when_not_on_path() {
    let fixture = temp_root("order");
    let root = fixture.path();
    let path_dir = root.join("onpath");
    let appdata = root.join("AppData").join("Roaming");
    let profile = root.join("profile");
    let local = root.join("AppData").join("Local");
    touch(&appdata.join("npm").join("gemini.cmd"), "@echo off\r\n");
    let env = SearchEnv {
        path_dirs: vec![path_dir.clone()],
        user_profile: Some(profile.clone()),
        app_data: Some(appdata.clone()),
        local_app_data: Some(local.clone()),
    };
    let d = found(detect("gemini", &["gemini"], None, &env));
    assert!(d.path.starts_with(appdata.join("npm")), "{d:?}");

    touch(&path_dir.join("gemini.cmd"), "@echo off\r\n");
    let d = found(detect("gemini", &["gemini"], None, &env));
    assert!(d.path.starts_with(&path_dir), "PATH wins: {d:?}");

    let dirs: Vec<PathBuf> = env
        .search_dirs("gemini")
        .into_iter()
        .map(|s| s.dir)
        .collect();
    assert_eq!(
        dirs,
        vec![
            path_dir.clone(),
            profile.join(".local").join("bin"),
            appdata.join("npm"),
            local.join("Microsoft").join("WinGet").join("Links"),
            local.join("pnpm"),
            profile.join("scoop").join("shims"),
        ]
    );
    // A well-known dir already on PATH is not searched twice.
    let env2 = SearchEnv {
        path_dirs: vec![appdata.join("npm")],
        ..env.clone()
    };
    let n = env2
        .search_dirs("gemini")
        .iter()
        .filter(|s| s.dir == appdata.join("npm"))
        .count();
    assert_eq!(n, 1);
}

#[test]
fn agy_searches_localappdata_then_ide_managed_gemini_bin() {
    let fixture = temp_root("agy");
    let root = fixture.path();
    let profile = root.join("profile");
    let local = root.join("local");
    touch(&profile.join(".gemini").join("bin").join("agy.exe"), "MZ");
    let env = SearchEnv {
        path_dirs: vec![],
        user_profile: Some(profile.clone()),
        app_data: None,
        local_app_data: Some(local.clone()),
    };
    let d = found(detect("agy", &["agy"], None, &env));
    assert!(d.managed_by_ide, "IDE-managed copy must be labelled: {d:?}");
    assert_eq!(d.kind, AgentKind::Exe);

    touch(&local.join("agy").join("bin").join("agy.exe"), "MZ");
    let d = found(detect("agy", &["agy"], None, &env));
    assert!(d.path.starts_with(local.join("agy").join("bin")), "{d:?}");
    assert!(!d.managed_by_ide);
    // Other agents never look in the agy dirs.
    assert_eq!(
        detect("claude", &["agy"], None, &env),
        DetectOutcome::NotInstalled
    );
}

#[test]
fn configured_path_must_exist_and_end_in_exe_cmd_or_bat() {
    let fixture = temp_root("cfg");
    let root = fixture.path();
    let ps1 = root.join("claude.ps1");
    touch(&ps1, "x");
    assert!(matches!(
        detect("claude", &["claude"], Some(&ps1), &SearchEnv::default()),
        DetectOutcome::ConfiguredPathInvalid { .. }
    ));
    let missing = root.join("nope.exe");
    assert!(matches!(
        detect("claude", &["claude"], Some(&missing), &SearchEnv::default()),
        DetectOutcome::ConfiguredPathInvalid { .. }
    ));
    let exe = root.join("my claude.exe");
    touch(&exe, "MZ");
    let d = found(detect(
        "claude",
        &["claude"],
        Some(&exe),
        &SearchEnv::default(),
    ));
    assert_eq!(d.path, exe);
}

#[test]
fn normalisation_strips_trailing_whitespace_and_expands_short_names() {
    let fixture = temp_root("norm");
    let root = fixture.path();
    let long_dir = root.join("A Long Directory Name For 8dot3");
    let exe = long_dir.join("claude.exe");
    touch(&exe, "MZ");
    let with_ws = PathBuf::from(format!("{}\r\n  ", exe.display()));
    assert_eq!(sb_pty::winenv::normalize_path(&with_ws), exe);

    // If the volume has 8.3 names, a short form must expand back to the long path.
    let out = std::process::Command::new(sb_pty::shim::system_cmd_exe())
        .arg("/d")
        .arg("/c")
        .raw_arg(format!("for %I in (\"{}\") do @echo %~sI", exe.display()))
        .output()
        .expect("run cmd for short name");
    let short = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !short.is_empty() && short != exe.to_string_lossy() {
        assert_eq!(sb_pty::winenv::normalize_path(Path::new(&short)), exe);
    }
    let relative = PathBuf::from(".").join("x.exe");
    assert!(sb_pty::winenv::normalize_path(&relative).is_absolute());
}

#[test]
fn npm_node_shim_is_node_direct_and_probe_parses_codex_version() {
    let fixture = temp_root("nodedirect");
    let root = fixture.path();
    let npm = root.join("npm");
    touch(
        &npm.join("codex.cmd"),
        &NPM_NODE_SHIM.replace("SCRIPT", "@openai\\codex\\bin\\codex.js"),
    );
    // Marker proves only `--version` was passed (no session args, no other flags).
    touch(
        &npm.join("node_modules")
            .join("@openai")
            .join("codex")
            .join("bin")
            .join("codex.js"),
        "const a=process.argv.slice(2); if (a.length===1 && a[0]==='--version') { console.log('codex-cli 0.174.0'); } else { process.exit(9); }\n",
    );
    let env = env_with_path(vec![npm.clone(), node_dir()]);
    let d = found(detect("codex", &["codex"], None, &env));
    assert_eq!(d.kind, AgentKind::CmdShim);
    assert!(matches!(d.launch, ShimLaunch::NodeDirect { .. }), "{d:?}");
    assert_eq!(d.launch.launch_mode(), LaunchMode::NodeDirect);
    assert!(
        d.launch
            .capability_text()
            .is_some_and(|t| t.starts_with("Launch: node-direct (") && t.ends_with("codex.js)"))
    );
    assert_eq!(
        probe_version("codex", &d, None, VERSION_PROBE_TIMEOUT),
        VersionProbe::Version("0.174.0".to_string())
    );
}

#[test]
fn npm_exe_template_resolves_to_kind_exe_without_running() {
    let fixture = temp_root("npmexe");
    let root = fixture.path();
    let npm = root.join("npm");
    touch(&npm.join("opencode.cmd"), NPM_EXE_SHIM);
    let target = npm
        .join("node_modules")
        .join("@opencode")
        .join("cli")
        .join("bin")
        .join("opencode.exe");
    touch(&target, "MZ");
    let d = classify(&npm.join("opencode.cmd"), false, &SearchEnv::default());
    assert_eq!(d.kind, AgentKind::Exe);
    assert_eq!(d.launch, ShimLaunch::NpmExe { exe: target });
    assert_eq!(
        d.launch.capability_text().as_deref(),
        Some("Launch: native exe via npm shim")
    );
}

#[test]
fn unrecognised_cmd_shim_uses_cmd_mode_and_probe_parses_gemini_version() {
    let fixture = temp_root("cmdmode");
    let root = fixture.path();
    let dir = root.join("custom bin");
    touch(
        &dir.join("gemini.cmd"),
        "@echo off\r\nif \"%~1\"==\"--version\" (echo 0.55.1& exit /b 0)\r\nexit /b 7\r\n",
    );
    let env = env_with_path(vec![dir.clone()]);
    let d = found(detect("gemini", &["gemini"], None, &env));
    assert_eq!(d.kind, AgentKind::CmdShim);
    assert!(matches!(d.launch, ShimLaunch::Cmd { .. }));
    assert_eq!(
        d.launch.capability_text().as_deref(),
        Some("Launch: cmd.exe shim mode (prompt characters restricted)")
    );
    assert_eq!(
        probe_version("gemini", &d, None, VERSION_PROBE_TIMEOUT),
        VersionProbe::Version("0.55.1".to_string())
    );
}

#[test]
fn version_probe_times_out_and_kills_the_tree() {
    let fixture = temp_root("timeout");
    let root = fixture.path();
    let dir = root.join("bin");
    touch(
        &dir.join("slow.cmd"),
        "@echo off\r\nping -n 8 127.0.0.1 >nul\r\necho 1.0.0\r\n",
    );
    let env = env_with_path(vec![dir.clone()]);
    let d = found(detect("generic", &["slow"], None, &env));
    let start = Instant::now();
    let r = probe_version("slow", &d, None, Duration::from_millis(400));
    assert_eq!(r, VersionProbe::TimedOut);
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn version_regexes_match_the_recorded_outputs() {
    assert_eq!(
        parse_version("claude", "2.1.340 (Claude Code)\n").as_deref(),
        Some("2.1.340")
    );
    assert_eq!(
        parse_version("codex", "codex-cli 0.174.0").as_deref(),
        Some("0.174.0")
    );
    assert_eq!(
        parse_version("gemini", "0.55.1\r\n").as_deref(),
        Some("0.55.1")
    );
    assert_eq!(parse_version("agy", "1.5.9").as_deref(), Some("1.5.9"));
    assert_eq!(parse_version("gemini", "gemini 0.55.1"), None);
    assert_eq!(parse_version("claude", "2.1.340"), None);
    assert_eq!(parse_version("aider", "aider 0.86.2"), None);
}

#[test]
fn agy_version_cache_reprobes_only_when_mtime_or_size_change() {
    let fixture = temp_root("cache");
    let root = fixture.path();
    let exe = root.join("agy.exe");
    touch(&exe, "MZ v1");
    let cache = VersionCache::default();
    let mut calls = 0;
    let mut probe = |v: &str| {
        calls += 1;
        VersionProbe::Version(v.to_string())
    };
    assert_eq!(
        cache.get_or_probe(&exe, || probe("1.5.9")),
        VersionProbe::Version("1.5.9".into())
    );
    assert_eq!(
        cache.get_or_probe(&exe, || probe("x")),
        VersionProbe::Version("1.5.9".into())
    );
    std::thread::sleep(Duration::from_millis(20));
    touch(&exe, "MZ v2 (self-updated)");
    assert_eq!(
        cache.get_or_probe(&exe, || probe("1.6.0")),
        VersionProbe::Version("1.6.0".into())
    );
    assert_eq!(calls, 2);
}

#[test]
fn agy_hub_processes_are_never_sessions() {
    let argv = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    assert!(is_agy_hub_process(&argv(&["agy.exe", "--hub"])));
    assert!(is_agy_hub_process(&argv(&["agy.exe", "--hub=1234"])));
    assert!(!is_agy_hub_process(&argv(&[
        "agy.exe",
        "--settings",
        "x.json"
    ])));
    assert!(!is_agy_hub_process(&argv(&["--hub"])));
}

#[test]
fn registry_path_is_read_from_hklm_and_hkcu() {
    let env = SearchEnv::from_system();
    assert!(
        env.path_dirs.iter().any(|d| d
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with("system32")),
        "machine PATH must contain System32: {:?}",
        env.path_dirs
    );
    assert!(
        env.path_dirs
            .iter()
            .all(|d| !d.to_string_lossy().contains('%')),
        "PATH entries must be expanded: {:?}",
        env.path_dirs
    );
}

// ---- VT-18 ----

#[test]
fn vt18_copilot_shim_is_excluded_and_never_executed() {
    let fixture = temp_root("vt18-copilot");
    let root = fixture.path();
    let stub_dir = root
        .join("Microsoft VS Code")
        .join("bin")
        .join("copilot-shim");
    let marker = root.join("stub-ran.txt");
    touch(
        &stub_dir.join("copilot.cmd"),
        &format!("@echo off\r\necho ran> \"{}\"\r\n", marker.display()),
    );
    touch(&stub_dir.join("copilot"), "#!/bin/sh\n");
    let env = env_with_path(vec![stub_dir.clone()]);
    let outcome = detect("generic", &["copilot"], None, &env);
    assert!(
        matches!(outcome, DetectOutcome::ExcludedCopilotShim { .. }),
        "{outcome:?}"
    );
    assert_eq!(outcome.excluded_text(), Some(COPILOT_SHIM_TEXT));
    assert_eq!(
        COPILOT_SHIM_TEXT,
        "Copilot CLI not installed (VS Code launcher found)"
    );

    // Even if a caller tries, the stub is never run.
    let d = classify(&stub_dir.join("copilot.cmd"), false, &env);
    assert!(matches!(
        probe_version("copilot", &d, None, VERSION_PROBE_TIMEOUT),
        VersionProbe::SpawnFailed(_)
    ));
    assert!(
        !marker.exists(),
        "the copilot-shim stub must never be executed"
    );

    // A real copilot later on PATH is still found.
    let real = root.join("real");
    touch(&real.join("copilot.exe"), "MZ");
    let env = env_with_path(vec![stub_dir, real.clone()]);
    let d = found(detect("generic", &["copilot"], None, &env));
    assert!(d.path.starts_with(&real));
}

#[test]
fn vt18_failing_version_probe_is_installed_broken_with_first_stderr_line() {
    let fixture = temp_root("vt18-broken");
    let root = fixture.path();
    let dir = root.join("bin");
    touch(
        &dir.join("aider.bat"),
        "@echo off\r\necho Traceback (most recent call last): 1>&2\r\necho ModuleNotFoundError: No module named 'audioop' 1>&2\r\nexit /b 1\r\n",
    );
    let env = env_with_path(vec![dir]);
    let d = found(detect("generic", &["aider"], None, &env));
    assert_eq!(d.kind, AgentKind::BatShim);
    let r = probe_version("aider", &d, None, VERSION_PROBE_TIMEOUT);
    assert_eq!(
        r,
        VersionProbe::InstalledBroken {
            exit_code: 1,
            first_stderr_line: "Traceback (most recent call last):".to_string()
        }
    );
    assert_eq!(
        r.preset_text("aider"),
        "aider: installed but --version fails"
    );
}

#[test]
fn vt18_opencode_version_parse() {
    assert_eq!(
        parse_version("opencode", "opencode v2.4.1").as_deref(),
        Some("2.4.1")
    );
    assert_eq!(parse_version("opencode", "2.4.1"), None);
    let fixture = temp_root("vt18-opencode");
    let root = fixture.path();
    let npm = root.join("npm");
    touch(
        &npm.join("opencode.cmd"),
        &NPM_NODE_SHIM.replace("SCRIPT", "opencode\\bin\\opencode.js"),
    );
    touch(
        &npm.join("node_modules")
            .join("opencode")
            .join("bin")
            .join("opencode.js"),
        "if (process.argv[2]==='--version') console.log('opencode v2.4.1'); else process.exit(3);\n",
    );
    let env = env_with_path(vec![npm, node_dir()]);
    let d = found(detect("generic", &["opencode"], None, &env));
    let r = probe_version("opencode", &d, None, VERSION_PROBE_TIMEOUT);
    assert_eq!(r, VersionProbe::Version("2.4.1".to_string()));
    assert_eq!(r.preset_text("opencode"), "opencode: 2.4.1");
}

/// G-01 / VT-18: `agents.list` reads a preset's last probe without running it; a changed file
/// drops the cached result.
#[test]
fn vt18_version_cache_peek_never_probes_and_expires_on_change() {
    let fixture = temp_root("vt18-peek");
    let exe = fixture.path().join("opencode.exe");
    touch(&exe, "MZ v1");
    let cache = VersionCache::default();
    assert_eq!(cache.cached(&exe), None);
    let probe = VersionProbe::InstalledBroken {
        exit_code: 2,
        first_stderr_line: "boom".into(),
    };
    assert_eq!(cache.get_or_probe(&exe, || probe.clone()), probe);
    assert_eq!(cache.cached(&exe), Some(probe));
    std::thread::sleep(Duration::from_millis(20));
    touch(&exe, "MZ v2 (updated)");
    assert_eq!(cache.cached(&exe), None);
    assert_eq!(cache.cached(&fixture.path().join("missing.exe")), None);
}

/// The daemon's vendor lists name the file with its extension (`claude.exe`, `gemini.cmd`
/// before `gemini.exe`, 04 §2). Such a name is matched as-is, in the listed order; appending
/// another extension (`claude.exe.exe`) made every vendor agent "not installed" (VT-16 finding).
#[test]
fn names_with_an_extension_match_exactly_and_keep_their_listed_order() {
    let fixture = temp_root("named-ext");
    let dir = fixture.path().join("bin");
    let env = env_with_path(vec![dir.clone()]);
    touch(&dir.join("claude.exe"), "MZ");
    let claude = found(detect("claude", &["claude.exe"], None, &env));
    assert!(claude.path.ends_with("claude.exe"));
    assert_eq!(claude.kind, AgentKind::Exe);

    touch(&dir.join("gemini.exe"), "MZ");
    touch(&dir.join("gemini.cmd"), NPM_NODE_SHIM);
    assert!(
        found(detect("gemini", &["gemini.cmd", "gemini.exe"], None, &env))
            .path
            .ends_with("gemini.cmd")
    );
    touch(&dir.join("codex.cmd"), NPM_NODE_SHIM);
    assert!(
        found(detect("codex", &["codex.exe", "codex.cmd"], None, &env))
            .path
            .ends_with("codex.cmd")
    );
    // An extension outside .exe/.cmd/.bat/.com is never launched, even when named.
    touch(&dir.join("agy.ps1"), "Write-Output 1");
    assert_eq!(
        detect("agy", &["agy.ps1"], None, &env),
        DetectOutcome::NotInstalled
    );
    // The well-known agy folder works with the daemon's `agy.exe` name too.
    let profile = fixture.path().join("home");
    touch(&profile.join(".gemini").join("bin").join("agy.exe"), "MZ");
    let env = SearchEnv {
        path_dirs: vec![dir],
        user_profile: Some(profile),
        ..SearchEnv::default()
    };
    let agy = found(detect("agy", &["agy.exe"], None, &env));
    assert!(agy.path.ends_with("agy.exe"));
    assert!(agy.managed_by_ide);
}
