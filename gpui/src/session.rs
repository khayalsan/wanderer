//! Session snapshots contain only checked-folder references and presentation state.
use crate::{
    dock_placement::{Layout as DockLayout, Panel, Rect},
    dock_widths::{Dock, DockWidths},
    folder_view::FolderView,
    panes::{PaneId, Panes},
    profile,
    split_layout::{Axis, SplitLayout},
    workspace::Workspace,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

const VERSION: u8 = 1;
const MAX_TABS: usize = 128;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TabSnapshot {
    pub path: Option<PathBuf>,
    pub view: FolderView,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PaneSnapshot {
    pub tabs: Vec<TabSnapshot>,
    pub active: usize,
}

impl PaneSnapshot {
    fn capture(workspace: &Workspace) -> Self {
        let tabs = workspace
            .tabs
            .iter()
            .map(|tab| TabSnapshot {
                path: tab
                    .location
                    .as_ref()
                    .map(|folder| folder.path.clone())
                    .or_else(|| tab.resume.clone()),
                view: tab.view,
            })
            .collect();
        let active = workspace
            .tabs
            .iter()
            .position(|tab| tab.id == workspace.active)
            .unwrap_or(0);
        Self { tabs, active }
    }

    fn valid(&self) -> bool {
        self.active < self.tabs.len()
            && self.tabs.len() <= MAX_TABS
            && self
                .tabs
                .iter()
                .all(|tab| tab.path.as_ref().is_none_or(|path| path.is_absolute()))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    version: u8,
    primary: PaneSnapshot,
    other: Option<PaneSnapshot>,
    other_active: bool,
    split: SplitLayout,
    docks: DockWidths,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dock_layout: Option<DockLayout>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NamedWorkspaceOpen {
    pub tabs_added: usize,
    pub opened_other: Option<PaneId>,
    pub kept_current_other: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NamedWorkspaceOpenError {
    Invalid,
    Pending,
    TooManyTabs,
}

/// Saved GPUI presentation only; never contains panes, tabs, or a terminal.
pub struct NamedWorkspaceLayout {
    pub split: SplitLayout,
    pub docks: DockWidths,
    pub placement: Option<DockLayout>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NamedWorkspaceLayoutError {
    Invalid,
    DoesNotFit,
}

impl Snapshot {
    pub fn capture(panes: &Panes, split: SplitLayout, docks: DockWidths) -> Self {
        Self {
            version: VERSION,
            primary: PaneSnapshot::capture(panes.primary()),
            other: panes
                .other_id()
                .and_then(|pane| panes.get(pane))
                .map(PaneSnapshot::capture),
            other_active: panes.active_id() != PaneId::Primary,
            split,
            docks,
            dock_layout: None,
        }
    }

    pub fn with_dock_layout(mut self, layout: Option<DockLayout>) -> Self {
        self.dock_layout = layout;
        self
    }

    pub fn dock_layout(&self) -> Option<DockLayout> {
        self.dock_layout.clone()
    }

    pub(crate) fn valid(&self) -> bool {
        self.version == VERSION
            && self.primary.valid()
            && self.other.as_ref().is_none_or(PaneSnapshot::valid)
            && (!self.other_active || self.other.is_some())
            && [Axis::Across, Axis::Down]
                .into_iter()
                .all(|axis| (0. ..=1.).contains(&self.split.ratio(axis)))
            && self.docks.valid()
            && self.dock_layout.as_ref().is_none_or(DockLayout::valid)
    }

    fn saved_other_folder(&self) -> Option<&TabSnapshot> {
        let other = self.other.as_ref()?;
        other
            .tabs
            .get(other.active)
            .filter(|tab| tab.path.is_some())
    }

    /// Check the same split occupancy additive Open will result in. Apply
    /// only after that Open succeeds, in the same foreground event.
    pub fn named_layout(
        &self,
        panes: &Panes,
        area: Rect,
    ) -> Result<NamedWorkspaceLayout, NamedWorkspaceLayoutError> {
        use NamedWorkspaceLayoutError::{DoesNotFit, Invalid};
        if !self.valid() {
            return Err(Invalid);
        }
        if !area.width.is_finite() || !area.height.is_finite() {
            return Err(DoesNotFit);
        }
        let split = panes.other_id().is_some() || self.saved_other_folder().is_some();
        let (width, height) = if let Some(layout) = &self.dock_layout {
            let files = layout
                .geometry(area, split)
                .and_then(|geometry| geometry.panel(Panel::Files))
                .ok_or(DoesNotFit)?;
            (files.width, files.height)
        } else {
            let frame = self.docks.frame(area.width, split);
            if Dock::ALL
                .into_iter()
                .any(|dock| frame.width(dock).is_none())
            {
                return Err(DoesNotFit);
            }
            (frame.center, area.height)
        };
        // A saved arrangement must leave room for the visible docks and
        // ordinary file controls. An existing resize may still adapt later.
        if height < 180. || (split && !self.split.fits_both_panes(width, height)) {
            return Err(DoesNotFit);
        }
        Ok(NamedWorkspaceLayout {
            split: self.split,
            docks: self.docks,
            placement: self.dock_layout.clone(),
        })
    }

    /// Named Open only adds missing folder references to the live workspace.
    /// The split's saved active folder is used only for an empty split slot;
    /// otherwise it can fall back to an inactive primary tab. Appended tabs
    /// have no listing or file authority until ordinary checked navigation.
    pub fn open_additively(
        &self,
        panes: &mut Panes,
    ) -> Result<NamedWorkspaceOpen, NamedWorkspaceOpenError> {
        use NamedWorkspaceOpenError::{Invalid, Pending, TooManyTabs};

        if !self.valid() {
            return Err(Invalid);
        }
        let current = panes.primary();
        let current_other = panes.other_id().and_then(|pane| panes.get(pane));
        let saved_other = self.saved_other_folder();
        let (open_other, fallback) = match (saved_other, current_other) {
            (Some(saved), None) => (Some(saved), None),
            (Some(saved), Some(other)) => {
                let tab = other.tab();
                let target = saved.path.as_deref();
                let committed = tab.location.as_ref().map(|folder| folder.path.as_path());
                if tab.pending {
                    let pending = tab.pending_target().ok_or(Pending)?;
                    if Some(pending) != target && committed == target {
                        // This pane is leaving the saved path. Wait to see
                        // whether it stays put, rather than guessing.
                        return Err(Pending);
                    }
                    (None, (Some(pending) != target).then_some(saved))
                } else {
                    let visible = committed.or(tab.reopen_path());
                    (None, (visible != target).then_some(saved))
                }
            }
            (None, _) => (None, None),
        };
        let mut existing: HashSet<&Path> = current
            .tabs
            .iter()
            .flat_map(|tab| {
                [
                    tab.location.as_ref().map(|folder| folder.path.as_path()),
                    tab.reopen_path(),
                    tab.pending_target(),
                ]
                .into_iter()
                .flatten()
            })
            .collect();
        let to_add: Vec<_> = self
            .primary
            .tabs
            .iter()
            .chain(fallback)
            .filter_map(|tab| {
                let path = tab.path.as_deref()?;
                existing.insert(path).then_some((path.to_owned(), tab.view))
            })
            .collect();
        if !to_add.is_empty()
            && current
                .tabs
                .iter()
                .any(|tab| tab.pending && tab.pending_target().is_none())
        {
            return Err(Pending);
        }
        if (!to_add.is_empty() || open_other.is_some())
            && current.tabs.len() + to_add.len() > MAX_TABS
        {
            return Err(TooManyTabs);
        }

        let tabs_added = to_add.len();
        for (path, view) in to_add {
            panes.primary_mut().append_resumed_tab(path, view);
        }
        let opened_other = open_other.map(|tab| {
            let model = Workspace::rehydrate(&PaneSnapshot {
                tabs: vec![tab.clone()],
                active: 0,
            });
            panes.attach_split(model).expect("the split slot is empty")
        });
        Ok(NamedWorkspaceOpen {
            tabs_added,
            opened_other,
            kept_current_other: fallback.is_some(),
        })
    }

    pub fn restore(&self) -> (Panes, SplitLayout, DockWidths) {
        let mut panes = Panes::new();
        *panes.primary_mut() = Workspace::rehydrate(&self.primary);
        if let Some(other) = &self.other {
            let pane = panes.open_split();
            *panes.get_mut(pane).expect("new split") = Workspace::rehydrate(other);
            if self.other_active {
                panes.activate(pane);
            }
        }
        (panes, self.split, self.docks)
    }
}

#[derive(Clone)]
pub struct SessionStore(PathBuf);

impl SessionStore {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("session.json")))
    }

    pub fn load(&self) -> io::Result<Option<Snapshot>> {
        profile::load(&self.0, Snapshot::valid)
    }

    pub fn save(&self, expected: Option<&Snapshot>, next: &Snapshot) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(self.load()?.as_ref() == expected),
            next,
            Snapshot::valid,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dock_widths::Dock,
        folder_view::{Layout, Sort},
        navigation::Location,
        workspace::Intent,
    };

    #[test]
    fn restores_paths_layout_and_active_pane_not_pending_requests_or_history() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let one = home.join("one");
        let two = home.join("two");
        let three = home.join("three");
        let mut panes = Panes::new();
        for path in [&one, &three] {
            let request = panes
                .begin(PaneId::Primary, path.clone(), Intent::Open)
                .unwrap();
            assert!(panes.finish(
                request,
                Ok(Location {
                    name: "folder".into(),
                    display_path: path.to_string_lossy().into_owned(),
                    path: path.clone(),
                    parent: None,
                    crumbs: vec![],
                    #[cfg(target_os = "linux")]
                    hidden_rows: vec![],
                    rows: vec![]
                })
            ));
        }
        let other = panes.open_split();
        panes.activate(other);
        let right = panes.active_mut().tab_mut();
        right.location = None;
        right.resume = Some(two.clone());
        right.set_query("private query".into());
        right.chosen = Some(two.join("selected.txt"));
        right.view.layout = Layout::Grid;
        right.view.sort = Sort::Modified;
        let _pending = panes
            .begin(other, home.join("pending"), Intent::Open)
            .unwrap();
        panes.primary_mut().open_tab();
        let mut split = SplitLayout::default();
        split.preferred = Axis::Down;
        split.set_ratio(Axis::Down, 0.65);
        let mut docks = DockWidths::default();
        docks.set(Dock::Places, 260.);
        let original = Snapshot::capture(&panes, split, docks);
        let store = SessionStore(home.join("session.json"));
        store.save(None, &original).unwrap();
        let from_disk = store.load().unwrap().unwrap();
        let (mut restored, got_split, got_docks) = from_disk.restore();
        assert_eq!(original, Snapshot::capture(&restored, got_split, got_docks));
        assert_ne!(restored.active_id(), PaneId::Primary);
        assert_eq!(restored.active().tab().reopen_path(), Some(two.as_path()));
        assert!(!restored.active().tab().pending);
        assert!(restored.active().tab().query().is_empty());
        assert!(restored.active().tab().chosen.is_none());
        assert!(restored.active().tab().back().is_none());
        restored.primary_mut().activate(1);
        assert_eq!(
            restored.primary().tab().reopen_path(),
            Some(three.as_path())
        );
        assert!(restored.primary().tab().back().is_none());
    }

    #[test]
    fn invalid_or_newer_state_is_preserved_and_stale_saves_fail() {
        let temp = tempfile::tempdir().unwrap();
        let store = SessionStore(temp.path().join("session.json"));
        let good = Snapshot::capture(&Panes::new(), SplitLayout::default(), DockWidths::default());
        let mut invalid = good.clone();
        invalid.primary.active = 4;
        assert!(store.save(None, &invalid).is_err());
        invalid = good.clone();
        invalid.primary.tabs[0].path = Some("relative".into());
        assert!(store.save(None, &invalid).is_err());
        invalid = good.clone();
        invalid.version += 1;
        let contents = serde_json::to_vec(&invalid).unwrap();
        std::fs::write(&store.0, &contents).unwrap();
        assert!(store.load().is_err());
        assert!(store.save(None, &good).is_err());
        assert_eq!(std::fs::read(&store.0).unwrap(), contents);
        std::fs::remove_file(&store.0).unwrap();
        store.save(None, &good).unwrap();
        assert!(store.save(None, &good).is_err());
    }

    #[test]
    fn legacy_nested_layout_json_loads_without_rewriting_and_rejects_stale_save() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("synthetic-first");
        let second = temp.path().join("synthetic-second");
        let other = temp.path().join("synthetic-other");
        let fixture = serde_json::json!({
            "version": 1,
            "primary": {
                "tabs": [
                    {"path": first, "view": {"layout": "List", "sort": "Name", "descending": false, "filter": "All"}},
                    {"path": second, "view": {"layout": "Grid", "sort": "Modified", "descending": true, "filter": "Files"}}
                ],
                "active": 1
            },
            "other": {
                "tabs": [{"path": other, "view": {"layout": "List", "sort": "Size", "descending": true, "filter": "Folders"}}],
                "active": 0
            },
            "other_active": true,
            "split": {"preferred": "Down", "across": 0.5, "down": 0.625},
            "docks": [230.0, 240.0],
            "dock_layout": {"Split": {
                "edge": "Right", "preferred": 228.0,
                "attached": {"Split": {
                    "edge": "Top", "preferred": 172.0,
                    "attached": {"Leaf": {"Dock": "Places"}},
                    "rest": {"Leaf": {"Dock": "Details"}}
                }},
                "rest": {"Leaf": "Files"}
            }}
        });
        let raw = serde_json::to_vec_pretty(&fixture).unwrap();
        let store = SessionStore(temp.path().join("session.json"));
        std::fs::write(&store.0, &raw).unwrap();
        let loaded = store.load().unwrap().unwrap();
        assert_eq!(serde_json::to_value(&loaded).unwrap(), fixture);
        assert_eq!(std::fs::read(&store.0).unwrap(), raw);
        let (panes, split, docks) = loaded.restore();
        assert_eq!(panes.active().tab().reopen_path(), Some(other.as_path()));
        assert_eq!(panes.primary().tabs.len(), 2);
        assert_eq!(split.preferred, Axis::Down);
        assert_eq!(docks.preferred(Dock::Places), 230.);
        assert!(loaded
            .dock_layout()
            .unwrap()
            .geometry(Rect::workspace(1100., 650.), true)
            .is_some());

        let mut concurrent = loaded.clone();
        concurrent.docks.set(Dock::Places, 300.);
        store.save(Some(&loaded), &concurrent).unwrap();
        let newer = std::fs::read(&store.0).unwrap();
        assert_eq!(
            store.save(Some(&loaded), &loaded).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&store.0).unwrap(), newer);
    }
}

