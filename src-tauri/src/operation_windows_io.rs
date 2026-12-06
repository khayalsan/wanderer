//! Handle-bound, no-replace primitives for reviewed Windows file batches.
use crate::{
    editor_save_as_windows::same_bound_volume_path,
    operation_journal::{Identity, Revision},
    workspace_paths_windows::{LocalFolder, check_component},
};
use std::{
    fs::{File, OpenOptions}, io, mem::{MaybeUninit, offset_of, size_of},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_BASIC_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_READ_ATTRIBUTES,
    FILE_RENAME_INFO, FILE_RENAME_INFO_0, FILE_SHARE_READ, FileBasicInfo, FileIdInfo,
    FileRenameInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetFinalPathNameByHandleW, SetFileInformationByHandle, VOLUME_NAME_GUID,
};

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

pub(super) fn open_file(parent: &LocalFolder, name: &str, moving: bool) -> Result<(File, PathBuf, Revision), String> {
    checked_name(name)?;
    let path = parent.io_path().join(name);
    let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | if moving { DELETE } else { 0 })
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path).map_err(|error| format!("The file is unavailable or in use ({error})"))?;
    let revision = inspect(&file, &path, parent.volume_root(), false)?;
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
    let size = (offset_of!(FILE_RENAME_INFO, FileName) + (wide.len() + 1) * size_of::<u16>())
        .max(size_of::<FILE_RENAME_INFO>());
    let mut buffer = vec![0u64; size.div_ceil(size_of::<u64>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    let status = unsafe {
        std::ptr::write(info, FILE_RENAME_INFO {
            Anonymous: FILE_RENAME_INFO_0 { ReplaceIfExists: false },
            RootDirectory: output.as_raw_handle(),
            FileNameLength: (wide.len() * size_of::<u16>()) as u32,
            FileName: [0],
        });
        std::ptr::copy_nonoverlapping(wide.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), wide.len());
        SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfo, info.cast(), size as u32)
    };
    if status == 0 {
        return Err(format!("File could not be moved without replacing another item ({})", io::Error::last_os_error()));
    }
    Ok(())
}
