//! Windows console shells in one contained ConPTY session.
use crate::{filesystem, open_terminal_windows, workspace_paths_windows};
use serde::Serialize;
use std::{
    collections::VecDeque,
    ffi::{OsStr, c_void},
    fs::{self, File, OpenOptions},
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, HANDLE, WAIT_OBJECT_0},
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ,
        GetDriveTypeW, GetFileInformationByHandle, GetFinalPathNameByHandleW,
        GetVolumeNameForVolumeMountPointW, ReadFile, WriteFile,
    },
    System::{
        Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole},
        IO::CancelSynchronousIo,
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        Pipes::CreatePipe,
        SystemInformation::GetSystemDirectoryW,
        Threading::{
            CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
            InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
            PROCESS_INFORMATION, ResumeThread, STARTUPINFOEXW, TerminateProcess,
            UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

const GIT_CMD_DIR: &str = r"C:\Program Files\Git\cmd";
// CMD ignores inherited values larger than 8191 characters. Keep PATH
// usable for CMD and Windows launchers (including those run from PowerShell).
const MAX_PATH_ENTRY_UNITS: usize = 8191;
const MAX_ENV_BLOCK_UNITS: usize = 32_767;
const OUTPUT_LIMIT: usize = 256 * 1024;
const TAKE_LIMIT: usize = 16 * 1024;
const INPUT_CHUNKS: usize = 16; // At most 64 KiB queued with the per-call limit.

struct Handle(HANDLE);
// Kernel handles are process-wide values; ownership, not thread affinity,
// determines when CloseHandle may run.
unsafe impl Send for Handle {}
impl Handle {
    fn new(raw: HANDLE) -> Result<Self, String> {
        if raw.is_null() || raw as isize == -1 {
            Err("Windows terminal handle is unavailable".into())
        } else {
            Ok(Self(raw))
        }
    }
    fn raw(&self) -> HANDLE {
        self.0
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct Pseudo(HPCON);
impl Drop for Pseudo {
    fn drop(&mut self) {
        unsafe {
            ClosePseudoConsole(self.0);
        }
    }
}

struct Attributes {
    _storage: Vec<usize>,
    list: *mut c_void,
}
impl Attributes {
    fn new(pseudo: HPCON) -> Result<Self, String> {
        let mut needed = 0usize;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut needed);
        }
        if needed == 0 {
            return Err("ConPTY process attributes are unavailable".into());
        }
        let mut storage = vec![0usize; needed.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast::<c_void>();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut needed) } == 0 {
            return Err("ConPTY process attributes could not be initialized".into());
        }
        let attributes = Self {
            _storage: storage,
            list,
        };
        if unsafe {
            UpdateProcThreadAttribute(
                attributes.list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                pseudo as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        } == 0
        {
            return Err("ConPTY could not be attached to the terminal shell".into());
        }
        Ok(attributes)
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.list);
        }
    }
}

