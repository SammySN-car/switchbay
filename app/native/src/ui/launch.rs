//! The form that starts a session.

use rune::{El, col, row, text};
use sb_protocol::{AgentId, AgentInfo, AgentSupport, WorktreeEntry};

use super::dialog::{floating, heading};
use super::form::{Item, area, input, item, menu, named, segmented, select};
use super::parts::{Look, button, enabled, icon_button, trouble};
use super::{Page, icons};
use crate::app::App;
use crate::launch::{Tree, can_run, choice_id, makes_trees};
use crate::theme::{BODY, Theme};

const GEMINI: &str = "Google stopped serving Gemini CLI for personal Google accounts on 18 June \
    2026. Use Antigravity CLI, or sign Gemini CLI in with a Gemini API key or a Code Assist \
    Standard or Enterprise licence. Free API keys have a daily limit that resets at midnight \
    Pacific time.";
const ONE_ACCOUNT: &str = "Antigravity CLI uses the default account, unless the profile has an \
    Antigravity credentials file.";

pub fn view(app: &App, page: &Page) -> El {
    let t = &page.t;
    let form = &app.launch;
    let agent = app.launch_agent();
    let kind = agent.map(|a| a.agent);

    let distro = app.model.distro(&app.written("launch.folder"));
    let why = form.error.as_ref();
    let why = why.or_else(|| distro.and_then(|d| d.error.as_ref()));
    let trouble = why.map(|why| trouble(t, why));
    let submit = |app: &mut App, _: &mut rune::Tx| app.start_session();
    floating(page)
        .key("dialog")
        .role("dialog")
        .label("New session")
        .w((page.window.0 - 32.0).min(520.0))
        .padding(24.0)
        .gap(20.0)
        .modal(false, |app: &mut App| app.dialog = None)
        .child(heading(
            t,
            "New session",
            "Start an agent in a folder. Its terminal stays a normal terminal.",
        ))
        .child(start(app, page))
        .children(
            (kind == Some(AgentId::Gemini)).then(|| text(GEMINI).font(BODY).color(t.muted).wrap()),
        )
        .child(named(t, "Folder", folder(app, page), None))
        .child(named(
            t,
            "Profile",
            profiles(app, page),
            (kind == Some(AgentId::Agy)).then_some(ONE_ACCOUNT),
        ))
        .child(named(
            t,
            "First message",
            area(app, t, "launch.prompt", "First message", "Optional"),
            None,
        ))
        .children(form.more.then(|| {
            col()
                .w_full()
                .gap(20.0)
                .child(named(
                    t,
                    "Session name",
                    input(app, t, "launch.name", "Session name", "Chosen for you")
                        .on_submit(submit),
                    None,
                ))
                .child(named(t, "Git worktree", worktree(app, kind, page), None))
                .child(named(
                    t,
                    "Model",
                    input(app, t, "launch.model", "Model", "The agent's default").on_submit(submit),
                    None,
                ))
                .child(named(
                    t,
                    "Extra arguments",
                    area(app, t, "launch.args", "Extra arguments", "One on each line"),
                    None,
                ))
        }))
        .children(trouble)
        .child(foot(app, t))
}

fn foot(app: &App, t: &Theme) -> El {
    let form = &app.launch;
    let more = button(
        t,
        "launch-more",
        if form.more {
            "Fewer options"
        } else {
            "More options"
        },
        &Look::Quiet,
        |app, _| app.launch.more = !app.launch.more,
    );
    let more = more.expanded(form.more);
    let cancel = button(t, "dialog-no", "Cancel", &Look::Secondary, |app, _| {
        app.dialog = None;
    });
    let words = if form.busy {
        "Starting"
    } else {
        "Start session"
    };
    let start = button(t, "dialog-yes", words, &Look::Primary, |app, _| {
        app.start_session();
    });
    row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .justify_between()
        .child(more)
        .child(
            row()
                .gap(8.0)
                .child(cancel)
                .child(enabled(start, !form.busy)),
        )
}

fn start(app: &App, page: &Page) -> El {
    let t = &page.t;
    let half = |control: El| control.grow(1.0).min_w(200.0);
    let place = (!app.model.distros.is_empty()).then(|| place(app, page));
    row()
        .w_full()
        .gaps(20.0, 16.0)
        .flex_wrap()
        .children(place.map(|place| half(named(t, "Run on", place, None))))
        .child(half(named(t, "Agent", agents(app, page), None)))
}

