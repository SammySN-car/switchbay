//! One session: its terminal, and what it waits for.

use rune::{Drag, El, HasPopup, KeyEvent, Phase, Tx, WheelEvent, col, row, text};
use sb_protocol::{HandoffReason, SessionSummary};
use serde_json::json;

use super::approval::{Place, card};
use super::form::{input, item, menu};
use super::parts::{Look, button, icon_button};
use super::{Page, icons, parts, profile_of, tile, timeline};
use crate::app::{App, MOST_BESIDE, find_key, terminal_key};
use crate::commands::{Action, for_chord};
use crate::keys;
use crate::model::place_line;
use crate::pane::{Feed, Find, Pane};
use crate::term::{self, Metrics};
use crate::theme::{BODY, HEADING, TITLE, Theme};

/// Below this width two terminals side by side are both too narrow to read.
const SPLIT: f32 = 900.0;
/// The timeline's width.
const LOG: f32 = 340.0;

/// The open session, or it and the ones beside it, two in a row.
pub fn view(app: &App, page: &Page) -> El {
    let beside = app.on_screen();
    let log = app.log.as_ref();
    let log_beside = page.width >= SPLIT;
    if let Some(log) = log.filter(|_| !log_beside) {
        return screen_room(page).child(timeline::view(app, log, page).w_full());
    }
    let log = log.map(|log| timeline::view(app, log, page).w(LOG));
    let left = page.width - if log.is_some() { LOG + 24.0 } else { 0.0 };
    let shown = if left < SPLIT || beside.len() < 2 {
        app.open_session().into_iter().collect()
    } else {
        beside
    };
    let split = shown.len() > 1;
    let shown: Vec<_> = shown
        .into_iter()
        .filter_map(|id| app.model.session(id))
        .collect();
    let rows = shown.chunks(2).map(|pair| {
        let panes = pair.iter().map(|s| pane(app, s, split, page));
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(24.0)
            .children(panes)
    });
    let panes = col().grow(1.0).min_w(0.0).h_full().gap(24.0).children(rows);
    screen_room(page).child(panes).children(log)
}

fn screen_room(page: &Page) -> El {
    row()
        .w_full()
        .h_full()
        .px(page.edge)
        .pt(12.0)
        .pb(page.edge)
        .gap(24.0)
}

fn pane(app: &App, s: &SessionSummary, split: bool, page: &Page) -> El {
    let requests = app.model.requests(page.now);
    let request = requests.into_iter().find(|a| a.session_id == s.session_id);
    let place = Place::Session { small: split };
    col()
        .key(format!("pane-{}", s.session_id))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(if split { 12.0 } else { 16.0 })
        .child(header(app, s, split, page))
        .child(terminal(app, s, split, page))
        .children(request.map(|r| card(app, r, page, &place)))
}

fn terminal(app: &App, s: &SessionSummary, split: bool, page: &Page) -> El {
    let t = &page.t;
    let id = s.session_id.clone();
    let metrics = page.metrics;
    let held = app.model.panes.get(&id);
    let note = |words: String| text(words).font(BODY).color(t.muted).wrap();
    let mut room = col()
        // A new font size means a new measurement, even where the space stays the same.
        .key(format!("fit-{id}-{}", app.font_size()))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_rounded(0.0)
        .on_layout_tx({
            let id = id.clone();
            move |app: &mut App, [_, _, w, h]: [f32; 4], _: &mut Tx| {
                app.fit(&id, metrics.fit(w, h));
            }
        });
    let mut shown = tile(t).w_full().grow(1.0).min_h(120.0).gap(12.0);
    if split && app.open_session() == Some(id.as_str()) {
        shown = shown.border(1.0, t.accent);
    }
    if let Some(pane) = held {
        if let Some(find) = &pane.find {
            shown = shown.child(find_bar(app, &id, find, page));
        }
        room = room.child(screen(s, pane, t, metrics));
        if pane.scrolled() {
            let key = format!("latest-{id}");
            let latest = move |app: &mut App, tx: &mut Tx| {
                if let Some(pane) = app.model.panes.get_mut(&id) {
                    pane.show_latest();
                }
                tx.focus(terminal_key(&id), false);
            };
            let latest = button(t, key, "Back to latest", &Look::Secondary, latest);
            room = room.child(latest.pin(None, None, Some(0.0), Some(0.0)));
        }
    }
    shown = shown.child(room);
    match held.map(|p| &p.feed) {
        Some(Feed::Over(Some(why))) => shown.child(note(why.clone())),
        _ if !s.live => shown.child(note("This session has ended.".into())),
        _ => shown,
    }
}

