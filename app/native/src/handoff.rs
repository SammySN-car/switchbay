//! Moving a task from one agent to another, and what became of it.

use sb_protocol::{
    AgentId, AgentInfo, AgentSupport, Handoff, HandoffChainResult, HandoffGetResult,
    HandoffLaunchResult, HandoffPreviewResult, HandoffReason, HandoffResult,
    HandoffResumeSourceResult, HandoffStatus, QuotaEntry, SessionSummary,
};
use serde_json::{Value, json};

use crate::app::{App, Dialog, Screen, read};
use crate::launch::{DEFAULT_PROFILE, choice_id};
use crate::model::{Model, agent_id, fullest};

/// The working tree has changes nobody confirmed (docs/03 §4.1).
const DIRTY: i32 = -32032;
const SUMMARY: &str = "Please write a handoff summary for another coding agent who will continue \
    this task: the goal, what is done, what is left, the next concrete step, and any decisions or \
    pitfalls. Reply with the summary only.";
/// Assumed for an agent whose quota nobody knows, so a known roomy one comes first.
const UNKNOWN_USE: f64 = 80.0;

/// The handoff being prepared.
#[allow(clippy::struct_excessive_bools)] // Each is a switch or a wait of its own.
pub struct Handing {
    pub source: String,
    pub reason: HandoffReason,
    pub target: Option<String>,
    pub profile: String,
    /// The daemon's draft, once there is one.
    pub draft: Option<Handoff>,
    pub preview: String,
    pub previewed: bool,
    pub asking: bool,
    pub include: bool,
    pub dirty_ok: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// Tells the answers for this choice of agent and profile from those for an earlier one.
    turn: u64,
}

/// Which handoffs to list.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    All,
    Open,
    Finished,
}

/// What a person can do with a handoff that exists.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Chain,
    Package,
    ResumeSource,
    DeletePackage,
    Cancel,
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Step::Chain => "Show the chain",
            Step::Package => "Read the package",
            Step::ResumeSource => "Resume the source",
            Step::DeletePackage => "Delete the package",
            Step::Cancel => "Cancel this handoff",
        }
    }
}

pub fn status_label(status: HandoffStatus) -> &'static str {
    match status {
        HandoffStatus::Draft => "Draft",
        HandoffStatus::AwaitingSummary => "Waiting for a summary",
        HandoffStatus::Ready => "Ready",
        HandoffStatus::Launching => "Launching",
        HandoffStatus::Launched => "Launched",
        HandoffStatus::Completed => "Completed",
        HandoffStatus::Failed => "Failed",
        HandoffStatus::Cancelled => "Cancelled",
    }
}

pub fn reason_label(reason: HandoffReason) -> &'static str {
    match reason {
        HandoffReason::Manual => "Started by you",
        HandoffReason::LimitHit => "Limit reached",
        HandoffReason::TaskDone => "Task done",
        HandoffReason::ResumeBack => "Resumed back",
    }
}

/// Whether a handoff can still change.
pub fn is_open(status: HandoffStatus) -> bool {
    matches!(
        status,
        HandoffStatus::Draft
            | HandoffStatus::AwaitingSummary
            | HandoffStatus::Ready
            | HandoffStatus::Launching
    )
}

/// The agent program reads the first message as an argument, so it is one plain line.
fn plain(prompt: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || " .,:;/\\-_()[]'?!@#+=*~".contains(c);
    !prompt.is_empty()
        && prompt.len() <= 1000
        && !prompt.starts_with('-')
        && prompt.chars().all(allowed)
}

