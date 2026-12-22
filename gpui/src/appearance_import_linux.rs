//! Linux creation-only appearance import. No startup, picker, or overwrite path.
//!
//! The legacy profile doesn't confer any destination authority. Supported
//! native writers coordinate via the exact existing appearance.lock inode.
//! Lock-ignoring same-UID processes are outside that trust model.

use crate::{
    appearance::Preferences, editor_save_as::open_beneath, legacy_appearance::ReviewPlan,
    operation_linux_io::mount_id, workspace_paths_linux as paths,
};
use std::{
    ffi::CString,
    fmt,
    fs::{File, Metadata, OpenOptions, TryLockError},
    io::{self, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{FileExt, MetadataExt},
    },
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

const SETTINGS: &std::ffi::CStr = c"appearance.json";
const LOCK: &std::ffi::CStr = c"appearance.lock";
const REVIEW_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_PREFERENCES_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportError {
    NoChange,
    DestinationUnavailable,
    ExistingAppearance,
    Changed,
    Busy,
    StageUnavailable,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoChange => "No appearance settings would change.",
            Self::DestinationUnavailable => "The native settings location cannot be safely used.",
            Self::ExistingAppearance => "Appearance settings already exist. Nothing was replaced.",
            Self::Changed => "The appearance review expired or changed. Review it again.",
            Self::Busy => "Appearance settings are being saved in another window.",
            Self::StageUnavailable => "The appearance file could not be safely created.",
        })
    }
}

impl std::error::Error for ImportError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Publication {
    Created,
    /// The kernel created a name, but current binding or durability could not
    /// be confirmed. Do not silently retry, undo, or say nothing was written.
    CreatedNeedsVerification,
}

/// One checked draft; consume it only on a separate explicit confirmation.
pub struct ReviewedInitialImport {
    parent: ProfileParent,
    review: ReviewPlan,
    prepared: Instant,
}

pub(crate) fn prepare(
    destination: &Path,
    review: ReviewPlan,
) -> Result<ReviewedInitialImport, ImportError> {
    prepare_under(Path::new(paths::ROOT), destination, review)
}

fn prepare_under(
    anchor: &Path,
    destination: &Path,
    review: ReviewPlan,
) -> Result<ReviewedInitialImport, ImportError> {
    if review.candidate().is_none() {
        return Err(ImportError::NoChange);
    }
    if review.reviewed_base() != &Preferences::default() {
        return Err(ImportError::Changed);
    }
    if !exact_absolute(destination)
        || destination.file_name().and_then(|name| name.to_str()) != SETTINGS.to_str().ok()
    {
        return Err(ImportError::DestinationUnavailable);
    }
    let directory = destination
        .parent()
        .filter(|parent| {
            parent
                .file_name()
                .is_some_and(|name| name == "wanderer-gpui")
        })
        .ok_or(ImportError::DestinationUnavailable)?;
    let parent = ProfileParent::open(anchor, directory)?;
    parent.require_absent()?;
    Ok(ReviewedInitialImport {
        parent,
        review,
        prepared: Instant::now(),
    })
}

impl ReviewedInitialImport {
    pub fn review(&self) -> &ReviewPlan {
        &self.review
    }

    /// Attempt one creation. An occupied leaf never gets replaced. A common
    /// lock may remain after explicit Apply, even if publication is refused.
    pub fn apply(self) -> Result<Publication, ImportError> {
        if self.prepared.elapsed() > REVIEW_TTL {
            return Err(ImportError::Changed);
        }
        let candidate = self.review.candidate().ok_or(ImportError::NoChange)?;
        let bytes = serde_json::to_vec(candidate).map_err(|_| ImportError::StageUnavailable)?;
        if bytes.len() > MAX_PREFERENCES_BYTES {
            return Err(ImportError::StageUnavailable);
        }

        self.parent.check_current()?;
        self.parent.require_absent()?;
        let lock = CommonLock::acquire(&self.parent)?;
        self.parent.check_current()?;
        lock.check(&self.parent)?;
        self.parent.require_absent()?;
        let stage = self.parent.stage(&bytes)?;
        self.parent.check_current()?;
        lock.check(&self.parent)?;
        self.parent.require_absent()?;

        self.parent.link_stage(&stage, &lock)?;
        Ok(self.parent.verify_publication(&stage, &lock, &bytes))
    }
}

