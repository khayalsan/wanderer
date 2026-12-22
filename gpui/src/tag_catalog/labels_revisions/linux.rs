//! Dormant, read-only native Tags label store. Only the fixed native profile
//! and fixed files in its private `tag-labels` directory are considered.
//!
//! A successful result is a checked observation. It assumes an eventual writer
//! honors the same flock and does not prove durability, authenticity, or
//! rollback resistance against a lock-ignoring same-UID process.
use super::{Error as FormatError, Index, MAX_RECORD_BYTES, Record, Slot, SlotNames};
use crate::{
    editor_save_as::open_beneath, operation_linux_io::mount_id, profile,
    workspace_paths_linux as paths,
};
use std::{
    ffi::{CString, OsStr},
    fs::{self, File, Metadata, OpenOptions, TryLockError},
    io,
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{FileExt, MetadataExt, OpenOptionsExt},
        },
    },
    path::{Component, Path, PathBuf},
};

pub(crate) mod append;
pub(crate) mod namespaced_scan;
pub(crate) mod private_child;

const STORE: &str = "tag-labels";
const LOCK: &str = "commit.lock";

pub(crate) enum Snapshot {
    Absent,
    Empty,
    Revision(Record),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadError {
    Refused,
    Changed,
    Busy,
    Malformed(FormatError),
}

/// The ordinary native profile selection, not a content- or user-selected
/// arbitrary source. Do not canonicalize a symlinked HOME before the OS fence.
pub(crate) fn read_current() -> Result<Snapshot, ReadError> {
    read_under(Path::new(paths::ROOT), &configured_profile()?, || {})
}

fn configured_profile() -> Result<PathBuf, ReadError> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    profile::directory(home.as_deref()).ok_or(ReadError::Refused)
}

fn exact_absolute(path: &Path) -> bool {
    path.to_str()
        .and_then(|raw| raw.strip_prefix('/'))
        .is_some_and(|raw| {
            raw.is_empty()
                || (raw.len() < 4095
                    && !raw.chars().any(char::is_control)
                    && !raw.split('/').any(|part| matches!(part, "" | "." | "..")))
        })
}

fn exact_path(file: &File, expected: &Path) -> bool {
    paths::checked_path(file, expected)
        .is_ok_and(|current| current.as_os_str() == expected.as_os_str())
}

fn procfd(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

/// Distinguish only real ENOENT in a held parent. A dangling link is occupied;
/// an inaccessible or wrong-type child is never converted to an absence.
fn missing(parent: &File, one_name: &OsStr) -> Result<bool, ReadError> {
    let name = CString::new(one_name.as_bytes()).map_err(|_| ReadError::Refused)?;
    let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: fd/name remain live and the output points to writable storage.
    let result = unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            info.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if result == 0 {
        Ok(false)
    } else if io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
        Ok(true)
    } else {
        Err(ReadError::Refused)
    }
}

#[derive(Eq, PartialEq)]
struct Identity {
    dev: u64,
    ino: u64,
    mount: String,
    mode: u32,
    uid: u32,
    gid: u32,
}

impl Identity {
    fn of(file: &File, info: &Metadata) -> Result<Self, ReadError> {
        if info.ino() == 0 {
            return Err(ReadError::Refused);
        }
        Ok(Self {
            dev: info.dev(),
            ino: info.ino(),
            mount: mount_id(file).map_err(|_| ReadError::Refused)?,
            mode: info.mode(),
            uid: info.uid(),
            gid: info.gid(),
        })
    }

    fn same_mount(&self, other: &Self) -> bool {
        self.dev == other.dev && self.mount == other.mount
    }
}

#[derive(Eq, PartialEq)]
struct Stamp {
    identity: Identity,
    len: u64,
    links: u64,
    changed: (i64, i64),
    modified: (i64, i64),
}

impl Stamp {
    fn of(file: &File, info: &Metadata) -> Result<Self, ReadError> {
        Ok(Self {
            identity: Identity::of(file, info)?,
            len: info.len(),
            links: info.nlink(),
            changed: (info.ctime(), info.ctime_nsec()),
            modified: (info.mtime(), info.mtime_nsec()),
        })
    }
}

