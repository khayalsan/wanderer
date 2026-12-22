//! Checked app-shortcut preferences. Runtime key routing and recording UI are
//! intentionally separate: this model neither installs nor consumes keys.
use crate::{
    profile,
    shortcut_keys::{ShortcutAction, key_label},
};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt, io,
    path::{Path, PathBuf},
};

const VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidKey,
    NeedsModifier,
    ReservedSystem,
    ReservedEditing,
    Fixed(ShortcutAction),
    InUse { key: String, action: ShortcutAction },
    UnsupportedVersion,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKey => write!(
                f,
                "Use one letter, number, punctuation key, or function key."
            ),
            Self::NeedsModifier => {
                write!(f, "Add Ctrl or Alt, or choose an available function key.")
            }
            Self::ReservedSystem => write!(
                f,
                "This combination is reserved for the system or keyboard input."
            ),
            Self::ReservedEditing => write!(
                f,
                "This combination is reserved for editing or built-in navigation."
            ),
            Self::Fixed(action) => {
                write!(f, "{} is shared with Terminal navigation.", action.label())
            }
            Self::InUse { key, action } => {
                write!(
                    f,
                    "{} is already assigned to {}.",
                    label(key),
                    action.label()
                )
            }
            Self::UnsupportedVersion => write!(f, "Unsupported shortcut preferences version."),
        }
    }
}

impl std::error::Error for Error {}

pub fn label(chord: &str) -> String {
    chord
        .split('-')
        .map(key_label)
        .collect::<Vec<_>>()
        .join("+")
}

/// Canonical GPUI logical chords are one key, not sequences. Letter case is
/// normalized; recording actual keystrokes must preserve Shift explicitly.
fn parse(action: ShortcutAction, chord: &str) -> Result<String, Error> {
    if chord.is_empty() || chord.len() > 48 || !chord.bytes().all(|c| c.is_ascii_graphic()) {
        return Err(Error::InvalidKey);
    }
    let chord = chord.to_ascii_lowercase();
    let mut tokens = chord.split('-');
    let key = tokens.next_back().unwrap_or_default();
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut os_modifier = false;
    for modifier in tokens {
        let bit = match modifier {
            "ctrl" => &mut ctrl,
            "alt" => &mut alt,
            "shift" => &mut shift,
            "cmd" | "super" | "win" | "meta" | "fn" | "secondary" => &mut os_modifier,
            _ => return Err(Error::InvalidKey),
        };
        if std::mem::replace(bit, true) {
            return Err(Error::InvalidKey);
        }
    }
    if os_modifier || alt && (ctrl || shift) {
        // Ctrl+Alt may be AltGr; Alt+Shift may switch input languages.
        return Err(Error::ReservedSystem);
    }

    let printable = key.len() == 1
        && key
            .bytes()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || b"`[],.\\/;='".contains(&c));
    let number = key
        .strip_prefix('f')
        .filter(|value| {
            !value.starts_with('0') && value.bytes().all(|digit| digit.is_ascii_digit())
        })
        .and_then(|value| value.parse::<u8>().ok())
        .filter(|n| (1..=24).contains(n));
    let builtin = matches!(
        key,
        "left"
            | "right"
            | "up"
            | "down"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "tab"
            | "space"
            | "esc"
            | "escape"
            | "enter"
            | "delete"
            | "backspace"
            | "insert"
            | "contextmenu"
    );
    if !printable && number.is_none() && !builtin {
        return Err(Error::InvalidKey);
    }

    let mut normalized = String::with_capacity(chord.len());
    for (present, name) in [(ctrl, "ctrl-"), (alt, "alt-"), (shift, "shift-")] {
        if present {
            normalized.push_str(name);
        }
    }
    normalized.push_str(key);
    if normalized == action.default_key() {
        return Ok(normalized);
    }
    if !action.is_editable() {
        return Err(Error::Fixed(action));
    }
    if alt && matches!(key, "f4" | "space" | "tab" | "escape" | "esc" | "f2") {
        return Err(Error::ReservedSystem);
    }
    if builtin
        || matches!(number, Some(1..=7 | 10..=12))
        || ctrl && matches!(key, "a" | "c" | "s" | "v" | "x" | "y" | "z")
    {
        return Err(Error::ReservedEditing);
    }
    if !ctrl && !alt && (number.is_none() || shift) {
        return Err(Error::NeedsModifier);
    }
    Ok(normalized)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct Preferences {
    /// Absent is default, explicit null is disabled, string is a checked chord.
    overrides: BTreeMap<ShortcutAction, Option<String>>,
}

