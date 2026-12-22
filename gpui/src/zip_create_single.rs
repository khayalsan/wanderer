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

// The group workflow is separate from the ordinary singleton command.
// No visual membership becomes an action target here: the host must
// explicitly nominate these exact committed public rows for this one Review.
pub const MIN_GROUP_MEMBERS: usize = 2;
pub const MAX_GROUP_MEMBERS: usize = 8;
pub const MAX_GROUP_BYTES: u64 = 32 * 1024 * 1024;
const MAX_GROUP_ARCHIVE: u64 = 34 * 1024 * 1024;

#[derive(Debug, Eq, PartialEq)]
pub struct GroupMember {
    pub source: PathBuf,
    pub member: String,
    pub size: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub struct GroupReceipt {
    pub members: Vec<GroupMember>,
    pub total_size: u64,
    pub output: PathBuf,
}

struct HeldGroupSource {
    file: File,
    stamp: Stamp,
}

pub struct ReviewedZipGroup {
    receipt: GroupReceipt,
    parent: Folder,
    sources: Vec<HeldGroupSource>,
    output: CString,
    reviewed: Instant,
}

fn group_nomination(folder: &Path, sources: &[Row], output: &str) -> Result<GroupReceipt, String> {
    validate_output_name(output)?;
    if !(MIN_GROUP_MEMBERS..=MAX_GROUP_MEMBERS).contains(&sources.len()) {
        return Err("Choose 2 to 8 files in one folder.".into());
    }
    if !checked_folder_path(folder) {
        return Err("Choose one checked local folder.".into());
    }
    let output_folded = output.to_lowercase();
    let mut names = std::collections::HashSet::with_capacity(sources.len());
    let mut members = Vec::with_capacity(sources.len());
    let mut total_size = 0_u64;
    for source in sources {
        const BAD_MEMBER: &str =
            "Choose distinct ordinary files and a different archive name in their folder.";
        if source.kind != Kind::File
            || !safe_leaf(&source.name)
            || source.path.as_os_str() != folder.join(&source.name).as_os_str()
        {
            return Err(BAD_MEMBER.into());
        }
        let folded = source.name.to_lowercase();
        if folded == output_folded || !names.insert(folded) {
            return Err(BAD_MEMBER.into());
        }
        let size = source.size.ok_or(STALE)?;
        if source.modified.is_none() {
            return Err(STALE.into());
        }
        if size > MAX_EACH {
            return Err("Choose files no larger than 16 MiB each.".into());
        }
        total_size = total_size.checked_add(size).filter(|total| *total <= MAX_GROUP_BYTES)
            .ok_or("The chosen files must total no more than 32 MiB.")?;
        members.push(GroupMember {
            source: source.path.clone(),
            member: source.name.clone(),
            size,
        });
    }
    Ok(GroupReceipt {
        members,
        total_size,
        output: folder.join(output),
    })
}

/// Metadata-only worker review of two to eight explicitly nominated public
/// rows. No member is skipped. Do not use the resulting display receipt as a
/// write capability or claim it identified the inode before Review opened it.
pub fn review_group(
    folder: &Path,
    sources: &[Row],
    output_name: &str,
) -> Result<ReviewedZipGroup, String> {
    let receipt = group_nomination(folder, sources, output_name)?;
    let output = CString::new(output_name).map_err(|_| "Choose one new .zip file name.")?;
    let parent = Folder::open(folder)?;
    parent.vacant(&output)?;
    let mut held = Vec::<HeldGroupSource>::with_capacity(sources.len());
    for (row, member) in sources.iter().zip(&receipt.members) {
        let (pinned, stamp) = source_slot(&parent, &member.member, &member.source)?;
        if !stamp.matches_listing(row)
            || held.iter().any(|other| other.stamp.identity == stamp.identity)
        {
            return Err(STALE.into());
        }
        // The path is only the kernel descriptor of the pinned ordinary
        // file. The displayed path is never opened for payload access.
        let file = File::open(procfd(&pinned)).map_err(|_| "A reviewed file is unreadable.")?;
        let source = HeldGroupSource { file, stamp };
        check_group_source(&parent, member, &source)?;
        held.push(source);
    }
    let group = ReviewedZipGroup {
        receipt,
        parent,
        sources: held,
        output,
        reviewed: Instant::now(),
    };
    group.check()?;
    Ok(group)
}

fn check_group_source(
    parent: &Folder,
    member: &GroupMember,
    source: &HeldGroupSource,
) -> Result<(), String> {
    require_path(&source.file, &member.source)?;
    let (_, named) = source_slot(parent, &member.member, &member.source)?;
    if named != source.stamp || Stamp::read(&source.file)? != source.stamp {
        return Err(STALE.into());
    }
    check_protections(&source.file)?;
    if Stamp::read(&source.file)? != source.stamp {
        return Err(STALE.into());
    }
    Ok(())
}

impl ReviewedZipGroup {
    pub fn receipt(&self) -> &GroupReceipt {
        &self.receipt
    }

    fn check(&self) -> Result<(), String> {
        if self.reviewed.elapsed() >= REVIEW_TTL {
            return Err(EXPIRED.into());
        }
        self.parent.check()?;
        for (member, source) in self.receipt.members.iter().zip(&self.sources) {
            check_group_source(&self.parent, member, source)?;
        }
        self.parent.check()?;
        self.parent.vacant(&self.output)
    }

