//! Explicit document handoff to the system chooser, not shell command text.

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
