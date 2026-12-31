//! What the window holds, and how it follows the daemon. Presses and keys end in methods here.

use std::collections::HashMap;

use rune::{TextEdit, Tx};
use sb_protocol::{DaemonNoticeNotification, NoticeLevel, TermClosedNotification};
use serde_json::{Value, json};

use crate::daemon::{Answer, Ask, Failure, Link, Stream};
use crate::model::Model;
use crate::pane::{Feed, Find, Mode, Pane};
use crate::theme::Choice;

/// What the daemon serves one connection, less room for the session a person opens.
const MOST_THUMBNAILS: usize = 24;
const THUMBNAIL_SIZE: (u16, u16) = (120, 30);
const NOTICE_MS: i64 = 10_000;
/// A paste longer than this asks first. The character count is a setting.
const PASTE_CHARS: u64 = 5000;
const PASTE_LINES: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Fleet,
    Session(String),
}

/// One line about something that just happened, gone after a while.
pub struct Notice {
    pub level: NoticeLevel,
    pub text: String,
    pub until: i64,
}

/// A question the window waits on.
pub enum Dialog {
    Paste { session: String, text: String },
    Stop { session: String },
}

#[derive(Default)]
pub struct App {
    pub model: Model,
    pub screen: Screen,
    pub theme: Choice,
    /// The sidebar, opened over the page in a window too narrow to keep it beside the page.
    pub nav_open: bool,
    pub notice: Option<Notice>,
    pub dialog: Option<Dialog>,
    /// What is typed into the find bar.
    pub query: TextEdit,
    /// Points added to the terminal's font size setting.
    pub zoom: f32,
    pub link: Link,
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

pub fn terminal_key(session: &str) -> String {
    format!("terminal-{session}")
}

impl App {
    /// A window that follows the daemon at the other end of `link`.
    #[cfg_attr(not(windows), allow(dead_code))]
    #[must_use]
    pub fn linked(link: Link) -> App {
        App {
            link,
            ..App::default()
        }
    }

    pub fn go(&mut self, screen: Screen, tx: &mut Tx) {
        self.screen = screen;
        self.nav_open = false;
        if let Some(id) = self.open_session().map(str::to_owned) {
            tx.focus_when_shown(terminal_key(&id), false);
            let query = self.model.panes.get(&id).and_then(|p| p.find.as_ref());
            self.query = TextEdit::new(query.map_or("", |f| f.query.as_str()));
            let news = self.model.session(&id).filter(|s| s.live && !s.state.seen);
            if news.is_some() {
                self.tell("session.markSeen", json!({ "sessionId": id }));
            }
        }
        self.tell_focus();
        self.sync();
    }

    pub fn open_session(&self) -> Option<&str> {
        match &self.screen {
            Screen::Session(id) => Some(id),
            Screen::Fleet => None,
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
        ] {
            self.ask(method, json!({}), move |app, answer, _| match answer {
                Ok(result) => {
                    app.model.load(method, result);
                    app.sync();
                }
                Err(failure) => app.warn(failure.message),
            });
        }
        self.tell_focus();
    }

    pub fn disconnected(&mut self, why: String) {
        self.generation = None;
        for pane in self.model.panes.values_mut() {
            pane.close();
        }
        self.model.disconnected(why);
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
                    self.notify(notice.level, notice.message);
                }
                return;
            }
            _ => self.model.apply(method, params),
        }
        if !method.starts_with("session.") {
            return;
        }
        let gone = self
            .open_session()
            .is_some_and(|id| self.model.session(id).is_none());
        if gone && method == "session.removed" {
            self.go(Screen::Fleet, tx);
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
        let wanted: HashMap<String, Mode> = match &self.screen {
            Screen::Session(id) => HashMap::from([(id.clone(), Mode::Live)]),
            Screen::Fleet => {
                let live = self.model.live().into_iter().take(MOST_THUMBNAILS);
                live.map(|s| (s.session_id.clone(), Mode::Thumbnail))
                    .collect()
            }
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
            None => {}
        }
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
        tx.focus_when_shown("find", false);
    }

    pub fn search(&mut self, session: &str) {
        if let Some(pane) = self.model.panes.get_mut(session)
            && let Some(find) = &mut pane.find
        {
            find.query.clone_from(&self.query.text);
            pane.search();
        }
    }

    pub fn close_find(&mut self, session: &str, tx: &mut Tx) {
        if let Some(pane) = self.model.panes.get_mut(session) {
            pane.find = None;
            pane.show_latest();
        }
        self.query = TextEdit::default();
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
