//! Unregistered cross-volume copy candidate for an ordinary regular file.
//! This deliberately preserves the source. It must not be called "Move"
//! until source retirement is recoverable and Windows-native tested.

use crate::{
    external_drop_windows::check_default_stream,
    operation_windows_io::{checked_name, inspect, rename},
    workspace_paths_windows::{local_scope, local_scope_for_publication},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr, fs::{File, OpenOptions}, io::{self, Read, Seek, SeekFrom},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path, ptr::null_mut, sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Security::GetKernelObjectSecurity,
    Storage::FileSystem::{
        CopyFileExW, GetFileInformationByHandle, GetVolumeInformationByHandleW,
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_COMPRESSED,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE,
        FILE_ATTRIBUTE_SYSTEM, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_READ, FILE_FLAG_OPEN_REPARSE_POINT,
    },
};

const LIMIT: u64 = 1024 * 1024 * 1024;
const PERSISTENT_ACLS: u32 = 0x0000_0008;
const NAMED_STREAMS: u32 = 0x0004_0000;
const FAIL_IF_EXISTS: u32 = 1;
const OWNER_GROUP_DACL: u32 = 1 | 2 | 4;
static NONCE: AtomicU64 = AtomicU64::new(1);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CrossDriveOutcome {
    pub source_path: String,
    pub destination_path: String,
    /// Always `copied_source_retained`; this is not a completed Move.
    pub status: &'static str,
}

fn wide(path: &Path) -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() }

fn volume_flags(handle: &File) -> Result<u32, String> {
    let mut flags = 0;
    if unsafe { GetVolumeInformationByHandleW(handle.as_raw_handle(), null_mut(), 0,
        null_mut(), null_mut(), &mut flags, null_mut(), 0) } == 0 {
        return Err("Could not inspect this volume's metadata support".into());
    }
    Ok(flags)
}

fn security(file: &File) -> Result<Vec<u8>, String> {
    let mut needed = 0;
    unsafe { GetKernelObjectSecurity(file.as_raw_handle(), OWNER_GROUP_DACL, null_mut(), 0, &mut needed) };
    if needed == 0 || needed > 64 * 1024 { return Err("File security cannot be compared".into()); }
    let mut descriptor = vec![0u8; needed as usize];
    if unsafe { GetKernelObjectSecurity(file.as_raw_handle(), OWNER_GROUP_DACL,
        descriptor.as_mut_ptr().cast(), needed, &mut needed) } == 0 {
        return Err("File security cannot be compared".into());
    }
    descriptor.truncate(needed as usize);
    Ok(descriptor)
}

fn metadata(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION, String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err("File metadata is unavailable".into());
    }
    Ok(info)
}

fn admissible(file: &File, path: &Path, volume: &Path) -> Result<BY_HANDLE_FILE_INFORMATION, String> {
    inspect(file, path, volume, false)?; // path, GUID, file ID, no reparse or hard links
    let info = metadata(file)?;
    if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT
        | FILE_ATTRIBUTE_ENCRYPTED | FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE
        | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM) != 0 {
        return Err("This file's Windows attributes require Explorer to move it".into());
    }
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    if size > LIMIT { return Err("Cross-drive Move currently supports files up to 1 GB".into()); }
    check_default_stream(file, path.file_name().and_then(OsStr::to_str).unwrap_or("file"), false)?;
    Ok(info)
}

fn hash(file: &mut File, expected: u64) -> Result<[u8; 32], String> {
    file.seek(SeekFrom::Start(0)).map_err(|_| "Could not read this file")?;
    let mut digest = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut read = 0u64;
    loop {
        let size = file.read(&mut buf).map_err(|_| "Could not read this file")?;
        if size == 0 { break; }
        read = read.checked_add(size as u64).ok_or("File length changed")?;
        if read > LIMIT { return Err("File length changed".into()); }
        digest.update(&buf[..size]);
    }
    if read != expected { return Err("File length changed during Move".into()); }
    Ok(digest.finalize().into())
}

fn same_metadata(a: &BY_HANDLE_FILE_INFORMATION, b: &BY_HANDLE_FILE_INFORMATION) -> bool {
    a.nFileSizeHigh == b.nFileSizeHigh && a.nFileSizeLow == b.nFileSizeLow
        && a.ftCreationTime.dwHighDateTime == b.ftCreationTime.dwHighDateTime
        && a.ftCreationTime.dwLowDateTime == b.ftCreationTime.dwLowDateTime
        && a.ftLastWriteTime.dwHighDateTime == b.ftLastWriteTime.dwHighDateTime
        && a.ftLastWriteTime.dwLowDateTime == b.ftLastWriteTime.dwLowDateTime
        && a.dwFileAttributes == b.dwFileAttributes
}

