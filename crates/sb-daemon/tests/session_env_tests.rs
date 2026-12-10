//! C-06: session environment construction (`04 §4` steps 1–10, `11 §4`, `05 §4.3`,
//! `12 §7.1` rule 3). All values are synthetic; no real credential is read.

#![allow(missing_docs)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sb_daemon::logging::{AllowlistJsonLayer, SizeRollingWriter};
use sb_daemon::session::env::{
    AdapterEnv, CREDENTIAL_IN_ENV_MAP_REASON, EnvError, EnvRequest, ProfileEnv, SessionEnv,
    TerminalTheme, build_session_env, log_launch_env, user_base_environment,
};
use sb_protocol::AgentId;
use sb_store::{Store, WriteOp};
use tracing_subscriber::layer::SubscriberExt;

/// Synthetic value placed in a kept credential variable; it must never reach disk.
const KEPT_SECRET: &str = "sbSyntheticKeptValue-9f2c71d04e";
const STRIPPED_SECRET: &str = "sbSyntheticStrippedValue-3a81be55";

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-env-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn base(pairs: &[(&str, &str)]) -> BTreeMap<OsString, OsString> {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

fn common_base() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Path", r"C:\Windows\system32;C:\tools"),
        ("USERPROFILE", r"C:\Users\tester"),
        ("ANTHROPIC_API_KEY", KEPT_SECRET),
        ("ANTHROPIC_AUTH_TOKEN", STRIPPED_SECRET),
        ("CLAUDE_CODE_OAUTH_TOKEN", STRIPPED_SECRET),
        ("ANTHROPIC_BASE_URL", "https://example.invalid"),
        ("CLAUDE_CODE_USE_BEDROCK", "1"),
        ("GEMINI_API_KEY", STRIPPED_SECRET),
        ("GOOGLE_API_KEY", STRIPPED_SECRET),
        ("GOOGLE_CLOUD_PROJECT", "proj-synthetic"),
        ("GOOGLE_GENAI_USE_VERTEXAI", "true"),
        ("GEMINI_FORCE_ENCRYPTED_FILE_STORAGE", "true"),
        ("OPENAI_API_KEY", STRIPPED_SECRET),
    ]
}

struct Req {
    agent: AgentId,
    profile: ProfileEnv,
    adapter: AdapterEnv,
    user_env: BTreeMap<String, String>,
    theme: TerminalTheme,
    keep_node_options: bool,
}

impl Req {
    fn new(agent: AgentId, profile: ProfileEnv) -> Self {
        Self {
            agent,
            profile,
            adapter: AdapterEnv::default(),
            user_env: BTreeMap::new(),
            theme: TerminalTheme::Dark,
            keep_node_options: false,
        }
    }

    fn build(&self, base: BTreeMap<OsString, OsString>) -> Result<SessionEnv, EnvError> {
        build_session_env(
            base,
            &EnvRequest {
                agent: self.agent,
                version: "0.1.0",
                session_id: "ses_c06",
                run_id: "run_c06",
                hook_cfg: Path::new(r"C:\data\sessions\ses_c06\hook.json"),
                theme: self.theme,
                keep_node_options: self.keep_node_options,
                profile: &self.profile,
                adapter: &self.adapter,
                user_env: &self.user_env,
            },
        )
    }
}

fn work_profile(keep_env: &[&str]) -> ProfileEnv {
    ProfileEnv {
        profile_id: "prf_01WORK".into(),
        claude_config_dir: Some(PathBuf::from(r"C:\Users\tester\.claude-work")),
        codex_home: Some(PathBuf::from(r"C:\Users\tester\.codex-work")),
        gemini_cli_home: Some(PathBuf::from(r"C:\Users\tester\gemini-work")),
        gemini_share_trust: true,
        env: BTreeMap::from([("WORK_REGION".to_string(), "eu".to_string())]),
        keep_env: keep_env.iter().map(|s| (*s).to_string()).collect(),
    }
}

fn get(env: &SessionEnv, name: &str) -> Option<String> {
    env.get(name).map(|v| v.to_string_lossy().into_owned())
}

