//! What happened in a session, the latest first.

use std::cmp::Reverse;

use sb_protocol::{
    SessionTimelineResult, TimelineAppendedNotification, TimelineEvent, TimelineEventKind,
};
use serde_json::{Value, json};

use crate::app::{App, read};

const PAGE: usize = 100;
/// The field that searches the timeline.
pub const SEARCH: &str = "timeline.text";

pub const KINDS: [(TimelineEventKind, &str); 17] = [
    (TimelineEventKind::SessionStart, "Session started"),
    (TimelineEventKind::SessionEnd, "Session ended"),
    (TimelineEventKind::Prompt, "Message to the agent"),
    (TimelineEventKind::ToolRequest, "Tool asked for"),
    (TimelineEventKind::ToolDone, "Tool finished"),
    (TimelineEventKind::ToolFailed, "Tool failed"),
    (TimelineEventKind::ApprovalRequested, "Approval asked for"),
    (TimelineEventKind::ApprovalResolved, "Approval answered"),
    (TimelineEventKind::Stop, "Turn ended"),
    (TimelineEventKind::StopFailure, "Turn failed"),
    (TimelineEventKind::Notification, "Notification"),
    (TimelineEventKind::State, "State changed"),
    (TimelineEventKind::Quota, "Quota"),
    (TimelineEventKind::Handoff, "Handoff"),
    (TimelineEventKind::Osc, "Terminal signal"),
    (TimelineEventKind::Process, "Process"),
    (TimelineEventKind::Note, "Note"),
];

pub fn kind_label(kind: TimelineEventKind) -> &'static str {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("", |(_, label)| label)
}

/// The open timeline.
#[derive(Default)]
pub struct Log {
    pub session: String,
    pub kind: Option<TimelineEventKind>,
    /// The latest first.
    pub events: Vec<TimelineEvent>,
    pub more: bool,
    pub busy: bool,
    pub error: Option<String>,
    query: String,
    /// Tells the answers for this filter from those for an earlier one.
    turn: u64,
}

impl Log {
    #[cfg(any(test, debug_assertions))]
    pub fn sample(now: i64) -> Log {
        let page: SessionTimelineResult =
            serde_json::from_value(crate::sample::timeline(now)).expect("sample data");
        Log {
            session: "ses_01".into(),
            events: page.events,
            more: page.has_more,
            ..Log::default()
        }
    }

    fn wants(&self, event: &TimelineEvent) -> bool {
        event.session_id == self.session
            && self.kind.is_none_or(|kind| kind == event.kind)
            && event.summary.to_lowercase().contains(&self.query)
    }

    fn take(&mut self, events: Vec<TimelineEvent>) {
        for event in events {
            if !self.events.iter().any(|e| e.event_id == event.event_id) {
                self.events.push(event);
            }
        }
        self.events.sort_by_key(|e| Reverse(e.event_id));
    }
}

impl App {
    pub fn toggle_timeline(&mut self, session: &str) {
        self.fields.remove(SEARCH);
        if self.log.take().is_none() {
            self.open_timeline(session, None);
        }
    }

    /// The timeline stays with whichever session is open.
    pub fn follow_timeline(&mut self) {
        let Some(log) = &self.log else {
            return;
        };
        match self.open_session().map(str::to_owned) {
            Some(open) if open != log.session => {
                let kind = log.kind;
                self.open_timeline(&open, kind);
            }
            Some(_) => {}
            None => self.log = None,
        }
    }

    /// Shows events of one kind, or of all of them, that hold the text in the search field.
    pub fn open_timeline(&mut self, session: &str, kind: Option<TimelineEventKind>) {
        let query = self.written(SEARCH).to_lowercase();
        let turn = self.log.as_ref().map_or(0, |log| log.turn + 1);
        self.log = Some(Log {
            session: session.to_owned(),
            kind,
            query,
            turn,
            ..Log::default()
        });
        self.older_events();
    }

    /// Starts over after the kind or the text to look for changed.
    pub fn refilter_timeline(&mut self) {
        if let Some((session, kind)) = self.log.as_ref().map(|l| (l.session.clone(), l.kind)) {
            self.open_timeline(&session, kind);
        }
    }

    pub fn older_events(&mut self) {
        let Some(log) = self.log.as_mut().filter(|log| !log.busy) else {
            return;
        };
        log.busy = true;
        log.error = None;
        let turn = log.turn;
        let mut params = json!({ "sessionId": log.session, "limit": PAGE });
        if let Some(kind) = log.kind {
            params["kinds"] = json!([kind]);
        }
        if !log.query.is_empty() {
            params["text"] = log.query.clone().into();
        }
        if let Some(last) = log.events.last() {
            params["beforeEventId"] = last.event_id.into();
        }
        self.ask("session.timeline", params, move |app, answer, _| {
            let Some(log) = app.log.as_mut().filter(|log| log.turn == turn) else {
                return;
            };
            log.busy = false;
            match read::<SessionTimelineResult>(answer) {
                Ok(page) => {
                    log.more = page.has_more;
                    log.take(page.events);
                }
                Err(why) => log.error = Some(why),
            }
        });
    }

    pub fn logged(&mut self, params: Value) {
        let Some(log) = &mut self.log else {
            return;
        };
        if let Ok(news) = serde_json::from_value::<TimelineAppendedNotification>(params) {
            let mut events = news.events;
            events.retain(|event| log.wants(event));
            log.take(events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_events_join_once_and_only_where_the_filter_lets_them() {
        let mut app = App::default();
        app.log = Some(Log {
            session: "ses_01".into(),
            kind: Some(TimelineEventKind::ToolDone),
            query: "cargo".into(),
            ..Log::default()
        });
        let event = |id: i64, session: &str, kind: &str, summary: &str| {
            json!({
                "eventId": id, "sessionId": session, "at": id, "kind": kind,
                "source": "hook", "summary": summary,
            })
        };
        let news = json!({ "events": [
            event(1, "ses_01", "tool_done", "Cargo test"),
            event(2, "ses_01", "tool_done", "git status"),
            event(3, "ses_02", "tool_done", "cargo build"),
            event(4, "ses_01", "prompt", "run cargo"),
            event(5, "ses_01", "tool_done", "cargo fmt"),
        ]});
        app.logged(news.clone());
        app.logged(news);
        let shown = app.log.expect("open").events;
        let shown: Vec<_> = shown.iter().map(|e| e.event_id).collect();
        assert_eq!(shown, [5, 1]);
    }
}
