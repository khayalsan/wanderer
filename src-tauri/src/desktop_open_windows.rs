//! Hand off an explicit Open action to the Windows shell without command text.
use std::{
    fs::OpenOptions,
    os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::Path,
};
use windows::{
    core::{PCWSTR, w},
    Win32::{
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
    },
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFinalPathNameByHandleW,
};

use crate::workspace_paths_windows::{check_component, local_scope};

fn shell_path(path: &Path) -> Result<Vec<u16>, String> {
    let text = path.to_str().ok_or("This Windows path cannot be represented")?;
    let text = text.strip_prefix(r"\\?\").ok_or("Choose a checked local path")?;
    Ok(text.encode_utf16().chain([0]).collect())
}

fn shell_open(path: &[u16], directory: &[u16], verb: PCWSTR) -> Result<(), String> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) { unsafe { CoUninitialize() } }
    }
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }
        .map_err(|error| format!("The Windows shell is unavailable: {error}"))?;
    let _apartment = Apartment;
    let mut request = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(path.as_ptr()),
        lpDirectory: PCWSTR(directory.as_ptr()),
        nShow: 1, // SW_SHOWNORMAL
        ..Default::default()
    };
    // Keep the native Open flow, including Windows security prompts. Never
    // request elevation or supply parameters from the file name.
    match unsafe { ShellExecuteExW(&mut request) } {
        Ok(()) => Ok(()),
        Err(error) if error.code().0 as u32 == 0x8007_04c7 => Ok(()), // ERROR_CANCELLED
        Err(error) => Err(format!("Windows could not open this item: {error}")),
    }
}

pub(crate) fn open_folder(path: &Path) -> Result<(), String> {
    let folder = local_scope(path)?;
    let native = shell_path(folder.identity())?;
    folder.verify_drive_mapping()?;
    shell_open(&native, &native, w!("explore"))
}

pub(crate) fn open_file(path: &Path) -> Result<(), String> {
    let name = path.file_name().and_then(|part| part.to_str()).ok_or("File name is unavailable")?;
    check_component(name)?;
    let executable = path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !executable { crate::filesystem::check_external_open(path, 0)?; }
    let folder = local_scope(path.parent().ok_or("Choose a file in a local folder")?)?;
    let target = folder.io_path().join(name);
    // Keep the item and its directory chain in place through the handoff.
    let held = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | if executable { 0 } else { FILE_SHARE_WRITE }).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&target).map_err(|_| "This file is unavailable, locked, or access is denied")?;
    let attributes = held.metadata().map_err(|_| "Could not read file attributes")?.file_attributes();
    if attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err("Choose a regular file, not a link or junction".into());
    }
    // Read the actual name rather than accepting a DOS short-name alias. In
    // particular, a different file type cannot inherit the .exe exception.
    let mut buffer = vec![0u16; 32_768];
    let len = unsafe { GetFinalPathNameByHandleW(held.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, 1) } as usize;
    let exact = (len > 0 && len < buffer.len()).then(|| String::from_utf16(&buffer[..len]).ok()).flatten();
    if !exact.is_some_and(|value| value.eq_ignore_ascii_case(&target.to_string_lossy())) {
        return Err("This file changed or could not be verified".into());
    }
    let native = shell_path(&folder.identity().join(name))?;
    let cwd = shell_path(folder.identity())?;
    folder.verify_drive_mapping()?;
    shell_open(&native, &cwd, w!("open"))
}
