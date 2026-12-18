//! Recoverable, no-replace Windows moves across checked local volumes.

use crate::{
    cross_drive_progress::{Phase, Transfer},
    external_drop_windows::{check_default_stream, checked_children, create_batch_child, create_private_batch_child},
    operation_journal::{Identity, Revision},
    operation_windows_io::{checked_name, folder_id, inspect, rename, requires_vacant},
    tag_identity_windows::TagIdentity,
    workspace_paths_windows::{local_scope, local_scope_for_publication},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, c_void}, fs::{File, OpenOptions}, io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    mem::size_of, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path, ptr::{null, null_mut}, sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Security::{GetKernelObjectSecurity, SetKernelObjectSecurity},
    Storage::FileSystem::{
        CopyFileExW, GetDiskFreeSpaceExW, GetFileInformationByHandle, GetVolumeInformationByHandleW, SetFileInformationByHandle, SetFileTime,
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
        FileBasicInfo, WRITE_DAC, WRITE_OWNER,
    },
};

const MAX_ENTRIES: usize = 8192;
const MAX_DEPTH: usize = 48;
const PERSISTENT_ACLS: u32 = 0x0000_0008;
const NAMED_STREAMS: u32 = 0x0004_0000;
const FAIL_IF_EXISTS: u32 = 1;
const OWNER_GROUP_DACL: u32 = 1 | 2 | 4;
const FILE_EA_INFORMATION: u32 = 7;

#[repr(C)]
struct QueryStatus { status_or_pointer: isize, information: usize }

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationFile(file: HANDLE, status: *mut QueryStatus, output: *mut c_void, length: u32, class: u32) -> i32;
}
static NONCE: AtomicU64 = AtomicU64::new(1);

struct Operation {
    transfer: Transfer,
    total: u64,
    copied: u64,
}

impl Operation {
    fn check(&self) -> Result<(), String> { self.transfer.check() }

    fn progress(&self, phase: Phase, current: u64) {
        self.transfer.emit(phase, self.copied.saturating_add(current).min(self.total), self.total);
    }
}

unsafe extern "system" fn copy_progress(
    _total: i64, transferred: i64, _stream_size: i64, _stream_bytes: i64,
    _stream: u32, _reason: u32, _source: HANDLE, _target: HANDLE, data: *const c_void,
) -> u32 {
    // CopyFileEx invokes this synchronously while the worker owns the operation.
    let op = unsafe { &mut *data.cast_mut().cast::<Operation>() };
    if op.check().is_err() { return 1; } // PROGRESS_CANCEL
    op.progress(Phase::Copying, transferred.max(0) as u64);
    0 // PROGRESS_CONTINUE
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityTransfer {
    source: TagIdentity,
    destination: TagIdentity,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CrossDriveOutcome {
    pub source_path: String,
    pub destination_path: String,
    pub recovery_path: Option<String>,
    pub warning: Option<String>,
    pub status: &'static str,
    tag_relocations: Vec<IdentityTransfer>,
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

fn admissible(file: &File, path: &Path, volume: &Path, directory: bool) -> Result<(Revision, BY_HANDLE_FILE_INFORMATION), String> {
    let revision = inspect(file, path, volume, directory)?;
    let info = metadata(file)?;
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_ENCRYPTED
        | FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM) != 0 {
        return Err("This item's Windows attributes require Explorer to move it".into());
    }
    // The ordinary-tree path cannot prove arbitrary EA representation.
    let mut status = QueryStatus { status_or_pointer: 0, information: 0 };
    let mut ea_size = 0u32;
    let result = unsafe { NtQueryInformationFile(file.as_raw_handle(), &mut status,
        (&mut ea_size as *mut u32).cast(), size_of::<u32>() as u32, FILE_EA_INFORMATION) };
    if result != 0 || status.information != size_of::<u32>() || ea_size != 0 {
        return Err("Use Explorer for files or folders with extended attributes".into());
    }
    check_default_stream(file, path.file_name().and_then(OsStr::to_str).unwrap_or("item"), directory)?;
    Ok((revision, info))
}

fn hash(file: &mut File, expected: u64, op: &Operation) -> Result<[u8; 32], String> {
    file.seek(SeekFrom::Start(0)).map_err(|_| "Could not read this file")?;
    let mut digest = Sha256::new();
    let mut buf = [0u8; 256 * 1024];
    let mut read = 0u64;
    loop {
        op.check()?;
        let size = file.read(&mut buf).map_err(|_| "Could not read this file")?;
        if size == 0 { break; }
        read = read.checked_add(size as u64).ok_or("File length changed")?;
        if read > expected { return Err("File length changed during Move".into()); }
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

fn open_source(path: &Path, directory: bool, retiring: bool) -> Result<File, String> {
    OpenOptions::new().access_mode(FILE_GENERIC_READ | if retiring { DELETE } else { 0 })
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 })
        .open(path).map_err(|error| format!("Source item unavailable at {} ({error})", path.display()))
}

fn open_stage(path: &Path, directory: bool, publish: bool) -> Result<File, String> {
    OpenOptions::new().access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | WRITE_DAC | WRITE_OWNER | if publish { DELETE } else { 0 })
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 })
        .open(path).map_err(|error| format!("Could not check the staged item at {} ({error})", path.display()))
}

