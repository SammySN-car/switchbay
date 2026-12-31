//! What the window holds, and how it follows the daemon. Presses and keys end in methods here.

use std::collections::{HashMap, HashSet};

use rune::{TextEdit, Tx};
use sb_protocol::{
    DaemonNoticeNotification, HandoffChainResult, HandoffUpdatedNotification, NoticeLevel,
    TermClosedNotification,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::accounts::Accounts;
use crate::alerts::Alerts;
use crate::approvals::{Desk, request_key};
use crate::commands::Action;
use crate::daemon::{Answer, Ask, Failure, Link, Stream};
use crate::diagnostics::Checkup;
use crate::handoff::{Handing, Which};
use crate::inventory::Stock;
use crate::launch::Launch;
use crate::model::Model;
use crate::pane::{Feed, Find, Mode, Pane};
use crate::prefs::Prefs;
use crate::presets::PresetForm;
use crate::settings::{Draft, Tab};
use crate::shell::Shell;
use crate::timeline::Log;
use crate::updates::{Renewal, Update};

/// What the daemon serves one connection, less room for the session a person opens.
const MOST_THUMBNAILS: usize = 24;
const THUMBNAIL_SIZE: (u16, u16) = (120, 30);
/// How many sessions fit side by side.
pub const MOST_BESIDE: usize = 4;
const NOTICE_MS: i64 = 10_000;
/// A paste longer than this asks first. The character count is a setting.
const PASTE_CHARS: u64 = 5000;
const PASTE_LINES: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Fleet,
    Inbox,
    Handoffs,
    Inventory,
    Settings(Tab),
    Session(String),
}

/// One line about something that just happened, gone after a while.
pub struct Notice {
    pub level: NoticeLevel,
    pub text: String,
    pub until: i64,
}

/// What holds the window until it is answered or closed.
pub enum Dialog {
    Launch,
    Palette,
    Paste {
        session: String,
        text: String,
    },
    Stop {
        session: String,
    },
    Handoff,
    Chain(HandoffChainResult),
    Package {
        text: String,
    },
    /// `report` asks for a package that tells the source agent what happened since, and `dirty`
    /// says its folder has uncommitted changes to accept.
    ResumeSource {
        handoff: String,
        report: bool,
        dirty: bool,
    },
    DeletePackage {
        handoff: String,
    },
    Profile,
    RemoveProfile {
        profile: String,
    },
    Preset,
    RemovePreset {
        preset: String,
    },
    /// Scans the inventory again, this time starting every configured server.
    CheckServers,
    /// Ends every session and the daemon with them.
    Quit,
    /// Ends every session to start the newer daemon.
    Restart,
}

#[derive(Default)]
pub struct App {
    pub model: Model,
    pub screen: Screen,
    pub prefs: Prefs,
    /// The sidebar, opened over the page in a window too narrow to keep it beside the page.
    pub nav_open: bool,
    pub notice: Option<Notice>,
    pub dialog: Option<Dialog>,
    /// The control whose list is open, by its key.
    pub menu: Option<String>,
    /// What is typed into each field, by the field's key.
    pub fields: HashMap<String, TextEdit>,
    /// The sessions side by side, in order. The open one has the keyboard. Empty for just one.
    pub split: Vec<String>,
    pub desk: Desk,
    pub launch: Launch,
    pub handing: Option<Handing>,
    /// Which handoffs the board lists.
    pub which: Which,
    /// The timeline beside the open session.
    pub log: Option<Log>,
    /// News that stays until a person deals with it.
    pub banners: Vec<DaemonNoticeNotification>,
    /// Runs a person decided not to bring back, by session and run.
    pub let_go: HashSet<String>,
    pub stock: Stock,
    pub draft: Draft,
    /// The command whose shortcut is being chosen.
    pub recording: Option<Action>,
    pub accounts: Accounts,
    pub preset: PresetForm,
    pub checkup: Checkup,
    /// The marked line in the command palette.
    pub pick: usize,
    /// Points added to the terminal's font size setting.
    pub zoom: f32,
    pub link: Link,
    pub shell: Shell,
    pub alerts: Alerts,
    pub update: Update,
    pub renewal: Renewal,
    /// The sessions a person ended to start the newer daemon.
    pub brought_down: HashSet<String>,
    /// The keys that work from any app, as Windows was last told.
    pub hotkey: String,
    pub foreground: bool,
    /// The connection everything here came from, or `None` without a daemon.
    generation: Option<u64>,
    tokens: u64,
    /// How many columns and rows each session's terminal last had room for.
    rooms: HashMap<String, (u16, u16)>,
}

