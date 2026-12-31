//! What floats over the window: a question that waits for an answer, and news that does not.

use rune::{Cx, El, LiveRegion, Tx, col, el, icon, row, text};
use sb_protocol::NoticeLevel;

use super::parts::{Look, button, icon_button};
use super::{Page, icons};
use crate::app::{App, Dialog, Notice};
use crate::theme::{BODY, CONTROL, PANEL, TITLE};

pub fn question(app: &App, dialog: &Dialog, page: &Page, cx: &Cx<App>) -> El {
    let (title, detail, yes) = match dialog {
        Dialog::Paste { text, .. } => (
            "Paste this much text?".to_owned(),
            format!(
                "{} characters on {} lines go to the terminal at once.",
                text.chars().count(),
                text.lines().count()
            ),
            "Paste",
        ),
        Dialog::Stop { session } => {
            let name = app.model.session(session).map_or("", |s| s.name.as_str());
            (
                format!("Stop {name}?"),
                "The agent gets a moment to finish, then its programs end. You can resume later."
                    .to_owned(),
                "Stop session",
            )
        }
    };
    let cancel = |app: &mut App, _: &mut Tx| app.dialog = None;
    let mut no = button(&page.t, "dialog-no", "Cancel", &Look::Secondary, cancel);
    let mut go = button(&page.t, "dialog-yes", yes, &Look::Primary, App::confirm);
    // Enter should not end a session by accident.
    if matches!(dialog, Dialog::Stop { .. }) {
        no = no.autofocus();
    } else {
        go = go.autofocus();
    }
    let card = floating(page)
        .key("dialog")
        .role("dialog")
        .label(title.clone())
        .w((cx.window_width() - 32.0).min(400.0))
        .padding(24.0)
        .gap(24.0)
        .modal(true, |app: &mut App| app.dialog = None)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text(title)
                        .role("heading")
                        .font(TITLE)
                        .color(page.t.text)
                        .wrap(),
                )
                .child(text(detail).font(BODY).color(page.t.muted).wrap()),
        )
        .child(row().w_full().gap(8.0).justify_end().child(no).child(go));
    over(cx, card)
}

/// Dims the window and centres a card over it.
pub fn over(cx: &Cx<App>, card: El) -> El {
    el().absolute(0.0, 0.0)
        .w(cx.window_width())
        .h(cx.window_height())
        .center()
        .fill(rune::Color::srgb_u8(0, 0, 0).alpha(0.4))
        .child(card)
}

pub fn floating(page: &Page) -> El {
    let t = &page.t;
    col()
        .radius(PANEL)
        .fill(t.glass)
        .backdrop_blur(24.0)
        .border_gradient(1.0, t.glass_edge, t.line)
        .shadow(12.0, 32.0, t.shadow)
}

pub fn notice(notice: &Notice, page: &Page, cx: &Cx<App>) -> El {
    let t = &page.t;
    let (glyph, color, live) = match notice.level {
        NoticeLevel::Info => (&icons::CIRCLE_CHECK, t.muted, LiveRegion::Polite),
        NoticeLevel::Warn => (&icons::CIRCLE_ALERT, t.accent, LiveRegion::Polite),
        NoticeLevel::Error => (&icons::TRIANGLE_ALERT, t.danger, LiveRegion::Assertive),
    };
    let close = icon_button(t, "notice-close", "Dismiss", &icons::X, |app, _| {
        app.notice = None;
    });
    let pill = floating(page)
        .key("notice")
        .radius(CONTROL + 8.0)
        .max_w((cx.window_width() - 32.0).min(560.0))
        .child(
            row()
                .gap(12.0)
                .pl(16.0)
                .pr(8.0)
                .py(8.0)
                .center_y()
                .child(icon(glyph, 16.0).color(color).a11y_hidden())
                .child(
                    text(notice.text.clone())
                        .live_region(live)
                        .font(BODY)
                        .color(t.text)
                        .shrink()
                        .wrap(),
                )
                .child(close),
        );
    row()
        .pin(Some(16.0), None, Some(16.0), Some(16.0))
        .justify_center()
        .child(pill)
}
