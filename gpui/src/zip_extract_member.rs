//! Explicit Linux Extract As: a reviewed regular member can become one new file.
//! A ZIP listing by itself confers no write authority. Never derive a destination
//! path from a member name, publish incomplete data, or clean up by pathname.

use crate::{
    editor_save_as::open_beneath,
    operation_linux_io::mount_id,
    workspace_paths_linux as paths,
    zip_directory::{MemberRecord, parse_reader, safe_member},
    zip_extract_checked::{MAX_COMPRESSED, MAX_OUTPUT, decode_checked, validate_headers},
};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs::File,
    io::{self, Cursor, Read, Seek, SeekFrom},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::MetadataExt,
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub mod whole_archive;

const MAX_ARCHIVE: u64 = 64 * 1024 * 1024;
const REVIEW_TTL: Duration = Duration::from_secs(5 * 60);
const ARCHIVE_STALE: &str = "The reviewed ZIP changed. Reopen Extract As to review it again.";
const DESTINATION_STALE: &str =
    "The reviewed destination changed. Reopen Extract As to review it again.";
const INVALID_NAME: &str = "Choose one safe output file name.";

#[derive(Debug, PartialEq, Eq)]
pub struct Receipt {
    pub archive: PathBuf,
    pub member: String,
    pub size: u64,
    pub output: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Publication {
    /// The complete file was linked, synced, and verified at the reviewed path.
    Created(PathBuf),
    /// The link syscall succeeded on the held folder but sync or the current
    /// displayed path could not be verified. Inspect the folder; do not retry.
    CreatedNeedsVerification,
}

pub struct ReviewedMember {
    receipt: Receipt,
    archive: File,
    archive_stamp: ArchiveStamp,
    archive_digest: [u8; 32],
    destination: CheckedDestination,
    reviewed_at: Instant,
    snapshot: Vec<u8>,
    record: MemberRecord,
    data_offset: u64,
    leaf: CString,
}

#[derive(PartialEq, Eq)]
struct Identity {
    device: u64,
    inode: u64,
    mount: String,
}

impl Identity {
    fn read(file: &File) -> Result<Self, String> {
        let metadata = file
            .metadata()
            .map_err(|_| "File identity is unavailable.")?;
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            mount: mount_id(file)?,
        })
    }
}

struct CheckedDestination {
    path: PathBuf,
    directory: File,
    identity: Identity,
}

impl CheckedDestination {
    fn open(path: &Path) -> Result<Self, String> {
        let directory = paths::directory(path)?;
        if paths::checked_path(&directory, path)? != path {
            return Err("Use the full checked extraction folder path.".into());
        }
        paths::verify_write_directory(&directory, path)?;
        let identity = Identity::read(&directory)?;
        Ok(Self {
            path: path.to_owned(),
            directory,
            identity,
        })
    }

    fn check(&self) -> Result<(), String> {
        if paths::checked_path(&self.directory, &self.path)
            .ok()
            .as_deref()
            == Some(&self.path)
            && Self::open(&self.path).is_ok_and(|current| current.identity == self.identity)
        {
            Ok(())
        } else {
            Err(DESTINATION_STALE.into())
        }
    }

    fn verifies_output(&self, leaf: &Path, stage: &File) -> bool {
        self.check().is_ok()
            && (|| -> Result<bool, String> {
                let visible = open_beneath(&self.directory, leaf, libc::O_PATH, 0)?;
                Ok(Identity::read(&visible)? == Identity::read(stage)?)
            })()
            .unwrap_or(false)
    }
}