struct Plan {
    name: String,
    kind: Kind,
    source: Revision,
    meta: BY_HANDLE_FILE_INFORMATION,
    destination: Option<Identity>,
    security: Option<[u8; 32]>,
}
enum Kind { File { digest: Option<[u8; 32]> }, Directory(Vec<Plan>) }

impl Plan {
    fn directory(&self) -> bool { matches!(self.kind, Kind::Directory(_)) }
}

fn list(file: &File, left: usize) -> Result<Vec<(String, bool)>, String> {
    let mut items = checked_children(file, left, true)?;
    items.sort_unstable();
    Ok(items)
}

fn plan(source: &Path, volume: &Path, file: &File, name: String, directory: bool, depth: usize,
    left: &mut usize, op: &mut Operation) -> Result<Plan, String> {
    op.check()?;
    if depth > MAX_DEPTH || *left == 0 { return Err("This folder has too many entries or is too deeply nested to move safely".into()); }
    *left -= 1;
    checked_name(&name)?;
    let (revision, meta) = admissible(file, source, volume, directory)?;
    let kind = if directory {
        let mut nested = Vec::new();
        for (name, directory) in list(file, *left)? {
            let path = source.join(&name);
            let child = open_source(&path, directory, false)?;
            nested.push(plan(&path, volume, &child, name, directory, depth + 1, left, op)?);
        }
        Kind::Directory(nested)
    } else {
        op.total = op.total.checked_add(revision.size).ok_or("Move size could not be calculated")?;
        Kind::File { digest: None }
    };
    if inspect(file, source, volume, directory)? != revision { return Err("The source changed while planning the Move".into()); }
    Ok(Plan { name, kind, source: revision, meta, destination: None, security: None })
}

fn preserve(stage: &File, before: &BY_HANDLE_FILE_INFORMATION, mut original_acl: Vec<u8>, directory: bool) -> Result<(), String> {
    if directory && metadata(stage)?.dwFileAttributes != before.dwFileAttributes {
        let info = FILE_BASIC_INFO { FileAttributes: before.dwFileAttributes, ..Default::default() };
        if unsafe { SetFileInformationByHandle(stage.as_raw_handle(), FileBasicInfo, (&info as *const FILE_BASIC_INFO).cast(), size_of::<FILE_BASIC_INFO>() as u32) } == 0 {
            return Err("Could not preserve folder attributes".into());
        }
    }
    if unsafe { SetFileTime(stage.as_raw_handle(), &before.ftCreationTime, null(), &before.ftLastWriteTime) } == 0 {
        return Err("Could not preserve item timestamps".into());
    }
    if security(stage)? != original_acl && unsafe {
        SetKernelObjectSecurity(stage.as_raw_handle(), OWNER_GROUP_DACL, original_acl.as_mut_ptr().cast())
    } == 0 {
        return Err("Could not preserve item security".into());
    }
    if !same_metadata(before, &metadata(stage)?) || security(stage)? != original_acl {
        return Err("Item metadata differs from the original".into());
    }
    Ok(())
}
fn stage_tree(node: &mut Plan, source: &Path, source_volume: &Path, stage: &Path, stage_name: &str,
    stage_parent: &File, stage_volume: &Path, root: bool, op: &mut Operation) -> Result<File, String> {
    op.check()?;
    let directory = node.directory();
    let mut input = open_source(source, directory, false)?;
    let (original, before) = admissible(&input, source, source_volume, directory)?;
    if original != node.source || !same_metadata(&before, &node.meta) { return Err("The source changed before copying".into()); }
    let acl = security(&input)?;
    let output = match &mut node.kind {
        Kind::Directory(children) => {
            // The outer staging directory is owner-private. The child is
            // created relative to its held parent, never reopened on collision.
            drop(create_batch_child(stage_parent, stage_name, true)?);
            let output = open_stage(stage, true, root)?;
            inspect(&output, stage, stage_volume, true)?;
            for child in children {
                let name = child.name.clone();
                stage_tree(child, &source.join(&name), source_volume,
                    &stage.join(&name), &name, &output, stage_volume, false, op)?;
            }
            output
        }
        Kind::File { digest } => {
            let (from, to) = (wide(source), wide(stage));
            if unsafe { CopyFileExW(from.as_ptr(), to.as_ptr(), Some(copy_progress),
                (op as *mut Operation).cast(), null_mut(), FAIL_IF_EXISTS) } == 0 {
                op.check()?;
                return Err(format!("File copy stopped ({})", io::Error::last_os_error()));
            }
            op.copied = op.copied.checked_add(original.size).ok_or("Move size could not be calculated")?;
            let mut output = open_stage(stage, false, root)?;
            admissible(&output, stage, stage_volume, false)?;
            let source_hash = hash(&mut input, original.size, op)?;
            if source_hash != hash(&mut output, original.size, op)? { return Err("The copy differs from the original".into()); }
            *digest = Some(source_hash);
            output
        }
    };
    if inspect(&input, source, source_volume, directory)? != original || security(&input)? != acl {
        return Err("The source changed during copying".into());
    }
    let acl_hash: [u8; 32] = Sha256::digest(&acl).into();
    preserve(&output, &before, acl, directory)?;
    if !directory {
        output.sync_all().map_err(|error| format!("Could not flush the staged copy ({error})"))?;
    }
    let (revision, _) = admissible(&output, stage, stage_volume, directory)?;
    node.destination = Some(revision.identity);
    node.security = Some(acl_hash);
    Ok(output)
}

