//! Golden state machine & adapter signal vectors `V01..V62` (`docs/06-state-machine.md` §8–§9).

#![allow(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use sb_protocol::{AgentId, ErrorKind, NeedsYouKind, Source, StateName};
use sb_state::{
    ApprovalOutcome, ClaimInput, ParsedSignal, ResolveResult, StateConfig, StateEngine, StateEvent,
    claude_session_registry_claim, codex_app_server_resolved, map_agy_title_json, map_gemini_title,
    map_osc9, map_osc7501, strip_agy_email,
};
use serde_json::Value;

type KvMap = BTreeMap<String, YamlVal>;

#[derive(Debug, Clone)]
enum YamlVal {
    Str(String),
    Int(i64),
    Bool(bool),
    List(Vec<String>),
}

impl YamlVal {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct GoldenDoc {
    agent: String,
    config: KvMap,
    steps: Vec<KvMap>,
    signal: Option<KvMap>,
    expect: KvMap,
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn doc06_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/06-state-machine.md")
}

fn split_top_level(input: &str, delim: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    let mut depth = 0_i32;

    for ch in input.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            cur.push(ch);
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            cur.push(ch);
            continue;
        }
        if !in_quotes {
            if matches!(ch, '{' | '[') {
                depth += 1;
            } else if matches!(ch, '}' | ']') {
                depth -= 1;
            } else if ch == delim && depth == 0 {
                parts.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

fn parse_scalar(raw: &str) -> YamlVal {
    let t = raw.trim();
    if t.starts_with('"') && t.ends_with('"') {
        let s: String = serde_json::from_str(t)
            .unwrap_or_else(|e| panic!("invalid JSON string scalar `{t}`: {e}"));
        return YamlVal::Str(s);
    }
    if t.starts_with('[') && t.ends_with(']') {
        let inner = &t[1..t.len() - 1];
        let items = split_top_level(inner, ',')
            .into_iter()
            .map(|item| match parse_scalar(&item) {
                YamlVal::Str(s) => s,
                other => format!("{other:?}"),
            })
            .collect();
        return YamlVal::List(items);
    }
    if t == "true" {
        return YamlVal::Bool(true);
    }
    if t == "false" {
        return YamlVal::Bool(false);
    }
    if let Ok(n) = t.parse::<i64>() {
        return YamlVal::Int(n);
    }
    YamlVal::Str(t.to_string())
}

fn parse_inline_map(raw: &str) -> KvMap {
    let t = raw.trim();
    assert!(
        t.starts_with('{') && t.ends_with('}'),
        "expected inline map `{t}`"
    );
    let inner = &t[1..t.len() - 1];
    let mut map = KvMap::new();
    for entry in split_top_level(inner, ',') {
        let (k, v) = entry
            .split_once(':')
            .unwrap_or_else(|| panic!("expected key:val in `{entry}`"));
        map.insert(k.trim().to_string(), parse_scalar(v));
    }
    map
}

fn parse_golden_yaml(raw: &str) -> GoldenDoc {
    let mut agent = String::from("claude");
    let mut config = KvMap::new();
    let mut steps = Vec::new();
    let mut signal: Option<KvMap> = None;
    let mut expect = KvMap::new();
    let mut section = "";

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') {
            if let Some((k, rest)) = trimmed.split_once(':') {
                let val = rest.trim();
                match k.trim() {
                    "name" => section = "",
                    "agent" => {
                        agent = val.trim_matches('"').to_string();
                        section = "";
                    }
                    "config" => {
                        if !val.is_empty() {
                            config = parse_inline_map(val);
                        }
                        section = "";
                    }
                    "steps" => section = "steps",
                    "signal" => {
                        signal = Some(KvMap::new());
                        section = "signal";
                    }
                    "expect" => section = "expect",
                    other => panic!("unknown top-level key `{other}`"),
                }
            }
            continue;
        }

        match section {
            "steps" => {
                let item = trimmed
                    .strip_prefix('-')
                    .unwrap_or_else(|| panic!("expected `- ...` step line `{trimmed}`"))
                    .trim();
                steps.push(parse_inline_map(item));
            }
            "signal" => {
                let (k, v) = trimmed
                    .split_once(':')
                    .unwrap_or_else(|| panic!("expected key:val in signal `{trimmed}`"));
                if let Some(ref mut map) = signal {
                    map.insert(k.trim().to_string(), parse_scalar(v));
                }
            }
            "expect" => {
                let (k, v) = trimmed
                    .split_once(':')
                    .unwrap_or_else(|| panic!("expected key:val in expect `{trimmed}`"));
                expect.insert(k.trim().to_string(), parse_scalar(v));
            }
            _ => panic!("unexpected indented line outside section: `{line}`"),
        }
    }

    GoldenDoc {
        agent,
        config,
        steps,
        signal,
        expect,
    }
}

fn parse_json_enum<T: serde::de::DeserializeOwned>(s: &str) -> T {
    serde_json::from_value(Value::String(s.to_string()))
        .unwrap_or_else(|e| panic!("failed decoding enum value `{s}`: {e}"))
}

fn build_config(cfg_map: &KvMap) -> StateConfig {
    let mut cfg = StateConfig::default();
    if let Some(v) = cfg_map.get("override_grace_ms").and_then(YamlVal::as_i64) {
        cfg.override_grace_ms = v;
    }
    if let Some(v) = cfg_map.get("starting_timeout_s").and_then(YamlVal::as_i64) {
        cfg.starting_timeout_s = u64::try_from(v).expect("non-negative starting_timeout_s");
    }
    cfg
}

fn step_to_event(step: &KvMap) -> StateEvent {
    let at = step
        .get("t")
        .and_then(YamlVal::as_i64)
        .expect("step missing `t`");
    let kind = step
        .get("input")
        .and_then(YamlVal::as_str)
        .expect("step missing `input`");

    match kind {
        "run_started" => StateEvent::RunStarted { at },
        "tick" => StateEvent::Tick { at },
        "user_input" => StateEvent::UserInput { at },
        "mark_seen" => StateEvent::MarkSeen { at },
        "activity" => StateEvent::Activity { at },
        "focus" => StateEvent::Focus {
            at,
            focused: step
                .get("focused")
                .and_then(YamlVal::as_bool)
                .expect("focus step missing bool `focused`"),
        },
        "exited" => StateEvent::Exited {
            at,
            code: i32::try_from(step.get("code").and_then(YamlVal::as_i64).unwrap_or(0))
                .expect("exit code fits i32"),
        },
        "approval_resolved" => StateEvent::ApprovalResolved {
            at,
            lock: step
                .get("lock")
                .and_then(YamlVal::as_str)
                .expect("approval_resolved missing `lock`")
                .to_string(),
            source: parse_json_enum(
                step.get("source")
                    .and_then(YamlVal::as_str)
                    .expect("approval_resolved missing `source`"),
            ),
            outcome: parse_json_enum(
                step.get("outcome")
                    .and_then(YamlVal::as_str)
                    .expect("approval_resolved missing `outcome`"),
            ),
        },
        "claim" => StateEvent::Claim {
            at,
            claim: ClaimInput {
                source: parse_json_enum(
                    step.get("source")
                        .and_then(YamlVal::as_str)
                        .expect("claim missing `source`"),
                ),
                state: parse_json_enum(
                    step.get("state")
                        .and_then(YamlVal::as_str)
                        .expect("claim missing `state`"),
                ),
                needs_you_kind: step
                    .get("needs_you_kind")
                    .and_then(YamlVal::as_str)
                    .map(parse_json_enum),
                error_kind: step
                    .get("error_kind")
                    .and_then(YamlVal::as_str)
                    .map(parse_json_enum),
                detail: step
                    .get("detail")
                    .and_then(YamlVal::as_str)
                    .map(str::to_string),
                lock: step
                    .get("lock")
                    .and_then(YamlVal::as_str)
                    .map(str::to_string),
                exit_code: None,
            },
        },
        other => panic!("unknown step input `{other}`"),
    }
}

fn assert_resolve_matches(vid: &str, res: &ResolveResult, expect: &KvMap, engine: &StateEngine) {
    let exp_state: StateName = parse_json_enum(
        expect
            .get("state")
            .and_then(YamlVal::as_str)
            .unwrap_or_else(|| panic!("{vid}: expect missing `state`")),
    );
    assert_eq!(res.state, exp_state, "{vid}: state mismatch (got {res:?})");

    if let Some(src_str) = expect.get("source").and_then(YamlVal::as_str) {
        let exp_src: Source = parse_json_enum(src_str);
        assert_eq!(res.source, exp_src, "{vid}: source mismatch");
    }
    if let Some(ny_str) = expect.get("needs_you_kind").and_then(YamlVal::as_str) {
        let exp_ny: NeedsYouKind = parse_json_enum(ny_str);
        assert_eq!(res.needs_you_kind, Some(exp_ny), "{vid}: needs_you_kind");
    }
    if let Some(err_str) = expect.get("error_kind").and_then(YamlVal::as_str) {
        let exp_err: ErrorKind = parse_json_enum(err_str);
        assert_eq!(res.error_kind, Some(exp_err), "{vid}: error_kind");
    }
    if let Some(detail) = expect.get("detail").and_then(YamlVal::as_str) {
        assert_eq!(res.detail.as_deref(), Some(detail), "{vid}: detail");
    }
    if let Some(locked) = expect.get("locked").and_then(YamlVal::as_bool) {
        assert_eq!(res.locked, locked, "{vid}: locked mismatch");
    }
    if let Some(seen) = expect.get("seen").and_then(YamlVal::as_bool) {
        assert_eq!(res.seen, seen, "{vid}: seen mismatch");
    }
    if let Some(stale) = expect.get("stale").and_then(YamlVal::as_bool) {
        assert_eq!(res.stale, stale, "{vid}: stale mismatch");
    }
    if let Some(YamlVal::List(exp_trans)) = expect.get("transitions") {
        let actual: Vec<StateName> = engine.transitions().iter().map(|t| t.to).collect();
        let expected: Vec<StateName> = exp_trans.iter().map(|s| parse_json_enum(s)).collect();
        assert_eq!(actual, expected, "{vid}: transitions mismatch");
    }
}

fn run_signal_vector(vid: &str, agent: AgentId, sig: &KvMap, expect: &KvMap) {
    let kind = sig
        .get("kind")
        .and_then(YamlVal::as_str)
        .expect("signal missing `kind`");

    if kind == "agy_strip_email" {
        let raw_json = sig
            .get("json")
            .and_then(YamlVal::as_str)
            .expect("missing json");
        let parsed: Value = serde_json::from_str(raw_json).expect("valid json");
        let stripped = strip_agy_email(parsed);
        let absent = expect
            .get("absent_key")
            .and_then(YamlVal::as_str)
            .expect("missing absent_key");
        assert!(
            stripped.get(absent).is_none(),
            "{vid}: key `{absent}` remained"
        );
        return;
    }

    if kind == "osc7501_startup" {
        let payload = sig
            .get("payload")
            .and_then(YamlVal::as_str)
            .expect("missing payload");
        let before = map_osc7501(agent, payload, false);
        let after = map_osc7501(agent, payload, true);
        assert_eq!(after, ParsedSignal::Ignored, "{vid}: post-root must ignore");
        let ParsedSignal::Claim(claim) = before else {
            panic!("{vid}: pre-root expected Claim, got {before:?}");
        };
        assert_claim_expect(vid, &claim, expect);
        return;
    }

    let parsed = parse_signal_fixture(vid, kind, agent, sig);

    let exp_kind = expect
        .get("kind")
        .and_then(YamlVal::as_str)
        .expect("expect missing `kind`");
    match (exp_kind, parsed) {
        ("claim", ParsedSignal::Claim(claim)) => assert_claim_expect(vid, &claim, expect),
        ("child_record", ParsedSignal::ChildRecord { detail, .. }) => {
            assert_eq!(
                detail.as_deref(),
                expect.get("detail").and_then(YamlVal::as_str),
                "{vid}: child detail"
            );
        }
        ("capability_unavailable", ParsedSignal::CapabilityUnavailable(cap)) => {
            assert_eq!(
                Some(cap),
                expect.get("detail").and_then(YamlVal::as_str),
                "{vid}: capability name"
            );
        }
        ("progress", ParsedSignal::Progress(pct)) => {
            let exp_pct = u8::try_from(
                expect
                    .get("progress")
                    .and_then(YamlVal::as_i64)
                    .expect("progress"),
            )
            .expect("u8 pct");
            assert_eq!(pct, exp_pct, "{vid}: progress mismatch");
        }
        (
            "approval_resolved",
            ParsedSignal::ApprovalResolved {
                request_id,
                outcome,
            },
        ) => {
            assert_eq!(
                Some(request_id.as_str()),
                expect.get("request_id").and_then(YamlVal::as_str),
                "{vid}: request_id"
            );
            let exp_out: ApprovalOutcome = parse_json_enum(
                expect
                    .get("outcome")
                    .and_then(YamlVal::as_str)
                    .expect("outcome"),
            );
            assert_eq!(outcome, exp_out, "{vid}: outcome mismatch");
        }
        other => panic!("{vid}: unexpected signal result {other:?}"),
    }
}

fn parse_signal_fixture(vid: &str, kind: &str, agent: AgentId, sig: &KvMap) -> ParsedSignal {
    match kind {
        "osc7501" => map_osc7501(
            agent,
            sig.get("payload")
                .and_then(YamlVal::as_str)
                .expect("payload"),
            sig.get("seen_root")
                .and_then(YamlVal::as_bool)
                .unwrap_or(false),
        ),
        "claude_sessions" => {
            let v: Value =
                serde_json::from_str(sig.get("json").and_then(YamlVal::as_str).expect("json"))
                    .expect("valid json");
            let pid = u32::try_from(
                sig.get("expected_pid")
                    .and_then(YamlVal::as_i64)
                    .expect("expected_pid"),
            )
            .expect("u32 pid");
            let sid = sig
                .get("expected_sid")
                .and_then(YamlVal::as_str)
                .expect("expected_sid");
            claude_session_registry_claim(&v, pid, sid)
        }
        "osc9" => map_osc9(
            sig.get("payload")
                .and_then(YamlVal::as_str)
                .expect("payload"),
        ),
        "gemini_title" => map_gemini_title(
            sig.get("payload")
                .and_then(YamlVal::as_str)
                .expect("payload"),
            sig.get("was_working")
                .and_then(YamlVal::as_bool)
                .unwrap_or(false),
        ),
        "agy_title_json" => {
            let v: Value =
                serde_json::from_str(sig.get("json").and_then(YamlVal::as_str).expect("json"))
                    .expect("valid json");
            map_agy_title_json(
                &v,
                sig.get("was_working")
                    .and_then(YamlVal::as_bool)
                    .unwrap_or(false),
            )
        }
        "codex_resolved" => codex_app_server_resolved(
            sig.get("payload")
                .and_then(YamlVal::as_str)
                .expect("payload"),
        ),
        other => panic!("{vid}: unknown signal kind `{other}`"),
    }
}

fn assert_claim_expect(vid: &str, claim: &ClaimInput, expect: &KvMap) {
    let exp_state: StateName = parse_json_enum(
        expect
            .get("state")
            .and_then(YamlVal::as_str)
            .expect("expect state"),
    );
    let exp_src: Source = parse_json_enum(
        expect
            .get("source")
            .and_then(YamlVal::as_str)
            .expect("expect source"),
    );
    assert_eq!(claim.state, exp_state, "{vid}: claim state");
    assert_eq!(claim.source, exp_src, "{vid}: claim source");
    if let Some(ny) = expect.get("needs_you_kind").and_then(YamlVal::as_str) {
        assert_eq!(
            claim.needs_you_kind,
            Some(parse_json_enum(ny)),
            "{vid}: claim needs_you_kind"
        );
    }
    if let Some(detail) = expect.get("detail").and_then(YamlVal::as_str) {
        assert_eq!(claim.detail.as_deref(), Some(detail), "{vid}: claim detail");
    }
}

fn run_golden_vector(vid: &str) {
    let path = golden_dir().join(format!("{vid}.yaml"));
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
    let doc = parse_golden_yaml(&raw);

    if let Some(ref sig) = doc.signal {
        let agent: AgentId = parse_json_enum(&doc.agent);
        run_signal_vector(vid, agent, sig, &doc.expect);
        return;
    }

    let mut engine = StateEngine::new(build_config(&doc.config));
    let mut last: Option<ResolveResult> = None;
    for step in &doc.steps {
        last = Some(engine.apply(step_to_event(step)));
    }
    let res = last.unwrap_or_else(|| panic!("{vid}: had zero steps"));
    assert_resolve_matches(vid, &res, &doc.expect, &engine);
}

macro_rules! register_golden_vectors {
    ($($fn_name:ident => $vid:literal),+ $(,)?) => {
        const REGISTERED_VECTOR_IDS: &[&str] = &[$($vid),+];

        $(
            #[test]
            fn $fn_name() {
                run_golden_vector($vid);
            }
        )+
    };
}

register_golden_vectors!(
    v01 => "V01", v02 => "V02", v03 => "V03", v04 => "V04", v05 => "V05",
    v06 => "V06", v07 => "V07", v08 => "V08", v09 => "V09", v10 => "V10",
    v11 => "V11", v12 => "V12", v13 => "V13", v14 => "V14", v15 => "V15",
    v16 => "V16", v17 => "V17", v18 => "V18", v19 => "V19", v20 => "V20",
    v21 => "V21", v22 => "V22", v23 => "V23", v24 => "V24", v25 => "V25",
    v26 => "V26", v27 => "V27", v28 => "V28", v29 => "V29", v30 => "V30",
    v31 => "V31", v32 => "V32", v33 => "V33", v34 => "V34", v35 => "V35",
    v36 => "V36", v37 => "V37", v38 => "V38", v39 => "V39", v40 => "V40",
    v41 => "V41", v42 => "V42", v43 => "V43", v44 => "V44", v45 => "V45",
    v46 => "V46", v47 => "V47", v48 => "V48", v49 => "V49", v50 => "V50",
    v51 => "V51", v52 => "V52", v53 => "V53", v54 => "V54", v55 => "V55",
    v56 => "V56", v57 => "V57", v58 => "V58", v59 => "V59", v60 => "V60",
    v61 => "V61", v62 => "V62",
);

fn parse_doc06_vector_ids(md: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for line in md.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("| V") {
            continue;
        }
        let mut cols = trimmed.split('|');
        let _leading_empty = cols.next();
        if let Some(cell) = cols.next() {
            let id = cell.trim();
            if id.starts_with('V') && id.len() >= 3 && id[1..].chars().all(|c| c.is_ascii_digit()) {
                ids.insert(id.to_string());
            }
        }
    }
    ids
}

