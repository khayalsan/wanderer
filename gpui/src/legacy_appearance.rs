//! Decode an explicit Wanderer 1.5 appearance export into a read-only review.
//! This module accepts bytes only. It has no profile or filesystem authority.

use crate::{
    appearance::{LogoColor, PanelLayout, Preferences},
    theme_palette::ThemeChoice,
};
use serde::{
    Deserialize, Deserializer,
    de::{
        self, DeserializeSeed, MapAccess, SeqAccess, Visitor,
        value::{Error as ValueError, StrDeserializer},
    },
};
use std::{collections::HashSet, fmt};

pub const MAX_EXPORT_BYTES: usize = 32 * 1024;
const MAX_IGNORED_DEPTH: u8 = 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourcePlatform {
    Linux,
    Windows,
}

impl SourcePlatform {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }
}

/// These labels are claimed by the document, not verified provenance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeclaredSource {
    pub release: &'static str,
    pub platform: SourcePlatform,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeError {
    TooLarge,
    InvalidDocument,
    UnsuitableFormat,
    UnsupportedVersion,
    UnsupportedSourceRelease,
    UnsupportedSourcePlatform,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            Self::TooLarge => "The Wanderer transfer file is too large.",
            Self::InvalidDocument => "The Wanderer transfer document is invalid.",
            Self::UnsuitableFormat => "Choose a Wanderer transfer file.",
            Self::UnsupportedVersion => "This Wanderer transfer format version is not supported.",
            Self::UnsupportedSourceRelease => "This Wanderer source release is not supported.",
            Self::UnsupportedSourcePlatform => "This Wanderer source platform is not supported.",
        };
        f.write_str(reason)
    }
}

