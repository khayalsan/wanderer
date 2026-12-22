//! Explorer drops and foreign Clipboard selections are copy-only. A
//! verified Wanderer Cut can move through the same native review.
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    mem::{MaybeUninit, offset_of, size_of},
    os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::{AsRawHandle, FromRawHandle}},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Mutex},
    time::{Duration, Instant},
};
use serde::Serialize;
use tauri::{Emitter, Manager, State};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_HANDLE_EOF, ERROR_NO_MORE_FILES, HANDLE},
    Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE, FILE_ID_INFO, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
        FILE_READ_DATA, FILE_SHARE_READ, FILE_STREAM_INFO, FILE_TRAVERSE, FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, FileIdInfo, FileStreamInfo,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, VOLUME_NAME_GUID,
    },
};
use crate::{
    clipboard_transfer_progress::Progress,
    file_clipboard_windows::{self, NativeClipboard, Operation},
    operation_windows_io::{file_name, folder_id, inspect, rename},
    transfer_conflicts::{ConflictChoice, choose_name},
    workspace_paths_windows::{self, LocalFolder},
};

const TOP_LIMIT: usize = 32;
const ENTRY_LIMIT: usize = 8192;
const DEPTH_LIMIT: usize = 48;
const BYTE_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
const EXPIRES_AFTER: Duration = Duration::from_secs(300);
const DROP_EVENT: &str = "wanderer:external-drop";

#[derive(Default)]
pub(crate) struct DropInbox {
    next: AtomicU64,
    pending: Mutex<Option<DropReceipt>>,
    copying: AtomicBool,
}
struct DropReceipt {
    ticket: String,
    issued: Instant,
    paths: Vec<PathBuf>,
    clipboard: Option<(String, NativeClipboard)>,
    pane: Option<PaneTransfer>,
    preparing: bool,
    prepared: Option<PreparedTransfer>,
}

#[derive(Clone, Serialize)]
struct PaneTransfer { source: String, destination: String, moving: bool }

enum PreparedTransfer { Copy(PreparedDrop), Cut(PreparedCut) }

struct PreparedDrop {
    destination: LocalFolder,
    sources: Vec<(String, Result<PreparedSource, String>)>,
}
struct PreparedSource {
    file: File,
    named_streams: bool,
}
#[derive(Serialize, Clone)]
struct Offer {
    ticket: String,
    names: Vec<String>,
    over_limit: bool,
    clipboard_destination: Option<String>,
    clipboard_move: bool,
    pane: Option<PaneTransfer>,
}
#[derive(Serialize)]
pub(crate) struct DropCopyResult {
    name: String,
    ok: bool,
    skipped: bool,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    destination_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_directory: Option<bool>,
}

pub(crate) fn record_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if window.label() != "main" { return; }
    let Some(inbox) = window.try_state::<DropInbox>() else { return; };
    if matches!(event, tauri::WindowEvent::Destroyed) {
        if let Ok(mut pending) = inbox.pending.lock() { pending.take(); }
        return;
    }
    let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event else { return; };
    if crate::external_drag_windows::active() { return; }
    let _ = offer_copy(window, &inbox, paths.clone(), None, None);
}

fn offer_copy(window: &tauri::Window, inbox: &DropInbox, paths: Vec<PathBuf>, clipboard: Option<(String, NativeClipboard)>, pane: Option<PaneTransfer>) -> Result<bool, String> {
    if paths.is_empty() { return Ok(false); }
    let over_limit = clipboard.is_none() && pane.is_none() && paths.len() > TOP_LIMIT;
    let ticket = (inbox.next.fetch_add(1, Ordering::Relaxed).wrapping_add(1)).to_string();
    let names = if over_limit { Vec::new() } else {
        paths.iter().map(|path| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()).collect()
    };
    let clipboard_destination = clipboard.as_ref().map(|(path, _)| path.clone());
    let clipboard_move = clipboard.as_ref().is_some_and(|(_, source)| source.owned && source.operation == Operation::Cut);
    {
        let mut pending = inbox.pending.lock().map_err(|_| "Transfer review is unavailable")?;
        if inbox.copying.load(Ordering::Acquire) || pending.as_ref().is_some_and(|receipt| receipt.issued.elapsed() < EXPIRES_AFTER) {
            return Err("Finish or close the current transfer review first.".into());
        }
        *pending = Some(DropReceipt {
            ticket: ticket.clone(), issued: Instant::now(), paths: if over_limit { Vec::new() } else { paths },
            clipboard, pane: pane.clone(), preparing: false, prepared: None,
        });
    }
    if window.emit_to("main", DROP_EVENT, Offer { ticket: ticket.clone(), names, over_limit, clipboard_destination, clipboard_move, pane }).is_err() {
        if let Ok(mut pending) = inbox.pending.lock() {
            if pending.as_ref().is_some_and(|receipt| receipt.ticket == ticket) { pending.take(); }
        }
        return Err("Could not open the transfer review".into());
    }
    Ok(!over_limit)
}

