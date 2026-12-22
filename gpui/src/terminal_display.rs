//! Bounded, display-only PTY output for line-oriented shells. This is not a
//! VT emulator: only allowlisted 16-color ANSI paint, no alternate
//! screen, mode switches, grapheme/wide-cell layout, or terminal replies.
//! OSC/DCS/APC/PM/SOS payloads remain inert.

use std::{collections::VecDeque, ops::Range};

const MAX_ROWS: usize = 120;
const MAX_COLS: usize = 320;
const HISTORY_ROWS: usize = 256;
const CSI_FIELDS: usize = 8;

// Old colored spans may decay to plain ink under adversarial output, but
// display text and its copyable projection never lose a character to styling.
const MAX_COLOR_RUNS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AnsiColor(u8);

impl AnsiColor {
    pub(crate) fn index(self) -> usize {
        usize::from(self.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Colors {
    pub foreground: Option<AnsiColor>,
    pub background: Option<AnsiColor>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ColorRun {
    pub bytes: Range<usize>,
    pub colors: Colors,
}

#[derive(Default)]
pub(crate) struct PaintedText {
    plain: String,
    colors: VecDeque<ColorRun>,
}

impl PaintedText {
    pub(crate) fn plain(&self) -> &str {
        &self.plain
    }

    pub(crate) fn colors(&self) -> impl Iterator<Item = &ColorRun> {
        self.colors.iter()
    }

    fn push(&mut self, ch: char, colors: Colors) {
        let start = self.plain.len();
        self.plain.push(ch);
        if colors == Colors::default() {
            return;
        }
        let end = self.plain.len();
        if let Some(last) = self.colors.back_mut()
            && last.colors == colors
            && last.bytes.end == start
        {
            last.bytes.end = end;
            return;
        }
        if self.colors.len() == MAX_COLOR_RUNS {
            self.colors.pop_front();
        }
        self.colors.push_back(ColorRun {
            bytes: start..end,
            colors,
        });
    }

    /// Extract one authoritative paint/copy snapshot. Rebase byte ranges
    /// after row/column clipping while leaving plain text free of styling.
    pub(crate) fn visible(&self, from_latest: usize, rows: usize, columns: usize) -> Self {
        let mut output = Self::default();
        if rows == 0 || columns == 0 {
            return output;
        }
        let len = self.plain.lines().count();
        let end = len.saturating_sub(from_latest.min(len.saturating_sub(rows)));
        let start = end.saturating_sub(rows);
        let mut offset = 0;
        let mut colors = self.colors.iter().peekable();
        for (index, line) in self.plain.lines().take(end).enumerate() {
            let base = offset;
            offset += line.len() + 1;
            if index < start {
                continue;
            }
            if index != start {
                output.push('\n', Colors::default());
            }
            for (at, ch) in line
                .char_indices()
                .filter(|(_, ch)| !ch.is_control())
                .take(columns)
            {
                let source = base + at;
                while colors.peek().is_some_and(|run| run.bytes.end <= source) {
                    colors.next();
                }
                let colors = colors
                    .peek()
                    .filter(|run| run.bytes.contains(&source))
                    .map_or_else(Colors::default, |run| run.colors);
                output.push(ch, colors);
            }
        }
        output
    }
}

#[derive(Clone, Copy)]
struct Cell {
    ch: char,
    colors: Colors,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            colors: Colors::default(),
        }
    }
}

#[derive(Default)]
enum State {
    #[default]
    Ground,
    Esc,
    EscIntermediate,
    Csi(Csi),
    ControlString {
        osc: bool,
        escaped: bool,
    },
}

#[derive(Default)]
struct Csi {
    values: [u16; CSI_FIELDS],
    field: usize,
    unsupported: bool,
}

impl Csi {
    fn number(&self, index: usize, default: usize) -> usize {
        self.values
            .get(index)
            .copied()
            .filter(|n| *n > 0)
            .map_or(default, usize::from)
    }
}

pub(crate) struct TerminalDisplay {
    history: VecDeque<Vec<Cell>>,
    screen: VecDeque<Vec<Cell>>,
    rows: usize,
    cols: usize,
    row: usize,
    col: usize,
    wrap: bool,
    state: State,
    colors: Colors,
    utf8: [u8; 4],
    utf8_len: usize,
    utf8_total: usize,
}

impl TerminalDisplay {
    pub(crate) fn new(rows: u16, cols: u16) -> Self {
        let rows = usize::from(rows).clamp(1, MAX_ROWS);
        let cols = usize::from(cols).clamp(1, MAX_COLS);
        Self {
            history: VecDeque::new(),
            screen: VecDeque::from(vec![Vec::new(); rows]),
            rows,
            cols,
            row: 0,
            col: 0,
            wrap: false,
            state: State::Ground,
            colors: Colors::default(),
            utf8: [0; 4],
            utf8_len: 0,
            utf8_total: 0,
        }
    }

    pub(crate) fn resize(&mut self, rows: u16, cols: u16) {
        let rows = usize::from(rows).clamp(1, MAX_ROWS);
        let cols = usize::from(cols).clamp(1, MAX_COLS);
        while self.screen.len() > rows {
            if self.row >= rows {
                if let Some(line) = self.screen.pop_front() {
                    self.remember(line);
                }
                self.row -= 1;
            } else {
                self.screen.pop_back();
            }
        }
        self.screen.resize_with(rows, Vec::new);
        for line in &mut self.screen {
            line.truncate(cols);
        }
        self.rows = rows;
        self.cols = cols;
        self.col = self.col.min(cols - 1);
        self.wrap = false;
    }

    // A queue overrun means an unknown number of bytes vanished. Clear a
    // partial UTF-8/CSI token. An in-progress control string is still inert
    // until terminated; guessing where its missing terminator was would risk
    // interpreting payload bytes as visible terminal text.
    pub(crate) fn note_gap(&mut self) {
        self.utf8_len = 0;
        self.colors = Colors::default();
        if !matches!(self.state, State::ControlString { .. }) {
            self.state = State::Ground;
        }
        self.col = 0;
        self.line_feed();
    }

    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.byte(byte);
        }
    }

