//! The form that passes a task to another agent, and what a handoff left behind.

use rune::{El, ScrollSpec, col, icon, row, text};
use sb_protocol::{
    AgentId, Handoff, HandoffChainResult, HandoffLastMessageSource, HandoffStatus, SessionSummary,
};

use super::dialog::{floating, heading};
use super::form::{area, input, item, named, select, switch};
use super::parts::{Look, button, enabled, muted, trouble};
use super::{Page, icons, parts};
use crate::app::{App, Screen};
use crate::handoff::{Handing, reason_label};
use crate::launch::{DEFAULT_PROFILE, choice_id};
use crate::model::{agent_label, place_line, state_label};
use crate::theme::{BODY, CONTROL, LABEL, MONO, Theme};

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let (Some(form), Some(source)) = (
        app.handing.as_ref(),
        app.handing
            .as_ref()
            .and_then(|form| app.model.session(&form.source)),
    ) else {
        return floating(page);
    };
    let draft = form.draft.as_ref();
    let dirty = draft.map_or(0, |d| d.dirty_count);
    let accept = (dirty > 0).then(|| {
        let name = match dirty {
            1 => "Hand over 1 uncommitted change".into(),
            n => format!("Hand over {n} uncommitted changes"),
        };
        switch(
            t,
            "handoff-dirty",
            &name,
            Some("The next agent works in the same folder and finds them there."),
            form.dirty_ok,
            |app, on, _| {
                if let Some(form) = &mut app.handing {
                    form.dirty_ok = on;
                }
            },
        )
    });
    let title = format!("Hand off {}", source.name);
    let trouble = form.error.as_ref().map(|why| trouble(t, why));
    floating(page)
        .key("dialog")
        .role("dialog")
        .label(title.clone())
        .w((page.window.0 - 32.0).min(560.0))
        .padding(24.0)
        .gap(20.0)
        .modal(false, App::close_handoff)
        .child(heading(t, &title, &place_line(source)))
        .child(target(app, form, page))
        .child(summary(app, form, source, page))
        .child(named(
            t,
            "Your note",
            area(
                app,
                t,
                "handoff.note",
                "Your note",
                "What the next agent should know",
            ),
            None,
        ))
        .children(form.previewed.then(|| details(app, form, page)))
        .children(accept)
        .children(trouble)
        .child(foot(form, t))
}

fn target(app: &App, form: &Handing, page: &Page) -> El {
    let t = &page.t;
    let source = app.model.session(&form.source);
    let targets = source.map(|s| app.model.targets(s, form.reason));
    let targets = targets.unwrap_or_default().into_iter();
    let agents = targets.map(|a| item(choice_id(a), a.display_name.clone()));
    let none = source.map(|s| app.model.no_agent(&s.cwd));
    let agent = select(
        app,
        page,
        ("handoff-agent", "Next agent"),
        agents.collect(),
        (form.target.as_ref(), &none.unwrap_or_default()),
        |app, id, _| app.set_handoff_target(id),
    );
    // Antigravity CLI keeps one account for the whole computer.
    let one = app
        .handoff_target()
        .is_some_and(|a| a.agent == AgentId::Agy);
    let profiles = app.model.profiles.iter();
    let profiles = profiles.filter(|p| !one || p.profile_id == DEFAULT_PROFILE);
    let profiles = profiles.map(|p| item(p.profile_id.clone(), p.name.clone()));
    let profile = select(
        app,
        page,
        ("handoff-profile", "Profile"),
        profiles.collect(),
        (Some(&form.profile), "Default"),
        |app, id, _| app.set_handoff_profile(id),
    );
    let half = |control: El| control.grow(1.0).min_w(200.0);
    row()
        .w_full()
        .gaps(20.0, 16.0)
        .flex_wrap()
        .child(half(named(t, "Next agent", agent, None)))
        .child(half(named(t, "Profile", profile, None)))
}

/// What the agent that has the task says about it, in one of the ways it can.
fn summary(app: &App, form: &Handing, source: &SessionSummary, page: &Page) -> El {
    let t = &page.t;
    let draft = form.draft.as_ref();
    let silent = source.capabilities.handoff_last_message == HandoffLastMessageSource::None;
    let waits = |d: &Handoff| d.status == HandoffStatus::AwaitingSummary;
    if draft.is_some_and(|d| d.summary_captured) {
        return switch(
            t,
            "handoff-include",
            "Include the summary",
            Some("The last thing the agent said about its work goes into the package."),
            form.include,
            |app, on, _| {
                if let Some(form) = &mut app.handing {
                    form.include = on;
                }
            },
        );
    }
    if silent {
        let field = area(
            app,
            t,
            "handoff.summary",
            "Summary",
            "Paste the agent's summary from its terminal",
        );
        let hint = "Switchbay cannot read this agent's answers, so its summary goes in by hand.";
        return named(t, "Summary", field, Some(hint));
    }
    if draft.is_some_and(waits) {
        let words = "Waiting for the agent to finish its summary. This can take a few minutes. \
                     You can hand off without it.";
        return named(t, "Summary", muted(t, words).role("status").wrap(), None);
    }
    if !source.live {
        let words = "The session has ended, so it cannot write a summary now. The next agent gets \
                     the task, the branch and the recent steps.";
        return named(t, "Summary", muted(t, words).wrap(), None);
    }
    if !form.asking {
        let ask = button(
            t,
            "handoff-ask",
            "Ask for a summary",
            &Look::Secondary,
            |app, _| {
                if let Some(form) = &mut app.handing {
                    form.asking = true;
                }
            },
        );
        let hint = "The agent writes down where the task stands. This uses some of its quota.";
        return named(t, "Summary", row().child(ask), Some(hint));
    }
    let send = button(
        t,
        "handoff-ask-send",
        "Send to the agent",
        &Look::Secondary,
        |app, _| app.ask_for_summary(),
    );
    let field = area(app, t, "handoff.ask", "What to ask the agent", "");
    col()
        .w_full()
        .gap(8.0)
        .child(named(t, "What to ask the agent", field, None))
        .child(row().child(enabled(send, draft.is_some() && !form.busy)))
}

