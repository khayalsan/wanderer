//! One explicit Linux Bash PTY. This is never used by file actions.
use std::{collections::VecDeque, ffi::CString, fs::{self, File}, io::Read, os::fd::{AsRawFd, FromRawFd}, path::Path, sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Arc, Mutex}, thread};
use serde::Serialize;
use tauri::State;
use crate::{filesystem, workspace_paths_linux};

const QUEUE_LIMIT: usize = 256 * 1024;
const TAKE_LIMIT: usize = 16 * 1024;

#[derive(Default)]
struct Output { bytes: VecDeque<u8>, dropped: bool, ended: bool }
struct Session { id: u64, owner: String, child: libc::pid_t, master: File, output: Arc<Mutex<Output>>, stop: Arc<AtomicBool>, _activity: Arc<crate::safe_removal::Activity<'static>> }
#[derive(Default)]
pub struct TerminalState { next: AtomicU64, session: Mutex<Option<Session>> }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started { id: u64, shell: &'static str, cwd: String }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk { bytes: Vec<u8>, dropped: bool, ended: bool }

fn bash() -> Result<&'static str, String> {
    let path = Path::new("/bin/bash");
    let resolved = fs::canonicalize(path).map_err(|_| "Bash is not installed at /bin/bash")?;
    if !matches!(resolved.to_str(), Some("/bin/bash" | "/usr/bin/bash")) || !resolved.is_file() {
        return Err("Bash is unavailable at a trusted system path".into());
    }
    Ok("/bin/bash")
}

fn stop_session(session: Session) {
    session.stop.store(true, Ordering::Release);
    unsafe {
        // The shell is its own PTY session leader. HUP its process group, then reap it.
        libc::kill(-session.child, libc::SIGHUP);
        libc::kill(session.child, libc::SIGKILL);
        let mut status = 0;
        libc::waitpid(session.child, &mut status, 0);
    }
    drop(session.master);
}

impl TerminalState {
    pub fn close_owner(&self, owner: &str) {
        if let Ok(mut guard) = self.session.lock() {
            if guard.as_ref().is_some_and(|session| session.owner == owner) {
                if let Some(session) = guard.take() { stop_session(session); }
            }
        }
    }
}
impl Drop for TerminalState {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.session.lock() {
            if let Some(session) = guard.take() { stop_session(session); }
        }
    }
}

