//! What floats over the window: a dialog that waits for a person, and news that does not.

use rune::{El, LiveRegion, ScrollSpec, Tx, col, el, icon, row, text};
use sb_protocol::NoticeLevel;

use super::form::switch;
use super::parts::{Look, button, icon_button};
use super::{Page, accounts, handoff, icons, launch, palette, presets};
use crate::app::{App, Dialog, Notice};
use crate::model::agent_label;
use crate::theme::{BODY, CONTROL, PANEL, TITLE, Theme};

pub fn view(app: &App, dialog: &Dialog, page: &Page) -> El {
    match dialog {
        Dialog::Launch => return over(page, launch::view(app, page)),
        Dialog::Palette => return over(page, palette::view(app, page)),
        Dialog::Profile => return over(page, accounts::form(app, page)),
        Dialog::Preset => return over(page, presets::form(app, page)),
        Dialog::Handoff => return over(page, handoff::view(app, page)),
        Dialog::Chain(chain) => return over(page, handoff::chain(app, chain, page)),
        Dialog::Package { text } => return over(page, handoff::package(text, page)),
        _ => {}
    }
    let extra = match dialog {
        Dialog::ResumeSource { report, .. } => Some(tell(&page.t, *report)),
        Dialog::Quit | Dialog::Restart => Some(running(app, page)),
        _ => None,
    };
    let (title, detail, yes) = question(app, dialog);
    let cancel = |app: &mut App, _: &mut Tx| app.dialog = None;
    let mut no = button(&page.t, "dialog-no", "Cancel", &Look::Secondary, cancel);
    let mut go = button(&page.t, "dialog-yes", yes, &Look::Primary, App::confirm);
    // Enter should not end or delete anything by accident.
    if matches!(
        dialog,
        Dialog::Stop { .. }
            | Dialog::DeletePackage { .. }
            | Dialog::RemoveProfile { .. }
            | Dialog::RemovePreset { .. }
            | Dialog::Quit
            | Dialog::Restart
    ) {
        no = no.autofocus();
    } else {
        go = go.autofocus();
    }
    let card = floating(page)
        .key("dialog")
        .role("dialog")
        .label(title.clone())
        .w((page.window.0 - 32.0).min(400.0))
        .padding(24.0)
        .gap(24.0)
        .modal(true, |app: &mut App| app.dialog = None)
        .child(heading(&page.t, &title, &detail))
        .children(extra)
        .child(row().w_full().gap(8.0).justify_end().child(no).child(go));
    over(page, card)
}

/// What a dialog asks: its title, what follows from a yes, and the words on the button.
fn question(app: &App, dialog: &Dialog) -> (String, String, &'static str) {
    match dialog {
        Dialog::ResumeSource { dirty, .. } => {
            let detail = if *dirty {
                "Its folder has uncommitted changes. The agent continues with them in place."
            } else {
                "The agent the task came from continues its own conversation."
            };
            (
                "Resume the source session?".to_owned(),
                detail.to_owned(),
                if *dirty {
                    "Resume with changes"
                } else {
                    "Resume"
                },
            )
        }
        Dialog::DeletePackage { .. } => (
            "Delete this package?".to_owned(),
            "The summary and notes written for this handoff are removed from disk. The sessions \
             stay."
                .to_owned(),
            "Delete package",
        ),
        Dialog::RemoveProfile { profile } => {
            let name = app.model.profile(profile).map_or("", |p| p.name.as_str());
            (
                format!("Remove {name}?"),
                "Its settings folders and sign-ins stay on disk. Sessions that use it keep running."
                    .to_owned(),
                "Remove profile",
            )
        }
        Dialog::RemovePreset { preset } => (
            format!("Remove {preset}?"),
            "Sessions that already run it keep running.".to_owned(),
            "Remove preset",
        ),
        Dialog::CheckServers => (
            "Start every MCP server?".to_owned(),
            "Claude Code, Gemini CLI and Antigravity CLI start each server you configured and \
             connect to the remote ones, to see whether they answer. Codex CLI contacts its plugin \
             marketplaces."
                .to_owned(),
            "Start and check",
        ),
        Dialog::Quit => (
            "Quit Switchbay and end these sessions?".to_owned(),
            "Closing the window instead keeps them running.".to_owned(),
            "End and quit",
        ),
        Dialog::Restart => (
            "Restart to finish the update?".to_owned(),
            "These sessions end first. You can resume the ones that support it right after."
                .to_owned(),
            "End and restart",
        ),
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
        _ => (String::new(), String::new(), ""),
    }
}

/// The sessions an answer would end.
fn running(app: &App, page: &Page) -> El {
    let t = &page.t;
    let names = app.model.live().into_iter().enumerate().map(|(n, s)| {
        row()
            .key(format!("dialog-session-{n}"))
            .w_full()
            .gap(12.0)
            .justify_between()
            .child(
                text(s.name.clone())
                    .font(BODY)
                    .color(t.text)
                    .shrink()
                    .max_lines(1),
            )
            .child(text(agent_label(s.agent)).font(BODY).color(t.muted))
    });
    // A flood of sessions must not push the answers off the screen.
    col()
        .key("dialog-sessions")
        .w_full()
        .gap(8.0)
        .children(names.take(8).collect::<Vec<_>>())
        .children((app.model.live().len() > 8).then(|| {
            let more = format!("and {} more", app.model.live().len() - 8);
            text(more).font(BODY).color(t.muted)
        }))
}

fn tell(t: &Theme, report: bool) -> El {
    switch(
        t,
        "return-package",
        "Tell it what happened since",
        Some("Writes a package about the work done in the meantime."),
        report,
        |app, on, _| {
            if let Some(Dialog::ResumeSource { report, .. }) = &mut app.dialog {
                *report = on;
            }
        },
    )
}

pub fn heading(t: &Theme, title: &str, detail: &str) -> El {
    let title = text(title.to_owned()).role("heading").font(TITLE);
    let detail = text(detail.to_owned()).font(BODY).color(t.muted).wrap();
    col()
        .w_full()
        .gap(8.0)
        .child(title.color(t.text).wrap())
        .child(detail)
}

/// Dims the window and centres a card over it. A card taller than the window scrolls.
fn over(page: &Page, card: El) -> El {
    let (width, height) = page.window;
    el().key("scrim")
        .absolute(0.0, 0.0)
        .w(width)
        .h(height)
        .fill(rune::Color::srgb_u8(0, 0, 0).alpha(0.4))
        .scroll(ScrollSpec::default())
        .child(
            // Not stretched to the window, so a taller card scrolls from its top.
            col()
                .self_start()
                .w(width)
                .min_h(height)
                .py(16.0)
                .center()
                .child(card),
        )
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

pub fn notice(notice: &Notice, page: &Page) -> El {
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
        .max_w((page.window.0 - 32.0).min(560.0))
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
