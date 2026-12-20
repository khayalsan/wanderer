//! Read-only classic ZIP metadata. No member payload is opened or extracted.
use std::{collections::HashSet, fs::File, io::{Read, Seek, SeekFrom}, path::{Component, Path}};
use serde::Serialize;

const MAX_DIRECTORY: u64 = 4 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const MAX_MEMBER: u64 = 128 * 1024 * 1024;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipMember { pub name: String, pub directory: bool, pub size: u64, pub compressed_size: u64, pub method: u16 }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipListing { pub name: String, pub members: Vec<ZipMember>, pub revision: Option<String> }
pub(crate) struct MemberRecord { pub name: String, pub directory: bool, pub size: u64, pub compressed: u64, pub method: u16, pub flags: u16, pub crc: u32, pub local: u64 }
pub(crate) struct ParsedZip { pub listing: ZipListing, pub records: Vec<MemberRecord>, pub directory_start: u64 }

fn u16_at(bytes: &[u8], at: usize) -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) }
fn u32_at(bytes: &[u8], at: usize) -> u32 { u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) }

pub(crate) fn safe_member(raw: &[u8], directory: bool) -> Result<String, String> {
    if raw.len() > 1024 || raw.is_empty() { return Err("Archive member name is too long or empty".into()); }
    let text = std::str::from_utf8(raw).map_err(|_| "Archive member names must be UTF-8")?;
    if text.starts_with('/') || text.contains('\\') || text.chars().any(char::is_control) { return Err("Archive contains an unsafe path".into()); }
    let path = if directory { text.strip_suffix('/').ok_or("Invalid archive directory")? } else { text };
    if path.is_empty() { return Err("Archive contains an unsafe path".into()); }
    for part in path.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if part.is_empty() || part == "." || part == ".." || part.ends_with(' ') || part.ends_with('.') || part.contains(':')
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9")
        { return Err("Archive contains an unsafe path".into()); }
    }
    Ok(path.to_string())
}

fn parse(file: &mut File, name: String) -> Result<ParsedZip, String> {
    let length = file.metadata().map_err(|_| "Archive is unavailable")?.len();
    parse_reader(file, name, length)
}

