//! Native appearance settings use an independent, versioned profile.
use crate::{
    profile,
    theme_palette::{CustomColors, Palette, ThemeChoice},
};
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
#[serde(try_from = "PreferencesWire")]
pub struct Preferences {
    version: u8,
    pub logo: LogoColor,
    pub reduce_motion: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub automatic_folder_sizes: bool,
    #[serde(serialize_with = "theme_id::serialize")]
    pub theme: ThemeChoice,
    #[serde(skip_serializing_if = "PanelLayout::is_islands")]
    pub layout: PanelLayout,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "custom_colors::serialize"
    )]
    custom_colors: Option<CustomColors>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferencesWire {
    version: u8,
    logo: LogoColor,
    reduce_motion: bool,
    #[serde(default)]
    automatic_folder_sizes: bool,
    #[serde(default, deserialize_with = "theme_id::deserialize")]
    theme: ThemeChoice,
    #[serde(default)]
    layout: PanelLayout,
    // Absence is valid for older profiles; explicit null is not a color set.
    #[serde(default, deserialize_with = "custom_colors::deserialize")]
    custom_colors: Option<CustomColors>,
}

impl TryFrom<PreferencesWire> for Preferences {
    type Error = &'static str;

    fn try_from(wire: PreferencesWire) -> Result<Self, Self::Error> {
        let prefs = Self {
            version: wire.version,
            logo: wire.logo,
            reduce_motion: wire.reduce_motion,
            automatic_folder_sizes: wire.automatic_folder_sizes,
            theme: wire.theme,
            layout: wire.layout,
            custom_colors: wire.custom_colors,
        };
        if !prefs.valid() {
            return Err("Invalid or unsupported appearance preferences");
        }
        Ok(prefs)
    }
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
        ThemeChoice::from_id(&id).ok_or_else(|| D::Error::custom("Unknown theme"))
    }
}

mod custom_colors {
    use crate::theme_palette::{CustomColors, RgbHex};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Wire {
        workspace: CanonicalHex,
        panels: CanonicalHex,
        text: CanonicalHex,
        accent: CanonicalHex,
    }

    struct CanonicalHex(RgbHex);

    impl Serialize for CanonicalHex {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.collect_str(&self.0)
        }
    }

    impl<'de> Deserialize<'de> for CanonicalHex {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            // Owned JSON escapes may produce an owned string, but the profile
            // loader already caps the source file; don't normalize bad profile values.
            let text = String::deserialize(d)?;
            if text.as_bytes().first() == Some(&b'#')
                && text.as_bytes().get(1..).is_some_and(|digits| {
                    digits.len() == 6
                        && digits
                            .iter()
                            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                })
                && let Some(rgb) = RgbHex::parse(&text)
            {
                return Ok(Self(rgb));
            }
            Err(D::Error::custom("Expected a canonical #rrggbb color"))
        }
    }

    pub fn serialize<S: Serializer>(value: &Option<CustomColors>, s: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(colors) => Wire {
                workspace: CanonicalHex(colors.workspace),
                panels: CanonicalHex(colors.panels),
                text: CanonicalHex(colors.text),
                accent: CanonicalHex(colors.accent),
            }
            .serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<CustomColors>, D::Error> {
        let wire = Wire::deserialize(d)?;
        Ok(Some(CustomColors {
            workspace: wire.workspace.0,
            panels: wire.panels.0,
            text: wire.text.0,
            accent: wire.accent.0,
        }))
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
            custom_colors: None,
        }
    }
}

impl Preferences {
    fn valid(&self) -> bool {
        self.version == 1
            && (self.theme.is_available()
                || self.theme == ThemeChoice::Custom && self.custom_colors.is_some())
    }

    /// Remember the requested, not contrast-fitted, values even while using
    /// another theme. A profile with no prior Custom choice has no draft here.
    pub fn custom_colors(&self) -> Option<CustomColors> {
        self.custom_colors
    }

    /// Build the candidate for a later explicit Save. No writes or process
    /// appearance changes occur here. Use Store::save with the original snapshot.
    pub fn with_custom_theme(&self, colors: CustomColors) -> Self {
        Self {
            theme: ThemeChoice::Custom,
            custom_colors: Some(colors),
            ..self.clone()
        }
    }

