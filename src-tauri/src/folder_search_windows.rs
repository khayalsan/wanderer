//! Bounded search under one checked Windows folder. The Name mode opens
//! leaves only for metadata. Explicit Contents reads ordinary local text
//! after scope checks, without traversing directory links or remote storage.

use crate::{
    editor_save_as_windows::same_bound_volume_path,
    folder_search::{ContentBudget, MAX_HITS, MAX_VISITED, SearchFilterInput, SearchFilters, SearchHit, SearchMode, SearchResult, text_name},
    workspace_paths_windows::{OPEN_NO_RECALL, RECALL_ATTRIBUTES, check_component, local_content_scope, local_scope},
};
use std::{
    fs::{File, Metadata, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::ERROR_NO_MORE_FILES,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_READ_DATA,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FileFullDirectoryInfo, FileFullDirectoryRestartInfo,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
    },
};

// Match the checked folder resolver's normal component limit so every
// returned parent is within the range that list_folder can reopen.
const MAX_COMPONENTS: usize = 256;
const MAX_RELATIVE_DEPTH: usize = 64;
const TRAVERSAL_LIMIT: Duration = Duration::from_secs(3);
static SEARCH_RUNNING: AtomicBool = AtomicBool::new(false);

struct SearchSlot;

impl SearchSlot {
    fn claim() -> Result<Self, String> {
        SEARCH_RUNNING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self).map_err(|_| "Another folder search is still running".into())
    }
}
impl Drop for SearchSlot {
    fn drop(&mut self) { SEARCH_RUNNING.store(false, Ordering::Release); }
}

fn expired(started: Instant) -> bool { started.elapsed() >= TRAVERSAL_LIMIT }

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenMode { Metadata, LocalMetadata, LocalContents }

fn open_checked(path: &Path, directory: bool, list: bool, path_buffer: &mut [u16]) -> Result<File, ()> {
    open_checked_with_sharing(path, directory, list, path_buffer, FILE_SHARE_READ | FILE_SHARE_WRITE, OpenMode::Metadata)
}

fn open_local_metadata(path: &Path, directory: bool, list: bool, path_buffer: &mut [u16]) -> Result<File, ()> {
    open_checked_with_sharing(path, directory, list, path_buffer, FILE_SHARE_READ | FILE_SHARE_WRITE, OpenMode::LocalMetadata)
}

pub(super) fn open_size_root(path: &Path, path_buffer: &mut [u16]) -> Result<File, ()> {
    open_checked_with_sharing(path, true, true, path_buffer, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, OpenMode::Metadata)
}

fn open_checked_with_sharing(path: &Path, directory: bool, list: bool, path_buffer: &mut [u16], share: u32,
    mode: OpenMode) -> Result<File, ()> {
    if mode == OpenMode::LocalContents && directory { return Err(()); }
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | if list { FILE_LIST_DIRECTORY | FILE_TRAVERSE } else { 0 }
            | if mode == OpenMode::LocalContents { FILE_READ_DATA } else { 0 })
        .share_mode(share)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if directory { FILE_FLAG_BACKUP_SEMANTICS } else { 0 }
            | if mode != OpenMode::Metadata { OPEN_NO_RECALL } else { 0 })
        .open(path).map_err(|_| ())?;
    let metadata = file.metadata().map_err(|_| ())?;
    let attributes = metadata.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (attributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (mode != OpenMode::Metadata && attributes & RECALL_ATTRIBUTES != 0)
        || (mode == OpenMode::LocalContents && !metadata.is_file()) {
        return Err(());
    }
    if !still_at(&file, path, path_buffer) { return Err(()); }
    Ok(file)
}

fn match_contents(path: &Path, metadata: &Metadata, term: &str, deadline: Instant, show_hidden: bool,
    budget: &mut ContentBudget, buffer: &mut [u16]) -> Result<bool, ()> {
    if !metadata.is_file() || !budget.can_read(metadata.file_size()) || Instant::now() >= deadline {
        return Err(());
    }
    // The caller still holds the path-verified metadata handle without
    // FILE_SHARE_DELETE. Verify the read handle as well before reading.
    let file = open_checked_with_sharing(path, false, false, buffer, FILE_SHARE_READ | FILE_SHARE_WRITE,
        OpenMode::LocalContents)?;
    let current = || file.metadata().ok().is_some_and(|actual| {
        actual.is_file() && actual.file_size() == metadata.file_size()
            && actual.last_write_time() == metadata.last_write_time()
            && actual.file_attributes() & (RECALL_ATTRIBUTES | FILE_ATTRIBUTE_REPARSE_POINT) == 0
            && (show_hidden || actual.file_attributes() & FILE_ATTRIBUTE_HIDDEN == 0)
    });
    if !current() { return Err(()); }
    let matches = budget.matches(&file, metadata.file_size(), term, deadline)?;
    if !current() || !still_at(&file, path, buffer) { return Err(()); }
    Ok(matches)
}

