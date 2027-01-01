//! Form controls. What is typed lives in `App::fields`, under the key of its field.

use rune::{
    Align, Color, El, HasPopup, ScrollSpec, Side, TextEdit, Tx, col, el, icon, row, text,
    text_input,
};

use super::dialog::floating;
use super::parts::pressable;
use super::{Page, icons};
use crate::app::App;
use crate::theme::{BODY, CONTROL, LABEL, Theme};

const ROW: f32 = 32.0;

/// One thing to choose from.
pub struct Item<T> {
    pub value: T,
    pub label: String,
    pub enabled: bool,
}

pub fn item<T>(value: T, label: impl Into<String>) -> Item<T> {
    Item {
        value,
        label: label.into(),
        enabled: true,
    }
}

/// A control under its visible name, with what to know about it below.
pub fn named(t: &Theme, name: &str, control: El, hint: Option<&str>) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(text(name.to_owned()).font(LABEL).color(t.text))
        .child(control)
        .children(hint.map(|hint| text(hint.to_owned()).font(BODY).color(t.muted).wrap()))
}

fn field(app: &App, t: &Theme, key: &str, name: &str, placeholder: &str) -> El {
    let blank = TextEdit::default();
    let bound = key.to_owned();
    text_input(app.fields.get(key).unwrap_or(&blank), BODY)
        .key(key.to_owned())
        .label(name.to_owned())
        .w_full()
        .px(12.0)
        .radius(CONTROL)
        .fill(t.surface_2)
        .border(1.0, t.line)
        .color(t.text)
        .placeholder(placeholder.to_owned(), t.muted)
        .on_edit(move |app: &mut App| app.fields.entry(bound.clone()).or_default())
}

pub fn input(app: &App, t: &Theme, key: &str, name: &str, placeholder: &str) -> El {
    field(app, t, key, name, placeholder)
        .single_line()
        .h(ROW)
        .align_y(Align::Center)
}

/// A field for several lines.
pub fn area(app: &App, t: &Theme, key: &str, name: &str, placeholder: &str) -> El {
    let field = field(app, t, key, name, placeholder)
        .fill(Color::TRANSPARENT)
        .border(0.0, Color::TRANSPARENT);
    // It grows with its text, then scrolls, so it never covers what follows.
    col()
        .w_full()
        .py(8.0)
        .radius(CONTROL)
        .fill(t.surface_2)
        .border(1.0, t.line)
        .child(rune::auto_grow(field, 3, 8))
}

/// Something that is on or off, on one line with its name.
pub fn switch(
    t: &Theme,
    key: impl Into<String>,
    name: &str,
    hint: Option<&str>,
    on: bool,
    set: impl Fn(&mut App, bool, &mut Tx) + 'static,
) -> El {
    let knob = el().size(16.0, 16.0).radius(8.0);
    let track = row().size(36.0, 20.0).radius(10.0).padding(2.0);
    let track = if on {
        let knob = knob.fill(t.on_accent);
        track.fill(t.accent).justify_end().child(knob)
    } else {
        track.fill(t.muted).child(knob.fill(t.surface))
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(name.to_owned()).font(LABEL).color(t.text).wrap())
        .children(hint.map(|hint| text(hint.to_owned()).font(BODY).color(t.muted).wrap()));
    row()
        .key(key.into())
        .role("switch")
        .label(name.to_owned())
        .checked(on)
        .focusable(true)
        .radius(CONTROL)
        .w_full()
        .min_h(ROW)
        .gap(24.0)
        .center_y()
        .child(words)
        .child(track.a11y_hidden())
        .on_press(move |app: &mut App, tx: &mut Tx| set(app, !on, tx))
}

/// A few choices side by side, one of them taken.
pub fn segmented<T: Copy + PartialEq + 'static>(
    t: &Theme,
    key: &str,
    name: &str,
    items: &[(T, &str)],
    chosen: T,
    set: impl Fn(&mut App, T, &mut Tx) + Clone + 'static,
) -> El {
    let choices = items.iter().enumerate().map(|(n, (value, label))| {
        let (value, set) = (*value, set.clone());
        let here = value == chosen;
        let choice = pressable(t, format!("{key}-{n}"), move |app, tx| set(app, value, tx))
            .role("radio")
            .checked(here)
            .label((*label).to_owned())
            .h(ROW - 4.0)
            .px(12.0)
            .radius(CONTROL - 2.0)
            .center()
            .child(
                text((*label).to_owned())
                    .font(LABEL)
                    .color(if here { t.text } else { t.muted })
                    .nowrap(),
            );
        if here {
            choice.fill(t.surface).border(1.0, t.line)
        } else {
            choice
        }
    });
    row()
        .key(key.to_owned())
        .role("radiogroup")
        .label(name.to_owned())
        .focus_group()
        .self_start()
        .flex_wrap()
        .gap(2.0)
        .padding(2.0)
        .radius(CONTROL)
        .fill(t.surface_2)
        .children(choices)
}

