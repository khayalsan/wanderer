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
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))?;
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

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid or unsupported preferences",
    )
}