#[derive(Default)]
struct Output {
    bytes: VecDeque<u8>,
    dropped: bool,
    ended: bool,
}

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
            if let Some(job) = &self.job {
                unsafe {
                    TerminateJobObject(job.raw(), 1);
                }
            }
        } else if let Some(process) = &self.process {
            unsafe {
                TerminateProcess(process.raw(), 1);
            }
        }
        // Closing the only job handle also enforces KILL_ON_JOB_CLOSE if the
        // explicit termination request could not complete.
        self.job.take();
        self.thread.take();
        self.sender.take();
        self.input_pipe.take();
        self.console_input.take();
        self.console_output.take();
        if let Some(writer) = &self.writer {
            unsafe {
                CancelSynchronousIo(writer.as_raw_handle());
            }
        }
        // The output reader remains active while ClosePseudoConsole runs. On
        // pre-24H2 Windows, closing without a draining reader can deadlock.
        if let Some(pseudo) = self.pseudo.take() {
            // Keep draining even after the shell exits: an open HPCON can
            // keep the output pipe alive indefinitely.
            self.closer = thread::Builder::new()
                .name("wanderer-conpty-close".into())
                .spawn(move || drop(pseudo))
                .ok();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.begin_close();
        if let Some(closer) = self.closer.take() {
            let _ = closer.join();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[derive(Default)]
pub struct TerminalState {
    next: AtomicU64,
    session: Mutex<Option<Session>>,
    closing: Arc<AtomicBool>,
}
impl TerminalState {
    pub fn close_owner(&self, owner: &str) {
        if let Ok(mut guard) = self.session.lock() {
            if guard.as_ref().is_some_and(|session| session.owner == owner) {
                guard.take();
            }
        }
    }
}
impl Drop for TerminalState {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.session.lock() {
            guard.take();
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    id: u64,
    shell: &'static str,
    cwd: String,
}
impl Started {
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn shell(&self) -> &'static str {
        self.shell
    }
    pub fn cwd(&self) -> &str {
        &self.cwd
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    bytes: Vec<u8>,
    dropped: bool,
    ended: bool,
    process_exited: bool,
    exit_code: Option<u32>,
    input_open: bool,
    output_open: bool,
}
impl Chunk {
    pub fn exit_code(&self) -> Option<u32> {
        self.exit_code
    }
    pub fn input_open(&self) -> bool {
        self.input_open
    }
    pub fn process_exited(&self) -> bool {
        self.process_exited
    }
    pub fn into_parts(self) -> (Vec<u8>, bool, bool) {
        (self.bytes, self.dropped, self.ended)
    }
}

// Detaching and dropping are separate so a UI can run teardown off its event
// thread without letting a new child start while the old job is still alive.
pub(crate) struct ClosingSession {
    session: Option<Session>,
    closing: Arc<AtomicBool>,
}

impl Drop for ClosingSession {
    fn drop(&mut self) {
        drop(self.session.take());
        self.closing.store(false, Ordering::Release);
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn checked_executable(
    path: PathBuf,
    allow_system_hard_links: bool,
) -> Result<(PathBuf, File, Vec<File>), String> {
    let parent = path
        .parent()
        .ok_or("Terminal installation is unavailable")?;
    let held = open_terminal_windows::hold_path(parent)?;
    let executable = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)
        .map_err(|_| "Terminal executable is unavailable at its fixed location")?;
    let attributes = executable
        .metadata()
        .map_err(|_| "Terminal executable is unavailable")?
        .file_attributes();
    if attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
        return Err("Terminal executable must be a regular file, not a link".into());
    }
    let mut identity = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(executable.as_raw_handle(), &mut identity) } == 0
        || identity.nNumberOfLinks == 0
        || (!allow_system_hard_links && identity.nNumberOfLinks != 1)
    {
        return Err("Terminal executable identity is unavailable".into());
    }
    let mut final_path = [0u16; 32768];
    let length = unsafe {
        GetFinalPathNameByHandleW(
            executable.as_raw_handle(),
            final_path.as_mut_ptr(),
            final_path.len() as u32,
            0,
        )
    } as usize;
    if length == 0 || length >= final_path.len() {
        return Err("Terminal executable path is unavailable".into());
    }
    let expected = fs::canonicalize(&path).map_err(|_| "Terminal executable changed")?;
    if !String::from_utf16_lossy(&final_path[..length])
        .eq_ignore_ascii_case(&expected.to_string_lossy())
    {
        return Err("Terminal executable changed".into());
    }
    Ok((path, executable, held))
}

#[derive(Clone, Copy)]
enum WindowsShell {
    PowerShell,
    Cmd,
}

impl WindowsShell {
    fn parse(value: Option<&str>) -> Result<Self, String> {
        match value {
            None | Some("powershell") => Ok(Self::PowerShell),
            Some("cmd") => Ok(Self::Cmd),
            _ => Err("Choose Windows PowerShell or Command Prompt".into()),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::PowerShell => "Windows PowerShell",
            Self::Cmd => "Command Prompt",
        }
    }

    fn checked(self, system: &Path) -> Result<(PathBuf, File, Vec<File>), String> {
        let path = match self {
            Self::PowerShell => system
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe"),
            Self::Cmd => system.join("cmd.exe"),
        };
        // Windows servicing can hard-link these binaries to WinSxS. Hold
        // the exact checked system path; PATH never selects the initial shell.
        checked_executable(path, true)
            .map_err(|error| format!("{} is unavailable: {error}", self.label()))
    }

    fn command(self, token: Option<&str>) -> Result<Vec<u16>, String> {
        match self {
            Self::PowerShell => powershell_command(token.ok_or("Invalid terminal prompt token")?),
            // /D disables registry AutoRun. No /K command, directory
            // interpolation, prompt script, or automatic folder following.
            Self::Cmd => Ok(wide(OsStr::new("cmd.exe /D /E:ON /V:OFF"))),
        }
    }
}

pub fn available() -> bool {
    system_directory().is_ok_and(|system| {
        WindowsShell::PowerShell.checked(&system).is_ok()
            || WindowsShell::Cmd.checked(&system).is_ok()
    })
}

fn system_directory() -> Result<PathBuf, String> {
    let mut buffer = [0u16; 32768];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err("Windows system directory is unavailable".into());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer[..length])))
}

