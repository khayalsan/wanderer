//! Native Windows batch review and apply.
//! Not exposed by the UI until the Windows apply smoke runs on a real desktop.
use crate::{
    batch_rename::{MAX_FILES, Outcome, ResultKind, ResultRow},
    operation_journal::{Event, Identity, Journal, MoveIntent, Revision},
    operation_windows_handles as handles,
    windows_batch_child::create_private_batch_child,
    workspace_paths_windows::{self, LocalFolder},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::File,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_PATH_BYTES: usize = 2048;
const REVIEW_TTL: Duration = Duration::from_secs(300);
static NEXT_RECEIPT: AtomicU64 = AtomicU64::new(1);

struct Row {
    before: String,
    after: String,
    revision: Revision,
}

pub struct Review {
    folder: PathBuf,
    identity: Identity,
    rows: Vec<Row>,
    reviewed: Instant,
}

fn open_review_folder(path: &Path) -> Result<LocalFolder, String> {
    let folder = workspace_paths_windows::local_scope(path)?;
    if folder.identity() != path {
        return Err("The checked folder no longer matches the selected path.".into());
    }
    folder.verify_drive_mapping()?;
    Ok(folder)
}

fn read_row(folder: &LocalFolder, name: &str) -> Result<(File, Revision), String> {
    let path = folder.io_path().join(name);
    let file = handles::open_exact(&path, false, false)?;
    let observation = handles::inspect(&file, &path, folder.volume_root(), false)?;
    Ok((file, observation))
}

pub fn review(folder: &Path, proposals: Vec<(String, String)>) -> Result<Review, String> {
    if proposals.is_empty() || proposals.len() > MAX_FILES {
        return Err("Review 1 to 256 changed filenames.".into());
    }
    let checked = open_review_folder(folder)?;
    let identity = handles::folder_id(&checked)?;
    let mut names = HashSet::new();
    let mut targets = HashSet::new();
    let mut held = Vec::with_capacity(proposals.len());
    let mut rows = Vec::with_capacity(proposals.len());
    for (before, after) in proposals {
        handles::checked_name(&before)?;
        handles::checked_name(&after)?;
        if before.to_lowercase() == after.to_lowercase()
            || !names.insert(before.to_lowercase())
            || !targets.insert(after.to_lowercase())
        {
            return Err(
                "Choose distinct sources and destinations without case-only changes.".into(),
            );
        }
        if checked.identity().join(&before).as_os_str().len() > MAX_PATH_BYTES
            || checked.identity().join(&after).as_os_str().len() > MAX_PATH_BYTES
        {
            return Err("A rename path is too long.".into());
        }
        let (file, revision) = read_row(&checked, &before)?;
        if !revision.identity.same_volume(&identity) {
            return Err("The source is no longer on the reviewed volume.".into());
        }
        handles::requires_vacant(&checked.io_path(), &after)?;
        held.push(file);
        rows.push(Row {
            before,
            after,
            revision,
        });
    }
    if names.iter().any(|name| targets.contains(name)) {
        return Err(
            "Swaps and changes into another selected file’s name are not supported.".into(),
        );
    }
    checked.verify_drive_mapping()?;
    drop(held);
    Ok(Review {
        folder: folder.to_owned(),
        identity,
        rows,
        reviewed: Instant::now(),
    })
}

impl Review {
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// A read-only recheck for diagnostics and preview. An executor must
    /// independently obtain move handles and compare these same revisions.
    pub fn verify_current(&self) -> Result<(), String> {
        if self.reviewed.elapsed() > REVIEW_TTL {
            return Err("This review expired. Review the names again.".into());
        }
        let folder = open_review_folder(&self.folder)?;
        if !handles::folder_id(&folder)?.same_object(&self.identity) {
            return Err("The reviewed folder changed.".into());
        }
        let mut held = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let (file, revision) = read_row(&folder, &row.before)?;
            if revision != row.revision {
                return Err(format!("“{}” changed after review.", row.before));
            }
            handles::requires_vacant(&folder.io_path(), &row.after)?;
            held.push(file);
        }
        folder.verify_drive_mapping()?;
        drop(held);
        Ok(())
    }
}

