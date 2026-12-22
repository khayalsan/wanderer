//! Dormant initial enrollment of the fixed namespaced lock in an existing,
//! checked 0700 native profile. Does not create a profile or directory, read
//! file payloads, enroll any previous format, or repair an existing name.
use super::*;
use crate::tag_catalog::labels_revisions::namespace::lock_leaf;
use std::{
    os::fd::FromRawFd,
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EnrollmentError {
    Scan(ScanError),
    Occupied,
    Expired,
    StageUnavailable,
    LinkRefused,
}

impl From<ScanError> for EnrollmentError {
    fn from(value: ScanError) -> Self {
        Self::Scan(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Enrollment {
    Initialized,
    /// The kernel returned successful linking. Current binding/durability
    /// could not be independently verified. Never remove or silently retry.
    MayHaveInitialized,
}

/// A single-use review of no reserved names under one exact held profile.
/// Only the profile descriptor and its path/ancestor identity are retained,
/// not a directory lock or a reused whole-profile names/mtime snapshot.
pub(crate) struct PreparedEnrollment {
    directory: LedgerDirectory,
    bound: Store,
    private_parent: Option<Store>,
    anchor: PathBuf,
    profile: PathBuf,
    prepared: Instant,
}

pub(crate) fn prepare_current() -> Result<PreparedEnrollment, EnrollmentError> {
    let profile = configured_profile().map_err(|_| ScanError::Unavailable)?;
    prepare_under(Path::new(paths::ROOT), &profile)
}

pub(crate) fn prepare_private_child_current() -> Result<PreparedEnrollment, EnrollmentError> {
    let profile = configured_profile().map_err(|_| ScanError::Unavailable)?;
    prepare_in(
        LedgerDirectory::PrivateChild,
        Path::new(paths::ROOT),
        &profile,
    )
}

fn prepare_under(anchor: &Path, profile: &Path) -> Result<PreparedEnrollment, EnrollmentError> {
    prepare_in(LedgerDirectory::Profile, anchor, profile)
}

fn prepare_in(
    directory: LedgerDirectory,
    anchor: &Path,
    profile: &Path,
) -> Result<PreparedEnrollment, EnrollmentError> {
    let bound = directory.bind(anchor, profile)?;
    let private_parent = if matches!(directory, LedgerDirectory::PrivateChild) {
        let parent = super::super::private_child::parent_under(anchor, profile)
            .map_err(|_| ScanError::Changed)?
            .ok_or(ScanError::Changed)?;
        if bound.chain.last() != Some(&parent.original.identity) {
            return Err(ScanError::Changed.into());
        }
        Some(parent)
    } else {
        None
    };
    let observed = directory.scan(
        &bound,
        anchor,
        profile,
        &bound.original,
        Some(ProspectiveLeaf::EnrollmentLock),
        || {},
    )?;
    require_absent(observed)?;
    Ok(PreparedEnrollment {
        directory,
        bound,
        private_parent,
        anchor: anchor.to_owned(),
        profile: profile.to_owned(),
        prepared: Instant::now(),
    })
}

fn require_absent(observed: ObservedNames) -> Result<(), EnrollmentError> {
    if observed.roster == NamedRoster::NoReservedNames {
        Ok(())
    } else {
        Err(EnrollmentError::Occupied)
    }
}

impl PreparedEnrollment {
    fn unexpired(&self) -> Result<(), EnrollmentError> {
        if self.prepared.elapsed() >= TTL {
            Err(EnrollmentError::Expired)
        } else {
            Ok(())
        }
    }

    fn observe_current_stamp(&self) -> Result<Stamp, ScanError> {
        self.bound
            .fingerprint()
            .ok()
            .filter(|stamp| stamp.identity == self.bound.original.identity)
            .ok_or(ScanError::Changed)
    }

    fn require_empty_now(&self) -> Result<(), EnrollmentError> {
        let at = self.observe_current_stamp()?;
        require_absent(self.directory.scan(
            &self.bound,
            &self.anchor,
            &self.profile,
            &at,
            Some(ProspectiveLeaf::EnrollmentLock),
            || {},
        )?)
    }

    pub(crate) fn publish(self) -> Result<Enrollment, EnrollmentError> {
        if self.anchor != Path::new(paths::ROOT)
            || !configured_profile().is_ok_and(|path| path.as_os_str() == self.profile.as_os_str())
        {
            return Err(ScanError::Changed.into());
        }
        self.publish_with(|| {}, || {}, || {})
    }

    fn publish_with(
        self,
        after_stage: impl FnOnce(),
        before_link: impl FnOnce(),
        after_link: impl FnOnce(),
    ) -> Result<Enrollment, EnrollmentError> {
        self.unexpired()?;
        self.require_empty_now()?;
        let stage = HeldLock::stage(&self.bound)?;
        after_stage();
        self.unexpired()?;
        self.require_empty_now()?;
        stage.check_unlinked(&self.bound)?;
        self.unexpired()?;
        before_link();
        stage.link_once(&self.bound)?;
        after_link();
        // The hold spans all post-link checks, even an uncertain result.
        Ok(if self.verify_link(&stage).is_ok() {
            Enrollment::Initialized
        } else {
            Enrollment::MayHaveInitialized
        })
    }

    fn verify_link(&self, stage: &HeldLock) -> Result<(), EnrollmentError> {
        let at = self.observe_current_stamp()?;
        let original_link = attached_stamp(&self.bound, stage)?;
        // O_PATH is not syncable. Reopen "." of the exact held profile for
        // the directory sync, without converting to a writable descriptor.
        let readable = open_beneath(
            &self.bound.held,
            Path::new("."),
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
        )
        .map_err(|_| ScanError::Changed)?;
        let metadata = checked_directory(&readable, &self.bound.path, self.bound.uid, true, true)
            .map_err(|_| ScanError::Changed)?;
        if Stamp::of(&readable, &metadata).ok().as_ref() != Some(&at) {
            return Err(ScanError::Changed.into());
        }
        readable.sync_all().map_err(|_| ScanError::Changed)?;
        self.sync_private_parent()?;
        let observed =
            self.directory
                .scan(&self.bound, &self.anchor, &self.profile, &at, None, || {})?;
        if observed.roster != NamedRoster::LockNamed(Vec::new())
            || attached_stamp(&self.bound, stage)? != original_link
            || self.observe_current_stamp()? != at
        {
            return Err(ScanError::Changed.into());
        }
        Ok(())
    }

    fn sync_private_parent(&self) -> Result<(), ScanError> {
        use super::super::private_child::{parent_under, same_parent};
        let Some(parent) = &self.private_parent else {
            return Ok(());
        };
        let check_parent = || -> Result<(), ScanError> {
            let current = parent_under(&self.anchor, &self.profile)
                .map_err(|_| ScanError::Changed)?
                .ok_or(ScanError::Changed)?;
            if same_parent(parent, &current)
                && self.bound.chain.last() == Some(&parent.original.identity)
            {
                Ok(())
            } else {
                Err(ScanError::Changed)
            }
        };
        check_parent()?;
        let readable = open_beneath(
            &parent.held,
            Path::new("."),
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
        )
        .map_err(|_| ScanError::Changed)?;
        let info = checked_directory(&readable, &parent.path, parent.uid, true, false)
            .map_err(|_| ScanError::Changed)?;
        if Identity::of(&readable, &info).ok().as_ref() != Some(&parent.original.identity) {
            return Err(ScanError::Changed);
        }
        // An eligible empty child may have survived interrupted setup without
        // a parent sync. Make its directory entry durable before success.
        readable.sync_all().map_err(|_| ScanError::Changed)?;
        check_parent()
    }
}

/// Exclusively locked anonymous inode retained until exact final proof ends.
struct HeldLock {
    file: File,
    staged: Stamp,
}

impl HeldLock {
    fn stage(bound: &Store) -> Result<Self, EnrollmentError> {
        // SAFETY: the checked held directory FD and relative dot are live;
        // this open creates only its anonymous regular inode on this mount.
        let fd = unsafe {
            libc::openat(
                bound.held.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(EnrollmentError::StageUnavailable);
        }
        // SAFETY: successful openat provided this new owning descriptor.
        let file = unsafe { File::from_raw_fd(fd) };
        let staged = lock_stamp(bound, &file, 0).ok_or(EnrollmentError::StageUnavailable)?;
        file.try_lock()
            .map_err(|_| EnrollmentError::StageUnavailable)?;
        file.sync_all()
            .map_err(|_| EnrollmentError::StageUnavailable)?;
        let this = Self { file, staged };
        this.check_unlinked(bound)?;
        Ok(this)
    }

    fn check_unlinked(&self, bound: &Store) -> Result<(), EnrollmentError> {
        if lock_stamp(bound, &self.file, 0).as_ref() == Some(&self.staged) {
            Ok(())
        } else {
            Err(EnrollmentError::StageUnavailable)
        }
    }

    fn link_once(&self, bound: &Store) -> Result<(), EnrollmentError> {
        let source = CString::new(procfd(&self.file).as_os_str().as_bytes())
            .map_err(|_| EnrollmentError::LinkRefused)?;
        let target = CString::new(lock_leaf()).map_err(|_| EnrollmentError::LinkRefused)?;
        // SAFETY: source identifies only our preflocked anonymous inode;
        // target is the single fixed leaf under the held same-mount profile.
        // linkat does not replace an occupied name, including lookup aliases.
        let status = unsafe {
            libc::linkat(
                libc::AT_FDCWD,
                source.as_ptr(),
                bound.held.as_raw_fd(),
                target.as_ptr(),
                libc::AT_SYMLINK_FOLLOW,
            )
        };
        if status == 0 {
            Ok(())
        } else if io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST) {
            Err(EnrollmentError::Occupied)
        } else {
            Err(EnrollmentError::LinkRefused)
        }
    }
}

fn lock_stamp(bound: &Store, held: &File, links: u64) -> Option<Stamp> {
    let info = held.metadata().ok()?;
    if !info.is_file()
        || info.uid() != bound.uid
        || info.mode() & 0o7777 != 0o600
        || info.nlink() != links
        || info.len() != 0
    {
        return None;
    }
    let stamp = Stamp::of(held, &info).ok()?;
    stamp
        .identity
        .same_mount(&bound.original.identity)
        .then_some(stamp)
}

fn attached_stamp(bound: &Store, stage: &HeldLock) -> Result<Stamp, ScanError> {
    let name = lock_leaf();
    let actual = open_beneath(&bound.held, Path::new(&name), libc::O_PATH, 0)
        .map_err(|_| ScanError::Changed)?;
    if !exact_path(&actual, &bound.path.join(name)) {
        return Err(ScanError::Changed);
    }
    let original = lock_stamp(bound, &stage.file, 1).ok_or(ScanError::Changed)?;
    let visible = lock_stamp(bound, &actual, 1).ok_or(ScanError::Changed)?;
    if original.identity != stage.staged.identity || original != visible {
        return Err(ScanError::Changed);
    }
    Ok(original)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::labels_revisions::namespace::revision_leaf;
    use std::{
        fs::Permissions,
        os::unix::fs::{PermissionsExt, symlink},
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        anchor: PathBuf,
        profile: PathBuf,
    }

    impl Fixture {
        fn new(profile_exists: bool) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let anchor = temp.path().join("anchor");
            fs::create_dir(&anchor).unwrap();
            fs::set_permissions(&anchor, Permissions::from_mode(0o700)).unwrap();
            let profile = anchor.join("config").join("wanderer-gpui");
            let fixture = Self {
                _temp: temp,
                anchor,
                profile,
            };
            if profile_exists {
                fs::create_dir_all(&fixture.profile).unwrap();
                fs::set_permissions(&fixture.profile, Permissions::from_mode(0o700)).unwrap();
            }
            fixture
        }

        fn prepare(&self) -> Result<PreparedEnrollment, EnrollmentError> {
            prepare_under(&self.anchor, &self.profile)
        }

        fn scan(&self) -> ObservedNames {
            scan_under(&self.anchor, &self.profile, || {}).unwrap()
        }

        fn lock(&self) -> PathBuf {
            self.profile.join(lock_leaf())
        }

        fn set_new_lock_fixture(&self, bytes: &[u8]) {
            fs::write(self.lock(), bytes).unwrap();
            fs::set_permissions(self.lock(), Permissions::from_mode(0o600)).unwrap();
        }
    }

    #[test]
    fn unavailable_profile_is_neither_created_chmodded_nor_followed() {
        let absent = Fixture::new(false);
        assert_eq!(
            absent.prepare().err(),
            Some(EnrollmentError::Scan(ScanError::Unavailable))
        );
        assert!(!absent.profile.parent().unwrap().exists());

        let old_mode = Fixture::new(true);
        fs::set_permissions(&old_mode.profile, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            old_mode.prepare().err(),
            Some(EnrollmentError::Scan(ScanError::Unavailable))
        );
        assert_eq!(
            fs::metadata(&old_mode.profile).unwrap().mode() & 0o7777,
            0o755
        );
        assert!(!old_mode.lock().exists());

        fs::create_dir(absent.profile.parent().unwrap()).unwrap();
        symlink(&old_mode.profile, &absent.profile).unwrap();
        assert_eq!(
            absent.prepare().err(),
            Some(EnrollmentError::Scan(ScanError::Unavailable))
        );
        assert!(!old_mode.lock().exists());
    }

    #[test]
    fn checked_lock_publishes_preflocked_and_readable_only_after_release() {
        let f = Fixture::new(true);
        let opaque = f.profile.join("appearance.json");
        fs::write(&opaque, b"synthetic opaque ordinary preference").unwrap();
        let baseline = fs::metadata(&opaque).unwrap();
        let old = f.profile.join(STORE);
        fs::create_dir(&old).unwrap();
        let old_file = old.join("sentinel");
        fs::write(&old_file, b"synthetic old prototype").unwrap();
        let prepared = f.prepare().unwrap();
        assert_eq!(
            f.scan(),
            ObservedNames {
                roster: NamedRoster::NoReservedNames,
                entries: 2
            },
        );
        let opened = std::cell::RefCell::new(None::<File>);
        let result = prepared.publish_with(
            || {
                assert_eq!(
                    f.scan(),
                    ObservedNames {
                        roster: NamedRoster::NoReservedNames,
                        entries: 2
                    },
                );
                assert!(!f.lock().exists());
            },
            || assert!(!f.lock().exists()),
            || {
                let independent = File::open(f.lock()).unwrap();
                let info = independent.metadata().unwrap();
                assert_eq!(info.len(), 0);
                assert_eq!(info.nlink(), 1);
                assert_eq!(info.mode() & 0o7777, 0o600);
                // SAFETY: effective UID needs no arguments or namespace changes.
                assert_eq!(info.uid(), unsafe { libc::geteuid() });
                assert!(matches!(
                    independent.try_lock_shared(),
                    Err(TryLockError::WouldBlock)
                ));
                assert!(matches!(
                    independent.try_lock(),
                    Err(TryLockError::WouldBlock)
                ));
                opened.replace(Some(independent));
            },
        );
        assert_eq!(result, Ok(Enrollment::Initialized));
        let after = opened.into_inner().unwrap();
        after.try_lock_shared().unwrap();
        after.unlock().unwrap();
        assert_eq!(
            f.scan(),
            ObservedNames {
                roster: NamedRoster::LockNamed(Vec::new()),
                entries: 3
            },
        );
        let current = fs::metadata(&opaque).unwrap();
        assert_eq!(
            (
                current.ino(),
                current.mtime(),
                current.mtime_nsec(),
                current.ctime(),
                current.ctime_nsec()
            ),
            (
                baseline.ino(),
                baseline.mtime(),
                baseline.mtime_nsec(),
                baseline.ctime(),
                baseline.ctime_nsec()
            )
        );
        assert_eq!(
            fs::read(&opaque).unwrap(),
            b"synthetic opaque ordinary preference"
        );
        assert_eq!(fs::read(old_file).unwrap(), b"synthetic old prototype");
        assert_eq!(f.prepare().err(), Some(EnrollmentError::Occupied));
    }

    fn fill_ordinary(f: &Fixture, count: usize) {
        for index in 0..count {
            fs::write(f.profile.join(format!("opaque-{index:05}")), b"unchanged").unwrap();
        }
    }

    #[test]
    fn full_uninitialized_profile_refuses_but_one_name_room_admits_the_exact_lock() {
        let f = Fixture::new(true);
        let sentinel = f.profile.join("opaque-00000");
        fill_ordinary(&f, MAX_ENTRIES);
        let before = fs::metadata(&sentinel).unwrap().ino();
        assert_eq!(f.scan().entries, MAX_ENTRIES);
        assert_eq!(
            f.prepare().err(),
            Some(EnrollmentError::Scan(ScanError::ScanCapacity))
        );
        assert_eq!(f.scan().roster, NamedRoster::NoReservedNames);
        assert!(!f.lock().exists());

        fs::remove_file(f.profile.join(format!("opaque-{:05}", MAX_ENTRIES - 1))).unwrap();
        assert_eq!(
            f.prepare().unwrap().publish_with(|| {}, || {}, || {}),
            Ok(Enrollment::Initialized)
        );
        assert_eq!(
            f.scan(),
            ObservedNames {
                roster: NamedRoster::LockNamed(Vec::new()),
                entries: MAX_ENTRIES,
            }
        );
        assert_eq!(f.prepare().err(), Some(EnrollmentError::Occupied));
        assert_eq!(fs::metadata(&f.lock()).unwrap().len(), 0);
        assert_eq!(fs::metadata(&sentinel).unwrap().ino(), before);
        assert_eq!(fs::read(&sentinel).unwrap(), b"unchanged");
    }

    #[test]
    fn exhausting_room_after_review_or_after_staging_refuses_before_link() {
        for after_stage in [false, true] {
            let f = Fixture::new(true);
            fill_ordinary(&f, MAX_ENTRIES - 1);
            let expected = f.prepare().unwrap();
            let late = f.profile.join("late-ordinary");
            if !after_stage {
                fs::write(&late, b"opaque").unwrap();
            }
            assert_eq!(
                expected.publish_with(
                    || {
                        assert!(after_stage, "no stage when first preflight finds no room");
                        fs::write(&late, b"opaque").unwrap();
                    },
                    || panic!("full pre-link profile reached final link"),
                    || panic!("a lock was installed despite exhaustion"),
                ),
                Err(EnrollmentError::Scan(ScanError::ScanCapacity)),
            );
            assert_eq!(f.scan().entries, MAX_ENTRIES);
            assert_eq!(f.scan().roster, NamedRoster::NoReservedNames);
            assert_eq!(fs::read(&late).unwrap(), b"opaque");
            assert!(!f.lock().exists());
        }
    }

    #[test]
    fn exhaustion_after_last_stable_prelink_scan_is_uncertain_without_cleanup() {
        let f = Fixture::new(true);
        fill_ordinary(&f, MAX_ENTRIES - 1);
        let expected = f.prepare().unwrap();
        let late = f.profile.join("competing-ordinary");
        assert_eq!(
            expected.publish_with(
                || {},
                || fs::write(&late, b"independent late sibling").unwrap(),
                || {
                    let independent = File::open(f.lock()).unwrap();
                    assert!(matches!(
                        independent.try_lock_shared(),
                        Err(TryLockError::WouldBlock)
                    ));
                },
            ),
            Ok(Enrollment::MayHaveInitialized)
        );
        assert_eq!(
            scan_under(&f.anchor, &f.profile, || {}),
            Err(ScanError::ScanCapacity)
        );
        assert_eq!(fs::metadata(&f.lock()).unwrap().len(), 0);
        assert_eq!(fs::read(&late).unwrap(), b"independent late sibling");
    }

    #[test]
    fn ordinary_sibling_changes_between_stable_scans_do_not_authorize_or_block_any_leaf() {
        let f = Fixture::new(true);
        let expected = f.prepare().unwrap();
        fs::write(f.profile.join("after-review"), b"unrelated").unwrap();
        assert_eq!(
            expected.publish_with(
                || fs::write(f.profile.join("after-stage"), b"unrelated").unwrap(),
                || {},
                || fs::write(f.profile.join("after-link"), b"unrelated").unwrap(),
            ),
            Ok(Enrollment::Initialized),
        );
        assert_eq!(
            f.scan(),
            ObservedNames {
                roster: NamedRoster::LockNamed(Vec::new()),
                entries: 4
            },
        );
    }

    #[test]
    fn a_late_preflight_name_and_a_true_final_eexist_both_leave_the_other_node() {
        let f = Fixture::new(true);
        let expected = f.prepare().unwrap();
        let preflight = expected.publish_with(
            || f.set_new_lock_fixture(b"synthetic competitor before final scan"),
            || panic!("the final empty check was bypassed"),
            || panic!("the competitor was replaced"),
        );
        assert_eq!(preflight, Err(EnrollmentError::Occupied));
        assert_eq!(
            fs::read(f.lock()).unwrap(),
            b"synthetic competitor before final scan"
        );

        let f = Fixture::new(true);
        let expected = f.prepare().unwrap();
        let first_inode = std::cell::Cell::new(0);
        let eexist = expected.publish_with(
            || {},
            || {
                f.set_new_lock_fixture(b"synthetic final syscall competitor");
                first_inode.set(fs::metadata(f.lock()).unwrap().ino());
            },
            || panic!("the no-replace link incorrectly succeeded"),
        );
        assert_eq!(eexist, Err(EnrollmentError::Occupied));
        assert_eq!(fs::metadata(f.lock()).unwrap().ino(), first_inode.get());
        assert_eq!(
            fs::read(f.lock()).unwrap(),
            b"synthetic final syscall competitor"
        );
    }

    #[test]
    fn replacing_inode_after_staging_fails_before_link_on_either_profile() {
        let f = Fixture::new(true);
        let expected = f.prepare().unwrap();
        let old = f.anchor.join("retired-profile");
        assert_eq!(
            expected.publish_with(
                || {
                    fs::rename(&f.profile, &old).unwrap();
                    fs::create_dir(&f.profile).unwrap();
                    fs::set_permissions(&f.profile, Permissions::from_mode(0o700)).unwrap();
                },
                || panic!("a stale profile reached link"),
                || panic!("a stale profile was initialized"),
            ),
            Err(EnrollmentError::Scan(ScanError::Changed)),
        );
        assert_eq!(fs::read_dir(&f.profile).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&old).unwrap().count(), 0);
    }

    #[test]
    fn an_expired_receipt_refuses_before_it_creates_any_stage() {
        let f = Fixture::new(true);
        let mut expected = f.prepare().unwrap();
        expected.prepared -= TTL + Duration::from_secs(1);
        assert_eq!(
            expected.publish_with(|| panic!("expired stage"), || panic!("expired link"), || {}),
            Err(EnrollmentError::Expired),
        );
        assert_eq!(f.scan().roster, NamedRoster::NoReservedNames);
    }

    #[test]
    fn raw_reserved_malformed_occupant_is_not_used_or_removed() {
        let f = Fixture::new(true);
        let malformed = f.profile.join(OsStr::from_bytes(b"tag-labels-v1-\xff"));
        fs::write(&malformed, b"synthetic malformed occupant").unwrap();
        assert_eq!(
            f.prepare().err(),
            Some(EnrollmentError::Scan(ScanError::Reserved(
                FormatError::UnexpectedEntry
            ))),
        );
        assert_eq!(
            fs::read(&malformed).unwrap(),
            b"synthetic malformed occupant"
        );
        assert!(!f.lock().exists());
    }

    #[test]
    fn postlink_same_byte_lock_replacement_is_an_unconfirmed_initialization() {
        let f = Fixture::new(true);
        let expected = f.prepare().unwrap();
        let real = f.anchor.join("actual-linked-node");
        let first_ino = std::cell::Cell::new(0);
        assert_eq!(
            expected.publish_with(
                || {},
                || {},
                || {
                    let original = File::open(f.lock()).unwrap();
                    assert!(matches!(
                        original.try_lock_shared(),
                        Err(TryLockError::WouldBlock)
                    ));
                    first_ino.set(original.metadata().unwrap().ino());
                    fs::rename(f.lock(), &real).unwrap();
                    f.set_new_lock_fixture(b"");
                },
            ),
            Ok(Enrollment::MayHaveInitialized),
        );
        assert_eq!(fs::metadata(&real).unwrap().ino(), first_ino.get());
        assert_ne!(fs::metadata(f.lock()).unwrap().ino(), first_ino.get());
        assert_eq!(fs::metadata(&real).unwrap().len(), 0);
        assert_eq!(fs::metadata(f.lock()).unwrap().len(), 0);
    }

    #[test]
    fn postlink_relocated_profile_and_unexpected_reserved_record_are_not_repaired() {
        let f = Fixture::new(true);
        let expected = f.prepare().unwrap();
        let old = f.anchor.join("retired-profile");
        assert_eq!(
            expected.publish_with(
                || {},
                || {},
                || {
                    fs::rename(&f.profile, &old).unwrap();
                    fs::create_dir(&f.profile).unwrap();
                    fs::set_permissions(&f.profile, Permissions::from_mode(0o700)).unwrap();
                },
            ),
            Ok(Enrollment::MayHaveInitialized),
        );
        assert!(!f.lock().exists());
        assert!(old.join(lock_leaf()).is_file());

        let f = Fixture::new(true);
        let expected = f.prepare().unwrap();
        let imposter = f.profile.join(revision_leaf(Slot(1)));
        assert_eq!(
            expected.publish_with(
                || {},
                || {},
                || fs::write(&imposter, b"synthetic unverified record").unwrap(),
            ),
            Ok(Enrollment::MayHaveInitialized),
        );
        assert!(f.lock().is_file());
        assert_eq!(fs::read(&imposter).unwrap(), b"synthetic unverified record");
    }
    #[test]
    fn private_child_enrolls_only_with_a_separate_review_of_a_pristine_child() {
        let fixture = Fixture::new(true);
        fs::set_permissions(&fixture.profile, Permissions::from_mode(0o755)).unwrap();
        let child = fixture.profile.join(super::super::private_child::LEAF);
        let prepare = || {
            prepare_in(
                LedgerDirectory::PrivateChild,
                &fixture.anchor,
                &fixture.profile,
            )
        };
        assert!(prepare().is_err());
        assert!(!child.exists());
        fs::create_dir(&child).unwrap();
        fs::set_permissions(&child, Permissions::from_mode(0o700)).unwrap();
        fs::write(child.join("other"), b"untouched").unwrap();
        assert!(prepare().is_err());
        assert_eq!(fs::read(child.join("other")).unwrap(), b"untouched");
        fs::remove_file(child.join("other")).unwrap();

        let review = prepare().unwrap();
        assert!(fs::read_dir(&child).unwrap().next().is_none());
        drop(review);
        assert!(fs::read_dir(&child).unwrap().next().is_none());
        let result = prepare()
            .unwrap()
            .publish_with(|| {}, || {}, || {})
            .unwrap();
        assert_eq!(result, Enrollment::Initialized);
        assert!(!fixture.profile.join(lock_leaf()).exists());
        let bound = LedgerDirectory::PrivateChild
            .bind(&fixture.anchor, &fixture.profile)
            .unwrap();
        let lock = HeldFile::open(&bound, lock_leaf(), 0).unwrap();
        assert_eq!(lock.original.len, 0);
        assert!(matches!(prepare(), Err(EnrollmentError::Occupied)));
    }
}
