//! Golden & unit tests for the generic adapter and heuristic detector (`05 §5`, `C-17`).

#![allow(missing_docs)]

use std::path::PathBuf;

use sb_adapters::generic::heuristic::{HeuristicConfig, HeuristicEvaluator};
use sb_adapters::generic::{
    GenericAdapterError, builtin_presets, expand_launch_args, expand_resume_args, is_resumable,
    map_generic_bell, map_generic_osc9, map_generic_osc777, map_generic_osc7501,
    supports_initial_prompt,
};
use sb_config::GenericPreset;
use sb_protocol::{NeedsYouKind, Source, StateName};
use sb_state::{ParsedSignal, StateEngine, StateEvent};

fn fixture_lines(rel: &str) -> Vec<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/screens")
        .join(rel);
    std::fs::read_to_string(path)
        .expect("read screen fixture")
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn builtin_presets_are_name_only_disabled_and_flagless() {
    let presets = builtin_presets();
    let ids: Vec<&str> = presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["opencode", "aider", "copilot", "amp", "qwen"]);
    for p in &presets {
        assert!(!p.enabled, "{} should be disabled until detected", p.id);
        assert!(p.args.is_empty(), "{} must have empty args", p.id);
        assert!(
            p.resume_args.is_empty(),
            "{} must not hardcode resume_args",
            p.id
        );
        assert!(
            p.initial_prompt_args.is_empty(),
            "{} must not hardcode initial_prompt_args",
            p.id
        );
        assert!(!is_resumable(p));
        assert!(!supports_initial_prompt(p));
    }
}

#[test]
fn template_expansion_and_forbidden_args_validation() {
    let mut preset = GenericPreset {
        id: "opencode".to_string(),
        display_name: "OpenCode".to_string(),
        command: "opencode".to_string(),
        args: vec![],
        resume_args: vec!["--session".to_string(), "{agentSessionId}".to_string()],
        initial_prompt_args: vec!["--prompt".to_string(), "{prompt}".to_string()],
        env: std::collections::BTreeMap::new(),
        prompt_patterns: vec![],
        enabled: true,
    };

    assert!(is_resumable(&preset));
    assert!(supports_initial_prompt(&preset));
    assert_eq!(
        expand_launch_args(&preset, Some("fix tests"), &[]).expect("launch"),
        vec!["--prompt", "fix tests"]
    );
    assert_eq!(
        expand_resume_args(&preset, Some("ses_99"), Some("continue")).expect("resume"),
        vec!["--session", "ses_99", "--prompt", "continue"]
    );
    assert!(matches!(
        expand_resume_args(&preset, None, None),
        Err(GenericAdapterError::NotResumable(_))
    ));

    // `--auto` is on Switchbay's forbidden auto-approve list (`05 §5` / `04 §3.1`).
    preset.args.push("--auto".to_string());
    assert!(matches!(
        expand_launch_args(&preset, None, &[]),
        Err(GenericAdapterError::ForbiddenArgument(_))
    ));
}

#[test]
fn heuristic_screen_goldens_and_priority_flow() {
    let eval = HeuristicEvaluator::new(HeuristicConfig {
        working_ttl_ms: 1500,
        quiet_ms: 3000,
        prompt_patterns: vec![
            r"\[y/N\]\s*$".to_string(),
            r"(?i)^allow .*\?\s*$".to_string(),
        ],
    })
    .expect("compile patterns");

    // 1. Active output within 1500 ms -> Working(Heuristic) regardless of prompt text.
    let prompt_lines = fixture_lines("opencode/permission_prompt.txt");
    let refs: Vec<&str> = prompt_lines.iter().map(String::as_str).collect();
    let working = eval.evaluate(2000, Some(1000), &refs).expect("working");
    assert_eq!(working.source, Source::Heuristic);
    assert_eq!(working.state, StateName::Working);

    // 2. Between 1500 ms and 3000 ms -> None.
    assert!(eval.evaluate(3000, Some(1000), &refs).is_none());

    // 3. Quiet >= 3000 ms with bottom-6 match -> NeedsYou{permission}(Heuristic).
    let waiting = eval.evaluate(4500, Some(1000), &refs).expect("needs you");
    assert_eq!(waiting.source, Source::Heuristic);
    assert_eq!(waiting.state, StateName::NeedsYou);
    assert_eq!(waiting.needs_you_kind, Some(NeedsYouKind::Permission));

    // 4. Match above bottom 6 lines ignored -> None (never Idle).
    let above = fixture_lines("aider/prompt_above_window.txt");
    let above_refs: Vec<&str> = above.iter().map(String::as_str).collect();
    assert!(eval.evaluate(5000, Some(1000), &above_refs).is_none());

    // 5. Quiet screen without match -> None, degrades to Unknown(Daemon) after timeout.
    let quiet = fixture_lines("aider/quiet_unknown.txt");
    let quiet_refs: Vec<&str> = quiet.iter().map(String::as_str).collect();
    assert!(eval.evaluate(5000, Some(1000), &quiet_refs).is_none());

    let mut engine = StateEngine::default();
    engine.apply(StateEvent::RunStarted { at: 0 });
    engine.apply(StateEvent::Claim {
        at: 1000,
        claim: working,
    });
    let r = engine.apply(StateEvent::Tick { at: 25_000 });
    assert_eq!(r.state, StateName::Unknown);
    assert_eq!(r.source, Source::Daemon);
}