/// The terminal itself. It takes every key while it has focus, except the window's own chords.
fn screen(s: &SessionSummary, pane: &Pane, t: &Theme, metrics: Metrics) -> El {
    let (on_key, on_wheel, on_drag) = (
        s.session_id.clone(),
        s.session_id.clone(),
        s.session_id.clone(),
    );
    let mut screen = col()
        .key(terminal_key(&s.session_id))
        .label(format!("Terminal, {}", s.name))
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(term::view(pane, t, metrics))
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| key(app, &on_key, event, tx))
        .on_wheel(move |app: &mut App, event: WheelEvent, _: &mut Tx| {
            let Some(pane) = app.model.panes.get_mut(&on_wheel) else {
                return false;
            };
            let sent = pane.wheel(event.dy, metrics.cell_h, metrics.cell(event.x, event.y));
            if !sent.is_empty() {
                app.send(&on_wheel, sent);
            }
            true
        })
        .on_drag(move |app: &mut App, event: &mut Drag, tx: &mut Tx| {
            drag(app, &on_drag, metrics, event, tx);
        });
    // Until the program hears of a smaller size its last lines are the ones that matter.
    if pane.size.1 > pane.room.1 {
        screen = screen.justify_end();
    }
    screen
}

fn key(app: &mut App, id: &str, event: &KeyEvent, tx: &mut Tx) -> bool {
    app.turn_to(id);
    let chord = keys::chord(event).filter(|chord| !app.model.passes_through(chord));
    if let Some(action) = chord.and_then(|chord| for_chord(&app.prefs.keys, &chord, true)) {
        app.run_in(action, id, tx);
        return true;
    }
    let Some(session) = app.model.session(id) else {
        return false;
    };
    let new_line = app.model.new_line(session);
    let Some(pane) = app.model.panes.get_mut(id) else {
        return false;
    };
    let rows = i32::from(pane.screen().size().0.get()) - 1;
    match keys::chord(event).as_deref() {
        Some("Shift+PageUp") => pane.scroll(rows),
        Some("Shift+PageDown") => pane.scroll(-rows),
        _ => {
            let cursor_keys = pane.screen().application_cursor();
            let Some(bytes) = keys::bytes(event, cursor_keys, new_line) else {
                return false;
            };
            app.send(id, bytes);
        }
    }
    true
}

/// The mouse selects text, unless the program asked for it. Shift selects even then.
fn drag(app: &mut App, id: &str, metrics: Metrics, event: &Drag, tx: &mut Tx) {
    if event.phase == Phase::Down {
        app.turn_to(id);
    }
    let Some(pane) = app.model.panes.get_mut(id) else {
        return;
    };
    let cell = metrics.cell(event.x, event.y);
    if pane.wants_mouse().0 && !event.press_mods.shift {
        if let Some(report) = pane.report(event.phase, cell) {
            app.send(id, report);
        }
        return;
    }
    let last_row = pane.screen().size().0.get() - 1;
    let (col, row) = metrics.boundary(event.x, event.y);
    let at = (col.min(pane.screen().size().1.get()), row.min(last_row));
    match (event.phase, event.clicks) {
        (Phase::Down, 2) => pane.select_word(cell.0, cell.1.min(last_row)),
        (Phase::Down, 3) => pane.select_line(cell.1.min(last_row)),
        (Phase::Down, _) => pane.select(at),
        (Phase::Move, 1) => {
            // Dragging past an edge reaches further into the history.
            if event.y < 0.0 {
                pane.scroll(1);
            } else if event.y > f32::from(last_row + 1) * metrics.cell_h {
                pane.scroll(-1);
            }
            pane.select_to(at);
        }
        (Phase::Up, 1) if !event.cancelled() && event.dx == 0.0 && event.dy == 0.0 => {
            if let Some(link) = pane.link_at(cell.0, cell.1)
                && tx.open_url(&link).is_err()
            {
                app.warn("That address cannot be opened.".into());
            }
        }
        _ => {}
    }
}

fn find_bar(app: &App, id: &str, find: &Find, page: &Page) -> El {
    let t = &page.t;
    let step = |forward: bool| {
        let id = id.to_owned();
        move |app: &mut App, _: &mut Tx| {
            if let Some(pane) = app.model.panes.get_mut(&id) {
                pane.next_hit(forward);
            }
        }
    };
    let (typed, close) = (id.to_owned(), id.to_owned());
    let count = match find.hits.len() {
        0 if find.query.is_empty() => String::new(),
        0 => "No matches".into(),
        all => format!("{} of {all}", find.at + 1),
    };
    let name = "Find in this terminal";
    let field = input(app, t, &find_key(id), name, name)
        .shrink()
        .min_w(80.0)
        .on_input_change(move |app: &mut App, _: &mut Tx| app.search(&typed))
        // Matches are counted from the latest, so Enter goes back through the history.
        .on_submit(step(false))
        .on_escape({
            let id = id.to_owned();
            move |app: &mut App, tx: &mut Tx| app.close_find(&id, tx)
        });
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(field)
        .child(
            text(count)
                .role("status")
                .font(BODY)
                .color(t.muted)
                .font_features([(*b"tnum", 1)])
                .nowrap(),
        )
        .child(icon_button(
            t,
            format!("find-previous-{id}"),
            "Previous match",
            &icons::CHEVRON_UP,
            step(false),
        ))
        .child(icon_button(
            t,
            format!("find-next-{id}"),
            "Next match",
            &icons::CHEVRON_DOWN,
            step(true),
        ))
        .child(icon_button(
            t,
            format!("find-close-{id}"),
            "Close",
            &icons::X,
            move |app, tx| {
                app.close_find(&close, tx);
            },
        ))
}

