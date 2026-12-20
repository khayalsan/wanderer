//! Count logical file bytes below a checked Linux directory.
use crate::{
    folder_search_linux::{checked_root, key, open_item, read_names},
    folder_size::{Total, check_cancelled, staging_name},
    operation_linux_io::mount_id,
    workspace_paths_linux as paths,
};
use std::{fs::{File, ReadDir}, path::PathBuf, sync::atomic::AtomicBool};

struct Frame {
    path: PathBuf,
    directory: File,
    entries: ReadDir,
    total: Total,
}

pub(super) fn scan(value: &str, cancelled: &AtomicBool) -> Result<Total, String> {
    check_cancelled(cancelled)?;
    let (path, root) = checked_root(value)?;
    let changed = "The folder changed while calculating its size";
    let root_key = key(&root).map_err(|_| changed)?;
    let mount = mount_id(&root)?;
    let entries = read_names(&root).map_err(|_| "This folder could not be read")?;
    let mut stack = vec![Frame { path, directory: root, entries, total: Total::default() }];
    loop {
        check_cancelled(cancelled)?;
        let frame = stack.last_mut().expect("a folder is being counted");
        let Some(entry) = frame.entries.next() else {
            let done = stack.pop().expect("a folder was counted");
            if let Some(parent) = stack.last_mut() {
                if paths::checked_path(&done.directory, &done.path).is_ok() {
                    parent.total.merge(done.total)?;
                } else {
                    // Don't include a subtree that moved out of its reviewed location.
                    parent.total.skip();
                }
                continue;
            }
            let (_, current) = checked_root(value).map_err(|_| changed)?;
            if key(&current).ok() != Some(root_key) || mount_id(&current)? != mount
                || paths::checked_path(&done.directory, &done.path).is_err()
            {
                return Err(changed.into());
            }
            return Ok(done.total);
        };
        let Ok(entry) = entry else { frame.total.skip(); continue; };
        let name = entry.file_name();
        if name.to_str().is_some_and(staging_name) {
            frame.total.skip();
            continue;
        }
        // openat2 with NO_XDEV and NO_SYMLINKS rejects mount points, links,
        // and races that would open a replacement through either.
        let Ok(opened) = open_item(&frame.directory, &name) else { frame.total.skip(); continue; };
        let Ok(metadata) = opened.metadata() else { frame.total.skip(); continue; };
        if metadata.is_file() {
            frame.total.add(metadata.len())?;
        } else if metadata.is_dir() {
            let path = frame.path.join(name);
            if paths::checked_path(&opened, &path).is_err() {
                frame.total.skip();
                continue;
            }
            let Ok(entries) = read_names(&opened) else { frame.total.skip(); continue; };
            stack.push(Frame { path, directory: opened, entries, total: Total::default() });
        } else {
            frame.total.skip();
        }
    }
}
