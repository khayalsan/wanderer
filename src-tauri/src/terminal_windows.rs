//! Explicit Git Bash or Windows PowerShell in one contained ConPTY session.
use std::{collections::VecDeque, ffi::{c_void, OsStr}, fs::{self, File, OpenOptions}, mem::size_of, os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle}, path::{Path, PathBuf}, ptr::{null, null_mut}, sync::{atomic::{AtomicBool, AtomicU64, Ordering}, mpsc::{self, SyncSender, TrySendError}, Arc, Mutex}, thread::{self, JoinHandle}};
use serde::{Deserialize, Serialize};
use tauri::State;
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, HANDLE, WAIT_OBJECT_0},
    Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, GetFileInformationByHandle, GetFinalPathNameByHandleW, ReadFile, WriteFile},
    System::{
        Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON},
        IO::CancelSynchronousIo,
        JobObjects::{AssignProcessToJobObject, CreateJobObjectW, SetInformationJobObject, TerminateJobObject, JobObjectExtendedLimitInformation, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE},
        Pipes::CreatePipe,
        SystemInformation::GetSystemDirectoryW,
        Threading::{CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList, ResumeThread, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTUPINFOEXW},
    },
};
use crate::{filesystem, open_terminal_windows};

// Git for Windows’ bin\bash.exe is a launcher with its own console-routing logic.
// Attach the actual, checked shell directly to our ConPTY instead.
const GIT_BASH: &str = r"C:\Program Files\Git\usr\bin\bash.exe";
const GIT_CMD_DIR: &str = r"C:\Program Files\Git\cmd";
#[derive(Clone, Copy)]
enum Shell { GitBash, WindowsPowerShell }
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShellPreference { Auto, GitBash, WindowsPowerShell }
impl Shell {
    fn label(self) -> &'static str { match self { Self::GitBash => "Git Bash", Self::WindowsPowerShell => "Windows PowerShell" } }
}
const OUTPUT_LIMIT: usize = 256 * 1024;
const TAKE_LIMIT: usize = 16 * 1024;
const INPUT_CHUNKS: usize = 16; // At most 64 KiB queued with the per-call limit.

struct Handle(HANDLE);
// Kernel handles are process-wide values; ownership, not thread affinity,
// determines when CloseHandle may run.
unsafe impl Send for Handle {}
impl Handle {
    fn new(raw: HANDLE) -> Result<Self, String> {
        if raw.is_null() || raw as isize == -1 { Err("Windows terminal handle is unavailable".into()) } else { Ok(Self(raw)) }
    }
    fn raw(&self) -> HANDLE { self.0 }
}
impl Drop for Handle { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }

struct Pseudo(HPCON);
impl Drop for Pseudo { fn drop(&mut self) { unsafe { ClosePseudoConsole(self.0); } } }

struct Attributes { _storage: Vec<usize>, list: *mut c_void }
impl Attributes {
    fn new(pseudo: HPCON) -> Result<Self, String> {
        let mut needed = 0usize;
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut needed); }
        if needed == 0 { return Err("ConPTY process attributes are unavailable".into()); }
        let mut storage = vec![0usize; needed.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast::<c_void>();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut needed) } == 0 {
            return Err("ConPTY process attributes could not be initialized".into());
        }
        let attributes = Self { _storage: storage, list };
        if unsafe { UpdateProcThreadAttribute(attributes.list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            pseudo as *const c_void, size_of::<HPCON>(), null_mut(), null()) } == 0 {
            return Err("ConPTY could not be attached to Bash".into());
        }
        Ok(attributes)
    }
}
impl Drop for Attributes { fn drop(&mut self) { unsafe { DeleteProcThreadAttributeList(self.list); } } }

#[derive(Default)]
struct Output { bytes: VecDeque<u8>, dropped: bool, ended: bool }

struct Session {
    id: u64,
    owner: String,
    pseudo: Option<Pseudo>,
    // These ConPTY-side copies must close after CreateProcess, or before any
    // failure cleanup, so the output reader can observe a broken pipe.
    console_input: Option<Handle>,
    console_output: Option<Handle>,
    input_pipe: Option<Handle>,
    input_closed: Arc<AtomicBool>,
    sender: Option<SyncSender<Vec<u8>>>,
    writer: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
    closer: Option<JoinHandle<()>>,
    output: Arc<Mutex<Output>>,
    job: Option<Handle>,
    job_assigned: bool,
    process: Option<Handle>,
    thread: Option<Handle>,
}

