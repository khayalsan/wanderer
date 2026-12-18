//! Checked original-file Save. The atomic exchange retains the displaced
//! entry until its identity and contents have been verified and synced.
use crate::{editor_save_as::open_beneath, filesystem, workspace_paths_linux as paths};
use sha2::{Digest, Sha256};
use std::{
    ffi::{CStr, CString},
    fs::{self, File, Metadata},
    io::{Read, Write},
    os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::MetadataExt}},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 64 * 1024;
const STALE: &str = "The original changed. Reopen it before saving, or use Save As.";
const UNSUPPORTED: &str = "This file cannot be safely replaced. Use Save As.";
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Snapshot { pub text: String, pub revision: String }
pub(crate) struct Outcome { pub revision: Option<String>, pub recovery_copy: Option<String> }

fn valid_text(text: &str) -> bool {
    text.len() <= LIMIT && !text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
}

struct Format { bom: bool, crlf: bool }

fn decode(bytes: &[u8]) -> Result<(String, Format), String> {
    let raw = std::str::from_utf8(bytes).map_err(|_| UNSUPPORTED)?;
    let body = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    if !valid_text(body) { return Err(UNSUPPORTED.into()); }
    let crlf = body.matches("\r\n").count();
    if body.bytes().filter(|&byte| byte == b'\r').count() != crlf
        || (crlf != 0 && body.bytes().filter(|&byte| byte == b'\n').count() != crlf) {
        return Err("Mixed or legacy line endings cannot be preserved. Use Save As.".into());
    }
    Ok((body.replace("\r\n", "\n"), Format { bom: body.len() != raw.len(), crlf: crlf != 0 }))
}

fn encode(text: &str, format: Format) -> Result<Vec<u8>, String> {
    let text = text.replace("\r\n", "\n");
    if text.contains('\r') || text.starts_with('\u{feff}') { return Err(UNSUPPORTED.into()); }
    let body = if format.crlf { text.replace('\n', "\r\n") } else { text };
    let mut bytes = if format.bom { vec![0xef, 0xbb, 0xbf] } else { Vec::new() };
    bytes.extend_from_slice(body.as_bytes());
    if bytes.len() > LIMIT { return Err("Saved text exceeds 64 KiB with its original encoding".into()); }
    Ok(bytes)
}

fn same_file(a: &Metadata, b: &Metadata) -> bool { a.dev() == b.dev() && a.ino() == b.ino() }

fn same_data(a: &Metadata, b: &Metadata) -> bool {
    same_file(a, b) && a.len() == b.len() && a.mtime() == b.mtime()
        && a.mtime_nsec() == b.mtime_nsec() && a.nlink() == b.nlink()
        && a.uid() == b.uid() && a.gid() == b.gid() && a.mode() == b.mode()
}

fn plain_metadata(file: &File, info: &Metadata) -> bool {
    info.is_file() && info.nlink() == 1 && info.uid() == unsafe { libc::geteuid() }
        && info.mode() & 0o7111 == 0
        && unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } == 0
}

fn read_stable(file: &File) -> Result<(Metadata, Vec<u8>), String> {
    let before = file.metadata().map_err(|_| STALE)?;
    if !before.is_file() || before.len() > LIMIT as u64 { return Err(UNSUPPORTED.into()); }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&*file).take(LIMIT as u64 + 1).read_to_end(&mut bytes).map_err(|_| STALE)?;
    let after = file.metadata().map_err(|_| STALE)?;
    if !same_data(&before, &after) || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec() || bytes.len() as u64 != after.len() {
        return Err(STALE.into());
    }
    Ok((after, bytes))
}

fn revision(path: &Path, meta: &Metadata, bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_bytes());
    hash.update([0]);
    hash.update(bytes);
    let mut value = format!("linux:{:x}:{:x}:{}:{}:", meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec());
    for byte in hash.finalize().iter() { let _ = write!(value, "{byte:02x}"); }
    value
}

fn fd_path(file: &File) -> PathBuf { PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())) }

