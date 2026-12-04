//! Linux-only, explicit single-member Extract As. No archive path is used as an
//! output path: one checked member becomes one new file in Home.
use std::{ffi::CString, fs::File, io::{Read, Seek, SeekFrom, Write}, os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt}, path::{Path, PathBuf}};
use flate2::bufread::DeflateDecoder;
use crate::zip_browser::{self, MemberRecord, ParsedZip};

const MAX_OUTPUT: u64 = 16 * 1024 * 1024;
const MAX_COMPRESSED: u64 = 20 * 1024 * 1024;

fn u16_at(bytes: &[u8], at: usize) -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) }
fn u32_at(bytes: &[u8], at: usize) -> u32 { u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) }

fn validate_headers(archive: &mut File, parsed: &ParsedZip) -> Result<Vec<u64>, String> {
    let mut ranges = Vec::with_capacity(parsed.records.len());
    let mut data_starts = Vec::with_capacity(parsed.records.len());
    for record in &parsed.records {
        if record.flags & !(8 | 0x0800) != 0 || !matches!(record.method, 0 | 8)
            || (record.flags & 0x0800 == 0 && record.name.bytes().any(|byte| !(0x20..=0x7e).contains(&byte))) {
            return Err("Extraction requires stored or deflated entries with flagged UTF-8 or printable ASCII names".into());
        }
        if record.directory && (record.size != 0 || record.compressed != 0 || record.method != 0) { return Err("Invalid ZIP directory entry".into()); }
        if record.method == 0 && record.size != record.compressed { return Err("Stored ZIP length is inconsistent".into()); }
        if record.local.checked_add(30).is_none_or(|end| end > parsed.directory_start) { return Err("Local ZIP header is outside the archive data".into()); }
        archive.seek(SeekFrom::Start(record.local)).map_err(|_| "ZIP header could not be read")?;
        let mut header = [0u8; 30];
        archive.read_exact(&mut header).map_err(|_| "ZIP header is truncated")?;
        if u32_at(&header, 0) != 0x0403_4b50 || u16_at(&header, 6) != record.flags || u16_at(&header, 8) != record.method {
            return Err("Local ZIP header differs from the directory".into());
        }
        if record.flags & 8 == 0 && (u32_at(&header, 14) != record.crc || u32_at(&header, 18) as u64 != record.compressed || u32_at(&header, 22) as u64 != record.size) {
            return Err("Local ZIP size or checksum differs from the directory".into());
        }
        let name_len = u16_at(&header, 26) as usize;
        let extra_len = u16_at(&header, 28) as u64;
        let expected_name = format!("{}{}", record.name, if record.directory { "/" } else { "" });
        if name_len != expected_name.len() { return Err("Local ZIP name differs from the directory".into()); }
        let mut name = vec![0u8; name_len];
        archive.read_exact(&mut name).map_err(|_| "Local ZIP name is truncated")?;
        if name != expected_name.as_bytes() { return Err("Local ZIP name differs from the directory".into()); }
        let data = record.local.checked_add(30 + name_len as u64).and_then(|v| v.checked_add(extra_len)).ok_or("ZIP offset overflow")?;
        let end = data.checked_add(record.compressed).ok_or("ZIP offset overflow")?;
        if end > parsed.directory_start { return Err("ZIP member overlaps the directory".into()); }
        let mut range_end = end;
        if record.flags & 8 != 0 {
            archive.seek(SeekFrom::Start(end)).map_err(|_| "ZIP descriptor could not be read")?;
            let mut first = [0u8; 4];
            archive.read_exact(&mut first).map_err(|_| "ZIP descriptor is truncated")?;
            let signature = u32::from_le_bytes(first);
            let mut rest = [0u8; 12];
            if signature == 0x0807_4b50 {
                archive.read_exact(&mut rest).map_err(|_| "ZIP descriptor is truncated")?;
                range_end = end + 16;
                if u32_at(&rest, 0) != record.crc || u32_at(&rest, 4) as u64 != record.compressed || u32_at(&rest, 8) as u64 != record.size { return Err("ZIP descriptor differs from the directory".into()); }
            } else {
                archive.read_exact(&mut rest[..8]).map_err(|_| "ZIP descriptor is truncated")?;
                range_end = end + 12;
                if signature != record.crc || u32_at(&rest, 0) as u64 != record.compressed || u32_at(&rest, 4) as u64 != record.size { return Err("ZIP descriptor differs from the directory".into()); }
            }
            if range_end > parsed.directory_start { return Err("ZIP descriptor overlaps the directory".into()); }
        }
        ranges.push((record.local, range_end));
        data_starts.push(data);
    }
    ranges.sort_unstable();
    if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) { return Err("ZIP members overlap".into()); }
    Ok(data_starts)
}

