//! The checked file pane's optional, presentation-only Types filter.
//!
//! This mirrors 1.5's explicit OR set: Folders and one or more exact
//! last-suffix categories. It is independent of the existing coarse
//! All/Files/Folders view. Apply it to a pane's existing Find projection;
//! never use a match as a filesystem identity, selection, or action receipt.
//! If a caller shows checked display-only rows, a type match does not
//! promote any of them to the pane's public selection projection.

use crate::navigation::Kind;
use std::{borrow::Cow, collections::BTreeSet};

/// The Folders choice counts toward the same bound as suffix choices.
/// Bounded input work includes duplicate submitted choices.
pub const MAX_CHOICES: usize = 64;

/// Covers native file-name components, including UTF-8 case expansion.
/// A token is an inert suffix (not a path or glob).
pub const MAX_EXTENSION_BYTES: usize = 4_096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InvalidTypes {
    TooManyChoices,
    InvalidExtension,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeChoices {
    /// Sorted, canonical labels from the supplied complete public listing,
    /// plus retained choices that no longer occur in that listing.
    pub extensions: Vec<Box<str>>,
    /// If the complete list would overflow, only retained choices are shown.
    pub limited: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FolderTypes {
    folders: bool,
    extensions: BTreeSet<Box<str>>,
}

impl FolderTypes {
    /// Take the canonical lowercase labels produced by `file_extension`.
    /// Invalid, noncanonical or over-budget inputs reject the whole set.
    pub fn checked<'a>(
        folders: bool,
        extensions: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, InvalidTypes> {
        let mut result = Self {
            folders,
            ..Self::default()
        };
        for (index, ext) in extensions.into_iter().enumerate() {
            if index >= MAX_CHOICES - usize::from(folders) {
                return Err(InvalidTypes::TooManyChoices);
            }
            let Some(suffix) = ext.strip_prefix('.') else {
                return Err(InvalidTypes::InvalidExtension);
            };
            if !valid_suffix(suffix) || lowercase(ext) != ext {
                return Err(InvalidTypes::InvalidExtension);
            }
            result.extensions.insert(ext.into());
        }
        Ok(result)
    }

    pub fn is_active(&self) -> bool {
        self.folders || !self.extensions.is_empty()
    }

    pub fn folders(&self) -> bool {
        self.folders
    }

    pub fn extensions(&self) -> impl ExactSizeIterator<Item = &str> {
        self.extensions.iter().map(|ext| ext.as_ref())
    }

    /// Derive options from caller-supplied checked public names, before
    /// Find or any other view filter. Never expose a partial discovery.
    pub fn choices<'a>(
        &self,
        public_rows: impl IntoIterator<Item = (Kind, &'a str)>,
    ) -> TypeChoices {
        let mut extensions = self.extensions.clone();
        for (kind, name) in public_rows {
            if let Some(ext) = file_extension(kind, name)
                && !extensions.contains(ext.as_ref())
            {
                if extensions.len() == MAX_CHOICES {
                    return TypeChoices {
                        extensions: self.extensions.iter().cloned().collect(),
                        limited: true,
                    };
                }
                extensions.insert(ext.into_owned().into_boxed_str());
            }
        }
        TypeChoices {
            extensions: extensions.into_iter().collect(),
            limited: false,
        }
    }

    /// Disabled Types passes all kinds. Otherwise Folders/suffixes are ORed,
    /// and links and files without an exact selected suffix cannot match.
    pub fn matches(&self, kind: Kind, name: &str) -> bool {
        if !self.is_active() {
            return true;
        }
        match kind {
            Kind::Folder => self.folders,
            Kind::File => {
                file_extension(kind, name).is_some_and(|ext| self.extensions.contains(ext.as_ref()))
            }
            Kind::Link => false,
        }
    }
}

/// Same category as 1.5 for a native name: lowercase Unicode of the last
/// dot plus its nonempty suffix, except a leading dot alone isn't one.
/// Only regular-file rows contribute choices. No trimming, wildcard or
/// compound-suffix inference. A backslash can be literal in a POSIX name.
pub fn file_extension(kind: Kind, name: &str) -> Option<Cow<'_, str>> {
    if kind != Kind::File || name.contains(['/', '\0']) {
        return None;
    }
    let (base, suffix) = name.rsplit_once('.')?;
    if base.is_empty() || !valid_suffix(suffix) {
        return None;
    }
    let ext = lowercase(&name[base.len()..]);
    (ext.len() <= MAX_EXTENSION_BYTES).then_some(ext)
}

fn valid_suffix(suffix: &str) -> bool {
    !suffix.is_empty()
        && suffix.len() < MAX_EXTENSION_BYTES // leading dot also uses one byte
        && !suffix.contains(['.', '/', '\0'])
}

fn lowercase(text: &str) -> Cow<'_, str> {
    if text.is_ascii() && !text.bytes().any(|c| c.is_ascii_uppercase()) {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{folder_view::FolderView, navigation::Row};

    #[test]
    fn only_regular_files_supply_final_nonleading_nontrailing_suffixes() {
        for (name, want) in [
            ("plain", None),
            (".profile", None),
            (".", None),
            ("a.", None),
            ("..", None),
            ("x..TXT", Some(".txt")),
            (".cover.PNG", Some(".png")),
            ("archive.Tar.Gz", Some(".gz")),
            ("my.file.TXT ", Some(".txt ")),
            ("file.İΣ", Some(".i\u{307}ς")),
            ("file.Σ", Some(".σ")),
            ("file.ΔΟΚ", Some(".δοκ")),
            (r"file.A\B", Some(r".a\b")),
            ("folder/sub.txt", None),
            ("x.bad\0suffix", None),
        ] {
            assert_eq!(
                file_extension(Kind::File, name).as_deref(),
                want,
                "{name:?}"
            );
        }
        assert!(file_extension(Kind::Link, "alias.txt").is_none());
        assert!(file_extension(Kind::Folder, "album.png").is_none());
    }

    #[test]
    fn folders_and_exact_extensions_are_or_categories_without_kind_inference() {
        let inactive = FolderTypes::default();
        assert!(!inactive.is_active());
        assert!(inactive.matches(Kind::Link, "alias.txt"));
        assert!(inactive.matches(Kind::File, ".txt"));
        assert!(inactive.matches(Kind::Folder, "album.png"));

        let filter = FolderTypes::checked(true, [".txt", ".png", ".txt"]).unwrap();
        assert!(filter.is_active() && filter.folders());
        assert_eq!(filter.extensions().collect::<Vec<_>>(), [".png", ".txt"]);
        for (kind, name, expected) in [
            (Kind::Folder, "folder", true),
            (Kind::File, "readme.TXT", true),
            (Kind::File, ".cover.png", true),
            (Kind::File, "report.txt.png", true),
            (Kind::File, "report.png.bak", false),
            (Kind::File, "report.txt ", false),
            (Kind::File, ".txt", false),
            (Kind::File, "report.png.", false),
            (Kind::Link, "app.png", false),
        ] {
            assert_eq!(filter.matches(kind, name), expected, "{name}");
        }

        let folders = FolderTypes::checked(true, []).unwrap();
        assert!(folders.matches(Kind::Folder, "album.png"));
        assert!(!folders.matches(Kind::File, "album.png"));
        let extensions = FolderTypes::checked(false, [".folders"]).unwrap();
        assert!(extensions.matches(Kind::File, "custom.FOLDERS"));
        assert!(!extensions.matches(Kind::Folder, "custom.folders"));
    }

    #[test]
    fn malformed_noncanonical_and_over_budget_sets_reject_without_a_partial_matcher() {
        for ext in ["", ".", "txt", ".TXT", ".tar.gz", "../png", ".x/y", ".x\0y"] {
            assert_eq!(
                FolderTypes::checked(true, [".png", ext]),
                Err(InvalidTypes::InvalidExtension),
                "{ext:?}"
            );
        }
        let max = format!(".{}", "x".repeat(MAX_EXTENSION_BYTES - 1));
        let excessive = format!("{max}x");
        assert!(FolderTypes::checked(false, [max.as_str()]).is_ok());
        assert_eq!(
            FolderTypes::checked(false, [excessive.as_str()]),
            Err(InvalidTypes::InvalidExtension)
        );
        assert!(file_extension(Kind::File, &format!("file{excessive}")).is_none());

        assert!(FolderTypes::checked(false, std::iter::repeat_n(".txt", MAX_CHOICES)).is_ok());
        assert!(FolderTypes::checked(true, std::iter::repeat_n(".txt", MAX_CHOICES - 1)).is_ok());
        assert_eq!(
            FolderTypes::checked(true, std::iter::repeat_n(".txt", MAX_CHOICES)),
            Err(InvalidTypes::TooManyChoices)
        );
        assert_eq!(
            FolderTypes::checked(false, std::iter::repeat(".txt")),
            Err(InvalidTypes::TooManyChoices)
        );
    }

    #[test]
    fn discovery_uses_public_categories_and_retains_previous_choices_on_overflow() {
        let filter = FolderTypes::checked(false, [".gone"]).unwrap();
        let normal = filter.choices([
            (Kind::File, "readme.TXT"),
            (Kind::File, "second.txt"),
            (Kind::Link, "alias.png"),
            (Kind::Folder, "album.JPG"),
        ]);
        assert!(!normal.limited);
        assert_eq!(
            normal
                .extensions
                .iter()
                .map(Box::as_ref)
                .collect::<Vec<_>>(),
            [".gone", ".txt"]
        );
        let names = (0..=MAX_CHOICES)
            .map(|i| format!("item.ext{i}"))
            .collect::<Vec<_>>();
        let overflow = filter.choices(names.iter().map(|name| (Kind::File, name.as_str())));
        assert!(overflow.limited);
        assert_eq!(
            overflow
                .extensions
                .iter()
                .map(Box::as_ref)
                .collect::<Vec<_>>(),
            [".gone"]
        );
    }

    #[test]
    fn composes_with_checked_find_and_sort_without_promoting_display_only_rows() {
        let fixture = |kind, name: &str| Row {
            name: name.into(),
            path: name.into(),
            kind,
            size: None,
            modified: None,
        };
        let public = [
            fixture(Kind::File, "Alpha.TXT"),
            fixture(Kind::Link, "alpha-alias.txt"),
            fixture(Kind::File, "ALPHA.PNG"),
            fixture(Kind::File, "Bravo.txt"),
            fixture(Kind::File, "Alpha.pdf"),
            fixture(Kind::Folder, "Alpha collection.JPG"),
        ];
        let hidden = [fixture(Kind::File, ".Alpha-hidden.png")];
        let filter = FolderTypes::checked(true, [".txt", ".png"]).unwrap();
        let view = FolderView::default();
        let raw = view.project_with_display_only(&public, &hidden, "  aLpHa  ");
        let matching = raw
            .into_iter()
            .filter(|&slot| {
                let row = if slot < public.len() {
                    &public[slot]
                } else {
                    &hidden[slot - public.len()]
                };
                filter.matches(row.kind, &row.name)
            })
            .collect::<Vec<_>>();
        // The pre-existing name order, including folders first, is preserved.
        assert_eq!(matching, [5, 6, 2, 0]);
        let selectable = matching
            .into_iter()
            .filter(|&slot| slot < public.len())
            .collect::<Vec<_>>();
        assert_eq!(selectable, [5, 2, 0]);
    }
}
