//! Bounded local preference files, separate from the Tauri profile.
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 512 * 1024;

pub fn directory(home: Option<&Path>) -> Option<PathBuf> {
    fn absolute_var(key: &str) -> Option<PathBuf> {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }
    #[cfg(target_os = "windows")]
    let root = absolute_var("LOCALAPPDATA")
        .or_else(|| home.map(|path| path.join("AppData").join("Local")))?;
    #[cfg(not(target_os = "windows"))]
    let root = absolute_var("XDG_CONFIG_HOME").or_else(|| home.map(|path| path.join(".config")))?;
    Some(root.join("wanderer-gpui"))
}

pub fn load<T: DeserializeOwned>(
    path: &Path,
    valid: impl FnOnce(&T) -> bool,
) -> io::Result<Option<T>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid());
    }
    let mut data = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BYTES {
        return Err(invalid());
    }
    let prefs = serde_json::from_slice(&data)?;
    if !valid(&prefs) {
        return Err(invalid());
    }
    Ok(Some(prefs))
}

pub fn save<T: Serialize>(
    path: &Path,
    unchanged: impl FnOnce() -> io::Result<bool>,
    next: &T,
    valid: impl FnOnce(&T) -> bool,
) -> io::Result<()> {
    save_inner(path, unchanged, next, valid, false)
}

#[cfg(target_os = "linux")]
pub(crate) fn save_bound<T: Serialize>(
    path: &Path,
    unchanged: impl FnOnce() -> io::Result<bool>,
    next: &T,
    valid: impl FnOnce(&T) -> bool,
) -> io::Result<()> {
    save_inner(path, unchanged, next, valid, true)
}

fn save_inner<T: Serialize>(
    path: &Path,
    unchanged: impl FnOnce() -> io::Result<bool>,
    next: &T,
    valid: impl FnOnce(&T) -> bool,
    strict: bool,
) -> io::Result<()> {
    if !valid(next) {
        return Err(invalid());
    }
    let data = serde_json::to_vec(next)?;
    if data.len() as u64 > MAX_BYTES {
        return Err(invalid());
    }
    let dir = path
        .parent()
        .expect("preferences live in a profile directory");
    if !strict {
        fs::create_dir_all(dir)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(target_os = "linux")]
    if strict {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
    }
    let lock = options.open(path.with_extension("lock"))?;
    #[cfg(target_os = "linux")]
    if strict {
        let properties = lock.metadata()?;
        if !checked_owned_regular(&properties) || properties.len() != 0 {
            return Err(invalid());
        }
    }
    lock.try_lock()
        .map_err(|_| io::Error::new(io::ErrorKind::WouldBlock, "Settings are being saved"))?;
    if !unchanged()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Settings changed in another window",
        ));
    }
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    staged.write_all(&data)?;
    staged.as_file().sync_all()?;
    staged.persist(path)?;
    // Directory syncing is best effort: replacement has already happened.
    #[cfg(target_os = "linux")]
    let _ = fs::File::open(dir).and_then(|dir| dir.sync_all());
    drop(lock);
    Ok(())
}

#[cfg(target_os = "linux")]
fn checked_owned_regular(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions.
    let user = unsafe { libc::geteuid() };
    meta.is_file() && meta.uid() == user && meta.nlink() == 1 && meta.mode() & 0o022 == 0
}

#[cfg(target_os = "linux")]
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[cfg(target_os = "linux")]
impl Stamp {
    fn of(meta: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: meta.dev(),
            inode: meta.ino(),
            length: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

/// A live, same-user preferences snapshot. Retaining the descriptor prevents
/// reuse of the exact inode after a normal settings replacement.
#[cfg(target_os = "linux")]
#[derive(Clone)]
pub(crate) struct ReadReceipt {
    held: std::sync::Arc<fs::File>,
    stamp: Stamp,
    data: std::sync::Arc<[u8]>,
}

#[cfg(target_os = "linux")]
impl ReadReceipt {
    pub(crate) fn read(path: &Path) -> io::Result<Option<Self>> {
        use std::os::unix::fs::OpenOptionsExt;
        let held = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(held) => held,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let before = held.metadata()?;
        if !checked_owned_regular(&before) || before.len() > MAX_BYTES {
            return Err(invalid());
        }
        let stamp = Stamp::of(&before);
        let mut data = Vec::new();
        (&held).take(MAX_BYTES + 1).read_to_end(&mut data)?;
        let after = held.metadata()?;
        if !checked_owned_regular(&after)
            || Stamp::of(&after) != stamp
            || data.len() as u64 != stamp.length
        {
            return Err(invalid());
        }
        Ok(Some(Self {
            held: held.into(),
            stamp,
            data: data.into(),
        }))
    }

    pub(crate) fn decode<T: DeserializeOwned>(
        &self,
        valid: impl FnOnce(&T) -> bool,
    ) -> io::Result<T> {
        let value = serde_json::from_slice(&self.data)?;
        if !valid(&value) {
            return Err(invalid());
        }
        Ok(value)
    }

    /// Call under the existing settings writer lock. Detects changed bytes,
    /// in-place edits, and identical content published as a new file.
    pub(crate) fn still_current(&self, path: &Path) -> io::Result<bool> {
        let meta = self.held.metadata()?;
        if !checked_owned_regular(&meta) || Stamp::of(&meta) != self.stamp {
            return Ok(false);
        }
        Ok(Self::read(path)?
            .is_some_and(|current| current.stamp == self.stamp && current.data == self.data))
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid or unsupported preferences",
    )
}
