//! Only discovered Places can be opened. Pins are explicit saved paths.
use crate::profile;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

const VERSION: u8 = 1;
pub const MAX_PINS: usize = 100;
const MAX_RANKS: usize = 512;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Place {
    pub label: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SidebarPrefs {
    version: u8,
    pins: Vec<PathBuf>,
    place_order: Vec<PathBuf>,
}

impl Default for SidebarPrefs {
    fn default() -> Self {
        Self {
            version: VERSION,
            pins: Vec::new(),
            place_order: Vec::new(),
        }
    }
}

impl SidebarPrefs {
    pub fn pins(&self) -> &[PathBuf] {
        &self.pins
    }

    pub fn pin(&mut self, path: PathBuf) {
        if path.is_absolute() && self.pins.len() < MAX_PINS && !self.pins.contains(&path) {
            self.pins.push(path);
        }
    }

    pub fn unpin(&mut self, path: &Path) {
        self.pins.retain(|pin| pin != path);
    }

    pub fn ordered_places(&self, discovered: &[Place]) -> Vec<Place> {
        let mut ordered = discovered.to_vec();
        ordered.sort_by_key(|place| {
            self.place_order
                .iter()
                .position(|path| path == &place.path)
                .unwrap_or(usize::MAX)
        });
        ordered
    }

    pub fn move_pin(&mut self, path: &Path, delta: isize) {
        if let Some((_, target)) = neighbor(&self.pins, path, delta) {
            self.reorder_pin(path, target);
        }
    }

    pub fn reorder_pin(&mut self, path: &Path, target: usize) {
        move_to(&mut self.pins, path, target);
    }

    pub fn move_place(&mut self, discovered: &[Place], path: &Path, delta: isize) {
        let visible: Vec<_> = self
            .ordered_places(discovered)
            .into_iter()
            .map(|p| p.path)
            .collect();
        if let Some((_, target)) = neighbor(&visible, path, delta) {
            self.reorder_place(discovered, path, target);
        }
    }

    pub fn reorder_place(&mut self, discovered: &[Place], path: &Path, target: usize) {
        let mut visible: Vec<_> = self
            .ordered_places(discovered)
            .into_iter()
            .map(|p| p.path)
            .collect();
        if !move_to(&mut visible, path, target) {
            return;
        }

        let mut ranked = self.place_order.clone();
        let present: HashSet<_> = visible.iter().collect();
        for path in &visible {
            if !ranked.contains(path) {
                ranked.push(path.clone());
            }
        }
        let mut next = visible.iter();
        for rank in &mut ranked {
            if present.contains(rank) {
                *rank = next
                    .next()
                    .expect("one rank for each visible Place")
                    .clone();
            }
        }
        if ranked.len() <= MAX_RANKS {
            self.place_order = ranked;
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn initial_pins(review: &crate::legacy_pins::Review) -> Option<Self> {
        let pins: Vec<PathBuf> = review.references().iter().map(PathBuf::from).collect();
        if pins
            .iter()
            .zip(review.references())
            .any(|(path, raw)| path.as_os_str() != std::ffi::OsStr::new(raw))
        {
            return None;
        }
        let candidate = Self {
            pins,
            ..Self::default()
        };
        candidate.valid().then_some(candidate)
    }

    fn valid(&self) -> bool {
        fn valid_paths(paths: &[PathBuf], max: usize) -> bool {
            let mut unique = HashSet::new();
            paths.len() <= max
                && paths
                    .iter()
                    .all(|path| path.is_absolute() && unique.insert(path))
        }
        self.version == VERSION
            && valid_paths(&self.pins, MAX_PINS)
            && valid_paths(&self.place_order, MAX_RANKS)
    }
}

fn move_to(items: &mut Vec<PathBuf>, path: &Path, target: usize) -> bool {
    if let Some(from) = items.iter().position(|item| item == path)
        && target < items.len()
        && from != target
    {
        let item = items.remove(from);
        items.insert(target, item);
        true
    } else {
        false
    }
}

fn neighbor(items: &[PathBuf], path: &Path, delta: isize) -> Option<(usize, usize)> {
    let index = items.iter().position(|item| item == path)?;
    let next = index.checked_add_signed(delta)?;
    (next < items.len()).then_some((index, next))
}

pub fn label(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub fn discover(home: &Path) -> Vec<Place> {
    let mut places = vec![Place {
        label: "Home".into(),
        path: home.into(),
    }];
    for name in ["Desktop", "Documents", "Downloads", "Pictures", "Music"] {
        let path = home.join(name);
        if crate::filesystem::scoped_path(home, &path).is_ok() {
            places.push(Place {
                label: name.into(),
                path,
            });
        }
    }
    #[cfg(target_os = "linux")]
    {
        use crate::workspace_paths_linux as linux;
        if home != Path::new(linux::ROOT) {
            places.push(Place {
                label: "File System".into(),
                path: linux::ROOT.into(),
            });
        }
        for mount in linux::mounted_locations(home) {
            let path = PathBuf::from(mount);
            if !places.iter().any(|place| place.path == path) {
                places.push(Place {
                    label: label(&path),
                    path,
                });
            }
        }
    }
    places
}

#[derive(Clone)]
pub struct SidebarStore(PathBuf);

impl SidebarStore {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("sidebar.json")))
    }

    /// Review the fixed, initially absent native sidebar destination. The
    /// supplied transfer owns only inert parsed Pins, not a source path.
    #[cfg(target_os = "linux")]
    pub fn prepare_initial_pins(
        &self,
        review: crate::legacy_pins::Review,
    ) -> Result<
        crate::sidebar_import_linux::ReviewedInitialPins,
        crate::sidebar_import_linux::ImportError,
    > {
        crate::sidebar_import_linux::prepare(&self.0, review)
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn fixture_at(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn load(&self) -> io::Result<SidebarPrefs> {
        profile::load(&self.0, SidebarPrefs::valid).map(Option::unwrap_or_default)
    }

    pub fn save(&self, expected: &SidebarPrefs, next: &SidebarPrefs) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(&self.load()? == expected),
            next,
            SidebarPrefs::valid,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn place(path: PathBuf) -> Place {
        Place {
            label: label(&path),
            path,
        }
    }

    #[test]
    fn absent_place_does_not_become_pin_and_missing_pin_survives_restart() {
        let root = tempfile::tempdir().unwrap();
        let store = SidebarStore(root.path().join("config/sidebar.json"));
        let empty = store.load().unwrap();
        let a = place(root.path().join("First"));
        let b = place(root.path().join(r"Second"));
        let lost = root.path().join("Missing");
        let other = root.path().join("Other");
        let mut prefs = empty.clone();
        prefs.pin(lost.clone());
        prefs.pin(other.clone());
        prefs.move_pin(&other, -1);
        prefs.move_place(&[a.clone(), b.clone()], &b.path, -1);
        store.save(&empty, &prefs).unwrap();

        let mut restored = store.load().unwrap();
        assert_eq!(restored.pins(), &[other, lost.clone()]);
        assert_eq!(restored.ordered_places(&[a.clone()]), [a.clone()]);
        assert_eq!(restored.ordered_places(&[a.clone(), b.clone()]), [b, a]);
        restored.unpin(&lost);
        store.save(&prefs, &restored).unwrap();
        assert_eq!(store.load().unwrap(), restored);
    }

    #[test]
    fn multi_slot_drop_shifts_neighbors_and_does_not_materialize_absent_ranks() {
        let root = tempfile::tempdir().unwrap();
        let [a, b, c, d] = ["A", "B", "C", "D"].map(|label| place(root.path().join(label)));
        let mut prefs = SidebarPrefs::default();
        for place in [&a, &b, &c, &d] {
            prefs.pin(place.path.clone());
        }
        let all = [a.clone(), b.clone(), c.clone(), d.clone()];
        prefs.reorder_place(&all, &a.path, 3);
        prefs.reorder_place(&[a.clone(), c.clone(), d.clone()], &a.path, 0);
        assert_eq!(
            prefs.ordered_places(&all),
            [b.clone(), a.clone(), c.clone(), d.clone()]
        );
        prefs.reorder_pin(&a.path, 3);
        assert_eq!(prefs.pins(), &[b.path, c.path, d.path, a.path]);
    }

    #[test]
    fn malformed_future_and_concurrent_preferences_are_not_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let store = SidebarStore(root.path().join("sidebar.json"));
        let default = SidebarPrefs::default();
        let mut different = default.clone();
        different.pin(root.path().join("First"));
        for data in ["not JSON", r#"{"version":2,"pins":[],"place_order":[]}"#] {
            fs::write(&store.0, data).unwrap();
            assert!(store.load().is_err());
            assert!(store.save(&default, &different).is_err());
            assert_eq!(fs::read_to_string(&store.0).unwrap(), data);
        }
        fs::remove_file(&store.0).unwrap();
        store.save(&default, &different).unwrap();
        assert!(store.save(&default, &default).is_err());
        assert_eq!(store.load().unwrap(), different);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pin_keeps_literal_backslash_and_can_be_retried_after_return() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(r"Folder\Leaf");
        let store = SidebarStore(root.path().join("sidebar.json"));
        let empty = SidebarPrefs::default();
        let mut prefs = empty.clone();
        prefs.pin(path.clone());
        store.save(&empty, &prefs).unwrap();
        let saved = store.load().unwrap();
        assert_eq!(label(&saved.pins()[0]), r"Folder\Leaf");
        assert!(crate::navigation::read_location(root.path(), &saved.pins()[0]).is_err());
        fs::create_dir(&path).unwrap();
        assert_eq!(
            crate::navigation::read_location(root.path(), &saved.pins()[0])
                .unwrap()
                .path,
            path
        );
    }
}
