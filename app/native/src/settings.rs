//! The daemon's settings: what each one means, and how a change to them is sent.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::app::{App, read};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Settings,
    Profiles,
    Presets,
    Diagnostics,
}

/// How a setting is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    /// A number and its unit.
    Number(&'static str),
    Text,
    /// Text of several lines.
    Long,
    /// One entry on each line.
    List,
    Json,
    Choice(&'static [(&'static str, &'static str)]),
}

pub struct Setting {
    pub key: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub kind: Kind,
}

pub struct Section {
    pub title: &'static str,
    pub blurb: &'static str,
    /// Timings, retention and other things most people never need.
    pub advanced: bool,
    pub settings: &'static [Setting],
}

/// What was changed on the settings page and not saved yet. Text is in `App::fields`.
#[derive(Default)]
pub struct Draft {
    pub chosen: BTreeMap<&'static str, Value>,
    pub advanced: bool,
    pub busy: bool,
    pub error: Option<String>,
}

const fn set(key: &'static str, title: &'static str, hint: &'static str, kind: Kind) -> Setting {
    Setting {
        key,
        title,
        hint,
        kind,
    }
}

use Kind::{Bool, Choice, Json, List, Long, Number, Text};

const USE: &str = "Use this agent";
const PATH: &str = "Program path";
const FIND: &str = "Leave empty to find it automatically.";
const ENV: &str = "Extra environment variables";
const ENV_HINT: &str =
    "A JSON object such as {\"NAME\": \"value\"}. Credentials cannot be set here.";
const NODE: &str = "Keep NODE_OPTIONS";
const NODE_HINT: &str = "Pass your NODE_OPTIONS through to the agent.";

pub const SECTIONS: &[Section] = &[
    Section {
        title: "General",
        blurb: "The background service and language.",
        advanced: false,
        settings: &[
            set(
                "general.start_daemon_at_login",
                "Start the background service when I sign in",
                "Lets sessions and quota tracking run before you open the window.",
                Bool,
            ),
            set(
                "general.daemon_idle_exit_s",
                "Stop the background service when idle",
                "How long the service waits with nothing running before it exits.",
                Number("seconds"),
            ),
            set(
                "general.language",
                "Language",
                "Interface language code.",
                Text,
            ),
        ],
    },
    Section {
        title: "Terminal",
        blurb: "How the terminal panes look and behave.",
        advanced: false,
        settings: &[
            set(
                "terminal.font_family",
                "Font",
                "A font installed on this computer, with fallbacks.",
                Text,
            ),
            set(
                "terminal.font_size",
                "Font size",
                "Between 6 and 72.",
                Number("px"),
            ),
            set(
                "terminal.theme",
                "Color scheme",
                "Use follow-app to match Switchbay, or a preset name.",
                Text,
            ),
            set(
                "terminal.scrollback_lines",
                "Scrollback",
                "Lines kept above the visible screen.",
                Number("lines"),
            ),
            set(
                "terminal.persist_scrollback",
                "Keep scrollback after a session ends",
                "Lets you read an old session. Costs disk space.",
                Bool,
            ),
            set(
                "terminal.raw_ring_bytes",
                "Output buffer",
                "Recent raw output kept per session so a window can reconnect and redraw.",
                Number("bytes"),
            ),
            set(
                "terminal.max_live_terminals",
                "Most live terminals at once",
                "Between 1 and 32.",
                Number(""),
            ),
            set(
                "terminal.confirm_paste_chars",
                "Ask before large pastes",
                "Pastes longer than this need a confirmation.",
                Number("characters"),
            ),
            set(
                "terminal.passthrough_chords",
                "Keys that go to the program",
                "Shortcuts Switchbay leaves alone inside a terminal, one on each line.",
                List,
            ),
            set(
                "terminal.shift_enter",
                "Shift+Enter for each agent",
                "One of lf, esc_cr, cr or backslash_cr for each agent.",
                Json,
            ),
        ],
    },
    Section {
        title: "Notifications",
        blurb: "Windows toasts and the global shortcut.",
        advanced: false,
        settings: &[
            set(
                "notifications.enabled",
                "Show Windows notifications",
                "",
                Bool,
            ),
            set(
                "notifications.on_done",
                "Notify when a session finishes",
                "",
                Bool,
            ),
            set(
                "notifications.global_jump_hotkey",
                "Global shortcut: jump to the next waiting session",
                "Works from any app. Leave empty to turn it off.",
                Text,
            ),
        ],
    },
    Section {
        title: "Approvals",
        blurb: "How long an approval waits for you.",
        advanced: false,
        settings: &[
            set(
                "approvals.timeout_s",
                "Approval timeout",
                "How long an approval waits for you before it is marked timed out, 15 to 600.",
                Number("seconds"),
            ),
            set(
                "approvals.sequential_hold_s",
                "Hold time for Claude approvals",
                "How long a request is held while Claude Code's own dialog may still be waiting, \
                 5 to 60.",
                Number("seconds"),
            ),
            set(
                "approvals.hold_without_ui",
                "Keep waiting when no window is open",
                "Otherwise the question goes straight back to the agent's own prompt.",
                Bool,
            ),
        ],
    },
    Section {
        title: "Quota",
        blurb: "When Switchbay warns and offers a handoff.",
        advanced: false,
        settings: &[
            set(
                "quota.warn_percent",
                "Warn me at",
                "The usage level that shows “Near limit”.",
                Number("%"),
            ),
            set(
                "quota.handoff_percent",
                "Offer a handoff at",
                "The usage level that suggests moving the task to another agent.",
                Number("%"),
            ),
        ],
    },
    Section {
        title: "Handoff",
        blurb: "Moving a task from one agent to another.",
        advanced: false,
        settings: &[
            set(
                "handoff.offer_on_done",
                "Offer a handoff when a session finishes",
                "",
                Bool,
            ),
            set(
                "handoff.auto_exclude",
                "Keep handoff files out of git without asking",
                "Adds /.switchbay/ to .git/info/exclude in the repository.",
                Bool,
            ),
            set(
                "handoff.auto_complete_on_done",
                "Mark the handoff complete when the new session finishes",
                "",
                Bool,
            ),
            set(
                "handoff.launch_prompt",
                "First message to the next agent",
                "Placeholders such as {handoffId} are filled in for you.",
                Long,
            ),
            set(
                "handoff.summary_prompt",
                "Summary request to the source agent",
                "",
                Long,
            ),
        ],
    },
    Section {
        title: "Updates",
        blurb: "Checking GitHub for new Switchbay releases.",
        advanced: false,
        settings: &[
            set(
                "updates.check",
                "Check GitHub for new releases",
                "The only network call Switchbay makes by itself.",
                Bool,
            ),
            set(
                "updates.channel",
                "Release channel",
                "",
                Choice(&[("stable", "Stable"), ("beta", "Beta")]),
            ),
        ],
    },
    Section {
        title: "Claude Code",
        blurb: "",
        advanced: true,
        settings: &[
            set("agents.claude.enabled", USE, "", Bool),
            set("agents.claude.path", PATH, FIND, Text),
            set("agents.claude.env", ENV, ENV_HINT, Json),
            set(
                "agents.claude.hooks_transport",
                "Hook delivery",
                "How Claude Code reports events.",
                Choice(&[
                    ("auto", "Automatic"),
                    ("http", "Local HTTP"),
                    ("command", "Command"),
                ]),
            ),
            set(
                "agents.claude.agents_json",
                "Read the session registry",
                "Fallback source of state for Claude Code.",
                Bool,
            ),
            set(
                "agents.claude.agents_json_interval_s",
                "Registry refresh",
                "How often the registry is read.",
                Number("seconds"),
            ),
            set("agents.claude.keep_node_options", NODE, NODE_HINT, Bool),
        ],
    },
    Section {
        title: "Codex",
        blurb: "",
        advanced: true,
        settings: &[
            set("agents.codex.enabled", USE, "", Bool),
            set("agents.codex.path", PATH, FIND, Text),
            set("agents.codex.env", ENV, ENV_HINT, Json),
            set(
                "agents.codex.integration",
                "Integration",
                "",
                Choice(&[("app_server", "App server"), ("tui", "Terminal only")]),
            ),
            set(
                "agents.codex.allow_unpinned_app_server",
                "Use the app server with untested Codex versions",
                "",
                Bool,
            ),
            set("agents.codex.keep_node_options", NODE, NODE_HINT, Bool),
        ],
    },
    Section {
        title: "Antigravity CLI",
        blurb: "",
        advanced: true,
        settings: &[
            set("agents.agy.enabled", USE, "", Bool),
            set("agents.agy.path", PATH, FIND, Text),
            set("agents.agy.env", ENV, ENV_HINT, Json),
            set(
                "agents.agy.integration",
                "Integration",
                "",
                Choice(&[
                    ("tui", "Terminal only"),
                    ("tui+hooks", "Terminal and hooks"),
                ]),
            ),
            set(
                "agents.agy.osc7501",
                "Terminal status signal (OSC 7501)",
                "",
                Choice(&[("auto", "Automatic"), ("force", "Always on")]),
            ),
        ],
    },
    Section {
        title: "Gemini CLI",
        blurb: "",
        advanced: true,
        settings: &[
            set("agents.gemini.enabled", USE, "", Bool),
            set("agents.gemini.path", PATH, FIND, Text),
            set("agents.gemini.env", ENV, ENV_HINT, Json),
            set(
                "agents.gemini.tool_hooks",
                "Hook every tool call",
                "More detail in the timeline, but slower.",
                Bool,
            ),
            set("agents.gemini.keep_node_options", NODE, NODE_HINT, Bool),
        ],
    },
    Section {
        title: "State detection",
        blurb: "How long each sign of what an agent is doing counts.",
        advanced: true,
        settings: &[
            set(
                "state.starting_timeout_s",
                "Starting timeout",
                "How long a new session may stay “Starting”.",
                Number("seconds"),
            ),
            set(
                "state.override_grace_ms",
                "Override grace",
                "The pause before a heuristic can replace a state that a hook reported.",
                Number("ms"),
            ),
            set(
                "state.hint_ttl_s",
                "Hint lifetime",
                "How long a hint from the screen stays valid.",
                Number("seconds"),
            ),
            set(
                "state.heuristic_working_ttl_ms",
                "Working lifetime",
                "How long output counts as “Working”.",
                Number("ms"),
            ),
            set(
                "state.heuristic_quiet_ms",
                "Quiet time",
                "Quiet time before a session counts as idle.",
                Number("ms"),
            ),
            set(
                "state.working_unknown_after_s",
                "Working too long",
                "A session that stays “Working” this long is shown as unknown.",
                Number("seconds"),
            ),
            set(
                "state.stale_badge_after_s",
                "Stale after",
                "When the “stale” badge appears.",
                Number("seconds"),
            ),
        ],
    },
    Section {
        title: "Privacy",
        blurb: "What stays in Switchbay's own database on this computer.",
        advanced: true,
        settings: &[
            set(
                "privacy.store_prompts",
                "Remember prompts in the timeline",
                "Off by default. Prompts are never sent anywhere.",
                Bool,
            ),
            set(
                "privacy.store_raw_payloads",
                "Keep full hook payloads",
                "For debugging only. Makes the database larger.",
                Bool,
            ),
            set(
                "privacy.redact_patterns",
                "Extra patterns to redact",
                "Regular expressions added to the built-in ones, one on each line.",
                List,
            ),
        ],
    },
    Section {
        title: "Keeping history",
        blurb: "",
        advanced: true,
        settings: &[
            set(
                "retention.timeline_days",
                "Timeline events",
                "",
                Number("days"),
            ),
            set("retention.claims_days", "Quota claims", "", Number("days")),
            set(
                "retention.transitions_days",
                "State changes",
                "",
                Number("days"),
            ),
            set("retention.approvals_days", "Approvals", "", Number("days")),
            set("retention.quota_days", "Quota samples", "", Number("days")),
            set(
                "retention.inventory_keep",
                "Inventory snapshots kept",
                "For each agent, profile and repository.",
                Number(""),
            ),
            set(
                "retention.footprint_days",
                "Footprint checks",
                "",
                Number("days"),
            ),
            set(
                "retention.removed_sessions_days",
                "Removed sessions",
                "How long a removed session can be restored.",
                Number("days"),
            ),
            set(
                "retention.scrollback_days",
                "Saved scrollback",
                "",
                Number("days"),
            ),
        ],
    },
    Section {
        title: "Logging",
        blurb: "",
        advanced: true,
        settings: &[
            set(
                "logging.level",
                "Log detail",
                "",
                Choice(&[
                    ("error", "Errors only"),
                    ("warn", "Warnings"),
                    ("info", "Normal"),
                    ("debug", "Debug"),
                    ("trace", "Trace"),
                ]),
            ),
            set("logging.max_files", "Log files kept", "", Number("")),
        ],
    },
    Section {
        title: "Launching programs",
        blurb: "",
        advanced: true,
        settings: &[
            set(
                "launcher.npm_shim_mode",
                "npm launchers",
                "How agents installed through npm are started.",
                Choice(&[("auto", "Automatic"), ("cmd", "Always through cmd.exe")]),
            ),
            set(
                "launcher.extra_search_dirs",
                "Extra folders to find agents in",
                "One on each line.",
                List,
            ),
        ],
    },
    Section {
        title: "Footprint checks",
        blurb: "",
        advanced: true,
        settings: &[
            set(
                "footprint.auto_check",
                "Check what a session changed outside its folder",
                "",
                Bool,
            ),
            set(
                "footprint.extra_watch_paths",
                "Extra paths to watch",
                "One on each line.",
                List,
            ),
        ],
    },
];

pub fn field(key: &str) -> String {
    format!("set.{key}")
}

fn lines(text: &str) -> Vec<&str> {
    let lines = text.lines().map(str::trim);
    lines.filter(|line| !line.is_empty()).collect()
}

/// A setting as it is written in its field.
fn shown(kind: Kind, value: &Value) -> String {
    match (kind, value) {
        (List, Value::Array(all)) => {
            let all: Vec<_> = all.iter().filter_map(Value::as_str).collect();
            all.join("\n")
        }
        (Json, value) => serde_json::to_string_pretty(value).unwrap_or_default(),
        (_, Value::String(text)) => text.clone(),
        (_, value) => value.to_string(),
    }
}

/// A field read back as a setting, or what is wrong with it.
fn parsed(setting: &Setting, text: &str) -> Result<Value, String> {
    match setting.kind {
        Number(_) => {
            let text = text.trim();
            let whole = text.parse::<i64>().map(Value::from).ok();
            let number = whole.or_else(|| {
                let number = text.parse::<f64>().ok()?;
                serde_json::Number::from_f64(number).map(Value::from)
            });
            number.ok_or_else(|| format!("{} needs a number.", setting.title))
        }
        List => Ok(json!(lines(text))),
        Json => {
            let value = serde_json::from_str(text).ok();
            let value = value.filter(Value::is_object);
            value.ok_or_else(|| format!("{} needs a valid JSON object.", setting.title))
        }
        Long => Ok(text.into()),
        Text | Bool | Choice(_) => Ok(text.trim().into()),
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < f64::EPSILON,
        _ => a == b,
    }
}

/// Puts a value at its dotted path. In a patch, what an object lost has to be named as null.
fn place(patch: &mut Value, key: &str, was: &Value, mut value: Value) {
    if let (Some(was), Some(value)) = (was.as_object(), value.as_object_mut()) {
        for name in was.keys() {
            value.entry(name.clone()).or_insert(Value::Null);
        }
    }
    let mut at = patch;
    for part in key.split('.') {
        if !at.is_object() {
            *at = Value::Object(Map::new());
        }
        at = &mut at[part];
    }
    *at = value;
}

impl App {
    /// Fills the page from the daemon's settings and forgets what was not saved.
    pub fn open_settings(&mut self) {
        self.draft = Draft {
            advanced: self.draft.advanced,
            ..Draft::default()
        };
        for setting in SECTIONS.iter().flat_map(|s| s.settings) {
            if matches!(setting.kind, Bool | Choice(_)) {
                continue;
            }
            let value = self.model.setting(setting.key).unwrap_or(&Value::Null);
            let text = shown(setting.kind, value);
            self.write(&field(setting.key), &text);
        }
    }

    /// What a setting is now, unsaved changes included.
    #[must_use]
    pub fn chosen(&self, key: &str) -> Option<&Value> {
        let draft = self.draft.chosen.get(key);
        draft.or_else(|| self.model.setting(key))
    }

    /// The settings that differ from the daemon's, each read or refused.
    #[must_use]
    pub fn unsaved(&self) -> Vec<(&'static Setting, Result<Value, String>)> {
        let mut unsaved = Vec::new();
        for setting in SECTIONS.iter().flat_map(|s| s.settings) {
            let Some(is) = self.model.setting(setting.key) else {
                continue;
            };
            let value = if matches!(setting.kind, Bool | Choice(_)) {
                self.draft.chosen.get(setting.key).cloned()
            } else {
                let text = self.fields.get(&field(setting.key)).map(|f| &f.text);
                match text.map(|text| parsed(setting, text)) {
                    Some(Err(why)) => {
                        unsaved.push((setting, Err(why)));
                        continue;
                    }
                    Some(Ok(value)) => Some(value),
                    None => None,
                }
            };
            if let Some(value) = value.filter(|value| !same(value, is)) {
                unsaved.push((setting, Ok(value)));
            }
        }
        unsaved
    }

    pub fn save_settings(&mut self) {
        let mut patch = json!({});
        for (setting, value) in self.unsaved() {
            match value {
                Ok(value) => {
                    let was = self.model.setting(setting.key).unwrap_or(&Value::Null);
                    place(&mut patch, setting.key, was, value);
                }
                Err(why) => {
                    self.draft.error = Some(why);
                    return;
                }
            }
        }
        if self.draft.busy || patch == json!({}) {
            return;
        }
        self.draft.busy = true;
        self.draft.error = None;
        self.ask("config.set", json!({ "patch": patch }), |app, answer, _| {
            app.draft.busy = false;
            match read::<sb_protocol::ConfigResult>(answer) {
                Ok(result) => {
                    app.model.config = result.config;
                    app.open_settings();
                    app.configured();
                    app.say("Saved. Some settings take effect after the daemon restarts.");
                }
                Err(why) => app.draft.error = Some(why),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(at: &Value, path: &str, found: &mut Vec<String>) {
        let known = SECTIONS.iter().flat_map(|s| s.settings);
        if known.into_iter().any(|s| s.key == path) {
            found.push(path.into());
        } else if let Some(object) = at.as_object() {
            for (name, value) in object {
                let path = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}.{name}")
                };
                leaves(value, &path, found);
            }
        } else {
            panic!("{path} has no place on the settings page");
        }
    }

    #[test]
    fn every_setting_of_the_daemon_has_its_place_and_nothing_else_does() {
        let mut config = crate::sample::config();
        let sections = config.as_object_mut().expect("an object");
        // The presets have a page of their own.
        sections.retain(|name, _| name != "generic" && name != "schema");
        let mut found = Vec::new();
        leaves(&config, "", &mut found);
        let known = SECTIONS.iter().map(|s| s.settings.len()).sum::<usize>();
        assert_eq!(found.len(), known);
    }

    #[test]
    fn only_what_changed_is_sent() {
        let mut app = App::default();
        app.model.config = crate::sample::config();
        app.model.config["agents"]["claude"]["env"] = json!({ "OLD": "1" });
        app.open_settings();
        assert!(app.unsaved().is_empty(), "opening changes nothing");
        app.write(&field("terminal.font_size"), " 15 ");
        app.write(&field("terminal.passthrough_chords"), "Ctrl+K\n\n Ctrl+F ");
        app.write(&field("agents.claude.env"), r#"{"NEW": "2"}"#);
        app.draft
            .chosen
            .insert("notifications.enabled", json!(true));
        let mut patch = json!({});
        for (setting, value) in app.unsaved() {
            let was = app.model.setting(setting.key).expect("a setting");
            place(&mut patch, setting.key, was, value.expect("a value"));
        }
        let expected = json!({
            "terminal": { "font_size": 15, "passthrough_chords": ["Ctrl+K", "Ctrl+F"] },
            "agents": { "claude": { "env": { "NEW": "2", "OLD": null } } },
        });
        assert_eq!(patch, expected);
    }

    #[test]
    fn a_word_where_a_number_belongs_is_refused_by_name() {
        let mut app = App::default();
        app.model.config = crate::sample::config();
        app.open_settings();
        app.write(&field("quota.warn_percent"), "lots");
        app.save_settings();
        assert_eq!(
            app.draft.error.as_deref(),
            Some("Warn me at needs a number.")
        );
        assert!(!app.draft.busy);
    }
}