pub(crate) fn parse_reader(file: &mut (impl Read + Seek), name: String, length: u64) -> Result<ParsedZip, String> {
    if length < 22 { return Err("This is not a ZIP archive".into()); }
    let tail_len = length.min(22 + 65_535) as usize;
    let tail_start = length - tail_len as u64;
    file.seek(SeekFrom::Start(tail_start)).map_err(|_| "Archive could not be read")?;
    let mut tail = vec![0u8; tail_len];
    file.read_exact(&mut tail).map_err(|_| "Archive could not be read")?;
    let eocd = (0..=tail_len - 22).rev().find(|&at| u32_at(&tail, at) == 0x0605_4b50 && at + 22 + u16_at(&tail, at + 20) as usize == tail_len)
        .ok_or("ZIP directory is missing or malformed")?;
    if u16_at(&tail, eocd + 4) != 0 || u16_at(&tail, eocd + 6) != 0 || u16_at(&tail, eocd + 8) != u16_at(&tail, eocd + 10) {
        return Err("Multi-disk ZIP archives are unavailable".into());
    }
    let count = u16_at(&tail, eocd + 10) as usize;
    let size = u32_at(&tail, eocd + 12) as u64;
    let start = u32_at(&tail, eocd + 16) as u64;
    if count == 0xffff || size == 0xffff_ffff || start == 0xffff_ffff { return Err("ZIP64 archives are unavailable in this browser".into()); }
    if count > MAX_ENTRIES || size > MAX_DIRECTORY || start.checked_add(size).is_none_or(|end| end > tail_start + eocd as u64) {
        return Err("ZIP directory exceeds the browsing limit or is malformed".into());
    }
    file.seek(SeekFrom::Start(start)).map_err(|_| "ZIP directory could not be read")?;
    let mut bytes = vec![0u8; size as usize];
    file.read_exact(&mut bytes).map_err(|_| "ZIP directory could not be read")?;
    let mut cursor = 0usize;
    let mut total = 0u64;
    let mut seen = HashSet::new();
    let mut members = Vec::with_capacity(count);
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        if cursor.checked_add(46).is_none_or(|end| end > bytes.len()) || u32_at(&bytes, cursor) != 0x0201_4b50 {
            return Err("ZIP directory is malformed".into());
        }
        let flags = u16_at(&bytes, cursor + 8);
        if flags & (1 | (1 << 6) | (1 << 13)) != 0 { return Err("Encrypted ZIP entries are unavailable".into()); }
        let method = u16_at(&bytes, cursor + 10);
        let compressed = u32_at(&bytes, cursor + 20) as u64;
        let uncompressed = u32_at(&bytes, cursor + 24) as u64;
        let name_len = u16_at(&bytes, cursor + 28) as usize;
        let extra_len = u16_at(&bytes, cursor + 30) as usize;
        let comment_len = u16_at(&bytes, cursor + 32) as usize;
        let local = u32_at(&bytes, cursor + 42) as u64;
        let crc = u32_at(&bytes, cursor + 16);
        if u16_at(&bytes, cursor + 34) != 0 || compressed == 0xffff_ffff || uncompressed == 0xffff_ffff || local == 0xffff_ffff {
            return Err("Multi-disk and ZIP64 entries are unavailable".into());
        }
        let end = cursor.checked_add(46).and_then(|v| v.checked_add(name_len)).and_then(|v| v.checked_add(extra_len)).and_then(|v| v.checked_add(comment_len))
            .filter(|end| *end <= bytes.len()).ok_or("ZIP directory is malformed")?;
        if local >= start || uncompressed > MAX_MEMBER || (compressed == 0 && uncompressed > 0) || (compressed > 0 && uncompressed > compressed.saturating_mul(10_000)) {
            return Err("ZIP member exceeds the browsing limit or is malformed".into());
        }
        total = total.checked_add(uncompressed).filter(|value| *value <= MAX_TOTAL).ok_or("ZIP contents exceed the browsing limit")?;
        let raw = &bytes[cursor + 46..cursor + 46 + name_len];
        if flags & 0x0800 == 0 && raw.iter().any(|byte| !(0x20..=0x7e).contains(byte)) {
            return Err("ZIP names without the UTF-8 flag must use printable ASCII".into());
        }
        let directory = raw.ends_with(b"/");
        let member_name = safe_member(raw, directory)?;
        // Reject Unix symlink entries. Never turn archive names into filesystem paths here.
        let unix_mode = u32_at(&bytes, cursor + 38) >> 16;
        let file_type = unix_mode & 0o170000;
        if (file_type != 0 && file_type != (if directory { 0o040000 } else { 0o100000 })) || u32_at(&bytes, cursor + 38) & 0x400 != 0 {
            return Err("ZIP links and special files are unavailable".into());
        }
        if !seen.insert(member_name.to_lowercase()) { return Err("Archive contains colliding names".into()); }
        records.push(MemberRecord { name: member_name.clone(), directory, size: uncompressed, compressed, method, flags, crc, local });
        members.push(ZipMember { name: member_name, directory, size: uncompressed, compressed_size: compressed, method });
        cursor = end;
    }
    if cursor != bytes.len() { return Err("ZIP directory contains trailing records".into()); }
    let files: HashSet<_> = records.iter().filter(|item| !item.directory).map(|item| item.name.to_lowercase()).collect();
    for record in &records {
        let mut prefix = String::new();
        for part in record.name.split('/').take(record.name.matches('/').count()) {
            if !prefix.is_empty() { prefix.push('/'); }
            prefix.push_str(part);
            if files.contains(&prefix.to_lowercase()) { return Err("Archive contains a file-directory conflict".into()); }
        }
    }
    Ok(ParsedZip { listing: ZipListing { name, members, revision: None }, records, directory_start: start })
}

