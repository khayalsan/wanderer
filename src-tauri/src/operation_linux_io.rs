//! Checked Linux directory and item operations for reviewed batches.
use crate::{
    editor_save_as::open_beneath,
    operation_journal::{Identity, Revision},
    workspace_paths_linux as paths,
};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString, fs::{self, File, Metadata}, io,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) const MAX_SUBTREE_ENTRIES: usize = 512;
const JOURNAL_DIRECTORY: &str = ".wanderer-batch-receipts";
static CLEANUP_ID: AtomicU64 = AtomicU64::new(0);

pub(super) struct LocalFolder { path: PathBuf, handle: File, mount: PathBuf }

impl LocalFolder {
    pub(super) fn identity(&self) -> &Path { &self.path }
    pub(super) fn io_path(&self) -> PathBuf { self.path.clone() }
    pub(super) fn directory(&self) -> &File { &self.handle }
    pub(super) fn volume_root(&self) -> &Path { &self.mount }
    pub(super) fn drive_root(&self) -> &Path { &self.mount }
    pub(super) fn same_volume(&self, other: &Self) -> bool { self.mount == other.mount }
    pub(super) fn verify_drive_mapping(&self) -> Result<(), String> {
        paths::checked_path(&self.handle, &self.path)?;
        let current = paths::directory(&self.path)?;
        let held = identity(&self.handle)?;
        if identity(&current)? != held || Path::new(&held.volume) != self.mount.as_path() {
            return Err("A reviewed folder or mount changed".into());
        }
        Ok(())
    }
}

fn descriptor(file: &File) -> PathBuf { PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())) }
fn fd_location(file: &File) -> Result<PathBuf, String> {
    fs::read_link(descriptor(file)).map_err(|_| "The checked path is unavailable".into())
}
pub(super) fn mount_id(file: &File) -> Result<String, String> {
    let data = fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))
        .map_err(|_| "Mount identity is unavailable")?;
    let number = data.lines().find_map(|line| line.strip_prefix("mnt_id:"))
        .and_then(|id| id.trim().parse::<u64>().ok()).ok_or("Mount identity is unavailable")?;
    Ok(format!("linux-{number}"))
}
fn stamp(seconds: i64, nanos: i64) -> Result<i64, String> {
    seconds.checked_mul(1_000_000_000).and_then(|v| v.checked_add(nanos))
        .ok_or_else(|| "A file timestamp is out of range".into())
}
fn identity(file: &File) -> Result<Identity, String> {
    let metadata = file.metadata().map_err(|_| "The item is unavailable")?;
    let mut file_id = [0u8; 16];
    file_id[..8].copy_from_slice(&metadata.ino().to_le_bytes());
    // Parent identities frequently survive child changes; don't use ctime here.
    let created = metadata.created().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|time| i64::try_from(time.as_nanos()).ok()).ok_or("Stable item creation time is unavailable")?;
    Ok(Identity { volume: mount_id(file)?, serial: metadata.dev(), file_id, created })
}

pub(super) fn local_scope(path: &Path) -> Result<LocalFolder, String> {
    let journal = crate::filesystem::home()?.join(JOURNAL_DIRECTORY);
    if path.starts_with(&journal) { return Err("Wanderer’s batch recovery folder is not eligible".into()); }
    let handle = paths::directory(path)?;
    if paths::checked_path(&handle, path)? != path { return Err("Use the full folder path".into()); }
    paths::verify_write_directory(&handle, path)?;
    let mount = PathBuf::from(mount_id(&handle)?);
    Ok(LocalFolder { path: path.to_owned(), handle, mount })
}
pub(super) fn local_scope_for_publication(path: &Path, _publication: &Path) -> Result<LocalFolder, String> { local_scope(path) }

