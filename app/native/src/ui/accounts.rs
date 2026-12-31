//! Profiles, how their agents are signed in, and the form for one.

use rune::{El, Tx, col, el, hex, row, text};
use sb_protocol::{AgentId, AuthState, AuthStatus, Profile};

use super::dialog::{floating, heading};
use super::form::{input, named, switch};
use super::parts::{Look, button, enabled, muted, pressable, titled, trouble};
use super::{Page, tile};
use crate::accounts::{COLORS, own_antigravity};
use crate::app::{App, Dialog};
use crate::model::agent_label;
use crate::theme::{BODY, LABEL, TITLE, Theme};

const AGENTS: [AgentId; 4] = [
    AgentId::Claude,
    AgentId::Codex,
    AgentId::Agy,
    AgentId::Gemini,
];
const NEW_FOLDER: &str = "Leave empty to make one";

pub fn tiles(app: &App, page: &Page) -> Vec<El> {
    let t = &page.t;
    let blurb = "Separate accounts you own, such as personal and work. Each profile gives its \
        agents their own settings folder and sign-in.";
    let new = button(
        t,
        "profile-new",
        "New profile",
        &Look::Primary,
        |app, tx| {
            app.open_profile(None, tx);
        },
    );
    let intro = row()
        .w_full()
        .gaps(12.0, 24.0)
        .flex_wrap()
        .center_y()
        .child(titled(t, "Profiles", blurb).w(280.0).grow(1.0))
        .child(new);
    let profiles = app.model.profiles.iter().map(|p| entry(app, page, p));
    std::iter::once(intro).chain(profiles).collect()
}

fn entry(app: &App, page: &Page, profile: &Profile) -> El {
    let t = &page.t;
    let id = &profile.profile_id;
    let dot = hex(&profile.color).unwrap_or(t.muted);
    let name = text(profile.name.clone()).role("heading").level(2);
    let name = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(12.0)
        .center_y()
        .child(el().size(12.0, 12.0).radius(6.0).fill(dot).a11y_hidden())
        .child(name.font(TITLE).color(t.text).shrink().wrap())
        .children(profile.is_default.then(|| muted(t, "Default").nowrap()));
    let change = (!profile.is_default).then(|| {
        let (edit, remove) = (id.clone(), id.clone());
        let edit = button(
            t,
            format!("profile-edit-{id}"),
            "Edit",
            &Look::Quiet,
            move |app, tx| app.open_profile(Some(edit.clone()), tx),
        );
        let remove = button(
            t,
            format!("profile-remove-{id}"),
            "Remove",
            &Look::Quiet,
            move |app, _| {
                app.dialog = Some(Dialog::RemoveProfile {
                    profile: remove.clone(),
                });
            },
        );
        row().gap(4.0).child(edit).child(remove)
    });
    let mut notes = Vec::new();
    if !profile.is_default {
        notes.push(if profile.agy_adc_file.is_some() {
            "Antigravity runs as its own account, through this profile's credentials file.".into()
        } else {
            "Antigravity uses the default account.".to_owned()
        });
    }
    for (agent, storage) in [
        ("Claude", &profile.claude_login_storage),
        ("Gemini", &profile.gemini_login_storage),
    ] {
        if let Some(storage) = storage {
            notes.push(format!("{agent} keeps its sign-in: {storage}"));
        }
    }
    let notes = notes.into_iter().map(|note| muted(t, note).wrap());
    let signed = app.accounts.signed.get(id);
    let signed = signed.map(|all| {
        let all = all.iter();
        let all = all.filter(|s| s.agent != AgentId::Agy || own_antigravity(profile));
        col().w_full().gap(8.0).children(all.map(|s| status(t, s)))
    });
    tile(t)
        .key(format!("profile-{id}"))
        .w_full()
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .child(name)
                        .children(change),
                )
                .children(notes),
        )
        .children(signed)
        .child(sign_in(app, t, profile))
}

fn status(t: &Theme, status: &AuthStatus) -> El {
    let (words, ink) = match status.state {
        AuthState::SignedIn => ("Signed in", t.success),
        AuthState::SignedOut => ("Not signed in", t.muted),
        AuthState::Unknown => ("Not known", t.muted),
    };
    let method = status.method.iter().map(|m| format!(" with {m}"));
    let words: String = std::iter::once(words.to_owned()).chain(method).collect();
    let line = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(words).font(BODY).color(ink).wrap())
        .children(status.note.as_ref().map(|note| muted(t, note).wrap()));
    let agent = text(agent_label(status.agent)).font(BODY).color(t.text);
    row().w_full().gap(16.0).child(agent.w(96.0)).child(line)
}