#[test]
fn c06_non_default_profile_strips_credentials_unless_named_in_keep_env() {
    // Claude: names compare case-insensitively; only Claude's own variables are stripped.
    let env = Req::new(AgentId::Claude, work_profile(&["anthropic_api_key"]))
        .build(base(&common_base()))
        .expect("build");
    assert_eq!(get(&env, "ANTHROPIC_API_KEY").as_deref(), Some(KEPT_SECRET));
    for name in [
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_USE_BEDROCK",
    ] {
        assert_eq!(get(&env, name), None, "{name} must be stripped");
    }
    assert_eq!(
        env.stripped,
        [
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "ANTHROPIC_BASE_URL"
        ]
    );
    assert_eq!(env.kept, ["ANTHROPIC_API_KEY"]);
    assert_eq!(
        get(&env, "GEMINI_API_KEY").as_deref(),
        Some(STRIPPED_SECRET)
    );
    assert_eq!(
        get(&env, "CLAUDE_CONFIG_DIR").as_deref(),
        Some(r"C:\Users\tester\.claude-work")
    );
    assert_eq!(get(&env, "WORK_REGION").as_deref(), Some("eu"));
    assert_eq!(get(&env, "CODEX_HOME"), None);

    // Without keep_env everything is stripped.
    let env = Req::new(AgentId::Claude, work_profile(&[]))
        .build(base(&common_base()))
        .expect("build");
    assert_eq!(get(&env, "ANTHROPIC_API_KEY"), None);
    assert_eq!(env.kept, Vec::<String>::new());

    // Gemini: auth variables stripped (GOOGLE_CLOUD_PROJECT kept by name), profile variables set.
    let env = Req::new(AgentId::Gemini, work_profile(&["GOOGLE_CLOUD_PROJECT"]))
        .build(base(&common_base()))
        .expect("build");
    for name in [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_GENAI_USE_VERTEXAI",
    ] {
        assert_eq!(get(&env, name), None, "{name} must be stripped");
    }
    assert_eq!(
        get(&env, "GOOGLE_CLOUD_PROJECT").as_deref(),
        Some("proj-synthetic")
    );
    assert_eq!(env.kept, ["GOOGLE_CLOUD_PROJECT"]);
    assert_eq!(get(&env, "ANTHROPIC_API_KEY").as_deref(), Some(KEPT_SECRET));
    assert_eq!(
        get(&env, "GEMINI_CLI_HOME").as_deref(),
        Some(r"C:\Users\tester\gemini-work")
    );
    assert_eq!(
        get(&env, "GEMINI_FORCE_FILE_STORAGE").as_deref(),
        Some("true")
    );
    assert_eq!(get(&env, "GEMINI_FORCE_ENCRYPTED_FILE_STORAGE"), None);
    assert_eq!(
        get(&env, "GEMINI_CLI_TRUSTED_FOLDERS_PATH").as_deref(),
        Some(r"C:\Users\tester\.gemini\trustedFolders.json")
    );
    let mut no_share = work_profile(&[]);
    no_share.gemini_share_trust = false;
    let env = Req::new(AgentId::Gemini, no_share)
        .build(base(&common_base()))
        .expect("build");
    assert_eq!(get(&env, "GEMINI_CLI_TRUSTED_FOLDERS_PATH"), None);

    // Codex: CODEX_HOME only.
    let env = Req::new(AgentId::Codex, work_profile(&[]))
        .build(base(&common_base()))
        .expect("build");
    assert_eq!(
        get(&env, "CODEX_HOME").as_deref(),
        Some(r"C:\Users\tester\.codex-work")
    );
    assert_eq!(get(&env, "CLAUDE_CONFIG_DIR"), None);
}

#[test]
fn c06_default_profile_passes_environment_through_untouched() {
    let mut pairs = common_base();
    pairs.push(("CLAUDE_CONFIG_DIR", r"C:\Users\tester\.claude-own"));
    pairs.push(("HOME", r"C:\Users\tester"));
    pairs.push(("SOME_USER_VAR", "keep me"));
    for agent in [
        AgentId::Claude,
        AgentId::Codex,
        AgentId::Gemini,
        AgentId::Agy,
        AgentId::Generic,
    ] {
        let env = Req::new(agent, ProfileEnv::default_profile())
            .build(base(&pairs))
            .expect("build");
        for (k, v) in &pairs {
            assert_eq!(get(&env, k).as_deref(), Some(*v), "{agent:?}: {k} changed");
        }
        assert!(env.stripped.is_empty() && env.kept.is_empty());
        for added in [
            "GEMINI_FORCE_FILE_STORAGE",
            "GEMINI_CLI_TRUSTED_FOLDERS_PATH",
            "GEMINI_CLI_HOME",
            "CODEX_HOME",
            "WT_SESSION",
        ] {
            assert_eq!(get(&env, added), None, "{agent:?}: {added} set");
        }
        // Only steps 4 and 5 add names; nothing else is added or removed.
        let extra: Vec<String> = env
            .names()
            .into_iter()
            .filter(|n| !pairs.iter().any(|(k, _)| k.eq_ignore_ascii_case(n)))
            .collect();
        assert_eq!(
            extra,
            [
                "COLORFGBG",
                "COLORTERM",
                "SWITCHBAY_AGENT",
                "SWITCHBAY_HOOK_CFG",
                "SWITCHBAY_RUN_ID",
                "SWITCHBAY_SESSION_ID",
                "TERM",
                "TERM_PROGRAM",
                "TERM_PROGRAM_VERSION"
            ]
        );
    }
}