/// Caller passes display paths from a fresh native folder listing. The
/// authoritative I/O paths are bound separately to both checked volume GUIDs.
pub(crate) fn copy_candidate(source: &Path, target_directory: &Path, name: &str) -> Result<CrossDriveOutcome, String> {
    checked_name(name)?;
    let source_name = source.file_name().and_then(OsStr::to_str).ok_or("Source name is unavailable")?;
    checked_name(source_name)?;
    let origin = local_scope(source.parent().ok_or("Source folder is unavailable")?)?;
    let target = local_scope_for_publication(target_directory, target_directory)?;
    if origin.same_volume(&target) { return Err("Use the ordinary same-drive Move".into()); }
    if volume_flags(origin.directory())? & (PERSISTENT_ACLS | NAMED_STREAMS) != (PERSISTENT_ACLS | NAMED_STREAMS)
        || volume_flags(target.directory())? & (PERSISTENT_ACLS | NAMED_STREAMS) != (PERSISTENT_ACLS | NAMED_STREAMS) {
        return Err("Cross-drive Move needs two volumes with persistent file metadata".into());
    }
    let source_io = origin.io_path().join(source_name);
    let target_io = target.io_path().join(name);
    let mut source_file = OpenOptions::new().access_mode(FILE_GENERIC_READ)
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&source_io).map_err(|_| "Source file is unavailable or in use")?;
    let before = admissible(&source_file, &source_io, origin.volume_root())?;
    let source_id = inspect(&source_file, &source_io, origin.volume_root(), false)?.identity;
    let bytes = (u64::from(before.nFileSizeHigh) << 32) | u64::from(before.nFileSizeLow);
    let source_hash = hash(&mut source_file, bytes)?;
    let source_security = security(&source_file)?;
    if std::fs::symlink_metadata(&target_io).is_ok() {
        return Err("That destination name already exists. Nothing was replaced.".into());
    }
    origin.verify_drive_mapping()?;
    target.verify_drive_mapping()?;

    let (stage_io, stage_display) = {
        let mut chosen = None;
        for _ in 0..12 {
            let n = NONCE.fetch_add(1, Ordering::Relaxed);
            let t = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Clock is unavailable")?.as_nanos();
            let temporary = format!(".wanderer-move-{t:x}-{n:x}.tmp");
            let stage_io = target.io_path().join(&temporary);
            let from = wide(&source_io);
            let into = wide(&stage_io);
            let copied = unsafe { CopyFileExW(from.as_ptr(), into.as_ptr(), None, null_mut(), null_mut(), FAIL_IF_EXISTS) };
            if copied != 0 { chosen = Some((stage_io, target.identity().join(temporary))); break; }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::AlreadyExists { continue; }
            return Err(format!("Copy stopped; source remains. Check for a partial staging file at {} ({error})", target.identity().join(temporary).display()));
        }
        chosen.ok_or("A unique staging name could not be created")?
    };
    let mut staged = OpenOptions::new().access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)
        .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&stage_io).map_err(|_| format!("The source remains; inspect the copied file at {}", stage_display.display()))?;
    let staged_info = admissible(&staged, &stage_io, target.volume_root())?;
    let staged_hash = hash(&mut staged, bytes)?;
    if !same_metadata(&before, &staged_info) || staged_hash != source_hash || security(&staged)? != source_security {
        return Err(format!("The copy differs from the source; the source remains. Inspect {}", stage_display.display()));
    }
    staged.sync_all().map_err(|_| format!("The copy could not be flushed; the source remains. Inspect {}", stage_display.display()))?;
    drop(source_file);
    let mut exclusive_source = OpenOptions::new().access_mode(FILE_GENERIC_READ)
        .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&source_io).map_err(|_| "Source changed or is in use; the staged copy remains".to_owned())?;
    let current = admissible(&exclusive_source, &source_io, origin.volume_root())?;
    if inspect(&exclusive_source, &source_io, origin.volume_root(), false)?.identity != source_id
        || !same_metadata(&before, &current) || hash(&mut exclusive_source, bytes)? != source_hash
        || security(&exclusive_source)? != source_security {
        return Err(format!("The source changed; it was not removed. Inspect {}", stage_display.display()));
    }
    origin.verify_drive_mapping()?;
    target.verify_drive_mapping()?;
    rename(&staged, target.directory(), name).map_err(|reason| format!("The source remains; staging copy is at {}. {reason}", stage_display.display()))?;
    // This code never retires the source. Promotion to a Move requires a
    // recoverable, journaled retirement and an exact native item receipt.
    Ok(CrossDriveOutcome {
        source_path: origin.identity().join(source_name).to_string_lossy().into_owned(),
        destination_path: target.identity().join(name).to_string_lossy().into_owned(),
        status: "copied_source_retained",
    })
}
