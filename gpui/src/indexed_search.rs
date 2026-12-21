//! Explicit filename search over the platform's existing index.
//! Native receipts stay in Rust and cannot authorize any write.
use crate::{
    folder_search::SearchFilterInput,
    navigation::{self, Kind, Location},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[cfg(target_os = "linux")]
type Receipt = crate::system_search_linux::Identity;
#[cfg(target_os = "windows")]
type Receipt = crate::tag_identity_windows::TagIdentity;

#[derive(Clone, Debug)]
pub struct Hit {
    pub name: String,
    path: PathBuf,
    parent: PathBuf,
    kind: Kind,
    receipt: Receipt,
}

pub struct Results {
    pub hits: Vec<Hit>,
    pub incomplete: bool,
}

impl Hit {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn parent(&self) -> &Path {
        &self.parent
    }
    pub fn is_directory(&self) -> bool {
        self.kind == Kind::Folder
    }
}

pub fn search(
    query: &str,
    filters: Option<serde_json::Value>,
    cancelled: &AtomicBool,
) -> Result<Results, String> {
    crate::folder_search::SearchMode::Names.query(query)?;
    if query.contains('/') || (cfg!(target_os = "windows") && query.contains('\\')) {
        return Err("Enter a file or folder name, not a path.".into());
    }
    let input: Option<SearchFilterInput> = filters
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| "Enter valid search filters.")?;
    #[cfg(target_os = "linux")]
    let results = crate::system_search_linux::search_cancellable(query, input, Some(cancelled))?;
    #[cfg(target_os = "windows")]
    let results = crate::system_search_windows::search_cancellable(query, input, Some(cancelled))?;
    Ok(Results {
        incomplete: results.incomplete
            || results.hits.len() >= crate::folder_search::INDEXED_HIT_LIMIT,
        hits: results
            .hits
            .into_iter()
            .map(|hit| Hit {
                name: hit.name,
                path: hit.path.into(),
                parent: hit.parent.into(),
                kind: if hit.kind == "folder" {
                    Kind::Folder
                } else {
                    Kind::File
                },
                receipt: hit.identity,
            })
            .collect(),
    })
}

pub fn reveal(home: &Path, hit: &Hit) -> Result<Location, String> {
    let unavailable = || "This indexed result changed or is hidden in its folder.".to_owned();
    if hit.path.parent() != Some(hit.parent.as_path()) {
        return Err(unavailable());
    }
    let location = navigation::read_location_with(home, hit.parent(), |checked_parent| {
        if checked_parent != hit.parent() {
            return Err(unavailable());
        }
        #[cfg(target_os = "linux")]
        let (listing, selected) = crate::system_search_linux::reveal(&hit.receipt)?;
        #[cfg(target_os = "windows")]
        let (listing, selected) = crate::tag_identity_windows::reveal(&hit.receipt)?;
        if selected.as_deref().map(Path::new) != Some(hit.path()) {
            return Err(unavailable());
        }
        Ok(listing)
    })?;
    if !location
        .rows
        .iter()
        .any(|row| row.path == hit.path && row.kind == hit.kind)
    {
        return Err(unavailable());
    }
    Ok(location)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cancelled_index_search_never_starts_a_provider() {
        let error = search("synthetic", None, &AtomicBool::new(true)).err();
        assert_eq!(error.as_deref(), Some("Indexed search was cancelled."));
    }
}
