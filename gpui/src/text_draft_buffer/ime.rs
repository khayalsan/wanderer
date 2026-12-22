//! Inert IME composition model. A transient projected document never changes
//! the exact draft. A caller must distinguish an actual committed input event
//! before proposing it; this module cannot recognize native callbacks.
use super::{DraftError, MAX_DRAFT_BYTES, TextDraft, boundary, strict_utf16_to_byte};
use std::{ops::Range, sync::Arc};

/// An identity for the current input focus, not a request or native handle.
pub struct FocusToken(Arc<()>);

/// An identity for one checked, frozen preedit range.
pub struct CompositionToken(Arc<()>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Utf16Selection {
    pub anchor: usize,
    pub caret: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImeError {
    Stale,
    WrongSequence,
    AlreadyComposing,
    NotComposing,
    BadRange,
    TooLarge,
    EmptyCommit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Update {
    Projected,
    Canceled,
}

/// Exact projected body, without the original BOM. This is for presentation
/// and native query adapters only; exporting/saving must use the draft.
pub struct Projection {
    text: String,
    marked: Range<usize>,
    selection: Utf16Selection,
}

impl Projection {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn marked_utf16(&self) -> Range<usize> {
        self.marked.clone()
    }

    pub fn selection_utf16(&self) -> Utf16Selection {
        self.selection
    }

    pub fn text_for_utf16(&self, range: Range<usize>) -> Result<&str, ImeError> {
        Ok(&self.text[as_byte_range(&self.text, range)?])
    }

    pub fn utf16_to_byte(&self, offset: usize) -> Result<usize, ImeError> {
        valid_offset(&self.text, offset)
    }
}

struct Active {
    nonce: Arc<()>,
    content: Arc<()>,
    selection: Arc<()>,
    range: Range<usize>,
    sequence: u64,
    projection: Option<Projection>,
    pending: Option<PendingCommit>,
}

struct PendingCommit {
    nonce: Arc<()>,
    finalized: String,
}

/// One-use confirmation bound to exact focus, draft and preedit revision.
/// This is not serialization, native provenance or filesystem authority.
pub struct PreparedCommit {
    focus: Arc<()>,
    composition: Arc<()>,
    sequence: u64,
    proposal: Arc<()>,
}

/// Owns one transient composition. Not tied to UI or filesystem state.
#[derive(Default)]
pub struct ImeOverlay {
    focus: Option<Arc<()>>,
    active: Option<Active>,
}

impl ImeOverlay {
    /// Establish a fresh input lifetime and discard any old preedit. The
    /// caller must issue this on actual focus entry, not use it as recovery.
    pub fn focus(&mut self) -> FocusToken {
        let id = Arc::new(());
        self.active = None;
        self.focus = Some(id.clone());
        FocusToken(id)
    }

    pub fn blur(&mut self, focus: &FocusToken) -> bool {
        if !self.same_focus(focus) {
            return false;
        }
        self.active = None;
        self.focus = None;
        true
    }

    /// Validate an explicit range in committed body UTF-16, or freeze the
    /// current directional selection's ordered byte range. No bytes change.
    pub fn begin(
        &mut self,
        draft: &TextDraft,
        focus: &FocusToken,
        replace_utf16: Option<Range<usize>>,
    ) -> Result<CompositionToken, ImeError> {
        if !self.same_focus(focus) {
            return Err(ImeError::Stale);
        }
        if self.active.is_some() {
            return Err(ImeError::AlreadyComposing);
        }
        let range = replace_utf16
            .map(|range| as_byte_range(draft.text(), range))
            .transpose()?
            .unwrap_or_else(|| draft.selection().range());
        let nonce = Arc::new(());
        self.active = Some(Active {
            nonce: nonce.clone(),
            content: draft.generation.clone(),
            selection: draft.selection_generation.clone(),
            range,
            sequence: 0,
            projection: None,
            pending: None,
        });
        Ok(CompositionToken(nonce))
    }

    /// Update numbers start at 1 and must arrive in exact order. Refusal does
    /// not advance the sequence. An empty update cancels, never deletes.
    /// The new selection is relative to the inserted preedit UTF-16.
    pub fn update(
        &mut self,
        draft: &TextDraft,
        focus: &FocusToken,
        token: &CompositionToken,
        sequence: u64,
        preedit: &str,
        selected: Option<Utf16Selection>,
    ) -> Result<Update, ImeError> {
        let active = self.current(draft, focus, token)?;
        if active.sequence.checked_add(1) != Some(sequence) {
            return Err(ImeError::WrongSequence);
        }
        if preedit.is_empty() {
            self.active = None;
            return Ok(Update::Canceled);
        }
        let projection = project(draft, &active.range, preedit, selected)?;
        let active = self.active.as_mut().ok_or(ImeError::NotComposing)?;
        active.sequence = sequence;
        active.projection = Some(projection);
        active.pending = None;
        Ok(Update::Projected)
    }

    pub fn projection(
        &self,
        draft: &TextDraft,
        focus: &FocusToken,
        token: &CompositionToken,
    ) -> Result<Option<&Projection>, ImeError> {
        Ok(self.current(draft, focus, token)?.projection.as_ref())
    }

    /// Discard the exact current composition, even if its draft is stale.
    /// A late cancellation from another focus/composition has no side effect.
    pub fn cancel(&mut self, focus: &FocusToken, token: &CompositionToken) -> bool {
        if !self.same_focus(focus)
            || !self
                .active
                .as_ref()
                .is_some_and(|item| Arc::ptr_eq(&item.nonce, &token.0))
        {
            return false;
        }
        self.active = None;
        true
    }

    /// Propose a distinct explicitly committed, nonempty payload after an
    /// accepted preedit. The caller supplies final text from a proven commit,
    /// never an empty/marked/blur callback and never the display projection.
    /// The ticket must be consumed while this exact generation is current.
    pub fn prepare_commit(
        &mut self,
        draft: &TextDraft,
        focus: &FocusToken,
        token: &CompositionToken,
        sequence: u64,
        finalized: &str,
    ) -> Result<PreparedCommit, ImeError> {
        let active = self.current(draft, focus, token)?;
        if active.projection.is_none() {
            return Err(ImeError::NotComposing);
        }
        if active.sequence.checked_add(1) != Some(sequence) {
            return Err(ImeError::WrongSequence);
        }
        if finalized.is_empty() {
            return Err(ImeError::EmptyCommit);
        }
        check_size(draft, &active.range, finalized)?;
        // The opaque ticket carries no bytes; the one live proposal stores
        // them here. Preparing a different confirmation supersedes this one.
        let proposal = Arc::new(());
        self.active.as_mut().ok_or(ImeError::NotComposing)?.pending = Some(PendingCommit {
            nonce: proposal.clone(),
            finalized: finalized.to_owned(),
        });
        Ok(PreparedCommit {
            focus: focus.0.clone(),
            composition: token.0.clone(),
            sequence,
            proposal,
        })
    }

    /// Consume the exact current ticket and perform one bounded draft edit.
    /// If it changes text, a single Undo restores the committed original.
    pub fn commit(
        &mut self,
        draft: &mut TextDraft,
        commit: PreparedCommit,
    ) -> Result<(), ImeError> {
        let active = self.current(
            draft,
            &FocusToken(commit.focus),
            &CompositionToken(commit.composition),
        )?;
        if active.sequence.checked_add(1) != Some(commit.sequence) {
            return Err(ImeError::WrongSequence);
        }
        if active.projection.is_none() {
            return Err(ImeError::NotComposing);
        }
        let pending = active
            .pending
            .as_ref()
            .filter(|item| Arc::ptr_eq(&item.nonce, &commit.proposal))
            .ok_or(ImeError::Stale)?;
        draft
            .replace(active.range.clone(), &pending.finalized)
            .map_err(|error| match error {
                DraftError::TooLarge => ImeError::TooLarge,
                _ => ImeError::BadRange,
            })?;
        self.active = None;
        Ok(())
    }

    fn same_focus(&self, focus: &FocusToken) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|id| Arc::ptr_eq(id, &focus.0))
    }

    fn current(
        &self,
        draft: &TextDraft,
        focus: &FocusToken,
        token: &CompositionToken,
    ) -> Result<&Active, ImeError> {
        if !self.same_focus(focus) {
            return Err(ImeError::Stale);
        }
        let active = self.active.as_ref().ok_or(ImeError::NotComposing)?;
        if !Arc::ptr_eq(&active.nonce, &token.0)
            || !Arc::ptr_eq(&active.content, &draft.generation)
            || !Arc::ptr_eq(&active.selection, &draft.selection_generation)
        {
            return Err(ImeError::Stale);
        }
        Ok(active)
    }
}

fn valid_offset(text: &str, utf16: usize) -> Result<usize, ImeError> {
    strict_utf16_to_byte(text, utf16).map_err(|_| ImeError::BadRange)
}

fn as_byte_range(text: &str, range: Range<usize>) -> Result<Range<usize>, ImeError> {
    if range.start > range.end {
        return Err(ImeError::BadRange);
    }
    Ok(valid_offset(text, range.start)?..valid_offset(text, range.end)?)
}

fn check_size(draft: &TextDraft, range: &Range<usize>, inserted: &str) -> Result<usize, ImeError> {
    // Range is frozen from strict boundaries of the same draft generation.
    (draft.exact_bytes().len() - range.len())
        .checked_add(inserted.len())
        .filter(|&len| len <= MAX_DRAFT_BYTES)
        .ok_or(ImeError::TooLarge)
}

fn project(
    draft: &TextDraft,
    range: &Range<usize>,
    preedit: &str,
    selected: Option<Utf16Selection>,
) -> Result<Projection, ImeError> {
    let size = check_size(draft, range, preedit)?;
    let relative = if let Some(selected) = selected {
        (
            valid_offset(preedit, selected.anchor)?,
            valid_offset(preedit, selected.caret)?,
        )
    } else {
        (preedit.len(), preedit.len())
    };
    let mut text = String::with_capacity(size - draft.prefix);
    text.push_str(&draft.text()[..range.start]);
    text.push_str(preedit);
    text.push_str(&draft.text()[range.end..]);
    let begin = range.start;
    let end = begin + preedit.len();
    let anchor = begin + relative.0;
    let caret = begin + relative.1;
    // An insertion next to CR or LF can form a CRLF across the seam.
    // No projected range may present that invalid interior to a platform.
    if [begin, end, anchor, caret]
        .into_iter()
        .any(|index| !boundary(&text, index))
    {
        return Err(ImeError::BadRange);
    }
    let to_utf16 = |byte| text[..byte].encode_utf16().count();
    Ok(Projection {
        marked: to_utf16(begin)..to_utf16(end),
        selection: Utf16Selection {
            anchor: to_utf16(anchor),
            caret: to_utf16(caret),
        },
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str) -> TextDraft {
        TextDraft::new(text.to_owned()).unwrap()
    }

    #[test]
    fn exact_multiline_projection_and_one_explicit_undoable_commit() {
        let original = "\u{feff}A🦊\r\nB\rlast";
        let mut text = draft(original);
        text.select(5, 1).unwrap();
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        let token = ime.begin(&text, &focus, None).unwrap();
        assert!(ime.projection(&text, &focus, &token).unwrap().is_none());
        let selection = Utf16Selection {
            anchor: 3,
            caret: 1,
        };
        assert_eq!(
            ime.update(&text, &focus, &token, 1, "漢📦\n字", Some(selection)),
            Ok(Update::Projected)
        );
        let preedit = ime.projection(&text, &focus, &token).unwrap().unwrap();
        assert_eq!(preedit.text(), "A漢📦\n字\r\nB\rlast");
        assert_eq!(preedit.marked_utf16(), 1..6);
        assert_eq!(
            preedit.selection_utf16(),
            Utf16Selection {
                anchor: 4,
                caret: 2
            }
        );
        assert_eq!(preedit.text_for_utf16(1..6), Ok("漢📦\n字"));
        assert_eq!(preedit.utf16_to_byte(3), Err(ImeError::BadRange)); // box surrogate
        assert_eq!(preedit.utf16_to_byte(7), Err(ImeError::BadRange)); // CRLF
        assert_eq!(preedit.text_for_utf16(7..8), Err(ImeError::BadRange));
        assert_eq!(text.exact_bytes(), original.as_bytes());
        assert!(!text.undo());
        let commit = ime
            .prepare_commit(&text, &focus, &token, 2, "かな\r\n済")
            .unwrap();
        assert_eq!(ime.commit(&mut text, commit), Ok(()));
        assert_eq!(
            text.exact_bytes(),
            "\u{feff}Aかな\r\n済\r\nB\rlast".as_bytes()
        );
        assert_eq!(
            ime.projection(&text, &focus, &token).err(),
            Some(ImeError::NotComposing)
        );
        assert!(text.undo());
        assert_eq!(text.exact_bytes(), original.as_bytes());
        assert!(text.selection().reversed());
        assert_eq!(text.selected_text(), "🦊");
        assert!(!text.undo());
    }

    #[test]
    fn update_and_commit_order_is_exact_and_old_tickets_cannot_win() {
        let mut text = draft("A");
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        let token = ime.begin(&text, &focus, None).unwrap();
        assert_eq!(
            ime.prepare_commit(&text, &focus, &token, 1, "Q").err(),
            Some(ImeError::NotComposing)
        );
        assert_eq!(
            ime.update(&text, &focus, &token, 2, "two", None),
            Err(ImeError::WrongSequence)
        );
        assert_eq!(
            ime.update(&text, &focus, &token, 1, "one", None),
            Ok(Update::Projected)
        );
        assert_eq!(
            ime.update(&text, &focus, &token, 1, "late", None),
            Err(ImeError::WrongSequence)
        );
        let old = ime
            .prepare_commit(&text, &focus, &token, 2, "discard")
            .unwrap();
        assert_eq!(
            ime.update(&text, &focus, &token, 2, "new", None),
            Ok(Update::Projected)
        );
        assert_eq!(ime.commit(&mut text, old), Err(ImeError::WrongSequence));
        let superseded = ime.prepare_commit(&text, &focus, &token, 3, "one").unwrap();
        let current = ime.prepare_commit(&text, &focus, &token, 3, "two").unwrap();
        assert_eq!(ime.commit(&mut text, superseded), Err(ImeError::Stale));
        assert_eq!(text.text(), "A");
        assert_eq!(ime.commit(&mut text, current), Ok(()));
        assert_eq!(text.text(), "twoA");
    }

    #[test]
    fn empty_updates_commit_refusal_and_explicit_cancel_never_delete_selection() {
        let mut text = draft("ab");
        text.select_all();
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        let token = ime.begin(&text, &focus, None).unwrap();
        ime.update(&text, &focus, &token, 1, "仮", None).unwrap();
        assert_eq!(
            ime.prepare_commit(&text, &focus, &token, 2, "").err(),
            Some(ImeError::EmptyCommit)
        );
        let saved = ime.prepare_commit(&text, &focus, &token, 2, "bad").unwrap();
        assert_eq!(
            ime.update(&text, &focus, &token, 2, "", None),
            Ok(Update::Canceled)
        );
        assert_eq!(ime.commit(&mut text, saved), Err(ImeError::NotComposing));
        let next = ime.begin(&text, &focus, None).unwrap();
        assert!(!ime.cancel(&focus, &token));
        assert!(ime.cancel(&focus, &next));
        assert_eq!(text.text(), "ab");
        assert_eq!(text.selected_text(), "ab");
        assert!(!text.undo());
    }

    #[test]
    fn focus_lifetimes_and_foreign_drafts_fail_closed() {
        let text = draft("cat");
        let same = draft("cat");
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        let token = ime.begin(&text, &focus, None).unwrap();
        assert_eq!(
            ime.update(&same, &focus, &token, 1, "他", None),
            Err(ImeError::Stale)
        );
        ime.update(&text, &focus, &token, 1, "他", None).unwrap();
        assert!(ime.blur(&focus));
        let newer = ime.focus();
        let choice = ime.begin(&text, &newer, None).unwrap();
        assert!(!ime.blur(&focus));
        assert_eq!(
            ime.update(&text, &newer, &token, 1, "late", None),
            Err(ImeError::Stale)
        );
        assert_eq!(
            ime.update(&text, &newer, &choice, 1, "live", None),
            Ok(Update::Projected)
        );
        assert!(!ime.cancel(&focus, &choice));
        assert_eq!(text.text(), "cat");
    }

    #[test]
    fn selection_aba_and_content_aba_do_not_revalidate_old_composition() {
        let mut text = draft("abc");
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        let token = ime.begin(&text, &focus, None).unwrap();
        text.select(0, 0).unwrap(); // true no-op is still current
        ime.update(&text, &focus, &token, 1, "a", None).unwrap();
        text.select(0, 1).unwrap();
        text.select(0, 0).unwrap();
        assert_eq!(
            ime.projection(&text, &focus, &token).err(),
            Some(ImeError::Stale)
        );
        assert!(ime.cancel(&focus, &token));
        let current = ime.begin(&text, &focus, None).unwrap();
        ime.update(&text, &focus, &current, 1, "b", None).unwrap();
        let staged = ime.prepare_commit(&text, &focus, &current, 2, "c").unwrap();
        text.insert("z").unwrap();
        assert!(text.undo());
        assert_eq!(text.text(), "abc");
        assert_eq!(ime.commit(&mut text, staged), Err(ImeError::Stale));
        assert_eq!(text.text(), "abc");
    }

    #[test]
    fn invalid_utf16_boundaries_do_not_mutate_or_advance_update() {
        let text = draft("A🦊\r\nB");
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        for bad in [2..3, 4..5, 8..8] {
            assert_eq!(
                ime.begin(&text, &focus, Some(bad)).err(),
                Some(ImeError::BadRange)
            );
        }
        let token = ime.begin(&text, &focus, Some(1..3)).unwrap();
        assert_eq!(
            ime.update(&text, &focus, &token, 1, "start", None),
            Ok(Update::Projected)
        );
        for invalid in [
            Utf16Selection {
                anchor: 1,
                caret: 2,
            }, // surrogate interior
            Utf16Selection {
                anchor: 3,
                caret: 0,
            }, // CRLF interior
            Utf16Selection {
                anchor: 99,
                caret: 2,
            },
        ] {
            assert_eq!(
                ime.update(&text, &focus, &token, 2, "🦊\r\n", Some(invalid)),
                Err(ImeError::BadRange)
            );
        }
        assert_eq!(
            ime.projection(&text, &focus, &token)
                .unwrap()
                .unwrap()
                .text(),
            "Astart\r\nB"
        );
        assert_eq!(
            ime.update(&text, &focus, &token, 2, "end", None),
            Ok(Update::Projected)
        );
        assert_eq!(text.text(), "A🦊\r\nB");
    }

    #[test]
    fn wrong_projected_crlf_seam_is_refused_but_explicit_final_text_can_join() {
        let mut text = draft("A\nB");
        text.select(1, 1).unwrap();
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        let token = ime.begin(&text, &focus, None).unwrap();
        assert_eq!(
            ime.update(&text, &focus, &token, 1, "\r", None),
            Err(ImeError::BadRange)
        );
        ime.update(&text, &focus, &token, 1, "仮", None).unwrap();
        let commit = ime.prepare_commit(&text, &focus, &token, 2, "\r").unwrap();
        ime.commit(&mut text, commit).unwrap();
        assert_eq!(text.text(), "A\r\nB");
        assert_eq!(text.selection().range(), 3..3);
        assert!(text.undo());
        assert_eq!(text.text(), "A\nB");
    }

    #[test]
    fn cap_includes_bom_for_projection_and_final_commit() {
        let exact = format!("\u{feff}{}", "x".repeat(MAX_DRAFT_BYTES - 3));
        let mut text = draft(&exact);
        text.select(0, 1).unwrap();
        let mut ime = ImeOverlay::default();
        let focus = ime.focus();
        let token = ime.begin(&text, &focus, None).unwrap();
        assert_eq!(
            ime.update(&text, &focus, &token, 1, "é", None),
            Err(ImeError::TooLarge)
        );
        assert_eq!(
            ime.update(&text, &focus, &token, 1, "y", None),
            Ok(Update::Projected)
        );
        assert_eq!(
            ime.prepare_commit(&text, &focus, &token, 2, "🦊").err(),
            Some(ImeError::TooLarge)
        );
        assert_eq!(text.exact_bytes(), exact.as_bytes());
        let end = ime.prepare_commit(&text, &focus, &token, 2, "z").unwrap();
        ime.commit(&mut text, end).unwrap();
        assert_eq!(text.exact_bytes().len(), MAX_DRAFT_BYTES);
        assert!(text.exact_bytes().starts_with("\u{feff}z".as_bytes()));
        assert!(text.undo());
        assert_eq!(text.exact_bytes(), exact.as_bytes());
    }
}
