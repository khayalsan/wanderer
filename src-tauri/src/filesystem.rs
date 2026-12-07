use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub const MAX_PREVIEW_BYTES: u64 = 64 * 1024;

pub struct Preview {
    pub status: &'static str,
    pub text: Option<String>,
}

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

pub fn scoped_file(root: &Path, requested: &Path) -> Result<PathBuf, String> {
    let metadata = fs::symlink_metadata(requested).map_err(|error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Permission denied for this file".to_string(),
        _ => "This file is no longer available".to_string(),
    })?;
    if metadata.file_type().is_symlink() {
        return Err("Symbolic links cannot be opened or previewed".into());
    }
    let path = fs::canonicalize(requested).map_err(|_| "This file is no longer available")?;
    if !path.starts_with(root) {
        return Err("Wanderer only accesses files in your home directory".into());
    }
    if !metadata.is_file() {
        return Err("Choose a regular file".into());
    }
    Ok(path)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn preview(root: &Path, requested: &Path) -> Result<Preview, String> {
    let path = scoped_file(root, requested)?;
    preview_from(&path, || fs::File::open(&path).map_err(|error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Permission denied for this file".to_string(),
        _ => "This file could not be previewed".to_string(),
    }))
}

pub(crate) fn text_preview_supported(path: &Path) -> bool {
    let ext = extension(path);
    matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "csv"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "html"
            | "svg"
            | "css"
            | "js"
            | "ts"
            | "tsx"
            | "rs"
            | "py"
            | "sh"
            | "log"
    )
}

pub(crate) fn preview_from(path: &Path, open: impl FnOnce() -> Result<fs::File, String>) -> Result<Preview, String> {
    if !text_preview_supported(path) {
        return Ok(Preview { status: "unsupported", text: None });
    }
    let file = open()?;
    let mut bytes = Vec::new();
    file.take(MAX_PREVIEW_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "This file could not be previewed")?;
    let truncated = bytes.len() as u64 > MAX_PREVIEW_BYTES;
    if truncated {
        bytes.truncate(MAX_PREVIEW_BYTES as usize);
    }
    // A truncated prefix may end inside a UTF-8 codepoint. Drop only that
    // incomplete suffix; malformed bytes within the prefix remain unsupported.
    if truncated {
        if let Err(error) = std::str::from_utf8(&bytes) {
            if error.error_len().is_some() {
                return Ok(Preview {
                    status: "unsupported",
                    text: None,
                });
            }
            bytes.truncate(error.valid_up_to());
        }
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(Preview {
            status: "unsupported",
            text: None,
        });
    };
    if text
        .chars()
        .any(|ch| ch == '\0' || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')))
    {
        return Ok(Preview {
            status: "unsupported",
            text: None,
        });
    }
    Ok(Preview {
        status: if truncated { "truncated" } else { "text" },
        text: Some(text),
    })
}

pub fn openable_file(root: &Path, requested: &Path) -> Result<PathBuf, String> {
    let path = scoped_file(root, requested)?;
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(&path).map_err(|_| "This file is no longer available")?.permissions().mode()
    };
    #[cfg(not(unix))]
    let permissions = 0;
    check_external_open(&path, permissions)?;
    Ok(path)
}

pub(crate) fn check_external_open(path: &Path, permissions: u32) -> Result<(), String> {
    let ext = extension(path);
    if !matches!(
        ext.as_str(),
        "txt" | "md" | "csv" | "json" | "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
    ) {
        return Err("Wanderer cannot open this file type with another app".into());
    }
    if permissions & 0o111 != 0 {
        return Err("Executable files cannot be opened from Wanderer".into());
    }
    Ok(())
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

    #[test]
    fn previews_bounded_text_and_only_opens_allowed_regular_files() {
        let root = std::env::temp_dir().join(format!("wanderer-preview-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let note = root.join("notes élan & ideas.txt");
        let markup = "<script>alert('inert')</script>\n";
        fs::write(&note, markup).unwrap();
        let result = preview(&root, &note).unwrap();
        assert_eq!(result.status, "text");
        assert_eq!(result.text.as_deref(), Some(markup));
        assert_eq!(openable_file(&root, &note).unwrap(), note);

        let oversized = root.join("large.md");
        fs::write(&oversized, vec![b'a'; MAX_PREVIEW_BYTES as usize + 1]).unwrap();
        let excerpt = preview(&root, &oversized).unwrap();
        assert_eq!(excerpt.status, "truncated");
        assert_eq!(
            excerpt.text.as_deref().unwrap().len(),
            MAX_PREVIEW_BYTES as usize
        );
        let split = root.join("split.txt");
        let mut split_bytes = vec![b'a'; MAX_PREVIEW_BYTES as usize - 1];
        split_bytes.extend_from_slice("é continued".as_bytes());
        fs::write(&split, split_bytes).unwrap();
        let split_excerpt = preview(&root, &split).unwrap();
        assert_eq!(split_excerpt.status, "truncated");
        assert_eq!(
            split_excerpt.text.as_deref().unwrap().len(),
            MAX_PREVIEW_BYTES as usize - 1
        );
        let malformed = root.join("malformed.md");
        fs::write(&malformed, [b'a', 0xff, b'b']).unwrap();
        assert_eq!(preview(&root, &malformed).unwrap().status, "unsupported");
        let binary = root.join("raw.txt");
        fs::write(&binary, [0, 1, 2]).unwrap();
        assert_eq!(preview(&root, &binary).unwrap().status, "unsupported");
        let script = root.join("run.sh");
        fs::write(&script, b"#!/bin/sh\nexit 0\n").unwrap();
        assert!(openable_file(&root, &script).is_err());
        assert!(scoped_file(&root, root.parent().unwrap()).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = root.parent().unwrap().join(format!(
                "wanderer-outside-preview-{}.txt",
                std::process::id()
            ));
            fs::write(&outside, b"outside").unwrap();
            symlink(&outside, root.join("outside.txt")).unwrap();
            assert!(scoped_file(&root, &outside).is_err());
            assert!(scoped_file(&root, &root.join("outside.txt")).is_err());
            fs::remove_file(outside).unwrap();
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&note, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(openable_file(&root, &note).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
