//! Streaming escape-sequence scanner (ECMA-48 subset) used to find queries and OSCs in stream
//! order, across chunk boundaries (`04 §8.1`, `§8.3`).
//!
//! - BEL and ST (`ESC \`) terminate OSC; any `ESC` ends an OSC string (as `vte` does).
//! - C1 (8-bit) controls are **not** sequences: the host prints their payload (`04 §8.3`), and
//!   `0x80..=0x9F` are also UTF-8 continuation bytes.
//! - CAN / SUB abort a sequence.

/// Longest CSI parameter/intermediate run kept; longer sequences are consumed and ignored.
pub const MAX_CSI_BYTES: usize = 128;
/// Longest OSC payload kept; longer payloads are consumed and reported with `overflow`.
pub const MAX_OSC_BYTES: usize = 64 * 1024;
/// Longest DCS/SOS/PM/APC payload kept.
pub const MAX_STRING_BYTES: usize = 4096;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// A control sequence parameter prefix (`< = > ?`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Csi {
    /// Private marker, if the first parameter byte is one of `< = > ?`.
    pub prefix: Option<u8>,
    /// Parameter bytes after the prefix (`0x30..=0x3F`).
    pub params: Vec<u8>,
    /// Intermediate bytes (`0x20..=0x2F`).
    pub intermediates: Vec<u8>,
    /// Final byte (`0x40..=0x7E`).
    pub final_byte: u8,
}

impl Csi {
    /// Parameters split on `;` (sub-parameters after `:` are ignored); empty → `None`.
    #[must_use]
    pub fn param_list(&self) -> Vec<Option<u32>> {
        if self.params.is_empty() {
            return Vec::new();
        }
        self.params
            .split(|b| *b == b';')
            .map(|p| {
                let main = p.split(|b| *b == b':').next().unwrap_or_default();
                if main.is_empty() {
                    None
                } else {
                    std::str::from_utf8(main).ok().and_then(|s| s.parse().ok())
                }
            })
            .collect()
    }

    /// True when the parameters are absent or exactly `0`.
    #[must_use]
    pub fn params_default_zero(&self) -> bool {
        self.params.is_empty() || self.params == b"0"
    }
}

/// OSC string terminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OscTerminator {
    Bel,
    St,
}

/// An operating system command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osc {
    /// Payload between `ESC ]` and the terminator (truncated at [`MAX_OSC_BYTES`]).
    pub payload: Vec<u8>,
    pub terminator: OscTerminator,
    /// The payload exceeded [`MAX_OSC_BYTES`].
    pub overflow: bool,
}

/// A recognised sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seq {
    Csi(Csi),
    Osc(Osc),
    /// `ESC <intermediates> <final>`.
    Esc {
        intermediates: Vec<u8>,
        final_byte: u8,
    },
    /// `ESC P … ST` (device control string), payload without the introducer.
    Dcs(Vec<u8>),
    /// `BEL` in the ground state.
    Bel,
}

#[derive(Debug, Clone, Default)]
enum State {
    #[default]
    Ground,
    Esc(Vec<u8>),
    Csi {
        buf: Vec<u8>,
        overflow: bool,
    },
    Osc {
        buf: Vec<u8>,
        overflow: bool,
    },
    /// DCS (`P`), SOS (`X`), PM (`^`), APC (`_`).
    Str {
        kind: u8,
        buf: Vec<u8>,
    },
}

/// Incremental scanner; keeps its state between [`Scanner::feed`] calls.
#[derive(Debug, Clone, Default)]
pub struct Scanner {
    state: State,
}

impl Scanner {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Recreates an unfinished sequence at an attach boundary. Completed sequences and
    /// embedded controls whose effects are already in the mirror are omitted.
    pub(crate) fn pending_prefix(&self) -> Option<Vec<u8>> {
        let (introducer, body) = match &self.state {
            State::Ground => return None,
            State::Esc(inter) => (&[ESC][..], inter),
            State::Csi { buf, .. } => (&[ESC, b'['][..], buf),
            State::Osc { buf, .. } => (&[ESC, b']'][..], buf),
            State::Str { kind, buf } => {
                let mut prefix = vec![ESC, *kind];
                prefix.extend(buf.iter().copied().filter(|b| *b >= 0x20 && *b != 0x7f));
                return Some(prefix);
            }
        };
        let mut prefix = Vec::with_capacity(introducer.len() + body.len());
        prefix.extend_from_slice(introducer);
        prefix.extend_from_slice(body);
        Some(prefix)
    }

