//! Checked plain-file snapshots for an explicitly stepped visible row.
//! Listing metadata detects mismatches; it is not listing-time file identity.
use super::*;
use crate::navigation::{Kind, Row};

pub fn neighbor_eligible(row: &Row) -> bool {
    row.kind == Kind::File
        && row.path.file_name().and_then(|leaf| leaf.to_str()) == Some(row.name.as_str())
        && plain_type(&row.path)
        && row.modified.is_some()
        && row.size.is_some_and(|size| {
            image_preview::format(&row.path).is_none() || size <= image_preview::MAX_BYTES
        })
}

pub(super) const CHANGED: &str =
    "The file changed. Refresh the folder and open Quick Preview again.";

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[derive(Eq, PartialEq)]
pub(super) struct Stamp {
    pub(super) size: u64,
    pub(super) modified: std::time::SystemTime,
    #[cfg(target_os = "linux")]
    object: (u64, u64, String, i64, i64),
    #[cfg(target_os = "windows")]
    object: (u32, u64, i64, i64),
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn stamp(file: &File) -> Result<Stamp, String> {
    let info = file.metadata().map_err(|_| CHANGED)?;
    if !info.is_file() {
        return Err(CHANGED.into());
    }
    #[cfg(target_os = "linux")]
    let object = {
        use std::os::unix::fs::MetadataExt;
        if info.nlink() != 1 || info.ino() == 0 {
            return Err("Choose a regular, unlinked file.".into());
        }
        (
            info.dev(),
            info.ino(),
            crate::operation_linux_io::mount_id(file)?,
            info.ctime(),
            info.ctime_nsec(),
        )
    };
    #[cfg(target_os = "windows")]
    let object = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
            GetFileInformationByHandleEx,
        };
        let mut identity = BY_HANDLE_FILE_INFORMATION::default();
        let mut times = FILE_BASIC_INFO::default();
        let handle = file.as_raw_handle();
        // SAFETY: the checked file remains held; both output structs are
        // writable and their sizes match the selected Windows API classes.
        if unsafe { GetFileInformationByHandle(handle, &mut identity) } == 0
            || unsafe {
                GetFileInformationByHandleEx(
                    handle,
                    FileBasicInfo,
                    (&mut times as *mut FILE_BASIC_INFO).cast(),
                    std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                )
            } == 0
            || identity.nNumberOfLinks != 1
            || identity.nFileIndexHigh == 0 && identity.nFileIndexLow == 0
        {
            return Err("The checked file identity is unavailable.".into());
        }
        (
            identity.dwVolumeSerialNumber,
            (u64::from(identity.nFileIndexHigh) << 32) | u64::from(identity.nFileIndexLow),
            times.CreationTime,
            times.ChangeTime,
        )
    };
    Ok(Stamp {
        size: info.len(),
        modified: info.modified().map_err(|_| CHANGED)?,
        object,
    })
}

/// Opens the checked current displayed path and validates the observed
/// listing metadata. A same-size/same-mtime swap BEFORE the first checked
/// open cannot be proven from a Row. Never trust that metadata as identity.
pub fn read_neighbor(row: &Row) -> Result<Data, String> {
    if !neighbor_eligible(row) {
        return Ok(Data::Unsupported);
    }
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    return read_checked(row, read_plain);
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    Err("Quick Preview is unavailable on this platform".into())
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn read_checked<T>(
    row: &Row,
    load: impl FnOnce(&Path, File) -> Result<T, String>,
) -> Result<T, String> {
    with_file(&row.path, |held| {
        #[cfg(target_os = "linux")]
        crate::workspace_paths_linux::verify_write_directory(&held, &row.path)
            .map_err(|_| "This preview is unavailable on that filesystem.")?;
        let initial = stamp(&held)?;
        if Some(initial.size) != row.size
            || initial
                .modified
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|time| time.as_secs())
                != row.modified
        {
            return Err(CHANGED.into());
        }
        let copy = held.try_clone().map_err(|_| CHANGED)?;
        let result = load(&row.path, copy);
        // Validate the original object and current visible path while the
        // original descriptor (and Windows checked ancestors) is still held.
        if stamp(&held)? != initial
            || !with_file(&row.path, |rebound| stamp(&rebound))
                .is_ok_and(|current| current == initial)
        {
            return Err(CHANGED.into());
        }
        result
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf, time::UNIX_EPOCH};

    fn row(path: PathBuf) -> Row {
        let info = fs::metadata(&path).unwrap();
        Row {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            kind: Kind::File,
            size: Some(info.len()),
            modified: Some(
                info.modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        }
    }

    #[test]
    fn exact_nominated_file_loads_but_listing_mismatch_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let text = tmp.path().join("a.txt");
        fs::write(&text, "old").unwrap();
        let candidate = row(text.clone());
        assert!(matches!(read_neighbor(&candidate), Ok(Data::Text {value, ..}) if value == "old"));
        fs::write(&text, "longer").unwrap();
        assert!(read_neighbor(&candidate).err().unwrap().contains("changed"));
    }

    #[test]
    fn row_replaced_during_held_load_never_renders() {
        let tmp = tempfile::tempdir().unwrap();
        let text = tmp.path().join("a.txt");
        fs::write(&text, "old").unwrap();
        let candidate = row(text.clone());
        let result = read_checked(&candidate, |path, held| {
            fs::rename(path, tmp.path().join("old.txt")).unwrap();
            fs::write(path, "new").unwrap();
            read_plain(path, held)
        });
        assert!(result.err().unwrap().contains("changed"));
        assert_eq!(fs::read(&text).unwrap(), b"new");
        assert_eq!(fs::read(tmp.path().join("old.txt")).unwrap(), b"old");
    }

    #[test]
    fn changed_held_contents_and_links_are_refused() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let text = tmp.path().join("a.txt");
        fs::write(&text, "old").unwrap();
        let candidate = row(text.clone());
        let result = read_checked(&candidate, |path, held| {
            fs::write(path, "longer").unwrap();
            read_plain(path, held)
        });
        assert!(result.err().unwrap().contains("changed"));
        let linked = tmp.path().join("linked.txt");
        symlink(&text, &linked).unwrap();
        assert!(read_neighbor(&row(linked)).is_err());
        let hard = tmp.path().join("hard.txt");
        fs::hard_link(&text, &hard).unwrap();
        assert!(read_neighbor(&row(hard)).is_err());
    }
}
