//! Thin WebView adapter for the explicitly opened Linux terminal.
pub use crate::terminal_linux_pty::TerminalState;
use crate::{
    filesystem,
    terminal_linux_pty::{Chunk, Started},
};
use std::path::Path;
use tauri::State;

#[tauri::command]
pub fn terminal_start(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    folder_path: String,
    prompt_token: String,
) -> Result<Started, String> {
    if !cfg!(feature = "dev-linux-terminal") {
        return Err("The Bash terminal is disabled in this build".into());
    }
    state.start(
        window.label(),
        Path::new(&folder_path),
        &filesystem::home()?,
        &prompt_token,
    )
}

#[tauri::command]
pub fn terminal_input(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    id: u64,
    bytes: Vec<u8>,
) -> Result<(), String> {
    state.input(window.label(), id, &bytes)
}

#[tauri::command]
pub fn terminal_resize(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    id: u64,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    state.resize(window.label(), id, cols, rows)
}

#[tauri::command]
pub fn terminal_take_output(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    id: u64,
) -> Result<Chunk, String> {
    state.take_output(window.label(), id)
}

#[tauri::command]
pub fn terminal_close(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    id: u64,
) -> Result<(), String> {
    state.close(window.label(), id)
}
