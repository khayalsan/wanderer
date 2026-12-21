//! Scoped search presets. Loading never opens a location or starts a scan.
use crate::profile;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

const MAX_PRESETS: usize = 64;
const MAX_NAME: usize = 96;

pub trait SearchDraft {
    fn valid_preset(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset<T> {
    pub root: PathBuf,
    pub name: String,
    pub draft: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Presets<T> {
    version: u8,
    entries: Vec<Preset<T>>,
}

impl<T> Default for Presets<T> {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.trim() == n
        && n.chars().count() <= MAX_NAME
        && !n.chars().any(char::is_control)
}

fn valid_root(p: &Path) -> bool {
    p.is_absolute()
        && p.to_str()
            .is_some_and(|path| path.len() <= 32_768 && !path.chars().any(char::is_control))
}

impl<T: SearchDraft> Presets<T> {
    fn valid(&self) -> bool {
        let mut pairs = HashSet::new();
        self.version == 1
            && self.entries.len() <= MAX_PRESETS
            && self.entries.iter().all(|entry| {
                valid_root(&entry.root)
                    && valid_name(&entry.name)
                    && entry.draft.valid_preset()
                    && pairs.insert((&entry.root, entry.name.to_lowercase()))
            })
    }

    pub fn in_folder<'a>(&'a self, root: &'a Path) -> impl Iterator<Item = &'a Preset<T>> {
        self.entries.iter().filter(move |entry| entry.root == root)
    }

    pub fn remove(&mut self, root: &Path, name: &str) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|entry| entry.root != root || entry.name != name);
        self.entries.len() != before
    }

    pub fn add(&mut self, root: PathBuf, name: &str, draft: T) -> Result<(), String> {
        let name = name.trim();
        if !valid_root(&root) || !draft.valid_preset() || !valid_name(name) {
            return Err("Enter a valid saved search and name.".into());
        }
        if self.entries.len() >= MAX_PRESETS {
            return Err("Saved search limit reached.".into());
        }
        if self
            .in_folder(&root)
            .any(|entry| entry.name.to_lowercase() == name.to_lowercase())
        {
            return Err("A saved search in this folder already has that name.".into());
        }
        self.entries.push(Preset {
            root,
            name: name.into(),
            draft,
        });
        Ok(())
    }
}

#[derive(Clone)]
pub struct SavedSearchStore(PathBuf);

impl SavedSearchStore {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("saved-searches.json")))
    }

    pub fn load<T: SearchDraft + DeserializeOwned>(&self) -> io::Result<Option<Presets<T>>> {
        profile::load(&self.0, Presets::<T>::valid)
    }

    pub fn save<T: SearchDraft + PartialEq + Serialize + DeserializeOwned>(
        &self,
        before: Option<&Presets<T>>,
        after: &Presets<T>,
    ) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(self.load()?.as_ref() == before),
            after,
            Presets::<T>::valid,
        )
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    impl SearchDraft for String {
        fn valid_preset(&self) -> bool {
            self == "fixture"
        }
    }

    #[test]
    fn removing_a_preset_affects_only_its_exact_scope_and_name() {
        let mut data = Presets::<String>::default();
        data.add("/docs".into(), "Reports", "fixture".into())
            .unwrap();
        data.add("/other".into(), "Reports", "fixture".into())
            .unwrap();
        assert!(!data.remove(Path::new("/docs"), "REPORTS"));
        assert!(data.remove(Path::new("/docs"), "Reports"));
        assert!(!data.remove(Path::new("/docs"), "Reports"));
        assert_eq!(
            data.in_folder(Path::new("/other")).next().unwrap().name,
            "Reports"
        );
    }

    #[test]
    fn exact_folder_scope_and_conflict_protection() {
        let fixture = tempfile::tempdir().unwrap();
        let store = SavedSearchStore(fixture.path().join("saved-searches.json"));
        let mut data = Presets::<String>::default();
        data.add("/docs".into(), "Reports", "fixture".into())
            .unwrap();
        data.add("/other".into(), "Reports", "fixture".into())
            .unwrap();
        assert!(
            data.add("/docs".into(), "REPORTS", "fixture".into())
                .is_err()
        );
        assert!(
            data.add("relative".into(), "Valid name", "fixture".into())
                .is_err()
        );
        store.save(None, &data).unwrap();
        assert!(store.save(None, &data).is_err());
        let restored = store.load::<String>().unwrap().unwrap();
        assert_eq!(restored.in_folder(Path::new("/docs")).count(), 1);
        assert_eq!(restored.in_folder(Path::new("/docs/nested")).count(), 0);
    }
}
