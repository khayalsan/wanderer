//! Bounded logical byte totals from checked local directory handles.
//! Never follows links, crosses mounts, reads file contents, or schedules its own scan.

use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const DEPTH: usize = 64;
const ENTRIES: u32 = 100_000;
const DEADLINE: Duration = Duration::from_secs(4);
const VOLUME_ROOT: &str = "Automatic sizes are unavailable for drive or mount roots.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Explicit,
    BelowVolumeRoot,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Total {
    pub bytes: u128,
    pub skipped: u32,
    pub limited: bool,
}

impl Total {
    pub fn complete(self) -> bool {
        self.skipped == 0 && !self.limited
    }
    fn skip(&mut self) {
        self.skipped = self.skipped.saturating_add(1);
    }
    fn add(&mut self, bytes: u64) {
        self.bytes += u128::from(bytes);
    }
    fn merge(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.skipped = self.skipped.saturating_add(other.skipped);
        self.limited |= other.limited;
    }
}

struct Budget<'a> {
    start: Instant,
    visited: u32,
    cancelled: &'a AtomicBool,
}
impl Budget<'_> {
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    fn allow(&mut self, depth: usize) -> bool {
        if self.cancelled()
            || depth > DEPTH
            || self.visited >= ENTRIES
            || self.start.elapsed() >= DEADLINE
        {
            return false;
        }
        self.visited += 1;
        true
    }
}

fn skip_internal(name: &str) -> bool {
    name.strip_prefix(".wanderer-").is_some_and(|rest| {
        ["drop-", "recovery", "staging", "batch-receipts", "undo-"]
            .iter()
            .any(|prefix| rest.starts_with(*prefix))
    })
}

pub fn measure(path: &Path, cancelled: &AtomicBool) -> Result<Total, String> {
    measure_scoped(path, cancelled, Scope::Explicit)
}

/// Same bounded traversal, but automatically selected volumes aren't crawled.
pub fn measure_selected(path: &Path, cancelled: &AtomicBool) -> Result<Total, String> {
    measure_scoped(path, cancelled, Scope::BelowVolumeRoot)
}