#[tauri::command]
pub(crate) async fn offer_clipboard_paste(window: tauri::Window, destination: String) -> Result<bool, String> {
    if window.label() != "main" { return Err("Use the main window to paste files".into()); }
    let source = tauri::async_runtime::spawn_blocking(crate::file_clipboard_windows::read_native)
        .await.map_err(|_| "Paste was interrupted")??;
    let Some(source) = source else { return Ok(false); };
    let inbox = window.try_state::<DropInbox>().ok_or("Paste is unavailable")?;
    let paths = source.entries.iter().map(|entry| PathBuf::from(&entry.dos_path)).collect();
    offer_copy(&window, &inbox, paths, Some((destination, source)), None)
}

#[tauri::command]
pub(crate) fn offer_pane_transfer(window: tauri::Window, source: String, destination: String, paths: Vec<PathBuf>, moving: bool) -> Result<bool, String> {
    if window.label() != "main" { return Err("Use the main window to transfer files".into()); }
    if !cfg!(feature = "dev-file-writes") { return Err("Pane transfers are unavailable in this build".into()); }
    if Path::new(&source).as_os_str().eq_ignore_ascii_case(OsStr::new(&destination)) {
        return Err("Choose a different destination folder".into());
    }
    let mut seen = HashSet::new();
    for path in &paths {
        let name = file_name(path)?;
        if path.parent() != Some(Path::new(&source))
            || path.as_os_str() != Path::new(&source).join(name).as_os_str()
            || !seen.insert(name.to_ascii_lowercase()) {
            return Err("Select distinct items directly in the source pane".into());
        }
    }
    let inbox = window.try_state::<DropInbox>().ok_or("Transfer review is unavailable")?;
    offer_copy(&window, &inbox, paths, None, Some(PaneTransfer { source, destination, moving }))
}

#[tauri::command]
pub(crate) fn discard_external_drop(window: tauri::Window, inbox: State<'_, DropInbox>, ticket: String) {
    if window.label() != "main" { return; }
    if let Ok(mut pending) = inbox.pending.lock() {
        if pending.as_ref().is_some_and(|receipt| receipt.ticket == ticket) {
            pending.take();
        }
    }
}

#[tauri::command]
pub(crate) async fn prepare_external_drop(
    window: tauri::Window,
    inbox: State<'_, DropInbox>,
    ticket: String,
    destination: String,
) -> Result<(), String> {
    if window.label() != "main" { return Err("This drop belongs to the main window".into()); }
    let (paths, clipboard, pane) = {
        let mut pending = inbox.pending.lock().map_err(|_| "Copy review is unavailable")?;
        let receipt = pending.as_mut().filter(|receipt| receipt.ticket == ticket && receipt.issued.elapsed() < EXPIRES_AFTER &&
            !receipt.paths.is_empty() && !receipt.preparing && receipt.prepared.is_none())
            .ok_or("Review these items again.")?;
        let clipboard = match &receipt.clipboard {
            Some((folder, _)) if folder != &destination => return Err("The paste destination changed".into()),
            Some((_, source)) => Some(source.clone()),
            None => None,
        };
        if receipt.pane.as_ref().is_some_and(|pane| pane.destination != destination) {
            return Err("The transfer destination changed".into());
        }
        receipt.preparing = true;
        (receipt.paths.clone(), clipboard, receipt.pane.clone())
    };
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        if let Some(pane) = pane {
            if pane.moving {
                return prepare_move(Path::new(&destination), &paths, None).map(PreparedTransfer::Cut);
            }
            let source = workspace_paths_windows::local_scope(Path::new(&pane.source))?;
            let prepared = prepare_drop(&paths, Path::new(&destination), None)?;
            if folder_id(&source)?.same_object(&folder_id(&prepared.destination)?) {
                return Err("Choose a different destination folder".into());
            }
            return Ok(PreparedTransfer::Copy(prepared));
        }
        if let Some(source) = clipboard {
            if source.owned && source.operation == Operation::Cut {
                return prepare_cut(Path::new(&destination), source).map(PreparedTransfer::Cut);
            }
            let identities = source.entries.into_iter().map(|entry| entry.identity).collect::<Vec<_>>();
            prepare_drop(&paths, Path::new(&destination), Some(&identities)).map(PreparedTransfer::Copy)
        } else {
            prepare_drop(&paths, Path::new(&destination), None).map(PreparedTransfer::Copy)
        }
    }).await.map_err(|_| "Could not inspect these items")??;
    let mut pending = inbox.pending.lock().map_err(|_| "Drop is unavailable")?;
    let receipt = pending.as_mut().filter(|receipt| receipt.ticket == ticket && receipt.issued.elapsed() < EXPIRES_AFTER)
        .ok_or("Drop the items again.")?;
    receipt.prepared = Some(prepared);
    Ok(())
}

