use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub struct Entry {
    pub name: String,
    pub path: String,
    pub kind: &'static str,
    pub size: Option<u64>,
    pub modified: Option<u64>,
    pub hidden: bool,
}

pub struct Folder {
    pub path: String,
    pub name: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
}

pub fn home() -> Result<PathBuf, String> {
    let value = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or("Home folder is unavailable")?;
    fs::canonicalize(value).map_err(|_| "Home folder is unavailable".into())
}

pub fn scoped_path(root: &Path, requested: &Path) -> Result<PathBuf, String> {
    let resolved = fs::canonicalize(requested).map_err(|error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Permission denied for this folder".to_string(),
        _ => "This folder is no longer available".to_string(),
    })?;
    if !resolved.starts_with(root) {
        return Err("Wanderer only browses folders in your home directory".into());
    }
    if !resolved.is_dir() {
        return Err("This item is not a folder".into());
    }
    Ok(resolved)
}

pub fn browse(root: &Path, requested: &Path) -> Result<Folder, String> {
    let path = scoped_path(root, requested)?;
    let iterator = fs::read_dir(&path).map_err(|error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Permission denied for this folder".to_string(),
        _ => "This folder could not be opened".to_string(),
    })?;
    let mut entries = Vec::new();
    for item in iterator {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(metadata) = fs::symlink_metadata(item.path()) else {
            continue;
        };
        let kind = if metadata.file_type().is_symlink() {
            "link"
        } else if metadata.is_dir() {
            "folder"
        } else {
            "file"
        };
        entries.push(Entry {
            hidden: name.starts_with('.'),
            name,
            path: item.path().to_string_lossy().into_owned(),
            kind,
            size: metadata.is_file().then_some(metadata.len()),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|value| value.as_secs()),
        });
    }
    entries.sort_by(|a, b| {
        (a.kind != "folder", a.name.to_lowercase())
            .cmp(&(b.kind != "folder", b.name.to_lowercase()))
    });
    Ok(Folder {
        name: path
            .file_name()
            .map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Home".into()),
        parent: (path != root)
            .then(|| path.parent().unwrap_or(root).to_string_lossy().into_owned()),
        path: path.to_string_lossy().into_owned(),
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_synthetic_files_and_blocks_escape() {
        let root = std::env::temp_dir().join(format!("wanderer-test-{}", std::process::id()));
        let nested = root.join("Studio");
        fs::create_dir_all(&nested).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let nested = root.join("Studio");
        fs::write(nested.join("notes.txt"), b"fixture").unwrap();
        fs::write(nested.join(".hidden"), b"x").unwrap();
        let found = browse(&root, &nested).unwrap();
        assert_eq!(found.entries.len(), 2);
        assert_eq!(found.entries[0].name, ".hidden");
        assert!(found.entries[0].hidden);
        assert_eq!(found.entries[1].size, Some(7));
        assert_eq!(
            found.parent.as_deref(),
            Some(root.to_string_lossy().as_ref())
        );
        assert!(scoped_path(&root, root.parent().unwrap()).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlink_outside_scope_is_not_followed() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("wanderer-link-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        symlink(root.parent().unwrap(), root.join("outside")).unwrap();
        let found = browse(&root, &root).unwrap();
        assert_eq!(found.entries[0].kind, "link");
        assert!(scoped_path(&root, &root.join("outside")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