#[derive(Eq, PartialEq)]
struct MissingPath {
    // Reopening the same missing prefix under replaced parents cannot prove
    // it was absent under the original directory chain.
    chain: Vec<Identity>,
    child: PathBuf,
}

struct Store {
    held: File,
    path: PathBuf,
    chain: Vec<Identity>,
    original: Stamp,
    uid: u32,
}

enum Bound {
    Absent(MissingPath),
    Store(Store),
}

fn checked_directory(
    file: &File,
    path: &Path,
    uid: u32,
    owned: bool,
    private: bool,
) -> Result<Metadata, ReadError> {
    let info = file.metadata().map_err(|_| ReadError::Refused)?;
    if !info.is_dir()
        || (info.uid() != uid && (owned || info.uid() != 0))
        || info.mode() & 0o022 != 0
        || (private && info.mode() & 0o7777 != 0o700)
        || !exact_path(file, path)
    {
        return Err(ReadError::Refused);
    }
    // Existing allowlist checks the filesystem, without opening for write.
    paths::verify_write_directory(file, path).map_err(|_| ReadError::Refused)?;
    Ok(info)
}

fn bind(anchor: &Path, profile: &Path) -> Result<Bound, ReadError> {
    bind_fixed(anchor, profile, FixedDirectory::NestedStore)
}

// A closed set of private destinations, not an arbitrary folder reader.
enum FixedDirectory {
    NestedStore,
    NamespacedProfile,
    SetupProfileParent,
    SetupPrivateChild,
}

fn bind_fixed(anchor: &Path, profile: &Path, fixed: FixedDirectory) -> Result<Bound, ReadError> {
    if !exact_absolute(anchor)
        || !exact_absolute(profile)
        || profile.file_name() != Some(OsStr::new("wanderer-gpui"))
    {
        return Err(ReadError::Refused);
    }
    let target = match fixed {
        FixedDirectory::NestedStore => profile.join(STORE),
        FixedDirectory::NamespacedProfile | FixedDirectory::SetupProfileParent => profile.to_owned(),
        FixedDirectory::SetupPrivateChild => profile.join(private_child::LEAF),
    };
    if !exact_absolute(&target) {
        return Err(ReadError::Refused);
    }
    let relative = target
        .strip_prefix(anchor)
        .map_err(|_| ReadError::Refused)?;
    if profile == anchor || profile.strip_prefix(anchor).is_err() {
        return Err(ReadError::Refused);
    }
    // SAFETY: geteuid takes no arguments and has no side effects.
    let uid = unsafe { libc::geteuid() };
    let mut path = anchor.to_path_buf();
    let mut held = paths::directory(anchor).map_err(|_| ReadError::Refused)?;
    let metadata = checked_directory(&held, &path, uid, false, false)?;
    let mut chain = vec![Identity::of(&held, &metadata)?];
    for component in relative.components() {
        let Component::Normal(leaf) = component else {
            return Err(ReadError::Refused);
        };
        path.push(leaf);
        if missing(&held, leaf)? {
            return Ok(Bound::Absent(MissingPath { chain, child: path }));
        }
        held = open_beneath(&held, Path::new(leaf), libc::O_PATH | libc::O_DIRECTORY, 0)
            .map_err(|_| ReadError::Refused)?;
        let private = path == target && !matches!(fixed, FixedDirectory::SetupProfileParent);
        let metadata = checked_directory(&held, &path, uid, path == profile || private, private)?;
        if path == target {
            let original = Stamp::of(&held, &metadata)?;
            if !original
                .identity
                .same_mount(chain.last().ok_or(ReadError::Refused)?)
            {
                return Err(ReadError::Refused);
            }
            return Ok(Bound::Store(Store {
                held,
                path,
                chain,
                original,
                uid,
            }));
        }
        chain.push(Identity::of(&held, &metadata)?);
    }
    Err(ReadError::Refused)
}

// Closed filename projections, never caller-provided path authority.
#[derive(Clone, Copy)]
enum LeafSpace {
    Nested,
    ProfileV1,
}

