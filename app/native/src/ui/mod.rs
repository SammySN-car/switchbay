//! The window: a title bar, the sidebar, and one screen.

mod fleet;
mod icons;
mod parts;
mod session;
mod sidebar;

use rune::{Align, Cx, El, col, el, row, text};
use sb_protocol::SessionSummary;

use crate::model::Model;
use crate::term::Metrics;
use crate::theme::{BODY, CARD, HEADING, LABEL, PANEL, Theme};
use crate::{App, Screen};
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
        metrics: Metrics::new(cx.env().scale),
        now,
        width: cx.window_width() - beside,
        edge: if wide { 24.0 } else { 16.0 },
    };
    let open = match &app.screen {
        Screen::Session(id) => app.model.session(id),
        Screen::Fleet => None,
    };
    let screen = match open {
        _ if app.model.daemon.is_none() => empty(
            &t,
            "Not connected to the daemon",
            "Sessions keep running in the background and appear here once it answers.",
        ),
        Some(open) => session::view(&app.model, open, &page),
        None if app.model.sessions.is_empty() => empty(
            &t,
            "No sessions yet",
            "Start an agent in a repository and it appears here.",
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
    if wide || !app.nav_open {
        return root;
    }
    root.child(drawer(&t, sidebar::view(app, &page), cx.window_height()))
}

fn title_bar(page: &Page, wide: bool, leading: f32, trailing: f32) -> El {
    let t = &page.t;
    let name = text("Switchbay").font(LABEL).color(t.text).nowrap();
    let mut left = row().gap(8.0).center_y();
    let mut right = row().gap(8.0).center_y();
    if wide {
        left = left.child(name);
        right = right.child(
            button(t, "commands", "Commands", &Look::Quiet)
                .child(text("Ctrl K").font(BODY).color(t.muted).nowrap()),
        );
    } else {
        let menu = icon_button(t, "menu", "Open the menu", &icons::MENU);
        left = left
            .child(menu.on_press(|app: &mut App| app.nav_open = true))
            .child(name);
        right = right.child(icon_button(t, "commands", "Commands", &icons::SEARCH));
    }
    // The commands and new-session actions arrive with those screens.
    right = right.child(button(t, "new-session", "New session", &Look::Secondary));
    row()
        .key("title-bar")
        .role("banner")
        .w_full()
        .h(BAR)
        .pl(leading.max(if wide { page.edge } else { 8.0 }))
        .pr(trailing.max(page.edge))
        .center_y()
        .justify_between()
        .window_drag()
        .child(left)
        .child(right)
}

/// The sidebar over the page: the only glass in the window.
fn drawer(t: &Theme, sidebar: El, window: f32) -> El {
    let close = icon_button(t, "close-menu", "Close the menu", &icons::X)
        .on_press(|app: &mut App| app.nav_open = false);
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

fn empty(t: &Theme, title: &'static str, hint: &'static str) -> El {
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
    use super::*;
    use rune::{Env, Runtime};

    fn window(width: f32) -> Runtime<App> {
        let app = App {
            model: crate::sample::model(1_800_000_000_000),
            ..App::default()
        };
        let mut window = Runtime::new(app, view, (width, 900.0), Env::new(true, 1.0));
        window.frame(0.0);
        window
    }

    fn press(window: &mut Runtime<App>, key: &str) {
        let (x, y) = window.find(key).expect("the control is on screen");
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        window.frame(1.0);
    }

    #[test]
    fn pressing_a_tile_opens_that_session_and_fleet_leads_back() {
        let mut window = window(1440.0);
        press(&mut window, "tile-ses_05");
        assert_eq!(window.state.screen, Screen::Session("ses_05".into()));
        press(&mut window, "nav-fleet");
        assert_eq!(window.state.screen, Screen::Fleet);
    }

    #[test]
    fn a_narrow_window_reaches_every_session_through_the_menu() {
        let mut window = window(375.0);
        press(&mut window, "menu");
        press(&mut window, "open-ses_05");
        assert_eq!(window.state.screen, Screen::Session("ses_05".into()));
        assert!(!window.state.nav_open);
    }
}
