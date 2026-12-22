//! Native appearance settings use an independent, versioned profile.
use crate::{profile, theme_palette::ThemeChoice};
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

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelLayout {
    #[default]
    Islands,
    Joined,
}

impl PanelLayout {
    pub fn is_islands(&self) -> bool {
        *self == Self::Islands
    }

    pub fn inset(self) -> f32 {
        if self.is_islands() { 8. } else { 0. }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    version: u8,
    pub logo: LogoColor,
    pub reduce_motion: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub automatic_folder_sizes: bool,
    #[serde(default, with = "theme_id")]
    pub theme: ThemeChoice,
    #[serde(default, skip_serializing_if = "PanelLayout::is_islands")]
    pub layout: PanelLayout,
}

fn is_false(value: &bool) -> bool {
    !*value
}

mod theme_id {
    use super::ThemeChoice;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(value: &ThemeChoice, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(value.id())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ThemeChoice, D::Error> {
        let id = String::deserialize(d)?;
        ThemeChoice::from_id(&id)
            .filter(|choice| choice.is_available())
            .ok_or_else(|| D::Error::custom("Unknown or unavailable theme"))
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            logo: LogoColor::Blue,
            reduce_motion: false,
            automatic_folder_sizes: false,
            theme: ThemeChoice::default(),
            layout: PanelLayout::default(),
        }
    }
}

impl Preferences {
    fn valid(&self) -> bool {
        self.version == 1 && self.theme.is_available()
    }
}

#[derive(Clone)]
pub struct Store(PathBuf);

impl Store {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("appearance.json")))
    }

    pub fn load(&self) -> io::Result<Option<Preferences>> {
        profile::load(&self.0, Preferences::valid)
    }

    /// Bind this store's absent destination for explicit review on Linux.
    /// Neither this method nor reading a transfer writes settings.
    #[cfg(target_os = "linux")]
    pub fn prepare_initial_import(
        &self,
        review: crate::legacy_appearance::ReviewPlan,
    ) -> Result<
        crate::appearance_import_linux::ReviewedInitialImport,
        crate::appearance_import_linux::ImportError,
    > {
        if !review.candidate().is_some_and(Preferences::valid) {
            return Err(crate::appearance_import_linux::ImportError::NoChange);
        }
        crate::appearance_import_linux::prepare(&self.0, review)
    }

    pub fn save(&self, expected: Option<&Preferences>, prefs: &Preferences) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(self.load()?.as_ref() == expected),
            prefs,
            Preferences::valid,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_appearance_profiles_keep_current_layout_and_joined_is_independent() {
        let old: Preferences = serde_json::from_str(
            r#"{"version":1,"logo":"olive","reduce_motion":true,"theme":"dark"}"#,
        )
        .unwrap();
        assert_eq!(old.layout, PanelLayout::Islands);
        assert_eq!(old.layout.inset(), 8.);
        let changed = Preferences {
            layout: PanelLayout::Joined,
            ..old.clone()
        };
        assert_eq!(changed.layout.inset(), 0.);
        let saved = serde_json::to_value(&changed).unwrap();
        assert_eq!(saved["layout"], "joined");
        assert_eq!(
            serde_json::from_value::<Preferences>(saved).unwrap(),
            changed
        );
        assert!(serde_json::to_value(old).unwrap().get("layout").is_none());
    }

    #[test]
    fn automatic_folder_sizes_is_opt_in_and_independent_of_other_preferences() {
        let old: Preferences = serde_json::from_str(
            r#"{"version":1,"logo":"olive","reduce_motion":true,"theme":"dark","layout":"joined"}"#,
        )
        .unwrap();
        assert!(!old.automatic_folder_sizes);
        assert!(
            serde_json::to_value(&old)
                .unwrap()
                .get("automatic_folder_sizes")
                .is_none()
        );
        let root = tempfile::tempdir().unwrap();
        let store = Store(root.path().join("appearance.json"));
        store.save(None, &old).unwrap();
        let next = Preferences {
            automatic_folder_sizes: true,
            ..old.clone()
        };
        store.save(Some(&old), &next).unwrap();
        let loaded = store.load().unwrap().unwrap();
        assert_eq!(loaded, next);
        assert_eq!(loaded.layout, PanelLayout::Joined);
        assert!(loaded.reduce_motion);
    }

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
    fn pre_theme_profile_defaults_to_obsidian_and_upgrades_without_resetting_options() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("appearance.json");
        std::fs::write(
            &path,
            br#"{"version":1,"logo":"olive","reduce_motion":true}"#,
        )
        .unwrap();
        let store = Store(path.clone());
        let old = store.load().unwrap().unwrap();
        assert_eq!(old.theme, ThemeChoice::Obsidian);
        assert_eq!(old.logo, LogoColor::Olive);
        assert!(old.reduce_motion);

        let next = Preferences {
            theme: ThemeChoice::CatppuccinLatte,
            ..old.clone()
        };
        store.save(Some(&old), &next).unwrap();
        assert_eq!(store.load().unwrap(), Some(next));
        let current: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(current["theme"], "catppuccin-latte");
        assert_eq!(current["logo"], "olive");
        assert_eq!(current["reduce_motion"], true);
    }

    #[test]
    fn rejects_unavailable_themes_without_overwriting_profile() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("appearance.json");
        let store = Store(path.clone());
        for theme in ["custom", "unknown", "CatppuccinMocha"] {
            let current =
                format!(r#"{{"version":1,"logo":"blue","reduce_motion":false,"theme":"{theme}"}}"#);
            std::fs::write(&path, current.as_bytes()).unwrap();
            assert!(store.load().is_err());
            assert!(store.save(None, &Preferences::default()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), current.as_bytes());
        }
        let next = Preferences {
            theme: ThemeChoice::Custom,
            ..Preferences::default()
        };
        assert!(store.save(None, &next).is_err());
    }

    #[test]
    fn persists_independent_options_without_overwriting_stale_or_newer_preferences() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("appearance.json");
        let store = Store(path.clone());
        let a = Preferences {
            logo: LogoColor::Olive,
            theme: ThemeChoice::System,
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
