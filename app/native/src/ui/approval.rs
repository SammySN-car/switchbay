//! One request: what an agent asks for, and the answers it takes.

use rune::{El, Key, KeyEvent, LiveRegion, ScrollSpec, Tx, col, row, text};
use sb_protocol::{Approval, ApprovalChannel, ApprovalOption, ApprovalStatus};
use serde_json::Value;

use super::form::input;
use super::parts::{Look, button, enabled};
use super::{Page, SECOND, tile};
use crate::app::{App, Screen};
use crate::approvals::{full_input, in_terminal, request_key, session_rule};
use crate::model::{agent_label, place_line, request_line};
use crate::theme::{BODY, LABEL, MONO};

/// Where a request is shown.
pub enum Place {
    /// Under its own terminal. A small one leaves out what the terminal shows too.
    Session { small: bool },
    /// In the inbox, where it takes keys. The first one carries the main action.
    Inbox { first: bool },
}

pub fn card(app: &App, request: &Approval, page: &Page, place: &Place) -> El {
    let t = &page.t;
    let id = request.approval_id.as_str();
    let (ask, subject) = request_line(request);
    let moved = in_terminal(request, page.now);
    let left = request.expires_at.filter(|_| !moved);
    let left = left.map(|at| {
        let seconds = (at - page.now).max(0) / SECOND;
        text(format!("Moves to the terminal in {seconds} s"))
            .font(BODY)
            .color(t.muted)
            .font_features([(*b"tnum", 1)])
    });
    let head = row()
        .w_full()
        .gaps(4.0, 16.0)
        .flex_wrap()
        .justify_between()
        .child(text(ask).role("heading").level(2).font(LABEL).color(t.text))
        .children(left);

    let (small, primary) = match place {
        Place::Session { small } => (*small, true),
        Place::Inbox { first } => (false, *first),
    };
    let mut shown = tile(t)
        .key(request_key(id))
        .role("region")
        .label("Waiting for your answer")
        .w_full()
        .gap(12.0)
        .child(head);
    if matches!(place, Place::Inbox { .. }) {
        let session = app.model.session(&request.session_id);
        let from = session.map(|s| format!("{}, {}", s.name, place_line(s)));
        shown = shown.children(from.map(|f| text(f).font(BODY).color(t.muted).truncate()));
    }
    let why = request.reason.as_deref().filter(|r| Some(*r) != subject);
    let full = app.desk.opened.contains(id);
    shown = shown
        .children(subject.map(|s| text(s.to_owned()).font(MONO).color(t.text).wrap()))
        .children(why.map(|w| text(w.to_owned()).font(BODY).color(t.muted).wrap()));
    if let Some(asked) = &request.input {
        let words = if full {
            Some(full_input(asked))
        } else {
            preview(asked).filter(|_| !small)
        };
        shown = shown.children(words.map(|words| {
            let words = text(words).font(MONO).color(t.muted);
            match place {
                _ if !full => words.max_lines(8),
                Place::Inbox { .. } => words.wrap().selectable(true),
                // The terminal above keeps its room.
                Place::Session { .. } => col()
                    .key(format!("all-{id}"))
                    .w_full()
                    .h(200.0)
                    .scroll(ScrollSpec::default())
                    .child(words.wrap().selectable(true)),
            }
        }));
    }
    let shown = if moved {
        shown.child(in_the_terminal(request, page))
    } else {
        shown.children(answers(app, request, page, primary))
    };
    match place {
        Place::Session { .. } => shown,
        Place::Inbox { .. } => with_keys(shown, id.to_owned()),
    }
}

/// Keys answer a request in the inbox while it has the keyboard. The terminal beside a request in
/// a session keeps its keys for itself.
fn with_keys(card: El, id: String) -> El {
    card.focusable(true)
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let mods = event.mods;
            if mods.ctrl || mods.alt || mods.logo {
                return false;
            }
            match &event.key {
                Key::Down => app.step_request(&id, 1, tx),
                Key::Up => app.step_request(&id, -1, tx),
                Key::Text(letter) => {
                    let mut letters = letter.chars().map(|c| c.to_ascii_lowercase());
                    let (Some(letter), None) = (letters.next(), letters.next()) else {
                        return false;
                    };
                    return app.request_key(&id, letter, tx);
                }
                _ => return false,
            }
            true
        })
}

fn in_the_terminal(request: &Approval, page: &Page) -> El {
    let agent = agent_label(request.agent);
    let words = if request.channel == ApprovalChannel::AlertOnly {
        format!("{agent} waits for the answer in its own terminal.")
    } else {
        "The time to answer here ran out. The agent now asks in its terminal.".to_owned()
    };
    row()
        .w_full()
        .gaps(8.0, 16.0)
        .flex_wrap()
        .center_y()
        .justify_between()
        .child(text(words).font(BODY).color(page.t.muted).shrink().wrap())
        .child(to_terminal(request, page))
}

fn to_terminal(request: &Approval, page: &Page) -> El {
    let key = format!("to-terminal-{}", request.approval_id);
    let session = request.session_id.clone();
    let open = move |app: &mut App, tx: &mut Tx| app.go(Screen::Session(session.clone()), tx);
    button(&page.t, key, "Open terminal", &Look::Quiet, open)
}

