//! In-memory bridge from one checked source to a typed, one-use Save As review.
//! The caller still owns the modal and worker lifetime before publishing.
use super::{PreparedTextDraft, ReviewedTextCopy, TextCopyProposal};
use crate::text_draft_buffer::TextDraft;
use std::{path::Path, sync::Arc};

const STALE_REVIEW: &str = "The text or copy name changed. Review this copy again.";

pub struct TextCopySession {
    source: Arc<PreparedTextDraft>,
    draft: TextDraft,
    review: Option<ReviewedTextCopy>,
}

impl TextCopySession {
    /// Starts from a newly checked, held source. No displayed excerpt is used
    /// as the editable original, and opening does not grant write authority.
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::from_checked(Arc::new(super::prepare(path)?))
    }

    fn from_checked(source: Arc<PreparedTextDraft>) -> Result<Self, String> {
        let draft = TextDraft::from_bytes(source.text().as_bytes())
            .map_err(|_| "The checked text could not start a draft.")?;
        Ok(Self { source, draft, review: None })
    }

    pub fn source(&self) -> &Path {
        self.source.source()
    }

    pub fn draft(&self) -> &TextDraft {
        &self.draft
    }

    /// Any mutable access ends the old review, including an Undo that restores
    /// the same bytes. A new explicit review is required after editing.
    pub fn draft_mut(&mut self) -> &mut TextDraft {
        self.review = None;
        &mut self.draft
    }

    /// Freezes exact UTF-8 bytes and one checked sibling name for display.
    /// Review performs no file write or destination reservation.
    pub fn review_copy(&mut self, name: &str) -> Result<&TextCopyProposal, String> {
        self.review = None;
        self.review = Some(self.source.review_copy(&self.draft, name)?);
        Ok(self.review.as_ref().unwrap().proposal())
    }

    pub fn cancel_review(&mut self) {
        self.review = None;
    }

    /// A distinct, explicit confirmation consumes the review. The returned
    /// proposal is move-only; the caller must recheck its live modal/job scope
    /// before running `publish` on a worker.
    pub fn take_review(&mut self, name: &str) -> Result<TextCopyProposal, String> {
        self.review
            .take()
            .and_then(|review| review.take_if_current(&self.source, &self.draft, name))
            .ok_or_else(|| STALE_REVIEW.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checked_text_draft::{SaveAsOutcome, prepare_inside};
    use crate::text_draft_buffer::Motion;
    use std::{fs, os::unix::fs::MetadataExt};

    struct Fixture {
        _root: tempfile::TempDir,
        home: std::path::PathBuf,
        source: std::path::PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("Home");
            let folder = home.join("Notes");
            fs::create_dir_all(&folder).unwrap();
            let source = folder.join("Original.txt");
            fs::write(&source, b"\xef\xbb\xbfFirst\r\nLast").unwrap();
            Self {
                _root: root,
                home,
                source,
            }
        }

        fn session(&self) -> TextCopySession {
            TextCopySession::from_checked(Arc::new(
                prepare_inside(&self.home, &self.source).unwrap(),
            ))
            .unwrap()
        }
    }

    #[test]
    fn typed_review_creates_one_exact_private_sibling_without_changing_source() {
        let fixture = Fixture::new();
        let mut session = fixture.session();
        assert_eq!(session.source(), fixture.source);
        session.draft_mut().move_caret(Motion::DocumentEnd, false);
        session.draft_mut().insert("\rAdded β\n").unwrap();
        let name = "Typed copy.txt";
        let target = fixture.source.with_file_name(name);
        let expected = session.draft().exact_bytes().to_vec();
        let shown = session.review_copy(name).unwrap();
        assert_eq!(shown.file_name(), name);
        assert_eq!(shown.exact_bytes(), expected);
        assert!(!target.exists());
        let proposal = session.take_review(name).unwrap();
        assert!(session.take_review(name).is_err());
        assert_eq!(
            proposal.publish().unwrap(),
            SaveAsOutcome::Created(target.clone())
        );
        assert_eq!(fs::read(&target).unwrap(), expected);
        assert_eq!(fs::metadata(&target).unwrap().mode() & 0o7777, 0o600);
        assert_eq!(
            fs::read(&fixture.source).unwrap(),
            b"\xef\xbb\xbfFirst\r\nLast"
        );
    }

    #[test]
    fn changed_review_and_replaced_source_cannot_publish() {
        let fixture = Fixture::new();
        let mut session = fixture.session();
        session.review_copy("Copy.txt").unwrap();
        assert!(session.take_review("Other.txt").is_err());
        assert!(session.take_review("Copy.txt").is_err());
        session.review_copy("Copy.txt").unwrap();
        session.draft_mut().insert("X").unwrap();
        assert!(session.take_review("Copy.txt").is_err());
        let proposal = {
            session.review_copy("Copy.txt").unwrap();
            session.take_review("Copy.txt").unwrap()
        };
        let old = fixture.source.with_file_name("Moved original.txt");
        fs::rename(&fixture.source, &old).unwrap();
        fs::write(&fixture.source, b"\xef\xbb\xbfFirst\r\nLast").unwrap();
        assert!(proposal.publish().is_err());
        assert!(!fixture.source.with_file_name("Copy.txt").exists());
        assert_eq!(fs::read(&old).unwrap(), b"\xef\xbb\xbfFirst\r\nLast");
    }

    #[test]
    fn cancelled_review_and_occupied_name_never_replace_a_sibling() {
        let fixture = Fixture::new();
        let mut session = fixture.session();
        let target = fixture.source.with_file_name("Copy.txt");
        session.review_copy("Copy.txt").unwrap();
        session.cancel_review();
        assert!(session.take_review("Copy.txt").is_err());
        assert!(!target.exists());
        fs::write(&target, b"occupied").unwrap();
        session.review_copy("Copy.txt").unwrap();
        let proposal = session.take_review("Copy.txt").unwrap();
        assert!(proposal.publish().is_err());
        assert_eq!(fs::read(target).unwrap(), b"occupied");
        assert_eq!(fs::read(&fixture.source).unwrap(), b"\xef\xbb\xbfFirst\r\nLast");
    }
}
