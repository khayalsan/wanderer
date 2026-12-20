//! Explicit local search rooted in one checked directory. Only Contents
//! reads files. Neither mode invokes a service or crosses a nested mount.
use crate::{
    folder_search::{ContentBudget, MAX_HITS, MAX_VISITED, SearchFilterInput, SearchFilters, SearchHit, SearchMode, SearchResult, text_name},
    operation_linux_io::mount_id,
    workspace_paths_linux as paths,
};
use std::{
    ffi::{CString, OsStr},
    fs::{self, File, Metadata, ReadDir},
    io,
    os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::MetadataExt}},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_DEPTH: usize = 64;
const MAX_PATH_BYTES: usize = 4096;
const WALK_BUDGET: Duration = Duration::from_secs(3);
const INVALID_ROOT: &str = "Choose a local folder, not a system-managed location.";
const CHANGED_ROOT: &str = "The searched folder moved or is no longer available.";
static ACTIVE: AtomicBool = AtomicBool::new(false);

struct SearchSlot;
impl SearchSlot {
    fn begin() -> Result<Self, String> {
        ACTIVE.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self).map_err(|_| "A folder search is still running.".into())
    }
}
impl Drop for SearchSlot {
    fn drop(&mut self) { ACTIVE.store(false, Ordering::Release); }
}

fn system_location(path: &Path) -> bool {
    ["/proc", "/sys", "/dev"].iter().any(|base| path.starts_with(*base))
}

pub(super) fn checked_root(value: &str) -> Result<(PathBuf, File), String> {
    let path = Path::new(value);
    let relative = value.strip_prefix('/').ok_or(INVALID_ROOT)?;
    if (value != "/" && relative.split('/').any(|part| matches!(part, "" | "." | ".."))) ||
        value.len() >= MAX_PATH_BYTES || value.chars().any(char::is_control) ||
        system_location(path) {
        return Err(INVALID_ROOT.into());
    }
    let directory = paths::directory(path)?;
    if paths::checked_path(&directory, path)? != path { return Err(CHANGED_ROOT.into()); }
    // The ordinary local-filesystem allowlist is a read-only scope check here.
    paths::verify_write_directory(&directory, path).map_err(|_| INVALID_ROOT)?;
    Ok((path.to_owned(), directory))
}

