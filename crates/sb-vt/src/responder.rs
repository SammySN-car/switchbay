//! Terminal query responder (`04 §8.1`): classifies sequences that reached the daemon and builds
//! the reply. It answers **only** what appears in the stream; a host that answers a query itself
//! never forwards it, so there are never double replies.

use crate::scan::{Csi, Osc, Seq};

/// Exact OSC 7501 feature reply (`04 §8.1`, `05 §2.4`).
pub const OSC7501_REPLY: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
/// DA1 reply: VT220-class with ANSI colour.
pub const DA1_REPLY: &[u8] = b"\x1b[?62;22c";
/// DA2 reply.
pub const DA2_REPLY: &[u8] = b"\x1b[>0;10;1c";
/// DSR status reply.
pub const DSR_REPLY: &[u8] = b"\x1b[0n";

/// Fallback cell size in pixels when the UI has not reported metrics (`CSI 14 t`).
pub const DEFAULT_CELL_PX: (u16, u16) = (8, 17);

/// A 24-bit colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// X11 `rgb:RRRR/GGGG/BBBB` (each 8-bit channel scaled to 16 bits).
    #[must_use]
    pub fn x11(self) -> String {
        let s = |v: u8| u16::from(v) * 257;
        format!("rgb:{:04x}/{:04x}/{:04x}", s(self.0), s(self.1), s(self.2))
    }
}

/// Active terminal theme (`config.set terminal.theme`), for OSC 10/11/12/4.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// 256-colour palette.
    pub palette: Vec<Rgb>,
}

impl Theme {
    /// Default dark theme with the xterm 256-colour palette.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            foreground: Rgb(0xcc, 0xcc, 0xcc),
            background: Rgb(0x1e, 0x1e, 0x1e),
            cursor: Rgb(0xcc, 0xcc, 0xcc),
            palette: xterm_palette(),
        }
    }

    /// Default light theme.
    #[must_use]
    pub fn light() -> Self {
        Self {
            foreground: Rgb(0x1e, 0x1e, 0x1e),
            background: Rgb(0xff, 0xff, 0xff),
            cursor: Rgb(0x1e, 0x1e, 0x1e),
            palette: xterm_palette(),
        }
    }

    fn palette_colour(&self, n: usize) -> Option<Rgb> {
        self.palette.get(n).copied()
    }
}

fn xterm_palette() -> Vec<Rgb> {
    const BASE: [Rgb; 16] = [
        Rgb(0x00, 0x00, 0x00),
        Rgb(0xcd, 0x00, 0x00),
        Rgb(0x00, 0xcd, 0x00),
        Rgb(0xcd, 0xcd, 0x00),
        Rgb(0x00, 0x00, 0xee),
        Rgb(0xcd, 0x00, 0xcd),
        Rgb(0x00, 0xcd, 0xcd),
        Rgb(0xe5, 0xe5, 0xe5),
        Rgb(0x7f, 0x7f, 0x7f),
        Rgb(0xff, 0x00, 0x00),
        Rgb(0x00, 0xff, 0x00),
        Rgb(0xff, 0xff, 0x00),
        Rgb(0x5c, 0x5c, 0xff),
        Rgb(0xff, 0x00, 0xff),
        Rgb(0x00, 0xff, 0xff),
        Rgb(0xff, 0xff, 0xff),
    ];
    let mut p = BASE.to_vec();
    let level = |i: u8| if i == 0 { 0 } else { 55 + 40 * i };
    for r in 0..6 {
        for g in 0..6 {
            for b in 0..6 {
                p.push(Rgb(level(r), level(g), level(b)));
            }
        }
    }
    for i in 0..24_u8 {
        let v = 8 + 10 * i;
        p.push(Rgb(v, v, v));
    }
    p
}

