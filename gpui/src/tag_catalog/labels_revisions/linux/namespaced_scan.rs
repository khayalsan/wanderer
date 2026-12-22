//! Dormant name-only view of the existing checked 0700 native profile. Never
//! enlists a filesystem object by name: even an exact reserved lexical lock
//! or slot can name a non-file. No lock, record or other sibling is inspected.
use super::*;
use crate::tag_catalog::labels_revisions::namespace::{NamespacedNames, Roster as NamedRoster};

pub(crate) mod enrollment;
pub(crate) mod snapshot;

pub(super) const MAX_ENTRIES: usize = 2_048;
const MAX_NAME_BYTES: usize = 512 * 1024;

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct ObservedNames {
    pub(crate) roster: NamedRoster,
    pub(crate) entries: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScanError {
    Unavailable,
    Changed,
    ScanCapacity,
    Reserved(FormatError),
}

pub(crate) fn scan_current() -> Result<ObservedNames, ScanError> {
    let profile = configured_profile().map_err(|_| ScanError::Unavailable)?;
    scan_under(Path::new(paths::ROOT), &profile, || {})
}

#[derive(Clone, Copy)]
pub(super) enum LedgerDirectory {
    Profile,
    PrivateChild,
}

impl LedgerDirectory {
    pub(super) fn bind(self, anchor: &Path, profile: &Path) -> Result<Store, ScanError> {
        let fixed = match self {
            Self::Profile => FixedDirectory::NamespacedProfile,
            Self::PrivateChild => FixedDirectory::SetupPrivateChild,
        };
        match bind_fixed(anchor, profile, fixed) {
            Ok(Bound::Store(bound)) => Ok(bound),
            _ => Err(ScanError::Unavailable),
        }
    }

    pub(super) fn scan(
        self,
        bound: &Store,
        anchor: &Path,
        profile: &Path,
        at: &Stamp,
        prospective: Option<ProspectiveLeaf>,
        before_recheck: impl FnOnce(),
    ) -> Result<ObservedNames, ScanError> {
        if at.identity != bound.original.identity
            || !bound.fingerprint().is_ok_and(|stamp| stamp == *at)
        {
            return Err(ScanError::Changed);
        }
        let names = scan_names(&bound.held, prospective);
        before_recheck();
        if !bound.fingerprint().is_ok_and(|stamp| stamp == *at)
            || !self
                .bind(anchor, profile)
                .is_ok_and(|rebound| rebound.chain == bound.chain && rebound.original == *at)
        {
            return Err(ScanError::Changed);
        }
        let observed = names?;
        if matches!(self, Self::PrivateChild) {
            // No unrelated entries are valid in the dedicated child. In
            // particular, a lock-free directory must be completely empty.
            let accepted = match &observed.roster {
                NamedRoster::NoReservedNames => 0,
                NamedRoster::LockNamed(slots) => 1 + slots.len(),
            };
            if observed.entries != accepted {
                return Err(ScanError::Unavailable);
            }
        }
        Ok(observed)
    }
}

fn open_profile(anchor: &Path, profile: &Path) -> Result<Store, ScanError> {
    LedgerDirectory::Profile.bind(anchor, profile)
}

fn scan_under(
    anchor: &Path,
    profile: &Path,
    before_recheck: impl FnOnce(),
) -> Result<ObservedNames, ScanError> {
    let bound = open_profile(anchor, profile)?;
    scan_bound_at(&bound, anchor, profile, &bound.original, before_recheck)
}

fn scan_bound_at(
    bound: &Store,
    anchor: &Path,
    profile: &Path,
    at: &Stamp,
    before_recheck: impl FnOnce(),
) -> Result<ObservedNames, ScanError> {
    scan_bound_with_room(bound, anchor, profile, at, None, before_recheck)
}

#[derive(Clone, Copy)]
pub(super) enum ProspectiveLeaf {
    EnrollmentLock,
    Revision(Slot),
}

fn scan_bound_with_room(
    bound: &Store,
    anchor: &Path,
    profile: &Path,
    at: &Stamp,
    prospective: Option<ProspectiveLeaf>,
    before_recheck: impl FnOnce(),
) -> Result<ObservedNames, ScanError> {
    LedgerDirectory::Profile.scan(bound, anchor, profile, at, prospective, before_recheck)
}

fn scan_names(
    directory: &File,
    prospective: Option<ProspectiveLeaf>,
) -> Result<ObservedNames, ScanError> {
    // Reopen only the existing checked held directory for getdents through
    // std::fs::ReadDir. Never use entry.path(), metadata(), or file_type().
    let iterator = fs::read_dir(procfd(directory)).map_err(|_| ScanError::Unavailable)?;
    let mut names = NamespacedNames::default();
    let mut budget = ScanBudget::default();
    for item in iterator {
        let leaf = item.map_err(|_| ScanError::Unavailable)?.file_name();
        let raw = leaf.as_bytes();
        budget.visit(raw.len())?;
        names.add(raw).map_err(ScanError::Reserved)?;
    }
    // EOF reached. A partial roster never escapes an iterator/cap error.
    let roster = names.finish().map_err(ScanError::Reserved)?;
    let entries = budget.entries;
    if let Some(leaf) = prospective {
        // Keep the resulting profile readable without claiming this prospective
        // name exists or granting roster authority to it.
        budget.reserve(leaf, &roster)?;
    }
    Ok(ObservedNames { roster, entries })
}

#[derive(Default)]
struct ScanBudget {
    entries: usize,
    name_bytes: usize,
}

impl ScanBudget {
    fn reserve(&mut self, leaf: ProspectiveLeaf, roster: &NamedRoster) -> Result<(), ScanError> {
        let bytes = match leaf {
            ProspectiveLeaf::EnrollmentLock if roster == &NamedRoster::NoReservedNames => {
                LeafSpace::ProfileV1.lock().len()
            }
            // An existing lock is not prospective: preserve the caller's
            // Occupied result for a valid full roster with the lock present.
            ProspectiveLeaf::EnrollmentLock => return Ok(()),
            ProspectiveLeaf::Revision(slot) => LeafSpace::ProfileV1.revision(slot).len(),
        };
        self.visit(bytes)
    }

    fn visit(&mut self, bytes: usize) -> Result<(), ScanError> {
        let entries = self.entries.checked_add(1).filter(|n| *n <= MAX_ENTRIES);
        let name_bytes = self
            .name_bytes
            .checked_add(bytes)
            .filter(|n| *n <= MAX_NAME_BYTES);
        let (Some(entries), Some(name_bytes)) = (entries, name_bytes) else {
            return Err(ScanError::ScanCapacity);
        };
        self.entries = entries;
        self.name_bytes = name_bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::labels_revisions::namespace::{lock_leaf, revision_leaf};
    use std::{
        fs::Permissions,
        io::Read,
        os::{
            fd::FromRawFd,
            unix::fs::{PermissionsExt, symlink},
        },
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        anchor: PathBuf,
        profile: PathBuf,
    }

    impl Fixture {
        fn new(create_profile: bool) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let anchor = temp.path().join("anchor");
            fs::create_dir(&anchor).unwrap();
            fs::set_permissions(&anchor, Permissions::from_mode(0o700)).unwrap();
            let profile = anchor.join("config").join("wanderer-gpui");
            if create_profile {
                fs::create_dir_all(&profile).unwrap();
                fs::set_permissions(&profile, Permissions::from_mode(0o700)).unwrap();
            }
            Self {
                _temp: temp,
                anchor,
                profile,
            }
        }

        fn scan(&self) -> Result<ObservedNames, ScanError> {
            scan_under(&self.anchor, &self.profile, || {})
        }
    }

    #[test]
    fn absent_nonprivate_and_symlinked_profiles_are_not_discovered() {
        let f = Fixture::new(false);
        assert_eq!(f.scan(), Err(ScanError::Unavailable));
        assert!(!f.profile.parent().unwrap().exists());

        let private = Fixture::new(true);
        fs::set_permissions(&private.profile, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(private.scan(), Err(ScanError::Unavailable));
        assert_eq!(
            fs::metadata(&private.profile).unwrap().mode() & 0o7777,
            0o755
        );

        let outside = Fixture::new(true);
        fs::create_dir(f.profile.parent().unwrap()).unwrap();
        symlink(&outside.profile, &f.profile).unwrap();
        assert_eq!(f.scan(), Err(ScanError::Unavailable));
        assert_eq!(
            scan_under(&f.anchor, &outside.profile, || {}),
            Err(ScanError::Unavailable),
        );
        fs::remove_file(&f.profile).unwrap();
        fs::remove_dir(f.profile.parent().unwrap()).unwrap();
        symlink(
            outside.profile.parent().unwrap(),
            f.profile.parent().unwrap(),
        )
        .unwrap();
        assert_eq!(f.scan(), Err(ScanError::Unavailable));
        let lexical_alias = f.anchor.join("config").join("..").join("wanderer-gpui");
        assert_eq!(
            scan_under(&f.anchor, &lexical_alias, || {}),
            Err(ScanError::Unavailable),
        );
    }

    #[test]
    fn the_raw_reserved_explicit_errors_are_not_silently_ignored() {
        let f = Fixture::new(true);
        let ordinary = f.profile.join(OsStr::from_bytes(b"opaque-\xff"));
        fs::write(&ordinary, b"inert").unwrap();
        for bad in [
            b"tag-labels-v1-\xff".as_slice(),
            b"TAG-LABELS-v1-commit.lock",
            b"tag-labels-v1-00000001.json.bak",
        ] {
            let installed = f.profile.join(OsStr::from_bytes(bad));
            fs::write(&installed, b"do not read me").unwrap();
            assert_eq!(
                f.scan(),
                Err(ScanError::Reserved(FormatError::UnexpectedEntry))
            );
            fs::remove_file(installed).unwrap();
        }
        assert_eq!(
            f.scan().unwrap(),
            ObservedNames {
                roster: NamedRoster::NoReservedNames,
                entries: 1
            },
        );
        let slot = f.profile.join(revision_leaf(Slot(2)));
        fs::write(&slot, b"do not read me").unwrap();
        assert_eq!(f.scan(), Err(ScanError::Reserved(FormatError::MissingLock)));
        fs::write(f.profile.join(lock_leaf()), b"only the name is observed").unwrap();
        assert_eq!(f.scan(), Err(ScanError::Reserved(FormatError::WrongSlot)));
    }

    #[test]
    fn real_eof_at_entry_ceiling_is_complete_but_a_hidden_extra_sibling_is_not() {
        let f = Fixture::new(true);
        for index in 0..MAX_ENTRIES {
            File::create(f.profile.join(format!("opaque-{index:05}"))).unwrap();
        }
        assert_eq!(
            f.scan().unwrap(),
            ObservedNames {
                roster: NamedRoster::NoReservedNames,
                entries: MAX_ENTRIES
            },
        );
        // A malformed reserved leaf may appear anywhere in getdents order;
        // an over-budget profile must not return a seemingly complete roster.
        File::create(f.profile.join(".extra")).unwrap();
        assert_eq!(f.scan(), Err(ScanError::ScanCapacity));
    }

    #[test]
    fn aggregate_raw_bytes_fail_closed_independent_of_entry_count() {
        let mut budget = ScanBudget {
            entries: 0,
            name_bytes: MAX_NAME_BYTES - 2,
        };
        assert_eq!(budget.visit(2), Ok(()));
        assert_eq!(budget.visit(1), Err(ScanError::ScanCapacity));
        assert_eq!(budget.entries, 1);
        assert_eq!(budget.name_bytes, MAX_NAME_BYTES);
    }

    #[test]
    fn fixed_lock_reservation_consumes_one_name_and_its_exact_raw_bytes() {
        let bytes = lock_leaf().len();
        let mut exact = ScanBudget {
            entries: MAX_ENTRIES - 1,
            name_bytes: MAX_NAME_BYTES - bytes,
        };
        exact
            .reserve(
                ProspectiveLeaf::EnrollmentLock,
                &NamedRoster::NoReservedNames,
            )
            .unwrap();
        assert_eq!(
            (exact.entries, exact.name_bytes),
            (MAX_ENTRIES, MAX_NAME_BYTES)
        );
        // This occupied roster does not ask to reserve an already listed name.
        exact
            .reserve(
                ProspectiveLeaf::EnrollmentLock,
                &NamedRoster::LockNamed(Vec::new()),
            )
            .unwrap();
        let mut one_byte_short = ScanBudget {
            entries: 1,
            name_bytes: MAX_NAME_BYTES - bytes + 1,
        };
        assert_eq!(
            one_byte_short.reserve(
                ProspectiveLeaf::EnrollmentLock,
                &NamedRoster::NoReservedNames
            ),
            Err(ScanError::ScanCapacity)
        );
    }

    #[test]
    fn changing_an_opaque_sibling_during_scan_refuses_but_a_fresh_scan_succeeds() {
        let f = Fixture::new(true);
        assert_eq!(
            scan_under(&f.anchor, &f.profile, || {
                fs::write(f.profile.join("opaque"), b"independent fixture write").unwrap();
            }),
            Err(ScanError::Changed),
        );
        assert_eq!(
            f.scan().unwrap(),
            ObservedNames {
                roster: NamedRoster::NoReservedNames,
                entries: 1
            },
        );
    }

    #[test]
    fn an_identically_named_profile_in_a_replaced_anchor_is_not_the_same_chain() {
        let f = Fixture::new(true);
        fs::write(f.profile.join(lock_leaf()), b"").unwrap();
        let config = f.profile.parent().unwrap();
        let obsolete = f.anchor.with_extension("old");
        // Both exact leaves and the actual final profile inode are kept
        // unchanged. The earlier held ancestor is still the wrong chain.
        assert_eq!(
            scan_under(&f.anchor, &f.profile, || {
                fs::rename(&f.anchor, &obsolete).unwrap();
                fs::create_dir(&f.anchor).unwrap();
                fs::rename(obsolete.join(config.file_name().unwrap()), config).unwrap();
            }),
            Err(ScanError::Changed),
        );
    }

    #[derive(Debug)]
    pub(super) struct Event {
        pub(super) watch: i32,
        pub(super) mask: u32,
        pub(super) name: Vec<u8>,
    }

    pub(super) struct Watch(File);

    impl Watch {
        pub(super) fn new() -> Self {
            // SAFETY: flags are valid and a successful call returns a fresh fd.
            let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            assert!(
                fd >= 0,
                "inotify unavailable for the private synthetic test"
            );
            // SAFETY: inotify_init1 returned this owned fd on success.
            Self(unsafe { File::from_raw_fd(fd) })
        }

        pub(super) fn add(&self, path: &Path) -> i32 {
            let name = CString::new(path.as_os_str().as_bytes()).unwrap();
            let mask =
                libc::IN_OPEN | libc::IN_ACCESS | libc::IN_CLOSE_NOWRITE | libc::IN_DONT_FOLLOW;
            // SAFETY: live inotify fd and fixture CString, with a mask of valid event bits.
            let id = unsafe { libc::inotify_add_watch(self.0.as_raw_fd(), name.as_ptr(), mask) };
            assert!(id >= 0, "can't watch a private fixture");
            id
        }

        pub(super) fn drain(&mut self) -> Vec<Event> {
            let mut events = Vec::new();
            let mut bytes = [0u8; 8192];
            loop {
                let count = match self.0.read(&mut bytes) {
                    Ok(n) if n > 0 => n,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    other => panic!("bad inotify read: {other:?}"),
                };
                let mut rest = &bytes[..count];
                while !rest.is_empty() {
                    assert!(rest.len() >= 16);
                    let watch = i32::from_ne_bytes(rest[..4].try_into().unwrap());
                    let mask = u32::from_ne_bytes(rest[4..8].try_into().unwrap());
                    let len = u32::from_ne_bytes(rest[12..16].try_into().unwrap()) as usize;
                    assert_eq!(mask & libc::IN_Q_OVERFLOW, 0);
                    assert!(rest.len() >= 16 + len);
                    let leaf = &rest[16..16 + len];
                    let name = leaf
                        .split(|byte| *byte == 0)
                        .next()
                        .unwrap_or_default()
                        .to_vec();
                    events.push(Event { watch, mask, name });
                    rest = &rest[16 + len..];
                }
            }
            events
        }
    }

    #[test]
    fn independent_observer_sees_only_profile_directory_iteration_not_leaf_opens() {
        let f = Fixture::new(true);
        let opaque = f.profile.join("appearance.json");
        fs::write(&opaque, b"synthetic ordinary positive control").unwrap();
        let unreadable = f.profile.join("opaque-unreadable");
        fs::write(&unreadable, b"no permission granted").unwrap();
        fs::set_permissions(&unreadable, Permissions::from_mode(0)).unwrap();
        let old = f.profile.join(STORE);
        fs::create_dir(&old).unwrap();
        fs::write(old.join("sentinel"), b"synthetic old-store control").unwrap();
        let outside = f.anchor.join("outside-sentinel");
        fs::write(&outside, b"synthetic external control").unwrap();
        symlink(&outside, f.profile.join(lock_leaf())).unwrap();
        symlink(f.anchor.join("absent"), f.profile.join("opaque-link")).unwrap();
        for name in [revision_leaf(Slot(1)), String::from("opaque-fifo")] {
            let name = CString::new(f.profile.join(name).as_os_str().as_bytes()).unwrap();
            // SAFETY: the path points only to an absent entry in the private test profile.
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        }

        let mut watch = Watch::new();
        let home = watch.add(&f.profile);
        let previous = watch.add(&old);
        let external = watch.add(&outside);
        assert_eq!(
            f.scan().unwrap(),
            ObservedNames {
                roster: NamedRoster::LockNamed(vec![Slot(1)]),
                entries: 7
            },
        );
        let observed = watch.drain();
        assert!(
            observed
                .iter()
                .any(|e| e.watch == home && e.mask & libc::IN_ACCESS != 0)
        );
        assert!(
            observed
                .iter()
                .all(|e| e.watch == home && e.name.is_empty()),
            "{observed:?}"
        );

        // Verify the watches really see independent leaf data access.
        assert_eq!(
            fs::read(&opaque).unwrap(),
            b"synthetic ordinary positive control"
        );
        assert_eq!(
            fs::read(old.join("sentinel")).unwrap(),
            b"synthetic old-store control"
        );
        assert_eq!(fs::read(&outside).unwrap(), b"synthetic external control");
        let control = watch.drain();
        for (watch, name) in [
            (home, b"appearance.json".as_slice()),
            (previous, b"sentinel".as_slice()),
            (external, b"".as_slice()),
        ] {
            assert!(
                control
                    .iter()
                    .any(|e| e.watch == watch && e.name == name && e.mask & libc::IN_ACCESS != 0)
            );
        }
    }
}