fn details(app: &App, form: &Handing, page: &Page) -> El {
    let t = &page.t;
    let first = input(app, t, "handoff.prompt", "First message", "");
    let refresh = button(
        t,
        "handoff-refresh",
        "Refresh the preview",
        &Look::Secondary,
        |app, _| app.refresh_handoff(),
    );
    let ready = form.draft.is_some() && !form.busy;
    col()
        .w_full()
        .gap(20.0)
        .child(named(
            t,
            "First message",
            first,
            Some("What the next agent reads first. It points to the package."),
        ))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(text("Package").font(LABEL).color(t.text))
                .child(paper(t, "handoff-preview", &form.preview, 220.0))
                .child(row().child(enabled(refresh, ready))),
        )
}

/// A file to read, as it is on disk.
fn paper(t: &Theme, key: &str, words: &str, height: f32) -> El {
    let words = text(words.to_owned()).font(MONO).color(t.text);
    col()
        .key(key.to_owned())
        .label("Package")
        .focusable(true)
        .w_full()
        .h(height)
        .padding(12.0)
        .radius(CONTROL)
        .fill(t.surface_2)
        .border(1.0, t.line)
        .scroll(ScrollSpec::default())
        .child(words.selectable(true).w_full().wrap())
}

fn foot(form: &Handing, t: &Theme) -> El {
    let label = if form.previewed {
        "Hide details"
    } else {
        "Show details"
    };
    let details = button(t, "handoff-details", label, &Look::Quiet, |app, _| {
        if let Some(form) = &mut app.handing {
            form.previewed = !form.previewed;
        }
    });
    let cancel = button(t, "dialog-no", "Cancel", &Look::Secondary, |app, _| {
        app.close_handoff();
    });
    let label = if form.busy { "Preparing" } else { "Hand off" };
    let go = button(t, "dialog-yes", label, &Look::Primary, |app, _| {
        app.launch_handoff();
    });
    let ready = form.draft.is_some() && !form.busy;
    row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .justify_between()
        .child(details.expanded(form.previewed))
        .child(row().gap(8.0).child(cancel).child(enabled(go, ready)))
}

/// Something to read in a dialog, with a button that closes it.
fn reading(page: &Page, title: &str, detail: &str, body: El, more: Option<El>) -> El {
    let t = &page.t;
    let close = button(t, "dialog-no", "Close", &Look::Secondary, |app, _| {
        app.dialog = None;
    });
    floating(page)
        .key("dialog")
        .role("dialog")
        .label(title.to_owned())
        .w((page.window.0 - 32.0).min(560.0))
        .padding(24.0)
        .gap(20.0)
        .modal(true, |app: &mut App| app.dialog = None)
        .child(heading(t, title, detail))
        .child(body)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .children(more)
                .child(close.autofocus()),
        )
}

pub fn package(words: &str, page: &Page) -> El {
    let height = (page.window.1 - 260.0).clamp(160.0, 480.0);
    let copied = words.to_owned();
    let copy = button(
        &page.t,
        "package-copy",
        "Copy",
        &Look::Secondary,
        move |_, tx| tx.copy(copied.clone()),
    );
    reading(
        page,
        "Handoff package",
        "What the next agent was given to read.",
        paper(&page.t, "package", words, height),
        Some(copy),
    )
}

/// The sessions one task went through, in order.
pub fn chain(app: &App, chain: &HandoffChainResult, page: &Page) -> El {
    let t = &page.t;
    let steps = chain.nodes.iter().map(|node| {
        let into = chain.edges.iter().find(|e| e.to == node.session_id);
        let arrow = into.map(|edge| {
            row()
                .gap(8.0)
                .center_y()
                .pl(8.0)
                .child(
                    icon(&icons::CHEVRON_DOWN, 16.0)
                        .color(t.muted)
                        .a11y_hidden(),
                )
                .child(muted(t, reason_label(edge.reason)))
        });
        let id = node.session_id.clone();
        let state = node.state.state;
        let label = format!("{}, {}", agent_label(node.agent), state_label(state));
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .child(text(node.name.clone()).font(LABEL).color(t.text).truncate())
            .child(text(label).font(BODY).color(t.muted).truncate());
        let press = move |app: &mut App, tx: &mut rune::Tx| {
            if app.model.session(&id).is_some() {
                app.dialog = None;
                app.go(Screen::Session(id.clone()), tx);
            }
        };
        let known = app.model.session(&node.session_id).is_some();
        let line = parts::pressable(t, format!("chain-{}", node.session_id), press)
            .label(node.name.clone())
            .w_full()
            .px(8.0)
            .py(8.0)
            .gap(12.0)
            .center_y()
            .child(parts::state_icon(t, state))
            .child(words);
        let line = if known { line } else { line.disabled(true) };
        col().w_full().gap(4.0).children(arrow).child(line)
    });
    let body = if chain.nodes.is_empty() {
        muted(t, "This session was never handed off.")
    } else {
        col().w_full().gap(4.0).children(steps)
    };
    reading(
        page,
        "Handoff chain",
        "The sessions this task went through.",
        body,
        None,
    )
}
