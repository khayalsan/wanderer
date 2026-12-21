//! Bounded, display-only PTY output for line-oriented shells. This is not a
//! VT emulator: no colors, alternate screen, mode switches, grapheme/wide-cell
//! layout, mouse protocols, or terminal replies. OSC/DCS/APC/PM/SOS payloads
//! are dropped, never interpreted as application actions.

use std::collections::VecDeque;

const MAX_ROWS: usize = 120;
const MAX_COLS: usize = 320;
const HISTORY_ROWS: usize = 256;
const CSI_FIELDS: usize = 8;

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
    history: VecDeque<Vec<char>>,
    screen: VecDeque<Vec<char>>,
    rows: usize,
    cols: usize,
    row: usize,
    col: usize,
    wrap: bool,
    state: State,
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

    pub(crate) fn text(&self) -> String {
        self.collect_text(true)
    }

    pub(crate) fn screen_text(&self) -> String {
        self.collect_text(false)
    }

    fn collect_text(&self, with_history: bool) -> String {
        let end = self
            .screen
            .iter()
            .rposition(|line| line.iter().any(|ch| *ch != ' '))
            .map_or(0, |last| last + 1);
        let mut text = String::new();
        for (i, line) in self
            .history
            .iter()
            .filter(|_| with_history)
            .chain(self.screen.iter().take(end))
            .enumerate()
        {
            if i != 0 {
                text.push('\n');
            }
            let trimmed = line
                .iter()
                .rposition(|ch| *ch != ' ')
                .map_or(0, |last| last + 1);
            text.extend(&line[..trimmed]);
        }
        text
    }

    fn remember(&mut self, line: Vec<char>) {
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
            line.resize(self.col + 1, ' ');
        }
        line[self.col] = ch;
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

    fn csi(&mut self, csi: Csi, final_byte: u8) {
        let n = csi.number(0, 1);
        // Ignore queries and presentation modes. In particular, receiving CSI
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
            line[start..end].fill(' ');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
