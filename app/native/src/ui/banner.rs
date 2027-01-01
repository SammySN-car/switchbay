//! News that stays above the screen until a person deals with it.

use rune::{El, LiveRegion, col, icon, row, text};
use sb_protocol::{HandoffReason, NoticeLevel};

use super::parts::{Look, button, enabled};
use super::{Page, icons, tile};
use crate::app::{App, Dialog, Screen};
use crate::banner::LIMIT;
use crate::settings::Tab;
use crate::theme::BODY;
use crate::updates::{DAEMON_NEWS, Renewal, Update};

pub fn view(app: &App, page: &Page) -> Option<El> {
    let t = &page.t;
    app.model.daemon.as_ref()?;
    let mut lines: Vec<_> = [update(app, page), daemon(app, page)]
        .into_iter()
        .flatten()
        .collect();
    let lost = app.left_behind();
    if !lost.is_empty() {
        let words = match lost.len() {
            1 => format!("{} was running when Switchbay stopped.", lost[0].name),
            n => format!("{n} sessions were running when Switchbay stopped."),
        };
        let resume = lost.iter().any(|s| s.resumable).then(|| {
            let label = if lost.len() == 1 {
                "Resume"
            } else {
                "Resume all"
            };
            button(t, "restore", label, &Look::Primary, |app, _| {
                app.resume_left_behind();
            })
        });
        let dismiss = button(t, "restore-no", "Dismiss", &Look::Quiet, |app, _| {
            app.let_go();
        });
        let actions = row().gap(8.0).child(dismiss).children(resume);
        lines.push(line(
            page,
            "restore-news",
            NoticeLevel::Info,
            &words,
            actions,
        ));
    }
    for (n, news) in app.banners.iter().enumerate() {
        let hand = news.session_id.clone().filter(|_| news.code == LIMIT);
        let hand = hand.map(|id| {
            let key = format!("banner-hand-{n}");
            button(t, key, "Hand off", &Look::Primary, move |app, _| {
                app.banners.remove(n);
                app.open_handoff(&id, HandoffReason::LimitHit);
            })
        });
        let key = format!("banner-no-{n}");
        let dismiss = button(t, key, "Dismiss", &Look::Quiet, move |app, _| {
            app.banners.remove(n);
        });
        let actions = row().gap(8.0).child(dismiss).children(hand);
        let key = format!("banner-{n}");
        lines.push(line(page, &key, news.level, &news.message, actions));
    }
    if lines.is_empty() {
        return None;
    }
    Some(
        col()
            .w_full()
            .px(page.edge)
            .pt(12.0)
            .pb(4.0)
            .gap(8.0)
            .children(lines),
    )
}

/// A newer version, until a person installs it or puts it off.
fn update(app: &App, page: &Page) -> Option<El> {
    let t = &page.t;
    let (Update::Ready(release) | Update::Installing(release)) = &app.update else {
        return None;
    };
    let news = Update::news(release);
    if app.let_go.contains(&news) {
        return None;
    }
    let busy = matches!(app.update, Update::Installing(_));
    let words = if busy {
        format!("Downloading Switchbay {}.", release.version)
    } else {
        format!("Switchbay {} is available.", release.version)
    };
    let label = if busy { "Installing" } else { "Install" };
    let install = button(t, "update-install", label, &Look::Primary, |app, _| {
        app.install_update();
    });
    let later = button(t, "update-later", "Later", &Look::Quiet, move |app, _| {
        app.let_go.insert(news.clone());
    });
    let notes = button(
        t,
        "update-notes",
        "What changed",
        &Look::Quiet,
        |app, tx| {
            app.go(Screen::Settings(Tab::Diagnostics), tx);
        },
    );
    let actions = row()
        .gap(8.0)
        .child(later)
        .child(notes)
        .child(enabled(install, !busy).busy(busy));
    let level = NoticeLevel::Info;
    Some(line(page, "update-news", level, &words, actions))
}

/// An older daemon that live sessions hold in place.
fn daemon(app: &App, page: &Page) -> Option<El> {
    let t = &page.t;
    let live = app.model.live().len();
    let held = app.renewal != Renewal::Never && app.daemon_is_older() && live > 0;
    if !held || app.let_go.contains(DAEMON_NEWS) {
        return None;
    }
    let words = match live {
        1 => "The update finishes when your running session ends.".into(),
        n => format!("The update finishes when your {n} running sessions end."),
    };
    let now = button(
        t,
        "daemon-restart",
        "Finish now",
        &Look::Secondary,
        |app, _| {
            app.dialog = Some(Dialog::Restart);
        },
    );
    let later = button(t, "daemon-later", "Dismiss", &Look::Quiet, |app, _| {
        app.let_go.insert(DAEMON_NEWS.into());
    });
    let actions = row().gap(8.0).child(later).child(now);
    let level = NoticeLevel::Info;
    Some(line(page, "daemon-news", level, &words, actions))
}

fn line(page: &Page, key: &str, level: NoticeLevel, words: &str, actions: El) -> El {
    let t = &page.t;
    let (glyph, color) = match level {
        NoticeLevel::Info => (&icons::HISTORY, t.muted),
        NoticeLevel::Warn => (&icons::CIRCLE_ALERT, t.accent),
        NoticeLevel::Error => (&icons::TRIANGLE_ALERT, t.danger),
    };
    let words = text(words.to_owned())
        .live_region(LiveRegion::Polite)
        .font(BODY)
        .color(t.text)
        .grow(1.0)
        .min_w(200.0)
        .wrap();
    tile(t).key(key.to_owned()).w_full().py(12.0).child(
        row()
            .w_full()
            .gaps(8.0, 12.0)
            .flex_wrap()
            .center_y()
            .child(icon(glyph, 16.0).color(color).a11y_hidden())
            .child(words)
            .child(actions),
    )
}
