//! First-use Tag-label namespace for the native Linux profile. This step can
//! create exactly one empty private directory, never a lock, label or profile.
use super::{
    Bound, FixedDirectory, ReadError, Store, bind_fixed, checked_directory, configured_profile,
    missing, open_beneath, paths, procfd,
};
use std::{
    ffi::{CString, OsStr},
    fs,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) const LEAF: &str = "tag-label-state-v1";
const REVIEW_AGE: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Status {
    ProfileUnavailable,
    Absent,
    Empty,
    Occupied,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CreateError {
    ProfileUnavailable,
    Occupied,
    Changed,
    Refused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Created {
    // Observed exact current eligible empty child after syncing; not proof of
    // provenance against other processes running with the same user ID.
    PrivateEmptyChild,
    MayHaveCreated,
}

pub(crate) fn status_current() -> Result<Status, ReadError> {
    let profile = configured_profile()?;
    let status = status_under(Path::new(paths::ROOT), &profile);
    if !configured_profile().is_ok_and(|current| current == profile) {
        return Err(ReadError::Changed);
    }
    status
}

pub(super) fn parent_under(anchor: &Path, profile: &Path) -> Result<Option<Store>, ReadError> {
    match bind_fixed(anchor, profile, FixedDirectory::SetupProfileParent)? {
        Bound::Absent(_) => Ok(None),
        Bound::Store(parent) => Ok(Some(parent)),
    }
}

pub(super) fn same_parent(first: &Store, current: &Store) -> bool {
    first.path == current.path
        && first.uid == current.uid
        && first.chain == current.chain
        && first.original.identity == current.original.identity
}

fn status_under(anchor: &Path, profile: &Path) -> Result<Status, ReadError> {
    let Some(parent) = parent_under(anchor, profile)? else {
        return Ok(Status::ProfileUnavailable);
    };
    status_with_parent(anchor, profile, &parent)
}

fn status_with_parent(anchor: &Path, profile: &Path, parent: &Store) -> Result<Status, ReadError> {
    // Inspect only the literal child. No pathname selection from a preference or
    // a caller's text, and no opening of any contents inside the child.
    let status = match bind_fixed(anchor, profile, FixedDirectory::SetupPrivateChild)? {
        Bound::Absent(absence) => {
            if absence.child != profile.join(LEAF) || !missing(&parent.held, OsStr::new(LEAF))? {
                return Err(ReadError::Changed);
            }
            Status::Absent
        }
        Bound::Store(child) => {
            if child.chain.last() != Some(&parent.original.identity) {
                return Err(ReadError::Changed);
            }
            let empty = fs::read_dir(procfd(&child.held))
                .map_err(|_| ReadError::Refused)?
                .next()
                .transpose()
                .map_err(|_| ReadError::Refused)?
                .is_none();
            if !child.still_bound_in(
                anchor,
                profile,
                &child.original,
                FixedDirectory::SetupPrivateChild,
            ) {
                return Err(ReadError::Changed);
            }
            if empty {
                Status::Empty
            } else {
                Status::Occupied
            }
        }
    };
    let now = parent_under(anchor, profile)?.ok_or(ReadError::Changed)?;
    if !same_parent(parent, &now) {
        return Err(ReadError::Changed);
    }
    Ok(status)
}

// Held parent and private fields prevent a checked read result alone from
// authorizing a write. This one-use receipt does not enroll a later child.
pub(crate) struct CreateReview {
    anchor: PathBuf,
    profile: PathBuf,
    parent: Store,
    started: Instant,
}

pub(crate) fn review_create_current() -> Result<CreateReview, CreateError> {
    review_under(
        Path::new(paths::ROOT),
        &configured_profile().map_err(|_| CreateError::ProfileUnavailable)?,
    )
}

fn review_under(anchor: &Path, profile: &Path) -> Result<CreateReview, CreateError> {
    let parent = parent_under(anchor, profile)
        .map_err(|_| CreateError::Refused)?
        .ok_or(CreateError::ProfileUnavailable)?;
    // Deliberately do not inspect or adopt an existing name in a Create review.
    if !missing(&parent.held, OsStr::new(LEAF)).map_err(|_| CreateError::Refused)? {
        return Err(CreateError::Occupied);
    }
    let current = parent_under(anchor, profile)
        .map_err(|_| CreateError::Changed)?
        .ok_or(CreateError::Changed)?;
    if !same_parent(&parent, &current) {
        return Err(CreateError::Changed);
    }
    Ok(CreateReview {
        anchor: anchor.to_owned(),
        profile: profile.to_owned(),
        parent,
        started: Instant::now(),
    })
}

impl CreateReview {
    pub(crate) fn create(self) -> Result<Created, CreateError> {
        if self.anchor != Path::new(paths::ROOT)
            || !configured_profile().is_ok_and(|path| path == self.profile)
        {
            return Err(CreateError::Changed);
        }
        self.create_checked(|path| configured_profile().is_ok_and(|current| current == path))
    }

    fn create_checked(
        self,
        still_configured: impl FnOnce(&Path) -> bool,
    ) -> Result<Created, CreateError> {
        if self.started.elapsed() > REVIEW_AGE {
            return Err(CreateError::Changed);
        }
        let current = parent_under(&self.anchor, &self.profile)
            .map_err(|_| CreateError::Changed)?
            .ok_or(CreateError::Changed)?;
        if !same_parent(&self.parent, &current) {
            return Err(CreateError::Changed);
        }

        // Reopen only the held, revalidated directory for sync, and check that
        // this separately opened descriptor is the exact reviewed parent.
        let sync_parent = open_beneath(
            &self.parent.held,
            Path::new("."),
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
        )
        .map_err(|_| CreateError::Refused)?;
        let meta = checked_directory(&sync_parent, &self.profile, self.parent.uid, true, false)
            .map_err(|_| CreateError::Changed)?;
        let sync_id = super::Identity::of(&sync_parent, &meta).map_err(|_| CreateError::Changed)?;
        if sync_id != self.parent.original.identity {
            return Err(CreateError::Changed);
        }
        let current = parent_under(&self.anchor, &self.profile)
            .map_err(|_| CreateError::Changed)?
            .ok_or(CreateError::Changed)?;
        if !same_parent(&self.parent, &current) {
            return Err(CreateError::Changed);
        }

        let leaf = CString::new(LEAF).map_err(|_| CreateError::Refused)?;
        if self.started.elapsed() > REVIEW_AGE || !still_configured(&self.profile) {
            return Err(CreateError::Changed);
        }
        // SAFETY: the held, exact profile fd and fixed NUL-terminated leaf
        // remain live. mkdirat does not open or replace an existing entry.
        let result = unsafe { libc::mkdirat(self.parent.held.as_raw_fd(), leaf.as_ptr(), 0o700) };
        if result != 0 {
            return match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::EEXIST) => Err(CreateError::Occupied),
                _ => Err(CreateError::Refused),
            };
        }

        if sync_parent.sync_all().is_ok()
            && matches!(
                status_with_parent(&self.anchor, &self.profile, &self.parent),
                Ok(Status::Empty)
            )
        {
            Ok(Created::PrivateEmptyChild)
        } else {
            // No cleanup or retry. An independent Verify may describe the
            // current state but cannot continue into enrollment implicitly.
            Ok(Created::MayHaveCreated)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let anchor = tempfile::tempdir().unwrap();
        let profile = anchor.path().join("wanderer-gpui");
        (anchor, profile)
    }

    fn ordinary_profile(profile: &Path) {
        fs::create_dir(profile).unwrap();
        fs::set_permissions(profile, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn no_profile_or_side_effects_from_observation() {
        let (anchor, profile) = fixture();
        assert_eq!(
            status_under(anchor.path(), &profile).unwrap(),
            Status::ProfileUnavailable
        );
        assert!(matches!(
            review_under(anchor.path(), &profile),
            Err(CreateError::ProfileUnavailable)
        ));
        assert!(!profile.exists());
    }

    #[test]
    fn create_under_ordinary_profile_only_on_explicit_consumption() {
        let (anchor, profile) = fixture();
        ordinary_profile(&profile);
        fs::write(profile.join("preference"), b"untouched").unwrap();
        let target = profile.join(LEAF);
        assert_eq!(
            status_under(anchor.path(), &profile).unwrap(),
            Status::Absent
        );
        let review = review_under(anchor.path(), &profile).unwrap();
        assert!(!target.exists());
        drop(review);
        assert!(!target.exists());
        assert_eq!(
            review_under(anchor.path(), &profile)
                .unwrap()
                .create_checked(|_| true)
                .unwrap(),
            Created::PrivateEmptyChild
        );
        assert_eq!(fs::metadata(&target).unwrap().mode() & 0o7777, 0o700);
        assert_eq!(fs::metadata(&profile).unwrap().mode() & 0o7777, 0o755);
        assert_eq!(fs::read(profile.join("preference")).unwrap(), b"untouched");
        assert_eq!(
            status_under(anchor.path(), &profile).unwrap(),
            Status::Empty
        );
        assert!(matches!(
            review_under(anchor.path(), &profile),
            Err(CreateError::Occupied)
        ));
        assert!(fs::read_dir(&target).unwrap().next().is_none());
    }

    #[test]
    fn fresh_observation_distinguishes_eligible_empty_and_occupied() {
        let (anchor, profile) = fixture();
        ordinary_profile(&profile);
        let target = profile.join(LEAF);
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            status_under(anchor.path(), &profile).unwrap(),
            Status::Empty
        );
        fs::write(target.join("unrelated"), b"untouched").unwrap();
        assert_eq!(
            status_under(anchor.path(), &profile).unwrap(),
            Status::Occupied
        );
        assert!(matches!(
            review_under(anchor.path(), &profile),
            Err(CreateError::Occupied)
        ));
        assert_eq!(fs::read(target.join("unrelated")).unwrap(), b"untouched");
    }

    #[test]
    fn existing_non_directory_or_link_is_never_adopted() {
        let (anchor, profile) = fixture();
        ordinary_profile(&profile);
        let target = profile.join(LEAF);
        fs::write(&target, b"same filename").unwrap();
        assert!(status_under(anchor.path(), &profile).is_err());
        assert!(matches!(
            review_under(anchor.path(), &profile),
            Err(CreateError::Occupied)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"same filename");
        fs::remove_file(&target).unwrap();
        symlink(profile.join("missing"), &target).unwrap();
        assert!(status_under(anchor.path(), &profile).is_err());
        assert!(matches!(
            review_under(anchor.path(), &profile),
            Err(CreateError::Occupied)
        ));
        assert!(
            fs::symlink_metadata(&target)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
    #[test]
    fn newly_occupied_fixed_name_refuses_without_replacement() {
        let (anchor, profile) = fixture();
        ordinary_profile(&profile);
        let review = review_under(anchor.path(), &profile).unwrap();
        let target = profile.join(LEAF);
        fs::write(&target, b"existing occupant").unwrap();
        let before = fs::metadata(&target).unwrap();
        assert_eq!(review.create_checked(|_| true), Err(CreateError::Occupied));
        assert_eq!(fs::read(&target).unwrap(), b"existing occupant");
        assert_eq!(fs::metadata(&target).unwrap().ino(), before.ino());
    }

    #[test]
    fn nonprivate_child_cannot_be_inspected_as_a_store() {
        let (anchor, profile) = fixture();
        ordinary_profile(&profile);
        let target = profile.join(LEAF);
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(status_under(anchor.path(), &profile).is_err());
        assert!(matches!(
            review_under(anchor.path(), &profile),
            Err(CreateError::Occupied)
        ));
        assert_eq!(fs::metadata(&target).unwrap().mode() & 0o7777, 0o755);
    }
    #[test]
    fn route_and_review_age_are_checked_before_creating() {
        let (anchor, profile) = fixture();
        ordinary_profile(&profile);
        let review = review_under(anchor.path(), &profile).unwrap();
        assert_eq!(review.create_checked(|_| false), Err(CreateError::Changed));
        assert!(!profile.join(LEAF).exists());
        let mut old = review_under(anchor.path(), &profile).unwrap();
        old.started = old
            .started
            .checked_sub(REVIEW_AGE + Duration::from_secs(1))
            .unwrap();
        assert_eq!(old.create_checked(|_| true), Err(CreateError::Changed));
        assert!(!profile.join(LEAF).exists());
    }
}