fn check_tree(node: &Plan, path: &Path, volume: &Path, file: &File, destination: bool, relocated: bool,
    verify_bytes: bool, op: &Operation) -> Result<(), String> {
    op.check()?;
    let directory = node.directory();
    let (current, meta) = admissible(file, path, volume, directory)?;
    let acl_hash: [u8; 32] = Sha256::digest(security(file)?).into();
    let identity = if destination { node.destination.as_ref().ok_or("Missing destination identity")? } else { &node.source.identity };
    if !identity.same_object(&current.identity) || !same_metadata(&node.meta, &meta) ||
        (!destination && !relocated && current != node.source) ||
        Some(acl_hash) != node.security {
        return Err("An item changed while moving. Check the original and destination.".into());
    }
    if let Kind::Directory(children) = &node.kind {
        let listed = list(file, children.len().saturating_add(1))?;
        if listed.len() != children.len() || listed.iter().zip(children).any(|((name, directory), child)|
            name != &child.name || *directory != child.directory()) {
            return Err("The folder contents changed while moving".into());
        }
        for child in children {
            let child_path = path.join(&child.name);
            let opened = open_source(&child_path, child.directory(), false)?;
            check_tree(child, &child_path, volume, &opened, destination, false, verify_bytes, op)?;
        }
    } else if verify_bytes && let Kind::File { digest: Some(digest) } = &node.kind {
        // Re-read exact bytes before allowing publication. Memory is fixed-size.
        let mut reading = file.try_clone().map_err(|_| "Could not read the checked file")?;
        if &hash(&mut reading, node.source.size, op)? != digest {
            return Err("A file changed while moving".into());
        }
    }
    Ok(())
}

fn make_tag(path: &Path, id: &Identity, is_directory: bool) -> TagIdentity {
    TagIdentity {
        path: path.to_string_lossy().into_owned(),
        volume_guid: id.volume.clone(), volume_serial: id.serial.to_string(),
        file_id: id.file_id, creation_time: id.created.to_string(), is_directory,
    }
}

fn transfer_tags(node: &Plan, source: &Path, target: &Path, requested: &[TagIdentity], out: &mut Vec<IdentityTransfer>) {
    if let Some(destination) = &node.destination {
        let source = make_tag(source, &node.source.identity, node.directory());
        // Path equality is a scoping hint only; comparison requires every
        // native identity field and the exact type.
        if let Some(matched) = requested.iter().find(|item| item.path.eq_ignore_ascii_case(&source.path)
            && item.volume_guid.eq_ignore_ascii_case(&source.volume_guid)
            && item.volume_serial == source.volume_serial && item.file_id == source.file_id
            && item.creation_time == source.creation_time && item.is_directory == source.is_directory) {
            out.push(IdentityTransfer { source: matched.clone(), destination: make_tag(target, destination, node.directory()) });
        }
    }
    if let Kind::Directory(children) = &node.kind {
        for child in children { transfer_tags(child, &source.join(&child.name), &target.join(&child.name), requested, out); }
    }
}

