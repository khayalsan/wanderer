//! An on-demand, metadata-only walk of one local folder.
#[cfg(target_os = "linux")]
use crate::folder_size_linux as platform;
#[cfg(target_os = "windows")]
use crate::folder_size_windows as platform;
use serde::Serialize;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering}};
use tauri::ipc::Channel;

#[derive(Serialize)]
pub(crate) struct FolderSize {
    bytes: String,
    skipped: u32,
    complete: bool,
}

#[derive(Default)]
pub(super) struct Total {
    bytes: u128,
    skipped: u32,
}

impl Total {
    pub(super) fn add(&mut self, bytes: u64) -> Result<(), String> {
        self.add_bytes(u128::from(bytes))
    }
    fn add_bytes(&mut self, bytes: u128) -> Result<(), String> {
        self.bytes = self.bytes.checked_add(bytes).ok_or("The folder size is too large to report")?;
        Ok(())
    }
    pub(super) fn skip(&mut self) {
        self.skipped = self.skipped.saturating_add(1);
    }
    pub(super) fn merge(&mut self, other: Total) -> Result<(), String> {
        self.skipped = self.skipped.saturating_add(other.skipped);
        self.add_bytes(other.bytes)
    }
}

pub(super) fn staging_name(name: &str) -> bool {
    name.strip_prefix(".wanderer-").is_some_and(|rest|
        ["drop-", "recovery", "staging", "batch-receipts", "undo-"]
            .iter().any(|prefix| rest.starts_with(*prefix)))
}

// Keep one metadata walk active across both Details and the file list.
type ActiveScan = (u32, Arc<AtomicBool>);
static RUNNING: Mutex<Option<ActiveScan>> = Mutex::new(None);
static NEXT_SCAN: AtomicU32 = AtomicU32::new(1);

struct ScanSlot {
    id: u32,
    cancelled: Arc<AtomicBool>,
}

impl ScanSlot {
    fn claim() -> Result<Self, String> {
        let mut running = RUNNING.lock().map_err(|_| "Folder size is unavailable")?;
        if running.is_some() { return Err("A folder size calculation is still running".into()); }
        let id = NEXT_SCAN.fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        *running = Some((id, Arc::clone(&cancelled)));
        Ok(Self { id, cancelled })
    }
}

impl Drop for ScanSlot {
    fn drop(&mut self) {
        if let Ok(mut running) = RUNNING.lock() {
            if running.as_ref().is_some_and(|(id, _)| *id == self.id) { *running = None; }
        }
    }
}

pub(super) fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) { Err("Folder size calculation stopped".into()) } else { Ok(()) }
}

#[tauri::command]
pub(crate) fn cancel_folder_size(window: tauri::Window, scan_id: u32) -> Result<(), String> {
    if window.label() != "main" { return Err("Use the main window to stop a folder size calculation".into()); }
    let running = RUNNING.lock().map_err(|_| "Folder size is unavailable")?;
    if let Some((_, cancelled)) = running.as_ref().filter(|(id, _)| *id == scan_id) {
        cancelled.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn folder_size(window: tauri::Window, path: String, on_started: Channel<u32>) -> Result<FolderSize, String> {
    if window.label() != "main" { return Err("Use the main window to calculate folder size".into()); }
    let slot = ScanSlot::claim()?;
    // Acknowledge registration before the renderer can send cancellation.
    on_started.send(slot.id).map_err(|_| "Folder size calculation was interrupted")?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        let total = platform::scan(&path, &_slot.cancelled)?;
        check_cancelled(&_slot.cancelled)?;
        Ok(FolderSize { bytes: total.bytes.to_string(), skipped: total.skipped, complete: total.skipped == 0 })
    }).await.map_err(|_| "Folder size calculation was interrupted".to_owned())?
}
