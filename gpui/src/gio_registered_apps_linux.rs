//! A one-time registered app choice for a checked local document. GIO owns
//! the application registry and launch; no association or command-line API.
use super::{CheckedDocument, Gio, ListNode, ObjectPtr, Ref, launch_document};
use std::{
    collections::HashSet,
    ffi::{CString, OsStr, c_char, c_int},
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::NonNull,
    sync::OnceLock,
};

const UNAVAILABLE: &str = "The system app list is unavailable.";
const NO_APPS: &str = "No registered apps can open this file.";
const APP_CHANGED: &str = "The selected app changed. Open the app list again.";
const MAX_ROWS: usize = 48;
const MAX_EXAMINED: usize = 256;
const MAX_ID_BYTES: usize = 256;
const MAX_LABEL_BYTES: usize = 512;
const MAX_PATH_BYTES: usize = 4096;

type ListApps = unsafe extern "C" fn(*const c_char) -> *mut ListNode;
type AppString = unsafe extern "C" fn(ObjectPtr) -> *const c_char;
type AppBool = unsafe extern "C" fn(ObjectPtr) -> c_int;
type AppType = unsafe extern "C" fn() -> usize;
type InstanceOf = unsafe extern "C" fn(ObjectPtr, usize) -> c_int;
type ResolveDesktop = unsafe extern "C" fn(*const c_char) -> ObjectPtr;
type FreeList = unsafe extern "C" fn(*mut ListNode, super::Free);

struct PickerAbi {
    list: ListApps,
    id: AppString,
    display_name: AppString,
    should_show: AppBool,
    desktop_type: AppType,
    instance_of: InstanceOf,
    desktop_filename: AppString,
    desktop_new: ResolveDesktop,
    free_list: FreeList,
}

impl PickerAbi {
    fn get(gio: &'static Gio) -> Result<&'static Self, String> {
        // Optional and separate from Gio::get: the existing default opener
        // must work unchanged if the registered-app ABI is incomplete.
        static ABI: OnceLock<Result<PickerAbi, String>> = OnceLock::new();
        ABI.get_or_init(|| {
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {
                    *unsafe { gio._library.get::<$ty>(concat!($name, "\0").as_bytes()) }
                        .map_err(|_| UNAVAILABLE)?
                };
            }
            Ok(Self {
                list: symbol!("g_app_info_get_all_for_type", ListApps),
                id: symbol!("g_app_info_get_id", AppString),
                display_name: symbol!("g_app_info_get_display_name", AppString),
                should_show: symbol!("g_app_info_should_show", AppBool),
                desktop_type: symbol!("g_desktop_app_info_get_type", AppType),
                instance_of: symbol!("g_type_check_instance_is_a", InstanceOf),
                desktop_filename: symbol!("g_desktop_app_info_get_filename", AppString),
                desktop_new: symbol!("g_desktop_app_info_new", ResolveDesktop),
                free_list: symbol!("g_list_free_full", FreeList),
            })
        })
        .as_ref()
        .map_err(Clone::clone)
    }

    fn apps<'a>(&'a self, content_type: &str, gio: &'a Gio) -> Result<AppList<'a>, String> {
        let kind = CString::new(content_type).map_err(|_| UNAVAILABLE)?;
        Ok(AppList {
            head: unsafe { (self.list)(kind.as_ptr()) },
            abi: self,
            gio,
        })
    }

    fn id_for(&self, gio: &Gio, app: NonNull<std::ffi::c_void>) -> Option<String> {
        let ptr = app.as_ptr();
        if unsafe {
            (self.instance_of)(ptr, (self.desktop_type)()) == 0
                || (self.should_show)(ptr) == 0
                || ((gio.supports_files)(ptr) == 0 && (gio.supports_uris)(ptr) == 0)
        } {
            return None;
        }
        let id = read_c_bytes(unsafe { (self.id)(ptr) }, MAX_ID_BYTES)?;
        let id = std::str::from_utf8(&id).ok()?;
        (id.strip_suffix(".desktop")
            .is_some_and(|stem| !stem.is_empty())
            && !id.contains(['/', '\\'])
            && !id.chars().any(unsafe_display))
        .then(|| id.to_owned())
    }

    fn definition_for(&self, app: NonNull<std::ffi::c_void>) -> Option<DesktopDefinition> {
        // Call only on a live instance checked by id_for above.
        let raw_path = read_c_bytes(
            unsafe { (self.desktop_filename)(app.as_ptr()) },
            MAX_PATH_BYTES,
        )?;
        DesktopDefinition::read(Path::new(OsStr::from_bytes(&raw_path)))
    }

