//! Request/result contract for live search in one local folder tree.
use serde::Serialize;

pub(super) const MAX_HITS: usize = 100;
pub(super) const MAX_VISITED: usize = 50_000;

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
