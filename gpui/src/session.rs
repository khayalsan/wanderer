//! Session snapshots contain only checked-folder references and presentation state.
use crate::{
    dock_placement::Layout as DockLayout,
    dock_widths::DockWidths,
    folder_view::FolderView,
    panes::{PaneId, Panes},
    profile,
    split_layout::{Axis, SplitLayout},
    workspace::Workspace,
};
use serde::{Deserialize, Serialize};
use std::{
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
}
