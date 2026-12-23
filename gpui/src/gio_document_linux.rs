//! Narrow GIO ABI bridge for checked Linux document handoffs. No GTK,
//! resolver command, fallback process, or association write.
use crate::desktop_document_linux::{CheckedDocument, MimeProvider};
use libloading::Library;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::OnceLock,
};

#[path = "gio_registered_apps_linux.rs"]
pub(crate) mod registered_apps;

const UNAVAILABLE: &str = "The system GIO document opener is unavailable.";
const NO_APP: &str = "No default app is set for this file type.";

type ObjectPtr = *mut c_void;
type Guess = unsafe extern "C" fn(*const c_char, *const u8, usize, *mut c_int) -> *mut c_char;
type IsA = unsafe extern "C" fn(*const c_char, *const c_char) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);
type DefaultApp = unsafe extern "C" fn(*const c_char, c_int) -> ObjectPtr;
type Supports = unsafe extern "C" fn(ObjectPtr) -> c_int;
type FileForPath = unsafe extern "C" fn(*const c_char) -> ObjectPtr;
type Launch = unsafe extern "C" fn(ObjectPtr, *mut ListNode, ObjectPtr, *mut ObjectPtr) -> c_int;

#[repr(C)]
struct ListNode {
    data: ObjectPtr,
    next: *mut ListNode,
    previous: *mut ListNode,
}

struct Gio {
    _library: Library,
    guess: Guess,
    is_a: IsA,
    free: Free,
    unref: Free,
    default_app: DefaultApp,
    supports_files: Supports,
    supports_uris: Supports,
    file_for_path: FileForPath,
    launch: Launch,
}

fn trusted_location(candidate: &Path) -> Option<PathBuf> {
    let path = candidate.canonicalize().ok()?;
    let name = path.file_name()?.to_str()?;
    if !(name == "libgio-2.0.so.0" || name.starts_with("libgio-2.0.so.0."))
        || !["/usr/lib", "/usr/lib64", "/lib", "/lib64"]
            .iter()
            .any(|system| path.starts_with(system))
    {
        return None;
    }
    // Only the system library tree, not a PATH or a per-user library.
    // Require non-writable system ancestors and a consistent owner, also
    // supporting read-only environments where that owner is UID-mapped.
    let system = path.parent()?;
    let metadata = fs::metadata(system).ok()?;
    let owner = metadata.uid();
    let euid = unsafe { libc::geteuid() };
    if owner != 0 && owner == euid {
        return None;
    }
    let file = fs::metadata(&path).ok()?;
    if !file.is_file() || file.uid() != owner || file.mode() & 0o022 != 0 {
        return None;
    }
    for dir in system.ancestors().take_while(|dir| *dir != Path::new("/")) {
        let metadata = fs::metadata(dir).ok()?;
        if !metadata.is_dir() || metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
            return None;
        }
    }
    Some(path)
}

fn system_library() -> Option<PathBuf> {
    let multiarch = match std::env::consts::ARCH {
        "x86_64" => Some("x86_64-linux-gnu"),
        "aarch64" => Some("aarch64-linux-gnu"),
        "x86" => Some("i386-linux-gnu"),
        "arm" => Some("arm-linux-gnueabihf"),
        _ => None,
    };
    ["/usr/lib", "/usr/lib64", "/lib", "/lib64"]
        .into_iter()
        .flat_map(|root| {
            multiarch
                .map(|arch| Path::new(root).join(arch))
                .into_iter()
                .chain(std::iter::once(PathBuf::from(root)))
        })
        .find_map(|dir| trusted_location(&dir.join("libgio-2.0.so.0")))
}

impl Gio {
    fn load() -> Result<Self, String> {
        let path = system_library().ok_or(UNAVAILABLE)?;
        // Load the fixed system library by its absolute checked path. GIO
        // owns its type registration; keep this handle for process lifetime.
        let library = unsafe { Library::new(path) }.map_err(|_| UNAVAILABLE)?;
        macro_rules! symbol {
            ($name:literal, $ty:ty) => {
                *unsafe { library.get::<$ty>(concat!($name, "\0").as_bytes()) }
                    .map_err(|_| UNAVAILABLE)?
            };
        }
        Ok(Self {
            guess: symbol!("g_content_type_guess", Guess),
            is_a: symbol!("g_content_type_is_a", IsA),
            free: symbol!("g_free", Free),
            unref: symbol!("g_object_unref", Free),
            default_app: symbol!("g_app_info_get_default_for_type", DefaultApp),
            supports_files: symbol!("g_app_info_supports_files", Supports),
            supports_uris: symbol!("g_app_info_supports_uris", Supports),
            file_for_path: symbol!("g_file_new_for_path", FileForPath),
            launch: symbol!("g_app_info_launch", Launch),
            _library: library,
        })
    }

    fn get() -> Result<&'static Self, String> {
        static GIO: OnceLock<Result<Gio, String>> = OnceLock::new();
        GIO.get_or_init(Self::load).as_ref().map_err(Clone::clone)
    }

    fn document_app(&self, content_type: &str) -> Result<Ref<'_>, String> {
        let kind = CString::new(content_type).map_err(|_| "Cannot check the document type.")?;
        let app = Ref::new(unsafe { (self.default_app)(kind.as_ptr(), 0) }, self).ok_or(NO_APP)?;
        if unsafe {
            (self.supports_files)(app.as_ptr()) == 0 && (self.supports_uris)(app.as_ptr()) == 0
        } {
            return Err("The default app cannot open this file.".into());
        }
        Ok(app)
    }
}

