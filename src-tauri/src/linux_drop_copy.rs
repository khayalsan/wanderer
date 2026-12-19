//! Prepare checked native drop/clipboard receipts. Copy never modifies a source.
//! A same-mount rename requires an explicitly reviewed pane transfer or a still-owned clipboard Cut.
use crate::{clipboard_transfer_progress::Progress, editor_save_as::{open_beneath, open_home}, file_clipboard_linux::{CutPermit, Identity as ClipboardIdentity, MAX_CUT_ITEMS},
    operation_journal::{Identity, Revision},
    operation_linux_io::{checked_children, checked_name, create_batch_child, file_name, folder_id, inspect,
        local_scope, mount_id, open_item, raw_move, sync_move, LocalFolder, MAX_SUBTREE_ENTRIES},
    transfer_conflicts::{ConflictChoice, choose_name},
    workspace_paths_linux as paths};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, ffi::CString, fs::File, io::{self, Read, Seek, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Component, Path, PathBuf}};

const ENTRY_LIMIT: usize = 2048;
const BYTE_LIMIT: u64 = 4 * 1024 * 1024 * 1024;
const DEPTH_LIMIT: usize = 24;
const STAGED: &str = "copy";

#[derive(Clone, Copy)]
struct Budget { entries: usize, bytes: u64 }
impl Budget {
    fn new() -> Self { Self { entries: ENTRY_LIMIT, bytes: BYTE_LIMIT } }
    fn charge(&mut self, bytes: u64) -> Result<(), String> {
        self.entries = self.entries.checked_sub(1).ok_or("A drop can contain up to 2,048 items")?;
        self.bytes = self.bytes.checked_sub(bytes).ok_or("A drop can copy up to 4 GiB")?;
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
struct Node { name: String, directory: bool, revision: Revision, children: Vec<Node> }

struct Source {
    path: PathBuf,
    handle: File,
    mount: PathBuf,
    tree: Node,
}

pub(super) struct PreparedDrop {
    destination: LocalFolder,
    sources: Vec<(String, Result<Source, String>)>,
}

struct MoveSource {
    parent: LocalFolder,
    parent_id: Identity,
    item: File,
    path: PathBuf,
    revision: Revision,
    directory: bool,
}

pub(super) struct PreparedCut {
    destination: LocalFolder,
    destination_id: Identity,
    sources: Vec<(String, Result<MoveSource, String>)>,
}

fn descriptor(file: &File) -> PathBuf { PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())) }
fn metadata_key(file: &File) -> Result<(u64, u64), String> {
    let meta = file.metadata().map_err(|_| "The checked item is unavailable")?;
    Ok((meta.dev(), meta.ino()))
}
fn open_source(path: &Path) -> Result<File, String> {
    let relative = path.strip_prefix("/").map_err(|_| "Only local absolute paths can be copied")?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_)))
        || !path.to_str().is_some_and(|text| text.len() <= 4096 && !text.chars().any(char::is_control)) {
        return Err("The source path cannot be copied".into());
    }
    if ["/proc", "/sys", "/dev"].iter().any(|base| path.starts_with(*base)) {
        return Err("System locations cannot be copied by drop".into());
    }
    let root = open_home(Path::new("/"))?;
    open_beneath(&root, relative, libc::O_PATH, 0)
}

fn snapshot(file: &File, path: &Path, mount: &Path, depth: usize, budget: &mut Budget) -> Result<Node, String> {
    if depth > DEPTH_LIMIT { return Err("The folder is nested too deeply".into()); }
    let name = file_name(path)?.to_owned();
    if hidden_staging(&name) { return Err("Wanderer recovery and staging folders cannot be copied by drop".into()); }
    let directory = file.metadata().map_err(|_| "The source changed")?.is_dir();
    let revision = inspect(file, path, mount, directory)?;
    budget.charge(if directory { 0 } else { revision.size })?;
    let mut children = Vec::new();
    if directory {
        for (name, _) in checked_children(file, budget.entries, false)? {
            let child = open_beneath(file, Path::new(&name), libc::O_PATH, 0)?;
            children.push(snapshot(&child, &path.join(&name), mount, depth + 1, budget)?);
        }
    }
    if inspect(file, path, mount, directory)? != revision { return Err("The source changed during review".into()); }
    Ok(Node { name, directory, revision, children })
}
fn hidden_staging(name: &str) -> bool {
    name.starts_with(".wanderer-") && ["drop-", "recovery", "staging", "batch-receipts", "undo-"]
        .iter().any(|kind| name[".wanderer-".len()..].starts_with(*kind))
}

