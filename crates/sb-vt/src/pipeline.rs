//! Per-session output pipeline (`04 §8`, `§10`): raw ring → scanner → vt100 mirror, with the
//! query responder and OSC router running in stream order.

use std::num::NonZeroU16;

use crate::osc::{HostTitleFilter, OscEvent, route};
use crate::responder::{MirrorState, ModeSource, QueryKind, Theme, classify, reply};
use crate::ring::RawRing;
use crate::scan::{Scanner, Seq};
use crate::snapshot::Snapshot;

/// Default `terminal.scrollback_lines`.
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

/// Which console host produced the stream (`SC-H01`). It changes which queries reach the
/// daemon, not how a query that reaches it is answered; on the inbox host OSC replies are
/// counted as dropped because conhost drops OSC on its input side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    Inbox,
    OpenConsole,
}

/// `capabilities.osc7501` (`04 §8.2`, `SC-H03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Osc7501Status {
    NotSeen,
    QuerySeen,
    Active,
}

impl Osc7501Status {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotSeen => "not_seen",
            Self::QuerySeen => "query_seen",
            Self::Active => "active",
        }
    }
}

/// Pipeline configuration.
#[derive(Debug, Clone)]
pub struct PipelineConfig {
    pub rows: u16,
    pub cols: u16,
    pub scrollback_lines: usize,
    pub raw_ring_bytes: usize,
    pub host: HostKind,
    pub theme: Theme,
    pub title_filter: HostTitleFilter,
    /// Cell size in pixels (w, h) from the UI, for `CSI 14 t`.
    pub cell_px: Option<(u16, u16)>,
}

impl PipelineConfig {
    #[must_use]
    pub fn new(rows: u16, cols: u16, host: HostKind) -> Self {
        Self {
            rows,
            cols,
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            raw_ring_bytes: crate::ring::DEFAULT_RAW_RING_BYTES,
            host,
            theme: Theme::dark(),
            title_filter: HostTitleFilter::default(),
            cell_px: None,
        }
    }
}

/// Something the pipeline found in the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VtEvent {
    /// A query reached the daemon. `reply` (if any) MUST be written to the `ConPTY` input before
    /// any later output byte is processed.
    Query {
        kind: QueryKind,
        reply: Option<Vec<u8>>,
    },
    Osc(OscEvent),
    Bell,
}

/// An event with its stream position (one past the sequence's last byte) and arrival time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampedEvent {
    pub seq: u64,
    pub at_ms: i64,
    pub event: VtEvent,
}

/// Diagnostics counters (`queries.*`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counters {
    pub queries_seen: u64,
    pub replies_written: u64,
    /// OSC replies written on the inbox host (dropped by conhost before the agent).
    pub osc_reply_dropped: u64,
}

#[derive(Debug, Clone, Copy)]
struct OwnModes {
    autowrap: bool,
    focus_events: bool,
}

impl Default for OwnModes {
    fn default() -> Self {
        Self {
            autowrap: true,
            focus_events: false,
        }
    }
}

struct Modes<'a> {
    screen: &'a vt100::Screen,
    own: OwnModes,
}

fn pm(on: bool) -> u8 {
    if on { 1 } else { 2 }
}

impl ModeSource for Modes<'_> {
    fn dec_mode(&self, mode: u32) -> u8 {
        use vt100::{MouseProtocolEncoding as E, MouseProtocolMode as M};
        let s = self.screen;
        match mode {
            1 => pm(s.application_cursor()),
            7 => pm(self.own.autowrap),
            25 => pm(!s.hide_cursor()),
            47 | 1049 => pm(s.alternate_screen()),
            1000 => pm(s.mouse_protocol_mode() == M::PressRelease),
            1002 => pm(s.mouse_protocol_mode() == M::ButtonMotion),
            1003 => pm(s.mouse_protocol_mode() == M::AnyMotion),
            1004 => pm(self.own.focus_events),
            1006 => pm(s.mouse_protocol_encoding() == E::Sgr),
            2004 => pm(s.bracketed_paste()),
            _ => 0,
        }
    }
}

