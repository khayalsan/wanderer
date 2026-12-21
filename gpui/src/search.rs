//! Explicit, bounded names or contents search below one checked local folder.
//!
//! Run this synchronous function on a worker thread. Set `cancelled` when a
//! newer request supersedes it. A cancelled scan returns `incomplete = true`.
pub use crate::folder_search::SearchMode;
use crate::folder_search::{SearchFilterInput, SearchFilters};
use serde::Serialize;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Serialize)]
pub struct SearchHit {
    pub name: String,
    pub path: String,
    pub parent: String,
    pub directory: bool,
}

#[derive(Debug, Serialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub incomplete: bool,
}

/// `filters` uses the 1.5 camelCase fields: `kind`, `extensions` (or
/// `extension`), `modifiedSince`, `minimumBytes`, and `maximumBytes`.
/// Byte bounds are decimal strings and are inclusive. Missing metadata is
/// reported as incomplete by the checked traversal.
pub fn validate_names(query: &str, filters: Option<serde_json::Value>) -> Result<(), String> {
    validate(SearchMode::Names, query, filters)
}

pub fn validate(
    mode: SearchMode,
    query: &str,
    filters: Option<serde_json::Value>,
) -> Result<(), String> {
    parse(mode, query, filters).map(|_| ())
}

fn parse(
    mode: SearchMode,
    query: &str,
    filters: Option<serde_json::Value>,
) -> Result<(String, SearchFilters), String> {
    let term = mode.query(query)?;
    if mode == SearchMode::Names
        && (term.contains('/') || (cfg!(target_os = "windows") && term.contains('\\')))
    {
        return Err("Enter a file or folder name, not a path.".into());
    }
    let filters: Option<SearchFilterInput> = filters
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| "Enter valid search filters.")?;
    let filters = SearchFilters::validate(filters)?;
    filters.validate_mode(mode)?;
    Ok((term, filters))
}

pub fn search_subfolders(
    folder: &str,
    query: &str,
    show_hidden: bool,
    filters: Option<serde_json::Value>,
    cancelled: &AtomicBool,
) -> Result<SearchResult, String> {
    search_with_mode(
        folder,
        SearchMode::Names,
        query,
        show_hidden,
        filters,
        cancelled,
    )
}

