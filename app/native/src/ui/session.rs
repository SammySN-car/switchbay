//! One session: its terminal, and what it waits for.

use rune::{El, ScrollSpec, col, row, spacer, text};
use sb_protocol::{Approval, ApprovalOption, SessionSummary};

use super::parts::{Look, button, icon_button};
use super::{Page, SECOND, icons, parts, profile_of, tile};
use crate::model::{Model, place_line, request_line};
use crate::term;
use crate::theme::{BODY, HEADING, LABEL, MONO};

pub fn view(model: &Model, s: &SessionSummary, page: &Page) -> El {
    let t = &page.t;
    let edge = if page.width < 560.0 { 16.0 } else { 24.0 };
    let output = match model.terminals.get(&s.session_id) {
        Some(parser) => term::view(parser.screen(), t, page.metrics),
        None => text("This session has ended.").font(BODY).color(t.muted),
    };
    let terminal = tile(t).w_full().grow(1.0).min_h(120.0).child(
        col()
            .key("terminal")
            .role("terminal")
            .label(format!("Terminal, {}", s.name))
            .focusable(true)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .clip_x()
            .scroll(ScrollSpec::stick_bottom())
            .child(output),
    );
    let request = model.request(&s.session_id);
    col()
        .w_full()
        .h_full()
        .px(edge)
        .pt(12.0)
        .pb(edge)
        .gap(16.0)
        .child(header(model, s, page))
        .child(terminal)
        .children(request.map(|r| approval(r, page)))
}

fn header(model: &Model, s: &SessionSummary, page: &Page) -> El {
    let t = &page.t;
    let name = text(s.name.clone())
        .role("heading")
        .level(1)
        .font(HEADING)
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
        .child(profile_of(t, model, s));
    // These act on a real session, which the window does not have yet.
    let first = if s.live {
        button(t, "interrupt", "Interrupt", &Look::Secondary)
    } else {
        button(t, "resume", "Resume", &Look::Secondary)
    };
    let actions = row()
        .gap(8.0)
        .center_y()
        .child(first)
        .child(button(t, "hand-off", "Hand off", &Look::Secondary))
        .child(icon_button(t, "more", "More actions", &icons::ELLIPSIS));
    row()
        .w_full()
        .gaps(12.0, 24.0)
        .flex_wrap()
        .center_y()
        .justify_between()
        .child(col().shrink().gap(4.0).child(name).child(facts))
        .child(actions)
}

fn approval(request: &Approval, page: &Page) -> El {
    let t = &page.t;
    let (ask, subject) = request_line(request);
    let left = request
        .expires_at
        .map(|at| (at - page.now).max(0) / SECOND)
        .map(|s| format!("Moves to the terminal in {s} s"));
    let content = request
        .input
        .as_ref()
        .and_then(|input| input.get("content")?.as_str())
        .map(|content| {
            text(content.trim_end().to_owned())
                .font(MONO)
                .color(t.muted)
                .max_lines(6)
        });
    let head = row()
        .w_full()
        .gaps(4.0, 16.0)
        .flex_wrap()
        .justify_between()
        .child(text(ask).role("heading").level(2).font(LABEL).color(t.text))
        .children(left.map(|left| {
            text(left)
                .font(BODY)
                .color(t.muted)
                .font_features([(*b"tnum", 1)])
        }));
    let offers = |option| request.options.contains(&option);
    // Answers are not wired up yet. They only ever follow a person's own press.
    let answers = row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .children(offers(ApprovalOption::Deny).then(|| button(t, "deny", "Deny", &Look::Secondary)))
        .child(spacer())
        .children(offers(ApprovalOption::AllowSession).then(|| {
            button(
                t,
                "allow-session",
                "Allow for this session",
                &Look::Secondary,
            )
        }))
        .children(
            offers(ApprovalOption::AllowOnce)
                .then(|| button(t, "allow-once", "Allow once", &Look::Primary)),
        );
    tile(t)
        .key("approval")
        .role("region")
        .label("Waiting for your answer")
        .w_full()
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(head)
                .children(subject.map(|s| text(s.to_owned()).font(MONO).color(t.text)))
                .children(content),
        )
        .child(answers)
}
