//! Explicit, reviewed sibling-only publication. The source is never opened for writing.
use super::{
    INVALID_TEXT, MAX_BYTES, Object, PreparedTextDraft, STALE, TOO_LARGE, open_beneath, paths,
    require_path,
};
use crate::text_draft_buffer::TextDraft;
use std::{
    ffi::{CStr, CString},
    fs::File,
    io::{self, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{FileExt, MetadataExt},
    },
    path::{Component, Path, PathBuf},
    sync::Arc,
};

const NAME: &str = "Enter a single public file name ending in .txt.";
const EXISTS: &str = "A file or folder with that name already exists.";
const PRIVATE_STAGE: &str = "This folder does not support verified private text staging.";
const PARENT: &str =
    "Save As needs a checked local folder owned by you that others cannot write to.";
const PUBLISH: &str = "The new text file could not be created.";

#[derive(Debug, Eq, PartialEq)]
pub enum SaveAsOutcome {
    /// New sibling was linked, identity-checked, and its directory synced.
    Created(PathBuf),
    /// The no-replace link succeeded, but the final checks did not all pass.
    /// Tell the user a copy may exist; do not silently retry or remove it.
    CreatedNeedsVerification,
}

fn leaf_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    let mut parts = Path::new(name).components();
    if name.len() > 200
        || !name.ends_with(".txt")
        || name.starts_with('.')
        || name.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                || "\\/:*?\"<>|".contains(ch)
        })
        || !matches!(parts.next(), Some(Component::Normal(_)))
        || parts.next().is_some()
    {
        return Err(NAME.into());
    }
    Ok(name)
}

fn text_bytes(text: &str) -> Result<&[u8], String> {
    if text.len() > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return Err(INVALID_TEXT.into());
    }
    Ok(text.as_bytes())
}

/// An immutable, one-shot copy payload. Only consuming a still-current
/// review produces an owned proposal; borrowing it for display cannot publish.
pub struct TextCopyProposal {
    source: Arc<PreparedTextDraft>,
    leaf: Box<str>,
    exact: Box<str>,
}

impl TextCopyProposal {
    pub fn source(&self) -> &Path {
        self.source.source()
    }

    pub fn file_name(&self) -> &str {
        &self.leaf
    }

    pub fn exact_bytes(&self) -> &[u8] {
        self.exact.as_bytes()
    }

    /// Publish exactly the reviewed bytes under the reviewed sibling name.
    ///
    /// The checked source and destination folder are revalidated. The original
    /// is never written, and any existing destination is left untouched.
    /// The caller must own the current modal/job lifetime before invoking this;
    /// the consumed proposal does not observe later UI changes. Any outcome,
    /// including an error or an uncertain creation, consumes the proposal.
    ///
    /// ```compile_fail,E0382
    /// use wanderer_gpui::checked_text_draft::TextCopyProposal;
    ///
    /// fn duplicate(proposal: TextCopyProposal) {
    ///     let _ = proposal.publish();
    ///     let _ = proposal.publish();
    /// }
    /// ```
    pub fn publish(self) -> Result<SaveAsOutcome, String> {
        self.source.publish_copy(&self.leaf, self.exact.as_bytes())
    }
}

/// A non-clonable review of one checked source snapshot and draft revision.
/// Dropping it cancels the review, with no effects. It does not reserve
/// a name or revalidate the filesystem. It must be checked against the
/// current source, draft and name before it can yield a publishable proposal.
pub struct ReviewedTextCopy {
    proposal: TextCopyProposal,
    generation: Arc<()>,
}

impl ReviewedTextCopy {
    pub fn proposal(&self) -> &TextCopyProposal {
        &self.proposal
    }

    /// Consume this review once, even if stale. The caller must separately
    /// check its live modal and pane lifetime. This does not touch the filesystem.
    pub fn take_if_current(
        self,
        source: &Arc<PreparedTextDraft>,
        draft: &TextDraft,
        name: &str,
    ) -> Option<TextCopyProposal> {
        if !Arc::ptr_eq(&self.proposal.source, source)
            || !Arc::ptr_eq(&self.generation, draft.content_generation())
            || leaf_name(name).ok()? != self.proposal.file_name()
        {
            return None;
        }
        Some(self.proposal)
    }
}

