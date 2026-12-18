//! GTK file clipboard transport only. Publishing Cut never mutates a file,
//! and reading an offer grants no authority to copy, rename, or remove it.
use crate::{editor_save_as::{open_beneath, open_home}, workspace_paths_linux};
use gtk::{Clipboard, SelectionData, ffi, gdk::{Atom, Display}, glib, prelude::*};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::{CString, c_void},
    fs::File,
    os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::MetadataExt}},
    path::{Component, Path},
    sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::Duration,
};
use tokio::sync::oneshot;

const URI_MIME: &str = "text/uri-list";
const GNOME_MIME: &str = "x-special/gnome-copied-files";
const KDE_MIME: &str = "application/x-kde-cutselection";
const URIS: u32 = 1;
const GNOME: u32 = 2;
const KDE: u32 = 3;
const MAX_ITEMS: usize = 1024;
pub(super) const MAX_CUT_ITEMS: usize = 128;
const MAX_PATH: usize = 4096;
const MAX_BYTES: usize = 1024 * 1024;
const WAIT: Duration = Duration::from_secs(4);
const UNAVAILABLE: &str = "The desktop clipboard is unavailable";
const CHANGED: &str = "The clipboard changed. Copy or cut the items again.";
const UNSUPPORTED: &str = "Clipboard items must be ordinary files or folders on a local drive";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Operation { Copy, Cut }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub(crate) paths: Vec<String>,
    pub(crate) operation: Operation,
    pub(crate) owned: bool,
    pub(crate) sequence: Option<String>,
    // Aligned with paths, for the native review path to compare against its
    // exact held descriptor. No renderer gets to assert a source identity.
    #[serde(skip)]
    pub(crate) identities: Vec<Identity>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Identity {
    pub(crate) device: u64,
    pub(crate) inode: u64,
    pub(crate) ctime: i64,
    pub(crate) ctime_nanos: i64,
    pub(crate) directory: bool,
}

struct Item {
    path: String,
    relative: CString,
    identity: Identity,
    // Prevent inode reuse while an owned Cut is offered or reviewed.
    cut_handle: Option<File>,
}
struct Offer {
    owner_sequence: u64,
    operation: Operation,
    live: AtomicBool,
    root: File,
    items: Vec<Item>,
    uri_list: Vec<u8>,
    gnome_list: Vec<u8>,
}

thread_local! {
    // Never export this process-private owner or infer provenance from a MIME
    // supplied by another process. GTK drops the offer on loss of ownership.
    static GTK_OWNER: glib::Object = glib::Object::new::<glib::Object>();
    static GDK_OWNER: RefCell<Option<gtk::gdk::Window>> = const { RefCell::new(None) };
    static OWNED: RefCell<Option<Arc<Offer>>> = const { RefCell::new(None) };
}
static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static READING: AtomicBool = AtomicBool::new(false);
static PUBLISHING: AtomicBool = AtomicBool::new(false);

struct RequestSlot(&'static AtomicBool);
impl RequestSlot {
    fn begin(slot: &'static AtomicBool) -> Result<Self, String> {
        if slot.swap(true, Ordering::AcqRel) { return Err("Another clipboard request is in progress".into()); }
        Ok(Self(slot))
    }
}
impl Drop for RequestSlot {
    fn drop(&mut self) { self.0.store(false, Ordering::Release); }
}

fn canonical_path(text: &str) -> Result<&Path, String> {
    let path = Path::new(text);
    let relative = text.strip_prefix('/').ok_or(UNSUPPORTED)?;
    if text.len() > MAX_PATH || text.chars().any(char::is_control)
        || relative.split('/').any(|part| matches!(part, "" | "." | ".."))
        || ["/proc", "/sys", "/dev"].iter().any(|&prefix| path.starts_with(prefix))
        || path.strip_prefix("/").map_err(|_| UNSUPPORTED)?.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(UNSUPPORTED.into());
    }
    Ok(path)
}

