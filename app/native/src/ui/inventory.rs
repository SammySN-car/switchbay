//! What each agent loads, agent by agent, and the files several of them read.

use rune::{El, col, icon, row, text};
use sb_protocol::{AgentId, InventoryItem, InventorySnapshot};

use super::form::{item, segmented, select};
use super::parts::{Look, button, enabled, muted, trouble};
use super::{Page, icons, sheet, tile};
use crate::app::{App, Dialog};
use crate::inventory::{SCANNED, Sees, described, kind_label, sees, standing};
use crate::model::{agent_label, ago};
use crate::theme::{BODY, LABEL, TITLE, Theme};

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let tiles = match app.stock.agent {
        Some(agent) => loaded(app, page, agent),
        None => shared(app, page),
    };
    let blurb = "What each agent loads, read through its own commands and files. To change any of \
        it, use the agent itself.";
    let lead = col()
        .w_full()
        .gap(16.0)
        .child(muted(t, blurb).wrap())
        .child(scope(app, page))
        .children(app.stock.error.as_ref().map(|why| trouble(t, why)))
        .child(tabs(app, t));
    sheet(page, "inventory", "Inventory", Some(lead), tiles)
}

/// Which profile and repository the page is about, and the two ways to look again.
fn scope(app: &App, page: &Page) -> El {
    let t = &page.t;
    let profiles = app.model.profiles.iter();
    let profiles = profiles.map(|p| item(p.profile_id.clone(), p.name.clone()));
    let profile = select(
        app,
        page,
        ("stock-profile", "Profile"),
        profiles.collect(),
        (Some(&app.stock_profile().to_owned()), "Default"),
        |app, profile, _| {
            app.stock.profile = Some(profile);
            app.take_stock();
        },
    );
    let none = std::iter::once(item(String::new(), "Your own files only"));
    let folders = app.model.recent_folders().into_iter();
    let folders = folders.map(|folder| item(folder.clone(), folder));
    let repo = select(
        app,
        page,
        ("stock-repo", "Repository"),
        none.chain(folders).collect(),
        (Some(&app.stock_repo().unwrap_or_default()), "Repository"),
        |app, repo, _| {
            app.stock.repo = Some(repo);
            app.take_stock();
        },
    );
    let scanning = app.stock.scanning();
    let words = if scanning { "Scanning" } else { "Scan" };
    let scan = button(t, "stock-scan", words, &Look::Primary, |app, _| {
        app.scan(false);
    });
    let servers = button(
        t,
        "stock-servers",
        "Check servers",
        &Look::Secondary,
        |app, _| {
            app.dialog = Some(Dialog::CheckServers);
        },
    );
    let actions = row()
        .gap(8.0)
        .child(enabled(servers, !scanning))
        .child(enabled(scan, !scanning));
    row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .child(profile.w(160.0))
        .child(repo.w(260.0).grow(1.0))
        .child(actions)
}

fn tabs(app: &App, t: &Theme) -> El {
    let own = SCANNED.map(|agent| (Some(agent), agent_label(agent)));
    let all: Vec<_> = std::iter::once((None, "Shared files")).chain(own).collect();
    segmented(
        t,
        "stock-tab",
        "Whose files",
        &all,
        app.stock.agent,
        |app, agent, _| app.stock.agent = agent,
    )
}

fn nothing(app: &App, t: &Theme, words: &str) -> El {
    let words = if app.stock.snapshots.is_empty() {
        "Nothing scanned yet. Scan to see what each agent loads."
    } else {
        words
    };
    tile(t).child(muted(t, words).role("status").wrap())
}

fn shared(app: &App, page: &Page) -> Vec<El> {
    let t = &page.t;
    let items = app.stock.shared();
    if items.is_empty() {
        return vec![nothing(
            app,
            t,
            "No skills or instruction files found here.",
        )];
    }
    let tiles = items.iter().map(|file| {
        let marks = SCANNED.iter().map(|agent| reader(t, file, *agent));
        about(t, file, kind_label(file.kind).to_owned())
            .child(row().w_full().gaps(8.0, 16.0).flex_wrap().children(marks))
    });
    tiles.collect()
}

/// Whether one agent reads a shared file.
fn reader(t: &Theme, file: &InventoryItem, agent: AgentId) -> El {
    let (sees, note) = sees(file, agent);
    let name = agent_label(agent);
    let (glyph, ink, words) = match sees {
        Sees::Yes => (&icons::CHECK, t.success, format!("{name} reads it")),
        Sees::No => (&icons::X, t.muted, format!("{name} does not")),
        Sees::Maybe => (&icons::CIRCLE_HELP, t.accent, format!("{name} may")),
    };
    let note = note.map(|note| muted(t, note).wrap());
    let ink_of_words = if sees == Sees::No { t.muted } else { t.text };
    row()
        .gap(8.0)
        .child(icon(glyph, 16.0).color(ink).a11y_hidden())
        .child(
            col()
                .gap(4.0)
                .max_w(240.0)
                .child(text(words).font(LABEL).color(ink_of_words).nowrap())
                .children(note),
        )
}

/// The tile of one item: its name, what it is, and where it is.
fn about(t: &Theme, item: &InventoryItem, standing: String) -> El {
    let name = text(item.name.clone()).role("heading").level(2);
    let path = item.path.as_ref().unwrap_or(&item.origin);
    let head = col()
        .w_full()
        .gap(4.0)
        .child(name.font(TITLE).color(t.text).wrap())
        .child(text(standing).font(BODY).color(t.text).wrap())
        .child(muted(t, path).selectable(true).wrap_anywhere());
    tile(t).w_full().gap(12.0).child(head)
}

fn loaded(app: &App, page: &Page, agent: AgentId) -> Vec<El> {
    let t = &page.t;
    let Some(InventorySnapshot {
        items,
        errors,
        taken_at,
        ..
    }) = app.stock.of(agent)
    else {
        return vec![nothing(app, t, "This agent has not been scanned yet.")];
    };
    let when = format!("Scanned {}", ago(page.now - taken_at));
    let problems = errors.iter().map(|error| {
        let why = format!("{}: {}", error.origin, error.message);
        tile(t).child(trouble(t, &why))
    });
    let mut tiles = vec![muted(t, when)];
    tiles.extend(problems);
    tiles.extend(items.iter().map(|item| {
        let more = described(item);
        let more = (!more.is_empty()).then(|| muted(t, more).selectable(true).wrap_anywhere());
        about(t, item, standing(item)).children(more)
    }));
    if items.is_empty() {
        let name = agent_label(agent);
        tiles.push(nothing(
            app,
            t,
            &format!("{name} loads nothing extra here."),
        ));
    }
    tiles
}
