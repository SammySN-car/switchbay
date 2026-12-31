//! Sessions inside WSL distributions: which one a folder is in, and what is installed there.

use sb_protocol::{AgentInfo, WslInspectResult, WslListResult};
use serde_json::{Value, json};

use crate::app::{App, Dialog};
use crate::model::Model;

/// A WSL distribution and what the daemon found in it.
#[derive(Default)]
pub struct Distro {
    pub name: String,
    /// Looking starts the distribution, so it only happens for one a person uses.
    pub looking: bool,
    /// Looked in since the form opened.
    pub looked: bool,
    pub guest: Option<WslInspectResult>,
    pub error: Option<String>,
}

/// The distribution a folder such as `\\wsl.localhost\Ubuntu\home\sam` is in.
pub fn distro(folder: &str) -> Option<&str> {
    let slash = ['\\', '/'];
    let rest = folder.trim_start().strip_prefix(slash)?;
    let (host, rest) = rest.strip_prefix(slash)?.split_once(slash)?;
    let host = ["wsl.localhost", "wsl$"]
        .iter()
        .any(|own| host.eq_ignore_ascii_case(own));
    let name = rest.split(slash).next()?;
    (host && !name.is_empty()).then_some(name)
}

fn root(name: &str) -> String {
    format!(r"\\wsl.localhost\{name}\")
}

impl Model {
    pub fn load_distros(&mut self, result: Value) {
        let Ok(WslListResult { distributions }) = serde_json::from_value(result) else {
            return;
        };
        let mut known = std::mem::take(&mut self.distros);
        let kept = distributions.into_iter().map(|found| {
            let at = known.iter().position(|d| d.name == found.name);
            at.map_or_else(
                || Distro {
                    name: found.name,
                    ..Distro::default()
                },
                |at| known.swap_remove(at),
            )
        });
        self.distros = kept.collect();
    }

    /// Lets the next form find an agent that was installed since.
    pub fn look_again(&mut self) {
        for distro in &mut self.distros {
            distro.looked = false;
        }
    }

    /// The installed distribution a folder is in.
    pub fn distro(&self, folder: &str) -> Option<&Distro> {
        let name = distro(folder)?;
        let same = |d: &&Distro| d.name.eq_ignore_ascii_case(name);
        self.distros.iter().find(same)
    }

    /// The agents that can start in a folder: those on Windows, or those in its distribution.
    pub fn agents_for(&self, folder: &str) -> &[AgentInfo] {
        if distro(folder).is_none() {
            return &self.agents;
        }
        let guest = self.distro(folder).and_then(|d| d.guest.as_ref());
        guest.map_or(&[], |guest| &guest.agents)
    }

    /// Why no agent can be chosen for a folder.
    pub fn no_agent(&self, folder: &str) -> String {
        match distro(folder) {
            None => "No agent found on this computer".into(),
            Some(_) if self.distro(folder).is_some_and(|d| d.looking) => {
                "Looking for agents".into()
            }
            Some(name) => format!("No agent found in {name}"),
        }
    }
}

impl App {
    /// Finds out what is installed in the distribution a folder is in, unless that is known.
    pub fn look_in(&mut self, folder: &str) {
        let Some(name) = self.model.distro(folder).map(|d| d.name.clone()) else {
            return;
        };
        let same = |d: &&mut Distro| d.name == name;
        let Some(distro) = self.model.distros.iter_mut().find(same) else {
            return;
        };
        if distro.looking || distro.looked {
            return;
        }
        distro.looking = true;
        distro.error = None;
        self.ask(
            "wsl.inspect",
            json!({ "name": name }),
            move |app, answer, _| {
                let found = answer.map_err(|failure| failure.message).and_then(|r| {
                    serde_json::from_value(r).map_err(|_| "The answer could not be read.".into())
                });
                app.looked_in(&name, found);
            },
        );
    }

    pub fn looked_in(&mut self, name: &str, found: Result<WslInspectResult, String>) {
        let Some(distro) = self.model.distros.iter_mut().find(|d| d.name == name) else {
            return;
        };
        distro.looking = false;
        distro.looked = true;
        match found {
            Ok(guest) => {
                let home = guest.home.clone();
                distro.guest = Some(guest);
                if self.written("launch.folder") == root(name) {
                    self.set_folder(&home);
                }
            }
            Err(why) => distro.error = Some(format!("Could not look in {name}. {why}")),
        }
        if matches!(self.dialog, Some(Dialog::Handoff)) {
            self.aim_handoff();
        }
    }

    /// Moves the form for a new session to a distribution, or to Windows: to the folder last
    /// used there, or to the home folder.
    pub fn run_on(&mut self, place: Option<&str>) {
        if distro(&self.written("launch.folder")) == place {
            return;
        }
        let mut recent = self.model.recent_folders().into_iter();
        let last = recent.find(|f| distro(f) == place);
        let folder = last.unwrap_or_else(|| {
            let Some(name) = place else {
                return String::new();
            };
            let guest = self
                .model
                .distro(&root(name))
                .and_then(|d| d.guest.as_ref());
            guest.map_or_else(|| root(name), |guest| guest.home.clone())
        });
        self.set_folder(&folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_protocol::AgentId;

    #[test]
    fn a_folder_tells_its_distribution() {
        assert_eq!(distro(r"\\wsl.localhost\Ubuntu\home\sam"), Some("Ubuntu"));
        assert_eq!(distro(r"\\wsl$\Debian"), Some("Debian"));
        assert_eq!(distro("//WSL.localhost/Ubuntu/home"), Some("Ubuntu"));
        assert_eq!(distro(r"\\wsl.localhost\"), None);
        assert_eq!(distro(r"\\server\share\wsl$"), None);
        assert_eq!(distro(r"C:\work\switchbay"), None);
        assert_eq!(distro("/home/sam"), None);
    }

    #[test]
    fn the_form_follows_the_folder() {
        let mut app = App::default();
        app.model = crate::sample::model(1_800_000_000_000);
        app.write("launch.folder", r"C:\work\switchbay");
        assert_eq!(app.launch_agent().map(|a| a.agent), Some(AgentId::Claude));

        app.run_on(Some("Debian"));
        assert_eq!(app.written("launch.folder"), r"\\wsl.localhost\Debian\");
        assert!(app.launch_agent().is_none());
        let guest = app.model.distros[0].guest.clone().expect("a looked in one");
        let codex = guest
            .agents
            .into_iter()
            .filter(|a| a.agent == AgentId::Codex);
        let home = r"\\wsl.localhost\Debian\home\sam";
        let found = WslInspectResult {
            home: home.into(),
            agents: codex.collect(),
        };
        app.looked_in("Debian", Ok(found));
        assert_eq!(app.written("launch.folder"), home);
        assert_eq!(app.launch_agent().map(|a| a.agent), Some(AgentId::Codex));

        app.run_on(None);
        assert_eq!(distro(&app.written("launch.folder")), None);
        assert_eq!(app.launch_agent().map(|a| a.agent), Some(AgentId::Claude));
    }

    #[test]
    fn a_distribution_that_fails_says_why() {
        let mut app = App::default();
        app.model = crate::sample::model(1_800_000_000_000);
        app.run_on(Some("Debian"));
        app.looked_in("Debian", Err("It did not start.".into()));
        let folder = app.written("launch.folder");
        let why = app.model.distro(&folder).and_then(|d| d.error.clone());
        assert_eq!(
            why.as_deref(),
            Some("Could not look in Debian. It did not start.")
        );
        app.look_in(&folder);
        assert!(app.model.distro(&folder).is_some_and(|d| !d.looking));
        app.model.look_again();
        app.look_in(&folder);
        assert!(app.model.distro(&folder).is_some_and(|d| d.looking));
    }
}
