//! Review one nominated public Linux tags transfer, never discover a source.
//! A checked review has no storage, write, or entry authorization.
use super::{MAX_TRANSFER_BYTES, Platform, ReviewError, TransferReview};
use crate::{
    editor_save_as::open_beneath, operation_linux_io::mount_id, workspace_paths_linux as paths,
};
use std::{
    fmt,
    fs::{File, Metadata, OpenOptions},
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewFileError {
    ChooseLocalJson,
    Unavailable,
    Changed,
    Transfer(ReviewError),
}

impl fmt::Display for ReviewFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ChooseLocalJson => {
                f.write_str("Choose one public, ordinary local .json transfer file.")
            }
            Self::Unavailable => {
                f.write_str("The selected tags transfer file could not be checked.")
            }
            Self::Changed => {
                f.write_str("The selected tags transfer file changed. Choose it again.")
            }
            Self::Transfer(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for ReviewFileError {}

/// A read-only observation tied to the nominated source. Neither the held
/// objects nor its raw bytes are exposed. Not a lock against later changes.
pub struct ReviewedTagTransfer {
    source: SelectedFile,
    bytes: Vec<u8>,
    review: TransferReview,
}

impl ReviewedTagTransfer {
    pub fn review(&self) -> &TransferReview {
        &self.review
    }

    /// Recheck path, parent, source identity and exact complete bytes. Does
    /// not trust or open any display hint inside the transfer.
    pub fn revalidate(&self) -> Result<(), ReviewFileError> {
        self.source.verify_bytes(&self.bytes)
    }
}

/// Run on a worker for a user-nominated absolute path. The transfer must
/// declare Linux; no path or platform is inferred from its tag references.
pub fn review_file(selected: &Path) -> Result<ReviewedTagTransfer, ReviewFileError> {
    let source = SelectedFile::open(selected)?;
    let bytes = source.read_snapshot()?;
    finish_review(source, bytes)
}

fn finish_review(
    source: SelectedFile,
    bytes: Vec<u8>,
) -> Result<ReviewedTagTransfer, ReviewFileError> {
    let review = super::review(&bytes, Platform::Linux).map_err(ReviewFileError::Transfer);
    // A changed source takes priority even when the stale snapshot would
    // have produced a schema error or a seemingly valid review.
    source.verify_bytes(&bytes)?;
    Ok(ReviewedTagTransfer {
        source,
        bytes,
        review: review?,
    })
}

fn validate_path(path: &Path) -> Result<(), ReviewFileError> {
    let Some(relative) = path.to_str().and_then(|raw| raw.strip_prefix('/')) else {
        return Err(ReviewFileError::ChooseLocalJson);
    };
    if relative.len() >= 4096
        || relative.chars().any(char::is_control)
        || relative
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.'))
        || ["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| path.starts_with(root))
        || !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err(ReviewFileError::ChooseLocalJson);
    }
    Ok(())
}

fn exact_path(held: &File, expected: &Path) -> bool {
    paths::checked_path(held, expected)
        .is_ok_and(|current| current.as_os_str() == expected.as_os_str())
}

#[derive(Eq, PartialEq)]
struct Object {
    device: u64,
    inode: u64,
    mount: String,
}

impl Object {
    fn inspect(file: &File, info: &Metadata) -> Result<Self, ReviewFileError> {
        if info.ino() == 0 {
            return Err(ReviewFileError::Unavailable);
        }
        Ok(Self {
            device: info.dev(),
            inode: info.ino(),
            mount: mount_id(file).map_err(|_| ReviewFileError::Unavailable)?,
        })
    }
}

struct CheckedParent {
    path: PathBuf,
    held: File,
    object: Object,
}

impl CheckedParent {
    fn open(path: &Path) -> Result<Self, ReviewFileError> {
        let held = paths::directory(path).map_err(|_| ReviewFileError::Unavailable)?;
        if !exact_path(&held, path) {
            return Err(ReviewFileError::Unavailable);
        }
        // This existing helper only checks the nominated directory's local
        // filesystem via fstatfs. No write access or permission is requested.
        paths::verify_write_directory(&held, path).map_err(|_| ReviewFileError::ChooseLocalJson)?;
        let metadata = held.metadata().map_err(|_| ReviewFileError::Unavailable)?;
        let object = Object::inspect(&held, &metadata)?;
        Ok(Self {
            path: path.to_owned(),
            held,
            object,
        })
    }

    fn is_current(&self) -> bool {
        exact_path(&self.held, &self.path)
            && Self::open(&self.path).is_ok_and(|current| current.object == self.object)
    }

    fn child(&self, path: &Path) -> Result<(File, Revision), ReviewFileError> {
        let leaf = Path::new(path.file_name().ok_or(ReviewFileError::ChooseLocalJson)?);
        // O_PATH checks the slot before opening it for data, including when a
        // maliciously replaced name points to a non-file or a nested mount.
        let held = open_beneath(&self.held, leaf, libc::O_PATH, 0)
            .map_err(|_| ReviewFileError::Unavailable)?;
        let version = Revision::inspect(&held)?;
        if version.object.mount != self.object.mount || version.object.device != self.object.device
        {
            return Err(ReviewFileError::ChooseLocalJson);
        }
        if !exact_path(&held, path) {
            return Err(ReviewFileError::Unavailable);
        }
        Ok((held, version))
    }
}

#[derive(Eq, PartialEq)]
struct Revision {
    object: Object,
    length: u64,
    mode: u32,
    owner: u32,
    group: u32,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Revision {
    fn inspect(file: &File) -> Result<Self, ReviewFileError> {
        let info = file.metadata().map_err(|_| ReviewFileError::Unavailable)?;
        if !info.is_file() || info.nlink() != 1 {
            return Err(ReviewFileError::ChooseLocalJson);
        }
        Ok(Self {
            object: Object::inspect(file, &info)?,
            length: info.len(),
            mode: info.mode(),
            owner: info.uid(),
            group: info.gid(),
            modified: (info.mtime(), info.mtime_nsec()),
            changed: (info.ctime(), info.ctime_nsec()),
        })
    }
}

struct SelectedFile {
    path: PathBuf,
    parent: CheckedParent,
    held: File,
    version: Revision,
}

impl SelectedFile {
    fn open(selected: &Path) -> Result<Self, ReviewFileError> {
        validate_path(selected)?;
        let parent =
            CheckedParent::open(selected.parent().ok_or(ReviewFileError::ChooseLocalJson)?)?;
        let (pinned, version) = parent.child(selected)?;
        if version.length > MAX_TRANSFER_BYTES as u64 {
            return Err(ReviewFileError::Transfer(ReviewError::TooLarge));
        }
        // Only open our own checked descriptor, not a second untrusted path.
        // It stays pinned during the open and subsequent comparisons.
        let held = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
            .map_err(|_| ReviewFileError::Unavailable)?;
        let source = Self {
            path: selected.to_owned(),
            parent,
            held,
            version,
        };
        source.verify()?;
        Ok(source)
    }

    fn verify(&self) -> Result<(), ReviewFileError> {
        if self.parent.is_current()
            && exact_path(&self.held, &self.path)
            && Revision::inspect(&self.held).is_ok_and(|current| current == self.version)
            && self
                .parent
                .child(&self.path)
                .is_ok_and(|(_, current)| current == self.version)
        {
            Ok(())
        } else {
            Err(ReviewFileError::Changed)
        }
    }

    fn read_exact(&self, bytes: &mut [u8], offset: u64) -> Result<(), ReviewFileError> {
        if self.held.read_exact_at(bytes, offset).is_err() {
            self.verify()?;
            return Err(ReviewFileError::Unavailable);
        }
        Ok(())
    }

    fn read_snapshot(&self) -> Result<Vec<u8>, ReviewFileError> {
        self.verify()?;
        let mut bytes = vec![0; self.version.length as usize];
        self.read_exact(&mut bytes, 0)?;
        self.verify()?;
        Ok(bytes)
    }

    fn verify_bytes(&self, expected: &[u8]) -> Result<(), ReviewFileError> {
        self.verify()?;
        if expected.len() as u64 != self.version.length {
            return Err(ReviewFileError::Changed);
        }
        const CHUNK: usize = 8192;
        let mut scratch = [0; CHUNK];
        for (index, chunk) in expected.chunks(CHUNK).enumerate() {
            let read = &mut scratch[..chunk.len()];
            self.read_exact(read, (index * CHUNK) as u64)?;
            if read != chunk {
                return Err(ReviewFileError::Changed);
            }
        }
        self.verify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::transfer::{Counts, Readiness};
    use serde_json::json;
    use std::{
        ffi::{CString, OsString},
        fs,
        os::unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{PermissionsExt, symlink},
        },
    };

    const TAG: &str = "00000000000000000000000000000001";
    const REFERENCE: &str = "00000000000000000000000000000010";

    fn valid(platform: &str) -> Vec<u8> {
        json!({
            "format":"wanderer-tags-transfer","version":1,"source":"1.5.0","platform":platform,
            "catalog":{"version":1,"tags":[{"id":TAG,"name":"Review"}],"assignments":[]}
        })
        .to_string()
        .into_bytes()
    }

    struct Fixture {
        root: tempfile::TempDir,
        parent: PathBuf,
        path: PathBuf,
    }

    impl Fixture {
        fn new(bytes: &[u8]) -> Self {
            let root = tempfile::Builder::new()
                .prefix("wanderer-tags-reader-")
                .tempdir()
                .unwrap();
            let parent = root.path().join("Synthetic transfers");
            let path = parent.join("Tags.JSON");
            fs::create_dir(&parent).unwrap();
            fs::write(&path, bytes).unwrap();
            Self { root, parent, path }
        }
    }

    #[test]
    fn review_is_read_only_and_linux_only_with_repeat_exact_revalidation() {
        let bytes = valid("linux");
        let fixture = Fixture::new(&bytes);
        fs::set_permissions(&fixture.path, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&fixture.parent, fs::Permissions::from_mode(0o555)).unwrap();
        let result = review_file(&fixture.path).unwrap();
        assert_eq!(result.review().readiness, Readiness::Ready);
        assert_eq!(result.review().declared_source.platform, Platform::Linux);
        assert_eq!(
            result.review().summary.tags,
            Counts {
                received: 1,
                kept: 1,
                skipped: 0
            }
        );
        assert_eq!(
            result.review().candidate().unwrap().tags()[0].id().as_str(),
            TAG
        );
        assert!(result.revalidate().is_ok());
        assert!(result.revalidate().is_ok());
        assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
        fs::set_permissions(&fixture.parent, fs::Permissions::from_mode(0o700)).unwrap();
        let foreign = Fixture::new(&valid("windows"));
        assert_eq!(
            review_file(&foreign.path).err(),
            Some(ReviewFileError::Transfer(
                ReviewError::TargetPlatformMismatch
            ))
        );
    }

    #[test]
    fn saved_hints_stay_detached_even_with_a_valid_reference_record() {
        let hint = "/synthetic-tags-fixture/no-authority/never-follow.txt";
        let mut body: serde_json::Value = serde_json::from_slice(&valid("linux")).unwrap();
        body["catalog"]["assignments"] = json!([{
            "id":REFERENCE,"name":"Only a label","tagIds":[TAG],
            "identity":{
                "path":hint,"filesystemId":"10000000000000000000000000000000",
                "objectId":"00000001:00000002:3478","birth":"123","isDirectory":false
            }
        }]);
        let fixture = Fixture::new(&serde_json::to_vec(&body).unwrap());
        let result = review_file(&fixture.path).unwrap();
        assert_eq!(result.review().summary.references.kept, 1);
        assert_eq!(
            result.review().candidate().unwrap().assignments()[0]
                .reference()
                .display_hint(),
            hint
        );
        assert!(result.revalidate().is_ok());
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
    }

    #[test]
    fn rejects_nonpublic_lexical_paths_without_opening_them() {
        for path in [
            "relative.json",
            "/synthetic/.hidden.json",
            "/synthetic/.hidden/file.json",
            "/synthetic/../real.json",
            "/synthetic/./real.json",
            "/synthetic//real.json",
            "/synthetic/file.json/",
            "/synthetic/file.txt",
            "/synthetic/file\0.json",
            "/proc/example.json",
            "/sys/device.json",
            "/dev/example.json",
        ] {
            assert_eq!(
                validate_path(Path::new(path)),
                Err(ReviewFileError::ChooseLocalJson),
                "{path:?}"
            );
        }
        let overlong = format!("/synthetic/{}.json", "a".repeat(4096));
        assert_eq!(
            validate_path(Path::new(&overlong)),
            Err(ReviewFileError::ChooseLocalJson)
        );
        let invalid_utf8 =
            PathBuf::from(OsString::from_vec(b"/synthetic/invalid\xff.json".to_vec()));
        assert_eq!(
            validate_path(&invalid_utf8),
            Err(ReviewFileError::ChooseLocalJson)
        );
    }

    #[test]
    fn links_directories_and_fifos_are_never_opened_for_transfer_data() {
        let fixture = Fixture::new(&valid("linux"));
        let alias = fixture.parent.join("Hardlink.json");
        fs::hard_link(&fixture.path, &alias).unwrap();
        assert_eq!(
            review_file(&fixture.path).err(),
            Some(ReviewFileError::ChooseLocalJson)
        );
        assert_eq!(
            review_file(&alias).err(),
            Some(ReviewFileError::ChooseLocalJson)
        );
        fs::remove_file(alias).unwrap();
        let link = fixture.parent.join("Link.json");
        symlink(&fixture.path, &link).unwrap();
        assert!(review_file(&link).is_err());
        let dir_link = fixture.root.path().join("Folder link");
        symlink(&fixture.parent, &dir_link).unwrap();
        assert!(review_file(&dir_link.join("Tags.JSON")).is_err());
        let dir = fixture.parent.join("Directory.json");
        fs::create_dir(&dir).unwrap();
        assert_eq!(
            review_file(&dir).err(),
            Some(ReviewFileError::ChooseLocalJson)
        );
        let fifo = fixture.parent.join("Pipe.json");
        let fifo_name = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: Only our synthetic path, with a live C string.
        assert_eq!(unsafe { libc::mkfifo(fifo_name.as_ptr(), 0o600) }, 0);
        assert_eq!(
            review_file(&fifo).err(),
            Some(ReviewFileError::ChooseLocalJson)
        );
    }

    #[test]
    fn bounds_source_before_read_and_routes_structural_error_without_logged_data() {
        let malformed = Fixture::new(b"{synthetic content that must not enter error text}");
        let error = review_file(&malformed.path).err().unwrap();
        assert_eq!(
            error,
            ReviewFileError::Transfer(ReviewError::InvalidDocument)
        );
        assert!(!error.to_string().contains("synthetic content"));
        assert!(!error.to_string().contains("Tags.JSON"));
        let large = Fixture::new(b"");
        OpenOptions::new()
            .write(true)
            .open(&large.path)
            .unwrap()
            .set_len(MAX_TRANSFER_BYTES as u64 + 1)
            .unwrap();
        assert_eq!(
            review_file(&large.path).err(),
            Some(ReviewFileError::Transfer(ReviewError::TooLarge))
        );
    }

    #[test]
    fn exact_bytes_and_after_decode_checks_fail_closed_independently_of_valid_json() {
        let fixture = Fixture::new(&valid("linux"));
        let source = SelectedFile::open(&fixture.path).unwrap();
        let mut bytes = source.read_snapshot().unwrap();
        bytes[0] = b'[';
        // The file didn't change; the supplied snapshot is simply not exact.
        assert_eq!(source.verify_bytes(&bytes), Err(ReviewFileError::Changed));

        let fixture = Fixture::new(b"{bad saved json");
        let source = SelectedFile::open(&fixture.path).unwrap();
        let snapshot = source.read_snapshot().unwrap();
        fs::write(&fixture.path, valid("linux")).unwrap();
        assert_eq!(
            finish_review(source, snapshot).err(),
            Some(ReviewFileError::Changed)
        );
    }

    #[test]
    fn previously_reviewed_source_or_parent_cannot_be_replaced_or_rebound() {
        let bytes = valid("linux");
        let fixture = Fixture::new(&bytes);
        let edited = review_file(&fixture.path).unwrap();
        let mut different = bytes.clone();
        let index = different.iter().position(|&byte| byte == b'R').unwrap();
        different[index] = b'Z';
        fs::write(&fixture.path, different).unwrap();
        assert_eq!(edited.revalidate(), Err(ReviewFileError::Changed));
        fs::write(&fixture.path, &bytes).unwrap();
        let same_bytes = review_file(&fixture.path).unwrap();
        fs::rename(&fixture.path, fixture.parent.join("Parked.json")).unwrap();
        fs::write(&fixture.path, &bytes).unwrap();
        assert_eq!(same_bytes.revalidate(), Err(ReviewFileError::Changed));

        let moved = review_file(&fixture.path).unwrap();
        let old_parent = fixture.root.path().join("Moved parent");
        fs::rename(&fixture.parent, &old_parent).unwrap();
        fs::create_dir(&fixture.parent).unwrap();
        fs::write(&fixture.path, &bytes).unwrap();
        assert_eq!(moved.revalidate(), Err(ReviewFileError::Changed));
        let linked = review_file(&fixture.path).unwrap();
        fs::hard_link(&fixture.path, fixture.parent.join("Now linked.json")).unwrap();
        assert_eq!(linked.revalidate(), Err(ReviewFileError::Changed));
    }
}
