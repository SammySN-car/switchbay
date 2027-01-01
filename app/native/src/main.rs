//! Switchbay's window: sessions, approvals and quota for the coding agents the daemon runs.

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod model;
#[cfg(any(test, debug_assertions))]
mod sample;
mod term;
mod theme;
mod ui;

use rune::{App as Window, AppSpec, Titlebar};

use model::Model;
use theme::Choice;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Fleet,
    Session(String),
}

#[derive(Default)]
pub struct App {
    pub model: Model,
    pub screen: Screen,
    pub theme: Choice,
    /// The sidebar, opened over the page in a window too narrow to keep it beside the page.
    pub nav_open: bool,
}

impl App {
    pub fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.nav_open = false;
    }
}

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
    ("empty-light", |app| app.theme = Choice::Light),
];
#[cfg(not(debug_assertions))]
const SCENES: &[Scene] = &[];

#[cfg(debug_assertions)]
fn scene(app: &mut App, theme: Choice, session: Option<&str>) {
    let now = rune::time::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok());
    app.model = sample::model(now.unwrap_or_default());
    app.theme = theme;
    if let Some(id) = session {
        app.screen = Screen::Session(id.into());
    }
}

fn main() {
    let spec = AppSpec {
        min_size: Some((360.0, 480.0)),
        scenes: SCENES,
        ..AppSpec::new("Switchbay", (1280.0, 820.0), App::default, ui::view)
    };
    Window::new(spec).titlebar(Titlebar::new(ui::BAR)).run();
}