pub(super) fn checked_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 255 || matches!(name, "." | "..") || name.contains('/')
        || name.chars().any(char::is_control) {
        return Err("Choose one ordinary file or folder name".into());
    }
    Ok(())
}
pub(super) fn file_name(path: &Path) -> Result<&str, String> {
    let name = path.file_name().and_then(|part| part.to_str()).ok_or("File name is unavailable")?;
    checked_name(name)?;
    Ok(name)
}
fn open_child(parent: &File, name: &str, directory: bool) -> Result<File, String> {
    checked_name(name)?;
    open_beneath(parent, Path::new(name), if directory { libc::O_RDONLY | libc::O_DIRECTORY } else { libc::O_PATH }, 0)
}
pub(super) fn inspect(file: &File, path: &Path, volume: &Path, directory: bool) -> Result<Revision, String> {
    if fd_location(file)? != path { return Err("The item moved or changed".into()); }
    let info = file.metadata().map_err(|_| "The item is unavailable")?;
    if !(if directory { info.is_dir() } else { info.is_file() && info.nlink() == 1 }) {
        return Err("Choose ordinary files and folders without links".into());
    }
    let identity = identity(file)?;
    if Path::new(&identity.volume) != volume { return Err("Use items on the same mount".into()); }
    Ok(Revision { identity, size: info.len(), change_time: stamp(info.ctime(), info.ctime_nsec())?,
        last_write: stamp(info.mtime(), info.mtime_nsec())?, fingerprint: None })
}
pub(super) fn folder_id(folder: &LocalFolder) -> Result<Identity, String> {
    Ok(inspect(folder.directory(), folder.identity(), folder.volume_root(), true)?.identity)
}
pub(super) fn open_directory_slot(parent: &LocalFolder, name: &str, _moving: bool) -> Result<(File, Identity), String> {
    let file = open_child(parent.directory(), name, true)?;
    let id = inspect(&file, &parent.identity().join(name), parent.volume_root(), true)?.identity;
    Ok((file, id))
}
pub(super) fn checked_children(folder: &File, limit: usize, _directories: bool) -> Result<Vec<(String, bool)>, String> {
    let mut names = Vec::new();
    for item in fs::read_dir(descriptor(folder)).map_err(|_| "Could not read the checked folder")? {
        if names.len() == limit { return Err("The folder is too large to review".into()); }
        let item = item.map_err(|_| "Could not check a folder entry")?;
        let name = item.file_name().into_string().map_err(|_| "A file name cannot be represented")?;
        checked_name(&name)?;
        let kind = item.file_type().map_err(|_| "Could not check a folder entry")?;
        if !(kind.is_dir() || kind.is_file()) { return Err("This folder contains links or special items".into()); }
        names.push((name, kind.is_dir()));
    }
    names.sort_unstable();
    Ok(names)
}
fn walk(folder: &File, path: &Path, mount: &Path, depth: u8, left: &mut usize, hash: &mut Sha256) -> Result<(), String> {
    if depth > 24 { return Err("This folder is too deeply nested to move with Undo".into()); }
    let before = inspect(folder, path, mount, true)?;
    let children = checked_children(folder, *left, true)?;
    hash.update((children.len() as u64).to_le_bytes());
    for (name, directory) in children {
        *left = left.checked_sub(1).ok_or("The reviewed folder is too large")?;
        let child = open_child(folder, &name, directory)?;
        let path = path.join(&name);
        let info = inspect(&child, &path, mount, directory)?;
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update([u8::from(directory)]);
        hash.update(info.identity.serial.to_le_bytes());
        hash.update(info.identity.file_id);
        hash.update(info.identity.created.to_le_bytes());
        hash.update(info.size.to_le_bytes());
        hash.update(info.change_time.to_le_bytes());
        hash.update(info.last_write.to_le_bytes());
        if directory { walk(&child, &path, mount, depth + 1, left, hash)?; }
    }
    if inspect(folder, path, mount, true)? != before { return Err("The folder changed during review".into()); }
    Ok(())
}
pub(super) fn inspect_item(file: &File, path: &Path, volume: &Path, directory: bool, left: &mut usize) -> Result<Revision, String> {
    let mut revision = inspect(file, path, volume, directory)?;
    if directory {
        let mut hash = Sha256::new();
        let initial = (*left).min(MAX_SUBTREE_ENTRIES);
        let mut allowed = initial;
        walk(file, path, volume, 0, &mut allowed, &mut hash)?;
        *left -= initial - allowed;
        if inspect(file, path, volume, true)? != revision { return Err("The item changed during review".into()); }
        revision.fingerprint = Some(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect());
    }
    Ok(revision)
}
pub(super) fn open_item(parent: &LocalFolder, name: &str, _moving: bool, directory: bool, left: &mut usize) -> Result<(File, PathBuf, Revision), String> {
    let path = parent.identity().join(name);
    if directory && crate::filesystem::home()?.join(JOURNAL_DIRECTORY).starts_with(&path) {
        return Err("A folder containing Wanderer’s batch recovery data must stay in place".into());
    }
    let file = open_child(parent.directory(), name, directory)?;
    let current = inspect_item(&file, &path, parent.volume_root(), directory, left)?;
    Ok((file, path, current))
}
pub(super) fn requires_vacant(parent: &Path, name: &str) -> Result<(), String> {
    checked_name(name)?;
    match fs::symlink_metadata(parent.join(name)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err("That name already exists. Nothing was replaced.".into()),
        Err(error) => Err(format!("Could not check the destination ({error})")),
    }
}