/// Length of an incomplete UTF-8 sequence at the end of `b` (0–3 bytes).
fn incomplete_utf8_tail(b: &[u8]) -> usize {
    let n = b.len();
    for back in 1..=n.min(3) {
        let c = b[n - back];
        if c & 0xc0 == 0x80 {
            continue;
        }
        let need = match c {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return 0,
        };
        return if need > back { back } else { 0 };
    }
    0
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap_or(NonZeroU16::MIN)
}

/// The per-session VT pipeline.
pub struct VtPipeline {
    ring: RawRing,
    parser: vt100::Parser,
    scanner: Scanner,
    host: HostKind,
    theme: Theme,
    title_filter: HostTitleFilter,
    title: Option<String>,
    cell_px: Option<(u16, u16)>,
    own: OwnModes,
    query_seen: bool,
    root_seen: bool,
    counters: Counters,
    /// Incomplete UTF-8 sequence at the end of the previous chunk, held back from the mirror.
    utf8_carry: Vec<u8>,
}

impl std::fmt::Debug for VtPipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VtPipeline")
            .field("host", &self.host)
            .field("end_seq", &self.ring.end_seq())
            .field("counters", &self.counters)
            .finish_non_exhaustive()
    }
}

impl VtPipeline {
    #[must_use]
    pub fn new(cfg: PipelineConfig) -> Self {
        Self {
            ring: RawRing::new(cfg.raw_ring_bytes),
            parser: vt100::Parser::new(nz(cfg.rows), nz(cfg.cols), cfg.scrollback_lines),
            scanner: Scanner::new(),
            host: cfg.host,
            theme: cfg.theme,
            title_filter: cfg.title_filter,
            title: None,
            cell_px: cfg.cell_px,
            own: OwnModes::default(),
            query_seen: false,
            root_seen: false,
            counters: Counters::default(),
            utf8_carry: Vec::new(),
        }
    }

    /// Processes one output chunk in stream order. Every byte goes to the ring and the mirror;
    /// the mirror is advanced up to each sequence before it is handled, so CPR and DECRQM see
    /// the state at the query's position.
    pub fn process(&mut self, chunk: &[u8], at_ms: i64) -> Vec<StampedEvent> {
        let base = self.ring.push(chunk);
        let seqs = self.scanner.feed(chunk);
        let mut events = Vec::new();
        let mut pos = 0;
        for (end, seq) in seqs {
            self.feed_mirror(&chunk[pos..end]);
            pos = end;
            let stamp = base + end as u64;
            if let Some(event) = self.handle(&seq) {
                events.push(StampedEvent {
                    seq: stamp,
                    at_ms,
                    event,
                });
            }
        }
        let tail = &chunk[pos..];
        if self.utf8_carry.is_empty() {
            let keep = tail.len() - incomplete_utf8_tail(tail);
            self.parser.process(&tail[..keep]);
            self.utf8_carry.extend_from_slice(&tail[keep..]);
        } else {
            let mut joined = std::mem::take(&mut self.utf8_carry);
            joined.extend_from_slice(tail);
            let keep = joined.len() - incomplete_utf8_tail(&joined);
            self.parser.process(&joined[..keep]);
            self.utf8_carry.extend_from_slice(&joined[keep..]);
        }
        events
    }

    /// Feeds the mirror, first completing a UTF-8 sequence held back from the previous chunk,
    /// so the mirror never sees a character split across `advance` calls (vte 0.15 handles a
    /// split C1 character such as U+0080 differently from an unsplit one).
    fn feed_mirror(&mut self, bytes: &[u8]) {
        if self.utf8_carry.is_empty() {
            self.parser.process(bytes);
        } else {
            let mut joined = std::mem::take(&mut self.utf8_carry);
            joined.extend_from_slice(bytes);
            self.parser.process(&joined);
        }
    }

