#[cfg(any(target_os = "linux", target_os = "windows"))]
mod drive_places;
mod filesystem;
mod safe_removal;
mod file_actions;
mod path_navigation;
mod zip_browser;
#[cfg(all(target_os = "windows", any(feature = "dev-windows-folder-terminal", feature = "dev-windows-terminal", feature = "dev-file-writes")))]
mod open_terminal_windows;
#[cfg(all(target_os = "windows", feature = "dev-file-writes"))]
mod folder_move_windows;
#[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
mod terminal_windows;
#[cfg(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows")))]
mod zip_extract_checked;
#[cfg(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows")))]
mod zip_writer;
#[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
mod zip_create;
#[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
mod zip_extract_one;
#[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
mod zip_extract_all_linux;
#[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
mod zip_publish_windows;
#[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
mod zip_create_windows;
#[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
mod zip_extract_one_windows;
#[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
mod zip_extract_all_windows;
#[cfg(target_os = "linux")]
mod terminal;
#[cfg(target_os = "linux")]
mod open_terminal_linux;
use tauri::Manager;
#[cfg(target_os = "linux")]
mod editor_save_as;
#[cfg(target_os = "linux")]
mod appimage_desktop;
#[cfg(all(target_os = "linux", feature = "dev-editor-save-as"))]
mod editor_save_linux;
#[cfg(target_os = "windows")]
mod editor_save_as_windows;
#[cfg(all(target_os = "windows", feature = "dev-editor-save-as"))]
mod editor_save_windows;
#[cfg(target_os = "windows")]
mod selected_roots;
#[cfg(target_os = "windows")]
mod workspace_paths_windows;
#[cfg(target_os = "windows")]
mod desktop_open_windows;
#[cfg(target_os = "linux")]
mod desktop_open_linux;
#[cfg(target_os = "windows")]
mod file_clipboard_windows;
#[cfg(target_os = "linux")]
mod file_clipboard_linux;
#[cfg(target_os = "windows")]
mod tag_identity_windows;
#[cfg(target_os = "linux")]
mod tag_identity_linux;
#[cfg(target_os = "windows")]
mod recycle_windows;
#[cfg(target_os = "windows")]
mod tag_relink_windows;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod cross_drive_progress;
#[cfg(target_os = "windows")]
mod external_drag_windows;
#[cfg(target_os = "linux")]
mod native_drag_out_linux;
#[cfg(target_os = "windows")]
mod cross_drive_move_windows;
#[cfg(target_os = "linux")]
mod cross_drive_move_linux;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod image_preview;
#[cfg(target_os = "linux")]
mod image_preview_linux;
#[cfg(target_os = "windows")]
mod image_preview_windows;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod pdf_preview;
#[cfg(target_os = "windows")]
mod thumbnail_windows;
#[cfg(target_os = "windows")]
mod system_search_windows;
#[cfg(target_os = "linux")]
mod system_search_linux;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod folder_search;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod folder_size;
#[cfg(target_os = "linux")]
mod folder_size_linux;
#[cfg(target_os = "windows")]
mod folder_size_windows;
#[cfg(target_os = "windows")]
mod folder_search_windows;
#[cfg(target_os = "linux")]
mod folder_search_linux;
#[cfg(target_os = "windows")]
mod external_drop_windows;
#[cfg(target_os = "linux")]
mod external_drop_linux;
#[cfg(target_os = "linux")]
mod linux_drop_copy;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod operation_journal;
#[cfg(target_os = "windows")]
mod operation_windows_io;
#[cfg(target_os = "linux")]
mod operation_linux_io;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod file_batches;
#[cfg(target_os = "linux")]
mod workspace_paths_linux;
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    name: String,
    path: String,
    kind: &'static str,
    size: Option<u64>,
    modified: Option<u64>,
    hidden: bool,
}
impl From<filesystem::Entry> for Entry {
    fn from(item: filesystem::Entry) -> Self {
        Self {
            name: item.name,
            path: item.path,
            kind: item.kind,
            size: item.size,
            modified: item.modified,
            hidden: item.hidden,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Folder {
    path: String,
    name: String,
    parent: Option<String>,
    entries: Vec<Entry>,
}
impl From<filesystem::Folder> for Folder {
    fn from(folder: filesystem::Folder) -> Self {
        Self {
            path: folder.path,
            name: folder.name,
            parent: folder.parent,
            entries: folder.entries.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileActionCapabilities {
    rename_move: bool,
    trash: bool,
    new_folder: bool,
    copy: bool,
}

#[derive(Serialize)]
struct Place {
    name: String,
    path: String,
    mount: bool,
}

#[tauri::command]
fn list_places() -> Result<Vec<Place>, String> {
    let root = filesystem::home()?;
    let mut places = vec![Place {
        name: "Home".into(),
        path: root.to_string_lossy().into_owned(),
        mount: false,
    }];
    for name in ["Desktop", "Documents", "Downloads", "Pictures", "Music"] {
        let path = root.join(name);
        if path.is_dir() && filesystem::scoped_path(&root, &path).is_ok() {
            places.push(Place {
                name: name.into(),
                path: path.to_string_lossy().into_owned(),
                mount: false,
            });
        }
    }
    #[cfg(target_os = "linux")]
    if root != Path::new(workspace_paths_linux::ROOT) {
        places.push(Place { name: "File System".into(), path: workspace_paths_linux::ROOT.into(), mount: false });
    }
    #[cfg(target_os = "linux")]
    for path in workspace_paths_linux::mounted_locations(&root) {
        if places.iter().any(|place| place.path == path) { continue; }
        let name = Path::new(&path).file_name().and_then(|name| name.to_str()).unwrap_or(&path).to_owned();
        places.push(Place { name, path, mount: true });
    }
    Ok(places)
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
fn list_folder(path: String) -> Result<Folder, String> {
    #[cfg(target_os = "windows")]
    { workspace_paths_windows::list_folder(Path::new(&path)).map(Into::into) }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { filesystem::browse(&filesystem::home()?, Path::new(&path)).map(Into::into) }
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn list_folder(path: String) -> Result<Folder, String> {
    tauri::async_runtime::spawn_blocking(move ||
        workspace_paths_linux::list_folder(&filesystem::home()?, Path::new(&path)).map(Into::into)
    ).await.map_err(|_| "Could not read this folder".to_owned())?
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn capture_tag_item(path: String) -> Result<tag_identity_windows::TagIdentity, String> {
    tauri::async_runtime::spawn_blocking(move || tag_identity_windows::capture(Path::new(&path)))
        .await.map_err(|_| "Could not check this item".to_string())?
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn relink_tag_item(window: tauri::Window, identity: tag_identity_windows::TagIdentity) -> Result<Option<tag_identity_windows::TagIdentity>, String> {
    let profile_directory = window.path().app_local_data_dir().ok();
    tauri::async_runtime::spawn_blocking(move || tag_relink_windows::relink(&identity, profile_directory.as_deref()))
        .await.map_err(|_| "Could not look up the tagged item".into())
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn check_tag_items(items: Vec<tag_identity_windows::TagIdentity>) -> Result<Vec<bool>, String> {
    if items.len() > 32 { return Err("Too many items to check at once".into()); }
    tauri::async_runtime::spawn_blocking(move || items.iter()
        .map(|item| tag_identity_windows::check(item) == tag_identity_windows::IdentityCheck::Present)
        .collect()).await.map_err(|_| "Could not check the tagged items".into())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[derive(Serialize)]
struct TagReveal { folder: Folder, selected: Option<String> }

#[cfg(target_os = "windows")]
#[tauri::command]
async fn reveal_tag_item(identity: tag_identity_windows::TagIdentity) -> Result<TagReveal, String> {
    tauri::async_runtime::spawn_blocking(move || tag_identity_windows::reveal(&identity)
        .map(|(folder, selected)| TagReveal { folder: folder.into(), selected }))
        .await.map_err(|_| "Could not reveal the tagged item".to_string())?
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn capture_tag_item(path: String) -> Result<tag_identity_linux::TagIdentity, String> {
    tauri::async_runtime::spawn_blocking(move || tag_identity_linux::capture(Path::new(&path)))
        .await.map_err(|_| "Could not check this item".to_string())?
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn check_tag_items(items: Vec<tag_identity_linux::TagIdentity>) -> Result<Vec<bool>, String> {
    if items.len() > 32 { return Err("Too many items to check at once".into()); }
    tauri::async_runtime::spawn_blocking(move || items.iter().map(tag_identity_linux::check).collect())
        .await.map_err(|_| "Could not check the tagged items".into())
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn reveal_tag_item(identity: tag_identity_linux::TagIdentity) -> Result<TagReveal, String> {
    tauri::async_runtime::spawn_blocking(move ||
        tag_identity_linux::reveal(&filesystem::home()?, &identity)
            .map(|(folder, selected)| TagReveal { folder: folder.into(), selected })
    ).await.map_err(|_| "Could not reveal the tagged item".to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderLocation {
    path: String,
    display_path: String,
    ancestors: Vec<FolderAncestor>,
}

#[derive(Serialize)]
struct FolderAncestor { label: String, path: String }

impl From<path_navigation::FolderTarget> for FolderLocation {
    fn from(target: path_navigation::FolderTarget) -> Self {
        Self { path: target.identity.to_string_lossy().into_owned(), display_path: target.display_path, ancestors: target.ancestors.into_iter().map(|item| FolderAncestor { label: item.label, path: item.path.to_string_lossy().into_owned() }).collect() }
    }
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
fn resolve_folder_path(base_path: String, input: String) -> Result<FolderLocation, String> {
    let root = filesystem::home()?;
    #[cfg(target_os = "windows")]
    { workspace_paths_windows::resolve_folder_path(&root, Path::new(&base_path), &input).map(Into::into) }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { path_navigation::resolve_input(&root, Path::new(&base_path), &input).map(Into::into) }
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn resolve_folder_path(base_path: String, input: String) -> Result<FolderLocation, String> {
    tauri::async_runtime::spawn_blocking(move ||
        workspace_paths_linux::resolve(&filesystem::home()?, Path::new(&base_path), &input).map(Into::into)
    ).await.map_err(|_| "Could not resolve this folder".to_owned())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    status: &'static str,
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_url: Option<String>,
}

fn parent_folder(path: &Path) -> Result<&Path, String> {
    path.parent().ok_or_else(|| "This item has no parent folder".into())
}

#[cfg(target_os = "windows")]
use workspace_paths_windows::BoundWrite;

fn with_operation_root<T>(directories: &[&Path], operation: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    #[cfg(target_os = "windows")]
    {
        let checked = directories.iter().map(|path| workspace_paths_windows::local_scope(path))
            .collect::<Result<Vec<_>, _>>()?;
        let root = checked.first().ok_or("Choose a folder")?.drive_root();
        if checked.iter().any(|folder| folder.drive_root() != root) {
            return Err("Choose source and destination on the same local drive".into());
        }
        for folder in &checked { folder.verify_drive_mapping()?; }
        operation(root)
    }
    #[cfg(not(target_os = "windows"))]
    { let _ = directories; operation(&filesystem::home()?) }
}

#[tauri::command]
async fn preview_file(path: String, include_image: Option<bool>) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = Path::new(&path);
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        let _ = include_image;
        #[cfg(target_os = "linux")]
        if include_image.unwrap_or(false) {
            if let Some(data_url) = image_preview_linux::preview(path)? {
                return Ok(Preview { status: "image", text: None, data_url: Some(data_url) });
            }
        }
        #[cfg(target_os = "windows")]
        if include_image.unwrap_or(false) {
            if let Some(data_url) = image_preview_windows::preview(path)? {
                return Ok(Preview { status: "image", text: None, data_url: Some(data_url) });
            }
        }
        #[cfg(target_os = "linux")]
        {
            let result = filesystem::preview_from(path, || workspace_paths_linux::regular_file(path))?;
            return Ok(Preview { status: result.status, text: result.text, data_url: None });
        }
        #[cfg(not(target_os = "linux"))]
        with_operation_root(&[parent_folder(path)?], |root| {
            let result = filesystem::preview(root, path)?;
            Ok(Preview { status: result.status, text: result.text, data_url: None })
        })
    }).await.map_err(|_| "Preview was interrupted")?
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn thumbnail_file(path: String, detail: Option<bool>, tag: Option<tag_identity_windows::TagIdentity>) -> Option<String> {
    let job = thumbnail_windows::Job::try_start()?;
    tauri::async_runtime::spawn_blocking(move || job.run(Path::new(&path), detail.unwrap_or(false), tag.as_ref()))
        .await.ok().flatten()
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn thumbnail_file(path: String, detail: Option<bool>, tag: Option<tag_identity_linux::TagIdentity>,
    search: Option<system_search_linux::Identity>) -> Option<String> {
    let job = image_preview_linux::ThumbnailJob::try_start()?;
    tauri::async_runtime::spawn_blocking(move ||
        job.run(Path::new(&path), detail.unwrap_or(false), tag.as_ref(), search.as_ref()))
        .await.ok().flatten()
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn search_system_files(query: String, filters: Option<folder_search::SearchFilterInput>)
    -> Result<folder_search::IndexedSearchResult<system_search_windows::Hit>, String> {
    tauri::async_runtime::spawn_blocking(move || system_search_windows::search(&query, filters))
        .await.map_err(|_| "Windows Search was interrupted.")?
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn search_system_files(query: String, filters: Option<folder_search::SearchFilterInput>)
    -> Result<folder_search::IndexedSearchResult<system_search_linux::Hit>, String> {
    tauri::async_runtime::spawn_blocking(move || system_search_linux::search(&query, filters))
        .await.map_err(|_| "Indexed search was interrupted.".to_owned())?
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn reveal_system_search_item(identity: system_search_linux::Identity) -> Result<TagReveal, String> {
    tauri::async_runtime::spawn_blocking(move || system_search_linux::reveal(&identity)
        .map(|(folder, selected)| TagReveal { folder: folder.into(), selected }))
        .await.map_err(|_| "Could not reveal the search result.".to_owned())?
}

#[cfg(all(target_os = "linux", feature = "dev-zip-writes"))]
#[tauri::command]
async fn browse_zip(path: String) -> Result<zip_browser::ZipListing, String> {
    tauri::async_runtime::spawn_blocking(move ||
        zip_browser::browse(Path::new(workspace_paths_linux::ROOT), Path::new(&path))
    ).await.map_err(|_| "ZIP browsing could not complete".to_owned())?
}

#[cfg(not(all(target_os = "linux", feature = "dev-zip-writes")))]
#[tauri::command]
fn browse_zip(path: String) -> Result<zip_browser::ZipListing, String> {
    let path = Path::new(&path);
    with_operation_root(&[parent_folder(path)?], |root| zip_browser::browse(root, path))
}

#[tauri::command]
fn external_terminal_available() -> bool {
    #[cfg(target_os = "linux")]
    { open_terminal_linux::available() }
    #[cfg(not(target_os = "linux"))]
    { cfg!(all(feature = "dev-windows-folder-terminal", target_os = "windows")) }
}

#[tauri::command]
fn open_folder_in_terminal(path: String) -> Result<(), String> {
    #[cfg(all(feature = "dev-windows-folder-terminal", target_os = "windows"))]
    {
        let path = Path::new(&path);
        return with_operation_root(&[path], |root| open_terminal_windows::open(root, path));
    }
    #[cfg(target_os = "linux")]
    { open_terminal_linux::open(Path::new(workspace_paths_linux::ROOT), Path::new(&path)) }
    #[cfg(not(any(target_os = "linux", all(feature = "dev-windows-folder-terminal", target_os = "windows"))))]
    { let _ = path; Err("Open in Terminal is unavailable on this platform or build".into()) }
}

#[tauri::command]
async fn open_folder_in_file_manager(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = Path::new(&path);
        #[cfg(target_os = "windows")]
        { desktop_open_windows::open_folder(path) }
        #[cfg(target_os = "linux")]
        {
            let directory = workspace_paths_linux::directory(path)?;
            let path = workspace_paths_linux::checked_path(&directory, path)?;
            tauri_plugin_opener::open_path(path, None::<&str>)
                .map_err(|_| "The system file manager could not open this folder".into())
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        { let _ = path; Err("The system file manager is unavailable in this build".into()) }
    }).await.map_err(|_| "Could not open this folder".to_owned())?
}

#[cfg(target_os = "linux")]
fn linux_write_root(directories: &[&Path]) -> Result<std::path::PathBuf, String> {
    workspace_paths_linux::write_root(&filesystem::home()?, directories)
}

#[tauri::command]
fn move_folder_available() -> bool {
    cfg!(all(feature = "dev-file-writes", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
fn move_folder(path: String, target_folder: String, new_name: Option<String>) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    if !move_folder_available() { return Err("Folder moves are unavailable on this platform or build".into()); }
    #[cfg(all(feature = "dev-file-writes", target_os = "windows"))]
    {
        let path = Path::new(&path);
        let destination = Path::new(&target_folder);
        if filesystem::home().is_ok_and(|home| home.starts_with(path)) { return Err("The startup Home folder cannot be moved".into()); }
        let checked = BoundWrite::new(&[parent_folder(path)?, destination], Some(destination))?;
        let source = checked.child(0, path)?;
        return folder_move_windows::move_folder_no_replace(checked.root(), &source, &checked.folder(1), new_name.as_deref())
            .map(|output| checked.display(&output));
    }
    #[cfg(all(feature = "dev-file-writes", target_os = "linux"))]
    {
        let source = Path::new(&path);
        let destination = Path::new(&target_folder);
        let home = filesystem::home()?;
        if home.starts_with(source) { return Err("The startup Home folder cannot be moved".into()); }
        let root = workspace_paths_linux::write_root(&home, &[parent_folder(source)?, destination])?;
        file_actions::move_folder_no_replace(&root, source, destination, new_name.as_deref())
            .map(|output| output.to_string_lossy().into_owned())
    }
    #[cfg(not(all(feature = "dev-file-writes", any(target_os = "linux", target_os = "windows"))))]
    { let _ = (path, target_folder, new_name); Err("Folder moves are unavailable on this platform or build".into()) }
}

#[tauri::command]
fn zip_create_available() -> bool {
    cfg!(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
fn zip_extract_available() -> bool { zip_create_available() }

#[tauri::command]
fn compress_zip(paths: Vec<String>, archive_name: String) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    if !zip_create_available() { return Err("Create ZIP is unavailable in this build".into()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
    {
        let first = paths.first().ok_or("Choose files to compress")?;
        let root = linux_write_root(&[parent_folder(Path::new(first))?])?;
        return zip_create::create(&root, &paths, &archive_name).map(|path| path.to_string_lossy().into_owned());
    }
    #[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
    {
        let first = paths.first().ok_or("Choose files to compress")?;
        let destination = parent_folder(Path::new(first))?;
        let checked = BoundWrite::new(&[destination], Some(destination))?;
        let paths = paths.iter().map(|path| checked.child(0, Path::new(path)).map(|bound| bound.to_string_lossy().into_owned()))
            .collect::<Result<Vec<_>, _>>()?;
        return zip_create_windows::create(checked.root(), &paths, &archive_name).map(|output| checked.display(&output));
    }
    #[cfg(not(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows"))))]
    { let _ = (paths, archive_name); Err("Create ZIP is unavailable on this platform or build".into()) }
}

#[tauri::command]
fn extract_zip_member(path: String, member_name: String, output_name: String, expected_revision: Option<String>, destination_folder: Option<String>) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    if !zip_extract_available() { return Err("Extract As is unavailable in this build".into()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
    {
        let _ = expected_revision;
        let path = Path::new(&path);
        let parent = parent_folder(path)?;
        let destination = destination_folder.as_deref().map(Path::new).unwrap_or(parent);
        let root = linux_write_root(&[parent, destination])?;
        return zip_extract_one::extract_as(&root, path, &member_name, &output_name, Some(destination))
            .map(|path| path.to_string_lossy().into_owned());
    }
    #[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
    {
        let path = Path::new(&path);
        let parent = parent_folder(path)?;
        let destination = destination_folder.as_deref().map(Path::new).unwrap_or(parent);
        let revision = expected_revision.as_deref().ok_or("Close and reopen this ZIP before extracting")?;
        let checked = BoundWrite::new(&[parent, destination], Some(destination))?;
        let archive = checked.child(0, path)?;
        return zip_extract_one_windows::extract_as(checked.root(), &archive, &member_name, &output_name, revision, Some(&checked.folder(1)))
            .map(|output| checked.display(&output));
    }
    #[cfg(not(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows"))))]
    { let _ = (path, member_name, output_name, expected_revision, destination_folder); Err("Extract As is unavailable on this platform or build".into()) }
}

#[tauri::command]
fn editor_save_as_available() -> bool {
    cfg!(all(feature = "dev-editor-save-as", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
fn zip_extract_all_available() -> bool {
    cfg!(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
async fn extract_zip_all(path: String, output_folder_name: String, expected_revision: Option<String>, destination_folder: Option<String>) -> Result<String, String> {
    if !zip_extract_all_available() { return Err("Extract All is unavailable on this platform or build".into()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
    {
        return tauri::async_runtime::spawn_blocking(move || {
            let _activity = safe_removal::activity()?;
            let path = Path::new(&path);
            let parent = parent_folder(path)?;
            let destination = destination_folder.as_deref().map(Path::new).unwrap_or(parent);
            let revision = expected_revision.as_deref().ok_or("Close and reopen this ZIP before extracting")?;
            let checked = BoundWrite::new(&[parent, destination], None)?;
            let archive = checked.child(0, path)?;
            zip_extract_all_windows::extract_all(checked.root(), &archive, Some(&checked.folder(1)), &output_folder_name, revision)
                .map(|output| checked.display(&output))
        }).await.map_err(|_| "Extract All could not complete".to_owned())?;
    }
    #[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
    {
        tauri::async_runtime::spawn_blocking(move || {
            let _activity = safe_removal::activity()?;
            let revision = expected_revision.as_deref().ok_or("Close and reopen this ZIP before extracting")?;
            let path = Path::new(&path);
            let parent = parent_folder(path)?;
            let destination = destination_folder.as_deref().map(Path::new).unwrap_or(parent);
            let root = linux_write_root(&[parent, destination])?;
            zip_extract_all_linux::extract_all(&root, path, Some(destination), &output_folder_name, revision)
                .map(|output| output.to_string_lossy().into_owned())
        }).await.map_err(|_| "Extract All could not complete".to_owned())?
    }
    #[cfg(not(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows"))))]
    { let _ = (path, output_folder_name, expected_revision, destination_folder); Err("Extract All is unavailable on this platform or build".into()) }
}

#[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
#[tauri::command]
fn open_wsl_setup_guide() -> Result<(), String> {
    tauri_plugin_opener::open_url("https://learn.microsoft.com/windows/wsl/install", None::<&str>)
        .map_err(|_| "Could not open the WSL setup guide.".into())
}

#[tauri::command]
fn open_update_release(tag: String) -> Result<(), String> {
    let version = tag.strip_prefix('v').unwrap_or(&tag);
    if tag.len() > 32 || version.split('.').count() != 3
        || version.split('.').any(|part| part.is_empty() || part.len() > 10
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|byte| byte.is_ascii_digit())) {
        return Err("This release tag is unavailable.".into());
    }
    let url = format!("https://github.com/khayalsan/wanderer/releases/tag/{tag}");
    tauri_plugin_opener::open_url(url, None::<&str>)
        .map_err(|_| "Could not open the release page.".into())
}

#[tauri::command]
fn terminal_available() -> bool {
    #[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
    { return terminal_windows::available(); }
    #[cfg(not(all(target_os = "windows", feature = "dev-windows-terminal")))]
    { cfg!(all(target_os = "linux", feature = "dev-linux-terminal")) }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EditorSnapshot { text: String, revision: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EditorSaveOutcome { revision: Option<String>, recovery_copy: Option<String> }

#[tauri::command]
fn editor_save_original_available() -> bool {
    cfg!(all(feature = "dev-editor-save-as", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
fn load_editor_snapshot(path: String) -> Result<EditorSnapshot, String> {
    if !editor_save_original_available() { return Err("Save is unavailable in this build".into()); }
    #[cfg(all(feature = "dev-editor-save-as", target_os = "windows"))]
    {
        let path = Path::new(&path);
        let checked = BoundWrite::new(&[parent_folder(path)?], None)?;
        let file = checked.child(0, path)?;
        return editor_save_windows::load(checked.root(), &file).map(|value| EditorSnapshot { text: value.text, revision: value.revision });
    }
    #[cfg(all(feature = "dev-editor-save-as", target_os = "linux"))]
    {
        return editor_save_linux::load(Path::new(&path))
            .map(|value| EditorSnapshot { text: value.text, revision: value.revision });
    }
    #[cfg(not(all(feature = "dev-editor-save-as", any(target_os = "linux", target_os = "windows"))))]
    { let _ = path; Err("Save is unavailable in this build".into()) }
}

#[tauri::command]
async fn save_editor_original(path: String, expected_revision: String, text: String) -> Result<EditorSaveOutcome, String> {
    if !editor_save_original_available() { return Err("Save is unavailable in this build".into()); }
    #[cfg(all(feature = "dev-editor-save-as", target_os = "windows"))]
    {
        return tauri::async_runtime::spawn_blocking(move || {
            let _activity = safe_removal::activity()?;
            let path = Path::new(&path);
            let checked = BoundWrite::new(&[parent_folder(path)?], None)?;
            let file = checked.child(0, path)?;
            editor_save_windows::save(checked.root(), &file, &expected_revision, &text).map(|value| EditorSaveOutcome {
                revision: value.revision,
                recovery_copy: value.recovery_copy.map(|backup| checked.display(Path::new(&backup))),
            })
        }).await.map_err(|_| "Save could not complete".to_owned())?;
    }
    #[cfg(all(feature = "dev-editor-save-as", target_os = "linux"))]
    {
        return tauri::async_runtime::spawn_blocking(move || {
            let _activity = safe_removal::activity()?;
            editor_save_linux::save(Path::new(&path), &expected_revision, &text)
                .map(|value| EditorSaveOutcome { revision: value.revision, recovery_copy: value.recovery_copy })
        }).await.map_err(|_| "Save could not complete".to_owned())?;
    }
    #[cfg(not(all(feature = "dev-editor-save-as", any(target_os = "linux", target_os = "windows"))))]
    { let _ = (path, expected_revision, text); Err("Save is unavailable in this build".into()) }
}

#[tauri::command]
fn save_text_as(path: String, new_name: String, text: String) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    if !editor_save_as_available() { return Err("Text Save As is unavailable in this build".into()); }
    #[cfg(target_os = "linux")]
    {
        let path = Path::new(&path);
        let root = linux_write_root(&[parent_folder(path)?])?;
        return editor_save_as::save_as(&root, path, &new_name, &text);
    }
    #[cfg(target_os = "windows")]
    {
        let path = Path::new(&path);
        let checked = BoundWrite::new(&[parent_folder(path)?], None)?;
        let file = checked.child(0, path)?;
        return editor_save_as_windows::save_as(checked.root(), &file, &new_name, &text)
            .map(|output| checked.display(Path::new(&output)));
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { let _ = (path, new_name, text); Err("Text Save As is unavailable on this platform".into()) }
}

// Binary IPC keeps edited pixels out of JSON. Only the short UTF-8 header
// (source path and one output name) is JSON; the PNG follows a newline.
#[cfg(any(target_os = "linux", target_os = "windows"))]
#[tauri::command]
async fn save_image_copy(window: tauri::Window, request: tauri::ipc::Request<'_>) -> Result<String, String> {
    const MAX_HEADER: usize = 128 * 1024;
    // A bounded 16-million-pixel preview can grow when exported as RGBA PNG.
    const MAX_EXPORT: usize = 66 * 1024 * 1024;

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Metadata {
        path: String,
        new_name: String,
    }

    if window.label() != "main" { return Err("Use the main window to save a photo copy".into()); }
    let tauri::ipc::InvokeBody::Raw(payload) = request.body() else {
        return Err("Photo copy requires an encoded PNG".into());
    };
    let boundary = payload.iter().take(MAX_HEADER + 1).position(|&byte| byte == b'\n')
        .ok_or("Photo copy is missing its source path or output name")?;
    let metadata: Metadata = serde_json::from_slice(&payload[..boundary])
        .map_err(|_| "Photo copy has an invalid source path or output name")?;
    let png = &payload[boundary + 1..];
    if png.len() > MAX_EXPORT { return Err("The edited PNG exceeds the 66 MiB export limit".into()); }
    let png = png.to_vec();

    tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let _activity = safe_removal::activity()?;
        let path = Path::new(&metadata.path);
        if image_preview::format(path).is_none() { return Err("Choose a PNG or JPEG source photo".into()); }
        let format = image_preview::format(Path::new(&metadata.new_name))
            .filter(|(mime, _)| *mime == "image/png").ok_or("Choose a .png file name")?;
        let png = image_preview::inspect(png, format)
            .map_err(|_| "The edited photo is not a supported PNG")?;
        #[cfg(target_os = "linux")]
        let saved = {
            let root = linux_write_root(&[parent_folder(path)?])?;
            editor_save_as::save_image_copy(&root, path, &metadata.new_name, &png.bytes)
        };
        #[cfg(target_os = "windows")]
        let saved = {
            let checked = BoundWrite::new(&[parent_folder(path)?], None)?;
            let file = checked.child(0, path)?;
            editor_save_as_windows::save_image_copy(checked.root(), &file, &metadata.new_name, &png.bytes)
                .map(|output| checked.display(Path::new(&output)))
        };
        saved
    }).await.map_err(|_| "Photo copy could not complete".to_owned())?
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn open_file(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || desktop_open_windows::open_file(Path::new(&path)))
        .await.map_err(|_| "The open operation could not complete".to_owned())?
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn open_file_with(window: tauri::Window, path: String) -> Result<(), String> {
    if window.label() != "main" { return Err("Use the main window to choose an app".into()); }
    let owner = window.hwnd().map_err(|_| "The app chooser window is unavailable")?.0 as isize;
    tauri::async_runtime::spawn_blocking(move || desktop_open_windows::open_file_with(Path::new(&path), owner))
        .await.map_err(|_| "The app chooser could not complete".to_owned())?
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
#[tauri::command]
fn open_file(path: String) -> Result<(), String> {
    let path = Path::new(&path);
    let file = with_operation_root(&[parent_folder(path)?], |root| filesystem::openable_file(root, path))?;
    tauri_plugin_opener::open_path(file, None::<&str>)
        .map_err(|_| "The default app could not open this file".into())
}

#[tauri::command]
fn file_actions_available() -> FileActionCapabilities {
    FileActionCapabilities {
        rename_move: cfg!(any(target_os = "linux", target_os = "windows")),
        trash: cfg!(any(target_os = "linux", target_os = "windows")),
        new_folder: cfg!(all(feature = "dev-file-writes", any(target_os = "linux", target_os = "windows"))),
        copy: cfg!(all(feature = "dev-file-writes", any(target_os = "linux", target_os = "windows"))),
    }
}

#[tauri::command]
fn rename_file(path: String, new_name: String) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    let source = Path::new(&path);
    let parent = parent_folder(source)?;
    #[cfg(target_os = "windows")]
    {
        let checked = BoundWrite::new(&[parent], Some(parent))?;
        let source = checked.child(0, source)?;
        return file_actions::move_file_no_replace(checked.root(), &source, &checked.folder(0), &new_name)
            .map(|output| checked.display(&output));
    }
    #[cfg(target_os = "linux")]
    { file_actions::move_file_no_replace(&linux_write_root(&[parent])?, source, parent, &new_name).map(|output| output.to_string_lossy().into_owned()) }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    { file_actions::move_file_no_replace(&filesystem::home()?, source, parent, &new_name).map(|output| output.to_string_lossy().into_owned()) }
}

#[cfg(target_os = "windows")]
async fn move_across_windows_volumes(
    window: tauri::Window, path: String, target_folder: String, name: String,
    directory: bool, operation_id: Option<String>, tags: Option<Vec<tag_identity_windows::TagIdentity>>,
) -> Result<cross_drive_move_windows::CrossDriveOutcome, String> {
    let profile = window.path().app_local_data_dir().map_err(|_| "Wanderer data folder is unavailable")?;
    let activity = safe_removal::activity()?;
    let transfer = cross_drive_progress::start(window, operation_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _activity = activity;
        cross_drive_move_windows::move_candidate(Path::new(&path), Path::new(&target_folder), &name,
            &profile, directory, tags.unwrap_or_default(), transfer)
    }).await.map_err(|_| "Move was interrupted. Check the destination and recovery folder.".to_owned())?
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn move_file_across_drives(
    window: tauri::Window, path: String, target_folder: String, name: String,
    operation_id: Option<String>, tags: Option<Vec<tag_identity_windows::TagIdentity>>,
) -> Result<cross_drive_move_windows::CrossDriveOutcome, String> {
    move_across_windows_volumes(window, path, target_folder, name, false, operation_id, tags).await
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn move_folder_across_drives(
    window: tauri::Window, path: String, target_folder: String, name: String,
    operation_id: Option<String>, tags: Option<Vec<tag_identity_windows::TagIdentity>>,
) -> Result<cross_drive_move_windows::CrossDriveOutcome, String> {
    move_across_windows_volumes(window, path, target_folder, name, true, operation_id, tags).await
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn linux_move_mounts_differ(path: String, target_folder: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let from = parent_folder(Path::new(&path))?;
        let to = Path::new(&target_folder);
        let from_dir = workspace_paths_linux::directory(from)?;
        let to_dir = workspace_paths_linux::directory(to)?;
        workspace_paths_linux::checked_path(&from_dir, from)?;
        workspace_paths_linux::checked_path(&to_dir, to)?;
        Ok(operation_linux_io::mount_id(&from_dir)? != operation_linux_io::mount_id(&to_dir)?)
    }).await.map_err(|_| "Could not check the move destination")?
}

#[cfg(target_os = "linux")]
async fn move_across_linux_mounts(
    window: tauri::Window, path: String, target_folder: String, name: String,
    directory: bool, operation_id: Option<String>, tags: Option<Vec<tag_identity_linux::TagIdentity>>,
) -> Result<cross_drive_move_linux::CrossDriveOutcome, String> {
    if window.label() != "main" { return Err("Use the main window to move an item".into()); }
    let activity = safe_removal::activity()?;
    let mut transfer = cross_drive_progress::start(window, operation_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _activity = activity;
        cross_drive_move_linux::move_candidate(Path::new(&path), Path::new(&target_folder), &name, directory,
            tags.unwrap_or_default(), &mut transfer)
    }).await.map_err(|_| "Move was interrupted. Check the destination and recovery folder.".to_owned())?
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn move_file_across_drives(
    window: tauri::Window, path: String, target_folder: String, name: String,
    operation_id: Option<String>, tags: Option<Vec<tag_identity_linux::TagIdentity>>,
) -> Result<cross_drive_move_linux::CrossDriveOutcome, String> {
    move_across_linux_mounts(window, path, target_folder, name, false, operation_id, tags).await
}

#[cfg(target_os = "linux")]
#[tauri::command]
async fn move_folder_across_drives(
    window: tauri::Window, path: String, target_folder: String, name: String,
    operation_id: Option<String>, tags: Option<Vec<tag_identity_linux::TagIdentity>>,
) -> Result<cross_drive_move_linux::CrossDriveOutcome, String> {
    move_across_linux_mounts(window, path, target_folder, name, true, operation_id, tags).await
}

#[tauri::command]
fn move_file(path: String, target_folder: String, new_name: Option<String>) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    let source = Path::new(&path);
    let destination = Path::new(&target_folder);
    let name = new_name.as_deref().or_else(|| source.file_name().and_then(|value| value.to_str())).ok_or("Source name is unavailable")?;
    #[cfg(target_os = "windows")]
    {
        let checked = BoundWrite::new(&[parent_folder(source)?, destination], Some(destination))?;
        let source = checked.child(0, source)?;
        return file_actions::move_file_no_replace(checked.root(), &source, &checked.folder(1), name)
            .map(|output| checked.display(&output));
    }
    #[cfg(target_os = "linux")]
    { file_actions::move_file_no_replace(&linux_write_root(&[parent_folder(source)?, destination])?, source, destination, name).map(|output| output.to_string_lossy().into_owned()) }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    { file_actions::move_file_no_replace(&filesystem::home()?, source, destination, name).map(|output| output.to_string_lossy().into_owned()) }
}

#[cfg(target_os = "windows")]
#[tauri::command]
async fn trash_file(path: String, identity: tag_identity_windows::TagIdentity) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _activity = safe_removal::activity()?;
        recycle_windows::recycle(Path::new(&path), &identity)
    })
        .await.map_err(|_| "The Recycle Bin operation could not finish")?
}

#[cfg(not(target_os = "windows"))]
#[tauri::command]
async fn trash_file(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _activity = safe_removal::activity()?;
        let root = filesystem::home()?;
        file_actions::trash_file(&root, Path::new(&path))
    }).await.map_err(|_| "The Trash operation could not finish")?
}

#[tauri::command]
fn create_folder(parent_path: String, name: String) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    if !cfg!(feature = "dev-file-writes") { return Err("New Folder is unavailable in this build".into()); }
    let path = Path::new(&parent_path);
    #[cfg(target_os = "windows")]
    {
        let checked = BoundWrite::new(&[path], None)?;
        return file_actions::create_folder_no_replace(checked.root(), &checked.folder(0), &name)
            .map(|output| checked.display(&output));
    }
    #[cfg(target_os = "linux")]
    { file_actions::create_folder_no_replace(&linux_write_root(&[path])?, path, &name).map(|output| output.to_string_lossy().into_owned()) }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    { file_actions::create_folder_no_replace(&filesystem::home()?, path, &name).map(|output| output.to_string_lossy().into_owned()) }
}

#[tauri::command]
fn copy_file(path: String, target_folder: String, new_name: String) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    if !cfg!(feature = "dev-file-writes") { return Err("Copy is unavailable in this build".into()); }
    let source = Path::new(&path);
    let destination = Path::new(&target_folder);
    #[cfg(target_os = "windows")]
    {
        let checked = BoundWrite::new(&[parent_folder(source)?, destination], None)?;
        let source = checked.child(0, source)?;
        return file_actions::copy_file_no_replace(checked.root(), &source, &checked.folder(1), &new_name)
            .map(|output| checked.display(&output));
    }
    #[cfg(target_os = "linux")]
    { file_actions::copy_file_no_replace(&linux_write_root(&[parent_folder(source)?, destination])?, source, destination, &new_name).map(|output| output.to_string_lossy().into_owned()) }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    { file_actions::copy_file_no_replace(&filesystem::home()?, source, destination, &new_name).map(|output| output.to_string_lossy().into_owned()) }
}

#[tauri::command]
fn duplicate_file(path: String) -> Result<String, String> {
    let _activity = safe_removal::activity()?;
    if !cfg!(feature = "dev-file-writes") { return Err("Duplicate is unavailable in this build".into()); }
    let source = Path::new(&path);
    let parent = source.parent().ok_or("Source folder is unavailable")?;
    let stem = source.file_stem().and_then(|name| name.to_str()).ok_or("Source name is unavailable")?;
    let suffix = source.extension().and_then(|name| name.to_str()).map(|name| format!(".{name}")).unwrap_or_default();
    #[cfg(target_os = "windows")]
    let checked = BoundWrite::new(&[parent], None)?;
    #[cfg(target_os = "windows")]
    let (root, bound_source, bound_parent) = (checked.root(), checked.child(0, source)?, checked.folder(0));
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let write_root = filesystem::home()?;
    #[cfg(target_os = "linux")]
    let write_root = linux_write_root(&[parent])?;
    #[cfg(not(target_os = "windows"))]
    let (root, bound_source, bound_parent) = (write_root.as_path(), source.to_path_buf(), parent.to_path_buf());
    for number in 1..=100 {
        let name = if number == 1 { format!("{stem} copy{suffix}") } else { format!("{stem} copy {number}{suffix}") };
        match file_actions::copy_file_no_replace(root, &bound_source, &bound_parent, &name) {
            Ok(path) => {
                #[cfg(target_os = "windows")]
                return Ok(checked.display(&path));
                #[cfg(not(target_os = "windows"))]
                return Ok(path.to_string_lossy().into_owned());
            }
            Err(error) if error == "A file or folder with that name already exists" => continue,
            Err(error) => return Err(error),
        }
    }
    Err("No available duplicate name was found".into())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
mod media_preview;

#[cfg(any(target_os = "windows", target_os = "linux"))]
mod clipboard_transfer_progress;

#[cfg(any(target_os = "windows", target_os = "linux"))]
mod transfer_conflicts;

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
async fn copy_selection_to_clipboard(window: tauri::Window, paths: Vec<String>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    return file_clipboard_windows::file_clipboard_publish(window, paths, file_clipboard_windows::Operation::Copy).await;
    #[cfg(target_os = "linux")]
    return file_clipboard_linux::file_clipboard_publish(window, paths, file_clipboard_linux::Operation::Copy).await;
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
async fn cut_selection_to_clipboard(window: tauri::Window, paths: Vec<String>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    return file_clipboard_windows::file_clipboard_publish(window, paths, file_clipboard_windows::Operation::Cut).await;
    #[cfg(target_os = "linux")]
    return file_clipboard_linux::file_clipboard_publish(window, paths, file_clipboard_linux::Operation::Cut).await;
}

#[tauri::command]
fn in_app_updates_available(window: tauri::Window) -> bool {
    if window.label() != "main" || cfg!(debug_assertions) {
        return false;
    }
    #[cfg(target_os = "linux")]
    if window.env().appimage.is_none() {
        return false;
    }
    cfg!(any(target_os = "linux", target_os = "windows"))
        && window.app_handle().config().plugins.0.get("updater")
            .and_then(|config| config.get("pubkey"))
            .and_then(|key| key.as_str())
            .is_some_and(|key| !key.trim().is_empty())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    #[cfg(target_os = "linux")]
    let builder = builder.manage(terminal::TerminalState::default())
        .manage(external_drop_linux::DropInbox::default())
        .setup(|app| {
            external_drop_linux::install(app)?;
            native_drag_out_linux::install(app)?;
            Ok(())
        })
        .manage(file_batches::BatchState::default())
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                external_drop_linux::close(window);
                window.state::<terminal::TerminalState>().close_owner(window.label());
            }
        });
    #[cfg(target_os = "windows")]
    let builder = builder.manage(selected_roots::SelectedRoots::default())
        .manage(external_drop_windows::DropInbox::default())
        .manage(file_batches::BatchState::default())
        .on_window_event(external_drop_windows::record_event);
    #[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
    let builder = builder.manage(terminal_windows::TerminalState::default())
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<terminal_windows::TerminalState>().close_owner(window.label());
            }
        });
    #[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        media_preview::read_media_preview,
        thumbnail_file, search_system_files, folder_search_windows::search_folder_tree, folder_size::folder_size, folder_size::cancel_folder_size,
        list_places, drive_places::list_storage_places, list_folder, resolve_folder_path, preview_file, pdf_preview::read_pdf_preview, browse_zip, open_file, editor_save_as_available, save_text_as, save_image_copy, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, open_folder_in_file_manager, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        move_file_across_drives, move_folder_across_drives, cross_drive_progress::cancel_cross_drive_move,
        capture_tag_item, check_tag_items, reveal_tag_item, relink_tag_item,
        file_batches::prepare_file_batch, file_batches::prepare_batch_rename_retry, file_batches::execute_file_batch, file_batches::undo_file_batch,
        open_file_with, external_drag_windows::start_external_drag,
        copy_selection_to_clipboard, cut_selection_to_clipboard, external_drop_windows::offer_clipboard_paste, external_drop_windows::offer_pane_transfer,
        external_drop_windows::prepare_external_drop, external_drop_windows::copy_external_drop, external_drop_windows::discard_external_drop,
        selected_roots::choose_read_root, selected_roots::list_selected_folder,
        open_wsl_setup_guide, open_update_release, in_app_updates_available, terminal_windows::terminal_start, terminal_windows::terminal_input, terminal_windows::terminal_resize,
        terminal_windows::terminal_take_output, terminal_windows::terminal_close,
    ]);
    #[cfg(all(target_os = "windows", not(feature = "dev-windows-terminal")))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        media_preview::read_media_preview,
        thumbnail_file, search_system_files, folder_search_windows::search_folder_tree, folder_size::folder_size, folder_size::cancel_folder_size,
        list_places, drive_places::list_storage_places, list_folder, resolve_folder_path, preview_file, pdf_preview::read_pdf_preview, browse_zip, open_file, editor_save_as_available, save_text_as, save_image_copy, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, open_folder_in_file_manager, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        move_file_across_drives, move_folder_across_drives, cross_drive_progress::cancel_cross_drive_move,
        capture_tag_item, check_tag_items, reveal_tag_item, relink_tag_item,
        file_batches::prepare_file_batch, file_batches::prepare_batch_rename_retry, file_batches::execute_file_batch, file_batches::undo_file_batch,
        open_file_with, external_drag_windows::start_external_drag,
        copy_selection_to_clipboard, cut_selection_to_clipboard, external_drop_windows::offer_clipboard_paste, external_drop_windows::offer_pane_transfer,
        external_drop_windows::prepare_external_drop, external_drop_windows::copy_external_drop, external_drop_windows::discard_external_drop,
        selected_roots::choose_read_root, selected_roots::list_selected_folder, selected_roots::release_read_root, open_update_release, in_app_updates_available,
    ]);
    #[cfg(target_os = "linux")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        thumbnail_file, media_preview::read_media_preview,
        capture_tag_item, check_tag_items, reveal_tag_item, search_system_files, reveal_system_search_item, folder_search_linux::search_folder_tree, folder_size::folder_size, folder_size::cancel_folder_size,
        desktop_open_linux::open_file_with, native_drag_out_linux::start_external_drag, appimage_desktop::create_appimage_desktop,
        copy_selection_to_clipboard, cut_selection_to_clipboard, external_drop_linux::offer_clipboard_paste, external_drop_linux::offer_pane_transfer,
        external_drop_linux::prepare_external_drop, external_drop_linux::copy_external_drop, external_drop_linux::discard_external_drop,
        operation_linux_io::linux_batch_destination, linux_move_mounts_differ, move_file_across_drives, move_folder_across_drives, cross_drive_progress::cancel_cross_drive_move,
        file_batches::prepare_file_batch, file_batches::prepare_batch_rename_retry, file_batches::execute_file_batch, file_batches::undo_file_batch,
        list_places, drive_places::list_storage_places, list_folder, resolve_folder_path, preview_file, pdf_preview::read_pdf_preview, browse_zip, desktop_open_linux::open_file, editor_save_as_available, save_text_as, save_image_copy, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, open_folder_in_file_manager, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        open_update_release, in_app_updates_available, terminal::terminal_start, terminal::terminal_input, terminal::terminal_resize,
        terminal::terminal_take_output, terminal::terminal_close,
    ]);
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, open_folder_in_file_manager, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file, open_update_release, in_app_updates_available,
    ]);
    let context = tauri::generate_context!();
    #[cfg(target_os = "linux")]
    let context = {
        let mut context = context;
        if let Some(window) = context.config_mut().app.windows.iter_mut().find(|window| window.label == "main") {
            window.drag_drop_enabled = false;
        }
        context
    };
    builder
        .run(context)
        .expect("error while running Wanderer");
}
