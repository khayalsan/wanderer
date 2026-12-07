//! Resolve a stale tag after an external *same-volume* rename by its saved ID.
//! No search or file-content read. Every reported path is recaptured through
//! the normal checked-path tag code before the renderer may persist it.

use crate::{
    cross_drive_move_windows::is_recorded_recovery,
    tag_identity_windows::{self, TagIdentity},
    workspace_paths_windows::local_scope,
};
use std::{fs::File, mem::size_of, os::windows::io::{AsRawHandle, FromRawHandle}, path::{Path, PathBuf}};
use windows_sys::Win32::Storage::FileSystem::{
    ExtendedFileIdType, FileIdType, FILE_ID_128, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OpenFileById,
    GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, VOLUME_NAME_GUID,
};

// FILE_SUPPORTS_OPEN_BY_FILE_ID, from GetVolumeInformationByHandleW. The
// windows-sys binding places it in SystemServices, which isn't enabled here.
const SUPPORTS_OPEN_BY_FILE_ID: u32 = 0x0100_0000;

fn drive_root(path: &str) -> Option<PathBuf> {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = path.as_bytes();
    (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\')
        .then(|| PathBuf::from(format!(r"\\?\{}:\", (bytes[0] as char).to_ascii_uppercase())))
}

fn private_destination(suffix: &str) -> bool {
    suffix.split('\\').filter(|part| !part.is_empty()).any(|part| {
        ["$Recycle.Bin", "RECYCLER", "RECYCLED", "System Volume Information"]
            .iter().any(|private| part.eq_ignore_ascii_case(private))
    })
}

fn open_by_id(volume: &File, saved: &TagIdentity) -> Option<File> {
    let mut low = [0u8; 8];
    low.copy_from_slice(&saved.file_id[..8]);
    let extended = FILE_ID_DESCRIPTOR {
        dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: ExtendedFileIdType,
        Anonymous: FILE_ID_DESCRIPTOR_0 { ExtendedFileId: FILE_ID_128 { Identifier: saved.file_id } },
    };
    let upper = u64::from_le_bytes(saved.file_id[8..].try_into().ok()?);
    let mut handle = unsafe { OpenFileById(volume.as_raw_handle(), &extended,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        std::ptr::null(), FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT) };
    // An NTFS FILE_ID_INFO uses the low 64 bits; don't truncate a ReFS ID.
    if (handle.is_null() || handle as isize == -1) && upper == 0 {
        let short = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: FileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: i64::from_le_bytes(low) },
        };
        handle = unsafe { OpenFileById(volume.as_raw_handle(), &short,
            FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(), FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT) };
    }
    if handle.is_null() || handle as isize == -1 { return None; }
    Some(unsafe { File::from_raw_handle(handle) })
}

/// Returns None if the item was deleted, moved to another volume, isn't
/// accessible, or its filesystem cannot open a saved ID. Call only on demand.
pub(crate) fn relink(saved: &TagIdentity, profile_directory: Option<&Path>) -> Option<TagIdentity> {
    let root = drive_root(&saved.path)?;
    let checked = local_scope(&root).ok()?;
    let volume = checked.volume_root().to_str()?;
    if !volume.eq_ignore_ascii_case(&saved.volume_guid) { return None; }
    let mut flags = 0u32;
    if unsafe { GetVolumeInformationByHandleW(checked.directory().as_raw_handle(),
        std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(),
        &mut flags, std::ptr::null_mut(), 0) } == 0 || flags & SUPPORTS_OPEN_BY_FILE_ID == 0 {
        return None;
    }
    let file = open_by_id(checked.directory(), saved)?;
    let mut buffer = [0u16; 32_768];
    let length = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(),
        buffer.len() as u32, VOLUME_NAME_GUID) } as usize;
    if length == 0 || length >= buffer.len() { return None; }
    let observed = String::from_utf16(&buffer[..length]).ok()?;
    let suffix = observed.get(volume.len()..)?;
    if !observed.get(..volume.len())?.eq_ignore_ascii_case(volume)
        || suffix.is_empty() || private_destination(suffix) { return None; }
    let destination = root.join(suffix);
    drop(file);
    let current = tag_identity_windows::capture(Path::new(&destination)).ok()?;
    (current.volume_guid.eq_ignore_ascii_case(&saved.volume_guid)
        && current.volume_serial == saved.volume_serial
        && current.file_id == saved.file_id
        && current.creation_time == saved.creation_time
        && current.is_directory == saved.is_directory
        && !profile_directory.is_some_and(|profile| is_recorded_recovery(&current, profile)))
        .then_some(current)
}