#[cfg(test)]
mod named_workspace_open_tests {
    use super::*;
    use crate::{
        folder_view::{Layout, Sort},
        navigation::{Kind, Location, Row},
        workspace::Intent,
    };
    use std::sync::Arc;

    fn absolute(path: &str) -> PathBuf {
        #[cfg(target_os = "windows")]
        return PathBuf::from(r"C:\Fixture").join(path);
        #[cfg(not(target_os = "windows"))]
        return PathBuf::from("/fixture").join(path);
    }

    fn location(path: &str) -> Location {
        let path = absolute(path);
        Location {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            display_path: path.to_string_lossy().into_owned(),
            parent: path.parent().map(Path::to_path_buf),
            crumbs: Vec::new(),
            #[cfg(target_os = "linux")]
            hidden_rows: Vec::new(),
            rows: ["keep.txt", "omit.txt"]
                .into_iter()
                .map(|name| Row {
                    name: name.into(),
                    path: path.join(name),
                    kind: Kind::File,
                    size: None,
                    modified: None,
                })
                .collect(),
            path,
        }
    }

    fn navigate(panes: &mut Panes, pane: PaneId, folder: &str) {
        let request = panes.begin(pane, absolute(folder), Intent::Open).unwrap();
        assert!(panes.finish(request, Ok(location(folder))));
    }

