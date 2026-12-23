//! Read-only Linux snapshots of ordinary public text files under the same
//! checked local Home mount, plus optional explicit private sibling publication.
use crate::{
    editor_save_as::open_beneath, filesystem, operation_linux_io::mount_id,
    workspace_paths_linux as paths,
};
use std::{
    fs::{File, Metadata, OpenOptions},
    io,
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf},
};

mod save_as;
mod session;
pub use save_as::{ReviewedTextCopy, SaveAsOutcome, TextCopyProposal};
pub use session::TextCopySession;

pub const MAX_BYTES: usize = 64 * 1024;
const UNSUPPORTED: &str = "Choose an owned, unlinked, ordinary .txt file.";
const TOO_LARGE: &str = "Text drafts are limited to 64 KiB.";
const INVALID_TEXT: &str = "This file is not supported as plain UTF-8 text.";
const OUTSIDE_HOME: &str =
    "Text drafts are only available for public files on the local Home mount.";
const STALE: &str = "The source file or its folder changed. Reopen it to start a new draft.";

#[derive(PartialEq, Eq)]
struct Object {
    device: u64,
    inode: u64,
    mount: String,
}

impl Object {
    fn read(file: &File, metadata: &Metadata) -> Result<Self, String> {
        if metadata.ino() == 0 {
            return Err("File identity is unavailable.".into());
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            mount: mount_id(file)?,
        })
    }
}

#[derive(PartialEq, Eq)]
struct Stamp {
    object: Object,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    owner: u32,
    group: u32,
    mode: u32,
}

impl Stamp {
    fn read(file: &File) -> Result<Self, String> {
        let metadata = file.metadata().map_err(|_| STALE)?;
        // SAFETY: geteuid takes no pointers; flistxattr with a null buffer and
        // size zero asks only for the length and cannot write to memory.
        if !plain(&metadata)
            || unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } != 0
        {
            return Err(UNSUPPORTED.into());
        }
        if metadata.len() > MAX_BYTES as u64 {
            return Err(TOO_LARGE.into());
        }
        Ok(Self {
            object: Object::read(file, &metadata)?,
            length: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
            owner: metadata.uid(),
            group: metadata.gid(),
            mode: metadata.mode(),
        })
    }
}

fn plain(metadata: &Metadata) -> bool {
    metadata.is_file()
        && metadata.nlink() == 1
        // SAFETY: geteuid takes no arguments.
        && metadata.uid() == unsafe { libc::geteuid() }
        && metadata.mode() & 0o7111 == 0
}

struct Folder {
    path: PathBuf,
    held: File,
    object: Object,
}

impl Folder {
    fn bind(path: &Path, held: File) -> Result<Self, String> {
        require_path(&held, path)?;
        paths::verify_write_directory(&held, path)?;
        let meta = held
            .metadata()
            .map_err(|_| "Folder identity is unavailable.")?;
        if !meta.is_dir() {
            return Err(OUTSIDE_HOME.into());
        }
        Ok(Self {
            path: path.to_owned(),
            object: Object::read(&held, &meta)?,
            held,
        })
    }

    fn rebind(&self, current: &Folder) -> Result<(), String> {
        require_path(&self.held, &self.path)?;
        if self.object != current.object {
            return Err(STALE.into());
        }
        Ok(())
    }
}

fn require_path(file: &File, path: &Path) -> Result<(), String> {
    if paths::checked_path(file, path).ok().as_deref() != Some(path) {
        return Err(STALE.into());
    }
    Ok(())
}

fn relative_source<'a>(home: &Path, source: &'a Path) -> Result<&'a Path, String> {
    if !home.is_absolute() || home == Path::new("/") {
        return Err(OUTSIDE_HOME.into());
    }
    let relative = source.strip_prefix(home).map_err(|_| OUTSIDE_HOME)?;
    if relative.components().any(|component| {
        !matches!(component, Component::Normal(name)
            if name.to_str().is_some_and(|name| !name.starts_with('.') && !name.chars().any(char::is_control)))
    }) {
        return Err(OUTSIDE_HOME.into());
    }
    if !source
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
    {
        return Err(UNSUPPORTED.into());
    }
    Ok(relative)
}