impl PreparedTextDraft {
    fn ensure_distinct_copy_name(&self, name: &str) -> Result<(), String> {
        if self.source.file_name() == Some(Path::new(name).as_os_str()) {
            return Err(EXISTS.into());
        }
        Ok(())
    }

    /// Freeze the exact in-memory bytes and the literal sibling leaf. No
    /// source reread, destination probe, staging, or write occurs here.
    pub fn review_copy(
        self: &Arc<Self>,
        draft: &TextDraft,
        name: &str,
    ) -> Result<ReviewedTextCopy, String> {
        if draft.original_bytes() != self.text.as_bytes() {
            return Err(STALE.into());
        }
        let name = leaf_name(name)?;
        let exact = std::str::from_utf8(draft.exact_bytes()).map_err(|_| INVALID_TEXT)?;
        text_bytes(exact)?;
        self.ensure_distinct_copy_name(name)?;
        Ok(ReviewedTextCopy {
            proposal: TextCopyProposal {
                source: self.clone(),
                leaf: name.into(),
                exact: exact.into(),
            },
            generation: draft.content_generation().clone(),
        })
    }

    // Keep the original arbitrary-input entry point only for low-level writer
    // tests. Production publication always consumes an exact reviewed payload.
    #[cfg(test)]
    fn save_as(&self, name: &str, text: &str) -> Result<SaveAsOutcome, String> {
        let name = leaf_name(name)?;
        let bytes = text_bytes(text)?;
        self.ensure_distinct_copy_name(name)?;
        self.publish_copy(name, bytes)
    }

    // Callers in this module already validated the leaf, content and distinct name.
    fn publish_copy(&self, name: &str, bytes: &[u8]) -> Result<SaveAsOutcome, String> {
        let stage = StagedText::write(self, bytes)?;
        let leaf = CString::new(name).map_err(|_| NAME)?;
        stage.publish(&leaf, name)
    }
}

fn verify_parent(draft: &PreparedTextDraft) -> Result<(), String> {
    require_path(&draft.parent.held, &draft.parent.path)?;
    paths::verify_write_directory(&draft.parent.held, &draft.parent.path)?;
    let metadata = draft.parent.held.metadata().map_err(|_| PARENT)?;
    // SAFETY: geteuid takes no arguments and has no memory preconditions.
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
    {
        return Err(PARENT.into());
    }
    Ok(())
}

struct StagedText<'a> {
    draft: &'a PreparedTextDraft,
    file: File,
    object: Object,
    bytes: &'a [u8],
}