#[test]
fn verify_all_doc06_vector_ids_present() {
    let md_path = doc06_path();
    let md = std::fs::read_to_string(&md_path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", md_path.display()));
    let doc_ids = parse_doc06_vector_ids(&md);
    let reg_ids: BTreeSet<String> = REGISTERED_VECTOR_IDS
        .iter()
        .map(|s| (*s).to_string())
        .collect();

    assert_eq!(
        doc_ids.len(),
        62,
        "expected 62 vector IDs in docs/06-state-machine.md, parsed {}: {doc_ids:?}",
        doc_ids.len()
    );

    let missing_in_tests: Vec<&String> = doc_ids.difference(&reg_ids).collect();
    let missing_yaml: Vec<&String> = doc_ids
        .iter()
        .filter(|id| !golden_dir().join(format!("{id}.yaml")).exists())
        .collect();

    assert!(
        missing_in_tests.is_empty(),
        "vector IDs from docs/06-state-machine.md missing named tests: {missing_in_tests:?}"
    );
    assert!(
        missing_yaml.is_empty(),
        "vector IDs missing golden YAML files: {missing_yaml:?}"
    );

    println!(
        "Verified {}/{} golden vectors from docs/06-state-machine.md are present as named tests",
        reg_ids.len(),
        doc_ids.len()
    );
}