/// What a sequence that reached the daemon asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryKind {
    /// `OSC 7501 ; ?`
    Osc7501,
    Da1,
    Da2,
    Da3,
    /// `CSI 5 n`
    Dsr,
    /// `CSI 6 n`
    Cpr,
    /// `CSI ? 6 n`
    DecXcpr,
    /// `OSC 10/11/12 ; ?`
    OscColor(u8),
    /// `OSC 4 ; n ; ?` (indices queried).
    OscPalette(Vec<u16>),
    /// `CSI ? Ps $ p`
    DecRqm(u32),
    /// `CSI > q`
    XtVersion,
    /// `CSI ? u`
    KittyKeyboard,
    /// `CSI 14 t`
    WindowPixels,
    /// `CSI 18 t`
    WindowChars,
    /// `OSC 52 ; … ; ?`
    Osc52Query,
    /// `DCS + q … ST`
    XtGetTcap,
}

impl QueryKind {
    /// Short stable name for goldens and diagnostics.
    #[must_use]
    pub fn name(&self) -> String {
        match self {
            Self::Osc7501 => "osc7501".into(),
            Self::Da1 => "da1".into(),
            Self::Da2 => "da2".into(),
            Self::Da3 => "da3".into(),
            Self::Dsr => "dsr".into(),
            Self::Cpr => "cpr".into(),
            Self::DecXcpr => "decxcpr".into(),
            Self::OscColor(n) => format!("osc{n}"),
            Self::OscPalette(_) => "osc4".into(),
            Self::DecRqm(m) => format!("decrqm{m}"),
            Self::XtVersion => "xtversion".into(),
            Self::KittyKeyboard => "kitty".into(),
            Self::WindowPixels => "14t".into(),
            Self::WindowChars => "18t".into(),
            Self::Osc52Query => "osc52".into(),
            Self::XtGetTcap => "xtgettcap".into(),
        }
    }

    /// True for replies sent as OSC (dropped by inbox conhost on the input side).
    #[must_use]
    pub fn reply_is_osc(&self) -> bool {
        matches!(
            self,
            Self::Osc7501 | Self::OscColor(_) | Self::OscPalette(_)
        )
    }
}

/// Classifies `seq` as a query, if it is one.
#[must_use]
pub fn classify(seq: &Seq) -> Option<QueryKind> {
    match seq {
        Seq::Csi(c) => classify_csi(c),
        Seq::Osc(o) => classify_osc(o),
        Seq::Dcs(p) => p.starts_with(b"+q").then_some(QueryKind::XtGetTcap),
        Seq::Esc { .. } | Seq::Bel => None,
    }
}

fn classify_csi(c: &Csi) -> Option<QueryKind> {
    let inter = c.intermediates.as_slice();
    match (c.prefix, inter, c.final_byte) {
        (None, [], b'c') if c.params_default_zero() => Some(QueryKind::Da1),
        (Some(b'>'), [], b'c') if c.params_default_zero() => Some(QueryKind::Da2),
        (Some(b'='), [], b'c') if c.params_default_zero() => Some(QueryKind::Da3),
        (None, [], b'n') if c.params == b"5" => Some(QueryKind::Dsr),
        (None, [], b'n') if c.params == b"6" => Some(QueryKind::Cpr),
        (Some(b'?'), [], b'n') if c.params == b"6" => Some(QueryKind::DecXcpr),
        (Some(b'?'), [b'$'], b'p') => match c.param_list().as_slice() {
            [Some(m)] => Some(QueryKind::DecRqm(*m)),
            _ => None,
        },
        (Some(b'>'), [], b'q') if c.params_default_zero() => Some(QueryKind::XtVersion),
        (Some(b'?'), [], b'u') if c.params.is_empty() => Some(QueryKind::KittyKeyboard),
        (None, [], b't') if c.params == b"14" => Some(QueryKind::WindowPixels),
        (None, [], b't') if c.params == b"18" => Some(QueryKind::WindowChars),
        _ => None,
    }
}

