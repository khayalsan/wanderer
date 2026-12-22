//! Reviewed Organize, Merge, Move and Rename. The renderer proposes moves; a bounded,
//! one-use native plan captures and rechecks the exact source and parents.
#[cfg(target_os = "windows")]
use crate::{
    external_drop_windows::{check_default_stream, checked_children, create_batch_child},
    operation_windows_io::{checked_name, file_name, folder_id, inspect, inspect_item, open_directory_slot, open_item, remove_empty_directory, rename, requires_vacant, MAX_SUBTREE_ENTRIES},
    workspace_paths_windows::{LocalFolder, local_scope, local_scope_for_publication},
};
#[cfg(target_os = "linux")]
use crate::operation_linux_io::{checked_children, checked_name, create_batch_child, file_name,
    folder_id, inspect, inspect_item, local_scope, local_scope_for_publication, open_directory_slot,
    open_item, requires_vacant, LocalFolder, MAX_SUBTREE_ENTRIES};
use crate::operation_journal::{Event, Identity, Journal, MoveIntent, Revision};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Mutex, atomic::{AtomicU64, Ordering}},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, State, Window};

fn name_key(path: &Path) -> String { path.to_string_lossy().to_lowercase() }

const MAX_MOVES: usize = 256;
const MAX_DESTINATIONS: usize = 32;
const MAX_PATH_BYTES: usize = 2048;
const MAX_REVIEWED_DESCENDANTS: usize = 4096;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
const REVIEW_TTL: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode { Organize, Merge, Move, Rename }

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
enum Output {
    Existing { id: String, path: String },
    New { id: String, parent_path: String, name: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MoveRequest {
    source_path: String,
    destination_id: String,
    #[serde(default)]
    directory: bool,
    destination_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BatchRequest {
    mode: Mode,
    scope_path: String,
    selected_paths: Vec<String>,
    destinations: Vec<Output>,
    moves: Vec<MoveRequest>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Prepared { plan_id: String, cleanup_paths: Vec<String> }

struct Destination {
    path: PathBuf,
    anchor: PathBuf,
    anchor_id: Identity,
    new_name: Option<String>,
}

#[derive(Clone)]
struct Item {
    source: PathBuf,
    source_parent: Identity,
    revision: Revision,
    destination_id: String,
    destination_name: String,
    rename_in_place: bool,
}

struct MergeSource {
    path: PathBuf,
    parent: Identity,
    original: Identity,
    members: Vec<usize>,
}
#[cfg(target_os = "windows")]
type CleanupInfo = ();
#[cfg(target_os = "linux")]
type CleanupInfo = crate::operation_linux_io::FolderPermissions;

struct RemovedSource {
    parent: Identity,
    original: Identity,
    recreated: Option<Identity>,
    #[cfg(target_os = "linux")]
    permissions: CleanupInfo,
}

struct Plan {
    id: String,
    issued: Instant,
    outputs: HashMap<String, Destination>,
    items: Vec<Item>,
    merge_sources: Vec<MergeSource>,
    ordinary_move: bool,
    rename_scope: Option<RenameScope>,
}

#[derive(Clone)]
struct RenameScope {
    path: PathBuf,
    identity: Identity,
}

struct RenameRetry {
    id: String,
    issued: Instant,
    scope: RenameScope,
    items: Vec<Item>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenameRetryOffer {
    id: String,
    count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenameRetryRow {
    source_path: String,
    destination_path: String,
    issue: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RenameRetryReview {
    plan_id: Option<String>,
    rows: Vec<RenameRetryRow>,
}

struct Undo {
    id: String,
    log: Journal,
    removed_sources: HashMap<PathBuf, RemovedSource>,
}

#[derive(Default)]
struct Batches {
    pending: Option<Plan>,
    last: Option<Undo>,
    rename_retry: Option<RenameRetry>,
}

#[derive(Default)]
pub(crate) struct BatchState(Mutex<Batches>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemResult {
    source_path: String,
    destination_path: Option<String>,
    folder: bool,
    status: &'static str,
    message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderCleanup {
    path: String,
    removed: bool,
    message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BatchResult {
    items: Vec<ItemResult>,
    folder_cleanup: Vec<FolderCleanup>,
    undo_id: Option<String>,
    rename_retry: Option<RenameRetryOffer>,
    warning: Option<String>,
    move_not_started: bool,
}
impl BatchResult {
    fn new() -> Self { Self { items: Vec::new(), folder_cleanup: Vec::new(), undo_id: None, rename_retry: None, warning: None, move_not_started: false } }
    fn add(&mut self, path: &Path, destination: Option<PathBuf>, folder: bool, disposition: Result<(), String>) {
        let (status, message) = match disposition {
            Ok(()) => ("moved", None),
            Err(message) => ("failed", Some(message)),
        };
        self.record(path, if status == "moved" { destination } else { None }, folder, status, message);
    }
    fn record(&mut self, path: &Path, destination: Option<PathBuf>, folder: bool, status: &'static str, message: Option<String>) {
        self.items.push(ItemResult {
            source_path: path.to_string_lossy().into_owned(),
            destination_path: destination.map(|path| path.to_string_lossy().into_owned()),
            folder, status, message,
        });
    }
}

fn supported(window: &Window) -> Result<(), String> {
    if window.label() != "main" { return Err("Use the main window for file batches".into()); }
    Ok(())
}

fn id() -> Result<String, String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Clock is unavailable")?.as_nanos();
    Ok(format!("{now:x}-{:x}-{:x}", std::process::id(), NEXT_ID.fetch_add(1, Ordering::Relaxed)))
}

fn checked_path(path: &str) -> Result<&Path, String> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES { return Err("A file batch path is too long".into()); }
    let path = Path::new(path);
    if !path.is_absolute() { return Err("Choose an absolute local drive path".into()); }
    Ok(path)
}

fn in_same_volume(first: &LocalFolder, second: &LocalFolder) -> Result<(), String> {
    if first.drive_root() != second.drive_root() || !first.same_volume(second) {
        return Err("Choose folders on the same local drive".into());
    }
    Ok(())
}

fn prepare(request: BatchRequest) -> Result<Plan, String> {
    if !(1..=MAX_MOVES).contains(&request.moves.len()) || request.selected_paths.len() > MAX_MOVES
        || !(1..=MAX_DESTINATIONS).contains(&request.destinations.len()) {
        return Err("Review up to 256 items and 32 destinations at a time".into());
    }
    let ordinary_move = matches!(request.mode, Mode::Move);
    let rename_in_place = matches!(request.mode, Mode::Rename);
    if ordinary_move && (request.moves.len() != 1 || request.moves[0].directory
        || !request.selected_paths.is_empty() || request.destinations.len() != 1
        || !matches!(&request.destinations[0], Output::Existing { .. })) {
        return Err("Choose one file and an existing destination folder".into());
    }
    if rename_in_place && (request.selected_paths.len() < 2 || request.destinations.len() != 1
        || !matches!(&request.destinations[0], Output::Existing { .. })) {
        return Err("Select at least two files in the current folder.".into());
    }
    let scope = local_scope(checked_path(&request.scope_path)?)?;
    let scope_path = scope.identity();
    let rename_scope = if rename_in_place {
        Some(RenameScope { path: scope_path.to_owned(), identity: folder_id(&scope)? })
    } else { None };
    let mut selected = HashSet::new();
    if rename_in_place || matches!(request.mode, Mode::Merge) {
        for path in &request.selected_paths {
            let path = checked_path(path)?;
            file_name(path)?;
            if path.parent() != Some(scope_path) { return Err("Select items in the current folder".into()); }
            if !selected.insert(path) && rename_in_place { return Err("Select each source file only once.".into()); }
        }
        if selected.len() < 2 {
            return Err(if rename_in_place { "Select at least two files to rename." } else { "Select at least two items to merge" }.into());
        }
    }

    let mut outputs = HashMap::new();
    let mut new_output_paths = HashSet::new();
    for output in request.destinations {
        let (id, anchor, new_name) = match output {
            Output::Existing { id, path } => (id, local_scope(checked_path(&path)?)?, None),
            Output::New { id, parent_path, name } => {
                checked_name(&name)?;
                let anchor = local_scope(checked_path(&parent_path)?)?;
                if anchor.identity() != scope_path { return Err("Create output folders in the current folder".into()); }
                requires_vacant(&anchor.io_path(), &name)?;
                (id, anchor, Some(name))
            }
        };
        in_same_volume(&scope, &anchor)?;
        let path = new_name.as_ref().map_or_else(|| anchor.identity().to_owned(), |name| anchor.identity().join(name));
        if path.as_os_str().len() > MAX_PATH_BYTES || id.is_empty() || id.len() > 64
            || outputs.contains_key(&id)
            || (new_name.is_some() && !new_output_paths.insert(name_key(&path))) {
            return Err("Choose distinct, valid output folders".into());
        }
        outputs.insert(id, Destination {
            path, anchor: anchor.identity().to_owned(), anchor_id: folder_id(&anchor)?, new_name,
        });
    }

    let mut sources = HashSet::new();
    let mut targets = HashSet::new();
    let mut items = Vec::with_capacity(request.moves.len());
    let mut descendants = MAX_REVIEWED_DESCENDANTS;
    for movement in request.moves {
        let source = checked_path(&movement.source_path)?;
        let parent_path = source.parent().ok_or("Source folder is unavailable")?;
        let source_in_scope = match request.mode {
            Mode::Organize | Mode::Move => parent_path == scope_path,
            Mode::Rename => parent_path == scope_path && selected.contains(source),
            Mode::Merge => (parent_path == scope_path && selected.contains(source))
                || (parent_path.parent() == Some(scope_path) && selected.contains(parent_path)),
        };
        let may_move_directory = match request.mode {
            Mode::Organize => movement.destination_id == "others",
            Mode::Merge => parent_path != scope_path,
            Mode::Move | Mode::Rename => false,
        };
        if !source_in_scope || !sources.insert(source.to_owned()) || movement.directory && !may_move_directory {
            return Err("A source is outside the reviewed selection or appears twice".into());
        }
        let parent = local_scope(parent_path)?;
        if parent.identity() != parent_path { return Err("A source folder changed. Review again.".into()); }
        in_same_volume(&scope, &parent)?;
        let output = outputs.get(&movement.destination_id).ok_or("A move has no reviewed destination")?;
        if rename_in_place {
            if output.path != parent_path || output.new_name.is_some() {
                return Err("Batch rename keeps files in their current folder.".into());
            }
        } else if output.path == parent_path || movement.destination_name.is_some() {
            return Err("Choose a destination different from the source folder".into());
        }
        if movement.directory && outputs.values().any(|destination| destination.path.starts_with(source)) {
            return Err("A folder containing a reviewed destination must stay in place".into());
        }
        let name = file_name(source)?;
        let destination_name = if rename_in_place {
            let next = movement.destination_name.ok_or("A rename has no reviewed destination name")?;
            checked_name(&next)?;
            if name.to_lowercase() == next.to_lowercase() {
                return Err("Unchanged and case-only names cannot be submitted for batch rename.".into());
            }
            next
        } else { name.to_owned() };
        let target_path = output.path.join(&destination_name);
        if rename_in_place && target_path.as_os_str().len() > MAX_PATH_BYTES {
            return Err("A destination path is too long.".into());
        }
        if !targets.insert(name_key(&target_path)) {
            return Err("Two items would have the same destination name".into());
        }
        if output.new_name.is_none() {
            let destination = local_scope(&output.path)?;
            if !folder_id(&destination)?.same_object(&output.anchor_id) {
                return Err("A destination changed. Review again.".into());
            }
            requires_vacant(&destination.io_path(), &destination_name)?;
        }
        let (_, _, revision) = open_item(&parent, name, false, movement.directory, &mut descendants)?;
        items.push(Item {
            source: source.to_owned(), source_parent: folder_id(&parent)?, revision,
            destination_id: movement.destination_id, destination_name, rename_in_place,
        });
    }
    let merge_sources = if matches!(request.mode, Mode::Merge) {
        review_merge_sources(&scope, &items, &outputs)?
    } else { Vec::new() };
    scope.verify_drive_mapping()?;
    Ok(Plan { id: id()?, issued: Instant::now(), outputs, items, merge_sources, ordinary_move, rename_scope })
}

fn review_merge_sources(
    scope: &LocalFolder, items: &[Item], outputs: &HashMap<String, Destination>,
) -> Result<Vec<MergeSource>, String> {
    let mut grouped = HashMap::<&Path, Vec<usize>>::new();
    for (index, item) in items.iter().enumerate() {
        if let Some(parent) = item.source.parent().filter(|parent| parent.parent() == Some(scope.identity())) {
            grouped.entry(parent).or_default().push(index);
        }
    }
    let scope_id = folder_id(scope)?;
    let mut candidates = Vec::new();
    for (path, members) in grouped {
        // Do not remove a destination or a folder containing one.
        if outputs.values().any(|output| output.path.starts_with(path)) { continue; }
        let Ok((folder, original)) = open_directory_slot(scope, file_name(path)?, false) else { continue };
        if members.iter().any(|&i| !items[i].source_parent.same_object(&original)) { continue; }
        let Ok(children) = checked_children(&folder, members.len(), true) else { continue };
        if children.len() != members.len() || children.iter().any(|(name, directory)| {
            !members.iter().any(|&i| items[i].source.file_name() == Some(std::ffi::OsStr::new(name))
                && items[i].revision.fingerprint.is_some() == *directory)
        }) { continue; }
        candidates.push(MergeSource { path: path.to_owned(), parent: scope_id.clone(), original, members });
    }
    candidates.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(candidates)
}

fn clean_merge_source(source: &MergeSource) -> Result<CleanupInfo, String> {
    let name = file_name(&source.path)?;
    let parent = local_scope(source.path.parent().ok_or("Source parent is unavailable")?)?;
    destination_identity(&parent, &source.parent)?;
    let (folder, current) = open_directory_slot(&parent, name, true)?;
    if !current.same_object(&source.original) { return Err("Source folder changed".into()); }
    if !checked_children(&folder, 1, true).is_ok_and(|children| children.is_empty()) {
        return Err("Source folder is not verifiably empty".into());
    }
    #[cfg(target_os = "windows")]
    {
        check_default_stream(&folder, name, true).map_err(|_| "Source folder has data streams or they could not be checked")?;
        parent.verify_drive_mapping()?;
        return remove_empty_directory(folder);
    }
    #[cfg(target_os = "linux")]
    crate::operation_linux_io::clean_empty(&parent, name, &folder)
}

fn undo_destination(path: &Path, expected: &Identity, removed: &mut HashMap<PathBuf, RemovedSource>) -> Result<LocalFolder, String> {
    let Some(entry) = removed.get_mut(path) else {
        let target = local_scope_for_publication(path, path)?;
        destination_identity(&target, expected)?;
        return Ok(target);
    };
    if !entry.original.same_object(expected) { return Err("Original folder identity does not match the merge receipt".into()); }
    if let Some(recreated) = &entry.recreated {
        let target = local_scope_for_publication(path, path)?;
        destination_identity(&target, recreated)?;
        return Ok(target);
    }
    let parent_path = path.parent().ok_or("Original folder parent is unavailable")?;
    let parent = local_scope(parent_path)?;
    destination_identity(&parent, &entry.parent)?;
    parent.verify_drive_mapping()?;
    let name = file_name(path)?;
    // FILE_CREATE is exclusive: do not use a different folder someone placed
    // at the old path. Re-created folders inherit their parent settings.
    requires_vacant(&parent.io_path(), name).map_err(|_| "The original folder name is occupied or unavailable; it was not reused")?;
    let created = create_batch_child(parent.directory(), name, true)?;
    let id = inspect(&created, &parent.io_path().join(name), parent.volume_root(), true)?.identity;
    #[cfg(target_os = "linux")]
    crate::operation_linux_io::restore_permissions(&created, entry.permissions)?;
    entry.recreated = Some(id.clone());
    let target = local_scope_for_publication(path, path)?;
    destination_identity(&target, &id)?;
    Ok(target)
}

#[tauri::command]
pub(crate) async fn prepare_file_batch(window: Window, state: State<'_, BatchState>, request: BatchRequest) -> Result<Prepared, String> {
    supported(&window)?;
    let plan = tauri::async_runtime::spawn_blocking(move || prepare(request)).await
        .map_err(|_| "Could not prepare the file batch")??;
    let plan_id = plan.id.clone();
    let cleanup_paths = plan.merge_sources.iter().map(|source| source.path.to_string_lossy().into_owned()).collect();
    state.0.try_lock().map_err(|_| "Another file batch is running")?.pending = Some(plan);
    Ok(Prepared { plan_id, cleanup_paths })
}

// A retry offer provides no write authority. Build a fresh checked Plan from
// the bounded, native-held subset; no renderer-supplied paths or names enter
// this route, and the ordinary multi-selection prepare rules are unchanged.
fn review_rename_retry(retry: RenameRetry) -> Result<(RenameRetryReview, Option<Plan>), String> {
    let RenameRetry { scope, items, .. } = retry;
    let folder = local_scope(&scope.path)?;
    destination_identity(&folder, &scope.identity)?;
    if folder.identity() != scope.path.as_path() || !(1..=MAX_MOVES).contains(&items.len()) {
        return Err("This rename retry is no longer available.".into());
    }
    let id_for_output = "current-folder".to_owned();
    let mut rows = Vec::with_capacity(items.len());
    let mut ready = Vec::new();
    let mut targets = HashSet::new();
    for mut item in items {
        let target = scope.path.join(&item.destination_name);
        let check = (|| -> Result<(), String> {
            let name = file_name(&item.source)?;
            checked_name(&item.destination_name)?;
            if !item.rename_in_place || item.revision.fingerprint.is_some()
                || item.source.parent() != Some(scope.path.as_path())
                || !item.source_parent.same_object(&scope.identity)
                || name.to_lowercase() == item.destination_name.to_lowercase()
                || target.as_os_str().len() > MAX_PATH_BYTES || !targets.insert(name_key(&target)) {
                return Err("This name is no longer eligible for retry.".into());
            }
            let mut left = MAX_SUBTREE_ENTRIES;
            let (_, _, fresh_revision) = open_item(&folder, name, false, false, &mut left)?;
            if fresh_revision != item.revision {
                return Err("The original file changed since the previous review.".into());
            }
            requires_vacant(&folder.io_path(), &item.destination_name)?;
            Ok(())
        })();
        let issue = check.err();
        rows.push(RenameRetryRow {
            source_path: item.source.to_string_lossy().into_owned(),
            destination_path: target.to_string_lossy().into_owned(),
            issue: issue.clone(),
        });
        if issue.is_none() {
            item.destination_id = id_for_output.clone();
            ready.push(item);
        }
    }
    folder.verify_drive_mapping()?;
    if ready.is_empty() { return Ok((RenameRetryReview { plan_id: None, rows }, None)); }
    let mut outputs = HashMap::new();
    outputs.insert(id_for_output, Destination {
        path: scope.path.clone(), anchor: scope.path.clone(), anchor_id: scope.identity.clone(), new_name: None,
    });
    let plan = Plan {
        id: id()?, issued: Instant::now(), outputs, items: ready, merge_sources: Vec::new(),
        ordinary_move: false, rename_scope: Some(scope),
    };
    Ok((RenameRetryReview { plan_id: Some(plan.id.clone()), rows }, Some(plan)))
}

#[tauri::command]
pub(crate) async fn prepare_batch_rename_retry(window: Window, offer_id: String) -> Result<RenameRetryReview, String> {
    supported(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<BatchState>();
        let mut batches = state.0.try_lock().map_err(|_| "Another file batch is running")?;
        if batches.rename_retry.as_ref().is_none_or(|retry| retry.id != offer_id || retry.issued.elapsed() > REVIEW_TTL) {
            return Err("This rename retry expired or is no longer available.".into());
        }
        let retry = batches.rename_retry.take().ok_or("The rename retry is unavailable")?;
        let (review, plan) = review_rename_retry(retry)?;
        batches.pending = plan;
        Ok(review)
    }).await.map_err(|_| "Could not review the rename retry")?
}

#[cfg(target_os = "windows")]
fn create_log(window: &Window, plan: &Plan) -> Result<Journal, String> {
    let data = window.path().app_local_data_dir().map_err(|_| "Wanderer data folder is unavailable")?;
    let parent = data.parent().ok_or("Wanderer data folder is unavailable")?;
    let data_name = file_name(&data)?;
    let anchor = local_scope(parent)?;
    let created;
    let existing;
    let directory = match local_scope(&data) {
        Ok(folder) => {
            in_same_volume(&anchor, &folder)?;
            existing = folder;
            existing.directory()
        }
        Err(_) => {
            // No public/temp fallback and no following an existing link.
            created = create_batch_child(anchor.directory(), data_name, true)?;
            inspect(&created, &anchor.io_path().join(data_name), anchor.volume_root(), true)?;
            &created
        }
    };
    let name = format!("batch-{}.jsonl", plan.id);
    let file = create_batch_child(directory, &name, false)?;
    let digest: String = Sha256::digest(plan.id.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    Journal::begin(file, digest, plan.items.len() as u32)
}

#[cfg(target_os = "linux")]
fn create_log(_window: &Window, plan: &Plan) -> Result<Journal, String> {
    let file = crate::operation_linux_io::create_log_file(&format!("batch-{}.jsonl", plan.id))?;
    let digest: String = Sha256::digest(plan.id.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    Journal::begin(file, digest, plan.items.len() as u32)
}

fn destination_identity(folder: &LocalFolder, wanted: &Identity) -> Result<Identity, String> {
    let actual = folder_id(folder)?;
    if !wanted.same_object(&actual) { return Err("A reviewed folder moved or changed".into()); }
    Ok(actual)
}

#[cfg(target_os = "linux")]
fn verify_published_entry(
    parent: &std::fs::File, path: &Path, name: &str, expected_parent: &Identity,
    expected_item: &Revision, directory: bool,
) -> Result<(), String> {
    let uncertain = || "A moved item could not be verified. Check both folders before trying again.".to_owned();
    let volume = Path::new(&expected_parent.volume);
    let visible_parent = crate::workspace_paths_linux::directory(path).map_err(|_| uncertain())?;
    let held = inspect(parent, path, volume, true).map_err(|_| uncertain())?;
    let visible = inspect(&visible_parent, path, volume, true).map_err(|_| uncertain())?;
    if !held.identity.same_object(expected_parent) || !visible.identity.same_object(expected_parent) {
        return Err(uncertain());
    }
    // Checking the original descriptor alone does not prove that the leaf
    // visible through the reviewed destination parent is the same item.
    let flags = if directory { libc::O_RDONLY | libc::O_DIRECTORY } else { libc::O_PATH };
    let entry = crate::editor_save_as::open_beneath(&visible_parent, Path::new(name), flags, 0)
        .map_err(|_| uncertain())?;
    let observed = inspect(&entry, &path.join(name), volume, directory).map_err(|_| uncertain())?;
    if !observed.identity.same_object(&expected_item.identity) || observed.size != expected_item.size
        || observed.change_time != expected_item.change_time || observed.last_write != expected_item.last_write {
        return Err(uncertain());
    }
    Ok(())
}

enum ItemDisposition {
    Moved,
    Failed(String),
    // The existing rename folder was checked, the target was occupied,
    // and this item never reached journal intent or the rename syscall.
    RenameTargetOccupied,
}

fn run_item(
    log: &mut Journal, index: u32, item: &Item, output: &Destination,
    created: &mut HashMap<PathBuf, Identity>,
) -> Result<ItemDisposition, String> {
    // All normal failures before the durable intent are safe to report and
    // leave the source unchanged. After intent, log completion or halt.
    let directory = item.revision.fingerprint.is_some();
    let prepare = || -> Result<_, String> {
        let name = file_name(&item.source)?;
        let source_path = item.source.parent().ok_or("Source parent is missing")?;
        let source = local_scope_for_publication(source_path, &output.path)?;
        destination_identity(&source, &item.source_parent)?;
        let mut left = MAX_SUBTREE_ENTRIES;
        let (file, _, revision) = open_item(&source, name, true, directory, &mut left)?;
        if revision != item.revision { return Err("The item changed since review".into()); }
        Ok((source, file, revision, name))
    };
    let (source, file, revision, _source_name) = match prepare() {
        Ok(source) => source,
        Err(error) => return Ok(ItemDisposition::Failed(error)),
    };
    let target = (|| -> Result<Option<(Target, Identity)>, String> {
        let new_name = output.new_name.as_deref();
        let destination = if let Some(new_name) = new_name {
            if let Some(identity) = created.get(&output.path) {
                let folder = local_scope_for_publication(&output.path, &output.path)?;
                destination_identity(&folder, identity)?;
                Target::Existing(folder)
            } else {
                let parent = local_scope(&output.anchor)?;
                destination_identity(&parent, &output.anchor_id)?;
                in_same_volume(&source, &parent)?;
                let handle = create_batch_child(parent.directory(), new_name, true)?;
                let path = parent.io_path().join(new_name);
                let identity = inspect(&handle, &path, parent.volume_root(), true)?.identity;
                created.insert(output.path.clone(), identity.clone());
                Target::Created { _parent: parent, handle, path, identity }
            }
        } else {
            let folder = local_scope_for_publication(&output.path, &output.path)?;
            destination_identity(&folder, &output.anchor_id)?;
            Target::Existing(folder)
        };
        let identity = destination.identity()?;
        if !revision.identity.same_volume(&identity)
            || item.source_parent.same_object(&identity) != item.rename_in_place {
            return Err("The destination folder no longer matches this review.".into());
        }
        if item.rename_in_place && output.new_name.is_none() {
            checked_name(&item.destination_name)?;
            match std::fs::symlink_metadata(destination.io_path().join(&item.destination_name)) {
                Ok(_) => {
                    source.verify_drive_mapping()?;
                    destination.verify_drive_mapping()?;
                    return Ok(None);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("Could not check the destination ({error})")),
            }
        } else {
            requires_vacant(&destination.io_path(), &item.destination_name)?;
        }
        Ok(Some((destination, identity)))
    })();
    let (destination, destination_parent) = match target {
        Ok(Some(target)) => target,
        Ok(None) => return Ok(ItemDisposition::RenameTargetOccupied),
        Err(error) => return Ok(ItemDisposition::Failed(error)),
    };
    let output_path = output.path.join(&item.destination_name);
    if let Err(reason) = source.verify_drive_mapping().and_then(|_| destination.verify_drive_mapping()) {
        return Ok(ItemDisposition::Failed(reason));
    }
    log.append(Event::Intent {
        index,
        item: MoveIntent {
            source: revision.clone(), source_parent: item.source_parent.clone(), destination_parent: destination_parent.clone(),
            source_display: item.source.to_string_lossy().into_owned(),
            destination_display: output_path.to_string_lossy().into_owned(),
        },
    })?;
    #[cfg(target_os = "windows")]
    let moved = rename(&file, destination.handle(), &item.destination_name);
    #[cfg(target_os = "linux")]
    let moved = crate::operation_linux_io::rename_to_checked(&source, &file, _source_name, destination.handle(),
        &destination.io_path(), &item.destination_name, &revision, &destination_parent);
    if let Err(reason) = moved {
        log.append(Event::Failed { index, reason: reason.clone() })?;
        return Ok(ItemDisposition::Failed(reason));
    }
    let mut left = MAX_SUBTREE_ENTRIES;
    #[cfg(target_os = "linux")]
    crate::operation_linux_io::sync_move(&source, destination.handle())?;
    let after = inspect_item(&file, &destination.io_path().join(&item.destination_name), source.volume_root(), directory, &mut left)
        .map_err(|_| "A moved item could not be verified. Check both folders before trying again.")?;
    if after.fingerprint != revision.fingerprint {
        return Err("A folder changed while it was being moved. Check both locations before trying again.".into());
    }
    #[cfg(target_os = "linux")]
    if after.size != revision.size || after.last_write != revision.last_write {
        return Err("The item changed during the move. Check both locations before trying again.".into());
    }
    #[cfg(target_os = "linux")]
    verify_published_entry(destination.handle(), &destination.io_path(), &item.destination_name, &destination_parent, &after, directory)?;
    log.append(Event::Moved { index, destination: after })?;
    Ok(ItemDisposition::Moved)
}

enum Target {
    Existing(LocalFolder),
    Created { _parent: LocalFolder, handle: std::fs::File, path: PathBuf, identity: Identity },
}
impl Target {
    fn handle(&self) -> &std::fs::File {
        match self { Self::Existing(folder) => folder.directory(), Self::Created { handle, .. } => handle }
    }
    fn identity(&self) -> Result<Identity, String> {
        match self { Self::Existing(folder) => folder_id(folder), Self::Created { identity, .. } => Ok(identity.clone()) }
    }
    fn io_path(&self) -> PathBuf {
        match self { Self::Existing(folder) => folder.io_path(), Self::Created { path, .. } => path.clone() }
    }
    fn verify_drive_mapping(&self) -> Result<(), String> {
        match self { Self::Existing(folder) => folder.verify_drive_mapping(), Self::Created { _parent, .. } => _parent.verify_drive_mapping() }
    }
}

#[tauri::command]
pub(crate) async fn execute_file_batch(window: Window, plan_id: String) -> Result<BatchResult, String> {
    supported(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _activity = crate::safe_removal::activity()?;
        let state = window.state::<BatchState>();
        let mut batches = state.0.try_lock().map_err(|_| "A file batch is already running")?;
        if batches.pending.as_ref().is_none_or(|plan| plan.id != plan_id || plan.issued.elapsed() > REVIEW_TTL) {
            return Err("This review expired. Review the moves again.".into());
        }
        let plan = batches.pending.take().ok_or("The review is unavailable")?;
        batches.rename_retry = None;
        let mut result = BatchResult::new();
        let mut log = match create_log(&window, &plan) {
            Ok(log) => log,
            Err(_) if plan.ordinary_move => {
                // No source or destination was changed. The ordinary Move can
                // still run without Undo if the receipt file cannot be opened.
                result.move_not_started = true;
                return Ok(result);
            }
            Err(reason) => return Err(reason),
        };
        let mut created = HashMap::new();
        let mut retry_items = Vec::new();
        // Journal intent indices are contiguous, regardless of how many items
        // are refused before the point where an intent can be emitted.
        let mut index = 0;
        for item in &plan.items {
            let output = &plan.outputs[&item.destination_id];
            let before = log.frame_count();
            match run_item(&mut log, index, item, output, &mut created) {
                Ok(ItemDisposition::Moved) => result.add(&item.source, Some(output.path.join(&item.destination_name)), item.revision.fingerprint.is_some(), Ok(())),
                Ok(ItemDisposition::Failed(reason)) => result.add(&item.source, None, item.revision.fingerprint.is_some(), Err(reason)),
                Ok(ItemDisposition::RenameTargetOccupied) => {
                    result.add(&item.source, None, false, Err("That name already exists. Nothing was replaced.".into()));
                    if plan.rename_scope.as_ref().is_some_and(|scope| item.source_parent.same_object(&scope.identity)) {
                        retry_items.push(item.clone());
                    }
                },
                Err(reason) => {
                    result.warning = Some(reason);
                    // The move may have changed the filesystem before failing verification.
                    result.record(&item.source, Some(output.path.join(&item.destination_name)),
                        item.revision.fingerprint.is_some(), "unverified", None);
                    break;
                }
            }
            if log.frame_count() != before { index += 1; }
        }
        if result.items.len() < plan.items.len() {
            for item in &plan.items[result.items.len()..] {
                result.record(&item.source, None, item.revision.fingerprint.is_some(), "notAttempted", None);
            }
        }
        if result.warning.is_none() {
            if let Err(reason) = log.append(Event::Finish) {
                result.warning = Some(reason);
                batches.last = None;
            } else if log.receipts().is_ok_and(|receipts| !receipts.is_empty()) {
                // Move receipts are durable before cleanup. Session Undo keeps
                // the identities of emptied folders and never replays on restart.
                let mut removed_sources = HashMap::new();
                for source in &plan.merge_sources {
                    if source.members.iter().any(|&i| result.items[i].status != "moved") { continue; }
                    let result_of_cleanup = clean_merge_source(source);
                    if let Ok(_permissions) = &result_of_cleanup {
                        removed_sources.insert(source.path.clone(), RemovedSource {
                            parent: source.parent.clone(), original: source.original.clone(), recreated: None,
                            #[cfg(target_os = "linux")]
                            permissions: *_permissions,
                        });
                    }
                    result.folder_cleanup.push(FolderCleanup {
                        path: source.path.to_string_lossy().into_owned(), removed: result_of_cleanup.is_ok(),
                        message: result_of_cleanup.err(),
                    });
                }
                result.undo_id = Some(plan.id.clone());
                batches.last = Some(Undo { id: plan.id.clone(), log, removed_sources });
            }
        } else {
            // Do not leave a stale Undo offer after an uncertain write.
            batches.last = None;
        }
        if result.warning.is_none() && !retry_items.is_empty() {
            if let Some(scope) = plan.rename_scope {
                let offer_id = format!("{}-retry", plan.id);
                result.rename_retry = Some(RenameRetryOffer { id: offer_id.clone(), count: retry_items.len() });
                batches.rename_retry = Some(RenameRetry { id: offer_id, issued: Instant::now(), scope, items: retry_items });
            }
        }
        Ok(result)
    }).await.map_err(|_| "The file batch was interrupted. Check both folders.")?
}

fn undo_item(log: &mut Journal, receipt: &crate::operation_journal::Receipt,
    removed: &mut HashMap<PathBuf, RemovedSource>) -> Result<Result<(), String>, String> {
    let from = Path::new(&receipt.planned.destination_display);
    let to = Path::new(&receipt.planned.source_display);
    let directory = receipt.at_destination.fingerprint.is_some();
    let mut check = || -> Result<_, String> {
        let from_parent = from.parent().ok_or("Moved file folder is unavailable")?;
        let to_parent = to.parent().ok_or("Original folder is unavailable")?;
        let source = local_scope_for_publication(from_parent, to_parent)?;
        destination_identity(&source, &receipt.planned.destination_parent)?;
        let mut left = MAX_SUBTREE_ENTRIES;
        let (file, _, revision) = open_item(&source, file_name(from)?, true, directory, &mut left)?;
        if revision != receipt.at_destination { return Err("The moved item changed; it was left in place".into()); }
        let name = file_name(to)?;
        let target = undo_destination(to_parent, &receipt.planned.source_parent, removed)?;
        in_same_volume(&source, &target)?;
        requires_vacant(&target.io_path(), name)?;
        Ok((source, target, file, name))
    };
    let (source, target, file, name) = match check() {
        Ok(value) => value,
        Err(reason) => return Ok(Err(reason)),
    };
    if let Err(reason) = source.verify_drive_mapping().and_then(|_| target.verify_drive_mapping()) {
        return Ok(Err(reason));
    }
    let index = receipt.index;
    log.append(Event::UndoIntent { index })?;
    #[cfg(target_os = "windows")]
    let moved = rename(&file, target.directory(), name);
    #[cfg(target_os = "linux")]
    let moved = folder_id(&target).and_then(|expected|
        crate::operation_linux_io::rename_to_checked(&source, &file, file_name(from)?, target.directory(),
            target.identity(), name, &receipt.at_destination, &expected));
    if let Err(reason) = moved {
        log.append(Event::UndoFailed { index, reason: reason.clone() })?;
        return Ok(Err(reason));
    }
    let mut left = MAX_SUBTREE_ENTRIES;
    #[cfg(target_os = "linux")]
    crate::operation_linux_io::sync_move(&source, target.directory())?;
    let original = inspect_item(&file, &target.io_path().join(name), target.volume_root(), directory, &mut left)
        .map_err(|_| "A restored item could not be verified. Check both folders.")?;
    if original.fingerprint != receipt.at_destination.fingerprint {
        return Err("A folder changed while it was being restored. Check both locations.".into());
    }
    #[cfg(target_os = "linux")]
    if original.size != receipt.at_destination.size || original.last_write != receipt.at_destination.last_write {
        return Err("The item changed during Undo. Check both locations.".into());
    }
    #[cfg(target_os = "linux")]
    verify_published_entry(target.directory(), target.identity(), name, &folder_id(&target)?, &original, directory)?;
    log.append(Event::Undone { index, source: original })?;
    Ok(Ok(()))
}

#[tauri::command]
pub(crate) async fn undo_file_batch(window: Window, undo_id: String) -> Result<BatchResult, String> {
    supported(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _activity = crate::safe_removal::activity()?;
        let state = window.state::<BatchState>();
        let mut batches = state.0.try_lock().map_err(|_| "A file batch is already running")?;
        if batches.last.as_ref().is_none_or(|undo| undo.id != undo_id) {
            return Err("This file batch is no longer available to undo".into());
        }
        let mut undo = batches.last.take().ok_or("Undo is unavailable")?;
        batches.rename_retry = None;
        let receipts = undo.log.receipts()?.to_vec();
        let mut result = BatchResult::new();
        let mut remaining = receipts.iter().rev().filter(|receipt| !receipt.undone);
        for receipt in remaining.by_ref() {
            let path = Path::new(&receipt.planned.destination_display);
            let expected = PathBuf::from(receipt.planned.source_display.as_str());
            let folder = receipt.at_destination.fingerprint.is_some();
            match undo_item(&mut undo.log, receipt, &mut undo.removed_sources) {
                Ok(disposition) => result.add(path, Some(expected), folder, disposition),
                Err(reason) => {
                    result.warning = Some(reason);
                    result.record(path, Some(expected), folder, "unverified", None);
                    break;
                }
            }
        }
        for receipt in remaining {
            result.record(Path::new(&receipt.planned.destination_display), None,
                receipt.at_destination.fingerprint.is_some(), "notAttempted", None);
        }
        if result.warning.is_none() && undo.log.receipts()?.iter().any(|receipt| !receipt.undone) {
            result.undo_id = Some(undo.id.clone());
            batches.last = Some(undo);
        }
        Ok(result)
    }).await.map_err(|_| "Undo was interrupted. Check both folders.")?
}
