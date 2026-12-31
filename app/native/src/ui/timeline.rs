//! What happened in the open session, beside its terminal.

use rune::{El, ScrollSpec, Tx, col, row, text};
use sb_protocol::{Source, TimelineEvent, TimelineEventKind};

use super::form::{input, item, select};
use super::parts::{Look, button, enabled, icon_button, muted, trouble};
use super::{Page, icons, tile};
use crate::app::App;
use crate::model::span;
use crate::theme::{BODY, LABEL, TITLE};
use crate::timeline::{KINDS, Log, SEARCH, kind_label};

pub fn view(app: &App, log: &Log, page: &Page) -> El {
    let t = &page.t;
    let every = std::iter::once(item(None::<TimelineEventKind>, "Every event"));
    let kinds = every.chain(KINDS.iter().map(|(kind, label)| item(Some(*kind), *label)));
    let kind = select(
        app,
        page,
        ("timeline-kind", "Kind of event"),
        kinds.collect(),
        (Some(&log.kind), ""),
        |app, kind, _| {
            if let Some(log) = &mut app.log {
                log.kind = kind;
            }
            app.refilter_timeline();
        },
    );
    let head = row()
        .w_full()
        .center_y()
        .justify_between()
        .child(
            text("Timeline")
                .role("heading")
                .level(2)
                .font(TITLE)
                .color(t.text),
        )
        .child(icon_button(
            t,
            "timeline-close",
            "Close the timeline",
            &icons::X,
            |app, _| app.log = None,
        ));
    let note = match (&log.error, log.busy, log.events.is_empty()) {
        (Some(why), ..) => Some(trouble(t, why)),
        (None, true, true) => Some(muted(t, "Loading").role("status")),
        (None, false, true) => Some(muted(t, "Nothing like that happened yet.").role("status")),
        _ => None,
    };
    let more = log.more.then(|| {
        let more = button(
            t,
            "timeline-more",
            "Show older",
            &Look::Secondary,
            |app, _| app.older_events(),
        );
        row().child(enabled(more, !log.busy))
    });
    let search = input(app, t, SEARCH, "Search the timeline", "Search")
        .on_submit(|app: &mut App, _: &mut Tx| app.refilter_timeline());
    tile(t)
        .key("timeline")
        .role("complementary")
        .label("Timeline")
        .h_full()
        .gap(12.0)
        .child(head)
        .child(search)
        .child(kind)
        .child(
            col()
                .key("timeline-events")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(16.0)
                .scroll(ScrollSpec::default())
                .children(log.events.iter().map(|e| event(e, page)))
                .children(note)
                .children(more),
        )
}

fn event(e: &TimelineEvent, page: &Page) -> El {
    let t = &page.t;
    let ago = match span(page.now - e.at).as_str() {
        "now" => "just now".to_owned(),
        span => format!("{span} ago"),
    };
    col()
        .key(format!("event-{}", e.event_id))
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .justify_between()
                .child(
                    text(kind_label(e.kind))
                        .font(LABEL)
                        .color(t.text)
                        .shrink()
                        .truncate(),
                )
                .child(muted(t, ago).nowrap()),
        )
        .child(
            text(e.summary.clone())
                .font(BODY)
                .color(t.text)
                .selectable(true)
                .wrap()
                .max_lines(6),
        )
        .child(muted(t, format!("From {}", source_label(e.source))))
}

fn source_label(source: Source) -> &'static str {
    match source {
        Source::Hook => "a hook",
        Source::AppServer => "the app server",
        Source::StatusCmd => "the status command",
        Source::AgentsJson => "the agent's session list",
        Source::Title => "the terminal title",
        Source::Osc7501 | Source::Osc9 | Source::Osc777 | Source::Bell => "a terminal signal",
        Source::Heuristic => "the terminal's output",
        Source::Process => "the process",
        Source::User => "you",
        Source::Daemon => "Switchbay",
    }
}