pub(super) fn still_at(file: &File, path: &Path, path_buffer: &mut [u16]) -> bool {
    let count = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), path_buffer.as_mut_ptr(),
            path_buffer.len() as u32, VOLUME_NAME_GUID)
    } as usize;
    count != 0 && count < path_buffer.len() && same_bound_volume_path(&path_buffer[..count], path)
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?))
}

// Read one native batch at a time, not an unbounded directory listing. The
// eight-byte aligned buffer and offset checks are required by FILE_FULL_DIR_INFO.
pub(super) fn directory_entries(file: &File, started: Option<Instant>, mut visit: impl FnMut(&[u8], u32, i64) -> bool) -> Result<(), ()> {
    let mut buffer = vec![0u64; 2048];
    let buffer_bytes = buffer.len() * size_of::<u64>();
    let mut first = true;
    loop {
        if started.is_some_and(expired) { return Err(()); }
        buffer.fill(0);
        let class = if first { FileFullDirectoryRestartInfo } else { FileFullDirectoryInfo };
        first = false;
        let status = unsafe {
            GetFileInformationByHandleEx(file.as_raw_handle(), class, buffer.as_mut_ptr().cast(), buffer_bytes as u32)
        };
        if status == 0 {
            return if io::Error::last_os_error().raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) { Ok(()) } else { Err(()) };
        }
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), buffer_bytes) };
        let mut offset = 0usize;
        loop {
            let row = bytes.get(offset..).ok_or(())?;
            let next = u32_at(row, offset_of!(FILE_FULL_DIR_INFO, NextEntryOffset)).ok_or(())? as usize;
            let size = u32_at(row, offset_of!(FILE_FULL_DIR_INFO, FileNameLength)).ok_or(())? as usize;
            let attributes = u32_at(row, offset_of!(FILE_FULL_DIR_INFO, FileAttributes)).ok_or(())?;
            let name_offset = offset_of!(FILE_FULL_DIR_INFO, FileName);
            if size == 0 || size > 510 || size % 2 != 0
                || (next != 0 && (next % 8 != 0 || next < name_offset + size || next >= row.len())) {
                return Err(());
            }
            let name = row.get(name_offset..name_offset + size).ok_or(())?;
            let length_offset = offset_of!(FILE_FULL_DIR_INFO, EndOfFile);
            let length = i64::from_le_bytes(row.get(length_offset..length_offset + 8).ok_or(())?.try_into().map_err(|_| ())?);
            if !visit(name, attributes, length) { return Ok(()); }
            if next == 0 { break; }
            offset = offset.checked_add(next).ok_or(())?;
        }
    }
}

struct Search<'a> {
    query: &'a str,
    filters: &'a SearchFilters,
    mode: SearchMode,
    content: ContentBudget,
    started: Instant,
    show_hidden: bool,
    visited: usize,
    result: SearchResult,
    stopped: bool,
    path_buffer: Vec<u16>,
}

