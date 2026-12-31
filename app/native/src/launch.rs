//! Starting a session: what the form holds, and what it asks the daemon for.

use std::cmp::Reverse;
use std::path::PathBuf;

use rune::{FileDialogOptions, TextEdit, Tx};
use sb_protocol::{
    AgentId, AgentInfo, AgentSupport, Profile, SessionLaunchParams, SessionLaunchResult, TermSize,
    WorktreeEntry, WorktreeListResult, WorktreeSpec,
};
use serde_json::json;

use crate::app::{App, Dialog, Screen};
use crate::model::Model;
use crate::wsl::distro;

pub const DEFAULT_PROFILE: &str = "prf_default";
const RECENT: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tree {
    #[default]
    AsIs,
    New,
    Existing,
}

#[derive(Default)]
pub struct Launch {
    /// The chosen agent, or `None` for the first one that can run.
    pub agent: Option<String>,
    pub profile: Option<String>,
    pub tree: Tree,
    /// The existing worktree to start in.
    pub path: Option<String>,
    pub trees: Vec<WorktreeEntry>,
    /// The folder `trees` belong to.
    pub trees_of: String,
    pub more: bool,
    pub busy: bool,
    pub error: Option<String>,
}

/// One name for an agent or for one of the custom commands.
pub fn choice_id(agent: &AgentInfo) -> String {
    let own = crate::model::agent_id(agent.agent);
    match &agent.preset_id {
        Some(preset) => format!("{own}:{preset}"),
        None => own.into(),
    }
}

pub fn can_run(agent: &AgentInfo) -> bool {
    matches!(agent.supported, AgentSupport::Yes | AgentSupport::Degraded)
}

/// Whether the agent can make a worktree for its session. The others have no such flag.
/// Gemini CLI does it only with a setting that a session in WSL cannot get.
pub fn makes_trees(agent: AgentId, folder: &str) -> bool {
    match agent {
        AgentId::Agy | AgentId::Generic => false,
        AgentId::Gemini => distro(folder).is_none(),
        AgentId::Claude | AgentId::Codex => true,
    }
}

impl Model {
    /// Folders sessions ran in, the latest first.
    pub fn recent_folders(&self) -> Vec<String> {
        let mut sessions: Vec<_> = self.sessions.iter().collect();
        sessions.sort_by_key(|s| Reverse(s.last_activity_at));
        let mut folders: Vec<String> = Vec::new();
        for session in sessions {
            let folder = session.repo_root.as_ref().unwrap_or(&session.cwd);
            if !folders.contains(folder) {
                folders.push(folder.clone());
            }
        }
        folders.truncate(RECENT);
        folders
    }

    /// Agents and custom commands for a folder in one steady order.
    pub fn launchable(&self, folder: &str) -> Vec<&AgentInfo> {
        let mut agents: Vec<_> = self.agents_for(folder).iter().collect();
        agents.sort_by_key(|a| match a.agent {
            AgentId::Claude => 0,
            AgentId::Codex => 1,
            AgentId::Agy => 2,
            AgentId::Gemini => 3,
            AgentId::Generic => 4,
        });
        agents
    }
}

impl App {
    pub fn open_launch(&mut self, folder: Option<String>, tx: &mut Tx) {
        self.fields.retain(|key, _| !key.starts_with("launch."));
        self.launch = Launch::default();
        let open = self.open_session().and_then(|id| self.model.session(id));
        let here = open.map(|s| s.repo_root.as_ref().unwrap_or(&s.cwd).clone());
        let folder = folder
            .or(here)
            .or_else(|| self.model.recent_folders().into_iter().next());
        self.model.look_again();
        if let Some(folder) = folder {
            self.set_folder(&folder);
        }
        self.load("agents.list");
        self.load("wsl.list");
        self.nav_open = false;
        self.dialog = Some(Dialog::Launch);
        tx.focus_when_shown("launch.agent", false);
    }

    #[must_use]
    pub fn launch_agent(&self) -> Option<&AgentInfo> {
        let agents = self.model.launchable(&self.written("launch.folder"));
        let chosen = self.launch.agent.as_deref();
        match chosen {
            Some(id) => agents.into_iter().find(|a| choice_id(a) == id),
            None => agents.into_iter().find(|a| can_run(a)),
        }
    }

    pub fn set_agent(&mut self, id: String) {
        self.launch.agent = Some(id);
        self.fit_tree();
    }

    fn fit_tree(&mut self) {
        let folder = self.written("launch.folder");
        let agent = self.launch_agent();
        let makes = agent.is_none_or(|a| makes_trees(a.agent, &folder));
        if self.launch.tree == Tree::New && !makes {
            self.launch.tree = Tree::AsIs;
        }
    }

    /// Profiles the chosen agent can use. Antigravity has one sign-in for the whole machine, so
    /// only a profile with a credentials file of its own changes anything for it.
    #[must_use]
    pub fn launch_profiles(&self) -> Vec<&Profile> {
        let shared = self.launch_agent().is_some_and(|a| a.agent == AgentId::Agy);
        let fits = |p: &&Profile| p.is_default || !shared || p.agy_adc_file.is_some();
        self.model.profiles.iter().filter(fits).collect()
    }

