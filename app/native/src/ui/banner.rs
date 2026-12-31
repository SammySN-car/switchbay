//! News that stays above the screen until a person deals with it.

use rune::{El, LiveRegion, col, icon, row, text};
use sb_protocol::{HandoffReason, NoticeLevel};

use super::parts::{Look, button};
use super::{Page, icons, tile};
use crate::app::App;
use crate::banner::LIMIT;
use crate::theme::BODY;

pub fn view(app: &App, page: &Page) -> Option<El> {
    let t = &page.t;
    app.model.daemon.as_ref()?;
    let mut lines = Vec::new();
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
