//! Checked, deliberately nominated Linux file review and anonymous staging.
//! No visible copy, publication, clipboard, journal, or selection authority.
use crate::{
    editor_save_as::open_beneath, operation_linux_io::mount_id, workspace_paths_linux as paths,
};
use std::{
    collections::HashSet,
    ffi::CString,
    fs::{self, File, Metadata},
    io,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

mod staging;
pub use staging::{CopyCancellation, StagedCopy};

const MAX_FILES: usize = 8;
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 4 * MAX_FILE_BYTES;
const MAX_PATH_BYTES: usize = 4096;
const MAX_LEAF_BYTES: usize = 255;
const REVIEW_LIFETIME: Duration = Duration::from_secs(300);
const SOURCE_CHANGED: &str = "A reviewed source changed. Review the files again.";
const FOLDER_CHANGED: &str = "A reviewed folder or mount changed. Review the files again.";

#[derive(Debug, Eq, Hash, PartialEq)]
struct Object {
    device: u64,
    inode: u64,
    mount: String,
}

impl Object {
    fn read(file: &File, meta: &Metadata) -> Result<Self, String> {
        if meta.ino() == 0 {
            return Err("File identity is unavailable.".into());
        }
        Ok(Self {
            device: meta.dev(),
            inode: meta.ino(),
            mount: mount_id(file)?,
        })
    }
}

struct Folder {
    path: PathBuf,
    fd: File,
    object: Object,
}

impl Folder {
    fn open(path: &Path) -> Result<Self, String> {
        let fd = paths::directory(path)?;
        require_path(&fd, path)?;
        paths::verify_write_directory(&fd, path)?;
        let meta = fd
            .metadata()
            .map_err(|_| "Folder identity is unavailable.")?;
        if !meta.is_dir() {
            return Err("Choose a checked local folder.".into());
        }
        Ok(Self {
            path: path.to_owned(),
            object: Object::read(&fd, &meta)?,
            fd,
        })
    }

    fn rebind(&self) -> Result<(), String> {
        if require_path(&self.fd, &self.path).is_err()
            || !Self::open(&self.path).is_ok_and(|current| current.object == self.object)
        {
            return Err(FOLDER_CHANGED.into());
        }
        Ok(())
    }

    fn require_vacant(&self, leaf: &CString) -> Result<(), String> {
        let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: The checked directory is held, leaf is a single C string
        // component, and stat can write a struct stat to its output pointer.
        let status = unsafe {
            libc::fstatat(
                self.fd.as_raw_fd(),
                leaf.as_ptr(),
                info.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if status == 0 {
            return Err("A file or folder with that name already exists.".into());
        }
        if io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT) {
            return Err("Could not check whether the destination name is available.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Stamp {
    object: Object,
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
    owner: u32,
    group: u32,
    mode: u32,
}

impl Stamp {
    fn read(file: &File) -> Result<Self, String> {
        let meta = file.metadata().map_err(|_| "A source is unavailable.")?;
        // SAFETY: geteuid has no pointer or state preconditions.
        let owner = unsafe { libc::geteuid() };
        if !meta.is_file() || meta.nlink() != 1 || meta.uid() != owner || meta.mode() & 0o7000 != 0
        {
            return Err("Choose owned regular files without links or special permissions.".into());
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err("Each reviewed file must be at most 1 GiB.".into());
        }
        Ok(Self {
            object: Object::read(file, &meta)?,
            len: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
            owner: meta.uid(),
            group: meta.gid(),
            mode: meta.mode(),
        })
    }
}

struct Source {
    leaf: CString,
    fd: File,
    stamp: Stamp,
}

impl Source {
    fn revalidate(&self, from: &Folder, path: &Path) -> Result<(), String> {
        let label = self.leaf.to_str().map_err(|_| SOURCE_CHANGED)?;
        let check = || -> Result<(), String> {
            require_path(&self.fd, path)?;
            if Stamp::read(&self.fd)? != self.stamp
                || source_slot(from, label, path)?.1 != self.stamp
            {
                return Err(SOURCE_CHANGED.into());
            }
            check_metadata(&self.fd)
        };
        check().map_err(|_| format!("“{label}”: {SOURCE_CHANGED}"))
    }
}

/// Display-only facts about one nominated file. This is not a copy capability.
#[derive(Debug, PartialEq, Eq)]
pub struct CopyReviewRow {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub bytes: u64,
}

/// A short-lived in-memory binding of nominated files and the exact destination.
/// Owned descriptors are private; this value cannot be cloned or deserialized.
/// No current API can publish it; dropping the review never stages or writes.
pub struct ReviewedCopy {
    from: Folder,
    to: Folder,
    sources: Vec<Source>,
    rows: Vec<CopyReviewRow>,
    bytes: u64,
    prepared_at: Instant,
}

fn blocked_component(name: &str) -> bool {
    name == ".wanderer-batch-receipts"
        || [
            ".wanderer-copy-",
            ".wanderer-drop-",
            ".wanderer-recovery-",
            ".wanderer-staging",
            ".wanderer-undo-",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn check_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || !path
            .to_str()
            .is_some_and(|name| name.len() <= MAX_PATH_BYTES && !name.chars().any(char::is_control))
        || path.components().any(|part| match part {
            std::path::Component::RootDir => false,
            std::path::Component::Normal(name) => name.to_str().is_none_or(blocked_component),
            _ => true,
        })
        || ["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| path.starts_with(root))
    {
        return Err("Choose an ordinary checked local path, not a system or staging item.".into());
    }
    Ok(())
}

fn require_path(file: &File, path: &Path) -> Result<(), String> {
    if fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .is_ok_and(|actual| actual.as_os_str() == path.as_os_str())
    {
        Ok(())
    } else {
        Err("Use the full checked path; the item may have changed.".into())
    }
}

fn checked_leaf(name: &str) -> Result<CString, String> {
    if name.is_empty()
        || name.len() > MAX_LEAF_BYTES
        || matches!(name, "." | "..")
        || name.contains('/')
        || name.chars().any(char::is_control)
        || blocked_component(name)
    {
        return Err("Choose one ordinary file name.".into());
    }
    CString::new(name).map_err(|_| "Choose one ordinary file name.".into())
}

fn source_slot(from: &Folder, name: &str, path: &Path) -> Result<(File, Stamp), String> {
    let slot = open_beneath(&from.fd, Path::new(name), libc::O_PATH, 0)?;
    require_path(&slot, path)?;
    let stamp = Stamp::read(&slot)?;
    if stamp.object.mount != from.object.mount || stamp.object.device != from.object.device {
        return Err("A reviewed file is on a different mount from its folder.".into());
    }
    Ok((slot, stamp))
}

fn check_metadata(file: &File) -> Result<(), String> {
    // SAFETY: a null buffer with zero bytes asks only for the list size. Any
    // unavailable check, ACL or other listed attributes are refused, not lost.
    if unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } != 0 {
        return Err("Extended metadata could not be ruled out for a reviewed file.".into());
    }
    Ok(())
}

/// Prepare 2–8 regular, directly named files from one checked local folder.
/// Nomination is not authority to perform any operation. This performs no
/// writes and does not promise that the filesystem can preserve metadata or
/// atomically publish a future copy. On-demand preflight is advisory only.
pub fn prepare(
    home: &Path,
    source_folder: &Path,
    destination_folder: &Path,
    names: &[String],
) -> Result<ReviewedCopy, String> {
    if !(2..=MAX_FILES).contains(&names.len()) {
        return Err("Review 2 to 8 files at a time.".into());
    }
    check_path(source_folder)?;
    check_path(destination_folder)?;
    let _ = paths::write_root(home, &[source_folder, destination_folder])?;
    let from = Folder::open(source_folder)?;
    let to = Folder::open(destination_folder)?;
    // A second mount of the same directory is also not a separate destination.
    if (from.object.device, from.object.inode) == (to.object.device, to.object.inode) {
        return Err("Choose a different destination folder.".into());
    }
    let mut sources = Vec::with_capacity(names.len());
    let mut rows = Vec::with_capacity(names.len());
    let mut bytes = 0_u64;
    let mut seen_leaves = HashSet::with_capacity(names.len());
    for name in names {
        let leaf = checked_leaf(name)?;
        // Advisory only: a future publisher must enforce real filesystem
        // equivalence by atomic no-replace, including aliases not folded here.
        if !seen_leaves.insert(name.to_lowercase()) {
            return Err("Choose distinct destination names.".into());
        }
        let source = source_folder.join(name);
        let destination = destination_folder.join(name);
        check_path(&source)?;
        check_path(&destination)?;
        let (slot, stamp) = source_slot(&from, name, &source)?;
        if sources
            .iter()
            .any(|item: &Source| item.stamp.object == stamp.object)
        {
            return Err("A file was nominated more than once.".into());
        }
        // The open is to the already classified regular object, never another
        // walk through the nominated path. Rebind and compare both descriptors.
        let fd = File::open(format!("/proc/self/fd/{}", slot.as_raw_fd()))
            .map_err(|_| "A reviewed file cannot be read.")?;
        require_path(&fd, &source)?;
        check_metadata(&fd)?;
        if Stamp::read(&fd)? != stamp || Stamp::read(&slot)? != stamp {
            return Err(SOURCE_CHANGED.into());
        }
        bytes = bytes
            .checked_add(stamp.len)
            .filter(|total| *total <= MAX_TOTAL_BYTES)
            .ok_or("The reviewed files exceed 4 GiB in total.")?;
        rows.push(CopyReviewRow {
            source,
            destination,
            bytes: stamp.len,
        });
        sources.push(Source { leaf, fd, stamp });
    }
    let prepared = ReviewedCopy {
        from,
        to,
        sources,
        rows,
        bytes,
        prepared_at: Instant::now(),
    };
    prepared.revalidate()?;
    Ok(prepared)
}

impl ReviewedCopy {
    /// Pane group preflight deliberately narrows Copy as well as Move to one
    /// checked mount. A second mount of the same device is still refused.
    pub(crate) fn require_same_mount(&self) -> Result<(), String> {
        if self.from.object.device != self.to.object.device
            || self.from.object.mount != self.to.object.mount
        {
            return Err("Choose two folders on the same checked mount.".into());
        }
        Ok(())
    }

    pub fn rows(&self) -> &[CopyReviewRow] {
        &self.rows
    }

    pub fn total_bytes(&self) -> u64 {
        self.bytes
    }

    /// Compare a displayed row to the source first pinned by this review.
    /// A listing has whole-second mtime and does not prove prior inode identity.
    pub(crate) fn matches_listed_source(
        &self,
        index: usize,
        size: Option<u64>,
        modified: Option<u64>,
    ) -> bool {
        self.sources.get(index).is_some_and(|source| {
            size == Some(source.stamp.len)
                && u64::try_from(source.stamp.mtime.0)
                    .is_ok_and(|seconds| modified == Some(seconds))
        })
    }

    /// Check the live nomination without creating or reserving anything.
    /// Success says nothing about future publication or subsequent changes.
    pub fn revalidate(&self) -> Result<(), String> {
        if self.prepared_at.elapsed() >= REVIEW_LIFETIME {
            return Err("This copy review expired. Review the files again.".into());
        }
        self.from.rebind()?;
        self.to.rebind()?;
        for (source, row) in self.sources.iter().zip(&self.rows) {
            let label = source.leaf.to_str().map_err(|_| SOURCE_CHANGED)?;
            source.revalidate(&self.from, &row.source)?;
            self.to
                .require_vacant(&source.leaf)
                .map_err(|reason| format!("“{label}”: {reason}"))?;
        }
        self.from.rebind()?;
        self.to.rebind()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        ffi::CString,
        os::unix::{
            ffi::OsStrExt,
            fs::{PermissionsExt, symlink},
        },
    };

    struct Fixture {
        root: tempfile::TempDir,
        from: PathBuf,
        to: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let from = root.path().join("From");
            let to = root.path().join("To");
            fs::create_dir(&from).unwrap();
            fs::create_dir(&to).unwrap();
            fs::write(from.join("a (notes).txt"), b"first").unwrap();
            fs::write(from.join("β.txt"), b"other bytes").unwrap();
            Self { root, from, to }
        }

        fn review(&self) -> Result<ReviewedCopy, String> {
            self.named(&["a (notes).txt", "β.txt"])
        }

        fn named(&self, names: &[&str]) -> Result<ReviewedCopy, String> {
            let names = names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>();
            prepare(self.root.path(), &self.from, &self.to, &names)
        }

        fn empty_destination(&self) {
            assert_eq!(fs::read_dir(&self.to).unwrap().count(), 0);
        }
    }

    #[test]
    fn displays_exact_order_paths_and_byte_counts_without_creating_anything() {
        let fixture = Fixture::new();
        let reviewed = fixture.named(&["β.txt", "a (notes).txt"]).unwrap();
        assert_eq!(reviewed.total_bytes(), 16);
        assert_eq!(
            reviewed.rows(),
            &[
                CopyReviewRow {
                    source: fixture.from.join("β.txt"),
                    destination: fixture.to.join("β.txt"),
                    bytes: 11,
                },
                CopyReviewRow {
                    source: fixture.from.join("a (notes).txt"),
                    destination: fixture.to.join("a (notes).txt"),
                    bytes: 5,
                },
            ]
        );
        assert_eq!(reviewed.revalidate(), Ok(()));
        fixture.empty_destination();
        drop(reviewed);
        fixture.empty_destination();
        assert_eq!(
            fs::read(fixture.from.join("β.txt")).unwrap(),
            b"other bytes"
        );
    }

    #[test]
    fn dropping_or_expiring_a_review_creates_nothing() {
        let fixture = Fixture::new();
        let mut reviewed = fixture.review().unwrap();
        reviewed.prepared_at -= REVIEW_LIFETIME;
        assert!(reviewed.revalidate().unwrap_err().contains("expired"));
        drop(reviewed);
        fixture.empty_destination();
    }

    #[test]
    fn revalidation_refuses_changed_source_or_source_folder() {
        let fixture = Fixture::new();
        let reviewed = fixture.review().unwrap();
        fs::write(fixture.from.join("β.txt"), b"longer content").unwrap();
        assert!(
            reviewed
                .revalidate()
                .unwrap_err()
                .contains("source changed")
        );
        let reviewed = fixture.review().unwrap();
        let archived = fixture.root.path().join("From renamed");
        fs::rename(&fixture.from, &archived).unwrap();
        fs::create_dir(&fixture.from).unwrap();
        fs::write(fixture.from.join("a (notes).txt"), b"first").unwrap();
        fs::write(fixture.from.join("β.txt"), b"longer content").unwrap();
        assert!(
            reviewed
                .revalidate()
                .unwrap_err()
                .contains("folder or mount changed")
        );
        fixture.empty_destination();
    }

    #[test]
    fn revalidation_refuses_different_file_at_the_same_name() {
        let fixture = Fixture::new();
        let reviewed = fixture.review().unwrap();
        fs::rename(fixture.from.join("β.txt"), fixture.from.join("β.old")).unwrap();
        fs::write(fixture.from.join("β.txt"), b"other bytes").unwrap();
        assert!(
            reviewed
                .revalidate()
                .unwrap_err()
                .contains("source changed")
        );
        fixture.empty_destination();
    }

    #[test]
    fn destination_is_bound_and_late_occupants_are_not_modified() {
        let fixture = Fixture::new();
        let reviewed = fixture.review().unwrap();
        fs::create_dir(fixture.to.join("β.txt")).unwrap();
        assert!(
            reviewed
                .revalidate()
                .unwrap_err()
                .contains("already exists")
        );
        assert!(!fixture.to.join("a (notes).txt").exists());
        fs::remove_dir(fixture.to.join("β.txt")).unwrap();
        let archived = fixture.root.path().join("To renamed");
        fs::rename(&fixture.to, &archived).unwrap();
        fs::create_dir(&fixture.to).unwrap();
        assert!(
            reviewed
                .revalidate()
                .unwrap_err()
                .contains("folder or mount changed")
        );
        assert_eq!(fs::read_dir(archived).unwrap().count(), 0);
        fixture.empty_destination();
    }

    #[test]
    fn destination_dangling_link_and_same_folder_are_refused() {
        let fixture = Fixture::new();
        symlink("missing", fixture.to.join("β.txt")).unwrap();
        assert!(fixture.review().err().unwrap().contains("already exists"));
        assert!(
            fs::symlink_metadata(fixture.to.join("β.txt"))
                .unwrap()
                .is_symlink()
        );
        let names = vec!["a (notes).txt".into(), "β.txt".into()];
        assert!(
            prepare(fixture.root.path(), &fixture.from, &fixture.from, &names)
                .err()
                .unwrap()
                .contains("different destination")
        );
    }

    #[test]
    fn refuses_linked_reserved_and_nonregular_sources_as_a_group() {
        let fixture = Fixture::new();
        symlink("β.txt", fixture.from.join("link")).unwrap();
        fs::hard_link(fixture.from.join("β.txt"), fixture.from.join("hardlink")).unwrap();
        fs::create_dir(fixture.from.join("folder")).unwrap();
        fs::write(fixture.from.join(".wanderer-batch-receipts"), b"local").unwrap();
        for name in [
            "link",
            "hardlink",
            "folder",
            ".wanderer-batch-receipts",
            "../From/β.txt",
            "",
        ] {
            assert!(fixture.named(&["a (notes).txt", name]).is_err(), "{name}");
        }
        symlink(&fixture.from, fixture.root.path().join("Alias")).unwrap();
        let names = vec!["a (notes).txt".into(), "β.txt".into()];
        assert!(
            prepare(
                fixture.root.path(),
                &fixture.root.path().join("Alias"),
                &fixture.to,
                &names
            )
            .is_err()
        );
        fixture.empty_destination();
    }

    #[test]
    fn refuses_special_permissions_and_extended_metadata() {
        let fixture = Fixture::new();
        let path = fixture.from.join("β.txt");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o4600)).unwrap();
        assert!(
            fixture
                .review()
                .err()
                .unwrap()
                .contains("special permissions")
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let reviewed = fixture.review().unwrap();
        let raw = CString::new(path.as_os_str().as_bytes()).unwrap();
        // The synthetic fixture is the only path modified. A destination on a
        // filesystem with no readable attribute list is already ineligible.
        let added = unsafe {
            libc::setxattr(
                raw.as_ptr(),
                c"user.wanderer-test".as_ptr(),
                c"fixture".as_ptr().cast(),
                7,
                0,
            )
        };
        assert_eq!(added, 0, "synthetic test requires user xattrs");
        assert!(reviewed.revalidate().is_err());
        assert!(
            fixture
                .review()
                .err()
                .unwrap()
                .contains("Extended metadata")
        );
        fixture.empty_destination();
    }

    #[test]
    fn enforces_count_case_conflicts_and_checked_byte_limits() {
        let fixture = Fixture::new();
        assert!(fixture.named(&["β.txt"]).is_err());
        assert!(fixture.named(&["β.txt"; 9]).is_err());
        fs::write(fixture.from.join("FILE"), b"first").unwrap();
        fs::write(fixture.from.join("file"), b"second").unwrap();
        assert!(
            fixture
                .named(&["FILE", "file"])
                .err()
                .unwrap()
                .contains("distinct")
        );
        let oversized = File::create(fixture.from.join("oversized")).unwrap();
        oversized.set_len(MAX_FILE_BYTES + 1).unwrap();
        assert!(
            fixture
                .named(&["β.txt", "oversized"])
                .err()
                .unwrap()
                .contains("at most 1 GiB")
        );
        let names = [
            "large-one",
            "large-two",
            "large-three",
            "large-four",
            "large-five",
        ];
        for name in names {
            File::create(fixture.from.join(name))
                .unwrap()
                .set_len(MAX_FILE_BYTES)
                .unwrap();
        }
        let review = fixture.named(&names[..4]).unwrap();
        assert_eq!(review.total_bytes(), MAX_TOTAL_BYTES);
        assert!(
            fixture
                .named(&names)
                .err()
                .unwrap()
                .contains("exceed 4 GiB")
        );
        fixture.empty_destination();
    }
}
