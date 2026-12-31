//! Every handoff, the latest first, and what can still be done with it.

use rune::{El, HasPopup, Tx, col, icon, row, text};
use sb_protocol::{AgentId, Handoff, HandoffStatus};

use super::form::{item, menu, segmented};
use super::parts::{Look, button, icon_button, muted, trouble};
use super::{Page, icons, sheet, tile};
use crate::app::{App, Screen};
use crate::handoff::{Which, reason_label, status_label};
use crate::model::{agent_label, span};
use crate::theme::{BODY, LABEL, TITLE};

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let tabs = segmented(
        t,
        "handoffs-which",
        "What to show",
        &[
            (Which::All, "All"),
            (Which::Open, "Open"),
            (Which::Finished, "Finished"),
        ],
        app.which,
        |app, which, _| app.which = which,
    );
    let shown = app.model.listed_handoffs(app.which);
    let mut tiles: Vec<_> = shown.iter().map(|h| entry(app, h, page)).collect();
    if tiles.is_empty() {
        let words = if app.which == Which::All {
            "No handoffs yet. Use Hand off on a session to pass its task to another agent."
        } else {
            "No handoffs like that."
        };
        tiles.push(tile(t).child(muted(t, words).role("status").wrap()));
    }
    sheet(page, "handoffs", "Handoffs", Some(tabs), tiles)
}

/// A session by its name, or the agent alone once the session is gone.
fn party(app: &App, session: Option<&str>, agent: AgentId) -> String {
    let session = session.and_then(|id| app.model.session(id));
    let agent = agent_label(agent);
    session.map_or_else(|| agent.into(), |s| format!("{} ({agent})", s.name))
}

fn entry(app: &App, h: &Handoff, page: &Page) -> El {
    let t = &page.t;
    let id = &h.handoff_id;
    let from = party(app, Some(&h.source_session_id), h.source_agent);
    let to = party(app, h.target_session_id.as_deref(), h.target_agent);
    let party = |name: String| text(name).font(TITLE).color(t.text).wrap();
    let route = row()
        .role("heading")
        .level(2)
        .label(format!("{from} to {to}"))
        .gaps(4.0, 8.0)
        .flex_wrap()
        .center_y()
        .child(party(from))
        .child(icon(&icons::ARROW_RIGHT, 16.0).color(t.muted).a11y_hidden())
        .child(party(to));
    let ago = match span(page.now - h.launched_at.unwrap_or(h.created_at)).as_str() {
        "now" => "just now".to_owned(),
        span => format!("{span} ago"),
    };
    let dirty = (h.dirty_count > 0).then(|| format!("{} uncommitted", h.dirty_count));
    let about = [
        Some(reason_label(h.reason).to_owned()),
        Some(ago),
        h.branch.clone(),
        dirty,
    ];
    let about: Vec<_> = about.into_iter().flatten().collect();
    let ink = match h.status {
        HandoffStatus::Failed => t.danger,
        _ => t.text,
    };
    let status = text(status_label(h.status)).font(LABEL).color(ink).nowrap();

    let steps = app.model.steps(h).into_iter();
    let steps = steps.map(|step| item(step, step.label())).collect();
    let (key, name) = (format!("handoff-more-{id}"), "More for this handoff");
    let own = id.clone();
    menu(app, page, (&key, name), steps, None, move |app, step, _| {
        app.take_step(&own, step);
    });
    let trigger = key.clone();
    let more = icon_button(
        t,
        key,
        name,
        &icons::ELLIPSIS,
        move |app: &mut App, _: &mut Tx| {
            app.menu = Some(trigger.clone());
        },
    );
    let known = h.target_session_id.as_ref();
    let known = known.filter(|id| app.model.session(id).is_some()).cloned();
    let open = known.map(|session| {
        let go = move |app: &mut App, tx: &mut Tx| app.go(Screen::Session(session.clone()), tx);
        button(
            t,
            format!("handoff-open-{id}"),
            "Open",
            &Look::Secondary,
            go,
        )
    });
    let actions = row()
        .gap(8.0)
        .center_y()
        .child(status)
        .children(open)
        .child(more.has_popup(HasPopup::Listbox));
    let about = text(about.join(", ")).font(BODY).color(t.muted).wrap();
    tile(t)
        .key(format!("handoff-{id}"))
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gaps(12.0, 24.0)
                .flex_wrap()
                .center_y()
                .justify_between()
                .child(col().shrink().gap(4.0).child(route).child(about))
                .child(actions),
        )
        .children(h.error.as_ref().map(|why| trouble(t, why)))
}
