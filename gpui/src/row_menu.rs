//! Context actions on confirmed visible file and sidebar rows. Menu commands only open existing
//! checked workflows or edit the Pins preference; no target mutation is dispatched.
use super::*;
use crate::sidebar_view::Section;
#[cfg(target_os = "linux")]
use std::path::Path;
use wanderer_gpui::panes::EditPathOrigin;
#[cfg(target_os = "linux")]
use wanderer_gpui::panes::{
    ActiveFolderOrigin, CompressSelection, OrdinarySelectionOrigin, PaneTypesOrigin,
};

const WIDTH: f32 = 220.;
const ROW_HEIGHT: f32 = 34.;
const PADDING: f32 = 6.;
const REVEAL_DURATION: Duration = Duration::from_millis(110);
const REVEAL_OFFSET: f32 = 4.;

#[derive(Debug, PartialEq)]
struct Reveal {
    row_offset: f32,
    opacity: f32,
    animating: bool,
}

fn reveal(elapsed: Duration, opens_above: bool, reduced_motion: bool) -> Reveal {
    if reduced_motion || elapsed >= REVEAL_DURATION {
        return Reveal {
            row_offset: 0.,
            opacity: 1.,
            animating: false,
        };
    }
    let t = elapsed.as_secs_f32() / REVEAL_DURATION.as_secs_f32();
    let remaining = (1. - t).powi(3);
    Reveal {
        row_offset: REVEAL_OFFSET * remaining * if opens_above { 1. } else { -1. },
        opacity: 1. - 0.28 * remaining,
        animating: true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    OpenFolder,
    #[cfg(target_os = "linux")]
    OpenFolderInNewTab,
    #[cfg(target_os = "linux")]
    OpenDocument,
    #[cfg(target_os = "linux")]
    OpenWith,
    Preview,
    CopyOrMove,
    #[cfg(target_os = "linux")]
    Duplicate,
    #[cfg(target_os = "linux")]
    CreateZip,
    #[cfg(target_os = "linux")]
    CompressSelection,
    #[cfg(target_os = "linux")]
    ExtractAll,
    #[cfg(target_os = "linux")]
    Rename,
    RemovePin,
    Refresh,
    EditPath,
    #[cfg(target_os = "linux")]
    NewFolder,
}

impl Command {
    fn label(self) -> &'static str {
        match self {
            Self::OpenFolder => "Open folder",
            #[cfg(target_os = "linux")]
            Self::OpenFolderInNewTab => "Open in new tab",
            #[cfg(target_os = "linux")]
            Self::OpenDocument => "Open document",
            #[cfg(target_os = "linux")]
            Self::OpenWith => "Open with",
            Self::Preview => "Quick Preview",
            Self::CopyOrMove => "Copy / Move…",
            #[cfg(target_os = "linux")]
            Self::Duplicate => "Duplicate…",
            #[cfg(target_os = "linux")]
            Self::CreateZip => "Compress…",
            #[cfg(target_os = "linux")]
            Self::CompressSelection => "Compress…",
            #[cfg(target_os = "linux")]
            Self::ExtractAll => "Extract All…",
            #[cfg(target_os = "linux")]
            Self::Rename => "Rename…",
            Self::RemovePin => "Remove pin",
            Self::Refresh => "Refresh folder",
            Self::EditPath => "Edit path…",
            #[cfg(target_os = "linux")]
            Self::NewFolder => "New Folder…",
        }
    }
}

#[derive(Clone, Copy)]
enum Subject {
    FileRow {
        kind: Kind,
        #[cfg(target_os = "linux")]
        can_open_document: bool,
        #[cfg(target_os = "linux")]
        can_duplicate: bool,
    },
    Background,
    #[cfg(target_os = "linux")]
    CompressSelection,
    Sidebar {
        section: Section,
        can_unpin: bool,
        #[cfg(target_os = "linux")]
        can_open_new_tab: bool,
    },
}

