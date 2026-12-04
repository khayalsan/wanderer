mod filesystem;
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
#[cfg(any(target_os = "linux", all(target_os = "windows", feature = "dev-windows-terminal")))]
use tauri::Manager;
#[cfg(target_os = "linux")]
mod editor_save_as;
#[cfg(target_os = "windows")]
mod editor_save_as_windows;
#[cfg(all(target_os = "windows", feature = "dev-editor-save-as"))]
mod editor_save_windows;
#[cfg(target_os = "windows")]
mod selected_roots;
#[cfg(target_os = "windows")]
mod workspace_paths_windows;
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
    name: &'static str,
    path: String,
}

#[tauri::command]
fn list_places() -> Result<Vec<Place>, String> {
    let root = filesystem::home()?;
    let mut places = vec![Place {
        name: "Home",
        path: root.to_string_lossy().into_owned(),
    }];
    for name in ["Desktop", "Documents", "Downloads", "Pictures", "Music"] {
        let path = root.join(name);
        if path.is_dir() && filesystem::scoped_path(&root, &path).is_ok() {
            places.push(Place {
                name,
                path: path.to_string_lossy().into_owned(),
            });
        }
    }
    Ok(places)
}

#[tauri::command]
fn list_folder(path: String) -> Result<Folder, String> {
    #[cfg(target_os = "windows")]
    { workspace_paths_windows::list_folder(Path::new(&path)).map(Into::into) }
    #[cfg(not(target_os = "windows"))]
    { filesystem::browse(&filesystem::home()?, Path::new(&path)).map(Into::into) }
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

#[tauri::command]
fn resolve_folder_path(base_path: String, input: String) -> Result<FolderLocation, String> {
    let root = filesystem::home()?;
    #[cfg(target_os = "windows")]
    { workspace_paths_windows::resolve_folder_path(&root, Path::new(&base_path), &input).map(Into::into) }
    #[cfg(not(target_os = "windows"))]
    { path_navigation::resolve_input(&root, Path::new(&base_path), &input).map(Into::into) }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    status: &'static str,
    text: Option<String>,
}

fn parent_folder(path: &Path) -> Result<&Path, String> {
    path.parent().ok_or_else(|| "This item has no parent folder".into())
}

// Windows file actions work within one checked local drive. Keep each
// needed directory held while the existing guarded backend does the work.
fn with_operation_root<T>(directories: &[&Path], operation: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    with_checked_operation_root(directories, None, operation)
}

fn with_publication_root<T>(directories: &[&Path], destination: &Path, operation: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    with_checked_operation_root(directories, Some(destination), operation)
}

fn with_checked_operation_root<T>(directories: &[&Path], publication: Option<&Path>, operation: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    #[cfg(target_os = "windows")]
    {
        let checked = directories.iter().map(|path| match publication {
            Some(destination) => workspace_paths_windows::local_scope_for_publication(path, destination),
            None => workspace_paths_windows::local_scope(path),
        })
            .collect::<Result<Vec<_>, _>>()?;
        let root = checked.first().ok_or("Choose a folder")?.drive_root();
        if checked.iter().any(|folder| folder.drive_root() != root) {
            return Err("Choose source and destination on the same local drive".into());
        }
        for folder in &checked { folder.verify_drive_mapping()?; }
        // Keep the previously supported installed-file write scope until the
        // broader Windows mutation paths are bound to the checked volume.
        if !cfg!(debug_assertions) && publication.is_some() {
            let home = filesystem::home()?;
            if checked.iter().any(|folder| !folder.identity().starts_with(&home)) {
                return Err("The installed app can only rename or move files inside Home".into());
            }
            return operation(&home);
        }
        operation(root)
    }
    #[cfg(not(target_os = "windows"))]
    { let _ = (directories, publication); operation(&filesystem::home()?) }
}

#[tauri::command]
fn preview_file(path: String) -> Result<Preview, String> {
    let path = Path::new(&path);
    with_operation_root(&[parent_folder(path)?], |root| {
        let result = filesystem::preview(root, path)?;
        Ok(Preview { status: result.status, text: result.text })
    })
}

#[tauri::command]
fn browse_zip(path: String) -> Result<zip_browser::ZipListing, String> {
    let path = Path::new(&path);
    with_operation_root(&[parent_folder(path)?], |root| zip_browser::browse(root, path))
}

#[tauri::command]
fn external_terminal_available() -> bool {
    cfg!(all(debug_assertions, feature = "dev-windows-folder-terminal", target_os = "windows"))
}

#[tauri::command]
fn open_folder_in_terminal(path: String) -> Result<(), String> {
    if !external_terminal_available() { return Err("Open in Terminal is available only in a Windows dev build".into()); }
    #[cfg(all(feature = "dev-windows-folder-terminal", target_os = "windows"))]
    {
        let path = Path::new(&path);
        return with_operation_root(&[path], |root| open_terminal_windows::open(root, path));
    }
    #[cfg(not(all(feature = "dev-windows-folder-terminal", target_os = "windows")))]
    { let _ = path; Err("Open in Terminal is unavailable on this platform or build".into()) }
}

#[tauri::command]
fn move_folder_available() -> bool {
    cfg!(all(debug_assertions, feature = "dev-file-writes", target_os = "windows"))
}

#[tauri::command]
fn move_folder(path: String, target_folder: String) -> Result<String, String> {
    if !move_folder_available() { return Err("Folder moves are available only in a Windows dev build".into()); }
    #[cfg(all(feature = "dev-file-writes", target_os = "windows"))]
    {
        let path = Path::new(&path);
        let destination = Path::new(&target_folder);
        if filesystem::home().is_ok_and(|home| path == home.as_path()) { return Err("The startup Home folder cannot be moved".into()); }
        return with_operation_root(&[parent_folder(path)?, destination], |root|
            folder_move_windows::move_folder_no_replace(root, path, destination)
                .map(|path| path.to_string_lossy().into_owned()));
    }
    #[cfg(not(all(feature = "dev-file-writes", target_os = "windows")))]
    { let _ = (path, target_folder); Err("Folder moves are unavailable on this platform or build".into()) }
}

#[tauri::command]
fn zip_create_available() -> bool {
    cfg!(all(debug_assertions, feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
fn zip_extract_available() -> bool { zip_create_available() }

#[tauri::command]
fn compress_zip(paths: Vec<String>, archive_name: String) -> Result<String, String> {
    if !zip_create_available() { return Err("Create ZIP is available only in a dev build".into()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
    { return zip_create::create(&filesystem::home()?, &paths, &archive_name).map(|path| path.to_string_lossy().into_owned()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
    {
        let first = paths.first().ok_or("Choose files to compress")?;
        let destination = parent_folder(Path::new(first))?;
        return with_publication_root(&[destination], destination, |root|
            zip_create_windows::create(root, &paths, &archive_name).map(|path| path.to_string_lossy().into_owned()));
    }
    #[cfg(not(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows"))))]
    { let _ = (paths, archive_name); Err("Create ZIP is unavailable on this platform or build".into()) }
}

#[tauri::command]
fn extract_zip_member(path: String, member_name: String, output_name: String, expected_revision: Option<String>, destination_folder: Option<String>) -> Result<String, String> {
    if !zip_extract_available() { return Err("Extract As is available only in a dev build".into()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "linux"))]
    { let _ = expected_revision; return zip_extract_one::extract_as(&filesystem::home()?, Path::new(&path), &member_name, &output_name, destination_folder.as_deref().map(Path::new)).map(|path| path.to_string_lossy().into_owned()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
    {
        let path = Path::new(&path);
        let parent = parent_folder(path)?;
        let destination = destination_folder.as_deref().map(Path::new).unwrap_or(parent);
        let revision = expected_revision.as_deref().ok_or("Close and reopen this ZIP before extracting")?;
        return with_publication_root(&[parent, destination], destination, |root|
            zip_extract_one_windows::extract_as(root, path, &member_name, &output_name, revision, Some(destination))
                .map(|path| path.to_string_lossy().into_owned()));
    }
    #[cfg(not(all(feature = "dev-zip-writes", any(target_os = "linux", target_os = "windows"))))]
    { let _ = (path, member_name, output_name, expected_revision, destination_folder); Err("Extract As is unavailable on this platform or build".into()) }
}

#[tauri::command]
fn editor_save_as_available() -> bool {
    cfg!(all(debug_assertions, feature = "dev-editor-save-as", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
fn zip_extract_all_available() -> bool {
    cfg!(all(debug_assertions, feature = "dev-zip-writes", target_os = "windows"))
}

#[tauri::command]
async fn extract_zip_all(path: String, output_folder_name: String, expected_revision: Option<String>, destination_folder: Option<String>) -> Result<String, String> {
    if !zip_extract_all_available() { return Err("Extract All is available only in a Windows dev build".into()); }
    #[cfg(all(feature = "dev-zip-writes", target_os = "windows"))]
    {
        return tauri::async_runtime::spawn_blocking(move || {
            let path = Path::new(&path);
            let parent = parent_folder(path)?;
            let destination = destination_folder.as_deref().map(Path::new).unwrap_or(parent);
            let revision = expected_revision.as_deref().ok_or("Close and reopen this ZIP before extracting")?;
            with_operation_root(&[parent, destination], |root|
                zip_extract_all_windows::extract_all(root, path, Some(destination), &output_folder_name, revision)
                    .map(|path| path.to_string_lossy().into_owned()))
        }).await.map_err(|_| "Extract All could not complete".to_owned())?;
    }
    #[cfg(not(all(feature = "dev-zip-writes", target_os = "windows")))]
    { let _ = (path, output_folder_name, expected_revision, destination_folder); Err("Extract All is unavailable on this platform or build".into()) }
}

#[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
#[tauri::command]
fn open_wsl_setup_guide() -> Result<(), String> {
    if !cfg!(debug_assertions) { return Err("Terminal setup is unavailable in this build".into()); }
    tauri_plugin_opener::open_url("https://learn.microsoft.com/windows/wsl/install", None::<&str>)
        .map_err(|_| "Could not open the WSL setup guide.".into())
}

#[tauri::command]
fn terminal_available() -> bool {
    #[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
    { return terminal_windows::available(); }
    #[cfg(not(all(target_os = "windows", feature = "dev-windows-terminal")))]
    { cfg!(all(debug_assertions, target_os = "linux", feature = "dev-linux-terminal")) }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EditorSnapshot { text: String, revision: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EditorSaveOutcome { revision: Option<String>, recovery_copy: Option<String> }

#[tauri::command]
fn editor_save_original_available() -> bool {
    cfg!(all(debug_assertions, feature = "dev-editor-save-as", target_os = "windows"))
}

#[tauri::command]
fn load_editor_snapshot(path: String) -> Result<EditorSnapshot, String> {
    if !editor_save_original_available() { return Err("Save is unavailable in this build".into()); }
    #[cfg(all(feature = "dev-editor-save-as", target_os = "windows"))]
    {
        let path = Path::new(&path);
        return with_operation_root(&[parent_folder(path)?], |root|
            editor_save_windows::load(root, path).map(|value| EditorSnapshot { text: value.text, revision: value.revision }));
    }
    #[cfg(not(all(feature = "dev-editor-save-as", target_os = "windows")))]
    { let _ = path; Err("Save is unavailable in this build".into()) }
}

#[tauri::command]
async fn save_editor_original(path: String, expected_revision: String, text: String) -> Result<EditorSaveOutcome, String> {
    if !editor_save_original_available() { return Err("Save is unavailable in this build".into()); }
    #[cfg(all(feature = "dev-editor-save-as", target_os = "windows"))]
    {
        return tauri::async_runtime::spawn_blocking(move || {
            let path = Path::new(&path);
            with_operation_root(&[parent_folder(path)?], |root|
                editor_save_windows::save(root, path, &expected_revision, &text).map(|value| EditorSaveOutcome {
                    revision: value.revision,
                    recovery_copy: value.recovery_copy,
                }))
        }).await.map_err(|_| "Save could not complete".to_owned())?;
    }
    #[cfg(not(all(feature = "dev-editor-save-as", target_os = "windows")))]
    { let _ = (path, expected_revision, text); Err("Save is unavailable in this build".into()) }
}

#[tauri::command]
fn save_text_as(path: String, new_name: String, text: String) -> Result<String, String> {
    if !editor_save_as_available() { return Err("Text Save As is available only in a dev build".into()); }
    #[cfg(target_os = "linux")]
    { return editor_save_as::save_as(&filesystem::home()?, Path::new(&path), &new_name, &text); }
    #[cfg(target_os = "windows")]
    {
        let path = Path::new(&path);
        return with_operation_root(&[parent_folder(path)?], |root| editor_save_as_windows::save_as(root, path, &new_name, &text));
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { let _ = (path, new_name, text); Err("Text Save As is unavailable on this platform".into()) }
}

#[tauri::command]
fn open_file(path: String) -> Result<(), String> {
    let path = Path::new(&path);
    with_operation_root(&[parent_folder(path)?], |root| {
        let file = filesystem::openable_file(root, path)?;
        tauri_plugin_opener::open_path(file, None::<&str>)
            .map_err(|_| "The default app could not open this file".into())
    })
}

#[tauri::command]
fn file_actions_available() -> FileActionCapabilities {
    FileActionCapabilities {
        rename_move: cfg!(any(target_os = "linux", target_os = "windows")),
        trash: cfg!(target_os = "linux"),
        new_folder: cfg!(all(debug_assertions, feature = "dev-file-writes", any(target_os = "linux", target_os = "windows"))),
        copy: cfg!(all(debug_assertions, feature = "dev-file-writes", any(target_os = "linux", target_os = "windows"))),
    }
}

#[tauri::command]
fn rename_file(path: String, new_name: String) -> Result<String, String> {
    let source = Path::new(&path);
    let parent = parent_folder(source)?;
    with_publication_root(&[parent], parent, |root| file_actions::move_file_no_replace(root, source, parent, &new_name)
        .map(|path| path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn move_file(path: String, target_folder: String) -> Result<String, String> {
    let source = Path::new(&path);
    let destination = Path::new(&target_folder);
    let name = source.file_name().and_then(|value| value.to_str()).ok_or("Source name is unavailable")?;
    with_publication_root(&[parent_folder(source)?, destination], destination, |root|
        file_actions::move_file_no_replace(root, source, destination, name).map(|path| path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn trash_file(path: String) -> Result<(), String> {
    let root = filesystem::home()?;
    file_actions::trash_file(&root, Path::new(&path))
}

#[tauri::command]
fn create_folder(parent_path: String, name: String) -> Result<String, String> {
    if !cfg!(all(debug_assertions, feature = "dev-file-writes")) { return Err("New Folder is available only in a dev build".into()); }
    let path = Path::new(&parent_path);
    with_operation_root(&[path], |root|
        file_actions::create_folder_no_replace(root, path, &name).map(|path| path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn copy_file(path: String, target_folder: String, new_name: String) -> Result<String, String> {
    if !cfg!(all(debug_assertions, feature = "dev-file-writes")) { return Err("Copy is available only in a dev build".into()); }
    let source = Path::new(&path);
    let destination = Path::new(&target_folder);
    with_operation_root(&[parent_folder(source)?, destination], |root|
        file_actions::copy_file_no_replace(root, source, destination, &new_name).map(|path| path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn duplicate_file(path: String) -> Result<String, String> {
    if !cfg!(all(debug_assertions, feature = "dev-file-writes")) { return Err("Duplicate is available only in a dev build".into()); }
    let source = Path::new(&path);
    let parent = source.parent().ok_or("Source folder is unavailable")?;
    let stem = source.file_stem().and_then(|name| name.to_str()).ok_or("Source name is unavailable")?;
    let suffix = source.extension().and_then(|name| name.to_str()).map(|name| format!(".{name}")).unwrap_or_default();
    with_operation_root(&[parent], |root| {
    for number in 1..=100 {
        let name = if number == 1 { format!("{stem} copy{suffix}") } else { format!("{stem} copy {number}{suffix}") };
        match file_actions::copy_file_no_replace(root, source, parent, &name) {
            Ok(path) => return Ok(path.to_string_lossy().into_owned()),
            Err(error) if error == "A file or folder with that name already exists" => continue,
            Err(error) => return Err(error),
        }
    }
    Err("No available duplicate name was found".into())
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "linux")]
    let builder = builder.manage(terminal::TerminalState::default())
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<terminal::TerminalState>().close_owner(window.label());
            }
        });
    #[cfg(target_os = "windows")]
    let builder = builder.manage(selected_roots::SelectedRoots::default());
    #[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
    let builder = builder.manage(terminal_windows::TerminalState::default())
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<terminal_windows::TerminalState>().close_owner(window.label());
            }
        });
    #[cfg(all(target_os = "windows", feature = "dev-windows-terminal"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        selected_roots::choose_read_root, selected_roots::list_selected_folder,
        open_wsl_setup_guide, terminal_windows::terminal_start, terminal_windows::terminal_input, terminal_windows::terminal_resize,
        terminal_windows::terminal_take_output, terminal_windows::terminal_close,
    ]);
    #[cfg(all(target_os = "windows", not(feature = "dev-windows-terminal")))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        selected_roots::choose_read_root, selected_roots::list_selected_folder, selected_roots::release_read_root,
    ]);
    #[cfg(target_os = "linux")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        terminal::terminal_start, terminal::terminal_input, terminal::terminal_resize,
        terminal::terminal_take_output, terminal::terminal_close,
    ]);
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, editor_save_original_available, load_editor_snapshot, save_editor_original, terminal_available, external_terminal_available, open_folder_in_terminal, move_folder_available, move_folder,
        zip_create_available, zip_extract_available, compress_zip, extract_zip_member, zip_extract_all_available, extract_zip_all,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
    ]);
    builder
        .run(tauri::generate_context!())
        .expect("error while running Wanderer");
}
