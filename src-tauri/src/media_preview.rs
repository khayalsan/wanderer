//! A read-only, bounded snapshot for the WebView's native media element.
//! The renderer never receives a file URL or authority to reopen this path.
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const TOO_LARGE: &str = "In-app playback is limited to 32 MiB.";
const CHANGED: &str = "The file changed while preparing playback.";
static READING: AtomicBool = AtomicBool::new(false);

struct ReadSlot;
impl ReadSlot {
    fn begin() -> Result<Self, String> {
        READING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| "Another media preview is opening. Try again.".into())
    }
}
impl Drop for ReadSlot {
    fn drop(&mut self) { READING.store(false, Ordering::Release); }
}

#[derive(Clone, Copy)]
enum Container {
    Mp3, Wave, Flac, Ogg, IsoMedia, Webm,
}

impl Container {
    fn for_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "mp3" => Some(Self::Mp3),
            "wav" => Some(Self::Wave),
            "flac" => Some(Self::Flac),
            "ogg" | "oga" | "opus" | "ogv" => Some(Self::Ogg),
            "m4a" | "mp4" | "m4v" => Some(Self::IsoMedia),
            "webm" => Some(Self::Webm),
            _ => None,
        }
    }

    // This rejects plainly mismatched files before sending their bytes across
    // IPC. The platform decoder, not these container markers, parses media.
    fn matches(self, bytes: &[u8]) -> bool {
        match self {
            Self::Wave => (bytes.starts_with(b"RIFF") || bytes.starts_with(b"RF64"))
                && bytes.get(8..12) == Some(&b"WAVE"[..]),
            Self::Flac => bytes.starts_with(b"fLaC"),
            Self::Ogg => bytes.starts_with(b"OggS\x00"),
            Self::IsoMedia => bytes.len() >= 16 && bytes.get(4..8) == Some(&b"ftyp"[..]),
            Self::Webm => bytes.starts_with(b"\x1a\x45\xdf\xa3"),
            Self::Mp3 => bytes.len() >= 10
                && (bytes.starts_with(b"ID3")
                    || (bytes[0] == 0xff && bytes[1] & 0xe6 == 0xe2
                        && bytes[1] & 0x18 != 0x08 && bytes[2] & 0xf0 != 0xf0
                        && bytes[2] & 0x0c != 0x0c)),
        }
    }
}

#[tauri::command]
pub(crate) async fn read_media_preview(window: tauri::Window, path: String) -> Result<tauri::ipc::Response, String> {
    if window.label() != "main" { return Err("Open media from the main window.".into()); }
    let path = PathBuf::from(path);
    let container = Container::for_path(&path).ok_or("This format isn’t supported for in-app playback.")?;
    let slot = ReadSlot::begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        let bytes = read_snapshot(&path)?;
        if !container.matches(&bytes) {
            return Err("The file does not match its media extension.".into());
        }
        Ok(tauri::ipc::Response::new(bytes))
    }).await.map_err(|_| "Media preview was interrupted.")?
}

fn read_bytes(file: &mut File, len: u64) -> Result<Vec<u8>, String> {
    if len > MAX_BYTES { return Err(TOO_LARGE.into()); }
    let mut bytes = vec![0u8; len as usize];
    file.read_exact(&mut bytes).map_err(|error| {
        if error.kind() == std::io::ErrorKind::UnexpectedEof { CHANGED }
        else { "This media file couldn’t be read." }
    })?;
    if file.read(&mut [0u8; 1]).map_err(|_| "This media file couldn’t be read.")? != 0 {
        return Err(CHANGED.into());
    }
    Ok(bytes)
}

#[cfg(target_os = "linux")]
fn read_snapshot(path: &Path) -> Result<Vec<u8>, String> {
    use std::os::unix::fs::MetadataExt;
    if ["/proc", "/sys", "/dev"].iter().any(|root| path.starts_with(*root)) {
        return Err("Choose a regular local media file.".into());
    }
    let mut file = crate::workspace_paths_linux::regular_file(path)?;
    let before = file.metadata().map_err(|_| "This file is unavailable.")?;
    if !before.is_file() || before.nlink() != 1 {
        return Err("Choose a regular, unlinked media file.".into());
    }
    let bytes = read_bytes(&mut file, before.len())?;
    let after = file.metadata().map_err(|_| "This file is unavailable.")?;
    if after.nlink() != 1 || after.len() != before.len()
        || (after.mtime(), after.mtime_nsec(), after.ctime(), after.ctime_nsec())
            != (before.mtime(), before.mtime_nsec(), before.ctime(), before.ctime_nsec())
    {
        return Err(CHANGED.into());
    }
    Ok(bytes)
}

#[cfg(target_os = "windows")]
fn read_snapshot(path: &Path) -> Result<Vec<u8>, String> {
    use crate::{editor_save_as_windows::same_bound_volume_path, workspace_paths_windows::BoundWrite};
    use std::{fs::OpenOptions, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, VOLUME_NAME_GUID,
    };

    // Same checked, local-volume rules as the Windows image preview. Keep
    // the ancestor handles held for the entire read and disallow writes/deletes
    // while this file handle is open.
    let source = path.parent().ok_or("Choose a local media file.")?;
    let bound = BoundWrite::new(&[source], None)?;
    let checked = bound.child(0, path)?;
    let mut file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&checked).map_err(|_| "This media file is unavailable.")?;

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err("This file’s identity is unavailable.".into());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
        || info.nNumberOfLinks != 1
    {
        return Err("Choose a regular, unlinked media file.".into());
    }
    let mut name = [0u16; 32_768];
    let len = unsafe { GetFinalPathNameByHandleW(
        file.as_raw_handle(), name.as_mut_ptr(), name.len() as u32, VOLUME_NAME_GUID,
    ) } as usize;
    if len == 0 || len >= name.len() || !same_bound_volume_path(&name[..len], &checked) {
        return Err(CHANGED.into());
    }
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    let bytes = read_bytes(&mut file, size)?;
    // Hold the checked ancestry until all bytes have been collected.
    drop(bound);
    Ok(bytes)
}
