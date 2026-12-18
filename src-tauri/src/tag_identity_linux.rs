//! Tags are references, not filesystem permissions. Check the open object
//! against a durable volume or subvolume identity before using a saved hint.
use crate::{editor_save_as::{open_beneath, open_home}, workspace_paths_linux};
use serde::{Deserialize, Serialize};
use std::{fs::File, mem::MaybeUninit, os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Component, Path}, time::UNIX_EPOCH};

const UNAVAILABLE: &str = "The tagged item is unavailable";
const UNSUPPORTED: &str = "This filesystem or kernel does not provide a stable tag identity";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TagIdentity {
    pub path: String,
    filesystem_id: String,
    object_id: String,
    birth: String,
    is_directory: bool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join("")
}

// Linux UAPI _IOR on the supported Linux desktop architectures.
#[cfg(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm", target_arch = "riscv64"))]
fn durable_keys(file: &File) -> Result<(String, String), String> {
    let fd = file.as_raw_fd();
    let mut fs = MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::fstatfs(fd, fs.as_mut_ptr()) } != 0 { return Err(UNSUPPORTED.into()); }
    let magic = unsafe { fs.assume_init() }.f_type as u32;
    let mut uuid = [0u8; 16];
    match magic {
        0xEF53 | 0x58465342 => {
            // FS_IOC_GETFSUUID: struct fsuuid2 (length, then 16 UUID bytes).
            let mut info = [0u8; 17];
            if unsafe { libc::ioctl(fd, 0x8011_1500u32 as _, info.as_mut_ptr()) } != 0 || info[0] != 16 {
                return Err(UNSUPPORTED.into());
            }
            uuid.copy_from_slice(&info[1..]);
        }
        0x9123683E => {
            // BTRFS_IOC_FS_INFO: the FSID starts after two u64s.
            let mut info = [0u64; 128];
            if unsafe { libc::ioctl(fd, 0x8400_941fu32 as _, info.as_mut_ptr()) } != 0 {
                return Err(UNSUPPORTED.into());
            }
            uuid[..8].copy_from_slice(&info[2].to_ne_bytes());
            uuid[8..].copy_from_slice(&info[3].to_ne_bytes());
        }
        _ => return Err(UNSUPPORTED.into()),
    }
    if uuid == [0; 16] { return Err(UNSUPPORTED.into()); }

    // The opaque filesystem handle includes inode generation; on Btrfs it
    // also includes the subvolume ID. Never persist the runtime mount ID or
    // use this handle to open an item. AT_EMPTY_PATH binds it to this fd.
    #[repr(C)]
    struct Handle { len: libc::c_uint, kind: libc::c_int, bytes: [u8; 128] }
    let mut handle = Handle { len: 128, kind: 0, bytes: [0; 128] };
    let mut mount = 0i32;
    let r = unsafe { libc::syscall(libc::SYS_name_to_handle_at, fd, c"".as_ptr(),
        &mut handle as *mut Handle, &mut mount as *mut i32, libc::AT_EMPTY_PATH) };
    let len = handle.len as usize;
    if r != 0 || handle.kind <= 0 || len == 0 || len > handle.bytes.len() {
        return Err(UNSUPPORTED.into());
    }
    Ok((hex(&uuid), format!("{magic:08x}:{:08x}:{}", handle.kind, hex(&handle.bytes[..len]))))
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm", target_arch = "riscv64")))]
fn durable_keys(_: &File) -> Result<(String, String), String> { Err(UNSUPPORTED.into()) }

pub(super) fn inspect(file: &File, path: &Path) -> Result<TagIdentity, String> {
    let metadata = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !metadata.is_dir() && !(metadata.is_file() && metadata.nlink() == 1) {
        return Err("Links and special files cannot be tagged".into());
    }
    let (filesystem_id, object_id) = durable_keys(file)?;
    let birth = metadata.created().ok().and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .filter(|value| !value.is_zero()).ok_or(UNSUPPORTED)?.as_nanos().to_string();
    if workspace_paths_linux::checked_path(file, path)? != path {
        return Err(UNAVAILABLE.into());
    }
    Ok(TagIdentity {
        path: path.to_str().ok_or(UNAVAILABLE)?.into(), filesystem_id, object_id, birth,
        is_directory: metadata.is_dir(),
    })
}

fn open(path: &Path) -> Result<File, String> {
    let relative = path.strip_prefix("/").map_err(|_| UNAVAILABLE)?;
    if relative.as_os_str().is_empty() || relative.components().any(|c| !matches!(c, Component::Normal(_)))
        || !path.to_str().is_some_and(|s| s.len() <= 4096 && !s.chars().any(char::is_control))
        || ["/proc", "/sys", "/dev"].iter().any(|root| path.starts_with(*root)) {
        return Err(UNAVAILABLE.into());
    }
    let root = open_home(Path::new("/"))?;
    let handle = open_beneath(&root, relative, libc::O_PATH, 0)?;
    let meta = handle.metadata().map_err(|_| UNAVAILABLE)?;
    if !meta.is_dir() && !(meta.is_file() && meta.nlink() == 1) {
        return Err("Links and special files cannot be tagged".into());
    }
    File::open(format!("/proc/self/fd/{}", handle.as_raw_fd())).map_err(|_| UNAVAILABLE.into())
}

pub(crate) fn capture(path: &Path) -> Result<TagIdentity, String> { inspect(&open(path)?, path) }

pub(crate) fn check(identity: &TagIdentity) -> bool {
    capture(Path::new(&identity.path)).is_ok_and(|actual| &actual == identity)
}

pub(crate) fn check_image_handle(file: &File, path: &Path, identity: &TagIdentity) -> Result<(), String> {
    if identity.is_directory || inspect(file, path)? != *identity { return Err(UNAVAILABLE.into()); }
    Ok(())
}

pub(crate) fn reveal(home: &Path, identity: &TagIdentity) -> Result<(crate::filesystem::Folder, Option<String>), String> {
    let path = Path::new(&identity.path);
    let item = open(path)?;
    if inspect(&item, path)? != *identity { return Err(UNAVAILABLE.into()); }
    let parent = path.parent().ok_or(UNAVAILABLE)?;
    let folder = workspace_paths_linux::list_folder(home, parent)?;
    if !check(identity) || !folder.entries.iter().any(|entry| entry.path == identity.path &&
        entry.kind == if identity.is_directory { "folder" } else { "file" }) {
        return Err(UNAVAILABLE.into());
    }
    Ok((folder, Some(identity.path.clone())))
}