fn identity(file: &File, path: &Path) -> Result<Identity, String> {
    let metadata = file.metadata().map_err(|_| UNSUPPORTED)?;
    if !(metadata.is_dir() || (metadata.is_file() && metadata.nlink() == 1))
        || workspace_paths_linux::checked_path(file, path)? != path {
        return Err(UNSUPPORTED.into());
    }
    Ok(Identity {
        device: metadata.dev(), inode: metadata.ino(), ctime: metadata.ctime(),
        ctime_nanos: metadata.ctime_nsec(), directory: metadata.is_dir(),
    })
}

fn checked_handle(root: &File, path: &Path) -> Result<File, String> {
    let relative = path.strip_prefix("/").map_err(|_| UNSUPPORTED)?;
    let file = open_beneath(root, relative, libc::O_PATH, 0)?;
    // The same ordinary local filesystem allowlist as checked workspace I/O.
    // This is a read-only check; the descriptor never requests write access.
    workspace_paths_linux::verify_write_directory(&file, path).map_err(|_| UNSUPPORTED)?;
    Ok(file)
}

fn inspect(root: &File, path: &Path) -> Result<Identity, String> {
    identity(&checked_handle(root, path)?, path)
}

fn prepare(paths: Vec<String>, operation: Operation) -> Result<Arc<Offer>, String> {
    let limit = if operation == Operation::Cut { MAX_CUT_ITEMS } else { MAX_ITEMS };
    if paths.is_empty() || paths.len() > limit {
        return Err(format!("Choose between 1 and {limit} clipboard items"));
    }
    let root = open_home(Path::new("/"))?;
    let mut seen = HashSet::new();
    let mut items = Vec::with_capacity(paths.len());
    let mut uri_list = Vec::new();
    // Other apps may copy this selection, but only an internal authenticated
    // Cut may enter Wanderer's reviewed Move flow.
    let mut gnome_list = b"copy".to_vec();
    for text in paths {
        let path = canonical_path(&text)?;
        if !seen.insert(text.clone()) { return Err("Duplicate clipboard item".into()); }
        let uri = glib::filename_to_uri(path, None).map_err(|_| UNSUPPORTED)?.to_string();
        if uri_list.len() + uri.len() + 2 > MAX_BYTES || gnome_list.len() + uri.len() + 1 > MAX_BYTES {
            return Err("Choose a smaller clipboard selection".into());
        }
        let file = checked_handle(&root, path)?;
        let identity = identity(&file, path)?;
        let relative = CString::new(path.strip_prefix("/").map_err(|_| UNSUPPORTED)?.as_os_str().as_bytes())
            .map_err(|_| UNSUPPORTED)?;
        uri_list.extend_from_slice(uri.as_bytes());
        uri_list.extend_from_slice(b"\r\n");
        gnome_list.push(b'\n');
        gnome_list.extend_from_slice(uri.as_bytes());
        items.push(Item { path: text, relative, identity, cut_handle: (operation == Operation::Cut).then_some(file) });
    }
    Ok(Arc::new(Offer {
        owner_sequence: NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed), operation,
        live: AtomicBool::new(true), root, items, uri_list, gnome_list,
    }))
}

impl Offer {
    fn current(&self) -> bool {
        self.items.iter().all(|item| {
            let path = Path::new(&item.path);
            item.cut_handle.as_ref().is_none_or(|file| identity(file, path).is_ok_and(|id| id == item.identity))
                && inspect(&self.root, path).is_ok_and(|id| id == item.identity)
        })
    }

    fn cached_current(&self) -> bool {
        // Selection callbacks run on GTK. Reject a cache miss rather than
        // performing a blocking path lookup or sharing a replaced item.
        #[repr(C)]
        struct How { flags: u64, mode: u64, resolve: u64 }
        let how = How {
            flags: (libc::O_PATH | libc::O_CLOEXEC) as u64,
            mode: 0,
            resolve: 0x02 | 0x04 | 0x08 | 0x20, // no magic links, no symlinks, beneath, cached
        };
        self.items.iter().all(|item| {
            let fd = unsafe { libc::syscall(libc::SYS_openat2, self.root.as_raw_fd(), item.relative.as_ptr(),
                &how, std::mem::size_of::<How>()) };
            if fd < 0 { return false; }
            let file = unsafe { File::from_raw_fd(fd as i32) };
            identity(&file, Path::new(&item.path)).is_ok_and(|current| current == item.identity)
        })
    }
}

