//! Explicit handoff to a desktop terminal. No command text is accepted.
use std::path::Path;

pub fn available() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::open_terminal_linux::available()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(target_os = "linux")]
fn checked_folder(path: &Path) -> Result<std::path::PathBuf, String> {
    let directory = crate::workspace_paths_linux::directory(path)?;
    crate::workspace_paths_linux::checked_path(&directory, path)
}

pub fn open(folder: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let folder = checked_folder(folder)?;
        crate::open_terminal_linux::open(Path::new(crate::workspace_paths_linux::ROOT), &folder)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = folder;
        Err("Open Terminal is unavailable on this platform.".into())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn checks_literal_directory_and_rejects_aliases_and_regular_files() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let folder = root.join("Studio [Review notes]");
        fs::create_dir(&folder).unwrap();
        assert_eq!(checked_folder(&folder).unwrap(), folder);
        symlink(&folder, root.join("Alias")).unwrap();
        assert!(checked_folder(&root.join("Alias")).is_err());
        fs::write(root.join("memo.txt"), b"memo").unwrap();
        assert!(checked_folder(&root.join("memo.txt")).is_err());
        assert!(checked_folder(&root.join("Not here")).is_err());
    }
}
