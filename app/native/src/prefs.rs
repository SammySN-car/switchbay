//! What this window remembers by itself, in a small file beside the daemon's settings.

use std::path::PathBuf;

use rune::{KeyEvent, WindowPlacement};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::commands::{Action, chord_of, for_chord};
use crate::keys;
use crate::theme::Choice;

/// Where the window was, in physical pixels.
#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    position: (i32, i32),
    content_position: (i32, i32),
    content_size: (u32, u32),
    scale: f64,
    maximized: bool,
    /// The frame a maximized window goes back to.
    restore: Option<((i32, i32), (u32, u32))>,
}

impl From<WindowPlacement> for Place {
    fn from(at: WindowPlacement) -> Place {
        Place {
            position: at.position,
            content_position: at.content_position,
            content_size: at.content_size,
            scale: at.scale,
            maximized: at.maximized,
            restore: at.restore,
        }
    }
}

impl From<Place> for WindowPlacement {
    fn from(at: Place) -> WindowPlacement {
        WindowPlacement {
            position: at.position,
            content_position: at.content_position,
            content_size: at.content_size,
            scale: at.scale,
            maximized: at.maximized,
            restore: at.restore,
            ..WindowPlacement::default()
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: Choice,
    /// Shortcuts that are not the usual ones.
    pub keys: Vec<(Action, String)>,
    pub window: Option<Place>,
    /// Where all this is kept, or `None` when it is not.
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Prefs {
    /// Reads the file. A missing or broken one means the usual look and keys.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn read(path: PathBuf) -> Prefs {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let prefs: Prefs = serde_json::from_str(&text).unwrap_or_default();
        Prefs {
            path: Some(path),
            ..prefs
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("Could not write {}: {e}", path.display()))
    }
}

impl App {
    pub fn remember(&mut self) {
        if let Err(why) = self.prefs.save() {
            self.warn(why);
        }
    }

    /// The window moved. Where to is written down when it closes.
    pub fn moved(&mut self, at: WindowPlacement) {
        if !at.minimized && !at.full_screen {
            self.prefs.window = Some(at.into());
        }
    }

    pub fn set_theme(&mut self, theme: Choice) {
        self.prefs.theme = theme;
        self.remember();
    }

    pub fn reset_key(&mut self, action: Action) {
        let usual = chord_of(&[], action).unwrap_or_default();
        if self
            .prefs
            .keys
            .iter()
            .any(|(a, c)| *a != action && *c == usual)
        {
            self.warn(format!("{usual} is already a shortcut."));
            return;
        }
        self.prefs.keys.retain(|(a, _)| *a != action);
        self.remember();
    }

    /// Takes the next key press as the new shortcut, while one is being chosen.
    pub fn record(&mut self, event: &KeyEvent) -> bool {
        let Some(action) = self.recording else {
            return false;
        };
        // Held modifiers are the start of a chord, not one.
        let Some(chord) = keys::chord(event) else {
            return true;
        };
        if chord == "Escape" {
            self.recording = None;
            return true;
        }
        if !chord.starts_with("Ctrl+") && chord != "F11" {
            self.warn("A shortcut needs Ctrl, or is F11.".into());
            return true;
        }
        if for_chord(&self.prefs.keys, &chord, true).is_some_and(|taken| taken != action) {
            self.warn(format!("{chord} is already a shortcut."));
            return true;
        }
        self.recording = None;
        self.prefs.keys.retain(|(a, _)| *a != action);
        self.prefs.keys.push((action, chord));
        self.remember();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_and_the_keys_are_still_there_next_time() {
        let path = std::env::temp_dir().join(format!("switchbay-ui-{}.json", std::process::id()));
        let mut prefs = Prefs::read(path.clone());
        prefs.theme = Choice::Dark;
        prefs.keys.push((Action::New, "Ctrl+J".into()));
        let at = WindowPlacement {
            position: (-1500, 40),
            content_size: (1280, 820),
            scale: 1.5,
            ..WindowPlacement::default()
        };
        prefs.window = Some(at.into());
        prefs.save().expect("the file is written");
        let read = Prefs::read(path.clone());
        std::fs::remove_file(path).expect("the file is there");
        assert_eq!(read.theme, Choice::Dark);
        assert_eq!(read.window.map(WindowPlacement::from), Some(at));
        assert_eq!(for_chord(&read.keys, "Ctrl+J", false), Some(Action::New));
        assert_eq!(for_chord(&read.keys, "Ctrl+Shift+N", false), None);
    }
}