fn exact_absolute(path: &Path) -> bool {
    path.to_str()
        .and_then(|raw| raw.strip_prefix('/'))
        .is_some_and(|raw| {
            raw.is_empty()
                || (raw.len() < 4095
                    && !raw.chars().any(char::is_control)
                    && !raw.split('/').any(|part| matches!(part, "" | "." | "..")))
        })
}

#[derive(Debug, Eq, PartialEq)]
struct Identity {
    dev: u64,
    ino: u64,
    mount: String,
}

impl Identity {
    fn of(file: &File, metadata: &Metadata) -> Result<Self, ImportError> {
        Ok(Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
            mount: mount_id(file).map_err(|_| ImportError::DestinationUnavailable)?,
        })
    }

    fn same_mount(&self, parent: &Self) -> bool {
        self.dev == parent.dev && self.mount == parent.mount
    }
}

struct ProfileParent {
    anchor: PathBuf,
    path: PathBuf,
    file: File,
    identity: Identity,
    uid: u32,
}

fn checked_directory(
    file: &File,
    path: &Path,
    uid: u32,
    owner_required: bool,
) -> Result<Metadata, ImportError> {
    let info = file
        .metadata()
        .map_err(|_| ImportError::DestinationUnavailable)?;
    if !info.is_dir()
        || (info.uid() != uid && (owner_required || info.uid() != 0))
        || info.mode() & 0o022 != 0
        || !paths::checked_path(file, path)
            .is_ok_and(|current| current.as_os_str() == path.as_os_str())
    {
        return Err(ImportError::DestinationUnavailable);
    }
    paths::verify_write_directory(file, path).map_err(|_| ImportError::DestinationUnavailable)?;
    Ok(info)
}

impl ProfileParent {
    fn open(anchor: &Path, path: &Path) -> Result<Self, ImportError> {
        if !exact_absolute(anchor)
            || !exact_absolute(path)
            || path == anchor
            || !path.starts_with(anchor)
        {
            return Err(ImportError::DestinationUnavailable);
        }
        let uid = unsafe { libc::geteuid() };
        let relative = path
            .strip_prefix(anchor)
            .map_err(|_| ImportError::DestinationUnavailable)?;
        let mut cursor = anchor.to_path_buf();
        let mut file = paths::directory(anchor).map_err(|_| ImportError::DestinationUnavailable)?;
        checked_directory(&file, &cursor, uid, false)?;
        for part in relative.components() {
            let Component::Normal(part) = part else {
                return Err(ImportError::DestinationUnavailable);
            };
            cursor.push(part);
            file = open_beneath(
                &file,
                Path::new(part),
                libc::O_RDONLY | libc::O_DIRECTORY,
                0,
            )
            .map_err(|_| ImportError::DestinationUnavailable)?;
            checked_directory(&file, &cursor, uid, cursor == path)?;
        }
        let metadata = checked_directory(&file, path, uid, true)?;
        let identity = Identity::of(&file, &metadata)?;
        Ok(Self {
            anchor: anchor.to_path_buf(),
            path: path.to_path_buf(),
            file,
            identity,
            uid,
        })
    }

    fn check_current(&self) -> Result<(), ImportError> {
        if Self::open(&self.anchor, &self.path)
            .is_ok_and(|other| self.identity == other.identity && self.uid == other.uid)
            && paths::checked_path(&self.file, &self.path)
                .is_ok_and(|bound| bound.as_os_str() == self.path.as_os_str())
        {
            Ok(())
        } else {
            Err(ImportError::Changed)
        }
    }

