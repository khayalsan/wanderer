//! Windows read-only navigation on checked, local, letter-mounted volumes.
//! Home is the startup/tilde folder, not a boundary for this module. Existing
//! action commands do not acquire new authority merely by calling navigation.

use crate::{filesystem::{Entry, Folder}, path_navigation::{Ancestor, FolderTarget}};
use std::{
    fs::{self, File, OpenOptions},
    os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_TRAVERSE, GetDriveTypeW, GetFinalPathNameByHandleW, GetLogicalDrives, GetVolumeNameForVolumeMountPointW,
};

// Win32 OFFLINE, RECALL_ON_OPEN, and RECALL_ON_DATA_ACCESS. Keep
// these checks at each ancestor as well as on the content search's leaves.
pub(super) const RECALL_ATTRIBUTES: u32 = 0x0000_1000 | 0x0004_0000 | 0x0040_0000;
pub(super) const OPEN_NO_RECALL: u32 = 0x0010_0000;

const MAX_DEPTH: usize = 256;
const MAX_ENTRIES: usize = 100_000;
const VOLUME_PREFIX: &str = r"\\?\Volume{";

/// The canonical drive-letter identity and short-lived handles for one request.
/// The letter is display/routing information, not a long-lived authorization.
/// Actual reads below use volume_path plus the verified native child names.
pub(crate) struct LocalFolder {
    drive: char,
    drive_root: PathBuf,
    volume_path: String,
    relative: PathBuf,
    identity: PathBuf,
    _held: Vec<File>,
}

impl LocalFolder {
    pub(crate) fn drive_root(&self) -> &Path { &self.drive_root }
    pub(crate) fn identity(&self) -> &Path { &self.identity }
    pub(crate) fn volume_root(&self) -> &Path { Path::new(&self.volume_path) }
    pub(crate) fn io_path(&self) -> PathBuf { self.volume_root().join(&self.relative) }
    pub(crate) fn directory(&self) -> &File { self._held.last().expect("local scope always keeps a volume handle") }
    pub(crate) fn held_ancestors(&self) -> &[File] { &self._held }
    pub(crate) fn same_volume(&self, other: &Self) -> bool { self.volume_path.eq_ignore_ascii_case(&other.volume_path) }

    pub(crate) fn verify_drive_mapping(&self) -> Result<(), String> {
        if !volume_for_drive(self.drive)?.eq_ignore_ascii_case(&self.volume_path) {
            return Err("This drive changed while the folder was open".into());
        }
        Ok(())
    }
}