fn clipboard() -> Result<Clipboard, String> {
    Display::default().as_ref().and_then(Clipboard::default).ok_or_else(|| UNAVAILABLE.into())
}

fn native_owner(clipboard: &Clipboard) -> Option<gtk::gdk::Window> {
    gtk::gdk::selection_owner_get_for_display(&clipboard.display()?, &clipboard.selection()?)
}

fn owned(clipboard: &Clipboard) -> Option<Arc<Offer>> {
    GTK_OWNER.with(|ours| {
        if clipboard.owner().as_ref() != Some(ours) { return None; }
        let native = native_owner(clipboard)?;
        if !GDK_OWNER.with_borrow(|current| current.as_ref() == Some(&native)) { return None; }
        OWNED.with_borrow(|offer| offer.as_ref().filter(|offer| offer.live.load(Ordering::Acquire)).cloned())
    })
}

fn set_clipboard(offer: Arc<Offer>) -> Result<(), String> {
    let clipboard = clipboard()?;
    let mut uri = URI_MIME.as_bytes().iter().copied().chain([0]).collect::<Vec<_>>();
    let mut gnome = GNOME_MIME.as_bytes().iter().copied().chain([0]).collect::<Vec<_>>();
    let mut kde = KDE_MIME.as_bytes().iter().copied().chain([0]).collect::<Vec<_>>();
    let targets = [
        ffi::GtkTargetEntry { target: uri.as_mut_ptr().cast(), flags: 0, info: URIS },
        ffi::GtkTargetEntry { target: gnome.as_mut_ptr().cast(), flags: 0, info: GNOME },
        ffi::GtkTargetEntry { target: kde.as_mut_ptr().cast(), flags: 0, info: KDE },
    ];
    // gtk-rs does not expose set_with_owner. GTK copies the target descriptors
    // and borrows the owner, which lives on the GTK thread for the app lifetime.
    let set = GTK_OWNER.with(|owner| unsafe {
        ffi::gtk_clipboard_set_with_owner(clipboard.as_ptr(), targets.as_ptr(), targets.len() as u32,
            Some(supply), Some(clear_offer), owner.as_ptr())
    });
    if set == 0 { return Err(UNAVAILABLE.into()); }
    GDK_OWNER.with_borrow_mut(|current| *current = native_owner(&clipboard));
    OWNED.with_borrow_mut(|current| {
        if let Some(previous) = current.replace(offer) { previous.live.store(false, Ordering::Release); }
    });
    Ok(())
}

unsafe extern "C" fn clear_offer(_: *mut ffi::GtkClipboard, _: *mut c_void) {
    let _ = GDK_OWNER.try_with(|slot| {
        if let Ok(mut owner) = slot.try_borrow_mut() { owner.take(); }
    });
    let _ = OWNED.try_with(|slot| {
        if let Ok(mut offer) = slot.try_borrow_mut() {
            if let Some(previous) = offer.take() { previous.live.store(false, Ordering::Release); }
        }
    });
}

unsafe extern "C" fn supply(_: *mut ffi::GtkClipboard, data: *mut ffi::GtkSelectionData, info: u32, _: *mut c_void) {
    if data.is_null() { return; }
    let _ = OWNED.try_with(|slot| {
        let offer = slot.try_borrow().ok().and_then(|offer| offer.as_ref().cloned());
        let Some(offer) = offer.filter(|offer| offer.cached_current()) else { return; };
        let bytes = match info {
            URIS => offer.uri_list.as_slice(),
            GNOME => offer.gnome_list.as_slice(),
            KDE => b"0",
            _ => return,
        };
        // GTK passes a borrowed selection. gtk_selection_data_set copies bytes
        // and appends the required NUL without making it part of the length.
        unsafe { ffi::gtk_selection_data_set(data, ffi::gtk_selection_data_get_target(data),
            8, bytes.as_ptr(), bytes.len() as i32); }
    });
}

/// A one-operation permit obtained only from the current GTK clipboard
/// owner. Unregistered; no renderer can create one from clipboard formats.
pub(super) struct CutPermit(Arc<Offer>);

impl CutPermit {
    pub(super) fn verify(&self) -> Result<(), String> {
        if !self.0.live.load(Ordering::Acquire) { return Err(CHANGED.into()); }
        Ok(())
    }

