//! A checked copy followed by source-side recovery, never copy-and-delete.
use crate::{editor_save_as::open_beneath,
    operation_journal::Revision,
    operation_linux_io::{checked_name, create_batch_child, file_name, folder_id, inspect, local_scope, open_item, raw_move, requires_vacant, LocalFolder},
    workspace_paths_linux as paths};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    ffi::CString, fs::{File, Metadata, OpenOptions}, io::{Read, Seek, SeekFrom, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt}, path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const LIMIT: u64 = 1024 * 1024 * 1024;
const STAGE: &str = "content";
const RECOVERY: &str = "original";
static NONCE: AtomicU64 = AtomicU64::new(1);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CrossDriveOutcome {
    source_path: String,
    destination_path: String,
    recovery_path: Option<String>,
    warning: Option<String>,
    status: &'static str,
}

fn fd_path(file: &File) -> PathBuf { PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())) }

fn meta(file: &File) -> Result<Metadata, String> {
    let info = file.metadata().map_err(|_| "The file is unavailable")?;
    if !info.is_file() || info.nlink() != 1 || info.len() > LIMIT
        || info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o7000 != 0
        || unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } != 0 {
        return Err("Choose one owned regular file up to 1 GiB without links, special permissions, or extended metadata".into());
    }
    Ok(info)
}
fn same_meta(a: &Metadata, b: &Metadata) -> bool {
    a.len() == b.len() && a.mtime() == b.mtime() && a.mtime_nsec() == b.mtime_nsec()
        && a.mode() == b.mode() && a.uid() == b.uid() && a.gid() == b.gid()
}
fn preserve(target: &File, original: &Metadata) -> Result<(), String> {
    let stage = target.metadata().map_err(|_| "The copy could not be checked")?;
    if stage.gid() != original.gid() && unsafe {
        libc::fchown(target.as_raw_fd(), !0 as libc::uid_t, original.gid())
    } != 0 { return Err("The destination cannot preserve the source group".into()); }
    if unsafe { libc::fchmod(target.as_raw_fd(), (original.mode() & 0o777) as libc::mode_t) } != 0 {
        return Err("The destination cannot preserve the source permissions".into());
    }
    let times = [
        libc::timespec { tv_sec: original.atime().try_into().map_err(|_| "Access time is out of range")?,
            tv_nsec: original.atime_nsec().try_into().map_err(|_| "Access time is out of range")? },
        libc::timespec { tv_sec: original.mtime().try_into().map_err(|_| "Modification time is out of range")?,
            tv_nsec: original.mtime_nsec().try_into().map_err(|_| "Modification time is out of range")? },
    ];
    if unsafe { libc::futimens(target.as_raw_fd(), times.as_ptr()) } != 0 {
        return Err("The destination cannot preserve the source timestamps".into());
    }
    Ok(())
}

fn stream(file: &mut File, expected: u64, mut consume: impl FnMut(&[u8]) -> std::io::Result<()>) -> Result<String, String> {
    use std::fmt::Write as _;
    file.seek(SeekFrom::Start(0)).map_err(|_| "The file could not be rewound")?;
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    let mut buffer = vec![0; 128 * 1024];
    let mut input = file.take(expected + 1);
    loop {
        let n = input.read(&mut buffer).map_err(|_| "Could not read the file during Move")?;
        if n == 0 { break; }
        bytes += n as u64;
        if bytes > expected { return Err("The file grew during Move".into()); }
        hasher.update(&buffer[..n]);
        consume(&buffer[..n]).map_err(|_| "Could not write the staged copy")?;
    }
    if bytes != expected { return Err("The file size changed during Move".into()); }
    let mut digest = String::with_capacity(64);
    for byte in hasher.finalize().iter() { let _ = write!(digest, "{byte:02x}"); }
    Ok(digest)
}