    #[cfg(test)]
    fn text(&self) -> String {
        self.painted_text(true).plain
    }

    #[cfg(test)]
    fn screen_text(&self) -> String {
        self.painted_text(false).plain
    }

    pub(crate) fn has_scrollback(&self) -> bool {
        !self.history.is_empty()
    }

    /// Clear only saved rows. In-progress input/escape decoding, live rows,
    /// the cursor and rendition remain entirely local and unchanged.
    pub(crate) fn clear_scrollback(&mut self) -> bool {
        let changed = self.has_scrollback();
        self.history.clear();
        changed
    }

    pub(crate) fn painted_text(&self, with_history: bool) -> PaintedText {
        let end = self
            .screen
            .iter()
            .rposition(|line| line.iter().any(|cell| cell.ch != ' '))
            .map_or(0, |last| last + 1);
        let mut output = PaintedText::default();
        for (index, line) in self
            .history
            .iter()
            .filter(|_| with_history)
            .chain(self.screen.iter().take(end))
            .enumerate()
        {
            if index != 0 {
                output.push('\n', Colors::default());
            }
            // Preserve the existing line-oriented text projection. Paint
            // doesn't promote trailing/erased cells into output or Copy.
            let trimmed = line
                .iter()
                .rposition(|cell| cell.ch != ' ')
                .map_or(0, |last| last + 1);
            for cell in &line[..trimmed] {
                output.push(cell.ch, cell.colors);
            }
        }
        output
    }

    fn remember(&mut self, line: Vec<Cell>) {
        if self.history.len() == HISTORY_ROWS {
            self.history.pop_front();
        }
        self.history.push_back(line);
    }

