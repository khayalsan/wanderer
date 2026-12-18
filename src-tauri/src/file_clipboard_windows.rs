//! Read or publish a bounded Windows Shell file selection on explicit request.
//! Clipboard contents are hints, not write authority. No files are modified.

use crate::{
    operation_journal::Identity,
    operation_windows_io::{checked_name, inspect},
    workspace_paths_windows::{LocalFolder, local_scope},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions},
    mem::{offset_of, size_of},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    ptr::copy_nonoverlapping,
    sync::{Mutex, mpsc::sync_channel},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        Globalization::{CP_ACP, MB_ERR_INVALID_CHARS, MultiByteToWideChar},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
                GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_HDROP, DROPEFFECT_COPY},
        },
        UI::Shell::DROPFILES,
    },
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

const MAX_ITEMS: usize = 1024;
pub(crate) const MAX_CUT_ITEMS: usize = 128;
const MAX_PATH_UNITS: usize = 32_766;
const MAX_BYTES: usize = 1024 * 1024;
const MAX_ANCESTOR_HANDLES: usize = 4096;
static OWNED: Mutex<Option<Owned>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Operation { Copy, Cut }

// The system list interoperates as Copy. The app keeps Cut intent in
// the verified, process-owned snapshot; another app receives no move hint.
const SYSTEM_EFFECT: u32 = DROPEFFECT_COPY.0;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    pub(crate) dos_path: String,
    pub(crate) native_path: String,
    pub(crate) identity: Identity,
    pub(crate) directory: bool,
}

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

struct Prepared {
    entries: Vec<Entry>,
    parents: HashMap<PathBuf, LocalFolder>,
    _held: Vec<File>,
}

fn prepare(paths: &[String]) -> Result<Prepared, String> {
    if paths.is_empty() || paths.len() > MAX_ITEMS {
        return Err(format!("Choose between 1 and {MAX_ITEMS} files or folders"));
    }
    let mut size = size_of::<DROPFILES>() + 2;
    let mut parents = HashMap::new();
    let mut held = Vec::with_capacity(paths.len());
    let mut entries = Vec::with_capacity(paths.len());
    let mut unique = HashSet::new();
    let mut total_ancestors = 0usize;
    for input in paths {
        if input.encode_utf16().take(MAX_PATH_UNITS + 1).count() > MAX_PATH_UNITS {
            return Err("A Clipboard path is too long".into());
        }
        let path = Path::new(input);
        let parent = path.parent().ok_or("Choose files or folders on a mounted local drive")?;
        let name = path.file_name().and_then(|name| name.to_str()).ok_or("A Clipboard path has no file name")?;
        checked_name(name)?;
        // Path components can normalize away a dot or trailing separator.
        // Do not turn that alternate spelling into a different operation.
        if path.as_os_str() != parent.join(name).as_os_str() {
            return Err("A Clipboard path is not an ordinary local file or folder".into());
        }
        if !parents.contains_key(parent) {
            total_ancestors += parent.components().count();
            if total_ancestors > MAX_ANCESTOR_HANDLES { return Err("Too many folder paths in the Clipboard selection".into()); }
            parents.insert(parent.to_path_buf(), local_scope(parent)?);
        }
        let folder = parents.get(parent).ok_or("Clipboard folder is unavailable")?;
        let native = folder.io_path().join(name);
        let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&native).map_err(|error| format!("Could not open {name} ({error})"))?;
        let directory = file.metadata().map_err(|_| "A Clipboard item is unavailable")?.is_dir();
        let identity = inspect(&file, &native, folder.volume_root(), directory)?.identity;
        if !unique.insert((identity.volume.to_ascii_lowercase(), identity.serial, identity.file_id, identity.created)) {
            return Err("The Clipboard contains the same item more than once".into());
        }
        let native_path = native.into_os_string().into_string().map_err(|_| "A Clipboard path cannot be represented")?;
        let dos = folder.identity().join(name).into_os_string().into_string().map_err(|_| "A Clipboard path cannot be represented")?;
        let dos_path = dos.strip_prefix(r"\\?\").unwrap_or(&dos).to_owned();
        let units = native_path.encode_utf16().count();
        if units > MAX_PATH_UNITS { return Err("A Clipboard path is too long".into()); }
        size += 2 * (units + 1);
        if size > MAX_BYTES { return Err("The Clipboard file list is too large".into()); }
        held.push(file);
        entries.push(Entry { dos_path, native_path, identity, directory });
    }
    Ok(Prepared { entries, parents, _held: held })
}

