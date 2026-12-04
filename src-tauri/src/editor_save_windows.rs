//! Windows-only Save of an already-opened text revision. The original handle
//! stays exclusive from revision check through write, flush, and readback.
//! This is an in-place write, not an atomic replacement. Before any mutation,
//! an independently flushed, current-user-only recovery copy must exist.
use crate::{editor_save_as_windows::same_bound_volume_path, workspace_paths_windows::is_volume_path};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    mem::{size_of, MaybeUninit},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}},
    path::{Component, Path, PathBuf, Prefix},
    ptr::null_mut,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, INVALID_HANDLE_VALUE},
    Security::{
        AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl,
        InitializeSecurityDescriptor, IsValidSid, SetSecurityDescriptorControl,
        SetSecurityDescriptorDacl, SetSecurityDescriptorOwner, ACL, ACL_REVISION, SECURITY_ATTRIBUTES,
        SECURITY_DESCRIPTOR, SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{
        CreateFileW, FileBasicInfo, FileDispositionInfo, FileIdInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW,
        SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, CREATE_NEW, DELETE, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_BASIC_INFO, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH, FILE_GENERIC_READ,
        FILE_GENERIC_WRITE, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_TRAVERSE,
        VOLUME_NAME_DOS, VOLUME_NAME_GUID,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

const MAX_BYTES: usize = 64 * 1024;
const PERSISTENT_ACLS: u32 = 0x0000_0008;
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
static RECOVERY_NONCE: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub text: String,
    pub revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOutcome {
    /// None only when the bytes were saved but a new revision could not be acquired.
    pub revision: Option<String>,
    /// A verified original copy retained when post-save cleanup or bookkeeping failed.
    pub recovery_copy: Option<String>,
}

fn safe_component(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else { return false; };
    if name.is_empty() || name.encode_utf16().count() > 255 || (name.ends_with('.') || name.ends_with(' '))
        || name.chars().any(|c| c.is_control() || "\\/:*?\"<>|".contains(c)) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "COM¹" | "COM²" | "COM³"
        | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9" | "LPT¹" | "LPT²" | "LPT³")
}

fn held_path_matches(file: &File, path: &Path) -> Result<(), String> {
    let bound = is_volume_path(path);
    let flags = if bound { VOLUME_NAME_GUID } else { VOLUME_NAME_DOS };
    let mut output = vec![0u16; 32768];
    let len = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), output.as_mut_ptr(), output.len() as u32, flags)
    } as usize;
    if len == 0 || len >= output.len() { return Err("File identity is unavailable".into()); }
    let matches = if bound {
        same_bound_volume_path(&output[..len], path)
    } else {
        path.as_os_str().encode_wide().eq(output[..len].iter().copied())
    };
    if !matches { return Err("The file or folder path changed".into()); }
    Ok(())
}

fn basic_handle_info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION, String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err("File identity is unavailable".into());
    }
    Ok(info)
}

fn hold_parent(home: &Path, path: &Path) -> Result<Vec<File>, String> {
    let local_root = is_volume_path(home)
        || matches!(home.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_)));
    if !local_root || !home.is_absolute() {
        return Err("Save requires a checked local Windows volume".into());
    }
    let relative = path.strip_prefix(home).map_err(|_| "The file is outside the checked location")?;
    if relative.as_os_str().is_empty() || !relative.components().all(|part| matches!(part, Component::Normal(name) if safe_component(name))) {
        return Err("Choose a valid file path on the checked volume".into());
    }
    let parent = path.parent().ok_or("The file has no containing folder")?;
    let mut held = Vec::new();
    let mut current = PathBuf::new();
    for component in parent.components() {
        current.push(component.as_os_str());
        if matches!(component, Component::Prefix(_)) { continue; }
        if !matches!(component, Component::RootDir | Component::Normal(_)) {
            return Err("Invalid folder path".into());
        }
        let dir = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&current).map_err(|_| "A containing folder is unavailable or busy")?;
        let info = basic_handle_info(&dir)?;
        if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err("Save does not follow linked folders".into());
        }
        held_path_matches(&dir, &current)?;
        held.push(dir);
    }
    if held.is_empty() { return Err("A containing folder is unavailable".into()); }
    Ok(held)
}

