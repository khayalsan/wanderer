//! Linux-only explicit Save As. openat2 resolves and exclusively creates a new
//! private file beneath the Home directory handle in one kernel operation.
use std::{ffi::CString, fs::File, io::Write, os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt}, path::{Component, Path}};

const MAX_BYTES: usize = 64 * 1024;
const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
const RESOLVE_NO_SYMLINKS: u64 = 0x04;
const RESOLVE_BENEATH: u64 = 0x08;

#[repr(C)]
struct OpenHow { flags: u64, mode: u64, resolve: u64 }

pub(crate) fn open_beneath(home: &File, relative: &Path, flags: i32, mode: u64) -> Result<File, String> {
    let path = CString::new(relative.as_os_str().as_bytes()).map_err(|_| "Invalid file path")?;
    let how = OpenHow { flags: (flags | libc::O_CLOEXEC) as u64, mode, resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS };
    let fd = unsafe { libc::syscall(libc::SYS_openat2, home.as_raw_fd(), path.as_ptr(), &how, std::mem::size_of::<OpenHow>()) };
    if fd < 0 {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ENOSYS | libc::EINVAL) => Err("Safe file access requires Linux openat2 support".into()),
            Some(libc::EEXIST) => Err("A file with that name already exists".into()),
            Some(libc::ELOOP | libc::EXDEV) => Err("Links and paths outside Home are unavailable".into()),
            _ => Err("File path is unavailable or access is denied".into()),
        };
    }
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

pub(crate) fn open_home(home: &Path) -> Result<File, String> {
    let root = CString::new(home.as_os_str().as_bytes()).map_err(|_| "Home is unavailable")?;
    let fd = unsafe { libc::open(root.as_ptr(), libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 { return Err("Home is unavailable".into()); }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn new_name(name: &str, png: bool) -> Result<(), String> {
    let suffix_matches = if png { name.to_ascii_lowercase().ends_with(".png") } else { name.ends_with(".txt") };
    if name.is_empty() || name.len() > 200 || !suffix_matches || name.starts_with('.')
        || name.ends_with(' ') || name.chars().any(char::is_control)
        || name.chars().any(|c| "\\/:*?\"<>|".contains(c))
        || !matches!(Path::new(name).components().next(), Some(Component::Normal(_)))
        || Path::new(name).components().count() != 1
    { return Err(if png { "Choose a single .png file name" } else { "Choose a single .txt file name" }.into()); }
    Ok(())
}

pub fn save_as(home: &Path, source: &Path, target_name: &str, text: &str) -> Result<String, String> {
    if text.len() > MAX_BYTES { return Err("Text exceeds the 64 KB Save As limit".into()); }
    new_name(target_name, false)?;
    save_copy(home, source, target_name, text.as_bytes())
}

pub(crate) fn save_image_copy(home: &Path, source: &Path, target_name: &str, png: &[u8]) -> Result<String, String> {
    new_name(target_name, true)?;
    save_copy(home, source, target_name, png)
}

fn save_copy(home: &Path, source: &Path, target_name: &str, bytes: &[u8]) -> Result<String, String> {
    if home == Path::new("/") {
        let _source = crate::workspace_paths_linux::regular_file(source)?;
        let parent = source.parent().ok_or("Source folder is unavailable")?;
        let directory = crate::workspace_paths_linux::directory(parent)?;
        crate::workspace_paths_linux::checked_path(&directory, parent)?;
        crate::workspace_paths_linux::verify_write_directory(&directory, parent)?;
        let name = CString::new(target_name).map_err(|_| "Invalid file name")?;
        let fd = unsafe { libc::openat(directory.as_raw_fd(), name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
        if fd < 0 {
            return Err(if std::io::Error::last_os_error().kind() == std::io::ErrorKind::AlreadyExists {
                "A file with that name already exists".into()
            } else { "The new file could not be created".into() });
        }
        let mut created = unsafe { File::from_raw_fd(fd) };
        let target = parent.join(target_name);
        if created.write_all(bytes).and_then(|_| created.sync_all()).is_err() {
            return Err(format!("Write incomplete; a partial file may remain at {}", target.display()));
        }
        return Ok(target.to_string_lossy().into_owned());
    }
    let relative = source.strip_prefix(home).map_err(|_| "Source must be inside Home")?;
    let parts: Vec<_> = relative.components().collect();
    if parts.is_empty() || parts.iter().any(|part| !matches!(part, Component::Normal(_))) { return Err("Invalid source path".into()); }
    let home_handle = open_home(home)?;
    // Validate that the editor's original still identifies a regular file.
    let source_file = open_beneath(&home_handle, relative, libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK, 0)?;
    if !source_file.metadata().map_err(|_| "Source is unavailable")?.is_file() { return Err("Choose a regular file".into()); }
    let parent = relative.parent().ok_or("Source folder is unavailable")?;
    let target_relative = parent.join(target_name);
    let target = source.parent().ok_or("Source folder is unavailable")?.join(target_name);
    // This syscall is the no-follow, beneath-Home and no-overwrite authority.
    let mut created = open_beneath(&home_handle, &target_relative, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW, 0o600)?;
    if created.write_all(bytes).and_then(|_| created.sync_all()).is_err() {
        return Err(format!("Write incomplete; a partial file may remain at {}", target.display()));
    }
    Ok(target.to_string_lossy().into_owned())
}
