//! Read the installed plocate index. Never crawl mounted directories or
//! launch a shell, request elevation, or create/refresh an index.
use crate::{editor_save_as::{open_beneath, open_home}, filesystem,
    folder_search::{INDEXED_CANDIDATE_LIMIT, INDEXED_HIT_LIMIT, INDEXED_INSPECTION_LIMIT,
        IndexedSearchResult, SearchFilterInput, SearchFilters}, workspace_paths_linux};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs::File, io::{self, Read}, os::unix::fs::MetadataExt,
    path::{Component, Path}, process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering}, thread, time::{Duration, Instant}};

const MAX_RESPONSE: u64 = 2 * 1024 * 1024;
const UNAVAILABLE: &str = "This search result is no longer available.";
static ACTIVE: AtomicBool = AtomicBool::new(false);

struct SearchSlot;
impl Drop for SearchSlot {
    fn drop(&mut self) { ACTIVE.store(false, Ordering::Release); }
}

fn bounded_reader<R: Read + Send + 'static>(read: R, cap: u64) -> io::Result<thread::JoinHandle<io::Result<Vec<u8>>>> {
    thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        read.take(cap + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

fn indexed_paths(term: &str, cancelled: Option<&AtomicBool>) -> Result<Vec<u8>, String> {
    let program = ["/usr/bin/plocate", "/bin/plocate"].into_iter()
        .find(|path| Path::new(path).is_file()).ok_or("Install plocate and enable its file index to search indexed files.")?;
    // plocate switches to glob matching for '*'. Escape every metacharacter
    // in the user's literal filename fragment before wrapping it for search.
    let mut pattern = String::from("*");
    for character in term.chars() {
        if matches!(character, '*' | '?' | '[' | ']' | '\\') { pattern.push('\\'); }
        pattern.push(character);
    }
    pattern.push('*');
    let limit = (INDEXED_CANDIDATE_LIMIT + 1).to_string();
    let mut child = Command::new(program)
        .args(["--basename", "--ignore-case", "--null", "--literal", "--limit", limit.as_str(), "--"])
        .arg(pattern).current_dir("/")
        .env_remove("LOCATE_PATH").env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD").env_remove("LD_AUDIT")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_| "Could not start plocate.")?;
    let outcome = (|| {
        let stdout = bounded_reader(child.stdout.take().ok_or("Could not read the file index.")?, MAX_RESPONSE)
            .map_err(|_| "Could not read the file index.")?;
        let stderr = bounded_reader(child.stderr.take().ok_or("Could not read the file index.")?, 4096)
            .map_err(|_| "Could not read the file index.")?;
        let deadline = Instant::now() + Duration::from_secs(8);
        let status = loop {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) { return Err("Indexed search was cancelled."); }
            if let Some(status) = child.try_wait().map_err(|_| "Indexed search was interrupted.")? { break status; }
            if Instant::now() >= deadline { return Err("Indexed search timed out. Try a longer file name."); }
            thread::sleep(Duration::from_millis(20));
        };
        let bytes = stdout.join().map_err(|_| "Could not read the file index.")?
            .map_err(|_| "Could not read the file index.")?;
        let error = stderr.join().map_err(|_| "Could not read the file index.")?
            .map_err(|_| "Could not read the file index.")?;
        if bytes.len() as u64 > MAX_RESPONSE { return Err("The file index returned too much data."); }
        if status.success() || status.code() == Some(1) && bytes.is_empty() && error.is_empty() {
            return Ok(bytes);
        }
        Err("The plocate index is unavailable. Check that it has been initialized.")
    })();
    if outcome.is_err() { let _ = child.kill(); let _ = child.wait(); }
    outcome.map_err(str::to_owned)
}

/// This is a short-lived read receipt, not a stable tag or permission grant.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Identity { path: String, revision: String, is_directory: bool }

#[derive(Serialize)]
pub(crate) struct Hit {
    pub path: String,
    pub parent: String,
    pub name: String,
    pub kind: &'static str,
    pub identity: Identity,
}

fn searchable_path(path: &str) -> Result<(&Path, &Path), String> {
    let target = Path::new(path);
    let relative = target.strip_prefix("/").map_err(|_| UNAVAILABLE)?;
    if path.len() > 4096 || path.chars().any(char::is_control) ||
        relative.as_os_str().is_empty() || relative.components().any(|part| !matches!(part, Component::Normal(_))) ||
        ["/proc", "/dev", "/sys"].iter().any(|base| target.starts_with(*base)) {
        return Err(UNAVAILABLE.into());
    }
    Ok((target, relative))
}

fn checked_identity(file: &File, target: &Path, path: &str) -> Result<Identity, String> {
    let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
    if (!meta.is_file() && !meta.is_dir()) || workspace_paths_linux::checked_path(file, target)? != target {
        return Err(UNAVAILABLE.into());
    }
    let revision = format!("{}:{}:{}:{}", meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec());
    Ok(Identity { path: path.to_owned(), revision, is_directory: meta.is_dir() })
}

fn check_path(root: &File, path: &str) -> Result<(File, Identity), String> {
    let (target, relative) = searchable_path(path)?;
    let file = open_beneath(root, relative, libc::O_PATH, 0)?;
    let identity = checked_identity(&file, target, path)?;
    Ok((file, identity))
}

pub(crate) fn check_thumbnail_handle(file: &File, path: &Path, identity: &Identity) -> Result<(), String> {
    let (target, _) = searchable_path(&identity.path)?;
    if identity.is_directory || path != target || checked_identity(file, target, &identity.path)? != *identity {
        return Err(UNAVAILABLE.into());
    }
    Ok(())
}

