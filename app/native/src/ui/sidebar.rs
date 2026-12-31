//! Where to go, and every running session one press away.

use rune::{El, Icon, ScrollSpec, col, icon, row, spacer, text};
use sb_protocol::{ApprovalStatus, SessionSummary};

use super::{Page, icons, parts};
use crate::model::state_label;
use crate::theme::{BODY, LABEL, Theme};
use crate::{App, Screen};

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let model = &app.model;
    let waiting = model
        .approvals
        .iter()
        .filter(|a| a.status == ApprovalStatus::Pending)
        .count();
    let fleet = nav(t, "nav-fleet", "Fleet", &icons::LAYOUT_GRID, 0)
        .on_press(|app: &mut App| app.go(Screen::Fleet));
    // The other five open once their screens exist.
    let screens = col()
        .role("navigation")
        .gap(4.0)
        .child(marked(t, fleet, app.screen == Screen::Fleet))
        .child(nav(t, "nav-inbox", "Inbox", &icons::INBOX, waiting))
        .child(nav(
            t,
            "nav-handoffs",
            "Handoffs",
            &icons::ARROW_RIGHT_LEFT,
            0,
        ))
        .child(nav(t, "nav-inventory", "Inventory", &icons::PACKAGE, 0))
        .child(nav(t, "nav-profiles", "Profiles", &icons::USERS, 0))
        .child(nav(t, "nav-settings", "Settings", &icons::SETTINGS, 0));

    let repos = model.by_repo().into_iter().map(|(repo, sessions)| {
        let name = text(repo.to_owned()).font(LABEL).color(t.muted).truncate();
        col()
            .key(format!("repo-{repo}"))
            .gap(4.0)
            .child(row().px(12.0).pb(4.0).child(name))
            .children(sessions.into_iter().map(|s| session(t, s, &app.screen)))
    });
    let foot = model.daemon.as_ref().map(|status| {
        text(status.clone())
            .role("status")
            .font(BODY)
            .color(t.muted)
            .truncate()
    });
    col()
        .key("sidebar")
        .role("complementary")
        .label("Sessions and screens")
        .h_full()
        .shrink()
        .min_h(0.0)
        .padding(12.0)
        .gap(24.0)
        .child(screens)
        .child(
            col()
                .key("sidebar-sessions")
                .grow(1.0)
                .min_h(0.0)
                .gap(20.0)
                .scroll(ScrollSpec::default())
                .children(repos),
        )
        .child(row().px(12.0).pb(4.0).children(foot))
}

fn item(t: &Theme, key: String) -> El {
    parts::pressable(t, key)
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
}

fn marked(t: &Theme, item: El, here: bool) -> El {
    let item = item.a11y_selected(here);
    if here { item.fill(t.surface_2) } else { item }
}

fn nav(t: &Theme, key: &str, label: &'static str, glyph: &'static Icon, count: usize) -> El {
    let mut item = item(t, key.into())
        .label(label)
        .child(icon(glyph, 16.0).color(t.muted).a11y_hidden())
        .child(text(label).font(LABEL).color(t.text).nowrap());
    if count > 0 {
        let waiting = text(count.to_string()).font(LABEL).color(t.accent);
        item = item
            .label(format!("{label}, {count} waiting"))
            .child(spacer())
            .child(waiting.font_features([(*b"tnum", 1)]));
    }
    item
}

fn session(t: &Theme, s: &SessionSummary, screen: &Screen) -> El {
    let here = *screen == Screen::Session(s.session_id.clone());
    let id = s.session_id.clone();
    let row = item(t, format!("open-{id}"))
        .label(format!("{}, {}", s.name, state_label(s.state.state)))
        .child(parts::state_icon(t, s.state.state))
        .child(
            text(s.name.clone())
                .font(BODY)
                .color(t.text)
                .grow(1.0)
                .truncate(),
        )
        .on_press(move |app: &mut App| app.go(Screen::Session(id.clone())));
    marked(t, row, here)
}