impl Session {
    fn begin_close(&mut self) {
        // Kill the whole job, including descendants, before releasing ConPTY.
        // A child never resumes until it has joined this no-breakaway job.
        if self.job_assigned {
            if let Some(job) = &self.job { unsafe { TerminateJobObject(job.raw(), 1); } }
        } else if let Some(process) = &self.process { unsafe { TerminateProcess(process.raw(), 1); } }
        // Closing the only job handle also enforces KILL_ON_JOB_CLOSE if the
        // explicit termination request could not complete.
        self.job.take();
        self.thread.take();
        self.sender.take();
        self.input_pipe.take();
        self.console_input.take();
        self.console_output.take();
        if let Some(writer) = &self.writer { unsafe { CancelSynchronousIo(writer.as_raw_handle()); } }
        // The output reader remains active while ClosePseudoConsole runs. On
        // pre-24H2 Windows, closing without a draining reader can deadlock.
        if let Some(pseudo) = self.pseudo.take() {
            // Keep draining even after the shell exits: an open HPCON can
            // keep the output pipe alive indefinitely.
            self.closer = thread::Builder::new().name("wanderer-conpty-close".into())
                .spawn(move || drop(pseudo)).ok();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.begin_close();
        if let Some(closer) = self.closer.take() { let _ = closer.join(); }
        if let Some(writer) = self.writer.take() { let _ = writer.join(); }
        if let Some(reader) = self.reader.take() { let _ = reader.join(); }
    }
}

#[derive(Default)]
pub struct TerminalState { next: AtomicU64, session: Mutex<Option<Session>>, closing: Arc<AtomicBool> }
impl TerminalState {
    pub fn close_owner(&self, owner: &str) {
        if let Ok(mut guard) = self.session.lock() {
            if guard.as_ref().is_some_and(|session| session.owner == owner) { guard.take(); }
        }
    }
}
impl Drop for TerminalState { fn drop(&mut self) { if let Ok(mut guard) = self.session.lock() { guard.take(); } } }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started { id: u64, shell: &'static str, cwd: String }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    bytes: Vec<u8>, dropped: bool, ended: bool, process_exited: bool, exit_code: Option<u32>,
    input_open: bool, output_open: bool,
}

fn wide(value: &OsStr) -> Vec<u16> { value.encode_wide().chain(std::iter::once(0)).collect() }

fn checked_executable(path: PathBuf, allow_system_hard_links: bool) -> Result<(PathBuf, File, Vec<File>), String> {
    let parent = path.parent().ok_or("Terminal installation is unavailable")?;
    let held = open_terminal_windows::hold_path(parent)?;
    let executable = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path).map_err(|_| "Terminal executable is unavailable at its fixed location")?;
    let attributes = executable.metadata().map_err(|_| "Terminal executable is unavailable")?.file_attributes();
    if attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
        return Err("Terminal executable must be a regular file, not a link".into());
    }
    let mut identity = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(executable.as_raw_handle(), &mut identity) } == 0
        || identity.nNumberOfLinks == 0 || (!allow_system_hard_links && identity.nNumberOfLinks != 1) {
        return Err("Terminal executable identity is unavailable".into());
    }
    let mut final_path = [0u16; 32768];
    let length = unsafe { GetFinalPathNameByHandleW(executable.as_raw_handle(), final_path.as_mut_ptr(), final_path.len() as u32, 0) } as usize;
    if length == 0 || length >= final_path.len() { return Err("Terminal executable path is unavailable".into()); }
    let expected = fs::canonicalize(&path).map_err(|_| "Terminal executable changed")?;
    if !String::from_utf16_lossy(&final_path[..length]).eq_ignore_ascii_case(&expected.to_string_lossy()) {
        return Err("Terminal executable changed".into());
    }
    Ok((path, executable, held))
}

type CheckedShell = (Shell, PathBuf, File, Vec<File>);

fn checked_git_bash() -> Result<CheckedShell, String> {
    let (path, executable, held) = checked_executable(PathBuf::from(GIT_BASH), false)
        .map_err(|error| format!("Git Bash is unavailable: {error}"))?;
    Ok((Shell::GitBash, path, executable, held))
}

fn checked_powershell() -> Result<CheckedShell, String> {
    let path = system_directory()?.join("WindowsPowerShell").join("v1.0").join("powershell.exe");
    // Windows servicing can hard-link system binaries to WinSxS. Trust only
    // this exact checked system path; the held, share-read executable handle
    // excludes writable or deletable opens of the same file through any alias.
    let (path, executable, held) = checked_executable(path, true)
        .map_err(|error| format!("Windows PowerShell is unavailable: {error}"))?;
    Ok((Shell::WindowsPowerShell, path, executable, held))
}

