//! Small pieces every screen shares.

use rune::{Color, El, Icon, LiveRegion, Tx, col, el, hex, icon, row, text};
use sb_protocol::{Profile, QuotaEntry, QuotaStatus, StateName};

use super::icons;
use crate::app::App;
use crate::model::{fullest, state_label};
use crate::theme::{BODY, CONTROL, LABEL, TITLE, Theme};

pub enum Look {
    /// The one main action of a view.
    Primary,
    Secondary,
    Quiet,
}

/// A 32-point button. Like every control here it takes what pressing it does, so none can be drawn
/// that does nothing.
pub fn button(
    t: &Theme,
    key: impl Into<String>,
    label: &str,
    look: &Look,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let (ink, fill, edge) = match look {
        Look::Primary => (t.on_accent, Some(t.accent), None),
        Look::Secondary => (t.text, Some(t.surface_2), Some(t.line)),
        Look::Quiet => (t.text, None, None),
    };
    let mut button = pressable(t, key, press)
        .label(label.to_owned())
        .h(32.0)
        .px(12.0)
        .gap(8.0)
        .center()
        .child(text(label.to_owned()).font(LABEL).color(ink).nowrap());
    if let Some(fill) = fill {
        button = button.fill(fill);
    }
    if let Some(edge) = edge {
        button = button.border(1.0, edge);
    }
    button
}

pub fn icon_button(
    t: &Theme,
    key: impl Into<String>,
    label: &str,
    glyph: &'static Icon,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    pressable(t, key, press)
        .label(label.to_owned())
        .help(label.to_owned())
        .size(32.0, 32.0)
        .center()
        .child(icon(glyph, 16.0).color(t.muted))
}

pub fn pressable(
    t: &Theme,
    key: impl Into<String>,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .role("button")
        .focusable(true)
        .radius(CONTROL)
        .hover(t.text.alpha(0.06))
        .press(t.text.alpha(0.1))
        .press_scale(0.97)
        .on_press(press)
}

/// Dims a control that cannot be used right now.
pub fn enabled(control: El, yes: bool) -> El {
    if yes {
        control
    } else {
        control.disabled(true).opacity(0.5)
    }
}

fn state_mark(t: &Theme, state: StateName) -> (&'static Icon, Color) {
    match state {
        StateName::NeedsYou => (&icons::CIRCLE_ALERT, t.accent),
        StateName::Error => (&icons::TRIANGLE_ALERT, t.danger),
        StateName::Done => (&icons::CIRCLE_CHECK, t.success),
        StateName::Working => (&icons::LOADER_CIRCLE, t.text),
        StateName::Idle => (&icons::CIRCLE, t.muted),
        StateName::Starting => (&icons::CIRCLE_DASHED, t.muted),
        StateName::Unknown => (&icons::CIRCLE_HELP, t.muted),
        StateName::Exited => (&icons::CIRCLE_MINUS, t.muted),
    }
}

pub fn state_icon(t: &Theme, state: StateName) -> El {
    let (glyph, color) = state_mark(t, state);
    icon(glyph, 16.0).color(color).a11y_hidden()
}

pub fn state(t: &Theme, state: StateName) -> El {
    row()
        .gap(8.0)
        .center_y()
        .child(state_icon(t, state))
        .child(text(state_label(state)).font(LABEL).color(t.text).nowrap())
}

/// A profile by its own colour and name.
pub fn profile(t: &Theme, profile: &Profile) -> El {
    let dot = hex(&profile.color).unwrap_or(t.muted);
    row()
        .gap(8.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(dot))
        .child(
            text(profile.name.clone())
                .font(BODY)
                .color(t.muted)
                .nowrap(),
        )
}

/// How much of a quota is gone, over the whole width it is given.
pub fn meter(t: &Theme, entry: &QuotaEntry) -> El {
    #[allow(clippy::cast_possible_truncation)]
    let used = fullest(entry).map_or(0.0, |w| w.used_percent.clamp(0.0, 100.0) as f32);
    let color = match entry.status {
        QuotaStatus::Limit => t.danger,
        QuotaStatus::Warn => t.accent,
        QuotaStatus::Ok | QuotaStatus::Unknown => t.muted,
    };
    let mut bar = row().w_full().h(6.0).radius(3.0).fill(t.surface_2);
    if used > 0.0 {
        bar = bar.child(el().h(6.0).grow(used).min_w(6.0).radius(3.0).fill(color));
    }
    if used < 100.0 {
        bar = bar.child(el().h(6.0).grow(100.0 - used));
    }
    bar.a11y_hidden()
}

/// Why something a person asked for did not happen.
pub fn trouble(t: &Theme, why: &str) -> El {
    let mark = icon(&icons::TRIANGLE_ALERT, 16.0).color(t.danger);
    let why = text(why.to_owned())
        .live_region(LiveRegion::Assertive)
        .font(BODY)
        .color(t.text)
        .shrink()
        .wrap();
    row().w_full().gap(8.0).child(mark.a11y_hidden()).child(why)
}

/// What a tile is about, and one line about it.
pub fn titled(t: &Theme, title: &str, blurb: &str) -> El {
    let title = text(title.to_owned()).role("heading").level(2).font(TITLE);
    let blurb = (!blurb.is_empty()).then(|| muted(t, blurb).wrap());
    col()
        .w_full()
        .gap(4.0)
        .child(title.color(t.text).wrap())
        .children(blurb)
}

pub fn muted(t: &Theme, words: impl Into<String>) -> El {
    text(words.into()).font(BODY).color(t.muted)
}

/// Names and what they stand for, in two columns.
pub fn facts(t: &Theme, facts: impl IntoIterator<Item = (String, String)>) -> El {
    let lines = facts.into_iter().map(|(name, value)| {
        let value = text(value).font(BODY).color(t.text).selectable(true);
        row()
            .w_full()
            .gap(16.0)
            .child(muted(t, name).w(128.0).wrap())
            .child(value.grow(1.0).min_w(0.0).wrap_anywhere())
    });
    col().w_full().gap(8.0).children(lines)
}
