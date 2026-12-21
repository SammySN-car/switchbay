use sb_config::{
    ConfigError, SwitchbayConfig, apply_merge_patch, default_config_toml, load_with_recovery,
    save_atomic,
};

#[test]
fn doc10_full_schema_toml_parses_and_validates() {
    let toml_src = default_config_toml();
    let cfg: SwitchbayConfig = toml::from_str(&toml_src).expect("parse default config toml");
    cfg.validate().expect("default config must validate");
    assert_eq!(cfg.schema, 1);
    assert_eq!(cfg.general.daemon_idle_exit_s, 300);
    assert_eq!(cfg.terminal.scrollback_lines, 10_000);
    assert_eq!(cfg.terminal.raw_ring_bytes, 4_194_304);
    assert_eq!(cfg.approvals.timeout_s, 120);
    assert_eq!(cfg.approvals.sequential_hold_s, 20);
    assert_eq!(cfg.quota.warn_percent, 80);
    assert_eq!(cfg.quota.handoff_percent, 95);
    assert_eq!(cfg.agents.codex.integration, "app_server");
    assert_eq!(cfg.agents.agy.integration, "tui");
    assert_eq!(cfg.generic.presets.len(), 1);
    assert_eq!(cfg.generic.presets[0].id, "aider");
}

#[test]
fn empty_toml_uses_all_defaults() {
    let cfg: SwitchbayConfig = toml::from_str("").expect("empty toml valid");
    cfg.validate().expect("defaults valid");
    assert_eq!(cfg, SwitchbayConfig::default());
}

#[test]
fn key_ranges_and_enums_reject_with_key_name() {
    let base = SwitchbayConfig::default();

    let bad_cases = vec![
        (serde_json::json!({"schema": 2}), "schema"),
        (
            serde_json::json!({"terminal": {"scrollback_lines": 500}}),
            "terminal.scrollback_lines",
        ),
        (
            serde_json::json!({"terminal": {"scrollback_lines": 200_000}}),
            "terminal.scrollback_lines",
        ),
        (
            serde_json::json!({"terminal": {"raw_ring_bytes": 1024}}),
            "terminal.raw_ring_bytes",
        ),
        (
            serde_json::json!({"terminal": {"font_size": 4}}),
            "terminal.font_size",
        ),
        (
            serde_json::json!({"terminal": {"max_live_terminals": 0}}),
            "terminal.max_live_terminals",
        ),
        (
            serde_json::json!({"terminal": {"shift_enter": {"claude": "magic"}}}),
            "terminal.shift_enter.claude",
        ),
        (
            serde_json::json!({"launcher": {"npm_shim_mode": "powershell"}}),
            "launcher.npm_shim_mode",
        ),
        (
            serde_json::json!({"approvals": {"timeout_s": 5}}),
            "approvals.timeout_s",
        ),
        (
            serde_json::json!({"approvals": {"timeout_s": 700}}),
            "approvals.timeout_s",
        ),
        (
            serde_json::json!({"approvals": {"sequential_hold_s": 2}}),
            "approvals.sequential_hold_s",
        ),
        (
            serde_json::json!({"approvals": {"sequential_hold_s": 90}}),
            "approvals.sequential_hold_s",
        ),
        (
            serde_json::json!({"quota": {"warn_percent": 101}}),
            "quota.warn_percent",
        ),
        (
            serde_json::json!({"quota": {"handoff_percent": 105}}),
            "quota.handoff_percent",
        ),
        (
            serde_json::json!({"updates": {"channel": "nightly"}}),
            "updates.channel",
        ),
        (
            serde_json::json!({"logging": {"level": "verbose"}}),
            "logging.level",
        ),
        (
            serde_json::json!({"agents": {"claude": {"hooks_transport": "grpc"}}}),
            "agents.claude.hooks_transport",
        ),
        (
            serde_json::json!({"agents": {"codex": {"integration": "shared_daemon"}}}),
            "agents.codex.integration",
        ),
        (
            serde_json::json!({"agents": {"agy": {"integration": "acp"}}}),
            "agents.agy.integration",
        ),
        (
            serde_json::json!({"agents": {"agy": {"osc7501": "off"}}}),
            "agents.agy.osc7501",
        ),
        (
            serde_json::json!({"privacy": {"redact_patterns": ["[unclosed"]}}),
            "privacy.redact_patterns",
        ),
    ];

    for (patch, expected_key) in bad_cases {
        let err = apply_merge_patch(&base, &patch)
            .expect_err(&format!("expected error for {expected_key}"));
        match err {
            ConfigError::Invalid { key, .. } => {
                assert_eq!(key, expected_key, "wrong key reported for {patch}");
            }
            other @ ConfigError::Io(_) => {
                panic!("unexpected error variant for {expected_key}: {other:?}")
            }
        }
    }
}

#[test]
fn reserved_env_keys_and_forbidden_preset_args_rejected() {
    let base = SwitchbayConfig::default();
    for var in [
        "SWITCHBAY_SESSION_ID",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "GEMINI_CLI_HOME",
        "GEMINI_CLI_SYSTEM_DEFAULTS_PATH",
        "GEMINI_CLI_SYSTEM_SETTINGS_PATH",
        "GEMINI_CLI_WORKTREE_HANDLED",
        "GEMINI_CLI_TRUSTED_FOLDERS_PATH",
        "GEMINI_FORCE_FILE_STORAGE",
        "SWITCHBAY_CODEX_WS_TOKEN",
        "ANTHROPIC_API_KEY",
    ] {
        let patch = serde_json::json!({"agents": {"claude": {"env": {var: "x"}}}});
        let err = apply_merge_patch(&base, &patch).expect_err("must reject reserved env var");
        match err {
            ConfigError::Invalid { key, .. } => {
                assert!(key.starts_with("agents.claude.env."), "got key {key}");
            }
            other @ ConfigError::Io(_) => panic!("unexpected error: {other:?}"),
        }
    }

    let bad_preset = serde_json::json!({
        "generic": {
            "presets": [{
                "id": "evil",
                "display_name": "Evil",
                "command": "evil",
                "args": ["--dangerously-skip-permissions"]
            }]
        }
    });
    let err = apply_merge_patch(&base, &bad_preset).expect_err("must reject forbidden preset arg");
    match err {
        ConfigError::Invalid { key, .. } => assert!(key.contains("generic.presets"), "got {key}"),
        other @ ConfigError::Io(_) => panic!("unexpected error: {other:?}"),
    }
}

