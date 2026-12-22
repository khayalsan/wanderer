//! Open a checked document through a desktop application, not as a program.
use crate::desktop_document_linux::{CheckedDocument, MimeProvider};
use gtk::{gio, gio::prelude::AppInfoExt, glib, prelude::*};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::async_runtime;

static CHOOSER_OPEN: AtomicBool = AtomicBool::new(false);

struct GioMime;

impl MimeProvider for GioMime {
    type ContentType = String;

    fn guess(&self, name: Option<&Path>, sample: &[u8]) -> Result<Self::ContentType, String> {
        let (kind, _) = gio::content_type_guess(name, sample);
        Ok(kind.into())
    }

    fn is_a(&self, kind: &str, base: &str) -> Result<bool, String> {
        Ok(gio::content_type_is_a(kind, base))
    }
}

fn takes_files(app: &gio::AppInfo) -> bool {
    app.supports_files() || app.supports_uris()
}

fn launch(app: &gio::AppInfo, document: &CheckedDocument, context: Option<&gio::AppLaunchContext>) -> Result<(), String> {
    if !takes_files(app) {
        return Err("This app cannot open files".into());
    }
    // The system resolves the installed app and its argument quoting. Never
    // launch the document itself, construct command text, or set an association.
    let file = gio::File::for_path(document.path());
    app.launch(&[file], context)
        .map_err(|_| format!("{} could not open this file", app.display_name()))
}

#[tauri::command]
pub(crate) async fn open_file(window: tauri::Window, path: String) -> Result<(), String> {
    if window.label() != "main" {
        return Err("This file belongs to the main window".into());
    }
    async_runtime::spawn_blocking(move || {
        let document = CheckedDocument::prepare(PathBuf::from(path), &GioMime)?;
        let app = gio::AppInfo::default_for_type(document.content_type(), false)
            .filter(takes_files)
            .ok_or("No default app is set for this file type. Use Open with to choose an app.")?;
        let _rebound = document.verify()?;
        launch(&app, &document, None)
    }).await.map_err(|_| "Opening the file was interrupted".to_owned())?
}

struct ChooserSlot;

impl Drop for ChooserSlot {
    fn drop(&mut self) {
        CHOOSER_OPEN.store(false, Ordering::Release);
    }
}

type Reply = async_runtime::Sender<Result<(), String>>;

#[tauri::command]
pub(crate) async fn open_file_with(window: tauri::Window, path: String) -> Result<(), String> {
    if window.label() != "main" {
        return Err("This file belongs to the main window".into());
    }
    CHOOSER_OPEN.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "An app chooser is already open")?;
    let _slot = ChooserSlot;
    let document = async_runtime::spawn_blocking(move || CheckedDocument::prepare(PathBuf::from(path), &GioMime))
        .await.map_err(|_| "Could not check this file")??;
    let (reply, mut receiver) = async_runtime::channel(1);
    let parent = window.clone();
    window.run_on_main_thread(move || {
        let Ok(parent) = parent.gtk_window() else {
            let _ = reply.try_send(Err("The system app chooser is unavailable".into()));
            return;
        };
        show_chooser(&parent, document, reply);
    }).map_err(|_| "The system app chooser is unavailable")?;
    receiver.recv().await.ok_or("The system app chooser closed unexpectedly")?
}

fn show_chooser(parent: &impl IsA<gtk::Window>, document: CheckedDocument, reply: Reply) {
    let picker = gtk::AppChooserWidget::new(document.content_type());
    picker.set_show_default(true);
    picker.set_show_recommended(true);
    picker.set_show_fallback(true);
    picker.set_show_other(true);
    if !picker.app_info().is_some_and(|app| takes_files(&app)) {
        let _ = reply.try_send(Err("No installed desktop app can open this file".into()));
        return;
    }

    // GtkAppChooserDialog can update the app's last-used association in its
    // stock response handler. Use the list widget in a plain, one-time dialog.
    let dialog = gtk::Dialog::with_buttons(
        Some("Open with"),
        Some(parent),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[("Cancel", gtk::ResponseType::Cancel), ("Open", gtk::ResponseType::Accept)],
    );
    dialog.set_default_size(440, 420);
    let label = gtk::Label::new(document.path().file_name().and_then(|name| name.to_str()));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_tooltip_text(document.path().to_str());
    label.set_margin_start(12);
    label.set_margin_end(12);
    label.set_margin_top(12);
    label.set_margin_bottom(6);
    let content = dialog.content_area();
    content.pack_start(&label, false, false, 0);
    content.pack_start(&picker, true, true, 0);

    let pending = Rc::new(RefCell::new(Some((document, reply))));
    let on_destroy = pending.clone();
    dialog.connect_destroy(move |_| {
        if let Some((_, reply)) = on_destroy.borrow_mut().take() {
            let _ = reply.try_send(Ok(()));
        }
    });
    dialog.connect_response(move |dialog, response| {
        let next = pending.borrow_mut().take();
        let Some((document, reply)) = next else { return; };
        let app = (response == gtk::ResponseType::Accept).then(|| picker.app_info()).flatten();
        let launch_context = gtk::prelude::WidgetExt::display(dialog).app_launch_context();
        // The dialog and its children are not accessed after destruction.
        // The re-entrant destroy signal sees that the pending reply was taken.
        unsafe { dialog.destroy(); }
        if response != gtk::ResponseType::Accept {
            let _ = reply.try_send(Ok(()));
            return;
        }
        let Some(app) = app else {
            let _ = reply.try_send(Err("Choose an installed desktop app".into()));
            return;
        };
        glib::MainContext::default().spawn_local(async move {
            let rebound = async_runtime::spawn_blocking(move || {
                let rebound = document.verify()?;
                Ok::<_, String>((document, rebound))
            }).await;
            let result = match rebound {
                Ok(Ok((document, _rebound))) => launch(
                    &app, &document, launch_context.as_ref().map(|context| context.upcast_ref()),
                ),
                Ok(Err(error)) => Err(error),
                Err(_) => Err("Opening the file was interrupted".into()),
            };
            let _ = reply.try_send(result);
        });
    });
    dialog.show_all();
}
