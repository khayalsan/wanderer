//! Read or publish a bounded Windows Shell file selection on explicit request.
//! Clipboard contents are hints, not write authority. No files are modified.

use crate::file_clipboard_windows_read::{Clipboard, Entry, Prepared, prepare, u32_at};
use serde::{Deserialize, Serialize};
use std::{
    mem::{offset_of, size_of},
    ptr::copy_nonoverlapping,
    sync::{Mutex, mpsc::sync_channel},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{
            DataExchange::{EmptyClipboard, GetClipboardOwner, GetClipboardSequenceNumber,
                RegisterClipboardFormatW, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::{CF_HDROP, DROPEFFECT_COPY},
        },
        UI::Shell::DROPFILES,
    },
};

pub(crate) const MAX_CUT_ITEMS: usize = 128;
static OWNED: Mutex<Option<Owned>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Operation { Copy, Cut }

// The system list interoperates as Copy. The app keeps Cut intent in
// the verified, process-owned snapshot; another app receives no move hint.
const SYSTEM_EFFECT: u32 = DROPEFFECT_COPY.0;

#[derive(Clone)]
struct Owned {
    hwnd: isize,
    sequence: u32,
    operation: Operation,
    entries: Vec<Entry>,
}

#[derive(Clone)]
pub(crate) struct NativeClipboard {
    pub(crate) sequence: u32,
    pub(crate) operation: Operation,
    pub(crate) owned: bool,
    pub(crate) entries: Vec<Entry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileClipboardSelection {
    pub(crate) paths: Vec<String>,
    pub(crate) operation: Operation,
    pub(crate) owned: bool,
    pub(crate) sequence: String,
}

struct Memory(HGLOBAL);
impl Memory {
    fn new(bytes: &[u8]) -> Result<Self, String> {
        let handle = Self(unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }
            .map_err(|_| "Windows could not allocate Clipboard data")?);
        let dest = unsafe { GlobalLock(handle.0) };
        if dest.is_null() { return Err("Windows could not open Clipboard memory".into()); }
        // A successful GlobalLock maps at least the requested allocation size.
        unsafe {
            copy_nonoverlapping(bytes.as_ptr(), dest.cast(), bytes.len());
            let _ = GlobalUnlock(handle.0);
        }
        Ok(handle)
    }

    fn publish(mut self, format: u32) -> Result<(), String> {
        unsafe { SetClipboardData(format, Some(HANDLE(self.0.0))) }
            .map_err(|_| "Windows could not publish the Clipboard selection")?;
        // The OS takes ownership only after SetClipboardData succeeds.
        self.0 = HGLOBAL(std::ptr::null_mut());
        Ok(())
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        if !self.0.0.is_null() { let _ = unsafe { GlobalFree(Some(self.0)) }; }
    }
}

fn preferred_drop_effect() -> Result<u32, String> {
    let format = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
    if format == 0 { return Err("Windows could not open the Clipboard operation format".into()); }
    Ok(format)
}

