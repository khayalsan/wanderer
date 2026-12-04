//! Windows-only outbound drag candidate. This module is intentionally not wired
//! until a native Explorer check shows it consumes the volume-GUID CF_HDROP paths.
//! Only the user's selected names leave this process. We allow a copy effect,
//! never delete the source, and do not set the Windows clipboard.
use crate::workspace_paths_windows::LocalFolder;
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    mem::{size_of, ManuallyDrop},
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Component, Path},
    ptr::{null_mut, write, copy_nonoverlapping},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::{implement, BOOL, HRESULT, Ref, Result as WinResult},
    Win32::{
        Foundation::{
            DATA_S_SAMEFORMATETC, DV_E_CLIPFORMAT, DV_E_DVASPECT, DV_E_DVTARGETDEVICE,
            DV_E_LINDEX, DV_E_TYMED, E_NOTIMPL, E_POINTER, GlobalFree, HWND, OLE_E_ADVISENOTSUPPORTED,
            POINT, S_OK,
        },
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
            WindowsAndMessaging::GetForegroundWindow,
        },
    },
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
};

const MAX_ITEMS: usize = 64;
const MAX_WIDE_WORDS: usize = 524_288;
static DRAG_ACTIVE: AtomicBool = AtomicBool::new(false);

struct DragInProgress;
impl DragInProgress {
    fn claim() -> Result<Self, String> {
        if DRAG_ACTIVE.swap(true, Ordering::AcqRel) {
            Err("Finish the current drag first".into())
        } else {
            Ok(Self)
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

fn safe_leaf(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    !name.is_empty() && name.encode_utf16().count() <= 255 && !name.ends_with('.') && !name.ends_with(' ')
        && !reserved && !name.chars().any(|ch| ch.is_control() || r#"\/:*?"<>|"#.contains(ch))
        && matches!(Path::new(name).components().next(), Some(Component::Normal(_)))
}

fn path_matches(file: &File, path: &Path, buffer: &mut [u16]) -> bool {
    let length = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, VOLUME_NAME_GUID)
    } as usize;
    if length == 0 || length >= buffer.len() { return false; }
    let Ok(observed) = String::from_utf16(&buffer[..length]) else { return false; };
    let expected = path.to_str().and_then(|p| p.split_once("}\\"));
    observed.split_once("}\\").zip(expected).is_some_and(|((actual_volume, actual_name), (expected_volume, expected_name))| {
        actual_volume.eq_ignore_ascii_case(expected_volume) && actual_name == expected_name
    })
}

fn select_paths(folder: &LocalFolder, names: &[String]) -> Result<(FileDropData, Vec<File>), String> {
    if names.is_empty() || names.len() > MAX_ITEMS {
        return Err("Drag 1–64 files or folders at a time".into());
    }
    let mut unique = HashSet::with_capacity(names.len());
    let mut held = Vec::with_capacity(names.len());
    let mut words = Vec::new();
    let parent = folder.io_path();
    let mut buffer = vec![0u16; 32_768];
    for name in names {
        if !safe_leaf(name) || !unique.insert(name) {
            return Err("Choose distinct files or folders from the current folder".into());
        }
        let path = parent.join(name);
        let handle = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path).map_err(|_| "A selected file or folder is unavailable or busy")?;
        let metadata = handle.metadata().map_err(|_| "A selected file or folder is unavailable")?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || !metadata.is_file() && !metadata.is_dir()
            || !path_matches(&handle, &path, &mut buffer) {
            return Err("The selection changed, or contains a link or junction".into());
        }
        let wide: Vec<_> = path.as_os_str().encode_wide().collect();
        if words.len() + wide.len() + 2 > MAX_WIDE_WORDS {
            return Err("The selected paths are too large for one drag".into());
        }
        words.extend(wide);
        words.push(0);
        held.push(handle);
    }
    words.push(0);
    Ok((FileDropData { words }, held))
}

/// Call on the owning window's GUI STA, only in response to an explicit
/// outbound gesture. Supply the actual checked active folder, never a
/// renderer-provided volume path. Transfer is a request under Shell rules:
/// recipients control the placement, collision behavior, and any recursion.
pub(crate) fn start_copy_drag(window_handle: isize, folder: &LocalFolder, names: &[String]) -> Result<bool, String> {
    let _one_drag = DragInProgress::claim()?;
    let owner = HWND(window_handle as *mut _);
    let in_gesture = || unsafe {
        !owner.0.is_null() && GetForegroundWindow() == owner && GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0
    };
    if !in_gesture() { return Ok(false); }

    let (data, _source_handles) = select_paths(folder, names)?;
    folder.verify_drive_mapping()?;
    if !in_gesture() { return Ok(false); }

    let _ole = OleApartment::enter().map_err(|error| format!("Windows could not start drag and drop: {error}"))?;
    let data: IDataObject = data.into();
    let effect = unsafe { SHDoDragDrop(Some(owner), &data, None::<&IDropSource>, DROPEFFECT_COPY) }
        .map_err(|error| format!("Windows could not complete the drag: {error}"))?;
    Ok(effect.0 & DROPEFFECT_COPY.0 != 0)
}
