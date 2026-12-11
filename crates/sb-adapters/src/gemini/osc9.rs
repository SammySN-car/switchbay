//! Gemini notification payloads (05 §4.4.2).

use sb_protocol::{NeedsYouKind, Source, StateName};
use sb_state::ClaimInput;

use super::redactor;

#[must_use]
pub fn parse(payload: &str) -> Option<ClaimInput> {
    let mut parts = payload.splitn(3, " | ");
    notification(Source::Osc9, parts.next()?, parts.next()?, parts.next()?)
}

#[must_use]
pub fn parse_777(title: &str, rest: &str) -> Option<ClaimInput> {
    let (subtitle, body) = rest.split_once(" | ")?;
    notification(Source::Osc777, title, subtitle, body)
}

fn notification(source: Source, title: &str, subtitle: &str, body: &str) -> Option<ClaimInput> {
    if !title.starts_with("Gemini CLI ")
        || [title, subtitle, body]
            .iter()
            .any(|part| part.chars().any(char::is_control))
    {
        return None;
    }
    let (state, needs_you_kind, detail) = match (title, subtitle) {
        ("Gemini CLI session complete", _) => (StateName::Done, None, None),
        ("Gemini CLI needs your attention", "Approval required") => (
            StateName::NeedsYou,
            Some(NeedsYouKind::Permission),
            Some(body.strip_prefix("Approve tool action: ").unwrap_or(body)),
        ),
        ("Gemini CLI needs your attention", "Answer requested by agent") => (
            StateName::NeedsYou,
            Some(NeedsYouKind::Question),
            Some(body),
        ),
        _ => (
            StateName::NeedsYou,
            Some(NeedsYouKind::Question),
            Some(subtitle),
        ),
    };
    Some(ClaimInput {
        source,
        state,
        needs_you_kind,
        error_kind: None,
        detail: detail
            .filter(|text| !text.is_empty())
            .map(|text| redactor().redact_truncated(text, 300)),
        lock: None,
        exit_code: None,
    })
}
