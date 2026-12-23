//! A pane lifetime is part of every asynchronous read ticket. Tab IDs and
//! request revisions are deliberately local to each workspace.
use crate::{
    folder_types::FolderTypes,
    folder_view::FolderView,
    measured_order::{self, MeasuredOrder, Observation},
    navigation::{Kind, Location},
    pane_sizes::Plan as PaneSizePlan,
    workspace::{Intent, Request, SelectionEdit, TabId, Workspace},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

static NEXT_WORKSPACE_LIFETIME: AtomicU64 = AtomicU64::new(1);

fn reserve_workspace_lifetime() -> u64 {
    let mut id = NEXT_WORKSPACE_LIFETIME.load(Ordering::Relaxed);
    loop {
        let next = id.checked_add(1).expect("workspace lifetimes exhausted");
        match NEXT_WORKSPACE_LIFETIME.compare_exchange_weak(
            id,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return id,
            Err(current) => id = current,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PaneId {
    Primary,
    Split(u64),
}

pub struct PaneRead {
    lifetime: u64,
    pub pane: PaneId,
    pub ticket: Request,
}

/// Opaque presentation token from the pane’s displayed listing. Holds
/// the exact committed projection (not a filesystem handle or write receipt).
#[derive(Clone)]
pub struct VisualSelectionOrigin {
    lifetime: u64,
    pane: PaneId,
    tab: TabId,
    activation: u64,
    revision: u64,
    view: FolderView,
    location: Arc<Location>,
    order: Arc<[usize]>,
}

impl VisualSelectionOrigin {
    pub fn pane(&self) -> PaneId {
        self.pane
    }
}

/// Exact active file view at the start of a Types edit. Switching away
/// and back to the pane also invalidates this receipt.
#[derive(Clone)]
pub struct PaneTypesOrigin {
    view: VisualSelectionOrigin,
    pane_activation: u64,
}

/// Short-lived presentation receipt only for starting a Compress review.
/// It does not grant any filesystem access or apply a generic group action.
#[derive(Clone)]
pub struct CompressSelection {
    origin: PaneTypesOrigin,
    membership: Arc<()>,
    count: usize,
}

/// Exact public file cohort and the other pane's settled destination view.
/// Presentation only: the worker must still inspect and hold every file.
#[cfg(target_os = "linux")]
#[derive(Clone)]
pub struct GroupTransferOrigin {
    source: CompressSelection,
    destination: VisualSelectionOrigin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MeasuredOrderRejection {
    StaleProjection,
    Proposal(measured_order::Rejected),
    InvalidCommit,
}

/// Carries the original exact activation as well as the immutable model
/// basis. In particular, the caller cannot replace its receipt after switching
/// away and back while the tab still holds the same listing and order Arcs.
pub struct PreparedPaneMeasuredOrder {
    origin: PaneTypesOrigin,
    proposal: MeasuredOrder,
}

/// A coherent post-transaction receipt for this measurement only. It does
/// not reauthorize any interaction captured under the old order.
pub struct MeasuredOrderCommit {
    pub origin: PaneTypesOrigin,
    pub changed: bool,
}

/// The active, committed location at the moment Edit path opened. No
/// background result may navigate a replaced workspace, tab, or pane.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditPathOrigin {
    lifetime: u64,
    pane: PaneId,
    tab: TabId,
    revision: u64,
    base: PathBuf,
}

impl EditPathOrigin {
    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn key(&self) -> (PaneId, TabId) {
        (self.pane, self.tab)
    }
}

/// Scoped to uninterrupted activation of the current checked folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActiveFolderOrigin {
    location: EditPathOrigin,
    pane_activation: u64,
    tab_activation: u64,
}

impl ActiveFolderOrigin {
    pub fn folder(&self) -> &Path {
        self.location.base()
    }

    pub fn key(&self) -> (PaneId, TabId) {
        self.location.key()
    }
}

/// Read-only authorization to use the current ordinary visible selection as
/// a display nomination. Not an operation receipt or listing-time file ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OrdinarySelectionOrigin {
    location: EditPathOrigin,
    pane_activation: u64,
    tab_activation: u64,
    selection: u64,
}

/// Exact source selection and inactive, settled destination listing nominated
/// by an Extract As form. Neither token is a filesystem handle or permission.
#[cfg(target_os = "linux")]
#[derive(Clone)]
pub struct ExtractPeerOrigin {
    source: OrdinarySelectionOrigin,
    peer: VisualSelectionOrigin,
}

#[cfg(target_os = "linux")]
impl ExtractPeerOrigin {
    pub fn pane(&self) -> PaneId {
        self.peer.pane
    }

    pub fn folder(&self) -> &Path {
        &self.peer.location.path
    }
}

/// Presentation receipt for the active, failed saved split tab. No I/O
/// or destination override is exposed; retry still uses manual Refresh.
#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FailedSplitRetry {
    lifetime: u64,
    key: (PaneId, TabId),
    pane_activation: u64,
    tab_activation: u64,
    navigation: u64,
    target: PathBuf,
}

#[cfg(target_os = "linux")]
impl FailedSplitRetry {
    pub fn key(&self) -> (PaneId, TabId) {
        self.key
    }
}

pub struct Panes {
    lifetime: u64,
    primary: Workspace,
    split: Option<(PaneId, Workspace)>,
    active: PaneId,
    active_revision: u64,
    next_generation: u64,
}

impl Panes {
    pub fn new() -> Self {
        Self {
            lifetime: reserve_workspace_lifetime(),
            primary: Workspace::new(),
            split: None,
            active: PaneId::Primary,
            active_revision: 0,
            next_generation: 1,
        }
    }
    pub fn lifetime(&self) -> u64 {
        self.lifetime
    }
    pub fn active_id(&self) -> PaneId {
        self.active
    }
    pub fn other_id(&self) -> Option<PaneId> {
        self.split.as_ref().map(|(id, _)| *id)
    }
    pub fn get(&self, pane: PaneId) -> Option<&Workspace> {
        match pane {
            PaneId::Primary => Some(&self.primary),
            PaneId::Split(_) => self
                .split
                .as_ref()
                .filter(|(id, _)| *id == pane)
                .map(|(_, model)| model),
        }
    }
    pub fn get_mut(&mut self, pane: PaneId) -> Option<&mut Workspace> {
        match pane {
            PaneId::Primary => Some(&mut self.primary),
            PaneId::Split(_) => self
                .split
                .as_mut()
                .filter(|(id, _)| *id == pane)
                .map(|(_, model)| model),
        }
    }
    pub fn primary(&self) -> &Workspace {
        &self.primary
    }
    pub fn primary_mut(&mut self) -> &mut Workspace {
        &mut self.primary
    }
    pub fn active(&self) -> &Workspace {
        self.get(self.active).expect("active pane exists")
    }
    pub fn active_mut(&mut self) -> &mut Workspace {
        self.get_mut(self.active).expect("active pane exists")
    }
    pub fn activate(&mut self, pane: PaneId) -> bool {
        if self.get(pane).is_none() {
            return false;
        }
        if self.active != pane {
            self.active = pane;
            self.active_revision = self
                .active_revision
                .checked_add(1)
                .expect("active pane generations exhausted");
        }
        true
    }
    pub fn open_split(&mut self) -> PaneId {
        if let Some(pane) = self.other_id() {
            return pane;
        }
        let mut model = Workspace::new();
        // Only the immutable listing is shared. Selection, history and
        // request counters start independently.
        model
            .tab_mut()
            .set_location(self.primary.tab().location.clone());
        self.attach_split(model).expect("the split slot is empty")
    }

    pub(crate) fn attach_split(&mut self, model: Workspace) -> Option<PaneId> {
        if self.split.is_some() {
            return None;
        }
        let id = PaneId::Split(self.next_generation);
        self.next_generation = self
            .next_generation
            .checked_add(1)
            .expect("pane generations exhausted");
        self.split = Some((id, model));
        Some(id)
    }
    pub fn close_split(&mut self) -> Option<PaneId> {
        let (id, _) = self.split.take()?;
        if self.active == id {
            self.activate(PaneId::Primary);
        }
        Some(id)
    }
    /// Captures even an inactive pane’s own view, without activating it.
    pub fn visual_selection_origin(&self, pane: PaneId) -> Option<VisualSelectionOrigin> {
        let workspace = self.get(pane)?;
        let tab = workspace.tab();
        let location = tab.location.as_ref().filter(|_| !tab.pending)?;
        Some(VisualSelectionOrigin {
            lifetime: self.lifetime,
            pane,
            tab: tab.id,
            activation: workspace.activation(),
            revision: tab.navigation_revision(),
            view: tab.view,
            location: location.clone(),
            order: tab.visible_order(),
        })
    }

    /// Check the exact pane view without mutating or activating anything.
    pub fn is_visual_selection_current(&self, origin: &VisualSelectionOrigin) -> bool {
        if self.lifetime != origin.lifetime {
            return false;
        }
        let Some(pane) = self.get(origin.pane) else {
            return false;
        };
        let tab = pane.tab();
        pane.activation() == origin.activation
            && tab.id == origin.tab
            && !tab.pending
            && tab.navigation_revision() == origin.revision
            && tab.view == origin.view
            && tab
                .location
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &origin.location))
            && Arc::ptr_eq(&tab.visible_order(), &origin.order)
    }

    pub fn folder_types_origin(&self) -> Option<PaneTypesOrigin> {
        Some(PaneTypesOrigin {
            view: self.visual_selection_origin(self.active)?,
            pane_activation: self.active_revision,
        })
    }

    pub fn is_folder_types_current(&self, origin: &PaneTypesOrigin) -> bool {
        self.active == origin.view.pane
            && self.active_revision == origin.pane_activation
            && self.is_visual_selection_current(&origin.view)
    }

    /// Cheap capture from the exact active settled projection and all members.
    /// A mixed or oversized selection cannot be silently reduced to files.
    pub fn compress_selection(&self) -> Option<CompressSelection> {
        let tab = self.active().tab();
        let count = tab.visual_selection_count();
        let summary = tab.visual_selection_summary()?;
        if !(2..=8).contains(&count)
            || summary.files != count
            || summary.folders != 0
            || summary.links != 0
        {
            return None;
        }
        Some(CompressSelection {
            origin: self.folder_types_origin()?,
            membership: tab.visual_selection_revision()?,
            count,
        })
    }

    pub fn is_compress_selection_current(&self, receipt: &CompressSelection) -> bool {
        self.is_folder_types_current(&receipt.origin)
            && self.active().tab().visual_selection_count() == receipt.count
            && self.active().tab().visual_selection_revision()
                .is_some_and(|current| Arc::ptr_eq(&current, &receipt.membership))
    }

    /// Return the exact visible group in committed display order, never a
    /// subset. Existing checked archive Review must independently open it.
    pub fn compress_selection_rows(
        &self,
        receipt: &CompressSelection,
    ) -> Option<Vec<crate::navigation::Row>> {
        if !self.is_compress_selection_current(receipt) {
            return None;
        }
        let view = &receipt.origin.view;
        let tab = self.active().tab();
        let mut selected = Vec::with_capacity(receipt.count);
        for &index in view.order.iter() {
            let row = view.location.rows.get(index)?;
            if !tab.visual_selected(&row.path) {
                continue;
            }
            if row.kind != Kind::File
                || row.path.parent() != Some(view.location.path.as_path())
                || selected.len() == receipt.count
                || selected.iter().any(|earlier: &crate::navigation::Row| earlier.path == row.path)
            {
                return None;
            }
            selected.push(row.clone());
        }
        (selected.len() == receipt.count).then_some(selected)
    }

    /// Nominate the entire 2–8 file selection for a read-only pane transfer
    /// preflight. Never derive a group from just the focused row.
    #[cfg(target_os = "linux")]
    pub fn group_transfer_origin(&self) -> Option<GroupTransferOrigin> {
        let source = self.compress_selection()?;
        let split = self.other_id()?;
        let peer = if self.active == PaneId::Primary { split } else { PaneId::Primary };
        let destination = self.visual_selection_origin(peer)?;
        if destination.location.path == source.origin.view.location.path
            || !destination.location.path.is_absolute()
            || self.get(peer)?.tab().error.is_some()
        {
            return None;
        }
        Some(GroupTransferOrigin { source, destination })
    }

    #[cfg(target_os = "linux")]
    pub fn group_transfer_rows(
        &self,
        origin: &GroupTransferOrigin,
    ) -> Option<(PathBuf, PathBuf, Vec<crate::navigation::Row>)> {
        if !self.is_compress_selection_current(&origin.source)
            || origin.destination.pane == self.active
            || !self.is_visual_selection_current(&origin.destination)
            || self.get(origin.destination.pane)?.tab().error.is_some()
        {
            return None;
        }
        let rows = self.compress_selection_rows(&origin.source)?;
        Some((
            origin.source.origin.view.location.path.clone(),
            origin.destination.location.path.clone(),
            rows,
        ))
    }

    /// Plans public direct-child names from the active pane's exact view.
    /// No selection or file-action receipt is taken or produced.
    pub fn plan_pane_sizes(
        &self,
        origin: &PaneTypesOrigin,
    ) -> Result<crate::pane_sizes::Plan, crate::pane_sizes::Rejected> {
        if !self.is_folder_types_current(origin) {
            return Err(crate::pane_sizes::Rejected::StaleProjection);
        }
        let location = &origin.view.location;
        crate::pane_sizes::project(&location.path, &location.rows, &origin.view.order)
    }

    /// Build a pure proposal from the original explicit measurement scope.
    /// No worker or selection work is performed here.
    pub fn prepare_pane_measured_order(
        &self,
        origin: &PaneTypesOrigin,
        dispatched_plan: &PaneSizePlan,
        observations: &[Observation<'_>],
    ) -> Result<PreparedPaneMeasuredOrder, MeasuredOrderRejection> {
        if !self.is_folder_types_current(origin) {
            return Err(MeasuredOrderRejection::StaleProjection);
        }
        let view = &origin.view;
        let proposal = measured_order::propose(
            view.location.clone(),
            view.order.clone(),
            view.view,
            dispatched_plan,
            observations,
        )
        .map_err(MeasuredOrderRejection::Proposal)?;
        Ok(PreparedPaneMeasuredOrder {
            origin: origin.clone(),
            proposal,
        })
    }

    /// Model-only commit. The caller must separately establish that the
    /// viewport has no live pointer/capture/scroll interaction before using
    /// this from a window. Never relax the old receipt to permit a commit.
    pub fn commit_pane_measured_order(
        &mut self,
        prepared: PreparedPaneMeasuredOrder,
    ) -> Result<MeasuredOrderCommit, MeasuredOrderRejection> {
        if !self.is_folder_types_current(&prepared.origin) {
            return Err(MeasuredOrderRejection::StaleProjection);
        }
        let changed = self
            .active_mut()
            .tab_mut()
            .apply_measured_order(prepared.proposal)
            .ok_or(MeasuredOrderRejection::InvalidCommit)?;
        let origin = self
            .folder_types_origin()
            .expect("presentation reorder preserves the active checked folder");
        Ok(MeasuredOrderCommit { origin, changed })
    }

    /// Changes only the exact active tab's presentation. No selection,
    /// navigation receipt, reader, or operation authority is produced.
    #[cfg(target_os = "linux")]
    pub fn reset_no_match(
        &mut self,
        origin: &PaneTypesOrigin,
        reset: crate::workspace::NoMatchReset,
    ) -> bool {
        self.is_folder_types_current(origin)
            && self.active_mut().tab_mut().apply_no_match_reset(reset)
    }

    pub fn set_folder_types(&mut self, origin: &PaneTypesOrigin, types: FolderTypes) -> bool {
        self.is_folder_types_current(origin) && self.active_mut().tab_mut().set_folder_types(types)
    }

    /// A stale click cannot mutate a different tab or silently activate a
    /// pane. Modified selection is visual-only, even with just one member.
    pub fn edit_visual_selection(
        &mut self,
        origin: &VisualSelectionOrigin,
        path: &Path,
        edit: SelectionEdit,
    ) -> bool {
        self.is_visual_selection_current(origin)
            && self
                .get_mut(origin.pane)
                .is_some_and(|pane| pane.tab_mut().edit_visual_selection(path, edit))
    }

    /// Release-only, visual replacement. Slots belong to the exact painted
    /// display order, not filesystem identities or a batch-action receipt.
    pub fn replace_from_marquee(
        &mut self,
        origin: &VisualSelectionOrigin,
        display: &Arc<[usize]>,
        slots: &[usize],
    ) -> bool {
        self.active == origin.pane
            && self.is_visual_selection_current(origin)
            && self.get_mut(origin.pane).is_some_and(|pane| {
                let tab = pane.tab_mut();
                Arc::ptr_eq(display, &tab.display_order())
                    && tab.replace_from_marquee(display, slots)
            })
    }

    /// Select the active pane's exact public, sorted/filtered snapshot.
    /// This only replaces visual membership and is not an operation target.
    pub fn select_all_visible(&mut self, origin: &VisualSelectionOrigin) -> bool {
        self.active == origin.pane
            && self.is_visual_selection_current(origin)
            && self.active_mut().tab_mut().select_all_visible()
    }

    /// An explicit ordinary choice may restore a legacy singleton, but
    /// only for an exact row in the same displayed view.
    pub fn choose_visible_single(&mut self, origin: &VisualSelectionOrigin, path: &Path) -> bool {
        self.is_visual_selection_current(origin)
            && self
                .get_mut(origin.pane)
                .is_some_and(|pane| pane.tab_mut().choose_visible_single(path))
    }

    #[cfg(target_os = "linux")]
    pub fn failed_split_retry(&self) -> Option<FailedSplitRetry> {
        let pane = self.other_id().filter(|pane| *pane == self.active)?;
        let workspace = self.active();
        let tab = workspace.tab();
        Some(FailedSplitRetry {
            lifetime: self.lifetime,
            key: (pane, tab.id),
            pane_activation: self.active_revision,
            tab_activation: workspace.activation(),
            navigation: tab.navigation_revision(),
            target: tab.failed_reopen_path()?.to_owned(),
        })
    }

    #[cfg(target_os = "linux")]
    pub fn is_failed_split_retry_current(&self, receipt: &FailedSplitRetry) -> bool {
        self.failed_split_retry().is_some_and(|current| {
            current == *receipt && current.target.as_os_str() == receipt.target.as_os_str()
        })
    }

    pub fn edit_path_origin(&self) -> Option<EditPathOrigin> {
        let tab = self.active().tab();
        let location = tab.location.as_ref().filter(|_| !tab.pending)?;
        Some(EditPathOrigin {
            lifetime: self.lifetime,
            pane: self.active,
            tab: tab.id,
            revision: tab.navigation_revision(),
            base: location.path.clone(),
        })
    }

    pub fn active_folder_origin(&self) -> Option<ActiveFolderOrigin> {
        Some(ActiveFolderOrigin {
            location: self.edit_path_origin()?,
            pane_activation: self.active_revision,
            tab_activation: self.active().activation(),
        })
    }

    pub fn is_active_folder_current(&self, origin: &ActiveFolderOrigin) -> bool {
        self.active_folder_origin().as_ref() == Some(origin)
    }

    /// No navigation, filter changes, or ordinary-action nomination on a
    /// stale or missing result. The caller supplies a newly checked listing.
    pub fn commit_search_reveal(
        &mut self,
        origin: &ActiveFolderOrigin,
        location: Location,
        parent: &Path,
        hit: &Path,
        kind: Kind,
    ) -> Option<usize> {
        if !self.is_active_folder_current(origin)
            || location.path != parent
            || hit.parent() != Some(parent)
            || kind == Kind::Link
            || !location
                .rows
                .iter()
                .any(|row| row.path == hit && row.kind == kind)
        {
            return None;
        }
        let (pane, _) = origin.key();
        let read = self.begin(pane, parent.to_owned(), Intent::Open)?;
        if !self.finish(read, Ok(location)) {
            return None;
        }
        self.active_mut().tab_mut().show_search_reveal(hit)
    }

    pub fn ordinary_selection_origin(
        &self,
    ) -> Option<(OrdinarySelectionOrigin, &crate::navigation::Row)> {
        let location = self.edit_path_origin()?;
        let workspace = self.active();
        let tab = workspace.tab();
        Some((
            OrdinarySelectionOrigin {
                location,
                pane_activation: self.active_revision,
                tab_activation: workspace.activation(),
                selection: tab.ordinary_selection_revision(),
            },
            tab.actionable_single()?,
        ))
    }

    /// Nominate only the other pane's already displayed folder, without
    /// activating it. Never revive an old tab, failed listing or saved path.
    #[cfg(target_os = "linux")]
    pub fn extract_peer_origin(
        &self,
        source: &OrdinarySelectionOrigin,
        archive: &Path,
    ) -> Option<ExtractPeerOrigin> {
        let (current, row) = self.ordinary_selection_origin()?;
        if &current != source
            || row.kind != Kind::File
            || row.path.as_os_str() != archive.as_os_str()
            || archive.parent() != Some(source.location.base())
            || !archive.extension().and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            return None;
        }
        let split = self.other_id()?;
        let pane = if self.active == PaneId::Primary {
            split
        } else {
            PaneId::Primary
        };
        let peer = self.visual_selection_origin(pane)?;
        if peer.location.path == source.location.base()
            || self.get(pane)?.tab().error.is_some()
            || !peer.location.path.is_absolute()
            || peer.location.path.to_str().is_none()
        {
            return None;
        }
        Some(ExtractPeerOrigin {
            source: source.clone(),
            peer,
        })
    }

    /// The form cannot reacquire its peer after a pane or listing has
    /// changed. The checked ZIP worker must still verify the actual path.
    #[cfg(target_os = "linux")]
    pub fn is_extract_peer_current(&self, origin: &ExtractPeerOrigin) -> bool {
        self.ordinary_selection_origin()
            .is_some_and(|(source, _)| source == origin.source)
            && origin.peer.pane != self.active
            && self.is_visual_selection_current(&origin.peer)
            && self.get(origin.peer.pane).is_some_and(|workspace| {
                workspace.tab().error.is_none()
            })
    }

    pub fn is_edit_path_current(&self, origin: &EditPathOrigin) -> bool {
        self.edit_path_origin().as_ref() == Some(origin)
    }

    pub fn commit_edit_path(&mut self, origin: &EditPathOrigin, location: Location) -> bool {
        if !self.is_edit_path_current(origin) {
            return false;
        }
        let read = self
            .begin(origin.pane, location.path.clone(), Intent::Open)
            .expect("active pane exists");
        self.finish(read, Ok(location))
    }

    pub fn begin(&mut self, pane: PaneId, path: PathBuf, intent: Intent) -> Option<PaneRead> {
        Some(PaneRead {
            lifetime: self.lifetime,
            pane,
            ticket: self.get_mut(pane)?.begin(path, intent),
        })
    }
    pub fn finish(&mut self, read: PaneRead, result: Result<Location, String>) -> bool {
        self.lifetime == read.lifetime
            && self
                .get_mut(read.pane)
                .is_some_and(|model| model.finish(read.ticket, result))
    }
}

