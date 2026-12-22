//! Pure presentation proposal for one completed manual folder-size group.
//! No listing, filesystem, selection, mutation, or scheduling originates here.
use crate::{
    folder_view::{FolderView, Sort, natural_cmp},
    navigation::{Kind, Location},
    pane_sizes::{self, Plan},
};
use std::{cmp::Ordering, collections::BTreeSet, ffi::OsStr, sync::Arc};

const MAX_CAPTION_BYTES: usize = 4_096;

/// Only complete observations can provide comparative size. The three other
/// outcomes are equally unknown for ordering, irrespective of displayed data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Complete(u128),
    Partial,
    Unavailable,
    NotAttempted,
}

/// An already received observation for the exact native name in the plan.
/// It is a sortable presentation value, not a filesystem identity or proof.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observation<'a> {
    pub child: &'a OsStr,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejected {
    NotSizeSort,
    InvalidProjection(pane_sizes::Rejected),
    PlanMismatch,
    ObservationMismatch,
    DuplicatePublicSlot,
    DuplicateFolder,
    InvalidCaption,
}

/// Holds the exact supplied immutable basis until the caller takes the order.
/// Rechecking these pointers is necessary, but cannot establish uninterrupted
/// pane/tab activation. A future committer must separately validate its
/// original pane lifetime, activation/navigation receipt and interaction.
pub struct MeasuredOrder {
    location: Arc<Location>,
    public: Arc<[usize]>,
    view: FolderView,
    proposed: Vec<usize>,
}

impl MeasuredOrder {
    /// Consume the proposal against the same supplied listing, public order,
    /// and view. Equal replacement data is not the same snapshot. This
    /// never installs an order or grants a selection/action receipt.
    pub fn into_order_if_basis(
        self,
        current_location: &Arc<Location>,
        current_public: &Arc<[usize]>,
        current_view: FolderView,
    ) -> Option<Vec<usize>> {
        (self.view == current_view
            && Arc::ptr_eq(&self.location, current_location)
            && Arc::ptr_eq(&self.public, current_public))
        .then_some(self.proposed)
    }
}

