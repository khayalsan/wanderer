//! Read-only preflight for the ordinary-file pane transfer offered by 1.5.
//! This has no group executor, publication, clipboard, or UI action.
use crate::{
    copy_review::{self, CopyReviewRow, ReviewedCopy},
    file_action_request::Action,
    navigation::{Kind, Row},
    panes::{GroupTransferOrigin, Panes},
};
use std::path::{Path, PathBuf};

const STALE: &str = "The pane or file selection changed. Review the transfer again.";

/// Keeps the exact pane presentation witness and the checked source/folder
/// handles together. It is deliberately not an operation plan.
pub struct ReviewedGroupTransfer {
    origin: GroupTransferOrigin,
    action: Action,
    source: PathBuf,
    destination: PathBuf,
    rows: Vec<Row>,
    checked: ReviewedCopy,
}

fn nomination(
    panes: &Panes,
    origin: &GroupTransferOrigin,
) -> Result<(PathBuf, PathBuf, Vec<Row>), String> {
    let (source, destination, rows) = panes.group_transfer_rows(origin).ok_or(STALE)?;
    if !(2..=8).contains(&rows.len())
        || rows.iter().any(|row| {
            row.kind != Kind::File
                || row.path != source.join(&row.name)
                || row.path.parent() != Some(source.as_path())
        })
    {
        return Err(STALE.into());
    }
    Ok((source, destination, rows))
}

/// Inspect every selected ordinary file and the exact other-pane folder.
/// Copy and Move share this advisory gate; neither can execute from it.
pub fn review(
    home: &Path,
    panes: &Panes,
    origin: GroupTransferOrigin,
    action: Action,
) -> Result<ReviewedGroupTransfer, String> {
    let (source, destination, rows) = nomination(panes, &origin)?;
    let names: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
    let checked = copy_review::prepare(home, &source, &destination, &names)?;
    checked.require_same_mount()?;
    if checked.rows().len() != rows.len()
        || checked.rows().iter().zip(&rows).enumerate().any(|(index, (item, row))| {
            item.source != row.path
                || item.destination != destination.join(&row.name)
                || !checked.matches_listed_source(index, row.size, row.modified)
        })
    {
        return Err(STALE.into());
    }
    let reviewed = ReviewedGroupTransfer { origin, action, source, destination, rows, checked };
    reviewed.verify_current(panes)?;
    Ok(reviewed)
}

impl ReviewedGroupTransfer {
    pub fn action(&self) -> Action { self.action }
    pub fn rows(&self) -> &[CopyReviewRow] { self.checked.rows() }
    pub fn total_bytes(&self) -> u64 { self.checked.total_bytes() }

    /// Recheck the original pane cohort before and after all held-handle and
    /// no-replace observations. A later writer still needs native no-replace.
    pub fn verify_current(&self, panes: &Panes) -> Result<(), String> {
        let check_panes = || {
            let (source, destination, rows) = nomination(panes, &self.origin)?;
            if source != self.source || destination != self.destination || rows != self.rows {
                return Err(STALE.into());
            }
            Ok(())
        };
        check_panes()?;
        self.checked.require_same_mount()?;
        self.checked.revalidate()?;
        check_panes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{panes::PaneId, workspace::{Intent, SelectionEdit}};
    use std::fs;

    struct Fixture {
        root: tempfile::TempDir,
        from: PathBuf,
        to: PathBuf,
        panes: Panes,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let from = root.path().join("From");
            let to = root.path().join("To");
            fs::create_dir(&from).unwrap();
            fs::create_dir(&to).unwrap();
            fs::write(from.join("a.txt"), b"first").unwrap();
            fs::write(from.join("b.txt"), b"second").unwrap();
            fs::create_dir(from.join("Sub")).unwrap();
            let mut panes = Panes::new();
            let source = crate::navigation::read_location(root.path(), &from).unwrap();
            let read = panes.begin(PaneId::Primary, source.path.clone(), Intent::Open).unwrap();
            assert!(panes.finish(read, Ok(source)));
            let peer = panes.open_split();
            let destination = crate::navigation::read_location(root.path(), &to).unwrap();
            let read = panes.begin(peer, destination.path.clone(), Intent::Open).unwrap();
            assert!(panes.finish(read, Ok(destination)));
            let view = panes.visual_selection_origin(PaneId::Primary).unwrap();
            assert!(panes.edit_visual_selection(&view, &from.join("a.txt"), SelectionEdit::Replace));
            assert!(panes.edit_visual_selection(&view, &from.join("b.txt"), SelectionEdit::Toggle));
            Self { root, from, to, panes }
        }

        fn review(&self, action: Action) -> ReviewedGroupTransfer {
            let origin = self.panes.group_transfer_origin().unwrap();
            review(self.root.path(), &self.panes, origin, action).unwrap()
        }
    }

