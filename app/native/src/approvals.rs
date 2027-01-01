//! Answering what agents ask. Only a person's own press or key gets here, and never by surprise.

use std::collections::HashSet;

use rune::Tx;
use sb_protocol::{Approval, ApprovalChannel, ApprovalOption, ApprovalStatus, NoticeLevel};
use serde_json::{Value, json};

use crate::app::{App, Screen, now};
use crate::model::Model;

/// A request takes no answer until it has stood still this long, so a press meant for what was
/// there before cannot answer it.
const ARM_MS: i64 = 400;
/// The slowest key repeat Windows offers starts after a second. The same key again within this
/// time counts as held down, not as another answer.
const HELD_MS: i64 = 1100;
/// How long a request that moved to its terminal stays in the inbox.
const MOVED_MS: i64 = 10 * 60_000;
const HISTORY_PAGE: usize = 100;

/// The inbox beyond what the daemon knows.
#[derive(Default)]
pub struct Desk {
    /// When the requests on screen last changed or moved.
    pub(crate) settled: i64,
    sending: HashSet<String>,
    /// Requests whose wide session rule a person has looked at.
    reviewed: HashSet<String>,
    /// Requests shown in full.
    pub opened: HashSet<String>,
    /// The request a refusal is being written for.
    pub refusing: Option<String>,
    last_key: Option<(char, i64)>,
    pub history: Option<History>,
    pub agent: Option<sb_protocol::AgentId>,
    pub profile: Option<String>,
}

#[derive(Default)]
pub struct History {
    pub entries: Vec<Approval>,
    pub more: bool,
    pub busy: bool,
}

/// What a session-wide answer would allow from then on, in the agent's own notation.
pub fn session_rule(approval: &Approval) -> Option<String> {
    let rules = approval.suggestions.iter().flatten().find_map(|s| {
        let adds = s["type"] == "addRules" && s["behavior"] == "allow";
        s["rules"].as_array().filter(|_| adds)
    })?;
    let rules: Vec<_> = rules
        .iter()
        .map(|rule| {
            let tool = rule["toolName"].as_str().unwrap_or("Any tool");
            match rule["ruleContent"].as_str() {
                Some(content) if !content.is_empty() => format!("{tool}({content})"),
                _ => tool.to_owned(),
            }
        })
        .collect();
    (!rules.is_empty()).then(|| rules.join(", "))
}

/// Whether a request waits in its terminal, because the window never could or no longer can
/// answer it.
pub fn in_terminal(approval: &Approval, now: i64) -> bool {
    approval.channel == ApprovalChannel::AlertOnly
        || approval.status != ApprovalStatus::Pending
        || approval.expires_at.is_some_and(|at| at <= now)
}

impl Model {
    /// What waits for a person, the longest wait first.
    pub fn requests(&self, now: i64) -> Vec<&Approval> {
        let recent = |a: &Approval| a.resolved_at.is_some_and(|at| now - at < MOVED_MS);
        let waits = |a: &&Approval| match a.status {
            ApprovalStatus::Pending => true,
            ApprovalStatus::TimeoutNative => recent(a),
            _ => false,
        };
        let mut waiting: Vec<_> = self.approvals.iter().filter(waits).collect();
        waiting.sort_by_key(|a| (a.created_at, a.approval_id.as_str()));
        waiting
    }
}

impl App {
    /// The requests on screen changed or moved.
    pub fn settle(&mut self) {
        self.desk.settled = now();
    }

    /// When the requests on screen start taking answers.
    #[must_use]
    pub fn armed_at(&self) -> i64 {
        self.desk.settled + ARM_MS
    }

    #[must_use]
    pub fn takes_answer(&self, approval: &Approval, now: i64) -> bool {
        now >= self.armed_at()
            && !in_terminal(approval, now)
            && !self.desk.sending.contains(&approval.approval_id)
    }

    /// Whether allowing for the session covers more than a person can see at a glance.
    #[must_use]
    pub fn needs_review(&self, approval: &Approval) -> bool {
        session_rule(approval).is_some_and(|rule| rule.contains('*'))
            && !self.desk.reviewed.contains(&approval.approval_id)
    }

    pub fn answer(&mut self, id: &str, option: ApprovalOption) {
        let at = now();
        let known = self.model.approvals.iter().find(|a| a.approval_id == id);
        let Some(approval) = known else {
            return;
        };
        if !approval.options.contains(&option) || !self.takes_answer(approval, at) {
            return;
        }
        if !self.foreground {
            let text = "Bring Switchbay to the front, then answer again.";
            self.notify(NoticeLevel::Warn, text.into());
            return;
        }
        if option == ApprovalOption::AllowSession && self.needs_review(approval) {
            self.desk.reviewed.insert(id.to_owned());
            self.settle();
            return;
        }
        let mut params = json!({ "approvalId": id, "option": option, "gestureAt": at });
        if option == ApprovalOption::DenyWithMessage {
            let message = self.written("refusal");
            if message.is_empty() {
                return;
            }
            params["message"] = message.into();
        }
        self.desk.sending.insert(id.to_owned());
        let id = id.to_owned();
        self.ask("approval.respond", params, move |app, answer, _| {
            app.desk.sending.remove(&id);
            match answer {
                Ok(mut result) => {
                    app.desk.refusing = app.desk.refusing.take().filter(|open| *open != id);
                    let event = json!({ "approval": result["approval"].take() });
                    app.model.apply("approval.resolved", event);
                    app.settle();
                }
                Err(failure) => app.warn(format!(
                    "The answer did not arrive. Check the request in its terminal. {}",
                    failure.message
                )),
            }
        });
    }

