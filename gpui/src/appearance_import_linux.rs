//! Linux creation-only appearance import. No startup, picker, or overwrite path.

pub use crate::initial_profile_linux::Publication;
use crate::{
    appearance::Preferences,
    initial_profile_linux::{Binding, CreationError, Target},
    legacy_appearance::ReviewPlan,
    workspace_paths_linux as paths,
};
use std::{fmt, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportError {
    NoChange,
    DestinationUnavailable,
    ExistingAppearance,
    Changed,
    Busy,
    StageUnavailable,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoChange => "No appearance settings would change.",
            Self::DestinationUnavailable => "The native settings location cannot be safely used.",
            Self::ExistingAppearance => "Appearance settings already exist. Nothing was replaced.",
            Self::Changed => "The appearance review expired or changed. Review it again.",
            Self::Busy => "Appearance settings are being saved in another window.",
            Self::StageUnavailable => "The appearance file could not be safely created.",
        })
    }
}

impl std::error::Error for ImportError {}

impl From<CreationError> for ImportError {
    fn from(error: CreationError) -> Self {
        match error {
            CreationError::DestinationUnavailable => Self::DestinationUnavailable,
            CreationError::Occupied => Self::ExistingAppearance,
            CreationError::Changed => Self::Changed,
            CreationError::Busy => Self::Busy,
            CreationError::StageUnavailable => Self::StageUnavailable,
        }
    }
}

/// One checked draft; consume it only on a separate explicit confirmation.
pub struct ReviewedInitialImport {
    binding: Binding,
    review: ReviewPlan,
}

pub(crate) fn prepare(
    destination: &Path,
    review: ReviewPlan,
) -> Result<ReviewedInitialImport, ImportError> {
    prepare_under(Path::new(paths::ROOT), destination, review)
}

fn prepare_under(
    anchor: &Path,
    destination: &Path,
    review: ReviewPlan,
) -> Result<ReviewedInitialImport, ImportError> {
    if review.candidate().is_none() {
        return Err(ImportError::NoChange);
    }
    if review.reviewed_base() != &Preferences::default() {
        return Err(ImportError::Changed);
    }
    let binding = Binding::prepare_under(anchor, destination, Target::Appearance)?;
    Ok(ReviewedInitialImport { binding, review })
}

impl ReviewedInitialImport {
    pub fn review(&self) -> &ReviewPlan {
        &self.review
    }

