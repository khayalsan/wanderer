//! Test-only proposal for a visible List refresh. All inputs are synthetic.
//! A scope, view, path, or mock evidence value grants no authority to read/open.
use crate::{
    navigation::{Kind, Location, Row},
    panes::PaneId,
};
use std::{collections::BTreeMap, path::Path, sync::Arc};

const MAX_ROWS: usize = 16_384;
const MAX_PATH_BYTES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Epoch {
    lifetime: u64,
    pane: PaneId,
    pane_activation: u64,
    tab: u64,
    tab_activation: u64,
    navigation: u64,
    // Must cover filters, view geometry, and selected membership/action owner.
    view_selection: u64,
    // Must cover scroll, focus/window, modal, pointer/drag and operation ABA.
    interaction: u64,
}

struct Basis<'a> {
    epoch: Epoch,
    listing: &'a Arc<Location>,
    public: &'a Arc<[usize]>,
    display: &'a Arc<[usize]>,
}

impl Basis<'_> {
    fn matches(&self, active: &Self) -> bool {
        self.epoch == active.epoch
            && Arc::ptr_eq(self.listing, active.listing)
            && Arc::ptr_eq(self.public, active.public)
            && Arc::ptr_eq(self.display, active.display)
    }
}

#[derive(Clone, Copy)]
enum Activity {
    Idle,
    ModalOrDrag,
    OpenOrMutation,
    AutomaticSizesCouldRearm,
}

#[derive(Clone, Copy)]
enum Coverage {
    CompleteLocal,
    Incomplete,
    MountUnproved,
    Overflow,
}

/// The supplied new order is the same ordinary view projection after listing;
/// this oracle checks structural consistency, not the native producer itself.
struct Candidate<'a> {
    listing: &'a Arc<Location>,
    order: &'a [usize],
    coverage: Coverage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObjectRelation {
    Same,
    Replaced,
}

/// Illustrates an independent, pair-bound fact a future native layer would
/// have to prove. Neither this fake evidence nor Row equality is such proof.
struct FixtureObjectEvidence<'a> {
    old: &'a Arc<Location>,
    new: &'a Arc<Location>,
    path: &'a Path,
    relation: ObjectRelation,
}

struct PaintedList<'a> {
    top: &'a Path,
    top_index: usize,
    within_row_dip: f32,
    row_height_dip: f32,
    // Ordinary singleton only. A future live commit must retire its action
    // owner even when preserving the highlight. Groups are not in this model.
    selected: Option<&'a Path>,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Unchanged,
    DisplayOnly {
        top_index: usize,
        within_row_dip: f32,
        highlight_index_requiring_explicit_action_reacquisition: Option<usize>,
    },
    Defer(Reason),
}

#[derive(Debug, PartialEq, Eq)]
enum Reason {
    Stale,
    Busy,
    AutoSizes,
    Incomplete,
    Mount,
    Overflow,
    InvalidSnapshot,
    ChangedExistingRows,
    UnsupportedDisplay,
    ChangedExistingOrder,
    UnprovedObject,
    ReplacedObject,
}

fn checked_rows(location: &Location) -> Result<BTreeMap<&Path, (usize, &Row)>, Reason> {
    if location.rows.len() > MAX_ROWS {
        return Err(Reason::Overflow);
    }
    if !location.path.is_absolute() || location.path.as_os_str().len() > MAX_PATH_BYTES {
        return Err(Reason::InvalidSnapshot);
    }
    let mut keys = BTreeMap::new();
    for (index, row) in location.rows.iter().enumerate() {
        let path = row.path.as_path();
        if path.as_os_str().len() > MAX_PATH_BYTES
            || path.parent().map(Path::as_os_str) != Some(location.path.as_os_str())
            || path.file_name().and_then(|name| name.to_str()) != Some(row.name.as_str())
            || row.name.starts_with('.')
            || keys.insert(path, (index, row)).is_some()
        {
            return Err(Reason::InvalidSnapshot);
        }
    }
    Ok(keys)
}

fn projected<'a>(location: &'a Location, order: &[usize]) -> Result<Vec<&'a Path>, Reason> {
    if order.len() > MAX_ROWS {
        return Err(Reason::Overflow);
    }
    let mut seen = vec![false; location.rows.len()];
    order
        .iter()
        .map(|&slot| {
            let row = location.rows.get(slot).ok_or(Reason::InvalidSnapshot)?;
            if std::mem::replace(&mut seen[slot], true) {
                return Err(Reason::InvalidSnapshot);
            }
            Ok(row.path.as_path())
        })
        .collect()
}

