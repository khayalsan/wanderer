//! Windows Extract All: extract every member of a bounded classic ZIP
//! into a NEW directory. Archive parsing and all checksums are validated before
//! any output exists. This is explicitly not a multi-file atomic transaction:
//! a disk/access/concurrency failure after directory creation leaves the
//! partial folder for inspection. Never remove or overwrite anything here.
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::{AsRawHandle, FromRawHandle}},
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
};
use flate2::bufread::DeflateDecoder;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, STATUS_OBJECT_NAME_COLLISION},
    Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_TRAVERSE,
        FILE_WRITE_ATTRIBUTES,
    },
};
use crate::{zip_browser::{self, MemberRecord}, zip_extract_checked::validate_headers};

static EXTRACTING_ALL: AtomicBool = AtomicBool::new(false);
struct ExtractSlot;
impl Drop for ExtractSlot {
    fn drop(&mut self) { EXTRACTING_ALL.store(false, Ordering::Release); }
}
const MAX_ENTRIES: usize = 512; // includes implicit directories
const MAX_DEPTH: usize = 16;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
const MAX_MEMBER: u64 = 16 * 1024 * 1024;
const MAX_COMPRESSED: u64 = 20 * 1024 * 1024;

const OBJ_CASE_INSENSITIVE: u32 = 0x40;
const OBJ_DONT_REPARSE: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const FILE_CREATE: u32 = 2;
const FILE_CREATED: usize = 2;
const FILE_DIRECTORY_FILE: u32 = 1;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;

#[repr(C)]
struct UnicodeString {
    length: u16,
    max_length: u16,
    buffer: *mut u16,
}
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: HANDLE,
    name: *mut UnicodeString,
    attributes: u32,
    security: *mut core::ffi::c_void,
    quality_of_service: *mut core::ffi::c_void,
}
#[repr(C)]
struct IoStatus {
    status_or_pointer: isize,
    information: usize,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut HANDLE,
        access: u32,
        attributes: *mut ObjectAttributes,
        io_status: *mut IoStatus,
        allocation_size: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        create_options: u32,
        ea_buffer: *const core::ffi::c_void,
        ea_length: u32,
    ) -> i32;
}

fn local_drive(path: &Path) -> bool {
    crate::workspace_paths_windows::is_volume_path(path)
        || (matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            && path.is_absolute())
}

fn hold_destination(home: &Path, destination: &Path) -> Result<Vec<File>, String> {
    if !local_drive(home) || !local_drive(destination) {
        return Err("Extract All requires a checked local volume".into());
    }
    let relative = destination.strip_prefix(home).map_err(|_| "Choose a destination on the checked volume")?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Choose a folder on the checked volume".into());
    }
    if !crate::workspace_paths_windows::is_volume_path(destination)
        && fs::canonicalize(destination).map_err(|_| "Extraction destination is unavailable")?.as_path() != destination {
        return Err("Choose a canonical folder on the checked volume".into());
    }

    // Pin the chain from the local drive root, not just the leaf under Home.
    let mut chain = Vec::new();
    let mut pending = Vec::new();
    if crate::workspace_paths_windows::is_volume_path(home) {
        let mut current = home.to_path_buf();
        pending.push(current.clone());
        for part in relative.components() {
            current.push(part.as_os_str());
            pending.push(current.clone());
        }
    } else {
        let mut current = PathBuf::new();
        for component in destination.components() {
            current.push(component.as_os_str());
            if matches!(component, Component::Prefix(_)) { continue; }
            if !matches!(component, Component::RootDir | Component::Normal(_)) {
                return Err("Choose a canonical folder on the checked volume".into());
            }
            pending.push(current.clone());
        }
    }
    for current in pending {
        let handle = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&current).map_err(|_| "Extraction destination is unavailable or locked")?;
        let attrs = handle.metadata().map_err(|_| "Extraction destination is unavailable")?.file_attributes();
        if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 || attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("Extraction destination cannot contain links or junctions".into());
        }
        if !zip_browser::windows_handle_matches(&handle, &current)? {
            return Err("Extraction destination identity changed".into());
        }
        chain.push(handle);
    }
    if chain.is_empty() { return Err("Extraction destination is unavailable".into()); }
    Ok(chain)
}

fn check_component(name: &str) -> Result<(), String> {
    // The first full-tree backend accepts only conservative names: ASCII case
    // folding is unambiguous here, and "~" cannot hit an existing 8.3 alias.
    if name.len() > 160 || name.bytes().any(|b| !(0x20..=0x7e).contains(&b))
        || name.chars().any(|c| "/\\:*?\"<>|~".contains(c))
        || zip_browser::safe_member(name.as_bytes(), false)? != name {
        return Err("Extract all requires safe plain Windows file and folder names".into());
    }
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit()) {
        return Err("An archive name is reserved on Windows".into());
    }
    Ok(())
}