#[test]
fn c06_forbidden_env_keys_are_rejected() {
    for key in [
        "ANTHROPIC_API_KEY",
        "GEMINI_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "anthropic_base_url",
        "MY_SERVICE_API_KEY",
        "VENDOR_OAUTH_TOKEN",
    ] {
        let mut profile = work_profile(&[]);
        profile
            .env
            .insert(key.to_string(), "sbSyntheticEnvMapValue".to_string());
        let err = Req::new(AgentId::Claude, profile)
            .build(base(&common_base()))
            .expect_err("credential var in env map");
        assert_eq!(err.rpc_code(), -32060);
        assert_eq!(
            err,
            EnvError::ConfigInvalid {
                key: key.to_string(),
                reason: CREDENTIAL_IN_ENV_MAP_REASON.to_string()
            }
        );
        assert_eq!(
            CREDENTIAL_IN_ENV_MAP_REASON,
            "credential vars cannot be stored; add the name to keep_env"
        );
        assert!(!err.to_string().contains("sbSyntheticEnvMapValue"));
    }
    for key in [
        "CLAUDE_CONFIG_DIR",
        "SWITCHBAY_SESSION_ID",
        "gemini_cli_home",
    ] {
        let mut profile = work_profile(&[]);
        profile.env.insert(key.to_string(), "x".to_string());
        let err = Req::new(AgentId::Claude, profile)
            .build(base(&common_base()))
            .expect_err("reserved var in profile env map");
        assert!(matches!(err, EnvError::ConfigInvalid { key: ref k, .. } if k == key));
    }
    for key in [
        "SWITCHBAY_HOOK_CFG",
        "GEMINI_CLI_SYSTEM_DEFAULTS_PATH",
        "CODEX_HOME",
    ] {
        let mut req = Req::new(AgentId::Gemini, ProfileEnv::default_profile());
        req.user_env.insert(key.to_string(), "x".to_string());
        let err = req
            .build(base(&common_base()))
            .expect_err("reserved var in agents.<id>.env");
        assert_eq!(err.rpc_code(), -32060);
        assert!(
            matches!(err, EnvError::ConfigInvalid { key: ref k, .. } if k == &format!("agents.gemini.env.{key}"))
        );
    }
    // A default-profile env map is validated too.
    let mut profile = ProfileEnv::default_profile();
    profile
        .env
        .insert("ANTHROPIC_AUTH_TOKEN".into(), "x".into());
    assert!(Req::new(AgentId::Claude, profile).build(base(&[])).is_err());
}