impl Model {
    /// Agents a task can go to. Another agent comes before the one that has it now, and after a
    /// limit the one with the most quota left comes first.
    pub fn targets(&self, source: &SessionSummary, reason: HandoffReason) -> Vec<&AgentInfo> {
        let used = |agent: AgentId| {
            let own = |q: &&QuotaEntry| q.agent == agent && q.profile_id == DEFAULT_PROFILE;
            let window = self.quota.iter().find(own).and_then(fullest);
            window.map_or(UNKNOWN_USE, |w| w.used_percent)
        };
        let mut targets: Vec<_> = self.launchable(&source.cwd);
        targets.retain(|a| matches!(a.supported, AgentSupport::Yes | AgentSupport::Degraded));
        targets.sort_by(|a, b| {
            let same = (a.agent == source.agent).cmp(&(b.agent == source.agent));
            if reason == HandoffReason::LimitHit {
                same.then(used(a.agent).total_cmp(&used(b.agent)))
            } else {
                same
            }
        });
        targets
    }

    pub fn put_handoff(&mut self, handoff: Handoff) {
        let same = |h: &Handoff| h.handoff_id == handoff.handoff_id;
        match self.handoffs.iter().position(same) {
            Some(at) => self.handoffs[at] = handoff,
            None => self.handoffs.push(handoff),
        }
    }

    pub fn handoff(&self, id: &str) -> Option<&Handoff> {
        self.handoffs.iter().find(|h| h.handoff_id == id)
    }

    /// Handoffs the latest first, without the drafts of forms that were closed again.
    pub fn listed_handoffs(&self, which: Which) -> Vec<&Handoff> {
        let shown = |h: &&Handoff| match which {
            Which::All => h.status != HandoffStatus::Cancelled || h.launched_at.is_some(),
            Which::Open => is_open(h.status),
            Which::Finished => h.launched_at.is_some() || h.status == HandoffStatus::Failed,
        };
        let mut shown: Vec<_> = self.handoffs.iter().filter(shown).collect();
        shown.sort_by_key(|h| std::cmp::Reverse(h.created_at));
        shown
    }

    /// What makes sense for a handoff now.
    pub fn steps(&self, handoff: &Handoff) -> Vec<Step> {
        let mut steps = vec![Step::Chain];
        if is_open(handoff.status) {
            if handoff.status != HandoffStatus::Launching {
                steps.push(Step::Cancel);
            }
            return steps;
        }
        if handoff.launched_at.is_some() {
            steps.push(Step::Package);
            let source = self.session(&handoff.source_session_id);
            if source.is_some_and(|s| !s.live && s.resumable) {
                steps.push(Step::ResumeSource);
            }
            steps.push(Step::DeletePackage);
        }
        steps
    }
}

impl App {
    pub fn open_handoff(&mut self, source: &str, reason: HandoffReason) {
        let Some(session) = self.model.session(source) else {
            return;
        };
        let folder = session.cwd.clone();
        self.fields.retain(|key, _| !key.starts_with("handoff."));
        let own = self.model.setting("handoff.summary_prompt");
        let own = own.and_then(Value::as_str).filter(|s| !s.trim().is_empty());
        let ask = own.unwrap_or(SUMMARY).to_owned();
        self.write("handoff.ask", &ask);
        self.nav_open = false;
        self.handing = Some(Handing {
            source: source.to_owned(),
            reason,
            error: None,
            target: None,
            profile: DEFAULT_PROFILE.into(),
            draft: None,
            preview: String::new(),
            previewed: false,
            asking: false,
            include: true,
            dirty_ok: false,
            busy: false,
            turn: 0,
        });
        self.dialog = Some(Dialog::Handoff);
        self.model.look_again();
        self.look_in(&folder);
        self.aim_handoff();
    }

    /// Chooses the first agent the task can go to, once it is known which ones there are.
    pub fn aim_handoff(&mut self) {
        let form = self.handing.as_ref().filter(|form| form.target.is_none());
        let Some(form) = form else { return };
        let Some(source) = self.model.session(&form.source) else {
            return;
        };
        let targets = self.model.targets(source, form.reason);
        let target = targets.first().map(|a| choice_id(a));
        let distro = self.model.distro(&source.cwd);
        let error = match distro {
            _ if target.is_some() => None,
            Some(distro) if distro.looking => None,
            Some(distro) if distro.error.is_some() => distro.error.clone(),
            _ => Some(format!("{}.", self.model.no_agent(&source.cwd))),
        };
        if let Some(form) = &mut self.handing {
            form.target = target;
            form.error = error;
        }
        self.prepare_handoff();
    }