    fn require_absent(&self) -> Result<(), ImportError> {
        let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
        let code = unsafe {
            libc::fstatat(
                self.file.as_raw_fd(),
                SETTINGS.as_ptr(),
                info.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if code == 0 {
            return Err(ImportError::ExistingAppearance);
        }
        if io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
            Ok(())
        } else {
            Err(ImportError::DestinationUnavailable)
        }
    }

    fn stage(&self, bytes: &[u8]) -> Result<File, ImportError> {
        let fd = unsafe {
            libc::openat(
                self.file.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(ImportError::StageUnavailable);
        }
        let mut stage = unsafe { File::from_raw_fd(fd) };
        if !self.private_stage(&stage, 0) {
            return Err(ImportError::StageUnavailable);
        }
        stage
            .write_all(bytes)
            .and_then(|_| stage.sync_all())
            .map_err(|_| ImportError::StageUnavailable)?;
        Ok(stage)
    }

    fn private_stage(&self, stage: &File, links: u64) -> bool {
        stage.metadata().is_ok_and(|info| {
            info.is_file()
                && info.uid() == self.uid
                && info.nlink() == links
                && info.mode() & 0o7777 == 0o600
                && Identity::of(stage, &info).is_ok_and(|id| id.same_mount(&self.identity))
        })
    }

    fn link_stage(&self, stage: &File, lock: &CommonLock) -> Result<(), ImportError> {
        if !self.private_stage(stage, 0) {
            return Err(ImportError::StageUnavailable);
        }
        let status = unsafe {
            libc::linkat(
                stage.as_raw_fd(),
                c"".as_ptr(),
                self.file.as_raw_fd(),
                SETTINGS.as_ptr(),
                libc::AT_EMPTY_PATH,
            )
        };
        if status == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if !matches!(error.raw_os_error(), Some(libc::ENOENT | libc::EPERM)) {
            return Err(link_error(error));
        }
        // Same already held anonymous inode, not a pathname from the export.
        // This is the same compatible unprivileged publication as ZIP Extract As.
        let fd = descriptor(stage)?;
        self.check_current()?;
        lock.check(self)?;
        self.require_absent()?;
        let status = unsafe {
            libc::linkat(
                libc::AT_FDCWD,
                fd.as_ptr(),
                self.file.as_raw_fd(),
                SETTINGS.as_ptr(),
                libc::AT_SYMLINK_FOLLOW,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(link_error(io::Error::last_os_error()))
        }
    }

    fn verify_publication(&self, stage: &File, lock: &CommonLock, bytes: &[u8]) -> Publication {
        let verified = (|| -> Result<(), ImportError> {
            self.file
                .sync_all()
                .map_err(|_| ImportError::StageUnavailable)?;
            self.check_current()?;
            lock.check(self)?;
            let visible = open_beneath(&self.file, Path::new("appearance.json"), libc::O_PATH, 0)
                .map_err(|_| ImportError::Changed)?;
            if !self.private_stage(stage, 1) || !self.private_stage(&visible, 1) {
                return Err(ImportError::Changed);
            }
            let read_metadata = |file: &File| {
                let metadata = file.metadata().map_err(|_| ImportError::Changed)?;
                if metadata.len() != bytes.len() as u64 {
                    return Err(ImportError::Changed);
                }
                Identity::of(file, &metadata)
            };
            if read_metadata(stage)? != read_metadata(&visible)? {
                return Err(ImportError::Changed);
            }
            let mut observed = vec![0; bytes.len()];
            stage
                .read_exact_at(&mut observed, 0)
                .map_err(|_| ImportError::Changed)?;
            if observed != bytes {
                return Err(ImportError::Changed);
            }
            Ok(())
        })();
        if verified.is_ok() {
            Publication::Created
        } else {
            Publication::CreatedNeedsVerification
        }
    }
}

fn link_error(error: io::Error) -> ImportError {
    if error.raw_os_error() == Some(libc::EEXIST) {
        ImportError::ExistingAppearance
    } else {
        ImportError::StageUnavailable
    }
}

fn descriptor(file: &File) -> Result<CString, ImportError> {
    CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .map_err(|_| ImportError::DestinationUnavailable)
}

struct CommonLock {
    file: File,
    identity: Identity,
}

impl CommonLock {
    fn acquire(parent: &ProfileParent) -> Result<Self, ImportError> {
        let created = unsafe {
            libc::openat(
                parent.file.as_raw_fd(),
                LOCK.as_ptr(),
                libc::O_CREAT
                    | libc::O_EXCL
                    | libc::O_RDWR
                    | libc::O_CLOEXEC
                    | libc::O_NOFOLLOW
                    | libc::O_NONBLOCK,
                0o600,
            )
        };
        let file = if created >= 0 {
            unsafe { File::from_raw_fd(created) }
        } else {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EEXIST) {
                return Err(ImportError::DestinationUnavailable);
            }
            // Bind the exact preexisting common lock without opening a
            // nonregular item for I/O or truncating any existing bytes.
            let binding = Self::attached(parent)?;
            let expected = Self::inspect(&binding, parent)?;
            let procfd = descriptor(&binding)?;
            use std::os::unix::ffi::OsStrExt;
            let reopened = OpenOptions::new()
                .read(true)
                .write(true)
                .open(std::ffi::OsStr::from_bytes(procfd.as_bytes()))
                .map_err(|_| ImportError::DestinationUnavailable)?;
            if Self::inspect(&reopened, parent)? != expected {
                return Err(ImportError::Changed);
            }
            reopened
        };
        let identity = Self::inspect(&file, parent)?;
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => ImportError::Busy,
            TryLockError::Error(_) => ImportError::DestinationUnavailable,
        })?;
        let lock = Self { file, identity };
        lock.check(parent)?;
        Ok(lock)
    }

