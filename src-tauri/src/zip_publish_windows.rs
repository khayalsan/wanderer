//! Windows ZIP output staging and no-replacement publication.
//! The target directory is held through creation and publication. A new,
//! unshared staging handle prevents another process from replacing its name.
#![allow(dead_code)]
use std::{ffi::OsStr, fs::{File, OpenOptions}, mem::{offset_of, size_of}, os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}, path::{Component, Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
use windows_sys::Win32::{Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_LOCK_VIOLATION, ERROR_NOT_SAME_DEVICE, ERROR_SHARING_VIOLATION}, Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, FILE_RENAME_INFO_0, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FileBasicInfo, FileDispositionInfo, FileRenameInfo, SetFileInformationByHandle}};
use crate::{zip_browser::{safe_member, windows_handle_matches}, zip_extract_all_windows::create_staging_file};

static NONCE: AtomicU64 = AtomicU64::new(0);

fn inspected(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path).map_err(|_| "ZIP destination folder is unavailable")?;
    let attrs = file.metadata().map_err(|_| "ZIP destination folder is unavailable")?.file_attributes();
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err("ZIP destination contains a link or is not a folder".into());
    }
    if !windows_handle_matches(&file, path)? {
        return Err("ZIP destination changed".into());
    }
    Ok(file)
}

fn guarded_directory(home: &Path, parent: &Path) -> Result<Vec<File>, String> {
    let relative = parent.strip_prefix(home).map_err(|_| "ZIP destination must be on the checked volume")?;
    let mut current = PathBuf::from(home);
    let mut held = vec![inspected(&current)?];
    for part in relative.components() {
        let Component::Normal(name) = part else { return Err("Invalid ZIP destination path".into()) };
        current.push(name);
        held.push(inspected(&current)?);
    }
    Ok(held)
}

fn abandon(file: &File, stage: &Path, reason: &str) -> String {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    let removed = unsafe { SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfo, (&disposition as *const FILE_DISPOSITION_INFO).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) };
    if removed == 0 { format!("{reason}; private incomplete staging may remain at {}", stage.display()) }
    else { reason.to_string() }
}

fn publish_handle(stage: &File, parent: &File, name: &str) -> Result<(), String> {
    // Use only the validated leaf and the held destination handle. No DOS
    // drive-letter lookup or work-directory resolution occurs at publication.
    let wide: Vec<u16> = OsStr::new(name).encode_wide().collect();
    let needed = offset_of!(FILE_RENAME_INFO, FileName) + (wide.len() + 1) * size_of::<u16>();
    let mut storage = vec![0u64; needed.div_ceil(size_of::<u64>())];
    let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        std::ptr::write(info, FILE_RENAME_INFO { Anonymous: FILE_RENAME_INFO_0 { ReplaceIfExists: false }, RootDirectory: parent.as_raw_handle(), FileNameLength: (wide.len() * size_of::<u16>()) as u32, FileName: [0] });
        std::ptr::copy_nonoverlapping(wide.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), wide.len());
        if SetFileInformationByHandle(stage.as_raw_handle(), FileRenameInfo, info.cast(), needed as u32) == 0 {
            let error = std::io::Error::last_os_error();
            return match error.raw_os_error().map(|value| value as u32) {
                Some(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) => Err("A file or folder with that output name already exists".into()),
                Some(ERROR_ACCESS_DENIED) => Err(format!("Windows denied writing the final output name. No existing file was replaced. ({error})")),
                Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => Err(format!("A file or folder handle blocked writing the final output name. No existing file was replaced. ({error})")),
                Some(ERROR_NOT_SAME_DEVICE) => Err(format!("The ZIP output must stay on the staging drive. ({error})")),
                _ => Err(format!("Could not write the final output name. No existing file was replaced. ({error})")),
            };
        }
    }
    Ok(())
}

fn reveal_published(stage: &File) -> Result<(), String> {
    // A zero FileAttributes value would leave attributes unchanged. A file whose
    // only attribute was HIDDEN needs NORMAL after removing that bit.
    let attributes = stage.metadata().map_err(|_| "Published output attributes could not be read")?.file_attributes() & !FILE_ATTRIBUTE_HIDDEN;
    let mut basic = FILE_BASIC_INFO {
        CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0,
        FileAttributes: if attributes == 0 { FILE_ATTRIBUTE_NORMAL } else { attributes },
    };
    let changed = unsafe { SetFileInformationByHandle(stage.as_raw_handle(), FileBasicInfo,
        (&mut basic as *mut FILE_BASIC_INFO).cast(), size_of::<FILE_BASIC_INFO>() as u32) };
    if changed == 0 { return Err("Published output visibility could not be updated".into()); }
    Ok(())
}

/// Write one complete new file, then publish it with the same no-replace API
/// as the existing Windows Move. The writer must bound its own input and verify
/// all checksums before returning; this primitive does not parse ZIP data.
pub fn publish_new(home: &Path, parent: &Path, name: &str, write: impl FnOnce(&mut File) -> Result<(), String>) -> Result<PathBuf, String> {
    publish_named(home, parent, name, true, write)
}

pub fn publish_new_file(home: &Path, parent: &Path, name: &str, write: impl FnOnce(&mut File) -> Result<(), String>) -> Result<PathBuf, String> {
    publish_named(home, parent, name, false, write)
}

fn publish_named(home: &Path, parent: &Path, name: &str, zip_only: bool, write: impl FnOnce(&mut File) -> Result<(), String>) -> Result<PathBuf, String> {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CLOCK$" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| matches!(suffix, "¹" | "²" | "³"));
    if reserved || name.len() > 200 || name.chars().any(|ch| r#"\/:*?"<>|"#.contains(ch)) || name.starts_with(".wanderer-zip-")
        || (zip_only && !name.to_ascii_lowercase().ends_with(".zip")) || safe_member(name.as_bytes(), false)? != name {
        return Err("Choose one safe new file name".into());
    }
    let held = guarded_directory(home, parent)?;
    let directory = held.last().ok_or("ZIP destination is unavailable")?;
    let target = parent.join(name);
    for _ in 0..16 {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let instant = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "ZIP staging clock is unavailable")?.as_nanos();
        let stage_name = format!(".wanderer-zip-{:x}-{:x}-{:x}.tmp", std::process::id(), instant, nonce);
        let stage_path = parent.join(&stage_name);
        let Some(mut stage) = create_staging_file(directory, &stage_name)? else { continue; };
        if let Err(error) = write(&mut stage).and_then(|_| stage.sync_all().map_err(|_| "ZIP staging could not be flushed".to_string())) {
            return Err(abandon(&stage, &stage_path, &error));
        }
        if let Err(error) = publish_handle(&stage, directory, name) { return Err(abandon(&stage, &stage_path, &error)); }
        // Publication succeeded. Never dispose this file on a later visibility
        // failure: it is now the user's complete, exclusively created output.
        if let Err(error) = reveal_published(&stage) {
            return Err(format!("Output was created at {}, but it may remain hidden: {error}", target.display()));
        }
        return Ok(target);
    }
    Err("Private ZIP staging names were unavailable".into())
}
