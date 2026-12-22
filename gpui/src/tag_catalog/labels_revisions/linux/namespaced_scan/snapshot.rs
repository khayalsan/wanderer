//! Dormant verified read-only snapshot of fixed reserved profile leaves.
//! Neither this snapshot nor the name scanner authorizes any mutation.
use super::*;

const SPACE: LeafSpace = LeafSpace::ProfileV1;

pub(crate) enum ProfileSnapshot {
    Uninitialized,
    Empty,
    Revision(Record),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SnapshotError {
    Names(ScanError),
    File(ReadError),
}

impl From<ScanError> for SnapshotError {
    fn from(value: ScanError) -> Self {
        Self::Names(value)
    }
}

impl From<ReadError> for SnapshotError {
    fn from(value: ReadError) -> Self {
        Self::File(value)
    }
}

pub(crate) fn read_namespaced_current() -> Result<ProfileSnapshot, SnapshotError> {
    let profile = configured_profile().map_err(|_| ScanError::Unavailable)?;
    let snapshot = read_under(Path::new(paths::ROOT), &profile, || {}, || {});
    if !configured_profile().is_ok_and(|now| now.as_os_str() == profile.as_os_str()) {
        return Err(ScanError::Changed.into());
    }
    snapshot
}

pub(crate) fn read_private_child_current() -> Result<ProfileSnapshot, SnapshotError> {
    let profile = configured_profile().map_err(|_| ScanError::Unavailable)?;
    let snapshot = read_in(
        LedgerDirectory::PrivateChild,
        Path::new(paths::ROOT),
        &profile,
        || {},
        || {},
    );
    if !configured_profile().is_ok_and(|now| now == profile) {
        return Err(ScanError::Changed.into());
    }
    snapshot
}

fn map_names(observed: ObservedNames) -> Roster {
    // Deliberately ignore the *total* entry count across stable scans: an
    // unrelated preferences sibling can legitimately be added or replaced.
    match observed.roster {
        NamedRoster::NoReservedNames => Roster {
            lock: false,
            slots: Vec::new(),
        },
        NamedRoster::LockNamed(slots) => Roster { lock: true, slots },
    }
}

fn require_same_roster(
    directory: LedgerDirectory,
    bound: &Store,
    anchor: &Path,
    profile: &Path,
    expected: &Roster,
) -> Result<(), SnapshotError> {
    let current = bound.fingerprint().map_err(|_| ScanError::Changed)?;
    require_same_roster_at(directory, bound, anchor, profile, expected, &current)
}

pub(in super::super) fn require_same_roster_at(
    directory: LedgerDirectory,
    bound: &Store,
    anchor: &Path,
    profile: &Path,
    expected: &Roster,
    at: &Stamp,
) -> Result<(), SnapshotError> {
    require_roster_with_room(directory, bound, anchor, profile, expected, at, None)
}

fn require_roster_with_room(
    directory: LedgerDirectory,
    bound: &Store,
    anchor: &Path,
    profile: &Path,
    expected: &Roster,
    at: &Stamp,
    next_slot: Option<Slot>,
) -> Result<(), SnapshotError> {
    let roster = map_names(directory.scan(
        bound,
        anchor,
        profile,
        at,
        next_slot.map(ProspectiveLeaf::Revision),
        || {},
    )?);
    if &roster != expected {
        return Err(ScanError::Changed.into());
    }
    Ok(())
}

// This witness is not exposed by the detached read API. A private explicit
// append review may take it instead, including the original held descriptors.
pub(in super::super) struct HeldHistory {
    pub(in super::super) bound: Store,
    pub(in super::super) lock: HeldFile,
    pub(in super::super) roster: Roster,
    pub(in super::super) scan: Scan,
}

#[cfg(test)]
pub(in super::super) fn witness_for_append(
    anchor: &Path,
    profile: &Path,
) -> Result<Option<HeldHistory>, SnapshotError> {
    witness_for_append_in(LedgerDirectory::Profile, anchor, profile)
}

pub(in super::super) fn witness_for_append_in(
    directory: LedgerDirectory,
    anchor: &Path,
    profile: &Path,
) -> Result<Option<HeldHistory>, SnapshotError> {
    read_held(directory, anchor, profile, || {}, || {})
}

fn read_under(
    anchor: &Path,
    profile: &Path,
    before_recheck: impl FnOnce(),
    after_bytes: impl FnOnce(),
) -> Result<ProfileSnapshot, SnapshotError> {
    read_in(
        LedgerDirectory::Profile,
        anchor,
        profile,
        before_recheck,
        after_bytes,
    )
}

pub(in super::super) fn read_in(
    directory: LedgerDirectory,
    anchor: &Path,
    profile: &Path,
    before_recheck: impl FnOnce(),
    after_bytes: impl FnOnce(),
) -> Result<ProfileSnapshot, SnapshotError> {
    let Some(history) = read_held(directory, anchor, profile, before_recheck, after_bytes)? else {
        return Ok(ProfileSnapshot::Uninitialized);
    };
    match history.scan.into_latest()? {
        Some(record) => Ok(ProfileSnapshot::Revision(record)),
        None => Ok(ProfileSnapshot::Empty),
    }
}

fn read_held(
    directory: LedgerDirectory,
    anchor: &Path,
    profile: &Path,
    before_recheck: impl FnOnce(),
    after_bytes: impl FnOnce(),
) -> Result<Option<HeldHistory>, SnapshotError> {
    let bound = directory.bind(anchor, profile)?;
    let roster =
        map_names(directory.scan(&bound, anchor, profile, &bound.original, None, || {})?);
    if !roster.lock {
        before_recheck();
        require_same_roster(directory, &bound, anchor, profile, &roster)?;
        return Ok(None);
    }
    // An exact lexical lock name alone is not enrollment proof. Bind it as
    // a single-link, same-mount, owned 0600 zero-byte regular file first.
    let lock = shared_lock_in(&bound, &roster, SPACE)?;
    require_same_roster(directory, &bound, anchor, profile, &roster)?;
    lock.verify(&bound)?;
    let scan = scan_locked_in(&bound, &roster, SPACE)?;
    before_recheck();
    verify_history(
        directory,
        &bound,
        anchor,
        profile,
        &roster,
        &lock,
        &scan,
        None,
        after_bytes,
    )?;
    scan.complete()?;
    Ok(Some(HeldHistory {
        bound,
        lock,
        roster,
        scan,
    }))
}

pub(in super::super) fn verify_history(
    directory: LedgerDirectory,
    bound: &Store,
    anchor: &Path,
    profile: &Path,
    roster: &Roster,
    lock: &HeldFile,
    scan: &Scan,
    next_slot: Option<Slot>,
    after_bytes: impl FnOnce(),
) -> Result<(), SnapshotError> {
    // One short final directory witness spans attached file/byte checks
    // through the last roster and ancestor rebind. Starting a fresh witness
    // after reading would miss a same-name inode replacement in between.
    let final_at = bound.fingerprint().map_err(|_| ScanError::Changed)?;
    scan.recheck(bound)?;
    lock.verify(bound)?;
    after_bytes();
    require_roster_with_room(
        directory, bound, anchor, profile, roster, &final_at, next_slot,
    )?;
    lock.verify(bound)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::Watch;
    use super::*;
    use crate::tag_catalog::{
        TagId,
        labels_profile::Labels,
        labels_revisions::{
            Token,
            namespace::{lock_leaf, revision_leaf},
        },
    };
    use std::{
        fs::{FileTimes, Permissions},
        os::unix::fs::{PermissionsExt, symlink},
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        anchor: PathBuf,
        profile: PathBuf,
    }

    impl Fixture {
        fn new(exists: bool) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let anchor = temp.path().join("anchor");
            fs::create_dir(&anchor).unwrap();
            fs::set_permissions(&anchor, Permissions::from_mode(0o700)).unwrap();
            let profile = anchor.join("config").join("wanderer-gpui");
            if exists {
                fs::create_dir_all(&profile).unwrap();
                fs::set_permissions(&profile, Permissions::from_mode(0o700)).unwrap();
            }
            Self {
                _temp: temp,
                anchor,
                profile,
            }
        }

        fn create(&self, filename: &str, bytes: &[u8]) {
            let path = self.profile.join(filename);
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        }

        fn lock(&self) -> PathBuf {
            self.profile.join(lock_leaf())
        }

        fn revision(&self, slot: u32) -> PathBuf {
            self.profile.join(revision_leaf(Slot(slot)))
        }

        fn read(&self) -> Result<ProfileSnapshot, SnapshotError> {
            self.read_with(|| {})
        }

        fn read_with(&self, hook: impl FnOnce()) -> Result<ProfileSnapshot, SnapshotError> {
            read_under(&self.anchor, &self.profile, hook, || {})
        }

        fn populate(&self) -> Vec<u8> {
            self.create(&lock_leaf(), b"");
            let first = record(None, 1, Some("First checked label"));
            let second = record(Some(&first), 2, Some("Most recent checked label"));
            self.create(&revision_leaf(Slot(1)), &first.encode().unwrap());
            let bytes = second.encode().unwrap();
            self.create(&revision_leaf(Slot(2)), &bytes);
            bytes
        }
    }