fn admitted_path_entries(value: &OsStr) -> Vec<String> {
    let units: Vec<u16> = value.encode_wide().collect();
    let mut entries = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;
    let mut saw_quote = false;
    // Skip quoted entries as a unit; a semicolon inside them must never
    // create a new path component. Unbalanced quotes discard the suffix.
    for (index, unit) in units.iter().copied().chain([b';' as u16]).enumerate() {
        if unit == b'"' as u16 {
            in_quotes = !in_quotes;
            saw_quote = true;
        } else if unit == b';' as u16 && !in_quotes {
            if index > start && !saw_quote {
                if let Ok(entry) = String::from_utf16(&units[start..index]) {
                    entries.push(entry);
                }
            }
            start = index + 1;
            saw_quote = false;
        }
    }
    entries
}

fn local_path_letter(entry: &str) -> Option<usize> {
    let bytes = entry.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || bytes[2] != b'\\'
        || entry.trim() != entry
        || entry.contains('%')
    {
        return None;
    }
    let rest = &entry[3..];
    if !rest.is_empty()
        && rest
            .strip_suffix('\\')
            .unwrap_or(rest)
            .split('\\')
            .any(|part| workspace_paths_windows::check_component(part).is_err())
    {
        return None;
    }
    Some((bytes[0].to_ascii_uppercase() - b'A') as usize)
}

fn is_local_path_drive(letter: usize) -> bool {
    let root = [u16::from(b'A' + letter as u8), b':' as u16, b'\\' as u16, 0];
    // Classify the drive letter itself. Do not read a program directory,
    // query a network provider, or try to reconnect redirected roots.
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6) {
        return false;
    }
    let mut volume = [0u16; 64];
    if unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), volume.as_mut_ptr(), volume.len() as u32)
    } == 0
    {
        return false;
    }
    let Some(end) = volume.iter().position(|unit| *unit == 0) else {
        return false;
    };
    String::from_utf16(&volume[..end])
        .is_ok_and(|path| workspace_paths_windows::is_volume_path(Path::new(&path)))
}

