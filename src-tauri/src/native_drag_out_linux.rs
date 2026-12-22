//! COPY-only native GTK drag. The WebView keeps normal pointer routing for
//! internal moves until it explicitly hands off an active native gesture.
use crate::editor_save_as::open_home;
use gtk::{
    gdk::{Atom, Device, DragAction, DragContext, Event, EventButton, EventMotion, EventType, InputSource, ModifierType},
    glib::filename_to_uri, prelude::*, TargetEntry, TargetFlags, TargetList,
};
use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::CString,
    fs::{self, File},
    os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::OsStrExt, fs::MetadataExt}},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};
use tauri::{async_runtime, Manager};

const MIME: &str = "text/uri-list";
const URI_TARGET: u32 = 1;
const PRIMARY: u32 = 1;
// Bound the transfer message itself, not the number of selected items.
const MAX_URI_BYTES: usize = 4 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 4096;
const FRESH_MOTION: Duration = Duration::from_secs(2);

thread_local! {
    // All access is on GTK's thread and this is installed only on main.
    static GESTURE: RefCell<Gesture> = RefCell::default();
}

#[derive(Default)]
struct Gesture {
    generation: u64,
    press: Option<Press>,
    active: Option<DragOffer>,
    starting: bool,
}

struct Press {
    event: Event,
    device: Device,
    source: Device,
    x: i32,
    y: i32,
    last_motion: Option<(Event, Instant, i32, i32)>,
    claimed: bool,
}

struct DragOffer {
    context: DragContext,
    selection: Selection,
}

struct Selection {
    root: File,
    items: Vec<Item>,
    _activity: crate::safe_removal::Activity<'static>,
}

struct Item {
    descriptor: File,
    relative: CString,
    path: PathBuf,
    device: u64,
    inode: u64,
    directory: bool,
    uri: String,
}

pub(crate) fn install(app: &tauri::App) -> tauri::Result<()> {
    let window = app.get_webview_window("main").ok_or(tauri::Error::WindowNotFound)?;
    window.with_webview(|platform| {
        let widget = platform.inner();
        let uri_atom = Atom::intern(MIME);

        // event-after observes the button even when WebKit consumes the original event.
        // Neither this signal nor install configures an automatic Gtk drag source.
        widget.connect_event_after(|_, event| record_event(event));

        widget.connect_drag_data_get(move |widget, context, data, info, _| {
            GESTURE.with_borrow(|gesture| {
                let Some(offer) = gesture.active.as_ref().filter(|offer| &offer.context == context) else { return; };
                widget.stop_signal_emission_by_name("drag-data-get");
                if info != URI_TARGET || data.target() != uri_atom || !offer.selection.is_current() { return; }
                let uris: Vec<&str> = offer.selection.items.iter().map(|item| item.uri.as_str()).collect();
                data.set_uris(&uris);
            });
        });
        widget.connect_drag_data_delete(|widget, context| {
            if owns(context) { widget.stop_signal_emission_by_name("drag-data-delete"); }
        });
        widget.connect_drag_end(|_, context| finish(context));
        widget.connect_unmap(|_| clear());
        widget.connect_unrealize(|_| clear());
    })
}

pub(crate) fn active() -> bool {
    GESTURE.with_borrow(|gesture| gesture.starting || gesture.active.is_some())
}

fn owns(context: &DragContext) -> bool {
    GESTURE.with_borrow(|gesture| gesture.active.as_ref().is_some_and(|offer| &offer.context == context))
}

fn finish(context: &DragContext) {
    GESTURE.with_borrow_mut(|gesture| {
        if gesture.active.as_ref().is_some_and(|offer| &offer.context == context) {
            gesture.active = None;
            gesture.press = None;
        }
    });
}

fn clear() {
    // GTK emits drag-end synchronously on some cancellation paths.
    let offer = GESTURE.with_borrow_mut(|gesture| {
        gesture.generation = gesture.generation.wrapping_add(1);
        gesture.press = None;
        gesture.starting = false;
        gesture.active.take()
    });
    if let Some(offer) = offer { offer.context.drag_cancel(); }
}

