//! Read-only path resolution for a future editable Path Bar and saved Places.
//! Canonical identity is kept separate from the path a person sees.
use std::path::{Path, PathBuf};

use crate::filesystem;

pub struct Ancestor {
    pub label: String,
    pub path: PathBuf,
}

pub struct FolderTarget {
    pub identity: PathBuf,
    pub display_path: String,
    pub ancestors: Vec<Ancestor>,
}

pub fn describe(root: &Path, requested: &Path) -> Result<FolderTarget, String> {
    let identity = filesystem::scoped_path(root, requested)?;
    if !identity.is_dir() { return Err("This path is not a folder".into()); }
    let relative = identity.strip_prefix(root)
        .map_err(|_| "Wanderer only browses folders in your home directory")?;
    let mut ancestors = vec![Ancestor { label: "Home".into(), path: root.to_path_buf() }];
    let mut current = root.to_path_buf();
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else {
            return Err("This folder path is unavailable".into());
        };
        current.push(name);
        ancestors.push(Ancestor { label: name.to_string_lossy().into_owned(), path: current.clone() });
    }
    Ok(FolderTarget { display_path: display_path(&identity), identity, ancestors })
}

pub fn resolve_input(root: &Path, base: &Path, input: &str) -> Result<FolderTarget, String> {
    if input.trim().is_empty() { return Err("Enter a folder path".into()); }
    let base = filesystem::scoped_path(root, base)?;
    let requested = if input == "~" { root.to_path_buf() }
        else if let Some(tail) = input.strip_prefix("~/") { root.join(tail) }
        else if cfg!(windows) && input.starts_with("~\\") { root.join(&input[2..]) }
        else {
            let parsed = Path::new(input);
            #[cfg(windows)]
            {
                use std::path::Component;
                // `C:folder` depends on process drive state; `\folder` depends on
                // the current drive. Neither is a stable navigation target.
                if !parsed.is_absolute() && (parsed.has_root() || parsed.components().any(|part| matches!(part, Component::Prefix(_)))) {
                    return Err("Use a full drive path or a folder relative to the current location".into());
                }
            }
            if parsed.is_absolute() { parsed.to_path_buf() } else { base.join(parsed) }
        };
    describe(root, &requested)
}

#[cfg(windows)]
fn display_path(path: &Path) -> String {
    let identity = path.to_string_lossy();
    if let Some(unc) = identity.strip_prefix(r"\\?\UNC\") { return format!(r"\\{unc}"); }
    if let Some(drive) = identity.strip_prefix(r"\\?\") {
        let bytes = drive.as_bytes();
        if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
            return drive.to_owned();
        }
    }
    identity.into_owned()
}

#[cfg(not(windows))]
fn display_path(path: &Path) -> String { path.to_string_lossy().into_owned() }

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn ancestors_and_missing_saved_pin_preserve_current_folder() {
        let temp = std::env::temp_dir().join(format!("wanderer-path-model-{}", std::process::id()));
        let root_path = temp.join("synthetic home");
        let nested = root_path.join("Projects").join("Studio");
        fs::create_dir_all(&nested).unwrap();
        let root = fs::canonicalize(&root_path).unwrap();
        let current = resolve_input(&root, &root, "Projects/Studio").unwrap();
        assert_eq!(current.ancestors.iter().map(|item| item.label.as_str()).collect::<Vec<_>>(), ["Home", "Projects", "Studio"]);
        assert_eq!(current.ancestors.last().unwrap().path, current.identity);
        assert_eq!(resolve_input(&root, &current.identity, "~").unwrap().identity, root);
        assert!(resolve_input(&root, &root, "").is_err());
        assert!(resolve_input(&root, &root, "../").is_err());
        let regular = root.join("note.txt");
        fs::write(&regular, "fixture").unwrap();
        assert!(resolve_input(&root, &root, "note.txt").is_err());
        let saved_pin = current.identity.clone();
        fs::remove_dir_all(&nested).unwrap();
        assert!(describe(&root, &saved_pin).is_err());
        assert_eq!(fs::canonicalize(&root).unwrap(), root); // caller's active location stays valid
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn backslash_is_a_literal_linux_folder_name() {
        let temp = std::env::temp_dir().join(format!("wanderer-literal-path-{}", std::process::id()));
        let path = temp.join(r"Client\Archive");
        fs::create_dir_all(&path).unwrap();
        let root = fs::canonicalize(&temp).unwrap();
        let target = resolve_input(&root, &root, r"Client\Archive").unwrap();
        assert_eq!(target.identity, path);
        assert_eq!(target.ancestors.len(), 2);
        assert_eq!(target.ancestors[1].label, r"Client\Archive");
        let spaced = temp.join(" Leading ");
        fs::create_dir(&spaced).unwrap();
        assert_eq!(resolve_input(&root, &root, " Leading ").unwrap().identity, spaced);
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_display_and_drive_relative_rules() {
        let temp = std::env::temp_dir().join(format!("Wanderer Path Fixture {}", std::process::id()));
        let path = temp.join("Client Archive");
        fs::create_dir_all(&path).unwrap();
        let root = fs::canonicalize(&temp).unwrap();
        let target = resolve_input(&root, &root, "Client Archive").unwrap();
        assert!(target.display_path.contains("Client Archive"));
        assert!(!target.display_path.starts_with(r"\\?\"));
        assert_eq!(target.ancestors[1].label, "Client Archive");
        assert!(resolve_input(&root, &root, r"C:Client Archive").is_err());
        assert!(resolve_input(&root, &root, r"\Client Archive").is_err());
        assert!(resolve_input(&root, &root, r"D:\outside").is_err());
        fs::remove_dir_all(temp).unwrap();
    }
}
