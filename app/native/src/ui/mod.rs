//! The window: a title bar, the sidebar, and one screen.

mod dialog;
mod fleet;
mod icons;
mod parts;
mod session;
mod sidebar;

use rune::{Align, Cx, El, Ime, Tx, col, el, row, text};
use sb_protocol::SessionSummary;

use crate::app::{App, terminal_key};
use crate::model::Model;
use crate::term::Metrics;
use crate::theme::{BODY, CARD, HEADING, LABEL, PANEL, Theme};
use parts::icon_button;

pub const BAR: f32 = 44.0;
const SIDEBAR: f32 = 248.0;
/// Below this width the sidebar leaves too little room for a session, so it opens over the page.
const WIDE: f32 = 760.0;
const SECOND: i64 = 1000;

/// What every screen draws with.
struct Page {
    t: Theme,
    metrics: Metrics,
    now: i64,
    /// Width left for the screen itself.
    width: f32,
    /// The margin the title bar and the screen share.
    edge: f32,
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let t = Theme::resolve(app.theme, cx);
    cx.focus_ring(2.0, 2.0, t.focus);
    cx.foreground(t.text);
    let now = cx.unix_ms();
    // Countdowns tick each second. Everything else on screen is told in minutes.
    let counting = app
        .model
        .approvals
        .iter()
        .any(|a| a.expires_at.is_some_and(|at| at > now));
    let step = if counting { SECOND } else { 60 * SECOND };
    cx.wake_at_unix(now - now % step + step);

    let wide = cx.window_width() >= WIDE;
    let beside = if wide { SIDEBAR } else { 0.0 };
    let page = Page {
        t,
        metrics: Metrics::new(cx.env().scale, app.font_size()),
        now,
        width: cx.window_width() - beside,
        edge: if wide { 24.0 } else { 16.0 },
    };
    let open = app.open_session().and_then(|id| app.model.session(id));
    let screen = match open {
        _ if app.model.daemon.is_none() => {
            let hint = "Sessions keep running in the background and appear here once it answers.";
            let hint = match &app.model.trouble {
                Some(why) => format!("{hint}\n{why}"),
                None => hint.into(),
            };
            empty(&t, "Not connected to the daemon", hint)
        }
        Some(open) => session::view(app, open, &page),
        None if app.model.sessions.is_empty() => empty(
            &t,
            "No sessions yet",
            "Start an agent in a repository and it appears here.".into(),
        ),
        None => fleet::view(&app.model, &page),
    };

    let insets = cx.chrome_insets();
    let bar = title_bar(&page, wide, insets.leading, insets.trailing);
    let mut body = row().w_full().grow(1.0).min_h(0.0);
    if wide {
        body = body.child(sidebar::view(app, &page).w(SIDEBAR));
    }
    let main = col().role("main").grow(1.0).min_w(0.0).h_full();
    let root = col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(bar)
        .child(body.child(main.child(screen)));
    let news = app.notice.as_ref().filter(|n| now < n.until);
    if let Some(news) = news {
        cx.wake_at_unix(news.until);
    }
    let menu =
        (!wide && app.nav_open).then(|| drawer(&t, sidebar::view(app, &page), cx.window_height()));
    let question = app
        .dialog
        .as_ref()
        .map(|d| dialog::question(app, d, &page, cx));
    root.children(menu)
        .children(news.map(|n| dialog::notice(n, &page, cx)))
        .children(question)
}

/// Text from an input method, which reaches the open terminal while that has the keyboard.
// shortcut: text still being composed shows only in the input method's own window, draw it at the
// caret if that is not enough.
pub fn typed(app: &mut App, event: &Ime, tx: &mut Tx) -> bool {
    let (Ime::Commit(text), Some(id)) = (event, app.open_session().map(str::to_owned)) else {
        return false;
    };
    if tx.focused() != Some(terminal_key(&id).as_str()) {
        return false;
    }
    app.send(&id, text.clone().into_bytes());
    true
}

