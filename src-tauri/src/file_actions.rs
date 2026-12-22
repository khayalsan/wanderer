//! Narrow, non-overwriting file moves. This module is intentionally limited to
//! regular files; UI commands and recoverable Trash are separate follow-ups.

use std::{fs, path::{Component, Path, PathBuf}};
#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::{io::Write, sync::atomic::{AtomicU64, Ordering}};

#[cfg(target_os = "linux")]
static TRASH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

// A volume GUID supplied by the native workspace must stay a GUID when
// canonicalized; Rust's default Windows canonicalize reports a DOS path.
#[cfg(target_os = "windows")]
fn action_canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    use std::{ffi::OsString, fs::OpenOptions, os::windows::{ffi::OsStringExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFinalPathNameByHandleW,
    };
    if !is_bound_volume(path) { return fs::canonicalize(path); }
    let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::other("Links and reparse points are not allowed"));
    }
    let mut wide = vec![0u16; 32_768];
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), wide.as_mut_ptr(), wide.len() as u32, 1) } as usize;
    if len == 0 { return Err(std::io::Error::last_os_error()); }
    if len >= wide.len() { return Err(std::io::Error::other("Windows path is too long")); }
    let actual = PathBuf::from(OsString::from_wide(&wide[..len]));
    if !actual.as_os_str().eq_ignore_ascii_case(path.as_os_str()) {
        return Err(std::io::Error::other("The volume-bound path changed"));
    }
    // Keep the requested spelling of the verified GUID so strip_prefix is stable.
    Ok(path.to_path_buf())
}

#[cfg(target_os = "windows")]
fn is_bound_volume(path: &Path) -> bool {
    path.to_str().is_some_and(|value| value.starts_with(r"\\?\Volume{"))
}

#[cfg(not(target_os = "windows"))]
use std::fs::canonicalize as action_canonicalize;

#[cfg(target_os = "linux")]
fn regular_file_in_home(home: &Path, requested: &Path) -> Result<PathBuf, String> {
    reject_links_in_path(home, requested)?;
    let metadata = fs::symlink_metadata(requested).map_err(|_| "Source file is unavailable")?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("Choose a regular file, not a link".into());
    }
    let resolved = action_canonicalize(requested).map_err(|_| "Source file is unavailable")?;
    if !resolved.starts_with(home) || (home == Path::new("/") && resolved != requested) {
        return Err("The source path changed or is outside the allowed folder".into());
    }
    Ok(resolved)
}

fn destination(home: &Path, directory: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().any(|c| c.is_control())
        || Path::new(name).components().count() != 1
        || !matches!(Path::new(name).components().next(), Some(Component::Normal(_)))
    {
        return Err("Choose a single file name".into());
    }
    reject_links_in_path(home, directory)?;
    let folder = action_canonicalize(directory).map_err(|_| "Destination folder is unavailable")?;
    if !folder.starts_with(home) || !folder.is_dir() {
        return Err("Destination must be a folder inside your home folder".into());
    }
    #[cfg(target_os = "linux")]
    if home == Path::new("/") && folder != directory {
        return Err("The destination path changed".into());
    }
    Ok(folder.join(name))
}

/// Create one direct child folder inside Home. The operating system decides
/// name collisions atomically; existing files and folders are never replaced.
pub fn create_folder_no_replace(home: &Path, directory: &Path, name: &str) -> Result<PathBuf, String> {
    let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    #[cfg(target_os = "windows")]
    // Hold and inspect the raw parent chain before canonicalization can hide
    // a junction that points back inside Home.
    let _raw_parent = windows_move::guard_directory(&home, directory)?;
    let target = destination(&home, directory, name)?;
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::CString, os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt}};
        let relative = target.parent().unwrap().strip_prefix(&home)
            .map_err(|_| "Destination must be inside your home folder")?;
        let home_name = CString::new(home.as_os_str().as_bytes()).map_err(|_| "Invalid home path")?;
        let root_fd = unsafe { libc::open(home_name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW) };
        if root_fd < 0 { return Err("Home folder is unavailable".into()); }
        let mut parent = unsafe { fs::File::from_raw_fd(root_fd) };
        for part in relative.components() {
            let Component::Normal(part) = part else { return Err("Choose a folder inside your home folder".into()) };
            let name = CString::new(part.as_bytes()).map_err(|_| "Invalid folder path")?;
            let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW) };
            if fd < 0 { return Err("Destination folder is unavailable or is a link".into()); }
            parent = unsafe { fs::File::from_raw_fd(fd) };
        }
        if home == Path::new("/") {
            let expected = target.parent().ok_or("Destination folder is unavailable")?;
            crate::workspace_paths_linux::checked_path(&parent, expected)?;
            crate::workspace_paths_linux::verify_write_directory(&parent, expected)?;
        }
        let name = CString::new(name.as_bytes()).map_err(|_| "Invalid folder name")?;
        mkdir_at(&parent, &name)?;
    }
    #[cfg(target_os = "windows")]
    {
        windows_move::safe_name(std::ffi::OsStr::new(name))?;
        let _held_ancestors = windows_move::guard_directory(&home, target.parent().unwrap())?;
        fs::create_dir(&target).map_err(create_folder_error)?;
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { let _ = target; return Err("New Folder is unavailable on this platform".into()); }
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    Ok(target)
}

/// Caller must supply a single checked relative name and the held directory
/// that authorizes creation. mkdirat never opens or replaces an existing entry.
#[cfg(target_os = "linux")]
pub(crate) fn create_directory_at(parent: &fs::File, name: &std::ffi::CStr) -> Result<(), String> {
    let leaf = name.to_bytes();
    if leaf.is_empty() || matches!(leaf, b"." | b"..") || leaf.contains(&b'/') {
        return Err("Choose a single folder name".into());
    }
    mkdir_at(parent, name)
}

#[cfg(target_os = "linux")]
fn mkdir_at(parent: &fs::File, name: &std::ffi::CStr) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let result = unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o777) };
    if result == 0 { Ok(()) } else { Err(create_folder_error(std::io::Error::last_os_error())) }
}

fn create_folder_error(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::AlreadyExists => "A file or folder with that name already exists".into(),
        std::io::ErrorKind::PermissionDenied => "Permission denied for this folder".into(),
        _ => "The folder could not be created; no existing item was changed".into(),
    }
}

fn reject_links_in_path(home: &Path, requested: &Path) -> Result<(), String> {
    let relative = requested.strip_prefix(home)
        .map_err(|_| "Path must be inside your home folder")?;
    let mut path = home.to_path_buf();
    for part in relative.components() {
        let Component::Normal(name) = part else { return Err("Choose a path inside your home folder".into()) };
        path.push(name);
        if fs::symlink_metadata(&path).map_err(|_| "Path is unavailable")?.file_type().is_symlink() {
            return Err("Symbolic links cannot be used for file actions".into());
        }
    }
    Ok(())
}

