//! Unregistered, recoverable cross-volume Move prototype for a regular file.
//! It never permanently deletes or overwrites data. Native Windows acceptance
//! is required before any command exposes it.

use crate::{
    external_drop_windows::{check_default_stream, create_private_batch_child},
    operation_journal::Identity,
    operation_windows_io::{checked_name, folder_id, inspect, rename, requires_vacant},
    tag_identity_windows::TagIdentity,
    workspace_paths_windows::{local_scope, local_scope_for_publication},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr, fs::{File, OpenOptions}, io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path, ptr::{null, null_mut}, sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Security::{GetKernelObjectSecurity, SetKernelObjectSecurity},
    Storage::FileSystem::{
        CopyFileExW, GetFileInformationByHandle, GetVolumeInformationByHandleW, SetFileTime,
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_COMPRESSED,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE,
        FILE_ATTRIBUTE_SYSTEM, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_READ, FILE_FLAG_OPEN_REPARSE_POINT, WRITE_DAC, WRITE_OWNER,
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
    pub recovery_path: Option<String>,
    pub warning: Option<String>,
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
pub(crate) fn move_candidate(source: &Path, target_directory: &Path, name: &str, profile_directory: &Path) -> Result<CrossDriveOutcome, String> {
    checked_name(name)?;
    let source_name = source.file_name().and_then(OsStr::to_str).ok_or("Source name is unavailable")?;
    checked_name(source_name)?;
    let origin = local_scope(source.parent().ok_or("Source folder is unavailable")?)?;
    let target = local_scope_for_publication(target_directory, target_directory)?;
    let profile = local_scope(profile_directory)?;
    if origin.same_volume(&target) { return Err("Use the ordinary same-drive Move".into()); }
    if volume_flags(origin.directory())? & (PERSISTENT_ACLS | NAMED_STREAMS) != (PERSISTENT_ACLS | NAMED_STREAMS)
        || volume_flags(target.directory())? & (PERSISTENT_ACLS | NAMED_STREAMS) != (PERSISTENT_ACLS | NAMED_STREAMS) {
        return Err("Cross-drive Move needs two volumes with persistent file metadata".into());
    }
    let source_io = origin.io_path().join(source_name);
    let target_io = target.io_path().join(name);
    let source_display = origin.identity().join(source_name);
    let target_display = target.identity().join(name);
    let mut source_file = OpenOptions::new().access_mode(FILE_GENERIC_READ)
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&source_io).map_err(|_| "Source file is unavailable or in use")?;
    let before = admissible(&source_file, &source_io, origin.volume_root())?;
    let source_id = inspect(&source_file, &source_io, origin.volume_root(), false)?.identity;
    let bytes = (u64::from(before.nFileSizeHigh) << 32) | u64::from(before.nFileSizeLow);
    let source_hash = hash(&mut source_file, bytes)?;
    let mut source_security = security(&source_file)?;
    requires_vacant(&target.io_path(), name)?;
    origin.verify_drive_mapping()?;
    target.verify_drive_mapping()?;

    let n = NONCE.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Clock is unavailable")?.as_nanos();
    let token = format!("{t:x}-{:x}-{n:x}", std::process::id());
    let stage_dir_name = format!(".wanderer-staging-{token}");
    let staged_dir = create_private_batch_child(target.directory(), &stage_dir_name, true)?;
    let staged_directory = target.io_path().join(&stage_dir_name);
    inspect(&staged_dir, &staged_directory, target.volume_root(), true)?;
    let stage_io = staged_directory.join("content");
    let stage_display = target.identity().join(&stage_dir_name).join("content");
    let (from, into) = (wide(&source_io), wide(&stage_io));
    if unsafe { CopyFileExW(from.as_ptr(), into.as_ptr(), None, null_mut(), null_mut(), FAIL_IF_EXISTS) } == 0 {
        return Err(format!("Copy stopped; the source remains. Private staging folder: {} ({})", stage_display.display(), io::Error::last_os_error()));
    }
    let mut staged = OpenOptions::new().access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE | WRITE_DAC | WRITE_OWNER)
        .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&stage_io)
        .map_err(|_| format!("The source remains; the copy is at {}", stage_display.display()))?;
    admissible(&staged, &stage_io, target.volume_root())?;
    if unsafe { SetFileTime(staged.as_raw_handle(), &before.ftCreationTime, null(), &before.ftLastWriteTime) } == 0 {
        return Err(format!("Could not preserve file timestamps. The source remains. Private copy: {}", stage_display.display()));
    }
    if security(&staged)? != source_security && unsafe {
        SetKernelObjectSecurity(staged.as_raw_handle(), OWNER_GROUP_DACL, source_security.as_mut_ptr().cast())
    } == 0 {
        return Err(format!("Could not preserve file security. The source remains. Private copy: {}", stage_display.display()));
    }
    let staged_info = admissible(&staged, &stage_io, target.volume_root())?;
    let staged_hash = hash(&mut staged, bytes)?;
    if !same_metadata(&before, &staged_info) || staged_hash != source_hash || security(&staged)? != source_security {
        return Err(format!("The copy differs from the source; the source remains. Inspect {}", stage_display.display()));
    }
    staged.sync_all().map_err(|_| format!("The copy could not be flushed; the source remains. Inspect {}", stage_display.display()))?;
    drop(source_file);
    let mut exclusive_source = OpenOptions::new().access_mode(FILE_GENERIC_READ | DELETE)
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
    profile.verify_drive_mapping()?;
    let mut outcome = CrossDriveOutcome {
        source_path: source_display.to_string_lossy().into_owned(),
        destination_path: target_display.to_string_lossy().into_owned(),
        recovery_path: None, warning: None, status: "copied_source_retained",
    };
    // Retire the exact held original into an owner-private, exclusive directory
    // on the source drive. No temporary or final name is ever reopened for a
    // destructive operation. Keep a durable record even if the process stops.
    let recovery_name = format!("Wanderer Recovery {token}");
    let recovery = create_private_batch_child(origin.directory(), &recovery_name, true)?;
    let recovery_io = origin.io_path().join(&recovery_name);
    let recovery_display = origin.identity().join(&recovery_name).join(source_name);
    let recovery_dir = inspect(&recovery, &recovery_io, origin.volume_root(), true)?.identity;
    let name_for_log = format!("cross-move-{token}.jsonl");
    let mut journal = create_private_batch_child(profile.directory(), &name_for_log, false)?;
    let record = serde_json::json!({
        "version": 1,
        "phase": "publish_destination",
        "source": source_display,
        "destination": target_display,
        "recovery": recovery_display,
        "sourceNative": source_io,
        "destinationNative": target_io,
        "recoveryNative": recovery_io.join(source_name),
        "sourceId": source_id,
        "sourceParentId": folder_id(&origin)?,
        "destinationParentId": folder_id(&target)?,
        "recoveryParentId": recovery_dir,
        "stagedId": inspect(&staged, &stage_io, target.volume_root(), false)?.identity,
    });
    append_record(&mut journal, &record)?;
    rename(&staged, target.directory(), name)
        .map_err(|reason| format!("The source remains; the staging copy is at {}. {reason}", stage_display.display()))?;
    let retirement = (|| -> Result<(), String> {
        let destination = inspect(&staged, &target_io, target.volume_root(), false)?;
        if !same_metadata(&before, &metadata(&staged)?) || security(&staged)? != source_security {
            return Err("The destination metadata changed after publication".into());
        }
        append_record(&mut journal, &serde_json::json!({ "phase": "retire_source", "destinationId": destination.identity }))?;
        rename(&exclusive_source, &recovery, source_name)?;
        Ok(())
    })();
    if let Err(reason) = retirement {
        outcome.warning = Some(format!("The destination was published and the original remains in place. {reason}"));
        return Ok(outcome);
    }
    outcome.recovery_path = Some(recovery_display.to_string_lossy().into_owned());
    outcome.status = "moved_recoverable";
    let verify = (|| -> Result<(), String> {
        let recovered = inspect(&exclusive_source, &recovery_io.join(source_name), origin.volume_root(), false)?;
        if !source_id.same_object(&recovered.identity) { return Err("Could not confirm the recovery file".into()); }
        append_record(&mut journal, &serde_json::json!({ "phase": "completed", "recoveryId": recovered.identity }))
    })();
    if let Err(reason) = verify {
        outcome.status = "recovery_needs_review";
        outcome.warning = Some(format!("Check the destination and the recovery path before retrying. {reason}"));
    }
    Ok(outcome)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecoveryIntent {
    version: u32,
    phase: String,
    recovery_native: String,
    source_id: Identity,
    recovery_parent_id: Identity,
}