impl std::error::Error for DecodeError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unsupported {
    CustomTheme,
    UnknownValue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldChange<T> {
    NotIncluded,
    Unsupported(Unsupported),
    Unchanged(T),
    Change { before: T, after: T },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewPlan {
    pub declared_source: DeclaredSource,
    pub theme: FieldChange<ThemeChoice>,
    pub layout: FieldChange<PanelLayout>,
    pub logo: FieldChange<LogoColor>,
    /// Unrecognized appearance properties were ignored, not retained or applied.
    pub skipped_appearance_fields: usize,
    candidate: Option<Preferences>,
    reviewed_base: Preferences,
}

impl ReviewPlan {
    /// In-memory proposed settings only. They confer no approval or authority
    /// to persist changes, and must not be reused after current settings change.
    pub fn candidate(&self) -> Option<&Preferences> {
        self.candidate.as_ref()
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn reviewed_base(&self) -> &Preferences {
        &self.reviewed_base
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct Transfer {
    declared_source: DeclaredSource,
    theme: Option<Result<ThemeChoice, Unsupported>>,
    layout: Option<Result<PanelLayout, Unsupported>>,
    logo: Option<Result<LogoColor, Unsupported>>,
    skipped_appearance_fields: usize,
}

/// Decode the deliberately narrow bridge format, not the 1.x WebView data.
/// Unknown top-level fields, repeated keys, trailing input, and wrong types
/// for known fields reject the document. Unknown appearance keys are counted
/// and discarded only after structurally validating their entire value.
///
/// The size check describes this in-memory API. A future file chooser must
/// independently bound its read before allocating the input buffer.
pub fn decode(bytes: &[u8]) -> Result<Transfer, DecodeError> {
    if bytes.len() > MAX_EXPORT_BYTES {
        return Err(DecodeError::TooLarge);
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| DecodeError::InvalidDocument)?;
    if wire.format != "wanderer-transfer" {
        return Err(DecodeError::UnsuitableFormat);
    }
    if wire.version != 1 {
        return Err(DecodeError::UnsupportedVersion);
    }
    if wire.source != "1.5.0" {
        return Err(DecodeError::UnsupportedSourceRelease);
    }
    let platform = match wire.platform.as_str() {
        "linux" => SourcePlatform::Linux,
        "windows" => SourcePlatform::Windows,
        _ => return Err(DecodeError::UnsupportedSourcePlatform),
    };
    Ok(Transfer {
        declared_source: DeclaredSource {
            release: "1.5.0",
            platform,
        },
        theme: wire.appearance.theme.as_deref().map(decode_theme),
        layout: wire.appearance.layout.as_deref().map(decode_choice),
        logo: wire.appearance.logo.as_deref().map(decode_choice),
        skipped_appearance_fields: wire.appearance.skipped,
    })
}

impl Transfer {
    pub fn review(&self, current: &Preferences) -> ReviewPlan {
        let theme = review_field(self.theme, current.theme);
        let layout = review_field(self.layout, current.layout);
        let logo = review_field(self.logo, current.logo);
        let mut candidate = current.clone();
        if let FieldChange::Change { after, .. } = theme {
            candidate.theme = after;
        }
        if let FieldChange::Change { after, .. } = layout {
            candidate.layout = after;
        }
        if let FieldChange::Change { after, .. } = logo {
            candidate.logo = after;
        }
        ReviewPlan {
            declared_source: self.declared_source,
            theme,
            layout,
            logo,
            skipped_appearance_fields: self.skipped_appearance_fields,
            candidate: (&candidate != current).then_some(candidate),
            reviewed_base: current.clone(),
        }
    }
}

fn decode_theme(raw: &str) -> Result<ThemeChoice, Unsupported> {
    if raw == "custom" {
        return Err(Unsupported::CustomTheme);
    }
    ThemeChoice::from_id(raw)
        .filter(|theme| theme.is_available())
        .ok_or(Unsupported::UnknownValue)
}

fn decode_choice<'a, T: Deserialize<'a>>(raw: &'a str) -> Result<T, Unsupported> {
    T::deserialize(StrDeserializer::<ValueError>::new(raw)).map_err(|_| Unsupported::UnknownValue)
}

fn review_field<T: Copy + Eq>(
    requested: Option<Result<T, Unsupported>>,
    before: T,
) -> FieldChange<T> {
    match requested {
        None => FieldChange::NotIncluded,
        Some(Err(reason)) => FieldChange::Unsupported(reason),
        Some(Ok(after)) if before == after => FieldChange::Unchanged(before),
        Some(Ok(after)) => FieldChange::Change { before, after },
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    format: String,
    version: u64,
    source: String,
    platform: String,
    appearance: AppearanceWire,
}

#[derive(Debug, Default, Eq, PartialEq)]
struct AppearanceWire {
    theme: Option<String>,
    layout: Option<String>,
    logo: Option<String>,
    skipped: usize,
}

impl<'de> Deserialize<'de> for AppearanceWire {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct AppearanceVisitor;
        impl<'de> Visitor<'de> for AppearanceVisitor {
            type Value = AppearanceWire;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an appearance object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut seen = HashSet::new();
                let mut values = AppearanceWire::default();
                while let Some(key) = map.next_key::<String>()? {
                    let field = match key.as_str() {
                        "theme" => Some(&mut values.theme),
                        "layout" => Some(&mut values.layout),
                        "logo" => Some(&mut values.logo),
                        _ => None,
                    };
                    unique(&mut seen, key)?;
                    if let Some(field) = field {
                        *field = Some(map.next_value()?);
                    } else {
                        map.next_value_seed(IgnoreChecked(0))?;
                        values.skipped += 1;
                    }
                }
                Ok(values)
            }
        }
        input.deserialize_map(AppearanceVisitor)
    }
}

fn unique<E: de::Error>(seen: &mut HashSet<String>, key: String) -> Result<(), E> {
    if seen.insert(key) {
        Ok(())
    } else {
        Err(E::custom("repeated property"))
    }
}

/// Unlike IgnoredAny this validates nesting and decoded-key uniqueness, so
/// repeated keys inside a skipped property never pass the document gate.
struct IgnoreChecked(u8);

impl<'de> DeserializeSeed<'de> for IgnoreChecked {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        if self.0 >= MAX_IGNORED_DEPTH {
            return Err(de::Error::custom("unsupported appearance nesting"));
        }
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for IgnoreChecked {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a bounded JSON value")
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<(), A::Error> {
        while list.next_element_seed(IgnoreChecked(self.0 + 1))?.is_some() {}
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            unique(&mut seen, key)?;
            map.next_value_seed(IgnoreChecked(self.0 + 1))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(appearance: &str) -> Vec<u8> {
        format!(
            r#"{{"format":"wanderer-transfer","version":1,"source":"1.5.0","platform":"linux","appearance":{appearance}}}"#
        )
        .into_bytes()
    }

    fn plan(appearance: &str, current: &Preferences) -> ReviewPlan {
        decode(&wire(appearance)).unwrap().review(current)
    }

    #[test]
    fn proposes_only_recognized_appearance_and_preserves_independent_preferences() {
        let mut current = Preferences::default();
        current.reduce_motion = true;
        current.automatic_folder_sizes = true;
        let before = current.clone();
        let first = plan(
            r#"{"theme":"catppuccin-mocha","layout":"joined","logo":"olive","thumbnails":false,"automaticFolderSizes":false,"reduce_motion":false}"#,
            &current,
        );
        let reordered = plan(
            r#"{"reduce_motion":false,"layout":"joined","automaticFolderSizes":false,"logo":"olive","thumbnails":false,"theme":"catppuccin-mocha"}"#,
            &current,
        );
        assert_eq!(first, reordered);
        assert_eq!(first.declared_source.release, "1.5.0");
        assert_eq!(first.declared_source.platform.label(), "linux");
        assert_eq!(first.skipped_appearance_fields, 3);
        assert_eq!(
            first.theme,
            FieldChange::Change {
                before: current.theme,
                after: ThemeChoice::CatppuccinMocha,
            }
        );
        assert_eq!(
            first.layout,
            FieldChange::Change {
                before: PanelLayout::Islands,
                after: PanelLayout::Joined,
            }
        );
        assert_eq!(
            first.logo,
            FieldChange::Change {
                before: LogoColor::Blue,
                after: LogoColor::Olive,
            }
        );
        let proposed = first.candidate().unwrap();
        assert_eq!(proposed.theme, ThemeChoice::CatppuccinMocha);
        assert_eq!(proposed.layout, PanelLayout::Joined);
        assert_eq!(proposed.logo, LogoColor::Olive);
        assert!(proposed.automatic_folder_sizes && proposed.reduce_motion);
        assert_eq!(before, current);
    }

    #[test]
    fn system_and_exact_known_ids_work_for_either_declared_platform() {
        for choice in ThemeChoice::ALL
            .into_iter()
            .filter(|theme| theme.is_available())
        {
            let current = Preferences::default();
            let raw = format!(r#"{{"theme":"{}","logo":"blue"}}"#, choice.id());
            let input = String::from_utf8(wire(&raw))
                .unwrap()
                .replace("linux", "windows");
            let review = decode(input.as_bytes()).unwrap().review(&current);
            assert_eq!(review.declared_source.platform.label(), "windows");
            assert_eq!(
                review.theme,
                if choice == current.theme {
                    FieldChange::Unchanged(choice)
                } else {
                    FieldChange::Change {
                        before: current.theme,
                        after: choice,
                    }
                }
            );
            assert_eq!(review.logo, FieldChange::Unchanged(LogoColor::Blue));
            assert_eq!(review.layout, FieldChange::NotIncluded);
        }
    }

    #[test]
    fn all_shared_logo_ids_round_trip_and_both_panel_layouts_are_exact() {
        let shared: std::collections::BTreeMap<String, serde_json::Value> =
            serde_json::from_str(include_str!("../../assets/logo-colors.json")).unwrap();
        let current = Preferences::default();
        assert_eq!(shared.len(), LogoColor::ALL.len());
        for logo in LogoColor::ALL {
            let id = serde_json::to_value(logo).unwrap();
            assert!(shared.contains_key(id.as_str().unwrap()));
            let review = plan(&format!(r#"{{"logo":{id},"layout":"islands"}}"#), &current);
            assert_eq!(review.layout, FieldChange::Unchanged(PanelLayout::Islands));
            if logo == current.logo {
                assert_eq!(review.logo, FieldChange::Unchanged(logo));
            } else {
                assert_eq!(review.candidate().unwrap().logo, logo);
            }
        }
    }

    #[test]
    fn custom_and_unknown_values_never_pick_fallbacks() {
        let current = Preferences::default();
        let review = plan(
            r##"{"theme":"custom","layout":"other-layout","logo":"unknown","custom":{"workspace":"#123456"}}"##,
            &current,
        );
        assert_eq!(
            review.theme,
            FieldChange::Unsupported(Unsupported::CustomTheme)
        );
        assert_eq!(
            review.layout,
            FieldChange::Unsupported(Unsupported::UnknownValue)
        );
        assert_eq!(
            review.logo,
            FieldChange::Unsupported(Unsupported::UnknownValue)
        );
        assert_eq!(review.skipped_appearance_fields, 1);
        assert!(review.candidate().is_none());
        let mixed = plan(r#"{"theme":"unfamiliar","logo":"teal"}"#, &current);
        assert_eq!(
            mixed.theme,
            FieldChange::Unsupported(Unsupported::UnknownValue)
        );
        assert_eq!(mixed.candidate().unwrap().theme, current.theme);
        assert_eq!(mixed.candidate().unwrap().logo, LogoColor::Teal);
        assert!(plan("{}", &current).candidate().is_none());
    }

    #[test]
    fn distinct_format_and_provenance_errors_do_not_echo_input() {
        let source = String::from_utf8(wire("{}")).unwrap();
        for (old, new, expected) in [
            (
                "wanderer-transfer",
                "non-transfer",
                DecodeError::UnsuitableFormat,
            ),
            (
                "\"version\":1",
                "\"version\":2",
                DecodeError::UnsupportedVersion,
            ),
            ("1.5.0", "9.0.0", DecodeError::UnsupportedSourceRelease),
            (
                "linux",
                "unknown-platform",
                DecodeError::UnsupportedSourcePlatform,
            ),
        ] {
            let result = decode(source.replace(old, new).as_bytes());
            assert_eq!(result, Err(expected));
            assert!(!expected.to_string().contains(new));
        }
    }

    #[test]
    fn strict_envelope_and_known_fields_reject_bad_shapes_and_trailing_data() {
        let source = String::from_utf8(wire("{}")).unwrap();
        let unrecognized_envelope = source.replacen("{", r#"{"pins":[],"#, 1);
        let duplicate_envelope = source.replacen("{", r#"{"version":1,"#, 1);
        let trailing_input = format!("{source}{{}}");
        for input in [
            wire("[]"),
            wire("null"),
            wire(r#"{"theme":null}"#),
            wire(r#"{"logo":42}"#),
            wire("{"),
            unrecognized_envelope.into_bytes(),
            duplicate_envelope.into_bytes(),
            trailing_input.into_bytes(),
            b"{\"format\":\"wanderer-transfer\"}".to_vec(),
            vec![0xff],
        ] {
            assert_eq!(decode(&input), Err(DecodeError::InvalidDocument));
        }
    }

    #[test]
    fn duplicate_known_unknown_and_escaped_nested_keys_all_fail() {
        for bad in [
            r#"{"theme":"dark","theme":"light"}"#,
            r#"{"logo":"blue","l\u006fgo":"green"}"#,
            r#"{"unknown":true,"unknown":false}"#,
            r#"{"unknown":[{"inner":{"p":0,"\u0070":1}}]}"#,
        ] {
            assert_eq!(decode(&wire(bad)), Err(DecodeError::InvalidDocument));
        }
        let mixed = plan(
            r#"{"unknown":{"v":[null,true,-2,3,1.5,{"other":"unused"}]},"layout":"joined"}"#,
            &Preferences::default(),
        );
        assert_eq!(mixed.skipped_appearance_fields, 1);
        assert_eq!(mixed.candidate().unwrap().layout, PanelLayout::Joined);
    }

    #[test]
    fn byte_and_nesting_limits_fail_closed() {
        let mut just_enough = wire("{}");
        just_enough.resize(MAX_EXPORT_BYTES, b' ');
        assert!(decode(&just_enough).is_ok());
        just_enough.push(b' ');
        assert_eq!(decode(&just_enough), Err(DecodeError::TooLarge));
        let deep = format!(
            r#"{{"unrecognized":{}0{}}}"#,
            "[".repeat(usize::from(MAX_IGNORED_DEPTH)),
            "]".repeat(usize::from(MAX_IGNORED_DEPTH))
        );
        assert_eq!(decode(&wire(&deep)), Err(DecodeError::InvalidDocument));
    }
}