/// Copy a regular file to a new entry. A failed write leaves the exclusively
/// created partial destination in place and reports its path; cleanup must
/// never unlink a path another process could have replaced.
#[cfg(target_os = "linux")]
pub fn copy_file_no_replace(home: &Path, source: &Path, directory: &Path, name: &str) -> Result<PathBuf, String> {
    use std::{ffi::CString, os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt}};
    fn dir_fd(home: &Path, requested: &Path) -> Result<fs::File, String> {
        if home == Path::new("/") {
            let handle = crate::workspace_paths_linux::directory(requested)?;
            crate::workspace_paths_linux::checked_path(&handle, requested)?;
            crate::workspace_paths_linux::verify_write_directory(&handle, requested)?;
            return Ok(handle);
        }
        let relative = requested.strip_prefix(home).map_err(|_| "Folder must be inside Home")?;
        let name = CString::new(home.as_os_str().as_bytes()).map_err(|_| "Invalid Home path")?;
        let fd = unsafe { libc::open(name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
        if fd < 0 { return Err("Home folder is unavailable".into()); }
        let mut current = unsafe { fs::File::from_raw_fd(fd) };
        for part in relative.components() {
            let Component::Normal(part) = part else { return Err("Folder must be inside Home".into()) };
            let name = CString::new(part.as_bytes()).map_err(|_| "Invalid folder path")?;
            let fd = unsafe { libc::openat(current.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
            if fd < 0 { return Err("Folder is unavailable or is a link".into()); }
            current = unsafe { fs::File::from_raw_fd(fd) };
        }
        Ok(current)
    }
    let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    let source = regular_file_in_home(&home, source)?;
    let target = destination(&home, directory, name)?;
    let source_parent = dir_fd(&home, source.parent().ok_or("Source folder is unavailable")?)?;
    let source_name = CString::new(source.file_name().ok_or("Source name is unavailable")?.as_bytes()).map_err(|_| "Invalid source name")?;
    let source_fd = unsafe { libc::openat(source_parent.as_raw_fd(), source_name.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if source_fd < 0 { return Err("Source file is unavailable or is a link".into()); }
    let mut input = unsafe { fs::File::from_raw_fd(source_fd) };
    let before = input.metadata().map_err(|_| "Source file is unavailable")?;
    if !before.is_file() || before.len() > 1024 * 1024 * 1024 { return Err("Choose a regular file smaller than 1 GB".into()); }
    let target_parent = dir_fd(&home, target.parent().ok_or("Destination folder is unavailable")?)?;
    let target_name = CString::new(name.as_bytes()).map_err(|_| "Invalid destination name")?;
    let target_fd = unsafe { libc::openat(target_parent.as_raw_fd(), target_name.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o666) };
    if target_fd < 0 {
        let error = std::io::Error::last_os_error();
        return Err(if error.kind() == std::io::ErrorKind::AlreadyExists { "A file or folder with that name already exists".into() } else { "The destination could not be created".into() });
    }
    let mut output = unsafe { fs::File::from_raw_fd(target_fd) };
    let work = (|| -> std::io::Result<()> {
        let copied = std::io::copy(&mut (&mut input).take(1024 * 1024 * 1024 + 1), &mut output)?;
        if copied != before.len() || copied > 1024 * 1024 * 1024 || input.metadata()?.modified()? != before.modified()? {
            return Err(std::io::Error::other("Source changed while copying"));
        }
        output.flush()?;
        output.sync_all()?;
        Ok(())
    })();
    if work.is_err() { return Err(format!("Copy failed. A partial file may remain at {}", target.display())); }
    Ok(target)
}

#[cfg(target_os = "windows")]
pub fn copy_file_no_replace(home: &Path, source: &Path, directory: &Path, name: &str) -> Result<PathBuf, String> {
    let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    // Guard the raw path first: canonicalization alone would hide a junction.
    let _raw_destination = windows_move::guard_directory(&home, directory)?;
    let target = destination(&home, directory, name)?;
    windows_move::copy_no_replace(&home, source, &target)?;
    Ok(target)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn copy_file_no_replace(_home: &Path, _source: &Path, _directory: &Path, _name: &str) -> Result<PathBuf, String> {
    Err("Safe copying is unavailable on this platform".into())
}

/// Rename or move one regular file, never replacing an existing directory entry.
/// Cross-volume moves and unsupported OS/filesystem combinations fail closed.
pub fn move_file_no_replace(
    home: &Path,
    source: &Path,
    target_directory: &Path,
    new_name: &str,
) -> Result<PathBuf, String> {
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (home, source, target_directory, new_name);
        return Err("Safe file actions are unavailable on this platform".into());
    }
    #[cfg(target_os = "windows")]
    {
        let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
        // Inspect the user-supplied directory before canonicalization could
        // hide a junction that happens to point back inside Home.
        let _raw_destination = windows_move::guard_directory(&home, target_directory)?;
        let target = destination(&home, target_directory, new_name)?;
        windows_move::move_no_replace(&home, source, &target)?;
        Ok(target)
    }
    #[cfg(target_os = "linux")]
    {
    let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    let source = regular_file_in_home(&home, source)?;
    let target = destination(&home, target_directory, new_name)?;
    if source == target {
        return Err("Choose a different name or destination".into());
    }
    // Also reject an existing hard link to the source. Linux rename can treat
    // two names for one inode as a no-op; the atomic flag still decides races.
    if fs::symlink_metadata(&target).is_ok() {
        return Err("A file with that name already exists".into());
    }

    let reviewed = fs::symlink_metadata(&source).map_err(|_| "Source file is unavailable")?;
    if !reviewed.is_file() { return Err("Choose a regular file, not a link".into()); }
    atomic_move_no_replace(&home, &source, &target, Some(&reviewed))?;
    Ok(target)
    }
}

#[cfg(target_os = "windows")]
mod windows_move {
    use super::*;
    use std::{
        fs::OpenOptions, io::{self, Read, Write}, mem::{offset_of, size_of},
        os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle, ffi::OsStrExt},
        sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_LOCK_VIOLATION, ERROR_NOT_SAME_DEVICE, ERROR_SHARING_VIOLATION},
        Storage::FileSystem::{
            SetFileInformationByHandle, FileDispositionInfo, FileRenameInfo, FILE_DISPOSITION_INFO,
            FILE_GENERIC_WRITE, FILE_RENAME_INFO, FILE_RENAME_INFO_0,
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
            FILE_TRAVERSE,
            DELETE,
        },
    };

    const FILE_RENAME_INFORMATION: u32 = 10;
    #[repr(C)]
    struct RenameIoStatus { status_or_pointer: isize, information: usize }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSetInformationFile(file: windows_sys::Win32::Foundation::HANDLE,
            io: *mut RenameIoStatus, information: *mut core::ffi::c_void,
            length: u32, class: u32) -> i32;
        fn RtlNtStatusToDosError(status: i32) -> u32;
    }

    // Keeping every ancestor open without FILE_SHARE_DELETE prevents a checked
    // directory from being renamed out of Home before the handle-based move.
    fn open_component(path: &Path, directory: bool) -> Result<fs::File, String> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | (if directory { FILE_TRAVERSE } else { DELETE }))
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | (if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 }))
            .open(path).map_err(|_| "File or folder is unavailable or access is denied")?;
        let attrs = file.metadata().map_err(|_| "File or folder is unavailable")?.file_attributes();
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("Links and reparse points cannot be used for file actions".into());
        }
        if (attrs & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
            return Err("Choose a regular file and a destination folder".into());
        }
        Ok(file)
    }

    fn guarded_path(home: &Path, path: &Path, directory: bool) -> Result<Vec<fs::File>, String> {
        let relative = path.strip_prefix(home).map_err(|_| "Path must be inside your home folder")?;
        let mut handles = vec![open_component(home, true)?];
        let mut current = home.to_path_buf();
        let parts: Vec<_> = relative.components().collect();
        for (index, part) in parts.iter().enumerate() {
            let Component::Normal(name) = part else { return Err("Choose a path inside your home folder".into()) };
            current.push(name);
            handles.push(open_component(&current, directory || index + 1 < parts.len())?);
        }
        if !directory && parts.is_empty() { return Err("Choose a regular file".into()); }
        Ok(handles)
    }

    pub(super) fn guard_directory(home: &Path, path: &Path) -> Result<Vec<fs::File>, String> {
        guarded_path(home, path, true)
    }

    pub(super) fn safe_name(name: &std::ffi::OsStr) -> Result<Vec<u16>, String> {
        let name = name.to_str().ok_or("Invalid file name")?;
        let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
        if name.is_empty() || name.ends_with('.') || name.ends_with(' ')
            || name.chars().any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9")
        { return Err("Choose a Windows file name without reserved characters".into()); }
        let wide: Vec<u16> = std::ffi::OsStr::new(name).encode_wide().collect();
        if wide.len() > 255 { return Err("File name is too long".into()); }
        Ok(wide)
    }

    // Stage under a harmless, exclusive name in the checked destination
    // directory. A failure must not expose an incomplete or unchecked copy
    // under the name the user asked to create.
    static COPY_NONCE: AtomicU64 = AtomicU64::new(0);
    const COPY_LIMIT: u64 = 1024 * 1024 * 1024;

    fn copy_stage(parent: &Path) -> Result<(fs::File, PathBuf), String> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)
            .map_err(|_| "Could not prepare the copy")?.as_nanos();
        for _ in 0..16 {
            let nonce = COPY_NONCE.fetch_add(1, Ordering::Relaxed);
            let name = format!(".wanderer-copy-{:x}-{stamp:x}-{nonce:x}.tmp", std::process::id());
            let path = parent.join(name);
            match OpenOptions::new().write(true).access_mode(FILE_GENERIC_WRITE | DELETE)
                .create_new(true).share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&path)
            {
                Ok(file) => return Ok((file, path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied =>
                    return Err("Destination is locked or access is denied".into()),
                Err(error) => return Err(format!("Could not prepare the copy: {error}")),
            }
        }
        Err("Could not reserve a staging file for the copy".into())
    }

    fn abandon_copy(stage: &fs::File, path: &Path, reason: String) -> String {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        let removed = unsafe { SetFileInformationByHandle(stage.as_raw_handle(), FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) };
        if removed == 0 {
            format!("{reason} An incomplete temporary file may remain at {}", path.display())
        } else {
            reason
        }
    }

    fn publish_copy(stage: &fs::File, leaf: &[u16]) -> Result<(), String> {
        // The exact stage handle pins the containing directory. Like
        // same-directory Move, ask NT to resolve the leaf in that directory.
        let bytes = size_of::<FILE_RENAME_INFO>() + (leaf.len() + 1) * size_of::<u16>();
        let mut storage = vec![0u64; bytes.div_ceil(size_of::<u64>())];
        let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        let mut status = RenameIoStatus { status_or_pointer: 0, information: 0 };
        let renamed = unsafe {
            std::ptr::write(info, FILE_RENAME_INFO {
                Anonymous: FILE_RENAME_INFO_0 { ReplaceIfExists: false },
                RootDirectory: std::ptr::null_mut(),
                FileNameLength: (leaf.len() * size_of::<u16>()) as u32,
                FileName: [0],
            });
            std::ptr::copy_nonoverlapping(leaf.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), leaf.len());
            NtSetInformationFile(stage.as_raw_handle(), &mut status, info.cast(), bytes as u32, FILE_RENAME_INFORMATION)
        };
        if renamed < 0 {
            let code = unsafe { RtlNtStatusToDosError(renamed) };
            if matches!(code, ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) {
                return Err("A file or folder with that name already exists".into());
            }
            return Err(format!("Could not publish the copy. No existing file was replaced. ({})", io::Error::from_raw_os_error(code as i32)));
        }
        Ok(())
    }

    pub(super) fn copy_no_replace(home: &Path, source: &Path, target: &Path) -> Result<(), String> {
        safe_name(source.file_name().ok_or("Source name is unavailable")?)?;
        let leaf = safe_name(target.file_name().ok_or("Destination name is unavailable")?)?;
        let source_parent = source.parent().ok_or("Source folder is unavailable")?;
        let target_parent = target.parent().ok_or("Destination folder is unavailable")?;
        // Keep both checked directory chains stable through publication.
        let _source_dirs = guarded_path(home, source_parent, true)?;
        let _target_dirs = guarded_path(home, target_parent, true)?;
        let mut input = OpenOptions::new().read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(source).map_err(|_| "Source file is unavailable, locked, or access is denied")?;
        let before = input.metadata().map_err(|_| "Source file is unavailable")?;
        if before.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !before.is_file() {
            return Err("Choose a regular file, not a link or reparse point".into());
        }
        if before.len() > COPY_LIMIT { return Err("Choose a regular file smaller than 1 GB".into()); }
        crate::windows_streams::check_plain_file_transfer(&input, "copy")?;
        // Helpful early rejection only. Publication still decides collisions.
        if fs::symlink_metadata(target).is_ok() {
            return Err("A file or folder with that name already exists".into());
        }

        let (mut stage, stage_path) = copy_stage(target_parent)?;
        let result = (|| -> Result<(), String> {
            let copied = io::copy(&mut (&mut input).take(COPY_LIMIT + 1), &mut stage)
                .map_err(|error| format!("Could not write the copy: {error}"))?;
            stage.flush().and_then(|_| stage.sync_all())
                .map_err(|error| format!("Could not finish writing the copy: {error}"))?;
            let after = input.metadata().map_err(|_| "Could not verify the original file")?;
            if copied != before.len() || copied > COPY_LIMIT || after.len() != before.len()
                || after.last_write_time() != before.last_write_time()
            {
                return Err("The source changed while copying. The copy was not published.".into());
            }
            // Sharing on the unnamed stream does not lock independent NTFS
            // streams. Recheck the held source immediately before publication.
            crate::windows_streams::check_plain_file_transfer(&input, "copy")?;
            publish_copy(&stage, &leaf)
        })();
        result.map_err(|reason| abandon_copy(&stage, &stage_path, reason))
    }

    pub(super) fn move_no_replace(home: &Path, source: &Path, target: &Path) -> Result<(), String> {
        let source_name = source.file_name().ok_or("Source name is unavailable")?;
        let target_name = target.file_name().ok_or("Destination name is unavailable")?;
        safe_name(source_name)?;
        let target_leaf = safe_name(target_name)?;
        let source_parent = source.parent().ok_or("Source folder is unavailable")?;
        let target_parent = target.parent().ok_or("Destination folder is unavailable")?;
        let source_dirs = guarded_path(home, source_parent, true)?;
        let target_dirs = guarded_path(home, target_parent, true)?;
        let source_file = open_component(source, false)?;
        let same_parent = source_parent == target_parent;
        // Native same-directory rename needs only a leaf and a null root:
        // the held source handle already identifies the parent. Keep the
        // directory-handle form for moves to a different checked directory.
        let (root_directory, target_wide) = if same_parent {
            (std::ptr::null_mut(), target_leaf)
        } else if is_bound_volume(target) {
            (target_dirs.last().ok_or("Destination folder is unavailable")?.as_raw_handle(), target_leaf)
        } else {
            let absolute = target.to_str().ok_or("Destination path is unavailable")?;
            let dos_path = absolute.strip_prefix(r"\\?\").unwrap_or(absolute);
            let bytes = dos_path.as_bytes();
            if bytes.len() < 3 || bytes[1] != b':' || bytes[2] != b'\\' {
                return Err("Safe moves require a local Windows volume".into());
            }
            (std::ptr::null_mut(), std::ffi::OsStr::new(dos_path).encode_wide().collect())
        };

        // A pre-existing target is rejected even when it is a hard link to the
        // source. This check is only a helpful early rejection: the Windows
        // rename call below is the authority for racing target creation.
        let case_only = same_parent
            && source_name != target_name
            && source_name.to_string_lossy().eq_ignore_ascii_case(&target_name.to_string_lossy());
        if !case_only && fs::symlink_metadata(target).is_ok() {
            return Err("A file with that name already exists".into());
        }
        if source == target { return Err("Choose a different name or destination".into()); }

        let header_bytes = offset_of!(FILE_RENAME_INFO, FileName);
        let bytes = header_bytes + (target_wide.len() + 1) * size_of::<u16>();
        let mut storage = vec![0u64; bytes.div_ceil(size_of::<u64>())];
        let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        unsafe {
            std::ptr::write(info, FILE_RENAME_INFO {
                Anonymous: FILE_RENAME_INFO_0 { ReplaceIfExists: false },
                RootDirectory: root_directory,
                FileNameLength: (target_wide.len() * size_of::<u16>()) as u32,
                FileName: [0],
            });
            std::ptr::copy_nonoverlapping(target_wide.as_ptr(),
                std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), target_wide.len());
            let (error, native_status) = if same_parent {
                // Use the native class because the Win32 wrapper may resolve
                // a bare name relative to the process, not to the source.
                // open_component used a synchronous handle (no OVERLAPPED).
                let mut io = RenameIoStatus { status_or_pointer: 0, information: 0 };
                let status = NtSetInformationFile(source_file.as_raw_handle(), &mut io, info.cast(),
                    bytes as u32, FILE_RENAME_INFORMATION);
                if status < 0 {
                    (Some(std::io::Error::from_raw_os_error(RtlNtStatusToDosError(status) as i32)), Some(status as u32))
                } else {
                    (None, None)
                }
            } else if SetFileInformationByHandle(source_file.as_raw_handle(), FileRenameInfo,
                info.cast(), bytes as u32) == 0 {
                (Some(std::io::Error::last_os_error()), None)
            } else {
                (None, None)
            };
            if let Some(error) = error {
                #[cfg(test)] eprintln!("Windows no-replace rename failed: {error}");
                return match error.raw_os_error().map(|v| v as u32) {
                    Some(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) => Err("A file with that name already exists".into()),
                    Some(ERROR_NOT_SAME_DEVICE) => Err("Moving between volumes is not supported".into()),
                    Some(ERROR_ACCESS_DENIED) => Err(format!("Windows denied the rename or move. The original remains in place. ({error})")),
                    Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => Err(format!("A file or folder handle blocked the rename or move. The original remains in place. ({error})")),
                    _ => {
                        let detail = native_status.map_or_else(|| error.to_string(),
                            |status| format!("{error}; NTSTATUS 0x{status:08X}"));
                        Err(format!("The file could not be renamed or moved. The original remains in place. ({detail})"))
                    },
                };
            }
        }
        let _ = (source_dirs, target_dirs);
        Ok(())
    }
}

