//! Every command and running session by name.

use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};

use super::dialog::floating;
use super::form::input;
use super::{Page, parts};
use crate::app::App;
use crate::commands::chord_of;
use crate::theme::BODY;

const ROW: f32 = 36.0;

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let found = app.found();
    let field = input(
        app,
        t,
        "palette",
        "Find or run",
        "Find a session or run a command",
    )
    .autofocus()
    .on_input_change(|app: &mut App, tx: &mut Tx| {
        app.pick = 0;
        tx.scroll_into_view("run-0");
    })
    .on_input_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
        let last = app.found().len().saturating_sub(1);
        app.pick = match event.key {
            Key::Down if app.pick < last => app.pick + 1,
            Key::Up if app.pick > 0 => app.pick - 1,
            Key::Down => 0,
            Key::Up => last,
            _ => return false,
        };
        tx.scroll_into_view(format!("run-{}", app.pick));
        true
    })
    .on_submit(|app: &mut App, tx: &mut Tx| {
        let picked = app.found().get(app.pick).map(|(action, _)| *action);
        if let Some(action) = picked {
            app.dialog = None;
            app.run(action, tx);
        }
    });
    let none = found.is_empty().then(|| {
        let words = text("Nothing by that name").role("status").font(BODY);
        row().h(ROW).px(12.0).center_y().child(words.color(t.muted))
    });
    let rows = found.into_iter().enumerate().map(|(n, (action, name))| {
        let here = n == app.pick;
        let run = move |app: &mut App, tx: &mut Tx| {
            app.dialog = None;
            app.run(action, tx);
        };
        let line = parts::pressable(t, format!("run-{n}"), run)
            .role("option")
            .a11y_selected(here)
            .label(name.clone())
            .w_full()
            .h(ROW)
            .px(12.0)
            .gap(16.0)
            .center_y()
            .child(text(name).font(BODY).color(t.text).grow(1.0).truncate())
            .children(
                chord_of(&app.prefs.keys, action)
                    .map(|c| text(c).font(BODY).color(t.muted).nowrap()),
            );
        if here { line.fill(t.surface_2) } else { line }
    });
    floating(page)
        .key("dialog")
        .role("dialog")
        .label("Commands")
        .w((page.window.0 - 32.0).min(560.0))
        .padding(12.0)
        .gap(8.0)
        .modal(true, |app: &mut App| app.dialog = None)
        .child(field)
        .child(
            col()
                .key("palette-list")
                .role("listbox")
                .label("Commands and sessions")
                .w_full()
                .h((10.0 * ROW).min(page.window.1 - 120.0))
                .scroll(ScrollSpec::default())
                .children(none)
                .children(rows),
        )
}
