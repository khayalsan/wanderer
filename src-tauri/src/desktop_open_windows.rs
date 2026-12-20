//! Hand off an explicit Open action to the Windows shell without command text.
use std::{
    fs::{File, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows::{
    core::{PCWSTR, w},
    Win32::{
        Foundation::{E_ABORT, HWND},
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{OAIF_EXEC, OAIF_HIDE_REGISTRATION, OPENASINFO, SEE_MASK_NOASYNC, SHOpenWithDialog, SHELLEXECUTEINFOW, ShellExecuteExW},
    },
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetBinaryTypeW, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
    },
    System::SystemInformation::GetSystemDirectoryW,
};

use crate::{
    editor_save_as_windows::same_bound_volume_path,
    workspace_paths_windows::{LocalFolder, check_component, local_scope},
};

fn shell_path(path: &Path) -> Result<Vec<u16>, String> {
    let text = path.to_str().ok_or("This Windows path cannot be represented")?;
    let text = text.strip_prefix(r"\\?\").ok_or("Choose a checked local path")?;
    Ok(text.encode_utf16().chain([0]).collect())
}

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self, String> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }
            .map_err(|error| format!("The Windows shell is unavailable: {error}"))?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize() } }
}

fn canceled(error: &windows::core::Error) -> bool {
    error.code() == E_ABORT || error.code().0 as u32 == 0x8007_04c7 // ERROR_CANCELLED
}

fn shell_open(path: &[u16], directory: &[u16], verb: PCWSTR) -> Result<(), String> {
    let _apartment = Apartment::enter()?;
    let mut request = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(path.as_ptr()),
        lpDirectory: PCWSTR(directory.as_ptr()),
        nShow: 1, // SW_SHOWNORMAL
        ..Default::default()
    };
    // Keep the native Open flow, including Windows security prompts. Never
    // request elevation or supply parameters from the file name.
    match unsafe { ShellExecuteExW(&mut request) } {
        Ok(()) => Ok(()),
        Err(error) if canceled(&error) => Ok(()),
        Err(error) => Err(format!("Windows could not open this item: {error}")),
    }
}

pub(crate) fn open_folder(path: &Path) -> Result<(), String> {
    let folder = local_scope(path)?;
    let native = shell_path(folder.identity())?;
    folder.verify_drive_mapping()?;
    shell_open(&native, &native, w!("explore"))
}

// Files in these families are passed as documents, never as command text.
// Keep script, installer, shortcut and executable suffixes out of the generic
// flow. Ordinary Opens still honor the user's existing Windows associations.
fn document_extension(extension: &str) -> bool {
    matches!(extension,
        "txt" | "text" | "md" | "markdown" | "rst" | "adoc" | "log" | "rtf" |
        "pdf" | "epub" | "xps" | "oxps" |
        "doc" | "docx" | "dotx" | "xls" | "xlsx" | "xltx" | "ppt" | "pptx" | "ppsx" |
        "odt" | "ods" | "odp" | "odg" | "ott" | "ots" | "otp" |
        "pages" | "numbers" | "key" | "one" | "vsd" | "vsdx" |
        "csv" | "tsv" | "json" | "jsonl" | "xml" | "yaml" | "yml" | "toml" | "ini" |
        "cfg" | "conf" | "properties" | "gitignore" | "gitattributes" | "editorconfig" | "env" |
        "gfc" | "sqlite" | "sqlite3" | "db" | "parquet" |
        "html" | "htm" | "css" | "ts" | "tsx" | "jsx" | "c" | "cc" | "cpp" | "cxx" |
        "h" | "hpp" | "cs" | "rs" | "go" | "java" | "kt" | "swift" | "sql" | "diff" | "patch" |
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" |
        "heic" | "heif" | "avif" | "svg" | "raw" | "dng" | "nef" | "cr2" | "cr3" |
        "arw" | "psd" | "xcf" | "kra" |
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "oga" | "opus" | "wma" |
        "aif" | "aiff" | "alac" | "mid" | "midi" | "m4b" |
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "m4v" | "mpeg" | "mpg" | "wmv" |
        "m2ts" | "mts" | "flv" | "ogv" | "srt" | "vtt" | "ass" | "ssa" |
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" |
        "ttf" | "otf" | "woff" | "woff2" | "ttc" |
        "obj" | "stl" | "ply" | "gltf" | "glb" | "blend" | "dwg" | "dxf"
    )
}

fn file_extension(path: &Path) -> Option<String> {
    // Windows treats a leading dot as a potential Shell suffix too. Do not
    // mistake a file named ".cmd" for an extensionless document.
    let (_, extension) = path.file_name()?.to_str()?.rsplit_once('.')?;
    Some(extension.to_ascii_lowercase())
}

pub(crate) fn can_open_with(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|part| part.to_str()) else { return false; };
    check_component(name).is_ok() && match file_extension(path) {
        Some(extension) => document_extension(&extension),
        None => true,
    }
}

struct CheckedFile {
    _file: File,
    folder: LocalFolder,
    target: PathBuf,
}