pub(super) fn prepare_cut(sources: &[PathBuf], destination: &Path, expected: &[ClipboardIdentity]) -> Result<PreparedCut, String> {
    if sources.is_empty() || sources.len() > MAX_CUT_ITEMS {
        return Err(format!("Paste up to {MAX_CUT_ITEMS} cut items at a time"));
    }
    if sources.len() != expected.len() { return Err("The clipboard selection changed".into()); }
    prepare_move(sources, destination, Some(expected))
}

pub(super) fn check_pane_folders(source: &Path, destination: &Path, moving: bool) -> Result<(), String> {
    let source = local_scope(source)?;
    let destination = local_scope(destination)?;
    if metadata_key(source.directory())? == metadata_key(destination.directory())? {
        return Err("Choose a different destination folder".into());
    }
    if moving && !source.same_volume(&destination) {
        return Err("This transfer only moves items on the same mount. Use Move for another drive.".into());
    }
    Ok(())
}

pub(super) fn prepare_move(sources: &[PathBuf], destination: &Path, expected: Option<&[ClipboardIdentity]>) -> Result<PreparedCut, String> {
    let destination = local_scope(destination)?;
    if destination.identity().ancestors().take(257).count() > 256 { return Err("The destination path is too deeply nested".into()); }
    let destination_id = folder_id(&destination)?;
    let mut seen = HashSet::new();
    let mut reviewed = Vec::with_capacity(sources.len());
    let home = expected.is_none().then(crate::filesystem::home).transpose()?;
    for (index, path) in sources.iter().enumerate() {
        let expected = expected.and_then(|items| items.get(index));
        let label = path.file_name().and_then(|name| name.to_str()).unwrap_or("Unavailable item").to_owned();
        let source = (|| {
            if path.ancestors().filter_map(Path::file_name).filter_map(|name| name.to_str()).any(hidden_staging) {
                return Err("Wanderer recovery and staging items cannot be pasted".into());
            }
            if sources.iter().any(|other| other != path && path.starts_with(other)) {
                return Err("This item is already inside another selected folder".into());
            }
            let parent = local_scope(path.parent().ok_or("The source folder is unavailable")?)?;
            if !parent.same_volume(&destination) {
                return Err("This transfer only moves items on the same mount. Use Move for another drive.".into());
            }
            let parent_id = folder_id(&parent)?;
            if parent_id == destination_id { return Err("The item is already in this folder".into()); }
            let name = file_name(path)?;
            let mut limit = MAX_SUBTREE_ENTRIES;
            let probe = if expected.is_none() { Some(open_beneath(parent.directory(), Path::new(name), libc::O_PATH, 0)?) } else { None };
            let directory = if let Some(expected) = expected { expected.directory } else {
                probe.as_ref().ok_or("The source is unavailable")?.metadata().map_err(|_| "The source is unavailable")?.is_dir()
            };
            if directory && home.as_ref().is_some_and(|home| home.starts_with(path)) {
                return Err("The startup Home folder and its parents cannot be moved".into());
            }
            let (item, actual_path, revision) = open_item(&parent, name, true, directory, &mut limit)?;
            let meta = item.metadata().map_err(|_| "The source is unavailable")?;
            if &actual_path != path || expected.is_some_and(|expected|
                (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec(), meta.is_dir()) !=
                (expected.device, expected.inode, expected.ctime, expected.ctime_nanos, expected.directory)) {
                return Err("The selected item changed".into());
            }
            if let Some(probe) = probe {
                if metadata_key(&probe)? != metadata_key(&item)? { return Err("The selected item changed".into()); }
            }
            if !seen.insert(metadata_key(&item)?) { return Err("The clipboard contains the same item more than once".into()); }
            check_destination(&item, path, &destination, directory)?;
            Ok(MoveSource { parent, parent_id, item, path: path.clone(), revision, directory })
        })();
        reviewed.push((label, source));
    }
    Ok(PreparedCut { destination, destination_id, sources: reviewed })
}