impl LeafSpace {
    fn lock(self) -> String {
        match self {
            Self::Nested => LOCK.to_owned(),
            Self::ProfileV1 => super::namespace::lock_leaf(),
        }
    }

    fn revision(self, slot: Slot) -> String {
        match self {
            Self::Nested => slot.filename(),
            Self::ProfileV1 => super::namespace::revision_leaf(slot),
        }
    }
}

#[derive(Eq, PartialEq)]
struct Roster {
    lock: bool,
    slots: Vec<Slot>,
}

impl Store {
    fn roster(&self) -> Result<Roster, ReadError> {
        let iter = fs::read_dir(procfd(&self.held)).map_err(|_| ReadError::Refused)?;
        let mut names = SlotNames::default();
        let mut lock = false;
        for item in iter {
            let leaf = item.map_err(|_| ReadError::Refused)?.file_name();
            let raw = leaf.as_bytes();
            names.add(raw).map_err(ReadError::Malformed)?;
            lock |= raw == LOCK.as_bytes();
        }
        Ok(Roster {
            lock,
            slots: names.finish().map_err(ReadError::Malformed)?,
        })
    }

    fn fingerprint(&self) -> Result<Stamp, ReadError> {
        Stamp::of(
            &self.held,
            &checked_directory(&self.held, &self.path, self.uid, true, true)?,
        )
    }

    fn still_bound(&self, anchor: &Path, profile: &Path) -> bool {
        self.still_bound_at(anchor, profile, &self.original)
    }

    fn still_bound_at(&self, anchor: &Path, profile: &Path, at: &Stamp) -> bool {
        self.still_bound_in(anchor, profile, at, FixedDirectory::NestedStore)
    }

    fn still_bound_in(
        &self,
        anchor: &Path,
        profile: &Path,
        at: &Stamp,
        fixed: FixedDirectory,
    ) -> bool {
        self.fingerprint().is_ok_and(|stamp| stamp == *at)
            && matches!(bind_fixed(anchor, profile, fixed), Ok(Bound::Store(current))
                if current.chain == self.chain && current.original == *at)
    }

    fn slot(&self, name: &str, max_len: usize) -> Result<(File, Stamp), ReadError> {
        let pinned = open_beneath(&self.held, Path::new(name), libc::O_PATH, 0)
            .map_err(|_| ReadError::Refused)?;
        let stamp = self.inspect(&pinned, name, max_len)?;
        Ok((pinned, stamp))
    }

    fn inspect(&self, file: &File, name: &str, max_len: usize) -> Result<Stamp, ReadError> {
        let meta = file.metadata().map_err(|_| ReadError::Refused)?;
        if !meta.is_file()
            || meta.uid() != self.uid
            || meta.mode() & 0o7777 != 0o600
            || meta.nlink() != 1
            || !exact_path(file, &self.path.join(name))
        {
            return Err(ReadError::Refused);
        }
        if meta.len() > max_len as u64 {
            return if max_len == 0 {
                Err(ReadError::Refused)
            } else {
                Err(ReadError::Malformed(FormatError::TooLarge))
            };
        }
        let stamp = Stamp::of(file, &meta)?;
        if !stamp.identity.same_mount(&self.original.identity) {
            return Err(ReadError::Refused);
        }
        Ok(stamp)
    }
}

struct HeldFile {
    file: File,
    name: String,
    original: Stamp,
    limit: usize,
}

impl HeldFile {
    fn open(store: &Store, name: String, limit: usize) -> Result<Self, ReadError> {
        let (pinned, original) = store.slot(&name, limit)?;
        // Reopen only this admitted, still-held descriptor; O_PATH inspection
        // above never opens a FIFO/device/directory for data.
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(procfd(&pinned))
            .map_err(|_| ReadError::Refused)?;
        let this = Self {
            file,
            name,
            original,
            limit,
        };
        this.verify(store)?;
        Ok(this)
    }

    fn verify(&self, store: &Store) -> Result<(), ReadError> {
        if !store
            .inspect(&self.file, &self.name, self.limit)
            .is_ok_and(|now| now == self.original)
            || !store
                .slot(&self.name, self.limit)
                .is_ok_and(|(_, now)| now == self.original)
        {
            return Err(ReadError::Changed);
        }
        Ok(())
    }

