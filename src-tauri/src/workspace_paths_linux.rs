//! Linux browsing uses directory handles. Write and content-read commands
//! retain their own capability checks; a listing does not grant access.
use crate::{editor_save_as::{open_beneath, open_home}, filesystem::{Entry, Folder},
    path_navigation::{Ancestor, FolderTarget}};
use std::{fs::{self, File}, os::fd::AsRawFd, path::{Component, Path, PathBuf},
    time::UNIX_EPOCH};

pub(crate) const ROOT: &str = "/";

fn directory(requested: &Path) -> Result<File, String> {
    let relative = requested.strip_prefix(ROOT).map_err(|_| "Use an absolute folder path")?;
    let root = open_home(Path::new(ROOT))?;
    let relative = if relative.as_os_str().is_empty() { Path::new(".") } else { relative };
    open_beneath(&root, relative, libc::O_RDONLY | libc::O_DIRECTORY, 0)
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

fn checked_path(folder: &File, requested: &Path) -> Result<PathBuf, String> {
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
