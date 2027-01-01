//! Colour, type and spacing tokens. `DESIGN.md` at the repo root says why each value was chosen.

use rune::{Color, Cx, TextStyle, oklch, oklcha};
use serde::{Deserialize, Serialize};

pub const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
pub const LABEL: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
pub const TITLE: TextStyle = TextStyle::new(16.0, 600.0).lh(22.0);
pub const HEADING: TextStyle = TextStyle::new(22.0, 600.0).lh(28.0);
pub const MONO: TextStyle = TextStyle::new(13.0, 400.0).mono().lh(18.0);

pub const CONTROL: f32 = 10.0;
pub const CARD: f32 = 18.0;
pub const PANEL: f32 = 24.0;

/// Which theme the user asked for. `System` follows Windows, contrast themes included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    #[default]
    System,
    Light,
    Dark,
    Contrast,
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub surface_2: Color,
    pub text: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub danger: Color,
    pub success: Color,
    pub focus: Color,
    pub glass: Color,
    pub glass_edge: Color,
    pub shadow: Color,
    /// The sixteen colours a terminal program picks by number.
    pub ansi: [Color; 16],
}

impl Theme {
    pub fn resolve<S>(choice: Choice, cx: &Cx<S>) -> Theme {
        match choice {
            Choice::Dark => Theme::dark(),
            Choice::Contrast => Theme::contrast(),
            Choice::System if cx.system_increased_contrast() => Theme::contrast(),
            Choice::System if cx.system_dark() => Theme::dark(),
            Choice::Light | Choice::System => Theme::light(),
        }
    }

    pub fn light() -> Theme {
        let text = oklch(0.22, 0.01, 85.0);
        Theme {
            bg: oklch(0.975, 0.003, 85.0),
            surface: oklch(0.995, 0.001, 85.0),
            surface_2: oklch(0.95, 0.004, 85.0),
            text,
            muted: oklch(0.47, 0.012, 85.0),
            line: text.alpha(0.1),
            accent: Color::srgb(0x0082_601a),
            on_accent: Color::srgb(0x00ff_fdf7),
            danger: oklch(0.5, 0.18, 27.0),
            success: oklch(0.48, 0.11, 150.0),
            focus: Color::srgb(0x0082_601a),
            glass: oklcha(0.985, 0.002, 85.0, 0.88),
            glass_edge: Color::srgb(0x00ff_ffff).alpha(0.7),
            shadow: text.alpha(0.18),
            ansi: ansi(0.48, 0.42, text, oklch(0.47, 0.012, 85.0)),
        }
    }

    pub fn dark() -> Theme {
        let white = Color::srgb(0x00ff_ffff);
        let text = oklch(0.94, 0.004, 85.0);
        Theme {
            bg: oklch(0.15, 0.006, 85.0),
            surface: oklch(0.19, 0.007, 85.0),
            surface_2: oklch(0.225, 0.008, 85.0),
            text,
            muted: oklch(0.74, 0.008, 85.0),
            line: white.alpha(0.09),
            accent: Color::srgb(0x00d4_b46a),
            on_accent: Color::srgb(0x0017_120a),
            danger: oklch(0.72, 0.15, 27.0),
            success: oklch(0.75, 0.12, 150.0),
            focus: Color::srgb(0x00ec_d197),
            glass: oklcha(0.19, 0.007, 85.0, 0.88),
            glass_edge: white.alpha(0.07),
            shadow: Color::srgb(0).alpha(0.5),
            ansi: ansi(0.75, 0.84, text, oklch(0.74, 0.008, 85.0)),
        }
    }

    pub fn contrast() -> Theme {
        let white = Color::srgb(0x00ff_ffff);
        let black = Color::srgb(0);
        Theme {
            bg: black,
            surface: black,
            surface_2: Color::srgb(0x0012_1212),
            text: white,
            muted: Color::srgb(0x00d8_d8d8),
            line: white,
            accent: Color::srgb(0x008d_e4ff),
            on_accent: black,
            danger: Color::srgb(0x00ff_9e9e),
            success: Color::srgb(0x0099_ffb7),
            focus: Color::srgb(0x00ff_ee00),
            glass: black,
            glass_edge: white,
            shadow: black,
            ansi: ansi(0.84, 0.9, white, Color::srgb(0x00d8_d8d8)),
        }
    }
}

/// One lightness per row keeps every numbered colour readable, "black" and "white" included:
/// those two become the muted and full text colours.
fn ansi(normal: f32, bright: f32, text: Color, muted: Color) -> [Color; 16] {
    let row = |l: f32| {
        [
            oklch(l, 0.12, 27.0),
            oklch(l, 0.1, 150.0),
            oklch(l, 0.09, 85.0),
            oklch(l, 0.1, 255.0),
            oklch(l, 0.11, 330.0),
            oklch(l, 0.07, 200.0),
        ]
    };
    let [red, green, yellow, blue, magenta, cyan] = row(normal);
    let [br, bg, by, bb, bm, bc] = row(bright);
    [
        muted, red, green, yellow, blue, magenta, cyan, text, muted, br, bg, by, bb, bm, bc, text,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_colour_is_readable_on_every_surface() {
        for (name, t) in [
            ("light", Theme::light()),
            ("dark", Theme::dark()),
            ("contrast", Theme::contrast()),
        ] {
            let inks = [t.text, t.muted, t.accent, t.danger, t.success];
            for (i, ink) in inks.into_iter().chain(t.ansi).enumerate() {
                for (j, ground) in [t.bg, t.surface, t.surface_2].into_iter().enumerate() {
                    let ratio = ink.contrast(ground);
                    assert!(ratio >= 4.5, "{name}: ink {i} on ground {j} is {ratio:.2}");
                }
            }
            let button = t.on_accent.contrast(t.accent);
            assert!(button >= 4.5, "{name}: button text is {button:.2}");
        }
    }
}