fn check_text_type(path: &Path) -> Result<(), String> {
    let extension = path.extension().and_then(OsStr::to_str).unwrap_or_default().to_ascii_lowercase();
    if !matches!(extension.as_str(), "txt" | "md" | "csv" | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "svg" | "css" | "js" | "ts" | "tsx" | "rs" | "py" | "sh" | "log") {
        return Err("Save supports the editor’s plain-text file types only".into());
    }
    Ok(())
}

fn open_original(home: &Path, path: &Path, writing: bool) -> Result<(File, Vec<File>), String> {
    check_text_type(path)?;
    let held = hold_parent(home, path)?;
    let mut options = OpenOptions::new();
    options.read(true).write(writing).share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | if writing { FILE_FLAG_WRITE_THROUGH } else { 0 });
    // OPEN_EXISTING only. No dependent reopen, link following, or truncate.
    let file = options.open(path).map_err(|_| "The original could not be opened exclusively; it may be busy or inaccessible")?;
    let info = basic_handle_info(&file)?;
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 || info.nNumberOfLinks != 1 {
        return Err("Save requires an ordinary file with no links".into());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_ENCRYPTED != 0 {
        return Err("Save does not create recovery copies of EFS-encrypted files".into());
    }
    held_path_matches(&file, path)?;
    Ok((file, held))
}

fn validate_text(text: &str) -> Result<(), String> {
    if text.len() > MAX_BYTES { return Err("Text exceeds the 64 KB editing limit".into()); }
    if text.chars().any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) {
        return Err("Only plain text without control characters can be saved".into());
    }
    Ok(())
}

struct SourceFormat { bom: bool, crlf: bool }

fn decode_original(bytes: &[u8]) -> Result<(String, SourceFormat), String> {
    let raw = std::str::from_utf8(bytes).map_err(|_| "Only UTF-8 text can be saved")?;
    let bom = raw.starts_with('\u{feff}');
    let body = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    validate_text(body)?;
    let crlf_count = body.matches("\r\n").count();
    let cr_count = body.bytes().filter(|byte| *byte == b'\r').count();
    let lf_count = body.bytes().filter(|byte| *byte == b'\n').count();
    if cr_count != crlf_count || (crlf_count != 0 && lf_count != crlf_count) {
        return Err("Original-file Save does not normalize mixed or legacy line endings; use Save As instead".into());
    }
    Ok((body.replace("\r\n", "\n"), SourceFormat { bom, crlf: crlf_count != 0 }))
}

fn encode_edit(text: &str, format: SourceFormat) -> Result<Vec<u8>, String> {
    validate_text(text)?;
    // HTML textareas represent line breaks as LF. Preserve a consistent
    // original CRLF convention and the original UTF-8 byte-order mark.
    let normalized = text.replace("\r\n", "\n");
    if normalized.contains('\r') || normalized.starts_with('\u{feff}') {
        return Err("The edit contains unsupported raw carriage returns or a leading byte-order mark".into());
    }
    let mut encoded = Vec::new();
    if format.bom { encoded.extend_from_slice(&[0xef, 0xbb, 0xbf]); }
    if format.crlf {
        for byte in normalized.bytes() {
            if byte == b'\n' { encoded.push(b'\r'); }
            encoded.push(byte);
        }
    } else {
        encoded.extend_from_slice(normalized.as_bytes());
    }
    if encoded.len() > MAX_BYTES { return Err("Saved text exceeds 64 KB after restoring its original line endings and byte-order mark".into()); }
    Ok(encoded)
}

fn read_limited(file: &mut File) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES { return Err(io::Error::new(io::ErrorKind::InvalidData, "Text exceeds the 64 KB editing limit")); }
    Ok(bytes)
}