fn inspect(
    requested: &Basis<'_>,
    active: &Basis<'_>,
    view: &PaintedList<'_>,
    candidate: &Candidate<'_>,
    activity: Activity,
    evidence: &[FixtureObjectEvidence<'_>],
) -> Outcome {
    fn plan(
        old: &Basis<'_>,
        active: &Basis<'_>,
        view: &PaintedList<'_>,
        next: &Candidate<'_>,
        activity: Activity,
        evidence: &[FixtureObjectEvidence<'_>],
    ) -> Result<Outcome, Reason> {
        if !old.matches(active) {
            return Err(Reason::Stale);
        }
        match activity {
            Activity::Idle => {}
            Activity::ModalOrDrag | Activity::OpenOrMutation => return Err(Reason::Busy),
            Activity::AutomaticSizesCouldRearm => return Err(Reason::AutoSizes),
        }
        match next.coverage {
            Coverage::CompleteLocal => {}
            Coverage::Incomplete => return Err(Reason::Incomplete),
            Coverage::MountUnproved => return Err(Reason::Mount),
            Coverage::Overflow => return Err(Reason::Overflow),
        }
        // Only ordinary List with hidden-display off. Caller snapshots exact
        // paint, not keyboard-focused index or old estimated pixel scroll.
        if !Arc::ptr_eq(old.public, old.display)
            || !view.within_row_dip.is_finite()
            || !view.row_height_dip.is_finite()
            || view.within_row_dip < 0.
            || view.within_row_dip >= view.row_height_dip
        {
            return Err(Reason::UnsupportedDisplay);
        }
        let (before, after) = (old.listing.as_ref(), next.listing.as_ref());
        #[cfg(target_os = "linux")]
        {
            if before.hidden_rows.len() > MAX_ROWS || after.hidden_rows.len() > MAX_ROWS {
                return Err(Reason::Overflow);
            }
            if before.hidden_rows != after.hidden_rows {
                return Err(Reason::UnsupportedDisplay);
            }
        }
        if before.path.as_os_str() != after.path.as_os_str()
            || before.name != after.name
            || before.display_path != after.display_path
            || before.parent != after.parent
            || before.crumbs != after.crumbs
        {
            return Err(Reason::InvalidSnapshot);
        }
        let existing = checked_rows(before)?;
        let proposed = checked_rows(after)?;
        if existing.iter().any(|(path, (_, row))| {
            proposed
                .get(path)
                .is_none_or(|(_, candidate)| row != candidate)
        }) || proposed
            .iter()
            .any(|(path, (_, row))| !existing.contains_key(path) && row.kind != Kind::File)
        {
            return Err(Reason::ChangedExistingRows);
        }
        let old_paths = projected(before, old.public)?;
        let new_paths = projected(after, next.order)?;
        let surviving = new_paths
            .iter()
            .copied()
            .filter(|path| existing.contains_key(path));
        if !surviving.eq(old_paths.iter().copied()) {
            return Err(Reason::ChangedExistingOrder);
        }
        if old_paths.get(view.top_index).copied() != Some(view.top)
            || !existing
                .get(view.top)
                .is_some_and(|(_, row)| row.kind != Kind::Link)
            || view.selected.is_some_and(|path| {
                !old_paths.contains(&path)
                    || !existing
                        .get(path)
                        .is_some_and(|(_, row)| row.kind == Kind::File)
            })
        {
            return Err(Reason::UnsupportedDisplay);
        }
        // Bound evidence and reject ambiguous/mismatched pair receipts. Run
        // before Unchanged: same visible bytes and mtimes can hide replacement.
        if evidence.len() > 2 {
            return Err(Reason::UnprovedObject);
        }
        let check = |path: &Path| {
            let mut matches = evidence.iter().filter(|item| item.path == path);
            let item = matches.next().ok_or(Reason::UnprovedObject)?;
            if matches.next().is_some()
                || !Arc::ptr_eq(item.old, old.listing)
                || !Arc::ptr_eq(item.new, next.listing)
            {
                return Err(Reason::UnprovedObject);
            }
            match item.relation {
                ObjectRelation::Same => Ok(()),
                ObjectRelation::Replaced => Err(Reason::ReplacedObject),
            }
        };
        check(view.top)?;
        if let Some(path) = view.selected.filter(|path| *path != view.top) {
            check(path)?;
        }
        if old_paths == new_paths {
            // Neither project-change nor any apply command is returned. A
            // new invisible row is not reason to allocate applied state.
            return Ok(Outcome::Unchanged);
        }
        let index = |path: &Path| {
            new_paths
                .iter()
                .position(|candidate| *candidate == path)
                .ok_or(Reason::ChangedExistingOrder)
        };
        Ok(Outcome::DisplayOnly {
            top_index: index(view.top)?,
            within_row_dip: view.within_row_dip,
            highlight_index_requiring_explicit_action_reacquisition: view
                .selected
                .map(index)
                .transpose()?,
        })
    }
    plan(requested, active, view, candidate, activity, evidence).unwrap_or_else(Outcome::Defer)
}

fn row(name: &str) -> Row {
    Row {
        name: name.into(),
        path: Path::new("/fixture").join(name),
        kind: Kind::File,
        size: Some(3),
        modified: Some(23),
    }
}

fn listing(names: &[&str]) -> Arc<Location> {
    Arc::new(Location {
        name: "fixture".into(),
        display_path: "/fixture".into(),
        path: "/fixture".into(),
        parent: Some("/".into()),
        crumbs: vec![],
        rows: names.iter().map(|name| row(name)).collect(),
        #[cfg(target_os = "linux")]
        hidden_rows: vec![],
    })
}

fn basis<'a>(listing: &'a Arc<Location>, order: &'a Arc<[usize]>) -> Basis<'a> {
    Basis {
        epoch: Epoch {
            lifetime: 7,
            pane: PaneId::Split(3),
            pane_activation: 5,
            tab: 9,
            tab_activation: 10,
            navigation: 2,
            view_selection: 6,
            interaction: 8,
        },
        listing,
        public: order,
        display: order,
    }
}

fn receipt<'a>(
    old: &'a Arc<Location>,
    new: &'a Arc<Location>,
    path: &'a Path,
    relation: ObjectRelation,
) -> FixtureObjectEvidence<'a> {
    FixtureObjectEvidence {
        old,
        new,
        path,
        relation,
    }
}