fn record_event(event: &Event) {
    if event.is_send_event() { return; }
    // On Wayland the compositor can decline a drag start without a GTK
    // drag-end. A new genuine primary press in this widget is proof that
    // the previously exported gesture no longer owns that pointer.
    if event.event_type() == EventType::ButtonPress
        && event.downcast_ref::<EventButton>().is_some_and(|button| button.button() == PRIMARY)
        && GESTURE.with_borrow(|gesture| gesture.active.as_ref().is_some_and(|offer|
            Some(&offer.context.device()) == event.device().as_ref()))
    {
        clear();
    }
    GESTURE.with_borrow_mut(|gesture| {
        if gesture.starting || gesture.active.is_some() { return; }
        match event.event_type() {
            EventType::ButtonPress => {
                gesture.press = None;
                gesture.generation = gesture.generation.wrapping_add(1);
                let Some(button) = event.downcast_ref::<EventButton>() else { return; };
                if button.button() != PRIMARY || button.time() == 0 { return; }
                let Some(device) = event.device() else { return; };
                let Some(source) = event.source_device() else { return; };
                if !matches!(source.source(), InputSource::Mouse | InputSource::Touchpad | InputSource::Trackpoint
                    | InputSource::Pen | InputSource::Eraser | InputSource::Cursor) { return; }
                let (x, y) = button.root();
                gesture.press = Some(Press {
                    event: event.clone(), device, source, x: x as i32, y: y as i32, last_motion: None, claimed: false,
                });
            }
            EventType::MotionNotify => {
                let Some(press) = gesture.press.as_mut() else { return; };
                if event.device().as_ref() != Some(&press.device) || event.source_device().as_ref() != Some(&press.source) { return; }
                let Some(motion) = event.downcast_ref::<EventMotion>() else { return; };
                if motion.time() == 0 { return; }
                if !motion.state().contains(ModifierType::BUTTON1_MASK) {
                    gesture.press = None;
                    return;
                }
                let (x, y) = motion.root();
                press.last_motion = Some((event.clone(), Instant::now(), x as i32, y as i32));
            }
            // A subsequent event cannot restore eligibility without a new real press.
            EventType::ButtonRelease | EventType::GrabBroken => gesture.press = None,
            _ => {}
        }
    });
}

impl Press {
    fn current_event(&self, widget: &impl IsA<gtk::Widget>) -> Option<Event> {
        let (motion, time, x, y) = self.last_motion.as_ref()?;
        if time.elapsed() > FRESH_MOTION || !widget.drag_check_threshold(self.x, self.y, *x, *y) {
            return None;
        }
        let (_, _, _, buttons) = widget.window()?.device_position(&self.device);
        if !buttons.contains(ModifierType::BUTTON1_MASK) { return None; }
        // GDK needs a real event from the pressed device, not a fabricated
        // timestamp/serial. Motion supplies current coordinates for X11.
        Some(motion.clone())
    }
}

#[tauri::command]
pub(crate) async fn start_external_drag(window: tauri::Window, paths: Vec<String>) -> Result<bool, String> {
    if window.label() != "main" { return Err("This drag belongs to the main window".into()); }
    let webview = window.get_webview_window("main").ok_or("The browser is unavailable")?;
    let (generation_tx, mut generation_rx) = async_runtime::channel(1);
    webview.with_webview(move |platform| {
        let widget = platform.inner();
        let generation = GESTURE.with_borrow_mut(|gesture| {
            if gesture.starting || gesture.active.is_some() { return None; }
            let press = gesture.press.as_mut()?;
            if press.claimed { return None; }
            press.current_event(&widget)?;
            press.claimed = true;
            Some(gesture.generation)
        });
        let _ = generation_tx.try_send(generation);
    }).map_err(|_| "The browser is unavailable")?;

    let Some(generation) = generation_rx.recv().await.flatten() else { return Ok(false); };
    let selection = async_runtime::spawn_blocking(move || Selection::prepare(paths))
        .await.map_err(|_| "Could not check the drag selection")?;

    let (result_tx, mut result_rx) = async_runtime::channel(1);
    webview.with_webview(move |platform| {
        let widget = platform.inner();
        let _ = result_tx.try_send(begin(&widget, generation, selection));
    }).map_err(|_| "The browser is unavailable")?;
    result_rx.recv().await.ok_or("The browser is unavailable")?
}

fn begin(widget: &impl IsA<gtk::Widget>, generation: u64, selection: Result<Selection, String>) -> Result<bool, String> {
    if !widget.is_mapped() { return Ok(false); }
    let Some(motion) = GESTURE.with_borrow_mut(|gesture| {
        if gesture.starting || gesture.active.is_some() || gesture.generation != generation { return None; }
        let press = gesture.press.take().filter(|press| press.claimed)?;
        // The original native press remains available up to this point and
        // both events must be from the same device and gesture generation.
        if press.event.device().as_ref() != Some(&press.device)
            || press.event.source_device().as_ref() != Some(&press.source) { return None; }
        press.current_event(widget)
    }) else { return Ok(false); };
    let selection = selection?;
    if !selection.is_current() { return Err("A dragged item changed. Drag the selection again.".into()); }
    GESTURE.with_borrow_mut(|gesture| gesture.starting = true);
    let targets = TargetList::new(&[TargetEntry::new(MIME, TargetFlags::OTHER_APP, URI_TARGET)]);
    let context = widget.drag_begin_with_coordinates(&targets, DragAction::COPY, PRIMARY as i32, Some(&motion), -1, -1);
    let result = GESTURE.with_borrow_mut(|gesture| {
        gesture.starting = false;
        let context = context.ok_or("Could not start a desktop drag")?;
        let icon = if selection.items.len() > 1 { "edit-copy" }
            else if selection.items[0].directory { "folder" } else { "text-x-generic" };
        gesture.active = Some(DragOffer { context: context.clone(), selection });
        Ok::<_, String>((context, icon))
    })?;
    result.0.drag_set_icon_name(result.1, 0, 0);
    Ok(true)
}