// A generated directory name is only a way to locate one receipt. It is
// not evidence that an ordinary file is a recovery original.
fn recorded_recovery(current: &TagIdentity, profile_directory: &Path) -> Option<()> {
    if current.is_directory { return None; }
    let path = Path::new(&current.path);
    let parent = path.parent()?;
    let name = parent.file_name()?.to_str()?;
    let prefix = "Wanderer Recovery ";
    if !name.get(..prefix.len())?.eq_ignore_ascii_case(prefix) { return None; }
    let token = name.get(prefix.len()..)?;
    let parts: Vec<_> = token.split('-').collect();
    if parts.len() != 3 || parts.iter().zip([32, 8, 16]).any(|(part, max)| {
        part.is_empty() || part.len() > max || !part.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) { return None; }

    let profile = local_scope(profile_directory).ok()?;
    let receipt_path = profile.io_path().join(format!("cross-move-{token}.jsonl"));
    let receipt = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&receipt_path).ok()?;
    inspect(&receipt, &receipt_path, profile.volume_root(), false).ok()?;
    let mut first_line = Vec::new();
    BufReader::new(receipt.take(64 * 1024)).read_until(b'\n', &mut first_line).ok()?;
    if first_line.last() != Some(&b'\n') { return None; }
    let intent: RecoveryIntent = serde_json::from_slice(&first_line).ok()?;
    if intent.version != 1 || intent.phase != "publish_destination" { return None; }
    let id = Identity {
        volume: current.volume_guid.clone(),
        serial: current.volume_serial.parse().ok()?,
        file_id: current.file_id,
        created: current.creation_time.parse().ok()?,
    };
    if !intent.source_id.same_object(&id) { return None; }

    let recovery = local_scope(parent).ok()?;
    let actual_path = recovery.io_path().join(path.file_name()?);
    if !actual_path.to_str()?.eq_ignore_ascii_case(&intent.recovery_native)
        || !intent.recovery_parent_id.same_object(&folder_id(&recovery).ok()?) {
        return None;
    }
    // The intent is flushed before the rename. The exact current path and
    // source identity are sufficient even if the final receipt was interrupted.
    Some(())
}

pub(crate) fn is_recorded_recovery(current: &TagIdentity, profile_directory: &Path) -> bool {
    recorded_recovery(current, profile_directory).is_some()
}

fn append_record(file: &mut File, record: &serde_json::Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(record).map_err(|_| "Could not encode the Move receipt")?;
    if bytes.len() > 64 * 1024 { return Err("The Move receipt is too large".into()); }
    bytes.push(b'\n');
    file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|_| "Could not save the Move receipt".into())
}