fn view<'a>(old: &'a Location) -> PaintedList<'a> {
    PaintedList {
        top: &old.rows[1].path,
        top_index: 1,
        within_row_dip: 11.25,
        row_height_dip: 36.,
        selected: Some(&old.rows[2].path),
    }
}

#[test]
fn mid_list_insertion_preserves_physical_anchor_and_visual_only_file_highlight() {
    let old = listing(&["A", "C", "E"]);
    // Physical listing storage order may be different from the actual pane.
    let new = listing(&["E", "C", "D", "A", "B"]);
    let old_order = Arc::from([0usize, 1, 2]);
    let prior = basis(&old, &old_order);
    let paint = view(&old);
    let next = Candidate {
        listing: &new,
        order: &[3, 4, 1, 2, 0],
        coverage: Coverage::CompleteLocal,
    };
    let evidence = [
        receipt(&old, &new, paint.top, ObjectRelation::Same),
        receipt(&old, &new, paint.selected.unwrap(), ObjectRelation::Same),
    ];
    assert_eq!(
        inspect(&prior, &prior, &paint, &next, Activity::Idle, &evidence),
        Outcome::DisplayOnly {
            top_index: 2,
            within_row_dip: 11.25,
            highlight_index_requiring_explicit_action_reacquisition: Some(4),
        }
    );
    assert!(Arc::ptr_eq(prior.public, &old_order));
    assert_eq!(prior.epoch.navigation, 2);
}

