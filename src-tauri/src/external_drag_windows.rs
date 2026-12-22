//! Copy a checked selection to a Windows Shell drop target.
use crate::workspace_paths_windows::{self, LocalFolder};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    mem::{size_of, ManuallyDrop},
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::Path,
    ptr::{null_mut, write, copy_nonoverlapping},
    sync::{atomic::{AtomicBool, Ordering}, mpsc::sync_channel},
};
use windows::{
    core::{implement, BOOL, HRESULT, Ref, Result as WinResult},
    Win32::{
        Foundation::{
            DATA_S_SAMEFORMATETC, DV_E_CLIPFORMAT, DV_E_DVASPECT, DV_E_DVTARGETDEVICE,
            DV_E_LINDEX, DV_E_TYMED, E_NOTIMPL, E_POINTER, GlobalFree, HWND, OLE_E_ADVISENOTSUPPORTED,
            POINT, RECT, S_OK,
        },
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::{
                DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject,
                IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0,
                TYMED_HGLOBAL,
            },
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
            Ole::{CF_HDROP, DROPEFFECT_COPY, IDropSource, OleInitialize, OleUninitialize},
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
            Shell::{DROPFILES, SHCreateStdEnumFmtEtc, SHDoDragDrop},
            WindowsAndMessaging::{GetClientRect, GetCursorPos, GetForegroundWindow},
        },
    },
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
};

const MAX_WIDE_WORDS: usize = 524_288;
static DRAG_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn active() -> bool { DRAG_ACTIVE.load(Ordering::Acquire) }

struct DragInProgress { _activity: crate::safe_removal::Activity<'static> }
impl DragInProgress {
    fn claim() -> Result<Self, String> {
        let activity = crate::safe_removal::activity()?;
        if DRAG_ACTIVE.swap(true, Ordering::AcqRel) {
            Err("Finish the current drag first".into())
        } else {
            Ok(Self { _activity: activity })
        }
    }
}
impl Drop for DragInProgress {
    fn drop(&mut self) { DRAG_ACTIVE.store(false, Ordering::Release); }
}

struct OleApartment;
impl OleApartment {
    fn enter() -> WinResult<Self> {
        // S_FALSE (already initialized in this STA) still requires uninitialize.
        unsafe { OleInitialize(None)?; }
        Ok(Self)
    }
}
impl Drop for OleApartment {
    fn drop(&mut self) { unsafe { OleUninitialize(); } }
}

fn drop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT.0 as u32,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn supports_format(format: *const FORMATETC) -> HRESULT {
    let Some(format) = (unsafe { format.as_ref() }) else { return E_POINTER; };
    if format.cfFormat != CF_HDROP.0 { return DV_E_CLIPFORMAT; }
    if format.dwAspect != DVASPECT_CONTENT.0 as u32 { return DV_E_DVASPECT; }
    if format.lindex != -1 { return DV_E_LINDEX; }
    if !format.ptd.is_null() { return DV_E_DVTARGETDEVICE; }
    if format.tymed & TYMED_HGLOBAL.0 as u32 == 0 { return DV_E_TYMED; }
    S_OK
}

#[implement(IDataObject)]
struct FileDropData {
    // Immutable, bounded list. Retaining the COM object does not lock files.
    words: Vec<u16>,
}

impl IDataObject_Impl for FileDropData_Impl {
    fn GetData(&self, format: *const FORMATETC) -> WinResult<STGMEDIUM> {
        supports_format(format).ok()?;
        let header = DROPFILES {
            pFiles: size_of::<DROPFILES>() as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        // A new allocation for each GetData transfers ownership to the target.
        let bytes = size_of::<DROPFILES>() + self.words.len() * size_of::<u16>();
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, bytes)?;
            let base = GlobalLock(handle);
            if base.is_null() {
                let error = windows::core::Error::from_thread();
                let _ = GlobalFree(Some(handle));
                return Err(error);
            }
            write(base.cast::<DROPFILES>(), header);
            let output = base.cast::<u8>().add(size_of::<DROPFILES>()).cast::<u16>();
            copy_nonoverlapping(self.words.as_ptr(), output, self.words.len());
            let _ = GlobalUnlock(handle);
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: handle },
                pUnkForRelease: ManuallyDrop::new(None),
            })
        }
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> WinResult<()> {
        Err(DV_E_TYMED.into())
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT { supports_format(format) }

    fn GetCanonicalFormatEtc(&self, input: *const FORMATETC, output: *mut FORMATETC) -> HRESULT {
        if output.is_null() { return E_POINTER; }
        let status = supports_format(input);
        unsafe { output.write(FORMATETC::default()); }
        if status.is_err() { return status; }
        unsafe { output.write(drop_format()); }
        DATA_S_SAMEFORMATETC
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> WinResult<()> {
        // No target-supplied effect can ask us to remove or move a source.
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> WinResult<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 { return Err(E_NOTIMPL.into()); }
        unsafe { SHCreateStdEnumFmtEtc(&[drop_format()]) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> WinResult<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> WinResult<()> { Err(OLE_E_ADVISENOTSUPPORTED.into()) }

    fn EnumDAdvise(&self) -> WinResult<IEnumSTATDATA> { Err(OLE_E_ADVISENOTSUPPORTED.into()) }
}


fn outside_pressed(window_handle: isize) -> bool {
    let owner = HWND(window_handle as *mut _);
    if owner.0.is_null() { return false; }
    let mut cursor = POINT::default();
    let mut bounds = RECT::default();
    unsafe {
        GetForegroundWindow() == owner && GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0
            && GetCursorPos(&mut cursor).is_ok() && ScreenToClient(owner, &mut cursor).as_bool()
            && GetClientRect(owner, &mut bounds).is_ok() && bounds.right > bounds.left && bounds.bottom > bounds.top
            && (cursor.x < bounds.left || cursor.x >= bounds.right || cursor.y < bounds.top || cursor.y >= bounds.bottom)
    }
}

fn path_matches(file: &File, path: &Path, buffer: &mut [u16]) -> bool {
    let length = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, VOLUME_NAME_GUID)
    } as usize;
    length != 0 && length < buffer.len()
        && crate::editor_save_as_windows::same_bound_volume_path(&buffer[..length], path)
}

// Keep the parent and exact leaf handles alive until the Shell drag returns.
// A target retaining the COM object receives only the immutable path payload.
struct PreparedDrag {
    data: FileDropData,
    _folder: LocalFolder,
    _sources: Vec<File>,
    _slot: DragInProgress,
}

fn prepare(window_handle: isize, paths: Vec<String>, slot: DragInProgress) -> Result<Option<PreparedDrag>, String> {
    let error_size = "The selected paths are too large for one drag";
    let mut input_words = 1;
    for path in &paths {
        input_words += path.encode_utf16().take(MAX_WIDE_WORDS).count() + 1;
        if input_words > MAX_WIDE_WORDS { return Err(error_size.into()); }
    }
    let selection_error = "Choose distinct files or folders from the same folder";
    let parent = Path::new(paths.first().ok_or(selection_error)?).parent().ok_or(selection_error)?;
    let folder = workspace_paths_windows::local_scope(parent)?;
    if folder.identity().as_os_str() != parent.as_os_str() { return Err(selection_error.into()); }

    let mut unique = HashSet::new();
    let mut held = Vec::new();
    let mut words = Vec::new();
    let stable_parent = folder.io_path();
    let mut buffer = vec![0u16; 32_768];
    for input in &paths {
        // If the gesture ended while processing a large selection, do not do more I/O.
        if !outside_pressed(window_handle) { return Ok(None); }
        let path = Path::new(input);
        let name = path.file_name().and_then(|name| name.to_str()).ok_or(selection_error)?;
        workspace_paths_windows::check_component(name)?;
        if path.as_os_str() != parent.join(name).as_os_str() || !unique.insert(name) {
            return Err(selection_error.into());
        }
        let stable_path = stable_parent.join(name);
        let start = words.len();
        words.extend(stable_path.as_os_str().encode_wide().take(MAX_WIDE_WORDS - start));
        if words.len() >= MAX_WIDE_WORDS - 1 { return Err(error_size.into()); }
        words.push(0);

        let handle = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&stable_path).map_err(|_| "A selected file or folder is unavailable or busy")?;
        let metadata = handle.metadata().map_err(|_| "A selected file or folder is unavailable")?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || !metadata.is_file() && !metadata.is_dir()
            || !path_matches(&handle, &stable_path, &mut buffer) {
            return Err("The selection changed, or contains a link or junction".into());
        }
        held.push(handle);
    }
    words.push(0);
    Ok(Some(PreparedDrag { data: FileDropData { words }, _folder: folder, _sources: held, _slot: slot }))
}

