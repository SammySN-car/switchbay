//! VT-15: vendor-terms static rules (`12 §7.1`, NFR-021 … NFR-023, NFR-026).
//!
//! Run with `cargo test -p sb-daemon policy`. The companion grep lint is
//! `scripts/policy-lint.ps1`. Everything here is synthetic or reads Switchbay's own sources.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use sb_protocol::AgentId;

use crate::footprint::denied;
use crate::session::env::{AdapterEnv, EnvRequest, ProfileEnv, TerminalTheme, build_session_env};

/// `12 §7.1` rule 2: the never-open list.
const NEVER_OPEN: &[&str] = &[
    ".credentials.json",
    "auth.json",
    "oauth_creds.json",
    "google_accounts.json",
    "gemini-credentials.json",
    "jetski-standalone-oauth-token",
];

/// Production files that may name a credential store, and why. Every other mention in
/// shipped code is a violation.
const NAME_ALLOWED: &[(&str, &str)] = &[
    // The footprint/inventory denylist itself (`fn denied`).
    ("crates/sb-daemon/src/footprint.rs", "denylist"),
    // SC-C12 / SC-G06 existence checks (`Path::is_file`, never opened).
    ("crates/sb-daemon/src/profiles.rs", "exists"),
    ("crates/sb-daemon/src/session/gemini.rs", "exists"),
];

/// Variables an adapter may add (`12 §7.1` rule 1: documented variables only).
const ADAPTER_SET_ALLOWED: &[&str] = &["GEMINI_CLI_SYSTEM_DEFAULTS_PATH", "AGY_CLI_OSC7501"];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root")
}

fn source_files(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | "node_modules" | "gen" | "dist") {
                source_files(&path, exts, out);
            }
        } else if path
            .extension()
            .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
        {
            out.push(path);
        }
    }
}

/// Shipped Rust sources: every crate's `src` except the test kit, plus the UI's Rust side.
fn shipped_rust_sources() -> Vec<PathBuf> {
    let root = repo_root();
    let mut files = Vec::new();
    for entry in fs::read_dir(root.join("crates"))
        .expect("crates dir")
        .flatten()
    {
        if entry.file_name() != "sb-testkit" {
            source_files(&entry.path().join("src"), &["rs"], &mut files);
        }
    }
    source_files(
        &root.join("app").join("native").join("src"),
        &["rs"],
        &mut files,
    );
    files
}

fn rel(path: &Path) -> String {
    path.strip_prefix(repo_root())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// True for unit-test files (`*_tests.rs`, `tests.rs`, `tests/` modules).
fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name == "tests.rs" || name.ends_with("_tests.rs") || rel.contains("/tests/")
}

/// Index of the first line of the trailing `#[cfg(test)]` module, if any.
fn test_region_start(lines: &[&str]) -> usize {
    lines
        .iter()
        .position(|l| l.trim() == "#[cfg(test)]")
        .unwrap_or(lines.len())
}

