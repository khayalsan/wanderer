//! Request/result contract for live search in one local folder tree.
use serde::{Deserialize, Serialize};

pub(super) const MAX_HITS: usize = 100;
pub(super) const MAX_VISITED: usize = 50_000;

#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum SearchKind {
    #[default]
    Any,
    Files,
    Folders,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SearchFilterInput {
    kind: Option<SearchKind>,
    extension: Option<String>,
    modified_since: Option<i64>,
    minimum_bytes: Option<String>,
}

pub(super) struct SearchFilters {
    kind: SearchKind,
    extension: Option<String>,
    modified_since: Option<i64>,
    minimum_bytes: Option<u64>,
}

impl SearchFilters {
    pub(super) fn validate(input: Option<SearchFilterInput>) -> Result<Self, String> {
        let input = input.unwrap_or_default();
        let kind = input.kind.unwrap_or_default();
        let extension = input.extension.map(|value| {
            let value = value.trim();
            let value = value.strip_prefix('.').unwrap_or(value);
            if value.is_empty() || value.len() > 32 || !value.bytes().all(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-' | b'+')
            }) {
                return Err("Enter one extension, such as .pdf.");
            }
            Ok(value.to_ascii_lowercase())
        }).transpose()?;
        let minimum_bytes = input.minimum_bytes.map(|value| {
            if value.is_empty() || value.len() > 20 || !value.bytes().all(|ch| ch.is_ascii_digit()) {
                return Err("Enter a valid minimum file size.");
            }
            value.parse::<u64>().map_err(|_| "Enter a valid minimum file size.")
        }).transpose()?;
        if kind == SearchKind::Folders && (extension.is_some() || minimum_bytes.is_some()) {
            return Err("Extension and minimum size apply to files only.".into());
        }
        Ok(Self { kind, extension, modified_since: input.modified_since, minimum_bytes })
    }

    /// Only controls whether to report an entry, never whether to descend.
    pub(super) fn matches_kind(&self, name: &str, directory: bool) -> bool {
        if directory {
            return self.kind != SearchKind::Files && self.extension.is_none() && self.minimum_bytes.is_none();
        }
        self.kind != SearchKind::Folders && self.extension.as_ref().is_none_or(|suffix| {
            name.rsplit_once('.').is_some_and(|(stem, extension)|
                !stem.is_empty() && extension.eq_ignore_ascii_case(suffix))
        })
    }

    pub(super) fn needs_metadata(&self) -> bool {
        self.modified_since.is_some() || self.minimum_bytes.is_some()
    }

    /// Missing required metadata is distinct from a definitive nonmatch.
    pub(super) fn matches_metadata(&self, bytes: Option<u64>, modified: Option<i64>) -> Result<bool, ()> {
        if let Some(minimum) = self.minimum_bytes {
            if bytes.ok_or(())? < minimum { return Ok(false); }
        }
        if let Some(since) = self.modified_since {
            if modified.ok_or(())? < since { return Ok(false); }
        }
        Ok(true)
    }
}

#[derive(Serialize)]
pub(crate) struct SearchHit {
    pub(super) name: String,
    pub(super) path: String,
    pub(super) parent: String,
    pub(super) directory: bool,
}

#[derive(Serialize)]
pub(crate) struct SearchResult {
    pub(super) hits: Vec<SearchHit>,
    pub(super) incomplete: bool,
}
