//! Switchbay's window: sessions, approvals and quota for the coding agents the daemon runs.

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod approvals;
mod commands;
mod daemon;
mod keys;
mod launch;
mod model;
mod pane;
#[cfg(any(test, debug_assertions))]
mod sample;
mod term;
mod theme;
mod ui;

use rune::{App as Window, AppSpec, Titlebar};

pub use app::{App, Screen};
#[cfg(debug_assertions)]
use {app::Dialog, theme::Choice};

/// A state of the window that can be rendered to an image by name.
type Scene = (&'static str, fn(&mut App));

#[cfg(debug_assertions)]
const SCENES: &[Scene] = &[
    ("fleet-light", |app| scene(app, Choice::Light, None)),
    ("fleet-dark", |app| scene(app, Choice::Dark, None)),
    ("fleet-contrast", |app| scene(app, Choice::Contrast, None)),
    ("session-light", |app| {
        scene(app, Choice::Light, Some("ses_01"));
    }),
    ("session-dark", |app| {
        scene(app, Choice::Dark, Some("ses_01"));
    }),
    ("session-contrast", |app| {
        scene(app, Choice::Contrast, Some("ses_01"));
    }),
    ("nav-dark", |app| {
        scene(app, Choice::Dark, None);
        app.nav_open = true;
    }),
    ("split-dark", |app| {
        scene(app, Choice::Dark, Some("ses_02"));
        app.split = ["ses_01", "ses_02", "ses_04"].map(str::to_owned).into();
        for (id, (cols, rows)) in [
            ("ses_01", (88, 6)),
            ("ses_02", (88, 6)),
            ("ses_04", (180, 19)),
        ] {
            if let Some(pane) = app.model.panes.get_mut(id) {
                pane.resized(cols, rows);
            }
        }
    }),
    ("inbox-light", |app| {
        scene(app, Choice::Light, None);
        app.screen = Screen::Inbox;
    }),
    ("inbox-dark", |app| {
        scene(app, Choice::Dark, None);
        app.screen = Screen::Inbox;
        app.desk.refusing = Some("apr_1".into());
    }),
    ("launch-light", |app| {
        scene(app, Choice::Light, None);
        app.write("launch.folder", r"C:\work\switchbay");
        app.launch.more = true;
        app.dialog = Some(Dialog::Launch);
    }),
    ("launch-dark", |app| {
        scene(app, Choice::Dark, None);
        app.write("launch.folder", r"C:\work\switchbay");
        app.dialog = Some(Dialog::Launch);
        app.menu = Some("launch.agent".into());
    }),
    ("palette-dark", |app| {
        scene(app, Choice::Dark, Some("ses_01"));
        app.dialog = Some(Dialog::Palette);
    }),
    ("empty-light", |app| {
        app.theme = Choice::Light;
        app.model.daemon = Some("Daemon 0.2.0 running".into());
    }),
    ("offline-light", |app| app.theme = Choice::Light),
];
#[cfg(not(debug_assertions))]
const SCENES: &[Scene] = &[];

#[cfg(debug_assertions)]
fn scene(app: &mut App, theme: Choice, session: Option<&str>) {
    app.model = sample::model(app::now());
    app.theme = theme;
    if let Some(id) = session {
        app.screen = Screen::Session(id.into());
    }
}

fn main() {
    let spec = AppSpec {
        min_size: Some((360.0, 480.0)),
        scenes: SCENES,
        on_key: Some(App::shortcut),
        ..AppSpec::new("Switchbay", (1280.0, 820.0), App::default, ui::view)
    };
    let window = Window::new(spec)
        .titlebar(Titlebar::new(ui::BAR))
        .on_focus(|app, foreground, _| app.focused(foreground))
        .on_ime(ui::typed);
    // Scenes show sample sessions, so they leave the daemon alone.
    #[cfg(windows)]
    let window = if cfg!(debug_assertions) && std::env::args().any(|arg| arg == "--scene") {
        window
    } else {
        let handle = window.handle();
        window.init(move || App::linked(daemon::connect(handle)))
    };
    window.run();
}