fn checked_shell(preference: ShellPreference) -> Result<CheckedShell, String> {
    match preference {
        ShellPreference::GitBash => checked_git_bash(),
        ShellPreference::WindowsPowerShell => checked_powershell(),
        // Git Bash can open without usable input on some Windows setups.
        // Fall back only during executable selection, never after startup.
        ShellPreference::Auto => checked_powershell().or_else(|powershell_error| {
            checked_git_bash().map_err(|bash_error| format!("{powershell_error}. {bash_error}"))
        }),
    }
}

pub fn available() -> bool { cfg!(debug_assertions) && checked_shell(ShellPreference::Auto).is_ok() }

fn system_directory() -> Result<PathBuf, String> {
    let mut buffer = [0u16; 32768];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() { return Err("Windows system directory is unavailable".into()); }
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer[..length])))
}

fn environment(home: &Path, system: &Path, shell: Shell) -> Result<Vec<u16>, String> {
    let home = home.to_str().ok_or("Home path is unavailable")?;
    let system = system.to_str().ok_or("Windows system directory is unavailable")?;
    let root = Path::new(system).parent().and_then(Path::to_str).ok_or("Windows installation directory is unavailable")?;
    // An explicit small environment excludes BASH_ENV, ENV, PROMPT_COMMAND,
    // inherited PATH hooks. Git Bash history is disabled before user input;
    // PowerShell may apply its own history behavior after the user types.
    let mut values = vec![format!("HOME={home}"), format!("USERPROFILE={home}"), format!("SystemRoot={root}"), "TERM=xterm-256color".into()];
    match shell {
        Shell::GitBash => {
            // cmd/git.exe picks the native Git binary for this installation.
            // Its location stays stable across the MINGW64-to-UCRT64 change.
            values.extend(["HISTFILE=/dev/null".into(), "HISTSIZE=0".into(), "MSYSTEM=MINGW64".into(),
                format!("PATH={GIT_CMD_DIR};C:\\Program Files\\Git\\mingw64\\bin;C:\\Program Files\\Git\\usr\\bin;C:\\Program Files\\Git\\bin;{system}")]);
        }
        Shell::WindowsPowerShell => {
            // Expose the stable Git launcher without inheriting PATH or adding
            // Git's internal DLL directories to this native shell.
            let git_launcher = Path::new(GIT_CMD_DIR).join("git.exe");
            let path = if checked_executable(git_launcher, true).is_ok() {
                format!("{system};{GIT_CMD_DIR}")
            } else {
                system.to_owned()
            };
            values.extend([format!("PATH={path}"), "PATHEXT=.COM;.EXE;.BAT;.CMD".into()]);
        }
    }
    values.sort_unstable_by_key(|value| value.to_ascii_lowercase());
    let mut block = Vec::new();
    for value in values {
        if value.encode_utf16().any(|unit| unit == 0) { return Err("Terminal environment is unavailable".into()); }
        block.extend(value.encode_utf16()); block.push(0);
    }
    block.push(0);
    Ok(block)
}

fn pipe() -> Result<(Handle, Handle), String> {
    let mut read = null_mut(); let mut write = null_mut();
    if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 { return Err("ConPTY pipe could not be created".into()); }
    Ok((Handle::new(read)?, Handle::new(write)?))
}

fn reader(pipe: Handle, output: Arc<Mutex<Output>>) {
    let mut bytes = [0u8; 4096];
    loop {
        let mut count = 0u32;
        if unsafe { ReadFile(pipe.raw(), bytes.as_mut_ptr(), bytes.len() as u32, &mut count, null_mut()) } == 0 || count == 0 { break; }
        if let Ok(mut queue) = output.lock() {
            for byte in &bytes[..count as usize] {
                if queue.bytes.len() == OUTPUT_LIMIT { queue.bytes.pop_front(); queue.dropped = true; }
                queue.bytes.push_back(*byte);
            }
        }
    }
    if let Ok(mut queue) = output.lock() { queue.ended = true; }
}

fn writer(pipe: Handle, rx: mpsc::Receiver<Vec<u8>>) {
    while let Ok(bytes) = rx.recv() {
        let mut offset = 0usize;
        while offset < bytes.len() {
            let mut count = 0u32;
            if unsafe { WriteFile(pipe.raw(), bytes[offset..].as_ptr(), (bytes.len() - offset) as u32, &mut count, null_mut()) } == 0 || count == 0 { return; }
            offset += count as usize;
        }
    }
}

