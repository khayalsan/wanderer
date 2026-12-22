//! Linux creation-only publication for a closed set of native profile files.
//!
//! All operations bind the fixed profile leaf under a checked current-user
//! directory and its corresponding ordinary writer lock. Lock-ignoring
//! same-UID processes are outside that model; publication still never replaces.

use crate::{
    editor_save_as::open_beneath, operation_linux_io::mount_id, workspace_paths_linux as paths,
};
use std::{
    ffi::{CStr, CString, OsStr},
    fs::{File, Metadata, OpenOptions, TryLockError},
    io::{self, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            ffi::OsStrExt,
            fs::{FileExt, MetadataExt},
        },
    },
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

const REVIEW_TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy)]
pub(crate) enum Target {
    Appearance,
    SidebarPins,
}

impl Target {
    fn settings(self) -> &'static CStr {
        match self {
            Self::Appearance => c"appearance.json",
            Self::SidebarPins => c"sidebar.json",
        }
    }

    fn lock(self) -> &'static CStr {
        match self {
            Self::Appearance => c"appearance.lock",
            Self::SidebarPins => c"sidebar.lock",
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::Appearance => 1024,
            Self::SidebarPins => 512 * 1024,
        }
    }
}

fn as_path(name: &CStr) -> &Path {
    Path::new(OsStr::from_bytes(name.to_bytes()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CreationError {
    DestinationUnavailable,
    Occupied,
    Changed,
    Busy,
    StageUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Publication {
    Created,
    /// The kernel created a name, but current binding or durability could not
    /// be confirmed. Do not silently retry, undo, or say nothing was written.
    CreatedNeedsVerification,
}

pub(crate) struct Binding {
    parent: ProfileParent,
    prepared: Instant,
}

impl Binding {
    pub(crate) fn prepare_under(
        anchor: &Path,
        destination: &Path,
        target: Target,
    ) -> Result<Self, CreationError> {
        if !exact_absolute(destination)
            || destination.file_name() != as_path(target.settings()).file_name()
        {
            return Err(CreationError::DestinationUnavailable);
        }
        let directory = destination
            .parent()
            .filter(|path| path.file_name().is_some_and(|name| name == "wanderer-gpui"))
            .ok_or(CreationError::DestinationUnavailable)?;
        let parent = ProfileParent::open(anchor, directory, target)?;
        parent.require_absent()?;
        Ok(Self {
            parent,
            prepared: Instant::now(),
        })
    }

    pub(crate) fn create(self, bytes: &[u8]) -> Result<Publication, CreationError> {
        self.create_with(bytes, || {}, || {})
    }

    fn create_with(
        self,
        bytes: &[u8],
        before_link: impl FnOnce(),
        after_link: impl FnOnce(),
    ) -> Result<Publication, CreationError> {
        if self.prepared.elapsed() > REVIEW_TTL {
            return Err(CreationError::Changed);
        }
        if bytes.is_empty() || bytes.len() > self.parent.target.max_bytes() {
            return Err(CreationError::StageUnavailable);
        }

        self.parent.check_current()?;
        self.parent.require_absent()?;
        let lock = CommonLock::acquire(&self.parent)?;
        self.parent.check_current()?;
        lock.check(&self.parent)?;
        self.parent.require_absent()?;
        let stage = self.parent.stage(bytes)?;
        self.parent.check_current()?;
        lock.check(&self.parent)?;
        self.parent.require_absent()?;
        before_link();
        self.parent.link_stage(&stage, &lock)?;
        after_link();
        Ok(self.parent.verify_publication(&stage, &lock, bytes))
    }

    #[cfg(test)]
    pub(crate) fn expire_for_test(&mut self) {
        self.prepared -= REVIEW_TTL + Duration::from_secs(1);
    }

    #[cfg(test)]
    pub(crate) fn check_lock_after_test(&self, hook: impl FnOnce()) -> Result<(), CreationError> {
        let lock = CommonLock::acquire(&self.parent)?;
        hook();
        lock.check(&self.parent)
    }

    #[cfg(test)]
    pub(crate) fn create_at_test_boundaries(
        self,
        bytes: &[u8],
        before_link: impl FnOnce(),
        after_link: impl FnOnce(),
    ) -> Result<Publication, CreationError> {
        self.create_with(bytes, before_link, after_link)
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
    fn of(file: &File, metadata: &Metadata) -> Result<Self, CreationError> {
        Ok(Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
            mount: mount_id(file).map_err(|_| CreationError::DestinationUnavailable)?,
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
    target: Target,
}

fn checked_directory(
    file: &File,
    path: &Path,
    uid: u32,
    owner_required: bool,
) -> Result<Metadata, CreationError> {
    let info = file
        .metadata()
        .map_err(|_| CreationError::DestinationUnavailable)?;
    if !info.is_dir()
        || (info.uid() != uid && (owner_required || info.uid() != 0))
        || info.mode() & 0o022 != 0
        || !paths::checked_path(file, path)
            .is_ok_and(|current| current.as_os_str() == path.as_os_str())
    {
        return Err(CreationError::DestinationUnavailable);
    }
    paths::verify_write_directory(file, path).map_err(|_| CreationError::DestinationUnavailable)?;
    Ok(info)
}

impl ProfileParent {
    fn open(anchor: &Path, path: &Path, target: Target) -> Result<Self, CreationError> {
        if !exact_absolute(anchor)
            || !exact_absolute(path)
            || path == anchor
            || !path.starts_with(anchor)
        {
            return Err(CreationError::DestinationUnavailable);
        }
        let uid = unsafe { libc::geteuid() };
        let relative = path
            .strip_prefix(anchor)
            .map_err(|_| CreationError::DestinationUnavailable)?;
        let mut cursor = anchor.to_path_buf();
        let mut file =
            paths::directory(anchor).map_err(|_| CreationError::DestinationUnavailable)?;
        checked_directory(&file, &cursor, uid, false)?;
        for part in relative.components() {
            let Component::Normal(part) = part else {
                return Err(CreationError::DestinationUnavailable);
            };
            cursor.push(part);
            file = open_beneath(
                &file,
                Path::new(part),
                libc::O_RDONLY | libc::O_DIRECTORY,
                0,
            )
            .map_err(|_| CreationError::DestinationUnavailable)?;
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
            target,
        })
    }

    fn check_current(&self) -> Result<(), CreationError> {
        if Self::open(&self.anchor, &self.path, self.target)
            .is_ok_and(|other| self.identity == other.identity && self.uid == other.uid)
            && paths::checked_path(&self.file, &self.path)
                .is_ok_and(|bound| bound.as_os_str() == self.path.as_os_str())
        {
            Ok(())
        } else {
            Err(CreationError::Changed)
        }
    }

    fn require_absent(&self) -> Result<(), CreationError> {
        let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
        let code = unsafe {
            libc::fstatat(
                self.file.as_raw_fd(),
                self.target.settings().as_ptr(),
                info.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if code == 0 {
            return Err(CreationError::Occupied);
        }
        if io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
            Ok(())
        } else {
            Err(CreationError::DestinationUnavailable)
        }
    }

    fn stage(&self, bytes: &[u8]) -> Result<File, CreationError> {
        let fd = unsafe {
            libc::openat(
                self.file.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(CreationError::StageUnavailable);
        }
        let mut stage = unsafe { File::from_raw_fd(fd) };
        if !self.private_stage(&stage, 0) {
            return Err(CreationError::StageUnavailable);
        }
        stage
            .write_all(bytes)
            .and_then(|_| stage.sync_all())
            .map_err(|_| CreationError::StageUnavailable)?;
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

    fn link_stage(&self, stage: &File, lock: &CommonLock) -> Result<(), CreationError> {
        if !self.private_stage(stage, 0) {
            return Err(CreationError::StageUnavailable);
        }
        let status = unsafe {
            libc::linkat(
                stage.as_raw_fd(),
                c"".as_ptr(),
                self.file.as_raw_fd(),
                self.target.settings().as_ptr(),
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
                self.target.settings().as_ptr(),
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
        let verified = (|| -> Result<(), CreationError> {
            self.file
                .sync_all()
                .map_err(|_| CreationError::StageUnavailable)?;
            self.check_current()?;
            lock.check(self)?;
            let visible =
                open_beneath(&self.file, as_path(self.target.settings()), libc::O_PATH, 0)
                    .map_err(|_| CreationError::Changed)?;
            if !self.private_stage(stage, 1) || !self.private_stage(&visible, 1) {
                return Err(CreationError::Changed);
            }
            let read_metadata = |file: &File| {
                let metadata = file.metadata().map_err(|_| CreationError::Changed)?;
                if metadata.len() != bytes.len() as u64 {
                    return Err(CreationError::Changed);
                }
                Identity::of(file, &metadata)
            };
            if read_metadata(stage)? != read_metadata(&visible)? {
                return Err(CreationError::Changed);
            }
            let mut observed = vec![0; bytes.len()];
            stage
                .read_exact_at(&mut observed, 0)
                .map_err(|_| CreationError::Changed)?;
            if observed != bytes {
                return Err(CreationError::Changed);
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

fn link_error(error: io::Error) -> CreationError {
    if error.raw_os_error() == Some(libc::EEXIST) {
        CreationError::Occupied
    } else {
        CreationError::StageUnavailable
    }
}

fn descriptor(file: &File) -> Result<CString, CreationError> {
    CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .map_err(|_| CreationError::DestinationUnavailable)
}

struct CommonLock {
    file: File,
    identity: Identity,
}

impl CommonLock {
    fn acquire(parent: &ProfileParent) -> Result<Self, CreationError> {
        let created = unsafe {
            libc::openat(
                parent.file.as_raw_fd(),
                parent.target.lock().as_ptr(),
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
                return Err(CreationError::DestinationUnavailable);
            }
            // Bind the exact preexisting common lock without opening a
            // nonregular item for I/O or truncating any existing bytes.
            let binding = Self::attached(parent)?;
            let expected = Self::inspect(&binding, parent)?;
            let procfd = descriptor(&binding)?;
            let reopened = OpenOptions::new()
                .read(true)
                .write(true)
                .open(std::ffi::OsStr::from_bytes(procfd.as_bytes()))
                .map_err(|_| CreationError::DestinationUnavailable)?;
            if Self::inspect(&reopened, parent)? != expected {
                return Err(CreationError::Changed);
            }
            reopened
        };
        let identity = Self::inspect(&file, parent)?;
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => CreationError::Busy,
            TryLockError::Error(_) => CreationError::DestinationUnavailable,
        })?;
        let lock = Self { file, identity };
        lock.check(parent)?;
        Ok(lock)
    }

    fn attached(parent: &ProfileParent) -> Result<File, CreationError> {
        open_beneath(&parent.file, as_path(parent.target.lock()), libc::O_PATH, 0)
            .map_err(|_| CreationError::DestinationUnavailable)
    }

    fn inspect(file: &File, parent: &ProfileParent) -> Result<Identity, CreationError> {
        let info = file
            .metadata()
            .map_err(|_| CreationError::DestinationUnavailable)?;
        if !info.is_file()
            || info.uid() != parent.uid
            || info.nlink() != 1
            || info.mode() & 0o022 != 0
        {
            return Err(CreationError::DestinationUnavailable);
        }
        let identity = Identity::of(file, &info)?;
        if !identity.same_mount(&parent.identity) {
            return Err(CreationError::DestinationUnavailable);
        }
        Ok(identity)
    }

    fn check(&self, parent: &ProfileParent) -> Result<(), CreationError> {
        let bound = Self::attached(parent).map_err(|_| CreationError::Changed)?;
        if Self::inspect(&bound, parent).is_ok_and(|id| id == self.identity)
            && Self::inspect(&self.file, parent).is_ok_and(|id| id == self.identity)
        {
            Ok(())
        } else {
            Err(CreationError::Changed)
        }
    }
}