fn revision(file: &File, path: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut id = MaybeUninit::<FILE_ID_INFO>::zeroed();
    let mut stamps = MaybeUninit::<FILE_BASIC_INFO>::zeroed();
    unsafe {
        if GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo, id.as_mut_ptr().cast(), size_of::<FILE_ID_INFO>() as u32) == 0
            || GetFileInformationByHandleEx(file.as_raw_handle(), FileBasicInfo, stamps.as_mut_ptr().cast(), size_of::<FILE_BASIC_INFO>() as u32) == 0 {
            return Err("The original’s revision is unavailable".into());
        }
        let id = id.assume_init();
        let stamps = stamps.assume_init();
        let mut digest = Sha256::new();
        digest.update(b"wanderer-windows-text-save-v1");
        digest.update(id.VolumeSerialNumber.to_le_bytes());
        digest.update(id.FileId.Identifier);
        digest.update(stamps.CreationTime.to_le_bytes());
        // Modification stamps can be finalized only when the Win32 write
        // handle closes. Use durable file identity and exact original bytes.
        for unit in path.as_os_str().encode_wide().chain(Some(0)) { digest.update(unit.to_le_bytes()); }
        digest.update(bytes);
        use std::fmt::Write as _;
        let mut revision = String::with_capacity(64);
        for byte in digest.finalize().iter() { let _ = write!(revision, "{byte:02x}"); }
        Ok(revision)
    }
}

pub fn load(home: &Path, path: &Path) -> Result<Snapshot, String> {
    let (mut file, _held) = open_original(home, path, false)?;
    let bytes = read_limited(&mut file).map_err(|e| format!("Could not read the original: {e}"))?;
    let revision = revision(&file, path, &bytes)?;
    let (text, _format) = decode_original(&bytes)?;
    Ok(Snapshot { text, revision })
}

fn private_backup(parent: &Path, parent_handle: &File, original_name: &OsStr) -> Result<(File, PathBuf), String> {
    // A same-folder recovery copy must not inherit a broader parent ACL than
    // the original. Refuse filesystems on which a protected DACL cannot persist.
    let mut capabilities = 0u32;
    if unsafe {
        GetVolumeInformationByHandleW(parent_handle.as_raw_handle(), null_mut(), 0,
            null_mut(), null_mut(), &mut capabilities, null_mut(), 0)
    } == 0 || capabilities & PERSISTENT_ACLS == 0 {
        return Err("Save requires a volume that can protect a recovery copy; use Save As instead".into());
    }

    let mut raw_token = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) } == 0 || raw_token.is_null() {
        return Err("The recovery copy could not be protected".into());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(raw_token) };
    let mut token_size = 0u32;
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut token_size); }
    if (token_size as usize) < size_of::<TOKEN_USER>() || token_size > 4096 {
        return Err("The recovery copy could not be protected".into());
    }
    let mut token_user = vec![0usize; (token_size as usize).div_ceil(size_of::<usize>())];
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, token_user.as_mut_ptr().cast(), token_size, &mut token_size) } == 0 {
        return Err("The recovery copy could not be protected".into());
    }
    let sid = unsafe { (*token_user.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    if sid.is_null() || unsafe { IsValidSid(sid) } == 0 {
        return Err("The recovery copy could not be protected".into());
    }
    let sid_len = unsafe { GetLengthSid(sid) };
    if sid_len == 0 || sid_len > 128 { return Err("The recovery copy could not be protected".into()); }

    // ACL header + access-allowed ACE header/mask + SID, padded/aligned using u32 storage.
    let mut acl_memory = vec![0u32; (size_of::<ACL>() + 8 + sid_len as usize).div_ceil(size_of::<u32>())];
    let acl = acl_memory.as_mut_ptr().cast::<ACL>();
    let mut descriptor = MaybeUninit::<SECURITY_DESCRIPTOR>::zeroed();
    let descriptor_ptr = descriptor.as_mut_ptr().cast();
    unsafe {
        if InitializeAcl(acl, (acl_memory.len() * size_of::<u32>()) as u32, ACL_REVISION) == 0
            || AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS, sid) == 0
            || InitializeSecurityDescriptor(descriptor_ptr, SECURITY_DESCRIPTOR_REVISION) == 0
            || SetSecurityDescriptorOwner(descriptor_ptr, sid, 0) == 0
            || SetSecurityDescriptorDacl(descriptor_ptr, 1, acl, 0) == 0
            || SetSecurityDescriptorControl(descriptor_ptr, SE_DACL_PROTECTED, SE_DACL_PROTECTED) == 0 {
            return Err("The recovery copy could not be protected".into());
        }
    }
    let attrs = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor_ptr,
        bInheritHandle: 0,
    };
    let label: String = original_name.to_string_lossy().chars().take(64).collect();
    for _ in 0..12 {
        let nonce = RECOVERY_NONCE.fetch_add(1, Ordering::Relaxed);
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Recovery clock is unavailable")?.as_nanos();
        let path = parent.join(format!(".wanderer-recovery-{}-{stamp:x}-{nonce:x}-{label}.bak", std::process::id()));
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // The protected ACL applies from creation, before the original bytes
        // are written. Neither inheritance nor a pre-existing name is allowed.
        let raw = unsafe { CreateFileW(wide.as_ptr(), FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE, 0, &attrs,
            CREATE_NEW, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH, null_mut()) };
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            match io::Error::last_os_error().raw_os_error().map(|value| value as u32) {
                Some(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) => continue,
                _ => return Err("The original was not changed because a private recovery copy could not be created".into()),
            }
        }
        let file = unsafe { File::from_raw_handle(raw) };
        if held_path_matches(&file, &path).is_err() {
            let _ = discard_recovery(&file);
            return Err("The original was not changed because the recovery path changed".into());
        }
        return Ok((file, path));
    }
    Err("The original was not changed because a private recovery name was unavailable".into())
}

