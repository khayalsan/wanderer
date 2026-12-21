//! Thin WebView adapter for the explicitly opened Windows terminal.
use crate::terminal_windows_pty::{Chunk, Started};
pub use crate::terminal_windows_pty::{TerminalState, available};
use std::path::Path;
use tauri::State;

#[tauri::command]
pub fn terminal_start(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    folder_path: String,
    prompt_token: Option<String>,
    shell: Option<String>,
    initial_cols: Option<u16>,
    initial_rows: Option<u16>,
) -> Result<Started, String> {
    state.start(
        window.label(),
        Path::new(&folder_path),
        prompt_token.as_deref(),
        shell.as_deref(),
        initial_cols,
        initial_rows,
    )
}

#[tauri::command]
pub fn terminal_input(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    id: u64,
    bytes: Vec<u8>,
) -> Result<(), String> {
    state.input(window.label(), id, bytes)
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
pub async fn terminal_close(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    id: u64,
) -> Result<(), String> {
    if let Some(session) = state.detach(window.label(), id)? {
        tauri::async_runtime::spawn_blocking(move || drop(session))
            .await
            .map_err(|_| "Terminal cleanup failed")?;
    }
    Ok(())
}