pub(crate) fn check_component(name: &str) -> Result<(), String> {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    if name.is_empty() || name.ends_with('.') || name.ends_with(' ') || reserved
        || name.chars().any(|ch| ch.is_control() || r#"\/:*?"<>|"#.contains(ch))
        || name.encode_utf16().count() > 255
    {
        return Err("Choose a folder name without traversal, device names, or alternate streams".into());
    }
    Ok(())
}

fn components(value: &str) -> Result<Vec<&str>, String> {
    let mut parts = Vec::new();
    for part in value.split(['\\', '/']).filter(|part| !part.is_empty()) {
        check_component(part)?; // checks the raw text before Path normalizes dots
        if parts.len() == MAX_DEPTH { return Err("This folder path is too deep".into()); }
        parts.push(part);
    }
    Ok(parts)
}

fn absolute(value: &str) -> Result<(char, Vec<&str>), String> {
    if value.encode_utf16().count() > 32_766 { return Err("This Windows path is too long".into()); }
    // Only DOS drive paths and our returned verbatim DOS paths. In particular,
    // accepting the verbatim prefix does not accept UNC, GUID or device paths.
    let dos = value.strip_prefix(r"\\?\").unwrap_or(value);
    let bytes = dos.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || !matches!(bytes[2], b'\\' | b'/') {
        return Err("Enter a full local drive path, such as C:\\Folder".into());
    }
    Ok((char::from(bytes[0].to_ascii_uppercase()), components(&dos[3..])?))
}

fn volume_parts(path: &str) -> Option<(&str, &str)> {
    let (guid, rest) = path.strip_prefix(VOLUME_PREFIX)?.split_once("}\\")?;
    if guid.len() != 36 || !guid.bytes().enumerate().all(|(at, byte)| {
        if matches!(at, 8 | 13 | 18 | 23) { byte == b'-' } else { byte.is_ascii_hexdigit() }
    }) {
        return None;
    }
    Some((&path[..(VOLUME_PREFIX.len() + guid.len() + 2)], rest))
}

pub(crate) fn is_volume_path(path: &Path) -> bool {
    path.to_str().is_some_and(|value| volume_parts(value).is_some())
}

/// An internal I/O scope. The only input is checked DOS folders; nothing
/// returned from the webview can supply a volume GUID or choose an I/O root.
pub(crate) struct BoundWrite {
    requested: Vec<PathBuf>,
    checked: Vec<LocalFolder>,
}

impl BoundWrite {
    pub(crate) fn new(directories: &[&Path], publication: Option<&Path>) -> Result<Self, String> {
        let checked = directories.iter().map(|&path| match publication {
            Some(destination) => local_scope_for_publication(path, destination),
            None => local_scope(path),
        }).collect::<Result<Vec<_>, _>>()?;
        let first = checked.first().ok_or("Choose a folder")?;
        if checked.iter().any(|folder| folder.drive_root() != first.drive_root() || !folder.same_volume(first)) {
            return Err("Choose source and destination on the same local drive".into());
        }
        for folder in &checked { folder.verify_drive_mapping()?; }
        Ok(Self { requested: directories.iter().map(|path| path.to_path_buf()).collect(), checked })
    }

    pub(crate) fn root(&self) -> &Path { self.checked[0].volume_root() }

    pub(crate) fn folder(&self, index: usize) -> PathBuf { self.checked[index].io_path() }

    pub(crate) fn child(&self, index: usize, path: &Path) -> Result<PathBuf, String> {
        if path.parent() != Some(self.requested[index].as_path()) {
            return Err("Choose items from the checked source folder".into());
        }
        let name = path.file_name().and_then(|name| name.to_str()).ok_or("File name is unavailable")?;
        check_component(name)?;
        Ok(self.folder(index).join(name))
    }

    pub(crate) fn display(&self, output: &Path) -> String {
        let first = &self.checked[0];
        // A later mapping change cannot redirect the operation. If it
        // happened, report the real GUID path, not the reassigned drive.
        if first.verify_drive_mapping().is_ok() {
            if let Ok(relative) = output.strip_prefix(first.volume_root()) {
                return first.drive_root().join(relative).to_string_lossy().into_owned();
            }
        }
        output.to_string_lossy().into_owned()
    }
}

fn volume_for_drive(drive: char) -> Result<String, String> {
    let root: Vec<u16> = format!("{drive}:\\").encode_utf16().chain([0]).collect();
    // GetDriveTypeW: removable/physical fixed/optical/RAM. No drive guesses
    // and no UNC directory calls for a disconnected/mapped network drive.
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6) {
        return Err("Choose a mounted local drive, not a network drive".into());
    }
    let mut name = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32) } == 0 {
        return Err("This drive has no checkable local volume identity".into());
    }
    let end = name.iter().position(|unit| *unit == 0).ok_or("Invalid volume identity")?;
    let path = String::from_utf16(&name[..end]).map_err(|_| "Invalid volume identity")?;
    if !matches!(volume_parts(&path), Some((_, ""))) { return Err("Invalid local volume identity".into()); }
    Ok(path)
}

pub(crate) fn listed_storage_places() -> Result<crate::drive_places::StoragePlaces, String> {
    use crate::drive_places::{DrivePlace, SharePlace, StoragePlaces};
    let letters = unsafe { GetLogicalDrives() };
    if letters == 0 { return Err("Could not list drives and shares".into()); }
    let mut inventory = StoragePlaces::default();
    for index in 0..26 {
        if letters & (1u32 << index) == 0 { continue; }
        let drive = char::from(b'A' + index as u8);
        let root: Vec<u16> = format!("{drive}:\\").encode_utf16().chain([0]).collect();
        let detail = match unsafe { GetDriveTypeW(root.as_ptr()) } {
            2 => "Removable drive",
            3 => "Local drive",
            4 => {
                // Report the Windows drive letter only. No UNC lookup,
                // availability probe, or open route for redirected drives.
                inventory.shares.push(SharePlace {
                    name: format!("{drive}:"),
                    path: None,
                    detail: "File Explorer only",
                });
                continue;
            }
            5 => "Optical drive",
            6 => "RAM drive",
            _ => continue, // No availability or metadata probes for redirected drives.
        };
        // Reuse the same local volume-GUID check as checked navigation. Don't
        // open the root, query its file system, or reconnect remote letters.
        if volume_for_drive(drive).is_err() { continue; }
        inventory.drives.push(DrivePlace {
            name: format!("{drive}:"),
            path: format!(r"\\?\{drive}:\"),
            detail,
        });
    }
    Ok(inventory)
}

fn folder_access_error(error: std::io::Error, fallback: &str) -> String {
    let reason = match error.raw_os_error() {
        Some(5) => "Windows denied access to this folder or one of its parents",
        Some(32) => "Another program is blocking access to this folder or one of its parents",
        Some(33) => "Another program locked part of this folder or one of its parents",
        _ if error.kind() == std::io::ErrorKind::PermissionDenied => "Permission denied for this folder",
        _ => fallback,
    };
    match error.raw_os_error() {
        Some(code) => format!("{reason} (OS error {code})"),
        None => reason.to_owned(),
    }
}

fn open_directory(path: &Path, share_write: bool, local_data: bool) -> Result<File, String> {
    let handle = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
        .share_mode(FILE_SHARE_READ | if share_write { FILE_SHARE_WRITE } else { 0 })
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
            | if local_data { OPEN_NO_RECALL } else { 0 })
        .open(path).map_err(|error| folder_access_error(error, "This folder is unavailable"))?;
    let attributes = handle.metadata().map_err(|_| "This folder is unavailable")?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 { return Err("This folder is a link, junction, or mount point".into()); }
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 { return Err("This item is not a folder".into()); }
    if local_data && attributes & RECALL_ATTRIBUTES != 0 { return Err("This folder is not available locally".into()); }
    Ok(handle)
}

