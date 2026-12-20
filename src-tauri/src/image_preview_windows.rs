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

pub(crate) use crate::image_preview::{CheckedImage, encode_base64};
use crate::image_preview::{self, MAX_BYTES};

fn read_checked(file: &mut File, path: &Path, max_bytes: u64, kind: &str) -> Result<Vec<u8>, String> {
    let too_large = || if kind == "PDF" { "PDF previews are limited to 16 MiB.".into() }
        else { "This image is too large to preview".into() };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(format!("{kind} identity is unavailable"));
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
        || info.nNumberOfLinks != 1 {
        return Err(format!("Choose a regular, unlinked {kind}"));
    }
    let mut name = [0u16; 32_768];
    let len = unsafe { GetFinalPathNameByHandleW(
        file.as_raw_handle(), name.as_mut_ptr(), name.len() as u32, VOLUME_NAME_GUID,
    ) } as usize;
    if len == 0 || len >= name.len() || !same_bound_volume_path(&name[..len], path) {
        return Err(format!("The {kind} moved while opening it"));
    }
    let size = file.metadata().map_err(|_| format!("{kind} size is unavailable"))?.len();
    if size > max_bytes { return Err(too_large()); }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(max_bytes + 1).read_to_end(&mut bytes)
        .map_err(|_| format!("The {kind} could not be read"))?;
    if bytes.len() as u64 > max_bytes { return Err(too_large()); }
    Ok(bytes)
}

/// Read only from a checked local handle while holding its volume/ancestors.
pub(crate) fn read_bounded_local(
    path: &Path, tag: Option<&crate::tag_identity_windows::TagIdentity>, max_bytes: u64, kind: &str,
) -> Result<Vec<u8>, String> {
    let parent = path.parent().ok_or("Choose a local file")?;
    let bound = BoundWrite::new(&[parent], None)?;
    let checked = bound.child(0, path)?;
    let mut file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
        // No write/delete sharing: the bytes cannot change during the read.
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&checked).map_err(|_| format!("The {kind} is unavailable"))?;
    if let Some(tag) = tag {
        if Path::new(&tag.path) != path { return Err("The tagged image path changed".into()); }
        crate::tag_identity_windows::check_image_handle(&file, &checked, bound.root(), tag)?;
    }
    read_checked(&mut file, &checked, max_bytes, kind)
}

/// Return bytes from the checked handle only for a bounded raster, for use by
/// Quick Preview and thumbnail decoding. Handles close before header checks.
pub(crate) fn checked_image(path: &Path, tag: Option<&crate::tag_identity_windows::TagIdentity>) -> Result<Option<CheckedImage>, String> {
    let Some(format) = image_preview::format(path) else { return Ok(None); };
    image_preview::inspect(read_bounded_local(path, tag, MAX_BYTES, "image")?, format).map(Some)
}

pub(crate) fn preview(path: &Path) -> Result<Option<String>, String> {
    Ok(checked_image(path, None)?.map(CheckedImage::into_data_url))
}