    /// Closes the form. A draft nobody launched is dropped.
    pub fn close_handoff(&mut self) {
        self.dialog = None;
        if let Some(draft) = self.handing.take().and_then(|h| h.draft) {
            self.drop_draft(&draft.handoff_id);
        }
    }

    fn drop_draft(&self, id: &str) {
        self.change_handoff("handoff.cancel", id);
    }

    /// Asks for a change to a handoff and takes in how it is afterwards.
    pub fn change_handoff(&self, method: &'static str, id: &str) {
        self.ask(
            method,
            json!({ "handoffId": id }),
            |app, answer, _| match read::<HandoffResult>(answer) {
                Ok(done) => app.model.put_handoff(done.handoff),
                Err(why) => app.warn(why),
            },
        );
    }

    #[must_use]
    pub fn handoff_target(&self) -> Option<&AgentInfo> {
        let form = self.handing.as_ref()?;
        let wanted = form.target.as_deref()?;
        let source = self.model.session(&form.source)?;
        let agents = self.model.launchable(&source.cwd);
        agents.into_iter().find(|a| choice_id(a) == wanted)
    }

    pub fn set_handoff_target(&mut self, target: String) {
        if let Some(form) = &mut self.handing {
            form.target = Some(target);
        }
        let shared = self
            .handoff_target()
            .is_some_and(|a| a.agent == AgentId::Agy);
        if let Some(form) = self.handing.as_mut().filter(|_| shared) {
            form.profile = DEFAULT_PROFILE.into();
        }
        self.prepare_handoff();
    }

    pub fn set_handoff_profile(&mut self, profile: String) {
        if let Some(form) = &mut self.handing {
            form.profile = profile;
        }
        self.prepare_handoff();
    }

    /// Asks for a draft for the chosen agent and profile, in place of the one there was.
    fn prepare_handoff(&mut self) {
        let Some(agent) = self.handoff_target() else {
            return;
        };
        let (agent, preset) = (agent_id(agent.agent), agent.preset_id.clone());
        let Some(form) = &mut self.handing else {
            return;
        };
        form.turn += 1;
        form.busy = true;
        form.error = None;
        form.dirty_ok = false;
        let turn = form.turn;
        let mut params = json!({
            "sourceSessionId": form.source, "targetAgent": agent,
            "targetProfileId": form.profile, "reason": form.reason,
        });
        if let Some(preset) = preset {
            params["targetPresetId"] = preset.into();
        }
        if let Some(old) = form.draft.take() {
            self.drop_draft(&old.handoff_id);
        }
        self.ask("handoff.prepare", params, move |app, answer, _| {
            let made = read::<HandoffPreviewResult>(answer);
            // The form was closed or turned to another agent meanwhile.
            if app.handing.as_ref().is_none_or(|form| form.turn != turn) {
                if let Ok(made) = made {
                    app.drop_draft(&made.handoff.handoff_id);
                }
                return;
            }
            if let Ok(made) = &made {
                let first = made.handoff.launch_prompt.clone();
                app.write("handoff.prompt", &first);
            }
            app.take_draft(made);
        });
    }

    /// Takes in a new state of the draft, or says why there is none.
    pub fn take_draft(&mut self, made: Result<HandoffPreviewResult, String>) {
        let Some(form) = &mut self.handing else {
            return;
        };
        form.busy = false;
        match made {
            Ok(HandoffPreviewResult { handoff, preview }) => {
                form.preview = preview;
                form.draft = Some(handoff.clone());
                self.model.put_handoff(handoff);
            }
            Err(why) => form.error = Some(why),
        }
    }