#[derive(PartialEq, Eq)]
struct ArchiveStamp {
    identity: Identity,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl ArchiveStamp {
    fn read(file: &File) -> Result<Self, String> {
        let metadata = file.metadata().map_err(|_| ARCHIVE_STALE)?;
        if !metadata.is_file() {
            return Err("Choose a regular ZIP file.".into());
        }
        Ok(Self {
            identity: Identity {
                device: metadata.dev(),
                inode: metadata.ino(),
                mount: mount_id(file)?,
            },
            length: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    fn rebind(&self, file: &File, requested: &Path) -> Result<(), String> {
        let current = paths::regular_file(requested).map_err(|_| ARCHIVE_STALE)?;
        if Self::read(file).ok().as_ref() == Some(self)
            && Self::read(&current).ok().as_ref() == Some(self)
        {
            Ok(())
        } else {
            Err(ARCHIVE_STALE.into())
        }
    }
}

fn read_snapshot(file: &mut File, stamp: &ArchiveStamp) -> Result<Vec<u8>, String> {
    if stamp.length > MAX_ARCHIVE {
        return Err("Extract As supports ZIPs up to 64 MiB.".into());
    }
    let mut bytes = vec![0; stamp.length as usize];
    file.read_exact(&mut bytes).map_err(|_| ARCHIVE_STALE)?;
    require_eof(file)?;
    Ok(bytes)
}

fn require_eof(file: &mut File) -> Result<(), String> {
    match file.read(&mut [0u8; 1]) {
        Ok(0) => Ok(()),
        _ => Err(ARCHIVE_STALE.into()),
    }
}

fn digest_current(file: &mut File, length: u64) -> Result<[u8; 32], String> {
    file.seek(SeekFrom::Start(0)).map_err(|_| ARCHIVE_STALE)?;
    let mut remaining = length;
    let mut buffer = [0u8; 32 * 1024];
    let mut hash = Sha256::new();
    while remaining > 0 {
        let count = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..count])
            .map_err(|_| ARCHIVE_STALE)?;
        hash.update(&buffer[..count]);
        remaining -= count as u64;
    }
    require_eof(file)?;
    Ok(hash.finalize().into())
}

fn output_leaf(output_name: &str) -> Result<CString, String> {
    if output_name.len() > 200
        || output_name.contains('/')
        || safe_member(output_name.as_bytes(), false).ok().as_deref() != Some(output_name)
    {
        return Err(INVALID_NAME.into());
    }
    CString::new(output_name).map_err(|_| INVALID_NAME.into())
}

/// Run on a worker. Keep one live bounded review per dialog and discard it
/// on cancel or navigation. Display the resulting receipt before submitting.
pub fn review(
    archive_path: &Path,
    member_name: &str,
    destination_folder: &Path,
    output_name: &str,
) -> Result<ReviewedMember, String> {
    let leaf = output_leaf(output_name)?;
    let archive_name = archive_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Choose a ZIP archive.")?;
    if !archive_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Err("Choose a ZIP archive.".into());
    }
    if archive_name.eq_ignore_ascii_case(output_name) {
        return Err("Choose a name different from the archive.".into());
    }
    let destination = CheckedDestination::open(destination_folder)?;
    let source_parent = CheckedDestination::open(
        archive_path
            .parent()
            .ok_or("The ZIP has no parent folder.")?,
    )?;
    // A regular-file handle is verified before it is opened for byte reads.
    let mut archive = paths::regular_file(archive_path)?;
    let archive_stamp = ArchiveStamp::read(&archive)?;
    if archive_stamp.identity.mount != source_parent.identity.mount {
        return Err("The ZIP must be a regular file on its folder's local filesystem.".into());
    }
    let snapshot = read_snapshot(&mut archive, &archive_stamp)?;
    let archive_digest = Sha256::digest(&snapshot).into();
    let mut reader = Cursor::new(snapshot.as_slice());
    let mut parsed = parse_reader(&mut reader, archive_name.to_owned(), archive_stamp.length)?;
    let index = parsed
        .records
        .iter()
        .position(|record| !record.directory && record.name == member_name)
        .ok_or("Choose one regular ZIP member.")?;
    let record = &parsed.records[index];
    if record.size > MAX_OUTPUT || record.compressed > MAX_COMPRESSED {
        return Err(
            "This member exceeds the 16 MiB output or 20 MiB compressed extraction limit.".into(),
        );
    }
    let offsets = validate_headers(&mut reader, &parsed)?;
    let record = parsed.records.swap_remove(index);
    source_parent.check().map_err(|_| ARCHIVE_STALE)?;
    archive_stamp.rebind(&archive, archive_path)?;
    destination.check()?;

    Ok(ReviewedMember {
        receipt: Receipt {
            archive: archive_path.to_owned(),
            member: record.name.clone(),
            size: record.size,
            output: destination.path.join(output_name),
        },
        archive,
        archive_stamp,
        archive_digest,
        destination,
        reviewed_at: Instant::now(),
        snapshot,
        record,
        data_offset: offsets[index],
        leaf,
    })
}

impl ReviewedMember {
    pub fn receipt(&self) -> &Receipt {
        &self.receipt
    }

    /// The preview and the review must refer to the same checked archive
    /// object, even if a replacement has identical member names and sizes.
    pub fn matches_preview(&self, stamp: &crate::quick_preview::ArchiveStamp) -> bool {
        self.archive_stamp
            .rebind(&self.archive, &self.receipt.archive)
            .is_ok()
            && crate::quick_preview::zip_stamp(&self.archive).ok().as_ref() == Some(stamp)
    }

