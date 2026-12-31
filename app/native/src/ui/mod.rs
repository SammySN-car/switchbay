//! The window: a title bar, the sidebar, and one screen.

mod accounts;
mod approval;
mod banner;
mod diagnostics;
mod dialog;
mod fleet;
mod form;
mod handoff;
mod handoffs;
mod icons;
mod inbox;
mod inventory;
mod launch;
mod palette;
mod parts;
mod presets;
mod session;
mod settings;
mod sidebar;
mod timeline;

use std::cell::RefCell;

use rune::{Align, Cx, El, Ime, ScrollSpec, Tx, col, el, row, text};
use sb_protocol::SessionSummary;

use crate::app::{App, Screen, TERMINAL};
use crate::model::Model;
use crate::term::Metrics;
use crate::theme::{BODY, CARD, HEADING, LABEL, PANEL, Theme};
use parts::{Look, button, icon_button};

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
    window: (f32, f32),
    /// Open lists. They lie over everything else, dialogs too.
    over: RefCell<Vec<El>>,
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let t = Theme::resolve(app.prefs.theme, cx);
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
    if now < app.armed_at() {
        cx.wake_at_unix(app.armed_at());
    }

    let wide = cx.window_width() >= WIDE;
    let beside = if wide { SIDEBAR } else { 0.0 };
    let page = Page {
        t,
        metrics: Metrics::new(cx.env().scale, app.font_size()),
        now,
        width: cx.window_width() - beside,
        edge: if wide { 24.0 } else { 16.0 },
        window: (cx.window_width(), cx.window_height()),
        over: RefCell::default(),
    };
    let open = app.open_session().and_then(|id| app.model.session(id));
    let screen = match (&app.screen, open) {
        _ if app.model.daemon.is_none() => {
            let hint = "Sessions keep running in the background and appear here once it answers.";
            let hint = match &app.model.trouble {
                Some(why) => format!("{hint}\n{why}"),
                None => hint.into(),
            };
            empty(&t, "Not connected to the daemon", hint, None)
        }
        (Screen::Inbox, _) => inbox::view(app, &page),
        (Screen::Handoffs, _) => handoffs::view(app, &page),
        (Screen::Inventory, _) => inventory::view(app, &page),
        (Screen::Settings(tab), _) => settings::view(app, &page, *tab),
        (_, Some(_)) => session::view(app, &page),
        _ if app.model.sessions.is_empty() => empty(
            &t,
            "No sessions yet",
            "Start an agent in a repository and it appears here.".into(),
            Some(button(
                &t,
                "empty-new",
                "New session",
                &Look::Primary,
                |app, tx| {
                    app.open_launch(None, tx);
                },
            )),
        ),
        _ => fleet::view(&app.model, &page),
    };

    let insets = cx.chrome_insets();
    let bar = title_bar(&page, wide, insets.leading, insets.trailing);
    let mut body = row().w_full().grow(1.0).min_h(0.0);
    if wide {
        body = body.child(sidebar::view(app, &page).w(SIDEBAR));
    }
    let main = col()
        .role("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .children(banner::view(app, &page));
    let screen = col().w_full().grow(1.0).min_h(0.0).child(screen);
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
    let dialog = app.dialog.as_ref().map(|d| dialog::view(app, d, &page));
    root.children(menu)
        .children(dialog)
        .children(news.map(|n| dialog::notice(n, &page)))
        .children(page.over.take())
}