/// Move one regular file or folder into the FreeDesktop system Trash. The `.trashinfo`
/// record is written first, then the source is atomically renamed into
/// `Trash/files`. If any preparation or rename fails, the source remains.
#[cfg(target_os = "linux")]
pub fn trash_file(home: &Path, source: &Path) -> Result<(), String> {
    let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    let data_home = match std::env::var_os("XDG_DATA_HOME") {
        Some(path) if Path::new(&path).is_absolute() => PathBuf::from(path),
        Some(_) => return Err("System Trash location is unavailable".into()),
        None => home.join(".local/share"),
    };
    if !data_home.starts_with(&home) {
        return Err("System Trash must be in Home".into());
    }
    if source.starts_with(&home) { return trash_file_in(&home, source, &data_home); }
    if home.starts_with(source) { return Err("The startup Home folder cannot be moved to Trash".into()); }
    let source_parent = source.parent().ok_or("Choose a regular file or folder")?;
    let root = crate::workspace_paths_linux::write_root(&home, &[source_parent])?;
    trash_file_in(&root, source, &data_home)
}

#[cfg(target_os = "linux")]
fn trash_file_in(home: &Path, source: &Path, data_home: &Path) -> Result<(), String> {
    use std::{ffi::CString, os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::MetadataExt}}};
    let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    reject_links_in_path(&home, source)?;
    let expected = fs::symlink_metadata(source).map_err(|_| "Item is unavailable")?;
    if !expected.is_file() && !expected.is_dir() { return Err("Choose a regular file or folder".into()); }
    let resolved = action_canonicalize(source).map_err(|_| "Item is unavailable")?;
    if home == Path::new("/") && resolved != source { return Err("The item path changed".into()); }
    let source = resolved;
    if source == home || !source.starts_with(&home) { return Err("Choose an item inside the workspace".into()); }
    if !data_home.starts_with(&home) {
        return Err("System Trash must be on the home volume".into());
    }
    // Refuse an existing symlink anywhere in the configured Trash location.
    let mut ancestor = home.clone();
    for component in data_home.strip_prefix(&home).map_err(|_| "System Trash is unavailable")?.components() {
        let Component::Normal(part) = component else { return Err("System Trash is unavailable".into()) };
        ancestor.push(part);
        if let Ok(metadata) = fs::symlink_metadata(&ancestor) {
            if metadata.file_type().is_symlink() { return Err("System Trash contains a link".into()); }
        }
    }
    let trash = data_home.join("Trash");
    let files = trash.join("files");
    let info = trash.join("info");
    if source.starts_with(&trash) || trash.starts_with(&source) {
        return Err("Choose an item outside the Trash directory and its parents".into());
    }
    // A desktop-created FreeDesktop Trash must already exist. We do not create
    // directories through a path that might be swapped for a link.
    let mut opened = Vec::new();
    for folder in [data_home, trash.as_path(), files.as_path(), info.as_path()] {
        reject_links_in_path(&home, folder).map_err(|error| {
            if error == "Path is unavailable" { "System Trash is unavailable".into() } else { error }
        })?;
        let dir = if home == Path::new("/") {
            let dir = crate::workspace_paths_linux::directory(folder)?;
            crate::workspace_paths_linux::verify_write_directory(&dir, folder)?;
            dir
        } else {
            fs::File::open(folder).map_err(|_| "System Trash is unavailable")?
        };
        let observed = fs::canonicalize(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .map_err(|_| "System Trash changed during access")?;
        let metadata = dir.metadata().map_err(|_| "System Trash is unavailable")?;
        if observed != folder || !metadata.is_dir() {
            return Err("System Trash is unavailable".into());
        }
        if metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & (if folder == trash { 0o077 } else { 0o022 }) != 0 {
            return Err("System Trash is not a private folder owned by you".into());
        }
        opened.push(dir);
    }
    let info_dir = opened.pop().unwrap();
    let files_dir = opened.last().ok_or("System Trash is unavailable")?;
    let files_device = files_dir.metadata().map_err(|_| "System Trash is unavailable")?.dev();
    let info_device = info_dir.metadata().map_err(|_| "System Trash is unavailable")?.dev();
    if expected.dev() != files_device || info_device != files_device {
        return Err("Recoverable Trash is unavailable on this filesystem".into());
    }
    // The trash directory must share a filesystem with the source. No copy
    // fallback is attempted if renameat2 returns EXDEV.
    let original = source.as_os_str().as_bytes();
    let mut encoded = String::new();
    for byte in original {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            encoded.push(*byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    let when = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    let record = format!("[Trash Info]\nPath={encoded}\nDeletionDate={when}\n");
    let base = source.file_name().unwrap().to_string_lossy();
    for _ in 0..20 {
        let counter = TRASH_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = format!("{base}.wanderer-{}-{counter}", std::process::id());
        let info_name = CString::new(format!("{name}.trashinfo"))
            .map_err(|_| "Invalid Trash name")?;
        let fd = unsafe { libc::openat(info_dir.as_raw_fd(), info_name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
        if fd < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::AlreadyExists { continue; }
            return Err("System Trash metadata could not be created".into());
        }
        let mut info_file = unsafe { fs::File::from_raw_fd(fd) };
        let prepared = info_file.write_all(record.as_bytes()).and_then(|_| info_file.sync_all());
        drop(info_file);
        if prepared.is_err() {
            unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
            return Err("System Trash metadata could not be written".into());
        }
        if fs::canonicalize(format!("/proc/self/fd/{}", info_dir.as_raw_fd())).ok().as_deref()
            != Some(info.as_path()) {
            unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
            return Err("System Trash changed during access".into());
        }
        let result = (|| {
            let current = fs::symlink_metadata(&source).map_err(|_| "Item is unavailable")?;
            if current.dev() != expected.dev() || current.ino() != expected.ino() {
                return Err("The selected item changed".into());
            }
            if home == Path::new("/") {
                let target_dir = crate::workspace_paths_linux::directory(&files)?;
                let observed = target_dir.metadata().map_err(|_| "System Trash is unavailable")?;
                let original = files_dir.metadata().map_err(|_| "System Trash is unavailable")?;
                if observed.dev() != original.dev() || observed.ino() != original.ino() {
                    return Err("System Trash changed during access".into());
                }
            }
            let target = destination(&home, &files, &name)?;
            atomic_move_no_replace(&home, &source, &target, Some(&expected))
        })();
        match result {
            Ok(()) => return Ok(()),
            Err(error) => {
                unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
                if error == "A file with that name already exists" { continue; }
                return Err(format!("Could not move item to system Trash: {error}"));
            }
        }
    }
    Err("Could not reserve a unique system Trash name".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn trash_file(_home: &Path, _source: &Path) -> Result<(), String> {
    Err("Recoverable system Trash is not available on this platform yet".into())
}

/// Move an ordinary directory entry within one filesystem. Its contents
/// stay intact; no recursive copy or replacement is attempted.
#[cfg(target_os = "linux")]
pub(crate) fn move_folder_no_replace(home: &Path, source: &Path, directory: &Path, new_name: Option<&str>) -> Result<PathBuf, String> {
    let home = action_canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    if home.starts_with(source) { return Err("The startup Home folder cannot be moved".into()); }
    reject_links_in_path(&home, source)?;
    let reviewed = fs::symlink_metadata(source).map_err(|_| "Source folder is unavailable")?;
    if !reviewed.is_dir() { return Err("Choose a regular folder, not a link".into()); }
    let resolved = action_canonicalize(source).map_err(|_| "Source folder is unavailable")?;
    if home == Path::new("/") && resolved != source { return Err("The source folder path changed".into()); }
    let source = resolved;
    let old_name = source.file_name().and_then(|name| name.to_str()).ok_or("Folder name is unavailable")?;
    let target = destination(&home, directory, new_name.unwrap_or(old_name))?;
    if target == source || target.starts_with(&source) {
        return Err("A folder cannot be moved into itself".into());
    }
    atomic_move_no_replace(&home, &source, &target, Some(&reviewed))?;
    Ok(target)
}

#[cfg(target_os = "linux")]
fn atomic_move_no_replace(home: &Path, source: &Path, target: &Path, reviewed: Option<&fs::Metadata>) -> Result<(), String> {
    use std::{ffi::CString, os::{fd::AsRawFd, unix::ffi::OsStrExt}};

    unsafe extern "C" {
        fn renameat2(old_dir_fd: i32, old_path: *const libc::c_char, new_dir_fd: i32,
                     new_path: *const libc::c_char, flags: u32) -> i32;
    }
    const RENAME_NOREPLACE: u32 = 1;

    let open_parent = |parent: &Path| {
        if home == Path::new("/") {
            let handle = crate::workspace_paths_linux::directory(parent)?;
            crate::workspace_paths_linux::checked_path(&handle, parent)?;
            crate::workspace_paths_linux::verify_write_directory(&handle, parent)?;
            Ok(handle)
        } else {
            fs::File::open(parent).map_err(|_| "Folder is unavailable".to_owned())
        }
    };
    let from_dir = open_parent(source.parent().ok_or("Source folder is unavailable")?)?;
    let to_dir = open_parent(target.parent().ok_or("Destination folder is unavailable")?)?;
    // Resolve the opened directory handles. A path changed to a link or a
    // different directory between validation and open is rejected.
    for (dir, expected) in [(&from_dir, source.parent().unwrap()), (&to_dir, target.parent().unwrap())] {
        let observed = fs::canonicalize(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .map_err(|_| "Folder changed during move")?;
        if observed != expected || !observed.starts_with(home) {
            return Err("Folder changed during move".into());
        }
    }
    let source_via_handle = PathBuf::from(format!("/proc/self/fd/{}", from_dir.as_raw_fd()))
        .join(source.file_name().unwrap());
    let observed = fs::symlink_metadata(source_via_handle)
        .map_err(|_| "Source changed during move")?;
    let expected = fs::symlink_metadata(source).map_err(|_| "Source changed during move")?;
    use std::os::unix::fs::MetadataExt;
    let directory = reviewed.is_some_and(|metadata| metadata.is_dir());
    if !(if directory { observed.is_dir() } else { observed.is_file() }) || observed.file_type().is_symlink()
        || reviewed.is_some_and(|before| before.dev() != observed.dev() || before.ino() != observed.ino())
        || observed.dev() != expected.dev() || observed.ino() != expected.ino() {
        return Err("Source changed during move".into());
    }
    let from_name = CString::new(source.file_name().unwrap().as_bytes())
        .map_err(|_| "Invalid source name")?;
    let to_name = CString::new(target.file_name().unwrap().as_bytes())
        .map_err(|_| "Invalid destination name")?;
    let result = unsafe {
        renameat2(from_dir.as_raw_fd(), from_name.as_ptr(), to_dir.as_raw_fd(),
                  to_name.as_ptr(), RENAME_NOREPLACE)
    };
    if result == 0 { return Ok(()); }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(17) => Err("A file with that name already exists".into()), // EEXIST
        Some(18) => Err("Moving between volumes is not supported".into()), // EXDEV
        Some(22 | 38 | 95) => Err("This filesystem does not support safe moves".into()),
        _ => Err("The file could not be moved".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wanderer-file-actions-{}-{:?}",
            std::process::id(), std::thread::current().id()));
        fs::create_dir_all(dir.join("From")).unwrap();
        fs::create_dir_all(dir.join("To")).unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::canonicalize(dir).unwrap()
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn moves_payload_and_rejects_collision() {
        let home = fixture();
        let from = home.join("From/first élan.txt");
        fs::write(&from, b"first payload").unwrap();
        let to = move_file_no_replace(&home, &from, &home.join("To"), "notes élan.txt").unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"first payload");
        assert!(!from.exists());
        let other = home.join("From/second.txt");
        fs::write(&other, b"second payload").unwrap();
        assert!(move_file_no_replace(&home, &other, &home.join("To"), "notes élan.txt").is_err());
        assert_eq!(fs::read(&to).unwrap(), b"first payload");
        assert_eq!(fs::read(&other).unwrap(), b"second payload");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn competing_sources_cannot_replace_one_another() {
        let home = fixture();
        let a = home.join("From/a.txt");
        let b = home.join("From/b.txt");
        fs::write(&a, b"AAAA").unwrap();
        fs::write(&b, b"BBBB").unwrap();
        let barrier = Arc::new(Barrier::new(3));
        let handles: Vec<_> = [a.clone(), b.clone()].into_iter().map(|path| {
            let home = home.clone(); let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                move_file_no_replace(&home, &path, &home.join("To"), "winner.txt")
            })
        }).collect();
        barrier.wait();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        let winner = fs::read(home.join("To/winner.txt")).unwrap();
        assert!(winner == b"AAAA" || winner == b"BBBB");
        assert_eq!(fs::read_dir(home.join("To")).unwrap().count(), 1);
        let loser = if winner == b"AAAA" { b } else { a };
        assert_eq!(fs::read(loser).unwrap(), if winner == b"AAAA" { b"BBBB" } else { b"AAAA" });
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn creates_only_one_child_and_preserves_collisions() {
        let home = fixture();
        let parent = home.join("From");
        let made = create_folder_no_replace(&home, &parent, "Client élan").unwrap();
        assert!(made.is_dir());
        assert!(create_folder_no_replace(&home, &parent, "Client élan").is_err());
        let existing = parent.join("existing.txt");
        fs::write(&existing, b"original bytes").unwrap();
        assert!(create_folder_no_replace(&home, &parent, "existing.txt").is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"original bytes");
        for name in ["", ".", "..", "../escape", "nested/child", "bad\nname"] {
            assert!(create_folder_no_replace(&home, &parent, name).is_err());
        }
        assert!(create_folder_no_replace(&home, home.parent().unwrap(), "escape").is_err());
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn concurrent_creates_have_one_winner() {
        let home = fixture();
        let barrier = Arc::new(Barrier::new(3));
        let handles: Vec<_> = (0..2).map(|_| {
            let home = home.clone(); let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                create_folder_no_replace(&home, &home.join("From"), "shared")
            })
        }).collect();
        barrier.wait();
        let results: Vec<_> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert!(home.join("From/shared").is_dir());
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn new_folder_rejects_symlinked_parent() {
        use std::os::unix::fs::symlink;
        let home = fixture();
        symlink(home.join("From"), home.join("Alias")).unwrap();
        assert!(create_folder_no_replace(&home, &home.join("Alias"), "blocked").is_err());
        assert!(!home.join("From/blocked").exists());
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn new_folder_rejects_junction_parent() {
        let home = fixture();
        let alias = home.join("Junction");
        let real = home.join("From");
        let status = std::process::Command::new("cmd")
            .arg("/C").arg("mklink").arg("/J").arg(&alias).arg(&real)
            .status().expect("cmd must be available on Windows");
        assert!(status.success(), "could not create the synthetic junction fixture");
        assert!(create_folder_no_replace(&home, &alias, "blocked").is_err());
        assert!(!real.join("blocked").exists());
        fs::remove_dir(&alias).unwrap();
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn copy_preserves_bytes_and_rejects_existing_target() {
        let home = fixture();
        let source = home.join("From/fictional élan.txt");
        fs::write(&source, b"source bytes").unwrap();
        let target = copy_file_no_replace(&home, &source, &home.join("To"), "copied.txt").unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"source bytes");
        assert_eq!(fs::read(&target).unwrap(), b"source bytes");
        fs::write(&source, b"updated source").unwrap();
        assert!(copy_file_no_replace(&home, &source, &home.join("To"), "copied.txt").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"source bytes");
        assert!(copy_file_no_replace(&home, &source, &home.join("To"), "../escape").is_err());
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn concurrent_copies_have_one_winner() {
        let home = fixture();
        let sources = [home.join("From/a.txt"), home.join("From/b.txt")];
        fs::write(&sources[0], b"AAAA").unwrap();
        fs::write(&sources[1], b"BBBB").unwrap();
        let barrier = Arc::new(Barrier::new(3));
        let workers: Vec<_> = sources.into_iter().map(|source| {
            let home = home.clone(); let barrier = barrier.clone();
            std::thread::spawn(move || { barrier.wait(); copy_file_no_replace(&home, &source, &home.join("To"), "winner.txt") })
        }).collect();
        barrier.wait();
        let results: Vec<_> = workers.into_iter().map(|worker| worker.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let bytes = fs::read(home.join("To/winner.txt")).unwrap();
        assert!(bytes == b"AAAA" || bytes == b"BBBB");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn copy_rejects_links_and_outside_home() {
        use std::os::unix::fs::symlink;
        let home = fixture();
        let outside = home.parent().unwrap().join(format!("wanderer-copy-outside-{}", std::process::id()));
        fs::write(&outside, b"outside bytes").unwrap();
        let source = home.join("From/inside.txt");
        fs::write(&source, b"inside bytes").unwrap();
        symlink(&outside, home.join("From/link.txt")).unwrap();
        symlink(home.join("To"), home.join("Alias")).unwrap();
        assert!(copy_file_no_replace(&home, &outside, &home.join("To"), "outside.txt").is_err());
        assert!(copy_file_no_replace(&home, &home.join("From/link.txt"), &home.join("To"), "link.txt").is_err());
        assert!(copy_file_no_replace(&home, &source, &home.join("Alias"), "alias.txt").is_err());
        assert_eq!(fs::read(&source).unwrap(), b"inside bytes");
        assert_eq!(fs::read(&outside).unwrap(), b"outside bytes");
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_copy_preserves_source_and_existing_bytes() {
        let home = fixture();
        let source = home.join("From/fictional élan.txt");
        fs::write(&source, b"source payload").unwrap();
        let target = copy_file_no_replace(&home, &source, &home.join("To"), "copy élan.txt").unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"source payload");
        assert_eq!(fs::read(&target).unwrap(), b"source payload");
        fs::write(&source, b"new source payload").unwrap();
        assert_eq!(copy_file_no_replace(&home, &source, &home.join("To"), "copy élan.txt").unwrap_err(), "A file or folder with that name already exists");
        assert_eq!(fs::read(&target).unwrap(), b"source payload");
        assert!(copy_file_no_replace(&home, &source, home.parent().unwrap(), "outside.txt").is_err());
        assert_eq!(fs::read(&source).unwrap(), b"new source payload");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_copy_refuses_download_metadata_without_creating_output() {
        let home = fixture();
        let source = home.join("From/download-note.txt");
        fs::write(&source, b"harmless text fixture").unwrap();
        let input = fs::File::open(&source).unwrap();
        // Honour filesystems that don't support NTFS-style named streams.
        if !crate::windows_streams::supports_named_streams(&input).unwrap() {
            drop(input);
            fs::remove_dir_all(home).unwrap();
            return;
        }
        drop(input);
        let mut stream = source.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        let stream = PathBuf::from(stream);
        let mark = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        fs::write(&stream, mark).unwrap();

        let destination = home.join("To");
        let error = copy_file_no_replace(&home, &source, &destination, "note-copy.txt").unwrap_err();
        assert!(error.contains("Windows download or other stream metadata"), "{error}");
        assert!(fs::read_dir(&destination).unwrap().next().is_none());
        assert_eq!(fs::read(&source).unwrap(), b"harmless text fixture");
        assert_eq!(fs::read(&stream).unwrap(), mark);
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_copy_preserves_an_empty_file() {
        let home = fixture();
        let source = home.join("From/empty.txt");
        fs::write(&source, b"").unwrap();
        let target = copy_file_no_replace(&home, &source, &home.join("To"), "copy-empty.txt").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"");
        assert_eq!(fs::read_dir(home.join("To")).unwrap().count(), 1);
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_competing_copies_cannot_clobber() {
        let home = fixture();
        let a = home.join("From/a.txt"); let b = home.join("From/b.txt");
        fs::write(&a, b"AAAA").unwrap(); fs::write(&b, b"BBBB").unwrap();
        let barrier = Arc::new(Barrier::new(3));
        let workers: Vec<_> = [a.clone(), b.clone()].into_iter().map(|source| {
            let home = home.clone(); let barrier = barrier.clone();
            std::thread::spawn(move || { barrier.wait(); copy_file_no_replace(&home, &source, &home.join("To"), "winner.txt") })
        }).collect();
        barrier.wait();
        let results: Vec<_> = workers.into_iter().map(|worker| worker.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let winner = fs::read(home.join("To/winner.txt")).unwrap();
        assert!(winner == b"AAAA" || winner == b"BBBB");
        assert_eq!(fs::read(&a).unwrap(), b"AAAA");
        assert_eq!(fs::read(&b).unwrap(), b"BBBB");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_locked_source_fails_without_destination() {
        use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
        let home = fixture();
        let source = home.join("From/locked.txt");
        fs::write(&source, b"locked original").unwrap();
        let held = OpenOptions::new().read(true).share_mode(0).open(&source).unwrap();
        assert!(copy_file_no_replace(&home, &source, &home.join("To"), "should-not-exist.txt").is_err());
        assert!(!home.join("To/should-not-exist.txt").exists());
        drop(held);
        assert_eq!(fs::read(&source).unwrap(), b"locked original");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_copy_rejects_junction_and_link() {
        use std::os::windows::fs::symlink_file;
        let home = fixture();
        let source = home.join("From/inside.txt");
        fs::write(&source, b"inside payload").unwrap();
        let outside = home.parent().unwrap().join(format!("wanderer-copy-outside-{}", std::process::id()));
        fs::write(&outside, b"outside payload").unwrap();
        if symlink_file(&outside, home.join("From/link.txt")).is_ok() {
            assert!(copy_file_no_replace(&home, &home.join("From/link.txt"), &home.join("To"), "copied.txt").is_err());
        }
        let cmd_path = |path: &Path| path.to_string_lossy().trim_start_matches("\\\\?\\").to_owned();
        let junction = home.join("Alias");
        let status = std::process::Command::new("cmd").args(["/C", "mklink", "/J"])
            .arg(cmd_path(&junction)).arg(cmd_path(&home.join("To"))).status().unwrap();
        assert!(status.success());
        assert!(copy_file_no_replace(&home, &source, &junction, "blocked.txt").is_err());
        assert!(!home.join("To/blocked.txt").exists());
        assert_eq!(fs::read(&source).unwrap(), b"inside payload");
        assert_eq!(fs::read(&outside).unwrap(), b"outside payload");
        fs::remove_dir(junction).unwrap();
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rejects_link_and_outside_scope() {
        use std::os::unix::fs::symlink;
        let home = fixture();
        let outside = std::env::temp_dir().join(format!("wanderer-outside-{}", std::process::id()));
        fs::write(&outside, b"outside").unwrap();
        let link = home.join("From/link.txt");
        symlink(&outside, &link).unwrap();
        assert!(move_file_no_replace(&home, &link, &home.join("To"), "link.txt").is_err());
        let inside = home.join("From/inside.txt");
        fs::write(&inside, b"inside").unwrap();
        symlink(home.join("From"), home.join("AliasedFrom")).unwrap();
        assert!(move_file_no_replace(&home, &home.join("AliasedFrom/inside.txt"), &home.join("To"), "alias.txt").is_err());
        assert!(move_file_no_replace(&home, &outside, &home.join("To"), "outside.txt").is_err());
        let linked_destination = home.join("To/linked.txt");
        symlink(&outside, &linked_destination).unwrap();
        assert!(move_file_no_replace(&home, &inside, &home.join("To"), "linked.txt").is_err());
        fs::hard_link(&inside, home.join("To/same-inode.txt")).unwrap();
        assert!(move_file_no_replace(&home, &inside, &home.join("To"), "same-inode.txt").is_err());
        assert!(move_file_no_replace(&home, &inside, &home.join("To"), "../escape.txt").is_err());
        assert!(move_file_no_replace(&home, &home.join("From"), &home.join("To"), "folder").is_err());
        assert_eq!(fs::read(&inside).unwrap(), b"inside");
        assert_eq!(fs::read(&outside).unwrap(), b"outside");
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    #[test]
    fn unsupported_platform_leaves_source_intact() {
        let home = fixture();
        let source = home.join("From/Case.txt");
        fs::write(&source, b"synthetic payload").unwrap();
        assert!(move_file_no_replace(&home, &source, &home.join("To"), "case.txt").is_err());
        assert_eq!(fs::read(&source).unwrap(), b"synthetic payload");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn case_only_rename_and_permission_failure() {
        use std::fs::OpenOptions;
        use std::os::windows::fs::OpenOptionsExt;
        let home = fixture();
        let source = home.join("From/Case.txt");
        fs::write(&source, b"case bytes").unwrap();
        let renamed = move_file_no_replace(&home, &source, &home.join("From"), "case.txt").unwrap();
        assert_eq!(fs::read(&renamed).unwrap(), b"case bytes");
        assert!(fs::read_dir(home.join("From")).unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy() == "case.txt"));

        // A handle that denies deletion simulates another app holding the file.
        // A failed rename must leave the original bytes and path intact.
        let blocked = home.join("From/blocked.txt");
        fs::write(&blocked, b"blocked bytes").unwrap();
        let hold = OpenOptions::new().read(true).share_mode(1).open(&blocked).unwrap();
        assert!(move_file_no_replace(&home, &blocked, &home.join("To"), "moved.txt").is_err());
        assert_eq!(fs::read(&blocked).unwrap(), b"blocked bytes");
        assert!(!home.join("To/moved.txt").exists());
        drop(hold);
        assert_eq!(fs::read(&blocked).unwrap(), b"blocked bytes");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn rejects_reparse_points_outside_scope_and_hardlink_collision() {
        use std::os::windows::fs::symlink_file;
        let home = fixture();
        let outside = home.parent().unwrap().join(format!("wanderer-outside-{}", std::process::id()));
        fs::write(&outside, b"outside bytes").unwrap();
        let source = home.join("From/inside.txt");
        fs::write(&source, b"inside bytes").unwrap();
        assert!(move_file_no_replace(&home, &outside, &home.join("To"), "outside.txt").is_err());
        fs::hard_link(&source, home.join("To/hardlink.txt")).unwrap();
        assert!(move_file_no_replace(&home, &source, &home.join("To"), "hardlink.txt").is_err());
        assert!(move_file_no_replace(&home, &source, &home.join("To"), "../escape.txt").is_err());
        for name in ["CON.txt", "bad:name.txt", "trailing."] {
            assert!(move_file_no_replace(&home, &source, &home.join("To"), name).is_err());
        }
        if symlink_file(&outside, home.join("From/linked.txt")).is_ok() {
            assert!(move_file_no_replace(&home, &home.join("From/linked.txt"), &home.join("To"), "linked.txt").is_err());
            assert!(move_file_no_replace(&home, &source, &home.join("From"), "linked.txt").is_err());
        }
        // cmd.exe's mklink does not accept Rust's extended-length \\?\ path.
        let cmd_path = |path: &Path| path.to_string_lossy().trim_start_matches("\\\\?\\").to_owned();
        let junction = home.join("LinkedTo");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(cmd_path(&junction)).arg(cmd_path(&home.join("To")))
            .status().unwrap();
        assert!(status.success(), "Windows junction fixture could not be created");
        assert!(move_file_no_replace(&home, &source, &junction, "new.txt").is_err());
        let source_junction = home.join("LinkedFrom");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(cmd_path(&source_junction)).arg(cmd_path(&home.join("From")))
            .status().unwrap();
        assert!(status.success(), "Windows source junction fixture could not be created");
        assert!(move_file_no_replace(&home, &source_junction.join("inside.txt"), &home.join("To"), "new.txt").is_err());
        assert_eq!(fs::read(&source).unwrap(), b"inside bytes");
        assert_eq!(fs::read(&outside).unwrap(), b"outside bytes");
        fs::remove_dir(junction).unwrap();
        fs::remove_dir(source_junction).unwrap();
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn system_trash_round_trip_and_failed_trash_survival() {
        use std::os::unix::fs::PermissionsExt;
        let home = fixture();
        let data_home = home.join(".local/share");
        fs::create_dir_all(data_home.join("Trash/files")).unwrap();
        fs::create_dir_all(data_home.join("Trash/info")).unwrap();
        fs::set_permissions(data_home.join("Trash"), fs::Permissions::from_mode(0o700)).unwrap();
        let source = home.join("From/fictional élan.txt");
        fs::write(&source, b"synthetic payload").unwrap();
        trash_file_in(&home, &source, &data_home).unwrap();
        assert!(!source.exists());
        let info_dir = data_home.join("Trash/info");
        let info_file = fs::read_dir(&info_dir).unwrap().next().unwrap().unwrap().path();
        let record = fs::read_to_string(&info_file).unwrap();
        assert!(record.contains("Path="));
        assert!(record.contains("fictional%20%C3%A9lan.txt"));
        let file_name = info_file.file_stem().unwrap();
        let trashed = data_home.join("Trash/files").join(file_name);
        assert_eq!(fs::read(&trashed).unwrap(), b"synthetic payload");
        // Ask the system Trash implementation to discover and restore it.
        let old_xdg = std::env::var_os("XDG_DATA_HOME");
        unsafe { std::env::set_var("XDG_DATA_HOME", &data_home) };
        let items: Vec<_> = trash::os_limited::list().unwrap().into_iter()
            .filter(|item| item.original_path() == source).collect();
        assert_eq!(items.len(), 1);
        trash::os_limited::restore_all(items).unwrap();
        match old_xdg {
            Some(value) => unsafe { std::env::set_var("XDG_DATA_HOME", value) },
            None => unsafe { std::env::remove_var("XDG_DATA_HOME") },
        }
        assert_eq!(fs::read(&source).unwrap(), b"synthetic payload");
        let missing_trash = home.join("empty-data-home");
        fs::create_dir(&missing_trash).unwrap();
        assert_eq!(trash_file_in(&home, &source, &missing_trash).unwrap_err(), "System Trash is unavailable");
        assert_eq!(fs::read(&source).unwrap(), b"synthetic payload");
        let bad_data_home = home.join("From/unavailable-trash");
        fs::write(&bad_data_home, b"not a folder").unwrap();
        assert!(trash_file_in(&home, &source, &bad_data_home).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"synthetic payload");
        fs::remove_dir_all(home).unwrap();
    }
}
