use super::*;
use crate::tag_catalog::{
    TagId,
    labels_revisions::namespace::{lock_leaf, revision_leaf},
};
use std::{
    fs::{FileTimes, Permissions},
    os::unix::fs::PermissionsExt,
};

struct Fixture {
    _temp: tempfile::TempDir,
    anchor: PathBuf,
    profile: PathBuf,
}

impl Fixture {
    fn new(enrolled: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let anchor = temp.path().join("anchor");
        fs::create_dir(&anchor).unwrap();
        fs::set_permissions(&anchor, Permissions::from_mode(0o700)).unwrap();
        let profile = anchor.join("config").join("wanderer-gpui");
        fs::create_dir_all(&profile).unwrap();
        fs::set_permissions(&profile, Permissions::from_mode(0o700)).unwrap();
        let f = Self {
            _temp: temp,
            anchor,
            profile,
        };
        if enrolled {
            f.put(&lock_leaf(), b"");
        }
        f
    }

    fn put(&self, leaf: &str, data: &[u8]) {
        let path = self.profile.join(leaf);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .unwrap();
        file.set_permissions(Permissions::from_mode(0o600)).unwrap();
        file.write_all(data).unwrap();
    }

    fn expect(&self) -> Result<Expected, AppendError> {
        expect_namespaced_under(&self.anchor, &self.profile)
    }

    fn begin(&self, n: u32) -> PendingAppend {
        self.expect()
            .unwrap()
            .prepare_with(labels(n), token(n))
            .unwrap()
    }

    fn lock(&self) -> PathBuf {
        self.profile.join(lock_leaf())
    }

    fn slot(&self, n: u32) -> PathBuf {
        self.profile.join(revision_leaf(Slot(n)))
    }

    fn read(&self) -> Option<Record> {
        snapshot::witness_for_append(&self.anchor, &self.profile)
            .unwrap()
            .and_then(|snapshot| snapshot.scan.into_latest().unwrap())
    }
}

fn labels(n: u32) -> Labels {
    Labels::from_labels(vec![(
        TagId::parse("00000000000000000000000000000088").unwrap(),
        format!("Reviewed Label {n}"),
    )])
    .unwrap()
}

fn token(n: u32) -> Token {
    Token::parse(&format!("{n:032x}")).unwrap()
}

fn publish(pending: PendingAppend) -> Result<Publication, AppendError> {
    pending.publish_with(|| {}, || {}, || {})
}

#[test]
fn explicit_namespaced_expectation_never_falls_back_to_nested_or_creates_a_lock() {
    let f = Fixture::new(false);
    let nested = f.profile.join(STORE);
    fs::create_dir(&nested).unwrap();
    fs::set_permissions(&nested, Permissions::from_mode(0o700)).unwrap();
    let old_lock = nested.join(LOCK);
    fs::write(&old_lock, b"").unwrap();
    fs::set_permissions(&old_lock, Permissions::from_mode(0o600)).unwrap();
    // This is a valid distinct legacy ledger; it neither grants new write
    // authority nor is modified as a fallback for namespaced enrollment.
    assert!(expect_under(&f.anchor, &f.profile).is_ok());
    assert_eq!(f.expect().err(), Some(AppendError::MissingStore));
    assert!(!f.lock().exists());
    assert_eq!(fs::read_dir(nested).unwrap().count(), 1);

    f.put(&lock_leaf(), b"");
    fs::set_permissions(&f.profile, Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        f.expect().err(),
        Some(AppendError::Namespaced(SnapshotError::Names(
            namespaced_scan::ScanError::Unavailable
        ))),
    );
    assert!(f.lock().is_file());
    assert!(!f.slot(1).exists());
}

