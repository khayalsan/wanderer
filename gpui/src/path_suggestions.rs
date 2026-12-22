//! Suggest direct children of the same checked parent Edit Path would open.
//! These are draft strings, not path receipts or permission to navigate.

use std::{
    fs::{self, DirEntry, ReadDir},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_ENTRIES: usize = 512;
const MAX_SUGGESTIONS: usize = 8;
const MAX_DRAFT_BYTES: usize = 4096;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Suggestion {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Eq, PartialEq)]
struct Draft<'a> {
    prefix: &'a str,
    fragment: &'a str,
}

impl<'a> Draft<'a> {
    fn split(value: &'a str, windows: bool) -> Option<Self> {
        if value.len() > MAX_DRAFT_BYTES || value.chars().any(char::is_control) {
            return None;
        }
        let split = value
            .rfind(|ch| ch == '/' || (windows && ch == '\\'))
            .map_or(0, |at| at + 1);
        let (prefix, fragment) = value.split_at(split);
        if prefix.is_empty() && windows && fragment.contains(':') {
            return None; // Drive-relative input is not a checked base.
        }
        Some(Self { prefix, fragment })
    }
}

pub fn suggest(
    home: &Path,
    base: &Path,
    value: &str,
    canceled: &AtomicBool,
) -> Result<Vec<Suggestion>, String> {
    let Some(draft) = Draft::split(value, cfg!(target_os = "windows")) else {
        return Ok(Vec::new());
    };
    if canceled.load(Ordering::Acquire) {
        return Ok(Vec::new());
    }
    open_parent(home, base, &draft, canceled)
}

fn collect(
    entries: ReadDir,
    draft: &Draft<'_>,
    canceled: &AtomicBool,
) -> Result<Vec<Suggestion>, String> {
    // A streaming bounded scan preserves real name spelling and avoids
    // allocating a full directory listing or walking any child.
    let fragment = draft.fragment.to_lowercase();
    let mut picked: Vec<(String, Suggestion)> = Vec::with_capacity(MAX_SUGGESTIONS);
    let mut entries = entries.take(MAX_ENTRIES);
    while !canceled.load(Ordering::Acquire) {
        let Some(entry) = entries.next() else {
            break;
        };
        let entry = entry.map_err(|_| "Could not read folder suggestions")?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == draft.fragment || name.chars().any(char::is_control) {
            continue;
        }
        let key = name.to_lowercase();
        if !key.starts_with(&fragment)
            || (name.starts_with('.') && !draft.fragment.starts_with('.'))
            || !folder_candidate(&entry, &name)
        {
            continue;
        }
        let index = picked.partition_point(|(earlier, row)| {
            (earlier.as_str(), row.name.as_str()) < (key.as_str(), name.as_str())
        });
        if index == MAX_SUGGESTIONS {
            continue;
        }
        if picked.len() == MAX_SUGGESTIONS {
            picked.pop();
        }
        let value = format!("{}{name}", draft.prefix);
        picked.insert(index, (key, Suggestion { name, value }));
    }
    Ok(if canceled.load(Ordering::Acquire) {
        Vec::new()
    } else {
        picked.into_iter().map(|(_, item)| item).collect()
    })
}

#[cfg(target_os = "linux")]
fn open_parent(
    home: &Path,
    base: &Path,
    draft: &Draft<'_>,
    canceled: &AtomicBool,
) -> Result<Vec<Suggestion>, String> {
    use crate::workspace_paths_linux as paths;
    use std::os::fd::AsRawFd;

    let target = if draft.prefix.is_empty() {
        paths::resolve(
            home,
            base,
            base.to_str().ok_or("The current folder is unavailable")?,
        )?
    } else {
        paths::resolve(home, base, draft.prefix)?
    };
    if canceled.load(Ordering::Acquire) {
        return Ok(Vec::new());
    }
    let directory = paths::directory(&target.identity)?;
    paths::checked_path(&directory, &target.identity)?;
    // Suggestions are limited to the ordinary local filesystem policy.
    // This doesn't change what a user may explicitly type and open.
    paths::verify_write_directory(&directory, &target.identity)?;
    let entries = fs::read_dir(format!("/proc/self/fd/{}", directory.as_raw_fd()))
        .map_err(|_| "Could not read folder suggestions")?;
    let result = collect(entries, draft, canceled)?;
    paths::checked_path(&directory, &target.identity)?;
    Ok(result)
}

