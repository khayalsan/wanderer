//! Dormant, fixed existing-store append prototype. No ordinary caller, initial
//! enrollment, repair, overwrite, retention maintenance, or portability claim.
use super::namespaced_scan::{
    LedgerDirectory,
    snapshot::{self, HeldHistory, SnapshotError},
};
use super::*;
use crate::tag_catalog::{
    labels_profile::Labels,
    labels_revisions::{Head, Token},
};
use std::{
    io::Write,
    os::fd::FromRawFd,
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AppendError {
    Read(ReadError),
    Namespaced(SnapshotError),
    MissingStore,
    Expired,
    TokenUnavailable,
    StageUnavailable,
    Occupied,
    LinkRefused,
}

impl From<ReadError> for AppendError {
    fn from(error: ReadError) -> Self {
        Self::Read(error)
    }
}

impl From<FormatError> for AppendError {
    fn from(error: FormatError) -> Self {
        Self::Read(ReadError::Malformed(error))
    }
}

impl From<SnapshotError> for AppendError {
    fn from(error: SnapshotError) -> Self {
        match error {
            SnapshotError::File(read) => Self::Read(read),
            SnapshotError::Names(_) => Self::Namespaced(error),
        }
    }
}

/// Both variants mean the kernel reported successful linking. In the second,
/// do not report "nothing happened", retry, unlink, or silently rebase.
pub(crate) enum Publication {
    Appended(Head),
    PublishedNeedsVerification(Head),
}

/// Move-only short worker receipt. Retains the store, exact lock/head, and
/// complete bounded original history (max 256 record descriptors / 12 MiB).
/// It holds no flock while awaiting a decision. Not a UI retention policy.
pub(crate) struct Expected {
    space: LeafSpace,
    directory: Option<LedgerDirectory>,
    anchor: PathBuf,
    profile: PathBuf,
    store: Store,
    lock: HeldFile,
    roster: Roster,
    scan: Scan,
    observed: Instant,
}

pub(crate) struct PendingAppend {
    expected: Expected,
    slot: Slot,
    record: Record,
    bytes: Vec<u8>,
}

pub(crate) fn expect_current() -> Result<Expected, AppendError> {
    expect_under(Path::new(paths::ROOT), &configured_profile()?)
}

fn expect_under(anchor: &Path, profile: &Path) -> Result<Expected, AppendError> {
    let Bound::Store(store) = bind(anchor, profile)? else {
        return Err(AppendError::MissingStore);
    };
    let roster = store.roster()?;
    let lock = shared_lock(&store, &roster)?;
    if !store.still_bound(anchor, profile) || !store.roster().is_ok_and(|next| next == roster) {
        return Err(ReadError::Changed.into());
    }
    let scan = scan_locked(&store, &roster)?;
    scan.recheck(&store)?;
    lock.verify(&store)?;
    if !store.roster().is_ok_and(|next| next == roster) || !store.still_bound(anchor, profile) {
        return Err(ReadError::Changed.into());
    }
    scan.complete()?;
    // Deliberately release the shared lock, but retain its exact description
    // and path stamp. Never try to upgrade a live shared lock in place.
    lock.file.unlock().map_err(|_| ReadError::Refused)?;
    Ok(Expected {
        space: LeafSpace::Nested,
        directory: None,
        anchor: anchor.to_owned(),
        profile: profile.to_owned(),
        store,
        lock,
        roster,
        scan,
        observed: Instant::now(),
    })
}

/// Explicitly select the namespaced profile ledger; never search or fall
/// back to the old nested store. Detached snapshots cannot mint this receipt.
pub(crate) fn expect_namespaced_current() -> Result<Expected, AppendError> {
    let profile = configured_profile()?;
    let expected = expect_namespaced_under(Path::new(paths::ROOT), &profile);
    if !configured_profile().is_ok_and(|path| path.as_os_str() == profile.as_os_str()) {
        return Err(ReadError::Changed.into());
    }
    expected
}

pub(crate) fn expect_private_child_current() -> Result<Expected, AppendError> {
    let profile = configured_profile()?;
    let expected = expect_namespaced_in(
        LedgerDirectory::PrivateChild,
        Path::new(paths::ROOT),
        &profile,
    );
    if !configured_profile().is_ok_and(|path| path == profile) {
        return Err(ReadError::Changed.into());
    }
    expected
}

fn expect_namespaced_under(anchor: &Path, profile: &Path) -> Result<Expected, AppendError> {
    expect_namespaced_in(LedgerDirectory::Profile, anchor, profile)
}

fn expect_namespaced_in(
    directory: LedgerDirectory,
    anchor: &Path,
    profile: &Path,
) -> Result<Expected, AppendError> {
    let Some(HeldHistory {
        bound: store,
        lock,
        roster,
        scan,
    }) = snapshot::witness_for_append_in(directory, anchor, profile)?
    else {
        return Err(AppendError::MissingStore);
    };
    lock.file.unlock().map_err(|_| ReadError::Refused)?;
    Ok(Expected {
        space: LeafSpace::ProfileV1,
        directory: Some(directory),
        anchor: anchor.to_owned(),
        profile: profile.to_owned(),
        store,
        lock,
        roster,
        scan,
        observed: Instant::now(),
    })
}

impl Expected {
    pub(crate) fn reviewed_head(&self) -> Option<&Record> {
        self.scan.index.latest.as_ref()
    }

    fn still_bound_at(&self, at: &Stamp) -> bool {
        match self.directory {
            None => self.store.still_bound_at(&self.anchor, &self.profile, at),
            Some(directory) => {
                self.store.fingerprint().is_ok_and(|actual| actual == *at)
                    && directory
                        .bind(&self.anchor, &self.profile)
                        .is_ok_and(|rebound| {
                            rebound.chain == self.store.chain && rebound.original == *at
                        })
            }
        }
    }

    fn require_roster_at(&self, wanted: &Roster, at: &Stamp) -> Result<(), AppendError> {
        match self.directory {
            None if self.store.roster().is_ok_and(|actual| &actual == wanted) => Ok(()),
            None => Err(ReadError::Changed.into()),
            Some(directory) => {
                snapshot::require_same_roster_at(
                    directory,
                    &self.store,
                    &self.anchor,
                    &self.profile,
                    wanted,
                    at,
                )?;
                Ok(())
            }
        }
    }

    fn not_expired(&self) -> Result<(), AppendError> {
        if self.observed.elapsed() >= TTL {
            Err(AppendError::Expired)
        } else {
            Ok(())
        }
    }

    fn check_original(&self, slot: Slot) -> Result<(), AppendError> {
        self.not_expired()?;
        if let Some(directory) = self.directory {
            snapshot::verify_history(
                directory,
                &self.store,
                &self.anchor,
                &self.profile,
                &self.roster,
                &self.lock,
                &self.scan,
                Some(slot),
                || {},
            )?;
            return Ok(());
        }
        self.lock.verify(&self.store)?;
        self.scan.recheck(&self.store)?;
        if !self.store.still_bound(&self.anchor, &self.profile)
            || !self
                .store
                .roster()
                .is_ok_and(|actual| actual == self.roster)
        {
            return Err(ReadError::Changed.into());
        }
        Ok(())
    }

    pub(crate) fn prepare(self, labels: Labels) -> Result<PendingAppend, AppendError> {
        self.not_expired()?;
        self.prepare_with(labels, fresh_token()?)
    }

    fn prepare_with(self, labels: Labels, token: Token) -> Result<PendingAppend, AppendError> {
        self.not_expired()?;
        if self.scan.index.tokens.contains(&token) {
            return Err(FormatError::ReusedToken.into());
        }
        let previous = self.scan.index.latest.as_ref().map(Record::head);
        let record = Record::next(previous, token, labels)?;
        let slot = Slot(record.head().slot());
        let bytes = record.encode()?;
        Ok(PendingAppend {
            expected: self,
            slot,
            record,
            bytes,
        })
    }
}

fn fresh_token() -> Result<Token, AppendError> {
    Token::parse(&fresh_identifier()?).map_err(AppendError::from)
}

pub(crate) fn fresh_identifier() -> Result<String, AppendError> {
    let mut bytes = [0u8; 16];
    // SAFETY: the initialized fixed buffer is writable for its exact length.
    let count =
        unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), libc::GRND_NONBLOCK) };
    if count != bytes.len() as isize {
        return Err(AppendError::TokenUnavailable);
    }
    let mut encoded = String::with_capacity(bytes.len() * 2);
    const HEX: &[u8] = b"0123456789abcdef";
    for item in bytes {
        encoded.push(char::from(HEX[usize::from(item >> 4)]));
        encoded.push(char::from(HEX[usize::from(item & 15)]));
    }
    Ok(encoded)
}