fn new_job() -> Result<Handle, String> {
    let job = Handle::new(unsafe { CreateJobObjectW(null(), null()) })?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe { SetInformationJobObject(job.raw(), JobObjectExtendedLimitInformation,
        (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) } == 0 {
        return Err("Bash process containment is unavailable".into());
    }
    Ok(job)
}

#[tauri::command]
pub fn terminal_start(
    window: tauri::Window,
    state: State<'_, TerminalState>,
    preference: Option<ShellPreference>,
    initial_cols: Option<u16>,
    initial_rows: Option<u16>,
) -> Result<Started, String> {
    if !cfg!(debug_assertions) { return Err("Windows terminal is available only in a dev build".into()); }
    let mut guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    if guard.is_some() || state.closing.load(Ordering::Acquire) { return Err("Close the current terminal first".into()); }
    let home = filesystem::home()?;
    let _cwd = open_terminal_windows::hold_home_folder(&home, &home)?;
    // MSYS reads the Win32 startup directory before converting it to POSIX.
    // Give either shell ordinary DOS spelling only when it still resolves to
    // the exact held Home directory, and keep HOME/USERPROFILE consistent.
    let cwd_path = home.to_str().and_then(|path| path.strip_prefix(r"\\?\")).map(Path::new)
        .filter(|path| path.as_os_str().encode_wide().count() < 260
            && fs::canonicalize(path).is_ok_and(|resolved| resolved == home))
        .unwrap_or(home.as_path());
    let (shell, executable_path, _executable, _installation) = checked_shell(preference.unwrap_or(ShellPreference::Auto))?;
    let system = system_directory()?;
    let env = environment(cwd_path, &system, shell)?;
    let (input_read, input_write) = pipe()?;
    let (output_read, output_write) = pipe()?;
    let mut pseudo = 0isize;
    let dimensions = COORD {
        X: initial_cols.unwrap_or(80).clamp(20, 300) as i16,
        Y: initial_rows.unwrap_or(24).clamp(5, 100) as i16,
    };
    let result = unsafe { CreatePseudoConsole(dimensions, input_read.raw(), output_write.raw(), 0, &mut pseudo) };
    if result < 0 || pseudo == 0 {
        return Err(format!("Windows could not create the pseudoconsole (0x{:08x})", result as u32));
    }
    let pseudo = Pseudo(pseudo);
    let output = Arc::new(Mutex::new(Output::default()));
    let output_reader = output.clone();
    let reader = thread::Builder::new().name("wanderer-conpty-output".into())
        .spawn(move || reader(output_read, output_reader)).map_err(|_| "ConPTY output reader could not start")?;
    let id = state.next.fetch_add(1, Ordering::Relaxed) + 1;
    let mut session = Session { id, owner: window.label().into(), pseudo: Some(pseudo), console_input: Some(input_read), console_output: Some(output_write), input_pipe: Some(input_write), input_closed: Arc::new(AtomicBool::new(false)), sender: None, writer: None, reader: Some(reader), closer: None, output, job: None, job_assigned: false, process: None, thread: None };
    let attributes = Attributes::new(session.pseudo.as_ref().unwrap().0)?;
    session.job = Some(new_job()?);
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attributes.list;
    let command = match shell {
        Shell::GitBash => format!("\"{}\" --noprofile --norc -i", GIT_BASH),
        Shell::WindowsPowerShell => "powershell.exe -NoLogo -NoProfile".into(),
    };
    let mut command = wide(OsStr::new(command.as_str()));
    let application = wide(executable_path.as_os_str());
    let cwd = wide(cwd_path.as_os_str());
    let mut process = PROCESS_INFORMATION::default();
    let created = unsafe { CreateProcessW(application.as_ptr(), command.as_mut_ptr(), null(), null(), 0,
        CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
        env.as_ptr().cast(), cwd.as_ptr(), &startup.StartupInfo, &mut process) };
    if created == 0 {
        let error = unsafe { GetLastError() };
        return Err(format!("{} could not start in ConPTY (Windows error {error})", shell.label()));
    }
    session.console_input.take(); session.console_output.take();
    session.process = Some(Handle::new(process.hProcess)?);
    session.thread = Some(Handle::new(process.hThread)?);
    if unsafe { AssignProcessToJobObject(session.job.as_ref().unwrap().raw(), session.process.as_ref().unwrap().raw()) } == 0 {
        return Err(format!("{} could not enter a contained process job", shell.label()));
    }
    session.job_assigned = true;
    let (sender, receiver) = mpsc::sync_channel(INPUT_CHUNKS);
    let input = session.input_pipe.take().unwrap();
    let input_closed = session.input_closed.clone();
    let writer = thread::Builder::new().name("wanderer-conpty-input".into())
        .spawn(move || {
            writer(input, receiver);
            input_closed.store(true, Ordering::Release);
        }).map_err(|_| "ConPTY input writer could not start")?;
    session.sender = Some(sender); session.writer = Some(writer);
    if unsafe { ResumeThread(session.thread.as_ref().unwrap().raw()) } == u32::MAX {
        return Err(format!("{} could not resume in its contained job", shell.label()));
    }
    session.thread.take();
    *guard = Some(session);
    Ok(Started { id, shell: shell.label(), cwd: cwd_path.to_string_lossy().into_owned() })
}

#[tauri::command]
pub fn terminal_input(window: tauri::Window, state: State<'_, TerminalState>, id: u64, bytes: Vec<u8>) -> Result<(), String> {
    if bytes.len() > 4096 { return Err("Terminal input is too long".into()); }
    let guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    let session = guard.as_ref().filter(|session| session.id == id && session.owner == window.label()).ok_or("Terminal is closed")?;
    match session.sender.as_ref().ok_or("Terminal is closed")?.try_send(bytes) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err("Terminal input is busy".into()),
        Err(TrySendError::Disconnected(_)) => Err("Terminal input has closed".into()),
    }
}

#[tauri::command]
pub fn terminal_resize(window: tauri::Window, state: State<'_, TerminalState>, id: u64, cols: u16, rows: u16) -> Result<(), String> {
    if !(20..=300).contains(&cols) || !(5..=100).contains(&rows) { return Err("Terminal size is unavailable".into()); }
    let guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    let session = guard.as_ref().filter(|session| session.id == id && session.owner == window.label()).ok_or("Terminal is closed")?;
    if unsafe { ResizePseudoConsole(session.pseudo.as_ref().ok_or("Terminal is closed")?.0, COORD { X: cols as i16, Y: rows as i16 }) } < 0 {
        return Err("Terminal could not be resized".into());
    }
    Ok(())
}

#[tauri::command]
pub fn terminal_take_output(window: tauri::Window, state: State<'_, TerminalState>, id: u64) -> Result<Chunk, String> {
    let mut guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
    let session = guard.as_mut().filter(|session| session.id == id && session.owner == window.label()).ok_or("Terminal is closed")?;
    let exited = session.process.as_ref().filter(|process| unsafe { WaitForSingleObject(process.raw(), 0) } == WAIT_OBJECT_0);
    let process_exited = exited.is_some();
    let exit_code = exited.and_then(|process| {
        let mut code = 0;
        (unsafe { GetExitCodeProcess(process.raw(), &mut code) } != 0).then_some(code)
    });
    // Never request ConPTY close while holding the output mutex. The reader
    // must continue draining until ClosePseudoConsole can finish.
    if process_exited && session.pseudo.is_some() { session.begin_close(); }
    let mut output = session.output.lock().map_err(|_| "Terminal output is unavailable")?;
    let count = output.bytes.len().min(TAKE_LIMIT);
    let bytes = output.bytes.drain(..count).collect();
    let dropped = std::mem::take(&mut output.dropped);
    Ok(Chunk {
        bytes, dropped, ended: process_exited && output.ended && output.bytes.is_empty(), process_exited, exit_code,
        input_open: session.sender.is_some() && !session.input_closed.load(Ordering::Acquire),
        output_open: !output.ended,
    })
}

#[tauri::command]
pub async fn terminal_close(window: tauri::Window, state: State<'_, TerminalState>, id: u64) -> Result<(), String> {
    let session = {
        let mut guard = state.session.lock().map_err(|_| "Terminal is unavailable")?;
        if guard.as_ref().is_some_and(|session| session.id == id && session.owner == window.label()) {
            state.closing.store(true, Ordering::Release);
            guard.take()
        } else { None }
    };
    if let Some(session) = session {
        let closing = state.closing.clone();
        tauri::async_runtime::spawn_blocking(move || {
            drop(session);
            closing.store(false, Ordering::Release);
        }).await.map_err(|_| "Terminal cleanup failed")?;
    }
    Ok(())
}
