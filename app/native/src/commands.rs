//! What a person can do by name or by key.

use rune::Tx;
use sb_protocol::HandoffReason;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::app::{App, Dialog, Screen};
use crate::chat::Site;
use crate::context::Size;
use crate::keys;
use crate::settings::Tab;
use crate::shell::Order;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    New,
    Inbox,
    Palette,
    Waiting,
    Fleet,
    Next,
    Previous,
    Stop,
    Seen,
    HandOff,
    Handoffs,
    Timeline,
    Inventory,
    Settings,
    Diagnostics,
    FullScreen,
    /// A session by its place in the sidebar, from 1.
    Session(usize),
    Interrupt,
    CopyOrInterrupt,
    Copy,
    Paste,
    Find,
    Bigger,
    Smaller,
    ResetSize,
    ClaudeChat,
    ChatGptChat,
    CopyScreen,
    CopyProject,
    CopySmallProject,
    CopyLargeProject,
    Quit,
}

/// Chords that work everywhere, and those a terminal has for itself.
const EVERYWHERE: &[(&str, Action)] = &[
    ("Ctrl+Shift+J", Action::Waiting),
    ("Ctrl+Shift+N", Action::New),
    ("Ctrl+Shift+I", Action::Inbox),
    ("Ctrl+K", Action::Palette),
    ("Ctrl+Shift+F", Action::Fleet),
    ("Ctrl+Tab", Action::Next),
    ("Ctrl+Shift+Tab", Action::Previous),
    ("Ctrl+Shift+W", Action::Stop),
    ("Ctrl+Shift+M", Action::Seen),
    ("Ctrl+Shift+H", Action::HandOff),
    ("Ctrl+Shift+E", Action::Timeline),
    ("F11", Action::FullScreen),
    ("Ctrl+=", Action::Bigger),
    ("Ctrl++", Action::Bigger),
    ("Ctrl+Shift++", Action::Bigger),
    ("Ctrl+-", Action::Smaller),
    ("Ctrl+0", Action::ResetSize),
];
const TERMINAL: &[(&str, Action)] = &[
    ("Ctrl+C", Action::CopyOrInterrupt),
    ("Ctrl+Shift+C", Action::Copy),
    ("Ctrl+V", Action::Paste),
    ("Ctrl+Shift+V", Action::Paste),
    ("Shift+Insert", Action::Paste),
    ("Ctrl+F", Action::Find),
];

/// What the command palette offers, in order, and whether it needs an open session.
const COMMANDS: &[(Action, &str, bool)] = &[
    (Action::New, "New session", false),
    (Action::Waiting, "Go to the next session that waits", false),
    (Action::Inbox, "Open the inbox", false),
    (Action::Fleet, "Show all sessions", false),
    (Action::Handoffs, "Show handoffs", false),
    (Action::HandOff, "Hand this task to another agent", true),
    (Action::Timeline, "Show or hide the timeline", true),
    (
        Action::Inventory,
        "Show what each agent has installed",
        false,
    ),
    (Action::Settings, "Open settings", false),
    (Action::Diagnostics, "About and diagnostics", false),
    (Action::Next, "Next session", false),
    (Action::Previous, "Previous session", false),
    (Action::Seen, "Mark this session as seen", true),
    (Action::Interrupt, "Interrupt this session", true),
    (Action::Stop, "Stop this session", true),
    (Action::Find, "Find in this terminal", true),
    (Action::Copy, "Copy the selection", true),
    (Action::Paste, "Paste into this terminal", true),
    (Action::Bigger, "Larger terminal text", false),
    (Action::Smaller, "Smaller terminal text", false),
    (Action::ResetSize, "Reset the terminal text size", false),
    (Action::FullScreen, "Full screen on or off", false),
    (Action::ClaudeChat, "Open Claude chat", false),
    (Action::ChatGptChat, "Open ChatGPT chat", false),
    (Action::CopyScreen, "Copy this screen for a chat", true),
    (
        Action::CopyProject,
        "Copy project context for a chat, about 15k tokens",
        true,
    ),
    (
        Action::CopySmallProject,
        "Copy a small project context, about 4k tokens",
        true,
    ),
    (
        Action::CopyLargeProject,
        "Copy a large project context, about 60k tokens",
        true,
    ),
    (Action::Quit, "Quit Switchbay and end its sessions", false),
];

/// Commands whose shortcut a person can change.
pub const REBINDABLE: &[Action] = &[
    Action::New,
    Action::Waiting,
    Action::Inbox,
    Action::Palette,
    Action::Fleet,
    Action::Next,
    Action::Previous,
    Action::HandOff,
    Action::Timeline,
    Action::Seen,
    Action::Stop,
    Action::FullScreen,
];

/// Shortcuts a person chose in place of the usual ones.
pub type Own = [(Action, String)];