fn sign_in(app: &App, t: &Theme, profile: &Profile) -> El {
    let id = &profile.profile_id;
    let checking = app.accounts.checking.as_ref();
    let own = id.clone();
    let words = if checking == Some(id) {
        "Checking"
    } else {
        "Check sign-ins"
    };
    let check = button(
        t,
        format!("profile-check-{id}"),
        words,
        &Look::Secondary,
        move |app, _| app.check_sign_in(&own),
    );
    let agents = AGENTS.into_iter();
    let agents = agents.filter(|a| *a != AgentId::Agy || profile.is_default);
    let agents = agents.map(|agent| {
        let own = id.clone();
        let name = agent_label(agent);
        button(
            t,
            format!("profile-sign-in-{id}-{name}"),
            &format!("Open {name}"),
            &Look::Quiet,
            move |app: &mut App, tx: &mut Tx| app.sign_in(&own, agent, tx),
        )
        .label(format!("Open {name} to sign in"))
    });
    row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .child(enabled(check, checking.is_none()))
        .children(agents)
}

pub fn form(app: &App, page: &Page) -> El {
    let t = &page.t;
    let form = &app.accounts;
    let new = form.editing.is_none();
    let title = if new { "New profile" } else { "Edit profile" };
    let submit = |app: &mut App, _: &mut Tx| app.save_profile();
    let line = |key, name, hint, about| {
        named(
            t,
            name,
            input(app, t, key, name, hint).on_submit(submit),
            about,
        )
    };
    let folder = if new { NEW_FOLDER } else { "" };
    let detail = "Each folder keeps that agent's settings and sign-in apart from your other \
        accounts.";
    let create = new.then(|| {
        switch(
            t,
            "profile-create",
            "Make folders that do not exist yet",
            None,
            form.create,
            |app, on, _| app.accounts.create = on,
        )
    });
    let cancel = button(t, "dialog-no", "Cancel", &Look::Secondary, |app, _| {
        app.dialog = None;
    });
    let words = if form.busy { "Saving" } else { "Save profile" };
    let save = button(t, "dialog-yes", words, &Look::Primary, |app, _| {
        app.save_profile();
    });
    floating(page)
        .key("dialog")
        .role("dialog")
        .label(title)
        .w((page.window.0 - 32.0).min(520.0))
        .padding(24.0)
        .gap(20.0)
        .modal(false, |app: &mut App| app.dialog = None)
        .child(heading(t, title, detail))
        .child(line("profile.name", "Name", "", None))
        .child(named(t, "Colour", colors(app, t), None))
        .child(line(
            "profile.claude",
            "Claude settings folder",
            folder,
            None,
        ))
        .child(line("profile.codex", "Codex settings folder", folder, None))
        .child(line(
            "profile.gemini",
            "Gemini home folder",
            folder,
            Some("The folder that holds .gemini."),
        ))
        .child(line(
            "profile.agy",
            "Antigravity credentials file",
            "Optional",
            Some(
                "A Google Cloud credentials file you made with gcloud. It gives Antigravity its \
                 own account in this profile.",
            ),
        ))
        .child(line(
            "profile.keep",
            "Variables to keep",
            "Optional",
            Some(
                "Names of sign-in variables from your environment that agents may see. All others \
                 are removed. Only the names are saved.",
            ),
        ))
        .children(create)
        .children(form.error.as_ref().map(|why| trouble(t, why)))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(cancel)
                .child(enabled(save, !form.busy)),
        )
}

fn colors(app: &App, t: &Theme) -> El {
    let chosen = app.accounts.color.as_str();
    let known = COLORS.iter().any(|(c, _)| c.eq_ignore_ascii_case(chosen));
    let own = (!known).then_some((chosen, "Your own"));
    let all = own.into_iter().chain(COLORS);
    let all = all.enumerate().map(|(n, (color, name))| {
        let here = color.eq_ignore_ascii_case(chosen);
        let own = color.to_owned();
        let dot = el().size(16.0, 16.0).radius(8.0);
        let dot = dot.fill(hex(color).unwrap_or(t.muted));
        let choice = pressable(t, format!("profile-color-{n}"), move |app, _| {
            app.accounts.color.clone_from(&own);
        });
        choice
            .role("radio")
            .checked(here)
            .label(name)
            .help(name)
            .size(32.0, 32.0)
            .center()
            .border(if here { 2.0 } else { 0.0 }, t.text)
            .child(dot)
    });
    row()
        .role("radiogroup")
        .label("Colour")
        .focus_group()
        .gap(4.0)
        .flex_wrap()
        .font(LABEL)
        .children(all)
}
