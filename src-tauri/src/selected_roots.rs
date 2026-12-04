//! Windows-only, user-issued read roots. Existing Home write commands never consult this map.
#[cfg(target_os = "windows")]
mod windows {
    use std::{collections::HashMap, fs::{self, File, OpenOptions}, os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}, path::{Component, Path, PathBuf, Prefix}, sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex}};
    use serde::Serialize;
    use tauri::State;
    use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE};
    use crate::{filesystem, Folder};

    struct Root { path: PathBuf, _ancestors: Vec<File> }
    #[derive(Default)]
    pub struct SelectedRoots { next: AtomicU64, roots: Arc<Mutex<HashMap<u64, Root>>> }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SelectedRoot { id: u64, label: String }

    #[repr(C)]
    struct BrowseInfo { owner: *mut core::ffi::c_void, root: *const core::ffi::c_void, display: *mut u16, title: *const u16, flags: u32, callback: *const core::ffi::c_void, param: isize, image: i32 }
    #[link(name = "shell32")]
    unsafe extern "system" { fn SHBrowseForFolderW(info: *mut BrowseInfo) -> *mut core::ffi::c_void; fn SHGetPathFromIDListEx(pidl: *const core::ffi::c_void, output: *mut u16, len: u32, flags: u32) -> i32; }
    #[link(name = "ole32")]
    unsafe extern "system" { fn CoInitializeEx(reserved: *mut core::ffi::c_void, flags: u32) -> i32; fn CoUninitialize(); fn CoTaskMemFree(ptr: *mut core::ffi::c_void); }

    fn pick_folder() -> Result<Option<PathBuf>, String> {
        // The Shell picker belongs to its own STA. No process or shell command is launched.
        let initialized = unsafe { CoInitializeEx(std::ptr::null_mut(), 2) };
        if initialized < 0 { return Err("Folder picker is unavailable".into()); }
        let mut display = [0u16; 260];
        let title: Vec<u16> = "Choose a folder to browse (read only)\0".encode_utf16().collect();
        let mut info = BrowseInfo { owner: std::ptr::null_mut(), root: std::ptr::null(), display: display.as_mut_ptr(), title: title.as_ptr(), flags: 0x251, callback: std::ptr::null(), param: 0, image: 0 };
        let pidl = unsafe { SHBrowseForFolderW(&mut info) };
        let result = if pidl.is_null() { Ok(None) } else {
            let mut path = vec![0u16; 32768];
            let ok = unsafe { SHGetPathFromIDListEx(pidl, path.as_mut_ptr(), path.len() as u32, 0) };
            if ok == 0 { Err("This selection is not a local folder".into()) }
            else { match path.iter().position(|unit| *unit == 0) {
                Some(end) => Ok(Some(PathBuf::from(String::from_utf16_lossy(&path[..end])))),
                None => Err("Folder path is too long".into()),
            } }
        };
        if !pidl.is_null() { unsafe { CoTaskMemFree(pidl); } }
        unsafe { CoUninitialize(); }
        result
    }

    fn open_directory(path: &Path) -> Result<File, String> {
        let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path).map_err(|_| "Folder is unavailable or access is denied")?;
        let attrs = file.metadata().map_err(|_| "Folder is unavailable")?.file_attributes();
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attrs & FILE_ATTRIBUTE_DIRECTORY == 0 { return Err("Links and reparse points are unavailable for selected roots".into()); }
        let mut final_path = vec![0u16; 32768];
        let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), final_path.as_mut_ptr(), final_path.len() as u32, 0) } as usize;
        if len == 0 || len >= final_path.len() { return Err("Folder identity could not be checked".into()); }
        let observed = String::from_utf16_lossy(&final_path[..len]);
        let expected = fs::canonicalize(path).map_err(|_| "Folder changed during access")?;
        if !observed.eq_ignore_ascii_case(&expected.to_string_lossy()) { return Err("Folder changed during access".into()); }
        Ok(file)
    }

    fn hold_directories(path: &Path) -> Result<Vec<File>, String> {
        let mut current = PathBuf::new();
        let mut handles = Vec::new();
        for part in path.components() {
            current.push(part.as_os_str());
            if matches!(part, Component::RootDir) { handles.push(open_directory(&current)?); }
            else if matches!(part, Component::Normal(_)) { handles.push(open_directory(&current)?); }
        }
        if handles.is_empty() { return Err("Choose a local folder".into()); }
        Ok(handles)
    }

    pub async fn choose_read_root(state: State<'_, SelectedRoots>) -> Result<Option<SelectedRoot>, String> {
        let chosen = tauri::async_runtime::spawn_blocking(pick_folder).await.map_err(|_| "Folder picker failed")??;
        let Some(path) = chosen else { return Ok(None); };
        let mut components = path.components();
        if !matches!(components.next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) {
            return Err("Only local Windows folders can be selected".into());
        }
        // Inspect the raw picker path before canonicalization can hide a junction.
        let ancestors = hold_directories(&path)?;
        let path = fs::canonicalize(path).map_err(|_| "Selected folder is unavailable")?;
        let label = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let id = state.next.fetch_add(1, Ordering::Relaxed) + 1;
        let mut roots = state.roots.lock().map_err(|_| "Selected folders are unavailable")?;
        roots.clear(); // At most one session-only selected root and its held handles.
        roots.insert(id, Root { path, _ancestors: ancestors });
        Ok(Some(SelectedRoot { id, label }))
    }

    pub fn list_selected_folder(state: State<'_, SelectedRoots>, root_id: u64, relative_path: String) -> Result<Folder, String> {
        let roots = state.roots.lock().map_err(|_| "Selected folders are unavailable")?;
        let root = roots.get(&root_id).ok_or("Select this folder again")?;
        let mut target = root.path.clone();
        if relative_path.len() > 4096 { return Err("Folder path is too long".into()); }
        for part in Path::new(&relative_path).components() {
            let Component::Normal(name) = part else { return Err("Use a path relative to the selected folder".into()) };
            let text = name.to_string_lossy();
            if text.contains(':') || text.ends_with(' ') || text.ends_with('.') { return Err("Invalid Windows folder name".into()); }
            target.push(name);
        }
        let _held = hold_directories(&target)?;
        let folder = filesystem::browse(&root.path, &target)?;
        Ok(folder.into())
    }

    pub async fn release_read_root(state: State<'_, SelectedRoots>, root_id: u64) -> Result<(), String> {
        let roots = Arc::clone(&state.roots);
        // A bounded listing owns the map lock and its directory handles until it finishes.
        // Wait off the UI thread, then remove only this exact session. Repeated/stale IDs are safe.
        tauri::async_runtime::spawn_blocking(move || {
            roots.lock().map_err(|_| "Selected folders are unavailable".to_string())?.remove(&root_id);
            Ok::<(), String>(())
        }).await.map_err(|_| "Selected folder could not be released".to_string())?
    }
}
#[cfg(target_os = "windows")]
pub use windows::SelectedRoots;

// Tauri's generated command helpers must be defined at the same module path
// used by generate_handler! in lib.rs. The Windows implementation stays private.
#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn choose_read_root(state: tauri::State<'_, SelectedRoots>) -> Result<Option<windows::SelectedRoot>, String> {
    windows::choose_read_root(state).await
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub fn list_selected_folder(state: tauri::State<'_, SelectedRoots>, root_id: u64, relative_path: String) -> Result<crate::Folder, String> {
    windows::list_selected_folder(state, root_id, relative_path)
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn release_read_root(state: tauri::State<'_, SelectedRoots>, root_id: u64) -> Result<(), String> {
    windows::release_read_root(state, root_id).await
}
