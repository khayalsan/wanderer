//! Checked, explicit handoff to Windows default applications or its chooser.

#[cfg(target_os = "windows")]
pub fn supports(path: &std::path::Path) -> bool {
    crate::desktop_open_windows::can_open_with(path)
}

#[cfg(target_os = "windows")]
pub fn open_with(path: &std::path::Path, owner: isize) -> Result<(), String> {
    crate::desktop_open_windows::open_file_with(path, owner)
}

#[cfg(not(target_os = "windows"))]
pub fn supports(_: &std::path::Path) -> bool {
    false
}

/// Classify a possible document without opening it. The native entry point
/// will independently re-check the selected path and exact file.
#[cfg(target_os = "windows")]
pub fn supports_default_document(path: &std::path::Path) -> bool {
    crate::desktop_open_windows::can_open_default_document(path)
}

/// Open a checked document with its existing default app. Call on an
/// explicit user action from a background worker, not while browsing.
#[cfg(target_os = "windows")]
pub fn open_default_document(path: &std::path::Path) -> Result<(), String> {
    crate::desktop_open_windows::open_default_document(path)
}
