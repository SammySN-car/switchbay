//! Windows toasts, tray state and rate limiting (`09 §9`, task U-10).
//!
//! Everything here is pure: [`Notifier`] turns daemon notifications into [`ToastRequest`]s and
//! tray state; `lib.rs` hands the requests to `tauri-plugin-notification`. No toast has action
//! buttons (FR-206): a toast never approves or denies anything.

use std::collections::{BTreeSet, HashMap, VecDeque};

use sb_protocol::{AgentId, ErrorKind, NeedsYouKind, StateInfo, StateName};
use serde_json::Value;

/// `AppUserModelID` registered by the installer's Start-menu shortcut (`09 §9`); it must equal
/// the Tauri `identifier`, which the notification plugin uses as the toast `app_id`.
pub const AUMID: &str = "dev.switchbay.app";
/// Per session: at most one toast per 10 s.
pub const PER_SESSION_MIN_GAP_MS: i64 = 10_000;
/// Global: at most [`GLOBAL_MAX_PER_WINDOW`] toasts per minute.
pub const GLOBAL_WINDOW_MS: i64 = 60_000;
/// Global toast budget per [`GLOBAL_WINDOW_MS`].
pub const GLOBAL_MAX_PER_WINDOW: usize = 5;
/// Detail text cap (`09 §9`: no command text beyond 80 chars).
pub const DETAIL_MAX_CHARS: usize = 80;
/// Tray "Pause notifications 1 h".
pub const PAUSE_MS: i64 = 60 * 60 * 1000;

/// Tray menu item IDs (`09 §9`).
pub mod tray_ids {
    pub const SHOW: &str = "tray.show";
    pub const JUMP_NEXT: &str = "tray.jump_next";
    pub const PAUSE_1H: &str = "tray.pause_1h";
    pub const QUIT_UI: &str = "tray.quit_ui";
    pub const QUIT_ALL: &str = "tray.quit_switchbay";
}

/// Why a toast was not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Show,
    /// This state entry already produced a toast.
    Duplicate,
    /// The session had a toast less than 10 s ago.
    SessionCooldown,
    /// Five toasts in the last minute; the session is counted for the summary toast.
    GlobalLimit,
    /// "Pause notifications 1 h" is active.
    Paused,
}

/// `09 §9` rate limits.
#[derive(Debug, Default)]
pub struct RateLimiter {
    /// session → (time of its last toast, `since` of the state entry it was for).
    last: HashMap<String, (i64, i64)>,
    shown: VecDeque<i64>,
    suppressed: BTreeSet<String>,
    paused_until: Option<i64>,
}

impl RateLimiter {
    fn prune(&mut self, now_ms: i64) {
        while self
            .shown
            .front()
            .is_some_and(|t| now_ms - *t >= GLOBAL_WINDOW_MS)
        {
            self.shown.pop_front();
        }
    }

    /// Decides whether the state entry `entry_since` of `session_id` may toast at `now_ms`,
    /// and records it when it may.
    pub fn check(&mut self, now_ms: i64, session_id: &str, entry_since: i64) -> Decision {
        if self.is_paused(now_ms) {
            return Decision::Paused;
        }
        if let Some((last_at, last_entry)) = self.last.get(session_id) {
            if *last_entry == entry_since {
                return Decision::Duplicate;
            }
            if now_ms - last_at < PER_SESSION_MIN_GAP_MS {
                return Decision::SessionCooldown;
            }
        }
        self.prune(now_ms);
        if self.shown.len() >= GLOBAL_MAX_PER_WINDOW {
            self.suppressed.insert(session_id.to_string());
            return Decision::GlobalLimit;
        }
        self.shown.push_back(now_ms);
        self.last
            .insert(session_id.to_string(), (now_ms, entry_since));
        self.suppressed.remove(session_id);
        Decision::Show
    }

    /// The single summary toast ("3 more sessions need you") once the global window has room.
    pub fn take_summary(&mut self, now_ms: i64) -> Option<ToastText> {
        if self.suppressed.is_empty() || self.is_paused(now_ms) {
            return None;
        }
        self.prune(now_ms);
        if self.shown.len() >= GLOBAL_MAX_PER_WINDOW {
            return None;
        }
        let n = self.suppressed.len();
        self.suppressed.clear();
        self.shown.push_back(now_ms);
        Some(ToastText {
            title: "Switchbay".to_string(),
            body: if n == 1 {
                "1 more session needs you".to_string()
            } else {
                format!("{n} more sessions need you")
            },
        })
    }