#[tauri::command]
pub(crate) async fn copy_external_drop(
    window: tauri::Window,
    inbox: State<'_, DropInbox>,
    ticket: String,
    conflict: Option<ConflictChoice>,
) -> Result<Vec<DropCopyResult>, String> {
    if window.label() != "main" { return Err("This drop belongs to the main window".into()); }
    let activity = crate::safe_removal::activity()?;
    if inbox.copying.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err("Another copy is in progress".into());
    }
    // App state lives until a started import finishes, even if the command
    // future is discarded. Moving this guard into the worker owns that slot.
    struct CopySlot { app: tauri::AppHandle, _activity: crate::safe_removal::Activity<'static> }
    impl Drop for CopySlot {
        fn drop(&mut self) {
            if let Some(inbox) = self.app.try_state::<DropInbox>() {
                inbox.copying.store(false, Ordering::Release);
            }
        }
    }
    let slot = CopySlot { app: window.app_handle().clone(), _activity: activity };
    let receipt = {
        let mut pending = inbox.pending.lock().map_err(|_| "Drop is unavailable")?;
        if pending.as_ref().is_none_or(|receipt| receipt.ticket != ticket) {
            return Err("Drop the items again.".into());
        }
        let receipt = pending.take().ok_or("Drop is unavailable")?;
        if receipt.issued.elapsed() >= EXPIRES_AFTER { return Err("This drop expired. Drop the items again.".into()); }
        receipt.prepared.ok_or("The drop destination is not ready")?
    };
    let mut progress = Progress::new(window, ticket);
    let conflict = conflict.unwrap_or(ConflictChoice::Skip);
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        match receipt {
            PreparedTransfer::Copy(copy) => copy_drop(copy, conflict, &mut progress),
            PreparedTransfer::Cut(cut) => move_cut(cut, conflict, &mut progress),
        }
    }).await.map_err(|_| "Could not finish transferring these items".to_owned())?
}

const SYNCHRONIZE: u32 = 0x0010_0000;
const OBJ_CASE_INSENSITIVE: u32 = 0x40;
const OBJ_DONT_REPARSE: u32 = 0x1000;
const FILE_OPEN: u32 = 1;
const FILE_CREATE: u32 = 2;
const FILE_OPENED: usize = 1;
const FILE_CREATED: usize = 2;
const FILE_DIRECTORY_FILE: u32 = 1;
const FILE_WRITE_THROUGH: u32 = 2;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_NAMED_STREAMS: u32 = 0x0004_0000;

#[repr(C)]
struct UnicodeString { length: u16, max_length: u16, buffer: *mut u16 }
#[repr(C)]
struct ObjectAttributes { length: u32, root: HANDLE, name: *mut UnicodeString, attributes: u32, security: *mut core::ffi::c_void, qos: *mut core::ffi::c_void }
#[repr(C)]
struct IoStatus { status_or_pointer: isize, information: usize }

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut HANDLE,
        access: u32,
        attributes: *mut ObjectAttributes,
        io_status: *mut IoStatus,
        allocation_size: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        create_options: u32,
        ea_buffer: *const core::ffi::c_void,
        ea_length: u32,
    ) -> i32;
    fn RtlNtStatusToDosError(status: i32) -> u32;
}

fn plain_name(name: &OsStr) -> Result<&str, String> {
    let name = name.to_str().ok_or("Dropped item name is unavailable")?;
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    if name.is_empty() || name.ends_with('.') || name.ends_with(' ') || reserved
        || name.chars().any(|ch| ch.is_control() || r#"\/:*?"<>|"#.contains(ch))
        || name.encode_utf16().count() > 255 {
        return Err("Dropped item has an unsupported Windows name".into());
    }
    Ok(name)
}

fn open_child(parent: &File, name: &str, directory: Option<bool>, create: bool) -> Result<File, String> {
    let options = FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT | match directory {
        Some(true) => FILE_DIRECTORY_FILE,
        Some(false) => FILE_NON_DIRECTORY_FILE,
        None => 0,
    };
    let (access, share, disposition, attributes, expected) = if create {
        if directory == Some(true) {
            (FILE_TRAVERSE | FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_CREATE, FILE_ATTRIBUTE_DIRECTORY, FILE_CREATED)
        } else {
            (FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES, 0, FILE_CREATE, FILE_ATTRIBUTE_NORMAL, FILE_CREATED)
        }
    } else {
        let access = if directory == Some(true) { FILE_LIST_DIRECTORY | FILE_TRAVERSE } else { FILE_READ_DATA };
        (access | FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_OPEN, 0, FILE_OPENED)
    };
    open_child_with(parent, name, directory, create, options, access, share, disposition, attributes, expected, null_mut())
}

/// The batch caller holds a checked local directory. FILE_CREATE returns the
/// exact new object; there is no path reopen or "open existing" fallback.
pub(crate) fn create_batch_child(parent: &File, name: &str, directory: bool) -> Result<File, String> {
    let access = FILE_READ_ATTRIBUTES | if directory { FILE_TRAVERSE } else {
        FILE_GENERIC_WRITE | windows_sys::Win32::Storage::FileSystem::FILE_READ_DATA
    };
    let share = if directory {
        FILE_SHARE_READ | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE
    } else { 0 };
    let options = FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT
        | if directory { FILE_DIRECTORY_FILE } else { FILE_NON_DIRECTORY_FILE | FILE_WRITE_THROUGH };
    open_child_with(parent, name, Some(directory), true, options, access, share, FILE_CREATE,
        if directory { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL }, FILE_CREATED, null_mut())
}

/// Create a fresh owner-private directory or journal. Protect the DACL at
/// creation time, before the object can contain staged or recovery data.
pub(crate) fn create_private_batch_child(parent: &File, name: &str, directory: bool) -> Result<File, String> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW};
    let sddl = if directory { "D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)" } else { "D:P(A;;FA;;;OW)(A;;FA;;;SY)" };
    let sddl: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, null_mut()) } == 0 {
        return Err("Could not prepare a private Move location".into());
    }
    let options = FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT
        | if directory { FILE_DIRECTORY_FILE } else { FILE_NON_DIRECTORY_FILE | FILE_WRITE_THROUGH };
    let access = FILE_READ_ATTRIBUTES | if directory { FILE_TRAVERSE } else { FILE_GENERIC_WRITE };
    let share = if directory { FILE_SHARE_READ | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE } else { 0 };
    let result = open_child_with(parent, name, Some(directory), true, options, access, share, FILE_CREATE,
        if directory { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL }, FILE_CREATED, descriptor);
    unsafe { LocalFree(descriptor); }
    result
}