    fn attached(parent: &ProfileParent) -> Result<File, ImportError> {
        open_beneath(&parent.file, Path::new("appearance.lock"), libc::O_PATH, 0)
            .map_err(|_| ImportError::DestinationUnavailable)
    }

    fn inspect(file: &File, parent: &ProfileParent) -> Result<Identity, ImportError> {
        let info = file
            .metadata()
            .map_err(|_| ImportError::DestinationUnavailable)?;
        if !info.is_file()
            || info.uid() != parent.uid
            || info.nlink() != 1
            || info.mode() & 0o022 != 0
        {
            return Err(ImportError::DestinationUnavailable);
        }
        let identity = Identity::of(file, &info)?;
        if !identity.same_mount(&parent.identity) {
            return Err(ImportError::DestinationUnavailable);
        }
        Ok(identity)
    }

    fn check(&self, parent: &ProfileParent) -> Result<(), ImportError> {
        let bound = Self::attached(parent).map_err(|_| ImportError::Changed)?;
        if Self::inspect(&bound, parent).is_ok_and(|id| id == self.identity)
            && Self::inspect(&self.file, parent).is_ok_and(|id| id == self.identity)
        {
            Ok(())
        } else {
            Err(ImportError::Changed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{appearance::LogoColor, legacy_appearance::decode};
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        sync::{Arc, Barrier},
    };

    fn review(logo: &str, base: &Preferences) -> ReviewPlan {
        let input = format!(
            r#"{{"format":"wanderer-transfer","version":1,"source":"1.5.0","platform":"linux","appearance":{{"logo":"{logo}"}}}}"#
        );
        decode(input.as_bytes()).unwrap().review(base)
    }

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(temp.path()).unwrap();
            let config = root.join("config");
            let dir = config.join("wanderer-gpui");
            fs::create_dir_all(&dir).unwrap();
            for path in [&config, &dir] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            Self {
                _temp: temp,
                root,
                dir,
            }
        }

        fn file(&self) -> PathBuf {
            self.dir.join("appearance.json")
        }

        fn lock(&self) -> PathBuf {
            self.dir.join("appearance.lock")
        }

        fn draft(&self, color: &str) -> Result<ReviewedInitialImport, ImportError> {
            prepare_under(
                &self.root,
                &self.file(),
                review(color, &Preferences::default()),
            )
        }
    }

    #[test]
    fn reviewing_and_canceling_write_nothing_then_apply_creates_only_secure_appearance() {
        let example = Fixture::new();
        let other = example.dir.join("session.json");
        fs::write(&other, b"inert session fixture").unwrap();
        let draft = example.draft("teal").unwrap();
        let approved = draft.review().candidate().unwrap().clone();
        assert_eq!(approved.logo, LogoColor::Teal);
        assert_eq!(fs::read_dir(&example.dir).unwrap().count(), 1);
        drop(draft);
        assert!(!example.file().exists() && !example.lock().exists());
        assert_eq!(
            example.draft("teal").unwrap().apply(),
            Ok(Publication::Created)
        );
        let info = fs::metadata(example.file()).unwrap();
        assert_eq!(info.mode() & 0o7777, 0o600);
        assert_eq!(info.nlink(), 1);
        let info = fs::metadata(example.lock()).unwrap();
        assert_eq!(info.mode() & 0o7777, 0o600);
        let verified: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(verified, approved);
        assert_eq!(fs::read(other).unwrap(), b"inert session fixture");
        assert_eq!(fs::metadata(&example.dir).unwrap().mode() & 0o777, 0o755);
        assert_eq!(fs::read_dir(&example.dir).unwrap().count(), 3);
    }