    /// A handoff changed. The form follows its own, and fetches the text once a summary is in.
    pub fn handoff_changed(&mut self, handoff: Handoff) {
        let id = handoff.handoff_id.clone();
        let form = self.handing.as_mut();
        let form = form.filter(|f| f.draft.as_ref().is_some_and(|d| d.handoff_id == id));
        let mut arrived = false;
        if let Some(form) = form {
            let had = form.draft.as_ref().is_some_and(|d| d.summary_captured);
            arrived = handoff.summary_captured && !had;
            form.error.clone_from(&handoff.error);
            form.draft = Some(handoff.clone());
        }
        self.model.put_handoff(handoff);
        if arrived {
            self.refresh_handoff();
        }
    }

    pub fn ask_for_summary(&mut self) {
        let prompt = self.written("handoff.ask");
        let Some(form) = &mut self.handing else {
            return;
        };
        let Some(draft) = &form.draft else {
            return;
        };
        if prompt.is_empty() {
            form.error = Some("Write what the source agent should summarise.".into());
            return;
        }
        form.busy = true;
        form.error = None;
        let params = json!({ "handoffId": draft.handoff_id, "promptText": prompt });
        self.ask("handoff.requestSummary", params, |app, answer, _| {
            let answer = read::<HandoffResult>(answer);
            if let Some(form) = &mut app.handing {
                form.busy = false;
                match answer {
                    Ok(HandoffResult { handoff }) => form.draft = Some(handoff),
                    Err(why) => form.error = Some(why),
                }
            }
        });
    }

    /// What the form says, or why it cannot be sent.
    fn handoff_edits(&mut self) -> Option<Value> {
        let (prompt, note) = (self.written("handoff.prompt"), self.written("handoff.note"));
        let pasted = self.written("handoff.summary");
        let form = self.handing.as_mut()?;
        let draft = form.draft.as_ref()?;
        if !plain(&prompt) {
            form.error = Some(
                "The first message needs 1 to 1000 plain letters, digits and simple punctuation \
                 on one line, and cannot start with a dash."
                    .into(),
            );
            return None;
        }
        let mut edits = json!({
            "handoffId": draft.handoff_id, "launchPrompt": prompt, "userNote": note,
            "includeSummary": form.include,
        });
        if !pasted.is_empty() {
            edits["summaryText"] = pasted.into();
        }
        form.busy = true;
        form.error = None;
        Some(edits)
    }

    pub fn refresh_handoff(&mut self) {
        if let Some(edits) = self.handoff_edits() {
            self.ask("handoff.update", edits, |app, answer, _| {
                app.take_draft(read(answer));
            });
        }
    }

    /// Sends the form as it stands and starts the next agent on it.
    pub fn launch_handoff(&mut self) {
        let Some(form) = self.handing.as_mut().filter(|f| !f.busy) else {
            return;
        };
        let dirty = form.draft.as_ref().map_or(0, |d| d.dirty_count);
        if dirty > 0 && !form.dirty_ok {
            form.error = Some("Confirm the uncommitted changes first.".into());
            return;
        }
        let Some(edits) = self.handoff_edits() else {
            return;
        };
        self.ask("handoff.update", edits, |app, answer, _| {
            let made = read(answer);
            let ready = made.is_ok();
            app.take_draft(made);
            if ready {
                app.start_handoff();
            }
        });
    }

    fn start_handoff(&mut self) {
        let (cols, rows) = self.likely_room();
        let Some(form) = &mut self.handing else {
            return;
        };
        let Some(draft) = &form.draft else {
            return;
        };
        form.busy = true;
        let params = json!({
            "handoffId": draft.handoff_id, "confirmDirty": form.dirty_ok,
            "size": { "cols": cols, "rows": rows },
        });
        self.ask("handoff.launch", params, |app, answer, tx| {
            match read::<HandoffLaunchResult>(answer) {
                Ok(done) => {
                    let id = done.target_session.session_id.clone();
                    app.model.put_session(done.target_session);
                    app.model.put_handoff(done.handoff);
                    if app.handing.take().is_some() {
                        app.dialog = None;
                        app.go(Screen::Session(id), tx);
                    }
                }
                Err(why) => {
                    if let Some(form) = &mut app.handing {
                        form.dirty_ok = false;
                    }
                    app.refresh_handoff();
                    if let Some(form) = &mut app.handing {
                        form.error = Some(why);
                    }
                }
            }
        });
    }