struct Ref<'a>(NonNull<c_void>, &'a Gio);

impl<'a> Ref<'a> {
    fn new(ptr: ObjectPtr, gio: &'a Gio) -> Option<Self> {
        Some(Self(NonNull::new(ptr)?, gio))
    }
    fn as_ptr(&self) -> ObjectPtr {
        self.0.as_ptr()
    }
}

impl Drop for Ref<'_> {
    fn drop(&mut self) {
        unsafe { (self.1.unref)(self.as_ptr()) }
    }
}

impl MimeProvider for Gio {
    type ContentType = String;

    fn guess(&self, name: Option<&Path>, sample: &[u8]) -> Result<String, String> {
        let name = name
            .map(|path| CString::new(path.as_os_str().as_encoded_bytes()))
            .transpose()
            .map_err(|_| "Cannot check the document name.")?;
        let ptr = unsafe {
            (self.guess)(
                name.as_ref().map_or(ptr::null(), |name| name.as_ptr()),
                sample.as_ptr(),
                sample.len(),
                ptr::null_mut(),
            )
        };
        let ptr = NonNull::new(ptr).ok_or("Cannot check the document type.")?;
        // GIO returns an owned NUL-terminated type string (free with g_free).
        let result = unsafe { CStr::from_ptr(ptr.as_ptr()) }
            .to_str()
            .map(str::to_owned)
            .map_err(|_| "Cannot represent the document type.".into());
        unsafe { (self.free)(ptr.as_ptr().cast()) };
        result
    }

    fn is_a(&self, kind: &str, base: &str) -> Result<bool, String> {
        let kind = CString::new(kind).map_err(|_| "Cannot check the document type.")?;
        let base = CString::new(base).map_err(|_| "Cannot check the document type.")?;
        Ok(unsafe { (self.is_a)(kind.as_ptr(), base.as_ptr()) != 0 })
    }
}

pub(super) fn open(path: &Path) -> Result<(), String> {
    let gio = Gio::get()?;
    let document = CheckedDocument::prepare(path.to_path_buf(), gio)?;
    let app = gio.document_app(document.content_type())?;
    launch_document(
        gio,
        app.as_ptr(),
        &document,
        "This file cannot be passed to its default app.",
        "The default app could not open this file.",
    )
}

pub(super) fn open_preview_pdf(path: &Path, size: u64, modified: u64) -> Result<(), String> {
    let gio = Gio::get()?;
    let document = CheckedDocument::prepare_preview_pdf(path.to_path_buf(), size, modified, gio)?;
    let app = gio.document_app("application/pdf")?;
    if unsafe { (gio.supports_files)(app.as_ptr()) } == 0 {
        return Err("The default PDF app cannot open a local file.".into());
    }
    launch_document(
        gio,
        app.as_ptr(),
        &document,
        "This PDF cannot be passed to its default app.",
        "The default app could not open this PDF.",
    )
}

fn launch_document(
    gio: &Gio,
    app: ObjectPtr,
    document: &CheckedDocument,
    invalid: &'static str,
    failed: &'static str,
) -> Result<(), String> {
    let native =
        CString::new(document.path().as_os_str().as_encoded_bytes()).map_err(|_| invalid)?;
    let file = Ref::new(unsafe { (gio.file_for_path)(native.as_ptr()) }, gio).ok_or(invalid)?;
    // Hold the original and fresh rebind through the launch call. The
    // recipient later opens an ordinary path in its own process.
    let _rebound = document.verify()?;
    // One borrowed GList node, one owned GFile, and no custom launch context,
    // exactly like the legacy adapter. No user string is executable text.
    let mut files = ListNode {
        data: file.as_ptr(),
        next: ptr::null_mut(),
        previous: ptr::null_mut(),
    };
    if unsafe { (gio.launch)(app, &mut files, ptr::null_mut(), ptr::null_mut()) } == 0 {
        return Err(failed.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn does_not_load_user_owned_non_system_libraries() {
        let temp = tempfile::tempdir().unwrap();
        let fake = temp.path().join("libgio-2.0.so.0");
        fs::write(&fake, b"fixture").unwrap();
        assert!(trusted_location(&fake).is_none());
    }

    #[test]
    #[ignore = "requires the system GIO ABI; use disposable files only"]
    fn native_gio_checked_document_mime() {
        let gio = Gio::get().unwrap();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Notes With Spaces.txt");
        fs::write(&path, "inert synthetic text\n").unwrap();
        let document = CheckedDocument::prepare(path.clone(), gio).unwrap();
        assert!(gio.is_a(document.content_type(), "text/plain").unwrap());
        document.verify().unwrap();
        fs::write(&path, b"#!/bin/sh\n").unwrap();
        assert!(CheckedDocument::prepare(path, gio).is_err());
    }

    #[test]
    #[ignore = "opens only a prepared inert synthetic text file in the current system handler"]
    fn native_linux_default_open_of_inert_text_fixture() {
        let path = PathBuf::from(
            std::env::var_os("WANDERER_LINUX_OPEN_FIXTURE")
                .expect("set WANDERER_LINUX_OPEN_FIXTURE to the synthetic file"),
        );
        assert_eq!(path.extension().unwrap(), "txt");
        assert_eq!(
            fs::read_to_string(&path).unwrap().trim_end(),
            "Wanderer GIO default-open fixture."
        );
        open(&path).unwrap();
    }
}
