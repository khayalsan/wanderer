//! Bounded, inert image preview for a single checked Windows file.
//! Never resolve a renderer path to a different drive or follow a reparse point.

use crate::{
    editor_save_as_windows::same_bound_volume_path,
    workspace_paths_windows::BoundWrite,
};
use std::{
    fs::{File, OpenOptions},
    io::Read,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, VOLUME_NAME_GUID,
};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u64 = 16_000_000;

fn bounded_dimensions(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && width <= MAX_SIDE && height <= MAX_SIDE
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 33 || &bytes[..8] != b"\x89PNG\r\n\x1a\n"
        || &bytes[8..12] != b"\0\0\0\r" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let dimensions = (u32::from_be_bytes(bytes[16..20].try_into().ok()?),
        u32::from_be_bytes(bytes[20..24].try_into().ok()?));
    // No APNG frames: a per-frame size cap is not a total decode budget.
    let mut offset = 33usize;
    let mut has_pixels = false;
    while offset < bytes.len() {
        let header = bytes.get(offset..offset.checked_add(8)?)?;
        let length = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        let next = offset.checked_add(12)?.checked_add(length)?;
        if next > bytes.len() { return None; }
        match &header[4..8] {
            b"acTL" | b"fcTL" | b"fdAT" | b"IHDR" => return None,
            b"IDAT" => has_pixels = true,
            b"IEND" => return (has_pixels && length == 0 && next == bytes.len()).then_some(dimensions),
            _ => {}
        }
        offset = next;
    }
    None
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[..2] != [0xff, 0xd8] { return None; }
    let mut at = 2;
    while at < bytes.len() {
        if bytes[at] != 0xff { return None; }
        while at < bytes.len() && bytes[at] == 0xff { at += 1; }
        let marker = *bytes.get(at)?;
        at += 1;
        if marker == 0xd9 || marker == 0xda { return None; }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) { continue; }
        let end = at.checked_add(2)?;
        let length = usize::from(u16::from_be_bytes(bytes.get(at..end)?.try_into().ok()?));
        if length < 2 { return None; }
        let next = at.checked_add(length)?;
        if next > bytes.len() { return None; }
        // SOF markers with a height and width; exclude DHT, JPG extensions and DAC.
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            if length < 7 { return None; }
            return Some((u32::from(u16::from_be_bytes(bytes[at + 5..at + 7].try_into().ok()?)),
                         u32::from(u16::from_be_bytes(bytes[at + 3..at + 5].try_into().ok()?))));
        }
        at = next;
    }
    None
}

pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = *chunk.get(1).unwrap_or(&0);
        let c = *chunk.get(2).unwrap_or(&0);
        encoded.push(TABLE[(a >> 2) as usize] as char);
        encoded.push(TABLE[(((a & 3) << 4) | (b >> 4)) as usize] as char);
        encoded.push(if chunk.len() > 1 { TABLE[(((b & 15) << 2) | (c >> 6)) as usize] as char } else { '=' });
        encoded.push(if chunk.len() > 2 { TABLE[(c & 63) as usize] as char } else { '=' });
    }
    encoded
}

pub(crate) struct CheckedImage {
    pub(crate) bytes: Vec<u8>,
    pub(crate) mime: &'static str,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

fn read_checked(file: &mut File, path: &Path) -> Result<Vec<u8>, String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err("Image identity is unavailable".into());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
        || info.nNumberOfLinks != 1 {
        return Err("Choose a regular, unlinked image".into());
    }
    let mut name = [0u16; 32_768];
    let len = unsafe { GetFinalPathNameByHandleW(
        file.as_raw_handle(), name.as_mut_ptr(), name.len() as u32, VOLUME_NAME_GUID,
    ) } as usize;
    if len == 0 || len >= name.len() || !same_bound_volume_path(&name[..len], path) {
        return Err("The image moved while opening it".into());
    }
    let size = file.metadata().map_err(|_| "Image size is unavailable")?.len();
    if size > MAX_BYTES { return Err("This image is too large to preview".into()); }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)
        .map_err(|_| "This image could not be read")?;
    if bytes.len() as u64 > MAX_BYTES { return Err("This image is too large to preview".into()); }
    Ok(bytes)
}

fn read_local(path: &Path, tag: Option<&crate::tag_identity_windows::TagIdentity>) -> Result<Vec<u8>, String> {
    let parent = path.parent().ok_or("Choose an image")?;
    let bound = BoundWrite::new(&[parent], None)?;
    let checked = bound.child(0, path)?;
    let mut file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
        // No write/delete sharing: the bytes cannot change during the read.
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&checked).map_err(|_| "This image is unavailable")?;
    if let Some(tag) = tag {
        if Path::new(&tag.path) != path { return Err("The tagged image path changed".into()); }
        crate::tag_identity_windows::check_image_handle(&file, &checked, bound.root(), tag)?;
    }
    read_checked(&mut file, &checked)
}

/// Return bytes from the checked handle only for a bounded raster, for use by
/// Quick Preview and thumbnail decoding. Handles close before header checks.
pub(crate) fn checked_image(path: &Path, tag: Option<&crate::tag_identity_windows::TagIdentity>) -> Result<Option<CheckedImage>, String> {
    let kind = path.extension().and_then(|part| part.to_str())
        .unwrap_or_default().to_ascii_lowercase();
    type ReadDimensions = fn(&[u8]) -> Option<(u32, u32)>;
    let (mime, dimensions): (&str, ReadDimensions) = match kind.as_str() {
        "png" => ("image/png", png_dimensions),
        "jpg" | "jpeg" => ("image/jpeg", jpeg_dimensions),
        _ => return Ok(None),
    };
    let bytes = read_local(path, tag)?;
    let (width, height) = dimensions(&bytes)
        .filter(|&(width, height)| bounded_dimensions(width, height))
        .ok_or("This image cannot be safely previewed")?;
    Ok(Some(CheckedImage { bytes, mime, width, height }))
}

pub(crate) fn preview(path: &Path) -> Result<Option<String>, String> {
    Ok(checked_image(path, None)?.map(|image| format!(
        "data:{};base64,{}", image.mime, encode_base64(&image.bytes),
    )))
}
