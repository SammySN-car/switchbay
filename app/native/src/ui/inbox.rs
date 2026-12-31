//! Every request in one list, the longest wait first, and the answers given before.

use rune::{El, ScrollSpec, col, row, text};
use sb_protocol::{AgentId, Approval};

use super::approval::{Place, card, status_label};
use super::form::{Item, item, segmented, select};
use super::parts::{Look, button, enabled};
use super::{Page, tile};
use crate::app::App;
use crate::approvals::History;
use crate::model::{agent_label, request_line, span};
use crate::theme::{BODY, HEADING, LABEL, MONO};

const AGENTS: [AgentId; 5] = [
    AgentId::Claude,
    AgentId::Codex,
    AgentId::Agy,
    AgentId::Gemini,
    AgentId::Generic,
];
/// Lines longer than this are tiring to read, and buttons drift away from what they answer.
const WIDTH: f32 = 880.0;

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let waiting = app.shown_requests(page.now);
    let title = match waiting.len() {
        0 => "Nothing waits for you".into(),
        1 => "1 request waits for you".into(),
        n => format!("{n} requests wait for you"),
    };
    let title = text(title)
        .role("heading")
        .level(1)
        .font(HEADING)
        .color(t.text);
    let tabs = segmented(
        t,
        "inbox-tab",
        "What to show",
        &[(false, "Waiting"), (true, "Answered")],
        app.desk.history.is_some(),
        |app, answered, _| {
            app.desk.history = None;
            app.settle();
            if answered {
                app.load_history();
            }
        },
    );
    let agents = AGENTS.map(|a| item(Some(a), agent_label(a)));
    let agents: Vec<_> = std::iter::once(item(None, "Every agent"))
        .chain(agents)
        .collect();
    let profiles = app.model.profiles.iter();
    let profiles = profiles.map(|p| item(Some(p.profile_id.clone()), p.name.clone()));
    let profiles: Vec<Item<Option<String>>> = std::iter::once(item(None, "Every profile"))
        .chain(profiles)
        .collect();
    let agent = select(
        app,
        page,
        ("inbox-agent", "Agent"),
        agents,
        (Some(&app.desk.agent), ""),
        |app, agent, _| {
            app.desk.agent = agent;
            app.settle();
        },
    );
    let profile = select(
        app,
        page,
        ("inbox-profile", "Profile"),
        profiles,
        (Some(&app.desk.profile), ""),
        |app, profile, _| {
            app.desk.profile = profile;
            app.settle();
        },
    );
    let narrow = row()
        .w_full()
        .gaps(8.0, 8.0)
        .flex_wrap()
        .center_y()
        .child(tabs)
        .child(col().w(152.0).child(agent))
        .child(col().w(152.0).child(profile));

    let list = match &app.desk.history {
        Some(history) => vec![answered(app, history, page)],
        None => {
            let cards = waiting.iter().enumerate();
            cards
                .map(|(n, a)| card(app, a, page, &Place::Inbox { first: n == 0 }))
                .collect()
        }
    };
    let keys = "A allows once, S for the session, D denies, M denies with a message, X cancels \
                the turn, J opens the terminal, E shows everything. Up and Down move.";
    let keys = (app.desk.history.is_none() && !waiting.is_empty() && page.width >= 560.0)
        .then(|| text(keys).font(BODY).color(t.muted).wrap());
    col()
        .key("inbox")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .px(page.edge)
        .pt(12.0)
        .pb(24.0)
        .child(
            col()
                .w_full()
                .max_w(WIDTH)
                .gap(24.0)
                .child(col().w_full().gap(12.0).child(title).child(narrow))
                .child(col().w_full().gap(16.0).children(list))
                .children(keys),
        )
}

fn answered(app: &App, history: &History, page: &Page) -> El {
    let t = &page.t;
    let shown: Vec<_> = history.entries.iter().filter(|a| app.passes(a)).collect();
    let note = if history.busy {
        Some("Loading")
    } else if shown.is_empty() {
        Some("No answers yet.")
    } else {
        None
    };
    let more = history.more.then(|| {
        let more = button(
            t,
            "history-more",
            "Show older",
            &Look::Secondary,
            |app, _| {
                app.load_history();
            },
        );
        row().child(enabled(more, !history.busy))
    });
    tile(t)
        .key("answered")
        .w_full()
        .gap(20.0)
        .children(shown.into_iter().map(|a| entry(app, a, page)))
        .children(note.map(|n| text(n).role("status").font(BODY).color(t.muted)))
        .children(more)
}

fn entry(app: &App, approval: &Approval, page: &Page) -> El {
    let t = &page.t;
    let (ask, subject) = request_line(approval);
    let session = app.model.session(&approval.session_id);
    let since = approval.resolved_at.unwrap_or(approval.created_at);
    let ago = match span(page.now - since).as_str() {
        "now" => "just now".to_owned(),
        span => format!("{span} ago"),
    };
    let from = [Some(ask), session.map(|s| s.name.clone()), Some(ago)];
    let from: Vec<_> = from.into_iter().flatten().collect();
    let message = approval.message.clone();
    col()
        .key(format!("answered-{}", approval.approval_id))
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(16.0)
                .justify_between()
                .child(
                    text(subject.unwrap_or("No details").to_owned())
                        .font(MONO)
                        .color(t.text)
                        .shrink()
                        .truncate(),
                )
                .child(
                    text(status_label(approval.status))
                        .font(LABEL)
                        .color(t.text)
                        .nowrap(),
                ),
        )
        .child(text(from.join(", ")).font(BODY).color(t.muted).truncate())
        .children(message.map(|m| text(m).font(BODY).color(t.muted).wrap()))
}
