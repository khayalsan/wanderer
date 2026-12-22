//! Linux-only source admission for a visible thumbnail. No generic preview
//! fallback: bind a checked local folder and its exact direct child without
//! opening either for data. Only an admitted held object gets reopened.
use super::{browse_stamp, checkpoint};
use crate::{
    editor_save_as::{open_beneath, open_home},
    navigation::Row,
    operation_linux_io::{checked_name, mount_id},
    workspace_paths_linux as paths,
};
use std::{
    fs::{self, File},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::UNIX_EPOCH,
};

const CHANGED: &str = "This photo or its folder changed. Refresh the folder and try again.";
const LOCAL: &str = "This thumbnail is unavailable on that filesystem.";
const DIRECT: &str = "This thumbnail is not a direct child of the active folder.";

fn live(cancel: &AtomicBool) -> Result<(), String> {
    checkpoint(|| cancel.load(Ordering::Relaxed))
}

fn descriptor(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn lexical_folder(folder: &Path) -> bool {
    folder.to_str().is_some_and(|path| {
        path == "/"
            || path.strip_prefix('/').is_some_and(|tail| {
                !tail.chars().any(char::is_control)
                    && tail
                        .split('/')
                        .all(|component| !matches!(component, "" | "." | ".."))
            })
    })
}

struct HeldFolder {
    file: File,
    device: u64,
    inode: u64,
    mount: String,
}

impl HeldFolder {
    fn open(path: &Path) -> Result<Self, String> {
        let root = open_home(Path::new("/"))?;
        let relative = path.strip_prefix("/").map_err(|_| DIRECT)?;
        let relative = if relative.as_os_str().is_empty() {
            Path::new(".")
        } else {
            relative
        };
        let file = open_beneath(&root, relative, libc::O_PATH | libc::O_DIRECTORY, 0)?;
        paths::checked_path(&file, path).map_err(|_| CHANGED)?;
        // Refuse unsupported backing filesystems before resolving any child.
        paths::verify_write_directory(&file, path).map_err(|_| LOCAL)?;
        let meta = file.metadata().map_err(|_| CHANGED)?;
        if !meta.is_dir() || meta.ino() == 0 {
            return Err(CHANGED.into());
        }
        Ok(Self {
            mount: mount_id(&file).map_err(|_| LOCAL)?,
            file,
            device: meta.dev(),
            inode: meta.ino(),
        })
    }

    fn same_identity(&self, other: &Self) -> bool {
        self.device == other.device && self.inode == other.inode && self.mount == other.mount
    }

    fn child(&self, row: &Row) -> Result<(File, browse_stamp::Stamp), String> {
        // Bind relative to the verified folder. The existing openat2 helper
        // refuses symlinks and magic links, including in the root resolution.
        let file = open_beneath(&self.file, Path::new(&row.name), libc::O_PATH, 0)?;
        require_same_mount(&self.mount, &file)?;
        paths::verify_write_directory(&file, &row.path).map_err(|_| LOCAL)?;
        if fs::read_link(descriptor(&file))
            .ok()
            .is_none_or(|visible| visible.as_os_str() != row.path.as_os_str())
        {
            return Err(CHANGED.into());
        }
        // Refuses anything except a regular, singly linked file and captures
        // dev/inode/mount/ctime as well as full mtime and size.
        let stamp = browse_stamp::stamp(&file)?;
        Ok((file, stamp))
    }
}

fn require_same_mount(expected: &str, file: &File) -> Result<(), String> {
    if mount_id(file).is_ok_and(|actual| actual == expected) {
        Ok(())
    } else {
        Err(LOCAL.into())
    }
}

struct Bound<'a> {
    path: &'a Path,
    row: &'a Row,
    folder: HeldFolder,
    item: File,
    original: browse_stamp::Stamp,
}

impl<'a> Bound<'a> {
    fn bind(path: &'a Path, row: &'a Row, cancel: &AtomicBool) -> Result<Self, String> {
        live(cancel)?;
        checked_name(&row.name).map_err(|_| DIRECT)?;
        if !lexical_folder(path) || path.join(&row.name).as_os_str() != row.path.as_os_str() {
            return Err(DIRECT.into());
        }
        let folder = HeldFolder::open(path)?;
        live(cancel)?;
        let (item, original) = folder.child(row)?;
        if Some(original.size) != row.size
            || original
                .modified
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|time| time.as_secs())
                != row.modified
        {
            return Err(CHANGED.into());
        }
        Ok(Self {
            path,
            row,
            folder,
            item,
            original,
        })
    }

    fn verify_current(&self, cancel: &AtomicBool) -> Result<(), String> {
        live(cancel)?;
        paths::checked_path(&self.folder.file, self.path).map_err(|_| CHANGED)?;
        let current = HeldFolder::open(self.path).map_err(|_| CHANGED)?;
        if !self.folder.same_identity(&current)
            || browse_stamp::stamp(&self.item)? != self.original
            || current.child(self.row).map_err(|_| CHANGED)?.1 != self.original
        {
            return Err(CHANGED.into());
        }
        live(cancel)
    }

    fn open_data(&self, cancel: &AtomicBool) -> Result<File, String> {
        self.verify_current(cancel)?;
        // This proc entry is the *already admitted* live O_PATH descriptor,
        // not a second caller-controlled pathname or a generic preview open.
        let opened = File::open(descriptor(&self.item))
            .map_err(|_| "This photo could not be read.".to_owned())?;
        #[cfg(test)]
        DATA_OPENS.with(|num| num.set(num.get() + 1));
        if browse_stamp::stamp(&opened)? != self.original {
            return Err(CHANGED.into());
        }
        self.verify_current(cancel)?;
        Ok(opened)
    }
}

