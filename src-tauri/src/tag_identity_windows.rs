//! Windows identity for path-bound virtual tags. A tag is unavailable after a
//! rename or replacement; finding its new path must never require a drive scan.
//! This module only inspects metadata on a checked local volume. It grants no
//! write authority and does not follow reparse points or hard-linked files.

use crate::{
    editor_save_as_windows::same_bound_volume_path,
    workspace_paths_windows::{BoundWrite, list_checked_folder, local_scope},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, Metadata, OpenOptions},
    mem::{size_of, MaybeUninit},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
    FileBasicInfo, FileIdInfo, BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_ID_INFO,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    VOLUME_NAME_GUID,
};

/// The path is a *hint*, not authority. The volume and file ID must still match
/// on every use. Keep this record as tag metadata, never as a write target.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TagIdentity {
    pub path: String,
    pub volume_guid: String,
    // Decimal strings avoid JavaScript's 53-bit integer precision limit.
    pub volume_serial: String,
    pub file_id: [u8; 16],
    pub creation_time: String,
    pub is_directory: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IdentityCheck {
    Present,
    Unavailable,
}

fn inspect(file: &File, expected_path: &Path) -> Result<(u64, [u8; 16], i64, bool), String> {
    let mut basic = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut basic) } == 0 {
        return Err("File identity is unavailable".into());
    }
    if basic.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("Linked items cannot be tagged".into());
    }
    let is_directory = basic.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    if !is_directory && basic.nNumberOfLinks != 1 {
        return Err("Files with multiple names cannot be tagged".into());
    }

    let mut observed = [0u16; 32_768];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(), observed.as_mut_ptr(), observed.len() as u32, VOLUME_NAME_GUID,
        )
    } as usize;
    if len == 0 || len >= observed.len() || !same_bound_volume_path(&observed[..len], expected_path) {
        return Err("The item moved or changed while it was being inspected".into());
    }

    let mut id = MaybeUninit::<FILE_ID_INFO>::zeroed();
    let mut stamps = MaybeUninit::<FILE_BASIC_INFO>::zeroed();
    unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(), FileIdInfo, id.as_mut_ptr().cast(), size_of::<FILE_ID_INFO>() as u32,
        ) == 0 || GetFileInformationByHandleEx(
            file.as_raw_handle(), FileBasicInfo, stamps.as_mut_ptr().cast(), size_of::<FILE_BASIC_INFO>() as u32,
        ) == 0 {
            return Err("Stable file identity is unavailable on this volume".into());
        }
        let id = id.assume_init();
        let stamps = stamps.assume_init();
        Ok((id.VolumeSerialNumber, id.FileId.Identifier, stamps.CreationTime, is_directory))
    }
}

/// Validate the same open handle that will supply image bytes.
pub(crate) fn check_image_handle(file: &File, path: &Path, volume: &Path, tag: &TagIdentity) -> Result<(), String> {
    let (serial, id, creation, directory) = inspect(file, path)?;
    if directory || tag.is_directory || id == [0; 16] || id != tag.file_id
        || serial.to_string() != tag.volume_serial || creation.to_string() != tag.creation_time
        || !volume.to_str().is_some_and(|guid| guid.eq_ignore_ascii_case(&tag.volume_guid))
    {
        return Err("The tagged image is unavailable".into());
    }
    Ok(())
}

/// Capture an ordinary entry by its checked DOS path. Ancestor handles are held
/// against rename while the child is opened; the child is checked by its own
/// handle rather than by a second path lookup. No contents are read.
fn with_identity<T>(path: &Path, action: impl FnOnce(TagIdentity, &File) -> Result<T, String>) -> Result<T, String> {
    let parent = path.parent().ok_or("Choose a file or folder")?;
    let bound = BoundWrite::new(&[parent], None)?;
    let io_path = bound.child(0, path)?;
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        // No DELETE share: the entry cannot be renamed while inspected. WRITE
        // share avoids interfering with ordinary editors; this is read-only.
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&io_path)
        .map_err(|_| "The file or folder is unavailable")?;
    let (volume_serial, file_id, creation_time, is_directory) = inspect(&file, &io_path)?;
    let volume_guid = bound.root().to_str().ok_or("Volume identity is unavailable")?.to_owned();
    let path = bound.display(&io_path);
    if file_id == [0; 16] { return Err("Stable file identity is unavailable on this volume".into()); }
    action(TagIdentity {
        path, volume_guid, volume_serial: volume_serial.to_string(), file_id,
        creation_time: creation_time.to_string(), is_directory,
    }, &file)
}

pub(crate) fn capture(path: &Path) -> Result<TagIdentity, String> { with_identity(path, |identity, _| Ok(identity)) }

/// Read filter metadata from the same held file that supplied the identity.
pub(super) fn capture_with_metadata(path: &Path) -> Result<(TagIdentity, Metadata), String> {
    with_identity(path, |identity, file| file.metadata().map(|meta| (identity, meta))
        .map_err(|_| "The item's metadata is unavailable".into()))
}

/// Reveal in Wanderer rather than hand the path to an external app. Keep the
/// checked item and ancestor handles alive through the folder read.
pub(crate) fn reveal(identity: &TagIdentity) -> Result<(crate::filesystem::Folder, Option<String>), String> {
    let path = Path::new(&identity.path);
    with_identity(path, |current, _| {
        if current != *identity { return Err("The tagged item is unavailable".into()); }
        let folder_path = path.parent().ok_or("The tagged item’s parent folder is unavailable")?;
        let selected = Some(identity.path.clone());
        let checked = local_scope(folder_path)?;
        if !checked.volume_root().to_str().is_some_and(|guid| guid.eq_ignore_ascii_case(&identity.volume_guid)) {
            return Err("The tagged drive changed while opening this folder".into());
        }
        let folder = list_checked_folder(&checked)?;
        if selected.as_ref().is_some_and(|path| !folder.entries.iter().any(|entry| &entry.path == path)) {
            return Err("The tagged file is unavailable".into());
        }
        Ok((folder, selected))
    })
}

/// Never scan for a moved item or attach a tag to a replacement at its old
/// name. Any inaccessible/unsupported/changed item is simply unavailable.
pub(crate) fn check(identity: &TagIdentity) -> IdentityCheck {
    let Ok(current) = capture(Path::new(&identity.path)) else { return IdentityCheck::Unavailable; };
    if current == *identity { IdentityCheck::Present } else { IdentityCheck::Unavailable }
}
