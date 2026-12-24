//! Explicit saved layouts. Separate from the current session and never an operation journal.
use crate::{profile, session::Snapshot};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

const VERSION: u8 = 1;
const MAX_WORKSPACES: usize = 48;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    name: String,
    layout: Snapshot,
}

impl Entry {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn layout(&self) -> &Snapshot {
        &self.layout
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedWorkspaces {
    version: u8,
    entries: Vec<Entry>,
}

impl Default for NamedWorkspaces {
    fn default() -> Self {
        Self {
            version: VERSION,
            entries: Vec::new(),
        }
    }
}

fn checked_name(name: &str) -> Option<&str> {
    let trimmed = name.trim();
    (!trimmed.is_empty() && trimmed.chars().count() <= 64 && !name.chars().any(char::is_control))
        .then_some(trimmed)
}

impl NamedWorkspaces {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Adding a layout never implicitly replaces a name already saved.
    pub fn add(&mut self, name: &str, layout: Snapshot) -> Result<(), &'static str> {
        let name = checked_name(name).ok_or("Choose a workspace name of 1 to 64 characters")?;
        if self
            .entries
            .iter()
            .any(|entry| entry.name.to_lowercase() == name.to_lowercase())
        {
            return Err("A workspace with that name already exists");
        }
        if self.entries.len() == MAX_WORKSPACES {
            return Err("Remove a saved workspace before adding another");
        }
        if !layout.valid() {
            return Err("This workspace layout cannot be saved");
        }
        self.entries.push(Entry {
            name: name.into(),
            layout,
        });
        Ok(())
    }

    /// Rename a label without recapturing or replacing its saved layout.
    pub fn rename(&mut self, exact_name: &str, new_name: &str) -> Result<(), &'static str> {
        let name = checked_name(new_name).ok_or("Choose a workspace name of 1 to 64 characters")?;
        let index = self
            .entries
            .iter()
            .position(|entry| entry.name == exact_name)
            .ok_or("That workspace is no longer available")?;
        let folded = name.to_lowercase();
        if self
            .entries
            .iter()
            .enumerate()
            .any(|(other, entry)| other != index && entry.name.to_lowercase() == folded)
        {
            return Err("A workspace with that name already exists");
        }
        self.entries[index].name = name.to_owned();
        Ok(())
    }

    pub fn remove(&mut self, exact_name: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.name != exact_name);
        before != self.entries.len()
    }

    fn valid(&self) -> bool {
        let mut names = HashSet::new();
        self.version == VERSION
            && self.entries.len() <= MAX_WORKSPACES
            && self.entries.iter().all(|entry| {
                checked_name(&entry.name) == Some(entry.name.as_str())
                    && names.insert(entry.name.to_lowercase())
                    && entry.layout.valid()
            })
    }
}

#[derive(Clone)]
pub struct NamedWorkspaceStore(PathBuf);