fn bound_file(directory: &File, leaf: &Path, writable: bool) -> Result<File, String> {
    let held = open_beneath(directory, leaf, libc::O_PATH, 0)?;
    let info = held.metadata().map_err(|_| STALE)?;
    if !info.is_file() { return Err(UNSUPPORTED.into()); }
    fs::OpenOptions::new().read(true).write(writable).open(fd_path(&held))
        .map_err(|_| "The original could not be opened with the required permissions".into())
}

pub(crate) fn load(path: &Path) -> Result<Snapshot, String> {
    if !filesystem::text_preview_supported(path) { return Err(UNSUPPORTED.into()); }
    let file = paths::regular_file(path)?;
    let (meta, bytes) = read_stable(&file)?;
    if !plain_metadata(&file, &meta) { return Err(UNSUPPORTED.into()); }
    let token = revision(path, &meta, &bytes);
    let (text, _) = decode(&bytes)?;
    Ok(Snapshot { text, revision: token })
}

fn stage(parent: &File, parent_path: &Path) -> Result<(File, CString, PathBuf), String> {
    let clock = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Save could not start")?.as_nanos();
    for _ in 0..16 {
        let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = format!(".wanderer-save-{}-{clock:x}-{id:x}", std::process::id());
        let leaf = CString::new(name.as_str()).map_err(|_| "Save could not start")?;
        if unsafe { libc::mkdirat(parent.as_raw_fd(), leaf.as_ptr(), 0o700) } != 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::AlreadyExists { continue; }
            return Err("Could not create a private recovery folder".into());
        }
        let path = parent_path.join(&name);
        let folder = open_beneath(parent, Path::new(&name), libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
        let info = folder.metadata().map_err(|_| "Recovery folder is unavailable")?;
        if info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
            return Err("Recovery folder is not private".into());
        }
        paths::checked_path(&folder, &path)?;
        return Ok((folder, leaf, path));
    }
    Err("A private recovery folder could not be reserved".into())
}

