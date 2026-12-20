//! Read-only inventory. Activating a row uses the ordinary checked folder
//! navigation; merely being listed does not grant a read or write capability.
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct DrivePlace {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) detail: &'static str,
}

#[derive(Serialize)]
pub(crate) struct SharePlace {
    pub(crate) name: String,
    pub(crate) path: Option<String>,
    pub(crate) detail: &'static str,
}

#[derive(Default, Serialize)]
pub(crate) struct StoragePlaces {
    pub(crate) drives: Vec<DrivePlace>,
    pub(crate) shares: Vec<SharePlace>,
}

#[tauri::command]
pub(crate) async fn list_storage_places(window: tauri::Window) -> Result<StoragePlaces, String> {
    if window.label() != "main" { return Err("Use the main window to list drives and shares".into()); }
    tauri::async_runtime::spawn_blocking(scan).await.map_err(|_| "Could not list drives and shares".to_owned())?
}

#[cfg(target_os = "windows")]
fn scan() -> Result<StoragePlaces, String> {
    crate::workspace_paths_windows::listed_storage_places()
}

#[cfg(target_os = "linux")]
fn scan() -> Result<StoragePlaces, String> {
    use std::{collections::BTreeMap, fs::File, io::Read, path::{Path, PathBuf}};

    const MAX_TABLE_BYTES: u64 = 2 * 1024 * 1024;
    struct Mount {
        id: u32,
        parent: u32,
        local: bool,
        share: Option<&'static str>,
        read_only: bool,
    }
    // Inventory reads only the kernel’s mount table. It does not traverse,
    // stat, resolve symlinks on, or open any of these volumes.
    let mut table = Vec::new();
    File::open("/proc/self/mountinfo").and_then(|file|
        file.take(MAX_TABLE_BYTES + 1).read_to_end(&mut table)
    ).map_err(|_| "Could not read the mount list")?;
    if table.len() as u64 > MAX_TABLE_BYTES { return Err("The mount list is too large to read safely".into()); }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut mounts: BTreeMap<String, Option<Mount>> = BTreeMap::new();
    for bytes in table.split(|&byte| byte == b'\n') {
        // A non-Unicode source name doesn’t invalidate an otherwise useful
        // mountpoint. Non-Unicode mountpoints themselves aren't actionable.
        let line = String::from_utf8_lossy(bytes);
        let Some((mount, filesystem)) = line.split_once(" - ") else { continue; };
        let mut fields = mount.split_ascii_whitespace();
        let Some(id) = fields.next().and_then(|field| field.parse::<u32>().ok()) else { continue; };
        let Some(parent) = fields.next().and_then(|field| field.parse::<u32>().ok()) else { continue; };
        let Some(encoded_path) = fields.nth(2) else { continue; };
        let Some(options) = fields.next() else { continue; };
        let Some(path) = decode_mount_field(encoded_path) else { continue; };
        if !Path::new(&path).is_absolute() { continue; }
        let mut fs_fields = filesystem.split_ascii_whitespace();
        let (kind, source) = (fs_fields.next().unwrap_or(""), fs_fields.next().unwrap_or(""));
        let local = (source.starts_with("/dev/") && matches!(kind,
            "ext2" | "ext3" | "ext4" | "btrfs" | "xfs" | "f2fs" | "bcachefs" |
            "vfat" | "msdos" | "exfat" | "ntfs" | "ntfs3" | "fuseblk" | "iso9660" | "udf"
        )) || kind == "zfs";
        let share = match kind {
            "cifs" | "smb3" => Some("SMB mount"),
            "nfs" | "nfs4" => Some("NFS mount"),
            "sshfs" | "fuse.sshfs" => Some("SSHFS mount"),
            _ => None,
        };
        let super_options = fs_fields.next().unwrap_or("");
        let read_only = options.split(',').chain(super_options.split(',')).any(|option| option == "ro");
        // Treat stacked entries as ambiguous, not as a lower local mount.
        mounts.entry(path).and_modify(|entry| *entry = None).or_insert(Some(Mount {
            id, parent, local, share, read_only,
        }));
    }

    let mut inventory = StoragePlaces::default();
    for (path, entry) in &mounts {
        let Some(entry) = entry else { continue; };
        let candidate = Path::new(path);
        if (!entry.local && entry.share.is_none()) || candidate == Path::new("/") || home.as_deref() == Some(candidate)
            || ["/boot", "/var/lib", "/proc", "/sys", "/dev", "/snap"].iter().any(|&base| candidate.starts_with(base)) {
            continue;
        }
        // A mounted ancestor must agree with the mount's parent chain. This
        // avoids advertising a mount hidden behind another covering
        // mount that happens to use the same path or one of its parents.
        let mut current = entry;
        let mut visible = false;
        for ancestor in candidate.ancestors().skip(1) {
            let Some(cover) = ancestor.to_str().and_then(|path| mounts.get(path)) else { continue; };
            let Some(cover) = cover else { break; };
            if current.parent != cover.id { break; }
            if ancestor == Path::new("/") { visible = true; break; }
            current = cover;
        }
        if !visible { continue; }
        let name = candidate.file_name().and_then(|name| name.to_str()).unwrap_or(path).to_owned();
        if let Some(kind) = entry.share {
            let detail = if entry.read_only { "Read-only share" } else { kind };
            inventory.shares.push(SharePlace { name, path: Some(path.clone()), detail });
        } else {
            let detail = if entry.read_only { "Read-only mount" } else { "Mounted volume" };
            inventory.drives.push(DrivePlace { name, path: path.clone(), detail });
        }
    }
    Ok(inventory)
}

#[cfg(target_os = "linux")]
fn decode_mount_field(value: &str) -> Option<String> {
    let mut output = Vec::with_capacity(value.len());
    let mut bytes = value.as_bytes().iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' { output.push(byte); continue; }
        let decoded = match [bytes.next()?, bytes.next()?, bytes.next()?] {
            [b'0', b'4', b'0'] => b' ',
            [b'0', b'1', b'1'] => b'\t',
            [b'0', b'1', b'2'] => b'\n',
            [b'1', b'3', b'4'] => b'\\',
            _ => return None,
        };
        output.push(decoded);
    }
    String::from_utf8(output).ok().filter(|path| !path.contains(['\u{fffd}', '\0']))
}