    #[test]
    fn noops_nondefault_baseline_and_any_existing_target_are_not_imported() {
        let example = Fixture::new();
        assert!(matches!(example.draft("blue"), Err(ImportError::NoChange)));
        let mut previous = Preferences::default();
        previous.reduce_motion = true;
        previous.automatic_folder_sizes = true;
        let mut expired = example.draft("teal").unwrap();
        expired.prepared -= REVIEW_TTL + Duration::from_secs(1);
        assert_eq!(expired.apply(), Err(ImportError::Changed));
        assert!(!example.lock().exists());
        assert!(matches!(
            prepare_under(&example.root, &example.file(), review("teal", &previous)),
            Err(ImportError::Changed)
        ));
        for contents in [
            serde_json::to_vec(&previous).unwrap(),
            b"inert malformed file".to_vec(),
            br#"{"version":99}"#.to_vec(),
        ] {
            fs::write(example.file(), &contents).unwrap();
            assert!(matches!(
                example.draft("teal"),
                Err(ImportError::ExistingAppearance)
            ));
            assert_eq!(fs::read(example.file()).unwrap(), contents);
        }
        assert!(!example.lock().exists());
    }

    #[test]
    fn follows_no_symlink_for_target_lock_or_parent_and_rejects_untrusted_ancestry() {
        let example = Fixture::new();
        let untouched = example.root.join("untouched");
        fs::write(&untouched, b"keep").unwrap();
        symlink(&untouched, example.file()).unwrap();
        assert!(matches!(
            example.draft("teal"),
            Err(ImportError::ExistingAppearance)
        ));
        fs::remove_file(example.file()).unwrap();
        symlink(&untouched, example.lock()).unwrap();
        assert_eq!(
            example.draft("teal").unwrap().apply(),
            Err(ImportError::DestinationUnavailable)
        );
        assert_eq!(fs::read(&untouched).unwrap(), b"keep");
        assert!(!example.file().exists());
        let fake = example.root.join("alias");
        symlink(example.dir.parent().unwrap(), &fake).unwrap();
        assert!(matches!(
            prepare_under(
                &example.root,
                &fake.join("wanderer-gpui/appearance.json"),
                review("teal", &Preferences::default()),
            ),
            Err(ImportError::DestinationUnavailable)
        ));
        assert!(matches!(
            prepare_under(
                &example.root,
                &example.dir.join("different.json"),
                review("teal", &Preferences::default()),
            ),
            Err(ImportError::DestinationUnavailable)
        ));
        fs::set_permissions(
            example.dir.parent().unwrap(),
            fs::Permissions::from_mode(0o775),
        )
        .unwrap();
        assert!(matches!(
            example.draft("teal"),
            Err(ImportError::DestinationUnavailable)
        ));
    }

