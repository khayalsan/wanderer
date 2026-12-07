//! Linux-only, explicit single-member Extract As. No archive path is used as an
//! output path: one checked member becomes one new file in a Home directory.
use std::{ffi::CString, fs::File, os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::MetadataExt}}, path::{Component, Path, PathBuf}};
use crate::{zip_browser, zip_create::open_beneath, zip_extract_checked::{validate_headers, write_checked}};

pub fn extract_as(home: &Path, archive_path: &Path, member_name: &str, output_name: &str, destination_folder: Option<&Path>) -> Result<PathBuf, String> {
    if output_name.contains('/') || output_name.len() > 200 || zip_browser::safe_member(output_name.as_bytes(), false)? != output_name {
        return Err("Choose one safe output file name".into());
    }
    let (mut archive, _held, parsed) = zip_browser::opened(home, archive_path)?;
    let starts = validate_headers(&mut archive, &parsed)?;
    let matching: Vec<_> = parsed.records.iter().enumerate().filter(|(_, record)| record.name == member_name && !record.directory).collect();
    if matching.len() != 1 { return Err("Choose one regular ZIP member".into()); }
    let (index, record) = matching[0];
    if archive_path.file_name().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(output_name)) { return Err("Choose a name different from the archive".into()); }
    let destination = destination_folder.or_else(|| archive_path.parent()).ok_or("The ZIP has no parent folder")?;
    let relative = destination.strip_prefix(home).map_err(|_| "Choose a destination inside Home")?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Choose a valid destination folder".into());
    }
    let root = CString::new(home.as_os_str().as_bytes()).map_err(|_| "Home is unavailable")?;
    let fd = unsafe { libc::open(root.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 { return Err("Home is unavailable".into()); }
    let home_directory = unsafe { File::from_raw_fd(fd) };
    let relative = if relative.as_os_str().is_empty() { Path::new(".") } else { relative };
    let directory = open_beneath(&home_directory, relative, libc::O_RDONLY | libc::O_DIRECTORY)?;
    if home == Path::new("/") {
        crate::workspace_paths_linux::checked_path(&directory, destination)?;
        crate::workspace_paths_linux::verify_write_directory(&directory, destination)?;
    }
    let identity = directory.metadata().map_err(|_| "Destination folder is unavailable")?;
    let recheck_destination = || -> Result<(), String> {
        // Publish with the original dirfd, not this later path. This probe
        // also catches a destination moved away or replaced during decoding.
        let current = open_beneath(&home_directory, relative, libc::O_RDONLY | libc::O_DIRECTORY)?
            .metadata().map_err(|_| "Destination folder is unavailable")?;
        if current.dev() != identity.dev() || current.ino() != identity.ino() {
            return Err("Destination changed before extraction".into());
        }
        Ok(())
    };
    let dot = CString::new(".").unwrap();
    let fd = unsafe { libc::openat(directory.as_raw_fd(), dot.as_ptr(), libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC, 0o600) };
    if fd < 0 { return Err("This folder does not support private extraction staging".into()); }
    let mut stage = unsafe { File::from_raw_fd(fd) };
    write_checked(&mut archive, &mut stage, record, starts[index])?;
    let name = CString::new(output_name).map_err(|_| "Invalid output name")?;
    let empty = CString::new("").unwrap();
    recheck_destination()?;
    let mut linked = unsafe { libc::linkat(stage.as_raw_fd(), empty.as_ptr(), directory.as_raw_fd(), name.as_ptr(), libc::AT_EMPTY_PATH) };
    if linked < 0 && matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENOENT | libc::EPERM)) {
        let procfd = CString::new(format!("/proc/self/fd/{}", stage.as_raw_fd())).unwrap();
        recheck_destination()?;
        linked = unsafe { libc::linkat(libc::AT_FDCWD, procfd.as_ptr(), directory.as_raw_fd(), name.as_ptr(), libc::AT_SYMLINK_FOLLOW) };
    }
    if linked < 0 {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EEXIST) => Err("A file with that name already exists".into()),
            _ => Err("This folder cannot safely publish the extracted file".into()),
        };
    }
    let published = destination.join(output_name);
    directory.sync_all().map_err(|_| format!("Extracted file was created at {}, but directory sync failed", published.display()))?;
    Ok(published)
}
