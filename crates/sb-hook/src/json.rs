//! A bounded JSON reader for the stand-alone relay.

use std::fmt::Write as _;

pub(crate) enum Json<'a> {
    Object(Vec<(String, Json<'a>)>),
    Array(Vec<Json<'a>>),
    Text(String),
    Atom(&'a str),
}

impl<'a> Json<'a> {
    pub(crate) fn parse(bytes: &'a [u8]) -> Option<Self> {
        let mut cursor = Cursor(std::str::from_utf8(bytes).ok()?);
        let value = cursor.value(0)?;
        cursor
            .0
            .trim_start_matches([' ', '\t', '\n', '\r'])
            .is_empty()
            .then_some(value)
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(fields) => fields
                .iter()
                .rev()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn number(&self) -> Option<f64> {
        match self {
            Self::Atom(value) => value
                .parse::<f64>()
                .ok()
                .filter(|number| number.is_finite()),
            _ => None,
        }
    }

    pub(crate) fn encode_without(&self, excluded: &[&str], out: &mut String) {
        match self {
            Self::Object(fields) => {
                out.push('{');
                for (index, (name, value)) in fields
                    .iter()
                    .filter(|(name, _)| !excluded.contains(&name.as_str()))
                    .enumerate()
                {
                    if index != 0 {
                        out.push(',');
                    }
                    quote(name, out);
                    out.push(':');
                    value.encode_without(excluded, out);
                }
                out.push('}');
            }
            Self::Array(values) => {
                out.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    value.encode_without(excluded, out);
                }
                out.push(']');
            }
            Self::Text(value) => quote(value, out),
            Self::Atom(value) => out.push_str(value),
        }
    }
}

pub(crate) fn quote(value: &str, out: &mut String) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\0'..='\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(ch));
            }
            _ => out.push(ch),
        }
    }
    out.push('"');
}

struct Cursor<'a>(&'a str);

impl<'a> Cursor<'a> {
    fn trim(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn take(&mut self, expected: char) -> bool {
        self.trim();
        if let Some(rest) = self.0.strip_prefix(expected) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: u8) -> Option<Json<'a>> {
        if depth >= 64 {
            return None;
        }
        self.trim();
        if self.take('{') {
            let mut fields = Vec::new();
            if !self.take('}') {
                loop {
                    if !self.take('"') {
                        return None;
                    }
                    let name = self.string()?;
                    if !self.take(':') {
                        return None;
                    }
                    fields.push((name, self.value(depth + 1)?));
                    if self.take('}') {
                        break;
                    }
                    if !self.take(',') {
                        return None;
                    }
                }
            }
            return Some(Json::Object(fields));
        }
        if self.take('[') {
            let mut values = Vec::new();
            if !self.take(']') {
                loop {
                    values.push(self.value(depth + 1)?);
                    if self.take(']') {
                        break;
                    }
                    if !self.take(',') {
                        return None;
                    }
                }
            }
            return Some(Json::Array(values));
        }
        if self.take('"') {
            return self.string().map(Json::Text);
        }
        for word in ["true", "false", "null"] {
            if let Some(rest) = self.0.strip_prefix(word) {
                self.0 = rest;
                return Some(Json::Atom(word));
            }
        }
        self.number().map(Json::Atom)
    }

    fn string(&mut self) -> Option<String> {
        let mut text = String::new();
        loop {
            let ch = self.0.chars().next()?;
            self.0 = &self.0[ch.len_utf8()..];
            match ch {
                '"' => return Some(text),
                '\\' => {
                    let escape = self.0.as_bytes().first().copied()?;
                    if !escape.is_ascii() {
                        return None;
                    }
                    self.0 = &self.0[1..];
                    text.push(match escape {
                        b'"' | b'\\' | b'/' => char::from(escape),
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode()?,
                        _ => return None,
                    });
                }
                '\0'..='\u{1f}' => return None,
                _ => text.push(ch),
            }
        }
    }

    fn hex(&mut self) -> Option<u16> {
        let digits = self.0.get(..4)?;
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        self.0 = &self.0[4..];
        u16::from_str_radix(digits, 16).ok()
    }

    fn unicode(&mut self) -> Option<char> {
        let first = self.hex()?;
        if (0xd800..=0xdbff).contains(&first) {
            self.0 = self.0.strip_prefix("\\u")?;
            char::decode_utf16([first, self.hex()?]).next()?.ok()
        } else {
            char::from_u32(u32::from(first))
        }
    }

    fn number(&mut self) -> Option<&'a str> {
        let original = self.0;
        self.0 = self.0.strip_prefix('-').unwrap_or(self.0);
        if let Some(rest) = self.0.strip_prefix('0') {
            self.0 = rest;
        } else {
            self.digits()?;
        }
        if let Some(rest) = self.0.strip_prefix('.') {
            self.0 = rest;
            self.digits()?;
        }
        if let Some(rest) = self.0.strip_prefix(['e', 'E']) {
            self.0 = rest.strip_prefix(['+', '-']).unwrap_or(rest);
            self.digits()?;
        }
        Some(&original[..original.len() - self.0.len()])
    }

    fn digits(&mut self) -> Option<()> {
        let rest = self.0.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if rest.len() == self.0.len() {
            return None;
        }
        self.0 = rest;
        Some(())
    }
}
