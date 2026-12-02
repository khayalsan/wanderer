mod filesystem;
use serde::Serialize;
use std::path::Path;
use tauri_plugin_opener::OpenerExt;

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
fn open_file(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let root = filesystem::home()?;
    let file = filesystem::openable_file(&root, Path::new(&path))?;
    app.opener()
        .open_path(file.to_string_lossy(), None::<&str>)
        .map_err(|_| "The default app could not open this file".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            list_places,
            list_folder,
            preview_file,
            open_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running Wanderer");
}
