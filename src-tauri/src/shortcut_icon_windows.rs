// Updates only the current user's standard desktop link. Never resolves a link
// through the Shell, runs its target, or writes to the target executable.
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::ffi::{OsStrExt, OsStringExt},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::Manager;
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile, STGM_READ,
        },
        UI::Shell::{
            IShellLinkW, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify, SLGP_RAWPATH, ShellLink,
        },
    },
    core::{Interface, PCWSTR},
};

static UPDATE: Mutex<()> = Mutex::new(());
const MAX_LINK: u64 = 1024 * 1024;
const REPARSE_POINT: u32 = 0x400;

#[tauri::command]
pub(crate) async fn apply_desktop_shortcut_icon(
    app: tauri::AppHandle,
    color: String,
) -> Result<(), String> {
    let bytes = match color.as_str() {
        "blue" => include_bytes!("../icons/shortcut/blue.ico").as_slice(),
        "emerald" => include_bytes!("../icons/shortcut/emerald.ico").as_slice(),
        "amber" => include_bytes!("../icons/shortcut/amber.ico").as_slice(),
        "violet" => include_bytes!("../icons/shortcut/violet.ico").as_slice(),
        "rose" => include_bytes!("../icons/shortcut/rose.ico").as_slice(),
        "slate" => include_bytes!("../icons/shortcut/slate.ico").as_slice(),
        "cobalt" => include_bytes!("../icons/shortcut/cobalt.ico").as_slice(),
        "teal" => include_bytes!("../icons/shortcut/teal.ico").as_slice(),
        "copper" => include_bytes!("../icons/shortcut/copper.ico").as_slice(),
        "crimson" => include_bytes!("../icons/shortcut/crimson.ico").as_slice(),
        "olive" => include_bytes!("../icons/shortcut/olive.ico").as_slice(),
        "graphite" => include_bytes!("../icons/shortcut/graphite.ico").as_slice(),
        _ => return Err("Choose a Wanderer logo color.".into()),
    };
    let desktop = app
        .path()
        .desktop_dir()
        .map_err(|_| "Could not find your Windows desktop.")?;
    let icons = app
        .path()
        .app_data_dir()
        .map_err(|_| "Could not find Wanderer's settings folder.")?
        .join("shortcut-icons");
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = UPDATE
            .lock()
            .map_err(|_| "Could not start the shortcut update.")?;
        update_icon(&desktop, &icons, &color, bytes)
    })
    .await
    .map_err(|_| "The shortcut update did not finish.")?
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn read_plain_file(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 || meta.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn icon_file(dir: &Path, color: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let digest = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    // A different path for each revision also avoids a stale Shell icon cache.
    let path = dir.join(format!("Wanderer-{color}-{}.ico", &digest[..16]));
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = fs::remove_file(&path);
                return Err(error);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if read_plain_file(&path, bytes.len() as u64)? != bytes {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Err(error) => return Err(error),
    }
    Ok(path)
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct StagedLink(PathBuf);
impl Drop for StagedLink {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn update_icon(desktop: &Path, icons: &Path, color: &str, bytes: &[u8]) -> Result<(), String> {
    let path = desktop.join("Wanderer.lnk");
    let original = read_plain_file(&path, MAX_LINK).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "No Wanderer shortcut named Wanderer was found on your desktop.".to_owned()
        } else {
            format!("Could not read the desktop shortcut: {error}")
        }
    })?;
    let link_path = wide(&path);
    let current_exe =
        std::env::current_exe().map_err(|_| "Could not find the running Wanderer executable.")?;
    let check =
        |error: windows::core::Error| format!("Windows could not update the shortcut: {error}");
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }.map_err(check)?;
    let _apartment = Apartment;
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.map_err(check)?;
    let persist: IPersistFile = link.cast().map_err(check)?;
    unsafe { persist.Load(PCWSTR(link_path.as_ptr()), STGM_READ) }.map_err(check)?;

    let mut target = vec![0u16; 32_768];
    unsafe { link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }
        .map_err(check)?;
    let end = target.iter().position(|value| *value == 0).unwrap_or(0);
    let target = PathBuf::from(OsString::from_wide(&target[..end]));
    let same_spelling = target.as_os_str() == current_exe.as_os_str();
    // Windows shortcuts may spell the installed path with different casing.
    // Only try normalizing a path already equal aside from case, never an
    // unrelated or unresolved link target.
    let same_file_path = same_spelling
        || (target
            .as_os_str()
            .as_encoded_bytes()
            .eq_ignore_ascii_case(current_exe.as_os_str().as_encoded_bytes())
            && match (fs::canonicalize(&target), fs::canonicalize(&current_exe)) {
                (Ok(left), Ok(right)) => left.as_os_str() == right.as_os_str(),
                _ => false,
            });
    if !same_file_path {
        return Err("This desktop shortcut does not point to this copy of Wanderer.".into());
    }

    let ico = icon_file(icons, color, bytes)
        .map_err(|error| format!("Could not save the logo icon: {error}"))?;
    let ico = wide(&ico);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Could not stage the updated shortcut.")?;
    let staging_path = desktop.join(format!(
        ".wanderer-shortcut-{}-{}.lnk",
        std::process::id(),
        stamp.as_nanos()
    ));
    // Save in the same directory so relative link data keeps the same base.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging_path)
        .map_err(|error| format!("Could not stage the updated shortcut: {error}"))?;
    let staging = StagedLink(staging_path);
    let staged_path = wide(&staging.0);
    unsafe {
        link.SetIconLocation(PCWSTR(ico.as_ptr()), 0)
            .map_err(check)?;
        persist
            .Save(PCWSTR(staged_path.as_ptr()), false)
            .map_err(check)?;
    }
    drop(persist);
    drop(link);

    if read_plain_file(&path, MAX_LINK).ok().as_deref() != Some(original.as_slice()) {
        return Err("The desktop shortcut changed. Try again.".into());
    }
    fs::rename(&staging.0, &path)
        .map_err(|error| format!("Could not replace the desktop shortcut: {error}"))?;
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW,
            Some(link_path.as_ptr().cast()),
            None,
        )
    };
    Ok(())
}