#[test]
fn c06_steps_2_4_5_7_8_9_10() {
    let pairs = [
        ("ELECTRON_RUN_AS_NODE", "1"),
        ("NODE_OPTIONS", "--require x"),
        ("SWITCHBAY_SESSION_ID", "ses_stale"),
        ("switchbay_leaked", "1"),
        ("TERM", "dumb"),
        ("TERM_PROGRAM", "vscode"),
        ("ZELLIJ", "0"),
        ("Zellij_Session_Name", "z"),
        ("TMUX", "/tmp/x"),
        ("https_proxy", "http://proxy:8080"),
        ("no_proxy", "localhost"),
        ("Path", r"C:\x"),
    ];
    let mut req = Req::new(AgentId::Codex, ProfileEnv::default_profile());
    req.adapter = AdapterEnv {
        set: vec![("CODEX_EXTRA".into(), "1".into())],
        remove: vec![
            "TMUX".into(),
            "TERM_PROGRAM".into(),
            "WT_SESSION".into(),
            "ZELLIJ*".into(),
        ],
    };
    req.user_env
        .insert("CLAUDE_CODE_DISABLE_TERMINAL_TITLE".into(), "1".into());
    let env = req.build(base(&pairs)).expect("build");

    // Step 2.
    assert_eq!(get(&env, "ELECTRON_RUN_AS_NODE"), None);
    assert_eq!(get(&env, "NODE_OPTIONS"), None);
    assert_eq!(get(&env, "SWITCHBAY_LEAKED"), None);
    // Step 3: HOME is not synthesised.
    assert_eq!(get(&env, "HOME"), None);
    // Steps 4/5 (TERM overwritten; TERM_PROGRAM removed again by the Codex adapter in step 7).
    assert_eq!(get(&env, "TERM").as_deref(), Some("xterm-256color"));
    assert_eq!(get(&env, "COLORTERM").as_deref(), Some("truecolor"));
    assert_eq!(get(&env, "TERM_PROGRAM"), None);
    assert_eq!(get(&env, "TERM_PROGRAM_VERSION").as_deref(), Some("0.1.0"));
    assert_eq!(get(&env, "COLORFGBG").as_deref(), Some("15;0"));
    assert_eq!(get(&env, "WT_SESSION"), None);
    assert_eq!(
        get(&env, "SWITCHBAY_SESSION_ID").as_deref(),
        Some("ses_c06")
    );
    assert_eq!(get(&env, "SWITCHBAY_RUN_ID").as_deref(), Some("run_c06"));
    assert_eq!(get(&env, "SWITCHBAY_AGENT").as_deref(), Some("codex"));
    assert_eq!(
        get(&env, "SWITCHBAY_HOOK_CFG").as_deref(),
        Some(r"C:\data\sessions\ses_c06\hook.json")
    );
    for name in env.names() {
        if name.starts_with("SWITCHBAY_") {
            for banned in [
                "TOKEN",
                "SECRET",
                "KEY",
                "AUTH",
                "PASSWORD",
                "CREDENTIAL",
                "CERT",
                "PRIVATE",
            ] {
                assert!(!name.contains(banned), "{name} contains {banned}");
            }
        }
    }
    // Step 7.
    assert_eq!(get(&env, "TMUX"), None);
    assert_eq!(get(&env, "ZELLIJ"), None);
    assert_eq!(get(&env, "ZELLIJ_SESSION_NAME"), None);
    assert_eq!(get(&env, "CODEX_EXTRA").as_deref(), Some("1"));
    // Step 8: NO_PROXY and no_proxy are one variable on Windows; original spelling kept.
    assert_eq!(
        get(&env, "NO_PROXY").as_deref(),
        Some("localhost,127.0.0.1")
    );
    assert!(env.names().contains(&"no_proxy".to_string()));
    // Step 9.
    assert_eq!(
        get(&env, "CLAUDE_CODE_DISABLE_TERMINAL_TITLE").as_deref(),
        Some("1")
    );
    assert_eq!(env.warnings.len(), 1);
    // Step 10: names sorted case-insensitively.
    let names = env.names();
    let mut sorted = names.clone();
    sorted.sort_by_key(|n| n.to_uppercase());
    assert_eq!(names, sorted);
    assert_eq!(env.clone().into_block().len(), names.len());
}

#[test]
fn c06_keep_node_options_light_theme_home_and_proxy_variants() {
    let mut req = Req::new(AgentId::Claude, ProfileEnv::default_profile());
    req.keep_node_options = true;
    req.theme = TerminalTheme::Light;
    let env = req
        .build(base(&[
            ("NODE_OPTIONS", "--max-old-space-size=4096"),
            ("HOME", r"C:\h"),
            ("ALL_PROXY", "socks5://p:1080"),
        ]))
        .expect("build");
    assert_eq!(
        get(&env, "NODE_OPTIONS").as_deref(),
        Some("--max-old-space-size=4096")
    );
    assert_eq!(get(&env, "COLORFGBG").as_deref(), Some("0;15"));
    assert_eq!(get(&env, "HOME").as_deref(), Some(r"C:\h"));
    assert_eq!(get(&env, "NO_PROXY").as_deref(), Some("127.0.0.1"));

    let req = Req::new(AgentId::Claude, ProfileEnv::default_profile());
    let env = req.build(base(&[("HTTP_PROXY", "")])).expect("empty proxy");
    assert_eq!(
        get(&env, "NO_PROXY"),
        None,
        "no proxy set → NO_PROXY untouched"
    );
    let env = req
        .build(base(&[
            ("HTTP_PROXY", "http://p"),
            ("NO_PROXY", "a, 127.0.0.1"),
        ]))
        .expect("already present");
    assert_eq!(get(&env, "NO_PROXY").as_deref(), Some("a, 127.0.0.1"));
}

