//! Linux-only, explicit regular-file ZIP creation. O_TMPFILE keeps work private;
//! linkat(AT_EMPTY_PATH) publishes only a complete archive, never replacing a name.
use std::{collections::HashSet, ffi::CString, fs::File, io::{Read, Seek, Write}, os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt}, path::{Component, Path, PathBuf}};
use flate2::{write::DeflateEncoder, Compression};
use crate::zip_browser::safe_member;

const MAX_FILES: usize = 32;
const MAX_EACH: u64 = 16 * 1024 * 1024;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
const RESOLVE_NO_SYMLINKS: u64 = 0x04;
const RESOLVE_BENEATH: u64 = 0x08;

#[repr(C)]
struct OpenHow { flags: u64, mode: u64, resolve: u64 }
struct Input { name: String, bytes: Vec<u8> }
struct Written { name: String, offset: u32, crc: u32, compressed: u32, size: u32 }

fn open_beneath(home: &File, path: &Path, flags: i32) -> Result<File, String> {
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| "Invalid source path")?;
    let how = OpenHow { flags: (flags | libc::O_CLOEXEC) as u64, mode: 0, resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS };
    let fd = unsafe { libc::syscall(libc::SYS_openat2, home.as_raw_fd(), path.as_ptr(), &how, std::mem::size_of::<OpenHow>()) };
    if fd < 0 { return Err("Safe ZIP creation requires accessible files and Linux openat2".into()); }
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}
fn u16_to(file: &mut File, value: u16) -> Result<(), String> { file.write_all(&value.to_le_bytes()).map_err(|_| "ZIP write failed".into()) }
fn u32_to(file: &mut File, value: u32) -> Result<(), String> { file.write_all(&value.to_le_bytes()).map_err(|_| "ZIP write failed".into()) }
fn position(file: &mut File) -> Result<u32, String> {
    file.stream_position().ok().and_then(|value| u32::try_from(value).ok()).ok_or("ZIP exceeds classic format limits".into())
}

fn write_zip(output: &mut File, inputs: Vec<Input>) -> Result<(), String> {
    let mut written = Vec::with_capacity(inputs.len());
    for input in inputs {
        let offset = position(output)?;
        let name = input.name.as_bytes();
        let name_len = u16::try_from(name.len()).map_err(|_| "File name is too long")?;
        u32_to(output, 0x0403_4b50)?; u16_to(output, 20)?; u16_to(output, 0x0808)?; u16_to(output, 8)?;
        u16_to(output, 0)?; u16_to(output, 0)?; u32_to(output, 0)?; u32_to(output, 0)?; u32_to(output, 0)?;
        u16_to(output, name_len)?; u16_to(output, 0)?;
        output.write_all(name).map_err(|_| "ZIP write failed")?;
        let start = position(output)?;
        let mut encoder = DeflateEncoder::new(&mut *output, Compression::default());
        encoder.write_all(&input.bytes).map_err(|_| "ZIP compression failed")?;
        encoder.finish().map_err(|_| "ZIP compression failed")?;
        let compressed = position(output)?.checked_sub(start).ok_or("ZIP size is invalid")?;
        let size = u32::try_from(input.bytes.len()).map_err(|_| "File exceeds classic ZIP limits")?;
        let crc = crc32fast::hash(&input.bytes);
        u32_to(output, 0x0807_4b50)?; u32_to(output, crc)?; u32_to(output, compressed)?; u32_to(output, size)?;
        written.push(Written { name: input.name, offset, crc, compressed, size });
    }
    let directory_start = position(output)?;
    for item in &written {
        u32_to(output, 0x0201_4b50)?; u16_to(output, 0x0314)?; u16_to(output, 20)?;
        u16_to(output, 0x0808)?; u16_to(output, 8)?; u16_to(output, 0)?; u16_to(output, 0)?;
        u32_to(output, item.crc)?; u32_to(output, item.compressed)?; u32_to(output, item.size)?;
        u16_to(output, item.name.len() as u16)?; u16_to(output, 0)?; u16_to(output, 0)?;
        u16_to(output, 0)?; u16_to(output, 0)?; u32_to(output, 0o100600 << 16)?; u32_to(output, item.offset)?;
        output.write_all(item.name.as_bytes()).map_err(|_| "ZIP write failed")?;
    }
    let directory_size = position(output)?.checked_sub(directory_start).ok_or("ZIP directory is invalid")?;
    u32_to(output, 0x0605_4b50)?; u16_to(output, 0)?; u16_to(output, 0)?;
    u16_to(output, written.len() as u16)?; u16_to(output, written.len() as u16)?;
    u32_to(output, directory_size)?; u32_to(output, directory_start)?; u16_to(output, 0)?;
    output.sync_all().map_err(|_| "ZIP staging write failed")
}