    /// Tray "Pause notifications 1 h". Suppressed sessions are dropped, not summarised later.
    pub fn pause(&mut self, now_ms: i64) {
        self.paused_until = Some(now_ms + PAUSE_MS);
        self.suppressed.clear();
    }

    #[must_use]
    pub fn is_paused(&self, now_ms: i64) -> bool {
        self.paused_until.is_some_and(|until| now_ms < until)
    }

    /// Forgets a removed session.
    pub fn forget(&mut self, session_id: &str) {
        self.last.remove(session_id);
        self.suppressed.remove(session_id);
    }
}

/// Which state entry fires a toast (`09 §9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTrigger {
    NeedsYou(Option<NeedsYouKind>),
    Error(Option<ErrorKind>),
    Done,
}

/// The toast for entering `next` from `previous`, if any: `NeedsYou` (any kind), `Error`, and
/// `Done` when `notifications.on_done` is on. Only a change of state (or of `NeedsYou` kind)
/// is an entry.
#[must_use]
pub fn trigger_for(previous: &StateInfo, next: &StateInfo, on_done: bool) -> Option<ToastTrigger> {
    let entered = previous.state != next.state
        || (next.state == StateName::NeedsYou && previous.needs_you_kind != next.needs_you_kind);
    if !entered {
        return None;
    }
    match next.state {
        StateName::NeedsYou => Some(ToastTrigger::NeedsYou(next.needs_you_kind)),
        StateName::Error => Some(ToastTrigger::Error(next.error_kind)),
        StateName::Done if on_done => Some(ToastTrigger::Done),
        _ => None,
    }
}

/// Toast title and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastText {
    pub title: String,
    pub body: String,
}

/// Display name of an agent in toasts.
#[must_use]
pub fn agent_label(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Claude => "Claude",
        AgentId::Codex => "Codex",
        AgentId::Gemini => "Gemini",
        AgentId::Agy => "Antigravity",
        AgentId::Generic => "Custom agent",
    }
}

fn needs_you_label(kind: NeedsYouKind) -> &'static str {
    match kind {
        NeedsYouKind::Permission => "permission",
        NeedsYouKind::Question => "question",
        NeedsYouKind::Auth => "sign-in",
    }
}

fn error_label(kind: ErrorKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_else(|| "error".to_string())
}

/// Words whose following value is redacted (`key=value`, `key: value`, `Bearer value`).
const SECRET_KEYS: &[&str] = &[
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
/// Value prefixes that are credentials on their own.
const SECRET_PREFIXES: &[&str] = &[
    "sk-",
    "ghp_",
    "gho_",
    "github_pat_",
    "xox",
    "AKIA",
    "AIza",
    "ya29.",
];

fn redact_word(word: &str, after_secret_key: bool) -> String {
    let bare = word.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';'));
    if after_secret_key && !bare.is_empty() {
        return "[redacted]".to_string();
    }
    if SECRET_PREFIXES.iter().any(|p| bare.starts_with(p)) && bare.len() >= 12 {
        return "[redacted]".to_string();
    }
    if let Some((key, value)) = bare.split_once(['=', ':'])
        && !value.is_empty()
        && SECRET_KEYS.iter().any(|k| {
            key.to_ascii_lowercase()
                .trim_start_matches('-')
                .ends_with(k)
        })
    {
        let sep = if bare.contains('=') { '=' } else { ':' };
        return format!("{key}{sep}[redacted]");
    }
    word.to_string()
}