impl Default for Panes {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::Row;

    fn location(path: &str) -> Location {
        Location {
            name: path.into(),
            display_path: path.into(),
            path: path.into(),
            parent: None,
            crumbs: vec![],
            rows: vec![],
            #[cfg(target_os = "linux")]
            hidden_rows: vec![],
        }
    }
    fn path(panes: &Panes, pane: PaneId) -> Option<&std::path::Path> {
        panes
            .get(pane)?
            .tab()
            .location
            .as_ref()
            .map(|folder| folder.path.as_path())
    }

    fn listed_fixture() -> Location {
        use crate::navigation::{Kind, Row};
        let mut folder = location("/fixture");
        for (name, kind) in [
            ("summary.txt", Kind::File),
            ("reviews", Kind::Folder),
            ("notes.txt", Kind::File),
            ("notes.csv", Kind::File),
        ] {
            folder.rows.push(Row {
                name: name.into(),
                path: folder.path.join(name),
                kind,
                size: None,
                modified: None,
            });
        }
        folder
    }

    fn open_listed_fixture(panes: &mut Panes, pane: PaneId) {
        let loc = listed_fixture();
        let initial = panes.begin(pane, loc.path.clone(), Intent::Open).unwrap();
        assert!(panes.finish(initial, Ok(loc)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn no_match_reset_refuses_old_active_pane_even_after_switching_back() {
        use crate::workspace::NoMatchReset;
        let mut panes = Panes::new();
        open_listed_fixture(&mut panes, PaneId::Primary);
        let peer = panes.open_split();
        assert!(panes.primary_mut().tab_mut().set_query("missing".into()));
        assert!(panes.get_mut(peer).unwrap().tab_mut().set_query("notes".into()));
        let old = panes.folder_types_origin().unwrap();
        assert!(panes.activate(peer));
        assert!(!panes.reset_no_match(&old, NoMatchReset::Search));
        assert!(panes.activate(PaneId::Primary));
        assert!(!panes.reset_no_match(&old, NoMatchReset::Search));
        assert_eq!(panes.primary().tab().query(), "missing");
        let live = panes.folder_types_origin().unwrap();
        assert!(panes.reset_no_match(&live, NoMatchReset::Search));
        assert!(panes.primary().tab().query().is_empty());
        assert_eq!(panes.get(peer).unwrap().tab().query(), "notes");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn retry_requires_current_accepted_failure_of_exact_saved_split_target() {
        let mut panes = Panes::new();
        let primary = panes.begin(PaneId::Primary, "/primary".into(), Intent::Open).unwrap();
        assert!(panes.finish(primary, Ok(location("/primary"))));
        let held_primary = panes.primary().tab().location.clone().unwrap();
        let saved = PathBuf::from("/saved-peer");
        let mut other = Workspace::new();
        other.tab_mut().resume = Some(saved.clone());
        let peer = panes.attach_split(other).unwrap();
        assert!(panes.activate(peer));
        // A restored target and even an unrelated error do not mint a receipt.
        panes.active_mut().tab_mut().error = Some("display only".into());
        assert!(panes.failed_split_retry().is_none());
        let wrong = panes.begin(peer, "/not-the-saved-peer".into(), Intent::Open).unwrap();
        assert!(panes.finish(wrong, Err("unavailable".into())));
        assert!(panes.failed_split_retry().is_none());

        let stale = panes.begin(peer, saved.clone(), Intent::Open).unwrap();
        let read = panes.begin(peer, saved.clone(), Intent::Refresh).unwrap();
        assert!(!panes.finish(stale, Err("obsolete failure".into())));
        assert!(panes.failed_split_retry().is_none());
        assert!(panes.finish(read, Err("saved folder missing".into())));
        let offer = panes.failed_split_retry().unwrap();
        assert_eq!(offer.key(), (peer, panes.active().active));
        assert_eq!(panes.active().tab().reopen_path(), Some(saved.as_path()));
        assert!(panes.is_failed_split_retry_current(&offer));

        assert!(panes.activate(PaneId::Primary));
        assert!(!panes.is_failed_split_retry_current(&offer));
        assert!(panes.activate(peer));
        assert!(!panes.is_failed_split_retry_current(&offer));
        let new_offer = panes.failed_split_retry().unwrap();
        let manual_retry = panes.begin(peer, saved, Intent::Refresh).unwrap();
        assert!(!panes.is_failed_split_retry_current(&new_offer));
        assert!(panes.finish(manual_retry, Ok(location("/saved-peer"))));
        assert!(panes.failed_split_retry().is_none());
        assert!(Arc::ptr_eq(panes.primary().tab().location.as_ref().unwrap(), &held_primary));
    }

    fn measured_fixture() -> (Panes, PaneId, PathBuf) {
        let left = if cfg!(target_os = "windows") {
            PathBuf::from(r"C:\fixtures\measured")
        } else {
            PathBuf::from("/fixture/measured")
        };
        let mut checked = location(left.to_str().unwrap());
        let row = |name: &str, kind, size| Row {
            name: name.into(),
            path: left.join(name),
            kind,
            size,
            modified: None,
        };
        checked.rows = vec![
            row("Alpha", Kind::Folder, None),
            row("Beta", Kind::Folder, None),
            row("Delta", Kind::Folder, None),
            row("regular", Kind::File, Some(8)),
            row("Jump", Kind::Link, None),
        ];
        #[cfg(target_os = "linux")]
        {
            let mut hidden = row(".inert", Kind::Folder, None);
            hidden.name = "Charlie".into(); // Interleave with the public folder slots.
            checked.hidden_rows.push(hidden);
        }
        let mut panes = Panes::new();
        let initial = panes
            .begin(PaneId::Primary, left.clone(), Intent::Open)
            .unwrap();
        assert!(panes.finish(initial, Ok(checked)));
        let tab = panes.primary_mut().tab_mut();
        tab.view.sort_by(crate::folder_view::Sort::Size);
        tab.refresh_view();
        #[cfg(target_os = "linux")]
        assert!(tab.toggle_hidden());
        let peer = panes.open_split();
        let right = left.join("peer");
        let listing = location(right.to_str().unwrap());
        let read = panes.begin(peer, right, Intent::Open).unwrap();
        assert!(panes.finish(read, Ok(listing)));
        assert_eq!(panes.active_id(), PaneId::Primary);
        (panes, peer, left)
    }

    fn measure_fixture_group(
        panes: &Panes,
        origin: &PaneTypesOrigin,
    ) -> (PaneSizePlan, PreparedPaneMeasuredOrder) {
        let plan = panes.plan_pane_sizes(origin).unwrap();
        let observations = measured_fixture_observations(&plan);
        let proposal = panes
            .prepare_pane_measured_order(origin, &plan, &observations)
            .unwrap();
        (plan, proposal)
    }

    fn measured_fixture_observations(plan: &PaneSizePlan) -> Vec<Observation<'_>> {
        plan.child_hints()
            .map(|child| {
                let bytes = match child.to_str().unwrap() {
                    "Alpha" => 5,
                    "Beta" => 100,
                    "Delta" => 25,
                    other => panic!("unexpected fixture folder: {other}"),
                };
                Observation {
                    child,
                    outcome: measured_order::Outcome::Complete(bytes),
                }
            })
            .collect()
    }

    #[test]
    fn measured_reorder_keeps_display_only_peer_and_range_anchor_while_invalidating_old_positions()
    {
        let (mut panes, peer, left) = measured_fixture();
        let alpha = left.join("Alpha");
        let beta = left.join("Beta");
        let delta = left.join("Delta");
        let position = panes.visual_selection_origin(PaneId::Primary).unwrap();
        assert!(panes.edit_visual_selection(&position, &beta, SelectionEdit::Toggle));
        assert!(panes.edit_visual_selection(
            &position,
            &alpha,
            SelectionEdit::Range { add: false }
        ));
        let tab = panes.active().tab();
        let old_display = tab.display_order();
        let old_public = tab.visible_order();
        let old_location = tab.location.clone().unwrap();
        let old_summary = tab.visual_selection_summary();
        let old_selection_revision = tab.ordinary_selection_revision();
        assert_eq!(tab.visual_focus(), Some(alpha.as_path()));
        assert_eq!(tab.visual_selection_count(), 2);
        assert!(tab.visual_selected(&alpha) && tab.visual_selected(&beta));
        assert!(panes.ordinary_selection_origin().is_none());
        assert_eq!(&*old_public, &[0, 1, 2, 3, 4]);
        #[cfg(target_os = "linux")]
        assert_eq!(&*old_display, &[0, 1, 5, 2, 3, 4]);
        let peer_tab = panes.get(peer).unwrap().tab();
        let peer_public = peer_tab.visible_order();
        let peer_display = peer_tab.display_order();
        let peer_location = peer_tab.location.clone().unwrap();
        let origin = panes.folder_types_origin().unwrap();
        let (_, proposal) = measure_fixture_group(&panes, &origin);
        let committed = panes.commit_pane_measured_order(proposal).unwrap();
        assert!(committed.changed);
        assert!(!panes.is_folder_types_current(&origin));
        assert!(!panes.is_visual_selection_current(&position));
        assert!(panes.is_folder_types_current(&committed.origin));
        assert!(!panes.replace_from_marquee(&position, &old_display, &[0]));
        let tab = panes.active().tab();
        assert!(!Arc::ptr_eq(&old_public, &tab.visible_order()));
        assert!(!Arc::ptr_eq(&old_display, &tab.display_order()));
        assert!(Arc::ptr_eq(&old_location, tab.location.as_ref().unwrap()));
        assert_eq!(&*tab.visible_order(), &[1, 2, 0, 3, 4]);
        #[cfg(target_os = "linux")]
        assert_eq!(&*tab.display_order(), &[1, 2, 5, 0, 3, 4]);
        assert_eq!(tab.visual_focus(), Some(alpha.as_path()));
        assert_eq!(tab.visual_selection_summary(), old_summary);
        assert_eq!(tab.ordinary_selection_revision(), old_selection_revision);
        assert!(tab.visual_selected(&alpha) && tab.visual_selected(&beta));
        assert!(panes.ordinary_selection_origin().is_none());
        let after = panes.visual_selection_origin(PaneId::Primary).unwrap();
        assert!(panes.edit_visual_selection(&after, &delta, SelectionEdit::Range { add: false }));
        let tab = panes.active().tab();
        assert_eq!(tab.visual_focus(), Some(delta.as_path()));
        assert!(tab.visual_selected(&beta) && tab.visual_selected(&delta));
        assert!(!tab.visual_selected(&alpha));
        assert!(panes.ordinary_selection_origin().is_none());
        let peer_tab = panes.get(peer).unwrap().tab();
        assert!(Arc::ptr_eq(&peer_public, &peer_tab.visible_order()));
        assert!(Arc::ptr_eq(&peer_display, &peer_tab.display_order()));
        assert!(Arc::ptr_eq(
            &peer_location,
            peer_tab.location.as_ref().unwrap()
        ));
    }

    #[test]
    fn measured_noop_preserves_arcs_and_ordinary_choice_remains_the_same_path() {
        let (mut panes, _, left) = measured_fixture();
        let chosen = left.join("Alpha");
        let visual = panes.visual_selection_origin(PaneId::Primary).unwrap();
        assert!(panes.choose_visible_single(&visual, &chosen));
        let (ordinary, _) = panes.ordinary_selection_origin().unwrap();
        let origin = panes.folder_types_origin().unwrap();
        let (_, propose) = measure_fixture_group(&panes, &origin);
        let committed = panes.commit_pane_measured_order(propose).unwrap();
        assert!(committed.changed);
        let tab = panes.active().tab();
        let public = tab.visible_order();
        let display = tab.display_order();
        let current = panes.visual_selection_origin(PaneId::Primary).unwrap();
        let (_, propose) = measure_fixture_group(&panes, &committed.origin);
        let unchanged = panes.commit_pane_measured_order(propose).unwrap();
        assert!(!unchanged.changed);
        assert!(panes.is_folder_types_current(&committed.origin));
        assert!(panes.is_folder_types_current(&unchanged.origin));
        assert!(panes.is_visual_selection_current(&current));
        assert!(Arc::ptr_eq(&public, &panes.active().tab().visible_order()));
        assert!(Arc::ptr_eq(&display, &panes.active().tab().display_order()));
        let (after, row) = panes.ordinary_selection_origin().unwrap();
        assert_eq!(after, ordinary);
        assert_eq!(row.path, chosen);
    }

    #[test]
    fn unchanged_membership_does_not_reauthorize_stale_measurement_receipts() {
        type Invalidate = fn(&mut Panes, PaneId, &Path);
        let invalidate: [Invalidate; 6] = [
            |panes, _, _| {
                let tab = panes.active_mut().tab_mut();
                assert!(tab.set_query("Alpha".into()));
                assert!(tab.set_query(String::new()));
            },
            |panes, _, _| {
                let tab = panes.active_mut().tab_mut();
                assert!(tab.set_folder_types(FolderTypes::checked(true, [".txt"]).unwrap()));
                assert!(tab.set_folder_types(FolderTypes::default()));
            },
            |panes, peer, _| {
                assert!(panes.activate(peer));
                assert!(panes.activate(PaneId::Primary));
            },
            |panes, _, _| {
                let primary = panes.primary_mut();
                let original = primary.active;
                primary.open_tab();
                primary.activate(original);
            },
            |panes, _, path| {
                let exact_data = panes.active().tab().location.as_deref().unwrap().clone();
                let refresh = panes
                    .begin(PaneId::Primary, path.to_owned(), Intent::Refresh)
                    .unwrap();
                assert!(panes.finish(refresh, Ok(exact_data)));
            },
            |panes, _, _| {
                let tab = panes.active_mut().tab_mut();
                tab.view.sort_by(crate::folder_view::Sort::Size);
                tab.refresh_view();
                tab.view.sort_by(crate::folder_view::Sort::Size);
                tab.refresh_view();
            },
        ];
        for invalidate in invalidate {
            let (mut panes, peer, left) = measured_fixture();
            let original = panes.folder_types_origin().unwrap();
            let (plan, proposal) = measure_fixture_group(&panes, &original);
            let original_order = panes.active().tab().visible_order();
            invalidate(&mut panes, peer, &left);
            let current_order = panes.active().tab().visible_order();
            assert_eq!(original_order, current_order);
            assert!(!panes.is_folder_types_current(&original));
            let observations = measured_fixture_observations(&plan);
            assert_eq!(
                panes
                    .prepare_pane_measured_order(&original, &plan, &observations)
                    .err(),
                Some(MeasuredOrderRejection::StaleProjection)
            );
            assert_eq!(
                panes.commit_pane_measured_order(proposal).err(),
                Some(MeasuredOrderRejection::StaleProjection)
            );
            assert!(Arc::ptr_eq(
                &current_order,
                &panes.active().tab().visible_order()
            ));
        }
    }

    #[test]
    fn a_fresh_activation_cannot_rebind_a_proposal_with_identical_arcs() {
        let (mut panes, peer, _) = measured_fixture();
        let original = panes.folder_types_origin().unwrap();
        let (_, proposal) = measure_fixture_group(&panes, &original);
        let public = panes.active().tab().visible_order();
        let display = panes.active().tab().display_order();
        assert!(panes.activate(peer));
        assert!(panes.activate(PaneId::Primary));
        let fresh = panes.folder_types_origin().unwrap();
        assert!(Arc::ptr_eq(&original.view.location, &fresh.view.location));
        assert!(Arc::ptr_eq(&original.view.order, &fresh.view.order));
        assert_eq!(
            panes.commit_pane_measured_order(proposal).err(),
            Some(MeasuredOrderRejection::StaleProjection)
        );
        assert!(panes.is_folder_types_current(&fresh));
        assert!(Arc::ptr_eq(&public, &panes.active().tab().visible_order()));
        assert!(Arc::ptr_eq(&display, &panes.active().tab().display_order()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hidden_snapshot_is_ephemeral_checked_and_display_only() {
        use crate::navigation::{Kind, read_location};
        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path();
        let left = home.join("left");
        let next = home.join("next");
        std::fs::create_dir_all(left.join(".private-folder")).unwrap();
        std::fs::create_dir(&next).unwrap();
        let public = left.join("notes.txt");
        let hidden = left.join(".private.txt");
        std::fs::write(&public, "public").unwrap();
        std::fs::write(&hidden, "private").unwrap();
        std::os::unix::fs::symlink(&next, left.join(".private-link")).unwrap();

        let mut panes = Panes::new();
        let primary = PaneId::Primary;
        let open = panes.begin(primary, left.clone(), Intent::Open).unwrap();
        let listing = read_location(home, &left).unwrap();
        assert_eq!(listing.rows.len(), 1);
        assert_eq!(listing.hidden_rows.len(), 3);
        assert!(listing.hidden_rows.iter().any(|row| row.kind == Kind::Link));
        assert!(panes.finish(open, Ok(listing)));

        let tab = panes.primary_mut().tab_mut();
        assert_eq!(&*tab.display_order(), &[0]);
        assert!(tab.toggle_hidden());
        assert_eq!(&*tab.visible_order(), &[0]);
        assert_eq!(tab.display_order().len(), 4);
        assert_eq!(tab.display_index(&public), Some(3));
        assert_eq!(tab.display_index(&hidden), None);

        let other = panes.open_split();
        let l = panes.primary().tab();
        let r = panes.get(other).unwrap().tab();
        assert!(std::sync::Arc::ptr_eq(
            l.location.as_ref().unwrap(),
            r.location.as_ref().unwrap()
        ));
        assert!(!r.show_hidden());
        assert_eq!(&*r.display_order(), &[0]);

        let visible = panes.visual_selection_origin(primary).unwrap();
        assert!(!panes.choose_visible_single(&visible, &hidden));
        assert!(!panes.edit_visual_selection(&visible, &hidden, SelectionEdit::Toggle));
        assert!(panes.edit_visual_selection(&visible, &public, SelectionEdit::Replace));
        assert!(panes.primary().tab().actionable_single().is_none());
        let (restored, _, _) =
            crate::session::Snapshot::capture(&panes, Default::default(), Default::default())
                .restore();
        assert!(!restored.primary().tab().show_hidden());

        let tab = panes.primary_mut().tab_mut();
        assert!(tab.set_query(".private".into()));
        assert_eq!(tab.display_order().len(), 3);
        assert_eq!(tab.visual_selection_count(), 0);
        assert!(tab.visual_focus().is_none());
        let refresh = panes.begin(primary, left.clone(), Intent::Refresh).unwrap();
        assert!(!panes.primary_mut().tab_mut().toggle_hidden());
        assert!(panes.finish(refresh, read_location(home, &left)));
        assert!(panes.primary().tab().show_hidden());
        let open = panes.begin(primary, next.clone(), Intent::Open).unwrap();
        assert!(panes.finish(open, read_location(home, &next)));
        assert!(!panes.primary().tab().show_hidden());
        let back = panes.begin(primary, left.clone(), Intent::Back).unwrap();
        assert!(panes.finish(back, read_location(home, &left)));
        assert_eq!(&*panes.primary().tab().display_order(), &[0]);
        assert!(!panes.primary().tab().show_hidden());
    }

    #[test]
    fn ordinary_selection_scope_survives_view_preferences_but_never_aba() {
        use crate::folder_view::{Layout, Sort};
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        let notes = Path::new("/fixture/notes.txt");
        let summary = Path::new("/fixture/summary.txt");
        open_listed_fixture(&mut panes, pane);
        let choose = |panes: &mut Panes, path| {
            let origin = panes.visual_selection_origin(pane).unwrap();
            assert!(panes.choose_visible_single(&origin, path));
        };
        let scope = |panes: &Panes| panes.ordinary_selection_origin().unwrap().0;
        choose(&mut panes, notes);
        let first = scope(&panes);
        {
            let tab = panes.primary_mut().tab_mut();
            tab.view.layout = Layout::Grid;
            tab.view.sort = Sort::Modified;
            tab.refresh_view();
            tab.set_query("notes".into());
        }
        assert_eq!(scope(&panes), first);
        {
            let tab = panes.primary_mut().tab_mut();
            tab.set_query("summary".into());
        }
        assert!(panes.ordinary_selection_origin().is_none());
        panes.primary_mut().tab_mut().set_query("".into());
        let after_filter = scope(&panes);
        assert_ne!(after_filter, first);

        choose(&mut panes, summary);
        choose(&mut panes, notes);
        let after_selection = scope(&panes);
        assert_ne!(after_selection, after_filter);
        let other = panes.open_split();
        panes.activate(other);
        assert!(panes.ordinary_selection_origin().is_none());
        panes.activate(pane);
        let after_pane = scope(&panes);
        assert_ne!(after_pane, after_selection);
        let tab = panes.primary().tab().id;
        panes.primary_mut().open_tab();
        panes.primary_mut().activate(tab);
        let after_tab = scope(&panes);
        assert_ne!(after_tab, after_pane);
        let projection = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.edit_visual_selection(&projection, notes, SelectionEdit::Replace));
        assert!(panes.ordinary_selection_origin().is_none());
        choose(&mut panes, notes);
        assert_ne!(scope(&panes), after_tab);
    }

    #[test]
    fn visual_edits_bootstrap_a_visible_singleton_but_never_set_chosen() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        open_listed_fixture(&mut panes, pane);
        let notes = Path::new("/fixture/notes.txt");
        let summary = Path::new("/fixture/summary.txt");
        panes.primary_mut().tab_mut().chosen = Some(notes.to_owned());
        let tab = panes.primary().tab();
        assert_eq!(tab.visual_focus(), Some(notes));
        assert!(tab.visual_selected(notes));
        assert_eq!(tab.visual_selection_count(), 1);
        assert_eq!(tab.chosen.as_deref(), Some(notes));

        let shown = panes.visual_selection_origin(pane).unwrap();
        assert!(!panes.edit_visual_selection(
            &shown,
            Path::new("/other/notes.txt"),
            SelectionEdit::Toggle
        ));
        assert_eq!(panes.primary().tab().chosen.as_deref(), Some(notes));
        assert!(panes.edit_visual_selection(&shown, summary, SelectionEdit::Toggle));
        let tab = panes.primary().tab();
        assert_eq!(tab.visual_selection_count(), 2);
        assert!(tab.visual_selected(notes) && tab.visual_selected(summary));
        assert_eq!(tab.visual_focus(), Some(summary));
        assert!(tab.chosen.is_none());

        assert!(panes.edit_visual_selection(&shown, summary, SelectionEdit::Toggle));
        let tab = panes.primary().tab();
        assert_eq!(tab.visual_selection_count(), 1);
        assert!(tab.visual_selected(notes));
        assert!(!tab.visual_selected(summary));
        assert_eq!(tab.visual_focus(), Some(summary));
        assert!(
            tab.chosen.is_none(),
            "visual singleton is not a legacy action target"
        );
        assert!(tab.actionable_single().is_none());
        assert!(panes.choose_visible_single(&shown, notes));
        let tab = panes.primary().tab();
        assert!(!tab.visual_selection_active());
        assert_eq!(tab.chosen.as_deref(), Some(notes));
        assert_eq!(
            tab.actionable_single().map(|row| row.path.as_path()),
            Some(notes)
        );
        assert_eq!(tab.visual_selection_count(), 1);
    }

    #[test]
    fn marquee_release_is_bound_to_active_display_and_never_adopts_a_target() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        open_listed_fixture(&mut panes, pane);
        let view = panes.visual_selection_origin(pane).unwrap();
        let order = panes.primary().tab().display_order();
        assert!(!panes.replace_from_marquee(&view, &Arc::from(order.as_ref()), &[0]));
        assert!(!panes.replace_from_marquee(&view, &order, &[order.len()]));
        assert!(panes.replace_from_marquee(&view, &order, &[0, 0]));
        assert_eq!(panes.primary().tab().visual_selection_count(), 1);
        assert!(panes.primary().tab().actionable_single().is_none());
        let split = panes.open_split();
        assert!(panes.activate(split));
        assert!(!panes.replace_from_marquee(&view, &order, &[]));
        assert_eq!(panes.primary().tab().visual_selection_count(), 1);
        assert_eq!(panes.active().tab().visual_selection_count(), 0);
        assert!(panes.activate(pane));
        assert!(panes.replace_from_marquee(&view, &order, &[]));
        assert!(panes.active().tab().visual_selection_active());
        assert!(panes.active().tab().actionable_single().is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn marquee_rejects_display_only_slot_even_when_it_shares_the_current_display_arc() {
        use crate::navigation::{Kind, Row};
        let pane = PaneId::Primary;
        let mut panes = Panes::new();
        let mut listed = listed_fixture();
        listed.hidden_rows.push(Row {
            name: ".private".into(),
            path: PathBuf::from("/fixture/.private"),
            kind: Kind::File,
            size: None,
            modified: None,
        });
        let initial = panes
            .begin(pane, listed.path.clone(), Intent::Open)
            .unwrap();
        assert!(panes.finish(initial, Ok(listed)));
        let old_display = panes.active().tab().display_order();
        assert!(panes.active_mut().tab_mut().toggle_hidden());
        let view = panes.visual_selection_origin(pane).unwrap();
        let tab = panes.active().tab();
        let order = tab.display_order();
        let public = tab.location.as_ref().unwrap().rows.len();
        let hidden_slot = order.iter().position(|&raw| raw >= public).unwrap();
        let ordinary_slot = order.iter().position(|&raw| raw < public).unwrap();
        assert!(!panes.replace_from_marquee(&view, &old_display, &[0]));
        assert!(!panes.replace_from_marquee(&view, &order, &[ordinary_slot, hidden_slot]));
        assert_eq!(panes.active().tab().visual_selection_count(), 0);
        assert!(panes.replace_from_marquee(&view, &order, &[ordinary_slot]));
        assert_eq!(panes.active().tab().visual_selection_count(), 1);
        assert!(panes.active().tab().actionable_single().is_none());
    }

    #[test]
    fn select_all_uses_the_exact_active_filtered_tab_and_preserves_its_focus() {
        let mut panes = Panes::new();
        let primary = PaneId::Primary;
        open_listed_fixture(&mut panes, primary);
        let peer = panes.open_split();
        let peer_view = panes.visual_selection_origin(peer).unwrap();
        let notes = Path::new("/fixture/notes.txt");
        let csv = Path::new("/fixture/notes.csv");
        let summary = Path::new("/fixture/summary.txt");
        assert!(panes.choose_visible_single(&peer_view, summary));
        assert!(!panes.select_all_visible(&peer_view));

        let before = panes.visual_selection_origin(primary).unwrap();
        assert!(panes.choose_visible_single(&before, notes));
        let ordinary_generation = panes.active().tab().ordinary_selection_revision();
        let tab = panes.active_mut().tab_mut();
        tab.view.layout = crate::folder_view::Layout::Grid;
        assert!(tab.set_query("notes".into()));
        assert!(!panes.select_all_visible(&before));
        let matching = panes.visual_selection_origin(primary).unwrap();
        assert!(panes.select_all_visible(&matching));

        let tab = panes.active().tab();
        assert_eq!(tab.visual_selection_count(), 2);
        assert!(tab.visual_selected(notes) && tab.visual_selected(csv));
        assert!(!tab.visual_selected(summary));
        assert_eq!(tab.visual_focus(), Some(notes));
        assert!(tab.ordinary_selection_revision() > ordinary_generation);
        assert!(tab.chosen.is_none() && tab.actionable_single().is_none());
        assert_eq!(
            panes
                .get(peer)
                .unwrap()
                .tab()
                .actionable_single()
                .unwrap()
                .path,
            summary
        );

        assert!(panes.active_mut().tab_mut().set_query("notes.csv".into()));
        let single = panes.visual_selection_origin(primary).unwrap();
        assert!(panes.choose_visible_single(&single, csv));
        assert!(panes.select_all_visible(&single));
        let tab = panes.active().tab();
        assert_eq!(tab.visual_selection_count(), 1);
        assert_eq!(tab.visual_focus(), Some(csv));
        assert!(tab.actionable_single().is_none());

        assert!(panes.active_mut().tab_mut().set_query("no match".into()));
        assert!(!panes.select_all_visible(&panes.visual_selection_origin(primary).unwrap()));
        assert_eq!(panes.active().tab().visual_selection_count(), 0);
        assert!(panes.active().tab().actionable_single().is_none());
    }

    #[test]
    fn select_all_is_atomic_at_the_shared_visual_selection_cap() {
        use crate::navigation::{Kind, Row};
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        let mut folder = location("/fixture");
        for index in 0..crate::marquee::MAX_SLOTS + 1 {
            let name = if index == crate::marquee::MAX_SLOTS {
                "spare.txt".to_string()
            } else {
                format!("item-{index:05}.txt")
            };
            let path = folder.path.join(&name);
            folder.rows.push(Row {
                name,
                path,
                kind: Kind::File,
                size: Some(1),
                modified: None,
            });
        }
        let first = folder.path.join("item-00000.txt");
        let read = panes
            .begin(pane, folder.path.clone(), Intent::Open)
            .unwrap();
        assert!(panes.finish(read, Ok(folder)));
        let too_many = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.choose_visible_single(&too_many, &first));
        assert!(!panes.select_all_visible(&too_many));
        assert_eq!(
            panes.active().tab().actionable_single().unwrap().path,
            first
        );

        assert!(panes.active_mut().tab_mut().set_query("item-".into()));
        let capped = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.select_all_visible(&capped));
        let tab = panes.active().tab();
        assert_eq!(tab.visual_selection_count(), crate::marquee::MAX_SLOTS);
        assert_eq!(
            tab.visual_selection_summary().unwrap().known_file_bytes,
            crate::marquee::MAX_SLOTS as u64
        );
        assert!(tab.actionable_single().is_none());

        assert!(panes.active_mut().tab_mut().set_query("".into()));
        let too_many = panes.visual_selection_origin(pane).unwrap();
        assert!(!panes.select_all_visible(&too_many));
        let tab = panes.active().tab();
        assert_eq!(tab.visual_selection_count(), crate::marquee::MAX_SLOTS);
        assert!(!tab.visual_selected(Path::new("/fixture/spare.txt")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn select_all_does_not_adopt_hidden_rows_when_opted_into_display() {
        use crate::navigation::{Kind, Row};
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        let mut folder = listed_fixture();
        let hidden = folder.path.join(".notes");
        folder.hidden_rows.push(Row {
            name: ".notes".into(),
            path: hidden.clone(),
            kind: Kind::File,
            size: None,
            modified: None,
        });
        let read = panes
            .begin(pane, folder.path.clone(), Intent::Open)
            .unwrap();
        assert!(panes.finish(read, Ok(folder)));
        let tab = panes.active_mut().tab_mut();
        assert!(tab.toggle_hidden());
        assert!(tab.set_query("notes".into()));
        assert_eq!(tab.display_order().len(), 3);
        let view = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.select_all_visible(&view));
        assert_eq!(panes.active().tab().visual_selection_count(), 2);
        assert!(!panes.active().tab().visual_selected(&hidden));
    }

    #[test]
    fn pane_types_edits_follow_actual_listing_and_only_the_active_exact_receipt() {
        use crate::folder_view::Filter;
        let mut panes = Panes::new();
        let left = PaneId::Primary;
        open_listed_fixture(&mut panes, left);
        let right = panes.open_split();
        let left_receipt = panes.folder_types_origin().unwrap();
        assert!(panes.activate(right));
        assert!(panes.activate(left));
        let txt = FolderTypes::checked(false, [".txt"]).unwrap();
        assert!(!panes.set_folder_types(&left_receipt, txt.clone()));

        assert!(panes.active_mut().tab_mut().set_query("summary".into()));
        assert_eq!(panes.active().tab().visible_order().len(), 1);
        let choices = panes.active().tab().folder_type_choices();
        assert_eq!(
            choices
                .extensions
                .iter()
                .map(Box::as_ref)
                .collect::<Vec<_>>(),
            [".csv", ".txt"]
        );
        let matching = panes.folder_types_origin().unwrap();
        assert!(panes.set_folder_types(&matching, txt.clone()));
        assert!(!panes.set_folder_types(&matching, FolderTypes::default()));
        assert_eq!(panes.active().tab().visible_order().len(), 1);
        assert!(!panes.get(right).unwrap().tab().folder_types().is_active());

        let tab = panes.active_mut().tab_mut();
        tab.view.filter = Filter::Folders;
        tab.refresh_view();
        assert!(tab.visible_order().is_empty());
        let edit = panes.folder_types_origin().unwrap();
        assert!(panes.set_folder_types(&edit, FolderTypes::default()));
        assert_eq!(panes.active().tab().view.filter, Filter::Folders);
        assert_eq!(panes.active().tab().query(), "summary");
    }

    #[test]
    fn pane_types_survive_refresh_but_not_navigation_and_do_not_revive_a_target() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        open_listed_fixture(&mut panes, pane);
        let csv = Path::new("/fixture/notes.csv");
        let selection = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.choose_visible_single(&selection, csv));
        let pick = panes.folder_types_origin().unwrap();
        let txt = FolderTypes::checked(false, [".txt"]).unwrap();
        assert!(panes.set_folder_types(&pick, txt.clone()));
        assert!(panes.active().tab().actionable_single().is_none());
        let clear = panes.folder_types_origin().unwrap();
        assert!(panes.set_folder_types(&clear, FolderTypes::default()));
        assert!(panes.active().tab().actionable_single().is_none());

        let pick = panes.folder_types_origin().unwrap();
        assert!(panes.set_folder_types(&pick, txt.clone()));
        let stale = panes.folder_types_origin().unwrap();
        let refresh = panes
            .begin(pane, "/fixture".into(), Intent::Refresh)
            .unwrap();
        assert!(!panes.set_folder_types(&stale, FolderTypes::default()));
        assert!(panes.finish(refresh, Ok(listed_fixture())));
        assert_eq!(*panes.active().tab().folder_types(), txt);
        assert!(!panes.set_folder_types(&stale, FolderTypes::default()));
        let next = panes.begin(pane, "/another".into(), Intent::Open).unwrap();
        assert!(panes.finish(next, Ok(location("/another"))));
        assert!(!panes.active().tab().folder_types().is_active());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn size_plan_uses_the_asserted_public_projection_not_hidden_or_peer() {
        let mut panes = Panes::new();
        let left = PaneId::Primary;
        let mut folder = listed_fixture();
        let hidden = crate::navigation::Row {
            name: ".hidden".into(),
            path: folder.path.join(".hidden"),
            kind: Kind::Folder,
            size: None,
            modified: None,
        };
        folder.hidden_rows.push(hidden);
        let load = panes
            .begin(left, folder.path.clone(), Intent::Open)
            .unwrap();
        assert!(panes.finish(load, Ok(folder)));
        assert!(panes.active_mut().tab_mut().toggle_hidden());
        let right = panes.open_split();
        panes.active_mut().tab_mut().set_query("reviews".into());
        let exact = panes.folder_types_origin().unwrap();
        let plan = panes.plan_pane_sizes(&exact).unwrap();
        assert_eq!(
            plan.child_hints().collect::<Vec<_>>(),
            [std::ffi::OsStr::new("reviews")]
        );
        assert!(panes.ordinary_selection_origin().is_none());
        panes.active_mut().tab_mut().set_query(String::new());
        assert_eq!(
            panes.plan_pane_sizes(&exact),
            Err(crate::pane_sizes::Rejected::StaleProjection)
        );
        let exact = panes.folder_types_origin().unwrap();
        let plan = panes.plan_pane_sizes(&exact).unwrap();
        assert_eq!(
            plan.child_hints().collect::<Vec<_>>(),
            [std::ffi::OsStr::new("reviews")]
        );
        assert!(panes.activate(right));
        assert!(panes.activate(left));
        assert_eq!(
            panes.plan_pane_sizes(&exact),
            Err(crate::pane_sizes::Rejected::StaleProjection)
        );
    }

    #[test]
    fn checked_search_reveal_clears_only_source_projection_and_is_visual_only() {
        use crate::folder_view::Filter;
        let mut panes = Panes::new();
        let left = PaneId::Primary;
        let parent = Path::new("/fixture");
        let hit = parent.join("notes.csv");
        let old = parent.join("summary.txt");
        open_listed_fixture(&mut panes, left);
        let right = panes.open_split();
        assert!(panes.activate(right));
        let types_origin = panes.folder_types_origin().unwrap();
        let txt = FolderTypes::checked(false, [".txt"]).unwrap();
        assert!(panes.set_folder_types(&types_origin, txt.clone()));
        panes.active_mut().tab_mut().set_query("notes".into());
        let peer = panes.active().tab().visible_order();
        assert!(panes.activate(left));
        let types_origin = panes.folder_types_origin().unwrap();
        assert!(panes.set_folder_types(&types_origin, txt.clone()));
        let tab = panes.active_mut().tab_mut();
        tab.view.filter = Filter::Files;
        tab.set_query("summary".into());
        let choice = panes.visual_selection_origin(left).unwrap();
        assert!(panes.choose_visible_single(&choice, &old));
        let (ordinary, _) = panes.ordinary_selection_origin().unwrap();
        let origin = panes.active_folder_origin().unwrap();
        assert_eq!(panes.active().tab().display_index(&hit), None);

        let mut missing = listed_fixture();
        missing.rows.retain(|row| row.path != hit);
        assert_eq!(
            panes.commit_search_reveal(&origin, missing, parent, &hit, Kind::File),
            None
        );
        let mut wrong_kind = listed_fixture();
        wrong_kind
            .rows
            .iter_mut()
            .find(|row| row.path == hit)
            .unwrap()
            .kind = Kind::Folder;
        assert_eq!(
            panes.commit_search_reveal(&origin, wrong_kind, parent, &hit, Kind::File),
            None
        );
        #[cfg(target_os = "linux")]
        {
            let mut hidden = listed_fixture();
            let removed = hidden.rows.pop().unwrap();
            assert_eq!(removed.path, hit);
            hidden.hidden_rows.push(removed);
            assert_eq!(
                panes.commit_search_reveal(&origin, hidden, parent, &hit, Kind::File),
                None
            );
        }
        let mut linked = listed_fixture();
        linked
            .rows
            .iter_mut()
            .find(|row| row.path == hit)
            .unwrap()
            .kind = Kind::Link;
        assert_eq!(
            panes.commit_search_reveal(&origin, linked, parent, &hit, Kind::Link),
            None
        );
        assert_eq!(
            panes.commit_search_reveal(
                &origin,
                listed_fixture(),
                Path::new("/not-parent"),
                &hit,
                Kind::File
            ),
            None
        );
        let untouched = panes.active().tab();
        assert_eq!(untouched.query(), "summary");
        assert_eq!(untouched.view.filter, Filter::Files);
        assert_eq!(*untouched.folder_types(), txt);
        assert_eq!(panes.ordinary_selection_origin().unwrap().0, ordinary);

        let index = panes
            .commit_search_reveal(&origin, listed_fixture(), parent, &hit, Kind::File)
            .unwrap();
        let tab = panes.active().tab();
        assert_eq!(tab.display_index(&hit), Some(index));
        assert_eq!(tab.visual_focus(), Some(hit.as_path()));
        assert!(tab.visual_selected(&hit));
        assert_eq!(tab.visual_selection_count(), 1);
        assert_eq!(tab.query(), "");
        assert_eq!(tab.view.filter, Filter::All);
        assert!(!tab.folder_types().is_active());
        assert!(panes.ordinary_selection_origin().is_none());
        assert!(!panes.is_active_folder_current(&origin));
        let right = panes.get(right).unwrap().tab();
        assert_eq!(*right.folder_types(), txt);
        assert_eq!(right.query(), "notes");
        assert!(Arc::ptr_eq(&right.visible_order(), &peer));
    }

    #[test]
    fn search_reveal_cannot_land_after_tab_pane_or_listing_epoch_changes() {
        let mut panes = Panes::new();
        let left = PaneId::Primary;
        let parent = Path::new("/fixture");
        let hit = parent.join("notes.csv");
        open_listed_fixture(&mut panes, left);
        let tab = panes.active().active;
        let right = panes.open_split();
        let txt = FolderTypes::checked(false, [".txt"]).unwrap();
        assert!(panes.set_folder_types(&panes.folder_types_origin().unwrap(), txt.clone()));

        let origin = panes.active_folder_origin().unwrap();
        assert!(panes.activate(right));
        assert!(panes.activate(left));
        assert_eq!(
            panes.commit_search_reveal(&origin, listed_fixture(), parent, &hit, Kind::File),
            None
        );

        let origin = panes.active_folder_origin().unwrap();
        panes.active_mut().open_tab();
        panes.active_mut().activate(tab);
        assert_eq!(
            panes.commit_search_reveal(&origin, listed_fixture(), parent, &hit, Kind::File),
            None
        );

        let origin = panes.active_folder_origin().unwrap();
        let newer = panes.begin(left, parent.into(), Intent::Refresh).unwrap();
        assert_eq!(
            panes.commit_search_reveal(&origin, listed_fixture(), parent, &hit, Kind::File),
            None
        );
        assert!(panes.finish(newer, Ok(listed_fixture())));
        assert_eq!(
            panes.commit_search_reveal(&origin, listed_fixture(), parent, &hit, Kind::File),
            None
        );
        assert_eq!(*panes.active().tab().folder_types(), txt);

        let origin = panes.active_folder_origin().unwrap();
        let mut replacement = Panes::new();
        open_listed_fixture(&mut replacement, left);
        assert_eq!(
            replacement.commit_search_reveal(&origin, listed_fixture(), parent, &hit, Kind::File),
            None
        );
        assert!(replacement.active().tab().visual_focus().is_none());
    }

    #[test]
    fn visual_range_uses_current_sort_and_filter_prunes_without_resurrection() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        open_listed_fixture(&mut panes, pane);
        let folder = Path::new("/fixture/reviews");
        let csv = Path::new("/fixture/notes.csv");
        let txt = Path::new("/fixture/notes.txt");
        let summary = Path::new("/fixture/summary.txt");
        let original = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.edit_visual_selection(&original, summary, SelectionEdit::Replace));
        assert!(panes.edit_visual_selection(&original, txt, SelectionEdit::Range { add: false }));
        assert_eq!(panes.primary().tab().visual_selection_count(), 2);
        assert!(!panes.primary().tab().visual_selected(csv));

        let tab = panes.primary_mut().tab_mut();
        tab.view.sort_by(crate::folder_view::Sort::Name);
        tab.refresh_view();
        assert!(tab.visual_selected(summary) && tab.visual_selected(txt));
        assert!(!panes.edit_visual_selection(&original, csv, SelectionEdit::Range { add: false }));
        let sorted = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.edit_visual_selection(&sorted, folder, SelectionEdit::Toggle));
        assert!(panes.edit_visual_selection(&sorted, csv, SelectionEdit::Range { add: true }));
        assert_eq!(panes.primary().tab().visual_selection_count(), 4);

        panes.primary_mut().tab_mut().view.layout = crate::folder_view::Layout::Grid;
        assert!(!panes.edit_visual_selection(&sorted, folder, SelectionEdit::Toggle));
        let tab = panes.primary_mut().tab_mut();
        assert_eq!(tab.visual_selection_count(), 4);
        tab.view.filter = crate::folder_view::Filter::Files;
        tab.refresh_view();
        assert_eq!(tab.visual_selection_count(), 3);
        assert!(tab.set_query("summary".into()));
        assert_eq!(tab.visual_selection_count(), 1);
        assert_eq!(tab.visual_focus(), Some(summary));
        assert!(tab.set_query(String::new()));
        tab.view.filter = crate::folder_view::Filter::All;
        tab.refresh_view();
        assert_eq!(tab.visual_selection_count(), 1);
        assert!(!tab.visual_selected(folder) && !tab.visual_selected(csv));

        let clear = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.edit_visual_selection(&clear, csv, SelectionEdit::Range { add: false }));
        let tab = panes.primary().tab();
        assert_eq!(tab.visual_selection_count(), 3);
        assert!(
            tab.visual_selected(summary) && tab.visual_selected(txt) && tab.visual_selected(csv)
        );
        assert!(!tab.visual_selected(folder));
    }

