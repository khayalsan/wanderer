//! Read-only, bounded ZIP directory metadata. Member payloads are never opened.
use serde::Serialize;
use std::{
    collections::HashSet,
    io::{Read, Seek, SeekFrom},
};

const MAX_DIRECTORY: u64 = 4 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const MAX_MEMBER: u64 = 128 * 1024 * 1024;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipMember {
    pub name: String,
    pub directory: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub method: u16,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipListing {
    pub name: String,
    pub members: Vec<ZipMember>,
    pub revision: Option<String>,
}
pub(crate) struct MemberRecord {
    pub name: String,
    pub directory: bool,
    pub size: u64,
    pub compressed: u64,
    pub method: u16,
    pub flags: u16,
    pub crc: u32,
    pub local: u64,
}
pub(crate) struct ParsedZip {
    pub listing: ZipListing,
    pub records: Vec<MemberRecord>,
    pub directory_start: u64,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

pub(crate) fn safe_member(raw: &[u8], directory: bool) -> Result<String, String> {
    if raw.len() > 1024 || raw.is_empty() {
        return Err("Archive member name is too long or empty".into());
    }
    let text = std::str::from_utf8(raw).map_err(|_| "Archive member names must be UTF-8")?;
    if text.starts_with('/') || text.contains('\\') || text.chars().any(char::is_control) {
        return Err("Archive contains an unsafe path".into());
    }
    let path = if directory {
        text.strip_suffix('/').ok_or("Invalid archive directory")?
    } else {
        text
    };
    if path.is_empty() {
        return Err("Archive contains an unsafe path".into());
    }
    for part in path.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with(' ')
            || part.ends_with('.')
            || part.contains(':')
            || matches!(
                stem.as_str(),
                "CON"
                    | "PRN"
                    | "AUX"
                    | "NUL"
                    | "COM1"
                    | "COM2"
                    | "COM3"
                    | "COM4"
                    | "COM5"
                    | "COM6"
                    | "COM7"
                    | "COM8"
                    | "COM9"
                    | "LPT1"
                    | "LPT2"
                    | "LPT3"
                    | "LPT4"
                    | "LPT5"
                    | "LPT6"
                    | "LPT7"
                    | "LPT8"
                    | "LPT9"
            )
        {
            return Err("Archive contains an unsafe path".into());
        }
    }
    Ok(path.to_string())
}

pub(crate) fn parse_reader(
    file: &mut (impl Read + Seek),
    name: String,
    length: u64,
) -> Result<ParsedZip, String> {
    if length < 22 {
        return Err("This is not a ZIP archive".into());
    }
    let tail_len = length.min(22 + 65_535) as usize;
    let tail_start = length - tail_len as u64;
    file.seek(SeekFrom::Start(tail_start))
        .map_err(|_| "Archive could not be read")?;
    let mut tail = vec![0u8; tail_len];
    file.read_exact(&mut tail)
        .map_err(|_| "Archive could not be read")?;
    let eocd = (0..=tail_len - 22)
        .rev()
        .find(|&at| {
            u32_at(&tail, at) == 0x0605_4b50
                && at + 22 + u16_at(&tail, at + 20) as usize == tail_len
        })
        .ok_or("ZIP directory is missing or malformed")?;
    if u16_at(&tail, eocd + 4) != 0
        || u16_at(&tail, eocd + 6) != 0
        || u16_at(&tail, eocd + 8) != u16_at(&tail, eocd + 10)
    {
        return Err("Multi-disk ZIP archives are unavailable".into());
    }
    let count = u16_at(&tail, eocd + 10) as usize;
    let size = u32_at(&tail, eocd + 12) as u64;
    let start = u32_at(&tail, eocd + 16) as u64;
    if count == 0xffff || size == 0xffff_ffff || start == 0xffff_ffff {
        return Err("ZIP64 archives are unavailable in this browser".into());
    }
    if count > MAX_ENTRIES
        || size > MAX_DIRECTORY
        || start
            .checked_add(size)
            .is_none_or(|end| end > tail_start + eocd as u64)
    {
        return Err("ZIP directory exceeds the browsing limit or is malformed".into());
    }
    file.seek(SeekFrom::Start(start))
        .map_err(|_| "ZIP directory could not be read")?;
    let mut bytes = vec![0u8; size as usize];
    file.read_exact(&mut bytes)
        .map_err(|_| "ZIP directory could not be read")?;
    let mut cursor = 0usize;
    let mut total = 0u64;
    let mut seen = HashSet::new();
    let mut members = Vec::with_capacity(count);
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        if cursor.checked_add(46).is_none_or(|end| end > bytes.len())
            || u32_at(&bytes, cursor) != 0x0201_4b50
        {
            return Err("ZIP directory is malformed".into());
        }
        let flags = u16_at(&bytes, cursor + 8);
        if flags & (1 | (1 << 6) | (1 << 13)) != 0 {
            return Err("Encrypted ZIP entries are unavailable".into());
        }
        let method = u16_at(&bytes, cursor + 10);
        let compressed = u32_at(&bytes, cursor + 20) as u64;
        let uncompressed = u32_at(&bytes, cursor + 24) as u64;
        let name_len = u16_at(&bytes, cursor + 28) as usize;
        let extra_len = u16_at(&bytes, cursor + 30) as usize;
        let comment_len = u16_at(&bytes, cursor + 32) as usize;
        let local = u32_at(&bytes, cursor + 42) as u64;
        let crc = u32_at(&bytes, cursor + 16);
        if u16_at(&bytes, cursor + 34) != 0
            || compressed == 0xffff_ffff
            || uncompressed == 0xffff_ffff
            || local == 0xffff_ffff
        {
            return Err("Multi-disk and ZIP64 entries are unavailable".into());
        }
        let end = cursor
            .checked_add(46)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .and_then(|v| v.checked_add(comment_len))
            .filter(|end| *end <= bytes.len())
            .ok_or("ZIP directory is malformed")?;
        if local >= start
            || uncompressed > MAX_MEMBER
            || (compressed == 0 && uncompressed > 0)
            || (compressed > 0 && uncompressed > compressed.saturating_mul(10_000))
        {
            return Err("ZIP member exceeds the browsing limit or is malformed".into());
        }
        total = total
            .checked_add(uncompressed)
            .filter(|value| *value <= MAX_TOTAL)
            .ok_or("ZIP contents exceed the browsing limit")?;
        let raw = &bytes[cursor + 46..cursor + 46 + name_len];
        if flags & 0x0800 == 0 && raw.iter().any(|byte| !(0x20..=0x7e).contains(byte)) {
            return Err("ZIP names without the UTF-8 flag must use printable ASCII".into());
        }
        let directory = raw.ends_with(b"/");
        let member_name = safe_member(raw, directory)?;
        // Reject Unix symlink entries. Never turn archive names into filesystem paths here.
        let unix_mode = u32_at(&bytes, cursor + 38) >> 16;
        let file_type = unix_mode & 0o170000;
        if (file_type != 0 && file_type != (if directory { 0o040000 } else { 0o100000 }))
            || u32_at(&bytes, cursor + 38) & 0x400 != 0
        {
            return Err("ZIP links and special files are unavailable".into());
        }
        if !seen.insert(member_name.to_lowercase()) {
            return Err("Archive contains colliding names".into());
        }
        records.push(MemberRecord {
            name: member_name.clone(),
            directory,
            size: uncompressed,
            compressed,
            method,
            flags,
            crc,
            local,
        });
        members.push(ZipMember {
            name: member_name,
            directory,
            size: uncompressed,
            compressed_size: compressed,
            method,
        });
        cursor = end;
    }
    if cursor != bytes.len() {
        return Err("ZIP directory contains trailing records".into());
    }
    let files: HashSet<_> = records
        .iter()
        .filter(|item| !item.directory)
        .map(|item| item.name.to_lowercase())
        .collect();
    for record in &records {
        let mut prefix = String::new();
        for part in record
            .name
            .split('/')
            .take(record.name.matches('/').count())
        {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if files.contains(&prefix.to_lowercase()) {
                return Err("Archive contains a file-directory conflict".into());
            }
        }
    }
    Ok(ParsedZip {
        listing: ZipListing {
            name,
            members,
            revision: None,
        },
        records,
        directory_start: start,
    })
}
