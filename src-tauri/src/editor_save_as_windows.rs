//! Windows-only explicit Save As. Held, inspected ancestor handles deny rename
//! and reparse redirection while CREATE_NEW exclusively creates one file.
use crate::workspace_paths_windows::is_volume_path;
use std::{fs::{self, File, OpenOptions}, io::Write, os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}, path::{Component, Path, PathBuf}};
use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, VOLUME_NAME_DOS, VOLUME_NAME_GUID};

const MAX_BYTES: usize = 64 * 1024;

fn safe_component(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !name.is_empty() && name.len() <= 255 && !name.ends_with(' ') && !name.ends_with('.')
        && !name.chars().any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9")
}
fn safe_name(name: &str, png: bool) -> Result<(), String> {
    let suffix = if png { ".png" } else { ".txt" };
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
    let reserved_image_stem = png && (!safe_component(stem) || matches!(
        stem.to_ascii_uppercase().as_str(),
        "CONIN$" | "CONOUT$" | "COM¹" | "COM²" | "COM³" | "LPT¹" | "LPT²" | "LPT³"
    ));
    if name.len() > 200 || !name.to_ascii_lowercase().ends_with(suffix) || name.starts_with('.') || !safe_component(name)
        || reserved_image_stem || !matches!(Path::new(name).components().next(), Some(Component::Normal(_)))
        || Path::new(name).components().count() != 1
    { return Err(format!("Choose one safe {suffix} file name")); }
    Ok(())
}

// Volume GUID spelling can vary in case. Only fold that prefix; a directory
// with case-sensitive names must still match the exact checked relative path.
pub(crate) fn same_bound_volume_path(observed: &[u16], requested: &Path) -> bool {
    let Ok(observed) = String::from_utf16(observed) else { return false; };
    let observed = observed.split_once("}\\");
    let requested = requested.to_str().and_then(|path| path.split_once("}\\"));
    observed.zip(requested).is_some_and(|((actual, actual_relative), (expected, expected_relative))| {
        actual.eq_ignore_ascii_case(expected) && actual_relative == expected_relative
    })
}

fn inspected(path: &Path, directory: bool) -> Result<File, String> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | if directory { FILE_TRAVERSE } else { 0 })
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 })
        .open(path).map_err(|_| "File or folder is unavailable or access is denied")?;
    let attrs = file.metadata().map_err(|_| "File or folder is unavailable")?.file_attributes();
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 || (attrs & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
        return Err("Links and reparse points cannot be used for Save As".into());
    }
    let mut buffer = [0u16; 32768];
    let bound = is_volume_path(path);
    let flags = if bound { VOLUME_NAME_GUID } else { VOLUME_NAME_DOS };
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, flags) } as usize;
    if len == 0 || len >= buffer.len() { return Err("File identity could not be checked".into()); }
    let matches = if bound {
        // Do not canonicalize a pinned volume back to a drive letter.
        same_bound_volume_path(&buffer[..len], path)
    } else {
        let observed = String::from_utf16_lossy(&buffer[..len]);
        let expected = fs::canonicalize(path).map_err(|_| "File changed during access")?;
        observed.eq_ignore_ascii_case(&expected.to_string_lossy())
    };
    if !matches { return Err("File changed during access".into()); }
    Ok(file)
}

pub fn save_as(home: &Path, source: &Path, target_name: &str, text: &str) -> Result<String, String> {
    if text.len() > MAX_BYTES { return Err("Text exceeds the 64 KB Save As limit".into()); }
    safe_name(target_name, false)?;
    save_copy(home, source, target_name, text.as_bytes())
}

pub(crate) fn save_image_copy(home: &Path, source: &Path, target_name: &str, png: &[u8]) -> Result<String, String> {
    safe_name(target_name, true)?;
    save_copy(home, source, target_name, png)
}

fn save_copy(home: &Path, source: &Path, target_name: &str, bytes: &[u8]) -> Result<String, String> {
    let relative = source.strip_prefix(home).map_err(|_| "The source must be on the checked volume")?;
    let parts: Vec<_> = relative.components().collect();
    if parts.is_empty() || parts.iter().any(|part| !matches!(part, Component::Normal(_))) { return Err("Invalid source path".into()); }
    let source_name = source.file_name().and_then(|name| name.to_str()).ok_or("Invalid source name")?;
    if !safe_component(source_name) { return Err("Invalid source name".into()); }
    if source_name.eq_ignore_ascii_case(target_name) { return Err("Choose a different new file name".into()); }
    let mut current = PathBuf::from(home);
    let mut held = vec![inspected(&current, true)?];
    for part in &parts[..parts.len() - 1] {
        let Component::Normal(name) = part else { return Err("Invalid source folder".into()) };
        if !name.to_str().is_some_and(safe_component) { return Err("Invalid source folder".into()); }
        current.push(name);
        held.push(inspected(&current, true)?);
    }
    let source_file = inspected(source, false)?;
    let target = current.join(target_name);
    // create_new is Win32 CREATE_NEW: a competing name is never overwritten.
    let mut created = OpenOptions::new().write(true).create_new(true)
        .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&target).map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => "A file with that name already exists".to_string(),
            _ => "New file could not be created".to_string(),
        })?;
    if created.write_all(bytes).and_then(|_| created.sync_all()).is_err() {
        return Err(format!("Write incomplete; a partial file may remain at {}", target.display()));
    }
    let _ = (held, source_file);
    Ok(target.to_string_lossy().into_owned())
}
