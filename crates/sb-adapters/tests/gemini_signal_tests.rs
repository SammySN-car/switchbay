use proptest::prelude::*;
use sb_adapters::gemini::{osc9, title};
use sb_protocol::{NeedsYouKind, Source, StateName};

#[test]
fn gemini_vt10_title_goldens() {
    use title::Title;
    assert_eq!(
        title::parse("✋  Action Required (repo)         "),
        Title::Permission
    );
    assert_eq!(title::parse("◇  Ready (repo)          "), Title::Ready);
    assert_eq!(
        title::parse("✦  Checking (errors) (repo (temp))    "),
        Title::Working("Checking (errors)")
    );
    assert_eq!(
        title::parse("⏲  Working… (repo)     "),
        Title::Working("shell running silently")
    );
    assert_eq!(title::parse("Gemini CLI (repo) "), Title::Static);
    assert_eq!(title::parse("   "), Title::Cleared);
    for title in ["random text", "✋ Action Required", "⏲  Idle", "◇", "✦  "] {
        assert_eq!(title::parse(title), Title::Unknown);
    }
    assert_eq!(
        title::parse("✦  checking unmatched (repo"),
        Title::Working("checking unmatched (repo")
    );
}

#[test]
fn gemini_vt10_osc_notification_goldens() {
    let permission = osc9::parse(
        "Gemini CLI needs your attention | Approval required | Approve tool action: Write | here",
    )
    .expect("approval");
    assert_eq!(permission.state, StateName::NeedsYou);
    assert_eq!(permission.needs_you_kind, Some(NeedsYouKind::Permission));
    assert_eq!(permission.detail.as_deref(), Some("Write | here"));
    for subtitle in [
        "Answer requested by agent",
        "Authentication confirmation required",
        "Filesystem permission required",
        "Extension update confirmation required",
        "Loop detection confirmation required",
    ] {
        let claim = osc9::parse(&format!(
            "Gemini CLI needs your attention | {subtitle} | payload"
        ))
        .expect("question");
        assert_eq!(claim.source, Source::Osc9);
        assert_eq!(claim.needs_you_kind, Some(NeedsYouKind::Question));
    }
    assert_eq!(
        osc9::parse("Gemini CLI session complete | summary | end")
            .expect("Done")
            .state,
        StateName::Done
    );
    assert_eq!(
        osc9::parse("Gemini CLI unexpected title | hint | details")
            .expect("fallback")
            .needs_you_kind,
        Some(NeedsYouKind::Question)
    );
    let claim = osc9::parse_777(
        "Gemini CLI needs your attention",
        "Approval required | Approve tool action: Run: now",
    )
    .expect("OSC 777 permission");
    assert_eq!(claim.source, Source::Osc777);
    assert_eq!(claim.detail.as_deref(), Some("Run: now"));
    for invalid in [
        "4;1;50",
        "Terminal | Gemini CLI | hello",
        "Gemini CLI incomplete | missing body",
        "Gemini CLI status\u{1b} | test | body",
    ] {
        assert!(osc9::parse(invalid).is_none());
    }
}

proptest! {
    #[test]
    fn gemini_title_and_notifications_accept_arbitrary_text_without_panicking(raw in any::<String>()) {
        let _ = title::parse(&raw);
        let _ = osc9::parse(&raw);
        let _ = osc9::parse_777(&raw, &raw);
    }
}