fn private_child(parent: &LocalFolder, name: &str) -> Result<(File, PathBuf), String> {
    parent.verify_drive_mapping()?;
    let file = create_batch_child(parent.directory(), name, true)?;
    let path = parent.identity().join(name);
    let info = file.metadata().map_err(|_| "The private Move folder could not be checked")?;
    inspect(&file, &path, parent.volume_root(), true)?;
    if info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
        return Err("This mount cannot create a private Move folder".into());
    }
    file.sync_all().map_err(|_| "The private Move folder could not be synced")?;
    Ok((file, path))
}
fn append(file: &mut File, record: serde_json::Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(&record).map_err(|_| "Could not encode the recovery record")?;
    bytes.push(b'\n');
    file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|_| "Could not sync the recovery record".into())
}
fn current_source(folder: &LocalFolder, name: &str, expected: &Revision) -> Result<(), String> {
    folder.verify_drive_mapping()?;
    let mut left = 0;
    let (_, _, current) = open_item(folder, name, false, false, &mut left)?;
    if &current != expected { return Err("The source changed before relocation".into()); }
    Ok(())
}
fn verify_publication(file: &mut File, target: &LocalFolder, path: &Path, expected: &Revision, original: &Metadata, digest: &str) -> Result<Revision, String> {
    target.verify_drive_mapping()?;
    let at = inspect(file, path, target.volume_root(), false)?;
    let mut left = 0;
    let (_, _, named) = open_item(target, file_name(path)?, false, false, &mut left)?;
    if at != named || !at.identity.same_object(&expected.identity)
        || !same_meta(original, &meta(file)?) || stream(file, original.len(), |_| Ok(()))? != digest
        || inspect(file, path, target.volume_root(), false)? != at {
        return Err("The published destination could not be verified".into());
    }
    Ok(at)
}

