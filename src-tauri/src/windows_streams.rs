//! File-system metadata checks for Windows code that copies only the default
//! stream. All inspection is against the caller's checked, held file handle.
use std::{
    fs::File, io, mem::{offset_of, size_of},
    os::windows::{fs::MetadataExt, io::AsRawHandle}, ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::ERROR_HANDLE_EOF,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_ENCRYPTED, FILE_STREAM_INFO, FileStreamInfo,
        GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
    },
};

const FILE_NAMED_STREAMS: u32 = 0x0004_0000;

fn stream_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    bytes.get(offset..).and_then(|rest| rest.get(..size_of::<u32>()))
        .and_then(|field| field.try_into().ok())
        .map(u32::from_ne_bytes)
        .ok_or_else(|| "Windows returned invalid stream metadata".into())
}

pub(crate) fn supports_named_streams(file: &File) -> Result<bool, String> {
    let mut flags = 0;
    let ok = unsafe { GetVolumeInformationByHandleW(file.as_raw_handle(), null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0) };
    if ok == 0 { return Err("Could not check the source volume's copy attributes".into()); }
    Ok(flags & FILE_NAMED_STREAMS != 0)
}

pub(crate) fn check_default_stream(source: &File, name: &str, directory: bool) -> Result<(), String> {
    // Preserve the existing directory/copy readers' handling of Windows EOF.
    inspect_default_stream(source, name, directory, true)
}

fn inspect_default_stream(source: &File, name: &str, directory: bool, allow_eof: bool) -> Result<(), String> {
    // Don't strip alternate streams such as a download's Zone.Identifier.
    // A directory is permitted to have no streams at all.
    let mut aligned = [0u64; 512];
    let size = size_of::<[u64; 512]>();
    let ok = unsafe { GetFileInformationByHandleEx(source.as_raw_handle(), FileStreamInfo, aligned.as_mut_ptr().cast(), size as u32) };
    if ok == 0 {
        if allow_eof && io::Error::last_os_error().raw_os_error() == Some(ERROR_HANDLE_EOF as i32) { return Ok(()); }
        return Err(format!("Use Explorer to copy items whose data streams can't be checked: {name}"));
    }
    let bytes = unsafe { std::slice::from_raw_parts(aligned.as_ptr().cast::<u8>(), size) };
    let next = stream_u32(bytes, offset_of!(FILE_STREAM_INFO, NextEntryOffset))? as usize;
    let length = stream_u32(bytes, offset_of!(FILE_STREAM_INFO, StreamNameLength))? as usize;
    let at = offset_of!(FILE_STREAM_INFO, StreamName);
    let default_stream: Vec<u8> = "::$DATA".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let name_bytes = bytes.get(at..).and_then(|rest| rest.get(..length));
    // On a successful query, a single unnamed record is also the documented
    // default-stream representation on some file systems. Only accept this
    // alternate form for the new strict check; leave other consumers as-is.
    let only_default = name_bytes == Some(default_stream.as_slice())
        || ((directory || !allow_eof) && name_bytes == Some(&[]));
    if next != 0 || !only_default {
        return Err(format!("Use Explorer to copy items with extra data streams: {name}"));
    }
    Ok(())
}

/// Refuse transformations that can't carry the checked file's Windows security
/// metadata. Call again before publishing if there is a staging phase: NTFS
/// sharing is per stream, so holding the default stream isn't a lock on ADS.
pub(crate) fn check_plain_file_transfer(file: &File, action: &str) -> Result<(), String> {
    let metadata = file.metadata().map_err(|_| "Could not verify the source file's Windows metadata.")?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_ENCRYPTED != 0 {
        return Err(format!("Use File Explorer to {action} files protected by Windows encryption."));
    }
    let metadata_unavailable = |_| format!(
        "Wanderer could not preserve or verify this file's Windows download or other stream metadata. Use File Explorer to {action} it."
    );
    if supports_named_streams(file).map_err(metadata_unavailable)? {
        // When the filesystem advertises streams, require the positive
        // default-stream record for a regular file. A failed query is not
        // proof that no security metadata exists.
        inspect_default_stream(file, "source file", false, false).map_err(metadata_unavailable)?;
    }
    Ok(())
}
