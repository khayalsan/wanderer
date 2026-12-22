//! Linux one-file Create ZIP. The dialog owns a short-lived, move-only
//! review; a listing row or ZIP name alone cannot create anything.
use crate::{
    editor_save_as::open_beneath,
    navigation::{Kind, Row},
    operation_linux_io::mount_id,
    workspace_paths_linux as paths,
    zip_directory::safe_member,
    zip_writer::{Input, MAX_EACH, write_zip},
};
use std::{
    ffi::{CStr, CString},
    fs::{self, File},
    io::{self, Read},
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::MetadataExt,
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_FILENAME_BYTES: usize = 200;
const REVIEW_TTL: Duration = Duration::from_secs(300);
const STALE: &str = "The reviewed file or folder changed. Review the archive again.";
const EXPIRED: &str = "This ZIP review expired. Review the archive again.";
const OCCUPIED: &str = "An item with that archive name already exists.";
const PROTECTED: &str = "The file's protections could not be ruled out.";
const STAGE: &str = "This folder could not prepare a private ZIP archive.";
const MAX_ARCHIVE: u64 = 20 * 1024 * 1024;

#[derive(Debug, Eq, PartialEq)]
pub struct Receipt {
    pub source: PathBuf,
    pub member: String,
    pub size: u64,
    pub output: PathBuf,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Publication {
    Created(PathBuf),
    /// The link succeeded; subsequent checks could not confirm durability or
    /// visible identity. Inspect the folder; do not retry or remove anything.
    CreatedNeedsVerification,
}

pub struct ReviewedZip {
    receipt: Receipt,
    parent: Folder,
    source: File,
    source_stamp: Stamp,
    output: CString,
    reviewed: Instant,
}

#[derive(Eq, PartialEq)]
struct Identity {
    device: u64,
    inode: u64,
    mount: String,
}

impl Identity {
    fn read(file: &File, meta: &fs::Metadata) -> Result<Self, String> {
        if meta.ino() == 0 {
            return Err(STALE.into());
        }
        Ok(Self {
            device: meta.dev(),
            inode: meta.ino(),
            mount: mount_id(file)?,
        })
    }

    fn same_mount(&self, other: &Self) -> bool {
        self.device == other.device && self.mount == other.mount
    }
}

struct Folder {
    path: PathBuf,
    fd: File,
    identity: Identity,
}

impl Folder {
    fn open(path: &Path) -> Result<Self, String> {
        let fd = paths::directory(path)?;
        require_path(&fd, path)?;
        paths::verify_write_directory(&fd, path)?;
        let meta = fd.metadata().map_err(|_| STALE)?;
        let identity = Identity::read(&fd, &meta)?;
        Ok(Self {
            path: path.to_owned(),
            fd,
            identity,
        })
    }

    fn check(&self) -> Result<(), String> {
        require_path(&self.fd, &self.path)?;
        if Self::open(&self.path).is_ok_and(|current| current.identity == self.identity) {
            Ok(())
        } else {
            Err(STALE.into())
        }
    }

    fn vacant(&self, leaf: &CStr) -> Result<(), String> {
        let mut stat = MaybeUninit::<libc::stat>::uninit();
        // Only the already-checked literal child of the held directory; no
        // symbolic link is followed and no last-component mount is triggered.
        let result = unsafe {
            libc::fstatat(
                self.fd.as_raw_fd(),
                leaf.as_ptr(),
                stat.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT,
            )
        };
        if result == 0 {
            Err(OCCUPIED.into())
        } else if io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
            Ok(())
        } else {
            Err("The archive name could not be checked.".into())
        }
    }
}

#[derive(Eq, PartialEq)]
struct Stamp {
    identity: Identity,
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    uid: u32,
    gid: u32,
    mode: u32,
}

impl Stamp {
    fn read(file: &File) -> Result<Self, String> {
        let meta = file.metadata().map_err(|_| STALE)?;
        // Use the same conservative ordinary-file policy as checked text.
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o7111 != 0
        {
            return Err("Choose one owned regular file without links or special permissions.".into());
        }
        if meta.len() > MAX_EACH {
            return Err("Choose a file no larger than 16 MiB.".into());
        }
        Ok(Self {
            identity: Identity::read(file, &meta)?,
            len: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
            uid: meta.uid(),
            gid: meta.gid(),
            mode: meta.mode(),
        })
    }

    fn matches_listing(&self, row: &Row) -> bool {
        row.size == Some(self.len)
            && u64::try_from(self.modified.0).ok().is_some_and(|seconds| {
                row.modified == Some(seconds)
            })
    }
}

fn procfd(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn require_path(file: &File, path: &Path) -> Result<(), String> {
    if fs::read_link(procfd(file)).is_ok_and(|p| p.as_os_str() == path.as_os_str()) {
        Ok(())
    } else {
        Err(STALE.into())
    }
}

fn checked_folder_path(path: &Path) -> bool {
    path.to_str().and_then(|s| s.strip_prefix('/')).is_some_and(|tail| {
        !tail.is_empty()
            && tail.len() < 4095
            && !tail.chars().any(char::is_control)
            && !tail.split('/').any(|part| {
                matches!(part, "" | "." | ".." | ".wanderer-batch-receipts")
                    || [".wanderer-copy-", ".wanderer-drop-", ".wanderer-recovery-",
                        ".wanderer-staging", ".wanderer-undo-"]
                        .iter()
                        .any(|prefix| part.starts_with(prefix))
            })
            && !["/proc", "/sys", "/dev"].iter().any(|root| path.starts_with(*root))
    })
}

fn safe_leaf(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FILENAME_BYTES
        && !name.starts_with('.')
        && !name.contains('/')
        && safe_member(name.as_bytes(), false).ok().as_deref() == Some(name)
}

pub fn validate_output_name(name: &str) -> Result<(), String> {
    if safe_leaf(name)
        && Path::new(name).extension().and_then(|part| part.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        Ok(())
    } else {
        Err("Choose one new .zip file name.".into())
    }
}

fn source_slot(parent: &Folder, name: &str, path: &Path) -> Result<(File, Stamp), String> {
    let slot = open_beneath(&parent.fd, Path::new(name), libc::O_PATH, 0)?;
    require_path(&slot, path)?;
    let stamp = Stamp::read(&slot)?;
    if !stamp.identity.same_mount(&parent.identity) {
        return Err("Choose a file on the same local mount as its folder.".into());
    }
    Ok((slot, stamp))
}

/// ZIP does not preserve filesystem protection metadata. Linux's statx
/// attribute mask must affirm that these flags are known, not just unset.
// Linux UAPI: STATX_ATTR_IMMUTABLE, APPEND, ENCRYPTED and VERITY.
const REQUIRED_PROTECTION_MASK: u64 = 0x10 | 0x20 | 0x0800 | 0x0010_0000;
fn known_plain_flags(mask: u64, flags: u64) -> bool {
    mask & REQUIRED_PROTECTION_MASK == REQUIRED_PROTECTION_MASK
        && flags & REQUIRED_PROTECTION_MASK == 0
}

fn check_protections(file: &File) -> Result<(), String> {
    let mut statx = MaybeUninit::<libc::statx>::uninit();
    // A descriptor-bound statx with an empty path cannot resolve another
    // leaf. The xattr query asks only for the required list length.
    let result = unsafe {
        libc::statx(
            file.as_raw_fd(), c"".as_ptr(),
            libc::AT_EMPTY_PATH | libc::AT_NO_AUTOMOUNT,
            libc::STATX_BASIC_STATS, statx.as_mut_ptr(),
        )
    };
    if result != 0 {
        return Err(PROTECTED.into());
    }
    let observed = unsafe { statx.assume_init() };
    if !known_plain_flags(observed.stx_attributes_mask, observed.stx_attributes)
        || unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } != 0
    {
        return Err(PROTECTED.into());
    }
    Ok(())
}

/// Run on a worker. Review checks metadata but reads no file payload and
/// creates nothing. The caller must still own the ordinary selection receipt
/// at Review and at explicit Apply; this binds an inode only once opened.
pub fn review(folder: &Path, source: &Row, output_name: &str) -> Result<ReviewedZip, String> {
    validate_output_name(output_name)?;
    if source.kind != Kind::File
        || !safe_leaf(&source.name)
        || source.path.as_os_str() != folder.join(&source.name).as_os_str()
        || !checked_folder_path(folder)
        || source.name.eq_ignore_ascii_case(output_name)
    {
        return Err("Choose one ordinary file and a different archive name in its folder.".into());
    }
    let output = CString::new(output_name).map_err(|_| "Choose one new .zip file name.")?;
    let parent = Folder::open(folder)?;
    parent.vacant(&output)?;
    let (pinned, source_stamp) = source_slot(&parent, &source.name, &source.path)?;
    if !source_stamp.matches_listing(source) {
        return Err(STALE.into());
    }
    // Reopen only the already-checked ordinary inode, not its display path.
    let source_fd = File::open(procfd(&pinned)).map_err(|_| "The reviewed file is unreadable.")?;
    let reviewed = ReviewedZip {
        receipt: Receipt {
            source: source.path.clone(),
            member: source.name.clone(),
            size: source_stamp.len,
            output: folder.join(output_name),
        },
        parent,
        source: source_fd,
        source_stamp,
        output,
        reviewed: Instant::now(),
    };
    reviewed.check()?;
    Ok(reviewed)
}

impl ReviewedZip {
    pub fn receipt(&self) -> &Receipt {
        &self.receipt
    }

    fn check(&self) -> Result<(), String> {
        if self.reviewed.elapsed() >= REVIEW_TTL {
            return Err(EXPIRED.into());
        }
        self.parent.check()?;
        require_path(&self.source, &self.receipt.source)?;
        let (_, named) = source_slot(&self.parent, &self.receipt.member, &self.receipt.source)?;
        if named != self.source_stamp || Stamp::read(&self.source)? != self.source_stamp {
            return Err(STALE.into());
        }
        check_protections(&self.source)?;
        if Stamp::read(&self.source)? != self.source_stamp {
            return Err(STALE.into());
        }
        self.parent.vacant(&self.output)
    }

    /// Consume the one review. No named output can exist before the final
    /// single link of a complete anonymous archive.
    pub fn apply(mut self) -> Result<Publication, String> {
        self.check()?;
        let bytes = read_exact_snapshot(&mut self.source, self.source_stamp.len)?;
        self.check()?;

        let mut stage = anonymous(&self.parent)?;
        let staged_identity = stage_identity(&self.parent, &stage, 0, 0)?;
        write_zip(&mut stage, vec![Input { name: self.receipt.member.clone(), bytes }])?;
        let written = stage.metadata().map_err(|_| STAGE)?;
        let complete = written.len();
        let modified = (written.mtime(), written.mtime_nsec());
        self.check()?;
        if !(22..=MAX_ARCHIVE).contains(&complete)
            || stage_identity(&self.parent, &stage, 0, complete)? != staged_identity
            || modification(&stage)? != modified
        {
            return Err(STAGE.into());
        }
        publish_once(&self.parent, &stage, &self.output)?;
        let confirmed = stage.sync_all().is_ok()
            && self.parent.fd.sync_all().is_ok()
            && self.parent.check().is_ok()
            && (|| -> Result<bool, String> {
                let named = open_beneath(
                    &self.parent.fd, Path::new(self.output.to_str().map_err(|_| STAGE)?),
                    libc::O_PATH, 0,
                )?;
                require_path(&named, &self.receipt.output)?;
                let observed = stage_identity(&self.parent, &named, 1, complete)?;
                Ok(observed == staged_identity && modification(&named)? == modified
                    && self.parent.check().is_ok())
            })().unwrap_or(false);
        Ok(if confirmed {
            Publication::Created(self.receipt.output)
        } else {
            Publication::CreatedNeedsVerification
        })
    }
}

fn modification(file: &File) -> Result<(i64, i64), String> {
    let current = file.metadata().map_err(|_| STAGE)?;
    Ok((current.mtime(), current.mtime_nsec()))
}

fn read_exact_snapshot(file: &mut impl Read, length: u64) -> Result<Vec<u8>, String> {
    if length > MAX_EACH {
        return Err(STALE.into());
    }
    let mut bytes = vec![0; length as usize];
    file.read_exact(&mut bytes).map_err(|_| STALE)?;
    if file.read(&mut [0]).map_err(|_| STALE)? != 0 {
        return Err(STALE.into());
    }
    Ok(bytes)
}

fn anonymous(parent: &Folder) -> Result<File, String> {
    let fd = unsafe {
        libc::openat(parent.fd.as_raw_fd(), c".".as_ptr(),
            libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC, 0o600)
    };
    if fd < 0 {
        Err(STAGE.into())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

fn stage_identity(parent: &Folder, file: &File, links: u64, bytes: u64) -> Result<Identity, String> {
    let meta = file.metadata().map_err(|_| STAGE)?;
    let id = Identity::read(file, &meta)?;
    if !meta.is_file() || meta.mode() & 0o7777 != 0o600
        || meta.nlink() != links || meta.len() != bytes
        || meta.uid() != unsafe { libc::geteuid() }
        || !id.same_mount(&parent.identity)
    {
        return Err(STAGE.into());
    }
    Ok(id)
}

/// Use the unprivileged held-descriptor form already used by Extract As.
/// Only an internally generated procfd component is followed, never a
/// frontend path. A failed syscall is final; there is no second attempt.
fn publish_once(parent: &Folder, stage: &File, output: &CStr) -> Result<(), String> {
    let source = CString::new(procfd(stage).as_os_str().as_encoded_bytes()).map_err(|_| STAGE)?;
    let result = unsafe {
        libc::linkat(libc::AT_FDCWD, source.as_ptr(), parent.fd.as_raw_fd(), output.as_ptr(),
            libc::AT_SYMLINK_FOLLOW)
    };
    if result == 0 {
        Ok(())
    } else if io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST) {
        Err(OCCUPIED.into())
    } else {
        Err("This folder cannot safely publish the staged archive.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_names_are_exact_portable_leaves() {
        for accepted in ["New archive.zip", "résumé.ZIP", "memos.tar.zip"] {
            assert!(validate_output_name(accepted).is_ok());
        }
        for refused in ["", ".zip", "note", "one.zip/", "one.zip/.", "dir/one.zip",
            "dir\\one.zip", "one.zip ", "one.zip.", "C:one.zip", "CON.zip", "NUL.zip",
            "one\n.zip", ".private.zip"] {
            assert!(validate_output_name(refused).is_err());
        }
        assert!(validate_output_name(&format!("{}.zip", "a".repeat(MAX_FILENAME_BYTES - 4))).is_ok());
        assert!(validate_output_name(&format!("{}.zip", "a".repeat(MAX_FILENAME_BYTES - 3))).is_err());
    }

    #[test]
    fn exact_snapshot_refuses_growth_truncation_and_over_budget_inputs() {
        assert_eq!(read_exact_snapshot(&mut &b"draft"[..], 5).unwrap(), b"draft");
        assert!(read_exact_snapshot(&mut &b"draft"[..], 4).is_err());
        assert!(read_exact_snapshot(&mut &b"draft"[..], 6).is_err());
        assert!(read_exact_snapshot(&mut &b""[..], MAX_EACH + 1).is_err());
        assert!(read_exact_snapshot(&mut &b""[..], 0).unwrap().is_empty());
    }

    #[test]
    fn scope_and_protection_evidence_fail_closed() {
        assert!(checked_folder_path(Path::new("/home/demo/Pictures")));
        for refused in ["/", "Pictures", "/home//demo", "/home/./demo", "/home/demo/",
            "/proc/data", "/home/demo/../other", "/home/demo/.wanderer-copy-stage",
            "/home/demo/.wanderer-batch-receipts"] {
            assert!(!checked_folder_path(Path::new(refused)));
        }
        assert!(known_plain_flags(REQUIRED_PROTECTION_MASK, 0));
        for required in [0x10, 0x20, 0x0800, 0x0010_0000] {
            assert!(!known_plain_flags(REQUIRED_PROTECTION_MASK ^ required, 0));
            assert!(!known_plain_flags(REQUIRED_PROTECTION_MASK, required));
        }
    }
}