/// Windows or a WSL distribution. The folder says which.
fn place(app: &App, page: &Page) -> El {
    let distros = app.model.distros.iter();
    let distros = distros.map(|d| item(Some(d.name.clone()), format!("{} (WSL)", d.name)));
    let items = std::iter::once(item(None, "Windows")).chain(distros);
    let folder = app.written("launch.folder");
    let chosen = app.model.distro(&folder).map(|d| d.name.clone());
    select(
        app,
        page,
        ("launch.place", "Run on"),
        items.collect(),
        (Some(&chosen), "Windows"),
        |app, place, _| app.run_on(place.as_deref()),
    )
}

fn agents(app: &App, page: &Page) -> El {
    let folder = app.written("launch.folder");
    let label = |a: &AgentInfo| {
        let version = a.version.as_ref().map(|v| format!(" {v}"));
        let note = match a.supported {
            AgentSupport::Yes => "",
            AgentSupport::Degraded => ", limited support",
            AgentSupport::No => ", version not supported",
            AgentSupport::NotInstalled => ", not installed",
        };
        format!("{}{}{note}", a.display_name, version.unwrap_or_default())
    };
    let items = app.model.launchable(&folder).into_iter().map(|a| Item {
        value: choice_id(a),
        label: label(a),
        enabled: can_run(a),
    });
    let chosen = app.launch_agent().map(choice_id);
    select(
        app,
        page,
        ("launch.agent", "Agent"),
        items.collect(),
        (chosen.as_ref(), &app.model.no_agent(&folder)),
        |app, id, _| app.set_agent(id),
    )
}

fn folder(app: &App, page: &Page) -> El {
    let t = &page.t;
    let recent = app.model.recent_folders();
    let field = input(app, t, "launch.folder", "Folder", r"C:\path\to\project")
        .on_submit(|app: &mut App, _| app.start_session())
        .on_input_change(|app: &mut App, _: &mut rune::Tx| app.folder_changed());
    let mut line = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(field.shrink().grow(1.0));
    if !recent.is_empty() {
        line = line.child(
            icon_button(
                t,
                "launch.recent",
                "Recent folders",
                &icons::HISTORY,
                |app, _| {
                    app.menu = Some("launch.recent".into());
                },
            )
            .has_popup(rune::HasPopup::Listbox),
        );
        let items = recent.into_iter().map(|f| item(f.clone(), f)).collect();
        menu(
            app,
            page,
            ("launch.recent", "Recent folders"),
            items,
            Some(&app.written("launch.folder")),
            |app, folder, _| app.set_folder(&folder),
        );
    }
    line.child(button(
        t,
        "launch-browse",
        "Browse",
        &Look::Secondary,
        App::browse,
    ))
}

fn profiles(app: &App, page: &Page) -> El {
    let items = app.launch_profiles().into_iter();
    let items = items.map(|p| item(p.profile_id.clone(), p.name.clone()));
    let chosen = app.launch_profile().to_owned();
    select(
        app,
        page,
        ("launch.profile", "Profile"),
        items.collect(),
        (Some(&chosen), "Default"),
        |app, id, _| app.launch.profile = Some(id),
    )
}

fn worktree(app: &App, kind: Option<AgentId>, page: &Page) -> El {
    let t = &page.t;
    let form = &app.launch;
    let mut choices = vec![(Tree::AsIs, "None")];
    let folder = app.written("launch.folder");
    if kind.is_some_and(|agent| makes_trees(agent, &folder)) {
        choices.push((Tree::New, "New"));
    }
    choices.push((Tree::Existing, "Existing"));
    let choice = segmented(
        t,
        "launch-tree",
        "Git worktree",
        &choices,
        form.tree,
        |app, tree, _| app.set_tree(tree),
    );
    let detail = match form.tree {
        Tree::AsIs => None,
        Tree::New => {
            let name = input(
                app,
                t,
                "launch.tree",
                "Worktree name",
                "Name, chosen for you",
            );
            Some(name.on_submit(|app: &mut App, _| app.start_session()))
        }
        // The folder changed since the list was made.
        Tree::Existing if form.trees_of != app.written("launch.folder") => {
            Some(row().child(button(
                t,
                "launch-find-trees",
                "Find worktrees",
                &Look::Secondary,
                |app, _| app.find_trees(),
            )))
        }
        Tree::Existing => {
            let items = form
                .trees
                .iter()
                .map(|w| item(w.path.clone(), tree_label(w)));
            Some(select(
                app,
                page,
                ("launch.path", "Worktree"),
                items.collect(),
                (form.path.as_ref(), "Choose a worktree"),
                |app, path, _| app.launch.path = Some(path),
            ))
        }
    };
    col().w_full().gap(8.0).child(choice).children(detail)
}

fn tree_label(tree: &WorktreeEntry) -> String {
    let branch = tree.branch.as_deref().unwrap_or("Detached");
    let main = if tree.is_main { " (main)" } else { "" };
    let locked = if tree.locked { " (locked)" } else { "" };
    format!("{branch}{main}{locked}, {}", tree.path)
}