impl NamedWorkspaceStore {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("workspaces.json")))
    }

    pub fn load(&self) -> io::Result<Option<NamedWorkspaces>> {
        profile::load(&self.0, NamedWorkspaces::valid)
    }

    pub fn save(
        &self,
        expected: Option<&NamedWorkspaces>,
        next: &NamedWorkspaces,
    ) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(self.load()?.as_ref() == expected),
            next,
            NamedWorkspaces::valid,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dock_widths::DockWidths, panes::Panes, split_layout::SplitLayout, workspace::Intent,
    };

    #[test]
    fn stores_paths_as_references_and_does_not_replace_names_or_sessions() {
        let fixture = tempfile::tempdir().unwrap();
        let profile = fixture.path();
        let store = NamedWorkspaceStore(profile.join("workspaces.json"));
        std::fs::write(profile.join("session.json"), b"current session untouched").unwrap();
        let missing = profile.join("unavailable");
        let mut panes = Panes::new();
        let read = panes
            .begin(crate::panes::PaneId::Primary, missing.clone(), Intent::Open)
            .unwrap();
        let location = crate::navigation::Location {
            name: "Unavailable".into(),
            display_path: missing.to_string_lossy().into_owned(),
            path: missing.clone(),
            parent: None,
            crumbs: vec![],
            #[cfg(target_os = "linux")]
            hidden_rows: vec![],
            rows: vec![],
        };
        assert!(panes.finish(read, Ok(location)));
        let layout = Snapshot::capture(&panes, SplitLayout::default(), DockWidths::default());
        let mut saved = NamedWorkspaces::default();
        saved.add("  Reviews  ", layout.clone()).unwrap();
        assert!(saved.add("REVIEWS", layout.clone()).is_err());
        assert!(saved.add("Bad\nname", layout).is_err());
        store.save(None, &saved).unwrap();
        assert!(!missing.exists());
        let loaded = store.load().unwrap().unwrap();
        let (restored, _, _) = loaded.entries()[0].layout().restore();
        assert_eq!(loaded.entries()[0].name(), "Reviews");
        assert_eq!(
            restored.primary().tab().reopen_path(),
            Some(missing.as_path())
        );
        assert_eq!(
            std::fs::read(profile.join("session.json")).unwrap(),
            b"current session untouched"
        );
    }

    #[test]
    fn rename_relabels_only_the_exact_entry_and_keeps_layout() {
        let layout =
            Snapshot::capture(&Panes::new(), SplitLayout::default(), DockWidths::default());
        let mut saved = NamedWorkspaces::default();
        saved.add("Studio", layout.clone()).unwrap();
        saved.add("Reports", layout.clone()).unwrap();
        let original = saved.clone();
        assert!(saved.rename("studio", "Design").is_err());
        assert!(saved.rename("Studio", " reports ").is_err());
        assert!(saved.rename("Studio", "bad\nname").is_err());
        assert_eq!(saved, original);
        saved.rename("Studio", "  Design  ").unwrap();
        assert_eq!(saved.entries()[0].name(), "Design");
        assert_eq!(saved.entries()[0].layout(), &layout);
        assert_eq!(saved.entries()[1], original.entries()[1]);
    }

    #[test]
    fn rejects_stale_writes_and_preserves_newer_data() {
        let profile = tempfile::tempdir().unwrap();
        let file = profile.path().join("workspaces.json");
        let store = NamedWorkspaceStore(file.clone());
        let mut original = NamedWorkspaces::default();
        let layout =
            Snapshot::capture(&Panes::new(), SplitLayout::default(), DockWidths::default());
        original.add("Studio", layout).unwrap();
        store.save(None, &original).unwrap();
        let mut changed = original.clone();
        assert!(changed.remove("Studio"));
        store.save(Some(&original), &changed).unwrap();
        assert_eq!(
            store.save(Some(&original), &original).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let newer = br#"{"version":2,"entries":[]}"#;
        std::fs::write(&file, newer).unwrap();
        assert!(store.load().is_err());
        assert!(store.save(None, &original).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), newer);
    }

    #[test]
    fn legacy_multiple_workspaces_with_nested_layout_load_unchanged() {
        let temp = tempfile::tempdir().unwrap();
        let studio = temp.path().join("synthetic-studio");
        let reports = temp.path().join("synthetic-reports");
        let nested = serde_json::json!({"Split": {
            "edge": "Left", "preferred": 190.0,
            "attached": {"Leaf": {"Dock": "Places"}},
            "rest": {"Split": {
                "edge": "Right", "preferred": 220.0,
                "attached": {"Leaf": {"Dock": "Details"}},
                "rest": {"Leaf": "Files"}
            }}
        }});
        let snapshot = |path: PathBuf, layout: serde_json::Value| serde_json::json!({
            "version": 1,
            "primary": {"tabs": [{"path": path, "view": {
                "layout": "List", "sort": "Name", "descending": false, "filter": "All"
            }}], "active": 0},
            "other": null,
            "other_active": false,
            "split": {"preferred": "Across", "across": 0.5, "down": 0.5},
            "docks": [182.0, 218.0],
            "dock_layout": layout
        });
        let fixture = serde_json::json!({
            "version": 1,
            "entries": [
                {"name": "Studio", "layout": snapshot(studio.clone(), nested.clone())},
                {"name": "Reports", "layout": snapshot(reports.clone(), nested)}
            ]
        });
        let raw = serde_json::to_vec_pretty(&fixture).unwrap();
        let file = temp.path().join("workspaces.json");
        let store = NamedWorkspaceStore(file.clone());
        std::fs::write(&file, &raw).unwrap();
        let loaded = store.load().unwrap().unwrap();
        assert_eq!(serde_json::to_value(&loaded).unwrap(), fixture);
        assert_eq!(std::fs::read(&file).unwrap(), raw);
        assert_eq!(loaded.entries().len(), 2);
        assert_eq!(
            loaded.entries()[0].layout().restore().0.primary().tab().reopen_path(),
            Some(studio.as_path())
        );
        assert_eq!(
            loaded.entries()[1].layout().restore().0.primary().tab().reopen_path(),
            Some(reports.as_path())
        );
        assert!(loaded
            .entries()
            .iter()
            .all(|entry| entry.layout().dock_layout().is_some()));

        let mut concurrent = loaded.clone();
        concurrent.rename("Studio", "Design").unwrap();
        store.save(Some(&loaded), &concurrent).unwrap();
        let newer = std::fs::read(&file).unwrap();
        assert_eq!(
            store.save(Some(&loaded), &loaded).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&file).unwrap(), newer);
    }
}