    fn snapshot(primary: &[&str], other: Option<&str>) -> Snapshot {
        let pane = |paths: &[&str]| PaneSnapshot {
            active: paths.len() - 1,
            tabs: paths
                .iter()
                .map(|path| TabSnapshot {
                    path: Some(absolute(path)),
                    view: FolderView {
                        layout: Layout::Grid,
                        sort: Sort::Modified,
                        ..Default::default()
                    },
                })
                .collect(),
        };
        Snapshot {
            primary: pane(primary),
            other: other.map(|path| pane(&[path])),
            other_active: other.is_some(),
            ..Snapshot::capture(&Panes::new(), SplitLayout::default(), DockWidths::default())
        }
    }

    #[test]
    fn named_open_appends_one_lazy_tab_without_resetting_live_state_or_tickets() {
        let mut panes = Panes::new();
        navigate(&mut panes, PaneId::Primary, "previous");
        navigate(&mut panes, PaneId::Primary, "current");
        let current = panes.primary().active;
        panes
            .primary_mut()
            .append_resumed_tab(absolute("lazy"), FolderView::default());
        panes.primary_mut().open_tab();
        let pending = panes
            .begin(PaneId::Primary, absolute("loading"), Intent::Open)
            .unwrap();
        panes.primary_mut().activate(current);
        let selected = absolute("current").join("keep.txt");
        let tab = panes.primary_mut().tab_mut();
        tab.set_query("keep".into());
        tab.chosen = Some(selected.clone());
        let live_view = tab.view;
        let live_listing = tab.location.clone().unwrap();
        let lifetime = panes.lifetime();

        let saved = snapshot(&["current", "lazy", "loading", "new", "new"], None);
        let result = saved.open_additively(&mut panes).unwrap();
        assert_eq!(result.tabs_added, 1);
        assert_eq!(result.opened_other, None);
        assert_eq!(panes.lifetime(), lifetime);
        assert_eq!(panes.primary().active, current);
        let tab = panes.primary().tab();
        assert!(Arc::ptr_eq(tab.location.as_ref().unwrap(), &live_listing));
        assert_eq!(tab.view, live_view);
        assert_eq!(tab.chosen.as_ref(), Some(&selected));
        assert_eq!(tab.query(), "keep");
        assert_eq!(tab.back(), Some(absolute("previous")));
        let appended = panes.primary().tabs.last().unwrap();
        assert_ne!(appended.id, current);
        assert_eq!(appended.reopen_path(), Some(absolute("new").as_path()));
        assert_eq!(appended.view.layout, Layout::Grid);
        assert!(appended.location.is_none() && !appended.pending && appended.chosen.is_none());
        assert!(panes.finish(pending, Ok(location("loading"))));
        assert_eq!(saved.open_additively(&mut panes).unwrap().tabs_added, 0);
    }

