//! The first GPUI slice consumes the same checked navigation as 1.x.
//! The shared source is transitional: move it into a core crate as adapters split.
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/storage_place_types.rs"]
mod drive_places;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/editor_save_as.rs"]
mod editor_save_as;
#[allow(dead_code)]
#[path = "../../src-tauri/src/filesystem.rs"]
mod filesystem;
#[allow(dead_code)]
#[path = "../../src-tauri/src/path_navigation.rs"]
mod path_navigation;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/workspace_paths_linux.rs"]
mod workspace_paths_linux;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/workspace_paths_windows.rs"]
mod workspace_paths_windows;

#[allow(dead_code)]
#[path = "../../src-tauri/src/folder_search.rs"]
mod folder_search;
#[cfg(target_os = "linux")]
mod search_linux;
#[cfg(target_os = "windows")]
mod search_windows;
pub mod search;

pub mod dock_placement;
pub mod dock_widths;
pub mod folder_view;
pub mod navigation;
pub mod pane_zoom;
pub mod panes;
mod profile;
pub mod reorder;
pub mod session;
pub mod sidebar;
pub mod split_layout;
pub mod workspace;