fn bind_parent(home: &Folder, source_relative: &Path) -> Result<Folder, String> {
    let relative = source_relative.parent().ok_or(OUTSIDE_HOME)?;
    let leaf = if relative.as_os_str().is_empty() {
        Path::new(".")
    } else {
        relative
    };
    let fd = open_beneath(&home.held, leaf, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
    let parent = Folder::bind(&home.path.join(relative), fd)?;
    if parent.object.mount != home.object.mount {
        return Err(OUTSIDE_HOME.into());
    }
    Ok(parent)
}

fn bind_source(parent: &Folder, leaf: &Path) -> Result<File, String> {
    let expected = parent.path.join(leaf);
    // O_PATH inspects only; don't open FIFOs or devices for data even if a
    // snapshot pathname has been replaced since listing.
    let pinned = open_beneath(&parent.held, leaf, libc::O_PATH, 0)?;
    require_path(&pinned, &expected)?;
    let metadata = pinned.metadata().map_err(|_| STALE)?;
    if !plain(&metadata) {
        return Err(UNSUPPORTED.into());
    }
    let object = Object::read(&pinned, &metadata)?;
    if object.mount != parent.object.mount {
        return Err(OUTSIDE_HOME.into());
    }
    // This is the kernel's descriptor path to our own verified handle, not
    // an input path. The pinned descriptor remains owned through validation.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
        .map_err(|_| "The source could not be read.")?;
    require_path(&file, &expected)?;
    if Object::read(&file, &file.metadata().map_err(|_| STALE)?)? != object {
        return Err(STALE.into());
    }
    Ok(file)
}

fn stable_bytes(file: &File) -> Result<(Stamp, Vec<u8>), String> {
    let before = Stamp::read(file)?;
    // Positional reads never change the held descriptor's offset. The one
    // extra byte distinguishes a growing file from its old-length prefix.
    let mut bytes = vec![0; before.length as usize + 1];
    let mut read = 0;
    while read < bytes.len() {
        match file.read_at(&mut bytes[read..], read as u64) {
            Ok(0) => break,
            Ok(count) => read += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("The source could not be read.".into()),
        }
    }
    let after = Stamp::read(file)?;
    if before != after || read != before.length as usize {
        return Err(STALE.into());
    }
    bytes.truncate(read);
    Ok((after, bytes))
}

/// A verified snapshot, not permission to replace the source or make implicit
/// writes. The held descriptors and exact original bytes remain private.
pub struct PreparedTextDraft {
    home: Folder,
    parent: Folder,
    source: PathBuf,
    held: File,
    stamp: Stamp,
    text: String,
}

impl PreparedTextDraft {
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Exact UTF-8 as read: no lossy decoding, truncation, BOM removal or
    /// newline conversion. No final newline is synthesized.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Checks the original held objects and reopens the current name through
    /// the same path policy. Verification is observational, not a lock against
    /// changes by other processes after this call.
    pub fn verify(&self) -> Result<(), String> {
        self.verify_current().map_err(|_| STALE.into())
    }

    fn verify_current(&self) -> Result<(), String> {
        require_path(&self.held, &self.source)?;
        let relative = relative_source(&self.home.path, &self.source)?;
        let home = Folder::bind(&self.home.path, paths::directory(&self.home.path)?)?;
        self.home.rebind(&home)?;
        let parent = bind_parent(&home, relative)?;
        self.parent.rebind(&parent)?;
        let leaf = Path::new(relative.file_name().ok_or(UNSUPPORTED)?);
        let file = bind_source(&parent, leaf)?;
        let (current, bytes) = stable_bytes(&file)?;
        if current != self.stamp
            || bytes != self.text.as_bytes()
            || Stamp::read(&self.held)? != self.stamp
        {
            return Err(STALE.into());
        }
        // Validate path bindings again after the bounded reread.
        require_path(&self.held, &self.source)?;
        require_path(&self.parent.held, &self.parent.path)?;
        require_path(&self.home.held, &self.home.path)
    }
}

/// Opens a fresh draft only inside the app's checked Home policy.
pub fn prepare(source: &Path) -> Result<PreparedTextDraft, String> {
    let home = filesystem::home()?;
    prepare_inside(&home, source)
}

fn prepare_inside(home: &Path, source: &Path) -> Result<PreparedTextDraft, String> {
    let relative = relative_source(home, source)?;
    let home = Folder::bind(home, paths::directory(home)?)?;
    let parent = bind_parent(&home, relative)?;
    let leaf = Path::new(relative.file_name().ok_or(UNSUPPORTED)?);
    let held = bind_source(&parent, leaf)?;
    let (stamp, raw) = stable_bytes(&held)?;
    let text = String::from_utf8(raw).map_err(|_| INVALID_TEXT)?;
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return Err(INVALID_TEXT.into());
    }
    let draft = PreparedTextDraft {
        home,
        parent,
        source: source.to_owned(),
        held,
        stamp,
        text,
    };
    draft.verify()?;
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        ffi::CString,
        fs,
        os::unix::{
            ffi::OsStrExt,
            fs::{PermissionsExt, symlink},
        },
    };

    struct Fixture {
        _root: tempfile::TempDir,
        home: PathBuf,
        parent: PathBuf,
        source: PathBuf,
    }

    impl Fixture {
        fn new(bytes: &[u8]) -> Self {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("Home");
            let parent = home.join("Notes folder");
            fs::create_dir_all(&parent).unwrap();
            let source = parent.join("Exact.txt");
            fs::write(&source, bytes).unwrap();
            Self {
                _root: root,
                home,
                parent,
                source,
            }
        }

        fn prepare(&self) -> Result<PreparedTextDraft, String> {
            prepare_inside(&self.home, &self.source)
        }
    }

    #[test]
    fn preserves_exact_utf8_bytes_bom_and_mixed_line_endings_without_creating_anything() {
        let bytes = "\u{feff}日本\r\nemoji 🧭\tspaces \rlast\nno-final-newline".as_bytes();
        let fixture = Fixture::new(bytes);
        let draft = fixture.prepare().unwrap();
        assert_eq!(draft.source(), fixture.source);
        assert_eq!(draft.text().as_bytes(), bytes);
        assert!(draft.verify().is_ok());
        assert!(draft.verify().is_ok());
        assert_eq!(fs::read(&fixture.source).unwrap(), bytes);
        assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&fixture.home).unwrap().count(), 1);

        // A direct child of Home has no relative parent component.
        let direct = fixture.home.join("Zero.TXT");
        fs::write(&direct, b"").unwrap();
        let empty = prepare_inside(&fixture.home, &direct).unwrap();
        assert_eq!(empty.text(), "");
        assert!(empty.verify().is_ok());
    }

    #[test]
    fn rejects_oversized_invalid_and_non_public_sources_without_truncating_a_draft() {
        let fixture = Fixture::new(&vec![b'x'; MAX_BYTES]);
        assert_eq!(fixture.prepare().unwrap().text().len(), MAX_BYTES);
        fs::write(&fixture.source, vec![b'x'; MAX_BYTES + 1]).unwrap();
        assert_eq!(fixture.prepare().err().as_deref(), Some(TOO_LARGE));
        for bytes in [
            b"x\0y".as_slice(),
            b"before\xffafter",
            b"x\x1by",
            b"x\xc2\x85y",
        ] {
            fs::write(&fixture.source, bytes).unwrap();
            assert_eq!(fixture.prepare().err().as_deref(), Some(INVALID_TEXT));
        }
        let hidden_parent = fixture.home.join(".private");
        fs::create_dir(&hidden_parent).unwrap();
        let outside = fixture._root.path().join("Outside.txt");
        for path in [
            fixture.parent.join(".Hidden.txt"),
            fixture.parent.join("Marked\nname.txt"),
            fixture.parent.join("Not-a-text.md"),
            hidden_parent.join("Public-looking.txt"),
            outside,
        ] {
            fs::write(&path, b"valid text").unwrap();
            assert!(prepare_inside(&fixture.home, &path).is_err());
        }
        assert!(prepare_inside(Path::new("/"), &fixture.source).is_err());
    }

    #[test]
    fn rejects_unsafe_file_objects_and_intermediate_symlinks_without_opening_them() {
        let fixture = Fixture::new(b"plain text");
        let alias = fixture.parent.join("Hardlink.txt");
        fs::hard_link(&fixture.source, &alias).unwrap();
        assert!(fixture.prepare().is_err());
        assert!(prepare_inside(&fixture.home, &alias).is_err());
        fs::remove_file(&alias).unwrap();
        let link = fixture.parent.join("Symlink.txt");
        symlink(&fixture.source, &link).unwrap();
        assert!(prepare_inside(&fixture.home, &link).is_err());
        let dir_link = fixture.home.join("Folder link");
        symlink(&fixture.parent, &dir_link).unwrap();
        assert!(prepare_inside(&fixture.home, &dir_link.join("Exact.txt")).is_err());
        let fifo = fixture.parent.join("Named pipe.txt");
        let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: test-only fixture with a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
        assert!(prepare_inside(&fixture.home, &fifo).is_err());
        let folder = fixture.parent.join("Directory.txt");
        fs::create_dir(&folder).unwrap();
        assert!(prepare_inside(&fixture.home, &folder).is_err());
        fs::set_permissions(&fixture.source, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(fixture.prepare().is_err());
    }

    #[test]
    fn old_draft_never_rebinds_to_an_edit_or_same_byte_replacement() {
        let fixture = Fixture::new(b"original");
        let initial = fixture.prepare().unwrap();
        fs::write(&fixture.source, b"different content").unwrap();
        assert_eq!(initial.verify().err().as_deref(), Some(STALE));
        assert_eq!(initial.text(), "original");

        let current = fixture.prepare().unwrap();
        let parked = fixture.parent.join("Parked.txt");
        fs::rename(&fixture.source, &parked).unwrap();
        fs::write(&fixture.source, b"different content").unwrap();
        assert_eq!(current.verify().err().as_deref(), Some(STALE));
        let replacement = fixture.prepare().unwrap();
        assert!(replacement.verify().is_ok());

        let alias = fixture.parent.join("Now-linked.txt");
        fs::hard_link(&fixture.source, &alias).unwrap();
        assert_eq!(replacement.verify().err().as_deref(), Some(STALE));
        assert_eq!(fs::read(&parked).unwrap(), b"different content");
    }

    #[test]
    fn parent_and_home_replacements_invalidate_the_held_scope() {
        let fixture = Fixture::new(b"same bytes");
        let draft = fixture.prepare().unwrap();
        let old_parent = fixture.home.join("Moved parent");
        fs::rename(&fixture.parent, &old_parent).unwrap();
        fs::create_dir(&fixture.parent).unwrap();
        fs::write(&fixture.source, b"same bytes").unwrap();
        assert_eq!(draft.verify().err().as_deref(), Some(STALE));

        let newer = fixture.prepare().unwrap();
        let old_home = fixture._root.path().join("Moved Home");
        fs::rename(&fixture.home, &old_home).unwrap();
        fs::create_dir_all(&fixture.parent).unwrap();
        fs::write(&fixture.source, b"same bytes").unwrap();
        assert_eq!(newer.verify().err().as_deref(), Some(STALE));
        assert_eq!(fs::read(&fixture.source).unwrap(), b"same bytes");
    }
}
