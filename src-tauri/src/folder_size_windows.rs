//! Count logical file bytes using metadata from checked Windows directories.
use crate::{
    external_drop_windows::open_folder_for_size,
    folder_search_windows::{directory_entries, open_size_root, still_at},
    folder_size::{Total, check_cancelled, staging_name},
    operation_windows_io::{folder_id, inspect},
    workspace_paths_windows::{check_component, local_scope},
};
use std::{fs::File, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT};

fn scan_directory(directory: &File, total: &mut Total, root: bool, cancelled: &AtomicBool) -> Result<Vec<String>, String> {
    check_cancelled(cancelled)?;
    let mut children = Vec::new();
    let mut overflow = None;
    let mut read_a_row = false;
    let scanned = directory_entries(directory, None, |name, attributes, bytes| {
        if cancelled.load(Ordering::Relaxed) { return false; }
        read_a_row = true;
        if matches!(name, [b'.', 0] | [b'.', 0, b'.', 0]) { return true; }
        // Directory metadata comes from the held folder, not an open by a
        // possibly redirected file name. Don't count or follow reparse points.
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            total.skip();
            return true;
        }
        let units: Vec<_> = name.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        let Ok(name) = String::from_utf16(&units) else { total.skip(); return true; };
        if staging_name(&name.to_ascii_lowercase()) {
            total.skip();
            return true;
        }
        if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            if check_component(&name).is_ok() {
                children.push(name);
            } else {
                total.skip();
            }
        } else if let Ok(bytes) = u64::try_from(bytes) {
            if let Err(error) = total.add(bytes) { overflow = Some(error); return false; }
        } else {
            total.skip();
        }
        true
    });
    check_cancelled(cancelled)?;
    if let Some(error) = overflow { return Err(error); }
    if scanned.is_err() {
        if root && !read_a_row { return Err("This folder could not be read".into()); }
        total.skip();
    }
    Ok(children)
}

struct Frame {
    directory: File,
    path: PathBuf,
    children: std::vec::IntoIter<String>,
    total: Total,
}

impl Frame {
    fn read(directory: File, path: PathBuf, root: bool, cancelled: &AtomicBool) -> Result<Self, String> {
        let mut total = Total::default();
        let children = scan_directory(&directory, &mut total, root, cancelled)?.into_iter();
        Ok(Self { directory, path, children, total })
    }
}

pub(super) fn scan(value: &str, cancelled: &AtomicBool) -> Result<Total, String> {
    check_cancelled(cancelled)?;
    let input = Path::new(value);
    let changed = "The folder changed while calculating its size";
    let mut scratch = vec![0u16; 32_768];
    // Temporarily hold the canonical ancestors while opening the root; the
    // traversal itself uses rename/delete-sharing handles, not these pins.
    let (root, path, identity) = {
        let scope = local_scope(input)?;
        let path = scope.io_path();
        let root = open_size_root(&path, &mut scratch).map_err(|_| "This folder could not be read")?;
        let identity = inspect(&root, &path, scope.volume_root(), true)?.identity;
        (root, path, identity)
    };
    let mut stack = vec![Frame::read(root, path, true, cancelled)?];
    loop {
        check_cancelled(cancelled)?;
        let frame = stack.last_mut().expect("a folder is being counted");
        if let Some(name) = frame.children.next() {
            let path = frame.path.join(&name);
            match open_folder_for_size(&frame.directory, &name) {
                Ok(directory) if still_at(&directory, &path, &mut scratch) => {
                    stack.push(Frame::read(directory, path, false, cancelled)?);
                }
                _ => frame.total.skip(),
            }
            continue;
        }
        let done = stack.pop().expect("a folder was counted");
        if let Some(parent) = stack.last_mut() {
            if still_at(&done.directory, &done.path, &mut scratch) {
                parent.total.merge(done.total)?;
            } else {
                parent.total.skip();
            }
            continue;
        }
        let current = local_scope(input).map_err(|_| changed)?;
        if current.io_path() != done.path || !still_at(&done.directory, &done.path, &mut scratch)
            || !folder_id(&current).is_ok_and(|now| now.same_object(&identity))
        {
            return Err(changed.into());
        }
        current.verify_drive_mapping()?;
        return Ok(done.total);
    }
}