#[test]
fn namespaced_held_head_and_single_link_readback_leave_ordinary_siblings_whole() {
    let f = Fixture::new(true);
    let settings = f.profile.join("appearance.json");
    fs::write(&settings, b"synthetic settings before").unwrap();
    let old = f.profile.join(STORE);
    fs::create_dir(&old).unwrap();
    fs::write(old.join("sentinel"), b"synthetic previous namespace").unwrap();

    let receipt = f.expect().unwrap();
    assert!(receipt.reviewed_head().is_none());
    let pending = receipt.prepare_with(labels(1), token(1)).unwrap();
    let exact = pending.bytes.clone();
    let independent = File::open(f.lock()).unwrap();
    independent.try_lock().unwrap();
    independent.unlock().unwrap(); // no shared lock while a receipt is held
    fs::write(f.profile.join("unrelated-after-review"), b"inert").unwrap();
    let result = pending.publish_with(
        || {
            assert!(!f.slot(1).exists());
            assert!(matches!(
                independent.try_lock_shared(),
                Err(TryLockError::WouldBlock)
            ));
            fs::write(f.profile.join("unrelated-after-stage"), b"inert").unwrap();
        },
        || assert!(!f.slot(1).exists()),
        || {
            assert!(matches!(
                independent.try_lock_shared(),
                Err(TryLockError::WouldBlock)
            ));
            fs::write(f.profile.join("unrelated-after-link"), b"inert").unwrap();
        },
    );
    assert!(matches!(result, Ok(Publication::Appended(head)) if head.slot() == 1));
    let info = fs::metadata(f.slot(1)).unwrap();
    assert_eq!(info.mode() & 0o7777, 0o600);
    assert_eq!(info.nlink(), 1);
    assert_eq!(fs::read(f.slot(1)).unwrap(), exact);
    assert!(!f.profile.join("00000001.json").exists());
    assert_eq!(f.read().unwrap().encode().unwrap(), exact);

    let next = f.expect().unwrap();
    assert_eq!(next.reviewed_head().unwrap().encode().unwrap(), exact);
    let next = next.prepare_with(labels(2), token(2)).unwrap();
    let second = next.bytes.clone();
    assert!(matches!(publish(next), Ok(Publication::Appended(head)) if head.slot() == 2));
    assert_eq!(fs::read(f.slot(1)).unwrap(), exact);
    assert_eq!(fs::metadata(f.slot(1)).unwrap().ino(), info.ino());
    assert_eq!(f.read().unwrap().encode().unwrap(), second);
    assert_eq!(fs::read(&settings).unwrap(), b"synthetic settings before");
    assert_eq!(
        fs::read(old.join("sentinel")).unwrap(),
        b"synthetic previous namespace"
    );
    assert_eq!(fs::read(f.lock()).unwrap(), b"");
}

#[test]
fn existing_shared_reader_and_competing_expected_state_distinguish_busy_from_stale() {
    let f = Fixture::new(true);
    let waiting = f.begin(1);
    let independent = File::open(f.lock()).unwrap();
    independent.try_lock_shared().unwrap();
    assert_eq!(
        waiting
            .publish_with(|| panic!("staged while reader held lock"), || {}, || {})
            .err(),
        Some(AppendError::Read(ReadError::Busy)),
    );
    independent.unlock().unwrap();
    let first = f.begin(2);
    let stale = f.begin(3);
    let bytes = first.bytes.clone();
    assert!(matches!(publish(first), Ok(Publication::Appended(_))));
    assert_eq!(
        stale
            .publish_with(|| panic!("staged a stale roster"), || {}, || {})
            .err(),
        Some(AppendError::Namespaced(SnapshotError::Names(
            namespaced_scan::ScanError::Changed
        ))),
    );
    assert_eq!(fs::read(f.slot(1)).unwrap(), bytes);
    assert!(!f.slot(2).exists());
}

#[test]
fn actual_namespaced_lock_replacement_after_stage_refuses_before_link() {
    let f = Fixture::new(true);
    let pending = f.begin(1);
    let old = f.anchor.join("retained-real-lock");
    assert_eq!(
        pending
            .publish_with(
                || {
                    fs::rename(f.lock(), &old).unwrap();
                    f.put(&lock_leaf(), b"");
                },
                || panic!("must not link under a replaced lock"),
                || panic!("unexpected publication"),
            )
            .err(),
        Some(AppendError::Read(ReadError::Changed)),
    );
    assert!(!f.slot(1).exists());
    assert!(old.is_file());
    assert_ne!(
        fs::metadata(&old).unwrap().ino(),
        fs::metadata(f.lock()).unwrap().ino()
    );
}

#[test]
fn same_byte_head_replacement_is_stale_before_any_stage() {
    let f = Fixture::new(true);
    let genesis = f.begin(1);
    let prior = genesis.bytes.clone();
    assert!(matches!(publish(genesis), Ok(Publication::Appended(_))));
    let pending = f.begin(2);
    let prior_time = fs::metadata(f.slot(1)).unwrap().modified().unwrap();
    fs::rename(f.slot(1), f.anchor.join("retired-head")).unwrap();
    f.put(&revision_leaf(Slot(1)), &prior);
    File::open(f.slot(1))
        .unwrap()
        .set_times(FileTimes::new().set_modified(prior_time))
        .unwrap();
    assert_eq!(
        pending
            .publish_with(|| panic!("staged replaced head"), || {}, || {})
            .err(),
        Some(AppendError::Read(ReadError::Changed)),
    );
    assert!(!f.slot(2).exists());
}