pub fn name_of(action: Action) -> &'static str {
    let known = COMMANDS.iter().find(|(a, ..)| *a == action);
    known.map_or("Commands", |(_, name, _)| name)
}

/// The first chord that does this, to show beside its name.
pub fn chord_of(own: &Own, action: Action) -> Option<String> {
    if let Action::Session(nth @ 1..=9) = action {
        return Some(format!("Ctrl+Shift+{nth}"));
    }
    if let Some((_, chord)) = own.iter().find(|(a, _)| *a == action) {
        return Some(chord.clone());
    }
    let mut known = EVERYWHERE.iter().chain(TERMINAL);
    let known = known.find(|(_, a)| *a == action);
    known.map(|(chord, _)| (*chord).to_owned())
}

/// Whether the letters of `query` appear in `name` in that order.
fn matches(name: &str, query: &str) -> bool {
    let mut letters = name.chars().flat_map(char::to_lowercase);
    let query = query.chars().filter(|c| !c.is_whitespace());
    query
        .flat_map(char::to_lowercase)
        .all(|wanted| letters.any(|letter| letter == wanted))
}

pub fn for_chord(own: &Own, chord: &str, in_terminal: bool) -> Option<Action> {
    if let Some((action, _)) = own.iter().find(|(_, c)| c == chord) {
        return Some(*action);
    }
    let terminal = if in_terminal { TERMINAL } else { &[] };
    let moved = |action: &Action| own.iter().any(|(a, _)| a == action);
    let mut known = terminal.iter().chain(EVERYWHERE);
    let known = known.find(|(c, action)| *c == chord && !moved(action));
    known.map(|(_, action)| *action).or_else(|| {
        let nth = chord.strip_prefix("Ctrl+Shift+")?.parse().ok()?;
        (1..=9).contains(&nth).then_some(Action::Session(nth))
    })
}

const FONT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=40.0;

impl App {
    /// Does what a key press outside a terminal stands for.
    pub fn shortcut(&mut self, event: &rune::KeyEvent, tx: &mut Tx) -> bool {
        // A dialog waits for its own answer first.
        if self.dialog.is_some() {
            return false;
        }
        if self.record(event) {
            return true;
        }
        let action = keys::chord(event);
        let action = action.and_then(|chord| for_chord(&self.prefs.keys, &chord, false));
        if let Some(action) = action {
            self.run(action, tx);
        }
        action.is_some()
    }

    pub fn run(&mut self, action: Action, tx: &mut Tx) {
        let open = self.open_session().map(str::to_owned);
        match action {
            Action::Waiting => {
                if let Some(id) = self.model.next_waiting(open.as_deref()) {
                    self.go(Screen::Session(id.to_owned()), tx);
                }
            }
            Action::New => self.open_launch(None, tx),
            Action::Inbox => self.go(Screen::Inbox, tx),
            Action::Palette => {
                self.fields.remove("palette");
                self.pick = 0;
                self.nav_open = false;
                self.menu = None;
                self.dialog = Some(Dialog::Palette);
            }
            Action::Fleet => self.go(Screen::Fleet, tx),
            Action::Handoffs => self.go(Screen::Handoffs, tx),
            Action::Inventory => self.go(Screen::Inventory, tx),
            Action::Settings => self.go(Screen::Settings(Tab::Settings), tx),
            Action::Diagnostics => self.go(Screen::Settings(Tab::Diagnostics), tx),
            Action::Next => self.step(1, tx),
            Action::Previous => self.step(-1, tx),
            Action::Session(nth) => {
                let listed = self.model.listed();
                let id = listed.get(nth - 1).map(|s| s.session_id.clone());
                if let Some(id) = id {
                    self.go(Screen::Session(id), tx);
                }
            }
            Action::FullScreen => tx.toggle_full_screen(),
            Action::Bigger => self.set_font_size(self.font_size() + 1.0),
            Action::Smaller => self.set_font_size(self.font_size() - 1.0),
            Action::ResetSize => self.zoom = 0.0,
            Action::ClaudeChat => self.shell.send(Order::Chat(Site::Claude)),
            Action::ChatGptChat => self.shell.send(Order::Chat(Site::ChatGpt)),
            Action::Quit => self.quit(tx),
            Action::Stop
            | Action::Seen
            | Action::HandOff
            | Action::Timeline
            | Action::Interrupt
            | Action::CopyOrInterrupt
            | Action::Copy
            | Action::Paste
            | Action::Find
            | Action::CopyScreen
            | Action::CopyProject
            | Action::CopySmallProject
            | Action::CopyLargeProject => {
                if let Some(id) = open {
                    self.run_in(action, &id, tx);
                }
            }
        }
    }