    #[test]
    fn named_open_uses_fresh_unfocused_other_and_keeps_it_if_opened_again() {
        let mut panes = Panes::new();
        navigate(&mut panes, PaneId::Primary, "live");
        let saved = snapshot(&["live"], Some("other"));
        let result = saved.open_additively(&mut panes).unwrap();
        assert_eq!(result.tabs_added, 0);
        let other = result.opened_other.unwrap();
        let tab = panes.get(other).unwrap().tab();
        assert_eq!(panes.active_id(), PaneId::Primary);
        assert!(tab.location.is_none() && !tab.pending && tab.back().is_none());
        assert_eq!(tab.reopen_path(), Some(absolute("other").as_path()));
        let pending = panes.begin(other, absolute("other"), Intent::Open).unwrap();
        assert_eq!(
            saved.open_additively(&mut panes).unwrap(),
            NamedWorkspaceOpen {
                tabs_added: 0,
                opened_other: None,
                kept_current_other: false
            }
        );
        assert!(panes.finish(pending, Ok(location("other"))));
        assert!(panes.get(other).unwrap().tab().back().is_none());
        assert!(panes.activate(other));
        let occupied = panes.get(other).unwrap().tab().location.clone().unwrap();

        let saved = snapshot(&["live"], Some("fallback"));
        let result = saved.open_additively(&mut panes).unwrap();
        assert_eq!(result.tabs_added, 1);
        assert!(result.kept_current_other);
        assert_eq!(result.opened_other, None);
        assert_eq!(panes.active_id(), other);
        assert!(Arc::ptr_eq(
            panes.get(other).unwrap().tab().location.as_ref().unwrap(),
            &occupied
        ));
        assert_eq!(
            panes.primary().tabs.last().unwrap().reopen_path(),
            Some(absolute("fallback").as_path())
        );
        assert_eq!(saved.open_additively(&mut panes).unwrap().tabs_added, 0);
    }