struct Clipboard;
impl Clipboard {
    fn open(owner: Option<HWND>) -> Result<Self, String> {
        unsafe { OpenClipboard(owner) }.map_err(|_| "Windows Clipboard is busy. Try again.")?;
        Ok(Self)
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) { let _ = unsafe { CloseClipboard() }; }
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
    for parent in prepared.parents.values() { parent.verify_drive_mapping()?; }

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

fn read_global(format: u32, limit: usize) -> Result<Vec<u8>, String> {
    let handle = HGLOBAL(unsafe { GetClipboardData(format) }.map_err(|_| "Clipboard data is unavailable")?.0);
    // The OS owns the handle and keeps it valid while we hold the clipboard.
    let len = unsafe { GlobalSize(handle) };
    if len == 0 || len > limit { return Err("Clipboard data is invalid or too large".into()); }
    let ptr = unsafe { GlobalLock(handle) };
    if ptr.is_null() { return Err("Clipboard data is unavailable".into()); }
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) }.to_vec();
    let _ = unsafe { GlobalUnlock(handle) };
    Ok(bytes)
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?))
}

fn exact_ansi(input: &[u8]) -> Result<String, String> {
    let len = unsafe { MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, input, None) };
    if len <= 0 || len as usize > MAX_PATH_UNITS { return Err("An ANSI Clipboard path is invalid or too long".into()); }
    let mut wide = vec![0; len as usize];
    if unsafe { MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, input, Some(&mut wide)) } != len {
        return Err("An ANSI Clipboard path could not be decoded".into());
    }
    String::from_utf16(&wide).map_err(|_| "An ANSI Clipboard path could not be represented".into())
}

fn decode(bytes: &[u8]) -> Result<Vec<String>, String> {
    let malformed = "Clipboard does not contain a complete Windows file list";
    let offset = u32_at(bytes, 0).ok_or(malformed)? as usize;
    if offset < size_of::<DROPFILES>() { return Err(malformed.into()); }
    let body = bytes.get(offset..).ok_or(malformed)?;
    let wide = u32_at(bytes, offset_of!(DROPFILES, fWide)).ok_or(malformed)? != 0;
    if wide && offset % 2 != 0 { return Err(malformed.into()); }
    let mut paths = Vec::new();
    if wide {
        let mut word_buffer = Vec::new();
        for pair in body.chunks_exact(2) {
            let word = u16::from_le_bytes([pair[0], pair[1]]);
            if word == 0 {
                if word_buffer.is_empty() {
                    return if paths.is_empty() { Err(malformed.into()) } else { Ok(paths) };
                }
                if paths.len() == MAX_ITEMS { return Err("Too many Clipboard files or folders".into()); }
                paths.push(String::from_utf16(&word_buffer).map_err(|_| "A Clipboard path contains invalid Unicode")?);
                word_buffer.clear();
            } else {
                if word_buffer.len() == MAX_PATH_UNITS { return Err("A Clipboard path is too long".into()); }
                word_buffer.push(word);
            }
        }
    } else {
        let mut start = 0;
        for (end, byte) in body.iter().enumerate() {
            if *byte != 0 { continue; }
            if start == end { return if paths.is_empty() { Err(malformed.into()) } else { Ok(paths) }; }
            if paths.len() == MAX_ITEMS { return Err("Too many Clipboard files or folders".into()); }
            if end - start > 4 * MAX_PATH_UNITS { return Err("A Clipboard path is too long".into()); }
            paths.push(exact_ansi(&body[start..end])?);
            start = end + 1;
        }
    }
    Err(malformed.into())
}

fn snapshot() -> Result<Option<(u32, isize, Vec<String>, Option<u32>)>, String> {
    let clipboard = Clipboard::open(None)?;
    locked_snapshot(&clipboard)
}

fn locked_snapshot(_clipboard: &Clipboard) -> Result<Option<(u32, isize, Vec<String>, Option<u32>)>, String> {
    let format = u32::from(CF_HDROP.0);
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() { return Ok(None); }
    let effect_format = preferred_drop_effect()?;
    let paths = decode(&read_global(format, MAX_BYTES)?)?;
    let effect = if unsafe { IsClipboardFormatAvailable(effect_format) }.is_ok() {
        Some(u32_at(&read_global(effect_format, 64)?, 0).ok_or("Clipboard operation is invalid")?)
    } else { None };
    // Read after resolving delayed formats and before releasing the OS lock.
    let sequence = unsafe { GetClipboardSequenceNumber() };
    if sequence == 0 { return Err("Windows could not identify this Clipboard selection".into()); }
    let owner = unsafe { GetClipboardOwner() }.map(|owner| owner.0 as isize).unwrap_or(0);
    Ok(Some((sequence, owner, paths, effect)))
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