enum MoveOutcome {
    Skipped,
    Verified { name: String, destination: PathBuf, sync_warning: Option<String> },
    Uncertain(String),
}

fn move_one(source: &MoveSource, dest: &LocalFolder, dest_id: &Identity, permit: Option<&CutPermit>, choice: ConflictChoice) -> Result<MoveOutcome, String> {
    if let Some(permit) = permit { permit.verify()?; }
    let name = file_name(&source.path)?;
    source.parent.verify_drive_mapping()?;
    if source.parent_id != folder_id(&source.parent)? || &folder_id(dest)? != dest_id ||
        !source.parent.same_volume(dest) {
        return Err("The reviewed source folder or destination changed".into());
    }
    check_destination(&source.item, &source.path, dest, source.directory)?;

    let mut limit = MAX_SUBTREE_ENTRIES;
    let (_, current_path, current_revision) = open_item(&source.parent, name, true, source.directory, &mut limit)?;
    if current_path != source.path || current_revision != source.revision {
        return Err("The source changed since review".into());
    }
    let Some(output_name) = output_name(dest, name, source.directory, choice)? else { return Ok(MoveOutcome::Skipped); };
    let output = dest.identity().join(&output_name);
    paths::checked_path(dest.directory(), dest.identity())?;
    paths::checked_path(source.parent.directory(), source.parent.identity())?;
    let held = metadata_key(&source.item)?;
    let current = open_beneath(source.parent.directory(), Path::new(name), libc::O_PATH, 0)?;
    let checked = inspect(&current, &source.path, source.parent.volume_root(), source.directory)?;
    if metadata_key(&current)? != held || checked.identity != source.revision.identity
        || checked.change_time != source.revision.change_time || checked.last_write != source.revision.last_write
        || checked.size != source.revision.size {
        return Err("The source changed before the move".into());
    }
    // Linux has no rename-by-fd. Use the exact, held parents, recheck the leaf
    // immediately above, forbid replacement, and verify the result by held ID.
    if let Some(permit) = permit { permit.verify()?; }
    raw_move(source.parent.directory(), name, dest.directory(), &output_name)?;
    let checked = open_beneath(dest.directory(), Path::new(&output_name), libc::O_PATH, 0)
        .and_then(|file| inspect(&file, &output, dest.volume_root(), source.directory));
    if !checked.is_ok_and(|revision| revision.identity == source.revision.identity) ||
        paths::checked_path(&source.item, &output).is_err() ||
        dest.verify_drive_mapping().is_err() {
        return Ok(MoveOutcome::Uncertain(format!("The move could not be verified. Check {} and {}.",
            source.path.display(), output.display())));
    }
    Ok(MoveOutcome::Verified { name: output_name, destination: output,
        sync_warning: sync_move(&source.parent, dest.directory()).err() })
}

fn check_destination(source: &File, source_path: &Path, dest: &LocalFolder, directory: bool) -> Result<(), String> {
    dest.verify_drive_mapping()?;
    if directory {
        let key = metadata_key(source)?;
        for ancestor in dest.identity().ancestors().take(257) {
            if ancestor.starts_with(source_path) || metadata_key(&paths::directory(ancestor)?)? == key {
                return Err("A folder cannot be placed inside itself or a subfolder".into());
            }
        }
    }
    Ok(())
}

fn output_name(dest: &LocalFolder, name: &str, directory: bool, choice: ConflictChoice) -> Result<Option<String>, String> {
    // Match the actual held directory's namespace, including dangling symlinks
    // and names published by an earlier item in this batch.
    let path = descriptor(dest.directory());
    choose_name(name, directory, choice, |candidate| {
        checked_name(candidate)?;
        match std::fs::symlink_metadata(path.join(candidate)) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err("The destination could not be checked".into()),
        }
    })
}

