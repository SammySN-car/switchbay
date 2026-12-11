//! Gemini dynamic window titles (05 §4.4.1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Title<'a> {
    Cleared,
    Permission,
    Ready,
    Working(&'a str),
    Static,
    Unknown,
}

#[must_use]
pub fn parse(raw: &str) -> Title<'_> {
    let title = raw.trim_end();
    if title.is_empty() {
        Title::Cleared
    } else if title.chars().any(char::is_control) {
        Title::Unknown
    } else if title.starts_with("✋  Action Required") {
        Title::Permission
    } else if title.starts_with("◇  Ready") {
        Title::Ready
    } else if let Some(detail) = title.strip_prefix("✦  ") {
        Title::Working(without_context(detail))
    } else if title.starts_with("⏲  Working") {
        Title::Working("shell running silently")
    } else if title.starts_with("Gemini CLI (") {
        Title::Static
    } else {
        Title::Unknown
    }
}

fn without_context(text: &str) -> &str {
    if !text.ends_with(')') {
        return text;
    }
    let mut depth = 0_usize;
    for (index, ch) in text.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' if depth == 1 => {
                return text[..index].strip_suffix(' ').unwrap_or(text);
            }
            '(' => depth = depth.saturating_sub(1),
            _ => (),
        }
    }
    text
}