fn title_bar(page: &Page, wide: bool, leading: f32, trailing: f32) -> El {
    let t = &page.t;
    let name = text("Switchbay").font(LABEL).color(t.text).nowrap();
    let mut left = row().gap(8.0).center_y();
    if !wide {
        left = left.child(icon_button(
            t,
            "menu",
            "Open the menu",
            &icons::MENU,
            |app, _| app.nav_open = true,
        ));
    }
    row()
        .key("title-bar")
        .role("banner")
        .w_full()
        .h(BAR)
        .pl(leading.max(if wide { page.edge } else { 8.0 }))
        .pr(trailing.max(page.edge))
        .center_y()
        .window_drag()
        .child(left.child(name))
}

/// The sidebar over the page: the only glass in the window.
fn drawer(t: &Theme, sidebar: El, window: f32) -> El {
    let close = icon_button(t, "close-menu", "Close the menu", &icons::X, |app, _| {
        app.nav_open = false;
    });
    col()
        .key("drawer")
        .role("dialog")
        .label("Menu")
        .absolute(8.0, 8.0)
        .w(280.0)
        .h(window - 16.0)
        .radius(PANEL)
        .fill(t.glass)
        .backdrop_blur(24.0)
        .border_gradient(1.0, t.glass_edge, t.line)
        .shadow(12.0, 32.0, t.shadow)
        .modal(true, |app: &mut App| app.nav_open = false)
        .child(row().w_full().px(16.0).pt(12.0).child(close))
        .child(sidebar.w_full().grow(1.0))
}

fn empty(t: &Theme, title: &'static str, hint: String) -> El {
    col()
        .w_full()
        .h_full()
        .px(24.0)
        .center()
        .gap(8.0)
        .child(text(title).role("heading").font(HEADING).color(t.text))
        .child(
            text(hint)
                .font(BODY)
                .color(t.muted)
                .wrap()
                .align(Align::Center),
        )
}

/// A tile: the card every screen builds from.
fn tile(t: &Theme) -> El {
    col()
        .radius(CARD)
        .fill(t.surface)
        .border(1.0, t.line)
        .padding(16.0)
}