pub(crate) fn move_candidate(source: &Path, target_directory: &Path, name: &str, profile_directory: &Path,
    directory: bool, tags: Vec<TagIdentity>, transfer: Transfer) -> Result<CrossDriveOutcome, String> {
    let mut op = Operation { transfer, total: 0, copied: 0 };
    op.check()?;
    checked_name(name)?;
    if tags.len() > MAX_ENTRIES { return Err("Too many tagged items to move in one operation".into()); }
    let source_name = source.file_name().and_then(OsStr::to_str).ok_or("Source name is unavailable")?;
    checked_name(source_name)?;
    let origin = local_scope(source.parent().ok_or("Source folder is unavailable")?)?;
    let target = local_scope_for_publication(target_directory, target_directory)?;
    let profile = local_scope(profile_directory)?;
    if origin.same_volume(&target) { return Err("Use the ordinary same-drive Move".into()); }
    let required = PERSISTENT_ACLS | NAMED_STREAMS;
    if volume_flags(origin.directory())? & required != required || volume_flags(target.directory())? & required != required {
        return Err("Cross-drive Move needs volumes that preserve Windows file metadata".into());
    }
    if volume_flags(profile.directory())? & PERSISTENT_ACLS == 0 {
        return Err("Wanderer’s local data folder cannot protect a private Move receipt".into());
    }
    requires_vacant(&target.io_path(), name)?;
    let source_io = origin.io_path().join(source_name);
    let target_io = target.io_path().join(name);
    let source_display = origin.identity().join(source_name);
    let target_display = target.identity().join(name);
    let source_handle = open_source(&source_io, directory, false)?;
    let mut left = MAX_ENTRIES;
    let mut layout = plan(&source_io, origin.volume_root(), &source_handle, source_name.into(), directory, 0, &mut left, &mut op)?;
    op.check()?;
    origin.verify_drive_mapping()?;
    target.verify_drive_mapping()?;
    let target_wide = wide(target.volume_root());
    let mut free = 0u64;
    // Advisory only: quotas/free space may change while copying. The
    // staged transfer must still handle write failures without retiring.
    if unsafe { GetDiskFreeSpaceExW(target_wide.as_ptr(), &mut free, null_mut(), null_mut()) } != 0 && free < op.total {
        return Err("There is not enough free space on the destination drive".into());
    }

    let n = NONCE.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Clock is unavailable")?.as_nanos();
    let token = format!("{t:x}-{:x}-{n:x}", std::process::id());
    let staging_name = format!(".wanderer-staging-{token}");
    let staging = create_private_batch_child(target.directory(), &staging_name, true)?;
    let staging_io = target.io_path().join(&staging_name);
    let staging_display = target.identity().join(&staging_name);
    inspect(&staging, &staging_io, target.volume_root(), true)?;
    let stage_io = staging_io.join("content");
    op.progress(Phase::Copying, 0);
    let staging_error = |reason: String| format!("{reason} The original remains. Private staging folder: {}", staging_display.display());
    let staged = stage_tree(&mut layout, &source_io, origin.volume_root(), &stage_io, "content",
        &staging, target.volume_root(), true, &mut op).map_err(&staging_error)?;
    // Reopen the root with DELETE only after every source read handle closes.
    drop(source_handle);
    let exclusive_source = open_source(&source_io, directory, true).map_err(&staging_error)?;
    op.progress(Phase::Verifying, 0);
    check_tree(&layout, &source_io, origin.volume_root(), &exclusive_source, false, false, true, &op).map_err(&staging_error)?;
    op.check().map_err(&staging_error)?;

    let recovery_name = format!("Wanderer Recovery {token}");
    let recovery = create_private_batch_child(origin.directory(), &recovery_name, true).map_err(&staging_error)?;
    let recovery_io = origin.io_path().join(&recovery_name);
    let recovery_display = origin.identity().join(&recovery_name).join(source_name);
    let recovery_dir = inspect(&recovery, &recovery_io, origin.volume_root(), true)?.identity;
    let mut journal = create_private_batch_child(profile.directory(), &format!("cross-move-{token}.jsonl"), false)
        .map_err(&staging_error)?;
    let stage_id = layout.destination.as_ref().ok_or("Missing verified staging identity")?;
    append_record(&mut journal, &serde_json::json!({
        "version": 1, "phase": "publish_destination", "directory": directory,
        "source": source_display, "destination": target_display, "recovery": recovery_display,
        "sourceNative": source_io, "destinationNative": target_io, "recoveryNative": recovery_io.join(source_name),
        "sourceId": layout.source.identity, "sourceParentId": folder_id(&origin)?,
        "destinationParentId": folder_id(&target)?, "recoveryParentId": recovery_dir, "stagedId": stage_id,
    })).map_err(&staging_error)?;
    origin.verify_drive_mapping()?;
    target.verify_drive_mapping()?;
    profile.verify_drive_mapping()?;
    op.transfer.begin_publish().map_err(&staging_error)?;
    op.progress(Phase::Publishing, 0);
    rename(&staged, target.directory(), name).map_err(&staging_error)?;
    let mut outcome = CrossDriveOutcome {
        source_path: source_display.to_string_lossy().into_owned(), destination_path: target_display.to_string_lossy().into_owned(),
        recovery_path: None, warning: None, status: "copied_source_retained", tag_relocations: Vec::new(),
    };
    let retirement = (|| -> Result<(), String> {
        check_tree(&layout, &target_io, target.volume_root(), &staged, true, true, false, &op)?;
        let destination = inspect(&staged, &target_io, target.volume_root(), directory)?;
        append_record(&mut journal, &serde_json::json!({ "phase": "retire_source", "destinationId": destination.identity }))?;
        rename(&exclusive_source, &recovery, source_name)
    })();
    if let Err(reason) = retirement {
        outcome.warning = Some(format!("The destination was published and the original remains in place. {reason}"));
        return Ok(outcome);
    }
    outcome.recovery_path = Some(recovery_display.to_string_lossy().into_owned());
    outcome.status = "moved_recoverable";
    let verified = (|| -> Result<(), String> {
        let path = recovery_io.join(source_name);
        check_tree(&layout, &path, origin.volume_root(), &exclusive_source, false, true, false, &op)?;
        let recovered = inspect(&exclusive_source, &path, origin.volume_root(), directory)?;
        append_record(&mut journal, &serde_json::json!({ "phase": "completed", "recoveryId": recovered.identity }))
    })();
    if let Err(reason) = verified {
        outcome.status = "recovery_needs_review";
        outcome.warning = Some(format!("Check the destination and recovery path before retrying. {reason}"));
    } else {
        transfer_tags(&layout, &source_display, &target_display, &tags, &mut outcome.tag_relocations);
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
    let path = Path::new(&current.path);
    let profile = local_scope(profile_directory).ok()?;
    // The tagged item can be the original root or a child of a recovered
    // folder. Never recognize a backup merely from a directory's name.
    path.ancestors().take(MAX_DEPTH + 1).find_map(|root| {
        let parent = root.parent()?;
        let name = parent.file_name()?.to_str()?;
        let prefix = "Wanderer Recovery ";
        if !name.get(..prefix.len())?.eq_ignore_ascii_case(prefix) { return None; }
        let token = name.get(prefix.len()..)?;
        let parts: Vec<_> = token.split('-').collect();
        if parts.len() != 3 || parts.iter().zip([32, 8, 16]).any(|(part, max)| {
            part.is_empty() || part.len() > max || !part.bytes().all(|byte| byte.is_ascii_hexdigit())
        }) { return None; }

        let receipt_path = profile.io_path().join(format!("cross-move-{token}.jsonl"));
        let receipt = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&receipt_path).ok()?;
        inspect(&receipt, &receipt_path, profile.volume_root(), false).ok()?;
        let mut first_line = Vec::new();
        BufReader::new(receipt.take(64 * 1024)).read_until(b'\n', &mut first_line).ok()?;
        if first_line.last() != Some(&b'\n') { return None; }
        let intent: RecoveryIntent = serde_json::from_slice(&first_line).ok()?;
        if intent.version != 1 || intent.phase != "publish_destination" { return None; }

        let recovery = local_scope(parent).ok()?;
        let actual_path = recovery.io_path().join(root.file_name()?);
        if !actual_path.to_str()?.eq_ignore_ascii_case(&intent.recovery_native)
            || !intent.recovery_parent_id.same_object(&folder_id(&recovery).ok()?) { return None; }
        let directory = !root.eq(path) || current.is_directory;
        let file = open_source(&actual_path, directory, false).ok()?;
        let observed = inspect(&file, &actual_path, recovery.volume_root(), directory).ok()?;
        if !intent.source_id.same_object(&observed.identity) { return None; }
        // The record and surviving root are enough even if the process was
        // interrupted before it appended the final receipt.
        Some(())
    })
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