/// A control that opens a list to choose from. `none` stands in while nothing is chosen.
pub fn select<T: Clone + PartialEq + 'static>(
    app: &App,
    page: &Page,
    (key, name): (&str, &str),
    items: Vec<Item<T>>,
    (chosen, none): (Option<&T>, &str),
    set: impl Fn(&mut App, T, &mut Tx) + Clone + 'static,
) -> El {
    let t = &page.t;
    let shown = items.iter().find(|i| Some(&i.value) == chosen);
    let (label, ink) = shown.map_or((none, t.muted), |i| (i.label.as_str(), t.text));
    let own = key.to_owned();
    let trigger = pressable(t, key, move |app, _| app.menu = Some(own.clone()))
        .role("combobox")
        .has_popup(HasPopup::Listbox)
        .expanded(app.menu.as_deref() == Some(key))
        .controls(format!("{key}-menu"))
        .label(name.to_owned())
        .a11y_value(label.to_owned())
        .w_full()
        .h(ROW)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .fill(t.surface_2)
        .border(1.0, t.line)
        .child(
            text(label.to_owned())
                .font(BODY)
                .color(ink)
                .grow(1.0)
                .truncate(),
        )
        .child(
            icon(&icons::CHEVRON_DOWN, 16.0)
                .color(t.muted)
                .a11y_hidden(),
        );
    menu(app, page, (key, name), items, chosen, set);
    trigger
}

/// The list beside the control named `key`, while that is the open one.
pub fn menu<T: Clone + PartialEq + 'static>(
    app: &App,
    page: &Page,
    (key, name): (&str, &str),
    items: Vec<Item<T>>,
    chosen: Option<&T>,
    set: impl Fn(&mut App, T, &mut Tx) + Clone + 'static,
) {
    if app.menu.as_deref() != Some(key) {
        return;
    }
    let t = &page.t;
    let longest = items.iter().map(|i| i.label.chars().count()).max();
    #[allow(clippy::cast_precision_loss)]
    let (longest, count) = (longest.unwrap_or(0) as f32, items.len().max(1) as f32);
    let start = items
        .iter()
        .position(|i| Some(&i.value) == chosen)
        .or_else(|| items.iter().position(|i| i.enabled));
    let empty = items.is_empty().then(|| {
        row().h(ROW).px(12.0).center_y().child(
            text("Nothing to choose from")
                .font(BODY)
                .color(t.muted)
                .nowrap(),
        )
    });
    let rows = items.into_iter().enumerate().map(|(n, item)| {
        let here = Some(&item.value) == chosen;
        let (value, set) = (item.value, set.clone());
        let pick = move |app: &mut App, tx: &mut Tx| {
            app.menu = None;
            set(app, value.clone(), tx);
        };
        let mark = if here {
            icon(&icons::CHECK, 16.0).color(t.text).a11y_hidden()
        } else {
            el().size(16.0, 16.0)
        };
        let ink = if item.enabled { t.text } else { t.muted };
        let line = pressable(t, format!("{key}-item-{n}"), pick)
            .role("option")
            .a11y_selected(here)
            .disabled(!item.enabled)
            .label(item.label.clone())
            .w_full()
            .h(ROW)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .child(mark)
            .child(text(item.label).font(BODY).color(ink).grow(1.0).truncate());
        if start == Some(n) {
            line.autofocus()
        } else {
            line
        }
    });
    let list = floating(page)
        .key(format!("{key}-menu"))
        .role("listbox")
        .label(name.to_owned())
        .radius(CONTROL + 4.0)
        .w((longest * 7.5 + 64.0).clamp(180.0, (page.window.0 - 32.0).min(480.0)))
        .h((count * ROW + 8.0).min(9.5 * ROW))
        .anchored_fit(key.to_owned(), Side::Bottom, Align::Start, 4.0)
        .modal(true, |app: &mut App| app.menu = None)
        .child(
            col()
                .key(format!("{key}-list"))
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .padding(4.0)
                .focus_group()
                .scroll(ScrollSpec::default())
                .children(empty)
                .children(rows),
        );
    page.over.borrow_mut().push(list);
}