fn measure_scoped(path: &Path, cancelled: &AtomicBool, scope: Scope) -> Result<Total, String> {
    let mut budget = Budget {
        start: Instant::now(),
        visited: 0,
        cancelled,
    };
    if budget.cancelled() {
        return Err("Folder size calculation stopped".into());
    }
    if scope == Scope::BelowVolumeRoot && path.parent().is_none() {
        return Err(VOLUME_ROOT.into());
    }
    let result = platform::total(path, &mut budget, scope);
    if budget.cancelled() {
        return Err("Folder size calculation stopped".into());
    }
    result
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use crate::{
        search_linux::{checked_root, key, mount_id, open_item, read_names},
        workspace_paths_linux::checked_path,
    };
    use std::fs::File;

    fn walk(
        path: &Path,
        directory: &File,
        depth: usize,
        budget: &mut Budget<'_>,
    ) -> Result<Total, String> {
        let mut amount = Total::default();
        let names = read_names(directory).map_err(|_| "This folder could not be read")?;
        for entry in names {
            if !budget.allow(depth) {
                amount.limited = true;
                break;
            }
            let Ok(entry) = entry else {
                amount.skip();
                continue;
            };
            let name = entry.file_name();
            if name.to_str().is_some_and(skip_internal) {
                amount.skip();
                continue;
            }
            let Ok(child) = open_item(directory, &name) else {
                amount.skip();
                continue;
            };
            let Ok(metadata) = child.metadata() else {
                amount.skip();
                continue;
            };
            if metadata.is_file() {
                amount.add(metadata.len());
            } else if metadata.is_dir() {
                let next = path.join(name);
                if checked_path(&child, &next).is_err() {
                    amount.skip();
                    continue;
                }
                match walk(&next, &child, depth + 1, budget) {
                    Ok(result) if checked_path(&child, &next).is_ok() => amount.merge(result),
                    _ => amount.skip(),
                }
            } else {
                amount.skip();
            }
        }
        Ok(amount)
    }

    pub(super) fn total(
        path: &Path,
        budget: &mut Budget<'_>,
        scope: Scope,
    ) -> Result<Total, String> {
        let source = path.to_str().ok_or("Folder path is unavailable")?;
        let (_, held) = checked_root(source)?;
        let identity = key(&held).map_err(|_| "Folder identity is unavailable")?;
        let mount = mount_id(&held)?;
        if scope == Scope::BelowVolumeRoot {
            let parent = path.parent().and_then(Path::to_str).ok_or(VOLUME_ROOT)?;
            let (_, held_parent) = checked_root(parent)?;
            if mount_id(&held_parent)? != mount {
                return Err(VOLUME_ROOT.into());
            }
        }
        let amount = walk(path, &held, 0, budget)?;
        let (_, now) = checked_root(source)?;
        if key(&now).ok() != Some(identity)
            || mount_id(&now)? != mount
            || checked_path(&held, path).is_err()
        {
            return Err("The folder changed while calculating its size".into());
        }
        Ok(amount)
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use crate::{
        search_windows::{directory_entries, open_checked, still_at},
        workspace_paths_windows::{check_component, local_scope},
    };
    use std::fs::File;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    };

    fn walk(
        path: &Path,
        file: &File,
        depth: usize,
        scratch: &mut [u16],
        budget: &mut Budget<'_>,
    ) -> Result<Total, String> {
        let mut amount = Total::default();
        let list = directory_entries(file, None, |raw, attrs, bytes| {
            if matches!(raw, [b'.', 0] | [b'.', 0, b'.', 0]) {
                return true;
            }
            if !budget.allow(depth) {
                amount.limited = true;
                return false;
            }
            if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                amount.skip();
                return true;
            }
            let units = raw
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>();
            let Ok(name) = String::from_utf16(&units) else {
                amount.skip();
                return true;
            };
            if skip_internal(&name.to_ascii_lowercase()) || check_component(&name).is_err() {
                amount.skip();
                return true;
            }
            if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                let child_path = path.join(name);
                let Ok(child) = open_checked(&child_path, true, true, scratch) else {
                    amount.skip();
                    return true;
                };
                match walk(&child_path, &child, depth + 1, scratch, budget) {
                    Ok(total) if still_at(&child, &child_path, scratch) => amount.merge(total),
                    _ => amount.skip(),
                }
            } else if let Ok(bytes) = u64::try_from(bytes) {
                amount.add(bytes);
            } else {
                amount.skip();
            }
            true
        });
        list.map_err(|_| "This folder could not be read")?;
        Ok(amount)
    }

    pub(super) fn total(
        input: &Path,
        budget: &mut Budget<'_>,
        request: Scope,
    ) -> Result<Total, String> {
        let scope = local_scope(input)?;
        if request == Scope::BelowVolumeRoot && scope.identity() == scope.drive_root() {
            return Err(VOLUME_ROOT.into());
        }
        let native = scope.io_path();
        let mut scratch = vec![0; 32768];
        let file = open_checked(&native, true, true, &mut scratch)
            .map_err(|_| "This folder could not be opened")?;
        let amount = walk(&native, &file, 0, &mut scratch, budget)?;
        if !still_at(&file, &native, &mut scratch) {
            return Err("The folder changed while calculating its size".into());
        }
        scope.verify_drive_mapping()?;
        Ok(amount)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod platform {
    use super::*;
    pub(super) fn total(_: &Path, _: &mut Budget<'_>, _: Scope) -> Result<Total, String> {
        Err("Folder sizes are unavailable on this platform".into())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn automatic_scope_counts_a_selected_subfolder_but_does_not_walk_volume_root() {
        let root = tempfile::tempdir().unwrap();
        let selected = root.path().join("ordinary");
        fs::create_dir(&selected).unwrap();
        fs::write(selected.join("test.txt"), b"12345").unwrap();
        fs::write(root.path().join("not selected.txt"), b"67890").unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(measure_selected(&selected, &cancel).unwrap().bytes, 5);
        assert_eq!(
            measure_selected(Path::new("/"), &cancel).unwrap_err(),
            VOLUME_ROOT
        );
        // Existing fixture and manual mode still count the requested root.
        assert_eq!(measure(root.path(), &cancel).unwrap().bytes, 10);
    }

    #[test]
    fn counts_logical_bytes_recursively_and_marks_refusals_incomplete() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(root.path().join("one.txt"), b"1234").unwrap();
        fs::write(nested.join("two.txt"), b"123").unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            measure(root.path(), &cancel).unwrap(),
            Total {
                bytes: 7,
                skipped: 0,
                limited: false
            }
        );
        symlink("/proc", nested.join("ignored-link")).unwrap();
        fs::write(root.path().join(".wanderer-staging"), b"temp").unwrap();
        let checked = measure(root.path(), &cancel).unwrap();
        assert_eq!(checked.bytes, 7);
        assert_eq!(checked.skipped, 2);
        assert!(!checked.complete());
        cancel.store(true, Ordering::Relaxed);
        assert!(measure(root.path(), &cancel).is_err());
    }
}

#[cfg(target_os = "linux")]
#[path = "folder_usage_pane_linux.rs"]
mod pane_linux;

#[cfg(target_os = "linux")]
pub use pane_linux::{
    ChildMeasurement, GroupFailure, GroupLimit, GroupMeasurement, PartialReasons, Unavailable,
    measure_pane,
};