    /// Does what is about one session.
    pub fn run_in(&mut self, action: Action, id: &str, tx: &mut Tx) {
        match action {
            Action::Stop if self.model.session(id).is_some_and(|s| s.live) => {
                self.dialog = Some(Dialog::Stop {
                    session: id.to_owned(),
                });
            }
            // An ended session has nothing to stop.
            Action::Stop => {}
            Action::Seen => self.tell("session.markSeen", json!({ "sessionId": id })),
            Action::HandOff => self.open_handoff(id, HandoffReason::Manual),
            Action::Timeline => self.toggle_timeline(id),
            Action::Interrupt => self.interrupt(id),
            Action::CopyOrInterrupt => {
                if !self.copy(id, tx) {
                    self.send(id, vec![0x03]);
                }
            }
            Action::Copy => {
                self.copy(id, tx);
            }
            Action::Paste => {
                let id = id.to_owned();
                tx.read_clipboard(move |app: &mut App, content, _| {
                    app.paste(&id, content.text());
                });
            }
            Action::Find => self.open_find(id, tx),
            Action::CopyScreen => self.copy_screen(id),
            Action::CopyProject => self.describe(id, Size::Standard),
            Action::CopySmallProject => self.describe(id, Size::Small),
            Action::CopyLargeProject => self.describe(id, Size::Large),
            _ => self.run(action, tx),
        }
    }

    /// The commands and running sessions that fit what is typed into the palette. Names that hold
    /// it as written come first.
    #[must_use]
    pub fn found(&self) -> Vec<(Action, String)> {
        let query = self.written("palette").to_lowercase();
        let open = self.open_session().is_some();
        let listed = self.model.listed().into_iter().enumerate();
        let sessions = listed.map(|(n, s)| (Action::Session(n + 1), s.name.clone()));
        let commands = COMMANDS.iter().filter(|(_, _, needs)| open || !needs);
        let commands = commands.map(|(action, name, _)| (*action, (*name).to_owned()));
        let mut found: Vec<_> = sessions.chain(commands).collect();
        found.retain(|(_, name)| matches(name, &query));
        found.sort_by_key(|(_, name)| !name.to_lowercase().contains(&query));
        found
    }

    /// Goes round the sessions in the order the sidebar lists them.
    fn step(&mut self, by: isize, tx: &mut Tx) {
        let listed = self.model.listed();
        let open = self.open_session();
        let at = listed
            .iter()
            .position(|s| Some(s.session_id.as_str()) == open);
        let next = match at {
            Some(at) => at
                .checked_add_signed(by)
                .map_or(listed.len() - 1, |n| n % listed.len()),
            None => 0,
        };
        if let Some(id) = listed.get(next).map(|s| s.session_id.clone()) {
            self.go(Screen::Session(id), tx);
        }
    }

    fn copy(&mut self, id: &str, tx: &mut Tx) -> bool {
        let Some(pane) = self.model.panes.get_mut(id) else {
            return false;
        };
        let text = pane.selected_text();
        if let Some(text) = &text {
            tx.copy(text.clone());
            pane.unselect();
        }
        text.is_some()
    }

    /// The terminal's font size: the setting, and how far this window zoomed from it.
    pub fn font_size(&self) -> f32 {
        let set = self.model.setting("terminal.font_size");
        #[allow(clippy::cast_possible_truncation)]
        let set = set.and_then(serde_json::Value::as_f64).unwrap_or(13.0) as f32;
        (set + self.zoom).clamp(*FONT_SIZES.start(), *FONT_SIZES.end())
    }

    fn set_font_size(&mut self, size: f32) {
        let size = size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
        self.zoom += size - self.font_size();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_means_the_terminals_own_action_only_inside_it() {
        assert_eq!(
            for_chord(&[], "Ctrl+C", true),
            Some(Action::CopyOrInterrupt),
            "the terminal copies or interrupts"
        );
        assert_eq!(for_chord(&[], "Ctrl+C", false), None);
        assert_eq!(for_chord(&[], "Ctrl+Shift+J", true), Some(Action::Waiting));
        assert_eq!(
            for_chord(&[], "Ctrl+Shift+3", false),
            Some(Action::Session(3))
        );
        assert_eq!(for_chord(&[], "Ctrl+Shift+0", false), None);
        let own = [(Action::New, "Ctrl+J".to_owned())];
        assert_eq!(for_chord(&own, "Ctrl+J", true), Some(Action::New));
        assert_eq!(for_chord(&own, "Ctrl+Shift+N", true), None, "it moved");
    }

    #[test]
    fn a_few_letters_in_order_find_a_command() {
        assert!(matches("New session", "nses"));
        assert!(matches("New session", "NEW S"));
        assert!(!matches("New session", "snew"));
        assert_eq!(chord_of(&[], Action::New).as_deref(), Some("Ctrl+Shift+N"));
        assert_eq!(
            chord_of(&[], Action::Session(3)).as_deref(),
            Some("Ctrl+Shift+3")
        );
    }
}
