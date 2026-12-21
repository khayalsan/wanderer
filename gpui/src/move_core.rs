//! Checked, same-volume, single-file Move for GPUI.
use std::path::{Path, PathBuf};

/// Move one regular file to a new entry without replacing an existing entry.
/// `home` is the checked workspace root on Windows and the browsing Home on
/// Linux. A cross-volume move fails; callers must not silently copy and delete.
pub fn move_file_no_replace(
    home: &Path,
    source: &Path,
    directory: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    {
        let source_parent = source.parent().ok_or("Source folder is unavailable")?;
        let root = crate::workspace_paths_linux::write_root(home, &[source_parent, directory])?;
        return crate::file_actions::move_file_no_replace(&root, source, directory, name);
    }
    #[cfg(target_os = "windows")]
    {
        return crate::file_actions::move_file_no_replace(home, source, directory, name);
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (home, source, directory, name);
        Err("Checked Move is unavailable on this platform".into())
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

    #[test]
    fn moves_bytes_and_removes_original() {
        let (home, from, to) = fixture();
        let source = from.join("story.txt");
        fs::write(&source, b"synthetic move").unwrap();
        let target = move_file_no_replace(home.path(), &source, &to, "moved.txt").unwrap();
        assert!(!source.exists());
        assert_eq!(target, to.join("moved.txt"));
        assert_eq!(fs::read(target).unwrap(), b"synthetic move");
    }

    #[test]
    fn collision_preserves_both_entries() {
        let (home, from, to) = fixture();
        let source = from.join("story.txt");
        let target = to.join("moved.txt");
        fs::write(&source, b"source").unwrap();
        fs::write(&target, b"destination").unwrap();
        assert_eq!(
            move_file_no_replace(home.path(), &source, &to, "moved.txt").unwrap_err(),
            "A file with that name already exists"
        );
        assert_eq!(fs::read(source).unwrap(), b"source");
        assert_eq!(fs::read(target).unwrap(), b"destination");
    }

    #[test]
    fn refuses_links_and_escaping_name() {
        let (home, from, to) = fixture();
        let source = from.join("story.txt");
        fs::write(&source, b"source").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("outside.txt");
        fs::write(&outside_file, b"outside").unwrap();
        let linked_source = from.join("linked.txt");
        symlink(&outside_file, &linked_source).unwrap();
        let linked_destination = home.path().join("Alias");
        symlink(&to, &linked_destination).unwrap();
        assert!(move_file_no_replace(home.path(), &linked_source, &to, "blocked.txt").is_err());
        assert!(
            move_file_no_replace(home.path(), &source, &linked_destination, "blocked.txt").is_err()
        );
        assert_eq!(
            move_file_no_replace(home.path(), &source, &to, "../escape").unwrap_err(),
            "Choose a single file name"
        );
        assert_eq!(fs::read(source).unwrap(), b"source");
        assert_eq!(fs::read(outside_file).unwrap(), b"outside");
        assert!(!to.join("blocked.txt").exists());
    }

    #[test]
    fn denied_destination_keeps_source() {
        let (home, from, to) = fixture();
        let source = from.join("story.txt");
        fs::write(&source, b"source").unwrap();
        fs::set_permissions(&to, fs::Permissions::from_mode(0o500)).unwrap();
        let outcome = move_file_no_replace(home.path(), &source, &to, "blocked.txt");
        fs::set_permissions(&to, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(outcome.is_err());
        assert_eq!(fs::read(source).unwrap(), b"source");
        assert!(!to.join("blocked.txt").exists());
    }
}
