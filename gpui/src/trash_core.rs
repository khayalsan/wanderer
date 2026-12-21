//! Recoverable Linux Trash for one checked regular file inside Home.
use std::{fs, path::Path};

/// Move a regular file to the existing FreeDesktop Trash on the same
/// filesystem. No permanent-delete or copy/delete fallback is available.
pub fn trash_regular_file(source: &Path) -> Result<(), String> {
    let home = crate::filesystem::home()?;
    if source == home || !source.starts_with(&home) {
        return Err("Choose a file inside your home folder".into());
    }
    let metadata = fs::symlink_metadata(source).map_err(|_| "Source file is unavailable")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("Choose a regular file, not a link or folder".into());
    }
    crate::file_actions::trash_file(&home, source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        path::PathBuf,
        process::Command,
    };

    #[test]
    fn disposable_home_trash_round_trip_and_refusals() {
        const CHILD: &str = "WANDERER_TRASH_CORE_CHILD";
        const FIXTURE: &str = "WANDERER_TRASH_CORE_FIXTURE";
        if std::env::var_os(CHILD).is_some() {
            let home = PathBuf::from(std::env::var_os(FIXTURE).unwrap());
            exercise_in_child(&home);
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let data_home = home.path().join(".local/share");
        fs::create_dir_all(data_home.join("Trash/files")).unwrap();
        fs::create_dir(data_home.join("Trash/info")).unwrap();
        fs::set_permissions(data_home.join("Trash"), fs::Permissions::from_mode(0o700)).unwrap();
        let run = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "trash_core::tests::disposable_home_trash_round_trip_and_refusals",
                "--nocapture",
            ])
            .env("HOME", home.path())
            .env("XDG_DATA_HOME", &data_home)
            .env(CHILD, "1")
            .env(FIXTURE, home.path())
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    fn exercise_in_child(home: &Path) {
        let data_home = home.join(".local/share");
        let trash = data_home.join("Trash");
        let files = trash.join("files");
        let info = trash.join("info");
        let from = home.join("From");
        fs::create_dir(&from).unwrap();

        let source = from.join("fictional élan.txt");
        fs::write(&source, b"synthetic trash bytes").unwrap();
        trash_regular_file(&source).unwrap();
        assert!(!source.exists());
        let record = fs::read_dir(&info).unwrap().next().unwrap().unwrap().path();
        let text = fs::read_to_string(&record).unwrap();
        assert!(text.contains("Path="));
        assert!(text.contains("fictional%20%C3%A9lan.txt"));
        let trashed = files.join(record.file_stem().unwrap());
        assert_eq!(fs::read(&trashed).unwrap(), b"synthetic trash bytes");
        assert!(trash_regular_file(&trashed).is_err());

        let restore: Vec<_> = trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|item| item.original_path() == source)
            .collect();
        assert_eq!(restore.len(), 1);
        trash::os_limited::restore_all(restore).unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"synthetic trash bytes");

        let hidden = data_home.join("TrashHidden");
        fs::rename(&trash, &hidden).unwrap();
        assert_eq!(
            trash_regular_file(&source).unwrap_err(),
            "System Trash is unavailable"
        );
        assert_eq!(fs::read(&source).unwrap(), b"synthetic trash bytes");
        symlink(&hidden, &trash).unwrap();
        assert!(trash_regular_file(&source).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"synthetic trash bytes");
        fs::remove_file(&trash).unwrap();
        fs::rename(&hidden, &trash).unwrap();

        fs::set_permissions(&files, fs::Permissions::from_mode(0o500)).unwrap();
        assert!(trash_regular_file(&source).is_err());
        fs::set_permissions(&files, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"synthetic trash bytes");
        assert_eq!(fs::read_dir(&info).unwrap().count(), 0);

        let linked = from.join("linked.txt");
        symlink(&source, &linked).unwrap();
        assert_eq!(
            trash_regular_file(&linked).unwrap_err(),
            "Choose a regular file, not a link or folder"
        );
        assert_eq!(
            trash_regular_file(&from).unwrap_err(),
            "Choose a regular file, not a link or folder"
        );
        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("outside.txt");
        fs::write(&outside_file, b"outside").unwrap();
        assert_eq!(
            trash_regular_file(&outside_file).unwrap_err(),
            "Choose a file inside your home folder"
        );
        assert_eq!(fs::read(&outside_file).unwrap(), b"outside");
        assert_eq!(fs::read(&source).unwrap(), b"synthetic trash bytes");
    }
}
