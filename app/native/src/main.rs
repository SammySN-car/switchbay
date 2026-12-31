//! Switchbay's window: sessions, approvals and quota for the coding agents the daemon runs.

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accounts;
mod alerts;
mod app;
mod approvals;
mod banner;
mod chat;
mod commands;
#[cfg_attr(not(windows), allow(dead_code))]
mod context;
mod daemon;
mod diagnostics;
mod handoff;
mod inventory;
mod keys;
mod launch;
mod model;
mod pane;
mod prefs;
mod presets;
#[cfg(any(test, debug_assertions))]
mod sample;
mod settings;
mod shell;
mod term;
mod theme;
mod timeline;
mod ui;
#[cfg(windows)]
mod uninstall;
#[cfg_attr(not(windows), allow(dead_code))]
mod updates;
mod wsl;

use rune::{App as Window, AppSpec, Titlebar};

pub use app::{App, Screen};
#[cfg(debug_assertions)]
use {app::Dialog, settings::Tab, theme::Choice};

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
    ("launch-wsl", |app| {
        scene(app, Choice::Dark, None);
        app.run_on(Some("Ubuntu"));
        app.launch.more = true;
        app.dialog = Some(Dialog::Launch);
    }),
    ("handoff-light", |app| {
        scene(app, Choice::Light, Some("ses_01"));
        handoff(app, true);
    }),
    ("handoff-dark", |app| {
        scene(app, Choice::Dark, Some("ses_01"));
        handoff(app, false);
    }),
    ("handoffs-light", |app| {
        scene(app, Choice::Light, None);
        app.screen = Screen::Handoffs;
    }),
    ("handoffs-dark", |app| {
        scene(app, Choice::Dark, None);
        app.screen = Screen::Handoffs;
        app.menu = Some("handoff-more-hnd_2".into());
    }),
    ("timeline-dark", |app| {
        scene(app, Choice::Dark, Some("ses_01"));
        app.log = Some(timeline::Log::sample(app::now()));
    }),
    ("banners-light", |app| {
        scene(app, Choice::Light, None);
        app.banners = sample::banners();
        for session in app.model.sessions.iter_mut().filter(|s| !s.live).take(3) {
            session.exit = Some(sample::lost());
        }
        app.update = updates::Update::Ready(sample::release());
    }),
    ("update-dark", |app| {
        scene(app, Choice::Dark, None);
        app.update = updates::Update::Ready(sample::release());
        app.renewal = updates::Renewal::Asked;
        app.model.info["daemonVersion"] = "0.1.0".into();
        app.dialog = Some(Dialog::Restart);
    }),
    ("palette-dark", |app| {
        scene(app, Choice::Dark, Some("ses_01"));
        app.dialog = Some(Dialog::Palette);
    }),
    ("inventory-light", |app| {
        scene(app, Choice::Light, None);
        app.stock = sample::stock(app::now());
        app.screen = Screen::Inventory;
    }),
    ("inventory-dark", |app| {
        scene(app, Choice::Dark, None);
        app.stock = sample::stock(app::now());
        app.stock.agent = Some(sb_protocol::AgentId::Claude);
        app.screen = Screen::Inventory;
    }),
    ("settings-light", |app| {
        settings(app, Choice::Light, Tab::Settings);
    }),
    ("settings-dark", |app| {
        settings(app, Choice::Dark, Tab::Settings);
        app.draft.advanced = true;
        app.write(&settings::field("terminal.font_size"), "15");
    }),
    ("profiles-light", |app| {
        settings(app, Choice::Light, Tab::Profiles);
    }),
    ("profile-dark", |app| {
        settings(app, Choice::Dark, Tab::Profiles);
        app.accounts.color = accounts::COLORS[4].0.into();
        app.accounts.create = true;
        app.write("profile.name", "Work");
        app.dialog = Some(Dialog::Profile);
    }),
    ("presets-dark", |app| {
        settings(app, Choice::Dark, Tab::Presets);
    }),
    ("preset-light", |app| {
        settings(app, Choice::Light, Tab::Presets);
        app.preset.enabled = true;
        app.write("preset.id", "aider");
        app.write("preset.command", "aider");
        app.write("preset.args", "--no-auto-commits");
        app.dialog = Some(Dialog::Preset);
    }),
    ("diagnostics-light", |app| {
        settings(app, Choice::Light, Tab::Diagnostics);
    }),
    ("diagnostics-dark", |app| {
        settings(app, Choice::Dark, Tab::Diagnostics);
        app.checkup.every_check = true;
    }),
    ("empty-light", |app| {
        app.prefs.theme = Choice::Light;
        app.model.daemon = Some("Daemon 0.2.0 running".into());
    }),
    ("offline-light", |app| app.prefs.theme = Choice::Light),
];
#[cfg(not(debug_assertions))]
const SCENES: &[Scene] = &[];

