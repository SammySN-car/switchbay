//! Settings: how this window looks, which keys it takes, and what the daemon keeps.

use rune::{El, col, row, text};
use serde_json::Value;

use super::form::{area, input, item, named, segmented, select, switch};
use super::parts::{Look, button, enabled, icon_button, muted, titled, trouble};
use super::{Page, accounts, diagnostics, icons, presets, sheet, tile};
use crate::app::{App, Screen};
use crate::commands::{REBINDABLE, chord_of, name_of};
use crate::settings::{Kind, SECTIONS, Section, Setting, Tab, field};
use crate::theme::{BODY, Choice, LABEL};

/// Choices with more letters than this go in a list, so they never run off a narrow window.
const SIDE_BY_SIDE: usize = 30;

pub fn view(app: &App, page: &Page, tab: Tab) -> El {
    let t = &page.t;
    let tabs = segmented(
        t,
        "settings-tab",
        "Settings",
        &[
            (Tab::Settings, "General"),
            (Tab::Profiles, "Profiles"),
            (Tab::Presets, "Presets"),
            (Tab::Diagnostics, "Diagnostics"),
        ],
        tab,
        |app, tab, tx| app.go(Screen::Settings(tab), tx),
    );
    let tiles = match tab {
        Tab::Settings => settings(app, page),
        Tab::Profiles => accounts::tiles(app, page),
        Tab::Presets => presets::tiles(app, page),
        Tab::Diagnostics => diagnostics::tiles(app, page),
    };
    let sheet = sheet(page, "settings", "Settings", Some(tabs), tiles);
    if tab != Tab::Settings {
        return sheet;
    }
    col()
        .w_full()
        .h_full()
        .child(col().w_full().grow(1.0).min_h(0.0).child(sheet))
        .children(save_bar(app, page))
}

fn settings(app: &App, page: &Page) -> Vec<El> {
    let t = &page.t;
    let more = switch(
        t,
        "settings-advanced",
        "Show advanced settings",
        Some("Agents, timings, history and logging. The defaults suit almost everyone."),
        app.draft.advanced,
        |app, on, _| app.draft.advanced = on,
    );
    let sections = SECTIONS.iter().filter(|s| !s.advanced);
    let advanced = SECTIONS.iter().filter(|s| s.advanced && app.draft.advanced);
    let mut tiles = vec![look(app, page), keyboard(app, page)];
    tiles.extend(sections.map(|s| section(app, page, s)));
    tiles.push(tile(t).child(more));
    tiles.extend(advanced.map(|s| section(app, page, s)));
    if let Some(path) = &app.model.config_path {
        let words = format!("The daemon keeps its settings in {path}");
        tiles.push(muted(t, words).selectable(true).wrap());
    }
    tiles
}

fn look(app: &App, page: &Page) -> El {
    let t = &page.t;
    let theme = segmented(
        t,
        "theme",
        "Theme",
        &[
            (Choice::System, "System"),
            (Choice::Light, "Light"),
            (Choice::Dark, "Dark"),
            (Choice::Contrast, "High contrast"),
        ],
        app.prefs.theme,
        |app, theme, _| app.set_theme(theme),
    );
    let head = titled(t, "Appearance", "Changes here apply at once.");
    tile(t).gap(20.0).child(head).child(theme)
}

