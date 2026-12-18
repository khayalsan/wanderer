//! Publish a checked, no-replace copy, then quarantine the original. Never
//! recursively delete either tree, including on cancellation or failure.
use crate::{cross_drive_progress::{Phase, Transfer}, editor_save_as::open_beneath,
    operation_journal::Revision,
    operation_linux_io::{checked_children, checked_name, create_batch_child, file_name, folder_id,
        inspect, local_scope, raw_move, requires_vacant, LocalFolder},
    tag_identity_linux::{self, TagIdentity}, workspace_paths_linux as paths};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap, fs::{File, Metadata}, io::{Read, Seek, SeekFrom, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt}, path::{Path, PathBuf},
};

// The checked tree and its copied identities/digests stay in memory; bound
// metadata and traversal work without restricting streamed file bytes.
const MAX_ENTRIES: usize = 8192;
const MAX_DEPTH: usize = 48;
const MAX_TAGS: usize = 1024;
const STAGE: &str = "content";
const RECOVERY: &str = "original";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CrossDriveOutcome {
    source_path: String,
    destination_path: String,
    recovery_path: Option<String>,
    warning: Option<String>,
    status: &'static str,
    tag_relocations: Vec<TagRelocation>,
}

#[derive(Serialize)]
struct TagRelocation { source: TagIdentity, destination: TagIdentity }

struct Progress<'a> {
    transfer: &'a mut Transfer,
    phase: &'static str,
    bytes: u64,
    total: u64,
}
impl Progress<'_> {
    fn phase(&mut self, phase: &'static str) -> Result<(), String> {
        if phase == "publishing" { self.transfer.begin_publish()?; }
        self.phase = phase;
        self.tick()
    }
    fn tick(&mut self) -> Result<(), String> {
        self.transfer.check()?;
        let phase = match self.phase {
            "copying" => Phase::Copying,
            "verifying" => Phase::Verifying,
            "publishing" => Phase::Publishing,
            _ => return Ok(()), // During planning, total size is still changing.
        };
        self.transfer.emit(phase, self.bytes, self.total);
        Ok(())
    }
}

struct Node {
    name: String,
    directory: bool,
    source: Revision,
    metadata: Metadata,
    children: Vec<Node>,
}
struct Copied {
    stage: Revision,
    sha256: Option<[u8; 32]>,
    original_tag: Option<TagIdentity>,
    children: Vec<Copied>,
}