    fn line_feed(&mut self) {
        self.wrap = false;
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            if let Some(line) = self.screen.pop_front() {
                self.remember(line);
            }
            self.screen.push_back(Vec::new());
        }
    }

    fn put(&mut self, ch: char) {
        // C0/C1 and explicit bidi directives must not be forwarded to another
        // text parser or let hostile output reorder unrelated prompt text.
        if ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            return;
        }
        if self.wrap {
            self.col = 0;
            self.line_feed();
        }
        let line = &mut self.screen[self.row];
        if line.len() <= self.col {
            line.resize(self.col + 1, Cell::default());
        }
        line[self.col] = Cell {
            ch,
            colors: self.colors,
        };
        if self.col + 1 == self.cols {
            self.wrap = true;
        } else {
            self.col += 1;
        }
    }

    fn byte(&mut self, byte: u8) {
        if self.utf8_len != 0 {
            if (0x80..=0xbf).contains(&byte) {
                self.utf8[self.utf8_len] = byte;
                self.utf8_len += 1;
                if self.utf8_len == self.utf8_total {
                    let ch = std::str::from_utf8(&self.utf8[..self.utf8_len])
                        .ok()
                        .and_then(|s| s.chars().next())
                        .unwrap_or('\u{fffd}');
                    self.utf8_len = 0;
                    self.put(ch);
                }
                return;
            }
            self.utf8_len = 0;
            self.put('\u{fffd}');
        }

        match std::mem::take(&mut self.state) {
            State::Ground => self.ground(byte),
            State::Esc => {
                self.state = match byte {
                    b'[' => State::Csi(Csi::default()),
                    b']' => State::ControlString {
                        osc: true,
                        escaped: false,
                    },
                    b'P' | b'_' | b'^' | b'X' => State::ControlString {
                        osc: false,
                        escaped: false,
                    },
                    0x20..=0x2f => State::EscIntermediate,
                    0x1b => State::Esc,
                    _ => State::Ground,
                }
            }
            State::EscIntermediate => {
                self.state = match byte {
                    0x20..=0x2f => State::EscIntermediate,
                    0x1b => State::Esc,
                    _ => State::Ground,
                };
            }
            State::Csi(mut csi) => match byte {
                0x1b => self.state = State::Esc,
                0x18 | 0x1a => {}
                0x40..=0x7e => {
                    if !csi.unsupported {
                        self.csi(csi, byte);
                    }
                }
                _ => {
                    match byte {
                        b'0'..=b'9' => {
                            let value = &mut csi.values[csi.field];
                            *value = value
                                .saturating_mul(10)
                                .saturating_add(u16::from(byte - b'0'));
                        }
                        b';' if csi.field + 1 < CSI_FIELDS => csi.field += 1,
                        _ => csi.unsupported = true,
                    }
                    self.state = State::Csi(csi);
                }
            },
            State::ControlString { osc, escaped } => {
                if (escaped && byte == b'\\') || (osc && byte == 7) {
                    return;
                }
                self.state = State::ControlString {
                    osc,
                    escaped: byte == 0x1b,
                };
            }
        }
    }

    fn ground(&mut self, byte: u8) {
        match byte {
            b'\n' | 0x0b | 0x0c => self.line_feed(),
            b'\r' => {
                self.col = 0;
                self.wrap = false;
            }
            8 => {
                if !self.wrap {
                    self.col = self.col.saturating_sub(1);
                }
                self.wrap = false;
            }
            b'\t' => {
                self.col = ((self.col / 8 + 1) * 8).min(self.cols - 1);
                self.wrap = false;
            }
            0x1b => self.state = State::Esc,
            0x20..=0x7e => self.put(char::from(byte)),
            0x90 | 0x98 | 0x9d..=0x9f => {
                self.state = State::ControlString {
                    osc: byte == 0x9d,
                    escaped: false,
                };
            }
            0x9b => self.state = State::Csi(Csi::default()),
            0xc2..=0xf4 => {
                self.utf8_total = match byte {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    _ => 4,
                };
                self.utf8[0] = byte;
                self.utf8_len = 1;
            }
            0xa0..=0xff => self.put('\u{fffd}'),
            _ => {}
        }
    }

    fn sgr(&mut self, csi: &Csi) {
        // Apply an entirely supported list atomically. Never reinterpret
        // components of RGB/indexed sequences (38;... and 48;...) as basic
        // colors or resets, or accept partially understood attributes.
        let mut colors = self.colors;
        for &parameter in &csi.values[..=csi.field] {
            match parameter {
                0 => colors = Colors::default(),
                39 => colors.foreground = None,
                49 => colors.background = None,
                30..=37 => colors.foreground = Some(AnsiColor((parameter - 30) as u8)),
                90..=97 => colors.foreground = Some(AnsiColor((parameter - 90 + 8) as u8)),
                40..=47 => colors.background = Some(AnsiColor((parameter - 40) as u8)),
                100..=107 => colors.background = Some(AnsiColor((parameter - 100 + 8) as u8)),
                _ => return,
            }
        }
        self.colors = colors;
    }

    fn csi(&mut self, csi: Csi, final_byte: u8) {
        if final_byte == b'm' {
            self.sgr(&csi);
            return;
        }
        let n = csi.number(0, 1);
        // Ignore queries and other presentation modes. In particular, receiving CSI
        // never emits bytes back to the PTY or reaches clipboard/window APIs.
        match final_byte {
            b'A' | b'B' | b'C' | b'D' | b'E' | b'F' | b'G' | b'H' | b'f' | b'd' | b'J' | b'K'
            | b'P' | b'X' => self.wrap = false,
            _ => return,
        }
        match final_byte {
            b'A' | b'F' => {
                self.row = self.row.saturating_sub(n);
                if final_byte == b'F' {
                    self.col = 0;
                }
            }
            b'B' | b'E' => {
                self.row = (self.row + n).min(self.rows - 1);
                if final_byte == b'E' {
                    self.col = 0;
                }
            }
            b'C' => self.col = (self.col + n).min(self.cols - 1),
            b'D' => self.col = self.col.saturating_sub(n),
            b'G' => self.col = (n - 1).min(self.cols - 1),
            b'd' => self.row = (n - 1).min(self.rows - 1),
            b'H' | b'f' => {
                self.row = (n - 1).min(self.rows - 1);
                self.col = (csi.number(1, 1) - 1).min(self.cols - 1);
            }
            b'J' => match csi.values[0] {
                0 => {
                    self.screen[self.row].truncate(self.col);
                    self.screen
                        .iter_mut()
                        .skip(self.row + 1)
                        .for_each(Vec::clear);
                }
                1 => {
                    self.screen.iter_mut().take(self.row).for_each(Vec::clear);
                    self.clear_cells(0, self.col + 1);
                }
                2 => self.screen.iter_mut().for_each(Vec::clear),
                3 => self.history.clear(),
                _ => {}
            },
            b'K' => match csi.values[0] {
                0 => self.screen[self.row].truncate(self.col),
                1 => self.clear_cells(0, self.col + 1),
                2 => self.screen[self.row].clear(),
                _ => {}
            },
            b'P' => {
                let line = &mut self.screen[self.row];
                if self.col < line.len() {
                    line.drain(self.col..(self.col + n).min(line.len()));
                }
            }
            b'X' => self.clear_cells(self.col, self.col + n),
            _ => {}
        }
    }

    fn clear_cells(&mut self, start: usize, end: usize) {
        let line = &mut self.screen[self.row];
        let end = end.min(line.len());
        if start < end {
            line[start..end].fill(Cell::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_scrollback_clear_keeps_screen_cursor_and_partial_escape() {
        let mut display = TerminalDisplay::new(3, 24);
        display.feed(b"old one\r\nold two\r\nold three\r\nkeep\r\nprompt> \x1b[3");
        let before = display.painted_text(false);
        assert!(display.has_scrollback());
        assert!(display.painted_text(true).plain().contains("old one"));
        assert!(display.clear_scrollback());
        assert!(!display.clear_scrollback());
        assert_eq!(display.painted_text(false).plain(), before.plain());
        assert!(!display.painted_text(true).plain().contains("old one"));
        display.feed(b"1mX");
        let live = display.painted_text(false);
        assert!(live.plain().contains("prompt> X"));
        assert!(live.colors().any(|run| run.colors.foreground.is_some()));
    }

    #[test]
    fn chunk_boundaries_do_not_change_utf8_or_control_handling() {
        let data = "start\r\n\x1b[35mこんにちは☃\x1b[0m\r\nline".as_bytes();
        let mut d = TerminalDisplay::new(5, 32);
        for byte in data {
            d.feed(&[*byte]);
        }
        assert_eq!(d.text(), "start\nこんにちは☃\nline");
        d.feed(&[0xe2, 0x1b, b'[', b'2', b'K', b'\r', b'x']);
        assert_eq!(d.text(), "start\nこんにちは☃\nx");
    }

    #[test]
    fn osc_and_other_control_strings_are_inert_across_chunks() {
        let mut d = TerminalDisplay::new(5, 32);
        d.feed(b"ok\x1b]52;c;clipboard\x1b[2J");
        d.feed(b"\x07\x1b]8;;https://example.invalid\x1b");
        d.feed(
            b"\\!\x1bPsecret\x07inside\x1b\\\x1b_hidden\x1b\\\x1b^hidden\x1b\\\x1bXhidden\x1b\\",
        );
        d.feed(b"?\x1b[6n\x1b[?2004h");
        assert_eq!(d.text(), "ok!?");
    }

    #[test]
    fn readline_edits_erase_and_overwrite_without_history_noise() {
        let mut d = TerminalDisplay::new(5, 32);
        d.feed(b"ready\r\nprogress 10%\rprogress 100%\x1b[K\r\nabc\x08d\x1b[2DXY");
        assert_eq!(d.text(), "ready\nprogress 100%\naXY");
        d.feed(b"\x1b[2;1H\x1b[2Kdone\x1b[3;3H\x1b[K");
        assert_eq!(d.text(), "ready\ndone\naX");
        d.feed(b"\x1b[2J\x1b[Hfresh");
        assert_eq!(d.text(), "fresh");
    }

    #[test]
    fn wrapping_resize_and_control_flood_keep_storage_bounded() {
        let mut d = TerminalDisplay::new(2, 4);
        d.feed(b"abcdefghi");
        assert_eq!(d.text(), "abcd\nefgh\ni");
        assert_eq!(d.screen_text(), "efgh\ni");
        d.resize(2, 3);
        assert_eq!(d.text(), "abcd\nefg\ni");
        for _ in 0..1000 {
            d.feed(b"\r\nabc");
        }
        assert_eq!(d.history.len(), HISTORY_ROWS);
        assert!(d.text().len() <= 4 * (HISTORY_ROWS + d.rows));
        d.feed(b"\x1b[");
        d.feed(&vec![b'9'; 300_000]);
        d.feed(b";;H!");
        assert!(d.text().ends_with("!bc"));
        d.feed(b"\x1b]");
        d.feed(&vec![b'w'; 300_000]);
        d.feed(b"\x07\r\nx");
        assert!(d.text().ends_with("\nx"));
    }

    #[test]
    fn queue_gap_drops_partial_text_state_and_keeps_string_inert() {
        let mut d = TerminalDisplay::new(3, 9);
        d.feed(b"old\xe2");
        d.note_gap();
        d.feed(b"new\x1b]secret");
        d.note_gap();
        d.feed(b"payload\x07ok");
        assert_eq!(d.text(), "old\nnew\nok");
    }

    fn runs(frame: &PaintedText) -> Vec<(&str, usize)> {
        frame
            .colors()
            .filter_map(|run| {
                Some((
                    &frame.plain()[run.bytes.clone()],
                    run.colors.foreground?.index(),
                ))
            })
            .collect()
    }

    fn painted_runs(frame: &PaintedText) -> Vec<(&str, Option<usize>, Option<usize>)> {
        frame
            .colors()
            .map(|run| {
                (
                    &frame.plain()[run.bytes.clone()],
                    run.colors.foreground.map(AnsiColor::index),
                    run.colors.background.map(AnsiColor::index),
                )
            })
            .collect()
    }

    #[test]
    fn background_base_bright_and_channel_resets_keep_original_copy_bytes() {
        let plain = "aÉ 中bcdegf";
        let mut display = TerminalDisplay::new(4, 40);
        let formatted = "a\x1b[41mÉ \x1b[32;104m中\x1b[39mb\x1b[31mcd\x1b[49me\x1b[106mg\x1b[0mf";
        for byte in formatted.bytes() {
            display.feed(&[byte]);
        }
        let drawn = display.painted_text(true);
        assert_eq!(drawn.plain().as_bytes(), plain.as_bytes());
        assert_eq!(
            painted_runs(&drawn),
            vec![
                ("É ", None, Some(1)),
                ("中", Some(2), Some(12)),
                ("b", None, Some(12)),
                ("cd", Some(1), Some(12)),
                ("e", Some(1), None),
                ("g", Some(1), Some(14)),
            ]
        );
        let clipped = drawn.visible(0, 1, 4);
        assert_eq!(clipped.plain().as_bytes(), "aÉ 中".as_bytes());
        assert_eq!(
            painted_runs(&clipped),
            vec![("É ", None, Some(1)), ("中", Some(2), Some(12)),]
        );
    }

    #[test]
    fn backgrounds_are_bounded_and_do_not_turn_unsupported_attributes_into_colors() {
        let mut d = TerminalDisplay::new(5, 320);
        for n in 0..1500 {
            d.feed(if n % 2 == 0 {
                b"\x1b[101mX"
            } else {
                b"\x1b[46mY"
            });
        }
        let line = d.painted_text(false);
        assert_eq!(line.colors().count(), MAX_COLOR_RUNS);
        assert_eq!(line.plain().chars().filter(|ch| *ch != '\n').count(), 1500);
        assert_eq!(
            painted_runs(&line.visible(0, 1, 3)),
            vec![
                ("X", None, Some(9)),
                ("Y", None, Some(6)),
                ("X", None, Some(9)),
            ]
        );
        let mut d = TerminalDisplay::new(3, 32);
        d.feed(b"\x1b[31;44mA\x1b[48;2;0;42;49mB\x1b[38;5;101mC\x1b[48:5:47mD\x1b[0;1;47mE");
        assert_eq!(
            painted_runs(&d.painted_text(false)),
            vec![("ABCDE", Some(1), Some(4))]
        );
        d.note_gap();
        d.feed(b"new");
        let frame = d.painted_text(false);
        assert_eq!(frame.plain(), "ABCDE\nnew");
        assert_eq!(painted_runs(&frame), vec![("ABCDE", Some(1), Some(4))]);
    }

    #[test]
    fn background_paint_does_not_change_erase_or_trailing_space_copy() {
        let mut display = TerminalDisplay::new(4, 40);
        display.feed(b"\x1b[46mMY LINE  \r\n\x1b[49mplain\x1b[1;1H\x1b[3X");
        let frame = display.painted_text(false);
        assert_eq!(frame.plain(), "   LINE\nplain");
        assert_eq!(painted_runs(&frame), vec![("LINE", None, Some(6))]);
        display.feed(b"\x1b[1m\x1b[100m\x1b[1;1H\x1b[2K");
        assert_eq!(painted_runs(&display.painted_text(false)), vec![]);
        assert_eq!(display.painted_text(false).plain(), "\nplain");
    }

    #[test]
    fn allowlisted_foregrounds_are_paint_only_and_fragment_safe() {
        let mut d = TerminalDisplay::new(4, 40);
        for byte in "plain\t\x1b[31mé\x1b[0;92m緑\x1b[39m!\x1b[95mX\x1b[mY\r\n\x1b[34mblue".bytes()
        {
            d.feed(&[byte]);
        }
        let drawn = d.painted_text(false);
        assert_eq!(drawn.plain(), "plain   é緑!XY\nblue");
        assert_eq!(
            runs(&drawn),
            vec![("é", 1), ("緑", 10), ("X", 13), ("blue", 4)]
        );
        assert_eq!(runs(&drawn.visible(0, 1, 2)), vec![("bl", 4)]);
        assert_eq!(drawn.visible(1, 1, 9).plain(), "plain   é");
        assert_eq!(runs(&drawn.visible(1, 1, 9)), vec![("é", 1)]);
    }

    #[test]
    fn no_subparameter_of_unsupported_sgr_or_control_strings_becomes_a_color() {
        let mut d = TerminalDisplay::new(2, 32);
        d.feed(b"\x1b[32mgreen\x1b[38;5;31mA\x1b[38:2:95:33:0mB\x1b[0;41;1;31mC");
        d.feed(b"\x1b[1;31mD\x1b[1;2;3;4;5;6;7;8;91mE\x1b]title\x1b[31m\x07F\x1b[6nG");
        d.feed(b"\x1b[39mdefault");
        let drawn = d.painted_text(false);
        assert_eq!(drawn.plain(), "greenABCDEFGdefault");
        assert_eq!(runs(&drawn), vec![("greenABCDEFG", 2)]);
    }

    #[test]
    fn foreground_does_not_inhibit_wrap_and_tracks_overwrite_erase_and_gaps() {
        let mut d = TerminalDisplay::new(3, 4);
        d.feed(b"\x1b[31mabcd\x1b[93me");
        assert_eq!(d.screen_text(), "abcd\ne");
        d.feed(b"\x1b[1;2H\x1b[0mB\x1b[X");
        d.resize(3, 3);
        assert_eq!(d.screen_text(), "aB\ne");
        assert_eq!(runs(&d.painted_text(false)), vec![("a", 1), ("e", 11)]);
        d.feed(b"\x1b]title");
        d.note_gap();
        d.feed(b"\x1b[91m\x07end");
        assert_eq!(d.screen_text(), "aB\nend");
        assert_eq!(runs(&d.painted_text(false)), vec![("a", 1)]);
    }

    #[test]
    fn run_budget_preserves_all_text_and_keeps_recent_styles() {
        let mut d = TerminalDisplay::new(5, 320);
        for i in 0..1500 {
            d.feed(if i % 2 == 0 {
                b"\x1b[31mX"
            } else {
                b"\x1b[32mY"
            });
        }
        let drawn = d.painted_text(true);
        assert_eq!(drawn.plain().chars().filter(|ch| *ch != '\n').count(), 1500);
        assert_eq!(drawn.colors().count(), MAX_COLOR_RUNS);
        assert!(drawn.colors().next().unwrap().bytes.start > 0);
        assert_eq!(
            runs(&drawn.visible(0, 1, 3)),
            vec![("X", 1), ("Y", 2), ("X", 1)]
        );
    }

    #[test]
    fn visible_copy_keeps_previous_clipping_and_plain_text_contract() {
        let mut d = TerminalDisplay::new(4, 30);
        d.feed(b"previous\r\nline-1\r\n\x1b[31mline-2\x1b[0m\r\nline-3\r\nline-4\x1b]52;c;not-output\x07");
        let live = d.painted_text(false);
        let history = d.painted_text(true);
        assert_eq!(live.visible(0, 2, 7).plain(), "line-3\nline-4");
        let scrolled = history.visible(2, 2, 7);
        assert_eq!(scrolled.plain(), "line-1\nline-2");
        assert_eq!(runs(&scrolled), vec![("line-2", 1)]);
        assert_eq!(history.visible(1000, 2, 7).plain(), "previou\nline-1");
        assert_eq!(history.visible(0, 0, 7).plain(), "");
        let mut corrupt = PaintedText::default();
        corrupt.push('A', Colors::default());
        corrupt.push(
            '\u{7f}',
            Colors {
                foreground: Some(AnsiColor(6)),
                background: None,
            },
        );
        corrupt.push(
            'é',
            Colors {
                foreground: Some(AnsiColor(6)),
                background: None,
            },
        );
        let cleaned = corrupt.visible(0, 1, 2);
        assert_eq!(cleaned.plain(), "Aé");
        assert_eq!(runs(&cleaned), vec![("é", 6)]);
    }
}
