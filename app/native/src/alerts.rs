//! When a session's news leaves the window: as a toast, as a count in the tray, or read aloud.
//!
//! A toast never has buttons that approve or deny (FR-206). It only leads to its session.

use std::collections::{BTreeSet, HashMap, VecDeque};

use rune::{LiveRegion, Tx};
use sb_protocol::{
    ApprovalStatus, ErrorKind, NeedsYouKind, SessionStateChangedNotification, StateInfo, StateName,
};
use serde_json::Value;

use crate::app::{App, now};
use crate::model::{agent_label, state_label};
use crate::shell::Order;

const SESSION_GAP_MS: i64 = 10_000;
const WINDOW_MS: i64 = 60_000;
const MOST_PER_WINDOW: usize = 5;
const DETAIL_CHARS: usize = 80;
pub const PAUSE_MS: i64 = 60 * 60 * 1000;

/// Keeps a busy morning from burying a person: one alert per session in 10 s, five per minute.
#[derive(Default)]
pub struct Limits {
    /// When each session last had an alert, and since when it had been in the state it was about.
    last: HashMap<String, (i64, i64)>,
    shown: VecDeque<i64>,
    held_back: BTreeSet<String>,
}

impl Limits {
    fn full(&mut self, now: i64) -> bool {
        while self.shown.front().is_some_and(|at| now - at >= WINDOW_MS) {
            self.shown.pop_front();
        }
        self.shown.len() >= MOST_PER_WINDOW
    }

    /// Whether a session may alert about the state it has been in since `since`.
    fn allow(&mut self, now: i64, session: &str, since: i64) -> bool {
        if let Some((at, about)) = self.last.get(session)
            && (*about == since || now - at < SESSION_GAP_MS)
        {
            return false;
        }
        if self.full(now) {
            self.held_back.insert(session.into());
            return false;
        }
        self.shown.push_back(now);
        self.last.insert(session.into(), (now, since));
        self.held_back.remove(session);
        true
    }

    /// One line for all the sessions held back, once there is room for it.
    fn summary(&mut self, now: i64) -> Option<String> {
        if self.held_back.is_empty() || self.full(now) {
            return None;
        }
        let count = std::mem::take(&mut self.held_back).len();
        self.shown.push_back(now);
        Some(match count {
            1 => "1 more session needs you".into(),
            n => format!("{n} more sessions need you"),
        })
    }

    fn forget(&mut self, session: &str) {
        self.last.remove(session);
        self.held_back.remove(session);
    }
}

#[derive(Default)]
pub struct Alerts {
    toasts: Limits,
    spoken: Limits,
    paused_until: i64,
    /// What the tray last showed.
    tray: Option<(usize, bool)>,
}

/// Whether a session just entered a state a person wants to hear about.
fn entered(previous: &StateInfo, next: &StateInfo) -> bool {
    let news = matches!(
        next.state,
        StateName::NeedsYou | StateName::Error | StateName::Done
    );
    let another_need =
        next.state == StateName::NeedsYou && previous.needs_you_kind != next.needs_you_kind;
    news && (previous.state != next.state || another_need)
}

fn need(kind: NeedsYouKind) -> &'static str {
    match kind {
        NeedsYouKind::Permission => "permission",
        NeedsYouKind::Question => "question",
        NeedsYouKind::Auth => "sign-in",
    }
}

fn error(kind: ErrorKind) -> String {
    let name = serde_json::to_value(kind).unwrap_or_default();
    name.as_str().unwrap_or("error").replace('_', " ")
}

/// Words whose following value is a secret (`key=value`, `key: value`, `Bearer value`).
const SECRET_KEYS: [&str; 12] = [
    "token",
    "secret",
    "password",
    "passwd",
    "pwd",
    "apikey",
    "api_key",
    "api-key",
    "auth",
    "bearer",
    "authorization",
    "key",
];
/// How values begin that are a secret by themselves.
const SECRET_PREFIXES: [&str; 8] = [
    "sk-",
    "ghp_",
    "gho_",
    "github_pat_",
    "xox",
    "AKIA",
    "AIza",
    "ya29.",
];

fn without_secret(word: &str, after_key: bool) -> String {
    let bare = word.trim_matches(['"', '\'', ',', ';']);
    let secret = SECRET_PREFIXES.iter().any(|p| bare.starts_with(p)) && bare.len() >= 12;
    if secret || (after_key && !bare.is_empty()) {
        return "[redacted]".into();
    }
    if let Some((key, value)) = bare.split_once(['=', ':'])
        && !value.is_empty()
        && SECRET_KEYS.iter().any(|k| key.to_lowercase().ends_with(k))
    {
        let between = &bare[key.len()..=key.len()];
        return format!("{key}{between}[redacted]");
    }
    word.into()
}

