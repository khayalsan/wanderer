//! Private staging only. O_EXCL makes this milestone's anonymous inodes
//! deliberately ineligible for any later hard-link publication.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    os::{fd::FromRawFd, unix::fs::FileExt},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_STAGE_BYTES: u64 = 256 * 1024 * 1024;
const CHUNK_BYTES: usize = 64 * 1024;
const CANCELLED: &str = "Copy staging was canceled. No files were published.";
const INVALID_STAGE: &str = "Could not verify private staging on the reviewed destination.";

#[derive(Default)]
pub struct CopyCancellation(AtomicBool);

impl CopyCancellation {
    /// Cooperatively stop at the next checkpoint; does not interrupt a syscall.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    fn check(&self) -> Result<(), String> {
        if self.0.load(Ordering::Acquire) {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }
}

struct Anonymous {
    fd: File,
    object: Object,
}

#[derive(Debug, Eq, PartialEq)]
struct StageRevision {
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Anonymous {
    fn reserve(destination: &Folder, source: &Stamp) -> Result<Self, String> {
        // SAFETY: held directory fd, a constant nul-terminated "." component,
        // flags requiring an anonymous creation, and a private creation mode.
        let new_fd = unsafe {
            libc::openat(
                destination.fd.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_EXCL | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if new_fd < 0 {
            return Err("The destination does not support private anonymous staging.".into());
        }
        // SAFETY: the successful open returned a fresh, owned descriptor.
        let fd = unsafe { File::from_raw_fd(new_fd) };
        let info = fd.metadata().map_err(|_| INVALID_STAGE)?;
        let staged = Self {
            object: Object::read(&fd, &info)?,
            fd,
        };
        if staged.verify(destination, source)?.len != 0 {
            return Err(INVALID_STAGE.into());
        }
        Ok(staged)
    }

    fn verify(&self, destination: &Folder, source: &Stamp) -> Result<StageRevision, String> {
        let info = self.fd.metadata().map_err(|_| INVALID_STAGE)?;
        if !info.is_file()
            || info.nlink() != 0
            || info.uid() != source.owner
            || info.mode() & 0o7777 != 0o600
            || self.object.device != destination.object.device
            || self.object.mount != destination.object.mount
            || Object::read(&self.fd, &info)? != self.object
        {
            return Err(INVALID_STAGE.into());
        }
        if info.gid() != source.group {
            return Err(
                "Staging cannot retain the source group without changing ownership.".into(),
            );
        }
        check_metadata(&self.fd).map_err(|_| "Private staging inherited unsupported metadata.")?;
        Ok(StageRevision {
            len: info.len(),
            mtime: (info.mtime(), info.mtime_nsec()),
            ctime: (info.ctime(), info.ctime_nsec()),
        })
    }
}

struct CheckedStage {
    stage: Anonymous,
    revision: StageRevision,
}

/// Privately verified staged data for one consumed review. No descriptor
/// access, path, publication or resume API. Drop releases all staged bytes.
pub struct StagedCopy {
    review: ReviewedCopy,
    entries: Vec<CheckedStage>,
}

impl StagedCopy {
    pub fn rows(&self) -> &[CopyReviewRow] {
        self.review.rows()
    }

    pub fn total_bytes(&self) -> u64 {
        self.review.total_bytes()
    }

    /// Check the live review and staged inode revisions without reading
    /// contents again. Do not treat success as permission to publish.
    pub fn revalidate(&self) -> Result<(), String> {
        self.review.revalidate()?;
        for (entry, source) in self.entries.iter().zip(&self.review.sources) {
            if entry.stage.verify(&self.review.to, &source.stamp)? != entry.revision {
                return Err(INVALID_STAGE.into());
            }
        }
        Ok(())
    }
}

impl ReviewedCopy {
    /// Consume the exact review into private, anonymous staging on the
    /// checked destination mount. Invoke from a worker. No visible output is
    /// created, not even on success; any failure drops every private inode.
    /// Exact mode/timestamp finalization is deliberately outside this slice.
    pub fn stage(self, cancellation: &CopyCancellation) -> Result<StagedCopy, String> {
        self.stage_inner(cancellation, |_, _| {})
    }

    fn stage_inner(
        self,
        cancellation: &CopyCancellation,
        mut after_chunk: impl FnMut(usize, u64),
    ) -> Result<StagedCopy, String> {
        cancellation.check()?;
        if self.bytes > MAX_STAGE_BYTES {
            return Err("Stage at most 256 MiB of reviewed files at a time.".into());
        }
        self.revalidate()?;
        // No execute bits in this first slice. Extended metadata, special
        // bits, links and foreign owners already fail the exact review.
        if self
            .sources
            .iter()
            .any(|source| source.stamp.mode & 0o111 != 0 || source.stamp.mode & 0o400 == 0)
        {
            return Err(
                "Staging requires owner-readable files without execute permissions.".into(),
            );
        }
        // All-item allocation and inheritance/ownership checks precede the
        // first content read. Any refused inode/folder drops all prior ones.
        let mut pending = Vec::with_capacity(self.sources.len());
        for source in &self.sources {
            cancellation.check()?;
            pending.push(Anonymous::reserve(&self.to, &source.stamp)?);
        }
        self.revalidate()?;
        let mut entries = Vec::with_capacity(pending.len());
        for (index, ((source, row), mut stage)) in
            self.sources.iter().zip(&self.rows).zip(pending).enumerate()
        {
            cancellation.check()?;
            self.from.rebind()?;
            self.to.rebind()?;
            source.revalidate(&self.from, &row.source)?;
            self.to.require_vacant(&source.leaf)?;
            let expected = stream_exact(
                &source.fd,
                source.stamp.len,
                cancellation,
                |chunk, offset| {
                    stage
                        .fd
                        .write_all(chunk)
                        .map_err(|_| "Could not write private staging.")?;
                    after_chunk(index, offset);
                    Ok(())
                },
            )?;
            cancellation.check()?;
            stage
                .fd
                .sync_all()
                .map_err(|_| "Could not sync private staging.")?;
            let revision = stage.verify(&self.to, &source.stamp)?;
            if revision.len != source.stamp.len
                || stream_exact(&stage.fd, source.stamp.len, cancellation, |_, _| Ok(()))?
                    != expected
                || stage.verify(&self.to, &source.stamp)? != revision
            {
                return Err("Private stage bytes or revision could not be verified.".into());
            }
            source.revalidate(&self.from, &row.source)?;
            self.to.rebind()?;
            self.to.require_vacant(&source.leaf)?;
            entries.push(CheckedStage { stage, revision });
        }
        cancellation.check()?;
        let staged = StagedCopy {
            review: self,
            entries,
        };
        staged.revalidate()?;
        cancellation.check()?;
        Ok(staged)
    }
}

fn stream_exact(
    fd: &File,
    len: u64,
    cancellation: &CopyCancellation,
    mut use_chunk: impl FnMut(&[u8], u64) -> Result<(), String>,
) -> Result<[u8; 32], String> {
    let mut digest = Sha256::new();
    let mut buffer = [0u8; CHUNK_BYTES];
    let mut offset = 0;
    while offset < len {
        cancellation.check()?;
        let remaining = (len - offset).min(CHUNK_BYTES as u64) as usize;
        let count = fd
            .read_at(&mut buffer[..remaining], offset)
            .map_err(|_| "Could not read the held file.")?;
        if count == 0 {
            return Err("A held file became shorter while staging.".into());
        }
        offset += count as u64;
        digest.update(&buffer[..count]);
        use_chunk(&buffer[..count], offset)?;
    }
    cancellation.check()?;
    if fd
        .read_at(&mut buffer[..1], len)
        .map_err(|_| "Could not verify exact end of the held file.")?
        != 0
    {
        return Err("A held file grew while staging.".into());
    }
    Ok(digest.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Fixture {
        root: tempfile::TempDir,
        from: PathBuf,
        to: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let from = root.path().join("From");
            let to = root.path().join("To");
            fs::create_dir(&from).unwrap();
            fs::create_dir(&to).unwrap();
            fs::write(from.join("one"), vec![11u8; CHUNK_BYTES * 2 + 23]).unwrap();
            fs::write(from.join("two"), []).unwrap();
            Self { root, from, to }
        }

        fn review(&self) -> ReviewedCopy {
            prepare(
                self.root.path(),
                &self.from,
                &self.to,
                &["one".into(), "two".into()],
            )
            .unwrap()
        }

        fn assert_empty(&self) {
            assert_eq!(fs::read_dir(&self.to).unwrap().count(), 0);
        }
    }

    #[test]
    fn private_unlinkable_stages_hold_exact_bytes_and_empty_file() {
        let fixture = Fixture::new();
        let original = fs::read(fixture.from.join("one")).unwrap();
        let expected = Sha256::digest(&original);
        let staged = fixture
            .review()
            .stage(&CopyCancellation::default())
            .unwrap();
        assert_eq!(staged.rows().len(), 2);
        assert_eq!(staged.total_bytes(), original.len() as u64);
        assert_eq!(staged.revalidate(), Ok(()));
        fixture.assert_empty();
        let first = &staged.entries[0].stage;
        let second = &staged.entries[1].stage;
        let cancel = CopyCancellation::default();
        assert_eq!(
            stream_exact(&first.fd, original.len() as u64, &cancel, |_, _| Ok(())).unwrap(),
            <[u8; 32]>::from(expected)
        );
        assert_eq!(second.fd.metadata().unwrap().len(), 0);
        for entry in [first, second] {
            let meta = entry.fd.metadata().unwrap();
            assert_eq!(meta.nlink(), 0);
            assert_eq!(meta.permissions().mode() & 0o7777, 0o600);
        }
        drop(staged);
        fixture.assert_empty();
        assert_eq!(fs::read(fixture.from.join("one")).unwrap(), original);
    }

    #[test]
    fn caps_retained_storage_and_prescans_all_permissions_before_content() {
        let fixture = Fixture::new();
        let cancel = CopyCancellation::default();
        File::options()
            .write(true)
            .open(fixture.from.join("two"))
            .unwrap()
            .set_len(MAX_STAGE_BYTES)
            .unwrap();
        let err = fixture
            .review()
            .stage_inner(&cancel, |_, _| panic!("must refuse before content"))
            .err()
            .unwrap();
        assert!(err.contains("256 MiB"));
        File::options()
            .write(true)
            .open(fixture.from.join("two"))
            .unwrap()
            .set_len(0)
            .unwrap();
        fs::set_permissions(fixture.from.join("two"), fs::Permissions::from_mode(0o700)).unwrap();
        let err = fixture
            .review()
            .stage_inner(&cancel, |_, _| panic!("must refuse before content"))
            .err()
            .unwrap();
        assert!(err.contains("execute permissions"));
        fixture.assert_empty();
    }

    #[test]
    fn preexisting_or_preflight_changed_items_stop_before_content() {
        let fixture = Fixture::new();
        let cancel = CopyCancellation::default();
        let reviewed = fixture.review();
        fs::write(fixture.to.join("two"), b"occupant").unwrap();
        assert!(
            reviewed
                .stage_inner(&cancel, |_, _| panic!("collision must prevent all reading"))
                .err()
                .unwrap()
                .contains("already exists")
        );
        assert_eq!(fs::read(fixture.to.join("two")).unwrap(), b"occupant");
        assert_eq!(fs::read_dir(&fixture.to).unwrap().count(), 1);
        fs::remove_file(fixture.to.join("two")).unwrap();
        let reviewed = fixture.review();
        fs::write(fixture.from.join("two"), b"new contents").unwrap();
        assert!(
            reviewed
                .stage_inner(&cancel, |_, _| panic!(
                    "changed source must prevent all reading"
                ))
                .err()
                .unwrap()
                .contains("source changed")
        );
        fixture.assert_empty();
    }

    #[test]
    fn preflight_and_midstream_cancellation_discard_the_whole_batch() {
        let fixture = Fixture::new();
        let cancelled = CopyCancellation::default();
        cancelled.cancel();
        assert_eq!(
            fixture
                .review()
                .stage_inner(&cancelled, |_, _| panic!("canceled must not read"))
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
        let cancel = CopyCancellation::default();
        let mut chunks = 0;
        assert_eq!(
            fixture
                .review()
                .stage_inner(&cancel, |item, offset| {
                    assert_eq!((item, offset), (0, CHUNK_BYTES as u64));
                    chunks += 1;
                    cancel.cancel();
                })
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
        assert_eq!(chunks, 1);
        fixture.assert_empty();
    }

    #[test]
    fn changes_to_checked_source_size_during_copy_are_refused() {
        for grows in [true, false] {
            let fixture = Fixture::new();
            let mut edit = false;
            let outcome = fixture
                .review()
                .stage_inner(&CopyCancellation::default(), |_, _| {
                    if !edit {
                        edit = true;
                        let file = File::options()
                            .write(true)
                            .open(fixture.from.join("one"))
                            .unwrap();
                        let new_size = if grows {
                            3 * CHUNK_BYTES as u64
                        } else {
                            CHUNK_BYTES as u64
                        };
                        file.set_len(new_size).unwrap();
                    }
                });
            assert!(
                outcome
                    .err()
                    .unwrap()
                    .contains(if grows { "grew" } else { "shorter" })
            );
            fixture.assert_empty();
        }
    }

    #[test]
    fn replacement_during_staging_and_late_collision_get_no_published_paths() {
        let fixture = Fixture::new();
        let mut replaced = false;
        let result = fixture
            .review()
            .stage_inner(&CopyCancellation::default(), |_, _| {
                if !replaced {
                    replaced = true;
                    fs::rename(
                        fixture.from.join("one"),
                        fixture.from.join("saved original"),
                    )
                    .unwrap();
                    fs::write(fixture.from.join("one"), b"replacement").unwrap();
                }
            });
        assert!(result.err().unwrap().contains("source changed"));
        assert_eq!(fs::read(fixture.from.join("one")).unwrap(), b"replacement");
        let mut occupied = false;
        let result = fixture
            .review()
            .stage_inner(&CopyCancellation::default(), |_, _| {
                if !occupied {
                    occupied = true;
                    fs::write(fixture.to.join("two"), b"keep me").unwrap();
                }
            });
        assert!(result.err().unwrap().contains("already exists"));
        assert_eq!(fs::read(fixture.to.join("two")).unwrap(), b"keep me");
        assert_eq!(fs::read_dir(&fixture.to).unwrap().count(), 1);
    }

    #[test]
    fn reaching_staged_does_not_outlive_destination_identity() {
        let fixture = Fixture::new();
        let staged = fixture
            .review()
            .stage(&CopyCancellation::default())
            .unwrap();
        let archived = fixture.root.path().join("Old destination");
        fs::rename(&fixture.to, &archived).unwrap();
        fs::create_dir(&fixture.to).unwrap();
        assert!(
            staged
                .revalidate()
                .unwrap_err()
                .contains("folder or mount changed")
        );
        drop(staged);
        fixture.assert_empty();
        assert_eq!(fs::read_dir(archived).unwrap().count(), 0);
    }
}