fn write_checked(archive: &mut File, stage: &mut File, record: &MemberRecord, data: u64) -> Result<(), String> {
    if record.size > MAX_OUTPUT || record.compressed > MAX_COMPRESSED { return Err("Member exceeds the 16 MB extraction limit".into()); }
    archive.seek(SeekFrom::Start(data)).map_err(|_| "ZIP member could not be read")?;
    let mut compressed = vec![0u8; record.compressed as usize];
    archive.read_exact(&mut compressed).map_err(|_| "ZIP member is truncated")?;
    let mut crc = crc32fast::Hasher::new();
    let mut written = 0u64;
    let mut buffer = [0u8; 32768];
    if record.method == 0 {
        for piece in compressed.chunks(buffer.len()) {
            written += piece.len() as u64;
            crc.update(piece);
            stage.write_all(piece).map_err(|_| "Extracted file staging failed")?;
        }
    } else {
        let mut decoder = DeflateDecoder::new(compressed.as_slice());
        loop {
            let count = decoder.read(&mut buffer).map_err(|_| "Deflate stream is malformed")?;
            if count == 0 { break; }
            written = written.checked_add(count as u64).filter(|value| *value <= MAX_OUTPUT).ok_or("Member exceeds the 16 MB extraction limit")?;
            crc.update(&buffer[..count]);
            stage.write_all(&buffer[..count]).map_err(|_| "Extracted file staging failed")?;
        }
        if !decoder.get_ref().is_empty() { return Err("Deflate stream has trailing bytes".into()); }
    }
    if written != record.size || crc.finalize() != record.crc { return Err("Extracted length or checksum does not match the ZIP directory".into()); }
    stage.sync_all().map_err(|_| "Extracted file staging failed")
}

pub fn extract_as(home: &Path, archive_path: &Path, member_name: &str, output_name: &str) -> Result<PathBuf, String> {
    if output_name.contains('/') || output_name.len() > 200 || zip_browser::safe_member(output_name.as_bytes(), false)? != output_name {
        return Err("Choose one safe output file name".into());
    }
    let (mut archive, _held, parsed) = zip_browser::opened(home, archive_path)?;
    let starts = validate_headers(&mut archive, &parsed)?;
    let matching: Vec<_> = parsed.records.iter().enumerate().filter(|(_, record)| record.name == member_name && !record.directory).collect();
    if matching.len() != 1 { return Err("Choose one regular ZIP member".into()); }
    let (index, record) = matching[0];
    if archive_path.file_name().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(output_name)) { return Err("Choose a name different from the archive".into()); }
    let root = CString::new(home.as_os_str().as_bytes()).map_err(|_| "Home is unavailable")?;
    let fd = unsafe { libc::open(root.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 { return Err("Home is unavailable".into()); }
    let directory = unsafe { File::from_raw_fd(fd) };
    let dot = CString::new(".").unwrap();
    let fd = unsafe { libc::openat(directory.as_raw_fd(), dot.as_ptr(), libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC, 0o600) };
    if fd < 0 { return Err("This folder does not support private extraction staging".into()); }
    let mut stage = unsafe { File::from_raw_fd(fd) };
    write_checked(&mut archive, &mut stage, record, starts[index])?;
    let name = CString::new(output_name).map_err(|_| "Invalid output name")?;
    let empty = CString::new("").unwrap();
    let mut linked = unsafe { libc::linkat(stage.as_raw_fd(), empty.as_ptr(), directory.as_raw_fd(), name.as_ptr(), libc::AT_EMPTY_PATH) };
    if linked < 0 && matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENOENT | libc::EPERM)) {
        let procfd = CString::new(format!("/proc/self/fd/{}", stage.as_raw_fd())).unwrap();
        linked = unsafe { libc::linkat(libc::AT_FDCWD, procfd.as_ptr(), directory.as_raw_fd(), name.as_ptr(), libc::AT_SYMLINK_FOLLOW) };
    }
    if linked < 0 {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EEXIST) => Err("A file with that name already exists".into()),
            _ => Err("This folder cannot safely publish the extracted file".into()),
        };
    }
    let published = home.join(output_name);
    directory.sync_all().map_err(|_| format!("Extracted file was created at {}, but directory sync failed", published.display()))?;
    Ok(published)
}