/// `12 §7.1` rule 3: `keep_env` stores names only; the kept (and stripped) values never reach
/// the database or the log files.
#[tokio::test(flavor = "multi_thread")]
async fn c06_keep_env_values_never_written_to_db_or_logs() {
    let dir = temp_dir("nostore");
    let db_path = dir.join("switchbay.db");
    let log_dir = dir.join("logs");
    let profile = work_profile(&["ANTHROPIC_API_KEY"]);

    let store = Store::open(&db_path).expect("open store");
    store
        .writer()
        .send(WriteOp::UpsertProfile {
            profile_id: profile.profile_id.clone(),
            name: "Work".into(),
            color: "#336699".into(),
            claude_config_dir: profile
                .claude_config_dir
                .as_ref()
                .map(|p| p.display().to_string()),
            codex_home: None,
            gemini_cli_home: None,
            gemini_share_trust: true,
            env_json: serde_json::to_string(&profile.env).expect("json"),
            keep_env_json: serde_json::to_string(&profile.keep_env).expect("json"),
            created_at: 1,
            updated_at: 1,
        })
        .await
        .expect("upsert profile");

    let env = Req::new(AgentId::Claude, profile.clone())
        .build(base(&common_base()))
        .expect("build");
    assert_eq!(get(&env, "ANTHROPIC_API_KEY").as_deref(), Some(KEPT_SECRET));

    // Logging through the production allowlist layer into a real rolling log file.
    let writer = SizeRollingWriter::open(&log_dir, "switchbayd.log", 1 << 20, 3).expect("log");
    let subscriber = tracing_subscriber::registry().with(AllowlistJsonLayer::new(writer));
    tracing::subscriber::with_default(subscriber, || {
        log_launch_env("ses_c06", "run_c06", &env);
        for w in &env.warnings {
            tracing::warn!(event = "launch_env_warning", msg = %w);
        }
    });

    let launch_options = serde_json::json!({
        "launchMode": "direct",
        "env": env.launch_record(),
    });
    store
        .writer()
        .send(WriteOp::UpsertSession {
            session_id: "ses_c06".into(),
            name: "env test".into(),
            agent: "claude".into(),
            preset_id: None,
            profile_id: profile.profile_id.clone(),
            cwd: r"C:\repo".into(),
            repo_root: None,
            worktree_path: None,
            worktree_name: None,
            worktree_created_by_agent: false,
            agent_session_id: None,
            launch_options_json: launch_options.to_string(),
            state: "starting".into(),
            state_json: "{}".into(),
            live: true,
            created_at: 1,
            updated_at: 1,
            last_activity_at: None,
        })
        .await
        .expect("upsert session");
    store.writer().flush().await.expect("flush");

    {
        let conn = store.read_conn().expect("read conn");
        let keep: String = conn
            .query_row(
                "SELECT keep_env_json FROM profiles WHERE profile_id = ?1",
                [&profile.profile_id],
                |r| r.get(0),
            )
            .expect("profile row");
        assert_eq!(keep, r#"["ANTHROPIC_API_KEY"]"#, "names only");
        let opts: String = conn
            .query_row(
                "SELECT launch_options FROM sessions WHERE session_id = 'ses_c06'",
                [],
                |r| r.get(0),
            )
            .expect("session row");
        assert!(opts.contains("ANTHROPIC_API_KEY"));
        assert!(!opts.contains(KEPT_SECRET));
    }
    store.writer().shutdown().await.expect("shutdown");
    drop(store);

    let log_text = std::fs::read_to_string(log_dir.join("switchbayd.log")).expect("log file");
    assert!(
        log_text.contains("ANTHROPIC_AUTH_TOKEN"),
        "names are logged: {log_text}"
    );

    assert_no_secret_on_disk(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_no_secret_on_disk(dir: &Path) {
    // Scan every file the store and logger produced (db, WAL, SHM, logs) in UTF-8 and UTF-16LE.
    let mut scanned = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).expect("read_dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).expect("read");
            scanned += 1;
            for secret in [KEPT_SECRET, STRIPPED_SECRET] {
                let utf16: Vec<u8> = secret.encode_utf16().flat_map(u16::to_le_bytes).collect();
                assert!(
                    !contains(&bytes, secret.as_bytes()) && !contains(&bytes, &utf16),
                    "credential value found in {}",
                    path.display()
                );
            }
        }
    }
    assert!(scanned >= 2, "db and log scanned ({scanned})");
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn c06_step_1_user_environment_block_is_usable() {
    // Names only: values of the real environment are never printed or asserted.
    let block = user_base_environment().expect("CreateEnvironmentBlock");
    let has = |n: &str| {
        block
            .keys()
            .any(|k| k.to_string_lossy().eq_ignore_ascii_case(n))
    };
    assert!(has("USERPROFILE") && has("Path") && has("SystemRoot"));
    assert!(block.keys().all(|k| !k.to_string_lossy().starts_with('=')));
}