    fn freeze(self, store: &Store) -> Result<Frozen, ReadError> {
        let mut bytes = vec![0; self.original.len as usize];
        self.file
            .read_exact_at(&mut bytes, 0)
            .map_err(|_| ReadError::Changed)?;
        self.verify(store)?;
        Ok(Frozen { held: self, bytes })
    }
}

struct Frozen {
    held: HeldFile,
    bytes: Vec<u8>,
}

impl Frozen {
    fn recheck(&self, store: &Store) -> Result<(), ReadError> {
        self.held.verify(store)?;
        read_matches(&self.held.file, &self.bytes)?;
        self.held.verify(store)
    }
}

fn read_matches(file: &File, bytes: &[u8]) -> Result<(), ReadError> {
    let mut buf = [0; 8192];
    for (index, original) in bytes.chunks(buf.len()).enumerate() {
        let offset = (index * buf.len()) as u64;
        let next = &mut buf[..original.len()];
        file.read_exact_at(next, offset)
            .map_err(|_| ReadError::Changed)?;
        if next != original {
            return Err(ReadError::Changed);
        }
    }
    Ok(())
}

/// The caller privately holds the exact store lock, and supplied its checked
/// roster from within that hold. This routine never acquires its own lock.
struct Scan {
    index: Index,
    records: Vec<Frozen>,
    bad: Option<FormatError>,
}

fn scan_locked(store: &Store, roster: &Roster) -> Result<Scan, ReadError> {
    scan_locked_in(store, roster, LeafSpace::Nested)
}

fn scan_locked_in(store: &Store, roster: &Roster, space: LeafSpace) -> Result<Scan, ReadError> {
    let mut index = Index::default();
    let mut records = Vec::with_capacity(roster.slots.len());
    let mut bad = None;
    // At most 256 held record descriptors and 12 MiB of frozen bytes.
    for slot in &roster.slots {
        let frozen =
            HeldFile::open(store, space.revision(*slot), MAX_RECORD_BYTES)?.freeze(store)?;
        let validated = index.add(slot.number(), &frozen.bytes);
        records.push(frozen);
        if let Err(error) = validated {
            bad = Some(error);
            break;
        }
    }
    Ok(Scan {
        index,
        records,
        bad,
    })
}

impl Scan {
    fn recheck(&self, store: &Store) -> Result<(), ReadError> {
        for entry in &self.records {
            entry.recheck(store)?;
        }
        Ok(())
    }

    fn complete(&self) -> Result<(), ReadError> {
        self.bad
            .map_or(Ok(()), |error| Err(ReadError::Malformed(error)))
    }

    fn into_latest(self) -> Result<Option<Record>, ReadError> {
        self.complete()?;
        self.index.into_latest().map_err(ReadError::Malformed)
    }
}

fn shared_lock(store: &Store, roster: &Roster) -> Result<HeldFile, ReadError> {
    shared_lock_in(store, roster, LeafSpace::Nested)
}

fn shared_lock_in(store: &Store, roster: &Roster, space: LeafSpace) -> Result<HeldFile, ReadError> {
    if !roster.lock {
        return Err(ReadError::Malformed(FormatError::MissingLock));
    }
    let lock = HeldFile::open(store, space.lock(), 0)?;
    lock.file.try_lock_shared().map_err(|error| match error {
        TryLockError::WouldBlock => ReadError::Busy,
        TryLockError::Error(_) => ReadError::Refused,
    })?;
    lock.verify(store)?;
    Ok(lock)
}