fn create_child(parent: &File, name: &str, directory: bool) -> Result<File, String> {
    let access = if directory {
        FILE_READ_ATTRIBUTES | FILE_TRAVERSE
    } else {
        FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES
    };
    let attributes = if directory { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let share = if directory { FILE_SHARE_READ } else { 0 };
    create_new_child(parent, name, directory, access, attributes, share)?
        .ok_or_else(|| format!("A file or folder named {name} already exists"))
}

/// Create a private, exclusive ZIP staging file under an already checked
/// directory handle. A concurrent reparse change cannot redirect the open.
pub(crate) fn create_staging_file(parent: &File, name: &str) -> Result<Option<File>, String> {
    create_new_child(parent, name, false, DELETE | FILE_GENERIC_WRITE | FILE_WRITE_ATTRIBUTES, FILE_ATTRIBUTE_HIDDEN, 0)
}

fn create_new_child(parent: &File, name: &str, directory: bool, access: u32, attributes: u32, share: u32) -> Result<Option<File>, String> {
    check_component(name)?;
    let mut wide: Vec<u16> = Path::new(name).as_os_str().encode_wide().collect();
    let byte_len = (wide.len() * size_of::<u16>()) as u16;
    let mut unicode = UnicodeString { length: byte_len, max_length: byte_len, buffer: wide.as_mut_ptr() };
    let mut object = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root: parent.as_raw_handle(),
        name: &mut unicode,
        attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        security: null_mut(),
        quality_of_service: null_mut(),
    };
    let mut io = IoStatus { status_or_pointer: 0, information: 0 };
    let mut handle = null_mut();
    // FILE_CREATE is exclusive for both files and directories. Passing just a
    // checked component against a held directory handle avoids path reopens.
    let status = unsafe {
        NtCreateFile(&mut handle, SYNCHRONIZE | access, &mut object, &mut io,
            null(), attributes, share, FILE_CREATE,
            FILE_SYNCHRONOUS_IO_NONALERT | if directory { FILE_DIRECTORY_FILE } else { FILE_NON_DIRECTORY_FILE },
            null(), 0)
    };
    if status < 0 || handle.is_null() || handle as isize == -1 || io.information != FILE_CREATED {
        if !handle.is_null() && handle as isize != -1 { unsafe { CloseHandle(handle); } }
        if status == STATUS_OBJECT_NAME_COLLISION { return Ok(None); }
        return Err(format!("Could not exclusively create {name} (Windows status 0x{:08x})", status as u32));
    }
    // Access to the underlying object stays on this handle; no reopen or cleanup
    // by name could follow path replacement to an object we did not create.
    Ok(Some(unsafe { File::from_raw_handle(handle) }))
}

struct PlannedFile {
    path: String,
    number: usize,
    output: Vec<u8>,
}

fn plan_paths(records: &[MemberRecord]) -> Result<(BTreeMap<String, String>, Vec<PlannedFile>), String> {
    if records.is_empty() || records.len() > MAX_ENTRIES {
        return Err("Extract all supports up to 512 ZIP entries".into());
    }
    let mut directories = BTreeMap::<String, String>::new();
    let mut files = Vec::new();
    let mut file_keys = HashSet::new();
    let mut total = 0u64;
    for (number, entry) in records.iter().enumerate() {
        let parts: Vec<_> = entry.name.split('/').collect();
        if parts.len() > MAX_DEPTH { return Err("The ZIP folder nesting is too deep".into()); }
        let mut prefix = String::new();
        for (index, component) in parts.iter().enumerate() {
            check_component(component)?;
            if !prefix.is_empty() { prefix.push('/'); }
            prefix.push_str(component);
            let key = prefix.to_ascii_lowercase();
            if index + 1 == parts.len() && !entry.directory {
                if directories.contains_key(&key) || !file_keys.insert(key) {
                    return Err("The ZIP contains colliding files or folders".into());
                }
                if entry.size > MAX_MEMBER || entry.compressed > MAX_COMPRESSED {
                    return Err("A ZIP member exceeds the single-file extraction limit".into());
                }
                total = total.checked_add(entry.size).filter(|size| *size <= MAX_TOTAL)
                    .ok_or("Extract all is limited to 64 MiB of decoded files")?;
                files.push(PlannedFile { path: prefix.clone(), number, output: Vec::new() });
            } else {
                if file_keys.contains(&key) { return Err("The ZIP contains a file/folder collision".into()); }
                if let Some(existing) = directories.get(&key) {
                    if existing != &prefix { return Err("The ZIP contains folder names that differ only by case".into()); }
                } else {
                    directories.insert(key, prefix.clone());
                }
            }
            if directories.len() + files.len() > MAX_ENTRIES {
                return Err("The ZIP expands into too many files or folders".into());
            }
        }
    }
    Ok((directories, files))
}