impl Preferences {
    /// A preserved custom shortcut can occupy a default added later.
    pub fn default_owner(&self, action: ShortcutAction) -> Option<ShortcutAction> {
        if !action.available()
            || !action.may_yield_default()
            || self.overrides.contains_key(&action)
        {
            return None;
        }
        self.overrides
            .iter()
            .find(|(owner, key)| owner.available() && key.as_deref() == Some(action.default_key()))
            .map(|(&owner, _)| owner)
    }

    pub fn effective(&self, action: ShortcutAction) -> Option<&str> {
        if !action.available() {
            return None;
        }
        match self.overrides.get(&action) {
            Some(chord) => chord.as_deref(),
            None if self.default_owner(action).is_some() => None,
            None => Some(action.default_key()),
        }
    }

    fn ensure_available(&self, action: ShortcutAction, key: &str) -> Result<(), Error> {
        if let Some(&other) = ShortcutAction::ALL
            .iter()
            .find(|&&other| other != action && self.effective(other) == Some(key))
        {
            return Err(Error::InUse {
                key: key.into(),
                action: other,
            });
        }
        Ok(())
    }

    /// Check first without changing this profile, e.g. in a recorder preview.
    pub fn validate(&self, action: ShortcutAction, chord: &str) -> Result<String, Error> {
        let chord = parse(action, chord)?;
        self.ensure_available(action, &chord)?;
        Ok(chord)
    }

    pub fn set(&mut self, action: ShortcutAction, chord: &str) -> Result<(), Error> {
        let chord = self.validate(action, chord)?;
        if chord == action.default_key() {
            self.overrides.remove(&action);
        } else {
            self.overrides.insert(action, Some(chord));
        }
        Ok(())
    }

    pub fn disable(&mut self, action: ShortcutAction) -> Result<(), Error> {
        if !action.is_editable() {
            return Err(Error::Fixed(action));
        }
        self.overrides.insert(action, None);
        Ok(())
    }

    /// If another action uses the original key, never silently steal it.
    /// Resetting all is always possible as built-in defaults are unique.
    pub fn reset(&mut self, action: ShortcutAction) -> Result<(), Error> {
        self.ensure_available(action, action.default_key())?;
        self.overrides.remove(&action);
        Ok(())
    }

    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    version: u8,
    #[serde(deserialize_with = "unique_keys")]
    overrides: BTreeMap<ShortcutAction, Option<String>>,
}

fn unique_keys<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<ShortcutAction, Option<String>>, D::Error> {
    struct Visitor;
    impl<'de> de::Visitor<'de> for Visitor {
        type Value = BTreeMap<ShortcutAction, Option<String>>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("one value per known shortcut")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut result = BTreeMap::new();
            while let Some((action, chord)) = map.next_entry::<ShortcutAction, Option<String>>()? {
                match result.entry(action) {
                    Entry::Vacant(entry) => {
                        entry.insert(chord);
                    }
                    Entry::Occupied(_) => {
                        return Err(de::Error::custom(format!(
                            "Duplicate shortcut: {}",
                            action.id()
                        )));
                    }
                }
            }
            Ok(result)
        }
    }
    d.deserialize_map(Visitor)
}

impl TryFrom<Wire> for Preferences {
    type Error = Error;

