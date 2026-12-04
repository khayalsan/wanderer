//! Explicit, development-gated OS terminal launch for an existing Home folder.
//! No command text or arbitrary executable path is accepted from the webview.
use std::path::Path;

pub fn available() -> bool {
    if !cfg!(feature = "external-terminal-dev") { return false; }
    #[cfg(target_os = "windows")]
    { return true; }
    #[cfg(target_os = "linux")]
    { return false; } // Ubuntu 24.04's launcher may forward --dir as a command.
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { false }
}

pub fn open(home: &Path, requested: &Path) -> Result<(), String> {
    if !available() { return Err("Open in Terminal is unavailable in this build".into()); }
    let folder = crate::filesystem::scoped_path(home, requested)?;
    #[cfg(target_os = "windows")]
    {
        use std::{os::windows::{ffi::OsStringExt, process::CommandExt}, process::Command};
        use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
        let mut buffer = [0u16; 32768];
        let count = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if count == 0 || count >= buffer.len() { return Err("Windows system folder is unavailable".into()); }
        let executable = std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..count])).join("cmd.exe");
        // /D disables Command Processor AutoRun. No /C, /K, or shell-interpreted
        // path is passed; Windows chooses the configured host for this console.
        Command::new(executable).arg("/D").current_dir(folder)
            .creation_flags(0x0000_0010) // CREATE_NEW_CONSOLE
            .spawn().map_err(|_| "Windows could not open Command Prompt in this folder".to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        let _ = folder;
        return Err("Open in Terminal is unavailable for this Linux terminal configuration".into());
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { let _ = folder; Err("Open in Terminal is unavailable on this platform".into()) }
}
