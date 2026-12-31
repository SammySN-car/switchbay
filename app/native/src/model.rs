//! What the window knows about sessions, approvals and quota, and the wording for each.

use std::collections::{BTreeMap, HashMap};

use sb_protocol::{
    AgentId, Approval, ApprovalKind, ApprovalStatus, Profile, QuotaEntry, QuotaStatus, QuotaWindow,
    SessionSummary, StateName,
};
use sb_vt::vt100;

const MINUTE: i64 = 60_000;

#[derive(Default)]
pub struct Model {
    /// The daemon's own status line, or `None` while no daemon is connected.
    pub daemon: Option<String>,
    pub sessions: Vec<SessionSummary>,
    pub approvals: Vec<Approval>,
    pub quota: Vec<QuotaEntry>,
    pub profiles: Vec<Profile>,
    pub terminals: HashMap<String, vt100::Parser>,
}

impl Model {
    pub fn session(&self, id: &str) -> Option<&SessionSummary> {
        self.sessions.iter().find(|s| s.session_id == id)
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.profile_id == id)
    }

    pub fn request(&self, session: &str) -> Option<&Approval> {
        self.approvals
            .iter()
            .find(|a| a.session_id == session && a.status == ApprovalStatus::Pending)
    }

    /// Running sessions, the one that most needs a person first.
    pub fn live(&self) -> Vec<&SessionSummary> {
        let mut live: Vec<_> = self.sessions.iter().filter(|s| s.live).collect();
        live.sort_by_key(|s| (rank(s.state.state), s.state.since, s.session_id.as_str()));
        live
    }

    /// Ended sessions, the latest first.
    pub fn ended(&self) -> Vec<&SessionSummary> {
        let mut ended: Vec<_> = self.sessions.iter().filter(|s| !s.live).collect();
        ended.sort_by_key(|s| std::cmp::Reverse(s.last_activity_at));
        ended
    }

    /// Running sessions by repository. Neither level is ordered by state, so rows stay put.
    pub fn by_repo(&self) -> BTreeMap<&str, Vec<&SessionSummary>> {
        let mut repos: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        for session in self.sessions.iter().filter(|s| s.live) {
            repos.entry(repo(session)).or_default().push(session);
        }
        for sessions in repos.values_mut() {
            sessions.sort_by_key(|s| (s.created_at, s.session_id.as_str()));
        }
        repos
    }

    pub fn count(&self, state: StateName) -> usize {
        self.sessions
            .iter()
            .filter(|s| s.live && s.state.state == state)
            .count()
    }

    /// The fullest quota window behind a session, such as "5 h 78% used".
    pub fn quota_line(&self, session: &SessionSummary) -> Option<String> {
        let entry = self
            .quota
            .iter()
            .find(|q| q.agent == session.agent && q.profile_id == session.profile_id)?;
        if entry.status == QuotaStatus::Limit {
            return Some("Limit reached".into());
        }
        let window = fullest(entry)?;
        Some(format!(
            "{} {:.0}% used",
            window_label(window),
            window.used_percent
        ))
    }
}

pub fn fullest(entry: &QuotaEntry) -> Option<&QuotaWindow> {
    entry
        .windows
        .iter()
        .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))
}

fn rank(state: StateName) -> u8 {
    match state {
        StateName::NeedsYou => 0,
        StateName::Error => 1,
        StateName::Done => 2,
        StateName::Working => 3,
        StateName::Unknown => 4,
        StateName::Idle => 5,
        StateName::Starting => 6,
        StateName::Exited => 7,
    }
}

pub fn state_label(state: StateName) -> &'static str {
    match state {
        StateName::NeedsYou => "Needs you",
        StateName::Error => "Error",
        StateName::Done => "Done",
        StateName::Working => "Working",
        StateName::Unknown => "Unknown",
        StateName::Idle => "Idle",
        StateName::Starting => "Starting",
        StateName::Exited => "Exited",
    }
}

pub fn agent_label(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Claude => "Claude",
        AgentId::Codex => "Codex",
        AgentId::Gemini => "Gemini",
        AgentId::Agy => "Antigravity",
        AgentId::Generic => "Custom",
    }
}

pub fn repo(session: &SessionSummary) -> &str {
    let path = session.repo_root.as_deref().unwrap_or(&session.cwd);
    path.trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
}

/// "Codex in switchbay, refactor/writer, 2 changed"
pub fn place_line(session: &SessionSummary) -> String {
    let branch = session.branch.iter().map(|b| format!(", {b}"));
    let dirty = session.dirty_count.filter(|n| *n > 0);
    let dirty = dirty.iter().map(|n| format!(", {n} changed"));
    let place = format!("{} in {}", agent_label(session.agent), repo(session));
    std::iter::once(place).chain(branch).chain(dirty).collect()
}

/// A length of time to the precision a glance needs: "now", "12 min", "2 h 5 min", "3 d".
pub fn span(ms: i64) -> String {
    let minutes = ms / MINUTE;
    match minutes {
        ..1 => "now".into(),
        1..60 => format!("{minutes} min"),
        60..1440 if minutes % 60 == 0 => format!("{} h", minutes / 60),
        60..1440 => format!("{} h {} min", minutes / 60, minutes % 60),
        _ => format!("{} d", minutes / 1440),
    }
}

