//! Custom commands: any command line in a session's terminal.

use rune::Tx;
use sb_protocol::{AgentId, AgentInfo, AgentSupport, ConfigResult};
use serde_json::{Map, Value, json};

use crate::app::{App, Dialog, read};
use crate::model::Model;

/// Known command lines to start a preset from, by command and name.
pub const KNOWN: [(&str, &str); 5] = [
    ("opencode", "OpenCode"),
    ("aider", "Aider"),
    ("copilot", "GitHub Copilot CLI"),
    ("amp", "Amp"),
    ("qwen", "Qwen Code"),
];

#[derive(Default)]
pub struct PresetForm {
    /// The preset being changed, or `None` for a new one.
    pub editing: Option<String>,
    pub enabled: bool,
    pub busy: bool,
    pub error: Option<String>,
}

pub fn preset_id(preset: &Value) -> &str {
    preset["id"].as_str().unwrap_or_default()
}

/// The name a preset goes by.
pub fn preset_name(preset: &Value) -> &str {
    let name = preset["display_name"].as_str();
    name.filter(|name| !name.is_empty())
        .unwrap_or_else(|| preset_id(preset))
}

fn words<'a>(preset: &'a Value, list: &str) -> impl Iterator<Item = &'a str> {
    let all = preset[list].as_array().into_iter().flatten();
    all.filter_map(Value::as_str)
}

fn lines(text: &str) -> Vec<&str> {
    let lines = text.lines().map(str::trim);
    lines.filter(|line| !line.is_empty()).collect()
}

