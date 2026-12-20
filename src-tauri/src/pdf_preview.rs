//! Bounded PDF snapshot for Quick Preview; parsing remains in the bundled worker.
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: u64 = 16 * 1024 * 1024;
static READING: AtomicBool = AtomicBool::new(false);

struct ReadSlot;

impl ReadSlot {
    fn begin() -> Result<Self, String> {
        READING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| "Another PDF is opening. Try again.".into())
    }
}

impl Drop for ReadSlot {
    fn drop(&mut self) {
        READING.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub(crate) async fn read_pdf_preview(window: tauri::Window, path: String) -> Result<tauri::ipc::Response, String> {
    if window.label() != "main" {
        return Err("Open PDFs from the main window.".into());
    }
    let path = std::path::PathBuf::from(path);
    if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")) {
        return Err("Choose a PDF file.".into());
    }
    let slot = ReadSlot::begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        let bytes = read_snapshot(&path)?;
        // This is an early format check, not a substitute for the renderer's parser.
        if !bytes[..bytes.len().min(1024)].windows(5).any(|window| window == b"%PDF-") {
            return Err("This file is not a PDF.".into());
        }
        Ok(tauri::ipc::Response::new(bytes))
    }).await.map_err(|_| "PDF preview was interrupted.")?
}

#[cfg(target_os = "windows")]
fn read_snapshot(path: &Path) -> Result<Vec<u8>, String> {
    crate::image_preview_windows::read_bounded_local(path, None, MAX_BYTES, "PDF")
}

#[cfg(target_os = "linux")]
fn read_snapshot(path: &Path) -> Result<Vec<u8>, String> {
    use std::{io::Read, os::unix::fs::MetadataExt};
    let mut file = crate::workspace_paths_linux::regular_file(path)?;
    let before = file.metadata().map_err(|_| "PDF is unavailable.")?;
    if !before.is_file() || before.nlink() != 1 {
        return Err("Choose a regular, unlinked PDF.".into());
    }
    if before.len() > MAX_BYTES {
        return Err("PDF previews are limited to 16 MiB.".into());
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&mut file).take(MAX_BYTES + 1).read_to_end(&mut bytes)
        .map_err(|_| "This PDF could not be read.")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("PDF previews are limited to 16 MiB.".into());
    }
    let after = file.metadata().map_err(|_| "PDF is unavailable.")?;
    if bytes.len() as u64 != before.len() || after.len() != before.len() || after.nlink() != 1
        || after.mtime() != before.mtime() || after.mtime_nsec() != before.mtime_nsec()
        || after.ctime() != before.ctime() || after.ctime_nsec() != before.ctime_nsec()
    {
        return Err("The PDF changed while reading it.".into());
    }
    Ok(bytes)
}
