//! Pure logical line mapping and vertical viewport planning for the
//! exact draft. Horizontal geometry is entirely a presentation concern.
use super::{LineBreak, TextDraft, boundary};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LineSpan {
    /// Editable body bytes for the row, excluding its physical terminator.
    pub content: Range<usize>,
    /// Editable body bytes of the exact physical terminator, if any.
    pub terminator: Range<usize>,
    pub ending: Option<LineBreak>,
}

#[derive(Clone, Copy)]
struct Separator {
    start: u32,
    ending: LineBreak,
}

impl Separator {
    fn end(self) -> usize {
        self.start as usize
            + match self.ending {
                LineBreak::CrLf => 2,
                LineBreak::Lf | LineBreak::Cr => 1,
            }
    }
}

/// Immutable logical projection of one draft content generation. Dropping
/// or retaining a map never authorizes editing; use checked indexes only.
pub struct LineMap {
    generation: Arc<()>,
    body_len: usize,
    separators: Vec<Separator>,
}

impl TextDraft {
    /// O(document bytes), only on the exact bounded body. One compact record
    /// per real separator, even at the 64 KiB worst case.
    pub fn line_map(&self) -> LineMap {
        let body = self.text().as_bytes();
        let mut byte = 0;
        let mut separators = Vec::new();
        while let Some(&ch) = body.get(byte) {
            let ending = match ch {
                b'\r' if body.get(byte + 1) == Some(&b'\n') => LineBreak::CrLf,
                b'\r' => LineBreak::Cr,
                b'\n' => LineBreak::Lf,
                _ => {
                    byte += 1;
                    continue;
                }
            };
            // All indexes are within the draft's 64 KiB exact-size cap.
            let separator = Separator {
                start: byte as u32,
                ending,
            };
            byte = separator.end();
            separators.push(separator);
        }
        LineMap {
            generation: self.generation.clone(),
            body_len: body.len(),
            separators,
        }
    }
}

impl LineMap {
    /// Fresh after content updates, Undo or Redo; selection alone does not
    /// invalidate geometry. A different draft never matches even if equal.
    pub fn is_current(&self, draft: &TextDraft) -> bool {
        Arc::ptr_eq(&self.generation, &draft.generation)
    }

    /// Includes the sole empty row or the empty final row after a separator.
    pub fn line_count(&self) -> usize {
        self.separators.len() + 1
    }

    pub fn line(&self, index: usize) -> Option<LineSpan> {
        if index >= self.line_count() {
            return None;
        }
        let start = if index == 0 {
            0
        } else {
            self.separators[index - 1].end()
        };
        match self.separators.get(index).copied() {
            Some(sep) => Some(LineSpan {
                content: start..sep.start as usize,
                terminator: sep.start as usize..sep.end(),
                ending: Some(sep.ending),
            }),
            None => Some(LineSpan {
                content: start..self.body_len,
                terminator: self.body_len..self.body_len,
                ending: None,
            }),
        }
    }