fn read_under(
    anchor: &Path,
    profile: &Path,
    before_recheck: impl FnOnce(),
) -> Result<Snapshot, ReadError> {
    let store = match bind(anchor, profile)? {
        Bound::Absent(missing) => {
            before_recheck();
            return if matches!(bind(anchor, profile), Ok(Bound::Absent(next)) if next == missing) {
                Ok(Snapshot::Absent)
            } else {
                Err(ReadError::Changed)
            };
        }
        Bound::Store(store) => store,
    };
    let roster = store.roster()?;
    let lock = shared_lock(&store, &roster)?;
    if !store.still_bound(anchor, profile) || !store.roster().is_ok_and(|next| next == roster) {
        return Err(ReadError::Changed);
    }
    let scan = scan_locked(&store, &roster)?;
    before_recheck();
    scan.recheck(&store)?;
    lock.verify(&store)?;
    if !store.roster().is_ok_and(|next| next == roster) || !store.still_bound(anchor, profile) {
        return Err(ReadError::Changed);
    }
    match scan.into_latest()? {
        Some(head) => Ok(Snapshot::Revision(head)),
        None => Ok(Snapshot::Empty),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::{TagId, labels_profile::Labels, labels_revisions::Token};
    use std::{
        fs::{FileTimes, Permissions},
        io::Write,
        os::unix::fs::{PermissionsExt, symlink},
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        anchor: PathBuf,
        profile: PathBuf,
        store: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let anchor = temp.path().join("known");
            fs::create_dir(&anchor).unwrap();
            fs::set_permissions(&anchor, Permissions::from_mode(0o700)).unwrap();
            let profile = anchor.join("native-config").join("wanderer-gpui");
            let store = profile.join(STORE);
            Self {
                _temp: temp,
                anchor,
                profile,
                store,
            }
        }

        fn create_directory(&self) {
            fs::create_dir_all(&self.store).unwrap();
            fs::set_permissions(&self.store, Permissions::from_mode(0o700)).unwrap();
        }

        fn create_store(&self) {
            self.create_directory();
            self.put(LOCK, b"");
        }

        fn put(&self, name: &str, bytes: &[u8]) {
            let path = self.store.join(name);
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .unwrap();
            f.set_permissions(Permissions::from_mode(0o600)).unwrap();
            f.write_all(bytes).unwrap();
        }

        fn read(&self) -> Result<Snapshot, ReadError> {
            read_under(&self.anchor, &self.profile, || {})
        }

        fn change(&self, hook: impl FnOnce()) -> Option<ReadError> {
            read_under(&self.anchor, &self.profile, hook).err()
        }

        fn one_record(&self) -> Vec<u8> {
            let bytes = revision(None, 1, None).encode().unwrap();
            self.put("00000001.json", &bytes);
            bytes
        }
    }

    fn revision(previous: Option<&Record>, token: u32, label: Option<&str>) -> Record {
        let labels = label.map_or_else(Labels::default, |label| {
            Labels::from_labels(vec![(
                TagId::parse(&format!("{:032x}", 255)).unwrap(),
                label.to_owned(),
            )])
            .unwrap()
        });
        Record::next(
            previous.map(Record::head),
            Token::parse(&format!("{token:032x}")).unwrap(),
            labels,
        )
        .unwrap()
    }

    #[test]
    fn actual_absence_empty_and_zero_label_genesis_stay_distinct_without_creation() {
        let f = Fixture::new();
        assert!(matches!(f.read(), Ok(Snapshot::Absent)));
        assert!(!f.profile.parent().unwrap().exists());
        fs::create_dir_all(&f.profile).unwrap();
        assert!(matches!(f.read(), Ok(Snapshot::Absent)));
        assert!(!f.store.exists());
        f.create_directory();
        assert_eq!(
            f.read().err(),
            Some(ReadError::Malformed(FormatError::MissingLock))
        );
        assert_eq!(fs::read_dir(&f.store).unwrap().count(), 0);
        f.put(LOCK, b"");
        assert!(matches!(f.read(), Ok(Snapshot::Empty)));
        assert_eq!(fs::read_dir(&f.store).unwrap().count(), 1);
        let bytes = f.one_record();
        let Ok(Snapshot::Revision(first)) = f.read() else {
            panic!("genesis was not a revision")
        };
        assert_eq!(first.head().slot(), 1);
        assert!(first.labels().labels().is_empty());
        assert_eq!(fs::read(f.store.join("00000001.json")).unwrap(), bytes);
        assert_eq!(fs::metadata(f.store.join(LOCK)).unwrap().len(), 0);
    }

    #[test]
    fn contiguous_valid_chain_returns_latest_and_corrupt_history_is_not_skipped() {
        let f = Fixture::new();
        f.create_store();
        let first = revision(None, 1, Some("Before"));
        let second = revision(Some(&first), 2, Some("Most recent"));
        f.put("00000001.json", &first.encode().unwrap());
        f.put("00000002.json", &second.encode().unwrap());
        let Ok(Snapshot::Revision(latest)) = f.read() else {
            panic!("full chain unavailable")
        };
        assert_eq!(latest.encode().unwrap(), second.encode().unwrap());
        assert_eq!(latest.labels().labels()[0].name(), "Most recent");
        fs::write(f.store.join("00000001.json"), b"malformed").unwrap();
        assert_eq!(
            f.read().err(),
            Some(ReadError::Malformed(FormatError::Malformed))
        );
        fs::remove_file(f.store.join("00000001.json")).unwrap();
        assert_eq!(
            f.read().err(),
            Some(ReadError::Malformed(FormatError::WrongSlot))
        );
    }

    #[test]
    fn strict_directory_lock_and_record_nodes_refuse_without_following() {
        let f = Fixture::new();
        f.create_store();
        fs::set_permissions(&f.store, Permissions::from_mode(0o750)).unwrap();
        assert_eq!(f.read().err(), Some(ReadError::Refused));
        fs::set_permissions(&f.store, Permissions::from_mode(0o700)).unwrap();
        let lock = f.store.join(LOCK);
        fs::set_permissions(&lock, Permissions::from_mode(0o640)).unwrap();
        assert_eq!(f.read().err(), Some(ReadError::Refused));
        fs::set_permissions(&lock, Permissions::from_mode(0o600)).unwrap();
        fs::write(&lock, b"Not a lock with zero content").unwrap();
        assert_eq!(f.read().err(), Some(ReadError::Refused));
        fs::write(&lock, b"").unwrap();
        let leaf = f.store.join("00000001.json");
        let outside = f.anchor.join("not-a-label-source");
        fs::write(&outside, revision(None, 1, None).encode().unwrap()).unwrap();
        fs::set_permissions(&outside, Permissions::from_mode(0o600)).unwrap();
        symlink(&outside, &leaf).unwrap();
        assert_eq!(f.read().err(), Some(ReadError::Refused));
        fs::remove_file(&leaf).unwrap();
        fs::hard_link(&outside, &leaf).unwrap();
        assert_eq!(f.read().err(), Some(ReadError::Refused));
        fs::remove_file(&leaf).unwrap();
        let name = CString::new(leaf.as_os_str().as_bytes()).unwrap();
        // SAFETY: name is valid on the live private fixture; no fd returned.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(f.read().err(), Some(ReadError::Refused));
        assert_eq!(fs::metadata(&lock).unwrap().mode() & 0o7777, 0o600);
        assert_eq!(fs::metadata(&outside).unwrap().nlink(), 1);
    }

    #[test]
    fn malformed_raw_names_and_oversized_records_are_not_partially_used() {
        let f = Fixture::new();
        f.create_store();
        f.put("00000001.json", &vec![0; MAX_RECORD_BYTES + 1]);
        assert_eq!(
            f.read().err(),
            Some(ReadError::Malformed(FormatError::TooLarge))
        );
        let name = OsStr::from_bytes(b"\xff");
        fs::write(f.store.join(name), b"synthetic").unwrap();
        // Invalid names win before any record-size or bytes inspection.
        assert_eq!(
            f.read().err(),
            Some(ReadError::Malformed(FormatError::UnexpectedEntry))
        );
    }

    #[test]
    fn shared_read_lock_contends_with_real_exclusive_flock_without_writing() {
        let f = Fixture::new();
        f.create_store();
        f.one_record();
        let writer = OpenOptions::new()
            .write(true)
            .open(f.store.join(LOCK))
            .unwrap();
        writer.try_lock().unwrap();
        assert_eq!(f.read().err(), Some(ReadError::Busy));
        writer.unlock().unwrap();
        assert_eq!(
            f.change(|| {
                // A real concurrently opened writer descriptor must still be fenced
                // after decoding and just before this snapshot's recheck.
                assert!(matches!(writer.try_lock(), Err(TryLockError::WouldBlock)));
            }),
            None
        );
        writer.try_lock().unwrap();
        assert_eq!(fs::metadata(f.store.join(LOCK)).unwrap().len(), 0);
    }

    #[test]
    fn absence_is_rechecked_and_never_claimed_under_a_replaced_anchor() {
        let f = Fixture::new();
        assert_eq!(f.change(|| f.create_store()), Some(ReadError::Changed));
        let other = Fixture::new();
        assert_eq!(
            other.change(|| {
                fs::rename(&other.anchor, other.anchor.with_extension("old")).unwrap();
                fs::create_dir(&other.anchor).unwrap();
            }),
            Some(ReadError::Changed),
        );
    }

    #[test]
    fn dissenting_record_lock_and_store_replacements_are_refused_even_if_bytes_match() {
        let f = Fixture::new();
        f.create_store();
        let bytes = f.one_record();
        assert_eq!(
            f.change(|| {
                let leaf = f.store.join("00000001.json");
                fs::rename(&leaf, f.anchor.join("held-old-record")).unwrap();
                f.put("00000001.json", &bytes);
            }),
            Some(ReadError::Changed),
        );
        assert_eq!(
            f.change(|| {
                fs::rename(f.store.join(LOCK), f.anchor.join("held-old-lock")).unwrap();
                f.put(LOCK, b"");
            }),
            Some(ReadError::Changed),
        );
        assert_eq!(
            f.change(|| {
                fs::rename(&f.store, f.anchor.join("held-old-store")).unwrap();
                f.create_store();
                f.put("00000001.json", &bytes);
            }),
            Some(ReadError::Changed),
        );
    }

    #[test]
    fn changed_ancestor_and_late_roster_are_rejected_even_with_an_unchanged_head() {
        let f = Fixture::new();
        f.create_store();
        let bytes = f.one_record();
        let record = Record::decode(&bytes).unwrap();
        assert_eq!(
            f.change(|| {
                let second = revision(Some(&record), 2, None);
                f.put("00000002.json", &second.encode().unwrap());
            }),
            Some(ReadError::Changed),
        );
        let relocated = f.anchor.with_extension("old");
        assert_eq!(
            f.change(|| {
                let parent = f.profile.parent().unwrap();
                let dir = parent.file_name().unwrap();
                fs::rename(&f.anchor, &relocated).unwrap();
                fs::create_dir(&f.anchor).unwrap();
                fs::rename(relocated.join(dir), parent).unwrap();
            }),
            Some(ReadError::Changed),
        );
    }

    #[test]
    fn full_reread_compares_late_chunks_even_when_the_stamp_is_assumed_unchanged() {
        let f = Fixture::new();
        f.create_store();
        let size = MAX_RECORD_BYTES - 3;
        f.put("00000001.json", &vec![b'a'; size]);
        let Bound::Store(store) = bind(&f.anchor, &f.profile).unwrap() else {
            panic!()
        };
        let file = HeldFile::open(&store, "00000001.json".to_owned(), MAX_RECORD_BYTES).unwrap();
        let mut frozen = file.freeze(&store).unwrap();
        let writer = OpenOptions::new()
            .write(true)
            .open(f.store.join("00000001.json"))
            .unwrap();
        let before = writer.metadata().unwrap().modified().unwrap();
        writer.write_all_at(b"b", (size - 1) as u64).unwrap();
        writer
            .set_times(FileTimes::new().set_modified(before))
            .unwrap();
        assert_eq!(frozen.recheck(&store), Err(ReadError::Changed));
        // Exercise the independent full-byte check, not just metadata refusal:
        // simulate a metadata witness that already matches the new node state.
        frozen.held.original = store
            .inspect(&frozen.held.file, &frozen.held.name, MAX_RECORD_BYTES)
            .unwrap();
        assert!(frozen.held.verify(&store).is_ok());
        assert_eq!(frozen.recheck(&store), Err(ReadError::Changed));
    }
}
