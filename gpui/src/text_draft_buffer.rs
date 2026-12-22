//! Pure, bounded multiline draft for exact UTF-8 bytes. No path, file,
//! platform text input, clipboard, or persistence authority lives here.
//! Offsets refer to the editable body, excluding an initial preserved BOM.
use std::{collections::VecDeque, ops::Range, sync::Arc};

pub mod exit;
mod geometry;
pub mod ime;
pub use geometry::{LineMap, LineSpan, LineViewport, ViewportError};

pub const MAX_DRAFT_BYTES: usize = 64 * 1024;
const HISTORY_LIMIT: usize = 16;
const BOM: &str = "\u{feff}";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DraftError {
    TooLarge,
    InvalidUtf8,
    InvalidRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineBreak {
    Lf,
    CrLf,
    Cr,
}

impl LineBreak {
    fn text(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

/// Logical movement, not visual column, Unicode grapheme, BiDi, or wrapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Motion {
    PreviousScalar,
    NextScalar,
    PreviousLine,
    NextLine,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    anchor: usize,
    caret: usize,
}

impl Selection {
    fn collapsed(byte: usize) -> Self {
        Self {
            anchor: byte,
            caret: byte,
        }
    }

    pub fn anchor(self) -> usize {
        self.anchor
    }

    pub fn caret(self) -> usize {
        self.caret
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub fn reversed(self) -> bool {
        self.caret < self.anchor
    }
}

struct Snapshot {
    exact: String,
    selection: Selection,
}

/// In-memory edits only. Text is not normalized. A leading UTF-8 BOM at
/// construction is retained as an uneditable prefix and counts toward the cap.
pub struct TextDraft {
    prefix: usize,
    initial: String,
    generation: Arc<()>,
    selection_generation: Arc<()>,
    current: Snapshot,
    undo: VecDeque<Snapshot>,
    redo: VecDeque<Snapshot>,
    preferred_scalar_column: Option<usize>,
}

impl TextDraft {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DraftError> {
        if bytes.len() > MAX_DRAFT_BYTES {
            return Err(DraftError::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| DraftError::InvalidUtf8)?;
        Self::new(text.to_owned())
    }

    pub fn new(exact: String) -> Result<Self, DraftError> {
        if exact.len() > MAX_DRAFT_BYTES {
            return Err(DraftError::TooLarge);
        }
        let exact = exact.into_boxed_str().into_string();
        Ok(Self {
            prefix: if exact.starts_with(BOM) { BOM.len() } else { 0 },
            initial: exact.clone(),
            generation: Arc::new(()),
            selection_generation: Arc::new(()),
            current: Snapshot {
                exact,
                selection: Selection::collapsed(0),
            },
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            preferred_scalar_column: None,
        })
    }

    pub fn text(&self) -> &str {
        &self.current.exact[self.prefix..]
    }

    /// Exact current draft bytes, including its initial BOM if there was one.
    pub fn exact_bytes(&self) -> &[u8] {
        self.current.exact.as_bytes()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn original_bytes(&self) -> &[u8] {
        self.initial.as_bytes()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn content_generation(&self) -> &Arc<()> {
        &self.generation
    }

    pub fn has_initial_bom(&self) -> bool {
        self.prefix != 0
    }

    pub fn dirty(&self) -> bool {
        self.current.exact != self.initial
    }

    pub fn selection(&self) -> Selection {
        self.current.selection
    }

    pub fn selected_text(&self) -> &str {
        &self.text()[self.selection().range()]
    }

    fn set_selection(&mut self, selection: Selection) {
        if self.current.selection != selection {
            self.current.selection = selection;
            self.selection_generation = Arc::new(());
        }
    }

    /// Reject out-of-range or partial scalar/CRLF endpoints without mutation.
    pub fn select(&mut self, anchor: usize, caret: usize) -> Result<(), DraftError> {
        if !boundary(self.text(), anchor) || !boundary(self.text(), caret) {
            return Err(DraftError::InvalidRange);
        }
        self.set_selection(Selection { anchor, caret });
        self.preferred_scalar_column = None;
        Ok(())
    }

    pub fn select_all(&mut self) {
        self.set_selection(Selection {
            anchor: 0,
            caret: self.text().len(),
        });
        self.preferred_scalar_column = None;
    }

    pub fn move_caret(&mut self, motion: Motion, extend: bool) {
        let selection = self.selection();
        let byte = selection.caret;
        let range = selection.range();
        let text = self.text();
        let (target, preferred) = match motion {
            Motion::PreviousScalar if !extend && !range.is_empty() => (range.start, None),
            Motion::NextScalar if !extend && !range.is_empty() => (range.end, None),
            Motion::PreviousScalar => (previous_boundary(text, byte), None),
            Motion::NextScalar => (next_boundary(text, byte), None),
            Motion::LineStart => (line_at(text, byte).start, None),
            Motion::LineEnd => (line_at(text, byte).end, None),
            Motion::DocumentStart => (0, None),
            Motion::DocumentEnd => (text.len(), None),
            Motion::PreviousLine | Motion::NextLine => {
                let current = line_at(text, byte);
                let column = self
                    .preferred_scalar_column
                    .unwrap_or_else(|| text[current.start..byte].chars().count());
                let neighboring = if motion == Motion::PreviousLine && current.start > 0 {
                    Some(line_at(text, previous_boundary(text, current.start)))
                } else if motion == Motion::NextLine && current.end < text.len() {
                    Some(line_at(text, next_boundary(text, current.end)))
                } else {
                    None
                };
                let target = neighboring.map_or(byte, |next| {
                    text[next.clone()]
                        .char_indices()
                        .nth(column)
                        .map_or(next.end, |(i, _)| next.start + i)
                });
                (target, Some(column))
            }
        };
        self.set_selection(if extend {
            Selection {
                anchor: selection.anchor,
                caret: target,
            }
        } else {
            Selection::collapsed(target)
        });
        self.preferred_scalar_column = preferred;
    }

    pub fn insert(&mut self, text: &str) -> Result<(), DraftError> {
        self.replace(self.selection().range(), text)
    }

    /// Insert exactly the explicitly requested separator, never infer a
    /// newline style, append a final newline, or normalize other lines.
    pub fn insert_line_break(&mut self, kind: LineBreak) -> Result<(), DraftError> {
        self.insert(kind.text())
    }

    pub fn delete_backward(&mut self) -> Result<(), DraftError> {
        let mut range = self.selection().range();
        if range.is_empty() {
            range.start = previous_boundary(self.text(), range.start);
        }
        self.replace(range, "")
    }

    pub fn delete_forward(&mut self) -> Result<(), DraftError> {
        let mut range = self.selection().range();
        if range.is_empty() {
            range.end = next_boundary(self.text(), range.end);
        }
        self.replace(range, "")
    }

    /// Replace an ordered body byte range atomically, or leave all state
    /// unchanged on invalid range or if exact encoded size would exceed cap.
    pub fn replace(&mut self, range: Range<usize>, replacement: &str) -> Result<(), DraftError> {
        let body = self.text();
        if range.start > range.end || !boundary(body, range.start) || !boundary(body, range.end) {
            return Err(DraftError::InvalidRange);
        }
        let len = (self.current.exact.len() - (range.end - range.start))
            .checked_add(replacement.len())
            .filter(|&n| n <= MAX_DRAFT_BYTES)
            .ok_or(DraftError::TooLarge)?;
        let point = range.start + replacement.len();
        if &body[range.clone()] == replacement {
            self.set_selection(Selection::collapsed(point));
            self.preferred_scalar_column = None;
            return Ok(());
        }
        let mut exact = String::with_capacity(len);
        exact.push_str(&self.current.exact[..self.prefix + range.start]);
        exact.push_str(replacement);
        exact.push_str(&body[range.end..]);

        // An edit can join an existing CR and LF across the new seam.
        // Move the collapsed caret after that newly formed atom.
        let body = &exact[self.prefix..];
        let point = point + usize::from(inside_crlf(body, point));
        let previous = std::mem::replace(
            &mut self.current,
            Snapshot {
                exact,
                selection: Selection::collapsed(point),
            },
        );
        push_history(&mut self.undo, previous);
        self.generation = Arc::new(());
        self.redo.clear();
        self.preferred_scalar_column = None;
        Ok(())
    }

    /// One transaction per successful text mutation; no IME/typing grouping.
    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop_back() else {
            return false;
        };
        push_history(
            &mut self.redo,
            std::mem::replace(&mut self.current, previous),
        );
        self.generation = Arc::new(());
        self.preferred_scalar_column = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop_back() else {
            return false;
        };
        push_history(&mut self.undo, std::mem::replace(&mut self.current, next));
        self.generation = Arc::new(());
        self.preferred_scalar_column = None;
        true
    }

    /// Strict conversion for a future GPUI UTF-16 adapter. Surrogate
    /// interiors, CRLF interiors and out-of-range requests are rejected.
    pub fn utf16_to_byte(&self, offset: usize) -> Result<usize, DraftError> {
        strict_utf16_to_byte(self.text(), offset)
    }

    pub fn byte_to_utf16(&self, byte: usize) -> Result<usize, DraftError> {
        boundary(self.text(), byte)
            .then(|| self.text()[..byte].encode_utf16().count())
            .ok_or(DraftError::InvalidRange)
    }
}

fn strict_utf16_to_byte(text: &str, offset: usize) -> Result<usize, DraftError> {
    let mut units = 0;
    for (byte, scalar) in text.char_indices() {
        if units == offset {
            return boundary(text, byte)
                .then_some(byte)
                .ok_or(DraftError::InvalidRange);
        }
        units += scalar.len_utf16();
        if units > offset {
            return Err(DraftError::InvalidRange);
        }
    }
    (units == offset)
        .then_some(text.len())
        .ok_or(DraftError::InvalidRange)
}

fn push_history(history: &mut VecDeque<Snapshot>, snapshot: Snapshot) {
    if history.len() == HISTORY_LIMIT {
        history.pop_front();
    }
    history.push_back(snapshot);
}

fn inside_crlf(text: &str, byte: usize) -> bool {
    let bytes = text.as_bytes();
    byte > 0 && bytes.get(byte - 1) == Some(&b'\r') && bytes.get(byte) == Some(&b'\n')
}

fn boundary(text: &str, byte: usize) -> bool {
    text.is_char_boundary(byte) && !inside_crlf(text, byte)
}

fn previous_boundary(text: &str, byte: usize) -> usize {
    let index = text[..byte]
        .char_indices()
        .next_back()
        .map_or(0, |(i, _)| i);
    index - usize::from(inside_crlf(text, index))
}

fn next_boundary(text: &str, byte: usize) -> usize {
    let index = text[byte..]
        .chars()
        .next()
        .map_or(byte, |ch| byte + ch.len_utf8());
    index + usize::from(inside_crlf(text, index))
}

fn line_at(text: &str, byte: usize) -> Range<usize> {
    let start = text[..byte].rfind(['\r', '\n']).map_or(0, |i| i + 1);
    let end = text[byte..]
        .find(['\r', '\n'])
        .map_or(text.len(), |i| byte + i);
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str) -> TextDraft {
        TextDraft::from_bytes(text.as_bytes()).unwrap()
    }

    #[test]
    fn exact_bom_mixed_lines_and_no_final_newline_round_trip() {
        let raw = "\u{feff}one\r\nβ\rthird\nlast";
        let mut doc = draft(raw);
        assert!(doc.has_initial_bom());
        assert_eq!(doc.text(), "one\r\nβ\rthird\nlast");
        assert_eq!(doc.exact_bytes(), raw.as_bytes());
        let beta = doc.text().find('β').unwrap();
        doc.replace(beta..beta + 'β'.len_utf8(), "🦊").unwrap();
        assert_eq!(
            doc.exact_bytes(),
            "\u{feff}one\r\n🦊\rthird\nlast".as_bytes()
        );
        assert!(doc.dirty());
        assert!(doc.undo());
        assert!(!doc.dirty());
        assert_eq!(doc.exact_bytes(), raw.as_bytes());
        assert!(doc.redo());
        assert!(doc.dirty());
        doc.select_all();
        assert_eq!(doc.selected_text(), "one\r\n🦊\rthird\nlast");
        doc.delete_forward().unwrap();
        assert_eq!(doc.exact_bytes(), BOM.as_bytes());
    }

    #[test]
    fn navigation_and_delete_never_split_utf8_scalars_or_crlf() {
        let mut doc = draft("🦊\r\nβ");
        assert_eq!(doc.select(1, 1), Err(DraftError::InvalidRange));
        assert_eq!(doc.select(5, 5), Err(DraftError::InvalidRange));
        assert_eq!(doc.replace(4..5, ""), Err(DraftError::InvalidRange));
        doc.move_caret(Motion::NextScalar, false);
        assert_eq!(doc.selection().caret(), 4);
        doc.move_caret(Motion::NextScalar, true);
        assert_eq!(doc.selected_text(), "\r\n");
        doc.move_caret(Motion::PreviousScalar, false);
        assert_eq!(doc.selection().range(), 4..4);
        doc.delete_forward().unwrap();
        assert_eq!(doc.text(), "🦊β");
        assert!(doc.undo());
        assert_eq!(doc.text(), "🦊\r\nβ");
        doc.move_caret(Motion::NextScalar, false);
        doc.delete_backward().unwrap();
        assert_eq!(doc.text(), "🦊β");
        doc.delete_backward().unwrap();
        assert_eq!(doc.text(), "β");
    }

    #[test]
    fn joins_crlf_at_a_new_edit_seam_without_invalid_caret() {
        let mut doc = draft("A\rX\nB");
        doc.replace(2..3, "").unwrap();
        assert_eq!(doc.text(), "A\r\nB");
        assert_eq!(doc.selection().range(), 3..3);
        assert!(doc.undo());
        assert_eq!(doc.text(), "A\rX\nB");
        let mut doc = draft("A\nB");
        doc.select(1, 1).unwrap();
        doc.insert_line_break(LineBreak::Cr).unwrap();
        assert_eq!(doc.text(), "A\r\nB");
        assert_eq!(doc.selection().range(), 3..3);
        doc.move_caret(Motion::DocumentEnd, false);
        doc.insert_line_break(LineBreak::CrLf).unwrap();
        assert_eq!(doc.text(), "A\r\nB\r\n");
        doc.insert_line_break(LineBreak::Lf).unwrap();
        assert_eq!(doc.text(), "A\r\nB\r\n\n");
    }

    #[test]
    fn logical_line_navigation_preserves_preferred_scalar_column() {
        let mut doc = draft("αβγ\r\nz\rwxyz\n");
        doc.select(4, 4).unwrap();
        doc.move_caret(Motion::NextLine, false);
        assert_eq!(doc.selection().range(), 9..9);
        doc.move_caret(Motion::NextLine, true);
        assert_eq!(doc.selection().anchor(), 9);
        assert_eq!(doc.selection().caret(), 12);
        assert_eq!(doc.selected_text(), "\rwx");
        doc.move_caret(Motion::NextLine, false);
        assert_eq!(doc.selection().caret(), doc.text().len());
        doc.move_caret(Motion::PreviousLine, false);
        assert_eq!(doc.selection().caret(), 12);
        doc.move_caret(Motion::LineEnd, false);
        assert_eq!(doc.selection().caret(), 14);
        doc.move_caret(Motion::LineStart, true);
        assert!(doc.selection().reversed());
        assert_eq!(doc.selected_text(), "wxyz");
        doc.move_caret(Motion::DocumentStart, false);
        assert_eq!(doc.selection().range(), 0..0);
    }

    #[test]
    fn utf16_interfaces_exclude_bom_and_reject_partial_surrogates_or_crlf() {
        let doc = draft("\u{feff}a🦊\r\nβ");
        // byte: 0 1[fox bytes 1..5] 5 6[CR|LF] 7 9.
        for (utf16, byte) in [(0, 0), (1, 1), (3, 5), (5, 7), (6, 9)] {
            assert_eq!(doc.utf16_to_byte(utf16), Ok(byte));
            assert_eq!(doc.byte_to_utf16(byte), Ok(utf16));
        }
        for offset in [2, 4, 7] {
            assert_eq!(doc.utf16_to_byte(offset), Err(DraftError::InvalidRange));
        }
        for byte in [2, 3, 4, 6, 8, 10] {
            assert_eq!(doc.byte_to_utf16(byte), Err(DraftError::InvalidRange));
        }
    }

    #[test]
    fn byte_limit_applies_to_exact_bytes_and_failed_edits_are_atomic() {
        assert_eq!(
            TextDraft::from_bytes(&[0xff]).err(),
            Some(DraftError::InvalidUtf8)
        );
        let exact = format!("{BOM}{}", "x".repeat(MAX_DRAFT_BYTES - BOM.len()));
        let mut doc = draft(&exact);
        doc.select(1, 0).unwrap();
        assert_eq!(doc.insert("é"), Err(DraftError::TooLarge));
        assert_eq!(doc.selection().anchor(), 1);
        assert_eq!(doc.selection().caret(), 0);
        assert_eq!(doc.exact_bytes(), exact.as_bytes());
        assert!(!doc.undo());
        assert_eq!(doc.replace(2..0, "bad"), Err(DraftError::InvalidRange));
        assert_eq!(
            doc.replace(0..usize::MAX, "bad"),
            Err(DraftError::InvalidRange)
        );
        doc.insert("b").unwrap();
        assert_eq!(doc.exact_bytes().len(), MAX_DRAFT_BYTES);
        assert!(doc.undo());
        assert_eq!(doc.exact_bytes(), exact.as_bytes());
        assert_eq!(
            TextDraft::from_bytes(&vec![b'x'; MAX_DRAFT_BYTES + 1]).err(),
            Some(DraftError::TooLarge)
        );
    }

    #[test]
    fn history_is_bounded_and_editing_after_undo_invalidates_redo() {
        let mut doc = draft("");
        for _ in 0..20 {
            doc.insert("x").unwrap();
        }
        for _ in 0..HISTORY_LIMIT {
            assert!(doc.undo());
        }
        assert!(!doc.undo());
        assert_eq!(doc.text(), "xxxx");
        assert!(doc.redo());
        assert_eq!(doc.text(), "xxxxx");
        doc.insert("!").unwrap();
        assert!(!doc.redo());
        assert_eq!(doc.text(), "xxxxx!");
        assert!(doc.undo());
        assert_eq!(doc.text(), "xxxxx");
    }

    #[test]
    fn exact_unicode_scalars_are_not_normalized_or_claimed_as_graphemes() {
        let mut doc = draft("e\u{301} famille👨‍👩‍👧‍👦");
        let original = doc.exact_bytes().to_vec();
        doc.move_caret(Motion::NextScalar, false);
        assert_eq!(doc.selection().caret(), 1);
        doc.move_caret(Motion::NextScalar, true);
        assert_eq!(doc.selected_text(), "\u{301}");
        doc.insert("").unwrap();
        assert!(doc.undo());
        assert_eq!(doc.exact_bytes(), original);
    }
}
