use sb_adapters::claude::{agents_json, registry};
use sb_protocol::{NeedsYouKind, Source, StateName};
use serde_json::json;

const ID: &str = "db248471-43dc-40a3-9686-33ab1ddc8574";
const OTHER: &str = "555ebed8-4255-49cc-8ecc-60346ef2e21f";

#[test]
fn claude_registry_checks_identity_schema_and_safe_waiting_labels() {
    let config = tempfile::tempdir().expect("temporary profile");
    let dir = config.path().join("sessions");
    std::fs::create_dir(&dir).expect("test registry");
    let path = dir.join("123.json");
    assert!(matches!(
        registry::read(&path, 123, ID),
        registry::Record::Missing
    ));
    for (data, valid) in [
        (json!({"pid":123,"sessionId":ID,"status":"idle"}), true),
        (json!({"pid":123,"sessionId":OTHER,"status":"idle"}), false),
        (json!({"pid":124,"sessionId":ID,"status":"idle"}), false),
        (json!({"pid":123,"sessionId":ID,"status":"other"}), false),
    ] {
        std::fs::write(&path, data.to_string()).expect("write registry entry");
        assert_eq!(
            matches!(registry::read(&path, 123, ID), registry::Record::Valid(_)),
            valid
        );
    }
    std::fs::write(&path, b"{invalid JSON").expect("write malformed entry");
    assert!(matches!(
        registry::read(&path, 123, ID),
        registry::Record::Invalid
    ));
    let waiting =
        json!({"pid":123,"sessionId":OTHER,"status":"waiting","waitingFor":"sandbox request"});
    std::fs::write(&path, waiting.to_string()).expect("write successor entry");
    let registry::Record::Valid(Some(claim)) = registry::read(&path, 123, OTHER) else {
        panic!("confirmed successor")
    };
    assert_eq!(claim.source, Source::AgentsJson);
    assert_eq!(claim.state, StateName::NeedsYou);
    assert_eq!(claim.needs_you_kind, Some(NeedsYouKind::Permission));
}

#[test]
fn claude_agents_json_matches_only_live_identity() {
    let data = json!([
        {"pid":45,"sessionId":OTHER,"status":"busy"},
        {"pid":123,"sessionId":ID,"status":"waiting","waitingFor":"dialog open"},
    ])
    .to_string();
    let list = agents_json::parse(data.as_bytes()).expect("agents listing");
    let claim = agents_json::find(&list, 123, ID)
        .expect("matching entry")
        .claim
        .expect("state claim");
    assert_eq!(claim.needs_you_kind, Some(NeedsYouKind::Question));
    assert!(agents_json::find(&list, 124, ID).is_some());
    assert!(agents_json::find(&list, 124, "other").is_none());
    assert!(agents_json::parse(b"unexpected output").is_none());
}