fn observed_relative(handle: &File, volume: &str, buffer: &mut [u16]) -> Result<PathBuf, String> {
    // FILE_NAME_NORMALIZED | VOLUME_NAME_GUID
    let len = unsafe {
        GetFinalPathNameByHandleW(handle.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, 1)
    } as usize;
    if len == 0 || len >= buffer.len() { return Err("This folder's native path could not be verified".into()); }
    let observed = String::from_utf16(&buffer[..len]).map_err(|_| "This folder's name cannot be represented")?;
    let (observed_volume, relative) = volume_parts(&observed).ok_or("This folder is not on a checked local volume")?;
    if !observed_volume.eq_ignore_ascii_case(volume) { return Err("This folder changed volumes".into()); }
    let mut path = PathBuf::new();
    for part in components(relative)? { path.push(part); }
    Ok(path)
}

pub(crate) fn local_scope(path: &Path) -> Result<LocalFolder, String> {
    scoped_folder(path, None, false)
}

pub(crate) fn local_content_scope(path: &Path) -> Result<LocalFolder, String> {
    scoped_folder(path, None, true)
}

// Windows opens a rename's destination directory for FILE_WRITE_DATA.
// Keep the destination directory held without FILE_SHARE_DELETE, but don't
// block that write-open with our own traversal handle. This is not a grant of
// write access: the handles still request only attributes and traversal.
pub(crate) fn local_scope_for_publication(path: &Path, destination: &Path) -> Result<LocalFolder, String> {
    let destination = absolute(destination.to_str().ok_or("This Windows path cannot be represented")?)?;
    scoped_folder(path, Some(destination), false)
}

fn scoped_folder(path: &Path, publication: Option<(char, Vec<&str>)>, local_data: bool) -> Result<LocalFolder, String> {
    let text = path.to_str().ok_or("This Windows path cannot be represented")?;
    let (drive, parts) = absolute(text)?;
    let shares_write = |prefix: &[&str]| publication.as_ref().is_some_and(|(target_drive, target)| {
        *target_drive == drive && target.len() == prefix.len()
            && target.iter().zip(prefix).all(|(left, right)| left.eq_ignore_ascii_case(right))
    });
    let volume_path = volume_for_drive(drive)?;
    let volume_root = Path::new(&volume_path);
    let drive_root = PathBuf::from(format!("\\\\?\\{drive}:\\"));
    let mut buffer = vec![0u16; 32_768];

    let volume = open_directory(volume_root, shares_write(&[]), local_data)?;
    if !observed_relative(&volume, &volume_path, &mut buffer)?.as_os_str().is_empty() {
        return Err("The selected drive did not resolve to its volume root".into());
    }
    let mut held = vec![volume];
    let mut relative = PathBuf::new();
    for (index, part) in parts.iter().enumerate() {
        let child = open_directory(&volume_root.join(&relative).join(*part), shares_write(&parts[..=index]), local_data)?;
        let actual = observed_relative(&child, &volume_path, &mut buffer)?;
        if actual.parent() != Some(relative.as_path()) {
            return Err("A folder moved or redirected while opening the path".into());
        }
        // Preserve case and names read from the handle, not what was typed.
        relative = actual;
        held.push(child);
    }
    let identity = if relative.as_os_str().is_empty() { drive_root.clone() } else { drive_root.join(&relative) };
    let folder = LocalFolder { drive, drive_root, volume_path, relative, identity, _held: held };
    folder.verify_drive_mapping()?;
    Ok(folder)
}