fn compare_sizes(left: Outcome, right: Outcome, descending: bool) -> Ordering {
    match (left, right) {
        (Outcome::Complete(left), Outcome::Complete(right)) if descending => right.cmp(&left),
        (Outcome::Complete(left), Outcome::Complete(right)) => left.cmp(&right),
        (Outcome::Complete(_), _) => Ordering::Less,
        (_, Outcome::Complete(_)) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

/// Propose an ordering only for the public folder slots already present in
/// this exact Size projection. Nonfolder slots stay fixed. Hidden display
/// rows are neither inspected nor projected; do not pass display order here.
/// Require a full response in the same native name order as the supplied
/// group plan, even when some entries have no comparable observation.
/// The caller supplies the listing and order captured when the worker was
/// dispatched; never substitute a new listing just because its names match.
/// This pure check cannot authenticate a worker response or detect pane
/// reactivation on its own.
pub fn propose(
    location: Arc<Location>,
    public: Arc<[usize]>,
    view: FolderView,
    completed_plan: &Plan,
    observations: &[Observation<'_>],
) -> Result<MeasuredOrder, Rejected> {
    if view.sort != Sort::Size {
        return Err(Rejected::NotSizeSort);
    }
    if location.path.as_os_str() != completed_plan.parent_hint().as_os_str() {
        return Err(Rejected::PlanMismatch);
    }
    let from_view = pane_sizes::project(&location.path, &location.rows, &public)
        .map_err(Rejected::InvalidProjection)?;
    if !from_view.child_hints().eq(completed_plan.child_hints()) {
        return Err(Rejected::PlanMismatch);
    }
    if !from_view
        .child_hints()
        .eq(observations.iter().map(|entry| entry.child))
    {
        return Err(Rejected::ObservationMismatch);
    }

    let mut seen_slots = BTreeSet::new();
    let mut seen_names = BTreeSet::new();
    let mut folder_positions = Vec::with_capacity(observations.len());
    let mut folders = Vec::with_capacity(observations.len());
    for (position, &slot) in public.iter().enumerate() {
        if !seen_slots.insert(slot) {
            return Err(Rejected::DuplicatePublicSlot);
        }
        let row = &location.rows[slot]; // All projected slots validated above.
        if row.kind != Kind::Folder {
            continue;
        }
        let child = row.path.file_name().ok_or(Rejected::PlanMismatch)?;
        if !seen_names.insert(child) {
            return Err(Rejected::DuplicateFolder);
        }
        if row.name.len() > MAX_CAPTION_BYTES {
            return Err(Rejected::InvalidCaption);
        }
        let observed = observations
            .get(folders.len())
            .filter(|entry| entry.child == child)
            .ok_or(Rejected::ObservationMismatch)?;
        folder_positions.push(position);
        folders.push((slot, row.name.to_lowercase(), observed.outcome));
    }

    folders.sort_unstable_by(|(a, a_name, a_size), (b, b_name, b_size)| {
        compare_sizes(*a_size, *b_size, view.descending)
            .then_with(|| natural_cmp(a_name, b_name))
            .then_with(|| location.rows[*a].path.cmp(&location.rows[*b].path))
            .then_with(|| a.cmp(b))
    });
    let mut proposed = public.to_vec();
    for (position, (slot, _, _)) in folder_positions.into_iter().zip(folders) {
        proposed[position] = slot;
    }
    Ok(MeasuredOrder {
        location,
        public,
        view,
        proposed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        folder_view::{Filter, Layout},
        navigation::Row,
    };
    use std::path::{Path, PathBuf};

    fn folder_path() -> PathBuf {
        if cfg!(target_os = "windows") {
            r"C:\fixtures\measured".into()
        } else {
            "/fixtures/measured".into()
        }
    }

    fn row(parent: &Path, native_name: &str, caption: &str, kind: Kind) -> Row {
        Row {
            name: caption.into(),
            path: parent.join(native_name),
            kind,
            size: Some(9),
            modified: None,
        }
    }

    fn fixture() -> Arc<Location> {
        let path = folder_path();
        Arc::new(Location {
            name: "measured".into(),
            display_path: "synthetic".into(),
            parent: path.parent().map(Path::to_owned),
            rows: vec![
                row(&path, "Giant", "Giant", Kind::Folder),
                row(&path, "regular", "regular", Kind::File),
                row(&path, "Small", "Small", Kind::Folder),
                row(&path, "Jump", "Jump", Kind::Link),
                row(&path, "Dir10", "Dir10", Kind::Folder),
                row(&path, "dir2", "dir2", Kind::Folder),
                row(&path, "tie-A", "Tie", Kind::Folder),
                row(&path, "tie-B", "tie", Kind::Folder),
                row(&path, "OutsideFilter", "OutsideFilter", Kind::Folder),
                row(&path, "Pending", "pending", Kind::Folder),
            ],
            #[cfg(target_os = "linux")]
            hidden_rows: vec![row(&path, ".hidden", ".hidden", Kind::Folder)],
            path,
            crumbs: vec![],
        })
    }

    fn view(descending: bool) -> FolderView {
        FolderView {
            sort: Sort::Size,
            descending,
            ..FolderView::default()
        }
    }

    fn ordered(
        loc: &Arc<Location>,
        order: &Arc<[usize]>,
        view: FolderView,
        outcomes: &[Outcome],
    ) -> Vec<usize> {
        let plan = pane_sizes::project(&loc.path, &loc.rows, order).unwrap();
        let observations: Vec<_> = plan
            .child_hints()
            .zip(outcomes.iter().copied())
            .map(|(child, outcome)| Observation { child, outcome })
            .collect();
        propose(loc.clone(), order.clone(), view, &plan, &observations)
            .unwrap()
            .into_order_if_basis(loc, order, view)
            .unwrap()
    }

    #[test]
    fn only_complete_u128_values_compare_and_unknowns_stay_last_in_both_directions() {
        let loc = fixture();
        let order = Arc::from([4, 1, 0, 9, 3, 2, 5, 7, 6]);
        let outcomes = [
            Outcome::Partial,
            Outcome::Complete(u128::MAX),
            Outcome::NotAttempted,
            Outcome::Complete(0),
            Outcome::Unavailable,
            Outcome::Complete(u128::from(u64::MAX) + 1),
            Outcome::Complete(u128::from(u64::MAX) + 1),
        ];
        assert_eq!(
            ordered(&loc, &order, view(false), &outcomes),
            [2, 1, 6, 7, 3, 0, 5, 4, 9]
        );
        assert_eq!(
            ordered(&loc, &order, view(true), &outcomes),
            [0, 1, 6, 7, 3, 2, 5, 4, 9]
        );
        assert_eq!(loc.rows[2].size, Some(9)); // Checked metadata is unchanged.
        assert_eq!(&*order, &[4, 1, 0, 9, 3, 2, 5, 7, 6]);
    }

    #[test]
    fn equal_totals_and_all_unknowns_use_existing_natural_name_then_native_path() {
        let loc = fixture();
        let order = Arc::from([7, 4, 6, 5]);
        for descending in [false, true] {
            assert_eq!(
                ordered(&loc, &order, view(descending), &[Outcome::Complete(100); 4]),
                [5, 4, 6, 7]
            );
            assert_eq!(
                ordered(
                    &loc,
                    &order,
                    view(descending),
                    &[
                        Outcome::Unavailable,
                        Outcome::Partial,
                        Outcome::NotAttempted,
                        Outcome::Unavailable,
                    ]
                ),
                [5, 4, 6, 7]
            );
        }
    }

    #[test]
    fn rejects_incomplete_or_foreign_batches_without_a_partial_proposal() {
        let loc = fixture();
        let order: Arc<[usize]> = Arc::from([0, 1, 2]);
        let plan = pane_sizes::project(&loc.path, &loc.rows, &order).unwrap();
        let observations = [
            Observation {
                child: OsStr::new("Giant"),
                outcome: Outcome::Complete(8),
            },
            Observation {
                child: OsStr::new("Small"),
                outcome: Outcome::Partial,
            },
        ];
        let attempt = |obs: &[Observation<'_>]| {
            propose(loc.clone(), order.clone(), view(false), &plan, obs).err()
        };
        assert_eq!(
            attempt(&observations[..1]),
            Some(Rejected::ObservationMismatch)
        );
        assert_eq!(
            attempt(&[observations[1], observations[0]]),
            Some(Rejected::ObservationMismatch)
        );
        assert_eq!(
            attempt(&[observations[0], observations[0]]),
            Some(Rejected::ObservationMismatch)
        );
        assert_eq!(
            attempt(&[observations[0], observations[1], observations[1]]),
            Some(Rejected::ObservationMismatch)
        );
        let other_name = Observation {
            child: OsStr::new("OutsideFilter"),
            outcome: Outcome::Complete(99),
        };
        assert_eq!(
            attempt(&[observations[0], other_name]),
            Some(Rejected::ObservationMismatch)
        );
        let alias = Observation {
            child: OsStr::new("giant"),
            outcome: Outcome::Complete(8),
        };
        assert_eq!(
            attempt(&[alias, observations[1]]),
            Some(Rejected::ObservationMismatch)
        );
        let filtered: Arc<[usize]> = Arc::from([0, 1]);
        let different_parent = pane_sizes::project(&loc.path.join("other"), &[], &[]).unwrap();
        assert_eq!(
            propose(
                loc.clone(),
                Arc::from([]),
                view(false),
                &different_parent,
                &[]
            )
            .err(),
            Some(Rejected::PlanMismatch)
        );
        assert_eq!(
            propose(loc, filtered, view(false), &plan, &observations).err(),
            Some(Rejected::PlanMismatch)
        );
    }

    #[test]
    fn invalid_or_overbound_projections_and_duplicates_get_no_result() {
        let loc = fixture();
        let plan = pane_sizes::project(&loc.path, &loc.rows, &[0]).unwrap();
        let obs = [Observation {
            child: OsStr::new("Giant"),
            outcome: Outcome::Complete(1),
        }];
        let fail = |order| propose(loc.clone(), order, view(false), &plan, &obs).err();
        assert_eq!(
            fail(Arc::from([0, loc.rows.len()])),
            Some(Rejected::InvalidProjection(
                pane_sizes::Rejected::InvalidPublicSlot
            ))
        );
        assert_eq!(
            fail(Arc::from(vec![0; pane_sizes::MAX_VISIBLE_SLOTS + 1])),
            Some(Rejected::InvalidProjection(
                pane_sizes::Rejected::TooManyVisibleSlots
            ))
        );
        assert_eq!(fail(Arc::from([0, 0])), Some(Rejected::DuplicatePublicSlot));

        let mut copy = (*loc).clone();
        copy.rows.push(copy.rows[0].clone());
        let duplicate = copy.rows.len() - 1;
        assert_eq!(
            propose(
                Arc::new(copy.clone()),
                Arc::from([0, duplicate]),
                view(false),
                &plan,
                &obs
            )
            .err(),
            Some(Rejected::DuplicateFolder)
        );
        copy.rows[0].name = "x".repeat(MAX_CAPTION_BYTES + 1);
        assert_eq!(
            propose(
                Arc::new(copy.clone()),
                Arc::from([0]),
                view(false),
                &plan,
                &obs
            )
            .err(),
            Some(Rejected::InvalidCaption)
        );
        copy.rows[0].path = copy.path.join("nested").join("Giant");
        assert_eq!(
            propose(Arc::new(copy), Arc::from([0]), view(false), &plan, &obs).err(),
            Some(Rejected::InvalidProjection(
                pane_sizes::Rejected::InvalidFolderTarget
            ))
        );
    }

    #[test]
    fn identical_snapshot_values_cannot_replace_exact_pointers_or_size_view() {
        let loc = fixture();
        let order: Arc<[usize]> = Arc::from([0, 1]);
        let plan = pane_sizes::project(&loc.path, &loc.rows, &order).unwrap();
        let obs = [Observation {
            child: OsStr::new("Giant"),
            outcome: Outcome::Complete(1),
        }];
        let make = || propose(loc.clone(), order.clone(), view(false), &plan, &obs).unwrap();
        assert!(
            make()
                .into_order_if_basis(&Arc::new((*loc).clone()), &order, view(false))
                .is_none()
        );
        assert!(
            make()
                .into_order_if_basis(&loc, &Arc::from(order.to_vec()), view(false))
                .is_none()
        );
        assert!(
            make()
                .into_order_if_basis(&loc, &order, view(true))
                .is_none()
        );
        assert!(
            make()
                .into_order_if_basis(
                    &loc,
                    &order,
                    FolderView {
                        layout: Layout::Grid,
                        ..view(false)
                    }
                )
                .is_none()
        );
        assert!(
            make()
                .into_order_if_basis(
                    &loc,
                    &order,
                    FolderView {
                        filter: Filter::Folders,
                        ..view(false)
                    }
                )
                .is_none()
        );
        assert_eq!(
            propose(
                loc.clone(),
                order.clone(),
                FolderView::default(),
                &plan,
                &obs
            )
            .err(),
            Some(Rejected::NotSizeSort)
        );
        assert_eq!(
            make().into_order_if_basis(&loc, &order, view(false)),
            Some(vec![0, 1])
        );
    }

    #[test]
    fn files_only_projection_is_not_reordered_when_no_sizes_apply() {
        let loc = fixture();
        let order: Arc<[usize]> = Arc::from([3, 1]);
        assert_eq!(ordered(&loc, &order, view(false), &[]), [3, 1]);
    }
}
