//! Linux creation-only application of reviewed legacy Pins.
//!
//! This applies only a caller-supplied, parsed Pins envelope to the fixed
//! native sidebar leaf if absent. It does not read any legacy source or
//! resolve any folder reference. There is no startup, merge or overwrite
//! route. Existing settings (including an explicitly empty file) are kept.

pub use crate::initial_profile_linux::Publication;
use crate::{
    initial_profile_linux::{Binding, CreationError, Target},
    legacy_pins::{Platform, Review},
    sidebar::SidebarPrefs,
    workspace_paths_linux as paths,
};
use std::{fmt, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportError {
    NoPins,
    DifferentPlatform,
    DestinationUnavailable,
    ExistingSidebar,
    Changed,
    Busy,
    StageUnavailable,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoPins => "There are no Pins to add.",
            Self::DifferentPlatform => "These Pins are for another platform.",
            Self::DestinationUnavailable => "The native sidebar location cannot be safely used.",
            Self::ExistingSidebar => "Sidebar settings already exist. Nothing was replaced.",
            Self::Changed => "The Pins review expired or changed. Review it again.",
            Self::Busy => "Sidebar settings are being saved in another window.",
            Self::StageUnavailable => "The sidebar file could not be safely created.",
        })
    }
}

impl std::error::Error for ImportError {}

impl From<CreationError> for ImportError {
    fn from(error: CreationError) -> Self {
        match error {
            CreationError::DestinationUnavailable => Self::DestinationUnavailable,
            CreationError::Occupied => Self::ExistingSidebar,
            CreationError::Changed => Self::Changed,
            CreationError::Busy => Self::Busy,
            CreationError::StageUnavailable => Self::StageUnavailable,
        }
    }
}

/// A consuming receipt for one exact reviewed transfer and fixed,
/// initially vacant native destination. Creating or dropping a receipt
/// writes nothing; only a separate explicit Apply may create the sidebar.
pub struct ReviewedInitialPins {
    binding: Binding,
    review: Review,
    candidate: SidebarPrefs,
    bytes: Vec<u8>,
}

pub(crate) fn prepare(
    destination: &Path,
    review: Review,
) -> Result<ReviewedInitialPins, ImportError> {
    prepare_under(Path::new(paths::ROOT), destination, review)
}

fn prepare_under(
    anchor: &Path,
    destination: &Path,
    review: Review,
) -> Result<ReviewedInitialPins, ImportError> {
    if review.platform() != Platform::Linux {
        return Err(ImportError::DifferentPlatform);
    }
    if review.references().is_empty() {
        return Err(ImportError::NoPins);
    }

    let candidate = SidebarPrefs::initial_pins(&review).ok_or(ImportError::StageUnavailable)?;
    let bytes = serde_json::to_vec(&candidate).map_err(|_| ImportError::StageUnavailable)?;
    let binding = Binding::prepare_under(anchor, destination, Target::SidebarPins)?;
    Ok(ReviewedInitialPins {
        binding,
        review,
        candidate,
        bytes,
    })
}

impl ReviewedInitialPins {
    pub fn review(&self) -> &Review {
        &self.review
    }

    /// The exact candidate already serialized in this receipt.
    pub fn candidate(&self) -> &SidebarPrefs {
        &self.candidate
    }

    /// Attempt one creation; do not reopen the envelope or probe any named folder.
    /// The ordinary shared lock file may remain after explicit Apply.
    pub fn apply(self) -> Result<Publication, ImportError> {
        Ok(self.binding.create(&self.bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{legacy_pins, sidebar::SidebarStore};
    use serde_json::json;
    use std::{
        ffi::CString,
        fs::{self, File, OpenOptions},
        io::{self, Read},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, PermissionsExt, symlink},
            },
        },
        path::PathBuf,
        sync::{Arc, Barrier},
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(temp.path()).unwrap();
            let dir = root.join("config/wanderer-gpui");
            fs::create_dir_all(&dir).unwrap();
            for path in [dir.parent().unwrap(), &dir] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            Self {
                _temp: temp,
                root,
                dir,
            }
        }

        fn file(&self) -> PathBuf {
            self.dir.join("sidebar.json")
        }

        fn lock(&self) -> PathBuf {
            self.dir.join("sidebar.lock")
        }

        fn store(&self) -> SidebarStore {
            SidebarStore::fixture_at(self.file())
        }

