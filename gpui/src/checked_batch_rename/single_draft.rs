//! Read-only, owner-scoped source binding for one ordinary Linux Rename draft.
use super::*;

const PRIVATE: &str = "Choose a supported local folder you own that other users cannot write to.";

#[derive(Eq, PartialEq)]
pub(super) struct ParentPolicy {
    owner: u32,
    group: u32,
    mode: u32,
    filesystem: u32,
}

impl ParentPolicy {
    pub(super) fn read(folder: &LocalFolder) -> Result<Self, String> {
        folder.verify_drive_mapping()?;
        let dir = folder.directory();
        let meta = dir.metadata().map_err(|_| PRIVATE)?;
        // SAFETY: geteuid takes no arguments and has no side effects.
        let owner = unsafe { libc::geteuid() };
        if !meta.is_dir() || meta.uid() != owner || meta.mode() & 0o7022 != 0 {
            return Err(PRIVATE.into());
        }
        let mut fs = MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: successful fstatfs initializes aligned writable storage.
        if unsafe { libc::fstatfs(dir.as_raw_fd(), fs.as_mut_ptr()) } != 0 {
            return Err(PRIVATE.into());
        }
        let filesystem = unsafe { fs.assume_init() }.f_type as u32;
        if !matches!(
            filesystem,
            0xEF53 | 0x9123683E | 0x58465342 | 0xF2F52010 | 0x794C7630 | 0x01021994
        ) {
            return Err(PRIVATE.into());
        }
        for acl in [c"system.posix_acl_access", c"system.posix_acl_default"] {
            // SAFETY: descriptor and C string are live; null with zero length queries the size.
            if unsafe { libc::fgetxattr(dir.as_raw_fd(), acl.as_ptr(), std::ptr::null_mut(), 0) }
                >= 0
                || Error::last_os_error().raw_os_error() != Some(libc::ENODATA)
            {
                return Err(PRIVATE.into());
            }
        }
        let current = dir.metadata().map_err(|_| PRIVATE)?;
        if (
            meta.uid(),
            meta.gid(),
            meta.mode(),
            meta.dev(),
            meta.ino(),
            meta.ctime(),
            meta.ctime_nsec(),
        ) != (
            current.uid(),
            current.gid(),
            current.mode(),
            current.dev(),
            current.ino(),
            current.ctime(),
            current.ctime_nsec(),
        ) {
            return Err(PRIVATE.into());
        }
        folder.verify_drive_mapping()?;
        Ok(Self {
            owner,
            group: meta.gid(),
            mode: meta.mode(),
            filesystem,
        })
    }
}

/// Holds the file admitted into this draft. No stored path can recreate it.
pub struct SingleRenameDraft {
    home: JournalHome,
    folder: LocalFolder,
    folder_id: Identity,
    policy: ParentPolicy,
    item: Item,
    admitted: Instant,
}

/// The reviewed pair and its original held source. There is no path-only
/// constructor or way to convert it into a generic batch/recovery offer.
pub struct SingleRenameReview {
    draft: SingleRenameDraft,
    after: String,
}

pub struct SingleRenameReviewRefusal {
    draft: SingleRenameDraft,
    message: String,
}

impl std::fmt::Debug for SingleRenameReviewRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl SingleRenameReviewRefusal {
    pub fn into_parts(self) -> (SingleRenameDraft, String) {
        (self.draft, self.message)
    }
}

pub(super) struct SingleGuard {
    pub(super) policy: ParentPolicy,
    pub(super) admitted: Instant,
}

impl SingleGuard {
    pub(super) fn check(
        &self,
        folder: &LocalFolder,
        folder_id: &Identity,
        item: &Item,
    ) -> Result<(), String> {
        if self.admitted.elapsed() >= REVIEW_TTL {
            return Err("This rename draft expired. Open Rename again.".into());
        }
        self.check_parent(folder, folder_id)?;
        check_held_item(folder, item)
    }

    pub(super) fn check_parent(
        &self,
        folder: &LocalFolder,
        folder_id: &Identity,
    ) -> Result<(), String> {
        check_held_folder(folder, folder_id)?;
        if ParentPolicy::read(folder)? != self.policy {
            return Err(PRIVATE.into());
        }
        Ok(())
    }
}

enum JournalHome {
    Configured(PathBuf),
    #[cfg(test)]
    Fixture(PathBuf),
}

impl JournalHome {
    fn path(&self) -> &Path {
        match self {
            Self::Configured(path) => path,
            #[cfg(test)]
            Self::Fixture(path) => path,
        }
    }

    fn into_checked_path(self) -> Result<PathBuf, String> {
        match self {
            Self::Configured(expected) => {
                let actual = crate::filesystem::home()?;
                if expected.as_os_str() == actual.as_os_str() {
                    Ok(actual)
                } else {
                    Err("The configured Home changed. Open Rename again.".into())
                }
            }
            #[cfg(test)]
            Self::Fixture(path) => Ok(path),
        }
    }
}

