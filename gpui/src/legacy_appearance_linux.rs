//! Linux-only reader for one explicitly chosen local Wanderer transfer file.
//! This is a review service, not a profile loader or a persistence authority.

use crate::{
    appearance::Preferences,
    editor_save_as::open_beneath,
    legacy_appearance::{self, DecodeError, MAX_EXPORT_BYTES, ReviewPlan},
    legacy_pins,
    operation_linux_io::mount_id,
    workspace_paths_linux,
};
use std::{
    fmt,
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewFileError {
    ChooseLocalJson,
    Unavailable,
    Changed,
    Transfer(DecodeError),
    Pins(legacy_pins::ReviewError),
}

impl fmt::Display for ReviewFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ChooseLocalJson => f.write_str("Choose one ordinary local .json transfer file."),
            Self::Unavailable => f.write_str("The selected transfer file could not be checked."),
            Self::Changed => f.write_str("The selected transfer file changed. Choose it again."),
            Self::Transfer(error) => fmt::Display::fmt(error, f),
            Self::Pins(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for ReviewFileError {}

/// Review bytes from only the exact selected absolute path. Run on a worker.
/// This checks that the bounded snapshot is from a regular, unaliased local
/// file that still has its reviewed identity. The result has no source path,
/// raw JSON, file handle, or authority to reopen it or write a preference.
pub fn review_file(selected: &Path, current: &Preferences) -> Result<ReviewPlan, ReviewFileError> {
    review_selected(
        selected,
        MAX_EXPORT_BYTES,
        ReviewFileError::Transfer(DecodeError::TooLarge),
        |bytes| {
            legacy_appearance::decode(bytes)
                .map(|decoded| decoded.review(current))
                .map_err(ReviewFileError::Transfer)
        },
    )
}

/// Review a selected Linux Pins transfer with the same exact local file checks
/// as Appearance. The plan retains only validated inert references.
pub fn review_pins_file(selected: &Path) -> Result<legacy_pins::Review, ReviewFileError> {
    review_selected(
        selected,
        legacy_pins::MAX_EXPORT_BYTES,
        ReviewFileError::Pins(legacy_pins::ReviewError::TooLarge),
        |bytes| {
            legacy_pins::review(bytes, legacy_pins::Platform::Linux).map_err(ReviewFileError::Pins)
        },
    )
}

fn review_selected<T>(
    selected: &Path,
    bound: usize,
    oversize: ReviewFileError,
    decode: impl FnOnce(&[u8]) -> Result<T, ReviewFileError>,
) -> Result<T, ReviewFileError> {
    let mut source = SelectedFile::open_bounded(selected, bound, oversize)?;
    let snapshot = source.read_snapshot()?;
    let review = decode(&snapshot);
    source.verify()?;
    review
}

fn validate_path(path: &Path) -> Result<(), ReviewFileError> {
    let Some(raw) = path.to_str().and_then(|raw| raw.strip_prefix('/')) else {
        return Err(ReviewFileError::ChooseLocalJson);
    };
    if raw.len() >= 4096
        || raw.chars().any(char::is_control)
        || raw.split('/').any(|part| {
            matches!(part, "" | "." | "..")
                || part.strip_prefix(".wanderer-").is_some_and(|suffix| {
                    ["batch-receipts", "recovery-", "staging-", "drop-", "undo-"]
                        .iter()
                        .any(|prefix| suffix.starts_with(prefix))
                })
        })
        || ["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| path.starts_with(root))
        || !path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("json"))
    {
        return Err(ReviewFileError::ChooseLocalJson);
    }
    Ok(())
}

#[derive(Eq, PartialEq)]
struct Identity {
    device: u64,
    inode: u64,
    mount: String,
}

impl Identity {
    fn read(file: &File, info: &Metadata) -> Result<Self, ReviewFileError> {
        Ok(Self {
            device: info.dev(),
            inode: info.ino(),
            mount: mount_id(file).map_err(|_| ReviewFileError::Unavailable)?,
        })
    }
}

#[derive(Eq, PartialEq)]
struct FileVersion {
    identity: Identity,
    length: u64,
    mode: u32,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileVersion {
    fn inspect(file: &File) -> Result<Self, ReviewFileError> {
        let info = file.metadata().map_err(|_| ReviewFileError::Unavailable)?;
        if !info.is_file() || info.nlink() != 1 {
            return Err(ReviewFileError::ChooseLocalJson);
        }
        Ok(Self {
            identity: Identity::read(file, &info)?,
            length: info.len(),
            mode: info.mode(),
            modified: (info.mtime(), info.mtime_nsec()),
            changed: (info.ctime(), info.ctime_nsec()),
        })
    }
}

struct CheckedParent<'a> {
    path: &'a Path,
    held: File,
    identity: Identity,
}

impl<'a> CheckedParent<'a> {
    fn open(path: &'a Path) -> Result<Self, ReviewFileError> {
        let held =
            workspace_paths_linux::directory(path).map_err(|_| ReviewFileError::Unavailable)?;
        let observed = workspace_paths_linux::checked_path(&held, path)
            .map_err(|_| ReviewFileError::Unavailable)?;
        if observed.as_os_str() != path.as_os_str() {
            return Err(ReviewFileError::Unavailable);
        }
        // Reuse the app's conventional-local-filesystem allowlist (descriptor
        // fstatfs only). This call never requests or checks write permission.
        workspace_paths_linux::verify_write_directory(&held, path)
            .map_err(|_| ReviewFileError::ChooseLocalJson)?;
        let info = held.metadata().map_err(|_| ReviewFileError::Unavailable)?;
        let identity = Identity::read(&held, &info)?;
        Ok(Self {
            path,
            held,
            identity,
        })
    }

    fn attached_version(&self, leaf: &Path) -> Result<FileVersion, ReviewFileError> {
        // O_PATH safely inspects the ordinary file without opening devices or
        // FIFOs for I/O, even when a name has been replaced.
        let child = open_beneath(&self.held, leaf, libc::O_PATH, 0)
            .map_err(|_| ReviewFileError::Unavailable)?;
        let record = FileVersion::inspect(&child)?;
        if record.identity.mount != self.identity.mount
            || record.identity.device != self.identity.device
        {
            return Err(ReviewFileError::ChooseLocalJson);
        }
        Ok(record)
    }

    fn is_current(&self) -> bool {
        workspace_paths_linux::checked_path(&self.held, self.path)
            .is_ok_and(|path| path.as_os_str() == self.path.as_os_str())
            && Self::open(self.path).is_ok_and(|current| current.identity == self.identity)
    }
}

struct SelectedFile<'a> {
    parent: CheckedParent<'a>,
    leaf: &'a Path,
    held: File,
    version: FileVersion,
}

impl<'a> SelectedFile<'a> {
    #[cfg(test)]
    fn open(selected: &'a Path) -> Result<Self, ReviewFileError> {
        Self::open_bounded(
            selected,
            MAX_EXPORT_BYTES,
            ReviewFileError::Transfer(DecodeError::TooLarge),
        )
    }

    fn open_bounded(
        selected: &'a Path,
        bound: usize,
        oversize: ReviewFileError,
    ) -> Result<Self, ReviewFileError> {
        validate_path(selected)?;
        let parent =
            CheckedParent::open(selected.parent().ok_or(ReviewFileError::ChooseLocalJson)?)?;
        let leaf = Path::new(
            selected
                .file_name()
                .ok_or(ReviewFileError::ChooseLocalJson)?,
        );
        let version = parent.attached_version(leaf)?;
        if version.length > bound as u64 {
            return Err(oversize);
        }
        // Reuse the exact no-link ordinary reader, then compare its read
        // handle with what is actually attached to the original held parent.
        let held = workspace_paths_linux::regular_file(selected)
            .map_err(|_| ReviewFileError::Unavailable)?;
        let source = Self {
            parent,
            leaf,
            held,
            version,
        };
        source.verify()?;
        Ok(source)
    }

    fn verify(&self) -> Result<(), ReviewFileError> {
        if self.parent.is_current()
            && self
                .parent
                .attached_version(self.leaf)
                .is_ok_and(|current| current == self.version)
            && FileVersion::inspect(&self.held).is_ok_and(|current| current == self.version)
        {
            Ok(())
        } else {
            Err(ReviewFileError::Changed)
        }
    }

    fn read_snapshot(&mut self) -> Result<Vec<u8>, ReviewFileError> {
        // The length was checked before opening this read handle. Read exactly
        // that many bytes, not a limit-plus-one probe. A change in length or
        // revision is detected by the final handle and pathname comparison.
        let mut buffer = vec![0; self.version.length as usize];
        if self.held.read_exact(&mut buffer).is_err() {
            self.verify()?;
            return Err(ReviewFileError::Unavailable);
        }
        Ok(buffer)
    }

    #[cfg(test)]
    fn finish_review(
        &self,
        bytes: &[u8],
        current: &Preferences,
    ) -> Result<ReviewPlan, ReviewFileError> {
        let decoded = legacy_appearance::decode(bytes).map_err(ReviewFileError::Transfer);
        self.verify()?;
        Ok(decoded?.review(current))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{appearance::LogoColor, legacy_appearance::FieldChange};
    use std::{
        ffi::CString,
        fs,
        os::unix::{ffi::OsStrExt, fs::symlink},
        path::PathBuf,
    };

    const EXPORT: &[u8] = br#"{"format":"wanderer-transfer","version":1,"source":"1.5.0","platform":"linux","appearance":{"logo":"teal"}}"#;

    fn valid_file() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = fs::canonicalize(dir.path())
            .unwrap()
            .join("Settings [Trip].JSON");
        fs::write(&file, EXPORT).unwrap();
        (dir, file)
    }

    #[test]
    fn shares_checked_selection_but_keeps_pins_type_and_size_separate() {
        let (_dir, file) = valid_file();
        let root = file.parent().unwrap();
        let pin = root.join(r"Inert\Leaf Ω");
        let body = serde_json::to_vec(&serde_json::json!({
            "format": "wanderer-pins-transfer", "version": 1, "source": "1.5.0",
            "platform": "linux", "scope": "native", "pins": [&pin, &pin],
        }))
        .unwrap();
        let mut padded = body.clone();
        padded.resize(legacy_pins::MAX_EXPORT_BYTES, b' ');
        fs::write(&file, &padded).unwrap();
        let reviewed = review_pins_file(&file).unwrap();
        assert_eq!(reviewed.references(), &[pin.to_str().unwrap()]);
        assert_eq!(reviewed.duplicates(), 1);
        assert_eq!(
            review_file(&file, &Preferences::default()),
            Err(ReviewFileError::Transfer(DecodeError::TooLarge)),
        );
        assert!(!pin.exists());
        assert_eq!(fs::read(&file).unwrap(), padded);

        let alias = root.join("alias.json");
        symlink(&file, &alias).unwrap();
        assert!(review_pins_file(&alias).is_err());

        padded.push(b' ');
        fs::write(&file, &padded).unwrap();
        assert_eq!(
            review_pins_file(&file),
            Err(ReviewFileError::Pins(legacy_pins::ReviewError::TooLarge)),
        );
        fs::write(&file, EXPORT).unwrap();
        assert_eq!(
            review_pins_file(&file),
            Err(ReviewFileError::Pins(
                legacy_pins::ReviewError::InvalidDocument
            )),
        );

        fs::write(&file, body).unwrap();
        let review = review_selected(
            &file,
            legacy_pins::MAX_EXPORT_BYTES,
            ReviewFileError::Pins(legacy_pins::ReviewError::TooLarge),
            |snapshot| {
                fs::rename(&file, file.with_extension("old")).unwrap();
                fs::write(&file, snapshot).unwrap();
                legacy_pins::review(snapshot, legacy_pins::Platform::Linux)
                    .map_err(ReviewFileError::Pins)
            },
        );
        assert_eq!(review, Err(ReviewFileError::Changed));
    }

    #[test]
    fn reads_only_a_review_and_leaves_the_source_and_current_preferences_unchanged() {
        let (_dir, file) = valid_file();
        let current = Preferences::default();
        let review = review_file(&file, &current).unwrap();
        assert_eq!(
            review.logo,
            FieldChange::Change {
                before: LogoColor::Blue,
                after: LogoColor::Teal,
            }
        );
        assert_eq!(review.candidate().unwrap().logo, LogoColor::Teal);
        assert_eq!(current.logo, LogoColor::Blue);
        assert_eq!(fs::read(&file).unwrap(), EXPORT);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn exact_maximum_succeeds_and_excess_size_or_later_growth_refuses() {
        let (_dir, file) = valid_file();
        let current = Preferences::default();
        let mut content = EXPORT.to_vec();
        content.resize(MAX_EXPORT_BYTES, b' ');
        fs::write(&file, &content).unwrap();
        assert!(review_file(&file, &current).is_ok());
        let mut checked = SelectedFile::open(&file).unwrap();
        content.push(b' ');
        fs::write(&file, &content).unwrap();
        let snapshot = checked.read_snapshot().unwrap();
        assert_eq!(snapshot.len(), MAX_EXPORT_BYTES);
        assert_eq!(
            checked.finish_review(&snapshot, &current),
            Err(ReviewFileError::Changed)
        );
        assert_eq!(
            review_file(&file, &current),
            Err(ReviewFileError::Transfer(DecodeError::TooLarge))
        );
    }

    #[test]
    fn aliases_symlinks_and_nonregular_items_are_not_opened_for_content() {
        let (_dir, origin) = valid_file();
        let root = origin.parent().unwrap();
        let current = Preferences::default();
        assert_eq!(
            review_file(Path::new("relative.json"), &current),
            Err(ReviewFileError::ChooseLocalJson)
        );
        let dot_alias = PathBuf::from(format!("{}/./Settings [Trip].JSON", root.display()));
        assert_eq!(
            review_file(&dot_alias, &current),
            Err(ReviewFileError::ChooseLocalJson)
        );
        let link = root.join("link.json");
        symlink(&origin, &link).unwrap();
        assert!(review_file(&link, &current).is_err());
        let real_parent = root.join("real");
        fs::create_dir(&real_parent).unwrap();
        fs::write(real_parent.join("transfer.json"), EXPORT).unwrap();
        let linked_parent = root.join("linked");
        symlink(real_parent, &linked_parent).unwrap();
        assert!(review_file(&linked_parent.join("transfer.json"), &current).is_err());
        let hardlink = root.join("hard.json");
        fs::hard_link(&origin, &hardlink).unwrap();
        for alias in [&origin, &hardlink] {
            assert_eq!(
                review_file(alias, &current),
                Err(ReviewFileError::ChooseLocalJson)
            );
        }
        let fifo = root.join("pipe.json");
        let name = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(
            review_file(&fifo, &current),
            Err(ReviewFileError::ChooseLocalJson)
        );
        let folder = root.join("dir.json");
        fs::create_dir(&folder).unwrap();
        assert_eq!(
            review_file(&folder, &current),
            Err(ReviewFileError::ChooseLocalJson)
        );
    }

    #[test]
    fn rejects_ordinary_content_changes_and_same_content_replacement_before_return() {
        let (_dir, file) = valid_file();
        let current = Preferences::default();
        let mut checked = SelectedFile::open(&file).unwrap();
        let snapshot = checked.read_snapshot().unwrap();
        // Ordinary user edit, unchanged byte length.
        let altered = String::from_utf8(EXPORT.to_vec())
            .unwrap()
            .replace("teal", "blue");
        fs::write(&file, altered).unwrap();
        assert_eq!(
            checked.finish_review(&snapshot, &current),
            Err(ReviewFileError::Changed)
        );
        let mut replaced = SelectedFile::open(&file).unwrap();
        let second = replaced.read_snapshot().unwrap();
        fs::rename(&file, file.with_extension("old")).unwrap();
        fs::write(&file, &second).unwrap();
        assert_eq!(
            replaced.finish_review(&second, &current),
            Err(ReviewFileError::Changed)
        );
    }

    #[test]
    fn reviewed_file_cannot_be_rebound_under_a_different_parent() {
        let (_dir, initial) = valid_file();
        let root = initial.parent().unwrap();
        let parent = root.join("Folder");
        fs::create_dir(&parent).unwrap();
        let selected = parent.join("transfer.json");
        fs::write(&selected, EXPORT).unwrap();
        let current = Preferences::default();
        let mut checked = SelectedFile::open(&selected).unwrap();
        let snapshot = checked.read_snapshot().unwrap();
        fs::rename(&parent, root.join("Moved")).unwrap();
        fs::create_dir(&parent).unwrap();
        fs::write(&selected, EXPORT).unwrap();
        assert_eq!(
            checked.finish_review(&snapshot, &current),
            Err(ReviewFileError::Changed)
        );
    }

    #[test]
    fn reserved_app_data_and_invalid_json_return_only_fixed_errors() {
        let (_dir, origin) = valid_file();
        let root = origin.parent().unwrap();
        let current = Preferences::default();
        let reserved = root.join(".wanderer-batch-receipts");
        fs::create_dir(&reserved).unwrap();
        let reserved_file = reserved.join("transfer.json");
        fs::write(&reserved_file, EXPORT).unwrap();
        assert_eq!(
            review_file(&reserved_file, &current),
            Err(ReviewFileError::ChooseLocalJson)
        );
        fs::write(&origin, b"private fixture bytes").unwrap();
        let error = review_file(&origin, &current).unwrap_err().to_string();
        assert_eq!(error, "The Wanderer transfer document is invalid.");
        assert!(!error.contains("Settings"));
        assert!(!error.contains("private fixture"));
    }
}