    #[test]
    fn named_open_deduplicates_only_the_current_inflight_target() {
        let mut panes = Panes::new();
        let old = panes
            .begin(PaneId::Primary, absolute("superseded"), Intent::Open)
            .unwrap();
        let new = panes
            .begin(PaneId::Primary, absolute("opening"), Intent::Open)
            .unwrap();
        assert!(!panes.finish(old, Ok(location("superseded"))));
        let saved = snapshot(&["opening", "superseded"], None);
        assert_eq!(saved.open_additively(&mut panes).unwrap().tabs_added, 1);
        assert_eq!(
            panes.primary().tabs[1].reopen_path(),
            Some(absolute("superseded").as_path())
        );
        assert!(panes.finish(new, Err("fixture failure".into())));
        assert_eq!(saved.open_additively(&mut panes).unwrap().tabs_added, 1);
        assert_eq!(
            panes.primary().tabs[2].reopen_path(),
            Some(absolute("opening").as_path())
        );
    }

    #[test]
    fn named_open_defers_a_split_leaving_the_exact_saved_folder() {
        let mut panes = Panes::new();
        navigate(&mut panes, PaneId::Primary, "live");
        let other = panes.open_split();
        navigate(&mut panes, other, "leaving");
        let leave = panes.begin(other, absolute("next"), Intent::Open).unwrap();
        let saved = snapshot(&["new"], Some("leaving"));
        let before = Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default());
        assert_eq!(
            saved.open_additively(&mut panes),
            Err(NamedWorkspaceOpenError::Pending)
        );
        assert_eq!(
            Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default()),
            before
        );
        assert!(panes.finish(leave, Ok(location("next"))));
        let result = saved.open_additively(&mut panes).unwrap();
        assert_eq!(result.tabs_added, 2);
        assert!(result.kept_current_other);
        assert_eq!(
            panes
                .get(other)
                .unwrap()
                .tab()
                .location
                .as_ref()
                .unwrap()
                .path,
            absolute("next")
        );
    }

    #[test]
    fn named_layout_checks_the_exact_split_before_mutating_any_panes() {
        let mut panes = Panes::new();
        navigate(&mut panes, PaneId::Primary, "live");
        let current = Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default());
        let split = snapshot(&["new"], Some("saved-other"));
        let single = snapshot(&["new"], None);
        let narrow = Rect::workspace(770., 560.);
        assert!(single.named_layout(&panes, narrow).is_ok());
        assert!(matches!(
            split.named_layout(&panes, narrow),
            Err(NamedWorkspaceLayoutError::DoesNotFit)
        ));
        let custom = DockLayout::sides(190., 220.);
        assert!(
            single
                .clone()
                .with_dock_layout(Some(custom.clone()))
                .named_layout(&panes, narrow)
                .is_ok()
        );
        assert!(matches!(
            split
                .clone()
                .with_dock_layout(Some(custom))
                .named_layout(&panes, narrow),
            Err(NamedWorkspaceLayoutError::DoesNotFit)
        ));
        assert_eq!(
            Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default()),
            current
        );
        let other = panes.open_split();
        assert!(matches!(
            single.named_layout(&panes, narrow),
            Err(NamedWorkspaceLayoutError::DoesNotFit)
        ));
        assert_eq!(panes.other_id(), Some(other));
        assert_eq!(panes.active_id(), PaneId::Primary);
    }

    #[test]
    fn named_layout_checks_stacked_height_and_returns_only_preferences() {
        let panes = Panes::new();
        let mut saved = snapshot(&["lazy"], Some("other"));
        saved.split.preferred = Axis::Down;
        saved.split.set_ratio(Axis::Down, 0.62);
        saved.docks.set(Dock::Places, 230.);
        assert!(matches!(
            saved.named_layout(&panes, Rect::workspace(1000., 275.)),
            Err(NamedWorkspaceLayoutError::DoesNotFit)
        ));
        let preferences = saved
            .named_layout(&panes, Rect::workspace(1000., 276.))
            .unwrap();
        assert_eq!(preferences.split, saved.split);
        assert_eq!(preferences.docks, saved.docks);
        assert!(preferences.placement.is_none());
        assert_eq!(panes.primary().tabs.len(), 1);
        assert!(panes.other_id().is_none());
    }

    #[test]
    fn named_open_capacity_is_checked_before_any_change() {
        let mut panes = Panes::new();
        navigate(&mut panes, PaneId::Primary, "live");
        for i in 1..MAX_TABS - 1 {
            panes
                .primary_mut()
                .append_resumed_tab(absolute(&format!("tab-{i}")), FolderView::default());
        }
        let active = panes.primary().active;
        let before = Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default());
        assert_eq!(panes.primary().tabs.len(), MAX_TABS - 1);
        assert_eq!(
            snapshot(&["new-one", "new-two"], Some("other")).open_additively(&mut panes),
            Err(NamedWorkspaceOpenError::TooManyTabs)
        );
        assert_eq!(
            Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default()),
            before
        );
        let fitting = snapshot(&["new-one", "live", "new-one"], Some("other"));
        assert_eq!(fitting.open_additively(&mut panes).unwrap().tabs_added, 1);
        assert_eq!(panes.primary().tabs.len(), MAX_TABS);
        assert!(panes.other_id().is_some());
        assert_eq!(panes.primary().active, active);
        assert_eq!(fitting.open_additively(&mut panes).unwrap().tabs_added, 0);
        assert!(Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default()).valid());

        panes.close_split();
        panes.primary_mut().open_tab();
        assert_eq!(panes.primary().tabs.len(), MAX_TABS + 1);
        assert_eq!(
            snapshot(&["live"], Some("other")).open_additively(&mut panes),
            Err(NamedWorkspaceOpenError::TooManyTabs)
        );
        assert!(panes.other_id().is_none());
    }
}