fn discard_recovery(file: &File) -> bool {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    unsafe {
        SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) != 0
    }
}

fn write_and_verify(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.write_all(bytes)?;
    file.set_len(bytes.len() as u64)?;
    file.sync_all()?;
    if read_limited(file)?.as_slice() != bytes {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Readback does not match the saved text"));
    }
    Ok(())
}

pub fn save(home: &Path, path: &Path, expected_revision: &str, text: &str) -> Result<SaveOutcome, String> {
    validate_text(text)?;
    if expected_revision.len() != 64 || !expected_revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Reopen the original before saving".into());
    }
    let (mut original, held) = open_original(home, path, true)?;
    let before = read_limited(&mut original).map_err(|error| format!("The original was not changed: {error}"))?;
    let current = revision(&original, path, &before)?;
    if current != expected_revision {
        return Err("The original changed on disk. Reopen it before saving, or use Save As".into());
    }
    let (_initial_text, format) = decode_original(&before)?;
    let encoded = encode_edit(text, format)?;
    if encoded == before {
        return Ok(SaveOutcome { revision: Some(current), recovery_copy: None });
    }

    let parent = path.parent().ok_or("The file has no containing folder")?;
    let name = path.file_name().ok_or("The file has no name")?;
    let parent_handle = held.last().ok_or("The file has no held containing folder")?;
    let (mut backup, recovery) = private_backup(parent, parent_handle, name)?;
    if let Err(error) = write_and_verify(&mut backup, &before) {
        return Err(if discard_recovery(&backup) {
            format!("The original was not changed: recovery copy could not be verified ({error})")
        } else {
            format!("The original was not changed. An incomplete recovery copy may remain at {}", recovery.display())
        });
    }

    if !basic_handle_info(&original).is_ok_and(|info| info.nNumberOfLinks == 1 && info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_ENCRYPTED | FILE_ATTRIBUTE_DIRECTORY) == 0) {
        return Err(format!("The original was not changed because its link or file attributes changed. Recovery copy: {}", recovery.display()));
    }

    // If the original write is interrupted or corrupt, attempt repair while
    // still holding the same exclusive handle, and always retain the backup.
    if let Err(error) = write_and_verify(&mut original, &encoded) {
        let restored = write_and_verify(&mut original, &before).is_ok();
        return Err(if restored {
            format!("Save failed ({error}); the original bytes were restored. Reopen before saving again. Recovery copy: {}", recovery.display())
        } else {
            format!("Save failed ({error}); the original may be incomplete. The previous bytes are in this recovery copy: {}", recovery.display())
        });
    }
    let next = revision(&original, path, &encoded).ok();
    let recovery_copy = if next.is_some() && discard_recovery(&backup) {
        None
    } else {
        Some(recovery.to_string_lossy().into_owned())
    };
    Ok(SaveOutcome { revision: next, recovery_copy })
}