impl Search<'_> {
    fn walk(&mut self, file: &File, native: &Path, display: &Path, depth: usize, relative_depth: usize) -> Result<(), ()> {
        let scanned = directory_entries(file, Some(self.started), |name, attributes, _| {
            if expired(self.started) {
                self.result.incomplete = true;
                self.stopped = true;
                return false;
            }
            // Dot and dot-dot are native directory records, not descendants.
            if matches!(name, [b'.', 0] | [b'.', 0, b'.', 0]) { return true; }
            if self.visited == MAX_VISITED {
                self.result.incomplete = true;
                self.stopped = true;
                return false;
            }
            self.visited += 1;
            // Junctions, mounted folders, symlinks and other reparse-backed
            // items are outside this search by design, not missing results.
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
                || (!self.show_hidden && attributes & FILE_ATTRIBUTE_HIDDEN != 0) { return true; }
            let name: Vec<_> = name.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
            let Ok(name) = String::from_utf16(&name) else {
                self.result.incomplete = true;
                return true;
            };
            // Keep visibility consistent with the ordinary folder listing.
            if !self.show_hidden && name.starts_with('.') { return true; }
            if check_component(&name).is_err() {
                self.result.incomplete = true;
                return true;
            }
            let directory = attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
            let candidate = self.filters.matches_kind(&name, directory) && match self.mode {
                SearchMode::Names => name.to_lowercase().contains(self.query),
                SearchMode::Contents => !directory && text_name(&name),
            };
            if !directory && !candidate { return true; }
            if self.mode == SearchMode::Contents && attributes & RECALL_ATTRIBUTES != 0 {
                self.result.incomplete = true;
                return true;
            }
            let child = native.join(&name);
            let display_child = display.join(&name);
            if directory && (depth == MAX_COMPONENTS || relative_depth == MAX_RELATIVE_DEPTH) {
                self.result.incomplete = true;
                return true;
            }
            let opened = match self.mode {
                SearchMode::Names => open_checked(&child, directory, directory, &mut self.path_buffer),
                SearchMode::Contents => open_local_metadata(&child, directory, directory, &mut self.path_buffer),
            };
            if candidate {
                // A folder can be reportable by its metadata even if Windows
                // denies the directory-listing access needed for recursion.
                let fallback = if opened.is_err() && directory {
                    open_checked(&child, true, false, &mut self.path_buffer).ok()
                } else { None };
                let verified = opened.as_ref().ok().or(fallback.as_ref());
                let belongs = match verified {
                    Some(_) if self.mode == SearchMode::Names && !self.filters.needs_metadata() => Ok(true),
                    Some(handle) => handle.metadata().map_err(|_| ()).and_then(|metadata| {
                        let modified = unix_write_time(metadata.last_write_time());
                        let qualifies = self.filters.matches_metadata((!directory).then_some(metadata.file_size()), modified)?;
                        if !qualifies || self.mode == SearchMode::Names { return Ok(qualifies); }
                        match_contents(&child, &metadata, self.query, self.started + TRAVERSAL_LIMIT, self.show_hidden,
                            &mut self.content, &mut self.path_buffer)
                    }),
                    None => Err(()),
                };
                match belongs {
                    Ok(true) => {
                        if let (Some(path), Some(parent)) = (display_child.to_str(), display.to_str()) {
                            if !self.result.hits.iter().any(|hit| hit.path == path) {
                                if self.result.hits.len() == MAX_HITS {
                                    self.result.incomplete = true;
                                    self.stopped = true;
                                    return false;
                                }
                                self.result.hits.push(SearchHit { name, path: path.into(), parent: parent.into(), directory });
                            }
                        } else { self.result.incomplete = true; }
                    }
                    Ok(false) => {}
                    Err(()) => self.result.incomplete = true,
                }
            }
            if directory {
                match opened {
                    Ok(opened) => {
                        if self.walk(&opened, &child, &display_child, depth + 1, relative_depth + 1).is_err() {
                            self.result.incomplete = true;
                        }
                    }
                    Err(()) => self.result.incomplete = true,
                }
            }
            !self.stopped
        });
        if scanned.is_err() && expired(self.started) {
            self.result.incomplete = true;
            self.stopped = true;
            return Ok(());
        }
        scanned
    }
}

fn unix_write_time(ticks: u64) -> Option<i64> {
    // Windows FILETIME is counted in 100 ns ticks since 1601; 0 is missing.
    const SECONDS_TO_UNIX_EPOCH: i64 = 11_644_473_600;
    if ticks == 0 { return None; }
    i64::try_from(ticks / 10_000_000).ok()?.checked_sub(SECONDS_TO_UNIX_EPOCH)
}

fn search(folder: &Path, query: &str, show_hidden: bool, filters: &SearchFilters, mode: SearchMode) -> Result<SearchResult, String> {
    let root = match mode {
        SearchMode::Names => local_scope(folder),
        SearchMode::Contents => local_content_scope(folder),
    }?;
    let native = root.io_path();
    let display = root.identity();
    let depth = display.components().filter(|part| matches!(part, std::path::Component::Normal(_))).count();
    let mut path_buffer = vec![0u16; 32_768];
    let file = match mode {
        SearchMode::Names => open_checked(&native, true, true, &mut path_buffer),
        SearchMode::Contents => open_local_metadata(&native, true, true, &mut path_buffer),
    }.map_err(|_| "This folder could not be opened for search")?;
    let mut search = Search {
        query,
        filters,
        mode,
        content: ContentBudget::default(),
        started: Instant::now(),
        show_hidden,
        visited: 0,
        result: SearchResult { hits: Vec::new(), incomplete: false },
        stopped: false,
        path_buffer,
    };
    search.walk(&file, &native, display, depth, 0)
        .map_err(|_| "This folder could not be searched")?;
    search.result.hits.sort_by_cached_key(|hit| (hit.name.to_lowercase(), hit.path.clone()));
    // The path presented to React must never refer to a reassigned drive.
    root.verify_drive_mapping()?;
    Ok(search.result)
}

#[tauri::command]
pub(crate) async fn search_folder_tree(window: tauri::Window, folder: String, query: String, show_hidden: Option<bool>, filters: Option<SearchFilterInput>, mode: Option<SearchMode>) -> Result<SearchResult, String> {
    if window.label() != "main" { return Err("Use the main window to search folders".into()); }
    let mode = mode.unwrap_or_default();
    let query = mode.query(&query)?;
    let filters = SearchFilters::validate(filters)?;
    filters.validate_mode(mode)?;
    let slot = SearchSlot::claim()?;
    tauri::async_runtime::spawn_blocking(move || {
        // A dropped command future cannot release a slot while its worker is
        // still scanning. The slot is owned by the work, not the caller.
        let _slot = slot;
        search(Path::new(&folder), &query, show_hidden.unwrap_or(false), &filters, mode)
    })
        .await.map_err(|_| "Folder search was interrupted".to_owned())?
}