#[cfg(target_os = "windows")]
fn open_parent(
    home: &Path,
    base: &Path,
    draft: &Draft<'_>,
    canceled: &AtomicBool,
) -> Result<Vec<Suggestion>, String> {
    use crate::workspace_paths_windows as paths;

    let target = if draft.prefix.is_empty() {
        paths::resolve_folder_path(
            home,
            base,
            base.to_str().ok_or("The current folder is unavailable")?,
        )?
    } else {
        paths::resolve_folder_path(home, base, draft.prefix)?
    };
    if canceled.load(Ordering::Acquire) {
        return Ok(Vec::new());
    }
    let folder = paths::local_scope(&target.identity)?;
    if folder.identity() != target.identity {
        return Err("The suggestion folder changed".into());
    }
    let entries =
        fs::read_dir(folder.io_path()).map_err(|_| "Could not read folder suggestions")?;
    let result = collect(entries, draft, canceled)?;
    folder.verify_drive_mapping()?;
    Ok(result)
}

#[cfg(target_os = "linux")]
fn folder_candidate(entry: &DirEntry, _name: &str) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_dir())
}

#[cfg(target_os = "windows")]
fn folder_candidate(entry: &DirEntry, name: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    };

    // DirEntry metadata does not follow symlinks. Exclude all reparse entries
    // (including junctions and mount points) like checked workspace listing.
    crate::workspace_paths_windows::check_component(name).is_ok()
        && entry.metadata().is_ok_and(|metadata| {
            let attributes = metadata.file_attributes();
            attributes & FILE_ATTRIBUTE_DIRECTORY != 0
                && attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_HIDDEN) == 0
        })
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn open_parent(
    _: &Path,
    _: &Path,
    _: &Draft<'_>,
    _: &AtomicBool,
) -> Result<Vec<Suggestion>, String> {
    Ok(Vec::new())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn folder_candidate(_: &DirEntry, _: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_literal_platform_path_spelling() {
        for (text, windows, prefix, fragment) in [
            ("", false, "", ""),
            ("~/Wor", false, "~/", "Wor"),
            ("/Lo", false, "/", "Lo"),
            ("/a/b/", false, "/a/b/", ""),
            (r"slash\name", false, "", r"slash\name"),
            (r"C:\Wor", true, "C:\\", "Wor"),
            ("D:/Studio//Wor", true, "D:/Studio//", "Wor"),
            (r"\\?\D:\A\Wor", true, "\\\\?\\D:\\A\\", "Wor"),
        ] {
            assert_eq!(
                Draft::split(text, windows),
                Some(Draft { prefix, fragment })
            );
        }
        assert_eq!(Draft::split("D:Work", true), None);
        assert_eq!(Draft::split("bad\nname", false), None);
        assert!(Draft::split(&"x".repeat(MAX_DRAFT_BYTES + 1), false).is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn suggestions_are_direct_checked_folders_with_relative_and_home_spelling() {
        use std::os::unix::fs::symlink;
        let fixture = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(fixture.path()).unwrap();
        let base = home.join("Studio");
        fs::create_dir_all(base.join("Drafting notes").join("Draft Grandchild")).unwrap();
        fs::create_dir(base.join("draft")).unwrap();
        fs::create_dir(base.join(".draft private")).unwrap();
        fs::create_dir(base.join(r"draft\folder")).unwrap();
        fs::write(base.join("draft a file"), b"fixture").unwrap();
        symlink(base.join("draft"), base.join("draft a link")).unwrap();
        symlink(&base, home.join("Alias")).unwrap();
        let cancel = AtomicBool::new(false);
        let hints = suggest(&home, &base, "draft", &cancel).unwrap();
        let names: Vec<_> = hints.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, [r"draft\folder", "Drafting notes"]);
        let choices = suggest(&home, &base, "~/Studio/dra", &cancel).unwrap();
        assert_eq!(choices[0].value, "~/Studio/draft");
        assert_eq!(
            suggest(&home, &base, ".dra", &cancel).unwrap()[0].value,
            ".draft private"
        );
        assert!(suggest(&home, &base, "~/Alias/d", &cancel).is_err());
        assert!(suggest(&home, &base, "/proc/se", &cancel).is_err());
        cancel.store(true, Ordering::Release);
        assert!(suggest(&home, &base, "draft", &cancel).unwrap().is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn shows_only_the_best_eight_within_the_bounded_stream() {
        let fixture = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(fixture.path()).unwrap();
        for index in (0..80).rev() {
            fs::create_dir(home.join(format!("Candidate {index:02}"))).unwrap();
        }
        let items = suggest(&home, &home, "can", &AtomicBool::new(false)).unwrap();
        assert_eq!(items.len(), MAX_SUGGESTIONS);
        assert_eq!(items[0].name, "Candidate 00");
        assert_eq!(items[7].name, "Candidate 07");
    }
}