#[test]
fn final_namespaced_kernel_eexist_leaves_competing_leaf_identity_and_bytes() {
    let f = Fixture::new(true);
    let expected = f.begin(1);
    let ino = std::cell::Cell::new(0);
    let attempted = expected.publish_with(
        || {},
        || {
            f.put(&revision_leaf(Slot(1)), b"synthetic last-moment origin");
            ino.set(fs::metadata(f.slot(1)).unwrap().ino());
        },
        || panic!("kernel replaced an occupied namespaced leaf"),
    );
    assert_eq!(attempted.err(), Some(AppendError::Occupied));
    assert_eq!(fs::metadata(f.slot(1)).unwrap().ino(), ino.get());
    assert_eq!(
        fs::read(f.slot(1)).unwrap(),
        b"synthetic last-moment origin"
    );
}

#[test]
fn linked_namespaced_child_or_profile_replacement_reports_uncertainty_without_cleanup() {
    let f = Fixture::new(true);
    let pending = f.begin(1);
    let bytes = pending.bytes.clone();
    let real = f.anchor.join("actually-linked");
    let expected = pending.publish_with(
        || {},
        || {},
        || {
            assert_eq!(fs::read(f.slot(1)).unwrap(), bytes);
            fs::rename(f.slot(1), &real).unwrap();
            f.put(&revision_leaf(Slot(1)), &bytes);
        },
    );
    assert!(
        matches!(expected, Ok(Publication::PublishedNeedsVerification(head)) if head.slot() == 1)
    );
    assert_eq!(fs::read(&real).unwrap(), bytes);
    assert_eq!(fs::read(f.slot(1)).unwrap(), bytes);
    assert_ne!(
        fs::metadata(&real).unwrap().ino(),
        fs::metadata(f.slot(1)).unwrap().ino()
    );

    let f = Fixture::new(true);
    let pending = f.begin(1);
    let real_profile = f.anchor.join("actually-linked-profile");
    let result = pending.publish_with(
        || {},
        || {},
        || {
            fs::rename(&f.profile, &real_profile).unwrap();
            fs::create_dir(&f.profile).unwrap();
            fs::set_permissions(&f.profile, Permissions::from_mode(0o700)).unwrap();
        },
    );
    assert!(matches!(
        result,
        Ok(Publication::PublishedNeedsVerification(_))
    ));
    assert!(real_profile.join(revision_leaf(Slot(1))).is_file());
    assert!(!f.slot(1).exists());
}

#[test]
fn reserves_one_name_within_the_existing_profile_scan_ceiling_without_changing_it() {
    use namespaced_scan::{MAX_ENTRIES, ScanError};
    let f = Fixture::new(true);
    for i in 0..MAX_ENTRIES - 1 {
        File::create(f.profile.join(format!("ordinary-{i:04}"))).unwrap();
    }
    let at_cap = f.begin(1);
    let error = Some(AppendError::Namespaced(SnapshotError::Names(
        ScanError::ScanCapacity,
    )));
    assert_eq!(
        at_cap
            .publish_with(|| panic!("staged an unreadable next slot"), || {}, || {})
            .err(),
        error,
    );
    assert!(!f.slot(1).exists());
    fs::remove_file(f.profile.join("ordinary-0000")).unwrap();
    let late_full = f.begin(1);
    assert_eq!(
        late_full
            .publish_with(
                || f.put("ordinary-arrives-during-staging", b"opaque"),
                || panic!("the late entry count should be refused before the link"),
                || panic!("the extra entry must not be published"),
            )
            .err(),
        error,
    );
    assert!(!f.slot(1).exists());
    assert_eq!(
        fs::read(f.profile.join("ordinary-arrives-during-staging")).unwrap(),
        b"opaque"
    );
    fs::remove_file(f.profile.join("ordinary-arrives-during-staging")).unwrap();
    assert!(matches!(publish(f.begin(1)), Ok(Publication::Appended(head)) if head.slot() == 1));
    assert_eq!(fs::read_dir(&f.profile).unwrap().count(), MAX_ENTRIES);
    assert_eq!(f.read().unwrap().head().slot(), 1);
}
