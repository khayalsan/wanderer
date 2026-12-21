//! Directory-specific checked Windows operations for reviewed batches.
use crate::{
    external_drop_windows::checked_children,
    operation_journal::{Identity, Revision},
    operation_windows_handles::open_exact,
    workspace_paths_windows::LocalFolder,
};
pub(super) use crate::operation_windows_handles::{
    checked_name, file_name, folder_id, inspect, rename, requires_vacant,
};
use sha2::{Digest, Sha256};
use std::{fs::File, io, mem::size_of, os::windows::io::AsRawHandle, path::{Path, PathBuf}};
use windows_sys::Win32::Foundation::HANDLE;

const FILE_EA_INFORMATION: u32 = 7;

#[repr(C)]
struct RenameIoStatus {
    status_or_pointer: isize,
    information: usize,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationFile(file: HANDLE, io: *mut RenameIoStatus,
        information: *mut core::ffi::c_void, length: u32, class: u32) -> i32;
}

pub(super) const MAX_SUBTREE_ENTRIES: usize = 512;
const MAX_SUBTREE_DEPTH: usize = 24;

/// An exact ordinary folder open with FILE_LIST_DIRECTORY. Unlike a
/// traversal-only scope handle, this can prove the folder is empty.
pub(super) fn open_directory_slot(parent: &LocalFolder, name: &str, removing: bool) -> Result<(File, Identity), String> {
    checked_name(name)?;
    let path = parent.io_path().join(name);
    let file = open_exact(&path, removing, true)?;
    let identity = inspect(&file, &path, parent.volume_root(), true)?.identity;
    Ok((file, identity))
}

/// Windows rechecks that the directory is empty when marking this exact
/// handle for removal. Never use a recursive or path-based fallback.
pub(super) fn remove_empty_directory(folder: File) -> Result<(), String> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
        FILE_DISPOSITION_INFO_EX, FileDispositionInfoEx, SetFileInformationByHandle,
    };
    // An empty listing does not rule out extended attributes. If their
    // size cannot be checked, leave the directory in place.
    let mut status = RenameIoStatus { status_or_pointer: 0, information: 0 };
    let mut ea_size: u32 = 0;
    let queried = unsafe { NtQueryInformationFile(folder.as_raw_handle(), &mut status,
        (&mut ea_size as *mut u32).cast(), size_of::<u32>() as u32, FILE_EA_INFORMATION) };
    if queried != 0 || status.information != size_of::<u32>() || ea_size != 0 {
        return Err("Source folder has extended attributes or they could not be checked".into());
    }
    let disposition = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    };
    let removed = unsafe {
        SetFileInformationByHandle(folder.as_raw_handle(), FileDispositionInfoEx,
            (&disposition as *const FILE_DISPOSITION_INFO_EX).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32)
    };
    if removed == 0 { return Err(io::Error::last_os_error().to_string()); }
    drop(folder);
    Ok(())
}

/// Subtree metadata is inspected only through held slots (none is a reparse
/// point). This protects ordinary user changes without reading/copying bytes.
fn hash_tree(folder: &File, path: &Path, volume: &Path, depth: usize, left: &mut usize, hash: &mut Sha256) -> Result<(), String> {
    if depth > MAX_SUBTREE_DEPTH { return Err("This folder is too deeply nested to move with Undo".into()); }
    let initial = inspect(folder, path, volume, true)?;
    let mut entries = checked_children(folder, *left, true)?;
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    hash.update((entries.len() as u64).to_le_bytes());
    for (name, directory) in entries {
        *left = (*left).checked_sub(1).ok_or("This folder is too large to move with Undo")?;
        checked_name(&name)?;
        let child_path = path.join(&name);
        // Ancestors, including folder, remain held until this child is inspected.
        let child = open_exact(&child_path, false, directory)?;
        let info = inspect(&child, &child_path, volume, directory)?;
        hash.update([u8::from(directory)]);
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update(info.identity.serial.to_le_bytes());
        hash.update(info.identity.file_id);
        hash.update(info.identity.created.to_le_bytes());
        hash.update(info.last_write.to_le_bytes());
        hash.update(info.change_time.to_le_bytes());
        hash.update(info.size.to_le_bytes());
        if directory { hash_tree(&child, &child_path, volume, depth + 1, left, hash)?; }
    }
    if inspect(folder, path, volume, true)? != initial {
        return Err("A nested folder changed while it was being checked".into());
    }
    Ok(())
}

pub(super) fn inspect_item(file: &File, path: &Path, volume: &Path, directory: bool, left: &mut usize) -> Result<Revision, String> {
    let mut revision = inspect(file, path, volume, directory)?;
    if directory {
        let mut hash = Sha256::new();
        let mut allowed = (*left).min(MAX_SUBTREE_ENTRIES);
        let before = allowed;
        hash_tree(file, path, volume, 0, &mut allowed, &mut hash)?;
        *left -= before - allowed;
        if inspect(file, path, volume, true)? != revision {
            return Err("The folder changed while it was being checked".into());
        }
        revision.fingerprint = Some(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect());
    }
    Ok(revision)
}

pub(super) fn open_item(parent: &LocalFolder, name: &str, moving: bool, directory: bool, left: &mut usize) -> Result<(File, PathBuf, Revision), String> {
    checked_name(name)?;
    let path = parent.io_path().join(name);
    let file = open_exact(&path, moving, directory)?;
    let revision = inspect_item(&file, &path, parent.volume_root(), directory, left)?;
    Ok((file, path, revision))
}