fn keyboard(app: &App, page: &Page) -> El {
    let t = &page.t;
    let rows = REBINDABLE.iter().enumerate().map(|(n, action)| {
        let action = *action;
        let own = app.prefs.keys.iter().any(|(a, _)| *a == action);
        let recording = app.recording == Some(action);
        let chord = chord_of(&app.prefs.keys, action);
        let label = match &chord {
            _ if recording => "Press keys",
            Some(chord) => chord,
            None => "None",
        };
        let name = name_of(action);
        let pick = button(
            t,
            format!("key-{n}"),
            label,
            if recording {
                &Look::Primary
            } else {
                &Look::Secondary
            },
            move |app, _| app.recording = (app.recording != Some(action)).then_some(action),
        )
        .label(format!("{name}: {label}"))
        .on_key(|app: &mut App, event, _| app.record(event));
        let reset = own.then(|| {
            let words = format!("Use the usual shortcut for {name}");
            icon_button(
                t,
                format!("key-reset-{n}"),
                &words,
                &icons::X,
                move |app, _| {
                    app.reset_key(action);
                },
            )
        });
        row()
            .w_full()
            .gap(16.0)
            .center_y()
            .child(
                text(name)
                    .font(BODY)
                    .color(t.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            )
            .child(row().gap(4.0).children(reset).child(pick))
    });
    let blurb = "Press a shortcut to change it. Escape keeps the old one. The terminal gets every \
        key that is not listed here.";
    tile(t)
        .gap(20.0)
        .child(titled(t, "Keyboard", blurb))
        .child(col().w_full().gap(8.0).children(rows))
}

fn section(app: &App, page: &Page, section: &'static Section) -> El {
    let t = &page.t;
    let controls = section.settings.iter().map(|s| control(app, page, s));
    tile(t)
        .gap(20.0)
        .child(titled(t, section.title, section.blurb))
        .children(controls)
}

fn control(app: &App, page: &Page, setting: &'static Setting) -> El {
    let t = &page.t;
    let Setting {
        key, title, hint, ..
    } = *setting;
    let id = field(key);
    let about = (!hint.is_empty()).then_some(hint);
    let chosen = app.chosen(key);
    let control = match setting.kind {
        Kind::Bool => {
            let on = chosen.and_then(Value::as_bool).unwrap_or_default();
            return switch(t, id, title, about, on, move |app, on, _| {
                app.draft.chosen.insert(key, on.into());
            });
        }
        Kind::Choice(choices) => {
            let chosen = chosen.and_then(Value::as_str).unwrap_or_default();
            let set = move |app: &mut App, value: &'static str, _: &mut rune::Tx| {
                app.draft.chosen.insert(key, value.into());
            };
            let letters: usize = choices.iter().map(|(_, label)| label.len()).sum();
            let known = choices.iter().find(|(value, _)| *value == chosen);
            if letters <= SIDE_BY_SIDE {
                let chosen = known.map_or("", |(value, _)| *value);
                segmented(t, &id, title, choices, chosen, set)
            } else {
                let items = choices.iter().map(|(value, label)| item(*value, *label));
                let known = (known.map(|(value, _)| value), chosen);
                let list = select(app, page, (&id, title), items.collect(), known, set);
                list.max_w(320.0)
            }
        }
        Kind::Number(unit) => row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(submits(input(app, t, &id, title, "").w(112.0)))
            .children((!unit.is_empty()).then(|| muted(t, unit))),
        Kind::Text => submits(input(app, t, &id, title, "")),
        Kind::Long | Kind::List | Kind::Json => area(app, t, &id, title, ""),
    };
    named(t, title, control, about)
}

fn submits(input: El) -> El {
    input.on_submit(|app: &mut App, _: &mut rune::Tx| app.save_settings())
}

/// Stays in view while something here is not saved yet.
fn save_bar(app: &App, page: &Page) -> Option<El> {
    let t = &page.t;
    let count = app.unsaved().len();
    if count == 0 && app.draft.error.is_none() {
        return None;
    }
    let words = if count == 1 {
        "1 change not saved".into()
    } else {
        format!("{count} changes not saved")
    };
    let words = text(words)
        .role("status")
        .font(LABEL)
        .color(t.text)
        .nowrap();
    let discard = button(
        t,
        "settings-discard",
        "Discard",
        &Look::Secondary,
        |app, _| {
            app.open_settings();
        },
    );
    let label = if app.draft.busy { "Saving" } else { "Save" };
    let save = button(t, "settings-save", label, &Look::Primary, |app, _| {
        app.save_settings();
    });
    let actions = row()
        .gap(8.0)
        .child(discard)
        .child(enabled(save, !app.draft.busy));
    let line = row()
        .w_full()
        .gaps(8.0, 16.0)
        .flex_wrap()
        .center_y()
        .justify_between()
        .child(words)
        .child(actions);
    let bar = col()
        .key("settings-bar")
        .w_full()
        .px(page.edge)
        .py(12.0)
        .gap(12.0)
        .fill(t.surface)
        .border(1.0, t.line)
        .children(app.draft.error.as_ref().map(|why| trouble(t, why)))
        .child(line);
    Some(bar)
}