#[cfg(target_os = "linux")]
fn open_home_file(home: &Path, requested: &Path, _deny_write: bool) -> Result<(File, Vec<File>), String> {
    if home == Path::new("/") {
        return crate::workspace_paths_linux::regular_file(requested).map(|file| (file, Vec::new()));
    }
    use std::{ffi::CString, os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt}};
    let relative = requested.strip_prefix(home).map_err(|_| "Archive must be in Home")?;
    let parts: Vec<_> = relative.components().collect();
    if parts.is_empty() { return Err("Choose a ZIP file".into()); }
    let root = CString::new(home.as_os_str().as_bytes()).map_err(|_| "Home is unavailable")?;
    let fd = unsafe { libc::open(root.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 { return Err("Home is unavailable".into()); }
    let mut directory = unsafe { File::from_raw_fd(fd) };
    for (index, part) in parts.iter().enumerate() {
        let Component::Normal(component) = part else { return Err("Invalid archive path".into()) };
        let component = CString::new(component.as_bytes()).map_err(|_| "Invalid archive path")?;
        let last = index + 1 == parts.len();
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | if last { libc::O_NONBLOCK } else { libc::O_DIRECTORY };
        let fd = unsafe { libc::openat(directory.as_raw_fd(), component.as_ptr(), flags) };
        if fd < 0 { return Err("Archive path is unavailable or contains a link".into()); }
        let next = unsafe { File::from_raw_fd(fd) };
        if last {
            if !next.metadata().map_err(|_| "Archive is unavailable")?.is_file() { return Err("Choose a regular ZIP file".into()); }
            return Ok((next, Vec::new()));
        }
        directory = next;
    }
    Err("Choose a ZIP file".into())
}

#[cfg(target_os = "windows")]
pub(crate) fn windows_handle_matches(file: &File, path: &Path) -> Result<bool, String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let guid_path = crate::workspace_paths_windows::is_volume_path(path);
    // VOLUME_NAME_GUID keeps a checked volume name independent of any drive
    // letter assignment. canonicalize() can return a DOS path, so it is
    // used only for the existing DOS read path.
    let mut buffer = [0u16; 32768];
    let length = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, if guid_path { 1 } else { 0 })
    } as usize;
    if length == 0 || length >= buffer.len() { return Err("Path identity could not be checked".into()); }
    let observed = String::from_utf16(&buffer[..length]).map_err(|_| "Path identity could not be represented")?;
    let expected = if guid_path { path.to_path_buf() }
        else { std::fs::canonicalize(path).map_err(|_| "The path changed during access")? };
    let expected = expected.to_str().ok_or("Path identity could not be represented")?;
    if !guid_path { return Ok(observed.eq_ignore_ascii_case(expected)); }
    // Fold only the GUID spelling. On a case-sensitive Windows folder,
    // distinct sibling files may have names that differ only by case.
    let (observed_volume, observed_tail) = observed.split_once("}\\").ok_or("Path identity could not be checked")?;
    let (expected_volume, expected_tail) = expected.split_once("}\\").ok_or("Path identity could not be checked")?;
    Ok(observed_volume.eq_ignore_ascii_case(expected_volume) && observed_tail == expected_tail)
}

#[cfg(target_os = "windows")]
fn open_home_file(home: &Path, requested: &Path, deny_write: bool) -> Result<(File, Vec<File>), String> {
    use std::{fs::OpenOptions, os::windows::fs::{MetadataExt, OpenOptionsExt}};
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE};
    let relative = requested.strip_prefix(home).map_err(|_| "Archive must be on the checked volume")?;
    let parts: Vec<_> = relative.components().collect();
    if parts.is_empty() { return Err("Choose a ZIP file".into()); }
    let mut current = home.to_path_buf();
    let mut held = Vec::new();
    for (index, part) in std::iter::once(None).chain(parts.iter().map(Some)).enumerate() {
        if let Some(part) = part {
            let Component::Normal(component) = part else { return Err("Invalid archive path".into()) };
            current.push(component);
        }
        let directory = index < parts.len();
        let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | if directory { FILE_TRAVERSE } else { FILE_READ_DATA })
            .share_mode(if !directory && deny_write { FILE_SHARE_READ } else { FILE_SHARE_READ | FILE_SHARE_WRITE })
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 })
            .open(&current).map_err(|_| "Archive path is unavailable or access is denied")?;
        let attrs = file.metadata().map_err(|_| "Archive path is unavailable")?.file_attributes();
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 || (attrs & FILE_ATTRIBUTE_DIRECTORY != 0) != directory { return Err("Archive path contains a link or is not a regular file".into()); }
        if !windows_handle_matches(&file, &current)? { return Err("Archive changed during access".into()); }
        if directory { held.push(file); } else { return Ok((file, held)); }
    }
    Err("Choose a ZIP file".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn open_home_file(_home: &Path, _requested: &Path, _deny_write: bool) -> Result<(File, Vec<File>), String> {
    Err("ZIP browsing is unavailable on this platform".into())
}

pub fn browse(home: &Path, requested: &Path) -> Result<ZipListing, String> {
    #[cfg(all(target_os = "windows", feature = "dev-zip-writes"))]
    {
        // The same scoped open used by Extract As denies new writers and
        // deleters while the bounded revision is computed. Larger archives
        // remain browsable, but cannot offer Extract As from this listing.
        if !requested.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
            return Err("Choose a ZIP archive".into());
        }
        let (mut archive, _held) = open_home_file(home, requested, true)?;
        let before = archive_revision(&mut archive)?;
        let name = requested.file_name().ok_or("Choose a ZIP archive")?.to_string_lossy().into_owned();
        let mut parsed = parse(&mut archive, name)?;
        let after = archive_revision(&mut archive)?;
        if before != after { return Err("Archive changed while browsing. Reopen the ZIP".into()); }
        parsed.listing.revision = after;
        return Ok(parsed.listing);
    }
    #[cfg(all(target_os = "linux", feature = "dev-zip-writes"))]
    { crate::zip_extract_all_linux::browse(home, requested) }
    #[cfg(not(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows"))))]
    { opened(home, requested).map(|(_, _, parsed)| parsed.listing) }
}