pub fn search_with_mode(
    folder: &str,
    mode: SearchMode,
    query: &str,
    show_hidden: bool,
    filters: Option<serde_json::Value>,
    cancelled: &AtomicBool,
) -> Result<SearchResult, String> {
    let (term, filters) = parse(mode, query, filters)?;
    #[cfg(target_os = "linux")]
    let result = match mode {
        SearchMode::Names => {
            crate::search_linux::walk(folder, &term, show_hidden, &filters, cancelled)?
        }
        SearchMode::Contents => {
            let _slot = crate::folder_search_linux::SearchSlot::begin()?;
            crate::folder_search_linux::walk(
                folder,
                &term,
                show_hidden,
                &filters,
                mode,
                Some(cancelled),
            )?
        }
    };
    #[cfg(target_os = "windows")]
    let result = match mode {
        SearchMode::Names => crate::search_windows::search(
            std::path::Path::new(folder),
            &term,
            show_hidden,
            &filters,
            cancelled,
        )?,
        SearchMode::Contents => {
            let _slot = crate::folder_search_windows::SearchSlot::claim()?;
            crate::folder_search_windows::search(
                std::path::Path::new(folder),
                &term,
                show_hidden,
                &filters,
                mode,
                Some(cancelled),
            )?
        }
    };
    Ok(SearchResult {
        incomplete: result.incomplete,
        hits: result
            .hits
            .into_iter()
            .map(|hit| SearchHit {
                name: hit.name,
                path: hit.path,
                parent: hit.parent,
                directory: hit.directory,
            })
            .collect(),
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        fs,
        os::unix::fs::symlink,
        sync::atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn searches_checked_subfolders_with_existing_filters() {
        let tree = tempfile::tempdir().unwrap();
        let folder = tree.path();
        fs::create_dir(folder.join("nested")).unwrap();
        fs::write(folder.join("report.PDF"), b"1234").unwrap();
        fs::write(folder.join("nested/report.pdf"), b"12345").unwrap();
        fs::write(folder.join("nested/report.txt"), b"1234").unwrap();
        fs::write(folder.join(".report.pdf"), b"1234").unwrap();
        symlink("/proc", folder.join("report-link")).unwrap();
        let cancelled = AtomicBool::new(false);
        let result = search_subfolders(folder.to_str().unwrap(), "report", false,
            Some(json!({"kind":"files", "extensions":[".pdf"], "minimumBytes":"4", "maximumBytes":"4", "modifiedSince":0})),
            &cancelled).unwrap();
        assert!(!result.incomplete);
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].name, "report.PDF");
        assert_eq!(result.hits[0].parent, folder.to_str().unwrap());
        let hidden = search_subfolders(
            folder.to_str().unwrap(),
            "report",
            true,
            Some(json!({"extensions":["pdf"], "maximumBytes":"4"})),
            &cancelled,
        )
        .unwrap();
        assert_eq!(hidden.hits.len(), 2);
        assert!(!hidden.hits.iter().any(|hit| hit.name == "report-link"));
    }

    #[test]
    fn contents_match_text_and_filters_without_following_links_or_returning_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("nested")).unwrap();
        let marker = "Synthetic / Résumé";
        fs::write(folder.path().join("nested/runbook.txt"), marker).unwrap();
        fs::write(folder.path().join("nested/similar.txt"), "no hit").unwrap();
        fs::write(folder.path().join(".hidden.txt"), marker).unwrap();
        fs::write(folder.path().join("pretend.pdf"), marker).unwrap();
        fs::write(folder.path().join("bad.txt"), [b'n', 0, b'o']).unwrap();
        fs::write(outside.path().join("outside.txt"), marker).unwrap();
        symlink(outside.path(), folder.path().join("alias")).unwrap();
        let cancel = AtomicBool::new(false);
        let root = folder.path().to_str().unwrap();
        let result = search_with_mode(
            root,
            SearchMode::Contents,
            "synthetic / résumé",
            false,
            Some(json!({"extensions":[".txt"]})),
            &cancel,
        )
        .unwrap();
        assert!(result.incomplete); // The apparent text containing a NUL is not searched.
        assert_eq!(
            result
                .hits
                .iter()
                .map(|h| h.name.as_str())
                .collect::<Vec<_>>(),
            ["runbook.txt"]
        );
        assert!(!serde_json::to_string(&result).unwrap().contains(marker));
        let names = search_subfolders(root, "runbook", false, None, &cancel).unwrap();
        assert_eq!(names.hits.len(), 1);
        assert!(
            search_with_mode(
                root,
                SearchMode::Contents,
                marker,
                false,
                Some(json!({"kind":"folders"})),
                &cancel
            )
            .is_err()
        );
        cancel.store(true, Ordering::Relaxed);
        let canceled =
            search_with_mode(root, SearchMode::Contents, marker, false, None, &cancel).unwrap();
        assert!(canceled.incomplete && canceled.hits.is_empty());
    }

    #[test]
    fn cancellation_reports_incomplete_and_rejects_unchecked_roots() {
        let tree = tempfile::tempdir().unwrap();
        fs::write(tree.path().join("target.txt"), b"data").unwrap();
        let cancelled = AtomicBool::new(true);
        let result = search_subfolders(
            tree.path().to_str().unwrap(),
            "target",
            false,
            None,
            &cancelled,
        )
        .unwrap();
        assert!(result.incomplete);
        assert!(result.hits.is_empty());
        cancelled.store(false, Ordering::Relaxed);
        assert!(search_subfolders("/proc", "target", false, None, &cancelled).is_err());
        assert!(
            search_subfolders(
                tree.path().to_str().unwrap(),
                "../target",
                false,
                None,
                &cancelled
            )
            .is_err()
        );
    }

    #[test]
    fn folder_filter_and_result_cap_keep_partial_results_explicit() {
        let tree = tempfile::tempdir().unwrap();
        fs::create_dir(tree.path().join("target folder")).unwrap();
        fs::write(tree.path().join("target file"), b"x").unwrap();
        let cancelled = AtomicBool::new(false);
        let folders = search_subfolders(
            tree.path().to_str().unwrap(),
            "target",
            false,
            Some(json!({"kind":"folders"})),
            &cancelled,
        )
        .unwrap();
        assert!(!folders.incomplete);
        assert_eq!(folders.hits.len(), 1);
        assert!(folders.hits[0].directory);
        for index in 0..102 {
            fs::write(tree.path().join(format!("match-{index:03}")), b"x").unwrap();
        }
        let capped = search_subfolders(
            tree.path().to_str().unwrap(),
            "match",
            false,
            None,
            &cancelled,
        )
        .unwrap();
        assert_eq!(capped.hits.len(), 100);
        assert!(capped.incomplete);
    }
}
