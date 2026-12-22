//! Bounded Windows Shell file clipboard inspection. Files are opened for
//! attributes only; the returned display metadata is not a transfer receipt.

use crate::{
    operation_journal::Identity,
    operation_windows_handles::{checked_name, inspect},
    workspace_paths_windows::{LocalFolder, local_scope},
};
use std::{
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions},
    marker::PhantomData,
    mem::{offset_of, size_of},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    rc::Rc,
};
use windows::Win32::{
    Foundation::{HGLOBAL, HWND},
    Globalization::{CP_ACP, MB_ERR_INVALID_CHARS, MultiByteToWideChar},
    System::{
        DataExchange::{
            CloseClipboard, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
            IsClipboardFormatAvailable, OpenClipboard,
        },
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::CF_HDROP,
    },
    UI::Shell::DROPFILES,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

const MAX_ITEMS: usize = 1024;
const MAX_PATH_UNITS: usize = 32_766;
const MAX_BYTES: usize = 1024 * 1024;
const MAX_ANCESTOR_HANDLES: usize = 4096;
const FILE_LIST: u32 = CF_HDROP.0 as u32;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    pub(crate) dos_path: String,
    pub(crate) native_path: String,
    pub(crate) identity: Identity,
    pub(crate) directory: bool,
}

pub(crate) struct Prepared {
    pub(crate) entries: Vec<Entry>,
    parents: HashMap<PathBuf, LocalFolder>,
    _held: Vec<File>,
}

pub(crate) fn prepare(paths: &[String]) -> Result<Prepared, String> {
    if paths.is_empty() || paths.len() > MAX_ITEMS {
        return Err(format!("Choose between 1 and {MAX_ITEMS} files or folders"));
    }
    let mut size = size_of::<DROPFILES>() + 2;
    let mut parents = HashMap::new();
    let mut held = Vec::with_capacity(paths.len());
    let mut entries = Vec::with_capacity(paths.len());
    let mut unique = HashSet::new();
    let mut total_ancestors = 0usize;
    for input in paths {
        if input.encode_utf16().take(MAX_PATH_UNITS + 1).count() > MAX_PATH_UNITS {
            return Err("A Clipboard path is too long".into());
        }
        let path = Path::new(input);
        let parent = path
            .parent()
            .ok_or("Choose files or folders on a mounted local drive")?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("A Clipboard path has no file name")?;
        checked_name(name)?;
        // Path components can normalize away a dot or trailing separator.
        // Do not turn that alternate spelling into a different operation.
        if path.as_os_str() != parent.join(name).as_os_str() {
            return Err("A Clipboard path is not an ordinary local file or folder".into());
        }
        if !parents.contains_key(parent) {
            total_ancestors += parent.components().count();
            if total_ancestors > MAX_ANCESTOR_HANDLES {
                return Err("Too many folder paths in the Clipboard selection".into());
            }
            parents.insert(parent.to_path_buf(), local_scope(parent)?);
        }
        let folder = parents
            .get(parent)
            .ok_or("Clipboard folder is unavailable")?;
        let native = folder.io_path().join(name);
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&native)
            .map_err(|error| format!("Could not open {name} ({error})"))?;
        let directory = file
            .metadata()
            .map_err(|_| "A Clipboard item is unavailable")?
            .is_dir();
        let identity = inspect(&file, &native, folder.volume_root(), directory)?.identity;
        if !unique.insert((
            identity.volume.to_ascii_lowercase(),
            identity.serial,
            identity.file_id,
            identity.created,
        )) {
            return Err("The Clipboard contains the same item more than once".into());
        }
        let native_path = native
            .into_os_string()
            .into_string()
            .map_err(|_| "A Clipboard path cannot be represented")?;
        let dos = folder
            .identity()
            .join(name)
            .into_os_string()
            .into_string()
            .map_err(|_| "A Clipboard path cannot be represented")?;
        let dos_path = dos.strip_prefix(r"\\?\").unwrap_or(&dos).to_owned();
        let units = native_path.encode_utf16().count();
        if units > MAX_PATH_UNITS {
            return Err("A Clipboard path is too long".into());
        }
        size += 2 * (units + 1);
        if size > MAX_BYTES {
            return Err("The Clipboard file list is too large".into());
        }
        held.push(file);
        entries.push(Entry {
            dos_path,
            native_path,
            identity,
            directory,
        });
    }
    Ok(Prepared {
        entries,
        parents,
        _held: held,
    })
}