#[test]
fn byte_equal_projection_is_noop_only_after_anchor_and_selected_proofs() {
    let old = listing(&["A", "C", "E"]);
    let new = listing(&["A", "C", "E"]);
    let order = Arc::from([0usize, 1, 2]);
    let prior = basis(&old, &order);
    let paint = view(&old);
    let next = Candidate {
        listing: &new,
        order: &order,
        coverage: Coverage::CompleteLocal,
    };
    let attest = |new, relation| {
        [
            receipt(&old, new, paint.top, ObjectRelation::Same),
            receipt(&old, new, paint.selected.unwrap(), relation),
        ]
    };
    for (evidence, expected) in [
        (attest(&new, ObjectRelation::Same), Outcome::Unchanged),
        (
            attest(&new, ObjectRelation::Replaced),
            Outcome::Defer(Reason::ReplacedObject),
        ),
        (
            attest(&old, ObjectRelation::Same),
            Outcome::Defer(Reason::UnprovedObject),
        ),
    ] {
        assert_eq!(
            inspect(&prior, &prior, &paint, &next, Activity::Idle, &evidence),
            expected
        );
    }
    let proved = attest(&new, ObjectRelation::Same);
    assert_eq!(
        inspect(&prior, &prior, &paint, &next, Activity::Idle, &proved[..1]),
        Outcome::Defer(Reason::UnprovedObject)
    );
}

#[test]
fn late_scope_busy_mount_partial_reorder_and_changed_old_metadata_fail_closed() {
    let old = listing(&["A", "C", "E"]);
    let new = listing(&["A", "B", "C", "E"]);
    let order = Arc::from([0usize, 1, 2]);
    let prior = basis(&old, &order);
    let paint = view(&old);
    let next = |coverage, order| Candidate {
        listing: &new,
        order,
        coverage,
    };
    let inspect_with = |active: &Basis<'_>, activity, candidate: &Candidate<'_>| {
        inspect(&prior, active, &paint, candidate, activity, &[])
    };
    let good = next(Coverage::CompleteLocal, &[0, 1, 2, 3]);
    for rewind in [0, 1, 2, 3, 4, 5, 6] {
        let mut active = basis(&old, &order);
        match rewind {
            0 => active.epoch.pane_activation += 1,
            1 => active.epoch.tab_activation += 1,
            2 => active.epoch.interaction += 1,
            3 => active.epoch.lifetime += 1,
            4 => active.epoch.view_selection += 1,
            5 => active.epoch.pane = PaneId::Primary,
            _ => active.epoch.navigation += 1,
        }
        assert_eq!(
            inspect_with(&active, Activity::Idle, &good),
            Outcome::Defer(Reason::Stale)
        );
    }
    let same_value_other_location = Arc::new(old.as_ref().clone());
    assert_eq!(
        inspect_with(
            &basis(&same_value_other_location, &order),
            Activity::Idle,
            &good
        ),
        Outcome::Defer(Reason::Stale)
    );
    let same_value_other_arc = Arc::from([0usize, 1, 2]);
    assert_eq!(
        inspect_with(&basis(&old, &same_value_other_arc), Activity::Idle, &good),
        Outcome::Defer(Reason::Stale)
    );
    for (activity, reason) in [
        (Activity::ModalOrDrag, Reason::Busy),
        (Activity::OpenOrMutation, Reason::Busy),
        (Activity::AutomaticSizesCouldRearm, Reason::AutoSizes),
    ] {
        assert_eq!(
            inspect_with(&prior, activity, &good),
            Outcome::Defer(reason)
        );
    }
    for (coverage, reason) in [
        (Coverage::Incomplete, Reason::Incomplete),
        (Coverage::MountUnproved, Reason::Mount),
        (Coverage::Overflow, Reason::Overflow),
    ] {
        assert_eq!(
            inspect_with(&prior, Activity::Idle, &next(coverage, &[])),
            Outcome::Defer(reason)
        );
    }
    assert_eq!(
        inspect_with(
            &prior,
            Activity::Idle,
            &next(Coverage::CompleteLocal, &[2, 1, 0, 3])
        ),
        Outcome::Defer(Reason::ChangedExistingOrder)
    );
    assert_eq!(
        inspect_with(
            &prior,
            Activity::Idle,
            &next(Coverage::CompleteLocal, &[0, 0, 2, 3])
        ),
        Outcome::Defer(Reason::InvalidSnapshot)
    );
    let mut changed = new.as_ref().clone();
    changed.rows[3].modified = Some(42);
    let changed = Arc::new(changed);
    let incompatible = Candidate {
        listing: &changed,
        ..good
    };
    assert_eq!(
        inspect_with(&prior, Activity::Idle, &incompatible),
        Outcome::Defer(Reason::ChangedExistingRows)
    );
}