    #[test]
    fn compress_uses_exact_order_and_rejects_membership_or_pane_aba() {
        let mut panes = Panes::new();
        let left = PaneId::Primary;
        open_listed_fixture(&mut panes, left);
        let right = panes.open_split();
        let txt = Path::new("/fixture/notes.txt");
        let csv = Path::new("/fixture/notes.csv");
        let view = panes.visual_selection_origin(left).unwrap();
        assert!(panes.edit_visual_selection(&view, txt, SelectionEdit::Replace));
        assert!(panes.edit_visual_selection(&view, csv, SelectionEdit::Toggle));
        let receipt = panes.compress_selection().unwrap();
        let rows = panes.compress_selection_rows(&receipt).unwrap();
        let expected = panes.active().tab().visible_rows()
            .filter(|row| row.path == txt || row.path == csv)
            .map(|row| row.path.as_path()).collect::<Vec<_>>();
        assert_eq!(rows.iter().map(|row| row.path.as_path()).collect::<Vec<_>>(), expected);
        assert!(panes.edit_visual_selection(&view, csv, SelectionEdit::Toggle));
        assert!(panes.edit_visual_selection(&view, csv, SelectionEdit::Toggle));
        assert!(panes.compress_selection_rows(&receipt).is_none());
        let receipt = panes.compress_selection().unwrap();
        assert!(panes.activate(right));
        assert!(panes.compress_selection().is_none());
        assert!(panes.activate(left));
        assert!(panes.compress_selection_rows(&receipt).is_none());
    }

