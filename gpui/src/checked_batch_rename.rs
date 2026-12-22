//! Same-directory Linux rename review. No Tauri IPC and no receipt replay.
use crate::{
    batch_rename::MAX_FILES,
    operation_journal::{Event, Identity, Journal, MoveIntent, Revision},
    operation_linux_io::{self as io, LocalFolder},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    ffi::CString,
    fs::File,
    io::Error,
    mem::MaybeUninit,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const REVIEW_TTL: Duration = Duration::from_secs(300);
const MAX_PATH_BYTES: usize = 2048;
const MAX_RETRY_ROWS: usize = 16;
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

pub use crate::batch_rename::{Outcome, ResultKind, ResultRow};

/// Separate in-memory result of the explicitly opted-in batch path. The
/// display outcome and persistent journal cannot reconstruct a retry offer.
pub struct BatchWithRetry {
    pub outcome: Outcome,
    pub retry: Option<RetryOffer>,
}

/// Owns the original checked descriptors, not just paths or metadata. It
/// never saves itself, clones, writes, repairs, or starts the next Apply.
pub struct RetryOffer {
    home: PathBuf,
    folder: LocalFolder,
    folder_identity: Identity,
    rows: Vec<Item>,
    issued: Instant,
}

enum EntryState {
    Vacant,
    Occupied,
}

fn probe_exact_leaf(folder: &LocalFolder, name: &str) -> Result<EntryState, String> {
    io::checked_name(name)?;
    let name = CString::new(name).map_err(|_| "Invalid destination name.")?;
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    // SAFETY: descriptor, name and right-sized output storage remain live
    // for this metadata-only call; do not follow or automount the last leaf.
    let rc = unsafe {
        libc::fstatat(
            folder.directory().as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT,
        )
    };
    if rc == 0 {
        Ok(EntryState::Occupied)
    } else if Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
        Ok(EntryState::Vacant)
    } else {
        Err("The exact destination could not be checked.".into())
    }
}

fn check_held_folder(folder: &LocalFolder, expected: &Identity) -> Result<(), String> {
    folder.verify_drive_mapping()?;
    if &io::folder_id(folder)? == expected {
        Ok(())
    } else {
        Err("The reviewed folder changed.".into())
    }
}

fn check_held_item(folder: &LocalFolder, item: &Item) -> Result<(), String> {
    let path = folder.identity().join(&item.before);
    let original = io::inspect(&item.held, &path, folder.volume_root(), false)?;
    let (_, live) = inspect_source(folder, &item.before)?;
    if original == item.revision && live == item.revision {
        Ok(())
    } else {
        Err("The reviewed file changed.".into())
    }
}

impl RetryOffer {
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// One explicit re-review of the still-exact files and currently vacant
    /// names. On any difference the entire offer is spent, not rebased.
    pub fn prepare(self) -> Result<ReviewedBatch, String> {
        if self.issued.elapsed() >= REVIEW_TTL {
            return Err("This Retry offer expired.".into());
        }
        check_held_folder(&self.folder, &self.folder_identity)?;
        for item in &self.rows {
            check_held_item(&self.folder, item)?;
            if !matches!(
                probe_exact_leaf(&self.folder, &item.after)?,
                EntryState::Vacant
            ) {
                return Err("The reviewed name is still taken.".into());
            }
            check_held_item(&self.folder, item)?;
        }
        check_held_folder(&self.folder, &self.folder_identity)?;
        if self.issued.elapsed() >= REVIEW_TTL {
            return Err("This Retry offer expired.".into());
        }
        Ok(ReviewedBatch {
            home: self.home,
            folder: self.folder,
            folder_identity: self.folder_identity,
            rows: self.rows,
            reviewed: Instant::now(),
        })
    }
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

