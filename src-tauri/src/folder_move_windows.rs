//! Windows-only, no-replace move of one directory within Home.
//! This is a directory-entry rename, never a recursive copy, merge, or delete.

use crate::open_terminal_windows::hold_home_for_publication;
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    mem::{offset_of, size_of},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_DIR_NOT_EMPTY, ERROR_FILE_EXISTS,
        ERROR_NOT_SAME_DEVICE, ERROR_SHARING_VIOLATION,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_RENAME_INFO, FILE_RENAME_INFO_0, FILE_SHARE_READ, FileRenameInfo,
        GetFileInformationByHandle, GetFinalPathNameByHandleW, SetFileInformationByHandle,
    },
};

fn check_folder_name(name: &OsStr) -> Result<(), String> {
    let name = name.to_str().ok_or("Folder name cannot be represented")?;
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    if name.is_empty() || name.ends_with('.') || name.ends_with(' ') || reserved
        || name.chars().any(|ch| ch.is_control() || "\\/:*?\"<>|".contains(ch))
    {
        return Err("Choose a Windows folder with a safe name".into());
    }
    if name.encode_utf16().count() > 255 { return Err("Folder name is too long".into()); }
    Ok(())
}

fn directory_identity(file: &File) -> Result<(u32, u64), String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err("Folder identity is unavailable".into());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    if index == 0 { return Err("This volume does not expose a stable folder identity".into()); }
    Ok((info.dwVolumeSerialNumber, index))
}

/// Both paths are canonical Home paths from the folder browser, not display paths.
/// A caller must obtain user confirmation and refresh the listing after the move.
pub(crate) fn move_folder_no_replace(
    home: &Path,
    source: &Path,
    destination: &Path,
    new_name: Option<&str>,
) -> Result<PathBuf, String> {
    let relative = source.strip_prefix(home).map_err(|_| "Source folder must be inside Home")?;
    if relative.as_os_str().is_empty() || !relative.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err("Choose a folder inside Home, not Home itself".into());
    }
    let source_parent = source.parent().ok_or("Source parent is unavailable")?;
    if destination == source_parent || destination.starts_with(source) {
        return Err("Choose a different destination outside the source folder".into());
    }
    let name = new_name.map(OsStr::new).or_else(|| source.file_name()).ok_or("Folder name is unavailable")?;
    check_folder_name(name)?;

    // Hold the checked local ancestry from the drive root through each parent.
    // Inspect without following reparse points. Share write only on the
    // destination so Windows can open the rename target; never share delete. Do not hold the source itself through that helper:
    // the one source handle must request DELETE to rename its directory entry.
    let source_held = hold_home_for_publication(home, source_parent, destination)
        .map_err(|_| "Source parent is unavailable, locked, linked, or outside Home")?;
    let target_held = hold_home_for_publication(home, destination, destination)
        .map_err(|_| "Destination is unavailable, locked, linked, or outside Home")?;
    let source_dir = OpenOptions::new().access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(source).map_err(|error| format!("Source folder is unavailable, locked, or access is denied ({error})"))?;
    let attributes = source_dir.metadata().map_err(|_| "Source folder is unavailable")?.file_attributes();
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("Choose a regular folder, not a link or junction".into());
    }
    let mut observed = vec![0u16; 32_768];
    let length = unsafe {
        GetFinalPathNameByHandleW(source_dir.as_raw_handle(), observed.as_mut_ptr(), observed.len() as u32, 0)
    } as usize;
    if length == 0 || length >= observed.len() || Path::new(&OsString::from_wide(&observed[..length])) != source {
        return Err("Source folder changed or is not a canonical local folder".into());
    }

    let target_dir = target_held.last().ok_or("Destination folder is unavailable")?;
    let source_id = directory_identity(&source_dir)?;
    let target_id = directory_identity(target_dir)?;
    let source_parent_id = directory_identity(source_held.last().ok_or("Source parent is unavailable")?)?;
    if target_id == source_parent_id {
        return Err("Choose a different destination folder".into());
    }
    for entry in &target_held {
        if directory_identity(entry)? == source_id {
            return Err("A folder cannot move into itself or a descendant".into());
        }
    }
    if target_id.0 != source_id.0 {
        return Err("Moving folders between volumes is not supported".into());
    }

    // Mirror regular Windows Move: pass a complete DOS target and a null
    // RootDirectory. Keep the checked parent handles alive through the call.
    // Validate every component before removing the verbatim prefix, so DOS
    // normalization cannot reinterpret a reserved name, dot, or trailing space.
    let target = destination.join(name);
    let absolute = target.to_str().ok_or("Destination path is unavailable")?;
    let dos_path = absolute.strip_prefix(r"\\?\").unwrap_or(absolute);
    let drive = dos_path.as_bytes();
    if drive.len() < 4 || !drive[0].is_ascii_alphabetic() || drive[1] != b':' || drive[2] != b'\\' {
        return Err("Moving folders requires a full local Windows drive path".into());
    }
    for component in dos_path[3..].split('\\') {
        check_folder_name(OsStr::new(component))?;
    }
    let target_wide: Vec<u16> = OsStr::new(dos_path).encode_wide().collect();
    // ReplaceIfExists remains false; the Windows rename decides any collision
    // atomically, even if another application creates the name during this call.
    let size = offset_of!(FILE_RENAME_INFO, FileName) + (target_wide.len() + 1) * size_of::<u16>();
    let mut buffer = vec![0u64; size.div_ceil(size_of::<u64>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    let renamed = unsafe {
        std::ptr::write(info, FILE_RENAME_INFO {
            Anonymous: FILE_RENAME_INFO_0 { ReplaceIfExists: false },
            RootDirectory: std::ptr::null_mut(),
            FileNameLength: (target_wide.len() * size_of::<u16>()) as u32,
            FileName: [0],
        });
        std::ptr::copy_nonoverlapping(target_wide.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), target_wide.len());
        SetFileInformationByHandle(source_dir.as_raw_handle(), FileRenameInfo, info.cast(), size as u32)
    };
    if renamed == 0 {
        let error = std::io::Error::last_os_error();
        let reason = match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS | ERROR_DIR_NOT_EMPTY) => "That destination name is already taken; neither item was replaced",
            Some(ERROR_NOT_SAME_DEVICE) => "Moving folders between volumes is not supported",
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION) => "A folder or one of its contents is locked, or access is denied",
            _ => "The folder could not be moved; no copy or replacement was attempted",
        };
        return Err(format!("{reason} ({error})"));
    }
    Ok(target)
}
