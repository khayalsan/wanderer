//! Prepare a bounded copy from native drop paths, then publish each checked
//! tree independently. Sources are never renamed, opened for writing or deleted.
use crate::{editor_save_as::{open_beneath, open_home}, operation_journal::Revision,
    operation_linux_io::{checked_children, create_batch_child, file_name, folder_id, inspect,
        local_scope, mount_id, raw_move, LocalFolder},
    workspace_paths_linux as paths};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, ffi::CString, fs::File, io::{self, Read, Seek, Write},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Component, Path, PathBuf}};

const ENTRY_LIMIT: usize = 2048;
const BYTE_LIMIT: u64 = 4 * 1024 * 1024 * 1024;
const DEPTH_LIMIT: usize = 24;
const STAGED: &str = "copy";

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

fn check_destination(source: &File, source_path: &Path, dest: &LocalFolder, directory: bool) -> Result<(), String> {
    dest.verify_drive_mapping()?;
    if directory {
        let key = metadata_key(source)?;
        for ancestor in dest.identity().ancestors().take(257) {
            if ancestor.starts_with(source_path) || metadata_key(&paths::directory(ancestor)?)? == key {
                return Err("A folder cannot be copied into itself or a subfolder".into());
            }
        }
    }
    let name = file_name(source_path)?;
    // Check through the held destination directory instead of its path alias.
    match std::fs::symlink_metadata(descriptor(dest.directory()).join(name)) {
        Ok(_) => Err("That name already exists. Nothing was replaced.".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("The destination could not be checked".into()),
    }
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
            if !seen.insert(key) { return Err("This item was dropped more than once".into()); }
            check_destination(&handle, path, &destination, directory)?;
            let mount = PathBuf::from(mount_id(&handle)?);
            let tree = snapshot(&handle, path, &mount, 0, &mut budget)?;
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

fn stage_tree(node: &Node, input: &File, path: &Path, mount: &Path, out: &File, name: &str) -> Result<(), String> {
    if inspect(input, path, mount, node.directory)? != node.revision { return Err("The source changed since review".into()); }
    if node.directory {
        let output_dir = create_batch_child(out, name, true)?;
        for child in &node.children {
            let fd = open_beneath(input, Path::new(&child.name), libc::O_PATH, 0)?;
            stage_tree(child, &fd, &path.join(&child.name), mount, &output_dir, &child.name)?;
        }
        output_dir.sync_all().map_err(|_| "Could not sync the staged folder")?;
    } else {
        let mut source = File::open(descriptor(input)).map_err(|_| "Could not read the dropped file")?;
        let mut output = open_beneath(out, Path::new(name), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600)?;
        let digest = transfer(&mut source, node.revision.size, |bytes| output.write_all(bytes))?;
        output.rewind().map_err(|_| "Could not check the staged copy")?;
        if transfer(&mut output, node.revision.size, |_| Ok(()))? != digest {
            return Err("The staged copy differs from the checked source".into());
        }
        output.sync_all().map_err(|_| "Could not sync the staged copy")?;
    }
    if inspect(input, path, mount, node.directory)? != node.revision { return Err("The source changed during copy".into()); }
    Ok(())
}

fn new_stage_name() -> Result<String, String> {
    let mut random = [0u8; 16];
    File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut random))
        .map_err(|_| "Could not reserve private copy staging")?;
    Ok(format!(".wanderer-drop-{}", random.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join("")))
}

fn copy_one(source: Source, dest: &LocalFolder) -> Result<Option<String>, String> {
    let dest_id = folder_id(dest)?;
    let current = open_source(&source.path)?;
    if snapshot(&current, &source.path, &source.mount, 0, &mut Budget::new())? != source.tree ||
        metadata_key(&current)? != metadata_key(&source.handle)? {
        return Err("The source changed since review".into());
    }
    check_destination(&source.handle, &source.path, dest, source.tree.directory)?;

    let name = new_stage_name()?;
    let stage_path = dest.identity().join(&name);
    let stage = create_batch_child(dest.directory(), &name, true)
        .map_err(|error| format!("{error}. Check {}", stage_path.display()))?;
    let staged = (|| -> Result<(u64, u64), String> {
        let stage_meta = stage.metadata().map_err(|_| "Could not check staging")?;
        if stage_meta.uid() != unsafe { libc::geteuid() } || stage_meta.mode() & 0o077 != 0 ||
            mount_id(&stage)? != mount_id(dest.directory())? || paths::checked_path(&stage, &stage_path)? != stage_path {
            return Err("Private staging could not be verified".into());
        }
        stage_tree(&source.tree, &source.handle, &source.path, &source.mount, &stage, STAGED)?;
        stage.sync_all().map_err(|_| "Could not sync staging")?;
        let current = open_source(&source.path)?;
        if snapshot(&current, &source.path, &source.mount, 0, &mut Budget::new())? != source.tree {
            return Err("The source changed during copy".into());
        }
        check_destination(&source.handle, &source.path, dest, source.tree.directory)?;
        if folder_id(dest)? != dest_id || paths::checked_path(&stage, &stage_path)? != stage_path {
            return Err("The destination changed during copy".into());
        }
        let held = open_beneath(&stage, Path::new(STAGED), libc::O_PATH, 0)?;
        if paths::checked_path(&held, &stage_path.join(STAGED))? != stage_path.join(STAGED) {
            return Err("The staged copy could not be verified".into());
        }
        let key = metadata_key(&held)?;
        raw_move(&stage, STAGED, dest.directory(), &source.tree.name)?;
        Ok(key)
    })();
    let expected = staged.map_err(|error|
        format!("{error}. Originals were not modified. Check private staging at {}", stage_path.display()))?;

    let output = dest.identity().join(&source.tree.name);
    let checked_output = open_beneath(dest.directory(), Path::new(&source.tree.name), libc::O_PATH, 0)
        .and_then(|file| metadata_key(&file));
    if !checked_output.is_ok_and(|key| key == expected) || dest.verify_drive_mapping().is_err() ||
        dest.directory().sync_all().is_err() || stage.sync_all().is_err() {
        return Ok(Some(format!("Copy was published. Check {} before retrying.", output.display())));
    }

    // Never recursively remove staging. Only unlink the checked, empty folder.
    if let Ok(leaf) = CString::new(name.as_str()) {
        if paths::checked_path(&stage, &stage_path).is_ok_and(|path| path == stage_path)
            && unsafe { libc::unlinkat(dest.directory().as_raw_fd(), leaf.as_ptr(), libc::AT_REMOVEDIR) } == 0 {
            let _ = dest.directory().sync_all();
            return Ok(None);
        }
    }
    Ok(Some(format!("Copied. Empty staging may remain at {}", stage_path.display())))
}

#[derive(serde::Serialize)]
pub(crate) struct CopyResult { name: String, ok: bool, message: String }

pub(super) fn copy(drop: PreparedDrop) -> Vec<CopyResult> {
    let PreparedDrop { destination, sources } = drop;
    sources.into_iter().map(|(name, source)| match source.and_then(|source| copy_one(source, &destination)) {
        Ok(warning) => CopyResult { name, ok: true, message: warning.unwrap_or_else(|| "Copied".into()) },
        Err(message) => CopyResult { name, ok: false, message },
    }).collect()
}
