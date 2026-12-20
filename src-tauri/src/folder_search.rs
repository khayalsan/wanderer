//! Request/result contract for live search in one local folder tree.
use serde::{Deserialize, Serialize};
use std::{io::{self, Read}, time::Instant};

pub(super) const MAX_HITS: usize = 100;
pub(super) const MAX_VISITED: usize = 50_000;

// Bound actual bytes read and transient allocations. The existing walk
// deadline/result cap still applies; no name search reads a file's contents.
const MAX_CONTENT_FILE: u64 = 1024 * 1024;
const MAX_CONTENT_READ: u64 = 24 * 1024 * 1024;
const READ_CHUNK: usize = 16 * 1024;

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SearchMode {
    #[default]
    Names,
    Contents,
}

impl SearchMode {
    pub(super) fn query(self, query: &str) -> Result<String, String> {
        let text = if self == Self::Names { query.trim() } else { query };
        if !(2..=128).contains(&text.encode_utf16().take(129).count())
            || text.trim().is_empty() || text.chars().any(char::is_control)
        {
            let message = if self == Self::Names { "Enter 2–128 characters from a file or folder name." }
                else { "Enter 2–128 characters of text to find." };
            return Err(message.into());
        }
        Ok(text.to_lowercase())
    }
}

pub(super) fn text_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(), "readme" | "license" | "copying" | "makefile" | "dockerfile"
        | ".editorconfig" | ".gitignore" | ".gitattributes") { return true; }
    lower.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && matches!(ext,
        "txt" | "text" | "md" | "markdown" | "rst" | "log" | "csv" | "tsv"
        | "json" | "jsonl" | "toml" | "ini" | "cfg" | "conf" | "yaml" | "yml"
        | "html" | "htm" | "xml" | "svg" | "css" | "scss" | "sql"
        | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "rs" | "py" | "rb" | "go"
        | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "kt" | "sh" | "ps1"))
}

pub(super) struct ContentBudget { remaining: u64 }

impl Default for ContentBudget {
    fn default() -> Self { Self { remaining: MAX_CONTENT_READ } }
}

impl ContentBudget {
    pub(super) fn can_read(&self, length: u64) -> bool {
        // Allow at most one extra byte to detect a file growing past the
        // checked length; a detected change is not a complete search.
        length <= MAX_CONTENT_FILE && length < self.remaining
    }

    /// Returns Err for anything that could not be searched with confidence.
    /// Only the boolean match leaves this method; bytes are never returned.
    pub(super) fn matches(&mut self, mut file: impl Read, length: u64, term: &str, deadline: Instant) -> Result<bool, ()> {
        if !self.can_read(length) { return Err(()); }
        let mut bytes = Vec::with_capacity(length as usize);
        let mut buffer = [0; READ_CHUNK];
        loop {
            if Instant::now() >= deadline { return Err(()); }
            let limit = (length + 1 - bytes.len() as u64).min(self.remaining).min(READ_CHUNK as u64) as usize;
            if limit == 0 { return Err(()); }
            let count = match file.read(&mut buffer[..limit]) {
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(()),
            };
            if count == 0 { break; }
            self.remaining -= count as u64;
            if bytes.len() as u64 + count as u64 > length { return Err(()); }
            bytes.extend_from_slice(&buffer[..count]);
        }
        if bytes.len() as u64 != length || Instant::now() >= deadline || bytes.contains(&0) { return Err(()); }
        let text = std::str::from_utf8(&bytes).map_err(|_| ())?;
        let matched = text.strip_prefix('\u{feff}').unwrap_or(text).to_lowercase().contains(term);
        if Instant::now() >= deadline { Err(()) } else { Ok(matched) }
    }
}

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

    pub(super) fn validate_mode(&self, mode: SearchMode) -> Result<(), String> {
        if mode == SearchMode::Contents && self.kind == SearchKind::Folders {
            return Err("Contents search only applies to files.".into());
        }
        Ok(())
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