/// Toast detail: control characters removed, whitespace collapsed, credentials redacted,
/// at most [`DETAIL_MAX_CHARS`] characters (`…` when cut).
#[must_use]
pub fn sanitize_detail(detail: &str) -> String {
    let cleaned: String = detail
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut words = Vec::new();
    let mut after_key = false;
    for word in cleaned.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        let bare = lower.trim_end_matches([':', '=']);
        let is_key_word =
            SECRET_KEYS.contains(&bare) && (word.ends_with([':', '=']) || bare == "bearer");
        words.push(redact_word(word, after_key));
        after_key = is_key_word;
    }
    let joined = words.join(" ");
    if joined.chars().count() <= DETAIL_MAX_CHARS {
        return joined;
    }
    let mut cut: String = joined.chars().take(DETAIL_MAX_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// `09 §9` toast text: title `checkout-fix needs you`, body `Claude · permission · Edit …`.
#[must_use]
pub fn toast_text(
    session_name: &str,
    agent: AgentId,
    trigger: ToastTrigger,
    detail: Option<&str>,
) -> ToastText {
    let name = sanitize_detail(session_name);
    let name = if name.is_empty() {
        "A session".to_string()
    } else {
        name
    };
    let (title, kind) = match trigger {
        ToastTrigger::NeedsYou(kind) => (
            format!("{name} needs you"),
            kind.map(|k| needs_you_label(k).to_string()),
        ),
        ToastTrigger::Error(kind) => (
            format!("{name} stopped with an error"),
            kind.map(error_label),
        ),
        ToastTrigger::Done => (format!("{name} is done"), None),
    };
    let mut parts = vec![agent_label(agent).to_string()];
    parts.extend(kind);
    if let Some(d) = detail.map(sanitize_detail).filter(|d| !d.is_empty()) {
        parts.push(d);
    }
    ToastText {
        title,
        body: parts.join(" · "),
    }
}

/// Tray tooltip with the pending count (the Windows tray has no badge API; `09 §9` badge).
#[must_use]
pub fn tray_tooltip(pending: usize, paused: bool) -> String {
    let base = match pending {
        0 => "Switchbay".to_string(),
        1 => "Switchbay: 1 session needs you".to_string(),
        n => format!("Switchbay: {n} sessions need you"),
    };
    if paused {
        format!("{base} (notifications paused)")
    } else {
        base
    }
}

/// A toast to show; `session_id` is `None` for the summary toast. `id` is the notification ID
/// the plugin reports back when the toast is clicked ([`Notifier::session_for_toast`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastRequest {
    pub id: i32,
    pub session_id: Option<String>,
    pub text: ToastText,
}

/// How many shown toasts remember their session for a click.
const CLICK_MEMORY: usize = 64;

/// `notifications.*` settings the notifier honours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotifySettings {
    pub enabled: bool,
    pub on_done: bool,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            on_done: true,
        }
    }
}

#[derive(Debug, Clone)]
struct Known {
    name: String,
    agent: AgentId,
    state: StateName,
}

/// Turns `session.*` notifications into toasts and tray state.
#[derive(Debug, Default)]
pub struct Notifier {
    pub settings: NotifySettings,
    sessions: HashMap<String, Known>,
    limiter: RateLimiter,
    focused: Option<String>,
    foreground: bool,
    next_toast_id: i32,
    shown: VecDeque<(i32, Option<String>)>,
}