pub fn now() -> i64 {
    rune::time::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

/// What the daemon answered, or why there is nothing to show for it.
pub fn read<T: DeserializeOwned>(answer: Answer) -> Result<T, String> {
    let result = answer.map_err(|failure| failure.message)?;
    serde_json::from_value(result).map_err(|_| {
        "The daemon's answer could not be read. The window and the daemon may be different versions."
            .into()
    })
}

/// What the key of every terminal starts with. The session's id follows.
pub const TERMINAL: &str = "terminal-";

pub fn terminal_key(session: &str) -> String {
    format!("{TERMINAL}{session}")
}

pub fn find_key(session: &str) -> String {
    format!("find-{session}")
}

impl App {
    /// What a person typed into a field, without the space around it.
    #[must_use]
    pub fn written(&self, field: &str) -> String {
        let text = self.fields.get(field).map_or("", |f| f.text.as_str());
        text.trim().to_owned()
    }

    pub fn write(&mut self, field: &str, text: &str) {
        self.fields.insert(field.into(), TextEdit::new(text));
    }

    pub fn go(&mut self, screen: Screen, tx: &mut Tx) {
        self.screen = screen;
        self.nav_open = false;
        self.menu = None;
        self.recording = None;
        self.settle();
        self.arrive();
        if self.screen == Screen::Inbox {
            let first = self
                .shown_requests(now())
                .first()
                .map(|a| request_key(&a.approval_id));
            if let Some(first) = first {
                tx.focus_when_shown(first, false);
            }
        }
        if let Some(id) = self.open_session().map(str::to_owned) {
            tx.focus_when_shown(terminal_key(&id), false);
            if !self.split.contains(&id) {
                self.split.clear();
            }
            let news = self.model.session(&id).filter(|s| s.live && !s.state.seen);
            if news.is_some() {
                self.tell("session.markSeen", json!({ "sessionId": id }));
            }
        }
        self.follow_timeline();
        self.tell_focus();
        self.sync();
    }

    /// Asks for what only the screen just opened shows.
    fn arrive(&mut self) {
        match self.screen {
            Screen::Inventory => self.take_stock(),
            Screen::Settings(Tab::Profiles) => self.load("profile.list"),
            Screen::Settings(Tab::Diagnostics) => {
                self.load("daemon.info");
                self.list_footprints();
            }
            _ => {}
        }
    }

    #[must_use]
    pub fn open_session(&self) -> Option<&str> {
        match &self.screen {
            Screen::Session(id) => Some(id),
            _ => None,
        }
    }

    /// The sessions on screen: the open one, or it and those beside it.
    pub fn on_screen(&self) -> Vec<&str> {
        match self.open_session() {
            Some(_) if !self.split.is_empty() => self.split.iter().map(String::as_str).collect(),
            open => open.into_iter().collect(),
        }
    }

    /// Shows a session beside the open one.
    pub fn open_beside(&mut self, id: String, tx: &mut Tx) {
        let Some(open) = self.open_session().map(str::to_owned) else {
            return self.go(Screen::Session(id), tx);
        };
        if self.split.is_empty() {
            self.split.push(open);
        }
        if !self.split.contains(&id) && self.split.len() < MOST_BESIDE {
            self.split.push(id.clone());
        }
        self.go(Screen::Session(id), tx);
    }

    /// Takes a session off the screen. It keeps running.
    pub fn close_beside(&mut self, id: &str, tx: &mut Tx) {
        self.split.retain(|s| s != id);
        let open = self.open_session().filter(|open| *open != id);
        let next = open
            .map(str::to_owned)
            .or_else(|| self.split.first().cloned());
        if self.split.len() < 2 {
            self.split.clear();
        }
        self.go(next.map_or(Screen::Fleet, Screen::Session), tx);
    }

    /// The person turned to one of the sessions side by side.
    pub fn turn_to(&mut self, id: &str) {
        if self.open_session() != Some(id) {
            self.screen = Screen::Session(id.to_owned());
            self.follow_timeline();
            self.tell_focus();
        }
    }

    pub fn focused(&mut self, foreground: bool) {
        self.foreground = foreground;
        self.tell_focus();
    }

    /// The daemon holds back alerts for what a person is already looking at.
    fn tell_focus(&self) {
        let params = json!({
            "sessionId": self.open_session(), "windowForeground": self.foreground,
        });
        self.ask("ui.focus", params, |_, _, _| {});
    }

    // Asking

    pub fn ask(
        &self,
        method: &'static str,
        params: Value,
        reply: impl FnOnce(&mut App, Answer, &mut Tx) + Send + 'static,
    ) {
        self.link.send(Ask::Call {
            method,
            params,
            reply: Box::new(reply),
        });
    }

    /// Asks for something whose success shows by itself.
    pub fn tell(&self, method: &'static str, params: Value) {
        self.ask(method, params, |app, answer, _| {
            if let Err(failure) = answer {
                app.warn(failure.message);
            }
        });
    }

    pub fn say(&mut self, text: &str) {
        self.notify(NoticeLevel::Info, text.into());
    }

    pub fn warn(&mut self, text: String) {
        self.notify(NoticeLevel::Error, text);
    }

    pub fn notify(&mut self, level: NoticeLevel, text: String) {
        self.notice = Some(Notice {
            level,
            text,
            until: now() + NOTICE_MS,
        });
    }

    // Following the daemon

    pub fn connected(&mut self, generation: u64) {
        self.generation = Some(generation);
        self.model.trouble = None;
        for pane in self.model.panes.values_mut() {
            pane.close();
        }
        for method in [
            "daemon.info",
            "config.get",
            "profile.list",
            "session.list",
            "approval.list",
            "quota.get",
            "agents.list",
            "wsl.list",
            "handoff.list",
        ] {
            self.load(method);
        }
        self.arrive();
        self.tell_focus();
        self.show_tray();
    }

    /// Asks for a whole list again.
    pub fn load(&mut self, method: &'static str) {
        let params = match method {
            "handoff.list" => json!({ "limit": 500 }),
            _ => json!({}),
        };
        self.ask(method, params, move |app, answer, _| match answer {
            Ok(result) => {
                // What a person is still typing on the settings page stays.
                let refill = method == "config.get" && app.unsaved().is_empty();
                app.model.load(method, result);
                if refill {
                    app.open_settings();
                }
                if method == "config.get" {
                    app.configured();
                }
                app.show_tray();
                app.renew();
                app.settle();
                app.sync();
            }
            // A daemon of an earlier version does not know of WSL.
            Err(_) if method == "wsl.list" => {}
            Err(failure) => app.warn(failure.message),
        });
    }

    pub fn disconnected(&mut self, why: String) {
        self.generation = None;
        for pane in self.model.panes.values_mut() {
            pane.close();
        }
        // Their ends would have come over the lost connection.
        self.checkup.hashing = false;
        self.stock.scan = None;
        self.model.disconnected(why);
        self.show_tray();
    }

    pub fn notified(&mut self, method: &str, params: Value, tx: &mut Tx) {
        match method {
            "term.closed" => {
                if let Ok(event) = serde_json::from_value::<TermClosedNotification>(params) {
                    let open = |p: &&mut Pane| p.stream().is_some_and(|s| s.id == event.stream_id);
                    if let Some(pane) = self.model.panes.values_mut().find(open) {
                        pane.feed = Feed::Over(None);
                    }
                    // The session may be running again already.
                    self.sync();
                }
                return;
            }
            "daemon.notice" => {
                if let Ok(notice) = serde_json::from_value::<DaemonNoticeNotification>(params) {
                    self.heard(notice);
                }
                return;
            }
            "handoff.updated" => {
                if let Ok(event) = serde_json::from_value::<HandoffUpdatedNotification>(params) {
                    self.handoff_changed(event.handoff);
                }
                return;
            }
            "timeline.appended" => return self.logged(params),
            "inventory.updated" => return self.scanned(params),
            "footprint.completed" => return self.footprint_done(),
            _ => self.hear(method, params, tx),
        }
        if method.starts_with("approval.") {
            self.settle();
        }
        if !method.starts_with("session.") {
            return;
        }
        self.renew();
        let gone = self
            .open_session()
            .is_some_and(|id| self.model.session(id).is_none());
        if gone && method == "session.removed" {
            let id = self.open_session().unwrap_or_default().to_owned();
            self.close_beside(&id, tx);
        } else {
            self.sync();
        }
    }

    // Terminals

    /// Opens and closes streams so that exactly what is on screen has one.
    pub fn sync(&mut self) {
        if self.generation.is_none() {
            return;
        }
        let wanted: HashMap<String, Mode> = if self.screen == Screen::Fleet {
            let live = self.model.live().into_iter().take(MOST_THUMBNAILS);
            live.map(|s| (s.session_id.clone(), Mode::Thumbnail))
                .collect()
        } else {
            let open = self.on_screen().into_iter();
            open.map(|id| (id.to_owned(), Mode::Live)).collect()
        };
        let Model {
            panes, sessions, ..
        } = &mut self.model;
        let link = &self.link;
        panes.retain(|id, pane| {
            let known = sessions.iter().any(|s| s.session_id == *id);
            if !known || wanted.get(id).is_none_or(|mode| *mode != pane.mode) {
                if let Some(stream) = pane.close() {
                    link.send(Ask::Detach(stream));
                }
                pane.feed = Feed::Off;
            }
            known
        });

        let history = self.model.setting("terminal.scrollback_lines");
        let history = history.and_then(Value::as_u64).unwrap_or(10_000);
        let history = usize::try_from(history).unwrap_or(usize::MAX);
        for (id, mode) in wanted {
            let Some(session) = self.model.session(&id) else {
                continue;
            };
            let (live, run) = (session.live, session.current_run_id.clone());
            let room = match (mode, self.rooms.get(&id)) {
                (_, Some(room)) => *room,
                (Mode::Thumbnail, None) => THUMBNAIL_SIZE,
                // The terminal is measured first, so the program is told its size only once.
                (Mode::Live, None) => continue,
            };
            let pane = self.model.panes.entry(id.clone());
            let pane = pane.or_insert_with(|| Pane::new(mode, room, history));
            let resumed = live && pane.run != run;
            let ask = match pane.feed {
                Feed::Off => true,
                Feed::Over(_) => resumed,
                Feed::Asked | Feed::Open(_) => false,
            };
            if !ask {
                continue;
            }
            self.tokens += 1;
            pane.room = room;
            pane.ask(mode, self.tokens, run);
            let mut params = json!({
                "sessionId": id,
                "mode": if mode == Mode::Live { "live" } else { "thumbnail" },
            });
            if mode == Mode::Live {
                params["size"] = json!({ "cols": room.0, "rows": room.1 });
                params["resize"] = true.into();
            }
            self.link.send(Ask::Attach {
                session: id,
                token: self.tokens,
                params,
            });
        }
    }

    /// The terminal of a session was laid out with room for this many cells.
    pub fn fit(&mut self, session: &str, room: (u16, u16)) {
        self.rooms.insert(session.to_owned(), room);
        if let Some(pane) = self.model.panes.get_mut(session)
            && pane.mode == Mode::Live
            && pane.room != room
        {
            pane.room = room;
            if let Some(stream) = pane.stream() {
                resize(&self.link, session, stream, room);
            }
        }
        self.sync();
    }

    /// Room for a terminal that is not on screen yet.
    #[must_use]
    pub fn likely_room(&self) -> (u16, u16) {
        let open = self.open_session().and_then(|id| self.rooms.get(id));
        let room = open.or_else(|| self.rooms.values().next());
        room.copied().unwrap_or(THUMBNAIL_SIZE)
    }

    pub fn frame(&mut self, session: &str, token: u64, packet: &[u8]) {
        let pane = self.model.panes.get_mut(session);
        let Some(pane) = pane.filter(|p| p.token == token) else {
            return;
        };
        let read = pane.take(packet);
        if let Some((stream, seq)) = pane.stream().zip(read) {
            self.link.send(Ask::Ack(stream, seq));
        }
    }

    pub fn attached(&mut self, session: &str, token: u64, opened: Result<Stream, Failure>) {
        let pane = self.model.panes.get_mut(session);
        let Some(pane) = pane.filter(|p| p.token == token && p.feed == Feed::Asked) else {
            if let Ok(stream) = opened {
                self.link.send(Ask::Detach(stream));
            }
            return;
        };
        match opened {
            Ok(stream) => {
                if let Some(seq) = pane.open(stream) {
                    self.link.send(Ask::Ack(stream, seq));
                }
                if pane.mode == Mode::Live && pane.room != pane.size {
                    resize(&self.link, session, stream, pane.room);
                }
            }
            Err(failure) => pane.feed = Feed::Over(Some(failure.message)),
        }
    }

    pub fn resized(&mut self, session: &str, stream: Stream, cols: u16, rows: u16) {
        let pane = self.model.panes.get_mut(session);
        if let Some(pane) = pane.filter(|p| p.stream() == Some(stream)) {
            pane.resized(cols, rows);
        }
    }

    /// Types into a session, which brings its latest line back into view.
    pub fn send(&mut self, session: &str, bytes: Vec<u8>) {
        let Some(pane) = self.model.panes.get_mut(session) else {
            return;
        };
        if let Some(stream) = pane.stream().filter(|_| !bytes.is_empty()) {
            pane.unselect();
            pane.show_latest();
            self.link.send(Ask::Input(stream, bytes));
        }
    }

    /// Pastes text, after a question when it is a lot.
    pub fn paste(&mut self, session: &str, text: &str) {
        let most = self.model.setting("terminal.confirm_paste_chars");
        let most = most.and_then(Value::as_u64).unwrap_or(PASTE_CHARS);
        let most = usize::try_from(most).unwrap_or(usize::MAX);
        if text.chars().count() > most || text.lines().count() > PASTE_LINES {
            self.dialog = Some(Dialog::Paste {
                session: session.to_owned(),
                text: text.to_owned(),
            });
        } else {
            self.paste_now(session, text);
        }
    }

    fn paste_now(&mut self, session: &str, text: &str) {
        if let Some(pane) = self.model.panes.get(session) {
            let bytes = pane.pasted(text);
            self.send(session, bytes);
        }
    }

    /// The person said yes to the open question.
    pub fn confirm(&mut self, tx: &mut Tx) {
        match self.dialog.take() {
            Some(Dialog::Paste { session, text }) => {
                self.paste_now(&session, &text);
                tx.focus(terminal_key(&session), false);
            }
            Some(Dialog::Stop { session }) => {
                self.tell("session.stop", json!({ "sessionId": session }));
            }
            Some(Dialog::ResumeSource {
                handoff,
                report,
                dirty,
            }) => self.resume_source(handoff, report, dirty),
            Some(Dialog::DeletePackage { handoff }) => {
                self.change_handoff("handoff.deletePackage", &handoff);
            }
            Some(Dialog::RemoveProfile { profile }) => self.remove_profile(&profile),
            Some(Dialog::RemovePreset { preset }) => self.remove_preset(&preset),
            Some(Dialog::CheckServers) => self.scan(true),
            Some(Dialog::Quit) => self.shut_down(),
            Some(Dialog::Restart) => self.restart_daemon(),
            _ => {}
        }
    }

    /// Ends Switchbay altogether, after a question when sessions still run.
    pub fn quit(&mut self, tx: &mut Tx) {
        if self.model.daemon.is_none() {
            tx.quit();
        } else if self.model.live().is_empty() {
            self.shut_down();
        } else {
            self.dialog = Some(Dialog::Quit);
        }
    }

    fn shut_down(&self) {
        let params = json!({ "force": true, "reason": "user" });
        self.ask("daemon.shutdown", params, |app, answer, tx| match answer {
            Err(refused) if refused.code.is_some() => app.warn(refused.message),
            // The connection may end before the answer comes. At once, or the window would start
            // the daemon again.
            _ => tx.quit(),
        });
    }

    /// Wakes when a pause of the notifications ends.
    pub fn poll(&mut self, _: f64, _: &mut Tx) -> bool {
        self.show_tray();
        false
    }

    pub fn interrupt(&mut self, session: &str) {
        self.tell(
            "session.interrupt",
            json!({ "sessionId": session, "kind": "ctrl_c" }),
        );
    }

    pub fn resume(&mut self, session: &str) {
        let (cols, rows) = self.likely_room();
        let params = json!({ "sessionId": session, "size": { "cols": cols, "rows": rows } });
        self.tell("session.resume", params);
    }

    // Finding

    pub fn open_find(&mut self, session: &str, tx: &mut Tx) {
        let Some(pane) = self.model.panes.get_mut(session) else {
            return;
        };
        if pane.find.is_none() {
            pane.find = Some(Find::default());
        }
        tx.focus_when_shown(find_key(session), false);
    }

    pub fn search(&mut self, session: &str) {
        let query = self.fields.get(&find_key(session));
        let query = query.map_or_else(String::new, |f| f.text.clone());
        if let Some(pane) = self.model.panes.get_mut(session)
            && let Some(find) = &mut pane.find
        {
            find.query = query;
            pane.search();
        }
    }

    pub fn close_find(&mut self, session: &str, tx: &mut Tx) {
        if let Some(pane) = self.model.panes.get_mut(session) {
            pane.find = None;
            pane.show_latest();
        }
        self.fields.remove(&find_key(session));
        tx.focus(terminal_key(session), false);
    }
}

fn resize(link: &Link, session: &str, stream: Stream, (cols, rows): (u16, u16)) {
    link.send(Ask::Resize {
        stream,
        session: session.to_owned(),
        cols,
        rows,
    });
}