pub(crate) fn move_candidate(source: &Path, destination: &Path, name: &str) -> Result<CrossDriveOutcome, String> {
    checked_name(name)?;
    let source_name = file_name(source)?;
    let origin = local_scope(source.parent().ok_or("The source folder is unavailable")?)?;
    let target = local_scope(destination)?;
    let origin_id = folder_id(&origin)?;
    let target_id = folder_id(&target)?;
    if origin.same_volume(&target) || origin_id.serial == target_id.serial {
        return Err("Use ordinary Move within one filesystem; moves between aliases of one mount are unsupported".into());
    }
    let mut left = 0;
    let (held, source_path, original_revision) = open_item(&origin, source_name, false, false, &mut left)?;
    let mut input = OpenOptions::new().read(true).open(fd_path(&held)).map_err(|_| "Could not read the held source")?;
    let original = meta(&input)?;
    if inspect(&input, &source_path, origin.volume_root(), false)? != original_revision { return Err("The source changed".into()); }
    if unsafe { libc::flock(input.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("The source is busy or cannot be safely locked".into());
    }
    requires_vacant(target.identity(), name)?;
    let count = NONCE.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Clock unavailable")?.as_nanos();
    let token = format!("{}-{now:x}-{count:x}", std::process::id());
    let stage_name = format!(".wanderer-staging-{token}");
    let recovery_name = format!(".wanderer-recovery-{token}");
    let (stage_folder, stage_path) = private_child(&target, &stage_name)?;
    let (recovery, recovery_dir) = private_child(&origin, &recovery_name)?;
    let stage_file = stage_path.join(STAGE);
    let recovery_path = recovery_dir.join(RECOVERY);
    let published_path = target.identity().join(name);
    let mut staged = open_beneath(&stage_folder, Path::new(STAGE), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600)?;
    let digest = stream(&mut input, original.len(), |bytes| staged.write_all(bytes))
        .map_err(|e| format!("{e}. The source remains. Staging: {}", stage_file.display()))?;
    preserve(&staged, &original)?;
    if stream(&mut staged, original.len(), |_| Ok(()))? != digest || !same_meta(&original, &meta(&staged)?) {
        return Err("The copy differs from the source. The source remains.".into());
    }
    staged.sync_all().and_then(|_| stage_folder.sync_all()).map_err(|_| "Could not sync the staged copy. The source remains.")?;
    current_source(&origin, source_name, &original_revision)?;
    let staged_revision = inspect(&staged, &stage_file, target.volume_root(), false)?;
    let recovery_id = inspect(&recovery, &recovery_dir, origin.volume_root(), true)?.identity;
    let mut receipt = create_batch_child(&recovery, "move.jsonl", false)?;
    append(&mut receipt, serde_json::json!({
        "version": 1, "phase": "publish_destination", "source": source_path, "destination": published_path,
        "recovery": recovery_path, "staging": stage_file, "sha256": digest, "sourceRevision": original_revision,
        "sourceParent": origin_id, "destinationParent": target_id, "recoveryParent": recovery_id,
        "stagedRevision": staged_revision
    }))?;
    recovery.sync_all().map_err(|_| "Could not sync the recovery folder. The source remains.")?;
    origin.verify_drive_mapping()?;
    target.verify_drive_mapping()?;
    paths::checked_path(&stage_folder, &stage_path)?;
    requires_vacant(target.identity(), name)?;
    raw_move(&stage_folder, STAGE, target.directory(), name)
        .map_err(|e| format!("{e}. The source remains. Staging: {}", stage_file.display()))?;
    let mut outcome = CrossDriveOutcome {
        source_path: source_path.to_string_lossy().into_owned(),
        destination_path: published_path.to_string_lossy().into_owned(),
        recovery_path: None, warning: None, status: "copied_source_retained",
    };
    let retirement = (|| -> Result<(), String> {
        target.directory().sync_all().and_then(|_| stage_folder.sync_all()).map_err(|_| "Could not sync the destination")?;
        let published = verify_publication(&mut staged, &target, &published_path, &staged_revision, &original, &digest)?;
        append(&mut receipt, serde_json::json!({"phase": "relocate_source", "destinationRevision": published}))?;
        paths::checked_path(&recovery, &recovery_dir)?;
        if inspect(&recovery, &recovery_dir, origin.volume_root(), true)?.identity != recovery_id {
            return Err("The recovery folder changed".into());
        }
        if stream(&mut input, original.len(), |_| Ok(()))? != digest {
            return Err("The source contents changed".into());
        }
        current_source(&origin, source_name, &original_revision)?;
        target.verify_drive_mapping()?;
        let (_, _, named) = open_item(&target, name, false, false, &mut left)?;
        if named != published { return Err("The destination changed during Move".into()); }
        raw_move(origin.directory(), source_name, &recovery, RECOVERY)?;
        outcome.recovery_path = Some(recovery_path.to_string_lossy().into_owned());
        recovery.sync_all().and_then(|_| origin.directory().sync_all())
            .map_err(|_| "The relocated original could not be synced")?;
        let stored = inspect(&input, &recovery_path, origin.volume_root(), false)?;
        if !stored.identity.same_object(&original_revision.identity) || !same_meta(&original, &meta(&input)?)
            || stream(&mut input, original.len(), |_| Ok(()))? != digest
            || inspect(&input, &recovery_path, origin.volume_root(), false)? != stored {
            return Err("The relocated entry changed. Inspect recovery before retrying".into());
        }
        verify_publication(&mut staged, &target, &published_path, &staged_revision, &original, &digest)?;
        append(&mut receipt, serde_json::json!({"phase": "complete", "recoveryRevision": stored}))?;
        outcome.status = "moved_recoverable";
        Ok(())
    })();
    if let Err(reason) = retirement {
        let location = if outcome.recovery_path.is_some() {
            "The source entry was relocated, but Move could not be confirmed."
        } else { "The original was not relocated." };
        outcome.warning = Some(format!("{location} {reason}. Receipt: {}", recovery_dir.join("move.jsonl").display()));
        if outcome.recovery_path.is_some() { outcome.status = "recovery_needs_review"; }
    } else if target.verify_drive_mapping().is_ok()
        && paths::checked_path(&stage_folder, &stage_path).is_ok() {
        // Only the empty private staging directory is eligible for cleanup.
        if let Ok(leaf) = CString::new(stage_name) {
            unsafe { libc::unlinkat(target.directory().as_raw_fd(), leaf.as_ptr(), libc::AT_REMOVEDIR) };
            let _ = target.directory().sync_all();
        }
    }
    Ok(outcome)
}