fn path_key(path: &str) -> String {
    path.strip_prefix(r"\\?\")
        .unwrap_or(path)
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn terminal_search_path(system: &str, cwd: &Path, budget: usize) -> Result<String, String> {
    let mut path = system.to_owned();
    let mut length = path.encode_utf16().count();
    if length > budget {
        return Err("Terminal system PATH is too long".into());
    }
    let mut seen = std::collections::HashSet::from([path_key(system)]);
    if let Some(cwd) = cwd.to_str() {
        seen.insert(path_key(cwd));
    }
    let mut append = |entry: &str, seen: &mut std::collections::HashSet<String>| {
        let next = length + 1 + entry.encode_utf16().count();
        if next <= budget && seen.insert(path_key(entry)) {
            path.push(';');
            path.push_str(entry);
            length = next;
        }
    };
    // Preserve the pre-existing verified Git launcher directory, but don't
    // derive additional search roots from Git's installation.
    if checked_executable(Path::new(GIT_CMD_DIR).join("git.exe"), true).is_ok() {
        append(GIT_CMD_DIR, &mut seen);
    }
    if let Some(inherited) = std::env::var_os("PATH") {
        let mut checked = [None; 26];
        for entry in admitted_path_entries(&inherited) {
            let Some(letter) = local_path_letter(&entry) else {
                continue;
            };
            if seen.contains(&path_key(&entry)) {
                continue;
            }
            if *checked[letter].get_or_insert_with(|| is_local_path_drive(letter)) {
                append(&entry, &mut seen);
            }
        }
    }
    Ok(path)
}

fn environment(home: &Path, system: &Path, cwd: &Path) -> Result<Vec<u16>, String> {
    let home = home.to_str().ok_or("Home path is unavailable")?;
    let system = system
        .to_str()
        .ok_or("Windows system directory is unavailable")?;
    let root = Path::new(system)
        .parent()
        .and_then(Path::to_str)
        .ok_or("Windows installation directory is unavailable")?;
    let mut values = vec![
        format!("HOME={home}"),
        format!("USERPROFILE={home}"),
        format!("SystemRoot={root}"),
        // Shell-dependent tools such as npm may ask for ComSpec. Don't
        // inherit a caller-defined executable or any other launcher hooks.
        format!("ComSpec={system}\\cmd.exe"),
        "TERM=xterm-256color".into(),
        "PATHEXT=.COM;.EXE;.BAT;.CMD".into(),
    ];
    let fixed_units = values
        .iter()
        .map(|value| value.encode_utf16().count() + 1)
        .sum::<usize>()
        + 1;
    let path_overhead = "PATH=".len() + 1; // includes the variable terminator
    let budget = (MAX_PATH_ENTRY_UNITS - path_overhead)
        .min(MAX_ENV_BLOCK_UNITS.saturating_sub(fixed_units + path_overhead));
    let path = terminal_search_path(system, cwd, budget)?;
    values.push(format!("PATH={path}"));
    values.sort_unstable_by_key(|value| value.to_ascii_lowercase());
    let mut block = Vec::new();
    for value in values {
        if value.encode_utf16().any(|unit| unit == 0) {
            return Err("Terminal environment is unavailable".into());
        }
        block.extend(value.encode_utf16());
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

fn pipe() -> Result<(Handle, Handle), String> {
    let mut read = null_mut();
    let mut write = null_mut();
    if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
        return Err("ConPTY pipe could not be created".into());
    }
    Ok((Handle::new(read)?, Handle::new(write)?))
}

fn reader(pipe: Handle, output: Arc<Mutex<Output>>) {
    let mut bytes = [0u8; 4096];
    loop {
        let mut count = 0u32;
        if unsafe {
            ReadFile(
                pipe.raw(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                &mut count,
                null_mut(),
            )
        } == 0
            || count == 0
        {
            break;
        }
        if let Ok(mut queue) = output.lock() {
            for byte in &bytes[..count as usize] {
                if queue.bytes.len() == OUTPUT_LIMIT {
                    queue.bytes.pop_front();
                    queue.dropped = true;
                }
                queue.bytes.push_back(*byte);
            }
        }
    }
    if let Ok(mut queue) = output.lock() {
        queue.ended = true;
    }
}

fn writer(pipe: Handle, rx: mpsc::Receiver<Vec<u8>>) {
    while let Ok(bytes) = rx.recv() {
        let mut offset = 0usize;
        while offset < bytes.len() {
            let mut count = 0u32;
            if unsafe {
                WriteFile(
                    pipe.raw(),
                    bytes[offset..].as_ptr(),
                    (bytes.len() - offset) as u32,
                    &mut count,
                    null_mut(),
                )
            } == 0
                || count == 0
            {
                return;
            }
            offset += count as usize;
        }
    }
}

fn new_job() -> Result<Handle, String> {
    let job = Handle::new(unsafe { CreateJobObjectW(null(), null()) })?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe {
        SetInformationJobObject(
            job.raw(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    } == 0
    {
        return Err("Terminal process containment is unavailable".into());
    }
    Ok(job)
}

fn shell_path(path: &Path) -> &Path {
    // Use the ordinary DOS spelling when it still resolves to the checked
    // canonical directory. This keeps PowerShell from displaying a provider prefix.
    path.to_str()
        .and_then(|value| value.strip_prefix(r"\\?\"))
        .map(Path::new)
        .filter(|ordinary| {
            ordinary.as_os_str().encode_wide().count() < 260
                && fs::canonicalize(ordinary).is_ok_and(|resolved| resolved.as_path() == path)
        })
        .unwrap_or(path)
}

// Signal the host read-line entry, not the printable prompt. PSReadLine
// can re-evaluate the printable prompt during redraws while editing a line.
// An unavailable integration must leave the ordinary shell usable.
fn powershell_command(prompt_token: &str) -> Result<Vec<u16>, String> {
    if prompt_token.len() != 32
        || !prompt_token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("Invalid terminal prompt token".into());
    }
    const COMMAND: &str = concat!(
        "powershell.exe -NoLogo -NoProfile -NoExit -Command \"",
        "if ($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage' -and $null -ne $function:PSConsoleHostReadLine) { ",
        "$global:__wandererOriginalReadLine = $function:PSConsoleHostReadLine; ",
        "function global:PSConsoleHostReadLine { ",
        "if (($NestedPromptLevel -eq 0) -and ($null -eq $Host.Runspace.ConnectionInfo)) { ",
        "try { [Console]::Write(([string][char]27 + ']777;wanderer;__TOKEN__' + [char]7)) } catch {} ",
        "}; ",
        "$global:__wandererOriginalReadLine.Invoke() ",
        "} }",
        "\"",
    );
    Ok(wide(OsStr::new(
        &COMMAND.replace("__TOKEN__", prompt_token),
    )))
}

impl TerminalState {
    pub fn start(
        &self,
        owner: &str,
        folder_path: &Path,
        prompt_token: Option<&str>,
        shell: Option<&str>,
        initial_cols: Option<u16>,
        initial_rows: Option<u16>,
    ) -> Result<Started, String> {
        let shell = WindowsShell::parse(shell)?;
        let mut command = shell.command(prompt_token)?;
        let mut guard = self.session.lock().map_err(|_| "Terminal is unavailable")?;
        if guard.is_some() || self.closing.load(Ordering::Acquire) {
            return Err("Close the current terminal first".into());
        }
        let home = filesystem::home()?;
        let _home = open_terminal_windows::hold_home_folder(&home, &home)?;
        let folder = workspace_paths_windows::local_scope(folder_path)?;
        let cwd_path = shell_path(folder.identity());
        let system = system_directory()?;
        let (executable_path, _executable, _installation) = shell.checked(&system)?;
        let env = environment(shell_path(&home), &system, cwd_path)?;
        let (input_read, input_write) = pipe()?;
        let (output_read, output_write) = pipe()?;
        let mut pseudo = 0isize;
        let dimensions = COORD {
            X: initial_cols.unwrap_or(80).clamp(20, 300) as i16,
            Y: initial_rows.unwrap_or(24).clamp(5, 100) as i16,
        };
        let result = unsafe {
            CreatePseudoConsole(
                dimensions,
                input_read.raw(),
                output_write.raw(),
                0,
                &mut pseudo,
            )
        };
        if result < 0 || pseudo == 0 {
            return Err(format!(
                "Windows could not create the pseudoconsole (0x{:08x})",
                result as u32
            ));
        }
        let pseudo = Pseudo(pseudo);
        let output = Arc::new(Mutex::new(Output::default()));
        let output_reader = output.clone();
        let reader = thread::Builder::new()
            .name("wanderer-conpty-output".into())
            .spawn(move || reader(output_read, output_reader))
            .map_err(|_| "ConPTY output reader could not start")?;
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let mut session = Session {
            id,
            owner: owner.into(),
            pseudo: Some(pseudo),
            console_input: Some(input_read),
            console_output: Some(output_write),
            input_pipe: Some(input_write),
            input_closed: Arc::new(AtomicBool::new(false)),
            sender: None,
            writer: None,
            reader: Some(reader),
            closer: None,
            output,
            job: None,
            job_assigned: false,
            process: None,
            thread: None,
        };
        let attributes = Attributes::new(session.pseudo.as_ref().unwrap().0)?;
        session.job = Some(new_job()?);
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attributes.list;
        let application = wide(executable_path.as_os_str());
        let cwd = wide(cwd_path.as_os_str());
        let mut process = PROCESS_INFORMATION::default();
        // The checked directory chain is held while Windows resolves the working
        // directory. Recheck the drive before passing the DOS path to CreateProcess.
        folder.verify_drive_mapping()?;
        let created = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut process,
            )
        };
        if created == 0 {
            let error = unsafe { GetLastError() };
            return Err(format!(
                "{} could not start in this folder (Windows error {error})",
                shell.label()
            ));
        }
        session.console_input.take();
        session.console_output.take();
        session.process = Some(Handle::new(process.hProcess)?);
        session.thread = Some(Handle::new(process.hThread)?);
        if unsafe {
            AssignProcessToJobObject(
                session.job.as_ref().unwrap().raw(),
                session.process.as_ref().unwrap().raw(),
            )
        } == 0
        {
            return Err(format!(
                "{} could not enter a contained process job",
                shell.label()
            ));
        }
        session.job_assigned = true;
        let (sender, receiver) = mpsc::sync_channel(INPUT_CHUNKS);
        let input = session.input_pipe.take().unwrap();
        let input_closed = session.input_closed.clone();
        let writer = thread::Builder::new()
            .name("wanderer-conpty-input".into())
            .spawn(move || {
                writer(input, receiver);
                input_closed.store(true, Ordering::Release);
            })
            .map_err(|_| "ConPTY input writer could not start")?;
        session.sender = Some(sender);
        session.writer = Some(writer);
        if unsafe { ResumeThread(session.thread.as_ref().unwrap().raw()) } == u32::MAX {
            return Err(format!(
                "{} could not resume in its contained job",
                shell.label()
            ));
        }
        session.thread.take();
        *guard = Some(session);
        Ok(Started {
            id,
            shell: shell.label(),
            cwd: cwd_path.to_string_lossy().into_owned(),
        })
    }

    pub fn input(&self, owner: &str, id: u64, bytes: Vec<u8>) -> Result<(), String> {
        if bytes.len() > 4096 {
            return Err("Terminal input is too long".into());
        }
        let guard = self.session.lock().map_err(|_| "Terminal is unavailable")?;
        let session = guard
            .as_ref()
            .filter(|session| session.id == id && session.owner == owner)
            .ok_or("Terminal is closed")?;
        match session
            .sender
            .as_ref()
            .ok_or("Terminal is closed")?
            .try_send(bytes)
        {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err("Terminal input is busy".into()),
            Err(TrySendError::Disconnected(_)) => Err("Terminal input has closed".into()),
        }
    }

    pub fn resize(&self, owner: &str, id: u64, cols: u16, rows: u16) -> Result<(), String> {
        if !(20..=300).contains(&cols) || !(5..=100).contains(&rows) {
            return Err("Terminal size is unavailable".into());
        }
        let guard = self.session.lock().map_err(|_| "Terminal is unavailable")?;
        let session = guard
            .as_ref()
            .filter(|session| session.id == id && session.owner == owner)
            .ok_or("Terminal is closed")?;
        if unsafe {
            ResizePseudoConsole(
                session.pseudo.as_ref().ok_or("Terminal is closed")?.0,
                COORD {
                    X: cols as i16,
                    Y: rows as i16,
                },
            )
        } < 0
        {
            return Err("Terminal could not be resized".into());
        }
        Ok(())
    }

    pub fn take_output(&self, owner: &str, id: u64) -> Result<Chunk, String> {
        let mut guard = self.session.lock().map_err(|_| "Terminal is unavailable")?;
        let session = guard
            .as_mut()
            .filter(|session| session.id == id && session.owner == owner)
            .ok_or("Terminal is closed")?;
        let exited = session
            .process
            .as_ref()
            .filter(|process| unsafe { WaitForSingleObject(process.raw(), 0) } == WAIT_OBJECT_0);
        let process_exited = exited.is_some();
        let exit_code = exited.and_then(|process| {
            let mut code = 0;
            (unsafe { GetExitCodeProcess(process.raw(), &mut code) } != 0).then_some(code)
        });
        // Never request ConPTY close while holding the output mutex. The reader
        // must continue draining until ClosePseudoConsole can finish.
        if process_exited && session.pseudo.is_some() {
            session.begin_close();
        }
        let mut output = session
            .output
            .lock()
            .map_err(|_| "Terminal output is unavailable")?;
        let count = output.bytes.len().min(TAKE_LIMIT);
        let bytes = output.bytes.drain(..count).collect();
        let dropped = std::mem::take(&mut output.dropped);
        Ok(Chunk {
            bytes,
            dropped,
            ended: process_exited && output.ended && output.bytes.is_empty(),
            process_exited,
            exit_code,
            input_open: session.sender.is_some() && !session.input_closed.load(Ordering::Acquire),
            output_open: !output.ended,
        })
    }

    pub(crate) fn detach(&self, owner: &str, id: u64) -> Result<Option<ClosingSession>, String> {
        let mut guard = self.session.lock().map_err(|_| "Terminal is unavailable")?;
        if guard
            .as_ref()
            .is_none_or(|session| session.id != id || session.owner != owner)
        {
            return Ok(None);
        }
        self.closing.store(true, Ordering::Release);
        Ok(Some(ClosingSession {
            session: guard.take(),
            closing: self.closing.clone(),
        }))
    }

    /// May block while the terminal drains its output. Keep off the UI thread.
    pub fn close(&self, owner: &str, id: u64) -> Result<(), String> {
        drop(self.detach(owner, id)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;

    #[test]
    fn shells_select_fixed_commands_and_validate_the_powershell_marker() {
        let cmd = WindowsShell::parse(Some("cmd")).unwrap();
        assert_eq!(
            cmd.command(None).unwrap(),
            wide(OsStr::new("cmd.exe /D /E:ON /V:OFF"))
        );
        assert!(WindowsShell::parse(Some("git-bash")).is_err());
        let powershell = WindowsShell::parse(None).unwrap();
        assert!(powershell.command(None).is_err());
        for token in [
            "short",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcde;0123456789abcdef",
        ] {
            assert!(powershell.command(Some(token)).is_err());
        }
        let argv = String::from_utf16(
            &powershell
                .command(Some("0123456789abcdef0123456789abcdef"))
                .unwrap(),
        )
        .unwrap();
        assert!(argv.starts_with("powershell.exe -NoLogo -NoProfile -NoExit "));
        assert!(argv.contains("]777;wanderer;0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn path_entries_and_wire_fields_keep_the_same_shape() {
        let inherited = OsStr::new(r#"C:\Tools;"D:\Not Accepted;C:\Hidden";E:\Node;F:\Last;"#);
        assert_eq!(
            admitted_path_entries(inherited),
            [r"C:\Tools", r"E:\Node", r"F:\Last"],
        );
        assert_eq!(local_path_letter(r"E:\Node"), Some(4));
        for path in [
            r"E:relative",
            r"E:\%USERPROFILE%\bin",
            r"E:\NUL",
            r"\\server\share",
            r"\\?\E:\Node",
        ] {
            assert_eq!(local_path_letter(path), None);
        }
        let started = Started {
            id: 7,
            shell: "Command Prompt",
            cwd: r"C:\Synthetic".into(),
        };
        assert_eq!(
            serde_json::to_value(started).unwrap(),
            serde_json::json!({
                "id": 7, "shell": "Command Prompt", "cwd": "C:\\Synthetic"
            })
        );
        let chunk = Chunk {
            bytes: vec![65],
            dropped: false,
            ended: true,
            process_exited: true,
            exit_code: Some(23),
            input_open: false,
            output_open: false,
        };
        assert_eq!(
            serde_json::to_value(chunk).unwrap(),
            serde_json::json!({
                "bytes": [65], "dropped": false, "ended": true, "processExited": true,
                "exitCode": 23, "inputOpen": false, "outputOpen": false
            })
        );
    }

    #[test]
    fn native_cmd_session_is_owned_contained_drained_and_closed() {
        // Run on real Windows, not under the cross-target check. All shell
        // commands are fixed fixture input with no reads from user's project.
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let fixture = std::env::temp_dir().join(format!(
            "Wanderer ConPTY Fixture {}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&fixture).unwrap();
        struct RemoveFixture(PathBuf);
        impl Drop for RemoveFixture {
            fn drop(&mut self) {
                let _ = fs::remove_dir(&self.0);
            }
        }
        let fixture_guard = RemoveFixture(fixture);
        let fixture = &fixture_guard.0;
        let state = TerminalState::default();
        let id = state
            .start("fixture", fixture, None, Some("cmd"), Some(240), Some(23))
            .expect("native Windows ConPTY startup failed")
            .id();
        {
            let guard = state.session.lock().unwrap();
            let session = guard.as_ref().unwrap();
            let process = session.process.as_ref().unwrap().raw();
            let job = session.job.as_ref().unwrap().raw();
            let mut assigned = 0;
            assert_ne!(unsafe { IsProcessInJob(process, job, &mut assigned) }, 0);
            assert_ne!(assigned, 0);
        }
        assert!(state.take_output("other-owner", id).is_err());
        assert!(state.input("other-owner", id, vec![b'x']).is_err());
        assert!(state.resize("other-owner", id, 120, 25).is_err());
        assert!(state.input("fixture", id, vec![b'x'; 4097]).is_err());
        assert!(state.resize("fixture", id, 0, 23).is_err());
        state.resize("fixture", id, 200, 23).unwrap();
        assert!(
            state
                .start("fixture", fixture, None, Some("cmd"), None, None)
                .is_err()
        );
        state.close("other-owner", id).unwrap();
        state
            .input(
                "fixture",
                id,
                b"echo WANDERER_FIXTURE_CWD=%CD%\recho WANDERER_FIXTURE_LA^ST\rexit 23\r".to_vec(),
            )
            .unwrap();

        let until = Instant::now() + Duration::from_secs(10);
        let mut merged = Vec::new();
        loop {
            let chunk = state.take_output("fixture", id).unwrap();
            let ended = chunk.ended;
            assert!(!chunk.dropped);
            merged.extend(chunk.bytes);
            if ended {
                assert!(chunk.process_exited);
                assert_eq!(chunk.exit_code, Some(23));
                assert!(!chunk.input_open && !chunk.output_open);
                break;
            }
            assert!(
                Instant::now() < until,
                "ConPTY did not drain its final output"
            );
            thread::sleep(Duration::from_millis(15));
        }
        let output = String::from_utf8_lossy(&merged).to_ascii_lowercase();
        let suffix = fixture
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase();
        assert!(
            output
                .lines()
                .any(|line| line.contains("wanderer_fixture_cwd=") && line.contains(&suffix))
        );
        assert!(
            output.contains("wanderer_fixture_last"),
            "final output not observed after command echo"
        );

        // Hold the detached session to prove a reopen cannot occur while its
        // old console/threads are finishing, then return the slot.
        let closing = state.detach("fixture", id).unwrap().unwrap();
        assert!(
            state
                .start("fixture", fixture, None, Some("cmd"), None, None)
                .is_err()
        );
        drop(closing);
        assert!(state.take_output("fixture", id).is_err());
        let second = state
            .start("fixture", fixture, None, Some("cmd"), None, None)
            .unwrap();
        assert_ne!(second.id(), id);
        state.close("fixture", second.id()).unwrap();
        assert!(state.take_output("fixture", second.id()).is_err());
    }
}