impl Prepared {
    pub(crate) fn verify_roots(&self) -> Result<(), String> {
        for parent in self.parents.values() {
            parent.verify_drive_mapping()?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Stamp {
    pub(crate) sequence: u32,
    pub(crate) owner: isize,
}

impl Stamp {
    fn is_current(self) -> bool {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let owner = unsafe { GetClipboardOwner() }
            .map(|owner| owner.0 as isize)
            .unwrap_or(0);
        self.sequence == sequence
            && self.owner == owner
            && unsafe { GetClipboardSequenceNumber() } == sequence
    }
}

// The Win32 clipboard lock is thread-affine; no worker can use or release
// another thread's guard. Read calls never claim or empty the clipboard.
pub(crate) struct Clipboard(PhantomData<Rc<()>>);

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

impl Clipboard {
    pub(crate) fn open(owner: Option<HWND>) -> Result<Self, String> {
        unsafe { OpenClipboard(owner) }.map_err(|_| "Windows Clipboard is busy. Try again.")?;
        Ok(Self(PhantomData))
    }

    pub(crate) fn has_format(&self, format: u32) -> bool {
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    }

    pub(crate) fn has_file_list(&self) -> bool {
        self.has_format(FILE_LIST)
    }

    pub(crate) fn file_paths(&self) -> Result<Vec<String>, String> {
        decode(&self.read_global(FILE_LIST, MAX_BYTES)?)
    }

    pub(crate) fn stamp(&self) -> Result<Stamp, String> {
        // Read only after resolving the requested formats, before unlocking.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if sequence == 0 {
            return Err("Windows could not identify this Clipboard selection".into());
        }
        let owner = unsafe { GetClipboardOwner() }
            .map(|owner| owner.0 as isize)
            .unwrap_or(0);
        Ok(Stamp { sequence, owner })
    }

    pub(crate) fn read_global(&self, format: u32, limit: usize) -> Result<Vec<u8>, String> {
        let handle = HGLOBAL(
            unsafe { GetClipboardData(format) }
                .map_err(|_| "Clipboard data is unavailable")?
                .0,
        );
        // The OS owns the handle and keeps it valid while we hold the clipboard.
        let len = unsafe { GlobalSize(handle) };
        if len == 0 || len > limit {
            return Err("Clipboard data is invalid or too large".into());
        }
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            return Err("Clipboard data is unavailable".into());
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) }.to_vec();
        let _ = unsafe { GlobalUnlock(handle) };
        Ok(bytes)
    }
}

pub(crate) fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn exact_ansi(input: &[u8]) -> Result<String, String> {
    let len = unsafe { MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, input, None) };
    if len <= 0 || len as usize > MAX_PATH_UNITS {
        return Err("An ANSI Clipboard path is invalid or too long".into());
    }
    let mut wide = vec![0; len as usize];
    if unsafe { MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, input, Some(&mut wide)) } != len {
        return Err("An ANSI Clipboard path could not be decoded".into());
    }
    String::from_utf16(&wide).map_err(|_| "An ANSI Clipboard path could not be represented".into())
}

fn decode(bytes: &[u8]) -> Result<Vec<String>, String> {
    let malformed = "Clipboard does not contain a complete Windows file list";
    let offset = u32_at(bytes, 0).ok_or(malformed)? as usize;
    if offset < size_of::<DROPFILES>() {
        return Err(malformed.into());
    }
    let body = bytes.get(offset..).ok_or(malformed)?;
    let wide = u32_at(bytes, offset_of!(DROPFILES, fWide)).ok_or(malformed)? != 0;
    if wide && offset % 2 != 0 {
        return Err(malformed.into());
    }
    let mut paths = Vec::new();
    if wide {
        let mut word_buffer = Vec::new();
        for pair in body.chunks_exact(2) {
            let word = u16::from_le_bytes([pair[0], pair[1]]);
            if word == 0 {
                if word_buffer.is_empty() {
                    return if paths.is_empty() {
                        Err(malformed.into())
                    } else {
                        Ok(paths)
                    };
                }
                if paths.len() == MAX_ITEMS {
                    return Err("Too many Clipboard files or folders".into());
                }
                paths.push(
                    String::from_utf16(&word_buffer)
                        .map_err(|_| "A Clipboard path contains invalid Unicode")?,
                );
                word_buffer.clear();
            } else {
                if word_buffer.len() == MAX_PATH_UNITS {
                    return Err("A Clipboard path is too long".into());
                }
                word_buffer.push(word);
            }
        }
    } else {
        let mut start = 0;
        for (end, byte) in body.iter().enumerate() {
            if *byte != 0 {
                continue;
            }
            if start == end {
                return if paths.is_empty() {
                    Err(malformed.into())
                } else {
                    Ok(paths)
                };
            }
            if paths.len() == MAX_ITEMS {
                return Err("Too many Clipboard files or folders".into());
            }
            if end - start > 4 * MAX_PATH_UNITS {
                return Err("A Clipboard path is too long".into());
            }
            paths.push(exact_ansi(&body[start..end])?);
            start = end + 1;
        }
    }
    Err(malformed.into())
}

/// Display information only. Never pass these strings to an opener, parser,
/// or transfer command as authority.
#[derive(Debug, Eq, PartialEq)]
pub struct ClipboardFile {
    path: String,
    directory: bool,
}

impl ClipboardFile {
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn is_directory(&self) -> bool {
        self.directory
    }
}

#[derive(Debug)]
pub struct Inspection {
    entries: Vec<ClipboardFile>,
    stamp: Stamp,
}