#[cfg(debug_assertions)]
fn scene(app: &mut App, theme: Choice, session: Option<&str>) {
    app.model = sample::model(app::now());
    app.prefs.theme = theme;
    if let Some(id) = session {
        app.screen = Screen::Session(id.into());
    }
}

/// One page of the settings, with what the daemon would have answered.
#[cfg(debug_assertions)]
fn settings(app: &mut App, theme: Choice, tab: Tab) {
    scene(app, theme, None);
    app.open_settings();
    app.accounts
        .signed
        .insert("prf_default".into(), sample::signed());
    app.checkup.results = sample::footprints(app::now());
    app.screen = Screen::Settings(tab);
}

/// The handoff form, as it is once the daemon has made a draft.
#[cfg(debug_assertions)]
fn handoff(app: &mut App, detailed: bool) {
    app.open_handoff("ses_01", sb_protocol::HandoffReason::Manual);
    app.write(
        "handoff.prompt",
        "Read .switchbay/handoff.md and continue the task.",
    );
    let made = serde_json::from_value(sample::draft(app::now())).expect("sample data");
    app.take_draft(Ok(made));
    if let Some(form) = &mut app.handing {
        form.previewed = detailed;
    }
}

fn main() {
    let spec = AppSpec {
        min_size: Some((360.0, 480.0)),
        scenes: SCENES,
        on_key: Some(App::shortcut),
        poll: Some(App::poll),
        ..AppSpec::new("Switchbay", (1280.0, 820.0), App::default, ui::view)
    };
    let window = Window::new(spec)
        .titlebar(Titlebar::new(ui::BAR))
        .on_focus(|app, foreground, _| app.focused(foreground))
        .on_ime(ui::typed);
    #[cfg(windows)]
    let window = match on_windows(window) {
        Ok(window) => window,
        Err(code) => std::process::exit(code),
    };
    window.run();
}

/// Ties the window to its daemon, tray and saved place, or does what its arguments ask for
/// instead and ends with an exit code.
#[cfg(windows)]
fn on_windows(window: Window<App>) -> Result<Window<App>, i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    // Scenes show sample sessions, so they leave the daemon alone.
    if cfg!(debug_assertions) && has("--scene") {
        return Ok(window);
    }
    if has("--shutdown-daemon") {
        return Err(uninstall::stop_daemon(has("--force")));
    }
    if let Some(at) = args.iter().position(|arg| arg == "--chat") {
        let site = args.get(at + 1).and_then(|name| chat::Site::named(name));
        return Err(site.map_or(2, |site| i32::from(chat::open(site).is_err())));
    }
    if !rune::single_instance(shell::APP_ID) {
        return Err(0);
    }
    shell::introduce();
    rune::set_app_icon_resource(1);
    let folder = sb_ipc::client::resolve_default_data_dir();
    let prefs = prefs::Prefs::read(folder.join("ui.json"));
    let window = match prefs.window {
        Some(at) => window.window_placement(at.into()),
        None => window,
    };
    let window = window
        .on_placement(|app, at, _| {
            app.moved(at);
            false
        })
        .on_quit(|app, _| app.remember());
    let handle = window.handle();
    Ok(window.init(move || {
        let mut app = App::default();
        app.link = daemon::connect(handle.clone());
        app.shell = shell::start(handle);
        app.prefs = prefs;
        if daemon::ships() {
            app.renewal = updates::Renewal::Due;
        }
        app
    }))
}