    pub(super) async fn finish(self, window: tauri::Window, completed: HashSet<String>) -> Result<(), String> {
        if completed.is_empty() { return Ok(()); }
        if self.0.items.iter().any(|item| !completed.contains(&item.path)) {
            return Err("Cut the remaining items again.".into());
        }
        let (tx, rx) = oneshot::channel();
        window.run_on_main_thread(move || {
            if tx.is_closed() { return; }
            let result = (|| -> Result<(), String> {
                let clipboard = clipboard()?;
                if !owned(&clipboard).is_some_and(|offer| Arc::ptr_eq(&offer, &self.0)) { return Ok(()); }
                // Retire only our data provider's payload. Do not reset the
                // desktop selection itself because its native owner can
                // change independently while this function is executing.
                OWNED.with_borrow_mut(|offer| {
                    self.0.live.store(false, Ordering::Release);
                    offer.take();
                });
                Ok(())
            })();
            let _ = tx.send(result);
        }).map_err(|_| UNAVAILABLE)?;
        receive(rx).await?
    }
}

pub(super) async fn authorize_cut(window: &tauri::Window, sequence: u64) -> Result<CutPermit, String> {
    let (tx, rx) = oneshot::channel();
    window.run_on_main_thread(move || {
        let permit = clipboard().ok().and_then(|clipboard| owned(&clipboard))
            .filter(|offer| offer.operation == Operation::Cut && offer.owner_sequence == sequence)
            .map(CutPermit).ok_or_else(|| CHANGED.into());
        let _ = tx.send(permit);
    }).map_err(|_| UNAVAILABLE)?;
    receive(rx).await?
}

enum Payload { Internal(Arc<Offer>), External { bytes: Vec<u8>, gnome: bool } }

fn selection(data: &SelectionData, mime: &Atom) -> Result<Option<Vec<u8>>, String> {
    if data.length() <= 0 { return Ok(None); }
    if data.length() as usize > MAX_BYTES { return Err("The clipboard file list is too large".into()); }
    if data.format() != 8 || &data.data_type() != mime { return Err("Invalid clipboard file list".into()); }
    Ok(Some(data.data()))
}

type ReadReply = oneshot::Sender<Result<Option<Payload>, String>>;

fn request_files(sender: ReadReply, slot: Arc<RequestSlot>) -> Result<(), String> {
    let clipboard = clipboard()?;
    if let Some(offer) = owned(&clipboard) {
        let _ = sender.send(Ok(Some(Payload::Internal(offer))));
        return Ok(());
    }
    let uris = Atom::intern(URI_MIME);
    clipboard.request_contents(&uris, move |clipboard, data| {
        if sender.is_closed() { return; }
        match selection(data, &uris) {
            Ok(None) => {
                let gnome = Atom::intern(GNOME_MIME);
                clipboard.request_contents(&gnome, move |_, data| {
                    let _slot = slot;
                    if sender.is_closed() { return; }
                    let result = selection(data, &gnome)
                        .map(|data| data.map(|bytes| Payload::External { bytes, gnome: true }));
                    let _ = sender.send(result);
                });
            }
            result => {
                let _slot = slot;
                let _ = sender.send(result.map(|data| data.map(|bytes| Payload::External { bytes, gnome: false })));
            }
        }
    });
    Ok(())
}

fn parse(bytes: &[u8], gnome: bool) -> Result<(Vec<String>, Vec<Identity>), String> {
    let text = std::str::from_utf8(bytes.strip_suffix(&[0]).unwrap_or(bytes)).map_err(|_| "Invalid clipboard file list")?;
    let mut rows = text.lines();
    if gnome && !matches!(rows.next(), Some("copy" | "cut")) { return Err("Invalid clipboard file list".into()); }
    let mut paths = Vec::new();
    let mut identities = Vec::new();
    let mut seen = HashSet::new();
    let root = open_home(Path::new("/"))?;
    for uri in rows {
        if uri.is_empty() || (!gnome && uri.starts_with('#')) { continue; }
        if !uri.starts_with("file://") || uri.contains(['?', '#']) || uri.chars().any(char::is_control) {
            return Err(UNSUPPORTED.into());
        }
        let (path, host) = glib::filename_from_uri(uri).map_err(|_| UNSUPPORTED)?;
        if host.as_ref().is_some_and(|host| !host.is_empty() && !host.eq_ignore_ascii_case("localhost")) {
            return Err(UNSUPPORTED.into());
        }
        let text = path.into_os_string().into_string().map_err(|_| UNSUPPORTED)?;
        let path = canonical_path(&text)?;
        if seen.insert(text.clone()) {
            if paths.len() == MAX_ITEMS { return Err("The clipboard has too many items".into()); }
            identities.push(inspect(&root, path)?);
            paths.push(text);
        }
    }
    Ok((paths, identities))
}

