//! Open a checked document through a desktop application, not as a program.
use crate::workspace_paths_linux;
use gtk::{gio, gio::prelude::AppInfoExt, glib, prelude::*};
use std::{
    cell::RefCell,
    fs::{File, Metadata},
    io::{Read, Seek},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::async_runtime;

const SNIFF_BYTES: u64 = 16 * 1024;
const CHANGED: &str = "The file changed. Open it again from its current folder.";
const PROGRAM: &str = "Wanderer does not open programs, scripts, or launchers on Linux.";
static CHOOSER_OPEN: AtomicBool = AtomicBool::new(false);

#[derive(PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    mode: u32,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    fn read(file: &File) -> Result<Self, String> {
        let metadata = file.metadata().map_err(|_| "This file is unavailable")?;
        Ok(Self::of(&metadata))
    }

    fn of(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            mode: metadata.mode(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

struct CheckedDocument {
    path: PathBuf,
    held: File,
    stamp: Stamp,
    content_type: String,
}

impl CheckedDocument {
    fn prepare(path: PathBuf) -> Result<Self, String> {
        if !path.is_absolute()
            || ["/proc", "/sys", "/dev"].iter().any(|&root| path.starts_with(root))
            || !path.to_str().is_some_and(|value| !value.contains('\0'))
        {
            return Err("Choose an ordinary local file".into());
        }
        if is_program_extension(&path) {
            return Err(PROGRAM.into());
        }
        let held = workspace_paths_linux::regular_file(&path)?;
        let stamp = Stamp::read(&held)?;
        if stamp.mode & 0o111 != 0 {
            return Err(PROGRAM.into());
        }
        let prefix = sample(&held)?;
        let (sniffed, _) = gio::content_type_guess(None::<&Path>, prefix.as_slice());
        let (content_type, _) = gio::content_type_guess(Some(&path), prefix.as_slice());
        if prefix.starts_with(b"#!")
            || prefix.starts_with(b"\x7fELF")
            || desktop_header(&prefix)
            || is_program_type(&sniffed)
            || is_program_type(&content_type)
        {
            return Err(PROGRAM.into());
        }
        if Stamp::read(&held)? != stamp {
            return Err(CHANGED.into());
        }
        Ok(Self {
            path,
            held,
            stamp,
            content_type: content_type.into(),
        })
    }

    fn verify(&self) -> Result<File, String> {
        // Keep the original identity alive during the chooser and bind the
        // exact, no-link name again right before handoff. The recipient opens
        // an ordinary local path in its own process after handoff.
        let rebound = workspace_paths_linux::regular_file(&self.path).map_err(|_| CHANGED)?;
        if Stamp::read(&self.held)? != self.stamp || Stamp::read(&rebound)? != self.stamp {
            return Err(CHANGED.into());
        }
        Ok(rebound)
    }
}

fn sample(mut file: &File) -> Result<Vec<u8>, String> {
    // No file contents are sent to GTK or the frontend; look at a prefix of
    // the checked handle only for system MIME matching and launch safeguards.
    file.rewind().map_err(|_| "This file could not be checked")?;
    let mut prefix = Vec::new();
    file.take(SNIFF_BYTES).read_to_end(&mut prefix)
        .map_err(|_| "This file could not be checked")?;
    Ok(prefix)
}

fn desktop_header(data: &[u8]) -> bool {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    data.split(|&byte| byte == b'\n').map(|line| line.trim_ascii())
        .find(|line| !line.is_empty() && !line.starts_with(b"#"))
        .is_some_and(|line| line == b"[Desktop Entry]")
}

fn is_program_extension(path: &Path) -> bool {
    let suffix = path.extension().and_then(|value| value.to_str()).unwrap_or_default();
    matches!(suffix.to_ascii_lowercase().as_str(),
        "exe" | "com" | "dll" | "scr" | "pif" | "msi" | "msp" | "appimage" | "desktop"
        | "lnk" | "url" | "webloc" | "command" | "jar" | "class" | "sh" | "bash" | "zsh"
        | "ksh" | "fish" | "csh" | "tcsh" | "bat" | "cmd" | "ps1" | "psm1" | "vbs"
        | "vbe" | "wsf" | "wsh" | "hta")
}

fn is_program_type(kind: &str) -> bool {
    // GLib's broader can-be-executable flag includes plain text. Check the
    // program/launcher families without excluding ordinary text documents.
    [
        "application/x-executable", "application/x-pie-executable", "application/x-sharedlib",
        "application/vnd.microsoft.portable-executable", "application/x-ms-dos-executable",
        "application/x-msdownload", "application/x-msi", "application/x-desktop",
        "application/x-ms-shortcut", "application/x-shellscript", "text/x-shellscript",
        "application/x-java-archive", "application/java-archive",
        "application/x-iso9660-appimage", "application/vnd.appimage",
    ].iter().any(|base| gio::content_type_is_a(kind, base))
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
    let file = gio::File::for_path(&document.path);
    app.launch(&[file], context)
        .map_err(|_| format!("{} could not open this file", app.display_name()))
}

#[tauri::command]
pub(crate) async fn open_file(window: tauri::Window, path: String) -> Result<(), String> {
    if window.label() != "main" {
        return Err("This file belongs to the main window".into());
    }
    async_runtime::spawn_blocking(move || {
        let document = CheckedDocument::prepare(PathBuf::from(path))?;
        let app = gio::AppInfo::default_for_type(&document.content_type, false)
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
    let document = async_runtime::spawn_blocking(move || CheckedDocument::prepare(PathBuf::from(path)))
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
    let picker = gtk::AppChooserWidget::new(&document.content_type);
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
    let label = gtk::Label::new(document.path.file_name().and_then(|name| name.to_str()));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_tooltip_text(document.path.to_str());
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