fn encode(entries: &[Entry]) -> Vec<u8> {
    let mut result = vec![0; size_of::<DROPFILES>()];
    result[..4].copy_from_slice(&(size_of::<DROPFILES>() as u32).to_le_bytes());
    result[offset_of!(DROPFILES, fWide)..offset_of!(DROPFILES, fWide) + 4].copy_from_slice(&1u32.to_le_bytes());
    // GUID paths cannot silently redirect after reassignment of a DOS drive letter.
    for entry in entries {
        result.extend(entry.native_path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    result.extend([0, 0]);
    result
}

fn publish(owner: isize, prepared: Prepared, operation: Operation) -> Result<(), String> {
    let files = Memory::new(&encode(&prepared.entries))?;
    let effect = Memory::new(&SYSTEM_EFFECT.to_le_bytes())?;
    let effect_format = preferred_drop_effect()?;
    let _clipboard = Clipboard::open(Some(HWND(owner as *mut _)))?;
    prepared.verify_roots()?;

    // Fully prepare both allocations before changing the previous Clipboard.
    // Publish the path list first; on failure in either step, never leave a
    // standalone move effect or let a partial result masquerade as success.
    unsafe { EmptyClipboard() }.map_err(|_| "Windows could not replace the Clipboard selection")?;
    let result = files.publish(u32::from(CF_HDROP.0)).and_then(|()| effect.publish(effect_format));
    if let Err(reason) = result {
        let _ = unsafe { EmptyClipboard() };
        if let Ok(mut owned) = OWNED.lock() { *owned = None; }
        return Err(reason);
    }
    let sequence = unsafe { GetClipboardSequenceNumber() };
    let actual_owner = unsafe { GetClipboardOwner() }.map(|owner| owner.0 as isize).unwrap_or(0);
    let mut owned = OWNED.lock().map_err(|_| "Clipboard ownership is unavailable")?;
    let verified = sequence != 0 && actual_owner == owner;
    *owned = verified.then_some(Owned { hwnd: owner, sequence, operation, entries: prepared.entries });
    if operation == Operation::Cut && !verified {
        return Err("Windows could not verify this Cut. These items are available to copy only.".into());
    }
    Ok(())
}

fn snapshot() -> Result<Option<(u32, isize, Vec<String>, Option<u32>)>, String> {
    let clipboard = Clipboard::open(None)?;
    locked_snapshot(&clipboard)
}

fn locked_snapshot(clipboard: &Clipboard) -> Result<Option<(u32, isize, Vec<String>, Option<u32>)>, String> {
    if !clipboard.has_file_list() { return Ok(None); }
    let effect_format = preferred_drop_effect()?;
    let paths = clipboard.file_paths()?;
    let effect = if clipboard.has_format(effect_format) {
        Some(u32_at(&clipboard.read_global(effect_format, 64)?, 0).ok_or("Clipboard operation is invalid")?)
    } else { None };
    let stamp = clipboard.stamp()?;
    Ok(Some((stamp.sequence, stamp.owner, paths, effect)))
}

/// Read a snapshot only after an explicit Paste; do not erase the Clipboard.
/// Cut Paste rechecks the sequence and exact source identities against
/// held handles before moving anything.
pub(crate) fn read_native() -> Result<Option<NativeClipboard>, String> {
    let Some((sequence, hwnd, native_paths, effect)) = snapshot()? else { return Ok(None); };
    let owned = OWNED.lock().ok().and_then(|current| {
        current.as_ref().filter(|owned| owned.sequence == sequence && owned.hwnd == hwnd
            && effect == Some(SYSTEM_EFFECT)
            && owned.entries.iter().map(|entry| &entry.native_path).eq(native_paths.iter())).cloned()
    });
    let (selection, operation, was_owned) = if let Some(owned) = owned {
        let dos_paths: Vec<_> = owned.entries.iter().map(|entry| entry.dos_path.clone()).collect();
        let current = prepare(&dos_paths)?;
        if current.entries != owned.entries {
            return Err("The Clipboard files changed. Copy or cut them again.".into());
        }
        (current, owned.operation, true)
    } else {
        // A foreign Preferred DropEffect is a request, not a trusted move
        // receipt. Never authorize source removal based on that value.
        (prepare(&native_paths)?, Operation::Copy, false)
    };
    if unsafe { GetClipboardSequenceNumber() } != sequence {
        return Err("Clipboard changed. Try pasting again.".into());
    }
    Ok(Some(NativeClipboard { sequence, operation, owned: was_owned, entries: selection.entries }))
}

/// A Cut is app-local. Lock and recheck the exact system payload, sequence,
/// native owner and in-process offer for the short no-copy commit. Another
/// process cannot replace the clipboard during the commit or final clear.
pub(crate) fn commit_owned_cut<T>(source: &NativeClipboard, commit: impl FnOnce() -> (T, bool))
    -> Result<(T, bool), String> {
    let stale = "Clipboard changed. Cut the items again.";
    if !source.owned || source.operation != Operation::Cut || source.entries.is_empty() {
        return Err(stale.into());
    }
    let clipboard = Clipboard::open(None)?;
    // Verify the owner and sequence before requesting formats, so a stale
    // review never reads a foreign clipboard during confirmation.
    let initial_sequence = unsafe { GetClipboardSequenceNumber() };
    let initial_owner = unsafe { GetClipboardOwner() }.map(|owner| owner.0 as isize).unwrap_or(0);
    let matches = |sequence, hwnd| OWNED.lock().ok().is_some_and(|state| {
        state.as_ref().is_some_and(|owned| owned.sequence == sequence && owned.hwnd == hwnd
            && owned.operation == Operation::Cut && owned.entries == source.entries)
    });
    if source.sequence != initial_sequence || !matches(initial_sequence, initial_owner) { return Err(stale.into()); }
    let (sequence, hwnd, paths, effect) = locked_snapshot(&clipboard)?.ok_or(stale)?;
    if sequence != source.sequence || hwnd != initial_owner || effect != Some(SYSTEM_EFFECT)
        || !source.entries.iter().map(|entry| &entry.native_path).eq(paths.iter())
        || !matches(sequence, hwnd) { return Err(stale.into()); }

    let (result, complete) = commit();
    if !complete { return Ok((result, false)); }
    // Never erase an unrelated or newer clipboard, including one installed
    // by the owner while resolving delayed formats.
    if unsafe { GetClipboardSequenceNumber() } != sequence
        || !unsafe { GetClipboardOwner() }.is_ok_and(|owner| owner.0 as isize == hwnd)
        || !matches(sequence, hwnd)
        || unsafe { EmptyClipboard() }.is_err() {
        return Ok((result, false));
    }
    if let Ok(mut owned) = OWNED.lock() {
        if owned.as_ref().is_some_and(|item| item.sequence == sequence && item.hwnd == hwnd) { *owned = None; }
    }
    Ok((result, true))
}

#[tauri::command]
pub(crate) async fn file_clipboard_publish(window: tauri::Window, paths: Vec<String>, operation: Operation) -> Result<(), String> {
    if window.label() != "main" { return Err("Use the main window to copy or cut files".into()); }
    if operation == Operation::Cut && paths.len() > MAX_CUT_ITEMS {
        return Err(format!("Cut up to {MAX_CUT_ITEMS} items at a time"));
    }
    let owner = window.hwnd().map_err(|_| "The Clipboard window is unavailable")?.0 as isize;
    let prepared = tauri::async_runtime::spawn_blocking(move || prepare(&paths))
        .await.map_err(|_| "Could not prepare the Clipboard selection")??;
    let (send, receive) = sync_channel(1);
    window.run_on_main_thread(move || { let _ = send.send(publish(owner, prepared, operation)); })
        .map_err(|_| "The Clipboard window is unavailable")?;
    tauri::async_runtime::spawn_blocking(move || receive.recv())
        .await.map_err(|_| "Windows did not return a Clipboard result")?
        .map_err(|_| "The Clipboard window closed")?
}

#[tauri::command]
pub(crate) async fn file_clipboard_read(window: tauri::Window) -> Result<Option<FileClipboardSelection>, String> {
    if window.label() != "main" { return Err("Use the main window to paste files".into()); }
    tauri::async_runtime::spawn_blocking(|| read_native().map(|result| result.map(|selection| FileClipboardSelection {
        paths: selection.entries.into_iter().map(|entry| entry.dos_path).collect(),
        operation: selection.operation, owned: selection.owned, sequence: selection.sequence.to_string(),
    }))).await.map_err(|_| "Could not read the Clipboard selection")?
}