fn answers(app: &App, request: &Approval, page: &Page, primary: bool) -> Vec<El> {
    let t = &page.t;
    let id = request.approval_id.as_str();
    let open = app.takes_answer(request, page.now);
    let rule = session_rule(request).filter(|_| offers(request, ApprovalOption::AllowSession));
    let rule = rule.map(|rule| {
        let review = app.needs_review(request);
        let (said, ink) = if rule.contains('*') {
            ("This covers more than this one request:", t.text)
        } else {
            ("For this session it would also allow:", t.muted)
        };
        let said = if review {
            text(format!("Session rule: {rule}")).color(t.muted)
        } else {
            text(format!("{said} {rule}")).color(ink)
        };
        said.font(BODY).wrap().live_region(LiveRegion::Polite)
    });
    let refusing = app.desk.refusing.as_deref() == Some(id);
    let options = if refusing {
        refusal(app, request, page, open)
    } else {
        let choices = request.options.iter().filter_map(|option| {
            let label = option_label(app, request, *option)?;
            let look = match option {
                ApprovalOption::AllowOnce if primary => Look::Primary,
                ApprovalOption::AllowOnce | ApprovalOption::AllowSession => Look::Secondary,
                _ => Look::Quiet,
            };
            let (own, option) = (id.to_owned(), *option);
            let press = move |app: &mut App, tx: &mut Tx| match option {
                ApprovalOption::DenyWithMessage => app.refuse(&own, tx),
                _ => app.answer(&own, option),
            };
            let key = format!("{}-{id}", option_key(option));
            Some(enabled(button(t, key, &label, &look, press), open))
        });
        let choices: Vec<_> = choices.collect();
        row()
            .min_w(0.0)
            .shrink()
            .gap(8.0)
            .flex_wrap()
            .children(choices)
    };
    let own = id.to_owned();
    let full = app.desk.opened.contains(id);
    let show = if full { "Show less" } else { "Show everything" };
    let show = button(
        t,
        format!("show-{id}"),
        show,
        &Look::Quiet,
        move |app, _| {
            app.show_request(&own);
        },
    );
    let show = show.expanded(full);
    let mut more = row().gap(8.0);
    if request.input.is_some() {
        more = more.child(show);
    }
    if app.open_session() != Some(request.session_id.as_str()) {
        more = more.child(to_terminal(request, page));
    }
    let foot = row()
        .w_full()
        .gaps(8.0, 16.0)
        .flex_wrap()
        .justify_between()
        .child(options)
        .child(more);
    rule.into_iter().chain([foot]).collect()
}

fn refusal(app: &App, request: &Approval, page: &Page, open: bool) -> El {
    let t = &page.t;
    let (send, enter, close) = (
        request.approval_id.clone(),
        request.approval_id.clone(),
        request.approval_id.clone(),
    );
    let field = input(
        app,
        t,
        "refusal",
        "What to do instead",
        "What to do instead",
    )
    .on_submit(move |app: &mut App, _: &mut Tx| {
        app.answer(&enter, ApprovalOption::DenyWithMessage);
    })
    .min_w(200.0)
    .grow(1.0);
    let ready = open && !app.written("refusal").is_empty();
    let send = button(
        t,
        "refusal-send",
        "Send denial",
        &Look::Secondary,
        move |app, _| {
            app.answer(&send, ApprovalOption::DenyWithMessage);
        },
    );
    let cancel = button(
        t,
        "refusal-close",
        "Cancel",
        &Look::Quiet,
        move |app, tx| {
            app.refuse(&close, tx);
        },
    );
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .child(field)
        .child(enabled(send, ready))
        .child(cancel)
}

fn offers(request: &Approval, option: ApprovalOption) -> bool {
    request.options.contains(&option)
}

fn option_key(option: ApprovalOption) -> &'static str {
    match option {
        ApprovalOption::AllowOnce => "allow",
        ApprovalOption::AllowSession => "allow-session",
        ApprovalOption::Deny => "deny",
        ApprovalOption::DenyWithMessage => "deny-message",
        ApprovalOption::CancelTurn => "cancel-turn",
        ApprovalOption::AnswerInPane => "pane",
    }
}

/// `None` for the option that is the terminal itself, which every request offers anyway.
fn option_label(app: &App, request: &Approval, option: ApprovalOption) -> Option<String> {
    let edits = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
    let label = match option {
        ApprovalOption::AllowOnce => "Allow once",
        ApprovalOption::AllowSession if app.needs_review(request) => "Review session rule",
        // Without a rule of its own Claude switches to accepting every edit.
        ApprovalOption::AllowSession
            if request.channel == ApprovalChannel::ClaudeHook
                && session_rule(request).is_none()
                && edits.contains(&request.tool_name.as_deref().unwrap_or_default()) =>
        {
            "Accept edits for this session"
        }
        ApprovalOption::AllowSession => "Allow for this session",
        ApprovalOption::Deny => "Deny",
        ApprovalOption::DenyWithMessage => "Deny with a message",
        ApprovalOption::CancelTurn => "Cancel turn",
        ApprovalOption::AnswerInPane => return None,
    };
    Some(label.into())
}

/// The new text of a change, or both sides of an edit.
fn preview(input: &Value) -> Option<String> {
    let part = |key: &str| input.get(key)?.as_str();
    if let Some(content) = part("content") {
        return Some(content.trim_end().to_owned());
    }
    let (old, new) = (part("old_string")?, part("new_string")?);
    let old = old.lines().map(|line| format!("- {line}"));
    let new = new.lines().map(|line| format!("+ {line}"));
    Some(old.chain(new).collect::<Vec<_>>().join("\n"))
}

pub fn status_label(status: ApprovalStatus) -> &'static str {
    match status {
        ApprovalStatus::Pending => "Waiting",
        ApprovalStatus::Allowed => "Allowed once",
        ApprovalStatus::AllowedSession => "Allowed for the session",
        ApprovalStatus::Denied => "Denied",
        ApprovalStatus::CancelledTurn => "Turn cancelled",
        ApprovalStatus::TimeoutNative => "Moved to the terminal",
        ApprovalStatus::AnsweredInPane => "Answered in the terminal",
        ApprovalStatus::Expired => "Expired",
        ApprovalStatus::Withdrawn => "Withdrawn",
    }
}