fn journal_file(profile_path: &Path, name: &str) -> Result<File, String> {
    let parent = profile_path
        .parent()
        .ok_or("The profile folder is unavailable.")?;
    let leaf = handles::file_name(profile_path)?;
    let anchor = workspace_paths_windows::local_scope(parent)?;
    let existing;
    let new;
    let directory =
        match workspace_paths_windows::local_scope_for_publication(profile_path, profile_path) {
            Ok(folder) => {
                if !anchor.same_volume(&folder) || folder.io_path() != anchor.io_path().join(leaf) {
                    return Err("The profile folder could not be verified.".into());
                }
                existing = folder;
                existing.directory()
            }
            Err(_) => {
                // No public, temporary, symlinked, existing-file, or path-reopen fallback.
                new = create_private_batch_child(anchor.directory(), leaf, true)?;
                handles::inspect(
                    &new,
                    &anchor.io_path().join(leaf),
                    anchor.volume_root(),
                    true,
                )?;
                &new
            }
        };
    // FILE_CREATE, exclusive sharing, protected owner/SYSTEM DACL, and write-through
    // all come from the existing Windows native transfer primitive.
    create_private_batch_child(directory, name, false)
}

impl Review {
    /// Intended for an explicit confirmed apply only. This is not wired to
    /// the GPUI Windows UI until the native fail-closed cases pass.
    pub fn apply(self, home: &Path) -> Result<Outcome, String> {
        let profile =
            crate::profile::directory(Some(home)).ok_or("The profile folder is unavailable.")?;
        self.apply_in(&profile)
    }

