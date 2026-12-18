//! Linux GTK drop receipts. A renderer can review a native offer, but cannot
//! submit source paths. Only the native text/uri-list signal produces offers.
use crate::linux_drop_copy::{self as copy, CopyResult, PreparedDrop};
use gtk::{gdk::{Atom, DragAction, DragContext}, prelude::*, DestDefaults, TargetEntry, TargetFlags};
use serde::Serialize;
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::{Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::{Duration, Instant}};
use tauri::{Emitter, Manager, State};

const LIMIT: usize = 32;
const MAX_URI_BYTES: i32 = 144 * 1024;
const TTL: Duration = Duration::from_secs(300);
const MIME: &str = "text/uri-list";
const URI_TARGET: u32 = 1;

#[derive(Default)]
pub(crate) struct DropInbox {
    next: AtomicU64,
    pending: Mutex<Option<Receipt>>,
    copying: AtomicBool,
}

struct Receipt {
    ticket: String,
    issued: Instant,
    paths: Vec<PathBuf>,
    preparing: bool,
    prepared: Option<PreparedDrop>,
}

#[derive(Clone, Serialize)]
struct Offer { ticket: String, names: Vec<String>, over_limit: bool }

pub(crate) fn install(app: &tauri::App) -> tauri::Result<()> {
    let window = app.get_webview_window("main").ok_or(tauri::Error::WindowNotFound)?;
    let app = app.handle().clone();
    window.with_webview(move |platform| {
        let widget = platform.inner();
        let uris = Atom::intern(MIME);
        widget.drag_dest_set(DestDefaults::empty(),
            &[TargetEntry::new(MIME, TargetFlags::OTHER_APP, URI_TARGET)], DragAction::COPY);
        let requested: Rc<RefCell<Option<DragContext>>> = Rc::new(RefCell::new(None));
        let motion_atom = uris;
        widget.connect_drag_motion(move |widget, context, _, _, time| {
            widget.stop_signal_emission_by_name("drag-motion");
            if eligible(context, &motion_atom) && widget.drag_dest_find_target(context, None) == Some(motion_atom) {
                context.drag_status(DragAction::COPY, time);
            } else {
                context.drag_status(DragAction::empty(), time);
            }
            true
        });
        let pending = requested.clone();
        widget.connect_drag_drop(move |widget, context, _, _, time| {
            widget.stop_signal_emission_by_name("drag-drop");
            if !eligible(context, &uris) || widget.drag_dest_find_target(context, None) != Some(uris) ||
                context.selected_action() != DragAction::COPY {
                context.drag_finish(false, false, time);
                return true;
            }
            *pending.borrow_mut() = Some(context.clone());
            widget.drag_get_data(context, &uris, time);
            true
        });
        widget.connect_drag_data_received(move |widget, context, _, _, data, info, time| {
            widget.stop_signal_emission_by_name("drag-data-received");
            if !requested.borrow().as_ref().is_some_and(|pending| pending == context) { return; }
            requested.borrow_mut().take();
            // GTK may negotiate MOVE by modifier key. Never acknowledge it and
            // never request source deletion, even after accepting a copy offer.
            if info != URI_TARGET || data.target() != uris || context.selected_action() != DragAction::COPY ||
                !(1..=MAX_URI_BYTES).contains(&data.length()) {
                context.drag_finish(false, false, time);
                return;
            }
            let mut paths = Vec::new();
            let uris = data.uris();
            if uris.len() > LIMIT {
                offer(&app, Vec::new(), true);
                context.drag_finish(false, false, time);
                return;
            }
            for uri in uris {
                let Ok((path, host)) = gtk::glib::filename_from_uri(uri.as_str()) else {
                    context.drag_finish(false, false, time);
                    return;
                };
                if host.as_ref().is_some_and(|host| !host.eq_ignore_ascii_case("localhost")) ||
                    !path.is_absolute() || path.file_name().is_none() ||
                    !path.to_str().is_some_and(|text| text.len() <= 4096 && !text.chars().any(char::is_control)) {
                    context.drag_finish(false, false, time);
                    return;
                }
                paths.push(path);
            }
            let accepted = !paths.is_empty() && offer(&app, paths, false);
            context.drag_finish(accepted, false, time);
        });
    })
}