impl SingleRenameDraft {
    pub fn capture(parent: &Path, source: &Path) -> Result<Self, String> {
        Self::capture_in(
            JournalHome::Configured(crate::filesystem::home()?),
            parent,
            source,
        )
    }

    fn capture_in(home: JournalHome, parent: &Path, source: &Path) -> Result<Self, String> {
        if source.parent().map(Path::as_os_str) != Some(parent.as_os_str()) {
            return Err("The selected file is not in the current folder.".into());
        }
        let before = io::file_name(source)?.to_owned();
        if parent.join(&before).as_os_str() != source.as_os_str()
            || source.as_os_str().len() > MAX_PATH_BYTES
        {
            return Err("The selected file name is not a checked literal path.".into());
        }
        let checked = crate::workspace_paths_linux::resolve(
            home.path(),
            home.path(),
            parent.to_str().ok_or("The folder is unavailable.")?,
        )?;
        if checked.identity.as_os_str() != parent.as_os_str() {
            return Err("The selected folder changed.".into());
        }
        let folder = io::local_scope(parent)?;
        let folder_id = io::folder_id(&folder)?;
        let policy = ParentPolicy::read(&folder)?;
        let (held, revision) = inspect_source(&folder, &before)?;
        if !revision.identity.same_volume(&folder_id) {
            return Err("The selected file is on another mount.".into());
        }
        let draft = Self {
            home,
            folder,
            folder_id,
            policy,
            item: Item {
                before,
                after: String::new(),
                held,
                revision,
            },
            admitted: Instant::now(),
        };
        draft.check()?;
        Ok(draft)
    }

    pub fn current_name(&self) -> &str {
        &self.item.before
    }

    fn check(&self) -> Result<(), String> {
        if self.admitted.elapsed() >= REVIEW_TTL {
            return Err("This rename draft expired. Open Rename again.".into());
        }
        check_held_folder(&self.folder, &self.folder_id)?;
        if ParentPolicy::read(&self.folder)? != self.policy {
            return Err(PRIVATE.into());
        }
        check_held_item(&self.folder, &self.item)
    }

    fn check_name(&self, after: &str) -> Result<(), String> {
        io::checked_name(after)?;
        if self.current_name().to_lowercase() == after.to_lowercase() {
            return Err("Choose a different name without a case-only change.".into());
        }
        if self.folder.identity().join(after).as_os_str().len() > MAX_PATH_BYTES {
            return Err("The new file path is too long.".into());
        }
        self.check()?;
        if !matches!(probe_exact_leaf(&self.folder, after)?, EntryState::Vacant) {
            return Err("That name is already taken. Nothing was replaced.".into());
        }
        self.check()?;
        Ok(())
    }

    pub fn review(self, after: &str) -> Result<SingleRenameReview, SingleRenameReviewRefusal> {
        if let Err(message) = self.check_name(after) {
            return Err(SingleRenameReviewRefusal {
                draft: self,
                message,
            });
        }
        Ok(SingleRenameReview {
            draft: self,
            after: after.into(),
        })
    }
}

impl SingleRenameReview {
    pub fn names(&self) -> (&str, &str) {
        (self.draft.current_name(), &self.after)
    }

    pub fn folder(&self) -> &Path {
        self.draft.folder.identity()
    }

    pub fn edit(self) -> SingleRenameDraft {
        self.draft
    }

    /// Only this consumed held review can dispatch. Recovery retains no
    /// shortcut that would lose the stricter single-file parent witness.
    pub fn apply(self) -> Result<Outcome, String> {
        let Self { mut draft, after } = self;
        draft.item.after = after;
        ReviewedBatch {
            home: draft.home.into_checked_path()?,
            folder: draft.folder,
            folder_identity: draft.folder_id,
            rows: vec![draft.item],
            reviewed: Instant::now(),
            single: Some(SingleGuard {
                policy: draft.policy,
                admitted: draft.admitted,
            }),
        }
        .apply()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn capture(home: &Path, parent: &Path, source: &Path) -> Result<SingleRenameDraft, String> {
        SingleRenameDraft::capture_in(JournalHome::Fixture(home.to_owned()), parent, source)
    }

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let parent = home.path().join("Home files");
        fs::create_dir(&parent).unwrap();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
        let source = parent.join("Notes.txt");
        fs::write(&source, b"checked ordinary notes").unwrap();
        (home, parent, source)
    }