    /// Scans `chunk`; returns each completed sequence with the chunk offset one past its last
    /// byte, in stream order.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<(usize, Seq)> {
        let mut out = Vec::new();
        let mut offset = 0;
        while offset < chunk.len() {
            if matches!(self.state, State::Ground) {
                let Some(next) = memchr::memchr2(ESC, BEL, &chunk[offset..]) else {
                    break;
                };
                offset += next;
            }
            if let Some(seq) = self.step(chunk[offset]) {
                out.push((offset + 1, seq));
            }
            offset += 1;
        }
        out
    }

    #[allow(clippy::too_many_lines)]
    fn step(&mut self, b: u8) -> Option<Seq> {
        match &mut self.state {
            State::Ground => {
                if b == ESC {
                    self.state = State::Esc(Vec::new());
                } else if b == BEL {
                    return Some(Seq::Bel);
                }
                None
            }
            State::Esc(inter) => match b {
                CAN | SUB => {
                    self.state = State::Ground;
                    None
                }
                ESC => {
                    self.state = State::Esc(Vec::new());
                    None
                }
                0x20..=0x2f => {
                    if inter.len() < 4 {
                        inter.push(b);
                    }
                    None
                }
                b'[' if inter.is_empty() => {
                    self.state = State::Csi {
                        buf: Vec::new(),
                        overflow: false,
                    };
                    None
                }
                b']' if inter.is_empty() => {
                    self.state = State::Osc {
                        buf: Vec::new(),
                        overflow: false,
                    };
                    None
                }
                b'P' | b'X' | b'^' | b'_' if inter.is_empty() => {
                    self.state = State::Str {
                        kind: b,
                        buf: Vec::new(),
                    };
                    None
                }
                0x30..=0x7e => {
                    let intermediates = std::mem::take(inter);
                    self.state = State::Ground;
                    Some(Seq::Esc {
                        intermediates,
                        final_byte: b,
                    })
                }
                // C0 controls execute inside an escape; DEL and high bytes are ignored.
                _ => None,
            },
            State::Csi { buf, overflow } => match b {
                CAN | SUB => {
                    self.state = State::Ground;
                    None
                }
                ESC => {
                    self.state = State::Esc(Vec::new());
                    None
                }
                0x20..=0x3f => {
                    if buf.len() < MAX_CSI_BYTES {
                        buf.push(b);
                    } else {
                        *overflow = true;
                    }
                    None
                }
                0x40..=0x7e => {
                    let buf = std::mem::take(buf);
                    let overflow = *overflow;
                    self.state = State::Ground;
                    if overflow {
                        return None;
                    }
                    parse_csi(&buf, b).map(Seq::Csi)
                }
                _ => None,
            },
            State::Osc { buf, overflow } => match b {
                BEL => {
                    let seq = Seq::Osc(Osc {
                        payload: std::mem::take(buf),
                        terminator: OscTerminator::Bel,
                        overflow: *overflow,
                    });
                    self.state = State::Ground;
                    Some(seq)
                }
                ESC => {
                    let seq = Seq::Osc(Osc {
                        payload: std::mem::take(buf),
                        terminator: OscTerminator::St,
                        overflow: *overflow,
                    });
                    self.state = State::Esc(Vec::new());
                    Some(seq)
                }
                CAN | SUB => {
                    self.state = State::Ground;
                    None
                }
                0x00..=0x1f => None,
                _ => {
                    if buf.len() < MAX_OSC_BYTES {
                        buf.push(b);
                    } else {
                        *overflow = true;
                    }
                    None
                }
            },
            State::Str { kind, buf } => match b {
                ESC => {
                    let seq = (*kind == b'P').then(|| Seq::Dcs(std::mem::take(buf)));
                    self.state = State::Esc(Vec::new());
                    seq
                }
                CAN | SUB => {
                    self.state = State::Ground;
                    None
                }
                _ => {
                    if buf.len() < MAX_STRING_BYTES {
                        buf.push(b);
                    }
                    None
                }
            },
        }
    }
}

fn parse_csi(buf: &[u8], final_byte: u8) -> Option<Csi> {
    let mut prefix = None;
    let mut rest = buf;
    if let Some(&first) = rest.first()
        && matches!(first, b'<' | b'=' | b'>' | b'?')
    {
        prefix = Some(first);
        rest = &rest[1..];
    }
    let split = rest
        .iter()
        .position(|b| (0x20..=0x2f).contains(b))
        .unwrap_or(rest.len());
    let (params, intermediates) = rest.split_at(split);
    // Parameter bytes after an intermediate make the sequence malformed.
    if intermediates.iter().any(|b| (0x30..=0x3f).contains(b)) {
        return None;
    }
    Some(Csi {
        prefix,
        params: params.to_vec(),
        intermediates: intermediates.to_vec(),
        final_byte,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(bytes: &[u8]) -> Vec<Seq> {
        Scanner::new()
            .feed(bytes)
            .into_iter()
            .map(|(_, s)| s)
            .collect()
    }

    #[test]
    fn scanner_finds_csi_osc_dcs_across_chunks() {
        let stream = b"a\x1b[?62;22c\x1b]7501;?\x1b\\x\x1b]0;t\x07\x1bP+q544e\x1b\\\x1b[6n\x07";
        let whole = all(stream);
        let mut sc = Scanner::new();
        let mut split = Vec::new();
        for b in stream {
            split.extend(sc.feed(std::slice::from_ref(b)).into_iter().map(|(_, s)| s));
        }
        assert_eq!(whole, split);
        assert!(
            matches!(&whole[0], Seq::Csi(c) if c.prefix == Some(b'?') && c.final_byte == b'c' && c.params == b"62;22")
        );
        assert!(
            matches!(&whole[1], Seq::Osc(o) if o.payload == b"7501;?" && o.terminator == OscTerminator::St)
        );
        assert!(matches!(
            &whole[2],
            Seq::Esc {
                final_byte: b'\\',
                ..
            }
        ));
        assert!(
            matches!(&whole[3], Seq::Osc(o) if o.payload == b"0;t" && o.terminator == OscTerminator::Bel)
        );
        assert!(matches!(&whole[4], Seq::Dcs(p) if p == b"+q544e"));
        assert!(
            matches!(&whole[6], Seq::Csi(c) if c.prefix.is_none() && c.params == b"6" && c.final_byte == b'n')
        );
        assert_eq!(whole[7], Seq::Bel);
    }

    #[test]
    fn c1_bytes_are_not_sequences_and_can_aborts() {
        assert!(all(b"\x9b6n\x9d0;x\x07").iter().all(|s| *s == Seq::Bel));
        assert_eq!(all(b"\x1b[6\x18n"), Vec::new());
        assert!(all(b"\x1b]0;abc\x1adef\x07").iter().all(|s| *s == Seq::Bel));
        let long = [b"\x1b[".as_slice(), &[b'1'; 300], b"n"].concat();
        assert_eq!(all(&long), Vec::new());
    }
}