pub(super) fn prepare(sources: &[PathBuf], destination: &Path, expected: Option<&[crate::file_clipboard_linux::Identity]>) -> Result<PreparedDrop, String> {
    let destination = local_scope(destination)?;
    if expected.is_some_and(|items| items.len() != sources.len()) { return Err("The clipboard selection changed".into()); }
    if destination.identity().ancestors().take(257).count() > 256 { return Err("The destination path is too deeply nested".into()); }
    let mut budget = Budget::new();
    let mut seen = HashSet::new();
    let mut reviewed = Vec::new();
    for (index, path) in sources.iter().enumerate() {
        let label = path.file_name().and_then(|name| name.to_str()).unwrap_or("Unavailable item").to_owned();
        let source = (|| {
            if sources.iter().any(|other| other != path && path.starts_with(other)) {
                return Err("This item is already inside another dropped folder".into());
            }
            let handle = open_source(path)?;
            paths::verify_write_directory(&handle, path)
                .map_err(|_| "Choose sources on a supported local filesystem")?;
            let info = handle.metadata().map_err(|_| "The source is unavailable")?;
            let directory = info.is_dir();
            if let Some(expected) = expected.and_then(|items| items.get(index)) {
                if (info.dev(), info.ino(), info.ctime(), info.ctime_nsec(), directory) !=
                   (expected.device, expected.inode, expected.ctime, expected.ctime_nanos, expected.directory) {
                    return Err("The clipboard item changed".into());
                }
            }
            let key = metadata_key(&handle)?;
            if seen.contains(&key) { return Err("This item was dropped more than once".into()); }
            check_destination(&handle, path, &destination, directory)?;
            let mount = PathBuf::from(mount_id(&handle)?);
            let mut candidate_budget = budget;
            let tree = snapshot(&handle, path, &mount, 0, &mut candidate_budget)?;
            // A rejected tree must not consume the allowance of later items.
            budget = candidate_budget;
            seen.insert(key);
            Ok(Source { path: path.clone(), handle, mount, tree })
        })();
        reviewed.push((label, source));
    }
    Ok(PreparedDrop { destination, sources: reviewed })
}

fn transfer(input: &mut File, size: u64, mut consume: impl FnMut(&[u8]) -> io::Result<()>) -> Result<[u8; 32], String> {
    let mut bounded = input.take(size + 1);
    let mut buffer = [0u8; 64 * 1024];
    let mut copied = 0;
    let mut digest = Sha256::new();
    loop {
        let count = bounded.read(&mut buffer).map_err(|_| "Could not read the checked file")?;
        if count == 0 { break; }
        copied += count as u64;
        if copied > size { return Err("The file size changed during copy".into()); }
        consume(&buffer[..count]).map_err(|_| "Could not write the staged file")?;
        digest.update(&buffer[..count]);
    }
    if copied != size { return Err("The file size changed during copy".into()); }
    let mut result = [0; 32];
    result.copy_from_slice(digest.finalize().as_ref());
    Ok(result)
}

fn stage_tree(node: &Node, input: &File, path: &Path, mount: &Path, out: &File, name: &str) -> Result<File, String> {
    if inspect(input, path, mount, node.directory)? != node.revision { return Err("The source changed since review".into()); }
    let output = if node.directory {
        let output_dir = create_batch_child(out, name, true)?;
        for child in &node.children {
            let fd = open_beneath(input, Path::new(&child.name), libc::O_PATH, 0)?;
            let _ = stage_tree(child, &fd, &path.join(&child.name), mount, &output_dir, &child.name)?;
        }
        output_dir.sync_all().map_err(|_| "Could not sync the staged folder")?;
        output_dir
    } else {
        let mut source = File::open(descriptor(input)).map_err(|_| "Could not read the dropped file")?;
        let mut output = open_beneath(out, Path::new(name), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600)?;
        let digest = transfer(&mut source, node.revision.size, |bytes| output.write_all(bytes))?;
        output.rewind().map_err(|_| "Could not check the staged copy")?;
        if transfer(&mut output, node.revision.size, |_| Ok(()))? != digest {
            return Err("The staged copy differs from the checked source".into());
        }
        output.sync_all().map_err(|_| "Could not sync the staged copy")?;
        output
    };
    if inspect(input, path, mount, node.directory)? != node.revision { return Err("The source changed during copy".into()); }
    Ok(output)
}

