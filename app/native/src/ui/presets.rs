//! Custom commands and the form for one.

use rune::{El, Tx, col, row, text};
use serde_json::Value;

use super::dialog::{floating, heading};
use super::form::{area, input, item, menu, named, switch};
use super::parts::{Look, button, enabled, muted, titled, trouble};
use super::{Page, tile};
use crate::app::{App, Dialog};
use crate::presets::{KNOWN, features, found, preset_id, preset_name};
use crate::theme::{MONO, TITLE};

pub fn tiles(app: &App, page: &Page) -> Vec<El> {
    let t = &page.t;
    let blurb = "Run any command line in a session. Its state is a guess from what the terminal \
        shows, and it has no approvals or quota.";
    let taken = |id: &str| app.model.presets().iter().any(|p| preset_id(p) == id);
    let known = KNOWN.iter().enumerate();
    let known = known.filter(|(_, (command, _))| !taken(command));
    let known = known.map(|(n, (_, name))| item(Some(n), *name));
    let kinds: Vec<_> = known.chain([item(None, "Another command")]).collect();
    let new = ("preset-new", "New preset");
    menu(app, page, new, kinds, None, |app, known, tx| {
        app.open_preset(None, known, tx);
    });
    let new = button(t, new.0, new.1, &Look::Primary, |app, _| {
        app.menu = Some("preset-new".into());
    });
    let intro = row()
        .w_full()
        .gaps(12.0, 24.0)
        .flex_wrap()
        .center_y()
        .child(titled(t, "Presets", blurb).w(280.0).grow(1.0))
        .child(new.has_popup(rune::HasPopup::Listbox));
    let presets = app.model.presets();
    let mut tiles = vec![intro];
    tiles.extend(presets.iter().map(|p| entry(app, page, p)));
    if presets.is_empty() {
        tiles.push(tile(t).child(muted(t, "No presets yet.").role("status")));
    }
    tiles
}

fn entry(app: &App, page: &Page, preset: &Value) -> El {
    let t = &page.t;
    let id = preset_id(preset);
    let name = preset_name(preset);
    let command = preset["command"].as_str().unwrap_or_default();
    let words = preset["args"].as_array().into_iter().flatten();
    let words = words.filter_map(Value::as_str);
    let line: Vec<_> = std::iter::once(command).chain(words).collect();
    let about = [found(preset, app.model.preset_agent(id)), features(preset)];
    let about: Vec<_> = about.into_iter().filter(|part| !part.is_empty()).collect();
    let own = id.to_owned();
    let title = text(name.to_owned()).role("heading").level(2).font(TITLE);
    let on = switch(
        t,
        format!("preset-on-{id}"),
        "Offer it for new sessions",
        None,
        preset["enabled"] != false,
        move |app, on, _| app.switch_preset(&own, on),
    );
    let (edit, remove) = (id.to_owned(), id.to_owned());
    let edit = button(
        t,
        format!("preset-edit-{id}"),
        "Edit",
        &Look::Quiet,
        move |app, tx| app.open_preset(Some(edit.clone()), None, tx),
    );
    let remove = button(
        t,
        format!("preset-remove-{id}"),
        "Remove",
        &Look::Quiet,
        move |app, _| {
            app.dialog = Some(Dialog::RemovePreset {
                preset: remove.clone(),
            });
        },
    );
    let head = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(title.color(t.text).grow(1.0).min_w(0.0).wrap())
        .child(row().gap(4.0).child(edit).child(remove));
    let line = text(line.join(" ")).font(MONO).color(t.text).wrap();
    tile(t)
        .key(format!("preset-{id}"))
        .w_full()
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(head)
                .child(line)
                .child(muted(t, about.join(", ")).wrap()),
        )
        .child(on)
}

pub fn form(app: &App, page: &Page) -> El {
    let t = &page.t;
    let form = &app.preset;
    let title = if form.editing.is_none() {
        "New preset"
    } else {
        "Edit preset"
    };
    let submit = |app: &mut App, _: &mut Tx| app.save_preset();
    let line = |key, name, hint, about| {
        named(
            t,
            name,
            input(app, t, key, name, hint).on_submit(submit),
            about,
        )
    };
    let lines =
        |key, name, about| named(t, name, area(app, t, key, name, "One on each line"), about);
    let cancel = button(t, "dialog-no", "Cancel", &Look::Secondary, |app, _| {
        app.dialog = None;
    });
    let words = if form.busy { "Saving" } else { "Save preset" };
    let save = button(t, "dialog-yes", words, &Look::Primary, |app, _| {
        app.save_preset();
    });
    floating(page)
        .key("dialog")
        .role("dialog")
        .label(title)
        .w((page.window.0 - 32.0).min(520.0))
        .padding(24.0)
        .gap(20.0)
        .modal(false, |app: &mut App| app.dialog = None)
        .child(heading(
            t,
            title,
            "Switchbay runs exactly this command line and adds nothing to it.",
        ))
        .child(line(
            "preset.id",
            "ID",
            "",
            Some("Letters, digits, dots, dashes and underscores."),
        ))
        .child(line("preset.display_name", "Name", "The ID", None))
        .child(line("preset.command", "Command", "", None))
        .child(lines("preset.args", "Arguments", None))
        .child(lines(
            "preset.resume_args",
            "Arguments to resume",
            Some("{agentSessionId} stands for the conversation to continue."),
        ))
        .child(lines(
            "preset.initial_prompt_args",
            "Arguments for the first message",
            Some("{prompt} stands for the message. Handoffs to this command need it."),
        ))
        .child(lines(
            "preset.env",
            "Variables",
            Some("NAME=value. Do not put keys or passwords here."),
        ))
        .child(lines(
            "preset.prompt_patterns",
            "Signs that it waits for you",
            Some("Regular expressions for the last line on its screen."),
        ))
        .child(switch(
            t,
            "preset-enabled",
            "Offer it for new sessions",
            None,
            form.enabled,
            |app, on, _| app.preset.enabled = on,
        ))
        .children(form.error.as_ref().map(|why| trouble(t, why)))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(cancel)
                .child(enabled(save, !form.busy)),
        )
}