    #[must_use]
    pub fn launch_profile(&self) -> &str {
        let chosen = self.launch.profile.as_deref();
        let fits = |id: &&str| self.launch_profiles().iter().any(|p| p.profile_id == **id);
        chosen.filter(fits).unwrap_or(DEFAULT_PROFILE)
    }

    pub fn browse(&mut self, tx: &mut Tx) {
        let mut options = FileDialogOptions::new();
        options.title = "Choose the session's folder".into();
        let from = self.written("launch.folder");
        options.directory = (!from.is_empty()).then(|| PathBuf::from(from));
        tx.open_folder(options, |app: &mut App, picked, _| match picked {
            Ok(Some(folder)) => app.set_folder(&folder.to_string_lossy()),
            Ok(None) => {}
            Err(_) => app.launch.error = Some("The folder picker could not open.".into()),
        });
    }

    pub fn set_folder(&mut self, folder: &str) {
        self.fields
            .insert("launch.folder".into(), TextEdit::new(folder));
        self.folder_changed();
        if self.launch.tree == Tree::Existing {
            self.find_trees();
        }
    }

    /// Another folder can be on another system, with other agents.
    pub fn folder_changed(&mut self) {
        self.look_in(&self.written("launch.folder"));
        self.fit_tree();
    }

    pub fn set_tree(&mut self, tree: Tree) {
        self.launch.tree = tree;
        if tree == Tree::Existing {
            self.find_trees();
        }
    }

    pub fn find_trees(&mut self) {
        let folder = self.written("launch.folder");
        self.launch.path = None;
        self.launch.trees.clear();
        self.launch.trees_of.clone_from(&folder);
        if folder.is_empty() {
            return;
        }
        let params = json!({ "repoPath": folder });
        self.ask("worktree.list", params, move |app, answer, _| {
            if app.launch.trees_of != folder {
                return;
            }
            let found = answer.ok();
            let found = found.and_then(|r| serde_json::from_value::<WorktreeListResult>(r).ok());
            match found {
                Some(found) => {
                    app.launch.trees = found.worktrees;
                    app.launch.trees.retain(|w| !w.prunable);
                }
                None => {
                    app.launch.error = Some("Could not list worktrees for this folder.".into());
                }
            }
        });
    }

    fn launch_params(&self) -> Result<SessionLaunchParams, &'static str> {
        let written = |key: &str| Some(self.written(key)).filter(|text| !text.is_empty());
        let agent = self.launch_agent().filter(|a| can_run(a));
        let agent = agent.ok_or("Choose an agent that is installed.")?;
        let cwd = written("launch.folder").ok_or("Choose a folder for the session.")?;
        let worktree = match self.launch.tree {
            Tree::AsIs => None,
            Tree::New => Some(WorktreeSpec::New {
                name: written("launch.tree"),
            }),
            Tree::Existing => Some(WorktreeSpec::Existing {
                path: self.launch.path.clone().ok_or("Choose a worktree.")?,
            }),
        };
        let args = written("launch.args").map(|args| {
            let lines = args.lines().map(str::trim).filter(|l| !l.is_empty());
            lines.map(str::to_owned).collect()
        });
        let (cols, rows) = self.likely_room();
        Ok(SessionLaunchParams {
            agent: agent.agent,
            preset_id: agent.preset_id.clone(),
            cwd,
            name: written("launch.name"),
            profile_id: Some(self.launch_profile().to_owned()),
            worktree,
            model: written("launch.model"),
            initial_prompt: written("launch.prompt"),
            extra_args: args,
            codex_config_profile: None,
            size: TermSize { cols, rows },
        })
    }

    pub fn start_session(&mut self) {
        if self.launch.busy {
            return;
        }
        let params = self.launch_params();
        let params = params.and_then(|p| {
            serde_json::to_value(p).map_err(|_| "These settings cannot be sent to the daemon.")
        });
        let params = match params {
            Ok(params) => params,
            Err(why) => {
                self.launch.error = Some(why.into());
                return;
            }
        };
        self.launch.busy = true;
        self.launch.error = None;
        self.ask("session.launch", params, |app, answer, tx| {
            app.launch.busy = false;
            let started = answer.map_err(|failure| failure.message).and_then(|r| {
                serde_json::from_value::<SessionLaunchResult>(r)
                    .map_err(|_| "The session could not start.".into())
            });
            match started {
                Ok(SessionLaunchResult { session }) => {
                    let id = session.session_id.clone();
                    app.model.put_session(session);
                    if matches!(app.dialog, Some(Dialog::Launch)) {
                        app.dialog = None;
                        app.go(Screen::Session(id), tx);
                    }
                }
                Err(why) => app.launch.error = Some(why),
            }
        });
    }
}