// Metadata-only directory traversal may take longer than a drop review.
// Allow rename/delete; the caller binds children to this handle and checks
// location again before including their totals.
pub(super) fn open_folder_for_size(parent: &File, name: &str) -> Result<File, String> {
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_WRITE};
    let access = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES;
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let options = FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT;
    open_child_with(parent, name, Some(true), false, options, access, share, FILE_OPEN, 0, FILE_OPENED, null_mut())
}

fn open_child_with(parent: &File, name: &str, directory: Option<bool>, create: bool,
    options: u32, access: u32, share: u32, disposition: u32, attributes: u32, expected: usize,
    security: *mut core::ffi::c_void,
) -> Result<File, String> {
    let mut wide: Vec<u16> = plain_name(OsStr::new(name))?.encode_utf16().collect();
    let bytes = (wide.len() * size_of::<u16>()) as u16;
    let mut unicode = UnicodeString { length: bytes, max_length: bytes, buffer: wide.as_mut_ptr() };
    let mut object = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32, root: parent.as_raw_handle(),
        name: &mut unicode, attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        security, qos: null_mut(),
    };
    let mut io_status = IoStatus { status_or_pointer: 0, information: 0 };
    let mut handle = null_mut();
    let status = unsafe {
        NtCreateFile(&mut handle, SYNCHRONIZE | access, &mut object, &mut io_status, null(),
            attributes, share, disposition, options, null(), 0)
    };
    if status < 0 || handle.is_null() || handle as isize == -1 || io_status.information != expected {
        if !handle.is_null() && handle as isize != -1 { unsafe { CloseHandle(handle); } }
        let error = io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32);
        if create && error.kind() == io::ErrorKind::AlreadyExists {
            return Err("An item with that name already exists. It was not replaced.".into());
        }
        return Err(format!("Could not {} {name}: {error}", if create { "create" } else { "read" }));
    }
    let file = unsafe { File::from_raw_handle(handle) };
    let metadata = file.metadata().map_err(|_| format!("Cannot inspect {name}"))?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || directory.is_some_and(|expected| expected != metadata.is_dir())
        || (!metadata.is_file() && !metadata.is_dir()) {
        return Err(format!("Links and junctions are not supported: {name}"));
    }
    Ok(file)
}

fn field_u32(bytes: &[u8], at: usize) -> Result<u32, String> {
    let chunk: [u8; 4] = bytes.get(at..at + 4).and_then(|slice| slice.try_into().ok()).ok_or("Unexpected folder listing")?;
    Ok(u32::from_le_bytes(chunk))
}

fn children(folder: &File, entries_left: usize) -> Result<Vec<(String, bool)>, String> {
    checked_children(folder, entries_left, false)
}

