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
    fs::{File, Metadata},
    io::Error,
    mem::MaybeUninit,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod single_draft;
pub use single_draft::{SingleRenameDraft, SingleRenameReview, SingleRenameReviewRefusal};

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
    single: Option<single_draft::SingleGuard>,
}

pub use crate::batch_rename::{Outcome, ResultKind, ResultRow};

/// Separate in-memory result of the explicitly opted-in batch path. The
/// display outcome and persistent journal cannot reconstruct a recovery offer.
pub struct BatchWithRecovery {
    pub outcome: Outcome,
    pub retry: Option<RetryOffer>,
    pub undo: Option<UndoOffer>,
}

/// Single ordinary file, original live post-rename descriptor and the
/// original locked, warning-free journal. Never recreated from history.
pub struct UndoOffer {
    folder: LocalFolder,
    folder_identity: Identity,
    item: Item,
    post_rename: Revision,
    ledger: UndoLedger,
    issued: Instant,
}

pub struct ReviewedUndo(UndoOffer);

#[derive(Debug, PartialEq, Eq)]
pub enum UndoOutcome {
    Restored { from: String, to: String },
    Refused(String),
    Unverified,
}

#[derive(Eq, PartialEq)]
struct JournalStamp {
    device: u64,
    inode: u64,
    bytes: u64,
    changed: (i64, i64),
    modified: (i64, i64),
}

impl JournalStamp {
    fn of(meta: &Metadata) -> Self {
        Self {
            device: meta.dev(),
            inode: meta.ino(),
            bytes: meta.len(),
            changed: (meta.ctime(), meta.ctime_nsec()),
            modified: (meta.mtime(), meta.mtime_nsec()),
        }
    }
}

struct UndoLedger {
    journal: Journal,
    file: File,
    parent: File,
    parent_path: PathBuf,
    leaf: String,
    stamp: JournalStamp,
}

impl UndoLedger {
    fn seal(journal: Journal, file: File, home: &Path, leaf: String) -> Result<Self, String> {
        let parent_path = home.join(".wanderer-batch-receipts");
        let parent = crate::workspace_paths_linux::directory(&parent_path)?;
        let stamp = JournalStamp::of(&file.metadata().map_err(|_| "The batch receipt changed.")?);
        let sealed = Self {
            journal,
            file,
            parent,
            parent_path,
            leaf,
            stamp,
        };
        sealed.verify()?;
        Ok(sealed)
    }

    fn bound_stamp(&self) -> Result<JournalStamp, String> {
        let invalid = || "The original private batch receipt changed.".to_owned();
        let dir = self.parent.metadata().map_err(|_| invalid())?;
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        if !dir.is_dir() || dir.uid() != uid || dir.mode() & 0o077 != 0 {
            return Err(invalid());
        }
        crate::workspace_paths_linux::checked_path(&self.parent, &self.parent_path)?;
        let rebound = crate::workspace_paths_linux::directory(&self.parent_path)?;
        let active = rebound.metadata().map_err(|_| invalid())?;
        if (dir.dev(), dir.ino()) != (active.dev(), active.ino())
            || io::mount_id(&self.parent)? != io::mount_id(&rebound)?
        {
            return Err(invalid());
        }
        // An identity-only, descriptor-scoped O_PATH probe. The locked
        // original Journal remains the sole source of journal authority.
        let named = crate::editor_save_as::open_beneath(
            &self.parent,
            Path::new(&self.leaf),
            libc::O_PATH,
            0,
        )?;
        crate::workspace_paths_linux::checked_path(&self.file, &self.parent_path.join(&self.leaf))?;
        let current = self.file.metadata().map_err(|_| invalid())?;
        let visible = named.metadata().map_err(|_| invalid())?;
        if !current.is_file()
            || current.uid() != uid
            || current.mode() & 0o077 != 0
            || current.nlink() != 1
            || io::mount_id(&self.file)? != io::mount_id(&named)?
            || JournalStamp::of(&current) != JournalStamp::of(&visible)
        {
            return Err(invalid());
        }
        Ok(JournalStamp::of(&current))
    }

    fn verify(&self) -> Result<(), String> {
        if self.bound_stamp()? == self.stamp {
            Ok(())
        } else {
            Err("The original private batch receipt changed.".into())
        }
    }

    fn append(&mut self, event: Event) -> Result<(), String> {
        self.verify()?;
        self.journal.append(event)?;
        self.stamp = self.bound_stamp()?;
        Ok(())
    }
}