    fn record(previous: Option<&Record>, token: u32, label: Option<&str>) -> Record {
        let labels = label.map_or_else(Labels::default, |label| {
            Labels::from_labels(vec![(
                TagId::parse("00000000000000000000000000000088").unwrap(),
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
    fn strict_unavailable_uninitialized_checked_empty_and_zero_labels_are_distinct() {
        let missing = Fixture::new(false);
        assert_eq!(
            missing.read().err(),
            Some(SnapshotError::Names(ScanError::Unavailable))
        );
        assert!(!missing.profile.parent().unwrap().exists());

        let f = Fixture::new(true);
        fs::set_permissions(&f.profile, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::Names(ScanError::Unavailable))
        );
        fs::set_permissions(&f.profile, Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(f.read(), Ok(ProfileSnapshot::Uninitialized)));
        assert!(!f.lock().exists());
        f.create(&lock_leaf(), b"");
        assert!(matches!(f.read(), Ok(ProfileSnapshot::Empty)));
        let genesis = record(None, 1, None);
        f.create(&revision_leaf(Slot(1)), &genesis.encode().unwrap());
        let Ok(ProfileSnapshot::Revision(checked)) = f.read() else {
            panic!("genesis must be a revision")
        };
        assert_eq!(checked.head().slot(), 1);
        assert!(checked.labels().labels().is_empty());
    }

    #[test]
    fn consumes_the_same_strict_index_and_never_skips_malformed_history() {
        let f = Fixture::new(true);
        let expected = f.populate();
        let Ok(ProfileSnapshot::Revision(last)) = f.read() else {
            panic!("checked latest missing")
        };
        assert_eq!(last.encode().unwrap(), expected);
        fs::write(f.revision(1), b"malformed synthetic earlier record").unwrap();
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Malformed(
                FormatError::Malformed
            ))),
        );
        assert_eq!(fs::read(f.revision(2)).unwrap(), expected);
    }

    #[test]
    fn lexical_lock_or_revision_names_never_authorize_nonregular_or_unsafe_nodes() {
        let f = Fixture::new(true);
        let outside = f.anchor.join("unrelated");
        fs::write(&outside, b"unrelated fixture data").unwrap();
        symlink(&outside, f.lock()).unwrap();
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Refused))
        );
        fs::remove_file(f.lock()).unwrap();
        f.create(&lock_leaf(), b"not a zero lock");
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Refused))
        );
        fs::write(f.lock(), b"").unwrap();
        fs::set_permissions(f.lock(), Permissions::from_mode(0o640)).unwrap();
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Refused))
        );
        fs::set_permissions(f.lock(), Permissions::from_mode(0o600)).unwrap();

        symlink(&outside, f.revision(1)).unwrap();
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Refused))
        );
        fs::remove_file(f.revision(1)).unwrap();
        fs::hard_link(&outside, f.revision(1)).unwrap();
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Refused))
        );
        fs::remove_file(f.revision(1)).unwrap();
        let path = CString::new(f.revision(1).as_os_str().as_bytes()).unwrap();
        // SAFETY: creates a FIFO only at the absent synthetic fixture path.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Refused))
        );
        fs::remove_file(f.revision(1)).unwrap();
        f.create(&revision_leaf(Slot(1)), &vec![0u8; MAX_RECORD_BYTES + 1]);
        assert_eq!(
            f.read().err(),
            Some(SnapshotError::File(ReadError::Malformed(
                FormatError::TooLarge
            ))),
        );
    }

    #[test]
    fn exact_readonly_shared_lock_contends_on_an_independent_description() {
        let f = Fixture::new(true);
        let bytes = f.populate();
        let independent = File::open(f.lock()).unwrap();
        independent.try_lock().unwrap();
        assert_eq!(f.read().err(), Some(SnapshotError::File(ReadError::Busy)));
        independent.unlock().unwrap();
        let result = f.read_with(|| {
            assert!(matches!(
                independent.try_lock(),
                Err(TryLockError::WouldBlock)
            ));
        });
        assert!(
            matches!(result, Ok(ProfileSnapshot::Revision(last)) if last.encode().unwrap() == bytes)
        );
        independent.try_lock().unwrap();
        independent.unlock().unwrap();
    }

    #[test]
    fn unrelated_siblings_between_stable_scans_are_not_ledger_drift() {
        let f = Fixture::new(true);
        let expected = f.populate();
        let settings = f.profile.join("ordinary-settings.json");
        fs::write(&settings, b"old synthetic").unwrap();
        let result = f.read_with(|| {
            fs::rename(&settings, f.profile.join("other-ordinary.json")).unwrap();
            fs::write(&settings, b"new synthetic").unwrap();
        });
        assert!(
            matches!(result, Ok(ProfileSnapshot::Revision(last)) if last.encode().unwrap() == expected)
        );
        assert_eq!(fs::read(&settings).unwrap(), b"new synthetic");
    }

    #[test]
    fn uninitialized_never_survives_new_reserved_names_or_an_ancestor_replacement() {
        let f = Fixture::new(true);
        assert_eq!(
            f.read_with(|| f.create(&lock_leaf(), b"")).err(),
            Some(SnapshotError::Names(ScanError::Changed)),
        );
        assert!(matches!(f.read(), Ok(ProfileSnapshot::Empty)));

        let f = Fixture::new(true);
        let old = f.anchor.with_extension("retired");
        let config = f.profile.parent().unwrap();
        assert_eq!(
            f.read_with(|| {
                fs::rename(&f.anchor, &old).unwrap();
                fs::create_dir(&f.anchor).unwrap();
                fs::rename(old.join(config.file_name().unwrap()), config).unwrap();
            })
            .err(),
            Some(SnapshotError::Names(ScanError::Changed)),
        );
    }

    #[test]
    fn byte_identical_lock_or_latest_inode_replacement_is_not_a_snapshot() {
        let f = Fixture::new(true);
        let bytes = f.populate();
        assert_eq!(
            f.read_with(|| {
                fs::rename(f.lock(), f.anchor.join("held-old-lock")).unwrap();
                f.create(&lock_leaf(), b"");
            })
            .err(),
            Some(SnapshotError::File(ReadError::Changed)),
        );
        let previous = fs::metadata(f.revision(2)).unwrap().modified().unwrap();
        assert_eq!(
            f.read_with(|| {
                fs::rename(f.revision(2), f.anchor.join("held-old-latest")).unwrap();
                f.create(&revision_leaf(Slot(2)), &bytes);
                File::open(f.revision(2))
                    .unwrap()
                    .set_times(FileTimes::new().set_modified(previous))
                    .unwrap();
            })
            .err(),
            Some(SnapshotError::File(ReadError::Changed)),
        );
    }

    #[test]
    fn full_frozen_history_is_rechecked_while_latest_record_stays_unchanged() {
        let f = Fixture::new(true);
        let expected = f.populate();
        let old_bytes = fs::read(f.revision(1)).unwrap();
        let old_time = fs::metadata(f.revision(1)).unwrap().modified().unwrap();
        assert_eq!(
            f.read_with(|| {
                fs::rename(f.revision(1), f.anchor.join("held-old-genesis")).unwrap();
                f.create(&revision_leaf(Slot(1)), &old_bytes);
                File::open(f.revision(1))
                    .unwrap()
                    .set_times(FileTimes::new().set_modified(old_time))
                    .unwrap();
            })
            .err(),
            Some(SnapshotError::File(ReadError::Changed)),
        );
        assert_eq!(fs::read(f.revision(2)).unwrap(), expected);
    }

    #[test]
    fn final_directory_witness_covers_same_name_inode_replacement_after_byte_recheck() {
        let f = Fixture::new(true);
        let bytes = f.populate();
        let previous = fs::metadata(f.revision(2)).unwrap().modified().unwrap();
        assert_eq!(
            read_under(
                &f.anchor,
                &f.profile,
                || {},
                || {
                    fs::rename(f.revision(2), f.anchor.join("held-final-latest")).unwrap();
                    f.create(&revision_leaf(Slot(2)), &bytes);
                    File::open(f.revision(2))
                        .unwrap()
                        .set_times(FileTimes::new().set_modified(previous))
                        .unwrap();
                }
            )
            .err(),
            Some(SnapshotError::Names(ScanError::Changed)),
        );
        assert!(
            matches!(f.read(), Ok(ProfileSnapshot::Revision(last)) if last.encode().unwrap() == bytes)
        );
    }

    #[test]
    fn inotify_observes_only_reserved_record_data_and_keeps_nested_and_settings_opaque() {
        let f = Fixture::new(true);
        let expected = f.populate();
        let old = f.profile.join(STORE);
        fs::create_dir(&old).unwrap();
        fs::write(old.join("00000001.json"), b"synthetic old record").unwrap();
        let settings = f.profile.join("appearance.json");
        fs::write(&settings, b"synthetic ordinary setting").unwrap();
        let mut watch = Watch::new();
        let profile = watch.add(&f.profile);
        let old_tree = watch.add(&old);

        assert!(
            matches!(f.read(), Ok(ProfileSnapshot::Revision(last)) if last.encode().unwrap() == expected)
        );
        let activity = watch.drain();
        let lock = lock_leaf();
        let names = [revision_leaf(Slot(1)), revision_leaf(Slot(2))];
        assert!(
            activity.iter().all(|event| {
                event.watch == profile
                    && (event.name.is_empty()
                        || event.name == lock.as_bytes() && event.mask & libc::IN_ACCESS == 0
                        || names
                            .iter()
                            .any(|filename| event.name == filename.as_bytes()))
            }),
            "{activity:?}"
        );
        assert!(
            activity
                .iter()
                .any(|e| e.name == lock.as_bytes() && e.mask & libc::IN_OPEN != 0)
        );
        for name in names {
            assert!(
                activity
                    .iter()
                    .any(|e| e.name == name.as_bytes() && e.mask & libc::IN_ACCESS != 0)
            );
        }
        assert_eq!(fs::read(settings).unwrap(), b"synthetic ordinary setting");
        assert_eq!(
            fs::read(old.join("00000001.json")).unwrap(),
            b"synthetic old record"
        );
        let control = watch.drain();
        assert!(control.iter().any(|e| e.watch == profile
            && e.name == b"appearance.json"
            && e.mask & libc::IN_ACCESS != 0));
        assert!(control.iter().any(|e| e.watch == old_tree
            && e.name == b"00000001.json"
            && e.mask & libc::IN_ACCESS != 0));
    }
}