impl Subject {
    fn actions(self) -> &'static [Command] {
        match self {
            Self::FileRow {
                kind: Kind::Folder, ..
            } => &[Command::OpenFolder],
            #[cfg(target_os = "linux")]
            Self::FileRow {
                kind: Kind::File,
                can_open_document: true,
                can_duplicate: true,
            } => &[
                Command::OpenDocument,
                Command::OpenWith,
                Command::Preview,
                Command::CopyOrMove,
                Command::Duplicate,
                Command::CreateZip,
            ],
            #[cfg(target_os = "linux")]
            Self::FileRow {
                kind: Kind::File,
                can_open_document: false,
                can_duplicate: true,
            } => &[
                Command::Preview,
                Command::CopyOrMove,
                Command::Duplicate,
                Command::CreateZip,
            ],
            #[cfg(target_os = "linux")]
            Self::FileRow {
                kind: Kind::File,
                can_open_document: true,
                can_duplicate: false,
            } => &[
                Command::OpenDocument,
                Command::OpenWith,
                Command::Preview,
                Command::CopyOrMove,
                Command::CreateZip,
            ],
            #[cfg(target_os = "linux")]
            Self::FileRow {
                kind: Kind::File, ..
            } => &[Command::Preview, Command::CopyOrMove, Command::CreateZip],
            #[cfg(not(target_os = "linux"))]
            Self::FileRow {
                kind: Kind::File, ..
            } => &[Command::Preview, Command::CopyOrMove],
            Self::FileRow {
                kind: Kind::Link, ..
            } => &[],
            #[cfg(target_os = "linux")]
            Self::CompressSelection => &[Command::CompressSelection],
            Self::Background => &[
                #[cfg(target_os = "linux")]
                Command::NewFolder,
                Command::Refresh,
                Command::EditPath,
            ],
            #[cfg(target_os = "linux")]
            Self::Sidebar {
                section: Section::Pins,
                can_unpin: true,
                can_open_new_tab: true,
            } => &[
                Command::OpenFolder,
                Command::OpenFolderInNewTab,
                Command::RemovePin,
            ],
            #[cfg(target_os = "linux")]
            Self::Sidebar {
                can_open_new_tab: true,
                ..
            } => &[Command::OpenFolder, Command::OpenFolderInNewTab],
            Self::Sidebar {
                section: Section::Pins,
                can_unpin: true,
                ..
            } => &[Command::OpenFolder, Command::RemovePin],
            Self::Sidebar { .. } => &[Command::OpenFolder],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::FileRow { .. } => "File actions",
            Self::Background => "Folder actions",
            #[cfg(target_os = "linux")]
            Self::CompressSelection => "Compress selected files",
            Self::Sidebar {
                section: Section::Places,
                ..
            } => "Place actions",
            Self::Sidebar {
                section: Section::Pins,
                ..
            } => "Pinned folder actions",
        }
    }
}

fn menu_axis(pointer: f32, extent: f32, length: f32) -> f32 {
    let wished = if pointer + length + PADDING > extent {
        pointer - length
    } else {
        pointer
    };
    wished.clamp(PADDING, (extent - length - PADDING).max(PADDING))
}

#[cfg(target_os = "linux")]
fn can_offer_folder_pin(subject: Subject, path: &Path, folder: &Path) -> bool {
    matches!(
        subject,
        Subject::FileRow {
            kind: Kind::Folder,
            ..
        }
    ) && path.parent().map(Path::as_os_str) == Some(folder.as_os_str())
}

#[cfg(target_os = "linux")]
struct PinOffer {
    selection: OrdinarySelectionOrigin,
    projection: PaneTypesOrigin,
    sidebar_revision: u64,
    press: Option<PinPress>,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq)]
struct PinPress(gpui::Point<gpui::Pixels>);

#[cfg(target_os = "linux")]
impl PinPress {
    fn capture(event: &gpui::MouseDownEvent) -> Option<Self> {
        (event.button == gpui::MouseButton::Left
            && event.click_count == 1
            && !event.first_mouse
            && !event.modifiers.modified())
        .then_some(Self(event.position))
    }

    fn completes(self, event: &gpui::ClickEvent) -> bool {
        matches!(event, gpui::ClickEvent::Mouse(click)
            if Self::capture(&click.down) == Some(self)
                && click.up.button == gpui::MouseButton::Left
                && click.up.click_count == 1
                && !click.up.modifiers.modified())
    }
}

pub(super) struct RowMenu {
    origin: EditPathOrigin,
    row: PathBuf,
    subject: Subject,
    point: gpui::Point<gpui::Pixels>,
    focus: FocusHandle,
    current: usize,
    opened: Instant,
    #[cfg(target_os = "linux")]
    duplicate: Option<crate::file_action_dialog::DuplicateOffer>,
    #[cfg(target_os = "linux")]
    compress: Option<CompressSelection>,
    #[cfg(target_os = "linux")]
    extract_all: Option<OrdinarySelectionOrigin>,
    #[cfg(target_os = "linux")]
    rename: Option<OrdinarySelectionOrigin>,
    #[cfg(target_os = "linux")]
    pin: Option<PinOffer>,
    #[cfg(target_os = "linux")]
    _pin_window_leases: Vec<Subscription>,
    #[cfg(target_os = "linux")]
    sidebar_tab_origin: Option<(ActiveFolderOrigin, u64)>,
    #[cfg(target_os = "linux")]
    restore_sidebar_keyboard: bool,
    #[cfg(target_os = "linux")]
    _sidebar_tab_bounds: Option<Subscription>,
}

impl RowMenu {
    fn actions(&self) -> Vec<Command> {
        let base = self.subject.actions().iter().copied();
        #[cfg(target_os = "linux")]
        let base = base.chain(self.rename.as_ref().map(|_| Command::Rename))
            .chain(self.extract_all.as_ref().map(|_| Command::ExtractAll));
        base.collect()
    }
}

impl Browser {
    pub(super) fn workspace_modal_open(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.crumb_picker.open() {
            return true;
        }
        self.workspace_dialog.is_some() || self.other_workspace_modal_open()
    }

