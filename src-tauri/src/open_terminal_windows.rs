//! Explicit Windows console handoff for a checked local folder.
//! No command string, executable path, or authority token comes from the webview.
use std::{fs::{self, File, OpenOptions}, os::windows::{ffi::OsStringExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle, process::CommandExt}, path::{Component, Path, PathBuf, Prefix}, process::Command};
use windows_sys::Win32::{Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE}, System::SystemInformation::GetSystemDirectoryW};

fn local_disk(path: &Path) -> bool {
    crate::workspace_paths_windows::is_volume_path(path) || matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

fn inspect_directory(path: &Path, share_write: bool) -> Result<File, String> {
    // Only the rename target may share write access; never share delete.
    let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
        .share_mode(FILE_SHARE_READ | if share_write { FILE_SHARE_WRITE } else { 0 })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path).map_err(|_| "Terminal folder is unavailable, locked, or access is denied")?;
    let attributes = file.metadata().map_err(|_| "Terminal folder is unavailable")?.file_attributes();
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("Terminal folders cannot contain links or junctions".into());
    }
    let mut buffer = [0u16; 32768];
    let guid = crate::workspace_paths_windows::is_volume_path(path);
    let length = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, u32::from(guid)) } as usize;
    if length == 0 || length >= buffer.len() { return Err("Terminal folder identity is unavailable".into()); }
    let observed = String::from_utf16_lossy(&buffer[..length]);
    let expected = if guid { path.to_owned() }
        else { fs::canonicalize(path).map_err(|_| "Terminal folder changed")? };
    if !observed.eq_ignore_ascii_case(&expected.to_string_lossy()) || !local_disk(&expected) {
        return Err("Terminal folder changed or is not on a local drive".into());
    }
    Ok(file)
}

pub(crate) fn hold_path(path: &Path) -> Result<Vec<File>, String> {
    hold_path_inner(path, None)
}

fn hold_path_inner(path: &Path, publication: Option<&Path>) -> Result<Vec<File>, String> {
    let guid = crate::workspace_paths_windows::is_volume_path(path);
    let mut current = PathBuf::new();
    let mut held = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) if guid || matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) => current.push(prefix.as_os_str()),
            Component::RootDir => { current.push(component.as_os_str()); held.push(inspect_directory(&current, publication.is_some_and(|target| current.as_os_str().eq_ignore_ascii_case(target.as_os_str())))?); }
            Component::Normal(name) => { current.push(name); held.push(inspect_directory(&current, publication.is_some_and(|target| current.as_os_str().eq_ignore_ascii_case(target.as_os_str())))?); }
            _ => return Err("Choose a canonical folder on a local drive".into()),
        }
    }
    if held.is_empty() { return Err("Choose a folder on a local drive".into()); }
    Ok(held)
}

pub(crate) fn hold_home_folder(home: &Path, requested: &Path) -> Result<Vec<File>, String> {
    hold_home_inner(home, requested, None)
}

#[cfg(feature = "dev-file-writes")]
pub(crate) fn hold_home_for_publication(home: &Path, requested: &Path, publication: &Path) -> Result<Vec<File>, String> {
    hold_home_inner(home, requested, Some(publication))
}

fn hold_home_inner(home: &Path, requested: &Path, publication: Option<&Path>) -> Result<Vec<File>, String> {
    if !local_disk(home) || !local_disk(requested) { return Err("Choose a local Home folder".into()); }
    let relative = requested.strip_prefix(home).map_err(|_| "Terminal folder must be inside Home")?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Choose a canonical folder inside Home".into());
    }
    // Reject aliases before opening the raw chain. The handles below then
    // prevent an ancestor replacement or reparse change through spawn().
    let guid = crate::workspace_paths_windows::is_volume_path(requested);
    if !guid && fs::canonicalize(requested).map_err(|_| "Terminal folder is unavailable")?.as_path() != requested {
        return Err("Choose a canonical folder inside Home".into());
    }
    let held = hold_path_inner(requested, publication)?;
    if !guid && fs::canonicalize(requested).map_err(|_| "Terminal folder changed")?.as_path() != requested {
        return Err("Terminal folder changed".into());
    }
    Ok(held)
}

pub fn open(home: &Path, requested: &Path) -> Result<(), String> {
    let held = hold_home_folder(home, requested)?;
    let mut buffer = [0u16; 32768];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() { return Err("Windows system folder is unavailable".into()); }
    let executable = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length])).join("cmd.exe");
    // /D disables AutoRun. CWD is a separate CreateProcess parameter; no path
    // is interpolated into shell text and the child inherits no held handles.
    Command::new(executable).arg("/D").current_dir(requested)
        .creation_flags(0x0000_0010) // CREATE_NEW_CONSOLE; Windows selects its console host.
        .spawn().map_err(|_| "Windows could not open Command Prompt in this folder")?;
    drop(held);
    Ok(())
}