/// Deliberately buffer at most 64 MiB of fully validated output so even a bad
/// checksum in the last member is detected before any destination is created.
/// Local headers, flags, methods, ranges and descriptors were already
/// verified by the shared strict ZIP preflight.
fn decode(archive: &mut File, entry: &MemberRecord, start: u64) -> Result<Vec<u8>, String> {
    archive.seek(SeekFrom::Start(start)).map_err(|_| "ZIP member could not be read")?;
    let mut compressed = vec![0u8; entry.compressed as usize];
    archive.read_exact(&mut compressed).map_err(|_| "ZIP member is truncated")?;
    let bytes = if entry.method == 0 { compressed } else {
        let mut decoded = Vec::with_capacity(entry.size as usize);
        let mut decoder = DeflateDecoder::new(compressed.as_slice());
        (&mut decoder).take(entry.size + 1).read_to_end(&mut decoded)
            .map_err(|_| "Deflate stream is malformed")?;
        if !decoder.get_ref().is_empty() { return Err("Deflate stream has trailing bytes".into()); }
        decoded
    };
    if bytes.len() as u64 != entry.size || crc32fast::hash(&bytes) != entry.crc {
        return Err("ZIP member size or checksum does not match".into());
    }
    Ok(bytes)
}

fn split_leaf(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn write_tree(root: File, directories: BTreeMap<String, String>, files: Vec<PlannedFile>) -> Result<(), String> {
    let mut handles = BTreeMap::new();
    handles.insert(String::new(), root);
    // Folded keys order each prefix before its descendants. A branch is
    // created by handle and never traversed via a string path.
    for (key, original) in directories {
        let (parent, name) = split_leaf(&original);
        let parent = handles.get(&parent.to_ascii_lowercase()).ok_or("Extraction folder plan is invalid")?;
        let child = create_child(parent, name, true)?;
        handles.insert(key, child);
    }
    // Keep exclusive file handles until every write has completed.
    let mut written_files = Vec::with_capacity(files.len());
    for file in files {
        let (parent, name) = split_leaf(&file.path);
        let parent = handles.get(&parent.to_ascii_lowercase()).ok_or("Extraction folder plan is invalid")?;
        let mut child = create_child(parent, name, false)?;
        child.write_all(&file.output).and_then(|_| child.sync_all())
            .map_err(|_| format!("Could not finish writing {}", file.path))?;
        written_files.push(child);
    }
    Ok(())
}

/// Caller must supply the revision of the listing last shown to the user.
/// The optional destination defaults to the ZIP folder. The new folder name
/// is one safe component, never a path or an archive-controlled override.
pub(crate) fn extract_all(
    home: &Path,
    archive_path: &Path,
    destination_folder: Option<&Path>,
    output_folder_name: &str,
    shown_revision: &str,
) -> Result<PathBuf, String> {
    if EXTRACTING_ALL.swap(true, Ordering::AcqRel) { return Err("An archive is already being extracted".into()); }
    let _slot = ExtractSlot;
    check_component(output_folder_name)?;
    let destination = destination_folder.or_else(|| archive_path.parent()).ok_or("Choose an extraction destination")?;
    let (mut archive, _held_archive, parsed) = zip_browser::opened_locked(home, archive_path)?;
    zip_browser::require_extractable_archive(&archive)?;
    zip_browser::require_revision(&mut archive, shown_revision)?;
    let (directories, mut files) = plan_paths(&parsed.records)?;
    let starts = validate_headers(&mut archive, &parsed)?;
    for file in &mut files {
        file.output = decode(&mut archive, &parsed.records[file.number], starts[file.number])
            .map_err(|reason| format!("{}: {reason}", file.path))?;
    }
    let chain = hold_destination(home, destination)?;
    zip_browser::require_revision(&mut archive, shown_revision)?;
    let parent = chain.last().ok_or("Extraction destination is unavailable")?;
    zip_browser::require_extractable_archive(&archive)?;
    let output = destination.join(output_folder_name);
    let root = create_child(parent, output_folder_name, true)?;
    write_tree(root, directories, files)
        .map_err(|reason| format!("{reason}. A partial extraction may remain at {}. Nothing was replaced.", output.display()))?;
    Ok(output)
}
