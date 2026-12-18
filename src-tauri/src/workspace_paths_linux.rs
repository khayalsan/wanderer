//! Linux browsing uses directory handles. Write and content-read commands
//! retain their own capability checks; a listing does not grant access.
use crate::{editor_save_as::{open_beneath, open_home}, filesystem::{Entry, Folder},
    path_navigation::{Ancestor, FolderTarget}};
use std::{fs::{self, File}, os::fd::AsRawFd, path::{Component, Path, PathBuf},
    time::UNIX_EPOCH};

pub(crate) const ROOT: &str = "/";

pub(crate) fn directory(requested: &Path) -> Result<File, String> {
    let relative = requested.strip_prefix(ROOT).map_err(|_| "Use an absolute folder path")?;
    let root = open_home(Path::new(ROOT))?;
    let relative = if relative.as_os_str().is_empty() { Path::new(".") } else { relative };
    open_beneath(&root, relative, libc::O_RDONLY | libc::O_DIRECTORY, 0)
        .map_err(|error| if error == "Links and paths outside Home are unavailable" {
            "Symbolic links cannot be used to open folders".into()
        } else { error })
}

fn descriptor_path(folder: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()))
}

fn visible_path(requested: &Path) -> Result<PathBuf, String> {
    let mut path = PathBuf::from(ROOT);
    for part in requested.components() {
        match part {
            Component::Normal(name) => path.push(name),
            Component::ParentDir => { path.pop(); }
            Component::RootDir | Component::CurDir => {}
            _ => return Err("Invalid folder path".into()),
        }
    }
    Ok(path)
}

pub(crate) fn checked_path(folder: &File, requested: &Path) -> Result<PathBuf, String> {
    let path = visible_path(requested)?;
    if fs::read_link(descriptor_path(folder)).ok().as_deref() != Some(path.as_path()) {
        return Err("The folder changed while opening it".into());
    }
    Ok(path)
}

pub(crate) fn list_folder(home: &Path, requested: &Path) -> Result<Folder, String> {
    let folder = directory(requested)?;
    let path = checked_path(&folder, requested)?;
    let mut entries = Vec::new();
    for item in fs::read_dir(descriptor_path(&folder)).map_err(|_| "Could not read this folder")? {
        let Ok(item) = item else { continue };
        // Do not expose lossy names as actionable paths to a different file.
        let Ok(name) = item.file_name().into_string() else { continue };
        let Ok(metadata) = fs::symlink_metadata(item.path()) else { continue };
        let kind = if metadata.is_dir() { "folder" }
            else if metadata.is_file() { "file" }
            else { "link" };
        entries.push(Entry {
            path: path.join(&name).to_str().ok_or("This path is not valid Unicode")?.into(),
            hidden: name.starts_with('.'),
            name,
            kind,
            size: metadata.is_file().then_some(metadata.len()),
            modified: metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|value| value.as_secs()),
        });
    }
    checked_path(&folder, &path)?;
    entries.sort_by_cached_key(|item| (item.kind != "folder", item.name.to_lowercase()));
    Ok(Folder {
        name: if path == home { "Home".into() } else {
            path.file_name().and_then(|name| name.to_str()).unwrap_or(ROOT).into()
        },
        parent: path.parent().and_then(Path::to_str).map(str::to_owned),
        path: path.to_str().ok_or("This path is not valid Unicode")?.into(),
        entries,
    })
}

pub(crate) fn resolve(home: &Path, base: &Path, input: &str) -> Result<FolderTarget, String> {
    if input.trim().is_empty() { return Err("Enter a folder path".into()); }
    let requested = if input == "~" { home.to_path_buf() }
        else if let Some(tail) = input.strip_prefix("~/") { home.join(tail.trim_start_matches('/')) }
        else if Path::new(input).is_absolute() { PathBuf::from(input) }
        else { base.join(input) };
    let folder = directory(&requested)?;
    let identity = checked_path(&folder, &requested)?;
    let start = if identity.starts_with(home) && home != Path::new(ROOT) { home } else { Path::new(ROOT) };
    let relative = identity.strip_prefix(start).map_err(|_| "Invalid folder path")?;
    let mut current = start.to_path_buf();
    let mut ancestors = vec![Ancestor {
        label: if start == home && home != Path::new(ROOT) { "Home".into() } else { ROOT.into() },
        path: current.clone(),
    }];
    for part in relative.components() {
        let Component::Normal(name) = part else { return Err("Invalid folder path".into()); };
        current.push(name);
        ancestors.push(Ancestor { label: name.to_str().ok_or("This path is not valid Unicode")?.into(), path: current.clone() });
    }
    Ok(FolderTarget {
        display_path: identity.to_str().ok_or("This path is not valid Unicode")?.into(),
        identity,
        ancestors,
    })
}