/// Text fit for a toast, which others may see: one short line with no secrets in it.
fn public(detail: &str) -> String {
    let plain = detail.replace(char::is_control, " ");
    let mut after_key = false;
    let mut words = Vec::new();
    for word in plain.split_whitespace() {
        words.push(without_secret(word, after_key));
        let lower = word.to_lowercase();
        let bare = lower.trim_end_matches([':', '=']);
        after_key = SECRET_KEYS.contains(&bare) && (bare != lower || bare == "bearer");
    }
    let line = words.join(" ");
    if line.chars().count() <= DETAIL_CHARS {
        return line;
    }
    line.chars()
        .take(DETAIL_CHARS - 1)
        .chain(std::iter::once('…'))
        .collect()
}

/// A toast's title and body, such as "checkout-fix needs you" and "Claude · permission · Edit …".
fn toast(name: &str, agent: &str, state: &StateInfo) -> (String, String) {
    let name = public(name);
    let name = if name.is_empty() { "A session" } else { &name };
    let (title, kind) = match state.state {
        StateName::NeedsYou => (
            format!("{name} needs you"),
            state.needs_you_kind.map(|kind| need(kind).to_owned()),
        ),
        StateName::Error => (
            format!("{name} stopped with an error"),
            state.error_kind.map(error),
        ),
        _ => (format!("{name} is done"), None),
    };
    let detail = state.detail.as_deref().map(public);
    let detail = detail.filter(|detail| !detail.is_empty());
    let parts: Vec<_> = [Some(agent.to_owned()), kind, detail]
        .into_iter()
        .flatten()
        .collect();
    (title, parts.join(" · "))
}

/// What the tray icon says when a person points at it.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn tooltip(waiting: usize, paused: bool) -> String {
    let base = match waiting {
        0 => "Switchbay".to_owned(),
        1 => "Switchbay: 1 session needs you".to_owned(),
        n => format!("Switchbay: {n} sessions need you"),
    };
    if paused {
        format!("{base} (notifications paused)")
    } else {
        base
    }
}

impl App {
    /// Takes in news of the daemon's sessions and requests, and passes on what a person should
    /// hear of it.
    pub fn hear(&mut self, method: &str, params: Value, tx: &mut Tx) {
        let changed = (method == "session.stateChanged").then(|| {
            serde_json::from_value::<SessionStateChangedNotification>(params.clone()).ok()
        });
        if method == "session.removed"
            && let Some(id) = params["sessionId"].as_str()
        {
            self.alerts.toasts.forget(id);
            self.alerts.spoken.forget(id);
        }
        let before = self.pending();
        self.model.apply(method, params);
        let pending = self.pending();
        if pending > before {
            tx.announce(format!("Inbox: {pending} pending"), LiveRegion::Polite);
        }
        if let Some(change) = changed.flatten()
            && entered(&change.previous, &change.state)
        {
            self.speak_up(&change, tx);
        }
        if self.toasts_on(now())
            && let Some(body) = self.alerts.toasts.summary(now())
        {
            self.shell.send(Order::Toast {
                session: None,
                title: "Switchbay".into(),
                body,
            });
        }
        self.show_tray();
    }

    fn pending(&self) -> usize {
        let waits = |a: &&sb_protocol::Approval| a.status == ApprovalStatus::Pending;
        self.model.approvals.iter().filter(waits).count()
    }

    fn setting_on(&self, path: &str) -> bool {
        let set = self.model.setting(path).and_then(Value::as_bool);
        set.unwrap_or(true)
    }

    fn toasts_on(&self, now: i64) -> bool {
        self.setting_on("notifications.enabled") && now >= self.alerts.paused_until
    }

    fn speak_up(&mut self, change: &SessionStateChangedNotification, tx: &mut Tx) {
        let (id, state) = (&change.session_id, &change.state);
        let Some(session) = self.model.session(id) else {
            return;
        };
        let (name, agent) = (session.name.clone(), agent_label(session.agent));
        let now = now();
        if self.alerts.spoken.allow(now, id, state.since) {
            let words = format!("{name} · {}", state_label(state.state));
            tx.announce(words, LiveRegion::Polite);
        }
        let seen = self.foreground && self.on_screen().contains(&id.as_str());
        let wanted = state.state != StateName::Done || self.setting_on("notifications.on_done");
        if !seen && wanted && self.toasts_on(now) && self.alerts.toasts.allow(now, id, state.since)
        {
            let (title, body) = toast(&name, agent, state);
            let session = Some(id.clone());
            self.shell.send(Order::Toast {
                session,
                title,
                body,
            });
        }
    }