    fn display_label(&self, app: &Ref<'_>, fallback: &str) -> String {
        read_c_bytes(
            unsafe { (self.display_name)(app.as_ptr()) },
            MAX_LABEL_BYTES,
        )
        .and_then(clean_display_name)
        .unwrap_or_else(|| fallback.to_owned())
    }

    fn resolve<'a>(&self, choice: &AppToken, gio: &'a Gio) -> Option<Ref<'a>> {
        // Reacquire only a registry ID already in the GIO catalog. Never
        // construct a GDesktopAppInfo from a file path or launch custom text.
        let id = CString::new(choice.id.as_str()).ok()?;
        if DesktopDefinition::read(&choice.definition.registered).as_ref()
            != Some(&choice.definition)
        {
            return None;
        }
        let app = Ref::new(unsafe { (self.desktop_new)(id.as_ptr()) }, gio)?;
        if self.id_for(gio, app.0).as_deref() != Some(id.to_str().ok()?)
            || self.definition_for(app.0).as_ref() != Some(&choice.definition)
        {
            return None;
        }
        Some(app)
    }
}

struct AppList<'a> {
    head: *mut ListNode,
    abi: &'a PickerAbi,
    gio: &'a Gio,
}

impl Drop for AppList<'_> {
    fn drop(&mut self) {
        // Both the entire list and each GAppInfo are transferred to the
        // caller; free even after selecting a bounded prefix of candidates.
        unsafe { (self.abi.free_list)(self.head, self.gio.unref) };
    }
}

impl AppList<'_> {
    fn candidates(&self) -> impl Iterator<Item = NonNull<std::ffi::c_void>> {
        std::iter::successors(NonNull::new(self.head), |node| {
            NonNull::new(unsafe { node.as_ref().next })
        })
        .take(MAX_EXAMINED + 1)
        .map(|node| {
            // GLib owns the list nodes; retain its ownership until done
            // visiting the objects. Unexpected null entries fail closed.
            NonNull::new(unsafe { node.as_ref().data })
        })
        .map_while(std::convert::identity)
    }
}

fn read_c_bytes(value: *const c_char, max: usize) -> Option<Vec<u8>> {
    if value.is_null() {
        return None;
    }
    // These GIO accessors return borrowed NUL-terminated strings on live
    // objects. Cap the scan and copy; retain neither pointer nor GObject.
    let len = unsafe { libc::strnlen(value, max + 1) };
    (len <= max).then(|| unsafe { std::slice::from_raw_parts(value.cast(), len).to_vec() })
}

fn unsafe_display(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}'
        )
}

fn clean_display_name(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    let text: String = text
        .chars()
        .map(|c| if unsafe_display(c) { ' ' } else { c })
        .collect();
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!clean.is_empty()).then_some(clean)
}

