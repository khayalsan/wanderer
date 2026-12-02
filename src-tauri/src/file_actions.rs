//! Narrow, non-overwriting file moves. This module is intentionally limited to
//! regular files; UI commands and recoverable Trash are separate follow-ups.

use std::{fs, path::{Component, Path, PathBuf}};

fn regular_file_in_home(home: &Path, requested: &Path) -> Result<PathBuf, String> {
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
    let folder = fs::canonicalize(directory).map_err(|_| "Destination folder is unavailable")?;
    if !folder.starts_with(home) || !folder.is_dir() {
        return Err("Destination must be a folder inside your home folder".into());
    }
    Ok(folder.join(name))
}

/// Rename or move one regular file, never replacing an existing directory entry.
/// Cross-volume moves and unsupported OS/filesystem combinations fail closed.
pub fn move_file_no_replace(
    home: &Path,
    source: &Path,
    target_directory: &Path,
    new_name: &str,
) -> Result<PathBuf, String> {
    let home = fs::canonicalize(home).map_err(|_| "Home folder is unavailable")?;
    let source = regular_file_in_home(&home, source)?;
    let target = destination(&home, target_directory, new_name)?;
    if source == target {
        return Err("Choose a different name or destination".into());
    }

    #[cfg(windows)]
    if source.parent() == target.parent()
        && source.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case(new_name)
    {
        // Windows may resolve both spellings to one directory entry. A later
        // dedicated case-only path can use a handle-based API; do not turn off
        // collision protection to make this case appear to work.
        return Err("Case-only renaming is not supported yet on Windows".into());
    }

    atomic_move_no_replace(&home, &source, &target)?;
    Ok(target)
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
    // Resolve the opened directory handles. A path changed to an outside link
    // between initial validation and open is rejected before mutation.
    for dir in [&from_dir, &to_dir] {
        let observed = fs::canonicalize(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .map_err(|_| "Folder changed during move")?;
        if !observed.starts_with(home) {
            return Err("Folder changed outside your home folder".into());
        }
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

#[cfg(windows)]
fn atomic_move_no_replace(_home: &Path, source: &Path, target: &Path) -> Result<(), String> {
    use std::{iter, os::windows::ffi::OsStrExt};
    #[link(name = "Kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = source.as_os_str().encode_wide().chain(iter::once(0)).collect();
    let to: Vec<u16> = target.as_os_str().encode_wide().chain(iter::once(0)).collect();
    // No MOVEFILE_REPLACE_EXISTING and no MOVEFILE_COPY_ALLOWED: Windows must
    // perform a same-volume rename without replacing an existing entry.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } != 0 { return Ok(()); }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(80 | 183) => Err("A file with that name already exists".into()),
        Some(17) => Err("Moving between volumes is not supported".into()),
        _ => Err("The file could not be moved".into()),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn atomic_move_no_replace(_home: &Path, _source: &Path, _target: &Path) -> Result<(), String> {
    Err("Safe moves are not available on this platform".into())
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
        dir
    }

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

    #[cfg(unix)]
    #[test]
    fn rejects_link_and_outside_scope() {
        use std::os::unix::fs::symlink;
        let home = fixture();
        let outside = std::env::temp_dir().join(format!("wanderer-outside-{}", std::process::id()));
        fs::write(&outside, b"outside").unwrap();
        let link = home.join("From/link.txt");
        symlink(&outside, &link).unwrap();
        assert!(move_file_no_replace(&home, &link, &home.join("To"), "link.txt").is_err());
        assert!(move_file_no_replace(&home, &outside, &home.join("To"), "outside.txt").is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"outside");
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(home).unwrap();
    }
}