impl Inspection {
    pub fn entries(&self) -> &[ClipboardFile] {
        &self.entries
    }

    /// A cheap UI staleness hint; even a current inspection cannot authorize
    /// clipboard transfer or filesystem mutation.
    pub fn is_current(&self) -> bool {
        self.stamp.is_current()
    }
}

/// Inspect a native CF_HDROP file list on explicit request only. Call from a
/// background worker, since OS-delayed rendering and metadata I/O can block.
/// Never reads text, images, move effects, or non-file clipboard formats.
/// A missing file format returns None; malformed or nonlocal entries fail.
pub fn inspect_file_clipboard() -> Result<Option<Inspection>, String> {
    let (paths, stamp) = {
        let clipboard = Clipboard::open(None)?;
        if !clipboard.has_file_list() {
            return Ok(None);
        }
        let paths = clipboard.file_paths()?;
        (paths, clipboard.stamp()?)
    };

    // Release the clipboard lock before opening checked local files and
    // folders. Retain all handles through mapping and selection rechecks.
    let prepared = prepare(&paths)?;
    prepared.verify_roots()?;
    if !stamp.is_current() {
        return Err("Clipboard changed. Inspect it again.".into());
    }
    let entries = prepared
        .entries
        .into_iter()
        .map(|entry| ClipboardFile {
            path: entry.dos_path,
            directory: entry.directory,
        })
        .collect();
    Ok(Some(Inspection { entries, stamp }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(wide: bool) -> Vec<u8> {
        let mut bytes = vec![0; size_of::<DROPFILES>()];
        bytes[..4].copy_from_slice(&(size_of::<DROPFILES>() as u32).to_le_bytes());
        let position = offset_of!(DROPFILES, fWide);
        bytes[position..position + 4].copy_from_slice(&u32::from(wide).to_le_bytes());
        bytes
    }

    fn wide_list(paths: &[&str]) -> Vec<u8> {
        let mut bytes = header(true);
        for path in paths {
            bytes.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        bytes.extend([0, 0]);
        bytes
    }

    #[test]
    fn decodes_exact_unicode_and_ansi_native_lists_in_order() {
        let paths = [r"C:\Fixture\café notice.txt", r"D:\Fixture\日本語"];
        assert_eq!(decode(&wide_list(&paths)).unwrap(), paths);
        let mut ansi = header(false);
        ansi.extend(b"C:\\Fixture\\note.txt\x00D:\\Fixture\\camp\x00\x00");
        assert_eq!(
            decode(&ansi).unwrap(),
            [r"C:\Fixture\note.txt", r"D:\Fixture\camp"]
        );
    }

    #[test]
    fn rejects_incomplete_misaligned_or_invalid_utf16_lists() {
        assert!(decode(&[]).is_err());
        assert!(decode(&wide_list(&[])).is_err());
        let mut bytes = wide_list(&[r"C:\Fixture\note.txt"]);
        bytes.truncate(bytes.len() - 2);
        assert!(decode(&bytes).is_err());
        bytes[..4].copy_from_slice(&((size_of::<DROPFILES>() + 1) as u32).to_le_bytes());
        assert!(decode(&bytes).is_err());
        let mut invalid = header(true);
        invalid.extend([0xd800_u16, 0, 0].into_iter().flat_map(u16::to_le_bytes));
        assert!(decode(&invalid).is_err());
    }

    #[test]
    fn rejects_item_and_path_counts_beyond_the_same_legacy_bounds() {
        let names = vec![r"C:\Tiny"; MAX_ITEMS];
        assert_eq!(decode(&wide_list(&names)).unwrap().len(), MAX_ITEMS);
        let too_many = vec![r"C:\Tiny"; MAX_ITEMS + 1];
        assert!(decode(&wide_list(&too_many)).is_err());
        let max_path = "a".repeat(MAX_PATH_UNITS);
        assert_eq!(decode(&wide_list(&[&max_path])).unwrap(), [max_path]);
        let long_path = "a".repeat(MAX_PATH_UNITS + 1);
        assert!(decode(&wide_list(&[&long_path])).is_err());
    }

    #[test]
    #[ignore = "copy only a disposable local Explorer fixture to the native Windows Clipboard first"]
    fn native_explorer_fixture_is_read_without_changing_the_clipboard() {
        let expected = std::env::var("WANDERER_TEST_FILE_CLIPBOARD")
            .expect("set WANDERER_TEST_FILE_CLIPBOARD to the disposable local file");
        let first = inspect_file_clipboard()
            .expect("read clipboard")
            .expect("Explorer CF_HDROP");
        assert!(
            first
                .entries()
                .iter()
                .any(|row| { !row.is_directory() && row.path().eq_ignore_ascii_case(&expected) })
        );
        assert!(first.is_current());
        let second = inspect_file_clipboard()
            .expect("reread clipboard")
            .expect("same file list");
        assert_eq!(first.stamp, second.stamp);
        assert_eq!(first.entries(), second.entries());
        assert!(first.is_current());
    }
}
