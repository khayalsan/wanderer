//! Recycle ordinary items through the Windows Shell. No permanent-delete path.
use crate::{
    operation_windows_io::file_name,
    tag_identity_windows::{capture, TagIdentity},
    workspace_paths_windows::local_scope,
};
use std::{path::Path, sync::Mutex};
use windows::{
    core::PCWSTR,
    Win32::{
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED},
        UI::Shell::{
            BHID_Transfer, FOLDERID_RecycleBinFolder, ITransferSource, IShellItem, KF_FLAG_DEFAULT,
            SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN_FILESYSPATH,
            TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

static RECYCLE: Mutex<()> = Mutex::new(());

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize(); } }
}

pub(crate) fn recycle(path: &Path, reviewed: &TagIdentity) -> Result<(), String> {
    let _active = RECYCLE.try_lock().map_err(|_| "Another Recycle Bin operation is in progress")?;
    let name = file_name(path)?;
    let parent = local_scope(path.parent().ok_or("Choose a file or folder, not a drive")?)?;
    let fixed_drive: Vec<u16> = parent.drive_root().to_str().ok_or("Drive is unavailable")?
        .strip_prefix(r"\\?\").ok_or("Drive is unavailable")?.encode_utf16().chain([0]).collect();
    // Fixed local drives only. No removable, network or virtual destinations.
    if unsafe { GetDriveTypeW(fixed_drive.as_ptr()) } != 3 {
        return Err("The Recycle Bin is only available for checked local fixed drives".into());
    }
    let checked = parent.identity().join(name);
    let display = checked.to_str().and_then(|p| p.strip_prefix(r"\\?\")).ok_or("Item path is unavailable")?;
    if display.split('\\').skip(1).any(|part| part.eq_ignore_ascii_case("$Recycle.Bin") || part.eq_ignore_ascii_case("System Volume Information")) {
        return Err("Choose an item outside Windows system storage".into());
    }
    // COM objects are created and released on this blocking worker, in the
    // same STA. Balance both S_OK and S_FALSE with CoUninitialize.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }
        .map_err(|error| format!("Could not open the Recycle Bin ({error})"))?;
    let _apartment = Apartment;
    let wide: Vec<u16> = display.encode_utf16().chain([0]).collect();
    let failure = |error: windows::core::Error| format!("Windows could not recycle this item ({error})");
    let source: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>) }.map_err(failure)?;
    let filesystem_path = unsafe { source.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(failure)?;
    let parsed = unsafe { filesystem_path.to_string() };
    unsafe { CoTaskMemFree(Some(filesystem_path.0.cast())); }
    if !parsed.is_ok_and(|path| path == display) {
        return Err("Windows resolved a different item; nothing was moved".into());
    }
    let folder = unsafe { source.GetParent() }.map_err(failure)?;
    let transfer: ITransferSource = unsafe { folder.BindToHandler(None::<&IBindCtx>, &BHID_Transfer) }.map_err(failure)?;
    let bin: IShellItem = unsafe { SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None) }.map_err(failure)?;

    // Keep the ancestor chain held and revalidate the reviewed identity just
    // before handing off to the Shell. The Shell owns the final recycle call;
    // its path-based interface cannot take our file handle.
    parent.verify_drive_mapping()?;
    if &capture(&checked).map_err(|_| "The selected item changed or is unavailable")? != reviewed {
        return Err("The selected item changed. Review the selection again.".into());
    }
    // RecycleItem is distinct from RemoveItem. A failed recycle is surfaced
    // as an error; never retry with DeleteItem, RemoveItem or a filesystem delete.
    unsafe { transfer.RecycleItem(&source, &bin, TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32) }.map_err(failure)?;
    Ok(())
}
