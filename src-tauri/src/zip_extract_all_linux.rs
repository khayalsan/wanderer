//! Extract a reviewed ZIP snapshot into a new, private folder beneath Home.
use crate::{
    editor_save_as::{open_beneath, open_home},
    zip_browser::{self, ZipListing},
    zip_extract_checked::{decode_checked, validate_headers},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::CString,
    fmt::Write as _,
    fs::{self, File, Metadata},
    io::{Cursor, Read, Write as _},
    os::{fd::{AsRawFd, FromRawFd}, unix::fs::MetadataExt},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_ARCHIVE: u64 = 64 * 1024 * 1024;
const MAX_EXPANDED: u64 = 64 * 1024 * 1024;
const MAX_MEMBER: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 512;
const MAX_DEPTH: usize = 16;
const STALE: &str = "Archive changed. Close and reopen this ZIP to review its contents before extracting";

static BUSY: AtomicBool = AtomicBool::new(false);
struct Slot;
impl Slot {
    fn acquire() -> Result<Self, String> {
        BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self).map_err(|_| "Another ZIP is being read. Try again.".into())
    }
}
impl Drop for Slot {
    fn drop(&mut self) { BUSY.store(false, Ordering::Release); }
}

fn same_revision(before: &Metadata, after: &Metadata) -> bool {
    before.dev() == after.dev() && before.ino() == after.ino() && before.len() == after.len()
        && before.ctime() == after.ctime() && before.ctime_nsec() == after.ctime_nsec()
        && before.mtime() == after.mtime() && before.mtime_nsec() == after.mtime_nsec()
}

struct Snapshot {
    bytes: Vec<u8>,
    metadata: Metadata,
    revision: String,
}

fn open_archive(home: &Path, requested: &Path) -> Result<File, String> {
    if home == Path::new("/") { return crate::workspace_paths_linux::regular_file(requested); }
    let relative = requested.strip_prefix(home).map_err(|_| "Archive must be in Home")?;
    if relative.as_os_str().is_empty() || relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Invalid archive path".into());
    }
    let root = open_home(home)?;
    let file = open_beneath(&root, relative, libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW, 0)?;
    if !file.metadata().map_err(|_| "Archive is unavailable")?.is_file() {
        return Err("Choose a regular ZIP file".into());
    }
    Ok(file)
}

fn snapshot(home: &Path, requested: &Path) -> Result<Option<Snapshot>, String> {
    if !requested.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
        return Err("Choose a ZIP archive".into());
    }
    let mut file = open_archive(home, requested)?;
    let metadata = file.metadata().map_err(|_| "Archive is unavailable")?;
    if metadata.len() > MAX_ARCHIVE { return Ok(None); }
    let mut bytes = vec![0; metadata.len() as usize];
    file.read_exact(&mut bytes).map_err(|_| STALE)?;
    let mut extra = [0u8; 1];
    let grew = file.read(&mut extra).map_err(|_| STALE)? != 0;
    let after = file.metadata().map_err(|_| STALE)?;
    if grew || !same_revision(&metadata, &after) {
        return Err(STALE.into());
    }
    let mut revision = format!("linux:{:016x}:{:016x}:", metadata.dev(), metadata.ino());
    for byte in Sha256::digest(&bytes).iter() { let _ = write!(revision, "{byte:02x}"); }
    Ok(Some(Snapshot { bytes, metadata, revision }))
}

pub(crate) fn browse(home: &Path, requested: &Path) -> Result<ZipListing, String> {
    let _slot = Slot::acquire()?;
    let Some(snapshot) = snapshot(home, requested)? else {
        return zip_browser::opened(home, requested).map(|(_, _, parsed)| parsed.listing);
    };
    let name = requested.file_name().ok_or("Choose a ZIP archive")?.to_string_lossy().into_owned();
    let length = snapshot.bytes.len() as u64;
    let mut parsed = zip_browser::parse_reader(&mut Cursor::new(snapshot.bytes), name, length)?;
    parsed.listing.revision = Some(snapshot.revision);
    Ok(parsed.listing)
}

fn safe_component(name: &str) -> Result<CString, String> {
    if name.len() > 200 || name.contains('/') || zip_browser::safe_member(name.as_bytes(), false)? != name {
        return Err("Choose a single safe file or folder name".into());
    }
    CString::new(name).map_err(|_| "Invalid file or folder name".into())
}

fn verify_directory(directory: &File, expected: &Path) -> Result<(), String> {
    let observed = fs::read_link(format!("/proc/self/fd/{}", directory.as_raw_fd()))
        .map_err(|_| "Extraction folder identity is unavailable")?;
    if observed != expected { return Err("An extraction folder moved during the operation".into()); }
    Ok(())
}

fn create_directory(parent: &File, parent_path: &Path, name: &str) -> Result<File, String> {
    let name_c = safe_component(name)?;
    verify_directory(parent, parent_path)?;
    // Exclusive create. We never accept a pre-existing directory nor remove by name.
    if unsafe { libc::mkdirat(parent.as_raw_fd(), name_c.as_ptr(), 0o700) } != 0 {
        return match std::io::Error::last_os_error().kind() {
            std::io::ErrorKind::AlreadyExists => Err(format!("An item named {name} already exists")),
            _ => Err(format!("Could not create folder {name}")),
        };
    }
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name_c.as_ptr(),
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW) };
    if fd < 0 { return Err(format!("Could not open newly created folder {name}")); }
    let child = unsafe { File::from_raw_fd(fd) };
    verify_directory(&child, &parent_path.join(name))?;
    let info = child.metadata().map_err(|_| "New folder identity is unavailable")?;
    if info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
        return Err("New extraction folder is not private".into());
    }
    Ok(child)
}