/// What an agent asks for, and the exact thing it asks about.
pub fn request_line(approval: &Approval) -> (String, Option<&str>) {
    let agent = agent_label(approval.agent);
    let ask = match approval.kind {
        ApprovalKind::Command => "wants to run a command",
        ApprovalKind::FileChange => "wants to change a file",
        ApprovalKind::Permissions => "asks for more access",
        ApprovalKind::McpTool | ApprovalKind::Tool => "wants to use a tool",
        ApprovalKind::Question => "has a question",
        ApprovalKind::Auth => "needs you to sign in",
    };
    let input = |key: &str| approval.input.as_ref()?.get(key)?.as_str();
    let subject = input("command")
        .or_else(|| input("file_path"))
        .or(approval.reason.as_deref())
        .or(approval.tool_name.as_deref());
    (format!("{agent} {ask}"), subject)
}

pub fn window_label(window: &QuotaWindow) -> String {
    match window.id.as_str() {
        "five_hour" => return "5 h".into(),
        "seven_day" => return "7 d".into(),
        "daily" => return "Daily".into(),
        "spend_limit" => return "Spend limit".into(),
        _ => {}
    }
    match window.window_minutes {
        Some(m) if m % 1440 == 0 => format!("{} d", m / 1440),
        Some(m) if m % 60 == 0 => format!("{} h", m / 60),
        Some(m) => format!("{m} min"),
        None => window.id.clone(),
    }
}

fn window_minutes(window: &QuotaWindow) -> Option<i64> {
    match (window.window_minutes, window.id.as_str()) {
        (Some(minutes), _) => Some(i64::from(minutes)),
        (None, "five_hour") => Some(300),
        (None, "seven_day") => Some(10_080),
        (None, "daily") => Some(1440),
        _ => None,
    }
}

/// When the window runs out at the pace so far, if that comes before it resets. Silent in the
/// first tenth of a window, where the pace says little.
pub fn runs_out_at(window: &QuotaWindow, now: i64) -> Option<i64> {
    let resets_at = window.resets_at.filter(|at| *at > now)?;
    let length = window_minutes(window)? * MINUTE;
    let start = resets_at - length;
    let elapsed = now - start;
    if !(1.0..100.0).contains(&window.used_percent) || elapsed * 10 < length {
        return None;
    }
    // Millisecond counts stay far below 2^52, so the round trip through f64 is exact enough.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let limit_at = start + (100.0 * elapsed as f64 / window.used_percent) as i64;
    (limit_at < resets_at).then_some(limit_at)
}

/// The line under a quota meter.
pub fn quota_note(entry: &QuotaEntry, now: i64) -> Option<String> {
    let Some(window) = fullest(entry) else {
        return entry.unknown_reason.clone();
    };
    let resets = window.resets_at.filter(|at| *at > now);
    if entry.status == QuotaStatus::Limit {
        return Some(match resets {
            Some(at) => format!("Limit reached, resets in {}", span(at - now)),
            None => "Limit reached".into(),
        });
    }
    if let Some(at) = runs_out_at(window, now) {
        return Some(format!("Runs out in {} at this pace", span(at - now)));
    }
    resets.map(|at| format!("Resets in {}", span(at - now)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn window(used_percent: f64, resets_in_minutes: i64) -> QuotaWindow {
        QuotaWindow {
            id: "five_hour".into(),
            used_percent,
            resets_at: Some(NOW + resets_in_minutes * MINUTE),
            window_minutes: None,
            used_usd: None,
            limit_usd: None,
        }
    }

    #[test]
    fn sessions_that_need_a_person_come_first() {
        let model = crate::sample::model(NOW);
        let order: Vec<_> = model.live().iter().map(|s| s.state.state).collect();
        assert_eq!(
            order[..4],
            [
                StateName::NeedsYou,
                StateName::NeedsYou,
                StateName::Error,
                StateName::Done
            ]
        );
        assert!(model.live().iter().all(|s| s.live));
        assert_eq!(
            model.live().len() + model.ended().len(),
            model.sessions.len()
        );
    }

    #[test]
    fn pace_warns_only_when_the_window_empties_before_it_resets() {
        // 200 of 300 minutes gone: 80% used runs out 50 minutes from now, 50% never does.
        assert_eq!(
            runs_out_at(&window(80.0, 100), NOW),
            Some(NOW + 50 * MINUTE)
        );
        assert_eq!(runs_out_at(&window(50.0, 100), NOW), None);
        // Under a tenth of the window, already full, or already reset.
        assert_eq!(runs_out_at(&window(30.0, 280), NOW), None);
        assert_eq!(runs_out_at(&window(100.0, 100), NOW), None);
        assert_eq!(runs_out_at(&window(80.0, -1), NOW), None);
    }

    #[test]
    fn times_read_at_a_glance() {
        let minutes = [0, 1, 59, 60, 125, 1439, 1440, 5000];
        let read: Vec<_> = minutes.iter().map(|m| span(m * MINUTE)).collect();
        assert_eq!(
            read,
            [
                "now",
                "1 min",
                "59 min",
                "1 h",
                "2 h 5 min",
                "23 h 59 min",
                "1 d",
                "3 d"
            ]
        );
    }
}