pub fn create(home: &Path, paths: &[String], archive_name: &str) -> Result<PathBuf, String> {
    if paths.is_empty() || paths.len() > MAX_FILES { return Err("Choose 1 to 32 regular files".into()); }
    if !archive_name.to_ascii_lowercase().ends_with(".zip") || archive_name.contains('/') || safe_member(archive_name.as_bytes(), false)? != archive_name {
        return Err("Choose one safe .zip file name".into());
    }
    let root = CString::new(home.as_os_str().as_bytes()).map_err(|_| "Home is unavailable")?;
    let fd = unsafe { libc::open(root.as_ptr(), libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 { return Err("Home is unavailable".into()); }
    let home_handle = unsafe { File::from_raw_fd(fd) };
    let mut parent: Option<PathBuf> = None;
    let mut names = HashSet::new();
    let mut total = 0u64;
    let mut inputs = Vec::with_capacity(paths.len());
    for raw in paths {
        let requested = Path::new(raw);
        let relative = requested.strip_prefix(home).map_err(|_| "Every source must be inside Home")?;
        if relative.components().any(|part| !matches!(part, Component::Normal(_))) { return Err("Invalid source path".into()); }
        let folder = relative.parent().ok_or("Choose a regular file")?;
        if parent.as_deref().is_some_and(|previous| previous != folder) { return Err("Choose files from one folder".into()); }
        parent.get_or_insert_with(|| folder.to_path_buf());
        let name = relative.file_name().and_then(|part| part.to_str()).ok_or("Invalid file name")?;
        if name.contains('/') || safe_member(name.as_bytes(), false)? != name || !names.insert(name.to_lowercase()) { return Err("Source file names collide or are unsafe".into()); }
        if name.eq_ignore_ascii_case(archive_name) { return Err("An archive cannot include itself".into()); }
        let mut source = open_beneath(&home_handle, relative, libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW)?;
        let metadata = source.metadata().map_err(|_| "Source is unavailable")?;
        if !metadata.is_file() || metadata.len() > MAX_EACH { return Err("Choose regular files up to 16 MB each".into()); }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        source.take(MAX_EACH + 1).read_to_end(&mut bytes).map_err(|_| "Source could not be read")?;
        if bytes.len() as u64 != metadata.len() { return Err("A source changed while reading".into()) }
        total = total.checked_add(bytes.len() as u64).filter(|value| *value <= MAX_TOTAL).ok_or("Selected files exceed 64 MB")?;
        inputs.push(Input { name: name.into(), bytes });
    }
    let folder = parent.ok_or("Choose regular files")?;
    let directory = open_beneath(&home_handle, if folder.as_os_str().is_empty() { Path::new(".") } else { &folder }, libc::O_RDONLY | libc::O_DIRECTORY)?;
    // O_TMPFILE leaves no visible partial archive and has no unsafe path cleanup.
    let dot = CString::new(".").unwrap();
    let fd = unsafe { libc::openat(directory.as_raw_fd(), dot.as_ptr(), libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC, 0o600) };
    if fd < 0 { return Err("This folder does not support private ZIP staging".into()); }
    let mut stage = unsafe { File::from_raw_fd(fd) };
    write_zip(&mut stage, inputs)?;
    let empty = CString::new("").unwrap();
    let name = CString::new(archive_name).map_err(|_| "Invalid archive name")?;
    let mut linked = unsafe { libc::linkat(stage.as_raw_fd(), empty.as_ptr(), directory.as_raw_fd(), name.as_ptr(), libc::AT_EMPTY_PATH) };
    if linked < 0 && matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENOENT | libc::EPERM)) {
        // linkat(AT_EMPTY_PATH) may need CAP_DAC_READ_SEARCH. The Linux-documented
        // procfd form still links this exact held, unnamed inode and never follows
        // a frontend path. If procfs is unavailable, publication fails closed.
        let procfd = CString::new(format!("/proc/self/fd/{}", stage.as_raw_fd())).unwrap();
        linked = unsafe { libc::linkat(libc::AT_FDCWD, procfd.as_ptr(), directory.as_raw_fd(), name.as_ptr(), libc::AT_SYMLINK_FOLLOW) };
    }
    if linked < 0 {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EEXIST) => Err("An archive with that name already exists".into()),
            _ => Err("This folder cannot safely publish the staged archive".into()),
        };
    }
    let published = home.join(&folder).join(archive_name);
    directory.sync_all().map_err(|_| format!("Archive was created at {}, but directory sync failed", published.display()))?;
    Ok(published)
}
