//! Native appearance settings use an independent, versioned profile.
use crate::profile;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogoColor {
    #[default]
    Blue,
    Emerald,
    Amber,
    Violet,
    Rose,
    Slate,
    Cobalt,
    Teal,
    Copper,
    Crimson,
    Olive,
    Graphite,
}

#[derive(Deserialize)]
struct Swatch {
    label: String,
    colors: [String; 3],
}

impl LogoColor {
    pub const ALL: [Self; 12] = [
        Self::Blue,
        Self::Emerald,
        Self::Amber,
        Self::Violet,
        Self::Rose,
        Self::Slate,
        Self::Cobalt,
        Self::Teal,
        Self::Copper,
        Self::Crimson,
        Self::Olive,
        Self::Graphite,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Emerald => "emerald",
            Self::Amber => "amber",
            Self::Violet => "violet",
            Self::Rose => "rose",
            Self::Slate => "slate",
            Self::Cobalt => "cobalt",
            Self::Teal => "teal",
            Self::Copper => "copper",
            Self::Crimson => "crimson",
            Self::Olive => "olive",
            Self::Graphite => "graphite",
        }
    }

    fn swatch(self) -> &'static Swatch {
        static PALETTE: OnceLock<BTreeMap<String, Swatch>> = OnceLock::new();
        &PALETTE.get_or_init(|| {
            serde_json::from_str(include_str!("../../assets/logo-colors.json"))
                .expect("Wanderer logo palette is valid")
        })[self.key()]
    }

    pub fn label(self) -> &'static str {
        &self.swatch().label
    }

    pub fn artwork(self) -> String {
        let [tab, top, bottom] = &self.swatch().colors;
        include_str!("../../assets/wanderer-icon.svg")
            .replace("#d9e5f6", tab)
            .replace("#91addb", top)
            .replace("#7192c8", bottom)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    version: u8,
    pub logo: LogoColor,
    pub reduce_motion: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            logo: LogoColor::Blue,
            reduce_motion: false,
        }
    }
}

#[derive(Clone)]
pub struct Store(PathBuf);

impl Store {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("appearance.json")))
    }

    pub fn load(&self) -> io::Result<Option<Preferences>> {
        profile::load(&self.0, |prefs: &Preferences| prefs.version == 1)
    }

    pub fn save(&self, expected: Option<&Preferences>, prefs: &Preferences) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(self.load()?.as_ref() == expected),
            prefs,
            |prefs| prefs.version == 1,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_matches_all_reference_colors_and_serde_keys() {
        let swatches: BTreeMap<String, Swatch> =
            serde_json::from_str(include_str!("../../assets/logo-colors.json")).unwrap();
        assert_eq!(swatches.len(), LogoColor::ALL.len());
        for color in LogoColor::ALL {
            let swatch = &swatches[color.key()];
            assert_eq!(color.label(), swatch.label);
            assert_eq!(serde_json::to_value(color).unwrap(), color.key());
            assert!(color.artwork().contains("url(#face)"));
            for fill in &swatch.colors {
                assert!(color.artwork().contains(fill));
            }
        }
    }

    #[test]
    fn persists_independent_options_without_overwriting_stale_or_newer_preferences() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("appearance.json");
        let store = Store(path.clone());
        let a = Preferences {
            logo: LogoColor::Olive,
            ..Preferences::default()
        };
        assert_eq!(store.load().unwrap(), None);
        store.save(None, &a).unwrap();
        let b = Preferences {
            reduce_motion: true,
            ..a.clone()
        };
        store.save(Some(&a), &b).unwrap();
        assert_eq!(store.load().unwrap(), Some(b.clone()));
        assert!(store.save(Some(&a), &a).is_err());
        std::fs::write(
            &path,
            br#"{"version":2,"logo":"blue","reduce_motion":false}"#,
        )
        .unwrap();
        assert!(store.load().is_err());
        assert!(store.save(Some(&b), &b).is_err());
        assert!(
            std::fs::read_to_string(path)
                .unwrap()
                .contains("\"version\":2")
        );
    }
}
