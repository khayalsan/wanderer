//! Handle-bound, no-replace primitives for reviewed Windows file batches.
use crate::{
    editor_save_as_windows::same_bound_volume_path,
    external_drop_windows::checked_children,
    operation_journal::{Identity, Revision},
    workspace_paths_windows::{LocalFolder, check_component},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions}, io, mem::{MaybeUninit, size_of},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
    FILE_RENAME_INFO, FILE_RENAME_INFO_0, FILE_SHARE_READ, FileBasicInfo, FileIdInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
};

const FILE_RENAME_INFORMATION: u32 = 10;
const FILE_EA_INFORMATION: u32 = 7;

#[repr(C)]
struct RenameIoStatus {
    status_or_pointer: isize,
    information: usize,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSetInformationFile(file: HANDLE, io: *mut RenameIoStatus,
        information: *mut core::ffi::c_void, length: u32, class: u32) -> i32;
    fn NtQueryInformationFile(file: HANDLE, io: *mut RenameIoStatus,
        information: *mut core::ffi::c_void, length: u32, class: u32) -> i32;
    fn RtlNtStatusToDosError(status: i32) -> u32;
}

pub(super) fn checked_name(name: &str) -> Result<(), String> {
    check_component(name)?;
    if name.contains('~') || name.split('.').next().is_some_and(|stem| stem.trim_end().eq_ignore_ascii_case("CLOCK$")) {
        return Err("Choose a name without short-name aliases or device names".into());
    }
    Ok(())
}

pub(super) fn file_name(path: &Path) -> Result<&str, String> {
    let name = path.file_name().and_then(|value| value.to_str()).ok_or("File name is unavailable")?;
    checked_name(name)?;
    Ok(name)
}

pub(super) fn inspect(file: &File, path: &Path, volume: &Path, directory: bool) -> Result<Revision, String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut id = MaybeUninit::<FILE_ID_INFO>::zeroed();
    let mut stamps = MaybeUninit::<FILE_BASIC_INFO>::zeroed();
    let handle = file.as_raw_handle();
    let mut observed = vec![0u16; 32_768];
    let len = unsafe {
        GetFinalPathNameByHandleW(handle, observed.as_mut_ptr(), observed.len() as u32, VOLUME_NAME_GUID)
    } as usize;
    if len == 0 || len >= observed.len() || !same_bound_volume_path(&observed[..len], path) {
        return Err("The item moved or could not be identified".into());
    }
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (!directory && info.nNumberOfLinks != 1)
    {
        return Err("Only ordinary local items without links are supported".into());
    }
    if unsafe {
        GetFileInformationByHandleEx(handle, FileIdInfo, id.as_mut_ptr().cast(), size_of::<FILE_ID_INFO>() as u32)
    } == 0 || unsafe {
        GetFileInformationByHandleEx(handle, FileBasicInfo, stamps.as_mut_ptr().cast(), size_of::<FILE_BASIC_INFO>() as u32)
    } == 0 {
        return Err("Stable item identity is unavailable on this volume".into());
    }
    // Both Win32 calls above succeeded and initialized their output structs.
    let (id, stamps) = unsafe { (id.assume_init(), stamps.assume_init()) };
    if id.FileId.Identifier == [0; 16] { return Err("Stable item identity is unavailable on this volume".into()); }
    Ok(Revision {
        identity: Identity {
            volume: volume.to_str().ok_or("Volume identity is unavailable")?.to_owned(),
            serial: id.VolumeSerialNumber, file_id: id.FileId.Identifier, created: stamps.CreationTime,
        },
        size: (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
        change_time: stamps.ChangeTime, last_write: stamps.LastWriteTime,
        fingerprint: None,
    })
}

pub(super) fn folder_id(folder: &LocalFolder) -> Result<Identity, String> {
    Ok(inspect(folder.directory(), &folder.io_path(), folder.volume_root(), true)?.identity)
}

pub(super) const MAX_SUBTREE_ENTRIES: usize = 512;
const MAX_SUBTREE_DEPTH: usize = 24;

fn open_exact(path: &Path, moving: bool, directory: bool) -> Result<File, String> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | (if moving { DELETE } else { 0 }) | (if directory { FILE_LIST_DIRECTORY } else { 0 }))
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 })
        .open(path).map_err(|error| format!("The item is unavailable or in use ({error})"))
}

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

pub(super) fn requires_vacant(parent: &Path, name: &str) -> Result<(), String> {
    match std::fs::symlink_metadata(parent.join(name)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err("That name already exists. Nothing was replaced.".into()),
        Err(error) => Err(format!("Could not check the destination ({error})")),
    }
}

pub(super) fn rename(file: &File, output: &File, name: &str) -> Result<(), String> {
    checked_name(name)?;
    let wide: Vec<u16> = name.encode_utf16().collect();
    let filename_bytes = wide.len() * size_of::<u16>();
    // The native FILE_RENAME_INFORMATION layout matches these Win32 fields.
    // Pass the full structure plus the counted name and keep room for NUL.
    let size = size_of::<FILE_RENAME_INFO>() + filename_bytes + size_of::<u16>();
    let mut buffer = vec![0u64; size.div_ceil(size_of::<u64>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    let status = unsafe {
        std::ptr::write(info, FILE_RENAME_INFO {
            Anonymous: FILE_RENAME_INFO_0 { ReplaceIfExists: false },
            RootDirectory: output.as_raw_handle(),
            FileNameLength: filename_bytes as u32,
            FileName: [0],
        });
        std::ptr::copy_nonoverlapping(wide.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), wide.len());
        // Keep the destination bound to the checked directory handle. The
        // native call accepts a simple relative leaf with this root, without
        // the Win32 wrapper's path handling. open_exact is synchronous.
        let mut io = RenameIoStatus { status_or_pointer: 0, information: 0 };
        NtSetInformationFile(file.as_raw_handle(), &mut io, info.cast(), size as u32, FILE_RENAME_INFORMATION)
    };
    if status < 0 {
        let code = unsafe { RtlNtStatusToDosError(status) };
        if matches!(code, ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) {
            return Err("That name already exists. Nothing was replaced.".into());
        }
        let error = io::Error::from_raw_os_error(code as i32);
        return Err(format!("Windows could not move this item ({error}; NTSTATUS 0x{:08X})", status as u32));
    }
    Ok(())
}
