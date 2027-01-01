//! Every session at a glance, the one that most needs a person first and largest.

use rune::{El, GridTrack, ScrollSpec, Tx, col, el, row, spacer, text};
use sb_protocol::{QuotaEntry, SessionSummary, StateName};

use super::{Page, parts, profile_of, tile};
use crate::model::{
    Model, agent_label, fullest, place_line, quota_note, request_line, span, state_label,
    window_label,
};
use crate::term;
use crate::theme::{BODY, CONTROL, HEADING, LABEL, MONO, TITLE};
use crate::{App, Screen};

const GAP: f32 = 16.0;

pub fn view(model: &Model, page: &Page) -> El {
    let cols = match page.width {
        ..560.0 => 1,
        560.0..900.0 => 2,
        _ => 3,
    };
    let live = model.live();
    let ended = model.ended();
    let mut tiles = Vec::new();
    if let Some((lead, rest)) = live.split_first() {
        tiles.push((2, session(model, lead, page, true)));
        tiles.push((1, quota(model, page)));
        tiles.extend(rest.iter().map(|s| (1, session(model, s, page, false))));
    }
    if !ended.is_empty() {
        tiles.push((cols, ended_tile(&ended, page, cols)));
    }
    let spans: Vec<_> = tiles.iter().map(|(span, _)| *span).collect();
    let placed = tiles
        .into_iter()
        .zip(placement(cols, &spans))
        .map(|((_, tile), (col, span, row))| tile.grid_place(col, span, row, 1));
    let grid = el()
        .w_full()
        .grid_columns(&vec![GridTrack::new(0.0, 1.0); cols])
        .gap(GAP)
        .children(placed);
    col()
        .key("fleet")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .px(page.edge)
        .pt(12.0)
        .pb(24.0)
        .gap(20.0)
        .child(summary(model, page))
        .child(grid)
}

/// Column, columns and row for tiles laid out in order. A tile before a gap grows to fill it, so
/// every row ends on the same edge.
fn placement(cols: usize, spans: &[usize]) -> Vec<(usize, usize, usize)> {
    let mut placed: Vec<(usize, usize, usize)> = Vec::with_capacity(spans.len());
    let (mut col, mut row) = (0, 0);
    for span in spans.iter().map(|s| (*s).min(cols)) {
        if col + span > cols {
            if let Some(last) = placed.last_mut() {
                last.1 += cols - col;
            }
            (col, row) = (0, row + 1);
        }
        placed.push((col, span, row));
        col += span;
    }
    if let Some(last) = placed.last_mut() {
        last.1 += cols - col;
    }
    placed
}

fn summary(model: &Model, page: &Page) -> El {
    let t = &page.t;
    let title = match model.count(StateName::NeedsYou) {
        0 => "Nothing needs you".into(),
        1 => "1 session needs you".into(),
        n => format!("{n} sessions need you"),
    };
    let rest: Vec<_> = [
        (StateName::Error, "with an error"),
        (StateName::Done, "done"),
        (StateName::Working, "working"),
        (StateName::Idle, "idle"),
        (StateName::Starting, "starting"),
        (StateName::Unknown, "in an unknown state"),
    ]
    .into_iter()
    .map(|(state, word)| (model.count(state), word))
    .filter(|(count, _)| *count > 0)
    .map(|(count, word)| format!("{count} {word}"))
    .collect();
    row()
        .gaps(4.0, 12.0)
        .flex_wrap()
        .items_baseline()
        .child(
            text(title)
                .role("heading")
                .level(1)
                .font(HEADING)
                .color(t.text),
        )
        .child(text(rest.join(", ")).font(BODY).color(t.muted))
}