pub(crate) fn list_folder(path: &Path) -> Result<Folder, String> {
    list_checked_folder(&local_scope(path)?)
}

pub(crate) fn list_checked_folder(folder: &LocalFolder) -> Result<Folder, String> {
    // Never turn the display drive letter back into an I/O target in this
    // request. All previously inspected components remain held while reading.
    let location = Path::new(&folder.volume_path).join(&folder.relative);
    let children = fs::read_dir(location)
        .map_err(|error| folder_access_error(error, "This folder could not be listed"))?;
    let mut entries = Vec::new();
    for (index, child) in children.enumerate() {
        if index == MAX_ENTRIES { return Err("This folder has too many entries to list in one view".into()); }
        let child = child.map_err(|_| "This folder changed while it was being listed")?;
        let Ok(name) = child.file_name().into_string() else { continue };
        if check_component(&name).is_err() { continue; }
        // DirEntry metadata does not traverse symlinks. Treat every reparse
        // point as a link, including directory junctions and mount points.
        let Ok(metadata) = child.metadata() else { continue };
        let attributes = metadata.file_attributes();
        let kind = if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 { "link" }
            else if metadata.is_dir() { "folder" } else { "file" };
        let child_path = folder.identity().join(&name);
        entries.push(Entry {
            path: child_path.to_str().ok_or("An entry path cannot be represented")?.to_owned(),
            hidden: name.starts_with('.') || attributes & FILE_ATTRIBUTE_HIDDEN != 0,
            size: (kind == "file").then_some(metadata.len()),
            modified: metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|time| time.as_secs()),
            name,
            kind,
        });
    }
    folder.verify_drive_mapping()?;
    entries.sort_by_cached_key(|entry| (entry.kind != "folder", entry.name.to_lowercase()));
    let root_label = format!("{}:\\", folder.drive);
    let parent = if folder.relative.as_os_str().is_empty() { None }
        else { Some(folder.drive_root().join(folder.relative.parent().unwrap_or(Path::new(""))).to_string_lossy().into_owned()) };
    Ok(Folder {
        path: folder.identity().to_string_lossy().into_owned(),
        name: folder.identity().file_name().and_then(|name| name.to_str()).unwrap_or(&root_label).to_owned(),
        parent,
        entries,
    })
}

pub(crate) fn resolve_folder_path(home: &Path, base: &Path, input: &str) -> Result<FolderTarget, String> {
    if input.trim().is_empty() { return Err("Enter a folder path".into()); }
    if input.encode_utf16().count() > 32_766 { return Err("This Windows path is too long".into()); }
    let mut relative_to = None;
    let requested = if input == "~" {
        home.to_path_buf()
    } else if let Some(tail) = input.strip_prefix("~/").or_else(|| input.strip_prefix("~\\")) {
        if tail.starts_with(['\\', '/']) { return Err("Use a relative path after Home".into()); }
        let anchor = local_scope(home)?;
        let mut requested = anchor.identity().to_path_buf();
        for part in components(tail)? { requested.push(part); }
        relative_to = Some(anchor);
        requested
    } else if input.starts_with(['\\', '/']) || input.as_bytes().get(1) == Some(&b':') {
        // Reject network, device, root-relative and drive-relative input in the
        // same validator used when opening it. An absolute path needs no base.
        absolute(input)?;
        PathBuf::from(input)
    } else {
        let anchor = local_scope(base)?;
        let mut requested = anchor.identity().to_path_buf();
        for part in components(input)? { requested.push(part); }
        relative_to = Some(anchor);
        requested
    };

    let folder = local_scope(&requested)?;
    if let Some(anchor) = relative_to {
        anchor.verify_drive_mapping()?;
        if !folder.volume_path.eq_ignore_ascii_case(&anchor.volume_path) || !folder.identity().starts_with(anchor.identity()) {
            return Err("The base folder changed while resolving this path".into());
        }
    }
    let mut current = folder.drive_root().to_path_buf();
    let mut ancestors = vec![Ancestor { label: format!("{}:\\", folder.drive), path: current.clone() }];
    for name in folder.relative.iter() {
        current.push(name);
        ancestors.push(Ancestor {
            label: if current == home { "Home".into() } else { name.to_string_lossy().into_owned() },
            path: current.clone(),
        });
    }
    let identity = folder.identity().to_path_buf();
    let rendered = identity.to_str().ok_or("Folder path cannot be displayed")?;
    let display_path = rendered.strip_prefix(r"\\?\").unwrap_or(rendered).to_owned();
    Ok(FolderTarget { identity, display_path, ancestors })
}