pub(super) fn read_names(file: &File) -> io::Result<ReadDir> {
    // This procfd path is generated from an already checked descriptor, not
    // a renderer path. It enumerates that directory without reopening its name.
    fs::read_dir(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[repr(C)]
struct OpenHow { flags: u64, mode: u64, resolve: u64 }
const CHECKED_BELOW: OpenHow = OpenHow {
    flags: (libc::O_PATH | libc::O_CLOEXEC) as u64,
    mode: 0,
    // RESOLVE_NO_XDEV | RESOLVE_NO_MAGICLINKS | RESOLVE_NO_SYMLINKS | RESOLVE_BENEATH
    resolve: 0x01 | 0x02 | 0x04 | 0x08,
};

pub(super) fn open_item(directory: &File, relative: &OsStr) -> io::Result<File> {
    let name = CString::new(relative.as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let fd = unsafe {
        libc::syscall(libc::SYS_openat2, directory.as_raw_fd(), name.as_ptr(),
            &CHECKED_BELOW, std::mem::size_of::<OpenHow>())
    };
    if fd < 0 { return Err(io::Error::last_os_error()); }
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

pub(super) fn key(file: &File) -> io::Result<(u64, u64, bool)> {
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino(), metadata.is_dir()))
}

struct Frame { path: PathBuf, directory: File, entries: ReadDir }
type ContentStamp = (u64, u64, u64, i64, i64, i64, i64);

fn content_stamp(metadata: &Metadata) -> ContentStamp {
    (metadata.dev(), metadata.ino(), metadata.len(), metadata.mtime(), metadata.mtime_nsec(),
        metadata.ctime(), metadata.ctime_nsec())
}

struct Match { hit: SearchHit, handle: File, content: Option<ContentStamp> }

fn match_contents(file: &File, path: &Path, metadata: &Metadata, term: &str, deadline: Instant,
    budget: &mut ContentBudget) -> Result<bool, ()> {
    if !metadata.is_file() || !budget.can_read(metadata.len()) || Instant::now() >= deadline {
        return Err(());
    }
    // O_PATH opened the checked, non-link descendant without read access.
    // Reopen the held inode, not an attacker-replaceable pathname.
    let reader = File::open(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(|_| ())?;
    let expected = content_stamp(metadata);
    let current = || reader.metadata().ok().is_some_and(|actual| actual.is_file() && content_stamp(&actual) == expected)
        && paths::checked_path(&reader, path).is_ok();
    if !current() { return Err(()); }
    let matched = budget.matches(&reader, metadata.len(), term, deadline)?;
    if !current() { return Err(()); }
    Ok(matched)
}

fn walk(folder: &str, term: &str, show_hidden: bool, filters: &SearchFilters, mode: SearchMode) -> Result<SearchResult, String> {
    let (root_path, root) = checked_root(folder)?;
    let root_key = key(&root).map_err(|_| CHANGED_ROOT)?;
    let root_mount = mount_id(&root)?;
    let mut matches = Vec::new();
    let mut content = ContentBudget::default();
    let mut visited = 0usize;
    let mut incomplete = false;
    let deadline = Instant::now() + WALK_BUDGET;
    let entries = read_names(&root).map_err(|_| "The starting folder could not be read.")?;
    let root_frame = root.try_clone().map_err(|_| "The starting folder could not be held.")?;
    let mut stack = vec![Frame { path: root_path.clone(), directory: root_frame, entries }];
    while !stack.is_empty() {
        if Instant::now() >= deadline { incomplete = true; break; }
        let frame = stack.last_mut().expect("the search stack is not empty");
        let Some(entry) = frame.entries.next() else {
            if paths::checked_path(&frame.directory, &frame.path).is_err() { incomplete = true; }
            stack.pop();
            continue;
        };
        if visited == MAX_VISITED { incomplete = true; break; }
        visited += 1;

        let Ok(entry) = entry else { incomplete = true; continue; };
        let name = entry.file_name();
        if !show_hidden && name.as_bytes().first() == Some(&b'.') { continue; }
        let Some(text) = name.to_str() else { incomplete = true; continue; };
        if matches!(text, "" | "." | "..") || text.chars().any(char::is_control) {
            incomplete = true;
            continue;
        }
        let path = frame.path.join(&name);
        if system_location(&path) { continue; }
        if path.as_os_str().len() >= MAX_PATH_BYTES { incomplete = true; continue; }
        let file = match open_item(&frame.directory, &name) {
            Ok(file) => file,
            // A link or a mount below the chosen directory is out of scope.
            Err(error) if matches!(error.raw_os_error(), Some(libc::EXDEV | libc::ELOOP)) => continue,
            Err(_) => { incomplete = true; continue; }
        };
        let Ok(metadata) = file.metadata() else { incomplete = true; continue; };
        let directory = metadata.is_dir();
        if !(directory || metadata.is_file()) { continue; }
        let candidate = filters.matches_kind(text, directory)
            && match mode {
                SearchMode::Names => text.to_lowercase().contains(term),
                SearchMode::Contents => !directory && text_name(text),
            }
            && filters.matches_metadata(metadata.is_file().then_some(metadata.len()), Some(metadata.mtime())).unwrap_or(false);
        if !(candidate || directory) { continue; }
        if paths::checked_path(&file, &path).is_err() ||
            paths::checked_path(&frame.directory, &frame.path).is_err() {
            incomplete = true;
            continue;
        }
        let matched = if candidate && mode == SearchMode::Contents {
            match match_contents(&file, &path, &metadata, term, deadline, &mut content) {
                Ok(matched) => matched,
                Err(()) => { incomplete = true; false }
            }
        } else { candidate };
        if matched {
            if matches.len() == MAX_HITS { incomplete = true; break; }
            let handle = match file.try_clone() {
                Ok(handle) => handle,
                Err(_) => { incomplete = true; continue; }
            };
            let Some(display_path) = path.to_str() else { incomplete = true; continue; };
            let Some(parent) = frame.path.to_str() else { incomplete = true; continue; };
            matches.push(Match { hit: SearchHit {
                name: text.to_owned(), path: display_path.to_owned(), parent: parent.to_owned(), directory,
            }, handle, content: (mode == SearchMode::Contents).then(|| content_stamp(&metadata)) });
        }
        if directory {
            if stack.len() == MAX_DEPTH {
                incomplete = true;
                continue;
            }
            match read_names(&file) {
                Ok(entries) => stack.push(Frame { path, directory: file, entries }),
                Err(_) => incomplete = true,
            }
        }
    }
    drop(stack);

    let (_, current_root) = checked_root(folder).map_err(|_| CHANGED_ROOT)?;
    if key(&current_root).ok() != Some(root_key) || mount_id(&current_root)? != root_mount ||
        paths::checked_path(&root, &root_path).is_err() {
        return Err(CHANGED_ROOT.into());
    }
    let mut hits = Vec::with_capacity(matches.len());
    for Match { hit, handle, content } in matches {
        let path = Path::new(&hit.path);
        let relative = path.strip_prefix(&root_path).map_err(|_| CHANGED_ROOT)?;
        let checked = open_item(&root, relative.as_os_str()).and_then(|file| key(&file));
        if key(&handle).ok().zip(checked.ok()).is_some_and(|(expected, current)| expected == current)
            && paths::checked_path(&handle, path).is_ok() {
            // An unchanged path may still have been edited during the walk.
            // Recheck filter data on the held, path-verified object.
            if filters.needs_metadata() && !handle.metadata().ok().is_some_and(|metadata| {
                filters.matches_metadata(metadata.is_file().then_some(metadata.len()), Some(metadata.mtime())) == Ok(true)
            }) {
                incomplete = true;
                continue;
            }
            if content.is_some_and(|expected| {
                handle.metadata().ok().is_none_or(|metadata| !metadata.is_file() || content_stamp(&metadata) != expected)
            }) {
                incomplete = true;
                continue;
            }
            hits.push(hit);
        } else {
            incomplete = true;
        }
    }
    hits.sort_by_cached_key(|hit| (hit.name.to_lowercase(), hit.path.clone()));
    Ok(SearchResult { hits, incomplete })
}

#[tauri::command]
pub(crate) async fn search_folder_tree(window: tauri::Window, folder: String, query: String, show_hidden: Option<bool>, filters: Option<SearchFilterInput>, mode: Option<SearchMode>) -> Result<SearchResult, String> {
    if window.label() != "main" { return Err("Use the main window to search a folder.".into()); }
    let mode = mode.unwrap_or_default();
    let term = mode.query(&query)?;
    if mode == SearchMode::Names && term.contains('/') {
        return Err("Enter a file or folder name, not a path.".into());
    }
    let filters = SearchFilters::validate(filters)?;
    filters.validate_mode(mode)?;
    let slot = SearchSlot::begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        walk(&folder, &term, show_hidden.unwrap_or(false), &filters, mode)
    }).await.map_err(|_| "Folder search was interrupted.")?
}
