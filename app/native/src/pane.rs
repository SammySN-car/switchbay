//! One session's terminal as the window holds it: the screen, the stream that feeds it, and what
//! the person selected, searched for and scrolled to.

use std::cell::RefCell;
use std::num::NonZeroU16;

use rune::Phase;
use sb_vt::vt100::{self, MouseProtocolEncoding, MouseProtocolMode};

use crate::daemon::Stream;
use crate::term::Drawn;

/// Packet tags of the daemon's binary terminal frames (docs/03 §2).
const OUTPUT: u8 = 0x10;
const SNAPSHOT: u8 = 0x13;
/// A thumbnail is the last lines of a terminal of unknown width, as plain text.
const THUMBNAIL: (u16, u16) = (240, 8);
const MAX_HITS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Live,
    Thumbnail,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Feed {
    /// No stream and none asked for.
    #[default]
    Off,
    Asked,
    Open(Stream),
    /// The stream ended or was refused, with the reason when there is one to tell.
    Over(Option<String>),
}

/// A place in the whole history: a line counted from the oldest kept, and a cell boundary.
pub type Place = (usize, u16);

#[derive(Default)]
pub struct Find {
    pub query: String,
    pub hits: Vec<(usize, u16, u16)>,
    pub at: usize,
}

pub struct Pane {
    parser: vt100::Parser,
    pub mode: Mode,
    pub feed: Feed,
    /// Which attach this pane listens to. Frames of an earlier one are dropped.
    pub token: u64,
    /// The run the stream was opened for, so a resumed session is attached again.
    pub run: Option<String>,
    /// Columns and rows the pane has room for, and those the program was last told.
    pub room: (u16, u16),
    pub size: (u16, u16),
    history: usize,
    snapshot: Option<u64>,
    owed: Option<u64>,
    selection: Option<(Place, Place)>,
    pub find: Option<Find>,
    wheel: f32,
    /// The cell the mouse was last reported in.
    pointer: Option<(u16, u16)>,
    pub drawn: RefCell<Drawn>,
}

fn parser(size: (u16, u16), history: usize) -> vt100::Parser {
    let cells = |n: u16| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
    vt100::Parser::new(cells(size.1), cells(size.0), history)
}