fn classify_osc(o: &Osc) -> Option<QueryKind> {
    let p = o.payload.as_slice();
    match p {
        b"7501;?" => Some(QueryKind::Osc7501),
        b"10;?" => Some(QueryKind::OscColor(10)),
        b"11;?" => Some(QueryKind::OscColor(11)),
        b"12;?" => Some(QueryKind::OscColor(12)),
        _ if p.starts_with(b"4;") => {
            let parts: Vec<&[u8]> = p[2..].split(|b| *b == b';').collect();
            if !parts.len().is_multiple_of(2) || parts.is_empty() {
                return None;
            }
            let mut idx = Vec::new();
            for pair in parts.chunks(2) {
                if pair[1] != b"?" {
                    return None;
                }
                idx.push(std::str::from_utf8(pair[0]).ok()?.parse().ok()?);
            }
            Some(QueryKind::OscPalette(idx))
        }
        _ if p.starts_with(b"52;") && p.ends_with(b";?") => Some(QueryKind::Osc52Query),
        _ => None,
    }
}

/// Mirror state the responder needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MirrorState {
    /// 0-based cursor (row, col).
    pub cursor: (u16, u16),
    /// Screen (rows, cols).
    pub size: (u16, u16),
}

/// DEC private mode lookup (`Pm`: 1 set, 2 reset, 0 not recognised).
pub trait ModeSource {
    fn dec_mode(&self, mode: u32) -> u8;
}

/// Builds the reply for `q`, or `None` when the table says "no reply".
#[must_use]
pub fn reply(
    q: &QueryKind,
    mirror: MirrorState,
    modes: &dyn ModeSource,
    theme: &Theme,
    cell_px: Option<(u16, u16)>,
) -> Option<Vec<u8>> {
    let (row, col) = (
        u32::from(mirror.cursor.0) + 1,
        u32::from(mirror.cursor.1) + 1,
    );
    match q {
        QueryKind::Osc7501 => Some(OSC7501_REPLY.to_vec()),
        QueryKind::Da1 => Some(DA1_REPLY.to_vec()),
        QueryKind::Da2 => Some(DA2_REPLY.to_vec()),
        QueryKind::Dsr => Some(DSR_REPLY.to_vec()),
        QueryKind::Cpr => Some(format!("\x1b[{row};{col}R").into_bytes()),
        QueryKind::DecXcpr => Some(format!("\x1b[?{row};{col}R").into_bytes()),
        QueryKind::OscColor(n) => {
            let c = match n {
                10 => theme.foreground,
                11 => theme.background,
                _ => theme.cursor,
            };
            Some(format!("\x1b]{n};{}\x1b\\", c.x11()).into_bytes())
        }
        QueryKind::OscPalette(idx) => {
            let mut out = Vec::new();
            for &n in idx {
                if let Some(c) = theme.palette_colour(usize::from(n)) {
                    out.extend_from_slice(format!("\x1b]4;{n};{}\x1b\\", c.x11()).as_bytes());
                }
            }
            (!out.is_empty()).then_some(out)
        }
        QueryKind::DecRqm(m) => Some(format!("\x1b[?{m};{}$y", modes.dec_mode(*m)).into_bytes()),
        QueryKind::WindowPixels => {
            let (w, h) = cell_px.unwrap_or(DEFAULT_CELL_PX);
            let (rows, cols) = mirror.size;
            Some(
                format!(
                    "\x1b[4;{};{}t",
                    u32::from(rows) * u32::from(h),
                    u32::from(cols) * u32::from(w)
                )
                .into_bytes(),
            )
        }
        QueryKind::WindowChars => {
            Some(format!("\x1b[8;{};{}t", mirror.size.0, mirror.size.1).into_bytes())
        }
        QueryKind::Da3
        | QueryKind::XtVersion
        | QueryKind::KittyKeyboard
        | QueryKind::Osc52Query
        | QueryKind::XtGetTcap => None,
    }
}
