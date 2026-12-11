//! Terminal reattach snapshots (03 §8.3).

use crate::osc::MAX_TITLE_CHARS;

const LEAVE_ALTERNATE: &[u8] = b"\x1b[?1049l";
const ENTER_ALTERNATE: &[u8] = b"\x1b[?1049h";

/// An owned terminal image tied to one output offset. The session can continue processing
/// output while this value is rendered.
pub struct Snapshot {
    /// Absolute byte sequence immediately following the output reflected by this image.
    pub seq: u64,
    /// Last accepted, sanitized title.
    pub title: Option<String>,
    /// Viewport height at capture.
    pub rows: u16,
    /// Viewport width at capture.
    pub cols: u16,
    pub(crate) screen: vt100::Screen,
    pub(crate) replay_lines: u16,
    pub(crate) focus_events: bool,
    pub(crate) autowrap: bool,
    pub(crate) pending: Vec<u8>,
}

impl Snapshot {
    /// Renders a VT stream for a fresh terminal of the captured size.
    #[must_use]
    pub fn render(mut self) -> Vec<u8> {
        let mut output = b"\x1bc".to_vec();
        output.extend_from_slice(LEAVE_ALTERNATE);
        self.screen.set_scrollback(0);

        let modes = self.screen.input_mode_formatted();
        let cursor = self.screen.cursor_state_formatted();
        let attributes = self.screen.attributes_formatted();
        if self.screen.alternate_screen() {
            let alternate = self.screen.contents_formatted();
            // The pinned mirror exposes only its active grid. Move the owned image into a
            // scratch parser, then leave alternate to expose the primary and its saved cursor.
            let (rows, cols) = self.screen.size();
            let mut scratch = vt100::Parser::new(rows, cols, 0);
            *scratch.screen_mut() = self.screen;
            scratch.process(LEAVE_ALTERNATE);
            write_primary(scratch.screen_mut(), self.replay_lines, &mut output);
            output.extend_from_slice(ENTER_ALTERNATE);
            output.extend_from_slice(alternate.as_bytes());
        } else {
            write_primary(&mut self.screen, self.replay_lines, &mut output);
        }

        output.extend_from_slice(modes.as_bytes());
        if self.focus_events {
            output.extend_from_slice(b"\x1b[?1004h");
        }
        output.extend_from_slice(cursor.as_bytes());
        output.extend_from_slice(attributes.as_bytes());
        if !self.autowrap {
            output.extend_from_slice(b"\x1b[?7l");
        }
        if let Some(title) = self.title {
            output.extend_from_slice(b"\x1b]0;");
            // Title metadata is public. Preserve the encoder's guarantee even if a caller
            // changes it after capture.
            for ch in title
                .chars()
                .filter(|ch| !ch.is_control())
                .take(MAX_TITLE_CHARS)
            {
                let mut bytes = [0; 4];
                output.extend_from_slice(ch.encode_utf8(&mut bytes).as_bytes());
            }
            output.push(0x07);
        }
        output.extend_from_slice(&self.pending);
        output
    }
}

fn write_primary(screen: &mut vt100::Screen, replay_lines: u16, output: &mut Vec<u8>) {
    let (rows, cols) = screen.size();
    let count = screen.scrollback_len().min(usize::from(replay_lines));
    for offset in (1..=count).rev() {
        screen.set_scrollback(offset);
        // Render each history row as the first row of a viewport so its positioning is
        // relative to column zero, regardless of whether the original row wrapped.
        if let Some(row) = screen.rows_formatted(0, cols.get()).next() {
            output.extend_from_slice(row.as_bytes());
        }
        output.extend_from_slice(b"\x1b[0m\r\n");
    }
    if count != 0 {
        // Flush the history rows out of the fresh viewport before painting its live grid.
        for _ in 1..rows.get() {
            output.extend_from_slice(b"\r\n");
        }
    }
    screen.set_scrollback(0);
    output.extend_from_slice(screen.contents_formatted().as_bytes());
}