impl Pane {
    pub fn new(mode: Mode, size: (u16, u16), history: usize) -> Pane {
        Pane {
            parser: parser(size, history),
            mode,
            feed: Feed::Off,
            token: 0,
            run: None,
            room: size,
            size,
            history,
            snapshot: None,
            owed: None,
            selection: None,
            find: None,
            wheel: 0.0,
            pointer: None,
            drawn: RefCell::default(),
        }
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    pub fn stream(&self) -> Option<Stream> {
        match self.feed {
            Feed::Open(stream) => Some(stream),
            _ => None,
        }
    }

    /// Listens to a new attach. What is on screen stays until its snapshot arrives.
    pub fn ask(&mut self, mode: Mode, token: u64, run: Option<String>) {
        self.mode = mode;
        self.token = token;
        self.run = run;
        self.size = self.room;
        self.feed = Feed::Asked;
        self.snapshot = None;
        self.owed = None;
    }

    /// Stops listening. Returns the stream that was open.
    pub fn close(&mut self) -> Option<Stream> {
        let stream = self.stream();
        self.feed = Feed::Off;
        self.token = 0;
        stream
    }

    /// Opens the stream and returns what to acknowledge for output that got here before it.
    pub fn open(&mut self, stream: Stream) -> Option<u64> {
        self.feed = Feed::Open(stream);
        self.owed.take()
    }

    /// Takes in one packet, `[tag, seq u64 LE, bytes]`, and returns what to acknowledge.
    pub fn take(&mut self, packet: &[u8]) -> Option<u64> {
        let (&tag, rest) = packet.split_first()?;
        let (seq, bytes) = rest.split_first_chunk::<8>()?;
        let seq = u64::from_le_bytes(*seq);
        match tag {
            SNAPSHOT if self.mode == Mode::Thumbnail => {
                self.parser = parser(THUMBNAIL, 0);
                self.selection = None;
                let lines: Vec<_> = bytes.split(|b| *b == b'\n').collect();
                self.parser.process(&lines.join(&b"\r\n"[..]));
                None
            }
            SNAPSHOT => {
                // The chunks of one snapshot share its number.
                if self.snapshot != Some(seq) {
                    self.parser = parser(self.size, self.history);
                    self.selection = None;
                }
                self.snapshot = Some(seq);
                self.parser.process(bytes);
                None
            }
            OUTPUT => {
                self.snapshot = None;
                self.parser.process(bytes);
                // Lines are counted from the oldest kept, so they move once old ones are dropped.
                let screen = self.parser.screen();
                if screen.scrollback_len() >= screen.scrollback_capacity() {
                    self.selection = None;
                }
                let acked = seq + bytes.len() as u64;
                if self.stream().is_none() {
                    self.owed = Some(acked);
                    return None;
                }
                Some(acked)
            }
            _ => None,
        }
    }

    pub fn resized(&mut self, cols: u16, rows: u16) {
        if let (Some(cols), Some(rows)) = (NonZeroU16::new(cols), NonZeroU16::new(rows)) {
            self.size = (cols.get(), rows.get());
            self.parser.set_size(rows, cols);
            self.selection = None;
        }
    }

    // Scrolling

    pub fn scrolled(&self) -> bool {
        self.screen().scrollback() > 0
    }

    pub fn scroll(&mut self, lines: i32) {
        let by = usize::try_from(lines.unsigned_abs()).unwrap_or(usize::MAX);
        let at = self.screen().scrollback();
        let to = if lines > 0 {
            at.saturating_add(by)
        } else {
            at.saturating_sub(by)
        };
        self.parser.screen_mut().set_scrollback(to);
    }

    pub fn show_latest(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    /// Turns the wheel by points. Returns what to send when the program scrolls for itself.
    pub fn wheel(&mut self, dy: f32, cell_h: f32, (col, row): (u16, u16)) -> Vec<u8> {
        // Turning back starts afresh, not from what was left of the other way.
        if self.wheel * dy < 0.0 {
            self.wheel = 0.0;
        }
        self.wheel += dy;
        #[allow(clippy::cast_possible_truncation)]
        let lines = (self.wheel / cell_h).trunc() as i32;
        if lines == 0 {
            return Vec::new();
        }
        #[allow(clippy::cast_precision_loss)]
        let turned = lines as f32 * cell_h;
        self.wheel -= turned;
        let screen = self.screen();
        if screen.mouse_protocol_mode() != MouseProtocolMode::None {
            return self.mouse(if lines > 0 { 64 } else { 65 }, true, col, row);
        }
        if screen.alternate_screen() {
            let cursor_keys = screen.application_cursor();
            let arrow: &[u8] = match (lines > 0, cursor_keys) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            return arrow.repeat(lines.unsigned_abs() as usize);
        }
        self.scroll(lines);
        Vec::new()
    }

    /// Whether the program asked for mouse presses, and for movement while one is held.
    pub fn wants_mouse(&self) -> (bool, bool) {
        match self.screen().mouse_protocol_mode() {
            MouseProtocolMode::None => (false, false),
            MouseProtocolMode::Press | MouseProtocolMode::PressRelease => (true, false),
            MouseProtocolMode::ButtonMotion | MouseProtocolMode::AnyMotion => (true, true),
        }
    }

    /// A mouse report in the encoding the program chose.
    pub fn mouse(&self, button: u8, pressed: bool, col: u16, row: u16) -> Vec<u8> {
        let (col, row) = (col + 1, row + 1);
        if self.screen().mouse_protocol_encoding() == MouseProtocolEncoding::Sgr {
            let last = if pressed { 'M' } else { 'm' };
            return format!("\x1b[<{button};{col};{row}{last}").into_bytes();
        }
        // The older encodings have no name for which button was let go, nor for far cells.
        let button = if pressed { button } else { 3 };
        let coordinate = |n: u16| u8::try_from(n + 32).unwrap_or(u8::MAX);
        vec![
            0x1b,
            b'[',
            b'M',
            button + 32,
            coordinate(col),
            coordinate(row),
        ]
    }

    /// The mouse report for a press, for movement while it is held, and for letting go. `None` when
    /// the program did not ask for it.
    pub fn report(&mut self, phase: Phase, (col, row): (u16, u16)) -> Option<Vec<u8>> {
        let (presses, movement) = self.wants_mouse();
        let (rows, cols) = self.screen().size();
        let at = (col.min(cols.get() - 1), row.min(rows.get() - 1));
        let moved = self.pointer.replace(at) != Some(at);
        let button = match phase {
            Phase::Down | Phase::Up if presses => 0,
            Phase::Move if movement && moved => 32,
            _ => return None,
        };
        Some(self.mouse(button, phase != Phase::Up, at.0, at.1))
    }

    // Selecting

    /// The line of history that a row on screen shows.
    fn line_at(&self, row: u16) -> usize {
        let screen = self.screen();
        screen.scrollback_len() - screen.scrollback() + usize::from(row)
    }

    pub fn select(&mut self, from: (u16, u16)) {
        let from = (self.line_at(from.1), from.0);
        self.selection = Some((from, from));
    }

    pub fn select_to(&mut self, to: (u16, u16)) {
        let to = (self.line_at(to.1), to.0);
        if let Some((_, end)) = &mut self.selection {
            *end = to;
        }
    }

    /// Selects the word under a cell.
    pub fn select_word(&mut self, col: u16, row: u16) {
        let blank = |col: u16| {
            self.screen()
                .cell(row, col)
                .is_none_or(|c| !c.is_wide_continuation() && c.contents().trim().is_empty())
        };
        if blank(col) {
            self.selection = None;
            return;
        }
        let start = (0..=col).rev().take_while(|c| !blank(*c)).last();
        let end = (col..self.screen().size().1.get())
            .take_while(|c| !blank(*c))
            .last();
        let line = self.line_at(row);
        self.selection = start
            .zip(end)
            .map(|(start, end)| ((line, start), (line, end + 1)));
    }

    pub fn select_line(&mut self, row: u16) {
        let line = self.line_at(row);
        self.selection = Some(((line, 0), (line, self.screen().size().1.get())));
    }

    pub fn unselect(&mut self) {
        self.selection = None;
    }

    /// The web address under a cell, for opening it.
    // shortcut: an address that wraps to the next line opens cut off, join wrapped rows if it matters.
    pub fn link_at(&self, col: u16, row: u16) -> Option<String> {
        let (text, columns) = row_text(self.screen(), row);
        let at = columns.iter().position(|c| *c == col)?;
        let ends = |c: char| c.is_whitespace() || c.is_control() || "\"'<>|`".contains(c);
        let start = text[..at].rfind(ends).map_or(0, |n| {
            n + text[n..].chars().next().map_or(1, char::len_utf8)
        });
        let end = text[at..].find(ends).map_or(text.len(), |n| at + n);
        let word = text.get(start..end)?;
        let from = word.find("https://").or_else(|| word.find("http://"))?;
        let link = word[from..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
        (start + from <= at && at < start + from + link.len()).then(|| link.to_owned())
    }

    fn selected(&self) -> Option<(Place, Place)> {
        let (a, b) = self.selection?;
        (a != b).then(|| (a.min(b), a.max(b)))
    }

    /// The cells of a row that are selected.
    pub fn selected_in(&self, row: u16) -> Option<(u16, u16)> {
        let (start, end) = self.selected()?;
        let line = self.line_at(row);
        if line < start.0 || line > end.0 {
            return None;
        }
        let from = if line == start.0 { start.1 } else { 0 };
        let to = if line == end.0 {
            end.1
        } else {
            self.screen().size().1.get()
        };
        (from < to).then_some((from, to))
    }

    pub fn selected_text(&mut self) -> Option<String> {
        let (start, end) = self.selected()?;
        let at = self.screen().scrollback();
        let cols = self.screen().size().1.get();
        let mut text = String::new();
        for line in start.0..=end.0 {
            let row = self.show(line);
            let from = if line == start.0 { start.1 } else { 0 };
            let to = if line == end.0 { end.1 } else { cols };
            let screen = self.screen();
            let mut part = String::new();
            for cell in (from..to).filter_map(|col| screen.cell(row, col)) {
                if cell.is_wide_continuation() {
                    continue;
                }
                part.push_str(if cell.contents().is_empty() {
                    " "
                } else {
                    cell.contents()
                });
            }
            // A line the program wrapped is one line to a person, so it is copied as one.
            if line < end.0 && screen.row_wrapped(row) {
                text.push_str(&part);
            } else {
                text.push_str(part.trim_end());
                if line < end.0 {
                    text.push('\n');
                }
            }
        }
        self.parser.screen_mut().set_scrollback(at);
        Some(text)
    }

    /// Scrolls so a line of history is on screen, and returns its row.
    fn show(&mut self, line: usize) -> u16 {
        let kept = self.screen().scrollback_len();
        self.parser
            .screen_mut()
            .set_scrollback(kept.saturating_sub(line));
        u16::try_from(line.saturating_sub(kept)).unwrap_or(u16::MAX)
    }

    // Finding

    /// Looks for the query through the whole history and shows the latest match.
    // shortcut: a match across a wrapped line is missed, join wrapped rows if people miss it.
    pub fn search(&mut self) {
        let Some(query) = self.find.as_ref().map(|f| f.query.to_lowercase()) else {
            return;
        };
        let at = self.screen().scrollback();
        let rows = self.screen().size().0;
        let lines = self.screen().scrollback_len() + usize::from(rows.get());
        let mut hits = Vec::new();
        if !query.is_empty() {
            for line in 0..lines {
                let row = self.show(line);
                hits.extend(
                    matches(self.screen(), row, &query)
                        .into_iter()
                        .map(|(from, to)| (line, from, to)),
                );
            }
        }
        // The latest matches are the ones a person looks for.
        hits.drain(..hits.len().saturating_sub(MAX_HITS));
        self.parser.screen_mut().set_scrollback(at);
        let last = hits.len().saturating_sub(1);
        if let Some(find) = &mut self.find {
            find.hits = hits;
            find.at = last;
        }
        self.show_hit();
    }

    /// Moves between matches, round the ends.
    pub fn next_hit(&mut self, forward: bool) {
        if let Some(find) = self.find.as_mut().filter(|f| !f.hits.is_empty()) {
            let count = find.hits.len();
            find.at = (find.at + if forward { 1 } else { count - 1 }) % count;
        }
        self.show_hit();
    }

    fn show_hit(&mut self) {
        let hit = self.find.as_ref().and_then(|f| f.hits.get(f.at)).copied();
        let Some((line, ..)) = hit else { return };
        let rows = usize::from(self.screen().size().0.get());
        let first = self.line_at(0);
        if !(first..first + rows).contains(&line) {
            self.show(line.saturating_sub(rows / 2));
        }
    }

    /// The matches on a row, and whether each is the one being looked at.
    pub fn hits_in(&self, row: u16) -> impl Iterator<Item = (u16, u16, bool)> + '_ {
        let line = self.line_at(row);
        let find = self.find.iter();
        find.flat_map(move |f| {
            f.hits
                .iter()
                .enumerate()
                .filter(move |(_, hit)| hit.0 == line)
                .map(|(n, hit)| (hit.1, hit.2, n == f.at))
        })
    }

    /// What pasting sends: line ends as Enter, and marked as a paste when the program asked for
    /// that. An escape in the text could end the mark early and type the rest as commands.
    pub fn pasted(&self, text: &str) -> Vec<u8> {
        let text = text
            .replace("\r\n", "\r")
            .replace('\n', "\r")
            .replace('\x1b', "");
        if self.screen().bracketed_paste() {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.into_bytes()
        }
    }
}

/// A row as text, and the column behind every byte of it.
fn row_text(screen: &vt100::Screen, row: u16) -> (String, Vec<u16>) {
    let mut text = String::new();
    let mut columns = Vec::new();
    for col in 0..screen.size().1.get() {
        let Some(cell) = screen.cell(row, col).filter(|c| !c.is_wide_continuation()) else {
            continue;
        };
        let contents = cell.contents();
        text.push_str(if contents.is_empty() { " " } else { contents });
        columns.resize(text.len(), col);
    }
    (text, columns)
}

/// Where `query`, already in lower case, stands in a row, in columns.
fn matches(screen: &vt100::Screen, row: u16, query: &str) -> Vec<(u16, u16)> {
    let (text, columns) = row_text(screen, row);
    // Lower case can be longer than the original, so each byte keeps the column it came from.
    let mut lower = String::new();
    let mut lowered = Vec::new();
    for (at, c) in text.char_indices() {
        lower.extend(c.to_lowercase());
        lowered.resize(lower.len(), columns[at]);
    }
    lower
        .match_indices(query)
        .map(|(at, found)| {
            let last = lowered[at + found.len() - 1];
            let wide = screen.cell(row, last).is_some_and(vt100::Cell::is_wide);
            (lowered[at], last + if wide { 2 } else { 1 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(tag: u8, seq: u64, text: &str) -> Vec<u8> {
        let mut packet = vec![tag];
        packet.extend(seq.to_le_bytes());
        packet.extend(text.as_bytes());
        packet
    }

    fn live(cols: u16, rows: u16) -> Pane {
        let mut pane = Pane::new(Mode::Live, (cols, rows), 100);
        pane.open(Stream {
            id: 1,
            generation: 1,
        });
        pane
    }

    fn contents(pane: &Pane) -> String {
        pane.screen().contents()
    }

    #[test]
    fn a_new_snapshot_replaces_the_screen_and_its_chunks_add_up() {
        let mut pane = live(20, 3);
        pane.take(&packet(SNAPSHOT, 5, "one "));
        assert_eq!(pane.take(&packet(SNAPSHOT, 5, "two")), None);
        assert_eq!(contents(&pane), "one two");
        assert_eq!(pane.take(&packet(OUTPUT, 5, "!")), Some(6));
        pane.take(&packet(SNAPSHOT, 9, "three"));
        assert_eq!(contents(&pane), "three");
        assert_eq!(pane.take(&[OUTPUT, 1, 2]), None, "a cut packet is ignored");
    }

    #[test]
    fn output_before_the_attach_answer_is_acknowledged_after_it() {
        let mut pane = Pane::new(Mode::Live, (20, 3), 0);
        pane.ask(Mode::Live, 1, None);
        assert_eq!(pane.take(&packet(OUTPUT, 0, "early")), None);
        let stream = Stream {
            id: 1,
            generation: 1,
        };
        assert_eq!(pane.open(stream), Some(5));
        assert_eq!(pane.open(stream), None);
    }

    #[test]
    fn a_selection_spans_history_and_joins_wrapped_lines() {
        let mut pane = live(5, 2);
        pane.take(&packet(OUTPUT, 0, "first\r\nabcdefg\r\nlast"));
        pane.scroll(9);
        pane.select((1, 0));
        pane.show_latest();
        pane.select_to((2, 1));
        assert_eq!(pane.selected_text().as_deref(), Some("irst\nabcdefg\nla"));
        assert!(!pane.scrolled(), "copying leaves the view where it was");
        pane.select_word(1, 0);
        assert_eq!(pane.selected_text().as_deref(), Some("fg"));
    }

    #[test]
    fn search_finds_every_match_and_shows_the_one_it_is_at() {
        let mut pane = live(10, 2);
        pane.take(&packet(OUTPUT, 0, "Err 1\r\nok\r\n日 err 2\r\nok\r\nok"));
        pane.find = Some(Find {
            query: "ERR".into(),
            ..Find::default()
        });
        pane.search();
        let hits = pane.find.as_ref().map(|f| f.hits.clone());
        assert_eq!(hits, Some(vec![(0, 0, 3), (2, 3, 6)]));
        assert_eq!(pane.hits_in(0).chain(pane.hits_in(1)).count(), 1);
        pane.next_hit(true);
        assert_eq!(pane.hits_in(0).next(), Some((0, 3, true)));
    }

    #[test]
    fn a_link_ends_where_the_sentence_goes_on() {
        let mut pane = live(40, 1);
        pane.take(&packet(OUTPUT, 0, "日 see (https://a.dev/x?y=1). Done"));
        assert_eq!(pane.link_at(10, 0).as_deref(), Some("https://a.dev/x?y=1"));
        assert_eq!(pane.link_at(4, 0), None);
        assert_eq!(pane.link_at(39, 0), None);
    }

    #[test]
    fn a_paste_cannot_end_its_own_mark() {
        let mut pane = live(10, 2);
        assert_eq!(pane.pasted("a\r\nb\nc"), b"a\rb\rc");
        pane.take(&packet(OUTPUT, 0, "\x1b[?2004h"));
        assert_eq!(pane.pasted("a\x1b[201~rm"), b"\x1b[200~a[201~rm\x1b[201~");
    }

    #[test]
    fn the_wheel_scrolls_history_unless_the_program_does() {
        let mut pane = live(10, 2);
        pane.take(&packet(OUTPUT, 0, "1\r\n2\r\n3\r\n4"));
        assert_eq!(pane.wheel(10.0, 18.0, (0, 0)), b"");
        assert!(!pane.scrolled(), "half a line is not a line yet");
        pane.wheel(10.0, 18.0, (0, 0));
        assert!(pane.scrolled());
        pane.take(&packet(OUTPUT, 0, "\x1b[?1000h\x1b[?1006h"));
        assert_eq!(pane.wheel(18.0, 18.0, (2, 1)), b"\x1b[<64;3;2M");
        let press = pane.report(Phase::Down, (30, 1));
        assert_eq!(press.as_deref(), Some(&b"\x1b[<0;10;2M"[..]));
        assert_eq!(pane.report(Phase::Move, (0, 0)), None, "only presses");
        pane.take(&packet(OUTPUT, 0, "\x1b[?1000l\x1b[?1049h"));
        assert_eq!(pane.wheel(-36.0, 18.0, (0, 0)), b"\x1b[B\x1b[B");
    }
}
