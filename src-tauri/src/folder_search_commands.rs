//! WebView transport for the native folder search services.
use crate::folder_search::{SearchFilterInput, SearchFilters, SearchMode, SearchResult};
#[cfg(target_os = "linux")]
use crate::folder_search_linux::{SearchSlot, walk};
#[cfg(target_os = "windows")]
use crate::folder_search_windows::{SearchSlot, search};
#[cfg(target_os = "windows")]
use std::path::Path;

#[cfg(target_os = "linux")]
#[tauri::command]
pub(crate) async fn search_folder_tree(
    window: tauri::Window,
    folder: String,
    query: String,
    show_hidden: Option<bool>,
    filters: Option<SearchFilterInput>,
    mode: Option<SearchMode>,
) -> Result<SearchResult, String> {
    if window.label() != "main" {
        return Err("Use the main window to search a folder.".into());
    }
    let mode = mode.unwrap_or_default();
    let term = mode.query(&query)?;
    if mode == SearchMode::Names && term.contains('/') {
        return Err("Enter a file or folder name, not a path.".into());
    }
    let filters = SearchFilters::validate(filters)?;
    filters.validate_mode(mode)?;
    let slot = SearchSlot::begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        walk(
            &folder,
            &term,
            show_hidden.unwrap_or(false),
            &filters,
            mode,
            None,
        )
    })
    .await
    .map_err(|_| "Folder search was interrupted.")?
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub(crate) async fn search_folder_tree(
    window: tauri::Window,
    folder: String,
    query: String,
    show_hidden: Option<bool>,
    filters: Option<SearchFilterInput>,
    mode: Option<SearchMode>,
) -> Result<SearchResult, String> {
    if window.label() != "main" {
        return Err("Use the main window to search folders".into());
    }
    let mode = mode.unwrap_or_default();
    let query = mode.query(&query)?;
    let filters = SearchFilters::validate(filters)?;
    filters.validate_mode(mode)?;
    let slot = SearchSlot::claim()?;
    tauri::async_runtime::spawn_blocking(move || {
        // A dropped command future cannot release a slot while its worker is
        // still scanning. The slot is owned by the work, not the caller.
        let _slot = slot;
        search(
            Path::new(&folder),
            &query,
            show_hidden.unwrap_or(false),
            &filters,
            mode,
            None,
        )
    })
    .await
    .map_err(|_| "Folder search was interrupted".to_owned())?
}