    fn try_from(wire: Wire) -> Result<Self, Error> {
        if wire.version != VERSION {
            return Err(Error::UnsupportedVersion);
        }
        let mut overrides = BTreeMap::new();
        // Parse every saved override before comparing the final effective
        // map, so a deliberately reassigned default works in either order.
        for (action, chord) in wire.overrides {
            if !action.is_editable() {
                return Err(Error::Fixed(action));
            }
            match chord {
                Some(chord) => {
                    let chord = parse(action, &chord)?;
                    if chord != action.default_key() {
                        overrides.insert(action, Some(chord));
                    }
                }
                None => {
                    overrides.insert(action, None);
                }
            }
        }
        let checked = Self { overrides };
        for &action in ShortcutAction::ALL {
            if let Some(key) = checked.effective(action) {
                checked.ensure_available(action, key)?;
            }
        }
        Ok(checked)
    }
}

impl From<Preferences> for Wire {
    fn from(preferences: Preferences) -> Self {
        Self {
            version: VERSION,
            overrides: preferences.overrides,
        }
    }
}

#[derive(Clone)]
pub struct Store(PathBuf);

impl Store {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("shortcuts.json")))
    }

    /// Invalid, conflicting or newer files are errors, not writable defaults.
    /// The app may use clean in-memory defaults while showing read-only state.
    pub fn load(&self) -> io::Result<Option<Preferences>> {
        profile::load(&self.0, |_| true)
    }

    /// Compare the last loaded profile before replacing the file.
    pub fn save(&self, expected: Option<&Preferences>, next: &Preferences) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(self.load()?.as_ref() == expected),
            next,
            |_| true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ShortcutAction::*;

    #[test]
    fn defaults_added_in_later_catalogs_do_not_steal_saved_overrides() {
        let mut prefs: Preferences = serde_json::from_str(
            r#"{"version":1,"overrides":{"newTab":"ctrl-shift-f","find":"ctrl-b","list":"ctrl-i"}}"#,
        )
        .unwrap();
        assert_eq!(prefs.effective(NewTab), Some("ctrl-shift-f"));
        assert_eq!(prefs.effective(Find), Some("ctrl-b"));
        assert_eq!(prefs.effective(List), Some("ctrl-i"));
        assert_eq!(prefs.effective(SystemSearch), None);
        assert_eq!(prefs.default_owner(SystemSearch), Some(NewTab));
        assert_eq!(prefs.effective(Sidebar), None);
        assert_eq!(prefs.effective(Details), None);
        assert!(prefs.set(SystemSearch, "ctrl-shift-f").is_err());
        prefs.set(SystemSearch, "ctrl-shift-g").unwrap();
        assert_eq!(prefs.effective(SystemSearch), Some("ctrl-shift-g"));
        prefs.reset(NewTab).unwrap();
        prefs.reset(SystemSearch).unwrap();
        assert_eq!(prefs.effective(SystemSearch), Some("ctrl-shift-f"));
        let stored = serde_json::to_string(&prefs).unwrap();
        assert_eq!(serde_json::from_str::<Preferences>(&stored).unwrap(), prefs);
    }

    #[test]
    fn linux_new_folder_shortcut_is_not_active_on_other_platforms() {
        let action = NewFolder;
        let original = Preferences::default();
        assert_eq!(
            original.effective(action),
            if cfg!(target_os = "linux") {
                Some("ctrl-shift-n")
            } else {
                None
            }
        );
        let prefs: Preferences = serde_json::from_str(
            r#"{"version":1,"overrides":{"newTab":"ctrl-shift-n","newFolder":"ctrl-shift-j"}}"#,
        )
        .unwrap();
        assert_eq!(prefs.effective(NewTab), Some("ctrl-shift-n"));
        assert_eq!(
            prefs.effective(action),
            if cfg!(target_os = "linux") {
                Some("ctrl-shift-j")
            } else {
                None
            }
        );
        assert!(serde_json::to_string(&prefs).unwrap().contains("newFolder"));
    }

    #[test]
    fn terminal_default_is_native_and_yields_to_an_existing_override() {
        let prefs: Preferences =
            serde_json::from_str(r#"{"version":1,"overrides":{"newTab":"ctrl-`"}}"#).unwrap();
        assert_eq!(prefs.effective(NewTab), Some("ctrl-`"));
        assert_eq!(prefs.effective(Terminal), None);
        assert_eq!(
            Preferences::default().effective(Terminal),
            if cfg!(target_os = "linux") {
                Some("ctrl-`")
            } else {
                None
            }
        );
    }

    #[test]
    fn defaults_are_complete_and_shared_with_guide() {
        let prefs = Preferences::default();
        assert_eq!(prefs.effective(EditPath), Some("ctrl-l"));
        for (&action, &(name, key)) in ShortcutAction::ALL.iter().zip(crate::shortcut_keys::SHOWN) {
            assert_eq!(action.label(), name);
            assert_eq!(prefs.effective(action), action.available().then_some(key));
            assert_eq!(prefs.validate(action, key).unwrap(), key);
        }
    }

    #[test]
    fn edits_reject_duplicate_invalid_reservations_and_keep_the_prior_value() {
        let mut prefs = Preferences::default();
        prefs.set(NewTab, "SHIFT-CTRL-K").unwrap();
        assert_eq!(prefs.effective(NewTab), Some("ctrl-shift-k"));
        assert_eq!(label(prefs.effective(NewTab).unwrap()), "Ctrl+Shift+K");
        assert!(matches!(
            prefs.set(CloseTab, "ctrl-SHIFT-k"),
            Err(Error::InUse { action: NewTab, .. })
        ));
        for invalid in [
            "ctrl-ctrl-k",
            "ctrl-k ctrl-j",
            "ctrl-k->K",
            "ctrl-",
            "ctrl-f03",
            "ctrl-f+8",
            "é",
            "ctrl-🏠",
        ] {
            assert_eq!(prefs.set(NewTab, invalid), Err(Error::InvalidKey));
        }
        for reserved in [
            "ctrl-a",
            "ctrl-c",
            "ctrl-shift-v",
            "ctrl-enter",
            "shift-f10",
            "ctrl-up",
            "escape",
        ] {
            assert_eq!(prefs.set(NewTab, reserved), Err(Error::ReservedEditing));
        }
        for reserved in ["alt-f4", "ctrl-alt-k", "super-k", "alt-tab", "alt-shift-k"] {
            assert_eq!(prefs.set(NewTab, reserved), Err(Error::ReservedSystem));
        }
        for no_modifier in ["k", "shift-j", "shift-f9"] {
            assert_eq!(prefs.set(NewTab, no_modifier), Err(Error::NeedsModifier));
        }
        assert_eq!(prefs.effective(NewTab), Some("ctrl-shift-k"));
        assert_eq!(prefs.effective(CloseTab), Some("ctrl-w"));
    }

    #[test]
    fn defaults_can_be_reused_but_reset_never_steals_a_reused_key() {
        let mut prefs = Preferences::default();
        prefs.disable(NewTab).unwrap();
        prefs.set(CloseTab, "ctrl-t").unwrap();
        assert_eq!(prefs.effective(NewTab), None);
        assert_eq!(prefs.effective(CloseTab), Some("ctrl-t"));
        assert!(matches!(
            prefs.reset(NewTab),
            Err(Error::InUse {
                action: CloseTab,
                ..
            })
        ));
        assert_eq!(prefs.effective(NewTab), None);
        prefs.reset(CloseTab).unwrap();
        prefs.reset(NewTab).unwrap();
        assert_eq!(prefs.effective(NewTab), Some("ctrl-t"));
        prefs.set(Settings, "f8").unwrap();
        prefs.reset_all();
        assert_eq!(prefs, Preferences::default());
    }

    #[test]
    fn terminal_focus_controls_cannot_be_remapped_or_disabled() {
        let mut prefs = Preferences::default();
        for action in [SwitchPane, FocusDivider] {
            assert_eq!(prefs.set(action, "ctrl-k"), Err(Error::Fixed(action)));
            assert_eq!(prefs.disable(action), Err(Error::Fixed(action)));
            assert_eq!(prefs.effective(action), Some(action.default_key()));
        }
    }

    #[test]
    fn rejects_ambiguous_files_instead_of_normalizing_away_user_data() {
        for text in [
            r#"{"version":9,"overrides":{}}"#,
            r#"{"version":1,"overrides":{"newTab":"ctrl-k","newTab":null}}"#,
            r#"{"version":1,"overrides":{"newTab":"ctrl-k","closeTab":"CTRL-K"}}"#,
            r#"{"version":1,"overrides":{"newTab":"ctrl-w"}}"#,
            r#"{"version":1,"overrides":{"unrecognized":"ctrl-k"}}"#,
            r#"{"version":1,"overrides":{"newTab":"ctrl-c"}}"#,
            r#"{"version":1,"overrides":{"divider":null}}"#,
        ] {
            assert!(serde_json::from_str::<Preferences>(text).is_err(), "{text}");
        }
        let real: Preferences = serde_json::from_str(
            r#"{"version":1,"overrides":{"closeTab":"ctrl-t","newTab":null}}"#,
        )
        .unwrap();
        assert_eq!(real.effective(NewTab), None);
        assert_eq!(real.effective(CloseTab), Some("ctrl-t"));
    }

    #[test]
    fn store_round_trips_checked_values_and_never_overwrites_corrupt_or_stale_files() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("shortcuts.json");
        let store = Store(path.clone());
        let appearance = fixture.path().join("appearance.json");
        std::fs::write(&appearance, b"not a shortcut file").unwrap();
        assert_eq!(store.load().unwrap(), None);
        let mut a = Preferences::default();
        a.set(EditPath, "ctrl-j").unwrap();
        a.disable(CloseTab).unwrap();
        store.save(None, &a).unwrap();
        assert_eq!(store.load().unwrap(), Some(a.clone()));
        assert!(!std::fs::read_to_string(&path).unwrap().contains("ctrl-l"));
        let mut b = a.clone();
        b.reset(EditPath).unwrap();
        store.save(Some(&a), &b).unwrap();
        assert!(store.save(Some(&a), &a).is_err());
        assert_eq!(store.load().unwrap(), Some(b.clone()));
        std::fs::write(&path, br#"{"version":2,"overrides":{}}"#).unwrap();
        assert!(store.load().is_err());
        assert!(store.save(Some(&b), &a).is_err());
        assert_eq!(std::fs::read(&appearance).unwrap(), b"not a shortcut file");
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("\"version\":2")
        );
    }

    #[cfg(feature = "ui")]
    #[test]
    fn gpui_parser_accepts_defaults_and_custom_chords_without_reinterpreting_shift() {
        use gpui::{Keystroke, OperatingSystem};
        for os in [OperatingSystem::Linux, OperatingSystem::Windows] {
            for &action in ShortcutAction::ALL {
                let source = action.default_key();
                assert!(Keystroke::parse_with_os(source, os).is_ok(), "{source}");
            }
            for source in ["shift-Ctrl-j", "Ctrl-J", "alt-;", "f8", "ctrl-,"] {
                let action = if source == "ctrl-," { Settings } else { NewTab };
                let normalized = parse(action, source).unwrap();
                let parsed = Keystroke::parse_with_os(&normalized, os).unwrap();
                assert_eq!(parsed.modifiers.shift, normalized.contains("shift-"));
                assert_eq!(parsed.modifiers.control, normalized.contains("ctrl-"));
                assert_eq!(parsed.modifiers.alt, normalized.contains("alt-"));
                assert_eq!(parsed.key, normalized.rsplit('-').next().unwrap());
            }
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn rename_has_its_own_f2_and_respects_remap_or_disable() {
        use crate::shortcut_keys::ShortcutAction::{NewTab, RenameFile};
        let mut p=Preferences::default();
        assert_eq!(p.effective(RenameFile), Some("f2"));
        assert!(p.set(NewTab, "f2").is_err());
        p.set(RenameFile, "ctrl-j").unwrap();
        assert_eq!(p.effective(RenameFile), Some("ctrl-j"));
        assert_eq!(p.effective(NewTab), Some("ctrl-t"));
        p.disable(RenameFile).unwrap();
        assert_eq!(p.effective(RenameFile), None);
    }

}