impl UndoOffer {
    fn check(&self) -> Result<(), String> {
        if self.issued.elapsed() >= REVIEW_TTL {
            return Err("This Undo offer expired.".into());
        }
        check_held_folder(&self.folder, &self.folder_identity)?;
        self.ledger.verify()?;
        let check_post_image = || -> Result<(), String> {
            let held = io::inspect(
                &self.item.held,
                &self.folder.identity().join(&self.item.after),
                self.folder.volume_root(),
                false,
            )?;
            let (_, named) = inspect_source(&self.folder, &self.item.after)?;
            if held == self.post_rename && named == self.post_rename {
                Ok(())
            } else {
                Err("The renamed file changed.".into())
            }
        };
        check_post_image()?;
        if !matches!(
            probe_exact_leaf(&self.folder, &self.item.before)?,
            EntryState::Vacant
        ) {
            return Err("The original name is now taken. Nothing was replaced.".into());
        }
        check_post_image()?;
        check_held_folder(&self.folder, &self.folder_identity)?;
        self.ledger.verify()?;
        if self.issued.elapsed() >= REVIEW_TTL {
            return Err("This Undo offer expired.".into());
        }
        Ok(())
    }

    /// A one-shot read-only review of the original exact post-image.
    pub fn prepare(self) -> Result<ReviewedUndo, String> {
        self.check()?;
        Ok(ReviewedUndo(self))
    }
}

impl ReviewedUndo {
    pub fn names(&self) -> (&str, &str) {
        (&self.0.item.after, &self.0.item.before)
    }

    pub fn apply(self) -> UndoOutcome {
        self.apply_inner(|| {}, || {})
    }

    fn apply_inner(
        self,
        before_restore: impl FnOnce(),
        after_restore: impl FnOnce(),
    ) -> UndoOutcome {
        let mut offer = self.0;
        if let Err(reason) = offer.check() {
            return UndoOutcome::Refused(reason);
        }
        // The offer exists only for an exact single-item journal.
        if offer.ledger.append(Event::UndoIntent { index: 0 }).is_err() {
            return UndoOutcome::Refused(
                "The Undo receipt could not be confirmed. No file was restored.".into(),
            );
        }
        before_restore();
        // Check again after the durable intent. A raced-in leaf can never be
        // replaced, even if it appears after this check.
        let restore = offer.check().and_then(|()| {
            io::rename_to_checked(
                &offer.folder,
                &offer.item.held,
                &offer.item.after,
                offer.folder.directory(),
                offer.folder.identity(),
                &offer.item.before,
                &offer.post_rename,
                &offer.folder_identity,
            )
        });
        if let Err(reason) = restore {
            // A failure returned by this worker precedes publication.
            let saved = offer.ledger.append(Event::UndoFailed {
                index: 0,
                reason: reason.clone(),
            });
            return UndoOutcome::Refused(if saved.is_ok() {
                reason
            } else {
                "Nothing was restored, but the Undo receipt needs review.".into()
            });
        }
        after_restore();
        let dir = offer.folder.directory();
        let restored = (|| -> Result<_, String> {
            io::sync_move(&offer.folder, dir)?;
            let current = io::inspect(
                &offer.item.held,
                &offer.folder.identity().join(&offer.item.before),
                offer.folder.volume_root(),
                false,
            )?;
            if !current.identity.same_object(&offer.post_rename.identity)
                || current.size != offer.post_rename.size
                || current.last_write != offer.post_rename.last_write
            {
                return Err("The restored entry could not be checked.".into());
            }
            io::verify_published_entry(
                dir,
                offer.folder.identity(),
                &offer.item.before,
                &offer.folder_identity,
                &current,
                false,
            )?;
            offer.ledger.append(Event::Undone {
                index: 0,
                source: current,
            })?;
            Ok(())
        })();
        if restored.is_ok() {
            UndoOutcome::Restored {
                from: offer.item.after,
                to: offer.item.before,
            }
        } else {
            UndoOutcome::Unverified
        }
    }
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
            single: None,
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
        single: None,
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

    /// Same checked worker with live, separate evidence for a pre-intent
    /// collision or a verified single-item rename and its original journal.
    pub fn apply_with_recovery(self) -> Result<BatchWithRecovery, String> {
        self.apply_inner(true, |_| {})
    }