#[cfg(all(target_os = "windows", feature = "dev-zip-writes"))]
pub(crate) fn archive_revision(file: &mut File) -> Result<Option<String>, String> {
    use std::{fmt::Write as _, mem::MaybeUninit, os::windows::io::AsRawHandle};
    use sha2::{Digest, Sha256};
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};

    // A full content digest, including every local member, binds what was
    // listed without trusting timestamps or a frontend-provided path token.
    // Never scan an unbounded archive merely because its directory is small.
    const MAX_REVISION_BYTES: u64 = 64 * 1024 * 1024;
    let length = file.metadata().map_err(|_| "Archive changed during access")?.len();
    if length > MAX_REVISION_BYTES { return Ok(None); }
    let mut identity = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), identity.as_mut_ptr()) } == 0 {
        return Err("Archive identity could not be checked".into());
    }
    let identity = unsafe { identity.assume_init() };
    file.seek(SeekFrom::Start(0)).map_err(|_| "Archive could not be read")?;
    let mut hash = Sha256::new();
    let mut remaining = length;
    let mut chunk = [0u8; 32 * 1024];
    while remaining > 0 {
        let count = remaining.min(chunk.len() as u64) as usize;
        file.read_exact(&mut chunk[..count]).map_err(|_| "Archive changed during access")?;
        hash.update(&chunk[..count]);
        remaining -= count as u64;
    }
    if file.metadata().map_err(|_| "Archive changed during access")?.len() != length {
        return Err("Archive changed during access".into());
    }
    let mut revision = format!("{:08x}{:08x}{:08x}{:016x}", identity.dwVolumeSerialNumber,
        identity.nFileIndexHigh, identity.nFileIndexLow, length);
    let digest = hash.finalize();
    for byte in digest.iter() { let _ = write!(revision, "{byte:02x}"); }
    Ok(Some(revision))
}

#[cfg(all(target_os = "windows", feature = "dev-zip-writes"))]
pub(crate) fn require_revision(file: &mut File, shown: &str) -> Result<(), String> {
    const STALE: &str = "Archive changed. Close and reopen this ZIP to review its contents before extracting";
    if shown.len() != 104 || archive_revision(file)?.as_deref() != Some(shown) { return Err(STALE.into()); }
    Ok(())
}

pub(crate) fn opened(home: &Path, requested: &Path) -> Result<(File, Vec<File>, ParsedZip), String> {
    open_parsed(home, requested, false)
}

/// Refuse extraction if the held archive's protection cannot be preserved.
#[cfg(all(target_os = "windows", feature = "dev-zip-writes"))]
pub(crate) fn require_extractable_archive(archive: &File) -> Result<(), String> {
    crate::windows_streams::check_plain_file_transfer(archive, "extract")
        .map_err(|_| "Wanderer cannot verify or preserve this ZIP's Windows file protections.".into())
}

#[cfg(target_os = "windows")]
pub(crate) fn opened_locked(home: &Path, requested: &Path) -> Result<(File, Vec<File>, ParsedZip), String> {
    open_parsed(home, requested, true)
}

fn open_parsed(home: &Path, requested: &Path, deny_write: bool) -> Result<(File, Vec<File>, ParsedZip), String> {
    if !requested.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) { return Err("Choose a ZIP archive".into()); }
    let (mut file, held) = open_home_file(home, requested, deny_write)?;
    let name = requested.file_name().ok_or("Choose a ZIP archive")?.to_string_lossy().into_owned();
    let parsed = parse(&mut file, name)?;
    Ok((file, held, parsed))
}
