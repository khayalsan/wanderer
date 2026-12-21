//! Checked, single-file Copy for GPUI. The byte copy and platform checks come
//! from the 1.x engine; Linux publishes its result from a private stage.
use std::path::{Path, PathBuf};

/// Copy one regular file to a new name. A conflicting destination is an error;
/// callers must ask the user to choose a different name or folder.
pub fn copy_file_no_replace(
    home: &Path,
    source: &Path,
    directory: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        return crate::file_actions::copy_file_no_replace(home, source, directory, name);
    }
    #[cfg(target_os = "linux")]
    {
        return linux_copy(home, source, directory, name);
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (home, source, directory, name);
        Err("Checked Copy is unavailable on this platform".into())
    }
}

#[cfg(target_os = "linux")]
fn linux_copy(home: &Path, source: &Path, directory: &Path, name: &str) -> Result<PathBuf, String> {
    use std::{ffi::CString, os::fd::AsRawFd};
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().any(char::is_control)
        || !matches!(
            Path::new(name).components().next(),
            Some(std::path::Component::Normal(_))
        )
        || Path::new(name).components().count() != 1
    {
        return Err("Choose a single file name".into());
    }
    let source_parent = source.parent().ok_or("Source folder is unavailable")?;
    let root = crate::workspace_paths_linux::write_root(home, &[source_parent, directory])?;
    let destination = crate::workspace_paths_linux::directory(directory)?;
    crate::workspace_paths_linux::checked_path(&destination, directory)?;
    crate::workspace_paths_linux::verify_write_directory(&destination, directory)?;

    // A private directory keeps partial writes inaccessible under the user's
    // requested name. The existing engine retains its checked source opening,
    // size bound, symlink refusal and source-change checks.
    let stage = tempfile::Builder::new()
        .prefix(".wanderer-copy-")
        .tempdir_in(directory)
        .map_err(|error| format!("Could not prepare the copy: {error}"))?;
    let result = (|| -> Result<PathBuf, String> {
        crate::workspace_paths_linux::checked_path(&destination, directory)?;
        crate::file_actions::copy_file_no_replace(&root, source, stage.path(), "payload")?;
        let stage_dir = crate::workspace_paths_linux::directory(stage.path())?;
        crate::workspace_paths_linux::checked_path(&stage_dir, stage.path())?;
        crate::workspace_paths_linux::checked_path(&destination, directory)?;
        let old_name = CString::new("payload").unwrap();
        let new_name = CString::new(name.as_bytes()).map_err(|_| "Invalid destination name")?;
        let status = unsafe {
            libc::renameat2(
                stage_dir.as_raw_fd(),
                old_name.as_ptr(),
                destination.as_raw_fd(),
                new_name.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if status != 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                return Err("A file or folder with that name already exists".into());
            }
            return Err(format!(
                "Could not publish the copy; no existing file was replaced: {error}"
            ));
        }
        Ok(directory.join(name))
    })();
    match (result, stage.close()) {
        (Ok(path), Ok(())) => Ok(path),
        (Ok(path), Err(error)) => Err(format!(
            "Copy reached {} but its staging folder could not be removed: {error}",
            path.display()
        )),
        (Err(reason), Ok(())) => Err(reason),
        (Err(reason), Err(error)) => Err(format!(
            "{reason} A temporary copy may remain in {}: {error}",
            directory.display()
        )),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let from = home.path().join("From");
        let to = home.path().join("To");
        fs::create_dir(&from).unwrap();
        fs::create_dir(&to).unwrap();
        (home, from, to)
    }

    fn no_stages(to: &Path) {
        assert!(fs::read_dir(to).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".wanderer-copy-")
        }));
    }

    #[test]
    fn copies_bytes_then_reports_collision_without_replacing() {
        let (home, from, to) = fixture();
        let source = from.join("source.txt");
        fs::write(&source, b"checked bytes").unwrap();
        let output = copy_file_no_replace(home.path(), &source, &to, "result.txt").unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"checked bytes");
        assert_eq!(fs::read(&source).unwrap(), b"checked bytes");
        fs::write(&output, b"keep me").unwrap();
        assert_eq!(
            copy_file_no_replace(home.path(), &source, &to, "result.txt").unwrap_err(),
            "A file or folder with that name already exists"
        );
        assert_eq!(fs::read(&output).unwrap(), b"keep me");
        no_stages(&to);
    }

    #[test]
    fn refuses_links_and_escaping_name() {
        let (home, from, to) = fixture();
        let source = from.join("source.txt");
        fs::write(&source, b"source").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("outside.txt");
        fs::write(&outside_file, b"outside").unwrap();
        symlink(&outside_file, from.join("link.txt")).unwrap();
        symlink(outside.path(), home.path().join("Alias")).unwrap();
        assert!(copy_file_no_replace(home.path(), &source, &to, "../blocked.txt").is_err());
        assert!(
            copy_file_no_replace(home.path(), &from.join("link.txt"), &to, "blocked.txt").is_err()
        );
        assert!(
            copy_file_no_replace(
                home.path(),
                &source,
                &home.path().join("Alias"),
                "blocked.txt"
            )
            .is_err()
        );
        assert!(!to.join("blocked.txt").exists());
        no_stages(&to);
    }

    #[test]
    fn copy_failure_cleans_private_stage() {
        let (home, from, to) = fixture();
        let oversized = from.join("sparse.bin");
        fs::File::create(&oversized)
            .unwrap()
            .set_len(1024 * 1024 * 1024 + 1)
            .unwrap();
        assert!(
            copy_file_no_replace(home.path(), &oversized, &to, "blocked.bin")
                .unwrap_err()
                .contains("smaller than 1 GB")
        );
        assert!(!to.join("blocked.bin").exists());
        no_stages(&to);
    }

    #[test]
    fn refuses_unwritable_destination_without_output() {
        let (home, from, to) = fixture();
        let source = from.join("source.txt");
        fs::write(&source, b"source").unwrap();
        fs::set_permissions(&to, fs::Permissions::from_mode(0o500)).unwrap();
        let result = copy_file_no_replace(home.path(), &source, &to, "blocked.txt");
        fs::set_permissions(&to, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(result.is_err());
        assert!(!to.join("blocked.txt").exists());
        no_stages(&to);
    }

    #[test]
    fn concurrent_publications_have_one_winner() {
        use std::sync::{Arc, Barrier};
        let (home, from, to) = fixture();
        let first = from.join("first.txt");
        let second = from.join("second.txt");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let threads: Vec<_> = [first, second]
            .into_iter()
            .map(|source| {
                let barrier = Arc::clone(&barrier);
                let home = home.path().to_path_buf();
                let to = to.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    copy_file_no_replace(&home, &source, &to, "winner.txt")
                })
            })
            .collect();
        let outcomes: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
        assert_eq!(
            outcomes.iter().filter(|outcome| outcome.is_err()).count(),
            1
        );
        let bytes = fs::read(to.join("winner.txt")).unwrap();
        assert!(bytes == b"first" || bytes == b"second");
        no_stages(&to);
    }
}
