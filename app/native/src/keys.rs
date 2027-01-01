//! Turns key presses into the bytes a terminal program expects, and into shortcut names.

use rune::{Key, KeyEvent};

/// The chord a person would call this press, such as `Ctrl+Shift+J`. Presses with Alt or the
/// Windows key held belong to the program or to Windows, so they have none.
pub fn chord(event: &KeyEvent) -> Option<String> {
    let mods = event.mods;
    if mods.alt || mods.logo {
        return None;
    }
    let key = match &event.key {
        Key::Command(c) => unshifted(*c).to_uppercase().to_string(),
        Key::Tab => "Tab".into(),
        Key::Enter => "Enter".into(),
        Key::Escape => "Escape".into(),
        Key::Function(n) => format!("F{n}"),
        Key::Insert => "Insert".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::Left => "ArrowLeft".into(),
        Key::Right => "ArrowRight".into(),
        Key::Up => "ArrowUp".into(),
        Key::Down => "ArrowDown".into(),
        _ => return None,
    };
    let ctrl = if mods.ctrl { "Ctrl+" } else { "" };
    let shift = if mods.shift { "Shift+" } else { "" };
    Some(format!("{ctrl}{shift}{key}"))
}

/// The digit under a shifted one on a US keyboard, so Ctrl+Shift+1 is not read as Ctrl+!.
fn unshifted(c: char) -> char {
    match "!@#$%^&*(".find(c) {
        Some(at) => char::from(b"123456789"[at]),
        None => c,
    }
}

/// What the program in the terminal reads for this press. `cursor_keys` is its application cursor
/// mode and `multiline` what it takes as a new line inside a prompt.
pub fn bytes(event: &KeyEvent, cursor_keys: bool, multiline: &str) -> Option<Vec<u8>> {
    let mods = event.mods;
    let modified = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let letter = |last: char| {
        if modified > 1 {
            format!("\x1b[1;{modified}{last}")
        } else if cursor_keys {
            format!("\x1bO{last}")
        } else {
            format!("\x1b[{last}")
        }
    };
    let tilde = |number: u8| {
        if modified > 1 {
            format!("\x1b[{number};{modified}~")
        } else {
            format!("\x1b[{number}~")
        }
    };
    let alt = if mods.alt { "\x1b" } else { "" };
    let sent = match &event.key {
        Key::Text(text) if text == " " && mods.ctrl && !mods.alt => "\0".into(),
        // Ctrl and Alt together are AltGr, which already chose the character.
        Key::Text(text) if mods.ctrl => text.clone(),
        Key::Text(text) => format!("{alt}{text}"),
        Key::Command(c) => format!("{alt}{}", control(*c)?),
        Key::Enter if mods.shift || mods.ctrl || mods.alt => multiline.into(),
        Key::Enter => "\r".into(),
        Key::Backspace if mods.ctrl => "\x08".into(),
        Key::Backspace => format!("{alt}\x7f"),
        Key::Tab if mods.shift => "\x1b[Z".into(),
        Key::Tab => "\t".into(),
        Key::Escape => "\x1b".into(),
        Key::Up => letter('A'),
        Key::Down => letter('B'),
        Key::Right => letter('C'),
        Key::Left => letter('D'),
        Key::Home => letter('H'),
        Key::End => letter('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::Function(n @ 1..=4) => {
            let last = char::from(b'P' + n - 1);
            if modified > 1 {
                format!("\x1b[1;{modified}{last}")
            } else {
                format!("\x1bO{last}")
            }
        }
        Key::Function(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)]),
        _ => return None,
    };
    Some(sent.into_bytes())
}

/// The control character for Ctrl and a key, by xterm's table.
fn control(c: char) -> Option<char> {
    let code = match c {
        'a'..='z' | 'A'..='Z' | '[' | '\\' | ']' => u8::try_from(c).ok()? & 0x1f,
        '2' | '@' | ' ' => 0,
        '3' => 0x1b,
        '4' => 0x1c,
        '5' => 0x1d,
        '6' | '^' => 0x1e,
        '7' | '/' | '-' | '_' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    };
    Some(char::from(code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn press(key: Key, held: &str) -> KeyEvent {
        let has = |name| held.contains(name);
        let mods = Mods {
            shift: has("shift"),
            ctrl: has("ctrl"),
            cmd: has("ctrl"),
            alt: has("alt"),
            ..Mods::default()
        };
        KeyEvent { key, mods }
    }

    fn sent(key: Key, held: &str) -> String {
        let bytes = bytes(&press(key, held), false, "\n").expect("the key types something");
        String::from_utf8(bytes).expect("keys type UTF-8")
    }

    #[test]
    fn keys_type_what_a_terminal_program_expects() {
        assert_eq!(sent(Key::Text("é".into()), ""), "é");
        assert_eq!(sent(Key::Text("b".into()), "alt"), "\x1bb");
        assert_eq!(sent(Key::Text("@".into()), "ctrl alt"), "@");
        assert_eq!(sent(Key::Text(" ".into()), "ctrl"), "\0");
        assert_eq!(sent(Key::Command('c'), "ctrl"), "\x03");
        assert_eq!(sent(Key::Enter, ""), "\r");
        assert_eq!(sent(Key::Enter, "shift"), "\n");
        assert_eq!(sent(Key::Backspace, ""), "\x7f");
        assert_eq!(sent(Key::Tab, "shift"), "\x1b[Z");
        assert_eq!(sent(Key::Left, ""), "\x1b[D");
        assert_eq!(sent(Key::Left, "ctrl"), "\x1b[1;5D");
        assert_eq!(sent(Key::Delete, ""), "\x1b[3~");
        assert_eq!(sent(Key::Function(1), ""), "\x1bOP");
        assert_eq!(sent(Key::Function(5), "shift"), "\x1b[15;2~");
        let up = bytes(&press(Key::Up, ""), true, "\n");
        assert_eq!(up.as_deref(), Some(&b"\x1bOA"[..]));
    }

    #[test]
    fn chords_read_as_people_write_them() {
        let name = |key, held| chord(&press(key, held));
        assert_eq!(
            name(Key::Command('j'), "ctrl shift").as_deref(),
            Some("Ctrl+Shift+J")
        );
        assert_eq!(
            name(Key::Command('!'), "ctrl shift").as_deref(),
            Some("Ctrl+Shift+1")
        );
        assert_eq!(
            name(Key::Tab, "ctrl shift").as_deref(),
            Some("Ctrl+Shift+Tab")
        );
        assert_eq!(name(Key::Function(11), "").as_deref(), Some("F11"));
        assert_eq!(name(Key::Command('j'), "ctrl alt"), None);
        assert_eq!(name(Key::Text("j".into()), ""), None);
    }
}