fn header(app: &App, s: &SessionSummary, split: bool, page: &Page) -> El {
    let t = &page.t;
    let name = text(s.name.clone())
        .role("heading")
        .level(1)
        .font(if split { TITLE } else { HEADING })
        .color(t.text);
    let place = text(place_line(s))
        .font(BODY)
        .color(t.muted)
        .shrink()
        .truncate();
    let facts = row()
        .gaps(4.0, 16.0)
        .flex_wrap()
        .center_y()
        .child(parts::state(t, s.state.state))
        .child(place)
        .child(profile_of(t, &app.model, s));
    let id = s.session_id.clone();
    let (log, source) = (id.clone(), id.clone());
    let timeline = icon_button(
        t,
        format!("timeline-{id}"),
        "Timeline",
        &icons::HISTORY,
        move |app, tx| app.run_in(Action::Timeline, &log, tx),
    );
    let hand = button(
        t,
        format!("handoff-{id}"),
        "Hand off",
        &Look::Secondary,
        move |app, _| app.open_handoff(&source, HandoffReason::Manual),
    );
    let mut actions = row().gaps(8.0, 8.0).flex_wrap().center_y();
    actions = actions.child(timeline.expanded(app.log.is_some()));
    if s.live {
        let stop = id.clone();
        actions = actions
            .child(button(
                t,
                format!("stop-{id}"),
                "Stop",
                &Look::Quiet,
                move |app, tx| {
                    app.run_in(Action::Stop, &stop, tx);
                },
            ))
            .child(button(
                t,
                format!("interrupt-{}", s.session_id),
                "Interrupt",
                &Look::Secondary,
                move |app, _| {
                    app.interrupt(&id);
                },
            ));
    } else {
        let remove = id.clone();
        actions = actions.child(button(
            t,
            format!("remove-{id}"),
            "Remove",
            &Look::Quiet,
            move |app, _| {
                app.tell("session.remove", json!({ "sessionId": remove }));
            },
        ));
        if s.resumable {
            let resume = button(
                t,
                format!("resume-{id}"),
                "Resume",
                &Look::Primary,
                move |app, _| {
                    app.resume(&id);
                },
            );
            actions = actions.child(resume);
        }
    }
    actions = actions.child(hand);
    if let Some(beside) = beside(app, s, page) {
        actions = actions.child(beside);
    }
    if split {
        let close = s.session_id.clone();
        let close = move |app: &mut App, tx: &mut Tx| app.close_beside(&close, tx);
        let key = format!("close-{}", s.session_id);
        actions = actions.child(icon_button(t, key, "Take off the screen", &icons::X, close));
    }
    row()
        .w_full()
        .gaps(12.0, 24.0)
        .flex_wrap()
        .center_y()
        .justify_between()
        .child(col().shrink().gap(4.0).child(name).child(facts))
        .child(actions)
}

/// Opens a list of the other running sessions, to show one beside this.
fn beside(app: &App, s: &SessionSummary, page: &Page) -> Option<El> {
    let shown = app.on_screen();
    if page.width < SPLIT || shown.len() >= MOST_BESIDE {
        return None;
    }
    let others = app.model.listed().into_iter();
    let others = others.filter(|o| !shown.contains(&o.session_id.as_str()));
    let others: Vec<_> = others
        .map(|o| item(o.session_id.clone(), o.name.clone()))
        .collect();
    if others.is_empty() {
        return None;
    }
    let (key, name) = (
        format!("beside-{}", s.session_id),
        "Show another session beside this",
    );
    menu(app, page, (&key, name), others, None, |app, id, tx| {
        app.open_beside(id, tx);
    });
    let own = key.clone();
    let open = move |app: &mut App, _: &mut Tx| app.menu = Some(own.clone());
    let button = icon_button(&page.t, key, name, &icons::COLUMNS_2, open);
    Some(button.has_popup(HasPopup::Listbox))
}