    /// Resolve only a complete Custom setting, never a guessed palette. A
    /// caller can detect an invalid in-memory state before publishing a change.
    pub fn resolved_palette(&self, system_dark: bool) -> Option<Palette> {
        if !self.valid() {
            return None;
        }
        match self.theme {
            ThemeChoice::Custom => self.custom_colors.map(|colors| colors.derive().palette),
            theme => theme.preset(system_dark),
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

    const CUSTOM_VECTOR: &str =
        r##"{"workspace":"#101b24","panels":"#fafafa","text":"#192022","accent":"#16312a"}"##;

    #[test]
    fn custom_save_candidate_round_trips_requested_colors_without_resetting_other_options() {
        let old: Preferences = serde_json::from_str(
            r#"{"version":1,"theme":"linen","logo":"olive","layout":"joined","reduce_motion":true,"automatic_folder_sizes":true}"#,
        ).unwrap();
        assert_eq!(old.custom_colors(), None);
        assert!(
            serde_json::to_value(&old)
                .unwrap()
                .get("custom_colors")
                .is_none()
        );
        assert_eq!(old.resolved_palette(true), ThemeChoice::Linen.preset(true));
        let colors = CustomColors::parse("101B24", "#FAFAFA", "192022", "16312A").unwrap();
        let next = old.with_custom_theme(colors);
        assert_eq!(old.theme, ThemeChoice::Linen);
        assert_eq!(next.theme, ThemeChoice::Custom);
        assert_eq!(next.logo, old.logo);
        assert_eq!(next.layout, old.layout);
        assert_eq!(next.reduce_motion, old.reduce_motion);
        assert_eq!(next.automatic_folder_sizes, old.automatic_folder_sizes);
        assert_eq!(next.custom_colors(), Some(colors));
        let fitted = next.resolved_palette(true).unwrap();
        assert_eq!(fitted, next.resolved_palette(false).unwrap());
        assert_eq!(fitted.sidebar, 0x71777d);
        assert_ne!(fitted.sidebar, colors.panels.rgb());

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("appearance.json");
        let store = Store(path.clone());
        store.save(None, &old).unwrap();
        store.save(Some(&old), &next).unwrap();
        let stored_json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            stored_json["custom_colors"],
            serde_json::from_str::<serde_json::Value>(CUSTOM_VECTOR).unwrap()
        );
        assert_eq!(stored_json["theme"], "custom");
        let mut loaded = store.load().unwrap().unwrap();
        assert_eq!(loaded, next);

        // The normal appearance settings writer clones the expected model
        // and edits one field. An unrelated edit cannot drop the Custom choice.
        loaded.logo = LogoColor::Blue;
        store.save(Some(&next), &loaded).unwrap();
        assert_eq!(store.load().unwrap().unwrap().custom_colors(), Some(colors));
        assert_eq!(store.load().unwrap().unwrap().theme, ThemeChoice::Custom);
        let mut named = loaded.clone();
        named.theme = ThemeChoice::System;
        store.save(Some(&loaded), &named).unwrap();
        let after = store.load().unwrap().unwrap();
        assert_eq!(after, named);
        assert_eq!(after.custom_colors(), Some(colors));
        assert_eq!(
            after.resolved_palette(false),
            ThemeChoice::Light.preset(false)
        );
        assert_eq!(after.resolved_palette(true), ThemeChoice::Dark.preset(true));

        // Losing a cooperating writer's update cannot look like a successful save.
        let before_retry = std::fs::read(&path).unwrap();
        assert_eq!(
            store.save(Some(&loaded), &next).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&path).unwrap(), before_retry);
    }