pub(super) fn raw_move(from: &File, source: &str, to: &File, name: &str) -> Result<(), String> {
    checked_name(source)?;
    checked_name(name)?;
    let source = CString::new(source).map_err(|_| "Invalid source name")?;
    let name = CString::new(name).map_err(|_| "Invalid destination name")?;
    if unsafe { libc::syscall(libc::SYS_renameat2, from.as_raw_fd(), source.as_ptr(),
        to.as_raw_fd(), name.as_ptr(), libc::RENAME_NOREPLACE) } == 0 { return Ok(()); }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EEXIST | libc::ENOTEMPTY) => Err("That name already exists. Nothing was replaced.".into()),
        Some(libc::EXDEV) => Err("The destination is on another mount".into()),
        _ => Err(format!("Could not move the item without replacement ({error})")),
    }
}

pub(super) fn rename_to_checked(
    source: &LocalFolder, file: &File, source_name: &str, output: &File,
    destination: &Path, name: &str, expected: &Revision, destination_id: &Identity,
) -> Result<(), String> {
    rename_to_checked_guarded(source, file, source_name, output, destination, name, expected, destination_id, || Ok(()))
}

pub(super) fn rename_to_checked_guarded(
    source: &LocalFolder, file: &File, source_name: &str, output: &File,
    destination: &Path, name: &str, expected: &Revision, destination_id: &Identity,
    guard: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    source.verify_drive_mapping()?;
    let path = source.identity().join(source_name);
    let info = file.metadata().map_err(|_| "The source changed")?;
    let mut limit = MAX_SUBTREE_ENTRIES;
    let (current, _, revision) = open_item(source, source_name, true, info.is_dir(), &mut limit)?;
    if identity(&current)? != identity(file)? || &revision != expected || fd_location(file)? != path {
        return Err("The item changed since review".into());
    }
    paths::checked_path(output, destination)?;
    let reopened = paths::directory(destination)?;
    if &identity(output)? != destination_id || &identity(&reopened)? != destination_id
        || mount_id(output)? != mount_id(source.directory())? {
        return Err("The destination mount or folder changed".into());
    }
    guard()?;
    raw_move(source.directory(), source_name, output, name)
}
pub(super) fn sync_move(source: &LocalFolder, destination: &File) -> Result<(), String> {
    source.directory().sync_all().and_then(|_| destination.sync_all())
        .map_err(|_| "Move could not be synced. Check both locations before trying again.".into())
}

pub(super) fn create_batch_child(parent: &File, name: &str, directory: bool) -> Result<File, String> {
    checked_name(name)?;
    if !directory {
        return open_beneath(parent, Path::new(name), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL, 0o600);
    }
    let leaf = CString::new(name).map_err(|_| "Invalid folder name")?;
    if unsafe { libc::mkdirat(parent.as_raw_fd(), leaf.as_ptr(), 0o700) } != 0 {
        return Err(format!("Could not create the output folder ({})", io::Error::last_os_error()));
    }
    let child = open_child(parent, name, true)?;
    parent.sync_all().map_err(|_| "The new folder could not be synced")?;
    Ok(child)
}

#[derive(Clone, Copy)]
pub(super) struct FolderPermissions { mode: libc::mode_t, group: libc::gid_t }

pub(super) fn restore_permissions(folder: &File, permissions: FolderPermissions) -> Result<(), String> {
    let meta = folder.metadata().map_err(|_| "The recreated folder is unavailable")?;
    if meta.gid() != permissions.group && unsafe {
        libc::fchown(folder.as_raw_fd(), !0 as libc::uid_t, permissions.group)
    } != 0 { return Err("The original folder group could not be restored".into()); }
    if unsafe { libc::fchmod(folder.as_raw_fd(), permissions.mode) } != 0 {
        return Err("The original folder permissions could not be restored".into());
    }
    folder.sync_all().map_err(|_| "The recreated folder could not be synced".into())
}