    // The board

    pub fn take_step(&mut self, id: &str, step: Step) {
        let about = json!({ "handoffId": id });
        match step {
            Step::Chain => {
                let source = self.model.handoff(id).map(|h| h.source_session_id.clone());
                self.show_chain(&source.unwrap_or_default());
            }
            Step::Package => self.ask("handoff.get", about, |app, answer, _| {
                match read::<HandoffGetResult>(answer) {
                    Ok(HandoffGetResult {
                        package_markdown: Some(text),
                        ..
                    }) => app.dialog = Some(Dialog::Package { text }),
                    Ok(_) => app.warn("The package file is not there any more.".into()),
                    Err(why) => app.warn(why),
                }
            }),
            Step::ResumeSource => {
                self.dialog = Some(Dialog::ResumeSource {
                    handoff: id.to_owned(),
                    report: false,
                    dirty: false,
                });
            }
            Step::DeletePackage => {
                self.dialog = Some(Dialog::DeletePackage {
                    handoff: id.to_owned(),
                });
            }
            Step::Cancel => self.drop_draft(id),
        }
    }

    pub fn show_chain(&mut self, session: &str) {
        let about = json!({ "sessionId": session });
        self.ask("handoff.chain", about, |app, answer, _| {
            match read::<HandoffChainResult>(answer) {
                Ok(chain) => app.dialog = Some(Dialog::Chain(chain)),
                Err(why) => app.warn(why),
            }
        });
    }

    /// Goes back to the agent a task came from. `dirty` says a person accepted the changes that
    /// lie uncommitted in its folder.
    pub fn resume_source(&mut self, handoff: String, report: bool, dirty: bool) {
        let (cols, rows) = self.likely_room();
        let params = json!({
            "handoffId": handoff, "createReturnPackage": report, "confirmDirty": dirty,
            "size": { "cols": cols, "rows": rows },
        });
        self.ask("handoff.resumeSource", params, move |app, answer, tx| {
            if answer.as_ref().is_err_and(|f| f.code == Some(DIRTY)) {
                app.dialog = Some(Dialog::ResumeSource {
                    handoff,
                    report,
                    dirty: true,
                });
                return;
            }
            match read::<HandoffResumeSourceResult>(answer) {
                Ok(done) => {
                    let id = done.session.session_id.clone();
                    app.model.put_session(done.session);
                    if let Some(handoff) = done.handoff {
                        app.model.put_handoff(handoff);
                    }
                    app.go(Screen::Session(id), tx);
                }
                Err(why) => app.warn(why),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_message_is_one_plain_line() {
        assert!(plain("Read .switchbay/handoff.md, then continue."));
        assert!(!plain(""));
        assert!(!plain("--yolo"));
        assert!(!plain("two\nlines"));
        assert!(!plain("a \"quoted\" word"));
        assert!(!plain("echo $HOME"));
    }

    #[test]
    fn after_a_limit_the_agent_with_the_most_room_comes_first() {
        let model = crate::sample::model(1_800_000_000_000);
        let source = model.session("ses_01").expect("a session");
        let order = |reason| {
            let targets = model.targets(source, reason);
            targets.iter().map(|a| a.agent).collect::<Vec<_>>()
        };
        let manual = order(HandoffReason::Manual);
        assert_eq!(manual.last(), Some(&source.agent));
        let limit = order(HandoffReason::LimitHit);
        assert_eq!(limit.last(), Some(&source.agent));
        assert_ne!(limit.first(), Some(&source.agent));
    }
}
