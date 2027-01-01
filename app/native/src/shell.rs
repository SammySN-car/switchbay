//! What the window asks of Windows itself: its tray icon, toasts, the shortcut that works
//! everywhere, chat windows and updates.

use crate::chat::Site;
use crate::context::Size;
use crate::updates::Release;

// Only Windows has a shell to read these. Elsewhere the window draws samples and runs tests.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Toast {
        /// The session a click opens.
        session: Option<String>,
        title: String,
        body: String,
    },
    Tray {
        waiting: usize,
        paused: bool,
    },
    /// The keys that jump to the next waiting session from any app, or none.
    Hotkey(String),
    Chat(Site),
    /// Describes the project around a folder, to paste into a chat.
    Describe {
        folder: String,
        size: Size,
    },
    CheckUpdate {
        beta: bool,
    },
    Install(Release),
}

/// Where orders go. The default goes nowhere.
#[derive(Default)]
pub struct Shell(Option<Box<dyn Fn(Order)>>);

impl Shell {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn new(send: impl Fn(Order) + 'static) -> Shell {
        Shell(Some(Box::new(send)))
    }

    pub fn send(&self, order: Order) {
        if let Some(send) = &self.0 {
            send(order);
        }
    }
}

#[cfg(windows)]
pub use live::{APP_ID, introduce, start};

#[cfg(windows)]
mod live {
    use std::cell::RefCell;
    use std::path::Path;

    use rune::{AppHandle, Shortcut, ShortcutId, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};
    use rune_notify::{Identity, Notification};
    use sb_ipc::client::resolve_default_data_dir;

    use super::{Order, Shell};
    use crate::alerts::tooltip;
    use crate::app::{App, Screen};
    use crate::commands::Action;
    use crate::{context, updates};

    pub const APP_ID: &str = "dev.switchbay.app";
    const ICON: &[u8] = include_bytes!("../icons/128x128.png");
    const TRAY_ICON: &[u8] = include_bytes!("../icons/32x32.png");

    /// Tells Windows whose toasts these are. Comes before the first window.
    pub fn introduce() {
        let icon = resolve_default_data_dir().join("icon.png");
        // Without the picture a toast shows a plain one.
        if std::fs::read(&icon).ok().as_deref() != Some(ICON) {
            let _ = std::fs::create_dir_all(resolve_default_data_dir());
            let _ = std::fs::write(&icon, ICON);
        }
        // Without an identity there are no toasts. The inbox and the tray still tell.
        let _ = rune_notify::register(&Identity::new(APP_ID, "Switchbay").icon(icon));
    }

    pub fn start(window: AppHandle<App>) -> Shell {
        let front = window.clone();
        rune_notify::on_click(move |click| {
            if let Some(session) = click.get("session").map(str::to_owned) {
                front.update(move |app, tx| app.go(Screen::Session(session), tx));
            }
            match click.activation_token() {
                Some(token) => front.activate(token),
                None => front.open(),
            }
        });
        let tray = RefCell::new(None);
        let hotkey = RefCell::new(None);
        Shell::new(move |order| match order {
            Order::Toast {
                session,
                title,
                body,
            } => {
                // One toast per session: a newer one takes its place.
                let id = session.as_deref().unwrap_or("switchbay");
                let mut toast = Notification::new(id, &title).body(&body);
                if let Some(session) = &session {
                    toast = toast.info("session", session);
                }
                rune_notify::post(&toast);
            }
            Order::Tray { waiting, paused } => {
                show(&window, &mut tray.borrow_mut(), waiting, paused);
            }
            Order::Hotkey(keys) => listen(&window, &mut hotkey.borrow_mut(), &keys),
            Order::Chat(site) => {
                let opened = std::env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe)
                        .args(["--chat", site.name()])
                        .spawn()
                });
                if let Err(error) = opened {
                    window.update(move |app, _| {
                        app.warn(format!("The chat window did not open: {error}"));
                    });
                }
            }
            Order::Describe { folder, size } => {
                let window = window.clone();
                std::thread::spawn(move || {
                    let bundle = context::build(Path::new(&folder), size.into());
                    window.update(move |app, tx| app.take_description(bundle, tx));
                });
            }
            Order::CheckUpdate { beta } => {
                let window = window.clone();
                std::thread::spawn(move || {
                    let found = updates::live::check(beta);
                    window.update(move |app, _| app.checked(found));
                });
            }
            Order::Install(release) => {
                let window = window.clone();
                std::thread::spawn(move || {
                    let done = updates::live::install(&release);
                    window.update(move |app, tx| app.installed(done, tx));
                });
            }
        })
    }

    fn show(window: &AppHandle<App>, tray: &mut Option<Tray>, waiting: usize, paused: bool) {
        let menu = vec![
            TrayItem::action("show", "Show Switchbay"),
            TrayItem::action("jump", "Go to the next session that waits"),
            TrayItem::Separator,
            TrayItem::check("pause", "Pause notifications for 1 hour", paused),
            TrayItem::Separator,
            TrayItem::action("close", "Close the window, keep sessions running"),
            TrayItem::action("quit", "Quit Switchbay"),
        ];
        if let Some(tray) = tray {
            tray.set_menu(menu);
            tray.set_tooltip(tooltip(waiting, paused));
            return;
        }
        let Ok(icon) = TrayIcon::from_png(TRAY_ICON) else {
            return;
        };
        let spec = TraySpec::new(APP_ID, "Switchbay", icon)
            .tooltip(tooltip(waiting, paused))
            .menu(menu);
        let window = window.clone();
        // Without a tray the window still has everything its menu does.
        *tray = Tray::new(spec, move |event| match event {
            TrayEvent::Activate { token: Some(token) } => window.activate(token),
            TrayEvent::Activate { token: None } => window.open(),
            TrayEvent::Menu(id) => match id.as_str() {
                "show" => window.open(),
                "jump" => {
                    window.update(|app, tx| app.run(Action::Waiting, tx));
                    window.open();
                }
                "pause" => window.update(App::pause_alerts),
                "close" => window.quit(),
                "quit" => {
                    window.open();
                    window.update(App::quit);
                }
                _ => {}
            },
            _ => {}
        })
        .ok();
    }

    fn listen(window: &AppHandle<App>, current: &mut Option<ShortcutId>, keys: &str) {
        if let Some(old) = current.take() {
            let _ = window.unregister_shortcut(old);
        }
        if keys.is_empty() {
            return;
        }
        let front = window.clone();
        let registered = keys.parse::<Shortcut>().and_then(|shortcut| {
            window.register_shortcut(shortcut, move |app, tx| {
                app.run(Action::Waiting, tx);
                front.open();
            })
        });
        match registered {
            Ok(id) => *current = Some(id),
            Err(error) => {
                let why = format!("The global shortcut {keys} does not work: {error}");
                window.update(move |app, _| app.warn(why));
            }
        }
    }
}