    fn apply_inner(
        self,
        capture_recovery: bool,
        mut before_item: impl FnMut(usize),
    ) -> Result<BatchWithRecovery, String> {
        if self.reviewed.elapsed() > REVIEW_TTL {
            return Err("This review expired. Review the names again.".into());
        }
        if let Some(guard) = &self.single {
            let [item] = self.rows.as_slice() else {
                return Err("The reviewed rename does not contain exactly one file.".into());
            };
            if capture_recovery {
                return Err("This rename does not make an automatic recovery offer.".into());
            }
            guard.check(&self.folder, &self.folder_identity, item)?;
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
        let journal_leaf = format!("{id}.jsonl");
        let log_file = io::create_log_file_at(&self.home, &journal_leaf)?;
        log_file
            .try_lock()
            .map_err(|_| "Could not lock the new batch receipt.")?;
        let undo_file = (capture_recovery && self.rows.len() == 1)
            .then(|| log_file.try_clone().ok())
            .flatten();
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
        let mut undo_revision = None;
        for (ordinal, item) in self.rows.iter().enumerate() {
            let mut before_intent_collision = false;
            let kind = if outcome.warning.is_some() {
                ResultKind::NotAttempted
            } else {
                before_item(ordinal);
                let pre_intent = if capture_recovery {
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
                            Ok((kind, after)) => {
                                intent_index += 1;
                                if undo_file.is_some() {
                                    undo_revision = after;
                                }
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
        if outcome.warning.is_none()
            && self.rows.len() == 1
            && let (Some(file), Some(post_rename)) = (undo_file, undo_revision)
        {
            let undo = UndoLedger::seal(log, file, &self.home, journal_leaf)
                .ok()
                .and_then(|ledger| {
                    Some(UndoOffer {
                        folder: self.folder,
                        folder_identity: self.folder_identity,
                        item: self.rows.into_iter().next()?,
                        post_rename,
                        ledger,
                        issued: Instant::now(),
                    })
                });
            return Ok(BatchWithRecovery {
                outcome,
                retry: None,
                undo,
            });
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
        Ok(BatchWithRecovery {
            outcome,
            retry,
            undo: None,
        })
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
    ) -> Result<(ResultKind, Option<Revision>), (String, ResultKind)> {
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
        let move_result = if let Some(guard) = &self.single {
            io::rename_to_checked_guarded(
                &self.folder, &item.held, &item.before, dir, self.folder.identity(),
                &item.after, &item.revision, &self.folder_identity,
                || guard.check(&self.folder, &self.folder_identity, item),
            )
        } else {
            io::rename_to_checked(
                &self.folder, &item.held, &item.before, dir, self.folder.identity(),
                &item.after, &item.revision, &self.folder_identity,
            )
        };
        if let Err(reason) = move_result {
            log.append(Event::Failed {
                index,
                reason: reason.clone(),
            })
            .map_err(|warning| (warning, ResultKind::Refused(reason.clone())))?;
            return Ok((ResultKind::Refused(reason), None));
        }
        let uncertain = || {
            (
                "The renamed file could not be verified. Check the folder before retrying."
                    .to_owned(),
                ResultKind::Unverified,
            )
        };
        io::sync_move(&self.folder, dir).map_err(|_| uncertain())?;
        if let Some(guard) = &self.single {
            guard.check_parent(&self.folder, &self.folder_identity).map_err(|_| uncertain())?;
        }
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
            destination: after.clone(),
        })
        .map_err(|_| uncertain())?;
        Ok((ResultKind::Renamed, Some(after)))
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

    fn single_undo(home: &Path, folder: &Path) -> UndoOffer {
        let result = review(
            home,
            folder,
            vec![("first.txt".into(), "first-renamed.txt".into())],
        )
        .unwrap()
        .apply_with_recovery()
        .unwrap();
        assert_eq!(result.outcome.rows[0].kind, ResultKind::Renamed);
        assert!(result.outcome.warning.is_none());
        assert!(result.retry.is_none());
        result.undo.unwrap()
    }

    fn frame_kinds(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| {
                let frame: serde_json::Value = serde_json::from_str(line).unwrap();
                frame["operation"]["event"].as_str().unwrap().to_owned()
            })
            .collect()
    }

    #[test]
    fn single_undo_uses_same_journal_and_restores_the_reviewed_inode_only_on_apply() {
        let (home, folder) = fixture();
        let from = folder.join("first.txt");
        let to = folder.join("first-renamed.txt");
        let original = fs::metadata(&from).unwrap();
        let offer = single_undo(home.path(), &folder);
        let path = journals(home.path()).remove(0);
        let before = fs::read(&path).unwrap();
        let plan = offer.prepare().unwrap();
        assert_eq!(plan.names(), ("first-renamed.txt", "first.txt"));
        assert!(!from.exists() && to.is_file());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            plan.apply(),
            UndoOutcome::Restored {
                from: "first-renamed.txt".into(),
                to: "first.txt".into()
            }
        );
        assert!(!to.exists());
        assert_eq!(fs::read(&from).unwrap(), b"one");
        let restored = fs::metadata(&from).unwrap();
        assert_eq!(
            (restored.dev(), restored.ino()),
            (original.dev(), original.ino())
        );
        assert_eq!(fs::read(folder.join("second.txt")).unwrap(), b"two");
        assert_eq!(journals(home.path()), [path.clone()]);
        assert_eq!(
            frame_kinds(&path),
            ["begin", "intent", "moved", "finish", "undo_intent", "undone"]
        );
    }

    #[test]
    fn undo_refuses_expiry_changed_source_and_replaced_or_edited_journal() {
        for refusal in [
            "expiry",
            "source",
            "journal-replaced",
            "journal-edited",
            "occupied",
        ] {
            let (home, folder) = fixture();
            let mut offer = single_undo(home.path(), &folder);
            let path = journals(home.path()).remove(0);
            let target = folder.join("first-renamed.txt");
            match refusal {
                "expiry" => offer.issued -= REVIEW_TTL,
                "source" => {
                    fs::rename(&target, folder.join("old-held-file")).unwrap();
                    fs::write(&target, b"one").unwrap();
                }
                "journal-replaced" => {
                    let bytes = fs::read(&path).unwrap();
                    fs::rename(&path, path.with_extension("held")).unwrap();
                    fs::write(&path, bytes).unwrap();
                }
                "journal-edited" => {
                    use std::io::Write;
                    fs::OpenOptions::new()
                        .append(true)
                        .open(&path)
                        .unwrap()
                        .write_all(b" ")
                        .unwrap();
                }
                "occupied" => make_late_occupant(&folder.join("first.txt")),
                _ => unreachable!(),
            }
            let before = fs::read(&path).unwrap();
            assert!(
                offer.prepare().is_err(),
                "unexpected Undo review for {refusal}"
            );
            assert_eq!(fs::read(&path).unwrap(), before);
            assert_eq!(fs::read(&target).unwrap(), b"one");
        }
    }

    #[test]
    fn raced_original_name_after_undo_intent_is_never_replaced() {
        let (home, folder) = fixture();
        let plan = single_undo(home.path(), &folder).prepare().unwrap();
        let from = folder.join("first.txt");
        let result = plan.apply_inner(
            || make_late_occupant(&from),
            || panic!("restored over occupant"),
        );
        assert!(matches!(result, UndoOutcome::Refused(_)));
        assert_eq!(fs::read(&from).unwrap(), b"inert late occupant");
        assert_eq!(fs::read(folder.join("first-renamed.txt")).unwrap(), b"one");
        assert_eq!(
            frame_kinds(&journals(home.path())[0]),
            [
                "begin",
                "intent",
                "moved",
                "finish",
                "undo_intent",
                "undo_failed"
            ]
        );
    }

    #[test]
    fn moved_post_image_with_lost_original_receipt_is_uncertain_not_rerun() {
        let (home, folder) = fixture();
        let plan = single_undo(home.path(), &folder).prepare().unwrap();
        let path = journals(home.path()).remove(0);
        let displaced = path.with_extension("displaced");
        let result = plan.apply_inner(|| {}, || fs::rename(&path, &displaced).unwrap());
        assert_eq!(result, UndoOutcome::Unverified);
        assert!(!path.exists());
        assert_eq!(fs::read(folder.join("first.txt")).unwrap(), b"one");
        assert!(!folder.join("first-renamed.txt").exists());
        assert_eq!(
            frame_kinds(&displaced),
            ["begin", "intent", "moved", "finish", "undo_intent"]
        );
    }

    #[test]
    fn ordinary_apply_or_successful_two_file_batch_does_not_offer_single_undo() {
        let (home, folder) = fixture();
        let batch = review(home.path(), &folder, draft())
            .unwrap()
            .apply_with_recovery()
            .unwrap();
        assert!(batch.undo.is_none());
        assert!(batch.retry.is_none());
        assert_eq!(
            batch
                .outcome
                .rows
                .iter()
                .filter(|r| r.kind == ResultKind::Renamed)
                .count(),
            2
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