fn eligible(context: &DragContext, uri: &Atom) -> bool {
    !crate::native_drag_out_linux::active() && context.actions().contains(DragAction::COPY) &&
        context.drag_get_source_widget().is_none() &&
        context.list_targets().iter().any(|target| target == uri)
}

fn offer(app: &tauri::AppHandle, paths: Vec<PathBuf>, over_limit: bool) -> bool {
    let Some(inbox) = app.try_state::<DropInbox>() else { return false; };
    let ticket = (inbox.next.fetch_add(1, Ordering::Relaxed).wrapping_add(1)).to_string();
    let names = paths.iter().map(|path| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()).collect();
    if let Ok(mut pending) = inbox.pending.lock() {
        if inbox.copying.load(Ordering::Acquire) { return false; }
        *pending = (!over_limit).then(|| Receipt {
            ticket: ticket.clone(), issued: Instant::now(), paths, preparing: false, prepared: None
        });
    } else { return false; }
    app.emit_to("main", "wanderer:external-drop", Offer { ticket, names, over_limit }).is_ok()
}

pub(crate) fn close(window: &tauri::Window) {
    if window.label() != "main" { return; }
    if let Some(inbox) = window.try_state::<DropInbox>() {
        if let Ok(mut pending) = inbox.pending.lock() { pending.take(); }
    }
}

#[tauri::command]
pub(crate) fn discard_external_drop(window: tauri::Window, inbox: State<'_, DropInbox>, ticket: String) {
    if window.label() != "main" { return; }
    if let Ok(mut pending) = inbox.pending.lock() {
        if pending.as_ref().is_some_and(|receipt| receipt.ticket == ticket) { pending.take(); }
    }
}

#[tauri::command]
pub(crate) async fn prepare_external_drop(window: tauri::Window, inbox: State<'_, DropInbox>, ticket: String, destination: String) -> Result<(), String> {
    if window.label() != "main" { return Err("This drop belongs to the main window".into()); }
    let paths = {
        let mut pending = inbox.pending.lock().map_err(|_| "Drop is unavailable")?;
        let receipt = pending.as_mut().filter(|receipt| receipt.ticket == ticket &&
            receipt.issued.elapsed() <= TTL && !receipt.preparing && receipt.prepared.is_none())
            .ok_or("Drop the items again.")?;
        receipt.preparing = true;
        receipt.paths.clone()
    };
    let prepared = tauri::async_runtime::spawn_blocking(move || copy::prepare(&paths, &PathBuf::from(destination)))
        .await.map_err(|_| "Could not inspect the dropped items")??;
    let mut pending = inbox.pending.lock().map_err(|_| "Drop is unavailable")?;
    let receipt = pending.as_mut().filter(|receipt| receipt.ticket == ticket && receipt.issued.elapsed() <= TTL)
        .ok_or("Drop the items again.")?;
    receipt.prepared = Some(prepared);
    Ok(())
}

#[tauri::command]
pub(crate) async fn copy_external_drop(window: tauri::Window, inbox: State<'_, DropInbox>, ticket: String) -> Result<Vec<CopyResult>, String> {
    if window.label() != "main" { return Err("This drop belongs to the main window".into()); }
    if inbox.copying.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err("Another copy is in progress".into());
    }
    struct CopySlot(tauri::AppHandle);
    impl Drop for CopySlot {
        fn drop(&mut self) {
            if let Some(inbox) = self.0.try_state::<DropInbox>() { inbox.copying.store(false, Ordering::Release); }
        }
    }
    let slot = CopySlot(window.app_handle().clone());
    let drop = {
        let mut pending = inbox.pending.lock().map_err(|_| "Drop is unavailable")?;
        if !pending.as_ref().is_some_and(|receipt| receipt.ticket == ticket &&
            receipt.issued.elapsed() <= TTL && receipt.prepared.is_some()) {
            return Err("The reviewed drop expired. Drop the items again.".into());
        }
        pending.take().and_then(|receipt| receipt.prepared).ok_or("Drop the items again.")?
    };
    tauri::async_runtime::spawn_blocking(move || { let _slot = slot; copy::copy(drop) })
        .await.map_err(|_| "Copy was interrupted. Check the destination before retrying.".into())
}