    #[test]
    fn both_actions_review_the_exact_group_without_copying_or_moving() {
        let fixture = Fixture::new();
        for action in [Action::Copy, Action::Move] {
            let checked = fixture.review(action);
            assert_eq!(checked.action(), action);
            assert_eq!(checked.total_bytes(), 11);
            assert_eq!(checked.rows().len(), 2);
            assert!(checked.rows().iter().all(|row| {
                row.source.parent() == Some(fixture.from.as_path())
                    && row.destination.parent() == Some(fixture.to.as_path())
            }));
            checked.verify_current(&fixture.panes).unwrap();
            assert_eq!(fs::read_dir(&fixture.to).unwrap().count(), 0);
        }
        assert_eq!(fs::read(fixture.from.join("a.txt")).unwrap(), b"first");
        assert_eq!(fs::read(fixture.from.join("b.txt")).unwrap(), b"second");
    }

    #[test]
    fn selection_and_peer_refresh_invalidate_the_original_receipt() {
        let mut fixture = Fixture::new();
        let checked = fixture.review(Action::Move);
        let view = fixture.panes.visual_selection_origin(PaneId::Primary).unwrap();
        assert!(fixture.panes.edit_visual_selection(&view, &fixture.from.join("b.txt"), SelectionEdit::Toggle));
        assert!(checked.verify_current(&fixture.panes).is_err());
        let view = fixture.panes.visual_selection_origin(PaneId::Primary).unwrap();
        assert!(fixture.panes.edit_visual_selection(&view, &fixture.from.join("b.txt"), SelectionEdit::Toggle));
        assert!(checked.verify_current(&fixture.panes).is_err());

        let fresh = fixture.review(Action::Copy);
        let peer = fixture.panes.other_id().unwrap();
        let read = fixture.panes.begin(peer, fixture.to.clone(), Intent::Refresh).unwrap();
        assert!(fresh.verify_current(&fixture.panes).is_err());
        let destination = crate::navigation::read_location(fixture.root.path(), &fixture.to).unwrap();
        assert!(fixture.panes.finish(read, Ok(destination)));
        assert!(fresh.verify_current(&fixture.panes).is_err());
    }

    #[test]
    fn changed_size_or_modified_time_since_listing_refuses_group_review() {
        use std::{fs::FileTimes, time::Duration};

        for change_size in [true, false] {
            let fixture = Fixture::new();
            let source = fixture.from.join("b.txt");
            if change_size {
                fs::write(&source, b"longer file").unwrap();
            } else {
                let file = fs::File::options().write(true).open(&source).unwrap();
                let previous = file.metadata().unwrap().modified().unwrap();
                file.set_times(FileTimes::new().set_modified(previous + Duration::from_secs(5)))
                    .unwrap();
                assert_eq!(file.metadata().unwrap().len(), b"second".len() as u64);
            }
            let origin = fixture.panes.group_transfer_origin().unwrap();
            let result = review(fixture.root.path(), &fixture.panes, origin, Action::Copy);
            assert_eq!(result.err().as_deref(), Some(STALE));
            assert_eq!(fs::read_dir(&fixture.to).unwrap().count(), 0);
        }
    }

    #[test]
    fn late_collision_refuses_the_whole_review_without_replacement() {
        let fixture = Fixture::new();
        let checked = fixture.review(Action::Move);
        fs::write(fixture.to.join("b.txt"), b"existing").unwrap();
        assert!(checked.verify_current(&fixture.panes).unwrap_err().contains("already exists"));
        assert_eq!(fs::read(fixture.to.join("b.txt")).unwrap(), b"existing");
        assert_eq!(fs::read(fixture.from.join("b.txt")).unwrap(), b"second");
    }

    #[test]
    fn mixed_selection_or_missing_peer_cannot_become_a_file_subset() {
        let mut fixture = Fixture::new();
        let view = fixture.panes.visual_selection_origin(PaneId::Primary).unwrap();
        assert!(fixture.panes.edit_visual_selection(&view, &fixture.from.join("Sub"), SelectionEdit::Toggle));
        assert!(fixture.panes.group_transfer_origin().is_none());
        assert!(fixture.panes.edit_visual_selection(&view, &fixture.from.join("Sub"), SelectionEdit::Toggle));
        assert!(fixture.panes.group_transfer_origin().is_some());
        fixture.panes.close_split();
        assert!(fixture.panes.group_transfer_origin().is_none());
    }
}