    /// Consume one reviewed cohort. The checked snapshots are bounded, but
    /// separate reads do not make the group an atomic filesystem snapshot.
    pub fn apply(mut self) -> Result<Publication, String> {
        self.check()?;
        let mut inputs = Vec::with_capacity(self.sources.len());
        for (member, source) in self.receipt.members.iter().zip(&mut self.sources) {
            check_group_source(&self.parent, member, source)?;
            let bytes = read_exact_snapshot(&mut source.file, source.stamp.len)?;
            check_group_source(&self.parent, member, source)?;
            inputs.push(Input {
                name: member.member.clone(),
                bytes,
            });
        }
        self.check()?;

        let mut stage = anonymous(&self.parent)?;
        let identity = stage_identity(&self.parent, &stage, 0, 0)?;
        write_zip(&mut stage, inputs)?;
        let written = stage.metadata().map_err(|_| STAGE)?;
        let complete = written.len();
        let modified = (written.mtime(), written.mtime_nsec());
        if complete > MAX_GROUP_ARCHIVE {
            return Err("The complete ZIP exceeds the 34 MiB archive limit.".into());
        }
        self.check()?;
        if complete < 22 || stage_identity(&self.parent, &stage, 0, complete)? != identity
            || modification(&stage)? != modified
        {
            return Err(STAGE.into());
        }
        publish_once(&self.parent, &stage, &self.output)?;
        let confirmed = stage.sync_all().is_ok()
            && self.parent.fd.sync_all().is_ok()
            && self.parent.check().is_ok()
            && (|| -> Result<bool, String> {
                let leaf = self.output.to_str().map_err(|_| STAGE)?;
                let named = open_beneath(&self.parent.fd, Path::new(leaf), libc::O_PATH, 0)?;
                require_path(&named, &self.receipt.output)?;
                Ok(stage_identity(&self.parent, &named, 1, complete)? == identity
                    && modification(&named)? == modified
                    && self.parent.check().is_ok())
            })().unwrap_or(false);
        Ok(if confirmed {
            Publication::Created(self.receipt.output)
        } else {
            Publication::CreatedNeedsVerification
        })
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

    fn group_row(name: &str, size: u64) -> Row {
        Row {
            name: name.into(),
            path: Path::new("/fixture/zip").join(name),
            kind: Kind::File,
            size: Some(size),
            modified: Some(17),
        }
    }

    #[test]
    fn group_nomination_preserves_exact_member_order_and_budget() {
        let folder = Path::new("/fixture/zip");
        let rows = [group_row("Z.txt", MAX_EACH), group_row("A.txt", MAX_EACH)];
        let planned = group_nomination(folder, &rows, "bundle.zip").unwrap();
        assert_eq!(planned.members[0].member, "Z.txt");
        assert_eq!(planned.members[0].source, folder.join("Z.txt"));
        assert_eq!(planned.members[1].member, "A.txt");
        assert_eq!(planned.total_size, MAX_GROUP_BYTES);
        assert_eq!(planned.output, folder.join("bundle.zip"));

        assert!(group_nomination(folder, &rows[..1], "bundle.zip").is_err());
        let full: Vec<_> = (0..MAX_GROUP_MEMBERS)
            .map(|n| group_row(&format!("{n}.txt"), 1))
            .collect();
        assert_eq!(
            group_nomination(folder, &full, "bundle.zip").unwrap().members.len(),
            MAX_GROUP_MEMBERS,
        );
        let mut overflow = full;
        overflow.push(group_row("extra.txt", 1));
        assert!(group_nomination(folder, &overflow, "bundle.zip").is_err());
        let over_total = [rows[0].clone(), rows[1].clone(), group_row("extra.txt", 1)];
        assert!(group_nomination(folder, &over_total, "bundle.zip").is_err());
        let over_one = [rows[0].clone(), group_row("extra.txt", MAX_EACH + 1)];
        assert!(group_nomination(folder, &over_one, "bundle.zip").is_err());
    }

    #[test]
    fn group_nomination_refuses_any_invalid_or_ambiguous_row() {
        let folder = Path::new("/fixture/zip");
        let source = group_row("Z.txt", 1);
        assert!(group_nomination(
            folder, &[source.clone(), group_row("z.TXT", 1)], "bundle.zip",
        ).is_err());
        assert!(group_nomination(
            folder, &[source.clone(), group_row("BUNDLE.ZIP", 1)], "bundle.zip",
        ).is_err());
        let mut bad = group_row("extra.txt", 1);
        bad.kind = Kind::Folder;
        assert!(group_nomination(folder, &[source.clone(), bad.clone()], "bundle.zip").is_err());
        bad.kind = Kind::Link;
        assert!(group_nomination(folder, &[source.clone(), bad], "bundle.zip").is_err());

        let mut stale = group_row("extra.txt", 1);
        stale.path = Path::new("/fixture/another").join("extra.txt");
        assert!(group_nomination(folder, &[source.clone(), stale], "bundle.zip").is_err());

        let mut unknown = group_row("extra.txt", 1);
        unknown.modified = None;
        assert!(group_nomination(folder, &[source.clone(), unknown], "bundle.zip").is_err());
        assert!(group_nomination(
            folder, &[source, group_row("sub/extra.txt", 1)], "bundle.zip",
        ).is_err());
    }
}