fn profile_of(t: &Theme, model: &Model, session: &SessionSummary) -> El {
    model
        .profile(&session.profile_id)
        .map_or_else(el, |p| parts::profile(t, p))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    use super::*;
    use crate::app::{Dialog, Screen};
    use crate::daemon::{Ask, Link};

    /// What the window asked the daemon for, in order.
    type Asked = Rc<RefCell<Vec<String>>>;

    fn window(width: f32) -> (Runtime<App>, Asked) {
        let asked = Asked::default();
        let log = asked.clone();
        let mut app = App::default();
        app.model = crate::sample::model(1_800_000_000_000);
        app.link = Link::new(move |ask| {
            log.borrow_mut().push(match ask {
                Ask::Call { method, params, .. } => {
                    format!("{method} {}", params["sessionId"].as_str().unwrap_or("-"))
                }
                Ask::Input(_, bytes) => format!("input {}", bytes.escape_ascii()),
                Ask::Attach { session, .. } => format!("attach {session}"),
                Ask::Detach(_) => "detach".into(),
                Ask::Ack(..) => "ack".into(),
                Ask::Resize { cols, rows, .. } => format!("resize {cols}x{rows}"),
            });
        });
        let mut window = Runtime::new(app, view, (width, 900.0), Env::new(true, 1.0));
        window.frame(0.0);
        (window, asked)
    }

    fn press(window: &mut Runtime<App>, key: &str) {
        let (x, y) = window
            .find(key)
            .unwrap_or_else(|| panic!("{key} is not on screen"));
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        window.frame(1.0);
        window.frame(1.0);
    }

    fn strike(window: &mut Runtime<App>, key: Key, mods: Mods) {
        window.key(KeyEvent { key, mods });
        window.frame(1.0);
    }

    fn ctrl() -> Mods {
        Mods {
            ctrl: true,
            cmd: !cfg!(target_os = "macos"),
            ..Mods::default()
        }
    }

    #[test]
    fn pressing_a_tile_opens_that_session_and_fleet_leads_back() {
        let (mut window, _) = window(1440.0);
        press(&mut window, "tile-ses_05");
        assert_eq!(window.state.screen, Screen::Session("ses_05".into()));
        press(&mut window, "nav-fleet");
        assert_eq!(window.state.screen, Screen::Fleet);
    }

    #[test]
    fn a_narrow_window_reaches_every_session_through_the_menu() {
        let (mut window, _) = window(375.0);
        press(&mut window, "menu");
        press(&mut window, "open-ses_05");
        assert_eq!(window.state.screen, Screen::Session("ses_05".into()));
        assert!(!window.state.nav_open);
    }

    #[test]
    fn an_open_session_takes_the_keyboard_at_once() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_01");
        asked.borrow_mut().clear();
        strike(&mut window, Key::Text("y".into()), Mods::default());
        strike(&mut window, Key::Enter, Mods::default());
        strike(&mut window, Key::Command('c'), ctrl());
        window.update(|app, tx| {
            assert!(typed(app, &Ime::Commit("日".into()), tx));
        });
        let typed = [
            "input y",
            "input \\r",
            "input \\x03",
            "input \\xe6\\x97\\xa5",
        ];
        assert_eq!(*asked.borrow(), typed);
    }

    #[test]
    fn stopping_a_session_asks_first() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_01");
        press(&mut window, "interrupt");
        press(&mut window, "stop");
        assert!(matches!(window.state.dialog, Some(Dialog::Stop { .. })));
        press(&mut window, "dialog-no");
        assert!(window.state.dialog.is_none());
        let sent = |what: &str| asked.borrow().iter().any(|a| a == what);
        assert!(sent("session.interrupt ses_01"));
        assert!(!sent("session.stop ses_01"));
        press(&mut window, "stop");
        press(&mut window, "dialog-yes");
        assert!(sent("session.stop ses_01"));
    }

    #[test]
    fn find_goes_through_the_matches_and_gives_the_keyboard_back() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_01");
        strike(&mut window, Key::Command('f'), ctrl());
        window.frame(1.0);
        for letter in ["t", "e", "s", "t"] {
            strike(&mut window, Key::Text(letter.into()), Mods::default());
        }
        let at = |window: &Runtime<App>| {
            let find = window.state.model.panes["ses_01"].find.as_ref();
            find.map(|f| (f.at, f.hits.len()))
        };
        let (last, count) = at(&window).expect("the find bar is open");
        assert!(count > 1 && last == count - 1, "starts at the latest");
        press(&mut window, "find-previous");
        assert_eq!(at(&window), Some((last - 1, count)));
        press(&mut window, "find-next");
        assert_eq!(at(&window), Some((last, count)));
        press(&mut window, "find-close");
        assert_eq!(at(&window), None);
        asked.borrow_mut().clear();
        strike(&mut window, Key::Text("y".into()), Mods::default());
        assert_eq!(*asked.borrow(), ["input y"]);
    }

    #[test]
    fn dragging_selects_and_copying_does_not_interrupt() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_01");
        let (x, y) = window.find("terminal-ses_01").expect("a terminal");
        window.pointer_down(x - 200.0, y - 200.0);
        window.pointer_move(x, y - 200.0);
        window.pointer_up(x, y - 200.0);
        window.frame(1.0);
        asked.borrow_mut().clear();
        strike(&mut window, Key::Command('c'), ctrl());
        assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());
        strike(&mut window, Key::Command('c'), ctrl());
        assert_eq!(*asked.borrow(), ["input \\x03"]);
    }

    #[test]
    fn only_what_is_on_screen_has_a_stream() {
        let (mut window, asked) = window(1440.0);
        window.state.connected(1);
        asked.borrow_mut().clear();
        press(&mut window, "tile-ses_01");
        let count = |what: &str| asked.borrow().iter().filter(|a| **a == what).count();
        assert_eq!(count("attach ses_01"), 1);
        assert_eq!(count("attach ses_02"), 0);
        press(&mut window, "nav-fleet");
        assert_eq!(count("attach ses_01"), 2, "live, then as a thumbnail");
        assert_eq!(count("attach ses_02"), 1);
    }
}
