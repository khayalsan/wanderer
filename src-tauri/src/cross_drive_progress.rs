// Progress and cancellation are shared by the Windows and Linux Move engines.
use serde::Serialize;
use std::{
    sync::{atomic::{AtomicU8, Ordering}, Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{Emitter, Window};

const WORKING: u8 = 0;
const CANCELLED: u8 = 1;
const PUBLISHING: u8 = 2;
const EVENT: &str = "wanderer:cross-drive-move-progress";

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Phase { Copying, Verifying, Publishing }

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress<'a> {
    operation_id: &'a str,
    phase: Phase,
    bytes_copied: String,
    bytes_total: String,
}

struct Active {
    operation_id: Option<String>,
    state: AtomicU8,
}

// A single active move avoids two commands staging or retiring overlapping
// source trees. A caller can only cancel the transfer it started.
static ACTIVE: Mutex<Option<Arc<Active>>> = Mutex::new(None);

pub(super) struct Transfer {
    window: Window,
    active: Arc<Active>,
    sent: Mutex<Option<(Instant, Phase, u64, u64)>>,
}

pub(super) fn start(window: Window, operation_id: Option<String>) -> Result<Transfer, String> {
    if window.label() != "main" { return Err("Use the main window to move items".into()); }
    if operation_id.as_ref().is_some_and(|id| id.is_empty() || id.len() > 64 ||
        !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
    {
        return Err("Invalid move identifier".into());
    }
    let mut slot = ACTIVE.lock().map_err(|_| "Move control is unavailable")?;
    if slot.is_some() { return Err("Another cross-drive move is in progress".into()); }
    let active = Arc::new(Active { operation_id, state: AtomicU8::new(WORKING) });
    *slot = Some(Arc::clone(&active));
    drop(slot);
    let transfer = Transfer { window, active, sent: Mutex::new(None) };
    transfer.emit(Phase::Copying, 0, 0);
    Ok(transfer)
}

#[tauri::command]
pub(super) fn cancel_cross_drive_move(window: Window, operation_id: String) -> bool {
    if window.label() != "main" { return false; }
    let Ok(slot) = ACTIVE.lock() else { return false; };
    let Some(active) = slot.as_ref().filter(|active| active.operation_id.as_deref() == Some(operation_id.as_str()))
    else { return false; };
    match active.state.compare_exchange(WORKING, CANCELLED, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) | Err(CANCELLED) => true,
        Err(_) => false,
    }
}

impl Transfer {
    pub(super) fn check(&self) -> Result<(), String> {
        if self.active.state.load(Ordering::Acquire) == CANCELLED {
            Err("Move cancelled. The original is still in place.".into())
        } else { Ok(()) }
    }

    pub(super) fn emit(&self, phase: Phase, bytes_copied: u64, bytes_total: u64) {
        let Some(id) = self.active.operation_id.as_deref() else { return; };
        let Ok(mut last) = self.sent.lock() else { return; };
        let now = Instant::now();
        if let Some((when, old_phase, old_bytes, old_total)) = *last {
            if old_phase == phase && old_total == bytes_total {
                if old_bytes == bytes_copied ||
                    (bytes_copied != bytes_total && now.duration_since(when) < Duration::from_millis(80))
                { return; }
            }
        }
        // Verification can call this once per chunk without advancing the
        // copy counter. Send the phase transition once, not an event per read.
        *last = Some((now, phase, bytes_copied, bytes_total));
        drop(last);
        let _ = self.window.emit_to("main", EVENT, Progress {
            operation_id: id, phase, bytes_copied: bytes_copied.to_string(),
            bytes_total: bytes_total.to_string(),
        });
    }

    // The last cancellable point and the start of publication are atomic
    // with respect to cancel_cross_drive_move.
    pub(super) fn begin_publish(&self) -> Result<(), String> {
        self.active.state.compare_exchange(WORKING, PUBLISHING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Move cancelled. The original is still in place.")?;
        self.emit(Phase::Publishing, 0, 0);
        Ok(())
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        if let Ok(mut slot) = ACTIVE.lock() {
            if slot.as_ref().is_some_and(|current| Arc::ptr_eq(current, &self.active)) {
                *slot = None;
            }
        }
    }
}