    #[test]
    fn legacy_common_lock_serializes_with_supported_saves_without_truncation() {
        let example = Fixture::new();
        fs::write(example.lock(), b"valid placeholder").unwrap();
        fs::set_permissions(example.lock(), fs::Permissions::from_mode(0o644)).unwrap();
        let ordinary = OpenOptions::new()
            .read(true)
            .write(true)
            .open(example.lock())
            .unwrap();
        ordinary.try_lock().unwrap();
        let draft = example.draft("teal").unwrap();
        assert_eq!(draft.apply(), Err(ImportError::Busy));
        assert!(!example.file().exists());
        drop(ordinary);
        assert_eq!(
            example.draft("teal").unwrap().apply(),
            Ok(Publication::Created)
        );
        assert_eq!(fs::read(example.lock()).unwrap(), b"valid placeholder");

        // An ordinary Store writer with the old "absent" view cannot replace
        // the newly created file after acquiring the common lock.
        let expected_old = None::<Preferences>;
        let result = crate::profile::save(
            &example.file(),
            || Ok(crate::profile::load::<Preferences>(&example.file(), |_| true)? == expected_old),
            &Preferences::default(),
            |_| true,
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let saved: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(saved.logo, LogoColor::Teal);
    }

    #[test]
    fn a_supported_writer_that_has_checked_absence_wins_while_holding_the_lock() {
        let example = Fixture::new();
        let draft = example.draft("teal").unwrap();
        let file = example.file();
        let checked_absence = Arc::new(Barrier::new(2));
        let writer_waits = checked_absence.clone();
        let allow_write = Arc::new(Barrier::new(2));
        let writer_continue = allow_write.clone();
        let writer = std::thread::spawn(move || {
            let mut next = Preferences::default();
            next.automatic_folder_sizes = true;
            crate::profile::save(
                &file,
                || {
                    let vacant = crate::profile::load::<Preferences>(&file, |_| true)?.is_none();
                    writer_waits.wait();
                    writer_continue.wait();
                    Ok(vacant)
                },
                &next,
                |_| true,
            )
        });
        checked_absence.wait();
        let result = draft.apply();
        allow_write.wait();
        writer.join().unwrap().unwrap();
        assert_eq!(result, Err(ImportError::Busy));
        let written: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(written.logo, LogoColor::Blue);
        assert!(written.automatic_folder_sizes);
    }

    #[test]
    fn stale_directory_and_edited_lock_binding_do_not_retarget() {
        let example = Fixture::new();
        let draft = example.draft("teal").unwrap();
        let displaced = example.root.join("old-profile");
        fs::rename(&example.dir, &displaced).unwrap();
        fs::create_dir(&example.dir).unwrap();
        assert_eq!(draft.apply(), Err(ImportError::Changed));
        assert!(!example.file().exists() && !displaced.join("appearance.json").exists());
        let retry = example.draft("teal").unwrap();
        let lock = CommonLock::acquire(&retry.parent).unwrap();
        fs::rename(example.lock(), example.dir.join("old.lock")).unwrap();
        fs::write(example.lock(), b"separate lock").unwrap();
        assert_eq!(lock.check(&retry.parent), Err(ImportError::Changed));
        assert!(!example.file().exists());
    }

    #[test]
    fn concurrent_creates_preserve_one_accepted_value_and_no_replace_covers_nonparticipants() {
        let example = Fixture::new();
        let first = example.draft("teal").unwrap();
        let second = example.draft("olive").unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let other = barrier.clone();
        let worker = std::thread::spawn(move || {
            other.wait();
            first.apply()
        });
        barrier.wait();
        let second_result = second.apply();
        let outcomes = [worker.join().unwrap(), second_result];
        let both_created = outcomes
            .iter()
            .filter(|result| **result == Ok(Publication::Created))
            .count();
        assert_eq!(both_created, 1);
        assert!(outcomes.iter().any(|result| matches!(
            result,
            Err(ImportError::Busy | ImportError::ExistingAppearance)
        )));
        let result: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(
            result.logo,
            if outcomes[0].is_ok() {
                LogoColor::Teal
            } else {
                LogoColor::Olive
            }
        );

        let competing = Fixture::new();
        let draft = competing.draft("teal").unwrap();
        let common = CommonLock::acquire(&draft.parent).unwrap();
        let pending = draft.parent.stage(b"reviewed bytes").unwrap();
        draft.parent.require_absent().unwrap();
        // A normal file appears at the leaf after its final absence check.
        fs::write(competing.file(), b"competing bytes").unwrap();
        assert_eq!(
            draft.parent.link_stage(&pending, &common),
            Err(ImportError::ExistingAppearance)
        );
        assert_eq!(fs::read(competing.file()).unwrap(), b"competing bytes");
    }

    #[test]
    fn post_publication_uncertainty_is_not_reported_as_a_clean_refusal_or_retry() {
        let example = Fixture::new();
        let draft = example.draft("teal").unwrap();
        let lock = CommonLock::acquire(&draft.parent).unwrap();
        let bytes = serde_json::to_vec(draft.review().candidate().unwrap()).unwrap();
        let stage = draft.parent.stage(&bytes).unwrap();
        draft.parent.link_stage(&stage, &lock).unwrap();
        let renamed = example.dir.join("moved.json");
        fs::rename(example.file(), &renamed).unwrap();
        assert_eq!(
            draft.parent.verify_publication(&stage, &lock, &bytes),
            Publication::CreatedNeedsVerification
        );
        assert!(!example.file().exists());
        assert_eq!(fs::read(renamed).unwrap(), bytes);
    }
}
