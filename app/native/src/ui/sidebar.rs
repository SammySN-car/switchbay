//! Where to go, and every running session one press away.

use rune::{El, ScrollSpec, Tx, col, icon, row, text};
use sb_protocol::SessionSummary;

use super::{Page, icons, parts};
use crate::commands::{Action, chord_of};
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
    let waiting = model.requests(page.now).len();
    let count = (waiting > 0).then(|| waiting.to_string());
    let inbox = item(t, "nav-inbox", |app, tx| app.go(Screen::Inbox, tx))
        .label(match waiting {
            0 => "Inbox".into(),
            n => format!("Inbox, {n} waiting"),
        })
        .child(icon(&icons::INBOX, 16.0).color(t.muted).a11y_hidden())
        .child(text("Inbox").font(LABEL).color(t.text).grow(1.0).nowrap())
        .children(count.map(|n| {
            text(n)
                .font(LABEL)
                .color(t.text)
                .font_features([(*b"tnum", 1)])
        }));
    let handoffs = item(t, "nav-handoffs", |app, tx| app.go(Screen::Handoffs, tx))
        .label("Handoffs")
        .child(
            icon(&icons::ARROW_RIGHT_LEFT, 16.0)
                .color(t.muted)
                .a11y_hidden(),
        )
        .child(text("Handoffs").font(LABEL).color(t.text).nowrap());
    let new = item(t, "new-session", |app, tx| app.run(Action::New, tx))
        .label("New session")
        .fill(t.surface_2)
        .border(1.0, t.line)
        .child(icon(&icons::PLUS, 16.0).color(t.text).a11y_hidden())
        .child(text("New session").font(LABEL).color(t.text).nowrap());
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
        .children(chord_of(Action::Palette).map(|c| text(c).font(BODY).color(t.muted).nowrap()));
    let screens = col()
        .role("navigation")
        .gap(4.0)
        .child(find)
        .child(marked(t, inbox, app.screen == Screen::Inbox))
        .child(marked(t, fleet, app.screen == Screen::Fleet))
        .child(marked(t, handoffs, app.screen == Screen::Handoffs));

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