async fn receive<T>(rx: oneshot::Receiver<T>) -> Result<T, String> {
    tokio::time::timeout(WAIT, rx).await.map_err(|_| "The clipboard did not respond")?
        .map_err(|_| UNAVAILABLE.into())
}

pub(crate) async fn file_clipboard_publish(window: tauri::Window, paths: Vec<String>, operation: Operation) -> Result<(), String> {
    if window.label() != "main" { return Err(UNAVAILABLE.into()); }
    if operation == Operation::Cut && !cfg!(feature = "dev-file-writes") {
        return Err("Cut is unavailable in this build".into());
    }
    let slot = Arc::new(RequestSlot::begin(&PUBLISHING)?);
    let worker = slot.clone();
    let offer = tauri::async_runtime::spawn_blocking(move || { let _slot = worker; prepare(paths, operation) })
        .await.map_err(|_| UNAVAILABLE)??;
    let (tx, rx) = oneshot::channel();
    window.run_on_main_thread(move || {
        let _slot = slot;
        if !tx.is_closed() { let _ = tx.send(set_clipboard(offer)); }
    }).map_err(|_| UNAVAILABLE)?;
    receive(rx).await?
}

pub(crate) async fn file_clipboard_read(window: tauri::Window) -> Result<Option<Snapshot>, String> {
    if window.label() != "main" { return Err(UNAVAILABLE.into()); }
    let slot = Arc::new(RequestSlot::begin(&READING)?);
    let request_slot = slot.clone();
    let (tx, rx) = oneshot::channel();
    window.run_on_main_thread(move || {
        if !tx.is_closed() { let _ = request_files(tx, request_slot); }
    }).map_err(|_| UNAVAILABLE)?;
    let Some(payload) = receive(rx).await?? else { return Ok(None); };
    let worker = slot.clone();
    let snapshot = tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
        let _slot = worker;
        match payload {
            Payload::Internal(offer) => {
                if !offer.current() { return Err(CHANGED.into()); }
                Ok(Some(Snapshot {
                    paths: offer.items.iter().map(|item| item.path.clone()).collect(),
                    operation: offer.operation, owned: true, sequence: Some(offer.owner_sequence.to_string()),
                    identities: offer.items.iter().map(|item| item.identity.clone()).collect(),
                }))
            }
            Payload::External { bytes, gnome } => {
                // A foreign cut marker is a hint, not permission to remove originals.
                let (paths, identities) = parse(&bytes, gnome)?;
                Ok((!paths.is_empty()).then_some(Snapshot {
                    paths, operation: Operation::Copy, owned: false, sequence: None, identities,
                }))
            }
        }
    }).await.map_err(|_| UNAVAILABLE)??;
    // Check GTK ownership again after filesystem I/O. Never claim an owned
    // cut from a superseded selection, even if the same source paths remain.
    if let Some(sequence) = snapshot.as_ref().and_then(|snapshot| snapshot.sequence.as_ref()) {
        let sequence = sequence.parse::<u64>().map_err(|_| CHANGED)?;
        let (tx, rx) = oneshot::channel();
        window.run_on_main_thread(move || {
            let still_ours = clipboard().ok().and_then(|clipboard| owned(&clipboard))
                .is_some_and(|offer| offer.owner_sequence == sequence);
            let _ = tx.send(still_ours);
        }).map_err(|_| UNAVAILABLE)?;
        if !receive(rx).await? { return Err(CHANGED.into()); }
    }
    Ok(snapshot)
}