    fn apply_in(self, profile: &Path) -> Result<Outcome, String> {
        if self.reviewed.elapsed() > REVIEW_TTL {
            return Err("This review expired. Review the names again.".into());
        }
        // Keep every source and all ancestors held from preflight through
        // apply. Only the exact checked destination directory shares write.
        let folder =
            workspace_paths_windows::local_scope_for_publication(&self.folder, &self.folder)?;
        if folder.identity() != self.folder
            || !handles::folder_id(&folder)?.same_object(&self.identity)
        {
            return Err("The reviewed folder changed.".into());
        }
        let mut sources = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let path = folder.io_path().join(&row.before);
            let file = handles::open_exact(&path, true, false)?;
            if handles::inspect(&file, &path, folder.volume_root(), false)? != row.revision {
                return Err(format!(
                    "“{}” changed after review. No files were renamed.",
                    row.before
                ));
            }
            handles::requires_vacant(&folder.io_path(), &row.after)?;
            sources.push(file);
        }
        folder.verify_drive_mapping()?;
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "The system time is unavailable.")?
            .as_nanos();
        let nonce = NEXT_RECEIPT.fetch_add(1, Ordering::Relaxed);
        let id = format!("gpui-rename-{}-{time:x}-{nonce:x}", std::process::id());
        let log = journal_file(profile, &format!("{id}.jsonl"))?;
        let digest: String = Sha256::digest(id.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut journal = Journal::begin(log, digest, self.rows.len() as u32)?;
        let mut result = Outcome {
            rows: Vec::with_capacity(self.rows.len()),
            warning: None,
        };
        for (index, (row, file)) in self.rows.iter().zip(&sources).enumerate() {
            let kind = if result.warning.is_some() {
                ResultKind::NotAttempted
            } else {
                match self.apply_one(&folder, row, file, index as u32, &mut journal) {
                    Ok(kind) => kind,
                    Err((warning, kind)) => {
                        result.warning = Some(warning);
                        kind
                    }
                }
            };
            result.rows.push(ResultRow {
                before: row.before.clone(),
                after: row.after.clone(),
                kind,
            });
        }
        if result.warning.is_none() {
            if let Err(warning) = journal.append(Event::Finish) {
                result.warning = Some(warning);
            }
        }
        Ok(result)
    }

    fn apply_one(
        &self,
        folder: &LocalFolder,
        row: &Row,
        file: &File,
        index: u32,
        journal: &mut Journal,
    ) -> Result<ResultKind, (String, ResultKind)> {
        let native = folder.io_path();
        let source = native.join(&row.before);
        let checked = folder.verify_drive_mapping().and_then(|_| {
            let actual = handles::inspect(file, &source, folder.volume_root(), false)?;
            if actual != row.revision {
                return Err("The file changed after review.".into());
            }
            Ok(())
        });
        if let Err(reason) = checked {
            return Err((reason.clone(), ResultKind::Refused(reason)));
        }
        journal
            .append(Event::Intent {
                index,
                item: MoveIntent {
                    source: row.revision.clone(),
                    source_parent: self.identity.clone(),
                    destination_parent: self.identity.clone(),
                    source_display: self.folder.join(&row.before).to_string_lossy().into_owned(),
                    destination_display: self
                        .folder
                        .join(&row.after)
                        .to_string_lossy()
                        .into_owned(),
                },
            })
            .map_err(|warning| (warning, ResultKind::NotAttempted))?;
        if let Err(reason) = handles::rename(file, folder.directory(), &row.after) {
            journal
                .append(Event::Failed {
                    index,
                    reason: reason.clone(),
                })
                .map_err(|warning| (warning, ResultKind::Refused(reason.clone())))?;
            return Ok(ResultKind::Refused(reason));
        }
        let uncertain = || {
            (
                "The renamed file could not be verified. Check the folder before retrying.".into(),
                ResultKind::Unverified,
            )
        };
        folder.verify_drive_mapping().map_err(|_| uncertain())?;
        let after = handles::inspect(file, &native.join(&row.after), folder.volume_root(), false)
            .map_err(|_| uncertain())?;
        if !after.identity.same_object(&row.revision.identity)
            || after.size != row.revision.size
            || after.last_write != row.revision.last_write
        {
            return Err(uncertain());
        }
        journal
            .append(Event::Moved {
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
    use std::fs;

    #[test]
    fn review_is_read_only_and_refuses_a_changed_source_or_occupied_target() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(fixture.path()).unwrap();
        let source = root.join("notes.txt");
        let target = root.join("notes-new.txt");
        fs::write(&source, b"synthetic").unwrap();
        let draft = || vec![("notes.txt".to_owned(), "notes-new.txt".to_owned())];
        let reviewed = review(&root, draft()).unwrap();
        assert_eq!(reviewed.count(), 1);
        reviewed.verify_current().unwrap();
        assert!(!target.exists());
        fs::write(&target, b"existing").unwrap();
        assert!(reviewed.verify_current().is_err());
        assert_eq!(fs::read(&target).unwrap(), b"existing");
        fs::remove_file(&target).unwrap();
        fs::rename(&source, root.join("notes-old.txt")).unwrap();
        fs::write(&source, b"synthetic").unwrap();
        assert!(reviewed.verify_current().is_err());
        assert_eq!(fs::read(&source).unwrap(), b"synthetic");
        assert!(!target.exists());
    }

    #[test]
    fn applies_native_rename_and_writes_receipts_only_after_preflight() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(fixture.path()).unwrap();
        let source = root.join("notes.txt");
        let target = root.join("notes-new.txt");
        let profile = root.join("Private receipts");
        fs::write(&source, b"synthetic").unwrap();
        let draft = || vec![("notes.txt".to_owned(), "notes-new.txt".to_owned())];
        let reviewed = review(&root, draft()).unwrap();
        fs::write(&target, b"keep").unwrap();
        assert!(reviewed.apply_in(&profile).is_err());
        assert!(!profile.exists());
        assert_eq!(fs::read(&source).unwrap(), b"synthetic");
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        fs::remove_file(&target).unwrap();
        let outcome = review(&root, draft()).unwrap().apply_in(&profile).unwrap();
        assert!(outcome.warning.is_none(), "{:?}", outcome.warning);
        assert_eq!(outcome.rows[0].kind, ResultKind::Renamed);
        assert!(!source.exists());
        assert_eq!(fs::read(target).unwrap(), b"synthetic");
        let receipt = fs::read_dir(profile)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let body = fs::read_to_string(receipt).unwrap();
        assert_eq!(body.lines().count(), 4);
        assert!(body.lines().last().unwrap().contains(r#""event":"finish""#));
    }

    #[test]
    fn refuses_hard_links_and_nonordinary_names() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(fixture.path()).unwrap();
        fs::write(root.join("notes.txt"), b"synthetic").unwrap();
        fs::hard_link(root.join("notes.txt"), root.join("by-link.txt")).unwrap();
        for pair in [
            ("notes.txt", "alt.txt"),
            ("notes.txt", "CON.txt"),
            ("by-link.txt", "another.txt"),
            ("notes.txt", "alternate:stream"),
            ("notes.txt", "NOTES.txt"),
        ] {
            assert!(review(&root, vec![(pair.0.into(), pair.1.into())]).is_err());
        }
    }
}