pub(crate) fn search(query: &str, input: Option<SearchFilterInput>) -> Result<IndexedSearchResult<Hit>, String> {
    search_cancellable(query, input, None)
}

pub(super) fn search_cancellable(query: &str, input: Option<SearchFilterInput>, cancelled: Option<&AtomicBool>) -> Result<IndexedSearchResult<Hit>, String> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err("Indexed search was cancelled.".into());
    }

    let term = query.trim();
    if !(2..=128).contains(&term.encode_utf16().count()) || term.chars().any(char::is_control) || term.contains('/') {
        return Err("Enter 2–128 characters from a file or folder name.".into());
    }
    let filters = SearchFilters::validate(input)?;
    ACTIVE.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map_err(|_| "An indexed search is still running.")?;
    let _slot = SearchSlot;
    let bytes = indexed_paths(term, cancelled)?;
    collect_hits(&bytes, &term.to_lowercase(), &filters, cancelled)
}

fn collect_hits(bytes: &[u8], term: &str, filters: &SearchFilters, cancelled: Option<&AtomicBool>) -> Result<IndexedSearchResult<Hit>, String> {
    if !bytes.is_empty() && !bytes.ends_with(&[0]) { return Err("The file index returned unreadable results.".into()); }
    let root = open_home(Path::new("/"))?;
    let mut seen = HashSet::new();
    let mut incomplete = false;
    let candidates_truncated = bytes.iter().filter(|&&byte| byte == 0).count() > INDEXED_CANDIDATE_LIMIT;
    let start = Instant::now();
    let mut hits = Vec::new();
    for entry in bytes.split(|&byte| byte == 0).filter(|entry| !entry.is_empty()).take(INDEXED_CANDIDATE_LIMIT) {
        if start.elapsed() >= INDEXED_INSPECTION_LIMIT || cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) { incomplete = true; break; }
        let Ok(path) = std::str::from_utf8(entry) else { continue; };
        let Ok((file, identity)) = check_path(&root, path) else { continue; };
        let os_path = Path::new(path);
        let (Some(parent), Some(name)) = (os_path.parent().and_then(Path::to_str), os_path.file_name().and_then(|part| part.to_str())) else { continue; };
        if !name.to_lowercase().contains(term) || !filters.matches_kind(name, identity.is_directory) { continue; }
        if filters.needs_metadata() {
            let Ok(metadata) = file.metadata() else { incomplete = true; continue; };
            match filters.matches_metadata((!identity.is_directory).then_some(metadata.len()), Some(metadata.mtime())) {
                Ok(true) => {},
                Ok(false) => continue,
                Err(()) => { incomplete = true; continue; },
            }
        }
        if !seen.insert(path) { continue; }
        hits.push(Hit { path: path.to_owned(), parent: parent.to_owned(), name: name.to_owned(),
            kind: if identity.is_directory { "folder" } else { "file" }, identity });
        if hits.len() == INDEXED_HIT_LIMIT { break; }
    }
    incomplete |= candidates_truncated && hits.len() < INDEXED_HIT_LIMIT;
    Ok(IndexedSearchResult { hits, incomplete })
}

pub(crate) fn reveal(identity: &Identity) -> Result<(filesystem::Folder, Option<String>), String> {
    let root = open_home(Path::new("/"))?;
    let (_held, actual) = check_path(&root, &identity.path)?;
    if actual != *identity { return Err(UNAVAILABLE.into()); }
    let parent = Path::new(&identity.path).parent().ok_or(UNAVAILABLE)?;
    let folder = workspace_paths_linux::list_folder(&filesystem::home()?, parent)?;
    let (_, actual) = check_path(&root, &identity.path)?;
    if actual != *identity || !folder.entries.iter().any(|entry| entry.path == identity.path &&
        entry.kind == if identity.is_directory { "folder" } else { "file" }) {
        return Err(UNAVAILABLE.into());
    }
    Ok((folder, Some(identity.path.clone())))
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn bounded_index_candidates_reject_links_and_recheck_reveal_identity() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let record = root.join("notes.txt");
        let excluded = root.join("notes-image.png");
        let alias = root.join("notes-alias.txt");
        let never_indexed = root.join("notes-never-indexed.txt");
        fs::write(&record, b"index fixture").unwrap();
        fs::write(&excluded, b"other format").unwrap();
        fs::write(&never_indexed, b"never a provider candidate").unwrap();
        symlink(&record, &alias).unwrap();
        let bytes = [&record, &excluded, &alias].iter().fold(Vec::new(), |mut bytes, p| {
            bytes.extend_from_slice(p.to_str().unwrap().as_bytes());
            bytes.push(0);
            bytes
        });
        let filters = SearchFilters::validate(Some(serde_json::from_value(
            serde_json::json!({"extensions":["txt"],"maximumBytes":"32"})
        ).unwrap())).unwrap();
        let result = collect_hits(&bytes, "notes", &filters, None).unwrap();
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].name, "notes.txt");
        let hit = &result.hits[0];
        let (_, revealed) = reveal(&hit.identity).unwrap();
        assert_eq!(revealed.as_deref(), record.to_str());
        fs::rename(&record, root.join("old.txt")).unwrap();
        fs::write(&record, b"index fixture").unwrap();
        assert!(reveal(&hit.identity).is_err());
        assert!(collect_hits(&bytes[..bytes.len()-1], "notes", &filters, None).is_err());
    }
}