/// Read one bounded, ordinary directory through its held native handle.
pub(crate) fn checked_children(folder: &File, entries_left: usize, restart: bool) -> Result<Vec<(String, bool)>, String> {
    let mut first = restart;
    let mut children = Vec::new();
    // FILE_ID_BOTH_DIR_INFO requires eight-byte alignment; parse its variable
    // length records as bytes instead of borrowing a partially filled struct.
    let mut aligned = vec![0u64; 8192];
    loop {
        aligned.fill(0);
        let size = aligned.len() * size_of::<u64>();
        let result = unsafe {
            GetFileInformationByHandleEx(folder.as_raw_handle(), if first { FileIdBothDirectoryRestartInfo } else { FileIdBothDirectoryInfo }, aligned.as_mut_ptr().cast(), size as u32)
        };
        first = false;
        if result == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) { return Ok(children); }
            return Err(format!("Could not list the folder: {error}"));
        }
        let bytes = unsafe { std::slice::from_raw_parts(aligned.as_ptr().cast::<u8>(), size) };
        let mut at = 0;
        loop {
            let row = bytes.get(at..).ok_or("Unexpected folder entry")?;
            let next = field_u32(row, offset_of!(FILE_ID_BOTH_DIR_INFO, NextEntryOffset))? as usize;
            let length = field_u32(row, offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength))? as usize;
            let attrs = field_u32(row, offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes))?;
            let name_at = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            if length == 0 || length % 2 != 0 || length > 510 || (next != 0 && (next % 8 != 0 || next < name_at + length)) {
                return Err("Unexpected folder entry".into());
            }
            let name = row.get(name_at..name_at + length).ok_or("Unexpected folder name")?;
            let units: Vec<u16> = name.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
            let name = String::from_utf16(&units).map_err(|_| "A folder contains an unsupported name")?;
            if name != "." && name != ".." {
                plain_name(OsStr::new(&name))?;
                if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(format!("Links and junctions are not supported: {name}"));
                }
                if children.len() == entries_left { return Err("The folder listing exceeds the entry limit".into()); }
                children.push((name, attrs & FILE_ATTRIBUTE_DIRECTORY != 0));
            }
            if next == 0 { break; }
            at = at.checked_add(next).ok_or("Unexpected folder entry")?;
        }
    }
}

#[derive(Clone, Copy)]
struct Budget { entries: usize, bytes: u64 }
enum Payload {
    File { source: File, bytes: u64 },
    Folder(Vec<Planned>),
}
struct Planned { name: String, payload: Payload }

fn plan(name: String, source: File, depth: usize, named_streams: bool, budget: &mut Budget) -> Result<Planned, String> {
    if depth > DEPTH_LIMIT || budget.entries == ENTRY_LIMIT {
        return Err("Dropped folders are too large or deeply nested".into());
    }
    budget.entries += 1;
    let metadata = source.metadata().map_err(|_| format!("Cannot inspect {name}"))?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_ENCRYPTED != 0 {
        return Err(format!("Use Explorer to copy encrypted items: {name}"));
    }
    if named_streams { check_default_stream(&source, &name, metadata.is_dir())?; }
    let payload = if metadata.is_dir() {
        let listed = children(&source, ENTRY_LIMIT - budget.entries)?;
        let mut nested = Vec::with_capacity(listed.len());
        for (child_name, directory) in listed {
            let child = open_child(&source, &child_name, Some(directory), false)?;
            nested.push(plan(child_name, child, depth + 1, named_streams, budget)?);
        }
        Payload::Folder(nested)
    } else {
        budget.bytes = budget.bytes.checked_add(metadata.len()).filter(|bytes| *bytes <= BYTE_LIMIT)
            .ok_or("Dropped items exceed the 64 GiB copy limit")?;
        Payload::File { source, bytes: metadata.len() }
    };
    Ok(Planned { name, payload })
}

fn supports_named_streams(folder: &File) -> Result<bool, String> {
    let mut flags = 0;
    let ok = unsafe { GetVolumeInformationByHandleW(folder.as_raw_handle(), null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0) };
    if ok == 0 { return Err("Could not check the source volume's copy attributes".into()); }
    Ok(flags & FILE_NAMED_STREAMS != 0)
}

pub(crate) fn check_default_stream(source: &File, name: &str, directory: bool) -> Result<(), String> {
    // Don't strip alternate streams such as a download's Zone.Identifier.
    // A directory is permitted to have no streams at all.
    let mut aligned = [0u64; 512];
    let size = size_of::<[u64; 512]>();
    let ok = unsafe { GetFileInformationByHandleEx(source.as_raw_handle(), FileStreamInfo, aligned.as_mut_ptr().cast(), size as u32) };
    if ok == 0 {
        if io::Error::last_os_error().raw_os_error() == Some(ERROR_HANDLE_EOF as i32) { return Ok(()); }
        return Err(format!("Use Explorer to copy items whose data streams can't be checked: {name}"));
    }
    let bytes = unsafe { std::slice::from_raw_parts(aligned.as_ptr().cast::<u8>(), size) };
    let next = field_u32(bytes, offset_of!(FILE_STREAM_INFO, NextEntryOffset))? as usize;
    let length = field_u32(bytes, offset_of!(FILE_STREAM_INFO, StreamNameLength))? as usize;
    let at = offset_of!(FILE_STREAM_INFO, StreamName);
    let default_stream: Vec<u8> = "::$DATA".encode_utf16().flat_map(u16::to_le_bytes).collect();
    if next != 0 || (length != default_stream.len() || bytes.get(at..at + length) != Some(default_stream.as_slice()))
        && !(directory && length == 0) {
        return Err(format!("Use Explorer to copy items with extra data streams: {name}"));
    }
    Ok(())
}

