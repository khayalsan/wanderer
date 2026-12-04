mod filesystem;
mod file_actions;
mod path_navigation;
mod zip_browser;
#[cfg(target_os = "linux")]
mod terminal;
#[cfg(target_os = "linux")]
use tauri::Manager;
#[cfg(target_os = "linux")]
mod editor_save_as;
#[cfg(target_os = "windows")]
mod editor_save_as_windows;
#[cfg(target_os = "windows")]
mod selected_roots;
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
    let root = filesystem::home()?;
    filesystem::browse(&root, Path::new(&path)).map(Into::into)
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
    path_navigation::resolve_input(&root, Path::new(&base_path), &input).map(Into::into)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    status: &'static str,
    text: Option<String>,
}

#[tauri::command]
fn preview_file(path: String) -> Result<Preview, String> {
    let root = filesystem::home()?;
    let result = filesystem::preview(&root, Path::new(&path))?;
    Ok(Preview {
        status: result.status,
        text: result.text,
    })
}

#[tauri::command]
fn browse_zip(path: String) -> Result<zip_browser::ZipListing, String> {
    let root = filesystem::home()?;
    zip_browser::browse(&root, Path::new(&path))
}

#[tauri::command]
fn editor_save_as_available() -> bool {
    cfg!(all(feature = "dev-editor-save-as", any(target_os = "linux", target_os = "windows")))
}

#[tauri::command]
fn terminal_available() -> bool {
    cfg!(all(target_os = "linux", feature = "dev-linux-terminal"))
}

#[tauri::command]
fn save_text_as(path: String, new_name: String, text: String) -> Result<String, String> {
    if !editor_save_as_available() { return Err("Text Save As requires the dev editor opt-in".into()); }
    let root = filesystem::home()?;
    #[cfg(target_os = "linux")]
    { return editor_save_as::save_as(&root, Path::new(&path), &new_name, &text); }
    #[cfg(target_os = "windows")]
    { return editor_save_as_windows::save_as(&root, Path::new(&path), &new_name, &text); }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    { let _ = (root, path, new_name, text); Err("Text Save As is unavailable on this platform".into()) }
}

#[tauri::command]
fn open_file(path: String) -> Result<(), String> {
    let root = filesystem::home()?;
    let file = filesystem::openable_file(&root, Path::new(&path))?;
    tauri_plugin_opener::open_path(file, None::<&str>)
        .map_err(|_| "The default app could not open this file".into())
}

#[tauri::command]
fn file_actions_available() -> FileActionCapabilities {
    FileActionCapabilities {
        rename_move: cfg!(any(target_os = "linux", target_os = "windows")),
        trash: cfg!(target_os = "linux"),
        new_folder: cfg!(all(feature = "dev-file-writes", any(target_os = "linux", target_os = "windows"))),
        copy: cfg!(all(feature = "dev-file-writes", any(target_os = "linux", target_os = "windows"))),
    }
}

#[tauri::command]
fn rename_file(path: String, new_name: String) -> Result<String, String> {
    let root = filesystem::home()?;
    let source = Path::new(&path);
    let parent = source.parent().ok_or("Source folder is unavailable")?;
    file_actions::move_file_no_replace(&root, source, parent, &new_name)
        .map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
fn move_file(path: String, target_folder: String) -> Result<String, String> {
    let root = filesystem::home()?;
    let source = Path::new(&path);
    let name = source.file_name().and_then(|value| value.to_str())
        .ok_or("Source name is unavailable")?;
    file_actions::move_file_no_replace(&root, source, Path::new(&target_folder), name)
        .map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
fn trash_file(path: String) -> Result<(), String> {
    let root = filesystem::home()?;
    file_actions::trash_file(&root, Path::new(&path))
}

#[tauri::command]
fn create_folder(parent_path: String, name: String) -> Result<String, String> {
    if !cfg!(feature = "dev-file-writes") { return Err("New Folder requires the dev file-write opt-in".into()); }
    let root = filesystem::home()?;
    file_actions::create_folder_no_replace(&root, Path::new(&parent_path), &name)
        .map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
fn copy_file(path: String, target_folder: String, new_name: String) -> Result<String, String> {
    if !cfg!(feature = "dev-file-writes") { return Err("Copy requires the dev file-write opt-in".into()); }
    let root = filesystem::home()?;
    file_actions::copy_file_no_replace(&root, Path::new(&path), Path::new(&target_folder), &new_name)
        .map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
fn duplicate_file(path: String) -> Result<String, String> {
    if !cfg!(feature = "dev-file-writes") { return Err("Duplicate requires the dev file-write opt-in".into()); }
    let root = filesystem::home()?;
    let source = Path::new(&path);
    let parent = source.parent().ok_or("Source folder is unavailable")?;
    let stem = source.file_stem().and_then(|name| name.to_str()).ok_or("Source name is unavailable")?;
    let suffix = source.extension().and_then(|name| name.to_str()).map(|name| format!(".{name}")).unwrap_or_default();
    for number in 1..=100 {
        let name = if number == 1 { format!("{stem} copy{suffix}") } else { format!("{stem} copy {number}{suffix}") };
        match file_actions::copy_file_no_replace(&root, source, parent, &name) {
            Ok(path) => return Ok(path.to_string_lossy().into_owned()),
            Err(error) if error == "A file or folder with that name already exists" => continue,
            Err(error) => return Err(error),
        }
    }
    Err("No available duplicate name was found".into())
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
    let builder = builder.manage(selected_roots::SelectedRoots::default()).invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, terminal_available,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        selected_roots::choose_read_root, selected_roots::list_selected_folder,
    ]);
    #[cfg(target_os = "linux")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, terminal_available,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
        terminal::terminal_start, terminal::terminal_input, terminal::terminal_resize,
        terminal::terminal_take_output, terminal::terminal_close,
    ]);
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip, open_file, editor_save_as_available, save_text_as, terminal_available,
        file_actions_available, rename_file, move_file, trash_file, create_folder, copy_file, duplicate_file,
    ]);
    builder
        .run(tauri::generate_context!())
        .expect("error while running Wanderer");
}