fn session(model: &Model, s: &SessionSummary, page: &Page, lead: bool) -> El {
    let t = &page.t;
    let state = s.state.state;
    let detail = s.state.detail.clone().filter(|_| !lead);
    let label = [
        Some(s.name.as_str()),
        Some(state_label(state)),
        detail.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let head = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(parts::state(t, state))
        .child(
            text(detail.unwrap_or_default())
                .font(BODY)
                .color(t.muted)
                .grow(1.0)
                .truncate(),
        )
        .child(quiet(page, span(page.now - s.state.since)));
    let mut names = col()
        .w_full()
        .gap(4.0)
        .child(text(s.name.clone()).font(TITLE).color(t.text).truncate())
        .child(text(place_line(s)).font(BODY).color(t.muted).truncate());
    if let Some(request) = model.request(&s.session_id).filter(|_| lead) {
        let (ask, subject) = request_line(request);
        names = names
            .child(text(ask).font(LABEL).color(t.text).pt(8.0))
            .children(subject.map(|s| text(s.to_owned()).font(MONO).color(t.text).truncate()));
    }
    let rows = if lead { 12 } else { 8 };
    let output = model.panes.get(&s.session_id).map(|pane| {
        row()
            .w_full()
            .pt(if lead { 8.0 } else { 0.0 })
            .clip_x()
            .clip_fade_x_edges(0.0, 24.0)
            .child(term::thumbnail(pane, rows, t, page.metrics))
            .a11y_hidden()
    });
    let quota = if lead && state == StateName::NeedsYou {
        // The whole tile is the button; this shows what pressing it is for.
        row()
            .h(32.0)
            .px(12.0)
            .center()
            .radius(CONTROL)
            .fill(t.accent)
            .child(text("Review").font(LABEL).color(t.on_accent))
            .a11y_hidden()
    } else {
        quiet(page, model.quota_line(s).unwrap_or_default())
    };
    let foot = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .justify_between()
        .child(profile_of(t, model, s))
        .child(quota);
    let id = s.session_id.clone();
    tile(t)
        .key(format!("tile-{id}"))
        .role("button")
        .label(label)
        .focusable(true)
        .hover(t.text.alpha(0.03))
        .press(t.text.alpha(0.06))
        .gap(12.0)
        .child(head)
        .child(names)
        .children(output)
        .child(spacer())
        .child(foot)
        .on_press(move |app: &mut App, tx: &mut Tx| app.go(Screen::Session(id.clone()), tx))
}

fn quiet(page: &Page, words: String) -> El {
    text(words)
        .font(BODY)
        .color(page.t.muted)
        .font_features([(*b"tnum", 1)])
        .nowrap()
}

fn quota(model: &Model, page: &Page) -> El {
    let title = text("Quota")
        .role("heading")
        .level(2)
        .font(TITLE)
        .color(page.t.text);
    tile(&page.t)
        .key("quota")
        .gap(20.0)
        .child(title)
        .children(model.quota.iter().map(|q| quota_row(model, q, page)))
}

fn quota_row(model: &Model, entry: &QuotaEntry, page: &Page) -> El {
    let t = &page.t;
    let profile = model
        .profile(&entry.profile_id)
        .map_or("", |p| p.name.as_str());
    let name = format!("{}, {profile}", agent_label(entry.agent));
    let window = fullest(entry);
    let used = window.map_or_else(
        || "Unknown".into(),
        |w| format!("{:.0}% of {}", w.used_percent, window_label(w)),
    );
    col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .justify_between()
                .child(text(name).font(LABEL).color(t.text).shrink().truncate())
                .child(quiet(page, used)),
        )
        .children(window.map(|_| parts::meter(t, entry)))
        .children(quota_note(entry, page.now).map(|n| text(n).font(BODY).color(t.muted)))
}

fn ended_tile(ended: &[&SessionSummary], page: &Page, cols: usize) -> El {
    let t = &page.t;
    let title = text(format!("{} ended", ended.len()))
        .role("heading")
        .level(2)
        .font(TITLE)
        .color(t.text);
    let rows = ended.iter().map(|s| {
        let id = s.session_id.clone();
        let key = format!("tile-{id}");
        let open = move |app: &mut App, tx: &mut Tx| app.go(Screen::Session(id.clone()), tx);
        parts::pressable(t, key, open)
            .label(format!("{}, ended", s.name))
            .h(32.0)
            .px(8.0)
            .gap(12.0)
            .center_y()
            .child(
                text(s.name.clone())
                    .font(BODY)
                    .color(t.text)
                    .grow(1.0)
                    .truncate(),
            )
            .child(quiet(page, span(page.now - s.last_activity_at)))
    });
    // Rows pad their own hover fill. The tile gives that back and the columns sit wider apart, so
    // the text lines up with the tiles above.
    tile(t)
        .key("ended")
        .px(8.0)
        .gap(8.0)
        .child(row().px(8.0).child(title))
        .child(
            el().w_full()
                .grid_columns(&vec![GridTrack::new(0.0, 1.0); cols])
                .gaps(4.0, 2.0 * GAP)
                .children(rows),
        )
}

#[cfg(test)]
mod tests {
    use super::placement;

    #[test]
    fn every_row_of_tiles_ends_on_the_same_edge() {
        assert_eq!(
            placement(3, &[2, 1, 1, 1, 3]),
            [(0, 2, 0), (2, 1, 0), (0, 1, 1), (1, 2, 1), (0, 3, 2)]
        );
        assert_eq!(
            placement(2, &[2, 1, 1, 1]),
            [(0, 2, 0), (0, 1, 1), (1, 1, 1), (0, 2, 2)]
        );
        assert_eq!(placement(1, &[2, 1]), [(0, 1, 0), (0, 1, 1)]);
        assert_eq!(placement(3, &[]), []);
    }
}
