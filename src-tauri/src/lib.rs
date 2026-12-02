mod filesystem;
mod file_actions;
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
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            list_places,
            list_folder,
            preview_file,
            open_file,
            file_actions_available,
            rename_file,
            move_file,
            trash_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running Wanderer");
}
