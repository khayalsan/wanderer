//! A pane lifetime is part of every asynchronous read ticket. Tab IDs and
//! request revisions are deliberately local to each workspace.
use crate::{
    navigation::Location,
    workspace::{Intent, Request, TabId, Workspace},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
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

pub struct Panes {
    lifetime: u64,
    primary: Workspace,
    split: Option<(PaneId, Workspace)>,
    active: PaneId,
    next_generation: u64,
}

impl Panes {
    pub fn new() -> Self {
        Self {
            lifetime: reserve_workspace_lifetime(),
            primary: Workspace::new(),
            split: None,
            active: PaneId::Primary,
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
        self.active = pane;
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
        let id = PaneId::Split(self.next_generation);
        self.next_generation = self
            .next_generation
            .checked_add(1)
            .expect("pane generations exhausted");
        self.split = Some((id, model));
        id
    }
    pub fn close_split(&mut self) -> Option<PaneId> {
        let (id, _) = self.split.take()?;
        if self.active == id {
            self.active = PaneId::Primary;
        }
        Some(id)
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

    fn location(path: &str) -> Location {
        Location {
            name: path.into(),
            display_path: path.into(),
            path: path.into(),
            parent: None,
            crumbs: vec![],
            rows: vec![],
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