    /// Holds toasts back for an hour, or lets them through again.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn pause_alerts(&mut self, tx: &mut Tx) {
        let now = now();
        if now < self.alerts.paused_until {
            self.alerts.paused_until = 0;
        } else {
            self.alerts.paused_until = now + PAUSE_MS;
            // What was held back is not news anymore when the pause ends.
            self.alerts.toasts.held_back.clear();
            tx.wake_at_unix(self.alerts.paused_until);
        }
        self.show_tray();
    }

    /// Brings the tray up to date when what it says changed.
    pub fn show_tray(&mut self) {
        let waiting = self.model.count(StateName::NeedsYou);
        let shows = Some((waiting, now() < self.alerts.paused_until));
        if self.alerts.tray != shows {
            self.alerts.tray = shows;
            let paused = shows.is_some_and(|(_, paused)| paused);
            self.shell.send(Order::Tray { waiting, paused });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(state: StateName, detail: Option<&str>) -> StateInfo {
        StateInfo {
            state,
            needs_you_kind: None,
            error_kind: None,
            source: sb_protocol::Source::Hook,
            since: 1,
            detail: detail.map(str::to_owned),
            seen: false,
            stale: None,
        }
    }

    #[test]
    fn a_toast_says_who_and_why() {
        let mut waits = state(StateName::NeedsYou, Some("Edit src/cart.ts"));
        waits.needs_you_kind = Some(NeedsYouKind::Permission);
        let (title, body) = toast("checkout-fix", "Claude", &waits);
        assert_eq!(title, "checkout-fix needs you");
        assert_eq!(body, "Claude · permission · Edit src/cart.ts");
        let mut failed = state(StateName::Error, None);
        failed.error_kind = Some(ErrorKind::RateLimit);
        let (title, body) = toast("api", "Codex", &failed);
        assert_eq!(title, "api stopped with an error");
        assert_eq!(body, "Codex · rate limit");
        let (title, _) = toast("", "Codex", &state(StateName::Done, None));
        assert_eq!(title, "A session is done");
    }

    #[test]
    fn a_toast_is_short_and_holds_no_secrets() {
        let long = public(&format!("Run {}", "x".repeat(200)));
        assert_eq!(long.chars().count(), DETAIL_CHARS);
        assert!(long.ends_with('…'));
        for (said, shown) in [
            ("a\x1b[31mb\r\n  c\t d", "a [31mb c d"),
            (
                "curl -H Authorization: Bearer abcdef123456",
                "curl -H Authorization: [redacted] [redacted]",
            ),
            (
                "export API_KEY=supersecret now",
                "export API_KEY=[redacted] now",
            ),
            (
                "use sk-ant-0123456789abcdef please",
                "use [redacted] please",
            ),
            ("--token=abc run", "--token=[redacted] run"),
            ("Edit src/cart.ts", "Edit src/cart.ts"),
        ] {
            assert_eq!(public(said), shown);
        }
    }

    #[test]
    fn only_entering_a_state_is_news() {
        let working = state(StateName::Working, None);
        let mut asks = state(StateName::NeedsYou, None);
        assert!(entered(&working, &asks));
        assert!(!entered(&asks, &asks.clone()));
        let before = asks.clone();
        asks.needs_you_kind = Some(NeedsYouKind::Auth);
        assert!(entered(&before, &asks), "it needs something else now");
        assert!(entered(&working, &state(StateName::Done, None)));
        assert!(!entered(&asks, &working));
    }

    #[test]
    fn a_session_alerts_once_per_state_and_not_twice_in_ten_seconds() {
        let mut limits = Limits::default();
        assert!(limits.allow(0, "a", 100));
        assert!(!limits.allow(20_000, "a", 100), "the same state");
        assert!(!limits.allow(9_999, "a", 300), "too soon");
        assert!(limits.allow(10_000, "a", 300));
        assert!(limits.allow(10_001, "b", 1), "another session");
    }

    #[test]
    fn a_flood_ends_in_one_summary() {
        let mut limits = Limits::default();
        for (n, session) in (0..).zip(["a", "b", "c", "d", "e"]) {
            assert!(limits.allow(n * 1000, session, 1));
        }
        assert!(!limits.allow(6_000, "f", 1));
        assert!(!limits.allow(7_000, "g", 1));
        assert_eq!(limits.summary(30_000), None, "still no room");
        let summary = limits.summary(60_000);
        assert_eq!(summary.as_deref(), Some("2 more sessions need you"));
        assert_eq!(limits.summary(61_000), None);
    }

    #[test]
    fn the_tray_counts_who_waits() {
        assert_eq!(tooltip(0, false), "Switchbay");
        assert_eq!(tooltip(3, false), "Switchbay: 3 sessions need you");
        assert_eq!(tooltip(0, true), "Switchbay (notifications paused)");
    }
}