    #[test]
    fn checks_one_file_and_full_literal_new_name_without_writing() {
        let (home, parent, source) = fixture();
        let draft = capture(home.path(), &parent, &source).unwrap();
        let proposed = "Notes for Friday.md";
        let review = draft.review(proposed).unwrap();
        assert_eq!(review.names(), ("Notes.txt", proposed));
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
        assert_eq!(fs::read(&source).unwrap(), b"checked ordinary notes");
        assert!(!parent.join(proposed).exists());
        assert!(!home.path().join(".wanderer-batch-receipts").exists());
    }

    #[test]
    fn refuses_a_replaced_file_even_when_name_and_bytes_are_equal() {
        let (home, parent, source) = fixture();
        let draft = capture(home.path(), &parent, &source).unwrap();
        let original = parent.join("Original.txt");
        fs::rename(&source, &original).unwrap();
        fs::write(&source, b"checked ordinary notes").unwrap();
        assert!(draft.review("Different.txt").is_err());
        assert!(source.exists() && original.exists());
        assert!(!parent.join("Different.txt").exists());
        assert!(!home.path().join(".wanderer-batch-receipts").exists());
    }

    #[test]
    fn refuses_occupied_names_case_only_invalid_and_no_longer_private_parent() {
        let (home, parent, source) = fixture();
        let mut draft = capture(home.path(), &parent, &source).unwrap();
        let occupied = parent.join("Existing.txt");
        fs::write(&occupied, b"untouched").unwrap();
        for after in ["Existing.txt", "NOTES.txt", "folder/name.txt", "", ".."] {
            let Err(refusal) = draft.review(after) else {
                panic!("accepted {after}")
            };
            (draft, _) = refusal.into_parts();
        }
        assert_eq!(fs::read(&occupied).unwrap(), b"untouched");
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o770)).unwrap();
        assert!(draft.review("Not reviewed.txt").is_err());
        assert!(capture(home.path(), &parent, &source).is_err());
        assert!(!parent.join("Not reviewed.txt").exists());
    }

    #[test]
    fn never_binds_a_link_directory_or_file_from_another_folder() {
        let (home, parent, source) = fixture();
        let linked = parent.join("Link.txt");
        symlink(&source, &linked).unwrap();
        let sub_folder = parent.join("Child");
        fs::create_dir(&sub_folder).unwrap();
        let peer_file = sub_folder.join("Notes.txt");
        fs::write(&peer_file, b"same name in peer").unwrap();
        for path in [&linked, &sub_folder, &peer_file] {
            assert!(capture(home.path(), &parent, path).is_err());
        }
    }
    #[test]
    fn consumed_single_review_renames_only_the_held_file_and_keeps_contents() {
        let (home, parent, source) = fixture();
        let inode = fs::metadata(&source).unwrap().ino();
        let draft = capture(home.path(), &parent, &source).unwrap();
        let draft = draft.review("First Proposal.txt").unwrap().edit();
        let reviewed = draft.review("Final Proposal.txt").unwrap();
        assert!(!home.path().join(".wanderer-batch-receipts").exists());
        let result = reviewed.apply().unwrap();
        assert!(result.warning.is_none());
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].kind, ResultKind::Renamed);
        let output = parent.join("Final Proposal.txt");
        assert_eq!(fs::metadata(&output).unwrap().ino(), inode);
        assert_eq!(fs::read(&output).unwrap(), b"checked ordinary notes");
        assert!(!parent.join("First Proposal.txt").exists());
        assert!(!source.exists());
        assert_eq!(
            fs::read_dir(home.path().join(".wanderer-batch-receipts"))
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn after_review_refuses_occupied_destination_replaced_source_or_changed_parent() {
        for mode in ["occupied", "replaced", "shared"] {
            let (home, parent, source) = fixture();
            let output = parent.join("Reviewed.txt");
            let reviewed = capture(home.path(), &parent, &source)
                .unwrap()
                .review("Reviewed.txt")
                .unwrap();
            match mode {
                "occupied" => fs::write(&output, b"keep this occupant").unwrap(),
                "replaced" => {
                    fs::rename(&source, parent.join("Notes old.txt")).unwrap();
                    fs::write(&source, b"checked ordinary notes").unwrap();
                }
                "shared" => {
                    fs::set_permissions(&parent, fs::Permissions::from_mode(0o770)).unwrap()
                }
                _ => unreachable!(),
            }
            assert!(reviewed.apply().is_err(), "{mode}");
            assert_eq!(fs::read(&source).unwrap(), b"checked ordinary notes");
            assert!(!home.path().join(".wanderer-batch-receipts").exists());
            if mode == "occupied" {
                assert_eq!(fs::read(&output).unwrap(), b"keep this occupant");
            } else {
                assert!(!output.exists());
            }
        }
    }

    #[test]
    fn normalized_but_nonliteral_source_cannot_admit_a_rename() {
        let (home, parent, _) = fixture();
        let variant = PathBuf::from(format!("{}//Notes.txt", parent.display()));
        assert!(capture(home.path(), &parent, &variant).is_err());
    }
}
