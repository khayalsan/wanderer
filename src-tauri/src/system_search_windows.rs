//! Read-only filename search of the local Windows Search index.
use crate::{image_preview_windows::encode_base64, tag_identity_windows::{self, TagIdentity}};
use serde::Serialize;
use std::{
    collections::HashSet, ffi::OsString, io::{Read, Write},
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf}, process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering}, thread, time::{Duration, Instant},
};
use windows_sys::Win32::System::{SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW};

const LIMIT: usize = 50;
const MAX_OUTPUT: u64 = 2 * 1024 * 1024;
static ACTIVE: AtomicBool = AtomicBool::new(false);

struct SearchSlot;

impl Drop for SearchSlot {
    fn drop(&mut self) { ACTIVE.store(false, Ordering::Release); }
}

// A fixed adapter for the read-only Windows Search OLE DB provider.
// Only the search term is read from stdin. It never becomes PowerShell code,
// a command-line argument, or SQL outside the escaped LIKE string literal.
const QUERY_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$term = [Console]::In.ReadToEnd()
$term = $term.Replace("'", "''").Replace('[', '[[]').Replace('%', '[%]').Replace('_', '[_]')
$connection = $null
$command = $null
$reader = $null
try {
    $connection = [Data.OleDb.OleDbConnection]::new('Provider=Search.CollatorDSO;Extended Properties="Application=Windows"')
    $connection.Open()
    $command = $connection.CreateCommand()
    $command.CommandTimeout = 3
    $command.CommandText = "SELECT TOP 50 System.ItemUrl FROM SystemIndex WHERE SCOPE='file:' AND System.FileName LIKE '%" + $term + "%' ORDER BY System.FileName"
    $reader = $command.ExecuteReader()
    $paths = [Collections.Generic.List[string]]::new()
    while ($paths.Count -lt 50 -and $reader.Read()) {
        if ($reader.IsDBNull(0)) { continue }
        $url = ([string]$reader.GetValue(0)).Replace('\', '/')
        if ($url -match '^file:[a-z]:/') { $url = 'file:///' + $url.Substring(5) }
        if ($url.Length -gt 8192) { continue }
        $uri = $null
        if ([Uri]::TryCreate($url, [UriKind]::Absolute, [ref]$uri) -and $uri.IsFile -and -not $uri.IsUnc -and -not $uri.Host) {
            $path = $uri.LocalPath
            if ($path.Length -le 4096) { $paths.Add($path) }
        }
    }
    [Console]::Write((ConvertTo-Json -InputObject ($paths.ToArray()) -Compress))
} catch {
    exit 1
} finally {
    if ($null -ne $reader) { $reader.Dispose() }
    if ($null -ne $command) { $command.Dispose() }
    if ($null -ne $connection) { $connection.Dispose() }
}
"#;

fn powershell() -> Result<PathBuf, String> {
    let mut buffer = [0u16; 512];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() { return Err("Could not locate Windows PowerShell.".into()); }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len]))
        .join(r"WindowsPowerShell\v1.0\powershell.exe"))
}

fn indexed_paths(query: &str) -> Result<Vec<String>, String> {
    let bytes: Vec<u8> = QUERY_SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut child = Command::new(powershell()?)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(encode_base64(&bytes))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| "Could not start Windows Search.")?;
    let outcome = (|| -> Result<Vec<u8>, String> {
        child.stdin.take().ok_or("Could not send the search.")?
            .write_all(query.as_bytes()).map_err(|_| "Could not send the search.")?;
        let stdout = child.stdout.take().ok_or("Windows Search returned no response.")?;
        let reader = thread::Builder::new().name("wanderer-index-output".into()).spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(MAX_OUTPUT + 1).read_to_end(&mut bytes).map(|_| bytes)
        }).map_err(|_| "Could not read Windows Search results.")?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(status) = child.try_wait().map_err(|_| "Windows Search was interrupted.")? {
                if !status.success() { return Err("The Windows Search index is unavailable or could not run this query.".into()); }
                return reader.join().map_err(|_| "Windows Search returned no response.")?
                    .map_err(|_| "Could not read Windows Search results.".into());
            }
            if Instant::now() >= deadline { return Err("Windows Search timed out. Try a more specific name.".into()); }
            thread::sleep(Duration::from_millis(20));
        }
    })();
    if outcome.is_err() { let _ = child.kill(); let _ = child.wait(); }
    let bytes = outcome?;
    if bytes.len() as u64 > MAX_OUTPUT { return Err("Windows Search returned too much data.".into()); }
    serde_json::from_slice(&bytes).map_err(|_| "Windows Search returned an unreadable response.".into())
}

#[derive(Serialize)]
pub(crate) struct Hit {
    pub path: String,
    pub parent: String,
    pub name: String,
    pub kind: &'static str,
    pub identity: TagIdentity,
}

pub(crate) fn search(query: &str) -> Result<Vec<Hit>, String> {
    let query = query.trim();
    if !(2..=128).contains(&query.encode_utf16().count()) || query.chars().any(char::is_control) {
        return Err("Enter 2–128 characters from a file or folder name.".into());
    }
    ACTIVE.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map_err(|_| "A Windows Search query is still running.")?;
    let _slot = SearchSlot;
    let mut seen = HashSet::new();
    let hits = indexed_paths(query)?.into_iter().take(LIMIT).filter_map(|path| {
        let bytes = path.as_bytes();
        if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
            return None;
        }
        // Recheck only these candidate paths, never list or scan their folders.
        let identity = tag_identity_windows::capture(Path::new(&path)).ok()?;
        if !seen.insert(identity.path.clone()) { return None; }
        let path = Path::new(&identity.path);
        let parent = path.parent()?.to_str()?.to_owned();
        let name = path.file_name()?.to_str()?.to_owned();
        let kind = if identity.is_directory { "folder" } else { "file" };
        Some(Hit { path: identity.path.clone(), parent, name, kind, identity })
    }).collect();
    Ok(hits)
}
