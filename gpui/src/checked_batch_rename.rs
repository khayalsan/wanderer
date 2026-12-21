//! Same-directory Linux rename review. No Tauri IPC and no receipt replay.
use crate::{
    batch_rename::MAX_FILES,
    operation_journal::{Event, Identity, Journal, MoveIntent, Revision},
    operation_linux_io::{self as io, LocalFolder},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::File,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const REVIEW_TTL: Duration = Duration::from_secs(300);
const MAX_PATH_BYTES: usize = 2048;
static ID: AtomicU64 = AtomicU64::new(1);

struct Item {
    before: String,
    after: String,
    held: File,
    revision: Revision,
}

/// The exact folder and files checked during review. Cannot be serialized, cloned, or replayed.
pub struct ReviewedBatch {
    home: PathBuf,
    folder: LocalFolder,
    folder_identity: Identity,
    rows: Vec<Item>,
    reviewed: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResultKind {
    Renamed,
    Refused(String),
    Unverified,
    NotAttempted,
}

#[derive(Debug)]
pub struct ResultRow {
    pub before: String,
    pub after: String,
    pub kind: ResultKind,
}

#[derive(Debug)]
pub struct Outcome {
    pub rows: Vec<ResultRow>,
    pub warning: Option<String>,
}

fn inspect_source(folder: &LocalFolder, name: &str) -> Result<(File, Revision), String> {
    let mut remaining = io::MAX_SUBTREE_ENTRIES;
    let (held, _, revision) = io::open_item(folder, name, true, false, &mut remaining)?;
    Ok((held, revision))
}

pub fn review(
    home: &Path,
    folder: &Path,
    proposals: Vec<(String, String)>,
) -> Result<ReviewedBatch, String> {
    if proposals.is_empty() || proposals.len() > MAX_FILES {
        return Err("Review 1 to 256 changed filenames.".into());
    }
    // Use the already-browsable, exact local folder and reject links and mount substitutions.
    let checked = crate::workspace_paths_linux::resolve(
        home,
        home,
        folder.to_str().ok_or("The folder is unavailable.")?,
    )?;
    if checked.identity != folder {
        return Err("The reviewed folder changed.".into());
    }
    let folder = io::local_scope(folder)?;
    folder.verify_drive_mapping()?;
    let folder_identity = io::folder_id(&folder)?;
    let mut original_names = HashSet::new();
    let mut destinations = HashSet::new();
    let mut rows = Vec::with_capacity(proposals.len());
    for (before, after) in proposals {
        io::checked_name(&before)?;
        io::checked_name(&after)?;
        if before.to_lowercase() == after.to_lowercase()
            || !original_names.insert(before.to_lowercase())
            || !destinations.insert(after.to_lowercase())
        {
            return Err(
                "Choose distinct sources and destinations without case-only changes.".into(),
            );
        }
        if folder.identity().join(&before).as_os_str().len() > MAX_PATH_BYTES
            || folder.identity().join(&after).as_os_str().len() > MAX_PATH_BYTES
        {
            return Err("A rename path is too long.".into());
        }
        let (held, revision) = inspect_source(&folder, &before)?;
        if !revision.identity.same_volume(&folder_identity) {
            return Err("The reviewed file is on another mount.".into());
        }
        io::requires_vacant(folder.identity(), &after)?;
        rows.push(Item {
            before,
            after,
            held,
            revision,
        });
    }
    if original_names
        .iter()
        .any(|name| destinations.contains(name))
    {
        return Err(
            "Swaps and changes into another selected file’s name are not supported.".into(),
        );
    }
    Ok(ReviewedBatch {
        home: home.to_owned(),
        folder,
        folder_identity,
        rows,
        reviewed: Instant::now(),
    })
}

impl ReviewedBatch {
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// Revalidate the whole batch before opening a receipt. Once the journal
    /// begins, all subsequent outcomes distinguish clean refusal and uncertainty.
    pub fn apply(self) -> Result<Outcome, String> {
        if self.reviewed.elapsed() > REVIEW_TTL {
            return Err("This review expired. Review the names again.".into());
        }
        self.folder.verify_drive_mapping()?;
        if !io::folder_id(&self.folder)?.same_object(&self.folder_identity) {
            return Err("The reviewed folder changed.".into());
        }
        for item in &self.rows {
            let (_, current) = inspect_source(&self.folder, &item.before)?;
            if current != item.revision {
                return Err(format!(
                    "“{}” changed after review. No files were renamed.",
                    item.before
                ));
            }
            io::requires_vacant(self.folder.identity(), &item.after)?;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "The system time is unavailable.")?
            .as_nanos();
        let nonce = ID.fetch_add(1, Ordering::Relaxed);
        let id = format!("gpui-rename-{}-{now:x}-{nonce:x}", std::process::id());
        let log_file = io::create_log_file_at(&self.home, &format!("{id}.jsonl"))?;
        log_file
            .try_lock()
            .map_err(|_| "Could not lock the new batch receipt.")?;
        let digest: String = Sha256::digest(id.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut log = Journal::begin(log_file, digest, self.rows.len() as u32)?;
        let mut outcome = Outcome {
            rows: Vec::with_capacity(self.rows.len()),
            warning: None,
        };
        for (index, item) in self.rows.iter().enumerate() {
            let kind = if outcome.warning.is_some() {
                ResultKind::NotAttempted
            } else {
                match self.apply_one(item, index as u32, &mut log) {
                    Ok(kind) => kind,
                    Err((warning, kind)) => {
                        outcome.warning = Some(warning);
                        kind
                    }
                }
            };
            outcome.rows.push(ResultRow {
                before: item.before.clone(),
                after: item.after.clone(),
                kind,
            });
        }
        if outcome.warning.is_none() {
            if let Err(warning) = log.append(Event::Finish) {
                outcome.warning = Some(warning);
            }
        }
        Ok(outcome)
    }

    fn apply_one(
        &self,
        item: &Item,
        index: u32,
        log: &mut Journal,
    ) -> Result<ResultKind, (String, ResultKind)> {
        let destination = self.folder.identity().join(&item.after);
        log.append(Event::Intent {
            index,
            item: MoveIntent {
                source: item.revision.clone(),
                source_parent: self.folder_identity.clone(),
                destination_parent: self.folder_identity.clone(),
                source_display: self
                    .folder
                    .identity()
                    .join(&item.before)
                    .to_string_lossy()
                    .into_owned(),
                destination_display: destination.to_string_lossy().into_owned(),
            },
        })
        .map_err(|warning| (warning, ResultKind::NotAttempted))?;
        let dir = self.folder.directory();
        if let Err(reason) = io::rename_to_checked(
            &self.folder,
            &item.held,
            &item.before,
            dir,
            self.folder.identity(),
            &item.after,
            &item.revision,
            &self.folder_identity,
        ) {
            log.append(Event::Failed {
                index,
                reason: reason.clone(),
            })
            .map_err(|warning| (warning, ResultKind::Refused(reason.clone())))?;
            return Ok(ResultKind::Refused(reason));
        }
        let uncertain = || {
            (
                "The renamed file could not be verified. Check the folder before retrying."
                    .to_owned(),
                ResultKind::Unverified,
            )
        };
        io::sync_move(&self.folder, dir).map_err(|_| uncertain())?;
        let after = io::inspect(&item.held, &destination, self.folder.volume_root(), false)
            .map_err(|_| uncertain())?;
        if !after.identity.same_object(&item.revision.identity)
            || after.size != item.revision.size
            || after.last_write != item.revision.last_write
        {
            return Err(uncertain());
        }
        io::verify_published_entry(
            dir,
            self.folder.identity(),
            &item.after,
            &self.folder_identity,
            &after,
            false,
        )
        .map_err(|_| uncertain())?;
        log.append(Event::Moved {
            index,
            destination: after,
        })
        .map_err(|_| uncertain())?;
        Ok(ResultKind::Renamed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("Drop");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("first.txt"), b"one").unwrap();
        fs::write(folder.join("second.txt"), b"two").unwrap();
        (home, folder)
    }

    fn draft() -> Vec<(String, String)> {
        vec![
            ("first.txt".into(), "first-new.txt".into()),
            ("second.txt".into(), "second-new.txt".into()),
        ]
    }

    #[test]
    fn preserves_bytes_and_writes_durable_batch_frames() {
        let (home, folder) = fixture();
        let reviewed = review(home.path(), &folder, draft()).unwrap();
        assert_eq!(reviewed.count(), 2);
        assert!(!home.path().join(".wanderer-batch-receipts").exists());
        assert!(folder.join("first.txt").is_file());
        let result = reviewed.apply().unwrap();
        assert!(result.warning.is_none());
        assert!(
            result
                .rows
                .iter()
                .all(|row| row.kind == ResultKind::Renamed)
        );
        assert!(!folder.join("first.txt").exists() && !folder.join("second.txt").exists());
        assert_eq!(fs::read(folder.join("first-new.txt")).unwrap(), b"one");
        assert_eq!(fs::read(folder.join("second-new.txt")).unwrap(), b"two");
        let path = fs::read_dir(home.path().join(".wanderer-batch-receipts"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let log = fs::read_to_string(path).unwrap();
        assert_eq!(log.lines().count(), 6);
        assert!(log.lines().next().unwrap().contains(r#""event":"begin""#));
        assert!(log.lines().last().unwrap().contains(r#""event":"finish""#));
    }

    #[test]
    fn rejects_replaced_source_or_newly_occupied_name_before_starting() {
        let (home, folder) = fixture();
        let reviewed = review(home.path(), &folder, draft()).unwrap();
        fs::rename(folder.join("second.txt"), folder.join("second-old.txt")).unwrap();
        fs::write(folder.join("second.txt"), b"two").unwrap();
        assert!(reviewed.apply().is_err());
        assert_eq!(fs::read(folder.join("first.txt")).unwrap(), b"one");
        assert!(!folder.join("first-new.txt").exists());
        let reviewed = review(home.path(), &folder, draft()).unwrap();
        fs::write(folder.join("second-new.txt"), b"keep").unwrap();
        assert!(reviewed.apply().is_err());
        assert_eq!(fs::read(folder.join("second-new.txt")).unwrap(), b"keep");
        assert!(!folder.join("first-new.txt").exists());
        assert!(!home.path().join(".wanderer-batch-receipts").exists());
    }

    #[test]
    fn refuses_linked_files_and_folders_and_duplicate_or_case_only_names() {
        let (home, folder) = fixture();
        symlink(folder.join("first.txt"), folder.join("linked.txt")).unwrap();
        symlink(&folder, home.path().join("Alias")).unwrap();
        assert!(review(home.path(), &home.path().join("Alias"), draft()).is_err());
        for rows in [
            vec![("linked.txt".into(), "new.txt".into())],
            vec![("first.txt".into(), "FIRST.txt".into())],
            vec![("first.txt".into(), "second.txt".into())],
            vec![
                ("first.txt".into(), "out".into()),
                ("second.txt".into(), "OUT".into()),
            ],
        ] {
            assert!(review(home.path(), &folder, rows).is_err());
        }
        assert_eq!(fs::read(folder.join("first.txt")).unwrap(), b"one");
    }

    #[test]
    fn refuses_nonprivate_journal_without_renaming() {
        use std::os::unix::fs::PermissionsExt;
        let (home, folder) = fixture();
        let log_root = home.path().join(".wanderer-batch-receipts");
        fs::create_dir(&log_root).unwrap();
        fs::set_permissions(&log_root, fs::Permissions::from_mode(0o777)).unwrap();
        let reviewed = review(home.path(), &folder, draft()).unwrap();
        assert!(reviewed.apply().is_err());
        assert_eq!(fs::read(folder.join("first.txt")).unwrap(), b"one");
        assert!(!folder.join("first-new.txt").exists());
    }
}