impl Notifier {
    #[must_use]
    pub fn new(settings: NotifySettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// The session shown in a foreground Switchbay window gets no toasts.
    pub fn set_focus(&mut self, session_id: Option<String>, window_foreground: bool) {
        self.focused = session_id;
        self.foreground = window_foreground;
    }

    /// The session the UI shows in its focus layout.
    pub fn set_focused_session(&mut self, session_id: Option<String>) {
        self.focused = session_id;
    }

    /// Whether a Switchbay window is in the foreground.
    pub fn set_foreground(&mut self, foreground: bool) {
        self.foreground = foreground;
    }

    pub fn pause(&mut self, now_ms: i64) {
        self.limiter.pause(now_ms);
    }

    #[must_use]
    pub fn is_paused(&self, now_ms: i64) -> bool {
        self.limiter.is_paused(now_ms)
    }

    fn request(&mut self, session_id: Option<String>, text: ToastText) -> ToastRequest {
        self.next_toast_id = self.next_toast_id.checked_add(1).unwrap_or(1);
        let id = self.next_toast_id;
        if self.shown.len() == CLICK_MEMORY {
            self.shown.pop_front();
        }
        self.shown.push_back((id, session_id.clone()));
        ToastRequest {
            id,
            session_id,
            text,
        }
    }

    /// The session a clicked toast was for: `Some(None)` for the summary toast, `None` for an
    /// unknown toast. A click brings the window forward and focuses that session (`09 §9`).
    #[must_use]
    pub fn session_for_toast(&self, id: i32) -> Option<Option<String>> {
        self.shown
            .iter()
            .find(|(toast, _)| *toast == id)
            .map(|(_, session)| session.clone())
    }

    /// Sessions currently in `NeedsYou` (tray count).
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|s| s.state == StateName::NeedsYou)
            .count()
    }

    fn remember(&mut self, summary: &Value) {
        let Some(id) = summary["sessionId"].as_str() else {
            return;
        };
        let agent = serde_json::from_value(summary["agent"].clone()).unwrap_or(AgentId::Generic);
        let state =
            serde_json::from_value(summary["state"]["state"].clone()).unwrap_or(StateName::Unknown);
        self.sessions.insert(
            id.to_string(),
            Known {
                name: summary["name"].as_str().unwrap_or_default().to_string(),
                agent,
                state,
            },
        );
    }

    /// Feeds one daemon notification; returns the toasts to show now.
    pub fn on_notification(
        &mut self,
        method: &str,
        params: &Value,
        now_ms: i64,
    ) -> Vec<ToastRequest> {
        let mut out = Vec::new();
        match method {
            "session.created" | "session.updated" => self.remember(&params["session"]),
            "session.removed" => {
                if let Some(id) = params["sessionId"].as_str() {
                    self.sessions.remove(id);
                    self.limiter.forget(id);
                }
            }
            "session.stateChanged" => {
                if let Some(toast) = self.on_state_changed(params, now_ms) {
                    out.push(toast);
                }
            }
            _ => {}
        }
        if self.settings.enabled
            && let Some(text) = self.limiter.take_summary(now_ms)
        {
            let summary = self.request(None, text);
            out.push(summary);
        }
        out
    }

    fn on_state_changed(&mut self, params: &Value, now_ms: i64) -> Option<ToastRequest> {
        let id = params["sessionId"].as_str()?;
        let next: StateInfo = serde_json::from_value(params["state"].clone()).ok()?;
        let previous: StateInfo = serde_json::from_value(params["previous"].clone()).ok()?;
        let known = self
            .sessions
            .entry(id.to_string())
            .or_insert_with(|| Known {
                name: String::new(),
                agent: AgentId::Generic,
                state: previous.state,
            });
        known.state = next.state;
        let (name, agent) = (known.name.clone(), known.agent);
        if !self.settings.enabled {
            return None;
        }
        let trigger = trigger_for(&previous, &next, self.settings.on_done)?;
        if self.foreground && self.focused.as_deref() == Some(id) {
            return None;
        }
        if self.limiter.check(now_ms, id, next.since) != Decision::Show {
            return None;
        }
        let text = toast_text(&name, agent, trigger, next.detail.as_deref());
        Some(self.request(Some(id.to_string()), text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(state: StateName, kind: Option<NeedsYouKind>, since: i64) -> StateInfo {
        StateInfo {
            state,
            needs_you_kind: kind,
            error_kind: None,
            source: sb_protocol::Source::Hook,
            since,
            detail: None,
            seen: false,
            stale: None,
        }
    }

    #[test]
    fn aumid_matches_the_tauri_identifier() {
        let conf: Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(conf["identifier"], AUMID);
        assert!(AUMID.len() <= 128 && !AUMID.contains(char::is_whitespace));
        assert_eq!(AUMID.split('.').count(), 3);
    }

    #[test]
    fn toast_text_follows_09_9() {
        let t = toast_text(
            "checkout-fix",
            AgentId::Claude,
            ToastTrigger::NeedsYou(Some(NeedsYouKind::Permission)),
            Some("Edit src/cart.ts"),
        );
        assert_eq!(t.title, "checkout-fix needs you");
        assert_eq!(t.body, "Claude · permission · Edit src/cart.ts");

        let done = toast_text("docs", AgentId::Agy, ToastTrigger::Done, None);
        assert_eq!(done.title, "docs is done");
        assert_eq!(done.body, "Antigravity");

        let err = toast_text(
            "api",
            AgentId::Codex,
            ToastTrigger::Error(Some(ErrorKind::RateLimit)),
            None,
        );
        assert_eq!(err.title, "api stopped with an error");
        assert_eq!(err.body, "Codex · rate limit");

        let unnamed = toast_text("", AgentId::Generic, ToastTrigger::NeedsYou(None), None);
        assert_eq!(unnamed.title, "A session needs you");
        assert_eq!(unnamed.body, "Custom agent");
    }

    #[test]
    fn detail_is_capped_cleaned_and_redacted() {
        let long = format!("Run {}", "x".repeat(200));
        let d = sanitize_detail(&long);
        assert_eq!(d.chars().count(), DETAIL_MAX_CHARS);
        assert!(d.ends_with('…'));

        assert_eq!(sanitize_detail("a\x1b[31mb\r\n  c\t d"), "a [31mb c d");
        assert_eq!(
            sanitize_detail("curl -H Authorization: Bearer abcdef123456"),
            "curl -H Authorization: [redacted] [redacted]"
        );
        assert_eq!(
            sanitize_detail("export API_KEY=supersecret now"),
            "export API_KEY=[redacted] now"
        );
        assert_eq!(
            sanitize_detail("use sk-ant-0123456789abcdef please"),
            "use [redacted] please"
        );
        assert_eq!(sanitize_detail("--token=abc run"), "--token=[redacted] run");
        assert_eq!(sanitize_detail("Edit src/cart.ts"), "Edit src/cart.ts");
    }

    #[test]
    fn triggers_only_on_entry_into_toast_states() {
        let working = state(StateName::Working, None, 1);
        let needs = state(StateName::NeedsYou, Some(NeedsYouKind::Question), 2);
        assert_eq!(
            trigger_for(&working, &needs, true),
            Some(ToastTrigger::NeedsYou(Some(NeedsYouKind::Question)))
        );
        // Same state again (seen flag, detail) is not an entry.
        assert_eq!(trigger_for(&needs, &needs, true), None);
        // NeedsYou kind change is a new entry.
        let perm = state(StateName::NeedsYou, Some(NeedsYouKind::Permission), 3);
        assert!(trigger_for(&needs, &perm, true).is_some());
        let done = state(StateName::Done, None, 4);
        assert_eq!(trigger_for(&working, &done, true), Some(ToastTrigger::Done));
        assert_eq!(trigger_for(&working, &done, false), None);
        let err = state(StateName::Error, None, 5);
        assert_eq!(
            trigger_for(&working, &err, false),
            Some(ToastTrigger::Error(None))
        );
        for quiet in [
            StateName::Working,
            StateName::Idle,
            StateName::Exited,
            StateName::Unknown,
        ] {
            assert_eq!(trigger_for(&done, &state(quiet, None, 6), true), None);
        }
    }

    #[test]
    fn per_session_limits_one_per_entry_and_ten_seconds() {
        let mut rl = RateLimiter::default();
        assert_eq!(rl.check(0, "a", 100), Decision::Show);
        assert_eq!(rl.check(20_000, "a", 100), Decision::Duplicate);
        assert_eq!(rl.check(5_000, "a", 200), Decision::SessionCooldown);
        assert_eq!(rl.check(9_999, "a", 300), Decision::SessionCooldown);
        assert_eq!(rl.check(10_000, "a", 300), Decision::Show);
        // Other sessions are independent.
        assert_eq!(rl.check(10_001, "b", 1), Decision::Show);
    }

    #[test]
    fn global_limit_then_one_summary_toast() {
        let mut rl = RateLimiter::default();
        for (i, s) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            let at = i64::try_from(i).expect("small") * 1000;
            assert_eq!(rl.check(at, s, 1), Decision::Show, "{s}");
        }
        assert_eq!(rl.check(6_000, "f", 1), Decision::GlobalLimit);
        assert_eq!(rl.check(7_000, "g", 1), Decision::GlobalLimit);
        assert_eq!(rl.check(8_000, "h", 1), Decision::GlobalLimit);
        // No room in the window yet: no summary.
        assert_eq!(rl.take_summary(30_000), None);
        // The first toast leaves the window at 60 s.
        let summary = rl.take_summary(60_000).expect("summary");
        assert_eq!(summary.body, "3 more sessions need you");
        assert_eq!(rl.take_summary(61_000), None, "one summary only");
        // The summary used a slot of the window.
        assert_eq!(rl.check(60_500, "i", 1), Decision::GlobalLimit);
        let one = rl.take_summary(120_000).expect("summary");
        assert_eq!(one.body, "1 more session needs you");
    }

    #[test]
    fn pause_silences_for_one_hour_without_a_later_summary() {
        let mut rl = RateLimiter::default();
        for s in ["a", "b", "c", "d", "e"] {
            assert_eq!(rl.check(0, s, 1), Decision::Show);
        }
        assert_eq!(rl.check(1, "f", 1), Decision::GlobalLimit);
        rl.pause(2);
        assert!(rl.is_paused(2 + PAUSE_MS - 1));
        assert_eq!(rl.check(100_000, "g", 1), Decision::Paused);
        assert_eq!(rl.take_summary(100_000), None);
        assert!(!rl.is_paused(2 + PAUSE_MS));
        assert_eq!(rl.take_summary(2 + PAUSE_MS), None);
        assert_eq!(rl.check(2 + PAUSE_MS, "g", 2), Decision::Show);
    }

    fn summary(id: &str, name: &str, st: &str) -> Value {
        json!({ "session": { "sessionId": id, "name": name, "agent": "claude",
                             "state": { "state": st, "source": "hook", "since": 1, "seen": true } } })
    }

    fn changed(id: &str, prev: &str, next: &str, kind: Option<&str>, since: i64) -> Value {
        json!({
            "sessionId": id,
            "previous": { "state": prev, "source": "hook", "since": 0, "seen": true },
            "state": { "state": next, "needsYouKind": kind, "source": "hook", "since": since,
                       "detail": "Edit src/cart.ts", "seen": false },
            "claim": { "state": next, "source": "hook", "at": since, "accepted": true },
        })
    }

    #[test]
    fn notifier_builds_toasts_from_daemon_notifications() {
        let mut n = Notifier::new(NotifySettings::default());
        assert_eq!(
            n.on_notification(
                "session.created",
                &summary("s1", "checkout-fix", "working"),
                0
            )
            .len(),
            0
        );
        let toasts = n.on_notification(
            "session.stateChanged",
            &changed("s1", "working", "needsYou", Some("permission"), 1000),
            1000,
        );
        assert_eq!(
            toasts,
            vec![ToastRequest {
                id: 1,
                session_id: Some("s1".to_string()),
                text: ToastText {
                    title: "checkout-fix needs you".to_string(),
                    body: "Claude · permission · Edit src/cart.ts".to_string(),
                },
            }]
        );
        assert_eq!(n.pending_count(), 1);
        assert_eq!(
            tray_tooltip(n.pending_count(), false),
            "Switchbay: 1 session needs you"
        );
        // A click on toast 1 focuses s1; unknown toasts are ignored.
        assert_eq!(n.session_for_toast(1), Some(Some("s1".to_string())));
        assert_eq!(n.session_for_toast(99), None);

        // Focused in a foreground window: no toast.
        n.set_focus(Some("s1".to_string()), true);
        assert_eq!(
            n.on_notification(
                "session.stateChanged",
                &changed("s1", "needsYou", "done", None, 50_000),
                50_000
            )
            .len(),
            0
        );
        assert_eq!(n.pending_count(), 0);

        // Master switch off: no toasts, state still tracked.
        n.set_focus(None, false);
        n.settings.enabled = false;
        assert_eq!(
            n.on_notification(
                "session.stateChanged",
                &changed("s1", "done", "error", None, 70_000),
                70_000
            )
            .len(),
            0
        );
        n.on_notification("session.removed", &json!({ "sessionId": "s1" }), 80_000);
        assert_eq!(n.pending_count(), 0);
    }

    #[test]
    fn tray_tooltip_shows_count_and_pause() {
        assert_eq!(tray_tooltip(0, false), "Switchbay");
        assert_eq!(tray_tooltip(3, false), "Switchbay: 3 sessions need you");
        assert_eq!(tray_tooltip(0, true), "Switchbay (notifications paused)");
    }
}