fn native_path(file: &File) -> Result<PathBuf, String> {
    let mut path = vec![0u16; 32_768];
    let length = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), path.as_mut_ptr(), path.len() as u32, VOLUME_NAME_GUID)
    } as usize;
    if length == 0 || length >= path.len() { return Err("Could not verify the dropped folder's identity".into()); }
    String::from_utf16(&path[..length]).map(PathBuf::from).map_err(|_| "Could not represent the dropped folder's name".into())
}

fn includes_path(parent: &Path, child: &Path) -> bool {
    let mut child = child.components();
    parent.components().all(|part| child.next().is_some_and(|next| part.as_os_str().eq_ignore_ascii_case(next.as_os_str())))
}

fn prepare_source(path: &Path, destination: &LocalFolder, expected: Option<&crate::operation_journal::Identity>) -> Result<PreparedSource, String> {
    let name = plain_name(path.file_name().ok_or("Drop a file or folder, not a drive")?)?.to_owned();
    let parent = workspace_paths_windows::local_scope(path.parent().ok_or("Dropped item has no local parent")?)?;
    let source = open_child(parent.directory(), &name, None, false)?;
    parent.verify_drive_mapping()?;
    let named_streams = supports_named_streams(parent.directory())?;
    let directory = source.metadata().map_err(|_| "Source item is unavailable")?.is_dir();
    if let Some(expected) = expected {
        let revision = crate::operation_windows_io::inspect(&source, &parent.io_path().join(&name), parent.volume_root(), directory)?;
        if !expected.same_object(&revision.identity) { return Err("The clipboard item changed".into()); }
    }
    if directory {
        // A second relative open provides the directory-listing access while
        // the first checked handle still prevents replacement.
        let folder = open_child(parent.directory(), &name, Some(true), false)?;
        if includes_path(&native_path(&folder)?, &destination.io_path()) {
            return Err("A folder cannot be copied into itself or a descendant".into());
        }
        return Ok(PreparedSource { file: folder, named_streams });
    }
    Ok(PreparedSource { file: source, named_streams })
}

fn copy_plan(destination: &File, planned: Planned) -> Result<(), String> {
    match planned.payload {
        Payload::File { mut source, bytes } => {
            let mut output = open_child(destination, &planned.name, Some(false), true)?;
            let copied = io::copy(&mut (&mut source).take(bytes), &mut output);
            if !matches!(copied, Ok(written) if written == bytes) || output.flush().and_then(|_| output.sync_all()).is_err() {
                return Err(format!("Copy stopped; a partial file may remain: {}", planned.name));
            }
        }
        Payload::Folder(items) => {
            let directory = open_child(destination, &planned.name, Some(true), true)?;
            for item in items {
                if let Err(reason) = copy_plan(&directory, item) {
                    return Err(format!("A partial folder may remain: {}. {reason}", planned.name));
                }
            }
        }
    }
    Ok(())
}

fn prepare_drop(paths: &[PathBuf], destination: &Path, expected: Option<&[crate::operation_journal::Identity]>) -> Result<PreparedDrop, String> {
    let destination = workspace_paths_windows::local_scope(destination)?;
    if expected.is_some_and(|items| items.len() != paths.len()) { return Err("The clipboard selection changed".into()); }
    let sources = paths.iter().enumerate().map(|(index, path)| {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        (name, prepare_source(path, &destination, expected.and_then(|items| items.get(index))))
    }).collect();
    destination.verify_drive_mapping()?;
    Ok(PreparedDrop { destination, sources })
}

// The destination's checked volume and exact ancestry are held throughout.
// A probe makes the UI choice only; FILE_CREATE or no-replace rename still
// decides any collision that appears after the probe.
fn occupied(destination: &LocalFolder, candidate: &str) -> Result<bool, String> {
    let candidate = plain_name(OsStr::new(candidate))?;
    match std::fs::symlink_metadata(destination.io_path().join(candidate)) {
        // Existing links (including dangling links) count as taken.
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("Could not check the destination ({error})")),
    }
}