    /// Read the exact body slice for shaping (no terminator, no BOM).
    pub fn line_text<'doc>(&self, draft: &'doc TextDraft, index: usize) -> Option<&'doc str> {
        if !self.is_current(draft) {
            return None;
        }
        draft.text().get(self.line(index)?.content)
    }

    /// Locate a checked document caret in O(log line count).
    /// At a separator's beginning the caret is at the previous row's end;
    /// after the entire separator it is at the next row's beginning.
    pub fn caret_line(&self, draft: &TextDraft, byte: usize) -> Option<(usize, usize)> {
        if !self.is_current(draft) || !boundary(draft.text(), byte) {
            return None;
        }
        let row = self.separators.partition_point(|sep| sep.end() <= byte);
        let span = self.line(row)?;
        Some((row, byte - span.content.start))
    }

    /// Validate a line-local byte offset supplied by a *shaped* hit test.
    /// The model never converts horizontal pixels or scalar columns to x.
    pub fn caret_from_shaped_byte(
        &self,
        draft: &TextDraft,
        index: usize,
        line_byte: usize,
    ) -> Option<usize> {
        if !self.is_current(draft) {
            return None;
        }
        let content = self.line(index)?.content;
        let offset = content.start.checked_add(line_byte)?;
        (offset <= content.end && boundary(draft.text(), offset)).then_some(offset)
    }

    /// A requested logical row may be retained when viewport metrics change,
    /// but must be supplied for this map and in range; no guessing by x.
    pub fn viewport(
        &self,
        row_height: f64,
        viewport_height: f64,
        offset: f64,
        requested_sticky_line: Option<usize>,
    ) -> Result<LineViewport, ViewportError> {
        if !offset.is_finite() {
            return Err(ViewportError::InvalidMetrics);
        }
        if requested_sticky_line.is_some_and(|row| row >= self.line_count()) {
            return Err(ViewportError::InvalidLine);
        }
        let mut view = LineViewport {
            generation: self.generation.clone(),
            row_height,
            viewport_height,
            offset,
            sticky_line: requested_sticky_line,
        };
        view.check_metrics(self, row_height, viewport_height)?;
        view.clamp_and_reveal(self);
        Ok(view)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewportError {
    InvalidMetrics,
    InvalidLine,
    StaleMap,
}

pub struct LineViewport {
    generation: Arc<()>,
    row_height: f64,
    viewport_height: f64,
    offset: f64,
    sticky_line: Option<usize>,
}

impl LineViewport {
    pub fn offset(&self) -> f64 {
        self.offset
    }

    pub fn sticky_line(&self) -> Option<usize> {
        self.sticky_line
    }

    fn require_current(&self, map: &LineMap) -> Result<(), ViewportError> {
        if Arc::ptr_eq(&self.generation, &map.generation) {
            Ok(())
        } else {
            Err(ViewportError::StaleMap)
        }
    }

    fn check_metrics(
        &self,
        map: &LineMap,
        row_height: f64,
        viewport_height: f64,
    ) -> Result<(), ViewportError> {
        if !row_height.is_finite()
            || row_height <= 0.0
            || !viewport_height.is_finite()
            || viewport_height < 0.0
            || !(map.line_count() as f64 * row_height).is_finite()
        {
            return Err(ViewportError::InvalidMetrics);
        }
        Ok(())
    }

    fn content_height(&self, map: &LineMap) -> f64 {
        map.line_count() as f64 * self.row_height
    }

    fn clamp_and_reveal(&mut self, map: &LineMap) {
        let height = self.content_height(map);
        let mut max = (height - self.viewport_height).max(0.0);
        if self.viewport_height > 0.0 && max == height {
            // A positive but subpixel viewport can be below one ULP at
            // document height. Keep its top inside the last content row.
            max = height.next_down().max(0.0);
        }
        self.offset = self.offset.clamp(0.0, max);
        if self.viewport_height == 0.0 {
            return;
        }
        if let Some(row) = self.sticky_line {
            let top = row as f64 * self.row_height;
            let bottom = (row + 1) as f64 * self.row_height;
            if self.viewport_height < self.row_height || top < self.offset {
                self.offset = top;
            } else if bottom > self.offset + self.viewport_height {
                self.offset = bottom - self.viewport_height;
            }
            self.offset = self.offset.clamp(0.0, max);
        }
    }

    /// Manual scrolling clears the sticky line so the viewport doesn't snap
    /// back while the user is inspecting elsewhere.
    pub fn scroll_to(&mut self, map: &LineMap, offset: f64) -> Result<(), ViewportError> {
        self.require_current(map)?;
        if !offset.is_finite() {
            return Err(ViewportError::InvalidMetrics);
        }
        self.offset = offset;
        self.sticky_line = None;
        self.clamp_and_reveal(map);
        Ok(())
    }

    pub fn reveal(&mut self, map: &LineMap, line: usize) -> Result<(), ViewportError> {
        self.require_current(map)?;
        if line >= map.line_count() {
            return Err(ViewportError::InvalidLine);
        }
        self.sticky_line = Some(line);
        self.clamp_and_reveal(map);
        Ok(())
    }

    pub fn resize(
        &mut self,
        map: &LineMap,
        row_height: f64,
        viewport_height: f64,
    ) -> Result<(), ViewportError> {
        self.require_current(map)?;
        self.check_metrics(map, row_height, viewport_height)?;
        self.row_height = row_height;
        self.viewport_height = viewport_height;
        self.clamp_and_reveal(map);
        Ok(())
    }

    /// Half-open logical rows intersecting the clipped viewport. With a hidden
    /// (zero-height) viewport there are no visible rows, even at an offset.
    pub fn visible_rows(&self, map: &LineMap) -> Result<Range<usize>, ViewportError> {
        self.require_current(map)?;
        let start = ((self.offset / self.row_height).floor() as usize).min(map.line_count());
        if self.viewport_height == 0.0 {
            return Ok(start..start);
        }
        let bottom = (self.offset + self.viewport_height).min(self.content_height(map));
        let least = (start + 1).min(map.line_count());
        let end = ((bottom / self.row_height).ceil() as usize).clamp(least, map.line_count());
        Ok(start..end)
    }

    /// Logical row hit by a vertical viewport-local position, not a text hit.
    pub fn line_for_y(&self, map: &LineMap, y: f64) -> Result<Option<usize>, ViewportError> {
        self.require_current(map)?;
        if !y.is_finite() || y < 0.0 || y >= self.viewport_height {
            return Ok(None);
        }
        let height = self.content_height(map);
        if y >= height - self.offset {
            return Ok(None);
        }
        let position = (self.offset + y).min(height.next_down());
        let row = (position / self.row_height).floor() as usize;
        Ok((row < map.line_count()).then_some(row))
    }

    /// The row's y relative to the top of the viewport; callers must clip.
    pub fn y_for_line(&self, map: &LineMap, row: usize) -> Result<f64, ViewportError> {
        self.require_current(map)?;
        if row >= map.line_count() {
            return Err(ViewportError::InvalidLine);
        }
        Ok(row as f64 * self.row_height - self.offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_draft_buffer::{DraftError, MAX_DRAFT_BYTES};

    fn doc(text: &str) -> TextDraft {
        TextDraft::from_bytes(text.as_bytes()).unwrap()
    }

    #[test]
    fn indexed_rows_partition_exact_mixed_body_and_keep_final_empty_row() {
        let draft = doc("\u{feff}a\r\nβ\rc\n\r");
        let map = draft.line_map();
        assert_eq!(map.line_count(), 5);
        assert_eq!(
            (0..map.line_count())
                .map(|i| map.line(i).unwrap())
                .collect::<Vec<_>>(),
            [
                LineSpan {
                    content: 0..1,
                    terminator: 1..3,
                    ending: Some(LineBreak::CrLf)
                },
                LineSpan {
                    content: 3..5,
                    terminator: 5..6,
                    ending: Some(LineBreak::Cr)
                },
                LineSpan {
                    content: 6..7,
                    terminator: 7..8,
                    ending: Some(LineBreak::Lf)
                },
                LineSpan {
                    content: 8..8,
                    terminator: 8..9,
                    ending: Some(LineBreak::Cr)
                },
                LineSpan {
                    content: 9..9,
                    terminator: 9..9,
                    ending: None
                },
            ],
        );
        assert_eq!(
            (0..map.line_count())
                .map(|i| map.line_text(&draft, i).unwrap())
                .collect::<Vec<_>>(),
            ["a", "β", "c", "", ""],
        );
        assert_eq!(map.line(5), None);
        assert_eq!(map.caret_line(&draft, 1), Some((0, 1)));
        assert_eq!(map.caret_line(&draft, 2), None);
        assert_eq!(map.caret_line(&draft, 3), Some((1, 0)));
        assert_eq!(map.caret_line(&draft, 4), None);
        assert_eq!(map.caret_line(&draft, 5), Some((1, 2)));
        assert_eq!(map.caret_line(&draft, 9), Some((4, 0)));
    }

    #[test]
    fn empty_and_no_final_newline_do_not_create_implicit_terminators() {
        for text in ["", "\u{feff}", "β", "\u{feff}β"] {
            let draft = doc(text);
            let map = draft.line_map();
            let bytes = draft.text().len();
            assert_eq!(map.line_count(), 1);
            assert_eq!(
                map.line(0),
                Some(LineSpan {
                    content: 0..bytes,
                    terminator: bytes..bytes,
                    ending: None
                })
            );
            assert_eq!(map.caret_line(&draft, bytes), Some((0, bytes)));
        }
        for text in ["\r", "\n", "\r\n"] {
            let draft = doc(text);
            let map = draft.line_map();
            assert_eq!(map.line_count(), 2);
            assert_eq!(map.line_text(&draft, 1), Some(""));
            assert_eq!(map.line(0).unwrap().terminator, 0..text.len());
        }
    }

    #[test]
    fn shaped_hit_bytes_are_validated_not_inferred() {
        let draft = doc("a\r\n🦊x\n");
        let map = draft.line_map();
        assert_eq!(map.caret_from_shaped_byte(&draft, 1, 0), Some(3));
        assert_eq!(map.caret_from_shaped_byte(&draft, 1, 1), None);
        assert_eq!(map.caret_from_shaped_byte(&draft, 1, 4), Some(7));
        assert_eq!(map.caret_from_shaped_byte(&draft, 1, 5), Some(8));
        assert_eq!(map.caret_from_shaped_byte(&draft, 1, 6), None);
        assert_eq!(map.caret_from_shaped_byte(&draft, 1, usize::MAX), None);
        assert_eq!(map.caret_from_shaped_byte(&draft, 2, 0), Some(9));
        assert_eq!(map.caret_from_shaped_byte(&draft, 3, 0), None);
    }

    #[test]
    fn selection_or_noop_keeps_line_generation_but_edit_undo_redo_or_other_draft_do_not() {
        let mut draft = doc("first\r\nsecond");
        let original = draft.line_map();
        let mut view = original.viewport(20.0, 21.0, 0.0, None).unwrap();
        draft.select(4, 0).unwrap();
        assert!(original.is_current(&draft));
        assert_eq!(draft.replace(5..6, ""), Err(DraftError::InvalidRange));
        assert!(original.is_current(&draft));
        draft.replace(0..5, "first").unwrap();
        assert!(original.is_current(&draft));
        let same_bytes_other = doc("first\r\nsecond");
        assert!(!original.is_current(&same_bytes_other));
        draft.replace(0..5, "first\nextra").unwrap();
        let edited = draft.line_map();
        assert_eq!(edited.line_count(), 3);
        assert!(!original.is_current(&draft));
        assert_eq!(original.line_text(&draft, 0), None);
        assert_eq!(original.caret_from_shaped_byte(&draft, 0, 0), None);
        assert_eq!(view.reveal(&edited, 2), Err(ViewportError::StaleMap));
        assert_eq!(view.visible_rows(&edited), Err(ViewportError::StaleMap));
        assert!(draft.undo());
        let same_bytes_new_epoch = draft.line_map();
        assert_eq!(same_bytes_new_epoch.line_count(), 2);
        assert!(!original.is_current(&draft));
        assert!(!edited.is_current(&draft));
        assert!(draft.redo());
        assert!(!edited.is_current(&draft));
        assert!(!same_bytes_new_epoch.is_current(&draft));
    }

    #[test]
    fn partial_visibility_tiny_viewport_and_sticky_line_resizes() {
        let draft = doc("a\rb\rc\rd\re");
        let map = draft.line_map();
        let mut view = map.viewport(20.0, 25.0, 13.0, None).unwrap();
        assert_eq!(view.visible_rows(&map), Ok(0..2));
        assert_eq!(view.y_for_line(&map, 0), Ok(-13.0));
        assert_eq!(view.y_for_line(&map, 1), Ok(7.0));
        assert_eq!(view.line_for_y(&map, 0.0), Ok(Some(0)));
        assert_eq!(view.line_for_y(&map, 7.0), Ok(Some(1)));
        assert_eq!(view.line_for_y(&map, 25.0), Ok(None));
        view.reveal(&map, 3).unwrap();
        assert_eq!(view.offset(), 55.0);
        assert_eq!(view.visible_rows(&map), Ok(2..4));
        assert_eq!(view.sticky_line(), Some(3));
        view.resize(&map, 18.5, 0.25).unwrap();
        assert_eq!(view.offset(), 55.5);
        assert_eq!(view.visible_rows(&map), Ok(3..4));
        assert_eq!(view.line_for_y(&map, 0.1), Ok(Some(3)));
        view.resize(&map, 18.5, 0.0).unwrap();
        assert!(view.visible_rows(&map).unwrap().is_empty());
        assert_eq!(view.line_for_y(&map, 0.0), Ok(None));
        view.resize(&map, 18.5, 0.25).unwrap();
        assert_eq!(view.sticky_line(), Some(3));
        assert_eq!(view.offset(), 55.5);
        view.scroll_to(&map, -1.0).unwrap();
        assert_eq!(view.offset(), 0.0);
        assert_eq!(view.sticky_line(), None);
        view.scroll_to(&map, 1e9).unwrap();
        assert_eq!(view.offset(), 92.25);
        assert_eq!(view.visible_rows(&map), Ok(4..5));
        let before = view.offset();
        assert_eq!(view.reveal(&map, 5), Err(ViewportError::InvalidLine));
        assert_eq!(view.offset(), before);
    }

    #[test]
    fn generous_viewport_and_nonfinite_inputs_are_checked() {
        let draft = doc("a\rb");
        let map = draft.line_map();
        assert_eq!(
            map.viewport(0.0, 0.0, 0.0, None).err(),
            Some(ViewportError::InvalidMetrics)
        );
        assert_eq!(
            map.viewport(1.0, -1.0, 0.0, None).err(),
            Some(ViewportError::InvalidMetrics)
        );
        assert_eq!(
            map.viewport(1.0, 80.0, f64::INFINITY, None).err(),
            Some(ViewportError::InvalidMetrics)
        );
        assert_eq!(
            map.viewport(f64::MAX, 80.0, 0.0, None).err(),
            Some(ViewportError::InvalidMetrics)
        );
        assert_eq!(
            map.viewport(1.0, 80.0, 0.0, Some(9)).err(),
            Some(ViewportError::InvalidLine)
        );
        let mut view = map.viewport(10.0, 80.0, 2.0, Some(1)).unwrap();
        assert_eq!(view.offset(), 0.0);
        assert_eq!(view.visible_rows(&map), Ok(0..2));
        assert_eq!(view.line_for_y(&map, 21.0), Ok(None));
        assert_eq!(
            view.resize(&map, f64::NAN, 1.0),
            Err(ViewportError::InvalidMetrics)
        );
        assert_eq!(
            view.scroll_to(&map, f64::NAN),
            Err(ViewportError::InvalidMetrics)
        );
        assert_eq!(view.visible_rows(&map), Ok(0..2));
        // Fractional viewport math does not hide a row just because adding
        // its minuscule height to a nonzero offset rounds back to the offset.
        let tiny = map.viewport(32.0, 1e-200, 1e100, None).unwrap();
        assert_eq!(tiny.visible_rows(&map), Ok(1..2));
        assert_eq!(tiny.line_for_y(&map, 0.0), Ok(Some(1)));
    }

    #[test]
    fn maximum_budget_sparse_and_dense_line_maps_stay_exact() {
        let single_line = doc(&"β".repeat(MAX_DRAFT_BYTES / 2));
        let one = single_line.line_map();
        assert_eq!(one.line_count(), 1);
        assert_eq!(one.line(0).unwrap().content, 0..MAX_DRAFT_BYTES);

        let all_breaks = doc(&"\n".repeat(MAX_DRAFT_BYTES));
        let dense = all_breaks.line_map();
        assert_eq!(dense.line_count(), MAX_DRAFT_BYTES + 1);
        assert_eq!(
            dense.line(MAX_DRAFT_BYTES).unwrap().content,
            MAX_DRAFT_BYTES..MAX_DRAFT_BYTES
        );
        // Sweep every index and actual rendered row slice using the same
        // worst-case document. No timing threshold tied to the host.
        for byte in 0..=MAX_DRAFT_BYTES {
            assert_eq!(dense.caret_line(&all_breaks, byte), Some((byte, 0)));
            assert_eq!(dense.line_text(&all_breaks, byte), Some(""));
        }
        let view = dense
            .viewport(18.0, 0.5, 0.0, Some(MAX_DRAFT_BYTES))
            .unwrap();
        assert_eq!(
            view.visible_rows(&dense),
            Ok(MAX_DRAFT_BYTES..MAX_DRAFT_BYTES + 1)
        );
    }
}