fn fd_path(file: &File) -> PathBuf { PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())) }
fn child(parent: &File, name: &str, directory: bool) -> Result<File, String> {
    checked_name(name)?;
    open_beneath(parent, Path::new(name), if directory { libc::O_RDONLY | libc::O_DIRECTORY } else { libc::O_PATH }, 0)
}
fn readable(file: &File) -> Result<File, String> {
    File::open(fd_path(file)).map_err(|_| "The checked item could not be read".into())
}
fn meta(file: &File, directory: bool) -> Result<Metadata, String> {
    let info = file.metadata().map_err(|_| "The item is unavailable")?;
    if !(if directory { info.is_dir() } else { info.is_file() && info.nlink() == 1 })
        || info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o7000 != 0
        || unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } != 0 {
        return Err("Choose owned ordinary files and folders without links, special permissions, or extended metadata".into());
    }
    Ok(info)
}
fn same_metadata(a: &Metadata, b: &Metadata, directory: bool) -> bool {
    (directory || a.len() == b.len()) && a.mtime() == b.mtime() && a.mtime_nsec() == b.mtime_nsec()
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
fn reserved(name: &str) -> bool {
    [".wanderer-recovery-", ".wanderer-staging-", ".wanderer-drop-", ".wanderer-undo-"]
        .iter().any(|prefix| name.starts_with(prefix)) || name == ".wanderer-batch-receipts"
}
fn snapshot(file: &File, path: &Path, mount: &Path, directory: bool, depth: usize, left: &mut usize, progress: &mut Progress<'_>) -> Result<Node, String> {
    if depth > MAX_DEPTH { return Err("This folder is nested too deeply to verify".into()); }
    *left = left.checked_sub(1).ok_or("This tree contains too many entries to verify")?;
    progress.tick()?;
    let name = file_name(path)?.to_owned();
    if reserved(&name) { return Err("Wanderer recovery or staging data cannot be moved this way".into()); }
    let source = inspect(file, path, mount, directory)?;
    let input = readable(file)?;
    let metadata = meta(&input, directory)?;
    let mut children = Vec::new();
    if directory {
        for (name, dir) in checked_children(file, *left, true)? {
            let nested = child(file, &name, dir)?;
            children.push(snapshot(&nested, &path.join(name), mount, dir, depth + 1, left, progress)?);
        }
    } else {
        progress.total = progress.total.checked_add(metadata.len()).ok_or("The total file length overflowed")?;
    }
    if inspect(file, path, mount, directory)? != source { return Err("The source changed during review".into()); }
    Ok(Node { name, directory, source, metadata, children })
}
fn stream(file: &mut File, expected: u64, mut consume: impl FnMut(&[u8]) -> Result<(), String>) -> Result<[u8; 32], String> {
    file.seek(SeekFrom::Start(0)).map_err(|_| "The file could not be rewound")?;
    let mut hasher = Sha256::new();
    let mut remaining = expected;
    let mut buffer = vec![0u8; 128 * 1024];
    loop {
        // One read beyond the expected length detects growth. The count never
        // exceeds the captured length, with no fixed GiB cap or overflow.
        let wanted = (remaining.saturating_add(1)).min(buffer.len() as u64) as usize;
        let n = file.read(&mut buffer[..wanted]).map_err(|error| format!("Could not read the file during Move ({error})"))?;
        if n == 0 { break; }
        remaining = remaining.checked_sub(n as u64).ok_or("The file grew during Move")?;
        hasher.update(&buffer[..n]);
        consume(&buffer[..n])?;
    }
    if remaining != 0 { return Err("The file size changed during Move".into()); }
    Ok(hasher.finalize().into())
}

fn copy_tree(
    node: &Node, source: &File, path: &Path, source_mount: &Path,
    parent: &File, name: &str, stage_path: &Path, target_mount: &Path,
    tags: &HashMap<PathBuf, TagIdentity>, progress: &mut Progress<'_>,
) -> Result<Copied, String> {
    progress.tick()?;
    if inspect(source, path, source_mount, node.directory)? != node.source {
        return Err("The source changed before copying".into());
    }
    let mut source_read = readable(source)?;
    if !same_metadata(&meta(&source_read, node.directory)?, &node.metadata, node.directory) {
        return Err("The source metadata changed before copying".into());
    }
    let original_tag = tags.get(path).filter(|expected| {
        tag_identity_linux::inspect(&source_read, path).as_ref().is_ok_and(|actual| actual == *expected)
    }).cloned();
    let mut children = Vec::new();
    let (output, sha256) = if node.directory {
        let output = create_batch_child(parent, name, true)?;
        for entry in &node.children {
            let input = child(source, &entry.name, entry.directory)?;
            children.push(copy_tree(entry, &input, &path.join(&entry.name), source_mount,
                &output, &entry.name, &stage_path.join(&entry.name), target_mount, tags, progress)?);
        }
        (output, None)
    } else {
        let mut output = open_beneath(parent, Path::new(name), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600)?;
        let digest = stream(&mut source_read, node.metadata.len(), |bytes| {
            // Full zero blocks can be written as holes, including on sparse files.
            if bytes.iter().all(|byte| *byte == 0) {
                output.seek(SeekFrom::Current(bytes.len() as i64)).map(|_| ())
            } else { output.write_all(bytes) }.map_err(|error| format!("Could not write the staged copy ({error})"))?;
            progress.bytes = progress.bytes.checked_add(bytes.len() as u64).ok_or("The copied byte count overflowed")?;
            progress.tick()
        })?;
        output.set_len(node.metadata.len()).map_err(|error| format!("Could not set the staged file length ({error})"))?;
        (output, Some(digest))
    };
    preserve(&output, &node.metadata)?;
    output.sync_all().map_err(|_| "Could not sync the staged item")?;
    let stage = inspect(&output, stage_path, target_mount, node.directory)?;
    if !same_metadata(&meta(&output, node.directory)?, &node.metadata, node.directory)
        || inspect(source, path, source_mount, node.directory)? != node.source {
        return Err("The source or copy changed during Move".into());
    }
    Ok(Copied { stage, sha256, original_tag, children })
}

#[derive(Clone, Copy)]
enum Check { Original, Copy }

fn verify_tree(
    file: &File, path: &Path, mount: &Path, node: &Node, copied: &Copied,
    check: Check, renamed_root: bool, tags: &mut Option<Vec<TagRelocation>>, progress: &mut Progress<'_>,
) -> Result<Revision, String> {
    progress.tick()?;
    let expected = match check { Check::Original => &node.source, Check::Copy => &copied.stage };
    let before = inspect(file, path, mount, node.directory)?;
    let mut input = readable(file)?;
    if (if renamed_root { !before.identity.same_object(&expected.identity) } else { &before != expected })
        || !same_metadata(&meta(&input, node.directory)?, &node.metadata, node.directory) {
        return Err("A reviewed item or its metadata changed".into());
    }
    if node.directory {
        let present = checked_children(file, node.children.len(), true)?;
        if present.len() != node.children.len() || present.iter().zip(&node.children)
            .any(|((name, dir), node)| name != &node.name || dir != &node.directory) {
            return Err("The reviewed directory contents changed".into());
        }
        for (entry, copy) in node.children.iter().zip(&copied.children) {
            let nested = child(file, &entry.name, entry.directory)?;
            verify_tree(&nested, &path.join(&entry.name), mount, entry, copy, check, false, tags, progress)?;
        }
    } else if copied.sha256 != Some(stream(&mut input, node.metadata.len(), |_| progress.tick())?) {
        return Err("The file bytes differ from the checked copy".into());
    }
    if inspect(file, path, mount, node.directory)? != before { return Err("The item changed during verification".into()); }
    if let (Some(relocations), Some(source)) = (tags.as_mut(), copied.original_tag.as_ref()) {
        if let Ok(destination) = tag_identity_linux::inspect(&input, path) {
            relocations.push(TagRelocation { source: source.clone(), destination });
        }
    }
    Ok(before)
}

fn private_child(parent: &LocalFolder, name: &str) -> Result<(File, PathBuf), String> {
    parent.verify_drive_mapping()?;
    let path = parent.identity().join(name);
    let file = create_batch_child(parent.directory(), name, true)
        .map_err(|error| format!("{error}. Originals remain. Check {}", path.display()))?;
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
fn check_name(folder: &LocalFolder, name: &str, expected: &Revision, directory: bool) -> Result<(), String> {
    folder.verify_drive_mapping()?;
    let current = child(folder.directory(), name, directory)?;
    if inspect(&current, &folder.identity().join(name), folder.volume_root(), directory)? != *expected {
        return Err("A reviewed name changed before Move".into());
    }
    Ok(())
}
fn token() -> Result<String, String> {
    let mut random = [0; 16];
    File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut random))
        .map_err(|_| "Could not reserve a private Move folder")?;
    Ok(hex(&random))
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn tree_sha256(node: &Node, copy: &Copied) -> String {
    fn fold(hash: &mut Sha256, node: &Node, copy: &Copied) {
        hash.update((node.name.len() as u64).to_le_bytes());
        hash.update(node.name.as_bytes());
        hash.update([u8::from(node.directory)]);
        if let Some(digest) = &copy.sha256 {
            hash.update(digest);
        } else {
            hash.update((node.children.len() as u64).to_le_bytes());
            for (child, copied) in node.children.iter().zip(&copy.children) { fold(hash, child, copied); }
        }
    }
    let mut hash = Sha256::new();
    hash.update(b"wanderer-linux-cross-move-tree-v1");
    fold(&mut hash, node, copy);
    hex(hash.finalize().as_ref())
}

pub(crate) fn move_candidate(
    source: &Path, destination: &Path, name: &str, directory: bool, tags: Vec<TagIdentity>,
    transfer: &mut Transfer,
) -> Result<CrossDriveOutcome, String> {
    checked_name(name)?;
    let source_name = file_name(source)?;
    let origin = local_scope(source.parent().ok_or("The source folder is unavailable")?)?;
    let target = local_scope(destination)?;
    let origin_id = folder_id(&origin)?;
    let target_id = folder_id(&target)?;
    if origin.same_volume(&target) || origin_id.serial == target_id.serial {
        // A shared device number is not enough to tell bind aliases apart
        // from distinct Btrfs subvolumes. Do not send either down this path.
        return Err("Use ordinary Move within one filesystem; cross-mount aliases and same-filesystem subvolumes are not supported here".into());
    }
    if directory && (target.identity().starts_with(source)
        || crate::filesystem::home()?.join(".wanderer-batch-receipts").starts_with(source)) {
        return Err("This folder must stay in place or the destination is inside it".into());
    }
    let tags: HashMap<_, _> = tags.into_iter().take(MAX_TAGS).map(|tag| (PathBuf::from(&tag.path), tag)).collect();
    let held = child(origin.directory(), source_name, directory)?;
    let lock = readable(&held)?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("The source is busy or cannot be safely locked".into());
    }
    let mut progress = Progress { transfer, phase: "planning", bytes: 0, total: 0 };
    let mut remaining = MAX_ENTRIES + 1;
    let node = snapshot(&held, source, origin.volume_root(), directory, 0, &mut remaining, &mut progress)?;
    progress.phase("copying")?;
    requires_vacant(target.identity(), name)?;
    let nonce = token()?;
    let stage_name = format!(".wanderer-staging-{nonce}");
    let recovery_name = format!(".wanderer-recovery-{nonce}");
    let (stage_folder, stage_path) = private_child(&target, &stage_name)?;
    let stage_file = stage_path.join(STAGE);
    let published_path = target.identity().join(name);

    let staged = (|| -> Result<(Copied, File, File, PathBuf, File, crate::operation_journal::Identity), String> {
        let copied = copy_tree(&node, &held, source, origin.volume_root(),
            &stage_folder, STAGE, &stage_file, target.volume_root(), &tags, &mut progress)?;
        progress.phase("verifying")?;
        let output = child(&stage_folder, STAGE, directory)?;
        verify_tree(&output, &stage_file, target.volume_root(), &node, &copied, Check::Copy, false, &mut None, &mut progress)?;
        verify_tree(&held, source, origin.volume_root(), &node, &copied, Check::Original, false, &mut None, &mut progress)?;
        stage_folder.sync_all().map_err(|_| "Could not sync the staged copy")?;

        let (recovery, recovery_dir) = private_child(&origin, &recovery_name)?;
        let recovery_path = recovery_dir.join(RECOVERY);
        let recovery_id = inspect(&recovery, &recovery_dir, origin.volume_root(), true)?.identity;
        let mut receipt = create_batch_child(&recovery, "move.jsonl", false)?;
        append(&mut receipt, serde_json::json!({
            "version": 1, "phase": "publish_destination", "source": source, "destination": published_path,
            "recovery": recovery_path, "staging": stage_file, "sha256": copied.sha256.as_ref().map(|digest| hex(digest)),
            "directory": directory, "treeSha256": tree_sha256(&node, &copied),
            "sourceRevision": node.source, "stagedRevision": copied.stage,
            "sourceParent": origin_id, "destinationParent": target_id, "recoveryParent": recovery_id,
        }))?;
        recovery.sync_all().and_then(|_| origin.directory().sync_all()).map_err(|_| "Could not sync the recovery folder")?;
        if folder_id(&origin)? != origin_id || folder_id(&target)? != target_id {
            return Err("A checked folder changed during Move".into());
        }
        origin.verify_drive_mapping()?;
        target.verify_drive_mapping()?;
        paths::checked_path(&stage_folder, &stage_path)?;
        check_name(&origin, source_name, &node.source, directory)?;
        requires_vacant(target.identity(), name)?;
        if inspect(&child(&stage_folder, STAGE, directory)?, &stage_file, target.volume_root(), directory)? != copied.stage {
            return Err("The staged item changed".into());
        }
        // Cancellation stops here. Publication is a single same-mount,
        // descriptor-relative atomic no-replace rename.
        progress.phase("publishing")?;
        raw_move(&stage_folder, STAGE, target.directory(), name)?;
        Ok((copied, output, recovery, recovery_dir, receipt, recovery_id))
    })().map_err(|error| format!("{error}. The source remains. Private staging: {}", stage_path.display()))?;

    let (copied, output, recovery, recovery_dir, mut receipt, recovery_id) = staged;
    let recovery_path = recovery_dir.join(RECOVERY);
    let mut outcome = CrossDriveOutcome {
        source_path: source.to_string_lossy().into_owned(), destination_path: published_path.to_string_lossy().into_owned(),
        recovery_path: None, warning: None, status: "copied_source_retained", tag_relocations: Vec::new(),
    };
    let retirement = (|| -> Result<(), String> {
        target.directory().sync_all().and_then(|_| stage_folder.sync_all()).map_err(|_| "Could not sync the destination")?;
        let published = verify_tree(&output, &published_path, target.volume_root(), &node, &copied, Check::Copy, true, &mut None, &mut progress)?;
        check_name(&target, name, &published, directory)?;
        append(&mut receipt, serde_json::json!({"phase": "relocate_source", "destinationRevision": published}))?;
        paths::checked_path(&recovery, &recovery_dir)?;
        verify_tree(&held, source, origin.volume_root(), &node, &copied, Check::Original, false, &mut None, &mut progress)?;
        if folder_id(&origin)? != origin_id || folder_id(&target)? != target_id {
            return Err("A checked folder changed during Move".into());
        }
        check_name(&origin, source_name, &node.source, directory)?;
        check_name(&target, name, &published, directory)?;
        paths::checked_path(&recovery, &recovery_dir)?;
        if inspect(&recovery, &recovery_dir, origin.volume_root(), true)?.identity != recovery_id {
            return Err("The recovery folder changed".into());
        }
        raw_move(origin.directory(), source_name, &recovery, RECOVERY)?;
        outcome.recovery_path = Some(recovery_path.to_string_lossy().into_owned());
        recovery.sync_all().and_then(|_| origin.directory().sync_all()).map_err(|_| "The relocated original could not be synced")?;
        let recovered = verify_tree(&held, &recovery_path, origin.volume_root(), &node, &copied, Check::Original, true, &mut None, &mut progress)?;
        let mut verified_tags = Some(Vec::new());
        let final_revision = verify_tree(&output, &published_path, target.volume_root(), &node, &copied, Check::Copy, true, &mut verified_tags, &mut progress)?;
        if final_revision != published { return Err("The published item changed during Move".into()); }
        check_name(&target, name, &published, directory)?;
        append(&mut receipt, serde_json::json!({"phase": "complete", "recoveryRevision": recovered}))?;
        outcome.tag_relocations = verified_tags.unwrap_or_default();
        outcome.status = "moved_recoverable";
        Ok(())
    })();
    if let Err(reason) = retirement {
        let location = if outcome.recovery_path.is_some() {
            "The source entry was relocated, but Move could not be confirmed."
        } else { "The original was not relocated." };
        outcome.warning = Some(format!("{location} {reason}. Receipt: {}", recovery_dir.join("move.jsonl").display()));
        if outcome.recovery_path.is_some() { outcome.status = "recovery_needs_review"; }
    } else {
        // Do not unlink by name even when staging appears empty; an outside
        // rename could substitute another directory between check and unlink.
        outcome.warning = Some(format!("Empty private staging retained at {}", stage_path.display()));
    }
    Ok(outcome)
}