        fn draft(&self, refs: &[&str]) -> Result<ReviewedInitialPins, ImportError> {
            prepare_under(&self.root, &self.file(), transfer(Platform::Linux, refs))
        }
    }

    fn transfer(platform: Platform, refs: &[&str]) -> Review {
        let declared = if platform == Platform::Linux {
            "linux"
        } else {
            "windows"
        };
        let bytes = serde_json::to_vec(&json!({
            "format":"wanderer-pins-transfer","version":1,"source":"1.5.0",
            "platform":declared,"scope":"native","pins":refs,
        }))
        .unwrap();
        legacy_pins::review(&bytes, platform).unwrap()
    }

    fn observe_folder_access(path: &Path) -> File {
        let path = CString::new(path.as_os_str().as_bytes()).unwrap();
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        assert!(fd >= 0, "{}", io::Error::last_os_error());
        let watcher = unsafe { File::from_raw_fd(fd) };
        assert!(
            unsafe {
                libc::inotify_add_watch(
                    watcher.as_raw_fd(),
                    path.as_ptr(),
                    libc::IN_OPEN | libc::IN_ACCESS,
                )
            } >= 0,
            "{}",
            io::Error::last_os_error(),
        );
        watcher
    }

    #[test]
    fn review_and_cancel_write_nothing_and_apply_keeps_exact_inert_order() {
        let f = Fixture::new();
        let existing = f.root.join(r"Literal\Name");
        fs::create_dir(&existing).unwrap();
        let linked = f.root.join("linked");
        symlink(&existing, &linked).unwrap();
        let missing = f.root.join("missing");
        let preferences = f.dir.join("appearance.json");
        fs::write(&preferences, b"fixture untouched").unwrap();
        let mut watch = observe_folder_access(&existing);
        let refs = [
            missing.to_str().unwrap(),
            linked.to_str().unwrap(),
            existing.to_str().unwrap(),
        ];
        let draft = f.draft(&refs).unwrap();
        assert_eq!(draft.review().references(), &refs);
        assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 1);
        drop(draft);
        assert!(!f.file().exists() && !f.lock().exists());

        let duplicated_refs = [refs[0], refs[1], refs[0], refs[2]];
        let draft = f.draft(&duplicated_refs).unwrap();
        assert_eq!(draft.review().duplicates(), 1);
        assert_eq!(draft.apply(), Ok(Publication::Created));
        let info = fs::metadata(f.file()).unwrap();
        assert_eq!(info.mode() & 0o7777, 0o600);
        assert_eq!(info.uid(), unsafe { libc::geteuid() });
        assert_eq!(info.nlink(), 1);
        assert_eq!(fs::metadata(f.lock()).unwrap().mode() & 0o7777, 0o600);
        let expected: Vec<_> = refs.iter().map(PathBuf::from).collect();
        assert_eq!(f.store().load().unwrap().pins(), &expected);
        let json: serde_json::Value = serde_json::from_slice(&fs::read(f.file()).unwrap()).unwrap();
        assert_eq!(json["place_order"], json!([]));
        assert_eq!(fs::read(&preferences).unwrap(), b"fixture untouched");
        assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 3);
        assert!(!missing.exists());
        assert!(
            fs::symlink_metadata(linked)
                .unwrap()
                .file_type()
                .is_symlink()
        );

        let mut events = [0; 512];
        assert_eq!(
            watch.read(&mut events).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        // Positive audience for the watch: only this explicit observation
        // opens the target after review, apply, and ordinary profile load.
        drop(File::open(existing).unwrap());
        assert!(watch.read(&mut events).unwrap() > 0);
    }

    #[test]
    fn rejects_empty_foreign_expired_and_all_existing_sidebar_leaf_types() {
        let f = Fixture::new();
        assert!(matches!(f.draft(&[]), Err(ImportError::NoPins)));
        assert!(matches!(
            prepare_under(
                &f.root,
                &f.file(),
                transfer(Platform::Windows, &[r"\\?\C:\Fixture"])
            ),
            Err(ImportError::DifferentPlatform)
        ));
        let mut expired = f.draft(&["/example"]).unwrap();
        expired.binding.expire_for_test();
        assert_eq!(expired.apply(), Err(ImportError::Changed));
        for prior in [
            serde_json::to_vec(&SidebarPrefs::default()).unwrap(),
            br#"{"version":99}"#.to_vec(),
            b"malformed".to_vec(),
            Vec::new(),
        ] {
            fs::write(f.file(), &prior).unwrap();
            assert!(matches!(
                f.draft(&["/example"]),
                Err(ImportError::ExistingSidebar)
            ));
            assert_eq!(fs::read(f.file()).unwrap(), prior);
        }
        fs::remove_file(f.file()).unwrap();
        symlink(f.root.join("missing"), f.file()).unwrap();
        assert!(matches!(
            f.draft(&["/example"]),
            Err(ImportError::ExistingSidebar)
        ));
        assert!(
            fs::symlink_metadata(f.file())
                .unwrap()
                .file_type()
                .is_symlink()
        );
        fs::remove_file(f.file()).unwrap();
        fs::create_dir(f.file()).unwrap();
        assert!(matches!(
            f.draft(&["/example"]),
            Err(ImportError::ExistingSidebar)
        ));
        assert!(!f.lock().exists());
    }

    #[test]
    fn refuses_wrong_leaf_symlinks_and_writable_ancestors_without_creation() {
        let f = Fixture::new();
        let build_review = || transfer(Platform::Linux, &["/example"]);
        assert!(matches!(
            prepare_under(&f.root, &f.dir.join("appearance.json"), build_review()),
            Err(ImportError::DestinationUnavailable)
        ));
        let other = f.root.join("plain");
        fs::write(&other, b"unrelated").unwrap();
        symlink(&other, f.lock()).unwrap();
        let draft = f.draft(&["/example"]).unwrap();
        assert_eq!(draft.apply(), Err(ImportError::DestinationUnavailable));
        assert_eq!(fs::read(&other).unwrap(), b"unrelated");
        assert!(!f.file().exists());
        let alias = f.root.join("alias");
        symlink(f.dir.parent().unwrap(), &alias).unwrap();
        assert!(matches!(
            prepare_under(
                &f.root,
                &alias.join("wanderer-gpui/sidebar.json"),
                build_review()
            ),
            Err(ImportError::DestinationUnavailable)
        ));
        fs::set_permissions(f.dir.parent().unwrap(), fs::Permissions::from_mode(0o775)).unwrap();
        assert!(matches!(
            f.draft(&["/example"]),
            Err(ImportError::DestinationUnavailable)
        ));
        assert!(!f.file().exists());
    }

    #[test]
    fn ordinary_sidebar_writer_uses_same_lock_and_never_overwrites_after_import() {
        let f = Fixture::new();
        let store = f.store();
        let empty = store.load().unwrap();
        fs::write(f.lock(), b"existing lock bytes").unwrap();
        fs::set_permissions(f.lock(), fs::Permissions::from_mode(0o644)).unwrap();
        let ordinary = OpenOptions::new()
            .read(true)
            .write(true)
            .open(f.lock())
            .unwrap();
        ordinary.try_lock().unwrap();
        assert_eq!(
            f.draft(&["/reviewed"]).unwrap().apply(),
            Err(ImportError::Busy)
        );
        assert!(!f.file().exists());
        drop(ordinary);
        assert_eq!(
            f.draft(&["/reviewed"]).unwrap().apply(),
            Ok(Publication::Created)
        );
        let bytes = fs::read(f.file()).unwrap();
        let mut changed = empty.clone();
        changed.pin("/late ordinary edit".into());
        assert_eq!(
            store.save(&empty, &changed).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(f.file()).unwrap(), bytes);
        assert_eq!(fs::read(f.lock()).unwrap(), b"existing lock bytes");
    }

    #[test]
    fn concurrent_imports_use_one_destination_and_rebinding_parent_never_retargets() {
        let f = Fixture::new();
        let first = f.draft(&["/one"]).unwrap();
        let second = f.draft(&["/two"]).unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let worker_barrier = barrier.clone();
        let worker = std::thread::spawn(move || {
            worker_barrier.wait();
            first.apply()
        });
        barrier.wait();
        let second_outcome = second.apply();
        let first_outcome = worker.join().unwrap();
        assert_eq!(
            [first_outcome, second_outcome]
                .into_iter()
                .filter(|res| *res == Ok(Publication::Created))
                .count(),
            1
        );
        assert!(
            [first_outcome, second_outcome]
                .into_iter()
                .any(|res| matches!(res, Err(ImportError::Busy | ImportError::ExistingSidebar)))
        );
        let expected = if first_outcome.is_ok() {
            "/one"
        } else {
            "/two"
        };
        assert_eq!(f.store().load().unwrap().pins(), &[PathBuf::from(expected)]);

        let displaced = Fixture::new();
        let draft = displaced.draft(&["/reviewed"]).unwrap();
        let original = displaced.root.join("moved-parent");
        fs::rename(&displaced.dir, &original).unwrap();
        fs::create_dir(&displaced.dir).unwrap();
        assert_eq!(draft.apply(), Err(ImportError::Changed));
        assert!(!displaced.file().exists());
        assert!(!displaced.lock().exists());
        assert_eq!(fs::read_dir(original).unwrap().count(), 0);
    }

    #[test]
    fn real_late_create_wins_and_post_link_uncertainty_preserves_exact_bytes() {
        let f = Fixture::new();
        let draft = f.draft(&["/reviewed"]).unwrap();
        assert_eq!(
            draft.binding.create_at_test_boundaries(
                &draft.bytes,
                || fs::write(f.file(), b"external competing file").unwrap(),
                || panic!("must not publish over the real competing file"),
            ),
            Err(CreationError::Occupied)
        );
        assert_eq!(fs::read(f.file()).unwrap(), b"external competing file");

        let f = Fixture::new();
        let draft = f.draft(&["/reviewed"]).unwrap();
        let moved = f.dir.join("moved.json");
        assert_eq!(
            draft.binding.create_at_test_boundaries(
                &draft.bytes,
                || {},
                || fs::rename(f.file(), &moved).unwrap(),
            ),
            Ok(Publication::CreatedNeedsVerification),
        );
        assert_eq!(fs::read(moved).unwrap(), draft.bytes);
        assert!(!f.file().exists());
        assert_eq!(fs::read_dir(f.dir).unwrap().count(), 2);
    }
}