fn new_stage_name() -> Result<String, String> {
    let mut random = [0u8; 16];
    File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut random))
        .map_err(|_| "Could not reserve private copy staging")?;
    Ok(format!(".wanderer-drop-{}", random.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join("")))
}

enum CopyOutcome { Skipped, Published { name: String, warning: Option<String> } }

fn copy_one(source: Source, dest: &LocalFolder, choice: ConflictChoice) -> Result<CopyOutcome, String> {
    let dest_id = folder_id(dest)?;
    let current = open_source(&source.path)?;
    if snapshot(&current, &source.path, &source.mount, 0, &mut Budget::new())? != source.tree ||
        metadata_key(&current)? != metadata_key(&source.handle)? {
        return Err("The source changed since review".into());
    }
    check_destination(&source.handle, &source.path, dest, source.tree.directory)?;
    let Some(output_name) = output_name(dest, &source.tree.name, source.tree.directory, choice)? else {
        return Ok(CopyOutcome::Skipped);
    };

    let name = new_stage_name()?;
    let stage_path = dest.identity().join(&name);
    let stage = create_batch_child(dest.directory(), &name, true)
        .map_err(|error| format!("{error}. Check {}", stage_path.display()))?;
    let staged = (|| -> Result<File, String> {
        let stage_meta = stage.metadata().map_err(|_| "Could not check staging")?;
        if stage_meta.uid() != unsafe { libc::geteuid() } || stage_meta.mode() & 0o077 != 0 ||
            mount_id(&stage)? != mount_id(dest.directory())? || paths::checked_path(&stage, &stage_path)? != stage_path {
            return Err("Private staging could not be verified".into());
        }
        // Keep the descriptor created and written by stage_tree. Reopening
        // the leaf later cannot establish that it is the same output.
        let held = stage_tree(&source.tree, &source.handle, &source.path, &source.mount, &stage, STAGED)?;
        stage.sync_all().map_err(|_| "Could not sync staging")?;
        let current = open_source(&source.path)?;
        if snapshot(&current, &source.path, &source.mount, 0, &mut Budget::new())? != source.tree {
            return Err("The source changed during copy".into());
        }
        check_destination(&source.handle, &source.path, dest, source.tree.directory)?;
        if folder_id(dest)? != dest_id || paths::checked_path(&stage, &stage_path)? != stage_path {
            return Err("The destination changed during copy".into());
        }
        let current_stage = open_beneath(&stage, Path::new(STAGED), libc::O_PATH, 0)?;
        let staged_path = stage_path.join(STAGED);
        if paths::checked_path(&held, &staged_path)? != staged_path ||
            metadata_key(&current_stage)? != metadata_key(&held)? {
            return Err("The staged copy could not be verified".into());
        }
        // A concurrent occupant after the name check must never be replaced.
        raw_move(&stage, STAGED, dest.directory(), &output_name)?;
        Ok(held)
    })();
    let held = staged.map_err(|error|
        format!("{error}. Originals were not modified. Check private staging at {}", stage_path.display()))?;

    let output = dest.identity().join(&output_name);
    let expected = metadata_key(&held);
    let checked_output = open_beneath(dest.directory(), Path::new(&output_name), libc::O_PATH, 0)
        .and_then(|file| metadata_key(&file));
    if !expected.ok().zip(checked_output.ok()).is_some_and(|(held, visible)| held == visible) ||
        paths::checked_path(&held, &output).is_err() || dest.verify_drive_mapping().is_err() {
        return Err(format!("Publication could not be verified. Check {} and {} before retrying.",
            output.display(), stage_path.display()));
    }
    if dest.directory().sync_all().is_err() || stage.sync_all().is_err() {
        return Ok(CopyOutcome::Published { name: output_name,
            warning: Some(format!("Check {} before retrying.", output.display())) });
    }

    // Never recursively remove staging. Only unlink the checked, empty folder.
    if let Ok(leaf) = CString::new(name.as_str()) {
        if paths::checked_path(&stage, &stage_path).is_ok_and(|path| path == stage_path)
            && unsafe { libc::unlinkat(dest.directory().as_raw_fd(), leaf.as_ptr(), libc::AT_REMOVEDIR) } == 0 {
            let _ = dest.directory().sync_all();
            return Ok(CopyOutcome::Published { name: output_name, warning: None });
        }
    }
    Ok(CopyOutcome::Published { name: output_name,
        warning: Some(format!("Empty staging may remain at {}", stage_path.display())) })
}