/// What a session of this preset can do besides running.
pub fn features(preset: &Value) -> String {
    let resume = words(preset, "resume_args").next().is_some();
    let prompt = words(preset, "initial_prompt_args").next().is_some();
    let patterns = words(preset, "prompt_patterns").count();
    let parts = [
        resume.then(|| "can resume".to_owned()),
        prompt.then(|| "takes handoffs".to_owned()),
        (patterns > 0).then(|| {
            let s = if patterns == 1 { "" } else { "s" };
            format!("{patterns} prompt pattern{s}")
        }),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    parts.join(", ")
}

/// What is known about the program behind a preset.
pub fn found(preset: &Value, agent: Option<&AgentInfo>) -> String {
    if preset["enabled"] == false {
        return "Off".into();
    }
    let Some(agent) = agent else {
        return "Not looked for yet".into();
    };
    if agent.supported == AgentSupport::NotInstalled {
        return "Not found on this computer".into();
    }
    match &agent.version {
        Some(version) => format!("Found, version {version}"),
        None => "Found, but it does not tell its version".into(),
    }
}

impl Model {
    pub fn presets(&self) -> &[Value] {
        let all = self.setting("generic.presets").and_then(Value::as_array);
        all.map_or(&[], Vec::as_slice)
    }

    fn preset(&self, id: &str) -> Option<&Value> {
        self.presets().iter().find(|p| preset_id(p) == id)
    }

    pub fn preset_agent(&self, id: &str) -> Option<&AgentInfo> {
        let own =
            |a: &&AgentInfo| a.agent == AgentId::Generic && a.preset_id.as_deref() == Some(id);
        self.agents.iter().find(own)
    }
}

impl App {
    /// Opens the form for a preset, or for a new one that may start from a known command.
    pub fn open_preset(&mut self, editing: Option<String>, known: Option<usize>, tx: &mut Tx) {
        let blank = known.map_or(json!({}), |n| {
            let (command, name) = KNOWN[n];
            json!({ "id": command, "display_name": name, "command": command })
        });
        let saved = editing.as_deref().and_then(|id| self.model.preset(id));
        let preset = saved.cloned().unwrap_or(blank);
        for name in ["id", "display_name", "command"] {
            self.write(
                &format!("preset.{name}"),
                preset[name].as_str().unwrap_or(""),
            );
        }
        for name in [
            "args",
            "resume_args",
            "initial_prompt_args",
            "prompt_patterns",
        ] {
            let all: Vec<_> = words(&preset, name).collect();
            self.write(&format!("preset.{name}"), &all.join("\n"));
        }
        let env = preset["env"].as_object().into_iter().flatten();
        let env: Vec<_> = env
            .map(|(name, value)| format!("{name}={}", value.as_str().unwrap_or_default()))
            .collect();
        self.write("preset.env", &env.join("\n"));
        self.preset = PresetForm {
            enabled: preset["enabled"] != false,
            editing,
            ..PresetForm::default()
        };
        self.dialog = Some(Dialog::Preset);
        tx.focus_when_shown("preset.id", false);
    }

    /// The preset in the form, or what is wrong with it. The daemon checks the rest.
    fn written_preset(&self) -> Result<Value, String> {
        let id = self.written("preset.id");
        if id.is_empty() {
            return Err("Enter an ID.".into());
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        if !id.chars().all(plain) {
            return Err("An ID has only letters, digits, dots, dashes and underscores.".into());
        }
        let own = self.preset.editing.as_deref();
        let taken = |p: &Value| preset_id(p).eq_ignore_ascii_case(&id) && Some(preset_id(p)) != own;
        if self.model.presets().iter().any(taken) {
            return Err(format!("There is already a preset with the ID {id}."));
        }
        let command = self.written("preset.command");
        if command.is_empty() {
            return Err("Enter the command to run.".into());
        }
        let first = self.written("preset.initial_prompt_args");
        if !first.is_empty() && !first.contains("{prompt}") {
            return Err("The first message arguments must contain {prompt}.".into());
        }
        let env_text = self.written("preset.env");
        let mut env = Map::new();
        for line in lines(&env_text) {
            match line.split_once('=') {
                Some((name, value)) if !name.trim().is_empty() => {
                    env.insert(name.trim().to_owned(), value.into());
                }
                _ => return Err(format!("Write the variable {line} as NAME=value.")),
            }
        }
        // Spaces around a pattern can be part of it.
        let patterns = self.fields.get("preset.prompt_patterns");
        let patterns = patterns.map_or("", |f| f.text.as_str()).lines();
        let patterns: Vec<_> = patterns.filter(|p| !p.trim().is_empty()).collect();
        let name = self.written("preset.display_name");
        Ok(json!({
            "display_name": if name.is_empty() { id.clone() } else { name },
            "id": id,
            "command": command,
            "args": lines(&self.written("preset.args")),
            "resume_args": lines(&self.written("preset.resume_args")),
            "initial_prompt_args": lines(&first),
            "env": env,
            "prompt_patterns": patterns,
            "enabled": self.preset.enabled,
        }))
    }

    pub fn save_preset(&mut self) {
        if self.preset.busy {
            return;
        }
        let preset = match self.written_preset() {
            Ok(preset) => preset,
            Err(why) => {
                self.preset.error = Some(why);
                return;
            }
        };
        let mut presets = self.model.presets().to_vec();
        let own = self.preset.editing.as_deref();
        match presets.iter_mut().find(|p| Some(preset_id(p)) == own) {
            Some(old) => *old = preset,
            None => presets.push(preset),
        }
        self.preset.busy = true;
        self.preset.error = None;
        self.set_presets(&presets);
    }

    pub fn switch_preset(&mut self, id: &str, on: bool) {
        let mut presets = self.model.presets().to_vec();
        if let Some(preset) = presets.iter_mut().find(|p| preset_id(p) == id) {
            preset["enabled"] = on.into();
        }
        self.set_presets(&presets);
    }

    pub fn remove_preset(&mut self, id: &str) {
        let mut presets = self.model.presets().to_vec();
        presets.retain(|p| preset_id(p) != id);
        self.set_presets(&presets);
    }

    fn set_presets(&self, presets: &[Value]) {
        let params = json!({ "patch": { "generic": { "presets": presets } } });
        self.ask("config.set", params, |app, answer, _| {
            let form = matches!(app.dialog, Some(Dialog::Preset)) && app.preset.busy;
            app.preset.busy = false;
            match read::<ConfigResult>(answer) {
                Ok(result) => {
                    app.model.config = result.config;
                    if form {
                        app.dialog = None;
                    }
                    app.say("Saved. Presets change once the daemon restarts.");
                }
                Err(why) if form => app.preset.error = Some(why),
                Err(why) => app.warn(why),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_is_read_from_its_fields() {
        let mut app = App::default();
        app.model.config = json!({ "generic": { "presets": [{ "id": "aider" }] } });
        app.preset.enabled = true;
        let refused = |app: &App| app.written_preset().expect_err("refused");
        app.write("preset.id", "Aider");
        assert!(refused(&app).contains("already"));
        app.write("preset.id", "my tool");
        assert!(refused(&app).contains("letters"));
        app.write("preset.id", "my-tool");
        assert!(refused(&app).contains("command"));
        app.write("preset.command", "tool.exe");
        app.write("preset.initial_prompt_args", "--message");
        assert!(refused(&app).contains("{prompt}"));
        app.write("preset.initial_prompt_args", "--message\n{prompt}\n");
        app.write("preset.env", "NO_COLOR");
        assert!(refused(&app).contains("NAME=value"));
        app.write("preset.env", "A=1=2\n");
        app.write("preset.prompt_patterns", "^> \n\n");
        let preset = app.written_preset().expect("fine");
        let expected = json!({
            "id": "my-tool", "display_name": "my-tool", "command": "tool.exe", "args": [],
            "resume_args": [], "initial_prompt_args": ["--message", "{prompt}"],
            "env": { "A": "1=2" }, "prompt_patterns": ["^> "], "enabled": true,
        });
        assert_eq!(preset, expected);
        // What the window writes is what the daemon reads.
        serde_json::from_value::<sb_config::GenericPreset>(preset).expect("a preset");
    }
}