// A closed kernel publication primitive for this private Store and one typed
// next Slot, not an arbitrary file writer or an existing lock creation helper.
struct AnonymousStage {
    file: File,
    original: Stamp,
}

impl AnonymousStage {
    fn create(store: &Store, bytes: &[u8]) -> Result<Self, AppendError> {
        // SAFETY: the relative dot and fd are live; O_TMPFILE is anonymous.
        let raw = unsafe {
            libc::openat(
                store.held.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if raw < 0 {
            return Err(AppendError::StageUnavailable);
        }
        // SAFETY: successful openat returned a new exclusive owning fd.
        let mut file = unsafe { File::from_raw_fd(raw) };
        let before = stage_stamp(store, &file, 0)?;
        if before.len != 0 || bytes.is_empty() || bytes.len() > MAX_RECORD_BYTES {
            return Err(AppendError::StageUnavailable);
        }
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| AppendError::StageUnavailable)?;
        let original = stage_stamp(store, &file, 0)?;
        if before.identity != original.identity || original.len != bytes.len() as u64 {
            return Err(AppendError::StageUnavailable);
        }
        let stage = Self { file, original };
        stage.check_before_link(store, bytes)?;
        Ok(stage)
    }

    fn check_before_link(&self, store: &Store, bytes: &[u8]) -> Result<(), AppendError> {
        if stage_stamp(store, &self.file, 0)? != self.original {
            return Err(AppendError::StageUnavailable);
        }
        read_matches(&self.file, bytes).map_err(|_| AppendError::StageUnavailable)?;
        if stage_stamp(store, &self.file, 0)? != self.original {
            return Err(AppendError::StageUnavailable);
        }
        Ok(())
    }

    fn link_once(&self, store: &Store, slot: Slot, space: LeafSpace) -> Result<(), AppendError> {
        let source = CString::new(procfd(&self.file).as_os_str().as_bytes())
            .map_err(|_| AppendError::LinkRefused)?;
        let name = CString::new(space.revision(slot)).map_err(|_| AppendError::LinkRefused)?;
        // SAFETY: source is only our live checked anonymous fd; destination
        // is one derived fixed leaf in the same held store. linkat never
        // replaces it. There is exactly one attempt and no fallback.
        let status = unsafe {
            libc::linkat(
                libc::AT_FDCWD,
                source.as_ptr(),
                store.held.as_raw_fd(),
                name.as_ptr(),
                libc::AT_SYMLINK_FOLLOW,
            )
        };
        if status == 0 {
            Ok(())
        } else if io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST) {
            Err(AppendError::Occupied)
        } else {
            Err(AppendError::LinkRefused)
        }
    }
}

