//! Where to go, and every running session one press away.

use rune::{El, Icon, ScrollSpec, Tx, col, icon, row, text};
use sb_protocol::SessionSummary;

use super::{Page, icons, parts};
use crate::commands::{Action, chord_of};
use crate::model::state_label;
use crate::settings::Tab;
use crate::theme::{BODY, LABEL, Theme};
use crate::{App, Screen};

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let model = &app.model;
    let to = |key: &str, name: &str, glyph: &'static Icon, screen: Screen| {
        let here = match (&app.screen, &screen) {
            (Screen::Settings(_), Screen::Settings(_)) => true,
            (open, screen) => open == screen,
        };
        let go = move |app: &mut App, tx: &mut Tx| app.go(screen.clone(), tx);
        let entry = item(t, key, go)
            .label(name.to_owned())
            .child(icon(glyph, 16.0).color(t.muted).a11y_hidden())
            .child(
                text(name.to_owned())
                    .font(LABEL)
                    .color(t.text)
                    .grow(1.0)
                    .nowrap(),
            );
        marked(t, entry, here)
    };
    let waiting = model.requests(page.now).len();
    let mut inbox = to("nav-inbox", "Inbox", &icons::INBOX, Screen::Inbox);
    if waiting > 0 {
        let count = text(waiting.to_string()).font(LABEL).color(t.text);
        inbox = inbox
            .label(format!("Inbox, {waiting} waiting"))
            .child(count.font_features([(*b"tnum", 1)]));
    }
    let (new, find) = starts(app, t);
    let screens = col()
        .role("navigation")
        .gap(4.0)
        .child(find)
        .child(inbox)
        .child(to("nav-fleet", "Fleet", &icons::LAYOUT_GRID, Screen::Fleet))
        .child(to(
            "nav-handoffs",
            "Handoffs",
            &icons::ARROW_RIGHT_LEFT,
            Screen::Handoffs,
        ))
        .child(to(
            "nav-inventory",
            "Inventory",
            &icons::PACKAGE,
            Screen::Inventory,
        ));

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
        .child(col().gap(12.0).child(new).child(screens))
        .child(
            col()
                .key("sidebar-sessions")
                .grow(1.0)
                .min_h(0.0)
                .gap(20.0)
                .scroll(ScrollSpec::default())
                .children(repos),
        )
        .child(
            col()
                .gap(8.0)
                .child(to(
                    "nav-settings",
                    "Settings",
                    &icons::SETTINGS,
                    Screen::Settings(Tab::Settings),
                ))
                .child(row().px(12.0).pb(4.0).children(foot)),
        )
}

/// What starts something: a new session, or the list of commands.
fn starts(app: &App, t: &Theme) -> (El, El) {
    let new = item(t, "new-session", |app, tx| app.run(Action::New, tx))
        .label("New session")
        .fill(t.surface_2)
        .border(1.0, t.line)
        .child(icon(&icons::PLUS, 16.0).color(t.text).a11y_hidden())
        .child(text("New session").font(LABEL).color(t.text).nowrap());
    let chord = chord_of(&app.prefs.keys, Action::Palette);
    let find = item(t, "find-or-run", |app, tx| app.run(Action::Palette, tx))
        .label("Find or run")
        .child(icon(&icons::SEARCH, 16.0).color(t.muted).a11y_hidden())
        .child(
            text("Find or run")
                .font(LABEL)
                .color(t.text)
                .grow(1.0)
                .nowrap(),
        )
        .children(chord.map(|c| text(c).font(BODY).color(t.muted).nowrap()));
    (new, find)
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