/// Text from an input method, which reaches the terminal that has the keyboard.
// shortcut: text still being composed shows only in the input method's own window, draw it at the
// caret if that is not enough.
pub fn typed(app: &mut App, event: &Ime, tx: &mut Tx) -> bool {
    let focused = tx.focused().and_then(|key| key.strip_prefix(TERMINAL));
    let (Ime::Commit(text), Some(id)) = (event, focused) else {
        return false;
    };
    app.send(id, text.clone().into_bytes());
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

fn empty(t: &Theme, title: &'static str, hint: String, action: Option<El>) -> El {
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
        .children(action.map(|a| row().pt(12.0).child(a)))
}

/// A screen that reads as one column: what it is, what narrows it down, and the tiles.
fn sheet(page: &Page, key: &str, title: &str, lead: Option<El>, tiles: Vec<El>) -> El {
    /// Lines longer than this are tiring to read, and buttons drift away from what they act on.
    const WIDTH: f32 = 880.0;
    let title = text(title.to_owned())
        .role("heading")
        .level(1)
        .font(HEADING);
    let head = col().w_full().gap(12.0).child(title.color(page.t.text));
    col()
        .key(key.to_owned())
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .px(page.edge)
        .pt(12.0)
        .pb(24.0)
        .child(
            col()
                .w_full()
                .max_w(WIDTH)
                .gap(24.0)
                .child(head.children(lead))
                .child(col().w_full().gap(16.0).children(tiles)),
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
    use crate::app::Dialog;
    use crate::commands::Action;
    use crate::daemon::{Ask, Link};
    use crate::shell::{Order, Shell};
    use crate::updates::{Renewal, Update};

    /// What the window asked the daemon for, in order.
    type Asked = Rc<RefCell<Vec<String>>>;

    fn window(width: f32) -> (Runtime<App>, Asked) {
        let asked = Asked::default();
        let log = asked.clone();
        let mut app = App::default();
        // Ahead of the clock, so no request runs out while a test is busy.
        app.model = crate::sample::model(crate::app::now() + 86_400_000);
        app.foreground = true;
        app.link = Link::new(move |ask| {
            log.borrow_mut().push(match ask {
                Ask::Call { method, params, .. } => {
                    let named = ["sessionId", "approvalId", "cwd"];
                    let about = named.iter().find_map(|key| params[*key].as_str());
                    let option = params["option"].as_str().unwrap_or_default();
                    let line = format!("{method} {} {option}", about.unwrap_or("-"));
                    line.trim_end().to_owned()
                }
                Ask::Input(_, bytes) => format!("input {}", bytes.escape_ascii()),
                Ask::Attach { session, .. } => format!("attach {session}"),
                Ask::Detach(_) => "detach".into(),
                Ask::Ack(..) => "ack".into(),
                Ask::Resize { cols, rows, .. } => format!("resize {cols}x{rows}"),
            });
        });
        let log = asked.clone();
        app.shell = Shell::new(move |order| match order {
            Order::Tray { .. } => {}
            Order::Toast { title, .. } => log.borrow_mut().push(format!("toast {title}")),
            order => log.borrow_mut().push(format!("{order:?}")),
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
        press(&mut window, "interrupt-ses_01");
        press(&mut window, "stop-ses_01");
        assert!(matches!(window.state.dialog, Some(Dialog::Stop { .. })));
        press(&mut window, "dialog-no");
        assert!(window.state.dialog.is_none());
        let sent = |what: &str| asked.borrow().iter().any(|a| a == what);
        assert!(sent("session.interrupt ses_01"));
        assert!(!sent("session.stop ses_01"));
        press(&mut window, "stop-ses_01");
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
        press(&mut window, "find-previous-ses_01");
        assert_eq!(at(&window), Some((last - 1, count)));
        press(&mut window, "find-next-ses_01");
        assert_eq!(at(&window), Some((last, count)));
        press(&mut window, "find-close-ses_01");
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

    fn write(window: &mut Runtime<App>, text: &str) {
        for letter in text.chars() {
            strike(window, Key::Text(letter.into()), Mods::default());
        }
    }

    fn answers(asked: &Asked) -> Vec<String> {
        let asked = asked.borrow();
        let sent = asked.iter().filter(|a| a.starts_with("approval.respond"));
        sent.cloned().collect()
    }

    /// Longer than a request needs to stand still before it takes an answer.
    fn settle(window: &mut Runtime<App>) {
        std::thread::sleep(std::time::Duration::from_millis(450));
        window.frame(1.0);
    }

    #[test]
    fn a_request_takes_no_answer_until_it_stood_still() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-inbox");
        // A slow machine may take longer over one press than a request has to stand still.
        window.state.desk.settled += 60_000;
        press(&mut window, "allow-apr_1");
        assert!(answers(&asked).is_empty(), "it only just appeared");
        // The window draws again only when asked to, and this is what asks for it.
        press(&mut window, "nav-inbox");
        settle(&mut window);
        press(&mut window, "allow-apr_1");
        press(&mut window, "allow-apr_1");
        assert_eq!(answers(&asked), ["approval.respond apr_1 allow_once"]);
    }

    #[test]
    fn a_window_in_the_background_answers_nothing() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-inbox");
        settle(&mut window);
        window.state.foreground = false;
        press(&mut window, "allow-apr_1");
        assert_eq!(answers(&asked), [""; 0]);
        assert!(window.state.notice.is_some());
    }

    #[test]
    fn a_held_key_answers_one_request() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-inbox");
        settle(&mut window);
        write(&mut window, "ddd");
        let sent = answers(&asked);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].ends_with(" deny"));
    }

    #[test]
    fn a_wide_session_rule_is_read_before_it_is_allowed() {
        let (mut window, asked) = window(1440.0);
        let request = window.state.model.approvals.iter_mut();
        let request = request.into_iter().find(|a| a.approval_id == "apr_1");
        request.expect("a request").suggestions = Some(vec![serde_json::json!({
            "type": "addRules", "behavior": "allow",
            "rules": [{ "toolName": "Bash", "ruleContent": "git push:*" }],
        })]);
        press(&mut window, "nav-inbox");
        settle(&mut window);
        press(&mut window, "allow-session-apr_1");
        settle(&mut window);
        assert_eq!(answers(&asked), [""; 0]);
        press(&mut window, "allow-session-apr_1");
        assert_eq!(answers(&asked), ["approval.respond apr_1 allow_session"]);
    }

    #[test]
    fn a_denial_with_a_message_needs_the_message() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_01");
        settle(&mut window);
        press(&mut window, "deny-message-apr_1");
        settle(&mut window);
        press(&mut window, "refusal-send");
        assert_eq!(answers(&asked), [""; 0]);
        press(&mut window, "refusal");
        write(&mut window, "Use a temp dir");
        press(&mut window, "refusal-send");
        assert_eq!(
            answers(&asked),
            ["approval.respond apr_1 deny_with_message"]
        );
    }

    #[test]
    fn the_new_session_form_starts_what_it_says() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_05");
        press(&mut window, "new-session");
        press(&mut window, "launch.agent");
        press(&mut window, "launch.agent-item-1");
        let agent = window.state.launch_agent().map(|a| a.agent);
        assert_eq!(agent, Some(sb_protocol::AgentId::Codex));
        press(&mut window, "dialog-yes");
        press(&mut window, "dialog-yes");
        let sent: Vec<_> = asked.borrow().clone();
        let sent: Vec<_> = sent
            .iter()
            .filter(|a| a.starts_with("session.launch"))
            .collect();
        assert_eq!(
            sent,
            [r"session.launch C:\work\web-app"],
            "once, in this folder"
        );
    }

    #[test]
    fn the_palette_goes_to_a_session_by_a_few_letters() {
        let (mut window, _) = window(1440.0);
        window.update(|app, tx| app.run(Action::Palette, tx));
        window.frame(1.0);
        write(&mut window, "vitest");
        strike(&mut window, Key::Enter, Mods::default());
        assert!(window.state.dialog.is_none());
        assert_eq!(window.state.screen, Screen::Session("ses_05".into()));
    }

    #[test]
    fn sessions_side_by_side_each_have_a_stream_and_one_has_the_keyboard() {
        let (mut window, asked) = window(1440.0);
        window.state.connected(1);
        press(&mut window, "tile-ses_01");
        asked.borrow_mut().clear();
        press(&mut window, "beside-ses_01");
        press(&mut window, "beside-ses_01-item-0");
        window.frame(1.0);
        let split = window.state.split.clone();
        assert_eq!(split.len(), 2);
        assert!(asked.borrow().contains(&format!("attach {}", split[1])));
        assert_eq!(window.state.open_session(), Some(split[1].as_str()));
        press(&mut window, "terminal-ses_01");
        assert_eq!(window.state.open_session(), Some("ses_01"));
        press(&mut window, "close-ses_01");
        assert_eq!(window.state.on_screen(), [split[1].as_str()]);
    }

    #[test]
    fn a_task_goes_to_another_agent_once_the_changes_are_accepted() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_01");
        press(&mut window, "handoff-ses_01");
        assert!(matches!(window.state.dialog, Some(Dialog::Handoff)));
        assert_eq!(
            asked.borrow().last().map(String::as_str),
            Some("handoff.prepare -")
        );
        let now = window.state.model.sessions[0].last_activity_at;
        let made = serde_json::from_value(crate::sample::draft(now)).expect("a draft");
        window.state.write("handoff.prompt", "Read the package.");
        window.state.take_draft(Ok(made));
        window.frame(1.0);
        let sent = |what: &str| asked.borrow().iter().any(|a| a.starts_with(what));
        press(&mut window, "dialog-yes");
        assert!(!sent("handoff.update"), "two changes are not accepted yet");
        press(&mut window, "handoff-dirty");
        press(&mut window, "dialog-yes");
        assert!(sent("handoff.update"));
        window.state.close_handoff();
        assert!(sent("handoff.cancel"), "an unused draft is dropped");
    }

    #[test]
    fn the_timeline_follows_the_open_session() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "tile-ses_01");
        press(&mut window, "timeline-ses_01");
        press(&mut window, "open-ses_05");
        press(&mut window, "timeline-close");
        assert!(window.state.log.is_none());
        let asked = asked.borrow();
        let read = asked.iter().filter(|a| a.starts_with("session.timeline"));
        let read: Vec<_> = read.collect();
        assert_eq!(read, ["session.timeline ses_01", "session.timeline ses_05"]);
    }

    #[test]
    fn sessions_a_stopped_daemon_left_behind_come_back_together() {
        let (mut window, asked) = window(1440.0);
        window.update(|app, _| {
            for session in app.model.sessions.iter_mut().filter(|s| !s.live).take(2) {
                session.exit = Some(crate::sample::lost());
            }
        });
        window.frame(1.0);
        press(&mut window, "restore");
        assert!(window.find("restore").is_none());
        let resumed = asked.borrow();
        let resumed = resumed.iter().filter(|a| a.starts_with("session.resume"));
        assert_eq!(resumed.count(), 2);
    }
    #[test]
    fn a_changed_setting_is_saved_or_put_back() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-settings");
        assert!(window.find("settings-save").is_none(), "nothing to save");
        for (button, sent) in [("settings-discard", false), ("settings-save", true)] {
            window.update(|app, _| {
                let on = app.chosen("notifications.enabled") == Some(&true.into());
                app.draft
                    .chosen
                    .insert("notifications.enabled", (!on).into());
            });
            window.frame(1.0);
            press(&mut window, button);
            let asked = asked.borrow();
            assert_eq!(asked.iter().any(|a| a.starts_with("config.set")), sent);
        }
    }

    #[test]
    fn a_shortcut_is_changed_by_pressing_it() {
        let (mut window, _) = window(1440.0);
        press(&mut window, "nav-settings");
        press(&mut window, "key-0");
        assert_eq!(window.state.recording, Some(Action::New));
        strike(&mut window, Key::Command('j'), ctrl());
        assert_eq!(window.state.recording, None);
        assert_eq!(window.state.prefs.keys, [(Action::New, "Ctrl+J".into())]);
        press(&mut window, "key-reset-0");
        assert_eq!(window.state.prefs.keys.len(), 0);
    }

    #[test]
    fn a_profile_is_removed_only_after_a_yes_and_never_its_folders() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-settings");
        press(&mut window, "settings-tab-1");
        assert!(window.find("profile-remove-prf_default").is_none());
        let removed = |asked: &Asked| {
            let asked = asked.borrow();
            asked.iter().any(|a| a.starts_with("profile.delete"))
        };
        press(&mut window, "profile-remove-prf_work");
        assert!(!removed(&asked));
        press(&mut window, "dialog-yes");
        assert!(removed(&asked));
    }

    #[test]
    fn a_new_preset_can_start_from_a_known_command() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-settings");
        press(&mut window, "settings-tab-2");
        press(&mut window, "preset-new");
        press(&mut window, "preset-new-item-0");
        assert_eq!(window.state.written("preset.command"), "opencode");
        // The first field has the focus, and Enter there saves.
        strike(&mut window, Key::Enter, Mods::default());
        let sent = |a: &String| a.starts_with("config.set");
        assert!(asked.borrow().iter().any(sent));
    }

    #[test]
    fn configured_servers_are_started_only_after_a_yes() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-inventory");
        press(&mut window, "stock-servers");
        let scans = |asked: &Asked| {
            let asked = asked.borrow();
            asked
                .iter()
                .filter(|a| a.starts_with("inventory.scan"))
                .count()
        };
        assert_eq!(scans(&asked), 0);
        press(&mut window, "dialog-yes");
        assert_eq!(scans(&asked), 1);
    }

    #[test]
    fn diagnostics_say_what_agents_changed_and_check_again() {
        let (mut window, asked) = window(1440.0);
        press(&mut window, "nav-settings");
        press(&mut window, "settings-tab-3");
        window.update(|app, _| app.checkup.results = crate::sample::footprints(0));
        window.frame(1.0);
        window.update(|app, _| app.footprint("footprint.check"));
        assert!(window.state.checkup.hashing);
        let sent = |a: &String| a.starts_with("footprint.check");
        assert!(asked.borrow().iter().any(sent));
    }

    fn sent(asked: &Asked, what: &str) -> bool {
        asked.borrow().iter().any(|a| a.starts_with(what))
    }

    #[test]
    fn a_session_that_waits_out_of_sight_sends_a_toast() {
        let (mut window, asked) = window(1440.0);
        let wait = |window: &mut Runtime<App>, id: &str| {
            window.update(|app, tx| {
                let session = app.model.session(id).expect("a session");
                let mut before = session.state.clone();
                before.state = sb_protocol::StateName::Working;
                let mut after = before.clone();
                after.state = sb_protocol::StateName::NeedsYou;
                after.since += 1;
                let news = serde_json::json!({
                    "sessionId": id, "state": after, "previous": before,
                    "claim": {
                        "state": "needsYou", "source": "hook", "at": after.since, "accepted": true,
                    },
                });
                app.notified("session.stateChanged", news, tx);
            });
        };
        press(&mut window, "tile-ses_01");
        wait(&mut window, "ses_01");
        assert!(!sent(&asked, "toast"), "it is on screen");
        wait(&mut window, "ses_02");
        assert!(sent(&asked, "toast"));
        asked.borrow_mut().clear();
        window.update(App::pause_alerts);
        wait(&mut window, "ses_04");
        assert!(!sent(&asked, "toast"), "paused");
    }

    #[test]
    fn quitting_asks_before_it_ends_sessions() {
        let (mut window, asked) = window(1440.0);
        window.update(App::quit);
        window.frame(1.0);
        assert!(matches!(window.state.dialog, Some(Dialog::Quit)));
        press(&mut window, "dialog-no");
        assert!(!sent(&asked, "daemon.shutdown"));
        window.update(App::quit);
        window.frame(1.0);
        window.frame(1.0);
        press(&mut window, "dialog-yes");
        assert!(sent(&asked, "daemon.shutdown"));
    }

    #[test]
    fn an_older_daemon_hands_over_once_nothing_runs() {
        let (mut window, asked) = window(1440.0);
        window.update(|app, _| {
            app.model.info["daemonVersion"] = "0.1.0".into();
            app.renewal = Renewal::Due;
            app.renew();
        });
        window.frame(1.0);
        assert!(!sent(&asked, "daemon.shutdown"), "sessions still run");
        press(&mut window, "daemon-restart");
        press(&mut window, "dialog-no");
        window.update(|app, _| {
            app.model.sessions.retain(|s| !s.live);
            app.renew();
            app.renew();
        });
        let asked = asked.borrow();
        let times = asked.iter().filter(|a| a.starts_with("daemon.shutdown"));
        assert_eq!(times.count(), 1);
    }

    #[test]
    fn an_update_is_installed_only_when_a_person_says_so() {
        let (mut window, asked) = window(1440.0);
        let release = crate::sample::release();
        window.update(|app, _| app.checked(Ok(Some(release.clone()))));
        window.frame(1.0);
        window.frame(1.0);
        assert!(!sent(&asked, "Install"));
        press(&mut window, "update-install");
        assert!(sent(&asked, "Install"));
        window.update(|app, tx| app.installed(Err("It broke.".into()), tx));
        assert_eq!(window.state.update, Update::Ready(release));
        window.frame(1.0);
        press(&mut window, "update-later");
        window.frame(1.0);
        assert!(window.find("update-install").is_none());
    }

    #[test]
    fn project_context_is_described_from_the_open_session() {
        let (mut window, asked) = window(1440.0);
        window.update(|app, tx| app.run(Action::CopyProject, tx));
        assert!(!sent(&asked, "Describe"), "no session is open");
        press(&mut window, "tile-ses_01");
        window.update(|app, tx| {
            app.run(Action::CopyProject, tx);
            app.run(Action::CopyScreen, tx);
        });
        assert!(sent(&asked, "Describe"));
        assert!(sent(&asked, "term.snapshotText ses_01"));
    }
}