pub(super) fn clean_empty(parent: &LocalFolder, name: &str, folder: &File) -> Result<FolderPermissions, String> {
    fn ordinary(file: &File, meta: &Metadata) -> bool {
        meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o7000 == 0
            && unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } == 0
    }
    let meta = folder.metadata().map_err(|_| "The source folder changed")?;
    if !ordinary(folder, &meta) { return Err("Source folder metadata could not be safely recreated".into()); }
    if !checked_children(folder, 1, true).is_ok_and(|children| children.is_empty()) {
        return Err("The source folder is not empty".into());
    }
    let id = CLEANUP_ID.fetch_add(1, Ordering::Relaxed);
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "Clock is unavailable")?.as_nanos();
    let vault_name = format!(".wanderer-merge-{}-{nonce:x}-{id:x}", std::process::id());
    let vault = create_batch_child(parent.directory(), &vault_name, true)?;
    let vault_path = parent.identity().join(&vault_name);
    let vault_meta = vault.metadata().map_err(|_| "Merge recovery folder is unavailable")?;
    if vault_meta.uid() != unsafe { libc::geteuid() } || vault_meta.mode() & 0o077 != 0 {
        return Err("The merge recovery folder is not private".into());
    }
    let vault_c = CString::new(vault_name).map_err(|_| "Invalid recovery name")?;
    let leaf = CString::new(name).map_err(|_| "Invalid source name")?;
    let attempt = (|| -> Result<(), String> {
        paths::checked_path(&vault, &vault_path)?;
        parent.verify_drive_mapping()?;
        let current = open_child(parent.directory(), name, true)?;
        if identity(folder)? != identity(&current)? { return Err("The source folder changed".into()); }
        raw_move(parent.directory(), name, &vault, name)?;
        let unchanged = open_child(&vault, name, true).is_ok_and(|candidate| {
            let Ok(current) = candidate.metadata() else { return false; };
            identity(&candidate).is_ok_and(|checked| identity(folder).is_ok_and(|source| checked == source))
                && ordinary(&candidate, &current) && current.gid() == meta.gid() && current.mode() == meta.mode()
        });
        if unchanged
            && unsafe { libc::unlinkat(vault.as_raw_fd(), leaf.as_ptr(), libc::AT_REMOVEDIR) } == 0 {
            let _ = vault.sync_all();
            return Ok(());
        }
        // Do not replace a folder placed at the old name while we checked.
        raw_move(&vault, name, parent.directory(), name)
            .map_err(|_| format!("Source folder retained at {}", vault_path.join(name).display()))?;
        Err("The source folder changed and was left in place".into())
    })();
    if paths::checked_path(&vault, &vault_path).is_ok() {
        unsafe { libc::unlinkat(parent.directory().as_raw_fd(), vault_c.as_ptr(), libc::AT_REMOVEDIR) };
    }
    let _ = parent.directory().sync_all();
    attempt.map(|_| FolderPermissions { mode: (meta.mode() & 0o777) as libc::mode_t, group: meta.gid() })
}

/// Journals live under the real Home, never in a shared temporary directory.
pub(super) fn create_log_file(name: &str) -> Result<File, String> {
    create_log_file_at(&crate::filesystem::home()?, name)
}

/// The caller supplies the already selected application Home (not the batch folder).
pub(super) fn create_log_file_at(home: &Path, name: &str) -> Result<File, String> {
    let root = local_scope(home)?;
    let directory_name = JOURNAL_DIRECTORY;
    let directory = match open_child(root.directory(), directory_name, true) {
        Ok(file) => file,
        Err(_) => create_batch_child(root.directory(), directory_name, true)?,
    };
    let info = directory.metadata().map_err(|_| "Batch journal folder is unavailable")?;
    if info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
        return Err("The batch journal folder is not private".into());
    }
    paths::checked_path(&directory, &home.join(directory_name))?;
    let file = create_batch_child(&directory, name, false)?;
    directory.sync_all().map_err(|_| "The batch journal could not be synced")?;
    Ok(file)
}

pub(super) fn verify_published_entry(
    parent: &std::fs::File, path: &Path, name: &str, expected_parent: &Identity,
    expected_item: &Revision, directory: bool,
) -> Result<(), String> {
    let uncertain = || "A moved item could not be verified. Check both folders before trying again.".to_owned();
    let volume = Path::new(&expected_parent.volume);
    let visible_parent = crate::workspace_paths_linux::directory(path).map_err(|_| uncertain())?;
    let held = inspect(parent, path, volume, true).map_err(|_| uncertain())?;
    let visible = inspect(&visible_parent, path, volume, true).map_err(|_| uncertain())?;
    if !held.identity.same_object(expected_parent) || !visible.identity.same_object(expected_parent) {
        return Err(uncertain());
    }
    // Checking the original descriptor alone does not prove that the leaf
    // visible through the reviewed destination parent is the same item.
    let flags = if directory { libc::O_RDONLY | libc::O_DIRECTORY } else { libc::O_PATH };
    let entry = crate::editor_save_as::open_beneath(&visible_parent, Path::new(name), flags, 0)
        .map_err(|_| uncertain())?;
    let observed = inspect(&entry, &path.join(name), volume, directory).map_err(|_| uncertain())?;
    if !observed.identity.same_object(&expected_item.identity) || observed.size != expected_item.size
        || observed.change_time != expected_item.change_time || observed.last_write != expected_item.last_write {
        return Err(uncertain());
    }
    Ok(())
}