#[derive(serde::Serialize)]
pub(crate) struct CopyResult {
    name: String,
    ok: bool,
    message: String,
    skipped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    destination_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_directory: Option<bool>,
}

impl CopyResult {
    fn item(name: String, ok: bool, message: String) -> Self {
        Self { name, ok, message, skipped: false, source_path: None, destination_path: None, is_directory: None }
    }

    fn skipped(name: String) -> Self {
        Self { skipped: true, ..Self::item(name, false, "Skipped: name already exists.".into()) }
    }
}

fn result_message(verb: &str, name: &str, output: &str, warning: Option<String>) -> String {
    let status = if name == output { verb.to_owned() } else { format!("{verb} as {output}") };
    match warning { Some(warning) => format!("{status} · {warning}"), None => status }
}

pub(super) fn copy(drop: PreparedDrop, choice: ConflictChoice, progress: &mut Progress) -> Vec<CopyResult> {
    let PreparedDrop { destination, sources } = drop;
    let total = sources.len();
    sources.into_iter().enumerate().map(|(index, (name, source))| {
        progress.item(&name, index + 1, total);
        match source.and_then(|source| copy_one(source, &destination, choice)) {
            Ok(CopyOutcome::Skipped) => CopyResult::skipped(name),
            Ok(CopyOutcome::Published { name: output, warning }) => {
                let message = result_message("Copied", &name, &output, warning);
                CopyResult::item(name, true, message)
            }
            Err(message) => CopyResult::item(name, false, message),
        }
    }).collect()
}

pub(super) fn move_reviewed(cut: PreparedCut, permit: Option<&CutPermit>, choice: ConflictChoice, progress: &mut Progress) -> (Vec<CopyResult>, HashSet<String>) {
    let PreparedCut { destination, destination_id, sources } = cut;
    let mut completed = HashSet::new();
    let mut stopped = false;
    let total = sources.len();
    let results = sources.into_iter().enumerate().map(|(index, (name, source))| {
        if stopped { return CopyResult::item(name, false, "Move paused after an unverified result".into()); }
        progress.item(&name, index + 1, total);
        let source = match source {
            Ok(source) => source,
            Err(error) => return CopyResult::item(name, false, error),
        };
        match move_one(&source, &destination, &destination_id, permit, choice) {
            Ok(MoveOutcome::Skipped) => CopyResult::skipped(name),
            Ok(MoveOutcome::Verified { name: output, destination, sync_warning }) => {
                let source_path = source.path.to_string_lossy().into_owned();
                completed.insert(source_path.clone());
                let message = result_message("Moved", &name, &output, sync_warning);
                CopyResult {
                    name, ok: true, message, skipped: false,
                    source_path: Some(source_path), destination_path: Some(destination.to_string_lossy().into_owned()),
                    is_directory: Some(source.directory),
                }
            }
            Ok(MoveOutcome::Uncertain(message)) => {
                stopped = true;
                CopyResult::item(name, false, message)
            }
            Err(message) => CopyResult::item(name, false, message),
        }
    }).collect();
    (results, completed)
}

pub(super) fn warn_clipboard_not_updated(results: &mut [CopyResult]) {
    if let Some(last) = results.iter_mut().rfind(|result| result.ok) {
        last.message.push_str(" · Cut the remaining items again before pasting.");
    }
}
