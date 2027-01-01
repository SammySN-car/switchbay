//! What the daemon runs on, whether agent settings were left alone, and which self-checks passed.

use sb_protocol::{
    AgentId, DiagCollectResult, FootprintListResult, FootprintResult, OperationResult,
    SelfCheckStatus,
};
use serde_json::{Value, json};

use rune::Tx;

use crate::app::{App, read};
use crate::launch::DEFAULT_PROFILE;
use crate::model::Model;

/// Another operation of the same kind has not finished (docs/03 §4).
pub const ALREADY_RUNNING: i32 = -32050;

/// The page's own state.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Checkup {
    pub logs: bool,
    pub settings: bool,
    pub collecting: bool,
    /// Which profile's agent settings are looked at.
    pub profile: Option<String>,
    /// A baseline or a check is on its way.
    pub hashing: bool,
    pub results: Vec<FootprintResult>,
    pub error: Option<String>,
    pub looking: bool,
    /// Every self-check is listed, not only those that fell back.
    pub every_check: bool,
}

/// One row of docs/16.
pub struct Check {
    pub id: String,
    pub about: String,
    pub text: String,
}

/// Every self-check the spec lists.
pub fn checks() -> Vec<Check> {
    let spec = include_str!("../../../docs/16-runtime-self-checks.md");
    let rows = spec.lines().filter(|line| line.starts_with("| SC-"));
    let checks = rows.filter_map(|line| {
        let line = line.replace(r"\|", "\0");
        let cells: Vec<_> = line.trim_matches('|').split('|').map(plain).collect();
        let [id, about, _, _, _, text] = cells.as_slice() else {
            return None;
        };
        Some(Check {
            id: id.clone(),
            about: about.clone(),
            text: text.clone(),
        })
    });
    checks.collect()
}

/// A cell of a Markdown table without its marks and its references to other documents.
fn plain(cell: &str) -> String {
    let mut text = cell.replace('`', "").replace('\0', "|");
    while let Some(start) = text.find(" ([") {
        let Some(length) = text[start..].find("))") else {
            break;
        };
        text.replace_range(start..start + length + 2, "");
    }
    while let Some(middle) = text.find("](") {
        let (Some(start), Some(length)) = (text[..middle].rfind('['), text[middle..].find(')'))
        else {
            break;
        };
        let words = text[start + 1..middle].to_owned();
        text.replace_range(start..=middle + length, &words);
    }
    text.trim().to_owned()
}

impl Model {
    /// How a self-check last ended, or `None` when it has not run.
    pub fn outcome(&self, check: &str) -> Option<SelfCheckStatus> {
        let agent = match check.strip_prefix("SC-").and_then(|id| id.chars().next()) {
            Some('C') => Some(AgentId::Claude),
            Some('X') => Some(AgentId::Codex),
            Some('G') => Some(AgentId::Gemini),
            Some('A') => Some(AgentId::Agy),
            Some('P') => Some(AgentId::Generic),
            _ => None,
        };
        let sessions = self.sessions.iter();
        let sessions = sessions.filter(|s| agent.is_none_or(|agent| s.agent == agent));
        let known = sessions.filter(|s| s.capabilities.self_checks.contains_key(check));
        let latest = known.max_by_key(|s| s.last_activity_at);
        let status = match latest {
            Some(session) => session.capabilities.self_checks.get(check).copied(),
            None => serde_json::from_value(self.info["checks"][check].clone()).ok(),
        };
        status.filter(|status| *status != SelfCheckStatus::PendingCheck)
    }

    /// A line of `daemon.info`.
    pub fn about(&self, name: &str) -> Option<String> {
        match &self.info[name] {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        }
    }
}

impl App {
    #[must_use]
    pub fn checked_profile(&self) -> &str {
        self.checkup.profile.as_deref().unwrap_or(DEFAULT_PROFILE)
    }

    /// Hashes the agents' settings files: to remember them, or to compare them.
    pub fn footprint(&mut self, method: &'static str) {
        if self.checkup.hashing {
            return;
        }
        self.checkup.hashing = true;
        self.checkup.error = None;
        let params = json!({ "profileId": self.checked_profile() });
        self.ask(method, params, |app, answer, _| {
            let running = matches!(&answer, Err(f) if f.code == Some(ALREADY_RUNNING));
            if let Err(why) = read::<OperationResult>(answer) {
                app.checkup.hashing = running;
                app.checkup.error = Some(if running {
                    "A check is already running for this profile.".into()
                } else {
                    why
                });
            }
        });
    }

    pub fn footprint_done(&mut self) {
        self.checkup.hashing = false;
        self.checkup.error = None;
        self.list_footprints();
    }

    pub fn list_footprints(&self) {
        self.ask(
            "footprint.list",
            json!({ "limit": 20 }),
            |app, answer, _| match read::<FootprintListResult>(answer) {
                Ok(list) => app.checkup.results = list.results,
                Err(why) => app.checkup.error = Some(why),
            },
        );
    }

    /// Puts a report for a bug ticket on the clipboard. Nothing is sent anywhere.
    pub fn copy_report(&mut self) {
        if self.checkup.collecting {
            return;
        }
        self.checkup.collecting = true;
        let params = json!({
            "includeLogs": self.checkup.logs, "includeConfig": self.checkup.settings,
        });
        self.ask("diag.collect", params, |app, answer, tx: &mut Tx| {
            app.checkup.collecting = false;
            match read::<DiagCollectResult>(answer) {
                Ok(report) => {
                    tx.copy(report.text);
                    app.say("Report copied. Read it before you share it.");
                }
                Err(why) => app.warn(why),
            }
        });
    }

    /// Looks for the agents on this computer again.
    pub fn find_agents(&mut self) {
        if self.checkup.looking {
            return;
        }
        self.checkup.looking = true;
        self.ask("agents.refresh", json!({}), |app, answer, _| {
            app.checkup.looking = false;
            match answer {
                Ok(result) => app.model.load("agents.list", result),
                Err(failure) => app.warn(failure.message),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_self_check_in_the_spec_is_listed_in_plain_words() {
        let spec = include_str!("../../../docs/16-runtime-self-checks.md");
        let rows = spec.lines().filter(|l| l.starts_with("| SC-")).count();
        let checks = checks();
        assert_eq!(checks.len(), rows);
        assert_eq!(checks[0].id, "SC-H01");
        assert_eq!(checks[0].about, "Console host selection");
        for check in &checks {
            assert!(!check.about.contains(['`', '[']), "{}", check.about);
        }
    }

    #[test]
    fn a_check_counts_from_the_latest_session_that_ran_it() {
        let mut model = crate::sample::model(0);
        assert_eq!(model.outcome("SC-H01"), Some(SelfCheckStatus::Pass));
        assert_eq!(model.outcome("SC-C99"), None);
        for (n, status) in [(0, SelfCheckStatus::Fallback), (1, SelfCheckStatus::Pass)] {
            let session = &mut model.sessions[n];
            session.agent = AgentId::Claude;
            session.last_activity_at = i64::try_from(n).expect("small");
            let checks = &mut session.capabilities.self_checks;
            checks.insert("SC-C99".into(), status);
        }
        assert_eq!(model.outcome("SC-C99"), Some(SelfCheckStatus::Pass));
        model.sessions[1].agent = AgentId::Codex;
        assert_eq!(model.outcome("SC-C99"), Some(SelfCheckStatus::Fallback));
    }
}