pub(super) fn read<T>(
    folder: &Path,
    row: &Row,
    cancel: &AtomicBool,
    decode: impl FnOnce(File) -> Result<T, String>,
) -> Result<T, String> {
    let bound = Bound::bind(folder, row, cancel)?;
    let held = bound.open_data(cancel)?;
    let result = decode(held.try_clone().map_err(|_| CHANGED)?);
    // No post-decode O_RDONLY reopen. Keep the source and original directory
    // held until both the original open file and current attachment agree.
    if browse_stamp::stamp(&held)? != bound.original {
        return Err(CHANGED.into());
    }
    bound.verify_current(cancel)?;
    result
}

#[cfg(test)]
thread_local! {
    static DATA_OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::Kind;
    use std::io::Read;

    fn row(path: &Path) -> Row {
        let meta = fs::metadata(path).unwrap();
        Row {
            name: path.file_name().unwrap().to_str().unwrap().to_owned(),
            path: path.to_owned(),
            kind: Kind::File,
            size: Some(meta.len()),
            modified: Some(
                meta.modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        }
    }

    #[test]
    fn same_mount_visible_child_reads_once_and_never_reopens_for_post_check() {
        DATA_OPENS.with(|count| count.set(0));
        let synthetic = tempfile::tempdir().unwrap();
        let file = synthetic.path().join("Synthetic.png");
        fs::write(&file, b"checked synthetic bytes").unwrap();
        let item = row(&file);
        let result = read(
            synthetic.path(),
            &item,
            &AtomicBool::new(false),
            |mut held| {
                let mut data = Vec::new();
                held.read_to_end(&mut data).unwrap();
                Ok(data)
            },
        )
        .unwrap();
        assert_eq!(result, b"checked synthetic bytes");
        DATA_OPENS.with(|count| assert_eq!(count.get(), 1));
    }

    #[test]
    fn inaccurate_scope_names_policy_and_cancellation_never_open_data() {
        DATA_OPENS.with(|count| count.set(0));
        let synthetic = tempfile::tempdir().unwrap();
        let nested = synthetic.path().join("nested");
        fs::create_dir(&nested).unwrap();
        let file = nested.join("Synthetic.png");
        fs::write(&file, b"checked synthetic bytes").unwrap();
        let mut item = row(&file);
        let stopped = AtomicBool::new(true);
        let never = |_| -> Result<(), String> { panic!("refused source reached data") };
        assert!(
            read(&nested, &item, &stopped, never)
                .unwrap_err()
                .contains("stopped")
        );
        stopped.store(false, Ordering::Relaxed);
        assert_eq!(
            read(synthetic.path(), &item, &stopped, never).unwrap_err(),
            DIRECT
        );
        let nonexact = synthetic.path().join("nested/.");
        assert_eq!(read(&nonexact, &item, &stopped, never).unwrap_err(), DIRECT);
        item.name = "../Synthetic.png".into();
        assert_eq!(read(&nested, &item, &stopped, never).unwrap_err(), DIRECT);
        let mut item = row(&file);
        item.size = Some(0);
        assert_eq!(read(&nested, &item, &stopped, never).unwrap_err(), CHANGED);
        let policy_row = Row {
            name: "NeverRead.png".into(),
            path: PathBuf::from("/proc/NeverRead.png"),
            kind: Kind::File,
            size: Some(4),
            modified: Some(0),
        };
        assert_eq!(
            read(Path::new("/proc"), &policy_row, &stopped, never).unwrap_err(),
            LOCAL
        );
        DATA_OPENS.with(|count| assert_eq!(count.get(), 0));
    }

    #[test]
    fn real_nested_mount_differs_without_mounting_anything() {
        // /proc is already a different mounted child of / on the Linux host.
        // Both descriptors are metadata-only; never treat /proc as a source.
        let root = open_home(Path::new("/")).unwrap();
        let host =
            open_beneath(&root, Path::new("."), libc::O_PATH | libc::O_DIRECTORY, 0).unwrap();
        let proc = open_beneath(
            &root,
            Path::new("proc"),
            libc::O_PATH | libc::O_DIRECTORY,
            0,
        )
        .unwrap();
        assert_ne!(mount_id(&host).unwrap(), mount_id(&proc).unwrap());
        assert_eq!(
            require_same_mount(&mount_id(&host).unwrap(), &proc).unwrap_err(),
            LOCAL
        );
    }

    #[test]
    fn changed_held_folder_and_same_byte_source_before_data_fail_closed() {
        DATA_OPENS.with(|count| count.set(0));
        let synthetic = tempfile::tempdir().unwrap();
        let folder = synthetic.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let path = folder.join("Synthetic.png");
        fs::write(&path, b"same bytes").unwrap();
        let item = row(&path);
        let live = AtomicBool::new(false);
        let bound = Bound::bind(&folder, &item, &live).unwrap();
        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        fs::rename(&path, folder.join("original.png")).unwrap();
        fs::write(&path, b"same bytes").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(mtime))
            .unwrap();
        assert_eq!(bound.open_data(&live).unwrap_err(), CHANGED);

        let item = row(&path);
        let bound = Bound::bind(&folder, &item, &live).unwrap();
        fs::rename(&folder, synthetic.path().join("old-folder")).unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(&path, b"same bytes").unwrap();
        assert_eq!(bound.open_data(&live).unwrap_err(), CHANGED);
        DATA_OPENS.with(|count| assert_eq!(count.get(), 0));
    }
}