#[tauri::command]
pub fn terminal_start(window: tauri::Window, state: State<'_, TerminalState>, folder_path: String, prompt_token: String) -> Result<Started, String> {
    if !cfg!(feature = "dev-linux-terminal") { return Err("The Bash terminal is disabled in this build".into()); }
    if prompt_token.len() != 32 || !prompt_token.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("Invalid terminal prompt token".into());
    }
    let activity = Arc::new(crate::safe_removal::activity()?);
    let shell = bash()?;
    let home = filesystem::home()?;
    let requested = Path::new(&folder_path);
    let directory = workspace_paths_linux::directory(requested)?;
    let cwd = workspace_paths_linux::checked_path(&directory, requested)?;
    let dir_fd = directory.as_raw_fd();
    let executable = CString::new(shell).unwrap();
    let args = [CString::new("bash").unwrap(), CString::new("--noprofile").unwrap(), CString::new("--norc").unwrap(), CString::new("-i").unwrap()];
    let argv = [args[0].as_ptr(), args[1].as_ptr(), args[2].as_ptr(), args[3].as_ptr(), std::ptr::null()];
    // No inherited BASH_ENV, PROMPT_COMMAND, HISTFILE, or shell profile execution.
    // Bash executes this app-owned hook only at a primary prompt and restores
    // the previous command status. Don't export the hook to child shells.
    let prompt = CString::new(format!(
        "PROMPT_COMMAND=builtin export -n PROMPT_COMMAND; builtin printf '\\033]777;wanderer;{prompt_token}\\007'"
    )).map_err(|_| "Invalid terminal prompt token")?;
    let mut home_env = b"HOME=".to_vec();
    home_env.extend_from_slice(home.as_os_str().as_encoded_bytes());
    let vars = [CString::new(home_env).map_err(|_| "Home path is unavailable")?, CString::new("TERM=xterm-256color").unwrap(), CString::new("PATH=/usr/local/bin:/usr/bin:/bin").unwrap(), CString::new("LANG=C.UTF-8").unwrap(), CString::new("HISTFILE=/dev/null").unwrap(), prompt];
    let envp = [vars[0].as_ptr(), vars[1].as_ptr(), vars[2].as_ptr(), vars[3].as_ptr(), vars[4].as_ptr(), vars[5].as_ptr(), std::ptr::null()];
    let mut guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    if guard.is_some() { return Err("Close the current terminal first".into()); }
    let size = libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
    let mut fd = -1;
    let child = unsafe { libc::forkpty(&mut fd, std::ptr::null_mut(), std::ptr::null(), &size) };
    if child < 0 { return Err("Could not open a terminal".into()); }
    if child == 0 {
        // Only async-signal-safe libc calls after fork in the multithreaded Tauri process.
        unsafe {
            if libc::fchdir(dir_fd) != 0 { libc::_exit(126); }
            libc::execve(executable.as_ptr(), argv.as_ptr(), envp.as_ptr());
            libc::_exit(127);
        }
    }
    let master = unsafe { File::from_raw_fd(fd) };
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        unsafe { libc::kill(child, libc::SIGKILL); libc::waitpid(child, std::ptr::null_mut(), 0); }
        return Err("Could not configure terminal I/O".into());
    }
    let reader_fd = unsafe { libc::dup(master.as_raw_fd()) };
    if reader_fd < 0 {
        unsafe { libc::kill(child, libc::SIGKILL); libc::waitpid(child, std::ptr::null_mut(), 0); }
        return Err("Could not read terminal output".into());
    }
    let output = Arc::new(Mutex::new(Output::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let output_reader = output.clone();
    let stop_reader = stop.clone();
    let reader_activity = Arc::clone(&activity);
    let reader = thread::Builder::new().name("wanderer-terminal-reader".into()).spawn(move || {
        let _activity = reader_activity;
        let mut reader = unsafe { File::from_raw_fd(reader_fd) };
        let mut buf = [0u8; 4096];
        while !stop_reader.load(Ordering::Acquire) {
            let mut poll = libc::pollfd { fd: reader.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if unsafe { libc::poll(&mut poll, 1, 100) } <= 0 { continue; }
            match reader.read(&mut buf) {
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock || error.kind() == std::io::ErrorKind::Interrupted => continue,
                Ok(0) | Err(_) => break,
                Ok(count) => if let Ok(mut queue) = output_reader.lock() {
                    for byte in &buf[..count] {
                        if queue.bytes.len() == QUEUE_LIMIT { queue.bytes.pop_front(); queue.dropped = true; }
                        queue.bytes.push_back(*byte);
                    }
                },
            }
        }
        if let Ok(mut queue) = output_reader.lock() { queue.ended = true; }
    });
    if reader.is_err() {
        unsafe { libc::kill(child, libc::SIGKILL); libc::waitpid(child, std::ptr::null_mut(), 0); }
        return Err("Could not start terminal output reader".into());
    }
    let id = state.next.fetch_add(1, Ordering::Relaxed) + 1;
    *guard = Some(Session { id, owner: window.label().into(), child, master, output, stop, _activity: activity });
    Ok(Started { id, shell, cwd: cwd.to_string_lossy().into_owned() })
}

#[tauri::command]
pub fn terminal_input(window: tauri::Window, state: State<'_, TerminalState>, id: u64, bytes: Vec<u8>) -> Result<(), String> {
    if bytes.len() > 4096 { return Err("Terminal input is too long".into()); }
    let guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    let session = guard.as_ref().filter(|session| session.id == id && session.owner == window.label()).ok_or("Terminal is closed")?;
    let written = unsafe { libc::write(session.master.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
    if written < 0 || written as usize != bytes.len() { return Err("Terminal input could not be sent".into()); }
    Ok(())
}

#[tauri::command]
pub fn terminal_resize(window: tauri::Window, state: State<'_, TerminalState>, id: u64, cols: u16, rows: u16) -> Result<(), String> {
    if !(20..=300).contains(&cols) || !(5..=100).contains(&rows) { return Err("Terminal size is unavailable".into()); }
    let guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    let session = guard.as_ref().filter(|session| session.id == id && session.owner == window.label()).ok_or("Terminal is closed")?;
    let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    if unsafe { libc::ioctl(session.master.as_raw_fd(), libc::TIOCSWINSZ, &size) } < 0 { return Err("Terminal could not be resized".into()); }
    Ok(())
}

#[tauri::command]
pub fn terminal_take_output(window: tauri::Window, state: State<'_, TerminalState>, id: u64) -> Result<Chunk, String> {
    let guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    let session = guard.as_ref().filter(|session| session.id == id && session.owner == window.label()).ok_or("Terminal is closed")?;
    let mut queue = session.output.lock().map_err(|_| "Terminal output is unavailable")?;
    let count = queue.bytes.len().min(TAKE_LIMIT);
    let bytes = queue.bytes.drain(..count).collect();
    let dropped = std::mem::take(&mut queue.dropped);
    Ok(Chunk { bytes, dropped, ended: queue.ended && queue.bytes.is_empty() })
}

#[tauri::command]
pub fn terminal_close(window: tauri::Window, state: State<'_, TerminalState>, id: u64) -> Result<(), String> {
    let mut guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    if guard.as_ref().is_some_and(|session| session.id == id && session.owner == window.label()) {
        if let Some(session) = guard.take() { stop_session(session); }
    }
    Ok(())
}
