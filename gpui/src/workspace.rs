use crate::{
    folder_types::{FolderTypes, TypeChoices},
    folder_view::{Filter, FolderView},
    measured_order::MeasuredOrder,
    navigation::{Location, Row},
    visible_selection::VisibleSelection,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub use crate::visible_selection::{SelectionEdit, SelectionSummary};

pub type TabId = u64;

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoMatchReset {
    Search,
    Filters,
    SearchAndFilters,
}

#[cfg(target_os = "linux")]
impl NoMatchReset {
    pub fn clears_search(self) -> bool {
        matches!(self, Self::Search | Self::SearchAndFilters)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Intent {
    Open,
    Back,
    Forward,
    Refresh,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub path: PathBuf,
    pub tab: TabId,
    revision: u64,
    intent: Intent,
}

impl Request {
    pub fn intent(&self) -> Intent {
        self.intent
    }
}

pub struct Tab {
    pub id: TabId,
    pub location: Option<Arc<Location>>,
    pub(crate) resume: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    failed_resume: Option<PathBuf>,
    pub chosen: Option<PathBuf>,
    ordinary_selection_revision: u64,
    visual_selection: Option<VisibleSelection>,
    pub view: FolderView,
    folder_types: FolderTypes,
    query: String,
    visible: Arc<[usize]>,
    #[cfg(target_os = "linux")]
    show_hidden: bool,
    #[cfg(target_os = "linux")]
    display: Option<Arc<[usize]>>,
    pub error: Option<String>,
    pub pending: bool,
    pending_target: Option<PathBuf>,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    revision: u64,
}

/// The Linux display is the public projection plus separate, inert slots.
/// Verify its original public subsequence and splice only new public folder
/// slots; hidden entries (including hidden folders) never participate.
#[cfg(target_os = "linux")]
fn remap_measured_display(
    location: &Location,
    old_public: &[usize],
    new_public: &[usize],
    old_display: &[usize],
) -> Option<Vec<usize>> {
    use crate::{navigation::Kind, pane_sizes::MAX_VISIBLE_SLOTS};
    use std::collections::BTreeSet;
    if old_public.len() != new_public.len() || old_display.len() > MAX_VISIBLE_SLOTS {
        return None;
    }
    let mut public = old_public.iter().zip(new_public);
    let mut seen_hidden = BTreeSet::new();
    let mut display = Vec::with_capacity(old_display.len());
    for &slot in old_display {
        let next = if let Some(row) = location.rows.get(slot) {
            let (&old, &next) = public.next()?;
            if old != slot
                || (row.kind != Kind::Folder && next != slot)
                || (row.kind == Kind::Folder && location.rows.get(next)?.kind != Kind::Folder)
            {
                return None;
            }
            next
        } else {
            let hidden = slot.checked_sub(location.rows.len())?;
            location.hidden_rows.get(hidden)?;
            if !seen_hidden.insert(hidden) {
                return None;
            }
            slot
        };
        display.push(next);
    }
    public.next().is_none().then_some(display)
}

impl Tab {
    fn new(id: TabId) -> Self {
        Self {
            id,
            location: None,
            resume: None,
            #[cfg(target_os = "linux")]
            failed_resume: None,
            chosen: None,
            ordinary_selection_revision: 0,
            visual_selection: None,
            view: FolderView::default(),
            folder_types: FolderTypes::default(),
            query: String::new(),
            visible: Arc::from([]),
            #[cfg(target_os = "linux")]
            show_hidden: false,
            #[cfg(target_os = "linux")]
            display: None,
            error: None,
            pending: false,
            pending_target: None,
            back: Vec::new(),
            forward: Vec::new(),
            revision: 0,
        }
    }
    pub fn visible_order(&self) -> Arc<[usize]> {
        self.visible.clone()
    }
    pub fn display_order(&self) -> Arc<[usize]> {
        #[cfg(target_os = "linux")]
        if let Some(order) = &self.display {
            return order.clone();
        }
        self.visible_order()
    }

    /// Apply only a sealed presentation proposal against its exact old
    /// listing and public order. Prepare both arrays before changing either.
    /// Membership, focus, range anchor and action selection are untouched.
    pub(crate) fn apply_measured_order(&mut self, proposal: MeasuredOrder) -> Option<bool> {
        let location = self.location.as_ref().filter(|_| !self.pending)?;
        let public = proposal.into_order_if_basis(location, &self.visible, self.view)?;
        #[cfg(target_os = "linux")]
        let display = match &self.display {
            Some(old) => Some(remap_measured_display(
                location,
                &self.visible,
                &public,
                old,
            )?),
            None => None,
        };
        if public == *self.visible {
            return Some(false);
        }
        let visible = Arc::from(public);
        #[cfg(target_os = "linux")]
        let display = display.map(Arc::from);
        self.visible = visible;
        #[cfg(target_os = "linux")]
        {
            self.display = display;
        }
        Some(true)
    }

    pub fn display_index(&self, path: &Path) -> Option<usize> {
        let folder = self.location.as_ref()?;
        self.display_order()
            .iter()
            .position(|&i| folder.rows.get(i).is_some_and(|r| r.path == path))
    }

    #[cfg(target_os = "linux")]
    pub fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    #[cfg(target_os = "linux")]
    pub fn toggle_hidden(&mut self) -> bool {
        if self.pending || self.location.is_none() {
            return false;
        }
        self.show_hidden = !self.show_hidden;
        self.refresh_view();
        true
    }

    pub fn visible_rows(&self) -> impl Iterator<Item = &Row> {
        self.location
            .iter()
            .flat_map(|folder| self.visible.iter().map(|&i| &folder.rows[i]))
    }
    pub fn folder_types(&self) -> &FolderTypes {
        &self.folder_types
    }

    pub fn folder_type_choices(&self) -> TypeChoices {
        self.folder_types.choices(
            self.location
                .iter()
                .flat_map(|folder| folder.rows.iter().map(|row| (row.kind, row.name.as_str()))),
        )
    }

    pub(crate) fn set_folder_types(&mut self, types: FolderTypes) -> bool {
        if self.pending || self.location.is_none() || types == self.folder_types {
            return false;
        }
        self.folder_types = types;
        self.refresh_view();
        // Do not resurrect an old ordinary action target by clearing a
        // Types filter that hid it. Visual groups are reconciled below.
        if self.chosen.is_some() && self.legacy_visible_focus().is_none() {
            self.chosen = None;
            self.advance_ordinary_selection();
        }
        true
    }

    pub fn refresh_view(&mut self) {
        let choice_was_visible = self.legacy_visible_focus().is_some();
        #[cfg(target_os = "linux")]
        let projected = self
            .location
            .as_ref()
            .filter(|folder| self.show_hidden && !folder.hidden_rows.is_empty())
            .map(|folder| {
                let mut all = self.view.project_with_display_only(
                    &folder.rows,
                    &folder.hidden_rows,
                    &self.query,
                );
                if self.folder_types.is_active() {
                    all.retain(|&slot| {
                        let (row, _) = folder.display_entry(slot);
                        self.folder_types.matches(row.kind, &row.name)
                    });
                }
                let public: Arc<[usize]> = all
                    .iter()
                    .copied()
                    .filter(|&index| index < folder.rows.len())
                    .collect();
                self.display = Some(all.into());
                public
            });
        #[cfg(not(target_os = "linux"))]
        let projected: Option<Arc<[usize]>> = None;
        self.visible = projected.unwrap_or_else(|| {
            #[cfg(target_os = "linux")]
            {
                self.display = None;
            }
            self.location.as_ref().map_or_else(
                || Arc::from([]),
                |folder| {
                    let mut public = self.view.project(&folder.rows, &self.query);
                    if self.folder_types.is_active() {
                        public.retain(|&slot| {
                            let row = &folder.rows[slot];
                            self.folder_types.matches(row.kind, &row.name)
                        });
                    }
                    public.into()
                },
            )
        });
        if let Some(selection) = self.visual_selection.as_mut() {
            let rows = self
                .location
                .as_ref()
                .map_or(&[][..], |folder| &folder.rows);
            selection.reconcile(rows, &self.visible);
        }
        if choice_was_visible != self.legacy_visible_focus().is_some() {
            self.advance_ordinary_selection();
        }
    }

    fn advance_ordinary_selection(&mut self) {
        self.ordinary_selection_revision = self
            .ordinary_selection_revision
            .checked_add(1)
            .expect("ordinary selection generations exhausted");
    }

    pub(crate) fn ordinary_selection_revision(&self) -> u64 {
        self.ordinary_selection_revision
    }

    fn legacy_visible_focus(&self) -> Option<&Path> {
        self.chosen
            .as_deref()
            .filter(|path| self.visible_rows().any(|row| row.path == *path))
    }

    /// Presentation query only. Until the UI opts in, this reflects the
    /// visible legacy singleton without changing its operation target.
    pub fn visual_focus(&self) -> Option<&Path> {
        self.visual_selection
            .as_ref()
            .map_or_else(|| self.legacy_visible_focus(), VisibleSelection::focus)
    }

    pub fn visual_selection_summary(&self) -> Option<SelectionSummary> {
        self.visual_selection
            .as_ref()
            .filter(|s| s.count() > 0)
            .map(VisibleSelection::summary)
    }

    pub fn visual_selection_count(&self) -> usize {
        self.visual_selection.as_ref().map_or_else(
            || usize::from(self.legacy_visible_focus().is_some()),
            VisibleSelection::count,
        )
    }

    pub fn visual_selected(&self, path: &Path) -> bool {
        self.visual_selection.as_ref().map_or_else(
            || self.chosen.as_deref() == Some(path) && self.legacy_visible_focus() == Some(path),
            |selection| selection.contains(path),
        )
    }

    pub(crate) fn visual_selection_revision(&self) -> Option<Arc<()>> {
        self.visual_selection.as_ref().map(VisibleSelection::revision)
    }

    pub fn visual_selection_active(&self) -> bool {
        self.visual_selection.is_some()
    }

    /// The single row eligible to enter the legacy checked action UI.
    /// A visual-only group, focus, or singleton never supplies this row.
    pub fn actionable_single(&self) -> Option<&Row> {
        if self.pending || self.visual_selection_active() {
            return None;
        }
        let chosen = self.chosen.as_ref()?;
        self.visible_rows().find(|row| &row.path == chosen)
    }

    /// An ordinary, explicit single-row choice returns to the legacy
    /// checked action workflow. Range/toggle edits never call this.
    pub fn choose_visible_single(&mut self, path: &Path) -> bool {
        if self.pending || !self.visible_rows().any(|row| row.path == path) {
            return false;
        }
        if self.visual_selection_active() || self.chosen.as_deref() != Some(path) {
            self.advance_ordinary_selection();
        }
        self.visual_selection = None;
        self.chosen = Some(path.to_owned());
        true
    }

    /// Called only after Panes validates the input's exact view token.
    pub(crate) fn edit_visual_selection(&mut self, path: &Path, edit: SelectionEdit) -> bool {
        let Some(folder) = self.location.as_ref().filter(|_| !self.pending) else {
            return false;
        };
        let Some(target) = self
            .visible
            .iter()
            .position(|&i| folder.rows[i].path == path)
        else {
            return false;
        };
        if self.visual_selection.is_none() {
            self.visual_selection = Some(VisibleSelection::from_legacy(
                self.legacy_visible_focus().map(Path::to_path_buf),
            ));
        }
        if let Some(selection) = self.visual_selection.as_mut() {
            selection.edit(&folder.rows, &self.visible, target, edit);
        }
        // A visual edit never creates or reuses a legacy operation target.
        // The UI must explicitly adopt the new representation before actions
        // can again derive a target, including after a visual singleton.
        if self.chosen.take().is_some() {
            self.advance_ordinary_selection();
        }
        true
    }
    /// This projection is immutable and is checked again at pointer release.
    pub(crate) fn replace_from_marquee(&mut self, display: &[usize], slots: &[usize]) -> bool {
        let Some(folder) = self.location.as_ref().filter(|_| !self.pending) else {
            return false;
        };
        let public = |slot: &usize| display.get(*slot).and_then(|&index| folder.rows.get(index));
        if slots.len() > crate::marquee::MAX_SLOTS
            || slots.iter().any(|slot| public(slot).is_none())
        {
            return false;
        }
        self.visual_selection = Some(VisibleSelection::from_projected_rows(
            slots.iter().filter_map(public),
            None,
        ));
        self.chosen = None;
        true
    }

    /// Called only after the active pane's exact public projection is checked.
    /// Refuse empty/over-budget views without changing any existing selection.
    pub(crate) fn select_all_visible(&mut self) -> bool {
        let Some(folder) = self.location.as_ref().filter(|_| !self.pending) else {
            return false;
        };
        let public = |&index: &usize| folder.rows.get(index);
        if self.visible.is_empty()
            || self.visible.len() > crate::marquee::MAX_SLOTS
            || self.visible.iter().any(|index| public(index).is_none())
        {
            return false;
        }
        self.visual_selection = Some(VisibleSelection::from_projected_rows(
            self.visible.iter().filter_map(public),
            self.visual_focus(),
        ));
        if self.chosen.take().is_some() {
            self.advance_ordinary_selection();
        }
        true
    }

    /// A checked Search reveal nominates a visual row, not a file-action
    /// target. Only called after the exact public result was committed.
    pub(crate) fn show_search_reveal(&mut self, hit: &Path) -> Option<usize> {
        let row = self
            .location
            .as_ref()?
            .rows
            .iter()
            .find(|row| row.path == hit)?;
        let selection = VisibleSelection::from_projected_rows(std::iter::once(row), None);
        if self.chosen.take().is_some() {
            self.advance_ordinary_selection();
        }
        self.visual_selection = Some(selection);
        self.view.filter = Filter::All;
        self.folder_types = FolderTypes::default();
        self.query.clear();
        self.refresh_view();
        self.display_index(hit)
    }

    #[cfg(target_os = "linux")]
    pub fn no_match_reset(&self) -> Option<NoMatchReset> {
        let location = self.location.as_ref()?;
        if self.pending
            || self.error.is_some()
            || !self.display_order().is_empty()
            || (location.rows.is_empty() && !(self.show_hidden && !location.hidden_rows.is_empty()))
        {
            return None;
        }
        let search = !self.query.trim().is_empty();
        let filters = self.view.filter != Filter::All || self.folder_types.is_active();
        match (search, filters) {
            (true, false) => Some(NoMatchReset::Search),
            (false, true) => Some(NoMatchReset::Filters),
            (true, true) => Some(NoMatchReset::SearchAndFilters),
            (false, false) => None,
        }
    }

    /// The caller has checked the exact active pane and its empty projection.
    /// Clearing is a presentation transaction; never restore a hidden
    /// ordinary action target or the earlier group/range anchor.
    #[cfg(target_os = "linux")]
    pub(crate) fn apply_no_match_reset(&mut self, reset: NoMatchReset) -> bool {
        if self.no_match_reset() != Some(reset) {
            return false;
        }
        if self.chosen.take().is_some() {
            self.advance_ordinary_selection();
        }
        self.visual_selection = None;
        if reset.clears_search() {
            self.query.clear();
        }
        if reset != NoMatchReset::Search {
            self.view.filter = Filter::All;
            self.folder_types = FolderTypes::default();
        }
        self.refresh_view();
        true
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query(&mut self, query: String) -> bool {
        if self.query == query {
            return false;
        }
        self.query = query;
        self.refresh_view();
        true
    }

    /// Clear only Find. The current listing cannot restore an ordinary
    /// selection which was absent from the old projected public view.
    pub fn clear_inline_find(&mut self) -> bool {
        if self.pending || self.location.is_none() || self.query.is_empty() {
            return false;
        }
        if self.chosen.is_some() && self.legacy_visible_focus().is_none() {
            self.chosen = None;
            self.advance_ordinary_selection();
        }
        // Existing visual groups are reconciled by intersection and cannot
        // grow or acquire ordinary action authority as Find broadens.
        self.set_query(String::new())
    }

    pub fn set_location(&mut self, location: Option<Arc<Location>>) {
        #[cfg(target_os = "linux")]
        {
            self.failed_resume = None;
        }
        if !self
            .location
            .as_ref()
            .zip(location.as_ref())
            .is_some_and(|(old, new)| Arc::ptr_eq(old, new))
        {
            // Even a same-path refresh can reveal replacement objects.
            // Unlike the legacy choice, do not carry visual membership across it.
            self.visual_selection = None;
        }
        if !self
            .location
            .as_ref()
            .zip(location.as_ref())
            .is_some_and(|(old, new)| old.path == new.path)
        {
            self.folder_types = FolderTypes::default();
            #[cfg(target_os = "linux")]
            {
                self.show_hidden = false;
            }
        }
        self.location = location;
        self.refresh_view();
    }
    pub fn caption(&self) -> String {
        self.location
            .as_ref()
            .map(|folder| folder.name.clone())
            .or_else(|| self.resume.as_deref().map(crate::sidebar::label))
            .unwrap_or_else(|| "Home".into())
    }

    pub(crate) fn navigation_revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn pending_target(&self) -> Option<&Path> {
        self.pending_target.as_deref()
    }

    pub fn reopen_path(&self) -> Option<&std::path::Path> {
        self.resume.as_deref()
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn failed_reopen_path(&self) -> Option<&Path> {
        if self.pending || self.location.is_some() || self.error.is_none() {
            return None;
        }
        self.failed_resume.as_deref().filter(|failed| {
            self.reopen_path()
                .is_some_and(|retained| retained.as_os_str() == failed.as_os_str())
        })
    }
    pub fn back(&self) -> Option<PathBuf> {
        self.back.last().cloned()
    }
    pub fn forward(&self) -> Option<PathBuf> {
        self.forward.last().cloned()
    }
}

pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: TabId,
    next_id: TabId,
    activation: u64,
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            tabs: vec![Tab::new(1)],
            active: 1,
            next_id: 2,
            activation: 0,
        }
    }
    pub(crate) fn rehydrate(snapshot: &crate::session::PaneSnapshot) -> Self {
        let mut workspace = Self::new();
        for (index, saved) in snapshot.tabs.iter().enumerate() {
            if index != 0 {
                workspace.open_tab();
            }
            let tab = workspace.tab_mut();
            tab.resume = saved.path.clone();
            tab.view = saved.view;
        }
        workspace.set_active(workspace.tabs[snapshot.active].id);
        workspace
    }
    pub fn tab(&self) -> &Tab {
        self.tabs
            .iter()
            .find(|tab| tab.id == self.active)
            .expect("active tab")
    }
    pub fn tab_mut(&mut self) -> &mut Tab {
        self.tabs
            .iter_mut()
            .find(|tab| tab.id == self.active)
            .expect("active tab")
    }
    fn set_active(&mut self, id: TabId) {
        if id != self.active {
            self.active = id;
            self.activation = self
                .activation
                .checked_add(1)
                .expect("tab activation generations exhausted");
        }
    }

    pub(crate) fn activation(&self) -> u64 {
        self.activation
    }

    pub fn activate(&mut self, id: TabId) {
        if self.tabs.iter().any(|tab| tab.id == id) {
            self.set_active(id);
        }
    }
    fn allocate_tab(&mut self) -> Tab {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).expect("tab IDs exhausted");
        Tab::new(id)
    }

    pub(crate) fn append_resumed_tab(&mut self, path: PathBuf, view: FolderView) {
        let mut tab = self.allocate_tab();
        tab.resume = Some(path);
        tab.view = view;
        self.tabs.push(tab);
    }

    pub fn open_tab(&mut self) {
        let tab = self.allocate_tab();
        let id = tab.id;
        self.tabs.push(tab);
        self.set_active(id);
    }
    pub fn reorder_tab(&mut self, id: TabId, target: usize) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
            let tab = self.tabs.remove(index);
            self.tabs.insert(target.min(self.tabs.len()), tab);
        }
    }
    pub fn close_tab(&mut self, id: TabId) {
        if self.tabs.len() == 1 {
            return;
        }
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
            self.tabs.remove(index);
            if self.active == id {
                self.set_active(self.tabs[index.saturating_sub(1)].id);
            }
        }
    }
    pub fn begin(&mut self, path: PathBuf, intent: Intent) -> Request {
        let tab = self.tab_mut();
        tab.revision += 1;
        tab.pending = true;
        tab.pending_target = Some(path.clone());
        #[cfg(target_os = "linux")]
        {
            tab.failed_resume = None;
        }
        tab.error = None;
        Request {
            path,
            tab: tab.id,
            revision: tab.revision,
            intent,
        }
    }
    /// A late read can update only its still-open tab and only if the request
    /// remains current. Failed reads leave committed location/history alone.
    pub fn finish(&mut self, request: Request, response: Result<Location, String>) -> bool {
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|tab| tab.id == request.tab && tab.revision == request.revision && tab.pending)
        else {
            return false;
        };
        tab.pending = false;
        tab.pending_target = None;
        let location = match response {
            Ok(value) => value,
            Err(message) => {
                #[cfg(target_os = "linux")]
                if tab.location.is_none()
                    && request.path.is_absolute()
                    && matches!(request.intent, Intent::Open | Intent::Refresh)
                    && tab.reopen_path().is_some_and(|retained|
                        retained.as_os_str() == request.path.as_os_str())
                {
                    // A real, accepted failed read can nominate only its
                    // own already-retained target for another manual try.
                    tab.failed_resume = Some(request.path);
                }
                tab.error = Some(message);
                return true;
            }
        };
        if let Some(previous) = tab
            .location
            .as_ref()
            .filter(|previous| previous.path != location.path)
        {
            match request.intent {
                Intent::Open => {
                    tab.back.push(previous.path.clone());
                    tab.forward.clear();
                }
                Intent::Back => {
                    tab.back.pop();
                    tab.forward.push(previous.path.clone());
                }
                Intent::Forward => {
                    tab.forward.pop();
                    tab.back.push(previous.path.clone());
                }
                Intent::Refresh => {}
            }
            tab.chosen = None;
            tab.query.clear();
        } else if tab
            .chosen
            .as_ref()
            .is_some_and(|chosen| !location.rows.iter().any(|row| &row.path == chosen))
        {
            tab.chosen = None;
        }
        tab.resume = None;
        tab.set_location(Some(Arc::new(location)));
        true
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn measured_display_rejects_a_mismatched_or_overbound_old_projection() {
        use crate::navigation::Kind;
        let path = PathBuf::from("/fixture");
        let row = |name: &str, kind| Row {
            name: name.into(),
            path: path.join(name),
            kind,
            size: None,
            modified: None,
        };
        let location = Location {
            name: "fixture".into(),
            display_path: "/fixture".into(),
            path: path.clone(),
            parent: Some(PathBuf::from("/")),
            rows: vec![
                row("Alpha", Kind::Folder),
                row("Beta", Kind::Folder),
                row("File", Kind::File),
            ],
            hidden_rows: vec![row(".Hidden", Kind::Folder)],
            crumbs: vec![],
        };
        assert_eq!(
            remap_measured_display(&location, &[0, 1, 2], &[1, 0, 2], &[0, 3, 1, 2]),
            Some(vec![1, 3, 0, 2])
        );
        for malformed in [
            vec![1, 3, 0, 2],
            vec![0, 3, 3, 1, 2],
            vec![0, 4, 1, 2],
            vec![0, 3, 1],
        ] {
            assert!(
                remap_measured_display(&location, &[0, 1, 2], &[1, 0, 2], &malformed).is_none()
            );
        }
        let too_many = vec![3; crate::pane_sizes::MAX_VISIBLE_SLOTS + 1];
        assert!(remap_measured_display(&location, &[0, 1, 2], &[1, 0, 2], &too_many).is_none());
        assert!(remap_measured_display(&location, &[0, 1, 2], &[1, 2, 0], &[0, 3, 1, 2]).is_none());

        let mut tab = Tab::new(1);
        let visible: Arc<[usize]> = Arc::from([0, 1, 2]);
        let malformed: Arc<[usize]> = Arc::from([0, 3, 3, 1, 2]);
        let location = Arc::new(location);
        tab.location = Some(location.clone());
        tab.visible = visible.clone();
        tab.display = Some(malformed.clone());
        tab.view.sort = crate::folder_view::Sort::Size;
        let plan = crate::pane_sizes::project(&location.path, &location.rows, &visible).unwrap();
        let observations: Vec<_> = plan
            .child_hints()
            .zip([1, 0])
            .map(|(child, bytes)| crate::measured_order::Observation {
                child,
                outcome: crate::measured_order::Outcome::Complete(bytes),
            })
            .collect();
        let proposal = crate::measured_order::propose(
            location,
            visible.clone(),
            tab.view,
            &plan,
            &observations,
        )
        .unwrap();
        assert_eq!(tab.apply_measured_order(proposal), None);
        assert!(Arc::ptr_eq(&visible, &tab.visible_order()));
        assert!(Arc::ptr_eq(&malformed, &tab.display_order()));
    }

    use super::*;
    fn location(path: &str) -> Location {
        Location {
            name: path.into(),
            display_path: path.into(),
            path: path.into(),
            parent: None,
            crumbs: vec![],
            #[cfg(target_os = "linux")]
            hidden_rows: vec![],
            rows: vec![],
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn no_match_reset_is_one_projection_and_does_not_restore_action_selection() {
        use crate::{
            folder_view::{Layout, Sort},
            navigation::Kind,
        };
        let mut checked = location("/synthetic");
        let file = Row {
            name: "Readme.txt".into(),
            path: checked.path.join("Readme.txt"),
            kind: Kind::File,
            size: None,
            modified: None,
        };
        checked.rows.push(file.clone());
        let mut tab = Tab::new(1);
        tab.set_location(Some(Arc::new(checked)));
        assert!(tab.choose_visible_single(&file.path));
        assert!(tab.toggle_hidden());
        tab.view.layout = Layout::Grid;
        tab.view.sort = Sort::Modified;
        tab.view.descending = true;
        tab.view.filter = Filter::Folders;
        assert!(tab.set_query("no match".into()));
        assert_eq!(tab.no_match_reset(), Some(NoMatchReset::SearchAndFilters));
        assert!(!tab.apply_no_match_reset(NoMatchReset::Search));
        assert!(tab.apply_no_match_reset(NoMatchReset::SearchAndFilters));
        assert_eq!(tab.query(), "");
        assert_eq!(tab.view.filter, Filter::All);
        assert_eq!(tab.view.layout, Layout::Grid);
        assert_eq!(tab.view.sort, Sort::Modified);
        assert!(tab.view.descending && tab.show_hidden());
        assert!(tab.actionable_single().is_none());
        assert!(!tab.visual_selection_active());
        assert_eq!(tab.display_order().len(), 1);
        assert!(!tab.apply_no_match_reset(NoMatchReset::SearchAndFilters));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn no_match_reset_distinguishes_true_empty_and_display_only_rows() {
        use crate::navigation::Kind;
        let mut checked = location("/synthetic");
        checked.hidden_rows.push(Row {
            name: ".hidden.txt".into(),
            path: checked.path.join(".hidden.txt"),
            kind: Kind::File,
            size: None,
            modified: None,
        });
        let mut tab = Tab::new(1);
        tab.set_location(Some(Arc::new(checked)));
        assert!(tab.set_query("no match".into()));
        assert_eq!(tab.no_match_reset(), None);
        assert!(tab.toggle_hidden());
        assert_eq!(tab.no_match_reset(), Some(NoMatchReset::Search));
        assert!(tab.apply_no_match_reset(NoMatchReset::Search));
        let filter = FolderTypes::checked(false, [".csv"]).unwrap();
        assert!(tab.set_folder_types(filter));
        assert_eq!(tab.no_match_reset(), Some(NoMatchReset::Filters));
        assert!(tab.apply_no_match_reset(NoMatchReset::Filters));
        assert!(tab.show_hidden());
        assert_eq!(tab.display_order().len(), 1);
        assert!(tab.visible_order().is_empty());
        assert!(tab.actionable_single().is_none());
    }

    #[test]
    fn filter_and_layout_do_not_replace_selection_or_leak_between_tabs() {
        use crate::{
            folder_view::{Filter, Layout},
            navigation::Kind,
        };
        let mut w = Workspace::new();
        let mut first = location("home");
        for (name, kind) in [("dir", Kind::Folder), ("file", Kind::File)] {
            first.rows.push(Row {
                name: name.into(),
                path: first.path.join(name),
                kind,
                size: None,
                modified: None,
            });
        }
        let file = first.path.join("file");
        let ticket = w.begin(first.path.clone(), Intent::Open);
        assert!(w.finish(ticket, Ok(first.clone())));
        let tab = w.tab_mut();
        tab.chosen = Some(file.clone());
        tab.view.layout = Layout::Grid;
        tab.view.filter = Filter::Folders;
        tab.refresh_view();
        assert_eq!(
            tab.visible_rows()
                .map(|row| row.name.as_str())
                .collect::<Vec<_>>(),
            ["dir"]
        );
        assert_eq!(tab.chosen.as_ref(), Some(&file));
        let first_id = tab.id;
        w.open_tab();
        assert_eq!(w.tab().view.layout, Layout::List);
        assert_eq!(w.tab().view.filter, Filter::All);
        w.activate(first_id);
        let ticket = w.begin(first.path.clone(), Intent::Refresh);
        assert!(w.finish(ticket, Ok(first)));
        let tab = w.tab_mut();
        assert_eq!(tab.view.layout, Layout::Grid);
        assert_eq!(tab.visible_rows().count(), 1);
        tab.view.filter = Filter::All;
        tab.refresh_view();
        assert!(
            tab.visible_rows()
                .any(|row| Some(&row.path) == tab.chosen.as_ref())
        );
    }

    #[test]
    fn inline_find_clear_never_resurrects_a_hidden_choice_or_group_member() {
        use crate::navigation::Kind;
        let mut workspace = Workspace::new();
        let mut folder = location("fixture");
        for name in ["alpha.txt", "beta.txt", "alpha.png"] {
            folder.rows.push(Row {
                name: name.into(),
                path: folder.path.join(name),
                kind: Kind::File,
                size: None,
                modified: None,
            });
        }
        let alpha = folder.path.join("alpha.txt");
        let beta = folder.path.join("beta.txt");
        let request = workspace.begin(folder.path.clone(), Intent::Open);
        assert!(workspace.finish(request, Ok(folder)));
        let tab = workspace.tab_mut();
        assert!(tab.set_folder_types(FolderTypes::checked(false, [".txt"]).unwrap()));
        assert!(tab.choose_visible_single(&alpha));
        assert!(tab.set_query("alpha".into()));
        let generation = tab.ordinary_selection_revision();
        assert!(tab.clear_inline_find());
        assert_eq!(tab.actionable_single().unwrap().path, alpha);
        assert_eq!(tab.ordinary_selection_revision(), generation);
        assert_eq!(tab.visible_rows().count(), 2);

        assert!(tab.choose_visible_single(&beta));
        assert!(tab.set_query("alpha".into()));
        assert!(tab.actionable_single().is_none());
        assert!(tab.clear_inline_find());
        assert!(tab.chosen.is_none());
        assert!(tab.actionable_single().is_none());

        assert!(tab.edit_visual_selection(&alpha, SelectionEdit::Toggle));
        assert!(tab.edit_visual_selection(&beta, SelectionEdit::Toggle));
        assert!(tab.set_query("alpha".into()));
        assert!(tab.clear_inline_find());
        assert!(tab.visual_selected(&alpha));
        assert!(!tab.visual_selected(&beta));
        assert!(tab.actionable_single().is_none());
        assert_eq!(tab.visible_rows().count(), 2);
        assert!(!tab.clear_inline_find());
    }

    #[test]
    fn name_filter_survives_refresh_but_not_a_confirmed_folder_change() {
        let mut workspace = Workspace::new();
        let first = workspace.begin("first".into(), Intent::Open);
        workspace.finish(first, Ok(location("first")));
        workspace.tab_mut().set_query("needles".into());
        let failed = workspace.begin("other".into(), Intent::Open);
        workspace.finish(failed, Err("not available".into()));
        assert_eq!(workspace.tab().query(), "needles");
        let refresh = workspace.begin("first".into(), Intent::Refresh);
        workspace.finish(refresh, Ok(location("first")));
        assert_eq!(workspace.tab().query(), "needles");
        let next = workspace.begin("other".into(), Intent::Open);
        workspace.finish(next, Ok(location("other")));
        assert!(workspace.tab().query().is_empty());
    }

    #[test]
    fn stale_reads_do_not_commit() {
        let mut w = Workspace::new();
        let old = w.begin("old".into(), Intent::Open);
        let latest = w.begin("new".into(), Intent::Open);
        assert!(!w.finish(old, Ok(location("old"))));
        assert!(w.finish(latest, Ok(location("new"))));
        assert_eq!(
            w.tab().location.as_ref().unwrap().path,
            PathBuf::from("new")
        );
    }
    #[test]
    fn closed_tab_cannot_be_resurrected_and_failed_reads_keep_history() {
        let mut w = Workspace::new();
        let first = w.begin("a".into(), Intent::Open);
        w.finish(first, Ok(location("a")));
        let next = w.begin("b".into(), Intent::Open);
        w.finish(next, Ok(location("b")));
        let back = w.begin("a".into(), Intent::Back);
        assert!(w.finish(back, Err("missing".into())));
        assert_eq!(w.tab().back(), Some("a".into()));
        let retry = w.begin("a".into(), Intent::Back);
        assert!(w.finish(retry, Ok(location("a"))));
        assert_eq!(w.tab().forward(), Some("b".into()));
        w.open_tab();
        let pending = w.begin("c".into(), Intent::Open);
        w.close_tab(pending.tab);
        assert!(!w.finish(pending, Ok(location("c"))));
        assert_eq!(w.tab().location.as_ref().unwrap().path, PathBuf::from("a"));
    }
    #[test]
    fn background_tab_never_replaces_the_active_location() {
        let mut w = Workspace::new();
        let background = w.begin("background".into(), Intent::Open);
        w.open_tab();
        let current = w.begin("current".into(), Intent::Open);
        w.finish(current, Ok(location("current")));
        assert!(w.finish(background, Ok(location("background"))));
        assert_eq!(
            w.tab().location.as_ref().unwrap().path,
            PathBuf::from("current")
        );
    }
}