fn copy_drop(prepared: PreparedDrop, conflict: ConflictChoice, progress: &mut Progress) -> Result<Vec<DropCopyResult>, String> {
    let PreparedDrop { destination, sources } = prepared;
    destination.verify_drive_mapping()?;
    let mut results = Vec::with_capacity(sources.len());
    let mut budget = Budget { entries: 0, bytes: 0 };
    let mut plans = Vec::with_capacity(sources.len());
    for (name, source) in sources {
        let mut next = budget;
        let planned = source.and_then(|item| plan(name.clone(), item.file, 0, item.named_streams, &mut next));
        if planned.is_ok() { budget = next; }
        plans.push((name, planned));
    }
    destination.verify_drive_mapping()?;
    let total = plans.len();
    for (index, (name, plan)) in plans.into_iter().enumerate() {
        progress.item(&name, index + 1, total);
        let result = (|| -> Result<Option<String>, String> {
            let mut plan = plan?;
            destination.verify_drive_mapping()?;
            let directory = matches!(&plan.payload, Payload::Folder(_));
            let Some(target_name) = choose_name(&name, directory, conflict, |candidate| occupied(&destination, candidate))?
                else { return Ok(None); };
            plan.name = target_name.clone();
            copy_plan(destination.directory(), plan)?;
            Ok(Some(target_name))
        })();
        let (ok, skipped, message) = match result {
            Ok(Some(target)) if target != name => (true, false, format!("Copied as {target}")),
            Ok(Some(_)) => (true, false, "Copied".into()),
            Ok(None) => (false, true, "Skipped: name already exists.".into()),
            Err(message) => (false, false, message),
        };
        results.push(DropCopyResult { name, ok, skipped, message, source_path: None, destination_path: None, is_directory: None });
    }
    Ok(results)
}

struct PreparedCut {
    clipboard: Option<NativeClipboard>,
    destination: LocalFolder,
    entries: Vec<CutEntry>,
}

struct CutEntry {
    name: String,
    origin: LocalFolder,
    source: File,
    directory: bool,
    identity: crate::operation_journal::Identity,
}

fn folder_keys(folder: &LocalFolder) -> Result<HashSet<(u64, [u8; 16])>, String> {
    folder.held_ancestors().iter().map(|ancestor| {
        let mut info = MaybeUninit::<FILE_ID_INFO>::zeroed();
        let ok = unsafe {
            GetFileInformationByHandleEx(ancestor.as_raw_handle(), FileIdInfo,
                info.as_mut_ptr().cast(), size_of::<FILE_ID_INFO>() as u32)
        };
        if ok == 0 { return Err("A containing folder cannot be verified".into()); }
        let info = unsafe { info.assume_init() };
        if info.FileId.Identifier == [0; 16] { return Err("A containing folder has no stable identity".into()); }
        Ok((info.VolumeSerialNumber, info.FileId.Identifier))
    }).collect()
}

fn prepare_cut(destination_path: &Path, clipboard: NativeClipboard) -> Result<PreparedCut, String> {
    if !clipboard.owned || clipboard.operation != Operation::Cut || clipboard.entries.is_empty()
        || clipboard.entries.len() > file_clipboard_windows::MAX_CUT_ITEMS {
        return Err("Cut the items again".into());
    }
    let paths = clipboard.entries.iter().map(|entry| PathBuf::from(&entry.dos_path)).collect::<Vec<_>>();
    prepare_move(destination_path, &paths, Some(clipboard))
}

fn prepare_move(destination_path: &Path, paths: &[PathBuf], clipboard: Option<NativeClipboard>) -> Result<PreparedCut, String> {
    let destination = workspace_paths_windows::local_scope_for_publication(destination_path, destination_path)?;
    let destination_id = folder_id(&destination)?;
    let destination_keys = folder_keys(&destination)?;
    let home_keys = if clipboard.is_none() {
        let home = workspace_paths_windows::local_scope(&crate::filesystem::home()?)?;
        folder_keys(&home)?
    } else { HashSet::new() };
    let mut entries = Vec::with_capacity(paths.len());
    let mut handles = 0usize;
    let mut seen = HashSet::new();
    for (index, path) in paths.iter().enumerate() {
        let expected = clipboard.as_ref().and_then(|selection| selection.entries.get(index));
        let parent = path.parent().ok_or("Source folder is unavailable")?;
        let name = file_name(path)?.to_owned();
        handles += parent.components().count();
        if handles > 4096 { return Err("Choose fewer items: too many containing folders to check".into()); }
        let origin = workspace_paths_windows::local_scope_for_publication(parent, destination_path)?;
        if !origin.same_volume(&destination) || expected.is_some_and(|entry| !entry.identity.same_volume(&destination_id)) {
            return Err("This transfer only moves items on the same drive. Use Move for another drive.".into());
        }
        if folder_id(&origin)?.same_object(&destination_id) {
            return Err("Choose a different destination folder".into());
        }
        let source_path = origin.io_path().join(&name);
        if expected.is_some_and(|entry| !source_path.as_os_str().eq_ignore_ascii_case(OsStr::new(&entry.native_path))) {
            return Err("A cut item changed location. Cut it again.".into());
        }
        let source = OpenOptions::new().access_mode(DELETE | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT
                | if expected.is_none_or(|entry| entry.directory) { FILE_FLAG_BACKUP_SEMANTICS } else { 0 })
            .open(&source_path).map_err(|error| format!("Could not open {name} for moving ({error})"))?;
        let directory = match expected {
            Some(entry) => entry.directory,
            None => source.metadata().map_err(|_| "The source is unavailable")?.is_dir(),
        };
        let identity = inspect(&source, &source_path, origin.volume_root(), directory)?.identity;
        if expected.is_some_and(|entry| entry.directory != directory || !identity.same_object(&entry.identity)) {
            return Err(format!("{name} changed since Cut. Cut the items again."));
        }
        let key = (identity.serial, identity.file_id);
        if directory && home_keys.contains(&key) {
            return Err("The startup Home folder and its parents cannot be moved".into());
        }
        if !seen.insert(key) { return Err("The selection contains the same item more than once".into()); }
        if directory && destination_keys.contains(&key) {
            return Err("A folder cannot move into itself or a folder inside it".into());
        }
        entries.push(CutEntry { name, origin, source, directory, identity });
    }
    let folder_sources: HashSet<_> = entries.iter().filter(|slot| slot.directory)
        .map(|slot| (slot.identity.serial, slot.identity.file_id)).collect();
    for slot in &entries {
        if !folder_keys(&slot.origin)?.is_disjoint(&folder_sources) {
            return Err("Select either a folder or the items inside it, not both together".into());
        }
    }
    destination.verify_drive_mapping()?;
    Ok(PreparedCut { clipboard, destination, entries })
}