    /// Opens or closes the field for a refusal with a reason.
    pub fn refuse(&mut self, id: &str, tx: &mut Tx) {
        self.fields.remove("refusal");
        if self.desk.refusing.as_deref() == Some(id) {
            self.desk.refusing = None;
        } else {
            self.desk.refusing = Some(id.to_owned());
            tx.focus_when_shown("refusal", true);
        }
        self.settle();
    }

    pub fn show_request(&mut self, id: &str) {
        if !self.desk.opened.remove(id) {
            self.desk.opened.insert(id.to_owned());
        }
        self.settle();
    }

    /// A key pressed on a request in the inbox.
    pub fn request_key(&mut self, id: &str, key: char, tx: &mut Tx) -> bool {
        let at = now();
        let held = self.desk.last_key.replace((key, at));
        if held.is_some_and(|(last, then)| last == key && at - then < HELD_MS) {
            return true;
        }
        let option = match key {
            'a' => ApprovalOption::AllowOnce,
            's' => ApprovalOption::AllowSession,
            'd' => ApprovalOption::Deny,
            'x' => ApprovalOption::CancelTurn,
            'm' => {
                let approval = self.model.approvals.iter().find(|a| a.approval_id == id);
                let can = approval.is_some_and(|a| {
                    a.options.contains(&ApprovalOption::DenyWithMessage) && !in_terminal(a, at)
                });
                if can {
                    self.refuse(id, tx);
                }
                return true;
            }
            'e' => {
                self.show_request(id);
                return true;
            }
            'j' => {
                self.open_terminal_of(id, tx);
                return true;
            }
            _ => return false,
        };
        self.answer(id, option);
        if self.desk.sending.contains(id) {
            self.step_request(id, 1, tx);
        }
        true
    }

    /// Moves the keyboard to the request before or after this one.
    pub fn step_request(&mut self, id: &str, by: isize, tx: &mut Tx) {
        let waiting = self.shown_requests(now());
        let at = waiting.iter().position(|a| a.approval_id == id);
        let next = at.and_then(|at| waiting.get(at.checked_add_signed(by)?));
        if let Some(next) = next {
            let key = request_key(&next.approval_id);
            tx.scroll_into_view(key.clone());
            tx.focus(key, true);
        }
    }

    pub fn open_terminal_of(&mut self, id: &str, tx: &mut Tx) {
        let approval = self.model.approvals.iter().find(|a| a.approval_id == id);
        if let Some(session) = approval.map(|a| a.session_id.clone()) {
            self.go(Screen::Session(session), tx);
        }
    }

    #[must_use]
    pub fn shown_requests(&self, now: i64) -> Vec<&Approval> {
        let mut waiting = self.model.requests(now);
        waiting.retain(|a| self.passes(a));
        waiting
    }

    /// Whether a request is for the agent and profile the inbox is narrowed to.
    #[must_use]
    pub fn passes(&self, approval: &Approval) -> bool {
        let session = self.model.session(&approval.session_id);
        self.desk.agent.is_none_or(|agent| agent == approval.agent)
            && (self.desk.profile.is_none()
                || session.map(|s| &s.profile_id) == self.desk.profile.as_ref())
    }

    /// Asks for the answers before the oldest one shown.
    pub fn load_history(&mut self) {
        let history = self.desk.history.get_or_insert_default();
        history.busy = true;
        let mut params = json!({ "limit": HISTORY_PAGE });
        if let Some(oldest) = history.entries.last() {
            params["beforeCreatedAt"] = oldest.created_at.into();
        }
        self.ask("approval.history", params, |app, answer, _| {
            let Some(history) = &mut app.desk.history else {
                return;
            };
            history.busy = false;
            match answer {
                Ok(mut result) => {
                    let older: Vec<Approval> =
                        serde_json::from_value(result["approvals"].take()).unwrap_or_default();
                    history.more = older.len() == HISTORY_PAGE;
                    history.entries.extend(older);
                }
                Err(failure) => app.warn(failure.message),
            }
        });
    }
}

pub fn request_key(id: &str) -> String {
    format!("request-{id}")
}

/// A request's input as the agent sent it, cut where it stops being readable.
pub fn full_input(input: &Value) -> String {
    const MOST: usize = 64 * 1024;
    let mut text = serde_json::to_string_pretty(input).unwrap_or_default();
    if text.len() > MOST {
        text.truncate(text.floor_char_boundary(MOST));
        text.push_str("\nThe rest is too long to show here.");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_rule_reads_as_the_agent_writes_it() {
        let mut approval = crate::sample::model(1_800_000_000_000).approvals.remove(0);
        assert_eq!(session_rule(&approval), None);
        approval.suggestions = Some(vec![
            json!({ "type": "setMode", "mode": "acceptEdits" }),
            json!({ "type": "addRules", "behavior": "allow", "rules": [
                { "toolName": "Bash", "ruleContent": "cargo test:*" }, { "toolName": "Read" },
            ]}),
        ]);
        let rule = session_rule(&approval);
        assert_eq!(rule.as_deref(), Some("Bash(cargo test:*), Read"));
    }
}