    fn handle(&mut self, seq: &Seq) -> Option<VtEvent> {
        if let Some(kind) = classify(seq) {
            self.counters.queries_seen += 1;
            if kind == QueryKind::Osc7501 {
                self.query_seen = true;
            }
            let screen = self.parser.screen();
            let (rows, cols) = screen.size();
            let mirror = MirrorState {
                cursor: screen.cursor_position(),
                size: (rows.get(), cols.get()),
            };
            let modes = Modes {
                screen,
                own: self.own,
            };
            let r = reply(&kind, mirror, &modes, &self.theme, self.cell_px);
            if r.is_some() {
                self.counters.replies_written += 1;
                if kind.reply_is_osc() && self.host == HostKind::Inbox {
                    self.counters.osc_reply_dropped += 1;
                }
            }
            return Some(VtEvent::Query { kind, reply: r });
        }
        match seq {
            Seq::Csi(c) if c.prefix == Some(b'?') && matches!(c.final_byte, b'h' | b'l') => {
                let on = c.final_byte == b'h';
                for m in c.param_list().into_iter().flatten() {
                    match m {
                        7 => self.own.autowrap = on,
                        1004 => self.own.focus_events = on,
                        _ => {}
                    }
                }
                None
            }
            Seq::Esc {
                intermediates,
                final_byte: b'c',
            } if intermediates.is_empty() => {
                self.own = OwnModes::default();
                None
            }
            Seq::Osc(o) => {
                let ev = route(o, &self.title_filter)?;
                if let OscEvent::Title(title) = &ev {
                    self.title = Some(title.clone());
                }
                if let OscEvent::Osc7501(r) = &ev
                    && r.is_root()
                {
                    self.root_seen = true;
                }
                Some(VtEvent::Osc(ev))
            }
            Seq::Bel => Some(VtEvent::Bell),
            _ => None,
        }
    }

    /// `term.resize` → `set_size(rows, cols)` (`04 §11`).
    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.parser.set_size(nz(rows), nz(cols));
    }

    /// Captures the mirror, its metadata, and its output offset together. Rendering can take
    /// place after releasing the pipeline's owning lock.
    #[must_use]
    pub fn capture_snapshot(&self, replay_lines: u16) -> Snapshot {
        let screen = self.screen().clone();
        let (rows, cols) = screen.size();
        Snapshot {
            seq: self.ring.end_seq(),
            title: self.title.clone(),
            rows: rows.get(),
            cols: cols.get(),
            screen,
            replay_lines,
            focus_events: self.own.focus_events,
            autowrap: self.own.autowrap,
            pending: self
                .scanner
                .pending_prefix()
                .unwrap_or_else(|| self.utf8_carry.clone()),
        }
    }

    /// Last accepted title, with the pipeline's title filtering already applied.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Pushes a new theme (`config.set terminal.theme`).
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// UI cell metrics for `CSI 14 t`.
    pub fn set_cell_px(&mut self, cell_px: Option<(u16, u16)>) {
        self.cell_px = cell_px;
    }

    #[must_use]
    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    #[must_use]
    pub fn ring(&self) -> &RawRing {
        &self.ring
    }

    #[must_use]
    pub fn host(&self) -> HostKind {
        self.host
    }

    #[must_use]
    pub fn counters(&self) -> &Counters {
        &self.counters
    }

    /// `osc7501.querySeen` for this run.
    #[must_use]
    pub fn osc7501_query_seen(&self) -> bool {
        self.query_seen
    }

    /// `capabilities.osc7501`: `active` only after a valid root record.
    #[must_use]
    pub fn osc7501_status(&self) -> Osc7501Status {
        if self.root_seen {
            Osc7501Status::Active
        } else if self.query_seen {
            Osc7501Status::QuerySeen
        } else {
            Osc7501Status::NotSeen
        }
    }
}