fn move_cut(prepared: PreparedCut, conflict: ConflictChoice, progress: &mut Progress) -> Result<Vec<DropCopyResult>, String> {
    let PreparedCut { clipboard, destination, entries } = prepared;
    // The dialog may have remained open while a volume was remapped or a
    // source changed. Recheck every exact held source before mutating any.
    destination.verify_drive_mapping()?;
    for slot in &entries {
        slot.origin.verify_drive_mapping()?;
        let native = slot.origin.io_path().join(&slot.name);
        if !inspect(&slot.source, &native, slot.origin.volume_root(), slot.directory)?.identity.same_object(&slot.identity) {
            return Err(format!("{} changed since review. Start again.", slot.name));
        }
    }
    let pane = clipboard.is_none();
    let mut run = || {
        let mut rows = Vec::with_capacity(entries.len());
        let mut stopped = false;
        for (index, slot) in entries.iter().enumerate() {
            if stopped {
                rows.push(DropCopyResult { name: slot.name.clone(), ok: false, skipped: false,
                    message: "Move paused after an unverified result".into(), source_path: None,
                    destination_path: None, is_directory: None });
                continue;
            }
            progress.item(&slot.name, index + 1, entries.len());
            let result = (|| -> Result<Option<String>, String> {
                slot.origin.verify_drive_mapping()?;
                destination.verify_drive_mapping()?;
                let Some(target_name) = choose_name(&slot.name, slot.directory, conflict, |candidate| occupied(&destination, candidate))?
                    else { return Ok(None); };
                rename(&slot.source, destination.directory(), &target_name)?;
                Ok(Some(target_name))
            })();
            let mut row = DropCopyResult {
                name: slot.name.clone(), ok: matches!(&result, Ok(Some(_))), skipped: matches!(&result, Ok(None)), message: String::new(),
                source_path: None, destination_path: None, is_directory: None,
            };
            match result {
                Ok(Some(target_name)) => {
                    row.message = if target_name == slot.name { "Moved".into() } else { format!("Moved as {target_name}") };
                    let target = destination.io_path().join(&target_name);
                    // A tag receipt requires identity at the actual new path.
                    // The rename already succeeded even if this recheck fails.
                    if destination.verify_drive_mapping().is_ok()
                        && inspect(&slot.source, &target, destination.volume_root(), slot.directory)
                            .is_ok_and(|current| current.identity.same_object(&slot.identity)) {
                        row.source_path = Some(slot.origin.identity().join(&slot.name).to_string_lossy().into_owned());
                        row.destination_path = Some(destination.identity().join(&target_name).to_string_lossy().into_owned());
                        row.is_directory = Some(slot.directory);
                    } else if pane {
                        row.ok = false;
                        row.message = format!("The move could not be verified. Check {} and {}.",
                            slot.origin.identity().join(&slot.name).display(), destination.identity().join(&target_name).display());
                        stopped = true;
                    }
                }
                Ok(None) => row.message = "Skipped: name already exists.".into(),
                Err(message) => row.message = message,
            }
            rows.push(row);
        }
        let complete = rows.iter().all(|row| row.ok);
        (rows, complete)
    };
    let Some(clipboard) = clipboard else { return Ok(run().0); };
    let (mut rows, cleared) = file_clipboard_windows::commit_owned_cut(&clipboard, run)?;
    if !cleared && rows.iter().all(|row| row.ok) {
        if let Some(last) = rows.last_mut() { last.message.push_str(". The Clipboard could not be cleared."); }
    } else if rows.iter().any(|row| row.ok) {
        if let Some(first_failure) = rows.iter_mut().find(|row| !row.ok) {
            first_failure.message.push_str(" Cut the remaining items again to retry.");
        }
    }
    Ok(rows)
}