    /// Consume the exact review. All writes before publication are to a
    /// held anonymous file, removed by dropping the fd on failure.
    pub fn extract(mut self) -> Result<Publication, String> {
        if self.reviewed_at.elapsed() > REVIEW_TTL {
            return Err("The ZIP review expired. Reopen Extract As to review it again.".into());
        }
        self.archive_stamp
            .rebind(&self.archive, &self.receipt.archive)?;
        self.destination.check()?;
        if digest_current(&mut self.archive, self.archive_stamp.length)? != self.archive_digest {
            return Err(ARCHIVE_STALE.into());
        }
        self.check_publication()?;

        let fd = unsafe {
            libc::openat(
                self.destination.directory.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err("This folder does not support private extraction staging.".into());
        }
        let mut stage = unsafe { File::from_raw_fd(fd) };
        let metadata = stage
            .metadata()
            .map_err(|_| "Could not verify private extraction staging.")?;
        if !metadata.is_file()
            || metadata.nlink() != 0
            || metadata.mode() & 0o7177 != 0
            || metadata.uid() != unsafe { libc::geteuid() }
            || mount_id(&stage)? != self.destination.identity.mount
        {
            return Err("Could not verify private extraction staging.".into());
        }
        decode_checked(
            &mut Cursor::new(&self.snapshot),
            &mut stage,
            &self.record,
            self.data_offset,
        )?;
        stage
            .sync_all()
            .map_err(|_| "Could not sync the extracted data.")?;
        self.publish(&stage)?;
        let synced = self.destination.directory.sync_all().is_ok();
        let verified = self
            .receipt
            .output
            .file_name()
            .is_some_and(|name| self.destination.verifies_output(Path::new(name), &stage));
        Ok(if synced && verified {
            Publication::Created(self.receipt.output)
        } else {
            Publication::CreatedNeedsVerification
        })
    }

    fn check_publication(&self) -> Result<(), String> {
        self.destination.check()?;
        self.archive_stamp
            .rebind(&self.archive, &self.receipt.archive)
    }

    fn publish(&self, stage: &File) -> Result<(), String> {
        self.check_publication()?;
        let destination = self.destination.directory.as_raw_fd();
        let result = unsafe {
            libc::linkat(
                stage.as_raw_fd(),
                c"".as_ptr(),
                destination,
                self.leaf.as_ptr(),
                libc::AT_EMPTY_PATH,
            )
        };
        let mut error = if result == 0 {
            return Ok(());
        } else {
            io::Error::last_os_error()
        };
        if matches!(error.raw_os_error(), Some(libc::ENOENT | libc::EPERM)) {
            // Unprivileged linkat compatibility, same held anonymous inode.
            // The path is entirely kernel/fd-derived and never names the ZIP,
            // the destination folder, or an archive-controlled staging file.
            let procfd = CString::new(format!("/proc/self/fd/{}", stage.as_raw_fd()))
                .map_err(|_| "Private extraction staging is unavailable.")?;
            self.check_publication()?;
            let linked = unsafe {
                libc::linkat(
                    libc::AT_FDCWD,
                    procfd.as_ptr(),
                    destination,
                    self.leaf.as_ptr(),
                    libc::AT_SYMLINK_FOLLOW,
                )
            };
            if linked == 0 {
                return Ok(());
            }
            error = io::Error::last_os_error();
        }
        Err(if error.raw_os_error() == Some(libc::EEXIST) {
            "An item with that name already exists.".into()
        } else {
            "This folder cannot safely publish the extracted file.".into()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_writer::{Input, write_zip};
    use std::{fs, os::unix::fs::symlink};

    const MEMBER: &str = "notes/today.txt";
    const CONTENT: &[u8] = b"Ordinary synthetic ZIP fixture.\n";
    const OUTPUT: &str = "reviewed name.txt";

    struct Fixture {
        _root: tempfile::TempDir,
        archive: PathBuf,
        destination: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let location = fs::canonicalize(root.path()).unwrap();
            let archive = location.join("Test.zip");
            let destination = location.join("Review destination");
            fs::create_dir(&destination).unwrap();
            create_zip(&archive, CONTENT);
            Self {
                _root: root,
                archive,
                destination,
            }
        }
        fn review(&self) -> ReviewedMember {
            review(&self.archive, MEMBER, &self.destination, OUTPUT).unwrap()
        }
    }

    fn create_zip(path: &Path, content: &[u8]) {
        write_zip(
            &mut File::create(path).unwrap(),
            vec![
                Input {
                    name: MEMBER.into(),
                    bytes: content.into(),
                },
                Input {
                    name: "other.txt".into(),
                    bytes: b"Not selected".to_vec(),
                },
            ],
        )
        .unwrap();
    }

    #[test]
    fn extracts_only_the_reviewed_member_to_the_reviewed_leaf() {
        let f = Fixture::new();
        let review = f.review();
        let archive_before = fs::read(&f.archive).unwrap();
        let output = f.destination.join(OUTPUT);
        assert_eq!(
            review.receipt(),
            &Receipt {
                archive: f.archive.clone(),
                member: MEMBER.into(),
                size: CONTENT.len() as u64,
                output: output.clone(),
            }
        );
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 0);
        assert_eq!(
            review.extract().unwrap(),
            Publication::Created(output.clone())
        );
        assert_eq!(fs::read(&f.archive).unwrap(), archive_before);
        assert_eq!(fs::read(&output).unwrap(), CONTENT);
        assert_eq!(fs::metadata(output).unwrap().mode() & 0o7177, 0);
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 1);
    }

    #[test]
    fn dropping_review_creates_nothing_and_a_late_collision_is_not_replaced() {
        let f = Fixture::new();
        drop(f.review());
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 0);
        let review = f.review();
        let occupied = f.destination.join(OUTPUT);
        fs::write(&occupied, b"Keep this").unwrap();
        let metadata = fs::metadata(&occupied).unwrap();
        assert!(review.extract().unwrap_err().contains("already exists"));
        assert_eq!(fs::read(&occupied).unwrap(), b"Keep this");
        assert_eq!(fs::metadata(occupied).unwrap().ino(), metadata.ino());
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 1);
    }

