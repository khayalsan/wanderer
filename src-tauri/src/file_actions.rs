//! Narrow, non-overwriting file moves. This module is intentionally limited to
//! regular files; UI commands and recoverable Trash are separate follow-ups.

use std::{fs, io::Write, path::{Component, Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

static TRASH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn regular_file_in_home(home: &Path, requested: &Path) -> Result<PathBuf, String> {
    reject_links_in_path(home, requested)?;
    let metadata = fs::symlink_metadata(requested).map_err(|_| "Source file is unavailable")?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("Choose a regular file, not a link".into());
    }
    let resolved = fs::canonicalize(requested).map_err(|_| "Source file is unavailable")?;
    if !resolved.starts_with(home) {
        return Err("Source must be inside your home folder".into());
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
    let folder = fs::canonicalize(directory).map_err(|_| "Destination folder is unavailable")?;
    if !folder.starts_with(home) || !folder.is_dir() {
        return Err("Destination must be a folder inside your home folder".into());
    }
    Ok(folder.join(name))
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

/// Rename or move one regular file, never replacing an existing directory entry.
/// Cross-volume moves and unsupported OS/filesystem combinations fail closed.
pub fn move_file_no_replace(
    home: &Path,
    source: &Path,
    target_directory: &Path,
    new_name: &str,
) -> Result<PathBuf, String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (home, source, target_directory, new_name);
        return Err("Safe file actions are unavailable on this platform".into());
    }
    #[cfg(target_os = "linux")]
    {
    let home = fs::canonicalize(home).map_err(|_| "Home folder is unavailable")?;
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

    atomic_move_no_replace(&home, &source, &target)?;
    Ok(target)
    }
}

/// Move one regular file into the FreeDesktop system Trash. The `.trashinfo`
/// record is written first, then the source is atomically renamed into
/// `Trash/files`. If any preparation or rename fails, the source remains.
#[cfg(target_os = "linux")]
pub fn trash_file(home: &Path, source: &Path) -> Result<(), String> {
    let home = fs::canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    let data_home = match std::env::var_os("XDG_DATA_HOME") {
        Some(path) if Path::new(&path).is_absolute() => PathBuf::from(path),
        Some(_) => return Err("System Trash location is unavailable".into()),
        None => home.join(".local/share"),
    };
    trash_file_in(&home, source, &data_home)
}

#[cfg(target_os = "linux")]
fn trash_file_in(home: &Path, source: &Path, data_home: &Path) -> Result<(), String> {
    use std::{ffi::CString, os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::MetadataExt}}};
    let home = fs::canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    let source = regular_file_in_home(&home, source)?;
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
    if source.starts_with(&trash) { return Err("A file already in Trash cannot be trashed again".into()); }
    // A desktop-created FreeDesktop Trash must already exist. We do not create
    // directories through a path that might be swapped for a link.
    let mut opened = Vec::new();
    for folder in [data_home, trash.as_path(), files.as_path(), info.as_path()] {
        reject_links_in_path(&home, folder).map_err(|error| {
            if error == "Path is unavailable" { "System Trash is unavailable".into() } else { error }
        })?;
        let dir = fs::File::open(folder).map_err(|_| "System Trash is unavailable")?;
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
        match move_file_no_replace(&home, &source, &files, &name) {
            Ok(_) => return Ok(()),
            Err(error) => {
                unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
                if error == "A file with that name already exists" { continue; }
                return Err(format!("Could not move file to system Trash: {error}"));
            }
        }
    }
    Err("Could not reserve a unique system Trash name".into())
}

#[cfg(not(target_os = "linux"))]
pub fn trash_file(_home: &Path, _source: &Path) -> Result<(), String> {
    Err("Recoverable system Trash is not available on this platform yet".into())
}

#[cfg(target_os = "linux")]
fn atomic_move_no_replace(home: &Path, source: &Path, target: &Path) -> Result<(), String> {
    use std::{ffi::CString, os::{fd::AsRawFd, unix::ffi::OsStrExt}};

    unsafe extern "C" {
        fn renameat2(old_dir_fd: i32, old_path: *const i8, new_dir_fd: i32,
                     new_path: *const i8, flags: u32) -> i32;
    }
    const RENAME_NOREPLACE: u32 = 1;

    let from_dir = fs::File::open(source.parent().unwrap())
        .map_err(|_| "Source folder is unavailable")?;
    let to_dir = fs::File::open(target.parent().unwrap())
        .map_err(|_| "Destination folder is unavailable")?;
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
    if !observed.is_file() || observed.file_type().is_symlink()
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
        dir
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn moves_payload_and_rejects_collision() {
        let home = fixture();
        let from = home.join("From/first.txt");
        fs::write(&from, b"first payload").unwrap();
        let to = move_file_no_replace(&home, &from, &home.join("To"), "notes.txt").unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"first payload");
        assert!(!from.exists());
        let other = home.join("From/second.txt");
        fs::write(&other, b"second payload").unwrap();
        assert!(move_file_no_replace(&home, &other, &home.join("To"), "notes.txt").is_err());
        assert_eq!(fs::read(&to).unwrap(), b"first payload");
        assert_eq!(fs::read(&other).unwrap(), b"second payload");
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(target_os = "linux")]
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
        let loser = if winner == b"AAAA" { b } else { a };
        assert_eq!(fs::read(loser).unwrap(), if winner == b"AAAA" { b"BBBB" } else { b"AAAA" });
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

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn unsupported_platform_leaves_source_intact() {
        let home = fixture();
        let source = home.join("From/Case.txt");
        fs::write(&source, b"synthetic payload").unwrap();
        assert!(move_file_no_replace(&home, &source, &home.join("To"), "case.txt").is_err());
        assert!(trash_file(&home, &source).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"synthetic payload");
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
