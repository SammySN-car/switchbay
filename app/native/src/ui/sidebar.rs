//! Where to go, and every running session one press away.

use rune::{El, ScrollSpec, Tx, col, icon, row, text};
use sb_protocol::SessionSummary;

use super::{Page, icons, parts};
use crate::model::state_label;
use crate::theme::{BODY, LABEL, Theme};
use crate::{App, Screen};

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let model = &app.model;
    let fleet = item(t, "nav-fleet", |app, tx| app.go(Screen::Fleet, tx))
        .label("Fleet")
        .child(icon(&icons::LAYOUT_GRID, 16.0).color(t.muted).a11y_hidden())
        .child(text("Fleet").font(LABEL).color(t.text).nowrap());
    let screens =
        col()
            .role("navigation")
            .gap(4.0)
            .child(marked(t, fleet, app.screen == Screen::Fleet));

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

fn item(t: &Theme, key: impl Into<String>, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    parts::pressable(t, key, press)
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

fn session(t: &Theme, s: &SessionSummary, screen: &Screen) -> El {
    let here = *screen == Screen::Session(s.session_id.clone());
    let id = s.session_id.clone();
    let key = format!("open-{id}");
    let open = move |app: &mut App, tx: &mut Tx| app.go(Screen::Session(id.clone()), tx);
    let row = item(t, key, open)
        .label(format!("{}, {}", s.name, state_label(s.state.state)))
        .child(parts::state_icon(t, s.state.state))
        .child(
            text(s.name.clone())
                .font(BODY)
                .color(t.text)
                .grow(1.0)
                .truncate(),
        );
    marked(t, row, here)
}