    #[test]
    fn refuses_changed_archive_even_when_names_remain_the_same() {
        let f = Fixture::new();
        let review = f.review();
        create_zip(&f.archive, b"Different ordinary contents.\n");
        assert_eq!(review.extract().unwrap_err(), ARCHIVE_STALE);
        let review = f.review();
        let old = f.archive.with_file_name("Renamed.zip");
        fs::rename(&f.archive, &old).unwrap();
        fs::copy(&old, &f.archive).unwrap();
        assert_eq!(review.extract().unwrap_err(), ARCHIVE_STALE);
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 0);
    }

    #[test]
    fn destination_replaced_during_review_is_not_reused() {
        let f = Fixture::new();
        let review = f.review();
        let old = f.destination.with_file_name("Renamed destination");
        fs::rename(&f.destination, &old).unwrap();
        fs::create_dir(&f.destination).unwrap();
        assert_eq!(review.extract().unwrap_err(), DESTINATION_STALE);
        assert_eq!(fs::read_dir(&old).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 0);
    }

    #[test]
    fn refuses_linked_archive_destination_and_non_file_archive_without_writes() {
        let f = Fixture::new();
        let alias = f.archive.with_file_name("Alias.zip");
        symlink(&f.archive, &alias).unwrap();
        assert!(review(&alias, MEMBER, &f.destination, OUTPUT).is_err());
        let alias = f.destination.with_file_name("Alias destination");
        symlink(&f.destination, &alias).unwrap();
        assert!(review(&f.archive, MEMBER, &alias, OUTPUT).is_err());
        let directory = f.archive.with_file_name("Directory.zip");
        fs::create_dir(&directory).unwrap();
        assert!(review(&directory, MEMBER, &f.destination, OUTPUT).is_err());
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 0);
    }

    #[test]
    fn rejects_invalid_output_missing_member_bad_zip_and_oversize_before_writes() {
        let f = Fixture::new();
        assert!(review(&f.archive, MEMBER, &f.destination, "subfolder/output.txt").is_err());
        assert!(review(&f.archive, "missing.txt", &f.destination, OUTPUT).is_err());
        fs::write(&f.archive, b"incomplete ZIP fixture").unwrap();
        assert!(review(&f.archive, MEMBER, &f.destination, OUTPUT).is_err());
        File::options()
            .write(true)
            .open(&f.archive)
            .unwrap()
            .set_len(MAX_ARCHIVE + 1)
            .unwrap();
        assert!(
            matches!(review(&f.archive, MEMBER, &f.destination, OUTPUT), Err(error) if error.contains("64 MiB"))
        );
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 0);
    }

    #[test]
    fn expired_receipt_creates_nothing() {
        let f = Fixture::new();
        let mut review = f.review();
        review.reviewed_at -= REVIEW_TTL + Duration::from_secs(1);
        assert!(review.extract().unwrap_err().contains("expired"));
        assert_eq!(fs::read_dir(&f.destination).unwrap().count(), 0);
    }
}