// On the window's GUI STA. Accept only Shell copy. Other apps choose where
// to place the copy and how to handle collisions or directory contents.
fn copy_drag(owner: isize, prepared: PreparedDrag) -> Result<bool, String> {
    if !outside_pressed(owner) { return Ok(false); }
    let _ole = OleApartment::enter().map_err(|error| format!("Windows could not start drag and drop: {error}"))?;
    let data: IDataObject = prepared.data.into();
    let effect = unsafe { SHDoDragDrop(Some(HWND(owner as *mut _)), &data, None::<&IDropSource>, DROPEFFECT_COPY) }
        .map_err(|error| format!("Windows could not complete the drag: {error}"))?;
    Ok(effect.0 & DROPEFFECT_COPY.0 != 0)
}

#[tauri::command]
pub(crate) async fn start_external_drag(window: tauri::Window, paths: Vec<String>) -> Result<bool, String> {
    if window.label() != "main" || paths.is_empty() { return Ok(false); }
    let owner = window.hwnd().map_err(|_| "The drag window is unavailable")?.0 as isize;
    if !outside_pressed(owner) { return Ok(false); }
    let slot = DragInProgress::claim()?;
    let prepared = tauri::async_runtime::spawn_blocking(move || prepare(owner, paths, slot))
        .await.map_err(|_| "The drag could not be prepared")??;
    let Some(prepared) = prepared else { return Ok(false); };
    let (send, receive) = sync_channel(1);
    window.run_on_main_thread(move || { let _ = send.send(copy_drag(owner, prepared)); })
        .map_err(|_| "The drag window is unavailable")?;
    tauri::async_runtime::spawn_blocking(move || receive.recv())
        .await.map_err(|_| "Windows did not return a drag result")?
        .map_err(|_| "The drag window closed")?
}