    /// Attempt one creation. An occupied leaf never gets replaced. A common
    /// lock may remain after explicit Apply, even if publication is refused.
    pub fn apply(self) -> Result<Publication, ImportError> {
        let candidate = self.review.candidate().ok_or(ImportError::NoChange)?;
        let bytes = serde_json::to_vec(candidate).map_err(|_| ImportError::StageUnavailable)?;
        Ok(self.binding.create(&bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{appearance::LogoColor, legacy_appearance::decode};
    use std::{
        fs::{self, OpenOptions},
        io,
        os::unix::fs::{MetadataExt, PermissionsExt, symlink},
        path::PathBuf,
        sync::{Arc, Barrier},
    };

    fn review(logo: &str, base: &Preferences) -> ReviewPlan {
        let input = format!(
            r#"{{"format":"wanderer-transfer","version":1,"source":"1.5.0","platform":"linux","appearance":{{"logo":"{logo}"}}}}"#
        );
        decode(input.as_bytes()).unwrap().review(base)
    }

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(temp.path()).unwrap();
            let config = root.join("config");
            let dir = config.join("wanderer-gpui");
            fs::create_dir_all(&dir).unwrap();
            for path in [&config, &dir] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            Self {
                _temp: temp,
                root,
                dir,
            }
        }

        fn file(&self) -> PathBuf {
            self.dir.join("appearance.json")
        }

        fn lock(&self) -> PathBuf {
            self.dir.join("appearance.lock")
        }

        fn draft(&self, color: &str) -> Result<ReviewedInitialImport, ImportError> {
            prepare_under(
                &self.root,
                &self.file(),
                review(color, &Preferences::default()),
            )
        }
    }

    #[test]
    fn reviewing_and_canceling_write_nothing_then_apply_creates_only_secure_appearance() {
        let example = Fixture::new();
        let other = example.dir.join("session.json");
        fs::write(&other, b"inert session fixture").unwrap();
        let draft = example.draft("teal").unwrap();
        let approved = draft.review().candidate().unwrap().clone();
        assert_eq!(approved.logo, LogoColor::Teal);
        assert_eq!(fs::read_dir(&example.dir).unwrap().count(), 1);
        drop(draft);
        assert!(!example.file().exists() && !example.lock().exists());
        assert_eq!(
            example.draft("teal").unwrap().apply(),
            Ok(Publication::Created)
        );
        let info = fs::metadata(example.file()).unwrap();
        assert_eq!(info.mode() & 0o7777, 0o600);
        assert_eq!(info.nlink(), 1);
        let info = fs::metadata(example.lock()).unwrap();
        assert_eq!(info.mode() & 0o7777, 0o600);
        let verified: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(verified, approved);
        assert_eq!(fs::read(other).unwrap(), b"inert session fixture");
        assert_eq!(fs::metadata(&example.dir).unwrap().mode() & 0o777, 0o755);
        assert_eq!(fs::read_dir(&example.dir).unwrap().count(), 3);
    }

    #[test]
    fn noops_nondefault_baseline_and_any_existing_target_are_not_imported() {
        let example = Fixture::new();
        assert!(matches!(example.draft("blue"), Err(ImportError::NoChange)));
        let mut previous = Preferences::default();
        previous.reduce_motion = true;
        previous.automatic_folder_sizes = true;
        let mut expired = example.draft("teal").unwrap();
        expired.binding.expire_for_test();
        assert_eq!(expired.apply(), Err(ImportError::Changed));
        assert!(!example.lock().exists());
        assert!(matches!(
            prepare_under(&example.root, &example.file(), review("teal", &previous)),
            Err(ImportError::Changed)
        ));
        for contents in [
            serde_json::to_vec(&previous).unwrap(),
            b"inert malformed file".to_vec(),
            br#"{"version":99}"#.to_vec(),
        ] {
            fs::write(example.file(), &contents).unwrap();
            assert!(matches!(
                example.draft("teal"),
                Err(ImportError::ExistingAppearance)
            ));
            assert_eq!(fs::read(example.file()).unwrap(), contents);
        }
        assert!(!example.lock().exists());
    }

    #[test]
    fn follows_no_symlink_for_target_lock_or_parent_and_rejects_untrusted_ancestry() {
        let example = Fixture::new();
        let untouched = example.root.join("untouched");
        fs::write(&untouched, b"keep").unwrap();
        symlink(&untouched, example.file()).unwrap();
        assert!(matches!(
            example.draft("teal"),
            Err(ImportError::ExistingAppearance)
        ));
        fs::remove_file(example.file()).unwrap();
        symlink(&untouched, example.lock()).unwrap();
        assert_eq!(
            example.draft("teal").unwrap().apply(),
            Err(ImportError::DestinationUnavailable)
        );
        assert_eq!(fs::read(&untouched).unwrap(), b"keep");
        assert!(!example.file().exists());
        let fake = example.root.join("alias");
        symlink(example.dir.parent().unwrap(), &fake).unwrap();
        assert!(matches!(
            prepare_under(
                &example.root,
                &fake.join("wanderer-gpui/appearance.json"),
                review("teal", &Preferences::default()),
            ),
            Err(ImportError::DestinationUnavailable)
        ));
        assert!(matches!(
            prepare_under(
                &example.root,
                &example.dir.join("different.json"),
                review("teal", &Preferences::default()),
            ),
            Err(ImportError::DestinationUnavailable)
        ));
        fs::set_permissions(
            example.dir.parent().unwrap(),
            fs::Permissions::from_mode(0o775),
        )
        .unwrap();
        assert!(matches!(
            example.draft("teal"),
            Err(ImportError::DestinationUnavailable)
        ));
    }

    #[test]
    fn legacy_common_lock_serializes_with_supported_saves_without_truncation() {
        let example = Fixture::new();
        fs::write(example.lock(), b"valid placeholder").unwrap();
        fs::set_permissions(example.lock(), fs::Permissions::from_mode(0o644)).unwrap();
        let ordinary = OpenOptions::new()
            .read(true)
            .write(true)
            .open(example.lock())
            .unwrap();
        ordinary.try_lock().unwrap();
        let draft = example.draft("teal").unwrap();
        assert_eq!(draft.apply(), Err(ImportError::Busy));
        assert!(!example.file().exists());
        drop(ordinary);
        assert_eq!(
            example.draft("teal").unwrap().apply(),
            Ok(Publication::Created)
        );
        assert_eq!(fs::read(example.lock()).unwrap(), b"valid placeholder");

        // An ordinary Store writer with the old "absent" view cannot replace
        // the newly created file after acquiring the common lock.
        let expected_old = None::<Preferences>;
        let result = crate::profile::save(
            &example.file(),
            || Ok(crate::profile::load::<Preferences>(&example.file(), |_| true)? == expected_old),
            &Preferences::default(),
            |_| true,
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let saved: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(saved.logo, LogoColor::Teal);
    }

    #[test]
    fn a_supported_writer_that_has_checked_absence_wins_while_holding_the_lock() {
        let example = Fixture::new();
        let draft = example.draft("teal").unwrap();
        let file = example.file();
        let checked_absence = Arc::new(Barrier::new(2));
        let writer_waits = checked_absence.clone();
        let allow_write = Arc::new(Barrier::new(2));
        let writer_continue = allow_write.clone();
        let writer = std::thread::spawn(move || {
            let mut next = Preferences::default();
            next.automatic_folder_sizes = true;
            crate::profile::save(
                &file,
                || {
                    let vacant = crate::profile::load::<Preferences>(&file, |_| true)?.is_none();
                    writer_waits.wait();
                    writer_continue.wait();
                    Ok(vacant)
                },
                &next,
                |_| true,
            )
        });
        checked_absence.wait();
        let result = draft.apply();
        allow_write.wait();
        writer.join().unwrap().unwrap();
        assert_eq!(result, Err(ImportError::Busy));
        let written: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(written.logo, LogoColor::Blue);
        assert!(written.automatic_folder_sizes);
    }

    #[test]
    fn stale_directory_and_edited_lock_binding_do_not_retarget() {
        let example = Fixture::new();
        let draft = example.draft("teal").unwrap();
        let displaced = example.root.join("old-profile");
        fs::rename(&example.dir, &displaced).unwrap();
        fs::create_dir(&example.dir).unwrap();
        assert_eq!(draft.apply(), Err(ImportError::Changed));
        assert!(!example.file().exists() && !displaced.join("appearance.json").exists());
        let retry = example.draft("teal").unwrap();
        assert_eq!(
            retry.binding.check_lock_after_test(|| {
                fs::rename(example.lock(), example.dir.join("old.lock")).unwrap();
                fs::write(example.lock(), b"separate lock").unwrap();
            }),
            Err(CreationError::Changed),
        );
        assert!(!example.file().exists());
    }

    #[test]
    fn concurrent_creates_preserve_one_accepted_value_and_no_replace_covers_nonparticipants() {
        let example = Fixture::new();
        let first = example.draft("teal").unwrap();
        let second = example.draft("olive").unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let other = barrier.clone();
        let worker = std::thread::spawn(move || {
            other.wait();
            first.apply()
        });
        barrier.wait();
        let second_result = second.apply();
        let outcomes = [worker.join().unwrap(), second_result];
        let both_created = outcomes
            .iter()
            .filter(|result| **result == Ok(Publication::Created))
            .count();
        assert_eq!(both_created, 1);
        assert!(outcomes.iter().any(|result| matches!(
            result,
            Err(ImportError::Busy | ImportError::ExistingAppearance)
        )));
        let result: Preferences =
            serde_json::from_slice(&fs::read(example.file()).unwrap()).unwrap();
        assert_eq!(
            result.logo,
            if outcomes[0].is_ok() {
                LogoColor::Teal
            } else {
                LogoColor::Olive
            }
        );

        let competing = Fixture::new();
        let draft = competing.draft("teal").unwrap();
        // A normal file appears at the leaf after its final absence check.
        assert_eq!(
            draft.binding.create_at_test_boundaries(
                b"reviewed bytes",
                || fs::write(competing.file(), b"competing bytes").unwrap(),
                || {},
            ),
            Err(CreationError::Occupied)
        );
        assert_eq!(fs::read(competing.file()).unwrap(), b"competing bytes");
    }

    #[test]
    fn post_publication_uncertainty_is_not_reported_as_a_clean_refusal_or_retry() {
        let example = Fixture::new();
        let draft = example.draft("teal").unwrap();
        let bytes = serde_json::to_vec(draft.review().candidate().unwrap()).unwrap();
        let renamed = example.dir.join("moved.json");
        assert_eq!(
            draft.binding.create_at_test_boundaries(
                &bytes,
                || {},
                || fs::rename(example.file(), &renamed).unwrap(),
            ),
            Ok(Publication::CreatedNeedsVerification)
        );
        assert!(!example.file().exists());
        assert_eq!(fs::read(renamed).unwrap(), bytes);
    }
}
