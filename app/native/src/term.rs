//! Turns a terminal screen into rows Rune can draw.

use std::rc::Rc;

use rune::{Color, El, GridRow, Span, TextStyle, grid};
use sb_vt::vt100;

use crate::theme::{MONO, Theme};

/// One mono cell, on whole device pixels so columns stay sharp and never drift.
#[derive(Clone, Copy)]
pub struct Metrics {
    style: TextStyle,
    cell_w: f32,
    cell_h: f32,
}

impl Metrics {
    pub fn new(scale: f32) -> Metrics {
        let advance = rune::text::advance("0", MONO);
        let cell_w = (advance * scale).round() / scale;
        Metrics {
            style: MONO.tracking(cell_w - advance),
            cell_w,
            cell_h: MONO.line_px(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pen {
    ink: Color,
    bold: bool,
    italic: bool,
    underline: bool,
}

/// A screen row before it is shaped: runs of plain text, characters pinned to a column, and
/// background runs. Columns and widths count cells; `spans` count bytes of `text`.
#[derive(Default)]
struct Line {
    text: String,
    spans: Vec<(usize, usize, Pen)>,
    pinned: Vec<(u16, u16, String, Pen)>,
    fills: Vec<(u16, u16, Color)>,
}

fn color(theme: &Theme, color: vt100::Color, default: Color) -> Color {
    match color {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color::srgb_u8(r, g, b),
        vt100::Color::Idx(n @ 0..16) => theme.ansi[usize::from(n)],
        vt100::Color::Idx(n @ 16..232) => {
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            let n = n - 16;
            Color::srgb_u8(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        vt100::Color::Idx(n) => {
            let gray = 8 + (n - 232) * 10;
            Color::srgb_u8(gray, gray, gray)
        }
    }
}

fn line(screen: &vt100::Screen, row: u16, theme: &Theme) -> Line {
    let mut line = Line::default();
    let cols = screen.size().1.get();
    let mut col = 0;
    while let Some(cell) = (col < cols).then(|| screen.cell(row, col)).flatten() {
        let width = if cell.is_wide() { 2 } else { 1 };
        let mut ink = color(theme, cell.fgcolor(), theme.text);
        let mut ground = color(theme, cell.bgcolor(), theme.surface);
        let mut filled = cell.bgcolor() != vt100::Color::Default;
        if cell.inverse() {
            std::mem::swap(&mut ink, &mut ground);
            filled = true;
        }
        if cell.dim() {
            ink = ink.mix(ground, 0.3);
        }
        let pen = Pen {
            ink,
            bold: cell.bold(),
            italic: cell.italic(),
            underline: cell.underline(),
        };
        if filled {
            match line.fills.last_mut() {
                Some((_, end, last)) if *end == col && *last == ground => *end += width,
                _ => line.fills.push((col, col + width, ground)),
            }
        }
        let start = line.text.len();
        let contents = cell.contents();
        // Fallback fonts have their own widths, so anything they may draw is pinned in place.
        if contents.is_empty() || contents.is_ascii() && width == 1 {
            line.text
                .push_str(if contents.is_empty() { " " } else { contents });
        } else {
            line.pinned.push((col, width, contents.into(), pen));
            line.text.extend((0..width).map(|_| ' '));
        }
        let end = line.text.len();
        match line.spans.last_mut() {
            Some((_, last_end, last)) if *last == pen => *last_end = end,
            _ => line.spans.push((start, end, pen)),
        }
        col += width;
    }
    line
}

fn styled(start: usize, end: usize, pen: Pen) -> Span {
    let mut span = Span::new(start, end).color(pen.ink);
    if pen.bold {
        span = span.bold();
    }
    if pen.italic {
        span = span.italic();
    }
    if pen.underline {
        span = span.underline(pen.ink);
    }
    span
}

fn grid_row(screen: &vt100::Screen, row: u16, theme: &Theme, style: TextStyle) -> GridRow {
    let line = line(screen, row, theme);
    let spans = line.spans.iter().map(|&(s, e, pen)| styled(s, e, pen));
    let mut out = GridRow::new(line.text, spans.collect(), style).wraps(screen.row_wrapped(row));
    for (start, end, fill) in line.fills {
        out = out.fill(start, end, fill);
    }
    for (col, width, text, pen) in line.pinned {
        let span = styled(0, text.len(), pen);
        out = out.cell_rich(col, width, text, vec![span], style, pen.ink);
    }
    out
}

/// The rows a glance needs: the last `count` that end at the cursor or at the last text.
fn tail(screen: &vt100::Screen, count: u16) -> std::ops::Range<u16> {
    let cols = screen.size().1.get();
    let used = screen
        .rows(0, cols)
        .zip(1..)
        .filter(|(text, _)| !text.trim().is_empty())
        .map(|(_, row)| row)
        .last()
        .unwrap_or(0);
    let end = used.max(count).min(screen.size().0.get());
    end.saturating_sub(count)..end
}

// shortcut: every row is rebuilt on every view, keep unchanged rows once output is live.
pub fn view(screen: &vt100::Screen, theme: &Theme, metrics: Metrics) -> El {
    let rows = 0..screen.size().0.get();
    let (row, col) = screen.cursor_position();
    let el = draw(screen, rows, theme, metrics);
    if screen.hide_cursor() {
        return el;
    }
    el.grid_caret(col, row).grid_caret_color(theme.accent)
}

pub fn thumbnail(screen: &vt100::Screen, count: u16, theme: &Theme, metrics: Metrics) -> El {
    draw(screen, tail(screen, count), theme, metrics)
}

fn draw(screen: &vt100::Screen, rows: std::ops::Range<u16>, theme: &Theme, metrics: Metrics) -> El {
    let rows = rows
        .map(|row| Rc::new(grid_row(screen, row, theme, metrics.style)))
        .collect();
    let cols = screen.size().1.get();
    grid(cols, metrics.cell_w, metrics.cell_h, rows).color(theme.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU16;

    fn screen(rows: u16, cols: u16, bytes: &str) -> vt100::Parser {
        let size = |n| NonZeroU16::new(n).expect("a screen has at least one cell");
        let mut parser = vt100::Parser::new(size(rows), size(cols), 0);
        parser.process(bytes.as_bytes());
        parser
    }

    #[test]
    fn wide_and_fallback_characters_keep_their_columns() {
        let parser = screen(1, 8, "a日b✓c");
        let line = line(parser.screen(), 0, &Theme::dark());
        assert_eq!(line.text, "a  b c  ");
        let pinned: Vec<_> = line
            .pinned
            .iter()
            .map(|(col, width, text, _)| (*col, *width, text.as_str()))
            .collect();
        assert_eq!(pinned, [(1, 2, "日"), (4, 1, "✓")]);
    }

    #[test]
    fn colours_and_inverse_follow_the_theme() {
        let theme = Theme::dark();
        let parser = screen(1, 6, "\x1b[31mab\x1b[0m\x1b[7mcd\x1b[0m");
        let line = line(parser.screen(), 0, &theme);
        assert_eq!((line.spans[0].0, line.spans[0].1), (0, 2));
        assert_eq!(line.spans[0].2.ink, theme.ansi[1]);
        assert_eq!(line.spans[1].2.ink, theme.surface);
        assert_eq!(line.fills.len(), 1);
        assert_eq!(line.fills[0], (2, 4, theme.text));
    }

    #[test]
    fn a_thumbnail_shows_the_latest_output() {
        let text: Vec<_> = (1..=6).map(|n| format!("line {n}")).collect();
        let parser = screen(10, 10, &text.join("\r\n"));
        assert_eq!(tail(parser.screen(), 4), 2..6);
        assert_eq!(tail(parser.screen(), 8), 0..8);
    }
}