/// Show mounted block devices and standard desktop removable-media mounts.
pub(crate) fn mounted_locations(home: &Path) -> Vec<String> {
    use std::{collections::BTreeSet, io::{BufRead, BufReader, Read}};
    let Ok(file) = File::open("/proc/self/mountinfo") else { return Vec::new(); };
    let mut locations = BTreeSet::new();
    // No stat or traversal of mounts while the workspace starts.
    for line in BufReader::new(file.take(2 * 1024 * 1024)).lines() {
        let Ok(line) = line else { break };
        let Some((mount, fs)) = line.split_once(" - ") else { continue };
        let Some(encoded_path) = mount.split_ascii_whitespace().nth(4) else { continue };
        let Some(source) = fs.split_ascii_whitespace().nth(1) else { continue };
        let Some(path) = decode_mount_field(encoded_path) else { continue };
        let candidate = Path::new(&path);
        if !candidate.is_absolute() || candidate == Path::new(ROOT) || candidate == home
            || candidate.starts_with("/boot") || candidate.starts_with("/var/lib") {
            continue;
        }
        if source.starts_with("/dev/") || ["/media", "/run/media", "/mnt"].iter().any(|&base| candidate.starts_with(base)) {
            locations.insert(path);
        }
    }
    locations.into_iter().take(32).collect()
}

fn decode_mount_field(value: &str) -> Option<String> {
    let mut output = Vec::with_capacity(value.len());
    let mut bytes = value.as_bytes().iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' { output.push(byte); continue; }
        let escaped = [bytes.next()?, bytes.next()?, bytes.next()?];
        let decoded = match &escaped {
            b"040" => b' ',
            b"011" => b'\t',
            b"012" => b'\n',
            b"134" => b'\\',
            _ => return None,
        };
        output.push(decoded);
    }
    String::from_utf8(output).ok().filter(|path| !path.chars().any(char::is_control))
}

/// A read listing never grants a write. On paths outside Home use the
/// filesystem root with no-follow resolution and admit ordinary data volumes
/// only; Trash has its own recoverability requirements.
pub(crate) fn write_root(home: &Path, folders: &[&Path]) -> Result<PathBuf, String> {
    if folders.iter().all(|path| path.starts_with(home)) { return Ok(home.to_path_buf()); }
    for &path in folders {
        let handle = directory(path)?;
        if checked_path(&handle, path)? != path { return Err("Use the full folder path".into()); }
        verify_write_directory(&handle, path)?;
    }
    Ok(PathBuf::from(ROOT))
}

pub(crate) fn verify_write_directory(handle: &File, path: &Path) -> Result<(), String> {
    if ["/proc", "/sys", "/dev"].iter().any(|&root| path.starts_with(root)) {
        return Err("This is a system-managed location".into());
    }
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::fstatfs(handle.as_raw_fd(), info.as_mut_ptr()) } != 0 {
        return Err("The destination filesystem could not be checked".into());
    }
    let info = unsafe { info.assume_init() };
    if !matches!(info.f_type as u32,
        0xEF53        // ext2/3/4
        | 0x9123683E  // Btrfs
        | 0x58465342  // XFS
        | 0xF2F52010  // F2FS
        | 0x794C7630  // overlayfs
        | 0x01021994  // tmpfs
        | 0x2011BAB0  // exFAT
        | 0x4D44      // FAT
    ) {
        return Err("Writes outside Home are unavailable on this filesystem".into());
    }
    Ok(())
}

/// Bind an ordinary file before reading; inspecting it with O_PATH avoids
/// opening devices or FIFOs, including when the pathname changes.
pub(crate) fn regular_file(path: &Path) -> Result<File, String> {
    let relative = path.strip_prefix(ROOT).map_err(|_| "Use an absolute file path")?;
    if relative.as_os_str().is_empty() || relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Invalid file path".into());
    }
    let root = open_home(Path::new(ROOT))?;
    let handle = open_beneath(&root, relative, libc::O_PATH, 0)?;
    if !handle.metadata().map_err(|_| "File is unavailable")?.is_file() {
        return Err("Choose a regular file".into());
    }
    if fs::read_link(descriptor_path(&handle)).ok().as_deref() != Some(path) {
        return Err("The file path changed".into());
    }
    File::open(descriptor_path(&handle)).map_err(|_| "The file could not be read".into())
}