fn exchange(left: &File, left_name: &CStr, right: &File, right_name: &CStr) -> std::io::Result<()> {
    let result = unsafe { libc::syscall(libc::SYS_renameat2,
        left.as_raw_fd(), left_name.as_ptr(), right.as_raw_fd(), right_name.as_ptr(), libc::RENAME_EXCHANGE) };
    if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

pub(crate) fn save(path: &Path, expected: &str, text: &str) -> Result<Outcome, String> {
    if !filesystem::text_preview_supported(path) { return Err(UNSUPPORTED.into()); }
    if !valid_text(text) { return Err("Save supports plain text up to 64 KiB".into()); }
    let folder_path = path.parent().ok_or(UNSUPPORTED)?;
    let leaf = Path::new(path.file_name().ok_or(UNSUPPORTED)?);
    let name = CString::new(leaf.as_os_str().as_bytes()).map_err(|_| UNSUPPORTED)?;
    let home = filesystem::home()?;
    paths::write_root(&home, &[folder_path])?;
    let parent = paths::directory(folder_path)?;
    paths::checked_path(&parent, folder_path)?;
    paths::verify_write_directory(&parent, folder_path)?;
    let original = bound_file(&parent, leaf, true)?;
    // Prevent two cooperating saves from working from the same original.
    if unsafe { libc::flock(original.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("The file is busy. Try again or use Save As.".into());
    }
    let (original_info, original_bytes) = read_stable(&original)?;
    if revision(path, &original_info, &original_bytes) != expected { return Err(STALE.into()); }
    if !plain_metadata(&original, &original_info) { return Err(UNSUPPORTED.into()); }
    let (_, format) = decode(&original_bytes)?;
    let edited = encode(text, format)?;
    if original_bytes == edited {
        return Ok(Outcome { revision: Some(expected.into()), recovery_copy: None });
    }

    let (vault, vault_name, vault_path) = stage(&parent, folder_path)?;
    // Use the original basename so the recovery copy keeps its extension.
    let mut staged = open_beneath(&vault, leaf, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600)?;
    let mut exchanged = false;
    let finish = (|| -> Result<Outcome, String> {
        let base = staged.metadata().map_err(|_| "Save staging is unavailable")?;
        if base.gid() != original_info.gid() && unsafe {
            libc::fchown(staged.as_raw_fd(), !0 as libc::uid_t, original_info.gid())
        } != 0 { return Err("The file's group cannot be preserved".into()); }
        if unsafe { libc::fchmod(staged.as_raw_fd(), (original_info.mode() & 0o777) as libc::mode_t) } != 0 {
            return Err("The file's permissions cannot be preserved".into());
        }
        staged.write_all(&edited).and_then(|_| staged.sync_all())
            .map_err(|_| "The new text could not be staged")?;
        let staged_info = staged.metadata().map_err(|_| "Save staging is unavailable")?;
        if !plain_metadata(&staged, &staged_info) || staged_info.mode() != original_info.mode()
            || staged_info.gid() != original_info.gid() { return Err(UNSUPPORTED.into()); }
        vault.sync_all().and_then(|_| parent.sync_all()).map_err(|_| "Save staging could not be synced")?;
        paths::checked_path(&parent, folder_path)?;
        paths::checked_path(&vault, &vault_path)?;
        let current = bound_file(&parent, leaf, false)?;
        let (info, contents) = read_stable(&current)?;
        if revision(path, &info, &contents) != expected || !plain_metadata(&current, &info) {
            return Err(STALE.into());
        }

        exchange(&vault, &name, &parent, &name)
            .map_err(|_| "This filesystem could not safely exchange the file. Use Save As.")?;
        exchanged = true;
        let recovery_path = vault_path.join(leaf).to_string_lossy().into_owned();
        let review = (|| -> Result<String, String> {
            let displaced = bound_file(&vault, leaf, false)?;
            let (displaced_info, bytes) = read_stable(&displaced)?;
            // Rename can itself change ctime. Check the inode, stored bytes,
            // modification time, and restorable metadata instead.
            if !same_data(&original_info, &displaced_info) || original_bytes != bytes
                || !plain_metadata(&displaced, &displaced_info) { return Err(STALE.into()); }
            let published = bound_file(&parent, leaf, false)?;
            let (new_info, new_bytes) = read_stable(&published)?;
            if !same_file(&new_info, &staged_info) || new_bytes != edited
                || !plain_metadata(&published, &new_info) { return Err(STALE.into()); }
            Ok(revision(path, &new_info, &new_bytes))
        })();
        if vault.sync_all().and_then(|_| parent.sync_all()).is_err() {
            return Err(format!("Save could not be confirmed. Displaced entry retained at {recovery_path}"));
        }
        let new_revision = match review {
            Ok(value) => value,
            Err(_) => return Err(format!("An item changed during Save. No recovery entry was removed. Check the original path and {recovery_path}")),
        };
        // The private vault's source entry matches what the user reviewed.
        // Clean up only this verified displaced entry, not any user path.
        let still_original = bound_file(&vault, leaf, false).and_then(|file| read_stable(&file))
            .is_ok_and(|(meta, bytes)| same_data(&original_info, &meta) && bytes == original_bytes);
        if !still_original || unsafe { libc::unlinkat(vault.as_raw_fd(), name.as_ptr(), 0) } != 0 {
            return Ok(Outcome { revision: Some(new_revision), recovery_copy: Some(recovery_path) });
        }
        let _ = vault.sync_all();
        if paths::checked_path(&vault, &vault_path).is_ok() {
            unsafe { libc::unlinkat(parent.as_raw_fd(), vault_name.as_ptr(), libc::AT_REMOVEDIR) };
            let _ = parent.sync_all();
        }
        Ok(Outcome { revision: Some(new_revision), recovery_copy: None })
    })();
    // Before publication the private leaf is only our staged draft. Never
    // clean up on a post-exchange failure: it might be a concurrent version.
    if !exchanged && finish.is_err() && paths::checked_path(&vault, &vault_path).is_ok() {
        unsafe { libc::unlinkat(vault.as_raw_fd(), name.as_ptr(), 0) };
        unsafe { libc::unlinkat(parent.as_raw_fd(), vault_name.as_ptr(), libc::AT_REMOVEDIR) };
    }
    finish
}
