//! Profiles: which account and settings folder each agent uses in a session.

use std::collections::HashMap;

use rune::Tx;
use sb_protocol::{AgentId, AuthStatus, Profile, ProfileAuthStatusResult, ProfileResult};
use serde_json::{Value, json};

use crate::app::{App, Dialog, read};
use crate::model::agent_id;

/// The colours offered for a profile.
pub const COLORS: [(&str, &str); 8] = [
    ("#C9A227", "Gold"),
    ("#C2603A", "Rust"),
    ("#B4476B", "Rose"),
    ("#8059B0", "Plum"),
    ("#3E6FB5", "Blue"),
    ("#2F8582", "Teal"),
    ("#4F8A46", "Green"),
    ("#8A8A8A", "Grey"),
];

#[derive(Default)]
pub struct Accounts {
    /// The profile being changed, or `None` for a new one.
    pub editing: Option<String>,
    pub color: String,
    /// Makes the folders that do not exist yet.
    pub create: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// How each profile's agents are signed in, by profile, once a person asked.
    pub signed: HashMap<String, Vec<AuthStatus>>,
    pub checking: Option<String>,
}

/// Whether Antigravity's sign-in says anything about this profile. It has one for the whole
/// computer, unless the profile brings a credentials file.
pub fn own_antigravity(profile: &Profile) -> bool {
    profile.is_default || profile.agy_adc_file.is_some()
}

fn is_name(word: &str) -> bool {
    let mut letters = word.chars();
    letters
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && letters.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl App {
    /// Opens the form for a profile, or for a new one.
    pub fn open_profile(&mut self, id: Option<String>, tx: &mut Tx) {
        let saved = id.as_deref().and_then(|id| self.model.profile(id)).cloned();
        let keep = saved.as_ref().and_then(|p| p.keep_env.clone());
        let text = |field: fn(&Profile) -> Option<&String>| {
            let saved = saved.as_ref().and_then(field);
            saved.cloned().unwrap_or_default()
        };
        let fields = [
            ("profile.name", text(|p| Some(&p.name))),
            ("profile.claude", text(|p| p.claude_config_dir.as_ref())),
            ("profile.codex", text(|p| p.codex_home.as_ref())),
            ("profile.gemini", text(|p| p.gemini_cli_home.as_ref())),
            ("profile.agy", text(|p| p.agy_adc_file.as_ref())),
            ("profile.keep", keep.unwrap_or_default().join(", ")),
        ];
        for (field, text) in &fields {
            self.write(field, text);
        }
        let form = &mut self.accounts;
        form.color = saved.map_or_else(|| COLORS[0].0.into(), |p| p.color);
        form.create = true;
        form.busy = false;
        form.error = None;
        form.editing = id;
        self.dialog = Some(Dialog::Profile);
        tx.focus_when_shown("profile.name", false);
    }

    /// What the form asks for, or what is wrong with it.
    fn profile_params(&self) -> Result<Value, String> {
        let name = self.written("profile.name");
        if name.is_empty() {
            return Err("Enter a name.".into());
        }
        let keep = self.written("profile.keep");
        let keep: Vec<_> = keep
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|word| !word.is_empty())
            .collect();
        // A value pasted here by mistake must not end up in the database.
        if !keep.iter().all(|word| is_name(word)) {
            return Err("Enter variable names only, without their values.".into());
        }
        let mut params = json!({ "name": name, "color": self.accounts.color, "keepEnv": keep });
        for (name, field) in [
            ("claudeConfigDir", "profile.claude"),
            ("codexHome", "profile.codex"),
            ("geminiCliHome", "profile.gemini"),
        ] {
            let folder = self.written(field);
            if !folder.is_empty() {
                params[name] = folder.into();
            }
        }
        let file = self.written("profile.agy");
        match &self.accounts.editing {
            // An empty file name takes the file away again.
            Some(id) => {
                params["profileId"] = id.clone().into();
                params["agyAdcFile"] = file.into();
            }
            None => {
                params["createDirs"] = self.accounts.create.into();
                if !file.is_empty() {
                    params["agyAdcFile"] = file.into();
                }
            }
        }
        Ok(params)
    }

    pub fn save_profile(&mut self) {
        if self.accounts.busy {
            return;
        }
        let params = match self.profile_params() {
            Ok(params) => params,
            Err(why) => {
                self.accounts.error = Some(why);
                return;
            }
        };
        self.accounts.busy = true;
        self.accounts.error = None;
        let method = match self.accounts.editing {
            Some(_) => "profile.update",
            None => "profile.create",
        };
        self.ask(method, params, |app, answer, _| {
            app.accounts.busy = false;
            match read::<ProfileResult>(answer) {
                Ok(_) => {
                    if matches!(app.dialog, Some(Dialog::Profile)) {
                        app.dialog = None;
                    }
                    app.load("profile.list");
                }
                Err(why) => app.accounts.error = Some(why),
            }
        });
    }

    pub fn remove_profile(&mut self, id: &str) {
        let params = json!({ "profileId": id, "deleteDirs": false });
        self.ask("profile.delete", params, |app, answer, _| match answer {
            Ok(_) => app.load("profile.list"),
            Err(failure) => app.warn(failure.message),
        });
    }

    pub fn check_sign_in(&mut self, id: &str) {
        if self.accounts.checking.is_some() {
            return;
        }
        self.accounts.checking = Some(id.to_owned());
        self.ask(
            "profile.authStatus",
            json!({ "profileId": id }),
            |app, answer, _| {
                app.accounts.checking = None;
                match read::<ProfileAuthStatusResult>(answer) {
                    Ok(result) => {
                        let statuses = result.statuses;
                        app.accounts.signed.insert(result.profile_id, statuses);
                    }
                    Err(why) => app.warn(why),
                }
            },
        );
    }

    /// Signing in happens in the agent itself, in a session that uses the profile.
    pub fn sign_in(&mut self, profile: &str, agent: AgentId, tx: &mut Tx) {
        self.open_launch(None, tx);
        self.set_agent(agent_id(agent).into());
        self.launch.profile = Some(profile.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_keeps_names_of_variables_and_never_a_value() {
        let mut app = App::default();
        app.write("profile.name", " Work ");
        app.write("profile.keep", "ANTHROPIC_API_KEY=abc");
        assert!(app.profile_params().is_err());
        app.write("profile.keep", "ANTHROPIC_API_KEY, _B2");
        let params = app.profile_params().expect("fine");
        assert_eq!(params["name"], "Work");
        assert_eq!(params["keepEnv"], json!(["ANTHROPIC_API_KEY", "_B2"]));
        assert_eq!(params.get("agyAdcFile"), None, "none for a new profile");
        app.accounts.editing = Some("prf_2".into());
        let params = app.profile_params().expect("fine");
        assert_eq!(params["agyAdcFile"], "", "an empty one clears it");
    }
}