    #[test]
    fn invalid_custom_profiles_fail_closed_without_replacing_existing_bytes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("appearance.json");
        let store = Store(path.clone());
        let cases = [
            (1, "custom", String::new()),
            (1, "custom", r#","custom_colors":null"#.to_owned()),
            (1, "linen", r#","custom_colors":null"#.to_owned()),
            (
                1,
                "custom",
                format!(r#","custom_colors":{CUSTOM_VECTOR},"custom_colors":{CUSTOM_VECTOR}"#),
            ),
            (
                1,
                "custom",
                format!(r#","custom_colors":{CUSTOM_VECTOR},"unsupported":true"#),
            ),
            (
                1,
                "not-a-theme",
                format!(r#","custom_colors":{CUSTOM_VECTOR}"#),
            ),
            (2, "custom", format!(r#","custom_colors":{CUSTOM_VECTOR}"#)),
            (
                1,
                "custom",
                format!(
                    r#","custom_colors":{}"#,
                    CUSTOM_VECTOR.replace(r##","accent":"#16312a""##, "")
                ),
            ),
            (
                1,
                "custom",
                format!(
                    r#","custom_colors":{}"#,
                    CUSTOM_VECTOR.replace(
                        r##""workspace":"#101b24""##,
                        r##""workspace":"#101b24","workspace":"#000000""##
                    )
                ),
            ),
            (
                1,
                "custom",
                format!(
                    r#","custom_colors":{}"#,
                    CUSTOM_VECTOR.replace(
                        r##""panels":"#fafafa""##,
                        r##""panels":"#fafafa","extra":"#000000""##
                    )
                ),
            ),
            (
                1,
                "custom",
                format!(
                    r#","custom_colors":{}"#,
                    CUSTOM_VECTOR.replace("#fafafa", "fafafa")
                ),
            ),
            (
                1,
                "custom",
                format!(
                    r#","custom_colors":{}"#,
                    CUSTOM_VECTOR.replace("#fafafa", "#FaFaFa")
                ),
            ),
            (
                1,
                "custom",
                format!(
                    r#","custom_colors":{}"#,
                    CUSTOM_VECTOR.replace("#16312a", "#16312aff")
                ),
            ),
            (
                1,
                "linen",
                format!(
                    r#","custom_colors":{}"#,
                    CUSTOM_VECTOR.replace("#fafafa", "transparent")
                ),
            ),
        ];
        for (version, theme, extra) in cases {
            let bytes = format!(
                r#"{{"version":{version},"theme":"{theme}","logo":"blue","reduce_motion":false{extra}}}"#
            );
            std::fs::write(&path, &bytes).unwrap();
            assert!(
                serde_json::from_str::<Preferences>(&bytes).is_err(),
                "{bytes}"
            );
            assert!(store.load().is_err(), "{bytes}");
            assert!(
                store.save(None, &Preferences::default()).is_err(),
                "{bytes}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes.as_bytes());
        }
        let invalid = Preferences {
            theme: ThemeChoice::Custom,
            ..Preferences::default()
        };
        assert_eq!(invalid.resolved_palette(false), None);
        assert_eq!(invalid.resolved_palette(true), None);
        assert!(!ThemeChoice::Custom.is_available());
    }

    #[test]
    fn legacy_transfer_still_cannot_propose_custom_even_if_current_profile_has_colors() {
        use crate::legacy_appearance::{FieldChange, Unsupported, decode};
        let colors = CustomColors::parse("#101b24", "#fafafa", "#192022", "#16312a").unwrap();
        let current = Preferences::default().with_custom_theme(colors);
        let custom_only = br#"{"format":"wanderer-transfer","version":1,"source":"1.5.0","platform":"linux","appearance":{"theme":"custom"}}"#;
        for base in [Preferences::default(), current.clone()] {
            let plan = decode(custom_only).unwrap().review(&base);
            assert_eq!(
                plan.theme,
                FieldChange::Unsupported(Unsupported::CustomTheme)
            );
            assert!(plan.candidate().is_none());
        }

        let with_logo = br##"{"format":"wanderer-transfer","version":1,"source":"1.5.0","platform":"linux","appearance":{"theme":"custom","logo":"olive","custom_colors":{"workspace":"#000000"}}}"##;
        let plan = decode(with_logo).unwrap().review(&current);
        assert_eq!(
            plan.theme,
            FieldChange::Unsupported(Unsupported::CustomTheme)
        );
        assert_eq!(plan.skipped_appearance_fields, 1);
        let candidate = plan.candidate().unwrap();
        assert_eq!(candidate.logo, LogoColor::Olive);
        assert_eq!(candidate.theme, ThemeChoice::Custom);
        assert_eq!(candidate.custom_colors(), Some(colors));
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