#[derive(PartialEq, Eq)]
struct DesktopDefinition {
    registered: PathBuf,
    resolved: PathBuf,
    device: u64,
    inode: u64,
    mode: u32,
    owner: u32,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl DesktopDefinition {
    fn read(registered: &Path) -> Option<Self> {
        if !registered.is_absolute()
            || registered.extension() != Some(OsStr::new("desktop"))
            || ["/proc", "/sys", "/dev"]
                .iter()
                .any(|root| registered.starts_with(root))
        {
            return None;
        }
        // Only an entry already returned by the system registry. Its
        // registered and final path both matter, but a symlink here is normal
        // (e.g. app exports); this policy is not used for the input document.
        let resolved = registered.canonicalize().ok()?;
        if ["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| resolved.starts_with(root))
        {
            return None;
        }
        let meta = fs::metadata(&resolved).ok()?;
        let rebound = fs::metadata(registered).ok()?;
        if !meta.is_file()
            || !rebound.is_file()
            || (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
                != (
                    rebound.dev(),
                    rebound.ino(),
                    rebound.ctime(),
                    rebound.ctime_nsec(),
                )
        {
            return None;
        }
        Some(Self {
            registered: registered.to_owned(),
            resolved,
            device: meta.dev(),
            inode: meta.ino(),
            mode: meta.mode(),
            owner: meta.uid(),
            length: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

struct AppToken {
    id: String,
    definition: DesktopDefinition,
}

/// Display-only metadata. The private token cannot be reconstructed from
/// labels or ID text and is usable only through its original review.
pub struct LinuxAppChoice {
    token: AppToken,
    name: String,
}

impl LinuxAppChoice {
    pub fn id(&self) -> &str {
        &self.token.id
    }

    pub fn display_name(&self) -> &str {
        &self.name
    }
}

/// One document checked on a worker, retained for an explicit per-use
/// decision. Drop to cancel, and never persist or replay this review.
#[must_use = "keep the review until explicit confirmation, or drop it to cancel"]
pub struct LinuxOpenWithReview {
    document: CheckedDocument,
    choices: Vec<LinuxAppChoice>,
    limited: bool,
}

impl LinuxOpenWithReview {
    pub fn choices(&self) -> &[LinuxAppChoice] {
        &self.choices
    }

    pub fn document_path(&self) -> &Path {
        self.document.path()
    }

    /// The bounded projection can omit some system catalog rows.
    pub fn limited(&self) -> bool {
        self.limited
    }

    /// Consume one review after the originating UI confirms one displayed
    /// choice. A failed handoff needs a new review; no fallback is attempted.
    pub fn open(self, index: usize) -> Result<(), String> {
        let token = &self.choices.get(index).ok_or(APP_CHANGED)?.token;
        let gio = Gio::get()?;
        let abi = PickerAbi::get(gio)?;
        let list = abi.apps(self.document.content_type(), gio)?;
        if !list.candidates().take(MAX_EXAMINED).any(|app| {
            abi.id_for(gio, app).as_deref() == Some(token.id.as_str())
                && abi.definition_for(app).as_ref() == Some(&token.definition)
        }) {
            return Err(APP_CHANGED.into());
        }
        let app = abi.resolve(token, gio).ok_or(APP_CHANGED)?;
        launch_document(
            gio,
            app.as_ptr(),
            &self.document,
            "This file cannot be passed to the selected app.",
            "The selected app could not open this file.",
        )
    }
}

/// Read the installed app registry for an already-selected local document.
/// This is a bounded worker call and does not launch anything.
pub fn review_linux_open_with(path: &Path) -> Result<LinuxOpenWithReview, String> {
    let gio = Gio::get()?;
    let abi = PickerAbi::get(gio)?;
    let document = CheckedDocument::prepare(path.to_path_buf(), gio)?;
    let list = abi.apps(document.content_type(), gio)?;
    let mut ids = HashSet::new();
    let mut choices = Vec::new();
    let mut limited = false;
    for (scanned, app) in list.candidates().enumerate() {
        if scanned == MAX_EXAMINED || choices.len() == MAX_ROWS {
            limited = true;
            break;
        }
        let Some(id) = abi.id_for(gio, app) else {
            continue;
        };
        if ids.contains(&id) {
            continue;
        }
        let Some(definition) = abi.definition_for(app) else {
            continue;
        };
        let token = AppToken { id, definition };
        let Some(fresh) = abi.resolve(&token, gio) else {
            continue;
        };
        let name = abi.display_label(&fresh, &token.id);
        ids.insert(token.id.clone());
        choices.push(LinuxAppChoice { token, name });
    }
    document.verify()?;
    if choices.is_empty() {
        return Err(NO_APPS.into());
    }
    Ok(LinuxOpenWithReview {
        document,
        choices,
        limited,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Duration};

    #[test]
    fn app_labels_are_bounded_single_line_display_data() {
        assert_eq!(
            clean_display_name("  Writer\r\n\u{202e} Text   Editor".as_bytes().to_vec()),
            Some("Writer Text Editor".into())
        );
        assert!(clean_display_name(b"\0\r\n\t ".to_vec()).is_none());
        assert!(clean_display_name(vec![0xff]).is_none());
        let oversized = CString::new(vec![b'x'; MAX_LABEL_BYTES + 1]).unwrap();
        assert!(read_c_bytes(oversized.as_ptr(), MAX_LABEL_BYTES).is_none());
    }

    #[test]
    fn desktop_registration_stamp_not_just_the_installed_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stable.desktop");
        fs::write(&path, b"Same length metadata").unwrap();
        let initial = DesktopDefinition::read(&path).unwrap();
        let replacement = dir.path().join("replacement.desktop");
        fs::write(&replacement, b"Same length metadata").unwrap();
        fs::rename(replacement, &path).unwrap();
        assert!(DesktopDefinition::read(&path).as_ref() != Some(&initial));
        assert!(DesktopDefinition::read(&dir.path().join("not-registered")).is_none());
    }

    const ALT_ID: &str = "dev.wanderer.test-alternative.desktop";
    const DEFAULT_ID: &str = "dev.wanderer.test-default.desktop";
    const FIXTURE_TEXT: &str = "Wanderer reviewed GIO document fixture.\n";

    fn choice(review: &LinuxOpenWithReview, id: &str) -> usize {
        review
            .choices()
            .iter()
            .position(|entry| entry.id() == id)
            .unwrap()
    }

    #[test]
    #[ignore = "requires a disposable XDG app catalog and two inert native handler fixtures"]
    fn native_registered_choice_uses_exact_document_and_leaves_associations() {
        let root = PathBuf::from(
            std::env::var_os("WANDERER_GIO_PICKER_FIXTURE")
                .expect("set WANDERER_GIO_PICKER_FIXTURE for the isolated test catalog"),
        );
        assert_eq!(root.canonicalize().unwrap(), root);
        assert!(
            root.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("wanderer-gio-picker.")
        );
        assert_eq!(
            std::env::var_os("XDG_DATA_HOME").unwrap(),
            root.join("data").into_os_string()
        );
        assert_eq!(
            std::env::var_os("XDG_CONFIG_HOME").unwrap(),
            root.join("config").into_os_string()
        );
        assert_eq!(
            std::env::var_os("WANDERER_GIO_PICKER_RECEIPT").unwrap(),
            root.join("receipt").into_os_string()
        );
        let desktop = root.join("data/applications").join(ALT_ID);
        let config = root.join("config/mimeapps.list");
        let document = root.join("Reviewed document [1].txt");
        let receipt = root.join("receipt");
        assert_eq!(fs::read_to_string(&document).unwrap(), FIXTURE_TEXT);
        assert!(!receipt.exists());
        let associations = fs::read(&config).unwrap();

        let inspect = review_linux_open_with(&document).unwrap();
        assert_eq!(inspect.choices().len(), 2);
        assert!(!inspect.limited());
        assert_eq!(
            inspect.choices()[choice(&inspect, ALT_ID)].display_name(),
            "Alternative fixture"
        );
        assert_eq!(
            inspect.choices()[choice(&inspect, DEFAULT_ID)].display_name(),
            "Default fixture"
        );
        drop(inspect);
        assert!(!receipt.exists(), "review and cancellation never launch");

        let bad_index = review_linux_open_with(&document).unwrap();
        assert_eq!(bad_index.open(usize::MAX).unwrap_err(), APP_CHANGED);
        assert!(!receipt.exists());

        let stale_registration = review_linux_open_with(&document).unwrap();
        let selected = choice(&stale_registration, ALT_ID);
        let before = fs::read_to_string(&desktop).unwrap();
        assert!(before.contains("Alternative fixture"));
        fs::write(
            &desktop,
            before.replace("Alternative fixture", "Alternate fixture renamed"),
        )
        .unwrap();
        assert_eq!(stale_registration.open(selected).unwrap_err(), APP_CHANGED);
        assert!(!receipt.exists());
        fs::write(&desktop, before).unwrap();

        let stale_document = review_linux_open_with(&document).unwrap();
        let selected = choice(&stale_document, ALT_ID);
        let earlier = root.join("previous-review.txt");
        fs::rename(&document, &earlier).unwrap();
        fs::write(&document, FIXTURE_TEXT).unwrap();
        assert!(
            stale_document
                .open(selected)
                .unwrap_err()
                .contains("file changed")
        );
        assert!(!receipt.exists());

        let live = review_linux_open_with(&document).unwrap();
        let selected = choice(&live, ALT_ID);
        live.open(selected).unwrap();
        let expected = format!("alternate\n{}\n", document.display());
        let outcome = (0..50).find_map(|_| {
            thread::sleep(Duration::from_millis(30));
            fs::read_to_string(&receipt)
                .ok()
                .filter(|value| value == &expected)
        });
        assert_eq!(outcome.as_deref(), Some(expected.as_str()));
        assert_eq!(fs::read(&config).unwrap(), associations);
        assert_eq!(fs::read_to_string(&document).unwrap(), FIXTURE_TEXT);

        let gio = Gio::get().unwrap();
        let kind = CheckedDocument::prepare(document, gio).unwrap();
        let default_app = gio.document_app(kind.content_type()).unwrap();
        let abi = PickerAbi::get(gio).unwrap();
        assert_eq!(abi.id_for(gio, default_app.0).as_deref(), Some(DEFAULT_ID));
    }
}