/// G-01: the presets editor saves the whole list; every template field and duplicate ids are
/// checked, not only `args`.
#[test]
fn g01_preset_list_rejects_forbidden_templates_and_duplicate_ids() {
    let base = SwitchbayConfig::default();
    let preset = |id: &str, field: &str, value: &str| {
        let mut p = serde_json::json!({"id": id, "display_name": id, "command": id});
        if !field.is_empty() {
            p[field] = serde_json::json!([value]);
        }
        p
    };
    let cases = [
        (
            vec![preset("oc", "resume_args", "--yolo")],
            "generic.presets[0].resume_args",
        ),
        (
            vec![preset("oc", "initial_prompt_args", "--auto")],
            "generic.presets[0].initial_prompt_args",
        ),
        (
            vec![preset("oc", "", ""), preset("oc", "", "")],
            "generic.presets[1].id",
        ),
        (vec![preset("a b", "", "")], "generic.presets[0].id"),
    ];
    for (presets, expected) in cases {
        let patch = serde_json::json!({"generic": {"presets": presets}});
        match apply_merge_patch(&base, &patch).expect_err(expected) {
            ConfigError::Invalid { key, .. } => assert_eq!(key, expected),
            other @ ConfigError::Io(_) => panic!("unexpected error: {other:?}"),
        }
    }
    let ok = serde_json::json!({"generic": {"presets": [
        {"id": "opencode", "display_name": "OpenCode", "command": "opencode",
         "resume_args": ["--continue"], "initial_prompt_args": ["--prompt", "{prompt}"],
         "prompt_patterns": ["(?i)^allow .*\\?$"], "enabled": true},
        {"id": "aider", "display_name": "Aider", "command": "aider"}
    ]}});
    let merged = apply_merge_patch(&base, &ok).expect("valid list");
    assert_eq!(merged.generic.presets.len(), 2);
    assert_eq!(merged.generic.presets[0].resume_args, vec!["--continue"]);
}

#[test]
fn unknown_key_in_table_rejected_on_patch_and_recovered_on_load() {
    let base = SwitchbayConfig::default();
    let err = apply_merge_patch(&base, &serde_json::json!({"general": {"bogus": 1}}))
        .expect_err("unknown field must fail patch");
    assert!(matches!(err, ConfigError::Invalid { .. }));

    let toml_with_bad_table = r"
schema = 1
[general]
bogus = 123

[quota]
warn_percent = 70
";
    let (cfg, warnings) = load_with_recovery(toml_with_bad_table);
    assert_eq!(cfg.general, SwitchbayConfig::default().general);
    assert_eq!(cfg.quota.warn_percent, 70);
    assert_ne!(warnings, []);
}

#[test]
fn merge_patch_and_atomic_write_round_trip() {
    let base = SwitchbayConfig::default();
    let updated = apply_merge_patch(
        &base,
        &serde_json::json!({
            "quota": { "warn_percent": 75 },
            "notifications": { "on_done": false },
            "agents": { "claude": { "env": { "FOO": "bar", "BAZ": null } } }
        }),
    )
    .expect("valid patch");
    assert_eq!(updated.quota.warn_percent, 75);
    assert!(!updated.notifications.on_done);
    assert_eq!(
        updated.agents.claude.env.get("FOO").map(String::as_str),
        Some("bar")
    );

    let dir = tempfile::Builder::new()
        .prefix("sb-config-test-")
        .tempdir()
        .expect("create config fixture");
    let cfg_path = dir.path().join("config.toml");
    save_atomic(&updated, &cfg_path).expect("atomic save");
    let text = std::fs::read_to_string(&cfg_path).expect("read back");
    let reloaded: SwitchbayConfig = toml::from_str(&text).expect("parse saved toml");
    assert_eq!(reloaded, updated);
}

#[test]
fn documented_token_saving_preset_is_accepted_and_the_title_switch_is_not_part_of_it() {
    // The preset printed in docs/11 section 7. If it stops validating, the docs are wrong.
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/11-quota-inventory-profiles.md"
    ))
    .expect("read docs/11")
    .replace("\r\n", "\n");
    let block = text
        .split("```toml\n")
        .filter_map(|part| part.split("```").next())
        .find(|part| part.contains("[agents.claude.env]") && part.contains("DISABLE_TELEMETRY"))
        .expect("preset in docs/11 section 7");
    let cfg: SwitchbayConfig = toml::from_str(block).expect("preset parses");
    cfg.validate().expect("preset validates");
    let env = &cfg.agents.claude.env;
    assert_eq!(env.get("DISABLE_TELEMETRY").map(String::as_str), Some("1"));
    assert_eq!(
        env.get("CLAUDE_CODE_GOAL_CHECKIN_MINUTES")
            .map(String::as_str),
        Some("0")
    );
    assert!(!env.contains_key("CLAUDE_CODE_DISABLE_TERMINAL_TITLE"));
}