#[test]
fn generic_osc_and_bell_signals_follow_doc05_rules() {
    // OSC 7501 child records ignored; root records emit Osc7501 claims.
    assert_eq!(
        map_generic_osc7501("state=working:id=sub1:app=opencode"),
        ParsedSignal::Ignored
    );
    match map_generic_osc7501("state=working:app=opencode") {
        ParsedSignal::Claim(c) => {
            assert_eq!(c.source, Source::Osc7501);
            assert_eq!(c.state, StateName::Working);
        }
        other => panic!("expected root Claim, got {other:?}"),
    }

    // OSC 9;4 progress vs OSC 9 notify vs OSC 777 vs BEL ordering.
    assert_eq!(map_generic_osc9("4;1;75"), ParsedSignal::Progress(75));
    let osc9_claim = match map_generic_osc9("Review ready") {
        ParsedSignal::Claim(c) => c,
        other => panic!("expected Claim, got {other:?}"),
    };
    assert_eq!(osc9_claim.source, Source::Osc9);
    assert_eq!(osc9_claim.needs_you_kind, Some(NeedsYouKind::Question));

    let osc777_claim = map_generic_osc777("Tool finished");
    assert_eq!(osc777_claim.source, Source::Osc777);
    assert_eq!(osc777_claim.needs_you_kind, Some(NeedsYouKind::Question));

    let bell_claim = map_generic_bell();
    assert_eq!(bell_claim.source, Source::Bell);
    assert_eq!(bell_claim.needs_you_kind, Some(NeedsYouKind::Question));
}

/// G-01 screen goldens: every case in `fixtures/screens/goldens.json` (see its README).
#[test]
fn g01_screen_goldens() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/screens");
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("goldens.json")).expect("read goldens.json"),
    )
    .expect("goldens.json is JSON");
    let cases = manifest.as_array().expect("array of cases");
    let mut listed = std::collections::BTreeSet::new();
    for case in cases {
        let screen = case["screen"].as_str().expect("screen");
        listed.insert(screen.to_owned());
        let patterns: Vec<String> = case["patterns"]
            .as_array()
            .expect("patterns")
            .iter()
            .map(|p| p.as_str().expect("pattern").to_owned())
            .collect();
        let eval = HeuristicEvaluator::new(HeuristicConfig {
            prompt_patterns: patterns,
            ..HeuristicConfig::default()
        })
        .expect("patterns compile");
        let elapsed = match case["output"].as_str() {
            Some("active") => 500,
            Some("settling") => 2_000,
            Some("quiet") => 5_000,
            other => panic!("{screen}: unknown output {other:?}"),
        };
        let lines = fixture_lines(screen);
        let rows: Vec<&str> = lines.iter().map(String::as_str).collect();
        let claim = eval.evaluate(10_000 + elapsed, Some(10_000), &rows);
        let label = format!("{screen} {case}");
        match case["expect"].as_str() {
            Some("none") => assert!(claim.is_none(), "{label}: got {claim:?}"),
            Some("working") => {
                let c = claim.expect(&label);
                assert_eq!((c.state, c.source), (StateName::Working, Source::Heuristic));
            }
            Some("needs_you") => {
                let c = claim.expect(&label);
                assert_eq!(
                    (c.state, c.source),
                    (StateName::NeedsYou, Source::Heuristic)
                );
                assert_eq!(c.needs_you_kind, Some(NeedsYouKind::Permission), "{label}");
                assert_eq!(c.detail.as_deref(), case["detail"].as_str(), "{label}");
            }
            other => panic!("{label}: unknown expectation {other:?}"),
        }
    }

    // Every screen is listed, and every built-in preset has goldens.
    for preset in builtin_presets() {
        let dir = root.join(&preset.id);
        let files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| {
                format!(
                    "{}/{}",
                    preset.id,
                    e.expect("entry").file_name().to_string_lossy()
                )
            })
            .collect();
        assert!(!files.is_empty(), "{} has no screens", preset.id);
        for file in files {
            assert!(listed.contains(&file), "{file} is not in goldens.json");
        }
        // Built-in presets ship no prompt patterns, so they never claim NeedsYou on their own.
        assert_eq!(preset.prompt_patterns, Vec::<String>::new());
    }
}