fn stage_stamp(store: &Store, file: &File, links: u64) -> Result<Stamp, AppendError> {
    let meta = file.metadata().map_err(|_| AppendError::StageUnavailable)?;
    if !meta.is_file()
        || meta.uid() != store.uid
        || meta.nlink() != links
        || meta.mode() & 0o7777 != 0o600
    {
        return Err(AppendError::StageUnavailable);
    }
    let stamp = Stamp::of(file, &meta).map_err(|_| AppendError::StageUnavailable)?;
    if !stamp.identity.same_mount(&store.original.identity) {
        return Err(AppendError::StageUnavailable);
    }
    Ok(stamp)
}

impl PendingAppend {
    pub(crate) fn publish(self) -> Result<Publication, AppendError> {
        if !configured_profile()
            .is_ok_and(|profile| profile.as_os_str() == self.expected.profile.as_os_str())
            || self.expected.anchor != Path::new(paths::ROOT)
        {
            return Err(ReadError::Changed.into());
        }
        self.publish_with(|| {}, || {}, || {})
    }

    fn publish_with(
        mut self,
        after_stage: impl FnOnce(),
        before_link: impl FnOnce(),
        after_link: impl FnOnce(),
    ) -> Result<Publication, AppendError> {
        let expected = &mut self.expected;
        expected.not_expired()?;
        // On the admitted local Linux mount, exclusive flock uses another
        // operation on this retained *read-only* descriptor, not a writable
        // lock open. Dropping this single-use receipt releases the lock.
        expected.lock.file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => ReadError::Busy,
            TryLockError::Error(_) => ReadError::Refused,
        })?;
        expected.check_original(self.slot)?;
        // Check the exact reviewed encoding against the verified complete
        // history, including token reuse anywhere, not just the last record.
        expected.scan.index.add(self.slot.number(), &self.bytes)?;
        let name = expected.space.revision(self.slot);
        if !missing(&expected.store.held, OsStr::new(&name))? {
            return Err(AppendError::Occupied);
        }
        let stage = AnonymousStage::create(&expected.store, &self.bytes)?;
        after_stage();
        expected.check_original(self.slot)?;
        stage.check_before_link(&expected.store, &self.bytes)?;
        if !missing(&expected.store.held, OsStr::new(&name))? {
            return Err(AppendError::Occupied);
        }
        expected.not_expired()?;
        before_link();
        stage.link_once(&expected.store, self.slot, expected.space)?;
        after_link();
        let verified = self.verify_published(&stage, &name).is_ok();
        let head = self.record.head().clone();
        Ok(if verified {
            Publication::Appended(head)
        } else {
            Publication::PublishedNeedsVerification(head)
        })
    }

    fn verify_published(&self, stage: &AnonymousStage, name: &str) -> Result<(), AppendError> {
        let expected = &self.expected;
        let store = &expected.store;
        let committed = store.fingerprint()?;
        if committed.identity != store.original.identity || !expected.still_bound_at(&committed) {
            return Err(ReadError::Changed.into());
        }
        // Store.held is O_PATH; reopen the exact attached directory read-only
        // *relative to the held object* before asking the OS to sync it.
        let sync_dir = open_beneath(
            &store.held,
            Path::new("."),
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
        )
        .map_err(|_| ReadError::Changed)?;
        let info = checked_directory(&sync_dir, &store.path, store.uid, true, true)?;
        if Stamp::of(&sync_dir, &info)? != committed {
            return Err(ReadError::Changed.into());
        }
        sync_dir.sync_all().map_err(|_| ReadError::Changed)?;
        expected.lock.verify(store)?;
        expected.scan.recheck(store)?;
        let wanted = Roster {
            lock: true,
            slots: expected
                .roster
                .slots
                .iter()
                .copied()
                .chain([self.slot])
                .collect(),
        };
        expected.require_roster_at(&wanted, &committed)?;
        let (_, visible) = store.slot(name, MAX_RECORD_BYTES)?;
        let held = stage_stamp(store, &stage.file, 1)?;
        if held.identity != stage.original.identity
            || held.len != self.bytes.len() as u64
            || held != visible
        {
            return Err(ReadError::Changed.into());
        }
        read_matches(&stage.file, &self.bytes)?;
        let (_, rebound) = store.slot(name, MAX_RECORD_BYTES)?;
        if rebound != held
            || stage_stamp(store, &stage.file, 1)? != held
            || !expected.still_bound_at(&committed)
        {
            return Err(ReadError::Changed.into());
        }
        expected.lock.verify(store)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::{TagId, labels_revisions::MAX_REVISIONS};
    use std::{
        fs::{FileTimes, Permissions},
        os::unix::fs::PermissionsExt,
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        anchor: PathBuf,
        profile: PathBuf,
        store: PathBuf,
    }

    impl Fixture {
        fn new(enrolled: bool) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let anchor = temp.path().join("anchor");
            fs::create_dir(&anchor).unwrap();
            fs::set_permissions(&anchor, Permissions::from_mode(0o700)).unwrap();
            let profile = anchor.join("config").join("wanderer-gpui");
            let store = profile.join(STORE);
            let fixture = Self {
                _temp: temp,
                anchor,
                profile,
                store,
            };
            if enrolled {
                fixture.mkdir_store();
                fixture.put(LOCK, b"");
            }
            fixture
        }

        fn mkdir_store(&self) {
            fs::create_dir_all(&self.store).unwrap();
            fs::set_permissions(&self.store, Permissions::from_mode(0o700)).unwrap();
        }

        fn put(&self, name: &str, bytes: &[u8]) {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(self.store.join(name))
                .unwrap();
            file.set_permissions(Permissions::from_mode(0o600)).unwrap();
            file.write_all(bytes).unwrap();
        }

        fn names(&self) -> Vec<String> {
            let mut names = fs::read_dir(&self.store)
                .unwrap()
                .map(|item| item.unwrap().file_name().into_string().unwrap())
                .collect::<Vec<_>>();
            names.sort_unstable();
            names
        }

        fn expect(&self) -> Result<Expected, AppendError> {
            expect_under(&self.anchor, &self.profile)
        }

        fn begin(&self, n: u32) -> PendingAppend {
            self.expect()
                .unwrap()
                .prepare_with(labels(&format!("Label {n}")), token(n))
                .unwrap()
        }

        fn read(&self) -> Snapshot {
            read_under(&self.anchor, &self.profile, || {}).unwrap()
        }
    }

    fn token(n: u32) -> Token {
        Token::parse(&format!("{n:032x}")).unwrap()
    }

    fn labels(name: &str) -> Labels {
        Labels::from_labels(vec![(
            TagId::parse("000000000000000000000000000000ff").unwrap(),
            name.to_owned(),
        )])
        .unwrap()
    }

    fn publish(pending: PendingAppend) -> Result<Publication, AppendError> {
        pending.publish_with(|| {}, || {}, || {})
    }

    #[test]
    fn absent_or_incomplete_store_is_not_enrolled_or_repaired() {
        let f = Fixture::new(false);
        assert_eq!(f.expect().err(), Some(AppendError::MissingStore));
        assert!(!f.profile.parent().unwrap().exists());
        f.mkdir_store();
        assert_eq!(
            f.expect().err(),
            Some(AppendError::Read(ReadError::Malformed(
                FormatError::MissingLock
            ))),
        );
        assert!(f.names().is_empty());
        f.put(LOCK, b"Not a zero-byte lock");
        assert_eq!(
            f.expect().err(),
            Some(AppendError::Read(ReadError::Refused))
        );
        assert_eq!(
            fs::read(f.store.join(LOCK)).unwrap(),
            b"Not a zero-byte lock"
        );
    }

    #[test]
    fn pending_and_anonymous_stage_leave_no_visible_file_until_one_exact_link() {
        let f = Fixture::new(true);
        let lock = File::open(f.store.join(LOCK)).unwrap();
        let pending = f.begin(1);
        let bytes = pending.bytes.clone();
        assert_eq!(f.names(), [LOCK]);
        // An independently opened exclusive lock succeeds during the review
        // gap; the checked receipt holds the original fd, not a shared lock.
        lock.try_lock().unwrap();
        lock.unlock().unwrap();
        assert!(matches!(f.read(), Snapshot::Empty));
        let result = pending.publish_with(
            || {
                assert_eq!(f.names(), [LOCK]);
                assert!(matches!(
                    lock.try_lock_shared(),
                    Err(TryLockError::WouldBlock)
                ));
            },
            || assert_eq!(f.names(), [LOCK]),
            || {
                assert_eq!(f.names(), ["00000001.json", LOCK]);
                assert!(matches!(
                    lock.try_lock_shared(),
                    Err(TryLockError::WouldBlock)
                ));
            },
        );
        let Ok(Publication::Appended(first)) = result else {
            panic!("first publication not verified: {:?}", result.err())
        };
        assert_eq!(first.slot(), 1);
        let first_path = f.store.join("00000001.json");
        let first_meta = fs::metadata(&first_path).unwrap();
        assert_eq!(first_meta.mode() & 0o7777, 0o600);
        assert_eq!(first_meta.nlink(), 1);
        assert_eq!(first_meta.uid(), unsafe { libc::geteuid() });
        assert_eq!(fs::read(&first_path).unwrap(), bytes);
        assert_eq!(fs::read(f.store.join(LOCK)).unwrap(), b"");
        lock.try_lock_shared().unwrap();
        lock.unlock().unwrap();
        let next = f.begin(2);
        let expected = next.bytes.clone();
        let Ok(Publication::Appended(second)) = publish(next) else {
            panic!("second publication not verified")
        };
        assert_eq!(second.slot(), 2);
        assert_eq!(f.names(), ["00000001.json", "00000002.json", LOCK]);
        assert_eq!(fs::read(&first_path).unwrap(), bytes);
        assert_eq!(fs::metadata(&first_path).unwrap().ino(), first_meta.ino());
        assert_eq!(fs::read(f.store.join("00000002.json")).unwrap(), expected);
        let Snapshot::Revision(visible) = f.read() else {
            panic!("checked readback absent")
        };
        assert_eq!(visible.encode().unwrap(), expected);
    }

    #[test]
    fn busy_is_clean_and_one_of_two_independent_expectations_cannot_append_twice() {
        let f = Fixture::new(true);
        let pending = f.begin(1);
        let another_descriptor = File::open(f.store.join(LOCK)).unwrap();
        another_descriptor.try_lock_shared().unwrap();
        assert_eq!(
            pending
                .publish_with(|| panic!("staged while reader held lock"), || {}, || {})
                .err(),
            Some(AppendError::Read(ReadError::Busy)),
        );
        assert_eq!(f.names(), [LOCK]);
        another_descriptor.unlock().unwrap();
        let first = f.begin(2);
        let stale = f.begin(3);
        let bytes = first.bytes.clone();
        assert!(matches!(publish(first), Ok(Publication::Appended(_))));
        assert_eq!(
            stale
                .publish_with(|| panic!("staged stale plan"), || {}, || {})
                .err(),
            Some(AppendError::Read(ReadError::Changed)),
        );
        assert_eq!(f.names(), ["00000001.json", LOCK]);
        assert_eq!(fs::read(f.store.join("00000001.json")).unwrap(), bytes);
    }

    #[test]
    fn expired_or_older_token_reuse_never_creates_a_stage_or_slot() {
        let f = Fixture::new(true);
        let mut expected = f.expect().unwrap();
        expected.observed -= TTL + Duration::from_secs(1);
        assert_eq!(
            expected.prepare(labels("Stale")).err(),
            Some(AppendError::Expired)
        );
        let mut pending = f.begin(1);
        pending.expected.observed -= TTL + Duration::from_secs(1);
        assert_eq!(
            pending
                .publish_with(|| panic!("staged expired plan"), || {}, || {})
                .err(),
            Some(AppendError::Expired),
        );
        assert_eq!(f.names(), [LOCK]);
        assert!(matches!(publish(f.begin(1)), Ok(Publication::Appended(_))));
        assert!(matches!(publish(f.begin(2)), Ok(Publication::Appended(_))));
        assert_eq!(
            f.expect()
                .unwrap()
                .prepare_with(labels("Reuse"), token(1))
                .err(),
            Some(AppendError::Read(ReadError::Malformed(
                FormatError::ReusedToken
            ))),
        );
        assert_eq!(f.names(), ["00000001.json", "00000002.json", LOCK]);
    }

    #[test]
    fn a_full_contiguous_store_refuses_without_reserving_or_erasing_a_slot() {
        let f = Fixture::new(true);
        let mut previous: Option<Record> = None;
        for n in 1..=MAX_REVISIONS {
            let record = Record::next(
                previous.as_ref().map(Record::head),
                token(n),
                Labels::default(),
            )
            .unwrap();
            f.put(&Slot(n).filename(), &record.encode().unwrap());
            previous = Some(record);
        }
        let names = f.names();
        assert_eq!(
            f.expect()
                .unwrap()
                .prepare_with(Labels::default(), token(MAX_REVISIONS + 1))
                .err(),
            Some(AppendError::Read(ReadError::Malformed(
                FormatError::Capacity
            ))),
        );
        assert_eq!(f.names(), names);
    }

    #[test]
    fn stale_head_with_same_bytes_and_mtime_is_not_a_clean_slot_conflict() {
        let f = Fixture::new(true);
        let first = f.begin(1);
        let bytes = first.bytes.clone();
        assert!(matches!(publish(first), Ok(Publication::Appended(_))));
        let pending = f.begin(2);
        let path = f.store.join("00000001.json");
        let before = fs::metadata(&path).unwrap();
        fs::rename(&path, f.anchor.join("old")).unwrap();
        f.put("00000001.json", &bytes);
        File::open(&path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(before.modified().unwrap()))
            .unwrap();
        assert_ne!(before.ino(), fs::metadata(&path).unwrap().ino());
        assert_eq!(
            pending
                .publish_with(|| panic!("staged for a replaced head"), || {}, || {})
                .err(),
            Some(AppendError::Read(ReadError::Changed)),
        );
        assert_eq!(f.names(), ["00000001.json", LOCK]);
    }

    #[test]
    fn private_stage_cannot_publish_after_older_history_changes() {
        let f = Fixture::new(true);
        assert!(matches!(publish(f.begin(1)), Ok(Publication::Appended(_))));
        assert!(matches!(publish(f.begin(2)), Ok(Publication::Appended(_))));
        let pending = f.begin(3);
        let old = f.store.join("00000001.json");
        let before = fs::read(&old).unwrap();
        assert_eq!(
            pending
                .publish_with(
                    || {
                        assert_eq!(f.names(), ["00000001.json", "00000002.json", LOCK]);
                        // Keep the actual latest node unchanged. Changes anywhere
                        // in the old record chain must still stop publication.
                        fs::write(&old, vec![b'x'; before.len()]).unwrap();
                    },
                    || panic!("reached link with changed old history"),
                    || panic!("published with changed old history"),
                )
                .err(),
            Some(AppendError::Read(ReadError::Changed)),
        );
        assert_eq!(f.names(), ["00000001.json", "00000002.json", LOCK]);
    }

    #[test]
    fn real_final_boundary_eexist_never_replaces_the_competitors_file() {
        let f = Fixture::new(true);
        let pending = f.begin(1);
        let sentinel = b"synthetic competing claimant";
        let competitor = f.store.join("00000001.json");
        let identity = std::cell::Cell::new(None);
        let result = pending.publish_with(
            || {},
            || {
                f.put("00000001.json", sentinel);
                identity.set(Some(fs::metadata(&competitor).unwrap().ino()));
            },
            || panic!("linkat unexpectedly replaced a populated next slot"),
        );
        assert_eq!(result.err(), Some(AppendError::Occupied));
        assert_eq!(
            fs::metadata(&competitor).unwrap().ino(),
            identity.get().unwrap()
        );
        assert_eq!(fs::read(competitor).unwrap(), sentinel);
        assert_eq!(f.names(), ["00000001.json", LOCK]);
    }

    #[test]
    fn replacing_the_linked_slot_or_the_lock_is_uncertain_and_never_cleaned_up() {
        let f = Fixture::new(true);
        let first = f.begin(1);
        let bytes = first.bytes.clone();
        let mut original_ino = 0;
        let first_result = first.publish_with(
            || {},
            || {},
            || {
                let published = f.store.join("00000001.json");
                assert_eq!(fs::read(&published).unwrap(), bytes);
                original_ino = fs::metadata(&published).unwrap().ino();
                fs::rename(&published, f.anchor.join("real-linked-record")).unwrap();
                f.put("00000001.json", &bytes);
            },
        );
        assert!(
            matches!(first_result, Ok(Publication::PublishedNeedsVerification(head)) if head.slot() == 1)
        );
        assert_eq!(
            fs::metadata(f.anchor.join("real-linked-record"))
                .unwrap()
                .ino(),
            original_ino
        );
        assert_ne!(
            fs::metadata(f.store.join("00000001.json")).unwrap().ino(),
            original_ino
        );
        let second = f.begin(2);
        let bytes = second.bytes.clone();
        let result = second.publish_with(
            || {},
            || {},
            || {
                fs::rename(f.store.join(LOCK), f.anchor.join("held-lock")).unwrap();
                f.put(LOCK, b"");
            },
        );
        assert!(
            matches!(result, Ok(Publication::PublishedNeedsVerification(head)) if head.slot() == 2)
        );
        assert_eq!(fs::read(f.store.join("00000002.json")).unwrap(), bytes);
        assert_eq!(f.names(), ["00000001.json", "00000002.json", LOCK]);
        assert!(f.anchor.join("held-lock").is_file());
    }
    #[test]
    fn private_child_reads_and_appends_only_in_its_own_enrolled_ledger() {
        use crate::tag_catalog::labels_revisions::namespace::{lock_leaf, revision_leaf};
        let mut f = Fixture::new(false);
        f.store = f.profile.join(super::super::private_child::LEAF);
        f.mkdir_store();
        fs::set_permissions(&f.profile, Permissions::from_mode(0o755)).unwrap();
        let sentinel = f.profile.join("preference");
        fs::write(&sentinel, b"untouched").unwrap();
        let read = || {
            snapshot::read_in(
                LedgerDirectory::PrivateChild,
                &f.anchor,
                &f.profile,
                || {},
                || {},
            )
        };
        let expect = || expect_namespaced_in(LedgerDirectory::PrivateChild, &f.anchor, &f.profile);
        assert!(matches!(
            read().unwrap(),
            snapshot::ProfileSnapshot::Uninitialized
        ));
        assert!(matches!(expect(), Err(AppendError::MissingStore)));
        // This fixture starts from exactly the separately verified empty lock.
        // The enrollment suite exercises real lock publication, not this seeding.
        f.put(&lock_leaf(), b"");
        assert!(matches!(read().unwrap(), snapshot::ProfileSnapshot::Empty));
        let pending = expect()
            .unwrap()
            .prepare_with(labels("Review"), token(1))
            .unwrap();
        assert_eq!(f.names(), [lock_leaf()]);
        assert!(matches!(
            pending.publish_with(|| {}, || {}, || {}),
            Ok(Publication::Appended(head)) if head.slot() == 1
        ));
        let snapshot::ProfileSnapshot::Revision(head) = read().unwrap() else {
            panic!("expected checked label revision");
        };
        assert!(head.labels() == &labels("Review"));
        let slot = revision_leaf(Slot(1));
        assert!(!f.profile.join(&slot).exists());
        assert!(!f.profile.join(lock_leaf()).exists());
        assert_eq!(fs::read(&sentinel).unwrap(), b"untouched");

        f.put("unknown", b"untouched");
        assert!(read().is_err());
        assert!(expect().is_err());
        assert_eq!(fs::read(f.store.join("unknown")).unwrap(), b"untouched");
    }
}

#[cfg(test)]
mod namespaced_tests;
