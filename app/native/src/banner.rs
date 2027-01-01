//! News that waits for a person: a spent limit, a newer version, and sessions a stopped daemon
//! left behind.

use sb_protocol::{DaemonNoticeNotification, SessionExitReason, SessionSummary};

use crate::app::App;

/// An agent ran out of quota, and another could go on.
pub const LIMIT: &str = "handoff_limit_hit";
const STAYS: [&str; 2] = [LIMIT, "gemini_consumer_login"];

fn run_key(session: &SessionSummary) -> String {
    let run = session.current_run_id.as_deref().unwrap_or_default();
    let at = session.exit.as_ref().map_or(0, |exit| exit.at);
    format!("{}:{run}:{at}", session.session_id)
}

impl App {
    /// Shows what the daemon has to say, for a moment or until a person deals with it.
    pub fn heard(&mut self, notice: DaemonNoticeNotification) {
        if !STAYS.contains(&notice.code.as_str()) {
            return self.notify(notice.level, notice.message);
        }
        self.banners
            .retain(|b| b.code != notice.code || b.session_id != notice.session_id);
        self.banners.push(notice);
    }

    /// Sessions that ran when the daemon stopped, less the ones a person let go.
    #[must_use]
    pub fn left_behind(&self) -> Vec<&SessionSummary> {
        let lost = |s: &&SessionSummary| {
            let exit = s.exit.as_ref();
            !s.live
                && (exit.is_some_and(|exit| exit.reason == SessionExitReason::DaemonLost)
                    || self.brought_down.contains(&s.session_id))
                && !self.let_go.contains(&run_key(s))
        };
        self.model.sessions.iter().filter(lost).collect()
    }

    pub fn let_go(&mut self) {
        let keys: Vec<_> = self.left_behind().into_iter().map(run_key).collect();
        self.let_go.extend(keys);
    }

    pub fn resume_left_behind(&mut self) {
        let lost = self.left_behind();
        let lost: Vec<_> = lost
            .into_iter()
            .filter(|s| s.resumable)
            .map(|s| s.session_id.clone())
            .collect();
        self.let_go();
        for id in lost {
            self.resume(&id);
        }
    }
}