    #[test]
    fn compress_never_drops_a_selected_folder_to_make_a_file_only_subset() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        open_listed_fixture(&mut panes, pane);
        let view = panes.visual_selection_origin(pane).unwrap();
        for (path, edit) in [
            ("/fixture/notes.txt", SelectionEdit::Replace),
            ("/fixture/notes.csv", SelectionEdit::Toggle),
            ("/fixture/reviews", SelectionEdit::Toggle),
        ] {
            assert!(panes.edit_visual_selection(&view, Path::new(path), edit));
        }
        assert_eq!(panes.active().tab().visual_selection_count(), 3);
        assert!(panes.compress_selection().is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn compress_selection_keeps_public_cohort_with_display_only_hidden_sibling() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        let mut fixture = listed_fixture();
        fixture.hidden_rows.push(crate::navigation::Row {
            name: ".hidden.txt".into(),
            path: "/fixture/.hidden.txt".into(),
            kind: Kind::File,
            size: Some(4),
            modified: None,
        });
        let open = panes.begin(pane, fixture.path.clone(), Intent::Open).unwrap();
        assert!(panes.finish(open, Ok(fixture)));
        assert!(panes.primary_mut().tab_mut().toggle_hidden());
        let view = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.primary().tab().display_order().iter().any(|&index| index >= view.location.rows.len()));
        assert!(panes.edit_visual_selection(&view, Path::new("/fixture/notes.txt"), SelectionEdit::Replace));
        assert!(panes.edit_visual_selection(&view, Path::new("/fixture/notes.csv"), SelectionEdit::Toggle));
        let receipt = panes.compress_selection().unwrap();
        assert_eq!(panes.compress_selection_rows(&receipt).unwrap().len(), 2);
        assert!(!panes.edit_visual_selection(&view, Path::new("/fixture/.hidden.txt"), SelectionEdit::Toggle));
    }

    #[test]
    fn compress_selection_rejects_a_nine_file_cohort() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        let mut fixture = location("/fixture");
        for i in 0..9 {
            let name = format!("file-{i}.txt");
            fixture.rows.push(crate::navigation::Row {
                path: fixture.path.join(&name),
                name,
                kind: Kind::File,
                size: Some(2),
                modified: None,
            });
        }
        let open = panes.begin(pane, fixture.path.clone(), Intent::Open).unwrap();
        assert!(panes.finish(open, Ok(fixture)));
        let view = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.select_all_visible(&view));
        assert_eq!(panes.active().tab().visual_selection_count(), 9);
        assert!(panes.compress_selection().is_none());
    }

    #[test]
    fn visual_tokens_freeze_during_read_and_refresh_drops_same_path_group() {
        let mut panes = Panes::new();
        let pane = PaneId::Primary;
        let notes = Path::new("/fixture/notes.txt");
        let summary = Path::new("/fixture/summary.txt");
        open_listed_fixture(&mut panes, pane);
        let old = panes.visual_selection_origin(pane).unwrap();
        assert!(panes.edit_visual_selection(&old, notes, SelectionEdit::Replace));
        assert!(panes.edit_visual_selection(&old, summary, SelectionEdit::Toggle));
        let obsolete = panes
            .begin(pane, "/fixture".into(), Intent::Refresh)
            .unwrap();
        let latest = panes
            .begin(pane, "/fixture".into(), Intent::Refresh)
            .unwrap();
        assert!(panes.visual_selection_origin(pane).is_none());
        assert!(!panes.edit_visual_selection(&old, summary, SelectionEdit::Toggle));
        assert!(!panes.finish(obsolete, Ok(listed_fixture())));
        assert_eq!(panes.primary().tab().visual_selection_count(), 2);
        assert!(panes.finish(latest, Err("not available".into())));
        assert!(!panes.edit_visual_selection(&old, summary, SelectionEdit::Toggle));
        assert_eq!(panes.primary().tab().visual_selection_count(), 2);

        let fresh = panes.visual_selection_origin(pane).unwrap();
        let refresh = panes
            .begin(pane, "/fixture".into(), Intent::Refresh)
            .unwrap();
        assert!(panes.finish(refresh, Ok(listed_fixture())));
        assert!(!panes.edit_visual_selection(&fresh, notes, SelectionEdit::Toggle));
        let tab = panes.primary().tab();
        assert_eq!(tab.visual_selection_count(), 0);
        assert_eq!(tab.visual_focus(), None);
        assert!(tab.chosen.is_none());
    }

    #[test]
    fn exact_visual_tokens_do_not_follow_inactive_tabs_closed_splits_or_workspace_restore() {
        let mut panes = Panes::new();
        let left = PaneId::Primary;
        let notes = Path::new("/fixture/notes.txt");
        let summary = Path::new("/fixture/summary.txt");
        open_listed_fixture(&mut panes, left);
        let right = panes.open_split();
        let original_left = panes.visual_selection_origin(left).unwrap();
        let original_right = panes.visual_selection_origin(right).unwrap();
        assert!(panes.edit_visual_selection(&original_right, summary, SelectionEdit::Replace));
        assert_eq!(
            panes.active_id(),
            left,
            "inactive pane edits never activate it"
        );
        assert_eq!(panes.primary().tab().visual_selection_count(), 0);
        assert!(panes.edit_visual_selection(&original_left, notes, SelectionEdit::Replace));
        assert_eq!(
            panes.get(right).unwrap().tab().visual_focus(),
            Some(summary)
        );

        let initial_tab = panes.primary().tab().id;
        panes.primary_mut().open_tab();
        open_listed_fixture(&mut panes, left);
        assert!(!panes.edit_visual_selection(&original_left, summary, SelectionEdit::Toggle));
        assert_eq!(panes.primary().tab().visual_selection_count(), 0);
        panes.primary_mut().activate(initial_tab);
        assert!(!panes.edit_visual_selection(&original_left, summary, SelectionEdit::Toggle));
        assert_eq!(panes.primary().tab().visual_focus(), Some(notes));

        panes.close_split();
        let reopened = panes.open_split();
        assert_ne!(right, reopened);
        assert!(!panes.edit_visual_selection(&original_right, summary, SelectionEdit::Toggle));
        assert_eq!(
            panes.get(reopened).unwrap().tab().visual_selection_count(),
            0
        );

        let mut restored = Panes::new();
        open_listed_fixture(&mut restored, left);
        assert!(!restored.edit_visual_selection(&original_left, notes, SelectionEdit::Toggle));
        assert_eq!(restored.primary().tab().visual_selection_count(), 0);
        assert_eq!(panes.primary().tab().visual_focus(), Some(notes));
    }

    #[cfg(target_os = "linux")]
    fn open_extract_fixture(panes: &mut Panes) -> &'static Path {
        let pane = PaneId::Primary;
        let archive = Path::new("/fixture/archive.zip");
        let mut location = listed_fixture();
        location.rows.push(Row {
            name: "archive.zip".into(),
            path: archive.to_owned(),
            kind: Kind::File,
            size: None,
            modified: None,
        });
        let request = panes.begin(pane, location.path.clone(), Intent::Open).unwrap();
        assert!(panes.finish(request, Ok(location)));
        archive
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn extract_peer_is_the_exact_live_other_folder_in_either_direction() {
        let mut panes = Panes::new();
        let primary = PaneId::Primary;
        let archive = open_extract_fixture(&mut panes);
        let first = panes.visual_selection_origin(primary).unwrap();
        assert!(panes.choose_visible_single(&first, archive));
        let (source, _) = panes.ordinary_selection_origin().unwrap();
        assert!(panes.extract_peer_origin(&source, archive).is_none());

        let peer = panes.open_split();
        assert!(panes.extract_peer_origin(&source, archive).is_none());
        let request = panes.begin(peer, "/other".into(), Intent::Open).unwrap();
        assert!(panes.extract_peer_origin(&source, archive).is_none());
        assert!(panes.finish(request, Ok(location("/other"))));
        assert!(panes.extract_peer_origin(&source, Path::new("/elsewhere/archive.zip")).is_none());
        let offer = panes.extract_peer_origin(&source, archive).unwrap();
        assert_eq!(offer.pane(), peer);
        assert_eq!(offer.folder(), Path::new("/other"));
        assert_eq!(panes.active_id(), primary);
        assert!(panes.is_extract_peer_current(&offer));

        let refreshing = panes.begin(peer, "/other".into(), Intent::Refresh).unwrap();
        assert!(!panes.is_extract_peer_current(&offer));
        assert!(panes.finish(refreshing, Err("fixture".into())));
        assert!(panes.extract_peer_origin(&source, archive).is_none());
        let request = panes.begin(peer, "/other".into(), Intent::Refresh).unwrap();
        assert!(panes.finish(request, Ok(location("/other"))));
        assert!(!panes.is_extract_peer_current(&offer));
        let offer = panes.extract_peer_origin(&source, archive).unwrap();
        let projection = panes.get_mut(peer).unwrap().tab_mut();
        assert!(projection.set_query("synthetic".into()));
        assert!(!panes.is_extract_peer_current(&offer));

        assert!(panes.activate(peer));
        let request = panes.begin(peer, "/other".into(), Intent::Refresh).unwrap();
        let mut other = location("/other");
        let reverse_archive = Path::new("/other/archive.zip");
        other.rows.push(Row {
            name: "archive.zip".into(),
            path: reverse_archive.to_owned(),
            kind: Kind::File,
            size: None,
            modified: None,
        });
        assert!(panes.finish(request, Ok(other)));
        assert!(panes.get_mut(peer).unwrap().tab_mut().set_query(String::new()));
        let reverse = panes.visual_selection_origin(peer).unwrap();
        assert!(panes.choose_visible_single(&reverse, reverse_archive));
        let (reverse_source, _) = panes.ordinary_selection_origin().unwrap();
        let reverse_offer = panes.extract_peer_origin(&reverse_source, reverse_archive).unwrap();
        assert_eq!(reverse_offer.pane(), primary);
        assert!(panes.is_extract_peer_current(&reverse_offer));
        assert!(panes.activate(primary));
        assert!(!panes.is_extract_peer_current(&reverse_offer));
        assert!(panes.activate(peer));
        assert!(!panes.is_extract_peer_current(&reverse_offer));
        assert!(panes.extract_peer_origin(&reverse_source, reverse_archive).is_none());
        assert_eq!(panes.primary().tab().chosen.as_deref(), Some(archive));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn extract_peer_never_retargets_a_reopened_split_or_reselected_source() {
        let mut panes = Panes::new();
        let primary = PaneId::Primary;
        let archive = open_extract_fixture(&mut panes);
        let first = panes.visual_selection_origin(primary).unwrap();
        assert!(panes.choose_visible_single(&first, archive));
        let (source, _) = panes.ordinary_selection_origin().unwrap();
        let peer = panes.open_split();
        let request = panes.begin(peer, "/other".into(), Intent::Open).unwrap();
        assert!(panes.finish(request, Ok(location("/other"))));
        let offer = panes.extract_peer_origin(&source, archive).unwrap();

        let different = Path::new("/fixture/summary.txt");
        assert!(panes.choose_visible_single(&first, different));
        assert!(panes.choose_visible_single(&first, archive));
        assert!(!panes.is_extract_peer_current(&offer));
        assert!(panes.extract_peer_origin(&source, archive).is_none());

        let (new_source, _) = panes.ordinary_selection_origin().unwrap();
        let offer = panes.extract_peer_origin(&new_source, archive).unwrap();
        assert_eq!(panes.close_split(), Some(peer));
        let replacement = panes.open_split();
        let request = panes.begin(replacement, "/other".into(), Intent::Open).unwrap();
        assert!(panes.finish(request, Ok(location("/other"))));
        assert!(!panes.is_extract_peer_current(&offer));
        assert_eq!(panes.active_id(), primary);
    }

    #[test]
    fn edit_path_commits_only_the_current_active_tab_and_preserves_normal_history() {
        let mut panes = Panes::new();
        let initial = panes
            .begin(PaneId::Primary, "left".into(), Intent::Open)
            .unwrap();
        assert!(panes.finish(initial, Ok(location("left"))));
        let other = panes.open_split();
        panes.activate(other);
        let origin = panes.edit_path_origin().unwrap();
        assert_eq!(origin.key(), (other, panes.active().active));
        assert_eq!(origin.base(), Path::new("left"));
        assert!(panes.commit_edit_path(&origin, location("right")));
        assert_eq!(path(&panes, other), Some(Path::new("right")));
        assert_eq!(path(&panes, PaneId::Primary), Some(Path::new("left")));
        assert_eq!(panes.active().tab().back(), Some("left".into()));
        assert!(!panes.commit_edit_path(&origin, location("duplicate")));
    }

    #[test]
    fn edit_path_origin_rejects_pending_failed_moved_and_replaced_navigation() {
        let mut panes = Panes::new();
        let initial = panes
            .begin(PaneId::Primary, "old".into(), Intent::Open)
            .unwrap();
        assert!(panes.finish(initial, Ok(location("old"))));
        let old = panes.edit_path_origin().unwrap();
        let pending = panes
            .begin(PaneId::Primary, "missing".into(), Intent::Open)
            .unwrap();
        assert!(!panes.commit_edit_path(&old, location("late")));
        assert!(panes.finish(pending, Err("fixture".into())));
        assert_eq!(path(&panes, PaneId::Primary), Some(Path::new("old")));
        assert!(!panes.commit_edit_path(&old, location("late")));

        let fresh = panes.edit_path_origin().unwrap();
        panes.primary_mut().open_tab();
        assert!(!panes.commit_edit_path(&fresh, location("wrong tab")));

        let other = panes.open_split();
        panes.activate(other);
        let initial = panes.begin(other, "right".into(), Intent::Open).unwrap();
        assert!(panes.finish(initial, Ok(location("right"))));
        let old_right = panes.edit_path_origin().unwrap();
        panes.close_split();
        let replacement = panes.open_split();
        panes.activate(replacement);
        let initial = panes
            .begin(replacement, "right".into(), Intent::Open)
            .unwrap();
        assert!(panes.finish(initial, Ok(location("right"))));
        assert!(!panes.commit_edit_path(&old_right, location("wrong split")));

        let old_right = panes.edit_path_origin().unwrap();
        let mut restored = Panes::new();
        restored.open_split();
        restored.close_split();
        let replacement = restored.open_split();
        restored.activate(replacement);
        let initial = restored
            .begin(replacement, "right".into(), Intent::Open)
            .unwrap();
        assert!(restored.finish(initial, Ok(location("right"))));
        assert_eq!(old_right.key(), restored.edit_path_origin().unwrap().key());
        assert!(!restored.commit_edit_path(&old_right, location("wrong workspace")));
    }

    #[test]
    fn restored_workspace_rejects_an_old_primary_read_even_if_ids_repeat() {
        let mut before = Panes::new();
        let obsolete = before
            .begin(PaneId::Primary, "old".into(), Intent::Open)
            .unwrap();
        let mut restored = Panes::new();
        let current = restored
            .begin(PaneId::Primary, "current".into(), Intent::Open)
            .unwrap();
        assert_eq!(obsolete.ticket.tab, current.ticket.tab);
        assert!(!restored.finish(obsolete, Ok(location("old"))));
        assert!(restored.finish(current, Ok(location("current"))));
        assert_eq!(
            path(&restored, PaneId::Primary),
            Some(std::path::Path::new("current"))
        );
    }

    #[test]
    fn old_right_read_cannot_touch_left_or_a_reopened_right_with_same_tab_and_revision() {
        let mut panes = Panes::new();
        let left = panes
            .begin(PaneId::Primary, "left".into(), Intent::Open)
            .unwrap();
        panes.finish(left, Ok(location("left")));
        let original = panes.open_split();
        panes.activate(original);
        let old = panes
            .begin(original, "obsolete".into(), Intent::Open)
            .unwrap();
        panes.activate(PaneId::Primary);
        panes.close_split();
        let replacement = panes.open_split();
        let current = panes
            .begin(replacement, "new-right".into(), Intent::Open)
            .unwrap();
        assert_ne!(original, replacement);
        assert_eq!(old.ticket.tab, current.ticket.tab);
        assert!(panes.finish(current, Ok(location("new-right"))));
        assert!(!panes.finish(old, Ok(location("obsolete"))));
        assert_eq!(panes.active_id(), PaneId::Primary);
        assert_eq!(
            path(&panes, PaneId::Primary),
            Some(std::path::Path::new("left"))
        );
        assert_eq!(
            path(&panes, replacement),
            Some(std::path::Path::new("new-right"))
        );
    }

    #[test]
    fn closing_active_split_returns_focus_to_primary_and_read_updates_origin_only() {
        let mut panes = Panes::new();
        let right = panes.open_split();
        let right_read = panes.begin(right, "right".into(), Intent::Open).unwrap();
        let left_read = panes
            .begin(PaneId::Primary, "left".into(), Intent::Open)
            .unwrap();
        panes.activate(right);
        assert!(panes.finish(left_read, Ok(location("left"))));
        assert!(path(&panes, right).is_none());
        assert!(panes.finish(right_read, Ok(location("right"))));
        assert_eq!(path(&panes, right), Some(std::path::Path::new("right")));
        panes.close_split();
        assert_eq!(panes.active_id(), PaneId::Primary);
        assert!(!panes.activate(right));
    }
}
