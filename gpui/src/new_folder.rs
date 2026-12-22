//! One explicitly confirmed folder creation. A review retains the exact parent
//! directory, not permission to create under a subsequently reused pathname.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const REVIEW_TTL: Duration = Duration::from_secs(5 * 60);
const INVALID_NAME: &str = "Choose a single ordinary folder name.";
const STALE_PARENT: &str =
    "The reviewed parent folder changed. Reopen New Folder to review it again.";

#[derive(Debug, PartialEq, Eq)]
pub enum Creation {
    /// The native create succeeded and the held parent still maps to its
    /// reviewed path. This path is for refresh, not a new write authority.
    Created(PathBuf),
    /// The native create succeeded relative to the held parent, but its
    /// reviewed path no longer resolves to it. Do not retry automatically or
    /// move/delete the new directory to try to repair the stale display.
    ParentLocationChanged,
}

pub struct ReviewedParent {
    path: PathBuf,
    reviewed_at: Instant,
    parent: platform::Parent,
}

pub fn validate_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty()
        || matches!(name, "." | "..")
        || name.contains('/')
        || name.chars().any(char::is_control)
    {
        return Err(INVALID_NAME.into());
    }
    platform::validate_name(name)
}

/// Capture the checked folder when opening a confirmation. This does not
/// create, reserve, probe or overwrite a child.
pub fn review(home: &Path, folder: &Path) -> Result<ReviewedParent, String> {
    Ok(ReviewedParent {
        path: folder.to_path_buf(),
        parent: platform::Parent::open(home, folder)?,
        reviewed_at: Instant::now(),
    })
}

