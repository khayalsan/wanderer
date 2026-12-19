//! An on-demand, metadata-only walk of one local folder.
#[cfg(target_os = "linux")]
use crate::folder_size_linux as platform;
#[cfg(target_os = "windows")]
use crate::folder_size_windows as platform;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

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

static RUNNING: AtomicBool = AtomicBool::new(false);
struct ScanSlot;
impl ScanSlot {
    fn claim() -> Result<Self, String> {
        RUNNING.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self).map_err(|_| "A folder size calculation is still running".into())
    }
}
impl Drop for ScanSlot {
    fn drop(&mut self) { RUNNING.store(false, Ordering::Release); }
}

#[tauri::command]
pub(crate) async fn folder_size(window: tauri::Window, path: String) -> Result<FolderSize, String> {
    if window.label() != "main" { return Err("Use the main window to calculate folder size".into()); }
    let slot = ScanSlot::claim()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        let total = platform::scan(&path)?;
        Ok(FolderSize { bytes: total.bytes.to_string(), skipped: total.skipped, complete: total.skipped == 0 })
    }).await.map_err(|_| "Folder size calculation was interrupted".to_owned())?
}