impl<'a> StagedText<'a> {
    fn write(draft: &'a PreparedTextDraft, bytes: &'a [u8]) -> Result<Self, String> {
        draft.verify()?;
        verify_parent(draft)?;
        let destination = draft.parent.held.as_raw_fd();
        // SAFETY: destination is our held directory and the "." name is a
        // static C string. O_TMPFILE creates an unnamed inode; it must not be
        // combined with O_EXCL because that would disallow later linking.
        let fd = unsafe {
            libc::openat(
                destination,
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(PRIVATE_STAGE.into());
        }
        // SAFETY: openat returned a new owned descriptor.
        let file = unsafe { File::from_raw_fd(fd) };
        let meta = file.metadata().map_err(|_| PRIVATE_STAGE)?;
        let object = Object::read(&file, &meta)?;
        if object.mount != draft.parent.object.mount || object.device != draft.parent.object.device
        {
            return Err(PRIVATE_STAGE.into());
        }
        let mut stage = Self {
            draft,
            file,
            object,
            bytes,
        };
        stage.check_inode(0, 0)?;
        stage
            .file
            .write_all(bytes)
            .and_then(|_| stage.file.sync_all())
            .map_err(|_| "The text could not be staged privately.")?;
        stage.check_inode(0, stage.bytes.len() as u64)?;
        stage.check_contents()?;
        Ok(stage)
    }

    fn check_inode(&self, links: u64, length: u64) -> Result<(), String> {
        let meta = self.file.metadata().map_err(|_| PRIVATE_STAGE)?;
        // Do not alter a stricter umask or strip inherited xattrs. On Linux
        // the group mode bits reflect the effective POSIX ACL mask, if any.
        if !meta.is_file()
            || meta.mode() & 0o7777 != 0o600
            || meta.nlink() != links
            || meta.len() != length
            || meta.uid() != unsafe { libc::geteuid() }
            || Object::read(&self.file, &meta)? != self.object
        {
            return Err(PRIVATE_STAGE.into());
        }
        Ok(())
    }

    fn check_contents(&self) -> Result<(), String> {
        const CHUNK: usize = 8192;
        let mut scratch = [0u8; CHUNK];
        for (index, expected) in self.bytes.chunks(CHUNK).enumerate() {
            self.file
                .read_exact_at(&mut scratch[..expected.len()], (index * CHUNK) as u64)
                .map_err(|_| PRIVATE_STAGE)?;
            if scratch[..expected.len()] != *expected {
                return Err(PRIVATE_STAGE.into());
            }
        }
        Ok(())
    }

    fn revalidate(&self) -> Result<(), String> {
        self.check_inode(0, self.bytes.len() as u64)?;
        self.check_contents()?;
        self.draft.verify()?;
        verify_parent(self.draft)
    }

    fn link_with(&self, leaf: &CStr, descriptor_path: bool) -> io::Result<()> {
        let destination = self.draft.parent.held.as_raw_fd();
        let source_fd = self.file.as_raw_fd();
        // Only the kernel path to our own live descriptor is used for the
        // unprivileged fallback. The destination leaf is never followed.
        let procfd;
        let (fd, source, flags) = if descriptor_path {
            procfd =
                CString::new(format!("/proc/self/fd/{source_fd}")).map_err(io::Error::other)?;
            (libc::AT_FDCWD, procfd.as_c_str(), libc::AT_SYMLINK_FOLLOW)
        } else {
            (source_fd, c"", libc::AT_EMPTY_PATH)
        };
        // SAFETY: Both descriptors are held, and these are valid C names.
        if unsafe { libc::linkat(fd, source.as_ptr(), destination, leaf.as_ptr(), flags) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn link_no_replace(&self, leaf: &CStr) -> Result<(), String> {
        self.revalidate()?;
        let err = match self.link_with(leaf, false) {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        // Unprivileged Linux may reject AT_EMPTY_PATH. Retry only through the
        // descriptor of this same checked anonymous file, not a staging path.
        let err = if matches!(err.raw_os_error(), Some(libc::ENOENT | libc::EPERM)) {
            self.revalidate()?;
            match self.link_with(leaf, true) {
                Ok(()) => return Ok(()),
                Err(err) => err,
            }
        } else {
            err
        };
        if err.kind() == io::ErrorKind::AlreadyExists {
            Err(EXISTS.into())
        } else {
            Err(PUBLISH.into())
        }
    }

    fn confirmed(&self, name: &str) -> bool {
        // Sync the held real directory after the link; failures from here
        // cannot undo that successful syscall or authorize cleanup.
        self.draft.parent.held.sync_all().is_ok()
            && self.draft.verify().is_ok()
            && verify_parent(self.draft).is_ok()
            && self.check_inode(1, self.bytes.len() as u64).is_ok()
            && self.check_contents().is_ok()
            && (|| -> Result<bool, String> {
                let leaf = Path::new(name);
                let visible = open_beneath(&self.draft.parent.held, leaf, libc::O_PATH, 0)?;
                require_path(&visible, &self.draft.parent.path.join(leaf))?;
                let metadata = visible.metadata().map_err(|_| STALE)?;
                Ok(Object::read(&visible, &metadata)? == self.object)
            })()
            .unwrap_or(false)
    }

    fn outcome(&self, name: &str) -> SaveAsOutcome {
        if self.confirmed(name) {
            SaveAsOutcome::Created(self.draft.parent.path.join(name))
        } else {
            SaveAsOutcome::CreatedNeedsVerification
        }
    }

    fn publish(self, leaf: &CStr, name: &str) -> Result<SaveAsOutcome, String> {
        self.link_no_replace(leaf)?;
        Ok(self.outcome(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checked_text_draft::prepare_inside;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    struct Fixture {
        _root: tempfile::TempDir,
        home: PathBuf,
        parent: PathBuf,
        source: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("Home");
            let parent = home.join("Notes");
            let source = parent.join("Original.txt");
            fs::create_dir_all(&parent).unwrap();
            fs::write(&source, b"original\r\ncontents").unwrap();
            Self {
                _root: root,
                home,
                parent,
                source,
            }
        }

        fn draft(&self) -> PreparedTextDraft {
            prepare_inside(&self.home, &self.source).unwrap()
        }
    }

    #[test]
    fn review_freezes_exact_bom_terminators_and_literal_name_without_writing() {
        let fixture = Fixture::new();
        let original = "\u{feff}one\r\ntwo\rthree\nfour\tlast";
        fs::write(&fixture.source, original.as_bytes()).unwrap();
        let source = Arc::new(fixture.draft());
        let mut draft = TextDraft::from_bytes(source.text().as_bytes()).unwrap();
        draft.move_caret(crate::text_draft_buffer::Motion::DocumentEnd, false);
        draft.insert(" + exact").unwrap();
        let expected = format!("{original} + exact");
        let review = source.review_copy(&draft, "  Copy β.txt  ").unwrap();
        assert_eq!(review.proposal().source(), fixture.source);
        assert_eq!(review.proposal().file_name(), "Copy β.txt");
        assert_eq!(review.proposal().exact_bytes(), expected.as_bytes());
        // Caret/selection changes aren't content changes.
        draft.select_all();
        let copy = review
            .take_if_current(&source, &draft, "Copy β.txt")
            .unwrap();
        assert_eq!(copy.exact_bytes(), expected.as_bytes());
        let cancelled = source.review_copy(&draft, "Cancelled.txt").unwrap();
        drop(cancelled);
        assert_eq!(fs::read(&fixture.source).unwrap(), original.as_bytes());
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
    }

    #[test]
    fn review_refuses_mismatched_source_name_and_changed_then_undone_drafts() {
        let fixture = Fixture::new();
        let source = Arc::new(fixture.draft());
        let other_source = Arc::new(fixture.draft());
        let mut draft = TextDraft::from_bytes(source.text().as_bytes()).unwrap();
        let review = source.review_copy(&draft, "Copy.txt").unwrap();
        assert!(
            review
                .take_if_current(&other_source, &draft, "Copy.txt")
                .is_none()
        );
        let review = source.review_copy(&draft, "Copy.txt").unwrap();
        assert!(
            review
                .take_if_current(&source, &draft, "Other.txt")
                .is_none()
        );
        let review = source.review_copy(&draft, "Copy.txt").unwrap();
        draft.insert("changed").unwrap();
        assert!(draft.undo());
        assert_eq!(draft.exact_bytes(), source.text().as_bytes());
        assert!(
            review
                .take_if_current(&source, &draft, "Copy.txt")
                .is_none()
        );
        for invalid in ["Original.txt", "../Outside.txt", "Hidden.md", ".Hidden.txt"] {
            assert!(source.review_copy(&draft, invalid).is_err(), "{invalid}");
        }
        let wrong_initial = TextDraft::new("other document".into()).unwrap();
        assert_eq!(
            source
                .review_copy(&wrong_initial, "Copy.txt")
                .err()
                .as_deref(),
            Some(STALE)
        );
        draft.insert("\0").unwrap();
        assert_eq!(
            source.review_copy(&draft, "Copy.txt").err().as_deref(),
            Some(INVALID_TEXT)
        );
        assert_eq!(fs::read(&fixture.source).unwrap(), source.text().as_bytes());
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
    }

    #[test]
    fn current_review_publishes_only_the_exact_private_sibling() {
        let fixture = Fixture::new();
        let original = "\u{feff}one\r\ntwo\rthree\n";
        fs::write(&fixture.source, original).unwrap();
        let source = Arc::new(fixture.draft());
        let original_meta = fs::metadata(&fixture.source).unwrap();
        let mut draft = TextDraft::from_bytes(source.text().as_bytes()).unwrap();
        draft.move_caret(crate::text_draft_buffer::Motion::DocumentEnd, false);
        draft.insert("last 🧭\t").unwrap();
        let expected = format!("{original}last 🧭\t");
        let review = source.review_copy(&draft, "  Reviewed β.txt  ").unwrap();
        let proposal = review
            .take_if_current(&source, &draft, "Reviewed β.txt")
            .unwrap();
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
        let destination = fixture.parent.join("Reviewed β.txt");
        assert_eq!(
            proposal.publish().unwrap(),
            SaveAsOutcome::Created(destination.clone())
        );
        assert_eq!(fs::read(&destination).unwrap(), expected.as_bytes());
        let output = fs::metadata(destination).unwrap();
        assert_eq!((output.mode() & 0o7777, output.nlink()), (0o600, 1));
        assert_eq!(fs::read(&fixture.source).unwrap(), original.as_bytes());
        let source_meta = fs::metadata(&fixture.source).unwrap();
        let unchanged = |m: fs::Metadata| {
            (
                m.ino(),
                m.mode(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec(),
            )
        };
        assert_eq!(unchanged(source_meta), unchanged(original_meta));
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 2);
        source.verify().unwrap();
    }

    #[test]
    fn consumed_review_cannot_publish_if_original_is_replaced_with_identical_bytes() {
        let fixture = Fixture::new();
        let source = Arc::new(fixture.draft());
        let draft = TextDraft::from_bytes(source.text().as_bytes()).unwrap();
        let proposal = source
            .review_copy(&draft, "Copy.txt")
            .unwrap()
            .take_if_current(&source, &draft, "Copy.txt")
            .unwrap();
        let old = fixture.parent.join("Old original.txt");
        fs::rename(&fixture.source, &old).unwrap();
        fs::write(&fixture.source, source.text()).unwrap();
        assert_eq!(proposal.publish().unwrap_err(), STALE);
        assert!(!fixture.parent.join("Copy.txt").exists());
        assert_eq!(fs::read(old).unwrap(), source.text().as_bytes());
        assert_eq!(fs::read(&fixture.source).unwrap(), source.text().as_bytes());
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 2);
    }

    #[test]
    fn consumed_review_leaves_a_late_collision_and_original_untouched() {
        let fixture = Fixture::new();
        let source = Arc::new(fixture.draft());
        let mut draft = TextDraft::from_bytes(source.text().as_bytes()).unwrap();
        draft.insert("explicitly reviewed").unwrap();
        let proposal = source
            .review_copy(&draft, "Taken.txt")
            .unwrap()
            .take_if_current(&source, &draft, "Taken.txt")
            .unwrap();
        let destination = fixture.parent.join("Taken.txt");
        fs::write(&destination, b"other writer's bytes").unwrap();
        let inode = fs::metadata(&destination).unwrap().ino();
        assert_eq!(proposal.publish().unwrap_err(), EXISTS);
        assert_eq!(fs::read(&destination).unwrap(), b"other writer's bytes");
        assert_eq!(fs::metadata(destination).unwrap().ino(), inode);
        assert_eq!(fs::read(&fixture.source).unwrap(), source.text().as_bytes());
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 2);
    }

    #[test]
    fn creates_one_private_sibling_with_exact_bytes_and_leaves_original_unchanged() {
        let fixture = Fixture::new();
        let draft = fixture.draft();
        let text = "\u{feff}first\r\n次\n🧭\tlast\r";
        let expected = fixture.parent.join("New note.txt");
        let before = fs::metadata(&fixture.source).unwrap();
        assert_eq!(
            draft.save_as("  New note.txt  ", text).unwrap(),
            SaveAsOutcome::Created(expected.clone())
        );
        let output = fs::metadata(&expected).unwrap();
        assert_eq!(output.mode() & 0o7777, 0o600);
        assert_eq!(output.nlink(), 1);
        assert_eq!(fs::read(&expected).unwrap(), text.as_bytes());
        assert_eq!(fs::read(&fixture.source).unwrap(), b"original\r\ncontents");
        let after = fs::metadata(&fixture.source).unwrap();
        assert_eq!(
            (before.ino(), before.mode(), before.mtime(), before.ctime()),
            (after.ino(), after.mode(), after.mtime(), after.ctime())
        );
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 2);
        assert!(draft.verify().is_ok());
    }

    #[test]
    fn inherited_posix_acl_cannot_grant_group_or_other_access_beyond_0600() {
        let fixture = Fixture::new();
        // The Linux POSIX ACL UAPI uses a little-endian version word followed
        // by (tag, permissions, ID). A mapped gid also works in user namespaces.
        let parent = File::open(&fixture.parent).unwrap();
        let mut acl = 2u32.to_le_bytes().to_vec();
        // SAFETY: getegid takes no arguments.
        let gid = unsafe { libc::getegid() };
        for (tag, id) in [
            (1u16, u32::MAX),
            (4, u32::MAX),
            (8, gid),
            (16, u32::MAX),
            (32, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(7u16.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        // SAFETY: Only the test's own directory and a valid bounded ACL buffer.
        let status = unsafe {
            libc::fsetxattr(
                parent.as_raw_fd(),
                c"system.posix_acl_default".as_ptr(),
                acl.as_ptr().cast(),
                acl.len(),
                0,
            )
        };
        if status != 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EOPNOTSUPP) {
                eprintln!("POSIX default ACL is unsupported on this test mount");
                return;
            }
            panic!("test fixture could not set default ACL: {error}");
        }
        // The source predates the fixture default ACL, so its metadata remains
        // the same; the new sibling inherits the ACL subject to mode 0600.
        let draft = fixture.draft();
        let destination = fixture.parent.join("ACL inherited.txt");
        assert_eq!(
            draft.save_as("ACL inherited.txt", "private").unwrap(),
            SaveAsOutcome::Created(destination.clone())
        );
        let file = File::open(destination).unwrap();
        assert_eq!(file.metadata().unwrap().mode() & 0o7777, 0o600);
        let mut encoded = [0u8; 128];
        // SAFETY: test-only read into a valid writable buffer.
        let length = unsafe {
            libc::fgetxattr(
                file.as_raw_fd(),
                c"system.posix_acl_access".as_ptr(),
                encoded.as_mut_ptr().cast(),
                encoded.len(),
            )
        };
        assert!(length >= 4, "expected an inherited extended ACL");
        let permissions = |tag| {
            encoded[4..length as usize]
                .chunks_exact(8)
                .find(|entry| u16::from_le_bytes([entry[0], entry[1]]) == tag)
                .map(|entry| u16::from_le_bytes([entry[2], entry[3]]))
        };
        assert_eq!(permissions(1), Some(6)); // owner may read and write
        assert_eq!(permissions(8), Some(7)); // raw inherited named-group entry
        assert_eq!(permissions(16), Some(0)); // effective user/group class mask
        assert_eq!(permissions(32), Some(0)); // other
    }

    #[test]
    fn validates_names_and_content_before_any_publication() {
        let fixture = Fixture::new();
        let draft = fixture.draft();
        for name in [
            "Original.txt",
            "../Escape.txt",
            "/Absolute.txt",
            "Dir/Note.txt",
            "Dir\\Note.txt",
            ".Hidden.txt",
            "Wrong.TXT",
            "Wrong.md",
            "Wrong.txt/.",
            "Nul\0.txt",
            "control\n.txt",
            "direction\u{202e}.txt",
            "",
        ] {
            assert!(draft.save_as(name, "valid").is_err(), "{name:?}");
        }
        assert!(
            draft
                .save_as(&format!("{}.txt", "a".repeat(201)), "valid")
                .is_err()
        );
        for text in ["binary\0text", "control\u{0085}text"] {
            assert_eq!(draft.save_as("Valid.txt", text).unwrap_err(), INVALID_TEXT);
        }
        assert_eq!(
            draft
                .save_as("Valid.txt", &"β".repeat(MAX_BYTES / 2 + 1))
                .unwrap_err(),
            TOO_LARGE
        );
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
        let exact = "β".repeat(MAX_BYTES / 2);
        assert!(matches!(
            draft.save_as("Exact.txt", &exact).unwrap(),
            SaveAsOutcome::Created(_)
        ));
        assert_eq!(
            fs::read(fixture.parent.join("Exact.txt")).unwrap(),
            exact.as_bytes()
        );
    }

    #[test]
    fn anonymous_stage_creates_no_name_and_no_replace_handles_late_collisions_and_links() {
        let fixture = Fixture::new();
        let draft = fixture.draft();
        let stage = StagedText::write(&draft, b"new").unwrap();
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
        let target = fixture.parent.join("Race.txt");
        fs::write(&target, b"created by another writer").unwrap();
        assert_eq!(stage.publish(c"Race.txt", "Race.txt").unwrap_err(), EXISTS);
        assert_eq!(fs::read(&target).unwrap(), b"created by another writer");

        let link = fixture.parent.join("Link.txt");
        let absent = fixture.parent.join("Absent.txt");
        symlink(&absent, &link).unwrap();
        assert_eq!(
            draft.save_as("Link.txt", "must not follow").unwrap_err(),
            EXISTS
        );
        assert_eq!(fs::read_link(link).unwrap(), absent);
        assert!(!absent.exists());
        fs::create_dir(fixture.parent.join("Directory.txt")).unwrap();
        assert_eq!(
            draft
                .save_as("Directory.txt", "must not follow")
                .unwrap_err(),
            EXISTS
        );
    }

    #[test]
    fn stale_original_replacement_untrusted_parent_and_moved_parent_cannot_publish() {
        let fixture = Fixture::new();
        let draft = fixture.draft();
        let stage = StagedText::write(&draft, b"new").unwrap();
        fs::write(&fixture.source, b"a different original").unwrap();
        assert_eq!(
            stage
                .publish(c"Unpublished.txt", "Unpublished.txt")
                .unwrap_err(),
            STALE
        );
        assert!(!fixture.parent.join("Unpublished.txt").exists());

        let draft = fixture.draft();
        let stage = StagedText::write(&draft, b"new").unwrap();
        fs::set_permissions(&fixture.parent, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            stage
                .publish(c"Untrusted.txt", "Untrusted.txt")
                .unwrap_err(),
            PARENT
        );
        assert!(!fixture.parent.join("Untrusted.txt").exists());
        fs::set_permissions(&fixture.parent, fs::Permissions::from_mode(0o700)).unwrap();

        let draft = fixture.draft();
        let stage = StagedText::write(&draft, b"new").unwrap();
        let moved = fixture.home.join("Moved Notes");
        fs::rename(&fixture.parent, &moved).unwrap();
        fs::create_dir(&fixture.parent).unwrap();
        fs::write(&fixture.source, b"a different original").unwrap();
        assert_eq!(
            stage
                .publish(c"Stale folder.txt", "Stale folder.txt")
                .unwrap_err(),
            STALE
        );
        assert!(!moved.join("Stale folder.txt").exists());
        assert!(!fixture.parent.join("Stale folder.txt").exists());
    }

    #[test]
    fn verifies_anonymous_bytes_and_refuses_changed_staging_even_at_same_length() {
        let fixture = Fixture::new();
        let draft = fixture.draft();
        let stage = StagedText::write(&draft, b"wanted").unwrap();
        stage.file.write_all_at(b"edited", 0).unwrap();
        assert_eq!(
            stage.publish(c"Altered.txt", "Altered.txt").unwrap_err(),
            PRIVATE_STAGE
        );
        assert!(!fixture.parent.join("Altered.txt").exists());
    }

    #[test]
    fn descriptor_path_fallback_is_no_replace_and_confirms_the_same_inode() {
        let fixture = Fixture::new();
        let draft = fixture.draft();
        let stage = StagedText::write(&draft, b"fallback").unwrap();
        let occupied = fixture.parent.join("Taken.txt");
        fs::write(&occupied, b"keep").unwrap();
        stage.revalidate().unwrap();
        assert_eq!(
            stage.link_with(c"Taken.txt", true).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&occupied).unwrap(), b"keep");
        stage.revalidate().unwrap();
        stage.link_with(c"Fallback.txt", true).unwrap();
        assert_eq!(
            stage.outcome("Fallback.txt"),
            SaveAsOutcome::Created(fixture.parent.join("Fallback.txt"))
        );
        assert_eq!(
            fs::read(fixture.parent.join("Fallback.txt")).unwrap(),
            b"fallback"
        );
    }

    #[test]
    fn a_post_link_folder_change_is_uncertain_without_cleanup_or_retry() {
        let fixture = Fixture::new();
        let draft = fixture.draft();
        let stage = StagedText::write(&draft, b"published copy").unwrap();
        stage.link_no_replace(c"Copy.txt").unwrap();
        let moved = fixture.home.join("Moved after publication");
        fs::rename(&fixture.parent, &moved).unwrap();
        fs::create_dir(&fixture.parent).unwrap();
        let replacement = fixture.parent.join("Copy.txt");
        fs::write(&replacement, b"unrelated other copy").unwrap();
        assert_eq!(
            stage.outcome("Copy.txt"),
            SaveAsOutcome::CreatedNeedsVerification
        );
        assert_eq!(fs::read(moved.join("Copy.txt")).unwrap(), b"published copy");
        assert_eq!(fs::read(&replacement).unwrap(), b"unrelated other copy");
        assert_eq!(
            fs::read(moved.join("Original.txt")).unwrap(),
            b"original\r\ncontents"
        );
    }
}
