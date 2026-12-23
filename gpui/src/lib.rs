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

#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/desktop_open_windows.rs"]
mod desktop_open_windows;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/editor_save_as_windows.rs"]
mod editor_save_as_windows;
#[allow(dead_code)]
#[path = "../../src-tauri/src/file_actions.rs"]
mod file_actions;
#[allow(dead_code)]
#[path = "../../src-tauri/src/filesystem.rs"]
mod filesystem;
#[allow(dead_code)]
#[path = "../../src-tauri/src/image_preview.rs"]
mod image_preview;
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
#[allow(dead_code)]
#[path = "../../src-tauri/src/folder_search_linux.rs"]
mod folder_search_linux;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/folder_search_windows.rs"]
mod folder_search_windows;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod indexed_search;
pub mod saved_searches;
pub mod search;
#[cfg(target_os = "linux")]
mod search_linux;
#[cfg(target_os = "windows")]
mod search_windows;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/system_search_linux.rs"]
mod system_search_linux;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/system_search_windows.rs"]
mod system_search_windows;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/tag_identity_windows.rs"]
mod tag_identity_windows;

#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/windows_streams.rs"]
mod windows_streams;

#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/operation_windows_handles.rs"]
mod operation_windows_handles;
#[cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/windows_batch_child.rs"]
mod windows_batch_child;
#[cfg(target_os = "windows")]
pub mod windows_batch_review;
#[cfg(target_os = "windows")]
#[path = "../../src-tauri/src/file_clipboard_windows_read.rs"]
pub mod windows_clipboard_inspection;

pub mod appearance;
#[cfg(target_os = "linux")]
pub mod appearance_import_linux;
#[cfg(target_os = "linux")]
mod initial_profile_linux;
pub mod legacy_appearance;
#[cfg(target_os = "linux")]
pub mod legacy_appearance_linux;
pub mod legacy_pins;
#[cfg(target_os = "linux")]
pub mod appimage_desktop;
pub mod batch_rename;
#[cfg(target_os = "linux")]
pub mod checked_batch_rename;
pub mod copy_core;
#[cfg(target_os = "linux")]
pub mod copy_review;
#[cfg(target_os = "linux")]
pub mod group_transfer_review;
#[cfg(target_os = "linux")]
pub mod file_uri_offer;
#[cfg(target_os = "linux")]
#[path = "../../src-tauri/src/desktop_document_linux.rs"]
pub mod desktop_document_linux;
pub mod desktop_open;
pub mod desktop_terminal;
pub mod dock_placement;
pub mod dock_widths;
pub mod file_action_request;
#[cfg(feature = "ui")]
pub mod file_action_view;
pub mod file_activity;
pub mod folder_compare;
pub mod folder_tree;
pub mod folder_typeahead;
pub mod folder_usage;
pub mod folder_types;
pub mod folder_view;
pub mod list_columns;
#[cfg(target_os = "linux")]
mod gio_document_linux;
pub mod move_core;
pub mod named_workspaces;
pub mod navigation;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod new_folder;
#[cfg(target_os = "linux")]
#[path = "../../src-tauri/src/open_terminal_linux.rs"]
mod open_terminal_linux;
#[cfg(target_os = "windows")]
#[allow(dead_code, unexpected_cfgs)]
#[path = "../../src-tauri/src/open_terminal_windows.rs"]
mod open_terminal_windows;
#[cfg(any(target_os = "linux", target_os = "windows"))]
#[allow(dead_code)]
#[path = "../../src-tauri/src/operation_journal.rs"]
mod operation_journal;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/operation_linux_io.rs"]
mod operation_linux_io;
pub mod marquee;
pub mod measured_order;
pub mod pane_sizes;
pub mod pane_zoom;
pub mod thumbnail_jobs;
pub mod thumbnail_plan;
pub mod panes;
pub mod path_suggestions;
pub mod photo_crop;
pub mod photo_pixels;
pub mod photo_png;
mod profile;
#[cfg(target_os = "linux")]
pub mod checked_text_draft;
pub mod crumb_suffix;
pub mod quick_preview;
pub mod reorder;
pub mod session;
pub mod shortcut_keys;
pub mod shortcut_preferences;
pub mod sidebar;
#[cfg(target_os = "linux")]
pub mod sidebar_import_linux;
pub mod split_layout;
#[cfg(target_os = "linux")]
#[path = "../../src-tauri/src/terminal_linux_pty.rs"]
pub mod terminal_linux_pty;
#[cfg(target_os = "windows")]
#[path = "../../src-tauri/src/terminal_windows_pty.rs"]
pub mod terminal_windows_pty;
#[cfg(feature = "ui")]
pub mod draft_surface;
pub mod text_draft_buffer;
pub mod theme_palette;
#[cfg(target_os = "linux")]
pub mod trash_core;
mod visible_selection;
pub mod tag_catalog;
pub mod workspace;
#[allow(dead_code)]
#[path = "../../src-tauri/src/zip_directory.rs"]
mod zip_directory;

#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/zip_extract_checked.rs"]
mod zip_extract_checked;
#[cfg(target_os = "linux")]
pub mod zip_extract_member;
#[cfg(target_os = "linux")]
pub mod zip_create_single;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/zip_writer.rs"]
mod zip_writer;

// This model is an acceptance oracle only: no application route can call it.
#[cfg(test)]
mod foreground_refresh_model;
