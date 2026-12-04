mod filesystem;
mod file_actions;
mod path_navigation;
mod zip_browser;
#[cfg(any(target_os = "linux", all(target_os = "windows", feature = "windows-zip-extract-dev")))]
mod zip_extract_checked;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod zip_writer;
#[cfg(target_os = "windows")]
mod zip_publish_windows;
#[cfg(target_os = "linux")]
mod zip_create;
#[cfg(all(target_os = "windows", feature = "windows-zip-create-dev"))]
mod zip_create_windows;
#[cfg(target_os = "linux")]
mod zip_extract_one;
#[cfg(all(target_os = "windows", feature = "windows-zip-extract-dev"))]
mod zip_extract_one_windows;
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
fn compress_zip(paths: Vec<String>, archive_name: String) -> Result<String, String> {
    let root = filesystem::home()?;
    #[cfg(target_os = "linux")]
    { return zip_create::create(&root, &paths, &archive_name).map(|path| path.to_string_lossy().into_owned()); }
    #[cfg(all(target_os = "windows", feature = "windows-zip-create-dev"))]
    { return zip_create_windows::create(&root, &paths, &archive_name).map(|path| path.to_string_lossy().into_owned()); }
    #[cfg(not(any(target_os = "linux", all(target_os = "windows", feature = "windows-zip-create-dev"))))]
    { let _ = (root, paths, archive_name); Err("Create ZIP is unavailable on this platform or build".into()) }
}

#[tauri::command]
fn zip_create_available() -> bool {
    cfg!(target_os = "linux") || cfg!(all(target_os = "windows", feature = "windows-zip-create-dev"))
}

#[tauri::command]
fn extract_zip_member(path: String, member_name: String, output_name: String, expected_revision: Option<String>) -> Result<String, String> {
    let root = filesystem::home()?;
    #[cfg(target_os = "linux")]
    { let _ = expected_revision; return zip_extract_one::extract_as(&root, Path::new(&path), &member_name, &output_name).map(|path| path.to_string_lossy().into_owned()); }
    #[cfg(all(target_os = "windows", feature = "windows-zip-extract-dev"))]
    { return zip_extract_one_windows::extract_as(&root, Path::new(&path), &member_name, &output_name,
        expected_revision.as_deref().ok_or("Close and reopen this ZIP before extracting")?).map(|path| path.to_string_lossy().into_owned()); }
    #[cfg(not(any(target_os = "linux", all(target_os = "windows", feature = "windows-zip-extract-dev"))))]
    { let _ = (root, path, member_name, output_name, expected_revision); Err("Extract As is unavailable on this platform or build".into()) }
}

#[tauri::command]
fn zip_extract_available() -> bool {
    cfg!(target_os = "linux") || cfg!(all(target_os = "windows", feature = "windows-zip-extract-dev"))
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "linux")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_places, list_folder, resolve_folder_path, preview_file, browse_zip,
        open_file, file_actions_available, rename_file, move_file, trash_file, compress_zip, zip_create_available, extract_zip_member, zip_extract_available
    ]);
    #[cfg(not(target_os = "linux"))]
    let builder = builder
        .invoke_handler(tauri::generate_handler![
            list_places,
            list_folder,
            resolve_folder_path,
            preview_file,
            browse_zip,
            open_file,
            file_actions_available,
            rename_file,
            move_file,
            trash_file,
            compress_zip,
            zip_create_available,
            extract_zip_member,
            zip_extract_available,
        ]);
    builder.run(tauri::generate_context!())
        .expect("error while running Wanderer");
}