    pub(super) fn other_workspace_modal_open(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.single_rename.is_some() {
            return true;
        }
        self.other_workspace_modal_excluding_single_rename()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn single_rename_conflicting_modal(&self) -> bool {
        self.crumb_picker.open() || self.workspace_dialog.is_some()
            || self.other_workspace_modal_excluding_single_rename()
    }

    fn other_workspace_modal_excluding_single_rename(&self) -> bool {
        #[cfg(all(test, target_os = "linux"))]
        if self
            .native_draft
            .as_ref()
            .is_some_and(browser_draft_test::Fixture::owns_input)
        {
            return true;
        }
        self.settings.is_open()
            || self.batch_rename.is_some()
            || self.path_edit.is_some()
            || self.search_dialog.is_some()
            || self.file_action_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
            || self.compare_dialog.is_some()
            || {
                #[cfg(target_os = "linux")]
                {
                    self.appimage_dialog.is_some()
                        || self.new_folder.is_some()
                        || self.zip_create.is_some()
                        || self.linux_open_with.is_some()
                }
                #[cfg(not(target_os = "linux"))]
                {
                    false
                }
            }
    }

    pub(super) fn row_context(
        &mut self,
        view: &VisualSelectionOrigin,
        path: PathBuf,
        point: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_plain_row_click = None;
        let pane = view.pane();
        let was_active = self.state.active_id() == pane;
        #[cfg(target_os = "linux")]
        if !self.workspace_modal_open()
            && window.is_visible()
            && window.is_window_active()
            && pane == self.state.active_id()
            && self.state.is_visual_selection_current(view)
            && self.state.active().tab().visual_selected(&path)
            && let Some(compress) = self.state.compress_selection()
            && let Some(origin) = self.state.edit_path_origin()
        {
            self.open_row_menu(origin, path, Subject::CompressSelection, false, point, window, cx);
            if self.state.is_compress_selection_current(&compress) {
                if let Some(menu) = &mut self.row_menu {
                    menu.compress = Some(compress);
                }
            } else {
                self.dismiss_row_menu(window, cx);
            }
            return;
        }
        if self.workspace_modal_open()
            || self
                .state
                .get(pane)
                .is_none_or(|workspace| workspace.tab().visual_selection_active())
            || !self.state.choose_visible_single(view, &path)
            || !self.state.activate(pane)
        {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let Some(row) = self.state.active().tab().actionable_single() else {
            return;
        };
        let subject = Subject::FileRow {
            kind: row.kind,
            #[cfg(target_os = "linux")]
            can_open_document: wanderer_gpui::desktop_open::supports_linux_default(&path),
            #[cfg(target_os = "linux")]
            can_duplicate: false,
        };
        if subject.actions().is_empty() {
            self.dismiss_row_menu(window, cx);
            cx.notify();
            return;
        }
        self.open_row_menu(origin, path, subject, was_active, point, window, cx);
    }

    pub(super) fn background_context(
        &mut self,
        pane: PaneId,
        point: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open() || !self.state.activate(pane) {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        // Leave the selected item intact: these actions target the checked
        // current folder, not the selected child or the other pane.
        let path = origin.base().to_path_buf();
        self.open_row_menu(origin, path, Subject::Background, false, point, window, cx);
    }

    pub(super) fn sidebar_context(
        &mut self,
        section: Section,
        path: PathBuf,
        point: gpui::Point<gpui::Pixels>,
        _restore_sidebar_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open() || !self.sidebar_row_current(section, &path) {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let can_unpin = section == Section::Pins && self.sidebar_pin_can_remove(&path);
        self.open_row_menu(
            origin,
            path,
            Subject::Sidebar {
                section,
                can_unpin,
                #[cfg(target_os = "linux")]
                can_open_new_tab: false,
            },
            false,
            point,
            window,
            cx,
        );
        #[cfg(target_os = "linux")]
        if _restore_sidebar_keyboard && let Some(menu) = &mut self.row_menu {
            menu.restore_sidebar_keyboard = true;
        }
    }

    #[cfg(target_os = "linux")]
    fn pin_row_offer(
        &self,
        kind: Subject,
        path: &Path,
        folder: &Path,
        window: &Window,
    ) -> Option<PinOffer> {
        if !can_offer_folder_pin(kind, path, folder)
            || !window.is_visible()
            || !window.is_window_active()
        {
            return None;
        }
        let (width, height) = self.file_frame(window).pane_size(self.state.active_id());
        if width < 1. || height < 1. {
            return None;
        }
        let (selection, row) = self.state.ordinary_selection_origin()?;
        if row.kind != Kind::Folder || row.path.as_os_str() != path.as_os_str() {
            return None;
        }
        Some(PinOffer {
            selection,
            projection: self.state.folder_types_origin()?,
            sidebar_revision: self.sidebar_pin_add_revision(path)?,
            press: None,
        })
    }

    #[cfg(target_os = "linux")]
    fn pin_offer_current(&self, menu: &RowMenu, window: &Window) -> bool {
        let Some(offer) = &menu.pin else { return false };
        if !menu.focus.is_focused(window)
            || self.workspace_modal_open()
            || !self.state.is_edit_path_current(&menu.origin)
            || !self.state.is_folder_types_current(&offer.projection)
        {
            return false;
        }
        self.pin_row_offer(menu.subject, &menu.row, menu.origin.base(), window)
            .is_some_and(|actual| {
                actual.selection == offer.selection
                    && actual.sidebar_revision == offer.sidebar_revision
            })
    }

    #[cfg(target_os = "linux")]
    fn retire_context_offers(&mut self, instance: &FocusHandle, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.row_menu
            && &menu.focus == instance
        {
            let pin = menu.pin.take().is_some();
            let duplicate = menu.duplicate.take().is_some();
            let compress = menu.compress.take().is_some();
            let extract_all = menu.extract_all.take().is_some();
            let rename = menu.rename.take().is_some();
            if extract_all || rename {
                menu.current = menu.current.min(menu.subject.actions().len() - 1);
            }
            if pin || duplicate || compress || extract_all || rename {
                cx.notify();
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn pin_press_slot(&mut self, instance: &FocusHandle) -> Option<&mut Option<PinPress>> {
        let menu = self
            .row_menu
            .as_mut()
            .filter(|menu| &menu.focus == instance)?;
        Some(&mut menu.pin.as_mut()?.press)
    }

    #[cfg(target_os = "linux")]
    fn press_pin_offer(
        &mut self,
        instance: &FocusHandle,
        event: &gpui::MouseDownEvent,
        window: &Window,
    ) {
        let press = self.row_menu.as_ref().and_then(|menu| {
            if &menu.focus != instance || !self.pin_offer_current(menu, window) {
                return None;
            }
            PinPress::capture(event)
        });
        if let Some(slot) = self.pin_press_slot(instance) {
            *slot = press;
        }
    }

    #[cfg(target_os = "linux")]
    fn release_pin_offer(
        &mut self,
        instance: &FocusHandle,
        event: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .pin_press_slot(instance)
            .and_then(Option::take)
            .is_some_and(|press| press.completes(event))
            || !self
                .row_menu
                .as_ref()
                .is_some_and(|menu| self.pin_offer_current(menu, window))
        {
            return;
        }
        let Some(menu) = self.row_menu.take() else {
            return;
        };
        let Some(offer) = menu.pin else { return };
        self.focus.focus(window, cx);
        self.add_sidebar_pin_from_menu(menu.row, offer.sidebar_revision, cx);
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn pin_pointer_row(&self, instance: &FocusHandle, cx: &Context<Self>) -> gpui::Stateful<Div> {
        // Kept outside the old keyboard action list: its key-down handler
        // dismisses immediately, and a held Enter could then reach File Open.
        let press = instance.clone();
        let release = instance.clone();
        let outside = instance.clone();
        let palette = workspace_palette::get(cx);
        div()
            .id("pin-folder-context-click")
            .role(gpui::Role::MenuItem)
            .aria_label("Pin folder")
            .h(px(ROW_HEIGHT))
            .px_2()
            .flex()
            .items_center()
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.bg(rgb(palette.control_hover)))
            .child("Pin folder")
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event, w, _| {
                    this.press_pin_offer(&press, event, w);
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    if let Some(slot) = this.pin_press_slot(&outside) {
                        *slot = None;
                    }
                }),
            )
            .on_click(cx.listener(move |this, event, w, cx| {
                this.release_pin_offer(&release, event, w, cx);
            }))
    }

    fn open_row_menu(
        &mut self,
        origin: EditPathOrigin,
        row: PathBuf,
        subject: Subject,
        #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] active_file_tools: bool,
        point: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_tab_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_dock_drag(cx);
        self.cancel_resize();
        self.cancel_dock_resize();
        self.sort_menu = None;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        #[cfg(target_os = "linux")]
        let (subject, sidebar_tab_origin) = match subject {
            Subject::Sidebar {
                section, can_unpin, ..
            } => {
                let origin = self
                    .state
                    .active_folder_origin()
                    .zip(self.sidebar_tab_row_revision(section, &row, window));
                (
                    Subject::Sidebar {
                        section,
                        can_unpin,
                        can_open_new_tab: origin.is_some(),
                    },
                    origin,
                )
            }
            _ => (subject, None),
        };
        #[cfg(target_os = "linux")]
        let (subject, duplicate) = match subject {
            Subject::FileRow {
                kind: Kind::File,
                can_open_document,
                ..
            } if window.is_window_active() => {
                let offer = self.duplicate_offer();
                (
                    Subject::FileRow {
                        kind: Kind::File,
                        can_open_document,
                        can_duplicate: offer.is_some(),
                    },
                    offer,
                )
            }
            _ => (subject, None),
        };
        #[cfg(target_os = "linux")]
        let sidebar_tab_bounds = sidebar_tab_origin.as_ref().map(|_| {
            let instance = focus.clone();
            cx.observe_window_bounds(window, move |this, _, _| {
                // A resize can hide the source then expose an identical row.
                // Older menu actions keep their existing resize behavior.
                if let Some(menu) = &mut this.row_menu
                    && menu.focus == instance
                {
                    menu.sidebar_tab_origin = None;
                }
            })
        });
        #[cfg(target_os = "linux")]
        let pin = self.pin_row_offer(subject, &row, origin.base(), window);
        #[cfg(target_os = "linux")]
        let rename = if active_file_tools
            && matches!(subject, Subject::FileRow { kind: Kind::File, .. })
            && window.is_window_active()
            && window.is_visible()
        {
            self.state.ordinary_selection_origin()
                .filter(|(_, chosen)| chosen.path.as_os_str() == row.as_os_str()
                    && row.file_name().and_then(|leaf| leaf.to_str()) == Some(&chosen.name))
                .map(|(origin, _)| origin)
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        let extract_all = rename.as_ref().filter(|_| {
            row.extension().and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        }).cloned();
        #[cfg(target_os = "linux")]
        let mut pin_window_leases = Vec::new();
        #[cfg(target_os = "linux")]
        if pin.is_some() || duplicate.is_some() || rename.is_some() || extract_all.is_some() || matches!(subject, Subject::CompressSelection) {
            let instance = focus.clone();
            pin_window_leases.push(cx.observe_window_bounds(window, move |this, _, cx| {
                this.retire_context_offers(&instance, cx);
            }));
            let instance = focus.clone();
            pin_window_leases.push(cx.observe_window_activation(
                window,
                move |this, window, cx| {
                    if !window.is_window_active() {
                        this.retire_context_offers(&instance, cx);
                    }
                },
            ));
            let instance = focus.clone();
            pin_window_leases.push(cx.observe_window_visibility(window, move |this, _, _, cx| {
                this.retire_context_offers(&instance, cx);
            }));
            let instance = focus.clone();
            pin_window_leases.push(cx.on_blur(&focus, window, move |this, _, cx| {
                this.retire_context_offers(&instance, cx);
            }));
        }
        self.row_menu = Some(RowMenu {
            origin,
            row,
            subject,
            point,
            focus,
            current: 0,
            opened: Instant::now(),
            #[cfg(target_os = "linux")]
            duplicate,
            #[cfg(target_os = "linux")]
            compress: None,
            #[cfg(target_os = "linux")]
            extract_all,
            #[cfg(target_os = "linux")]
            rename,
            #[cfg(target_os = "linux")]
            pin,
            #[cfg(target_os = "linux")]
            _pin_window_leases: pin_window_leases,
            #[cfg(target_os = "linux")]
            sidebar_tab_origin,
            #[cfg(target_os = "linux")]
            restore_sidebar_keyboard: false,
            #[cfg(target_os = "linux")]
            _sidebar_tab_bounds: sidebar_tab_bounds,
        });
        cx.notify();
    }

    pub(super) fn keyboard_row_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.open_focused_sidebar_context(window, cx) {
            return;
        }
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        if tab.visual_selection_active() {
            return;
        }
        let viewport = window.viewport_size();
        let center = point(viewport.width / 2., viewport.height / 2.);
        if let Some(row) = tab.actionable_single() {
            let path = row.path.clone();
            if let Some(view) = self.state.visual_selection_origin(pane) {
                self.row_context(&view, path, center, window, cx);
            }
        } else {
            self.background_context(pane, center, window, cx);
        }
    }

    fn dismiss_row_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.row_menu.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn commit_row_menu(
        &mut self,
        command: Command,
        instance: &FocusHandle,
        #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] pointer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A delayed callback from a retired menu cannot close or use a
        // replacement menu, even if it happens to show the same target.
        if self
            .row_menu
            .as_ref()
            .is_none_or(|menu| &menu.focus != instance)
        {
            return;
        }
        #[cfg(target_os = "linux")]
        let tab_menu_focused = self
            .row_menu
            .as_ref()
            .is_some_and(|menu| menu.focus.is_focused(window));
        let Some(menu) = self.row_menu.take() else {
            return;
        };
        self.focus.focus(window, cx);
        cx.notify();
        if !menu.actions().contains(&command)
            || !self.state.is_edit_path_current(&menu.origin)
            || self.workspace_modal_open()
        {
            return;
        }
        match menu.subject {
            Subject::FileRow { kind, .. } => {
                let tab = self.state.active().tab();
                if tab
                    .actionable_single()
                    .is_none_or(|row| row.path != menu.row || row.kind != kind)
                {
                    return;
                }
            }
            #[cfg(target_os = "linux")]
            Subject::CompressSelection => {
                if !tab_menu_focused
                    || !window.is_window_active()
                    || !window.is_visible()
                    || !self.state.active().tab().visual_selected(&menu.row)
                    || !menu
                        .compress
                        .as_ref()
                        .is_some_and(|offer| self.state.is_compress_selection_current(offer))
                {
                    return;
                }
            }
            Subject::Background => {
                if menu.origin.base() != menu.row {
                    return;
                }
            }
            Subject::Sidebar { section, .. } => {
                if !self.sidebar_row_current(section, &menu.row) {
                    return;
                }
            }
        }
        match command {
            Command::OpenFolder => self.go(menu.row, Intent::Open, cx),
            #[cfg(target_os = "linux")]
            Command::OpenFolderInNewTab => {
                if let Subject::Sidebar { section, .. } = menu.subject
                    && tab_menu_focused
                    && let Some((origin, revision)) = menu.sidebar_tab_origin
                    && self.state.is_active_folder_current(&origin)
                    && self.sidebar_tab_row_revision(section, &menu.row, window) == Some(revision)
                {
                    self.open_primary_tab(Some(menu.row), cx);
                }
            }
            #[cfg(target_os = "linux")]
            Command::OpenDocument => self.open_linux_document(menu.row, cx),
            #[cfg(target_os = "linux")]
            Command::OpenWith => self.open_linux_with(menu.row, window, cx),
            Command::Preview => self.toggle_quick_preview(window, cx),
            Command::CopyOrMove => self.open_file_action_dialog(window, cx),
            #[cfg(target_os = "linux")]
            Command::Duplicate => {
                if tab_menu_focused && let Some(offer) = menu.duplicate {
                    self.open_duplicate_dialog(offer, window, cx);
                }
            }
            #[cfg(target_os = "linux")]
            Command::CreateZip if tab_menu_focused => self.open_zip_create(window, cx),
            #[cfg(target_os = "linux")]
            Command::CreateZip => {}
            #[cfg(target_os = "linux")]
            Command::CompressSelection => {
                if let Some(offer) = menu.compress {
                    self.open_compress_selection(offer, window, cx);
                }
            }
            #[cfg(target_os = "linux")]
            Command::ExtractAll => {
                if tab_menu_focused && let Some(offer) = menu.extract_all {
                    self.open_extract_all_from_row(offer, &menu.row, window, cx);
                }
            }
            #[cfg(target_os = "linux")]
            Command::Rename => {
                if tab_menu_focused && let Some(offer) = menu.rename {
                    self.open_single_rename(offer, menu.row, pointer, window, cx);
                }
            }
            Command::RemovePin => self.remove_sidebar_pin(&menu.row, cx),
            Command::Refresh => self.go_in(menu.origin.key().0, menu.row, Intent::Refresh, cx),
            Command::EditPath => self.open_path_edit(window, cx),
            #[cfg(target_os = "linux")]
            Command::NewFolder => self.open_new_folder(window, cx),
        }
    }

    pub(super) fn row_context_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let menu = self.row_menu.as_ref()?;
        let actions = menu.actions();
        #[cfg(target_os = "linux")]
        let pin = self
            .pin_offer_current(menu, window)
            .then(|| self.pin_pointer_row(&menu.focus, cx));
        #[cfg(not(target_os = "linux"))]
        let pin: Option<gpui::Stateful<Div>> = None;
        let keyboard_instance = menu.focus.clone();
        let pointer_instance = menu.focus.clone();
        #[cfg(target_os = "linux")]
        let reset_pin_press = menu.focus.clone();
        #[cfg(target_os = "linux")]
        let reset_pin_release = menu.focus.clone();
        #[cfg(target_os = "linux")]
        let reset_pin_modifiers = menu.focus.clone();
        let palette = workspace_palette::get(cx);
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 2. * PADDING)
            .min(WIDTH)
            .max(1.);
        let height =
            (actions.len() + usize::from(pin.is_some())) as f32 * ROW_HEIGHT + 2. * PADDING;
        let left = menu_axis(f32::from(menu.point.x), f32::from(viewport.width), width);
        let pointer_top = f32::from(menu.point.y);
        let top = menu_axis(pointer_top, f32::from(viewport.height), height);
        let reveal = reveal(
            menu.opened.elapsed(),
            top < pointer_top,
            self.reduce_motion(cx),
        );
        if reveal.animating {
            window.request_animation_frame();
        }
        let overlay = div();
        #[cfg(target_os = "linux")]
        let overlay = overlay
            .capture_any_mouse_down(cx.listener(move |this, _, _, _| {
                if let Some(slot) = this.pin_press_slot(&reset_pin_press) {
                    *slot = None;
                }
            }))
            .capture_any_mouse_up(cx.listener(move |this, event: &gpui::MouseUpEvent, _, _| {
                if (event.button != gpui::MouseButton::Left
                    || event.click_count != 1
                    || event.modifiers.modified())
                    && let Some(slot) = this.pin_press_slot(&reset_pin_release)
                {
                    *slot = None;
                }
            }))
            .on_modifiers_changed(cx.listener(
                move |this, event: &gpui::ModifiersChangedEvent, _, _| {
                    if event.modifiers.modified()
                        && let Some(slot) = this.pin_press_slot(&reset_pin_modifiers)
                    {
                        *slot = None;
                    }
                },
            ));
        Some(
            overlay
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        this.dismiss_row_menu(w, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(|this, _, w, cx| {
                        this.dismiss_row_menu(w, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    panel(cx, palette.control)
                        .border_color(gpui::Hsla::from(rgb(palette.line)).opacity(0.82))
                        .rounded(px(11.))
                        .id("file-context-menu")
                        .role(gpui::Role::Menu)
                        .aria_label(menu.subject.label())
                        .track_focus(&menu.focus)
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .p(px(PADDING))
                        .when(height > f32::from(viewport.height) - 2. * PADDING, |menu| {
                            menu.max_h(px((f32::from(viewport.height) - 2. * PADDING).max(1.)))
                                .overflow_y_scroll()
                        })
                        .shadow_lg()
                        .opacity(reveal.opacity)
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, cx| {
                            let Some(menu) = this
                                .row_menu
                                .as_mut()
                                .filter(|menu| menu.focus == keyboard_instance)
                            else {
                                return;
                            };
                            let actions = menu.actions();
                            let key = event.keystroke.key.as_str();
                            match key {
                                "down" | "up" => {
                                    let step = if key == "down" { 1 } else { actions.len() - 1 };
                                    menu.current = (menu.current + step) % actions.len();
                                    cx.notify();
                                }
                                "home" => {
                                    menu.current = 0;
                                    cx.notify();
                                }
                                "end" => {
                                    menu.current = actions.len() - 1;
                                    cx.notify();
                                }
                                "enter" | "space" => {
                                    let action = actions[menu.current];
                                    #[cfg(target_os = "linux")]
                                    // Space is also the global Quick Preview toggle: a
                                    // held Space must not navigate the newly opened Draft.
                                    if (matches!(action, Command::ExtractAll | Command::Rename) && key == "space")
                                        || (matches!(action, Command::CompressSelection | Command::ExtractAll | Command::Rename)
                                            && (event.is_held || event.keystroke.modifiers.modified()))
                                    {
                                        cx.stop_propagation();
                                        return;
                                    }
                                    this.commit_row_menu(action, &keyboard_instance, false, w, cx);
                                }
                                "escape" => {
                                    #[cfg(target_os = "linux")]
                                    let restore = menu.restore_sidebar_keyboard;
                                    this.dismiss_row_menu(w, cx);
                                    #[cfg(target_os = "linux")]
                                    if restore {
                                        this.restore_sidebar_keyboard(w, cx);
                                    }
                                }
                                "tab" => this.dismiss_row_menu(w, cx),
                                _ => {}
                            }
                            cx.stop_propagation();
                        }))
                        .children(actions.iter().copied().enumerate().map(|(i, command)| {
                            #[cfg(target_os = "linux")]
                            let shortcut = (command == Command::Rename)
                                .then(|| self.settings.shortcuts.active_chord_label(
                                    crate::shortcut_keys::ShortcutAction::RenameFile,
                                ))
                                .flatten();
                            // Only this row's paint moves. Its parent keeps the
                            // same pointer target, accessibility bounds and click.
                            const ROW_HOVER: &str = "file-context-option-hover";
                            let instance = pointer_instance.clone();
                            div()
                                .id(("file-context-option", i))
                                .group(ROW_HOVER)
                                .role(gpui::Role::MenuItem)
                                .aria_label(command.label())
                                .aria_selected(menu.current == i)
                                .relative()
                                .h(px(ROW_HEIGHT))
                                .cursor_pointer()
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .top(px(reveal.row_offset))
                                        .bottom(px(-reveal.row_offset))
                                        .px_2()
                                        .flex()
                                        .items_center()
                                        .rounded_md()
                                        .border_l_2()
                                        .border_color(if menu.current == i {
                                            rgb(palette.focus).into()
                                        } else {
                                            rgba(0)
                                        })
                                        .when(menu.current == i, |row| {
                                            row.bg(rgb(palette.accent_soft))
                                                .text_color(rgb(palette.accent_ink))
                                        })
                                        .group_hover(ROW_HOVER, |style| {
                                            style.bg(rgb(palette.control_hover))
                                        })
                                        .justify_between()
                                        .child(command.label())
                                        .children({
                                            #[cfg(target_os = "linux")]
                                            {
                                                shortcut.map(|label| {
                                                    div().text_xs().text_color(rgb(palette.muted)).child(label)
                                                })
                                            }
                                            #[cfg(not(target_os = "linux"))]
                                            { None::<Div> }
                                        }),
                                )
                                .on_click(cx.listener(move |this, _event, w, cx| {
                                    #[cfg(target_os = "linux")]
                                    if matches!(command, Command::CompressSelection | Command::ExtractAll | Command::Rename)
                                        && !crate::zip_create_view::deliberate(_event, w)
                                    {
                                        return;
                                    }
                                    this.commit_row_menu(command, &instance, true, w, cx)
                                }))
                        }))
                        .children(pin),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_stays_on_screen_and_opens_inward_near_an_edge() {
        assert_eq!(menu_axis(50., 500., 220.), 50.);
        assert_eq!(menu_axis(485., 500., 220.), 265.);
        assert_eq!(menu_axis(0., 200., 196.), 6.);
    }

    #[test]
    fn directional_reveal_settles_or_skips_without_crossing_its_anchor() {
        let initial = Duration::ZERO;
        let middle = REVEAL_DURATION / 2;
        let downward = reveal(initial, false, false);
        let upward = reveal(initial, true, false);
        assert_eq!(downward.row_offset, -4.);
        assert_eq!(upward.row_offset, 4.);
        assert_eq!(downward.opacity, upward.opacity);
        let after = reveal(middle, false, false);
        assert!(after.animating && after.row_offset > downward.row_offset);
        assert!(after.row_offset < 0. && after.opacity > downward.opacity);
        let settled = Reveal {
            row_offset: 0.,
            opacity: 1.,
            animating: false,
        };
        assert_eq!(reveal(REVEAL_DURATION, false, false), settled);
        assert_eq!(reveal(REVEAL_DURATION, true, false), settled);
        assert_eq!(reveal(initial, false, true), settled);
        assert_eq!(reveal(initial, true, true), settled);
    }

    #[test]
    fn links_are_not_offered_follow_or_write_actions() {
        assert!(
            Subject::FileRow {
                kind: Kind::Link,
                #[cfg(target_os = "linux")]
                can_open_document: false,
                #[cfg(target_os = "linux")]
                can_duplicate: false,
            }
            .actions()
            .is_empty()
        );
        assert_eq!(
            Subject::FileRow {
                kind: Kind::Folder,
                #[cfg(target_os = "linux")]
                can_open_document: false,
                #[cfg(target_os = "linux")]
                can_duplicate: false,
            }
            .actions(),
            &[Command::OpenFolder]
        );
        assert!(
            Subject::FileRow {
                kind: Kind::File,
                #[cfg(target_os = "linux")]
                can_open_document: false,
                #[cfg(target_os = "linux")]
                can_duplicate: false,
            }
            .actions()
            .contains(&Command::Preview)
        );
    }

    #[test]
    fn sidebar_actions_only_unpin_an_editable_pin() {
        let place = Subject::Sidebar {
            section: Section::Places,
            can_unpin: true,
            #[cfg(target_os = "linux")]
            can_open_new_tab: false,
        };
        let pin = Subject::Sidebar {
            section: Section::Pins,
            can_unpin: true,
            #[cfg(target_os = "linux")]
            can_open_new_tab: false,
        };
        let read_only = Subject::Sidebar {
            section: Section::Pins,
            can_unpin: false,
            #[cfg(target_os = "linux")]
            can_open_new_tab: false,
        };
        assert_eq!(place.actions(), &[Command::OpenFolder]);
        assert_eq!(pin.actions(), &[Command::OpenFolder, Command::RemovePin]);
        assert_eq!(read_only.actions(), &[Command::OpenFolder]);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn new_tab_is_only_a_second_action_on_an_eligible_sidebar_menu() {
        for (section, can_unpin) in [
            (Section::Places, false),
            (Section::Pins, false),
            (Section::Pins, true),
        ] {
            let subject = Subject::Sidebar {
                section,
                can_unpin,
                can_open_new_tab: true,
            };
            let mut expected = vec![Command::OpenFolder, Command::OpenFolderInNewTab];
            if can_unpin {
                expected.push(Command::RemovePin);
            }
            assert_eq!(subject.actions(), &expected);
        }
        assert_eq!(
            Subject::FileRow {
                kind: Kind::Folder,
                can_open_document: false,
                #[cfg(target_os = "linux")]
                can_duplicate: false,
            }
            .actions(),
            &[Command::OpenFolder],
        );
        assert!(
            !Subject::Background
                .actions()
                .contains(&Command::OpenFolderInNewTab)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn direct_pin_nominates_only_the_checked_ordinary_child_folder_not_a_peer_or_link() {
        let subject = |kind| Subject::FileRow {
            kind,
            can_open_document: false,
            can_duplicate: false,
        };
        let base = Path::new("/synthetic/Atlas");
        let child = Path::new("/synthetic/Atlas/Same");
        assert!(can_offer_folder_pin(subject(Kind::Folder), child, base));
        assert!(!can_offer_folder_pin(subject(Kind::Link), child, base));
        assert!(!can_offer_folder_pin(subject(Kind::File), child, base));
        assert!(!can_offer_folder_pin(Subject::Background, child, base));
        assert!(!can_offer_folder_pin(subject(Kind::Folder), base, base));
        assert!(!can_offer_folder_pin(
            subject(Kind::Folder),
            Path::new("/synthetic/Birch/Same"),
            base
        ));
        assert!(!can_offer_folder_pin(
            subject(Kind::Folder),
            Path::new("/synthetic/Atlas/Nested/Same"),
            base
        ));
        // The new row can be clicked only with its own pointer receipt. It
        // deliberately cannot become a key-down/hold target in the old menu.
        assert_eq!(subject(Kind::Folder).actions(), &[Command::OpenFolder]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pin_pointer_rejects_mixed_modified_focusing_or_unpaired_clicks() {
        let down = gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: point(px(45.), px(62.)),
            click_count: 1,
            ..Default::default()
        };
        let up = gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: point(px(46.), px(64.)),
            click_count: 1,
            ..Default::default()
        };
        let event = |down, up| gpui::ClickEvent::Mouse(gpui::MouseClickEvent { down, up });
        let receipt = PinPress::capture(&down).unwrap();
        assert!(receipt.completes(&event(down.clone(), up.clone())));
        assert!(!receipt.completes(&gpui::ClickEvent::default()));
        let mut other = down.clone();
        other.position.x += px(1.);
        assert!(!receipt.completes(&event(other, up.clone())));
        let mut focusing = down.clone();
        focusing.first_mouse = true;
        assert!(PinPress::capture(&focusing).is_none());
        let mut modified = down.clone();
        modified.modifiers.control = true;
        assert!(PinPress::capture(&modified).is_none());
        let mut mixed = up.clone();
        mixed.button = gpui::MouseButton::Right;
        assert!(!receipt.completes(&event(down.clone(), mixed)));
        let mut late_modifier = up.clone();
        late_modifier.modifiers.shift = true;
        assert!(!receipt.completes(&event(down.clone(), late_modifier)));
        let mut repeat = up;
        repeat.click_count = 2;
        assert!(!receipt.completes(&event(down, repeat)));
    }
}