fn checked_file(path: &Path, executable: bool) -> Result<CheckedFile, String> {
    let name = path.file_name().and_then(|part| part.to_str()).ok_or("File name is unavailable")?;
    check_component(name)?;
    let folder = local_scope(path.parent().ok_or("Choose a file in a local folder")?)?;
    let target = folder.io_path().join(name);
    // Keep the direct item and its directory chain in place through the handoff.
    let held = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | if executable { 0 } else { FILE_SHARE_WRITE })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&target).map_err(|_| "This file is unavailable, locked, or access is denied")?;
    let attributes = held.metadata().map_err(|_| "Could not read file attributes")?.file_attributes();
    if attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err("Choose a regular file, not a link or junction".into());
    }
    // Read the actual name rather than accepting a DOS short-name alias.
    // Fold only the GUID prefix, not a case-sensitive directory's spelling.
    let mut buffer = vec![0u16; 32_768];
    let len = unsafe {
        GetFinalPathNameByHandleW(held.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, VOLUME_NAME_GUID)
    } as usize;
    if len == 0 || len >= buffer.len() || !same_bound_volume_path(&buffer[..len], &target) {
        return Err("This file changed or could not be verified".into());
    }
    if !executable {
        let native: Vec<u16> = target.as_os_str().encode_wide().chain([0]).collect();
        let mut binary_kind = 0;
        if unsafe { GetBinaryTypeW(native.as_ptr(), &mut binary_kind) } != 0 {
            return Err("This is an executable, not a document".into());
        }
    }
    Ok(CheckedFile { _file: held, folder, target })
}

pub(crate) fn open_file(path: &Path) -> Result<(), String> {
    let extension = file_extension(path);
    let executable = path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !executable && !extension.as_deref().is_some_and(document_extension) {
        return Err("Wanderer cannot open this file type with another app".into());
    }
    let checked = checked_file(path, executable)?;
    let name = checked.target.file_name().ok_or("File name is unavailable")?;
    let native = shell_path(&checked.folder.identity().join(name))?;
    let cwd = shell_path(checked.folder.identity())?;
    checked.folder.verify_drive_mapping()?;
    shell_open(&native, &cwd, w!("open"))
}

pub(crate) fn open_file_with(path: &Path, owner: isize) -> Result<(), String> {
    if !can_open_with(path) {
        return Err("Choose a document, media file, or archive to open with another app".into());
    }
    let checked = checked_file(path, false)?;
    let _apartment = Apartment::enter()?;
    let name = checked.target.file_name().ok_or("File name is unavailable")?;
    let dos = shell_path(&checked.folder.identity().join(name))?;
    // Explorer's chooser rejects volume GUID paths on current Windows builds.
    // Use its drive-letter format on the running Windows drive only. Do not
    // use a mutable secondary-drive letter for a dialog with an indefinite
    // lifetime. Other volumes still get the original volume-bound attempt.
    let system_drive = on_running_windows_drive(&dos);
    let native = if system_drive {
        verify_chooser_path(&dos, &checked)?;
        checked.folder.verify_drive_mapping()?;
        dos
    } else {
        checked.target.as_os_str().encode_wide().chain([0]).collect()
    };
    let info = OPENASINFO {
        pcszFile: PCWSTR(native.as_ptr()),
        pcszClass: PCWSTR::null(),
        // A single open, never a request to register/change an association.
        oaifInFlags: OAIF_EXEC | OAIF_HIDE_REGISTRATION,
    };
    let owner = (owner != 0).then_some(HWND(owner as *mut _));
    match unsafe { SHOpenWithDialog(owner, &info) } {
        Ok(()) => Ok(()),
        Err(error) if canceled(&error) => Ok(()),
        Err(error) if !system_drive && error.code().0 as u32 == 0x8007_0057 =>
            Err("Windows could not use Open With for this volume. Choose an app in File Explorer instead.".into()),
        Err(error) => Err(format!("Windows could not open the app chooser: {error}")),
    }
}


fn on_running_windows_drive(path: &[u16]) -> bool {
    let mut directory = [0u16; 260];
    let length = unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) } as usize;
    length >= 3 && length < directory.len() && same_dos_drive(path, &directory[..length])
}

fn same_dos_drive(path: &[u16], system_directory: &[u16]) -> bool {
    fn drive(path: &[u16]) -> Option<u8> {
        let &[letter, colon, separator, ..] = path else { return None; };
        let letter = u8::try_from(letter).ok()?;
        (letter.is_ascii_alphabetic() && colon == u16::from(b':') && separator == u16::from(b'\\'))
            .then(|| letter.to_ascii_uppercase())
    }
    drive(path).is_some_and(|letter| drive(system_directory) == Some(letter))
}

fn verify_chooser_path(dos: &[u16], checked: &CheckedFile) -> Result<(), String> {
    // Verify the exact spelling we will give the Shell (without the verbatim
    // prefix), not the incoming request or a separately resolved short alias.
    let text = String::from_utf16(&dos[..dos.len() - 1]).map_err(|_| "Invalid Windows app chooser path")?;
    let alias = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&text).map_err(|_| "Windows could not verify the path for Open With")?;
    let attributes = alias.metadata().map_err(|_| "Windows could not check the app chooser target")?.file_attributes();
    if attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err("Choose a regular file, not a link or junction".into());
    }
    let mut buffer = vec![0u16; 32_768];
    let len = unsafe {
        GetFinalPathNameByHandleW(alias.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, VOLUME_NAME_GUID)
    } as usize;
    if len == 0 || len >= buffer.len() || !same_bound_volume_path(&buffer[..len], &checked.target) {
        return Err("This file changed or could not be verified for Open With".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::same_dos_drive;
    fn wide(value: &str) -> Vec<u16> { value.encode_utf16().collect() }

    #[test]
    fn chooser_drive_is_the_running_windows_drive_not_a_guess() {
        let system = wide(r"E:\Windows\System32");
        assert!(same_dos_drive(&wide(r"e:\Docsile.txt"), &system));
        for path in [r"C:\Docsile.txt", r"E:relative.txt", r"\?\E:\Docsile.txt", r"\host\shareile.txt", ""] {
            assert!(!same_dos_drive(&wide(path), &system));
        }
        assert!(!same_dos_drive(&wide(r"E:\Docsile.txt"), &[]));
    }
}