    /// Literal display labels from the exact held plan, not a stored result.
    pub fn reviewed_pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.rows
            .iter()
            .map(|item| (item.before.as_str(), item.after.as_str()))
    }

    /// Revalidate the whole batch before opening a receipt. Once the journal
    /// begins, all subsequent outcomes distinguish clean refusal and uncertainty.
    pub fn apply(self) -> Result<Outcome, String> {
        self.apply_inner(false, |_| {}).map(|result| result.outcome)
    }

    /// Same checked worker, with optional live evidence only for a literal
    /// occupied destination independently found before an item intent.
    pub fn apply_with_retry(self) -> Result<BatchWithRetry, String> {
        self.apply_inner(true, |_| {})
    }

    fn apply_inner(
        self,
        capture_retry: bool,
        mut before_item: impl FnMut(usize),
    ) -> Result<BatchWithRetry, String> {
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
        let mut retry_indices = Vec::new();
        let mut retry_limit = false;
        let mut intent_index = 0;
        for (ordinal, item) in self.rows.iter().enumerate() {
            let mut before_intent_collision = false;
            let kind = if outcome.warning.is_some() {
                ResultKind::NotAttempted
            } else {
                before_item(ordinal);
                let pre_intent = if capture_retry {
                    self.retry_probe(item)
                } else {
                    Ok(EntryState::Vacant)
                };
                match pre_intent {
                    Ok(EntryState::Occupied) => {
                        before_intent_collision = true;
                        ResultKind::Refused(
                            "That name is already taken. Nothing was replaced.".into(),
                        )
                    }
                    Err(reason) => ResultKind::Refused(reason),
                    Ok(EntryState::Vacant) => {
                        let result = self.apply_one(item, intent_index, &mut log);
                        // Only completed intent frames consume journal indices.
                        match result {
                            Ok(kind) => {
                                intent_index += 1;
                                kind
                            }
                            Err((warning, kind)) => {
                                outcome.warning = Some(warning);
                                kind
                            }
                        }
                    }
                }
            };
            outcome.rows.push(ResultRow {
                before: item.before.clone(),
                after: item.after.clone(),
                kind,
            });
            if before_intent_collision && !retry_limit {
                if retry_indices.len() == MAX_RETRY_ROWS {
                    retry_limit = true;
                    retry_indices.clear();
                } else {
                    retry_indices.push(ordinal);
                }
            }
        }
        if outcome.warning.is_none() {
            if let Err(warning) = log.append(Event::Finish) {
                outcome.warning = Some(warning);
            }
        }
        let retry =
            (outcome.warning.is_none() && !retry_limit && !retry_indices.is_empty()).then(|| {
                RetryOffer {
                    home: self.home,
                    folder: self.folder,
                    folder_identity: self.folder_identity,
                    rows: self
                        .rows
                        .into_iter()
                        .enumerate()
                        .filter_map(|(ordinal, item)| {
                            retry_indices
                                .binary_search(&ordinal)
                                .is_ok()
                                .then_some(item)
                        })
                        .collect(),
                    issued: Instant::now(),
                }
            });
        Ok(BatchWithRetry { outcome, retry })
    }

    fn retry_probe(&self, item: &Item) -> Result<EntryState, String> {
        check_held_folder(&self.folder, &self.folder_identity)?;
        check_held_item(&self.folder, item)?;
        let state = probe_exact_leaf(&self.folder, &item.after)?;
        check_held_item(&self.folder, item)?;
        check_held_folder(&self.folder, &self.folder_identity)?;
        Ok(state)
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

    fn make_late_occupant(path: &Path) {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap();
        file.write_all(b"inert late occupant").unwrap();
    }

    fn journals(home: &Path) -> Vec<PathBuf> {
        fs::read_dir(home.join(".wanderer-batch-receipts"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    }

    #[test]
    fn exact_late_retry_is_read_only_until_new_reviewed_apply() {
        let (home, folder) = fixture();
        let source = folder.join("first.txt");
        let occupied = folder.join("first-new.txt");
        let candidate = review(home.path(), &folder, draft()).unwrap();
        let original = fs::metadata(&source).unwrap();
        let result = candidate
            .apply_inner(true, |ordinal| {
                if ordinal == 0 {
                    make_late_occupant(&occupied);
                }
            })
            .unwrap();
        assert!(result.outcome.warning.is_none());
        assert!(matches!(
            result.outcome.rows[0].kind,
            ResultKind::Refused(_)
        ));
        assert_eq!(result.outcome.rows[1].kind, ResultKind::Renamed);
        assert_eq!(fs::read(&source).unwrap(), b"one");
        assert_eq!(fs::read(&occupied).unwrap(), b"inert late occupant");
        assert_eq!(fs::read(folder.join("second-new.txt")).unwrap(), b"two");
        let paths = journals(home.path());
        assert_eq!(paths.len(), 1);
        let receipt = fs::read(&paths[0]).unwrap();
        let frames: Vec<serde_json::Value> = std::str::from_utf8(&receipt)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            frames
                .iter()
                .map(|x| x["operation"]["event"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["begin", "intent", "moved", "finish"]
        );
        assert_eq!(frames[1]["operation"]["index"], 0);
        assert_eq!(frames[2]["operation"]["index"], 0);
        assert_eq!(
            frames[1]["operation"]["item"]["source_display"],
            folder.join("second.txt").to_str().unwrap()
        );

        // Separate fixture actor withdraws only its ordinary occupied leaf;
        // opening Retry checks but does not rename or append any journal.
        fs::remove_file(&occupied).unwrap();
        let retry = result.retry.unwrap();
        assert_eq!(retry.count(), 1);
        let reviewed = retry.prepare().unwrap();
        assert_eq!(reviewed.count(), 1);
        assert_eq!(
            reviewed.reviewed_pairs().collect::<Vec<_>>(),
            [("first.txt", "first-new.txt")]
        );
        assert!(source.is_file());
        assert!(!occupied.exists());
        assert_eq!(journals(home.path()), paths);
        assert_eq!(fs::read(&paths[0]).unwrap(), receipt);

        let applied = reviewed.apply().unwrap();
        assert!(applied.warning.is_none());
        assert_eq!(applied.rows[0].kind, ResultKind::Renamed);
        assert_eq!(applied.rows.len(), 1);
        assert_eq!(fs::read(&occupied).unwrap(), b"one");
        assert!(!source.exists());
        use std::os::unix::fs::MetadataExt;
        let moved = fs::metadata(&occupied).unwrap();
        assert_eq!((original.dev(), original.ino()), (moved.dev(), moved.ino()));
        assert_eq!(journals(home.path()).len(), 2);
    }

    #[test]
    fn expired_replaced_or_still_occupied_retry_does_not_make_a_review() {
        for refusal in ["expired", "replaced", "occupied"] {
            let (home, folder) = fixture();
            let occupied = folder.join("first-new.txt");
            let result = review(home.path(), &folder, draft())
                .unwrap()
                .apply_inner(true, |idx| {
                    if idx == 0 {
                        make_late_occupant(&occupied)
                    }
                })
                .unwrap();
            let mut offer = result.retry.unwrap();
            let receipts = journals(home.path());
            assert_eq!(receipts.len(), 1);
            let baseline = fs::read(&receipts[0]).unwrap();
            if refusal != "occupied" {
                fs::remove_file(&occupied).unwrap();
            }
            if refusal == "expired" {
                offer.issued -= REVIEW_TTL;
            }
            if refusal == "replaced" {
                fs::rename(folder.join("first.txt"), folder.join("old-held.txt")).unwrap();
                fs::write(folder.join("first.txt"), b"one").unwrap();
            }
            assert!(
                offer.prepare().is_err(),
                "unexpected Retry review for {refusal}"
            );
            assert!(folder.join("first.txt").is_file());
            assert_eq!(fs::read(folder.join("second-new.txt")).unwrap(), b"two");
            assert_eq!(journals(home.path()), receipts);
            assert_eq!(fs::read(&receipts[0]).unwrap(), baseline);
        }
    }

    #[test]
    fn already_failed_after_intent_or_ordinary_apply_cannot_grant_retry() {
        let (home, folder) = fixture();
        let occupied = folder.join("first-new.txt");
        let result = review(home.path(), &folder, draft())
            .unwrap()
            .apply_inner(false, |ordinal| {
                if ordinal == 0 {
                    make_late_occupant(&occupied);
                }
            })
            .unwrap();
        assert!(result.retry.is_none());
        assert!(matches!(
            result.outcome.rows[0].kind,
            ResultKind::Refused(_)
        ));
        assert_eq!(result.outcome.rows[1].kind, ResultKind::Renamed);
        let receipt = fs::read_to_string(&journals(home.path())[0]).unwrap();
        assert!(receipt.contains(r#""event":"failed""#));
        assert!(
            receipt
                .lines()
                .last()
                .unwrap()
                .contains(r#""event":"finish""#)
        );
        assert_eq!(fs::read(&occupied).unwrap(), b"inert late occupant");
    }

    #[test]
    fn retry_cap_discards_the_entire_offer_instead_of_silently_truncating_it() {
        let (home, folder) = fixture();
        let names = (0..MAX_RETRY_ROWS + 1)
            .map(|ordinal| {
                (
                    format!("input-{ordinal}.txt"),
                    format!("output-{ordinal}.txt"),
                )
            })
            .collect::<Vec<_>>();
        for (before, _) in &names {
            fs::write(folder.join(before), b"synthetic original").unwrap();
        }
        let result = review(home.path(), &folder, names.clone())
            .unwrap()
            .apply_inner(true, |ordinal| {
                make_late_occupant(&folder.join(&names[ordinal].1))
            })
            .unwrap();
        assert!(result.outcome.warning.is_none());
        assert!(result.retry.is_none());
        for (row, (before, after)) in result.outcome.rows.iter().zip(&names) {
            assert!(matches!(row.kind, ResultKind::Refused(_)));
            assert_eq!(
                fs::read(folder.join(before)).unwrap(),
                b"synthetic original"
            );
            assert_eq!(
                fs::read(folder.join(after)).unwrap(),
                b"inert late occupant"
            );
        }
        let receipt = fs::read_to_string(&journals(home.path())[0]).unwrap();
        assert_eq!(receipt.lines().count(), 2);
        assert!(
            receipt
                .lines()
                .last()
                .unwrap()
                .contains(r#""event":"finish""#)
        );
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
