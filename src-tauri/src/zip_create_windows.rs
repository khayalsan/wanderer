//! Explicit Windows Create ZIP, compiled only for development opt-in builds.
//! Source files and every Home ancestor stay open without delete or write
//! sharing through publication. No source path is reopened after validation.
use std::{collections::HashSet, fs::{self, File, OpenOptions}, io::Read, os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}, path::{Component, Path, PathBuf}};
use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, GetFileInformationByHandle, GetFinalPathNameByHandleW};
use crate::{zip_browser::safe_member, zip_publish_windows, zip_writer::{Input, write_zip, MAX_EACH, MAX_FILES, MAX_TOTAL}};

fn held_source(home: &Path, requested: &Path) -> Result<(File, Vec<File>), String> {
    let relative = requested.strip_prefix(home).map_err(|_| "ZIP sources must be inside Home")?;
    let parts: Vec<_> = relative.components().collect();
    if parts.is_empty() { return Err("Choose regular files inside Home".into()); }
    let mut current = home.to_path_buf();
    let mut parents = Vec::with_capacity(parts.len());
    for (index, part) in std::iter::once(None).chain(parts.iter().map(Some)).enumerate() {
        if let Some(part) = part {
            let Component::Normal(component) = part else { return Err("Invalid ZIP source path".into()) };
            let text = component.to_str().ok_or("ZIP source name is unavailable")?;
            if text.len() > 200 || safe_member(text.as_bytes(), false)? != text { return Err("Unsafe ZIP source path".into()); }
            current.push(component);
        }
        let directory = index < parts.len();
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | if directory { FILE_TRAVERSE } else { FILE_READ_DATA })
            .share_mode(if directory { FILE_SHARE_READ | FILE_SHARE_WRITE } else { FILE_SHARE_READ }) // Deny renaming parents and writing sources.
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 })
            .open(&current).map_err(|_| "ZIP source is unavailable, locked, or access is denied")?;
        let attrs = file.metadata().map_err(|_| "ZIP source is unavailable")?.file_attributes();
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 || (attrs & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
            return Err("ZIP sources cannot include links, junctions, or folders".into());
        }
        let mut buffer = [0u16; 32768];
        let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, 0) } as usize;
        if len == 0 || len >= buffer.len() { return Err("ZIP source identity could not be checked".into()); }
        let expected = fs::canonicalize(&current).map_err(|_| "ZIP source changed during access")?;
        if !String::from_utf16_lossy(&buffer[..len]).eq_ignore_ascii_case(&expected.to_string_lossy()) {
            return Err("ZIP source changed during access".into());
        }
        if directory { parents.push(file); } else {
            let mut identity = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut identity) } == 0 || identity.nNumberOfLinks != 1 {
                return Err("Hard-linked or unverifiable ZIP sources are unavailable".into());
            }
            return Ok((file, parents));
        }
    }
    Err("Choose regular files inside Home".into())
}

pub fn create(home: &Path, paths: &[String], archive_name: &str) -> Result<PathBuf, String> {
    if paths.is_empty() || paths.len() > MAX_FILES { return Err("Choose 1 to 32 regular files".into()); }
    if archive_name.len() > 200 || !archive_name.to_ascii_lowercase().ends_with(".zip")
        || archive_name.contains('/') || safe_member(archive_name.as_bytes(), false)? != archive_name {
        return Err("Choose one safe .zip file name".into());
    }
    let mut parent: Option<PathBuf> = None;
    let mut names = HashSet::new();
    let mut total = 0u64;
    let mut inputs = Vec::with_capacity(paths.len());
    let mut held = Vec::with_capacity(paths.len());
    for raw in paths {
        let requested = Path::new(raw);
        let relative = requested.strip_prefix(home).map_err(|_| "ZIP sources must be inside Home")?;
        if relative.components().any(|part| !matches!(part, Component::Normal(_))) { return Err("Invalid ZIP source path".into()); }
        let folder = requested.parent().ok_or("Choose regular files")?;
        if parent.as_deref().is_some_and(|previous| previous != folder) { return Err("Choose files from one folder".into()); }
        parent.get_or_insert_with(|| folder.to_path_buf());
        let name = requested.file_name().and_then(|value| value.to_str()).ok_or("Invalid ZIP source name")?;
        if name.len() > 200 || safe_member(name.as_bytes(), false)? != name || !names.insert(name.to_lowercase()) {
            return Err("ZIP source names collide or are unsafe".into());
        }
        if name.eq_ignore_ascii_case(archive_name) { return Err("An archive cannot include itself".into()); }
        let (mut source, parents) = held_source(home, requested)?;
        let before = source.metadata().map_err(|_| "ZIP source is unavailable")?;
        if !before.is_file() || before.len() > MAX_EACH { return Err("Choose regular files up to 16 MB each".into()); }
        let mut bytes = Vec::with_capacity(before.len() as usize);
        source.by_ref().take(MAX_EACH + 1).read_to_end(&mut bytes).map_err(|_| "ZIP source could not be read")?;
        let after = source.metadata().map_err(|_| "ZIP source is unavailable")?;
        if bytes.len() as u64 != before.len() || after.len() != before.len() || after.last_write_time() != before.last_write_time() {
            return Err("ZIP source changed while reading".into());
        }
        total = total.checked_add(bytes.len() as u64).filter(|sum| *sum <= MAX_TOTAL).ok_or("Selected files exceed 64 MB")?;
        inputs.push(Input { name: name.into(), bytes });
        held.push((source, parents));
    }
    let parent = parent.ok_or("Choose regular files")?;
    let published = zip_publish_windows::publish_new(home, &parent, archive_name, move |stage| write_zip(stage, inputs))?;
    let _ = held;
    Ok(published)
}
