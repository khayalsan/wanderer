// This reports local mapping records, not a live SMB handle or browsing grant.
#[tauri::command]
pub(crate) async fn inspect_windows_mapping(
    window: tauri::Window,
    drive: String,
) -> Result<String, String> {
    #[cfg(all(debug_assertions, feature = "dev-windows-mapped-shares"))]
    {
        if window.label() != "main" {
            return Err("Use the main window to inspect a mapped drive.".into());
        }
        return diagnostic::inspect(drive).await;
    }
    #[cfg(not(all(debug_assertions, feature = "dev-windows-mapped-shares")))]
    {
        let _ = (window, drive);
        Err("Mapped-drive inspection is disabled in this build.".into())
    }
}

#[cfg(all(debug_assertions, feature = "dev-windows-mapped-shares"))]
mod diagnostic {
    use std::{
        ptr::{null, null_mut},
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        NetworkManagement::{
            NetManagement::{NetApiBufferFree, NetApiBufferSize, NetUseGetInfo, USE_INFO_1},
            WNet::WNetGetConnectionW,
        },
        Storage::FileSystem::GetLogicalDrives,
    };

    const MAX_TARGET: usize = 512;
    const BUDGET: Duration = Duration::from_secs(5);
    const UNAVAILABLE: &str = "Windows did not report a supported, connected SMB share mapping.";
    const CHANGED: &str = "Windows reported different mappings for this drive. Check it again.";
    const TIMED_OUT: &str = "The mapping check timed out. Use File Explorer to browse it.";
    static BUSY: AtomicBool = AtomicBool::new(false);

    struct WorkerSlot;
    impl Drop for WorkerSlot {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Release);
        }
    }

    struct NetBuffer(*mut u8);
    impl Drop for NetBuffer {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // Only pointers allocated by NetUseGetInfo are put in this owner.
                unsafe { NetApiBufferFree(self.0.cast()) };
            }
        }
    }

    impl NetBuffer {
        fn text(&self, ptr: *const u16, capacity: u32, limit: usize) -> Option<String> {
            let start = ptr.addr().checked_sub(self.0.addr())?;
            let len = (capacity as usize).checked_sub(start)? / size_of::<u16>();
            if !ptr.is_aligned() {
                return None;
            }
            let mut units = Vec::new();
            for index in 0..len.min(limit) {
                // NetUseGetInfo reports terminated strings. Decline unexpected
                // pointers/ranges instead of guessing or scanning unbounded.
                let next = unsafe { ptr.add(index).read() };
                if next == 0 {
                    return String::from_utf16(&units).ok();
                }
                units.push(next);
            }
            None
        }
    }

    fn drive_letter(value: &str) -> Option<u8> {
        match value.as_bytes() {
            [letter @ b'A'..=b'Z', b':'] => Some(*letter),
            _ => None,
        }
    }

    fn is_simple_share(target: &str) -> bool {
        let Some(unc) = target.strip_prefix(r"\\") else { return false };
        let Some((server, share)) = unc.split_once('\\') else { return false };
        !server.is_empty() && server.len() <= 253
            && server.split('.').all(|label| {
                !label.is_empty() && label.len() <= 63
                    && label.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                    && label.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
                    && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            && !share.is_empty() && share.trim() == share && !share.ends_with('.')
            && !share.chars().any(|c| {
                c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                    | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
    }

    fn local_smb(drive: &str, drive_wide: &[u16]) -> Result<String, &'static str> {
        let mut bytes = null_mut();
        // A null server selects the local Workstation Service. Never pass a remote
        // server to this API or use a credential-bearing info level.
        let status = unsafe { NetUseGetInfo(null(), drive_wide.as_ptr(), 1, &mut bytes) };
        let buffer = NetBuffer(bytes);
        if status != 0 || bytes.is_null() || !bytes.cast::<USE_INFO_1>().is_aligned() {
            return Err(UNAVAILABLE);
        }
        let mut capacity = 0;
        if unsafe { NetApiBufferSize(bytes.cast(), &mut capacity) } != 0
            || (capacity as usize) < size_of::<USE_INFO_1>()
        {
            return Err(UNAVAILABLE);
        }
        // Level 1 documents USE_OK = 0 and USE_DISKDEV = 0. Do not consume
        // the password pointer (reserved for this information level).
        let info = unsafe { &*bytes.cast::<USE_INFO_1>() };
        if info.ui1_status != 0 || info.ui1_asg_type != 0
            || buffer.text(info.ui1_local, capacity, 3).as_deref() != Some(drive)
        {
            return Err(UNAVAILABLE);
        }
        buffer
            .text(info.ui1_remote, capacity, MAX_TARGET)
            .filter(|target| is_simple_share(target))
            .ok_or(UNAVAILABLE)
    }

    fn mapping_redirector(drive_wide: &[u16]) -> Result<String, &'static str> {
        let mut target = [0u16; MAX_TARGET];
        let mut len = target.len() as u32;
        // Read this one mapping only; never enumerate providers, open a UNC path,
        // request credentials, or call any connection/restore API.
        if unsafe { WNetGetConnectionW(drive_wide.as_ptr(), target.as_mut_ptr(), &mut len) } != 0 {
            return Err(UNAVAILABLE);
        }
        let end = target.iter().position(|unit| *unit == 0).ok_or(UNAVAILABLE)?;
        String::from_utf16(&target[..end]).map_err(|_| UNAVAILABLE)
    }

    fn check(drive: &str, letter: u8, started: Instant) -> Result<String, &'static str> {
        let deadline = || if started.elapsed() >= BUDGET { Err(TIMED_OUT) } else { Ok(()) };
        deadline()?;
        // List the local DOS device bitmask; do not query/open the drive root.
        let drive_mask = 1u32 << (letter - b'A');
        if unsafe { GetLogicalDrives() } & drive_mask == 0 {
            return Err(UNAVAILABLE);
        }
        let name = [letter as u16, b':' as u16, 0];
        let target = local_smb(drive, &name)?;
        deadline()?;
        if mapping_redirector(&name)? != target {
            return Err(CHANGED);
        }
        deadline()?;
        if local_smb(drive, &name)? != target
            || unsafe { GetLogicalDrives() } & drive_mask == 0
        {
            return Err(CHANGED);
        }
        deadline()?;
        Ok(target)
    }

    pub(super) async fn inspect(drive: String) -> Result<String, String> {
        let letter = drive_letter(&drive).ok_or("Select one mapped drive letter.")?;
        let started = Instant::now();
        BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Windows is still finishing the previous mapping check.")?;
        let slot = WorkerSlot;
        // The sole slot belongs to the worker, even if the UI stops waiting.
        // This operation cannot become an unbounded queue of provider calls.
        tauri::async_runtime::spawn_blocking(move || {
            let _slot = slot;
            check(&drive, letter, started).map_err(str::to_owned)
        })
        .await
        .map_err(|_| "Couldn’t check the Windows mapping.")?
    }
}