impl ReviewedParent {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Consume the review on submission. Collisions are decided by the
    /// exclusive native create, never by an existence check or retry.
    pub fn create(self, name: &str) -> Result<Creation, String> {
        validate_name(name)?;
        if self.reviewed_at.elapsed() > REVIEW_TTL {
            return Err("The folder review expired. Reopen New Folder to review it again.".into());
        }
        self.parent.check(&self.path)?;
        self.parent.create(name)?;
        Ok(if self.parent.check(&self.path).is_ok() {
            Creation::Created(self.path.join(name))
        } else {
            Creation::ParentLocationChanged
        })
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use crate::{file_actions, operation_linux_io::mount_id, workspace_paths_linux as paths};
    use std::{ffi::CString, fs::File, os::unix::fs::MetadataExt};

    pub(super) fn validate_name(name: &str) -> Result<(), String> {
        if name.len() <= 255 {
            Ok(())
        } else {
            Err(INVALID_NAME.into())
        }
    }

    pub(super) struct Parent {
        directory: File,
        filesystem_check: bool,
    }

    impl Parent {
        pub(super) fn open(home: &Path, folder: &Path) -> Result<Self, String> {
            let directory = paths::directory(folder)?;
            if paths::checked_path(&directory, folder)? != folder {
                return Err("Use the full checked folder path.".into());
            }
            // Retain 1.x's scope: Home, or recognized ordinary data volumes;
            // browsing a system/network path by itself does not grant writes.
            let filesystem_check = !folder.starts_with(home) || home == Path::new(paths::ROOT);
            if filesystem_check {
                paths::verify_write_directory(&directory, folder)?;
            }
            mount_id(&directory)?;
            Ok(Self {
                directory,
                filesystem_check,
            })
        }

        pub(super) fn check(&self, path: &Path) -> Result<(), String> {
            let same = (|| -> Result<bool, String> {
                if paths::checked_path(&self.directory, path)? != path {
                    return Ok(false);
                }
                let current = paths::directory(path)?;
                if paths::checked_path(&current, path)? != path {
                    return Ok(false);
                }
                if self.filesystem_check {
                    paths::verify_write_directory(&current, path)?;
                }
                let held = self.directory.metadata().map_err(|_| STALE_PARENT)?;
                let reopened = current.metadata().map_err(|_| STALE_PARENT)?;
                // The original open handle prevents reuse of its inode while
                // we compare it. Also distinguish independent bind mounts of
                // the same inode, which can have different write permissions.
                Ok(held.dev() == reopened.dev()
                    && held.ino() == reopened.ino()
                    && mount_id(&self.directory)? == mount_id(&current)?)
            })()
            .unwrap_or(false);
            if same {
                Ok(())
            } else {
                Err(STALE_PARENT.into())
            }
        }

        pub(super) fn create(&self, name: &str) -> Result<(), String> {
            let name = CString::new(name).map_err(|_| INVALID_NAME)?;
            file_actions::create_directory_at(&self.directory, &name)
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use crate::{
        operation_windows_handles::inspect,
        windows_batch_child::{create_batch_child, plain_name},
        workspace_paths_windows::{LocalFolder, local_scope_for_publication},
    };
    use std::ffi::OsStr;

    pub(super) fn validate_name(name: &str) -> Result<(), String> {
        plain_name(OsStr::new(name))
            .map(|_| ())
            .map_err(|_| INVALID_NAME.into())
    }

    pub(super) struct Parent(LocalFolder);

    impl Parent {
        pub(super) fn open(_home: &Path, folder: &Path) -> Result<Self, String> {
            let held = local_scope_for_publication(folder, folder)?;
            if held.identity() != folder {
                return Err("Use the full checked folder path.".into());
            }
            Ok(Self(held))
        }

        pub(super) fn check(&self, path: &Path) -> Result<(), String> {
            if self.0.identity() != path || self.0.verify_drive_mapping().is_err() {
                return Err(STALE_PARENT.into());
            }
            // The original checked volume/ancestor handles do not share
            // delete. Verify that the terminal held directory still names
            // the expected GUID-volume path and is not a reparse point.
            inspect(
                self.0.directory(),
                &self.0.io_path(),
                self.0.volume_root(),
                true,
            )
            .map(|_| ())
            .map_err(|_| STALE_PARENT.into())
        }

        pub(super) fn create(&self, name: &str) -> Result<(), String> {
            // Existing FILE_CREATE path takes the held directory as its
            // native RootDirectory, requests OBJ_DONT_REPARSE and verifies
            // FILE_CREATED. New folders inherit normal parent permissions.
            let folder = create_batch_child(self.0.directory(), name, true)
                .map_err(|error| format!("{error} Check the folder before trying again."))?;
            inspect(&folder, &self.0.io_path().join(name), self.0.volume_root(), true)
                .map(|_| ()).map_err(|_| {
                    "Creation succeeded but the new folder could not be verified. Refresh the parent before trying again.".into()
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn refuses_path_and_control_names_without_touching_the_parent() {
        let temp = tempfile::tempdir().unwrap();
        let folder = fs::canonicalize(temp.path()).unwrap();
        for bad in [
            "",
            "  ",
            ".",
            "..",
            "../escape",
            "nested/name",
            "name/",
            "bad\nname",
            "nul\0name",
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
            assert!(review(&folder, &folder).unwrap().create(bad).is_err());
        }
        assert!(fs::read_dir(folder).unwrap().next().is_none());
    }

    #[test]
    fn creates_only_the_explicit_name_and_preserves_collisions() {
        let temp = tempfile::tempdir().unwrap();
        let parent = fs::canonicalize(temp.path()).unwrap();
        let sibling = parent.join("existing.txt");
        fs::write(&sibling, b"existing").unwrap();
        let reviewed = review(&parent, &parent).unwrap();
        assert_eq!(reviewed.path(), parent);
        let target = parent.join("Client élan");
        assert!(!target.exists());
        assert_eq!(
            reviewed.create("Client élan").unwrap(),
            Creation::Created(target.clone())
        );
        assert!(target.is_dir());
        assert!(
            review(&parent, &parent)
                .unwrap()
                .create("Client élan")
                .is_err()
        );
        assert!(
            review(&parent, &parent)
                .unwrap()
                .create("existing.txt")
                .is_err()
        );
        assert_eq!(fs::read(sibling).unwrap(), b"existing");
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 2);
    }

    #[test]
    fn expired_review_does_not_create_anything() {
        let temp = tempfile::tempdir().unwrap();
        let parent = fs::canonicalize(temp.path()).unwrap();
        let mut reviewed = review(&parent, &parent).unwrap();
        reviewed.reviewed_at -= REVIEW_TTL + Duration::from_secs(1);
        assert!(
            reviewed
                .create("Not created")
                .unwrap_err()
                .contains("expired")
        );
        assert!(!parent.join("Not created").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn checked_local_data_folders_work_outside_home_but_system_paths_do_not() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let home = root.join("Home");
        let outside = root.join("Local data");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&outside).unwrap();
        assert!(review(&home, Path::new("/proc")).is_err());
        assert_eq!(
            review(&home, &outside)
                .unwrap()
                .create("Outside Home")
                .unwrap(),
            Creation::Created(outside.join("Outside Home")),
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn refuses_a_replaced_parent_or_link_before_creation() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(temp.path()).unwrap();
        let parent = home.join("Parent");
        let old = home.join("Previous");
        fs::create_dir(&parent).unwrap();
        let reviewed = review(&home, &parent).unwrap();
        fs::rename(&parent, &old).unwrap();
        fs::create_dir(&parent).unwrap();
        assert_eq!(reviewed.create("No write").unwrap_err(), STALE_PARENT);
        assert_eq!(fs::read_dir(&old).unwrap().count(), 0);
        let alias = home.join("Alias");
        symlink(&parent, &alias).unwrap();
        assert!(review(&home, &alias).is_err());

        // A leaf already occupied by a link is a collision, never followed.
        symlink(&old, parent.join("occupied")).unwrap();
        assert!(review(&home, &parent).unwrap().create("occupied").is_err());
        assert!(parent.join("occupied").is_symlink());
        assert!(!parent.join("No write").exists());
        assert_eq!(fs::read_dir(&old).unwrap().count(), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rejects_long_byte_names_and_allows_only_one_concurrent_create() {
        let temp = tempfile::tempdir().unwrap();
        let parent = fs::canonicalize(temp.path()).unwrap();
        assert!(validate_name(&"é".repeat(128)).is_err());
        let left = review(&parent, &parent).unwrap();
        let right = review(&parent, &parent).unwrap();
        let barrier = std::sync::Barrier::new(2);
        let result = std::thread::scope(|scope| {
            let left = scope.spawn(|| {
                barrier.wait();
                left.create("Shared")
            });
            let right = scope.spawn(|| {
                barrier.wait();
                right.create("Shared")
            });
            [left.join().unwrap(), right.join().unwrap()]
        });
        assert_eq!(result.iter().filter(|item| item.is_ok()).count(), 1);
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn rejects_windows_alias_and_device_syntax() {
        for bad in [
            r"one\two",
            "a:stream",
            "con.txt",
            "COM¹.test",
            "CLOCK$.txt",
            "ends. ",
            "ends.",
            "star*",
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_name(&"😀".repeat(128)).is_err());
        assert!(validate_name("Client élan").is_ok());
    }
}
