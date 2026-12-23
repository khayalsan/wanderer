//! Checked, explicit platform document handoffs.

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

/// Lexical hint only; the worker must still run the full document guard.
#[cfg(target_os = "linux")]
pub fn supports_linux_default(path: &std::path::Path) -> bool {
    path.is_absolute()
        && !["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| path.starts_with(root))
        && path.to_str().is_some_and(|name| !name.contains('\0'))
        && !crate::desktop_document_linux::is_program_extension(path)
}

/// Explicit Linux default-app handoff. This reads only through the shared
/// checked document guard. Call on a worker after the user chooses Open.
#[cfg(target_os = "linux")]
pub fn open_default_document(path: &std::path::Path) -> Result<(), String> {
    crate::gio_document_linux::open(path)
}

/// Preview-only PDF policy. The ordinary Linux Open entry point is unchanged.
#[cfg(target_os = "linux")]
pub fn open_preview_pdf(path: &std::path::Path, size: u64, modified: u64) -> Result<(), String> {
    crate::gio_document_linux::open_preview_pdf(path, size, modified)
}

#[cfg(target_os = "linux")]
pub use crate::gio_document_linux::registered_apps::{
    LinuxAppChoice, LinuxOpenWithReview, review_linux_open_with,
};