impl Selection {
    fn prepare(paths: Vec<String>) -> Result<Self, String> {
        let activity = crate::safe_removal::activity()?;
        if paths.is_empty() { return Err("Select files or folders to drag".into()); }

        let root = open_home(Path::new("/"))?;
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        let mut uri_bytes = 0usize;
        for text in paths {
            let path = PathBuf::from(text);
            if !seen.insert(path.clone()) { continue; }
            let relative = path.strip_prefix("/").map_err(|_| "Drag items from a full local path")?;
            let exact: PathBuf = relative.components().collect();
            if relative.as_os_str().is_empty() || relative.as_os_str() != exact.as_os_str()
                || relative.components().any(|part| !matches!(part, Component::Normal(_)))
                || path.as_os_str() != Path::new("/").join(relative).as_os_str()
                || path.as_os_str().as_bytes().len() > MAX_PATH_BYTES
                || ["/proc", "/sys", "/dev"].iter().any(|&prefix| path.starts_with(prefix))
            {
                return Err("Drag an ordinary file or folder from its full local path".into());
            }
            let relative = CString::new(relative.as_os_str().as_bytes()).map_err(|_| "Invalid file path")?;
            let uri: String = filename_to_uri(&path, None).map_err(|_| "A dragged item could not be shared")?.into();
            uri_bytes = uri_bytes.saturating_add(uri.len() + 2);
            if uri_bytes > MAX_URI_BYTES { return Err("The desktop drag payload is too large. Drag a smaller selection.".into()); }
            let descriptor = open_path(&root, &relative, false).map_err(|error| match error.raw_os_error() {
                Some(libc::ENFILE | libc::EMFILE) => "Linux has too many files open for this drag. Drag a smaller selection.",
                _ => "A dragged item is unavailable or passes through a link",
            })?;
            let metadata = descriptor.metadata().map_err(|_| "A dragged item is unavailable")?;
            if !(metadata.is_file() || metadata.is_dir()) || !held_at_path(&descriptor, &path) {
                return Err("Drag ordinary files or folders, not links or special files".into());
            }
            items.push(Item {
                descriptor, relative, path, device: metadata.dev(), inode: metadata.ino(), directory: metadata.is_dir(), uri,
            });
        }
        Ok(Self { root, items, _activity: activity })
    }

    fn is_current(&self) -> bool {
        self.items.iter().all(|item| {
            held_at_path(&item.descriptor, &item.path)
                && open_path(&self.root, &item.relative, true).ok()
                    .and_then(|handle| handle.metadata().ok())
                    .is_some_and(|metadata| metadata.dev() == item.device && metadata.ino() == item.inode
                        && ((item.directory && metadata.is_dir()) || (!item.directory && metadata.is_file())))
        })
    }
}

fn held_at_path(descriptor: &File, path: &Path) -> bool {
    fs::read_link(format!("/proc/self/fd/{}", descriptor.as_raw_fd())).ok().as_deref() == Some(path)
}

fn open_path(root: &File, relative: &CString, cached: bool) -> std::io::Result<File> {
    // Recheck only cached paths in GTK's selection callback. A cache miss,
    // mount replacement, link or race declines the offer rather than resolving
    // a changed pathname. The receiving process ultimately opens standard URIs.
    #[repr(C)]
    struct OpenHow { flags: u64, mode: u64, resolve: u64 }
    let how = OpenHow {
        flags: (libc::O_PATH | libc::O_CLOEXEC) as u64,
        mode: 0,
        resolve: 0x02 | 0x04 | 0x08 | if cached { 0x20 } else { 0 }, // NO_MAGICLINKS | NO_SYMLINKS | BENEATH | CACHED
    };
    let fd = unsafe { libc::syscall(libc::SYS_openat2, root.as_raw_fd(), relative.as_ptr(), &how, std::mem::size_of::<OpenHow>()) };
    if fd < 0 { return Err(std::io::Error::last_os_error()); }
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}