#[test]
fn policy_credential_store_names_appear_only_in_denylist_and_existence_checks() {
    let mut violations = Vec::new();
    let mut allowed_hits = BTreeSet::new();
    for path in shipped_rust_sources() {
        let rel = rel(&path);
        if is_test_file(&rel) {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read source");
        let lines: Vec<&str> = text.lines().collect();
        let tests_at = test_region_start(&lines);
        let denied_fn = lines
            .iter()
            .position(|l| l.contains("fn denied("))
            .map(|start| {
                let end = lines[start..]
                    .iter()
                    .position(|l| *l == "}")
                    .map_or(lines.len(), |n| start + n);
                start..end
            });
        for (index, line) in lines.iter().enumerate().take(tests_at) {
            let Some(name) = NEVER_OPEN.iter().find(|n| {
                line.contains(&format!("\"{n}\"")) || line.contains(&format!("\"{n}\\\""))
            }) else {
                continue;
            };
            let allowed = NAME_ALLOWED.iter().find(|(file, _)| *file == rel);
            let ok = match allowed {
                Some((_, "denylist")) => denied_fn.as_ref().is_some_and(|r| r.contains(&index)),
                Some((_, "exists")) => {
                    let stmt: String = lines[index..(index + 4).min(lines.len())].join(" ");
                    stmt.contains(".is_file()")
                        && !["read", "open(", "File::", "copy", "hash"]
                            .iter()
                            .any(|bad| stmt.contains(bad))
                }
                _ => false,
            };
            if ok {
                allowed_hits.insert(rel.clone());
            } else {
                violations.push(format!("{rel}:{}: {name}", index + 1));
            }
        }
    }
    assert_eq!(
        allowed_hits.len(),
        NAME_ALLOWED.len(),
        "the scan must see every allowlisted file: {allowed_hits:?}"
    );
    assert!(
        violations.is_empty(),
        "credential store names outside the denylist / existence checks:\n{}",
        violations.join("\n")
    );
}

#[test]
fn policy_denylist_covers_every_never_open_name() {
    for name in NEVER_OPEN {
        assert!(denied(name, false), "{name} must be denied");
        assert!(
            denied(&name.to_ascii_uppercase(), false),
            "{name} (any case)"
        );
    }
}

fn base() -> BTreeMap<OsString, OsString> {
    [
        ("Path", r"C:\Windows\system32"),
        ("USERPROFILE", r"C:\Users\tester"),
        ("ANTHROPIC_API_KEY", "synthetic"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "synthetic"),
        ("OPENAI_API_KEY", "synthetic"),
        ("CODEX_API_KEY", "synthetic"),
        ("GEMINI_API_KEY", "synthetic"),
        ("GOOGLE_API_KEY", "synthetic"),
    ]
    .iter()
    .map(|(k, v)| (OsString::from(k), OsString::from(v)))
    .collect()
}

fn changed_names(agent: AgentId, default_profile: bool) -> BTreeSet<String> {
    let profile = if default_profile {
        ProfileEnv::default_profile()
    } else {
        ProfileEnv {
            profile_id: "prf_01POLICY".into(),
            claude_config_dir: Some(PathBuf::from(r"C:\p\claude")),
            codex_home: Some(PathBuf::from(r"C:\p\codex")),
            gemini_cli_home: Some(PathBuf::from(r"C:\p\gemini")),
            agy_adc_file: None,
            gemini_share_trust: true,
            env: BTreeMap::new(),
            keep_env: Vec::new(),
        }
    };
    let base = base();
    let env = build_session_env(
        base.clone(),
        &EnvRequest {
            agent,
            version: "0.0.0",
            session_id: "ses_policy",
            run_id: "run_policy",
            hook_cfg: Path::new(r"C:\data\hook.json"),
            theme: TerminalTheme::Dark,
            keep_node_options: false,
            profile: &profile,
            adapter: &AdapterEnv::default(),
            user_env: &BTreeMap::new(),
        },
    )
    .expect("build env");
    let block = env.into_block();
    block
        .iter()
        .filter(|(k, v)| base.get(*k) != Some(*v))
        .map(|(k, _)| k.to_string_lossy().to_ascii_uppercase())
        .collect()
}

#[test]
fn policy_profiles_set_only_documented_config_location_variables() {
    let common = [
        "TERM",
        "COLORTERM",
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
        "COLORFGBG",
        "SWITCHBAY_SESSION_ID",
        "SWITCHBAY_RUN_ID",
        "SWITCHBAY_AGENT",
        "SWITCHBAY_HOOK_CFG",
    ];
    for (agent, documented) in [
        (AgentId::Claude, &["CLAUDE_CONFIG_DIR"][..]),
        (AgentId::Codex, &["CODEX_HOME"][..]),
        (
            AgentId::Gemini,
            &[
                "GEMINI_CLI_HOME",
                "GEMINI_FORCE_FILE_STORAGE",
                "GEMINI_CLI_TRUSTED_FOLDERS_PATH",
            ][..],
        ),
        (AgentId::Agy, &[][..]),
        (AgentId::Generic, &[][..]),
    ] {
        let expected: BTreeSet<String> = common
            .iter()
            .chain(documented)
            .map(|s| (*s).to_string())
            .collect();
        assert_eq!(
            changed_names(agent, false),
            expected,
            "{agent:?} work profile"
        );
        let default: BTreeSet<String> = common.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(
            changed_names(agent, true),
            default,
            "{agent:?} default profile"
        );
    }
}

#[test]
fn policy_adapters_add_only_documented_variables() {
    let mut seen = Vec::new();
    for path in shipped_rust_sources() {
        if is_test_file(&rel(&path)) {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read source");
        let compact: String = text.split_whitespace().collect();
        for (i, _) in compact.match_indices("adapter.set.push((") {
            let rest = &compact[i + "adapter.set.push((".len()..];
            let name = rest
                .strip_prefix('"')
                .and_then(|r| r.split_once('"'))
                .map_or_else(
                    || format!("<non-literal in {}>", rel(&path)),
                    |(n, _)| n.to_string(),
                );
            seen.push(name);
        }
    }
    assert!(!seen.is_empty(), "the scan must find the adapter variables");
    for name in &seen {
        assert!(
            ADAPTER_SET_ALLOWED.contains(&name.as_str()),
            "undocumented adapter variable {name}"
        );
        assert!(
            !sb_config::is_credential_var(name),
            "{name} is a credential variable"
        );
    }
}

#[test]
fn policy_forbidden_argument_list_is_complete() {
    // `05 §1` shared list (exact or `=`-prefixed).
    for arg in [
        "--dangerously-skip-permissions",
        "--allow-dangerously-skip-permissions",
        "--dangerously-bypass-approvals-and-sandbox",
        "--dangerously-bypass-hook-trust",
        "--approve-for-me",
        "-y",
        "--yolo",
        "--bare",
        "--safe-mode",
        "--acp",
        "--experimental-acp",
        "--full-auto",
        "--auto",
        "--yolo=true",
    ] {
        assert!(sb_config::is_forbidden_arg(arg), "{arg}");
    }
    let pairs: &[&[&str]] = &[
        &["--permission-mode", "bypassPermissions"],
        &["--permission-mode=bypassPermissions"],
        &["--permission-mode", "auto"],
        &["--permission-mode", "dontAsk"],
        &["-a", "never"],
        &["--ask-for-approval", "never"],
        &["--ask-for-approval=never"],
        &["--approval-mode", "yolo"],
        &["--approval-mode", "auto_edit"],
        &["--dangerously-skip-permissions"],
        &["--yolo"],
    ];
    let generic = sb_config::GenericPreset {
        id: "policy".into(),
        display_name: "Policy".into(),
        command: "policy".into(),
        args: Vec::new(),
        resume_args: Vec::new(),
        initial_prompt_args: Vec::new(),
        env: BTreeMap::new(),
        prompt_patterns: Vec::new(),
        enabled: true,
    };
    for pair in pairs {
        let extra: Vec<String> = pair.iter().map(|s| (*s).to_string()).collect();
        assert!(
            sb_adapters::claude::validate_extra(&extra).is_err(),
            "claude {pair:?}"
        );
        assert!(
            sb_adapters::codex::validate_extra(&extra).is_err(),
            "codex {pair:?}"
        );
        assert!(
            sb_adapters::gemini::validate_extra(&extra).is_err(),
            "gemini {pair:?}"
        );
        assert!(
            sb_adapters::agy::validate_extra(&extra).is_err(),
            "agy {pair:?}"
        );
        assert!(
            sb_adapters::generic::expand_launch_args(&generic, None, &extra).is_err(),
            "generic {pair:?}"
        );
    }
}

#[test]
fn policy_ui_login_wording_and_readme_disclaimer() {
    let root = repo_root();
    // NFR-023: "Open <CLI> to sign in", never "Sign in with <vendor>".
    let mut ui = Vec::new();
    source_files(
        &root.join("app").join("native").join("src"),
        &["rs"],
        &mut ui,
    );
    let mut has_open_label = false;
    for path in &ui {
        let text = fs::read_to_string(path).expect("read UI source");
        let lower = text.to_ascii_lowercase();
        assert!(
            !lower.contains("sign in with") && !lower.contains("log in with"),
            "{}: vendor sign-in wording",
            rel(path)
        );
        has_open_label |= text.contains("to sign in");
    }
    assert!(
        has_open_label,
        "the \"Open <CLI> to sign in\" label must exist"
    );

    // `12 §7.2`: the README carries the disclaimer word for word.
    let spec = fs::read_to_string(root.join("docs").join("12-security-privacy.md")).expect("spec");
    let quote = spec
        .split("### 7.2 README disclaimer (exact wording)")
        .nth(1)
        .and_then(|s| s.lines().find(|l| l.starts_with("> **Not affiliated")))
        .expect("disclaimer in spec");
    let readme = fs::read_to_string(root.join("README.md")).expect("README");
    assert!(
        readme.contains(quote),
        "README must contain the 12 §7.2 disclaimer verbatim"
    );
}