fn write_file(parent: &File, parent_path: &Path, name: &str, content: &[u8]) -> Result<(), String> {
    let name_c = safe_component(name)?;
    verify_directory(parent, parent_path)?;
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name_c.as_ptr(),
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
    if fd < 0 { return Err(format!("Could not create {name} without replacing an existing item")); }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(content).and_then(|_| file.sync_all())
        .map_err(|_| format!("Could not finish writing {name}"))
}

fn split_path(path: &str) -> (&str, &str) { path.rsplit_once('/').unwrap_or(("", path)) }

pub(crate) fn extract_all(home: &Path, requested: &Path, destination: Option<&Path>, output_name: &str, reviewed: &str) -> Result<PathBuf, String> {
    let _slot = Slot::acquire()?;
    safe_component(output_name)?;
    let destination = destination.or_else(|| requested.parent()).ok_or("Choose an extraction destination")?;
    let relative = destination.strip_prefix(home).map_err(|_| "Choose an extraction destination inside Home")?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Choose a valid extraction destination".into());
    }
    let home_directory = open_home(home)?;
    let relative = if relative.as_os_str().is_empty() { Path::new(".") } else { relative };
    let parent = open_beneath(&home_directory, relative, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
    if home == Path::new("/") {
        verify_directory(&parent, destination)?;
        crate::workspace_paths_linux::verify_write_directory(&parent, destination)?;
    }

    let snapshot = snapshot(home, requested)?.ok_or("Extract All is limited to ZIPs up to 64 MiB")?;
    if reviewed != snapshot.revision { return Err(STALE.into()); }
    let length = snapshot.bytes.len() as u64;
    let mut archive = Cursor::new(snapshot.bytes);
    let parsed = zip_browser::parse_reader(&mut archive, String::new(), length)?;
    if parsed.records.is_empty() || parsed.records.len() > MAX_ENTRIES {
        return Err("Extract All supports 1 to 512 ZIP entries".into());
    }

    let mut directories = BTreeMap::<String, String>::new();
    let mut total = 0u64;
    let mut files = 0usize;
    for record in &parsed.records {
        let parts: Vec<_> = record.name.split('/').collect();
        if parts.len() > MAX_DEPTH { return Err("The ZIP folder nesting is too deep".into()); }
        let mut prefix = String::new();
        for (index, part) in parts.iter().enumerate() {
            safe_component(part)?;
            if !prefix.is_empty() { prefix.push('/'); }
            prefix.push_str(part);
            if !record.directory && index + 1 == parts.len() {
                files += 1;
            } else {
                // Keep portable collision rules, even on case-sensitive mounts.
                let key = prefix.to_lowercase();
                if directories.get(&key).is_some_and(|existing| existing != &prefix) {
                    return Err("The ZIP contains folder names that differ only by case".into());
                }
                directories.entry(key).or_insert_with(|| prefix.clone());
            }
        }
        if record.size > MAX_MEMBER { return Err("A ZIP member exceeds the 16 MiB extraction limit".into()); }
        total = total.checked_add(record.size).filter(|size| *size <= MAX_EXPANDED)
            .ok_or("Extract All is limited to 64 MiB of decoded files")?;
        if directories.len() + files > MAX_ENTRIES { return Err("The ZIP expands into too many files or folders".into()); }
    }

    // Validate every header and checksum before creating any output.
    let starts = validate_headers(&mut archive, &parsed)?;
    let mut decoded = Vec::with_capacity(files);
    for (record, start) in parsed.records.iter().zip(starts) {
        let mut output = Vec::with_capacity(record.size as usize);
        decode_checked(&mut archive, &mut output, record, start)
            .map_err(|reason| format!("{}: {reason}", record.name))?;
        if !record.directory { decoded.push((record.name.as_str(), output)); }
    }
    drop(archive);
    let current = open_archive(home, requested).map_err(|_| STALE)?;
    if !same_revision(&snapshot.metadata, &current.metadata().map_err(|_| STALE)?) { return Err(STALE.into()); }

    let output_path = destination.join(output_name);
    let root = create_directory(&parent, destination, output_name)?;
    let result = (|| -> Result<(), String> {
        let mut handles = HashMap::from([(String::new(), root)]);
        for (_, directory) in directories {
            let (parent_key, leaf) = split_path(&directory);
            let handle = handles.get(parent_key).ok_or("Invalid extraction folder plan")?;
            let child = create_directory(handle, &output_path.join(parent_key), leaf)?;
            handles.insert(directory, child);
        }
        for (path, bytes) in decoded {
            let (parent_key, leaf) = split_path(path);
            let handle = handles.get(parent_key).ok_or("Invalid extraction file plan")?;
            write_file(handle, &output_path.join(parent_key), leaf, &bytes)?;
        }
        for (path, handle) in &handles {
            verify_directory(handle, &output_path.join(path))?;
            handle.sync_all().map_err(|_| "Could not sync the extraction folder")?;
        }
        parent.sync_all().map_err(|_| "Could not sync the extraction destination")?;
        Ok(())
    })();
    result.map_err(|reason| format!("{reason}. A partial extraction may remain at {}. Nothing was replaced.", output_path.display()))?;
    Ok(output_path)
}
