#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod appimage_view;
mod batch_rename_view;
#[cfg(all(test, target_os = "linux"))]
mod browser_fence_test;
#[cfg(all(test, target_os = "linux"))]
mod browser_draft_test;
#[cfg(all(test, target_os = "linux"))]
mod browser_tags_test;
#[cfg(target_os = "linux")]
mod viewport_fence;
#[cfg(target_os = "linux")]
mod measured_sort_view;
mod desktop_open_view;
#[cfg(target_os = "linux")]
mod desktop_open_with_view;
mod desktop_terminal_view;
#[cfg(target_os = "linux")]
mod crumb_picker;
mod dock_view;
mod file_action_dialog;
mod file_activity_view;
mod file_kind_icons;
mod file_toolbar_focus;
#[cfg(target_os = "linux")]
mod grid_thumbnail_view;
#[cfg(target_os = "linux")]
mod find_clear_view;
mod find_input;
mod folder_compare_view;
mod folder_tree_view;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod details_photo_view;
#[cfg(target_os = "linux")]
mod details_quick_preview;
#[cfg(target_os = "linux")]
mod details_duplicate;
mod details_surface;
mod folder_usage_view;
mod marquee_view;
mod named_workspace_view;
#[cfg(target_os = "linux")]
mod no_match_recovery;
#[cfg(target_os = "linux")]
mod new_folder_view;
#[cfg(target_os = "linux")]
mod zip_create_view;
#[cfg(target_os = "linux")]
mod single_rename_view;
mod path_edit_view;
mod quick_preview_view;
mod row_menu;
mod row_selection_view;
mod search_dialog;
mod search_view;
mod session_view;
mod settings_view;
mod shortcut_edit_view;
mod sidebar_view;
mod sort_picker_view;
mod tab_strip;
#[cfg(target_os = "linux")]
mod terminal_display;
#[cfg(target_os = "linux")]
mod terminal_view;
mod title_toolbar;
mod type_picker_view;
mod view_switch;
mod workspace_palette;

use file_toolbar_focus::{FileToolbarFocus, Tool};
use find_input::{FindEvent, FindInput};
use gpui::{
    Anchor, AnchoredPositionMode, App, Bounds, Context, DispatchPhase, Div, Entity, FocusHandle,
    KeyBinding, Render, ScrollEvent, ScrollStrategy, SharedString, Stateful, Subscription,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions, actions,
    anchored, canvas, deferred, div, img, point, prelude::*, px, rgb, rgba, size, svg,
    uniform_list,
};
use std::{
    cell::Cell,
    collections::HashMap,
    ops::Range,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use wanderer_gpui::{
    dock_placement::{DockResizer, Geometry as DockGeometry, Layout as DockLayout, Panel, Rect},
    dock_widths::{Dock, DockFrame, DockVisibility, DockWidths},
    folder_view::{Filter, FolderView, Layout, Sort},
    list_columns::{ModifiedColumn, modified_label},
    navigation::{self, Kind, Row},
    pane_zoom::{Zoom, anchored_scroll},
    panes::{PaneId, Panes, VisualSelectionOrigin},
    shortcut_keys, shortcut_preferences,
    split_layout::{ACROSS_MIN_WIDTH, Axis, DIVIDER, SplitGeometry, SplitLayout},
    workspace::Intent,
};

const TITLE_HEIGHT: f32 = 39.;
const NAV_HEIGHT: f32 = 52.;
const PANE_INSETS: f32 = 10.;
const LIST_ICON_WIDTH: f32 = 22.;
const LIST_SIZE_WIDTH: f32 = 100.;
const LIST_ROUNDING_SPACE: f32 = 2.;

actions!(
    workspace,
    [
        NewTab,
        CloseTab,
        Back,
        Forward,
        Up,
        Refresh,
        OpenFolder,
        SelectUp,
        SelectDown,
        SelectLeft,
        SelectRight,
        ExtendSelectUp,
        ExtendSelectDown,
        ExtendSelectLeft,
        ExtendSelectRight,
        ToggleFocusedSelection,
        ListView,
        GridView,
        FindInFolder,
        OpenIndexedSearch,
        OpenNewFolder,
        FocusTerminal,
        ToggleQuickPreview,
        DismissSort,
        DividerBack,
        DividerForward,
        DividerStart,
        DividerEnd,
        DividerCancel,
        FocusDivider,
        ToggleSplit,
        TogglePlaces,
        ToggleDetails,
        SwitchPane,
        OpenSettings,
        OpenTypePicker,
        EditPath,
        FileContext,
        NextTab,
        PreviousTab
    ]
);

#[derive(Default)]
struct PaneZoom {
    level: Zoom,
    delta: f32,
    last: Option<Instant>,
}
impl PaneZoom {
    fn wheel(&mut self, event: &ScrollEvent) -> Option<Zoom> {
        let step = match event.delta {
            gpui::ScrollDelta::Lines(delta) if delta.y != 0. => delta.y > 0.,
            gpui::ScrollDelta::Pixels(delta) if delta.y != px(0.) => {
                let now = Instant::now();
                let delta = f32::from(delta.y).clamp(-180., 180.);
                if self
                    .last
                    .is_none_or(|last| now.duration_since(last) > Duration::from_millis(180))
                    || self.delta.signum() != delta.signum()
                {
                    self.delta = 0.;
                }
                self.last = Some(now);
                self.delta += delta;
                if self.delta.abs() < 45. {
                    return None;
                }
                self.delta > 0.
            }
            _ => return None,
        };
        self.delta = 0.;
        let next = self.level.step(step);
        (next != self.level).then_some(next)
    }
}

fn zoom_owner(pane: PaneId) -> usize {
    usize::from(pane != PaneId::Primary)
}

#[derive(Clone, Copy)]
struct ResizeGesture {
    axis: Axis,
    first: f32,
    pointer: f32,
    ratio: f32,
}

#[derive(Clone)]
struct DockGesture {
    dock: Dock,
    width: f32,
    pointer: f32,
    preferred: f32,
    layout: Option<DockLayout>,
}

#[derive(Clone, Copy)]
struct FileFrame {
    width: f32,
    height: f32,
    docks: DockFrame,
    area: Rect,
    placement: Option<DockGeometry>,
    split: Option<SplitGeometry>,
}

impl FileFrame {
    fn panel(self, panel: Panel) -> Option<Rect> {
        if let Some(placement) = self.placement {
            return placement.panel(panel);
        }
        let (x, width) = match panel {
            Panel::Files => (
                self.docks.width(Dock::Places).map_or(0., |w| w + DIVIDER),
                self.width,
            ),
            Panel::Dock(Dock::Places) => (0., self.docks.width(Dock::Places)?),
            Panel::Dock(Dock::Details) => {
                let w = self.docks.width(Dock::Details)?;
                (self.area.width - w, w)
            }
            Panel::Tree => return None,
        };
        Some(Rect {
            x,
            y: 0.,
            width,
            height: self.height,
        })
    }
    fn pane_size(self, pane: PaneId) -> (f32, f32) {
        match self.split {
            Some(split) => {
                let extent = if pane == PaneId::Primary {
                    split.first
                } else {
                    split.second
                };
                match split.axis {
                    Axis::Across => (extent, self.height),
                    Axis::Down => (self.width, extent),
                }
            }
            None => (self.width, self.height),
        }
    }
}

fn axis_position(axis: Axis, point: gpui::Point<gpui::Pixels>) -> f32 {
    f32::from(match axis {
        Axis::Across => point.x,
        Axis::Down => point.y,
    })
}

struct Browser {
    #[cfg(target_os = "linux")]
    grid_thumbnails: Option<grid_thumbnail_view::GridThumbnails>,
    #[cfg(all(test, target_os = "linux"))]
    native_fence: Option<browser_fence_test::Probe>,
    #[cfg(all(test, target_os = "linux"))]
    native_draft: Option<browser_draft_test::Fixture>,
    #[cfg(all(test, target_os = "linux"))]
    native_tags: Option<browser_tags_test::Fixture>,
    #[cfg(target_os = "linux")]
    measured_tracker: Option<measured_sort_view::Tracker>,
    #[cfg(target_os = "linux")]
    measured_namespace: [u64; 2],
    home: Option<PathBuf>,
    home_error: Option<String>,
    focus: FocusHandle,
    file_toolbar_focus: FileToolbarFocus,
    view_motion: [view_switch::Motion; 2],
    state: Panes,
    scroll: HashMap<(PaneId, u64), UniformListScrollHandle>,
    zoom: [PaneZoom; 2],
    find: HashMap<(PaneId, u64), (Entity<FindInput>, Subscription)>,
    #[cfg(target_os = "linux")]
    inline_find_offer: Option<find_clear_view::Offer>,
    search_dialog: Option<search_dialog::SearchDialog>,
    path_edit: Option<path_edit_view::PathEditor>,
    row_menu: Option<row_menu::RowMenu>,
    #[cfg(target_os = "linux")]
    crumb_picker: crumb_picker::Picker,
    last_plain_row_click: Option<row_selection_view::PlainRowClick>,
    marquee: Option<marquee_view::Marquee>,
    _marquee_guards: [Subscription; 3],
    #[cfg(target_os = "linux")]
    new_folder: Option<new_folder_view::NewFolderDialog>,
    #[cfg(target_os = "linux")]
    zip_create: Option<zip_create_view::ZipCreateDialog>,
    #[cfg(target_os = "linux")]
    single_rename: Option<single_rename_view::Dialog>,
    #[cfg(target_os = "linux")]
    single_rename_key: Option<(String, gpui::Modifiers)>,
    quick_preview: Option<quick_preview_view::QuickPreview>,
    preview_anchor: quick_preview_view::PreviewAnchor,
    preview_focus: FocusHandle,
    #[cfg(target_os = "linux")]
    details_quick_preview: details_quick_preview::DetailsQuickPreview,
    #[cfg(target_os = "linux")]
    details_duplicate: details_duplicate::DetailsDuplicate,
    #[cfg(target_os = "linux")]
    no_match_recovery: no_match_recovery::Recovery,
    preview_epoch: u64,
    preview_reader_busy: bool,
    #[cfg(target_os = "linux")]
    preview_zip_review: std::sync::Arc<std::sync::atomic::AtomicBool>,
    file_action_dialog: Option<file_action_dialog::FileActionDialog>,
    file_activity: Option<file_activity_view::FileActivity>,
    file_activity_focus: FocusHandle,
    file_activity_id: u64,
    workspace_dialog: Option<named_workspace_view::WorkspaceDialog>,
    workspace_dialog_id: u64,
    compare_dialog: Option<folder_compare_view::CompareDialog>,
    compare_focus: FocusHandle,
    compare_id: u64,
    batch_rename: Option<batch_rename_view::BatchRenameView>,
    batch_rename_focus: FocusHandle,
    sort_menu: Option<sort_picker_view::SortPicker>,
    type_picker: Option<type_picker_view::TypePicker>,
    split_layout: SplitLayout,
    divider_focus: FocusHandle,
    resize: Option<ResizeGesture>,
    dock_widths: DockWidths,
    dock_visibility: DockVisibility,
    dock_focus: [FocusHandle; 2],
    dock_resize: Option<DockGesture>,
    dock_drag: Option<dock_view::DockDrag>,
    dock_layout: Option<DockLayout>,
    sidebar: sidebar_view::Sidebar,
    tree: folder_tree_view::TreeState,
    folder_usage: folder_usage_view::FolderUsage,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    details_photo: details_photo_view::DetailsPhoto,
    #[cfg(target_os = "windows")]
    open_with_working: bool,
    #[cfg(target_os = "linux")]
    appimage_dialog: Option<appimage_view::AppImageDialog>,
    #[cfg(target_os = "linux")]
    appimage_dialog_id: u64,
    desktop_terminal: desktop_terminal_view::DesktopTerminal,
    #[cfg(target_os = "linux")]
    default_document: desktop_open_view::DefaultDocument,
    #[cfg(target_os = "linux")]
    linux_open_with: Option<desktop_open_with_view::LinuxAppPicker>,
    #[cfg(target_os = "linux")]
    linux_open_with_review_running: bool,
    #[cfg(target_os = "linux")]
    terminal: Option<terminal_view::TerminalPane>,
    #[cfg(target_os = "linux")]
    terminal_presentation: u64,
    #[cfg(target_os = "linux")]
    terminal_height_preference: Option<f32>,
    #[cfg(target_os = "linux")]
    terminal_edge: terminal_view::TerminalEdge,
    settings: settings_view::Settings,
    _appearance_subscription: Subscription,
    session: session_view::Session,
    tab_motion: wanderer_gpui::reorder::Motion,
    tab_scroll: gpui::ScrollHandle,
    desktop_rail: title_toolbar::DesktopRail,
    tab_width_budget: Option<f32>,
    tab_reveal: Option<u64>,
    tab_pointer: Option<gpui::Pixels>,
    tab_content_origin: Rc<Cell<Option<gpui::Pixels>>>,
    suppress_tab_release: bool,
}

impl Browser {
    fn new(
        window: &mut Window,
        start: Option<PathBuf>,
        home: Result<PathBuf, String>,
        session: session_view::Session,
        settings: settings_view::Settings,
        desktop_terminal: desktop_terminal_view::DesktopTerminal,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (home, home_error) = match home {
            Ok(path) => (Some(path), None),
            Err(error) => (None, Some(error)),
        };
        let (state, split_layout, dock_widths) = session.restored().map_or_else(
            || (Panes::new(), SplitLayout::default(), DockWidths::default()),
            |snapshot| snapshot.restore(),
        );
        let initial_tab = state.primary().active;
        #[cfg(target_os = "linux")]
        {
            cx.observe_window_activation(window, |this, window, _| {
                if !window.is_window_active() {
                    this.single_rename_key = None;
                }
            }).detach();
            cx.observe_window_visibility(window, |this, _, _, _| {
                this.single_rename_key = None;
            }).detach();
        }
        #[cfg(target_os = "linux")]
        let grid_thumbnails = (cx.compositor_name() == "X11").then(|| {
            cx.observe_window_bounds(window, |this, window, cx| {
                if this.revoke_grid_thumbnails(window) { cx.notify(); }
            }).detach();
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.revoke_grid_thumbnails(window) { cx.notify(); }
            }).detach();
            grid_thumbnail_view::GridThumbnails::default()
        });
        let mut browser = Self {
            #[cfg(target_os = "linux")]
            grid_thumbnails,
            #[cfg(all(test, target_os = "linux"))]
            native_fence: None,
            #[cfg(all(test, target_os = "linux"))]
            native_draft: None,
            #[cfg(all(test, target_os = "linux"))]
            native_tags: None,
            #[cfg(target_os = "linux")]
            measured_tracker: measured_sort_view::Tracker::x11(window, cx),
            #[cfg(target_os = "linux")]
            measured_namespace: [0; 2],
            home,
            home_error,
            focus,
            file_toolbar_focus: FileToolbarFocus::new(cx),
            view_motion: Default::default(),
            state,
            scroll: HashMap::new(),
            zoom: Default::default(),
            find: HashMap::new(),
            #[cfg(target_os = "linux")]
            inline_find_offer: None,
            search_dialog: None,
            path_edit: None,
            row_menu: None,
            #[cfg(target_os = "linux")]
            crumb_picker: crumb_picker::Picker::new(window, cx),
            last_plain_row_click: None,
            marquee: None,
            _marquee_guards: marquee_view::window_guards(window, cx),
            #[cfg(target_os = "linux")]
            new_folder: None,
            #[cfg(target_os = "linux")]
            zip_create: None,
            #[cfg(target_os = "linux")]
            single_rename: None,
            #[cfg(target_os = "linux")]
            single_rename_key: None,
            quick_preview: None,
            preview_anchor: Default::default(),
            preview_focus: cx.focus_handle(),
            #[cfg(target_os = "linux")]
            details_quick_preview: details_quick_preview::DetailsQuickPreview::new(window, cx),
            #[cfg(target_os = "linux")]
            details_duplicate: details_duplicate::DetailsDuplicate::new(window, cx),
            #[cfg(target_os = "linux")]
            no_match_recovery: no_match_recovery::Recovery::new(window, cx),
            preview_epoch: 0,
            preview_reader_busy: false,
            #[cfg(target_os = "linux")]
            preview_zip_review: Default::default(),
            file_action_dialog: None,
            file_activity: None,
            file_activity_focus: cx.focus_handle(),
            file_activity_id: 0,
            workspace_dialog: None,
            workspace_dialog_id: 0,
            compare_dialog: None,
            compare_focus: cx.focus_handle(),
            compare_id: 0,
            batch_rename: None,
            batch_rename_focus: cx.focus_handle(),
            sort_menu: None,
            type_picker: None,
            split_layout,
            divider_focus: cx.focus_handle(),
            resize: None,
            dock_widths,
            dock_visibility: DockVisibility::default(),
            dock_focus: [cx.focus_handle(), cx.focus_handle()],
            dock_resize: None,
            dock_drag: None,
            dock_layout: session
                .restored()
                .and_then(|snapshot| snapshot.dock_layout()),
            sidebar: Default::default(),
            tree: folder_tree_view::TreeState::new(cx),
            folder_usage: Default::default(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            details_photo: details_photo_view::DetailsPhoto::new(cx),
            #[cfg(target_os = "windows")]
            open_with_working: false,
            #[cfg(target_os = "linux")]
            appimage_dialog: None,
            #[cfg(target_os = "linux")]
            appimage_dialog_id: 0,
            #[cfg(target_os = "linux")]
            terminal: None,
            #[cfg(target_os = "linux")]
            terminal_presentation: 0,
            #[cfg(target_os = "linux")]
            terminal_height_preference: None,
            #[cfg(target_os = "linux")]
            terminal_edge: Default::default(),
            settings,
            _appearance_subscription: cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            desktop_terminal,
            #[cfg(target_os = "linux")]
            default_document: Default::default(),
            #[cfg(target_os = "linux")]
            linux_open_with: None,
            #[cfg(target_os = "linux")]
            linux_open_with_review_running: false,
            session,
            tab_motion: Default::default(),
            tab_scroll: gpui::ScrollHandle::new(),
            desktop_rail: title_toolbar::DesktopRail::default(),
            tab_width_budget: None,
            tab_reveal: Some(initial_tab),
            tab_pointer: None,
            tab_content_origin: Default::default(),
            suppress_tab_release: false,
        };
        browser.load_sidebar(cx);
        if let Some(path) = start {
            if path.is_absolute() {
                browser.go(path, Intent::Open, cx);
            } else {
                browser.state.active_mut().tab_mut().error =
                    Some("Use an absolute startup folder path".into());
            }
        } else {
            browser.open_restored_tab(PaneId::Primary, cx);
            if let Some(pane) = browser.state.other_id() {
                browser.open_restored_tab(pane, cx);
            }
        }
        browser
    }

    fn go(&mut self, path: PathBuf, intent: Intent, cx: &mut Context<Self>) {
        self.go_in(self.state.active_id(), path, intent, cx);
    }

    fn go_in(&mut self, pane: PaneId, path: PathBuf, intent: Intent, cx: &mut Context<Self>) {
        self.sort_menu = None;
        let Some(home) = self.home.clone() else {
            return;
        };
        let Some(request) = self.state.begin(pane, path.clone(), intent) else {
            return;
        };
        let background = cx
            .background_executor()
            .spawn(async move { navigation::read_location(&home, &path) });
        cx.spawn(async move |this, cx| {
            let response = background.await;
            let _ = this.update(cx, |browser, cx| {
                let key = (request.pane, request.ticket.tab);
                let reset = response.as_ref().is_ok_and(|folder| {
                    browser
                        .state
                        .get(key.0)
                        .and_then(|workspace| workspace.tabs.iter().find(|tab| tab.id == key.1))
                        .and_then(|tab| tab.location.as_ref())
                        .is_none_or(|previous| previous.path != folder.path)
                });
                if browser.state.finish(request, response) {
                    if reset {
                        browser.scroll.remove(&key);
                        browser.find.remove(&key);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn new_tab(&mut self, cx: &mut Context<Self>) {
        self.open_primary_tab(self.home.clone(), cx);
    }
    fn open_primary_tab(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.sort_menu = None;
        self.state.activate(PaneId::Primary);
        self.state.primary_mut().open_tab();
        self.tab_reveal = Some(self.state.primary().active);
        self.tab_motion.removed_or_inserted(
            &self.tab_slots(),
            Instant::now(),
            self.reduce_motion(cx),
        );
        if let Some(folder) = folder {
            self.go_in(PaneId::Primary, folder, Intent::Open, cx);
        }
        cx.notify();
    }
    fn toggle_split(&mut self, cx: &mut Context<Self>) {
        self.sort_menu = None;
        self.cancel_resize();
        if let Some(pane) = self.state.close_split() {
            self.view_motion[zoom_owner(pane)] = Default::default();
            self.scroll.retain(|(owner, _), _| *owner != pane);
            self.find.retain(|(owner, _), _| *owner != pane);
        } else {
            let pane = self.state.open_split();
            if self
                .state
                .get(pane)
                .is_some_and(|workspace| workspace.tab().location.is_none())
            {
                if let Some(path) = self.home.clone() {
                    self.go_in(pane, path, Intent::Open, cx);
                }
            }
        }
        cx.notify();
    }

    fn switch_pane(&mut self, cx: &mut Context<Self>) {
        self.sort_menu = None;
        if let Some(other) = self.state.other_id() {
            let target = if self.state.active_id() == PaneId::Primary {
                other
            } else {
                PaneId::Primary
            };
            self.state.activate(target);
            self.open_restored_tab(target, cx);
            cx.notify();
        }
    }

    fn move_in_history(&mut self, intent: Intent, cx: &mut Context<Self>) {
        self.move_in_pane(self.state.active_id(), intent, cx);
    }

    fn move_in_pane(&mut self, pane: PaneId, intent: Intent, cx: &mut Context<Self>) {
        self.sort_menu = None;
        if !self.state.activate(pane) {
            return;
        }
        let tab = self.state.active().tab();
        let path = match intent {
            Intent::Back => tab.back(),
            Intent::Forward => tab.forward(),
            Intent::Open => tab
                .location
                .as_ref()
                .and_then(|folder| folder.parent.clone()),
            Intent::Refresh => tab
                .location
                .as_ref()
                .map(|folder| folder.path.clone())
                .or_else(|| tab.reopen_path().map(std::path::Path::to_path_buf))
                .or_else(|| self.home.clone()),
        };
        if let Some(path) = path {
            self.go_in(pane, path, intent, cx);
        } else {
            cx.notify();
        }
    }
    fn open_selection(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(test, target_os = "linux"))]
        if self.native_fence.is_some() || self.native_draft.is_some() || self.native_tags.is_some() {
            println!("BROWSER blocked attempted file activation");
            return;
        }
        let tab = self.state.active().tab();
        let target = tab
            .actionable_single()
            .map(|row| (row.kind, row.path.clone()));
        match target {
            Some((Kind::Folder, path)) => self.go(path, Intent::Open, cx),
            #[cfg(target_os = "linux")]
            Some((Kind::File, path)) => self.open_linux_document(path, cx),
            _ => {}
        }
    }

    fn start_find(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.activate(pane) {
            return;
        }
        let tab = self.state.active().tab();
        if tab.location.is_none() {
            return;
        }
        let key = (pane, tab.id);
        if !self.find.contains_key(&key) {
            let query = tab.query().to_owned();
            let input = cx.new(|cx| FindInput::new(query, cx));
            let subscription =
                cx.subscribe_in(&input, window, move |this, entity, event, window, cx| {
                    if this.find.get(&key).is_none_or(|(input, _)| input != entity)
                        || this
                            .state
                            .get(pane)
                            .is_none_or(|model| model.active != key.1)
                    {
                        return;
                    }
                    match event {
                        FindEvent::Active => {
                            this.state.activate(pane);
                        }
                        FindEvent::Changed(query) => {
                            this.set_find_query(key, query.clone());
                        }
                        FindEvent::Dismiss => {
                            this.set_find_query(key, String::new());
                            this.find.remove(&key);
                            this.focus.focus(window, cx);
                        }
                        FindEvent::Done => this.focus.focus(window, cx),
                    };
                    cx.notify();
                });
            self.find.insert(key, (input, subscription));
        }
        if let Some((input, _)) = self.find.get(&key) {
            input.read(cx).focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    fn set_find_query(&mut self, key: (PaneId, u64), query: String) {
        let Some(model) = self
            .state
            .get_mut(key.0)
            .filter(|model| model.active == key.1)
        else {
            return;
        };
        if model.tab_mut().set_query(query) {
            self.reset_find_scroll(key);
        }
    }

    fn reset_find_scroll(&self, key: (PaneId, u64)) {
        if let Some(scroll) = self.scroll.get(&key) {
            scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(0.)));
        }
    }

    fn file_frame(&self, window: &Window) -> FileFrame {
        let area = self.dock_area(window);
        let split_files = self.state.other_id().is_some();
        let docks = self.dock_widths.frame_masked(area.width, split_files, self.dock_visibility);
        let placement = self
            .dock_drag
            .as_ref()
            .filter(|drag| drag.lifted)
            .and_then(|drag| drag.preview(area, split_files))
            .or_else(|| {
                self.dock_layout
                    .as_ref()
                    .and_then(|layout| layout.geometry_masked(area, split_files, self.dock_visibility))
            });
        let (width, height) = placement
            .and_then(|g| g.panel(Panel::Files))
            .map_or((docks.center, area.height), |rect| {
                (rect.width, rect.height)
            });
        let split = self
            .state
            .other_id()
            .map(|_| self.split_layout.geometry(width, height));
        FileFrame {
            width,
            height,
            docks,
            area,
            placement,
            split,
        }
    }

    fn details_dock_rendered(&self, frame: &FileFrame) -> bool {
        frame.panel(Panel::Dock(Dock::Details)).is_some()
            || self
                .dock_drag
                .as_ref()
                .is_some_and(|drag| drag.lifted && drag.dock == Dock::Details)
    }

    fn file_width(&self, pane: PaneId, window: &Window) -> f32 {
        (self.file_frame(window).pane_size(pane).0 - PANE_INSETS).max(0.)
    }

    fn cancel_resize(&mut self) {
        if let Some(gesture) = self.resize.take() {
            self.split_layout.set_ratio(gesture.axis, gesture.ratio);
        }
    }

    fn cancel_dock_resize(&mut self) {
        if let Some(gesture) = self.dock_resize.take() {
            self.dock_widths.set(gesture.dock, gesture.preferred);
            self.dock_layout = gesture.layout;
        }
    }

    fn toggle_dock_visibility(&mut self, dock: Dock, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_keyboard_blocked()
            || self.marquee.is_some()
            || self.tab_motion.grabbing()
            || self.sidebar.grabbing()
            || cx.has_active_drag()
        {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.terminal.as_ref().is_some_and(|terminal| terminal.resizing()) {
            return;
        }
        #[cfg(target_os = "linux")]
        let keep_terminal_focus = self
            .terminal
            .as_ref()
            .is_some_and(|terminal| terminal.focused_handle(window).is_some());
        #[cfg(not(target_os = "linux"))]
        let keep_terminal_focus = false;
        self.dock_visibility = self.dock_visibility.with(dock, !self.dock_visibility.requested(dock));
        if !keep_terminal_focus {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn custom_dock_resizer(&self, dock: Dock, frame: FileFrame) -> Option<DockResizer> {
        if !self.dock_visibility.is_all() || frame.placement.is_none() {
            return None;
        }
        self.dock_layout
            .as_ref()?
            .dock_resizer(dock, frame.area, frame.split.is_some())
    }

    fn dock_can_resize(&self, dock: Dock, frame: FileFrame) -> bool {
        self.dock_drag.is_none()
            && if frame.placement.is_some() {
                self.custom_dock_resizer(dock, frame).is_some()
            } else {
                frame.docks.max(dock).is_some()
            }
    }

    fn adjust_dock(
        &mut self,
        dock: Dock,
        window: &Window,
        cx: &mut Context<Self>,
        step: impl FnOnce(f32, f32) -> f32,
    ) {
        let frame = self.file_frame(window);
        if !self.dock_can_resize(dock, frame) {
            return;
        }
        let custom = self.custom_dock_resizer(dock, frame);
        let range = custom
            .map(|r| (r.size, r.min, r.max))
            .or_else(|| Some((frame.docks.width(dock)?, dock.min(), frame.docks.max(dock)?)));
        if let Some((width, min, max)) = range {
            let next = step(width, max).clamp(min, max);
            if next != width {
                if let Some(layout) = self.dock_layout.as_mut().filter(|_| custom.is_some()) {
                    layout.resize_dock(dock, next, frame.area, frame.split.is_some());
                } else {
                    self.dock_widths.set(dock, next);
                }
                cx.notify();
            }
        }
    }

    fn dock_divider(
        &self,
        dock: Dock,
        width: f32,
        custom: Option<DockResizer>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let (index, label) = match dock {
            Dock::Places => (0, "Resize Places"),
            Dock::Details => (1, "Resize Details"),
        };
        let focus = &self.dock_focus[index];
        let axis = custom.map_or(Axis::Across, DockResizer::axis);
        let sign = custom.map_or(dock.sign(), DockResizer::sign);
        let active = self
            .dock_resize
            .as_ref()
            .is_some_and(|gesture| gesture.dock == dock);
        let highlighted = active || focus.is_focused(window);
        let islands = self.settings.panel_layout().is_islands();
        let browser = cx.entity().downgrade();
        div()
            .id(("dock-width-grip", index))
            .role(gpui::Role::Splitter)
            .aria_label(label)
            .aria_orientation(if axis == Axis::Across {
                gpui::Orientation::Vertical
            } else {
                gpui::Orientation::Horizontal
            })
            .aria_value(format!("{} pixels", width.round()))
            .aria_keyshortcuts("Control+F6")
            .key_context("DockDivider")
            .track_focus(focus)
            .tab_index(0)
            .when(axis == Axis::Across, |grip| grip.w(px(DIVIDER)).h_full())
            .when(axis == Axis::Down, |grip| grip.w_full().h(px(DIVIDER)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor(if axis == Axis::Across {
                gpui::CursorStyle::ResizeLeftRight
            } else {
                gpui::CursorStyle::ResizeUpDown
            })
            .hover(|divider| divider.bg(rgb(palette.file_hover)))
            .when(active, |divider| divider.bg(rgb(palette.accent_soft)))
            .child(
                div()
                    .when(axis == Axis::Across, |mark| {
                        mark.w(px(if highlighted { 3. } else if islands { 2. } else { 1. }))
                            .when(islands, |mark| mark.h(px(40.)))
                            .when(!islands, |mark| mark.h_full())
                    })
                    .when(axis == Axis::Down, |mark| {
                        mark.h(px(if highlighted { 3. } else if islands { 2. } else { 1. }))
                            .when(islands, |mark| mark.w(px(40.)))
                            .when(!islands, |mark| mark.w_full())
                    })
                    .rounded_full()
                    .bg(rgb(if highlighted {
                        palette.accent
                    } else {
                        palette.line
                    })),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    this.cancel_resize();
                    this.dock_focus[index].focus(window, cx);
                    this.sort_menu = None;
                    this.dock_resize = Some(DockGesture {
                        dock,
                        width,
                        pointer: if axis == Axis::Across {
                            f32::from(event.position.x)
                        } else {
                            f32::from(event.position.y)
                        },
                        preferred: this.dock_widths.preferred(dock),
                        layout: this.dock_layout.clone(),
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if this
                        .dock_resize
                        .as_ref()
                        .is_some_and(|gesture| gesture.dock == dock)
                    {
                        this.dock_resize.take();
                        cx.notify();
                    }
                }),
            )
            .when(active, |divider| {
                divider.child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, _| {
                            let release = browser.clone();
                            window.on_mouse_event(
                                move |event: &gpui::MouseUpEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.button == gpui::MouseButton::Left
                                    {
                                        let _ = release.update(cx, |this, cx| {
                                            this.dock_resize.take();
                                            cx.notify();
                                        });
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                                    if phase != DispatchPhase::Capture {
                                        return;
                                    }
                                    let _ = browser.update(cx, |this, cx| {
                                        let Some(gesture) = this.dock_resize.clone() else {
                                            return;
                                        };
                                        if event.pressed_button != Some(gpui::MouseButton::Left) {
                                            this.dock_resize.take();
                                            cx.notify();
                                            return;
                                        }
                                        let pointer = if axis == Axis::Across {
                                            f32::from(event.position.x)
                                        } else {
                                            f32::from(event.position.y)
                                        };
                                        let delta = pointer - gesture.pointer;
                                        let requested = gesture.width + delta * sign;
                                        this.adjust_dock(gesture.dock, window, cx, |_, _| {
                                            requested
                                        });
                                    });
                                },
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .on_action(cx.listener(move |this, _: &DividerBack, window, cx| {
                this.adjust_dock(dock, window, cx, |width, _| width - 16. * sign);
            }))
            .on_action(cx.listener(move |this, _: &DividerForward, window, cx| {
                this.adjust_dock(dock, window, cx, |width, _| width + 16. * sign);
            }))
            .on_action(cx.listener(move |this, _: &DividerStart, window, cx| {
                this.adjust_dock(dock, window, cx, |_, _| {
                    custom.map_or(dock.min(), |r| r.min)
                });
            }))
            .on_action(cx.listener(move |this, _: &DividerEnd, window, cx| {
                this.adjust_dock(dock, window, cx, |_, max| max);
            }))
            .on_action(cx.listener(|this, _: &DividerCancel, window, cx| {
                this.cancel_dock_resize();
                this.focus.focus(window, cx);
                cx.notify();
            }))
    }

    fn adjust_split(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        step: impl FnOnce(SplitGeometry) -> f32,
    ) {
        if let Some(geometry) = self.file_frame(window).split {
            self.split_layout.resize(geometry, step(geometry));
            cx.notify();
        }
    }

    fn split_divider(
        &self,
        geometry: SplitGeometry,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let across = geometry.axis == Axis::Across;
        let focused = self.divider_focus.is_focused(window);
        let busy = self.resize.is_some();
        let highlighted = focused || busy;
        let islands = self.settings.panel_layout().is_islands();
        let percent = if geometry.extent > 0. {
            (geometry.first / geometry.extent * 100.).round()
        } else {
            50.
        };
        let browser = cx.entity().downgrade();
        div()
            .id("folder-split-divider")
            .role(gpui::Role::Splitter)
            .aria_label("Resize folder panes")
            .aria_keyshortcuts("Control+F6")
            .aria_value(format!("{percent}%"))
            .aria_orientation(if across {
                gpui::Orientation::Vertical
            } else {
                gpui::Orientation::Horizontal
            })
            .key_context("SplitDivider")
            .track_focus(&self.divider_focus)
            .tab_index(0)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor(if across {
                gpui::CursorStyle::ResizeLeftRight
            } else {
                gpui::CursorStyle::ResizeUpDown
            })
            .when(across, |divider| divider.w(px(DIVIDER)).h_full())
            .when(!across, |divider| divider.h(px(DIVIDER)).w_full())
            .hover(|divider| divider.bg(rgb(palette.file_hover)))
            .when(busy, |divider| divider.bg(rgb(palette.accent_soft)))
            .child(
                div()
                    .bg(rgb(if highlighted {
                        palette.accent
                    } else {
                        palette.line
                    }))
                    .rounded_full()
                    .when(across, |bar| {
                        bar.w(px(if highlighted { 3. } else if islands { 2. } else { 1. }))
                            .when(islands, |bar| bar.h(px(40.)))
                            .when(!islands, |bar| bar.h_full())
                    })
                    .when(!across, |bar| {
                        bar.h(px(if highlighted { 3. } else if islands { 2. } else { 1. }))
                            .when(islands, |bar| bar.w(px(40.)))
                            .when(!islands, |bar| bar.w_full())
                    }),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    this.divider_focus.focus(window, cx);
                    this.sort_menu = None;
                    this.resize = Some(ResizeGesture {
                        axis: geometry.axis,
                        first: geometry.first,
                        pointer: axis_position(geometry.axis, event.position),
                        ratio: this.split_layout.ratio(geometry.axis),
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .when(busy, |divider| {
                divider.child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, _| {
                            let release = browser.clone();
                            window.on_mouse_event(
                                move |event: &gpui::MouseUpEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.button == gpui::MouseButton::Left
                                    {
                                        let _ = release.update(cx, |this, cx| {
                                            this.resize.take();
                                            cx.notify();
                                        });
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                                    if phase != DispatchPhase::Capture {
                                        return;
                                    }
                                    let _ = browser.update(cx, |this, cx| {
                                        let Some(gesture) = this.resize else {
                                            return;
                                        };
                                        if event.pressed_button != Some(gpui::MouseButton::Left) {
                                            this.resize = None;
                                            cx.notify();
                                            return;
                                        }
                                        let Some(next) = this
                                            .file_frame(window)
                                            .split
                                            .filter(|next| next.axis == gesture.axis)
                                        else {
                                            this.cancel_resize();
                                            cx.notify();
                                            return;
                                        };
                                        let requested = gesture.first
                                            + axis_position(gesture.axis, event.position)
                                            - gesture.pointer;
                                        this.split_layout.resize(next, requested);
                                        cx.notify();
                                    });
                                },
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .on_action(cx.listener(|this, _: &DividerBack, window, cx| {
                this.adjust_split(window, cx, |g| g.first - 16.)
            }))
            .on_action(cx.listener(|this, _: &DividerForward, window, cx| {
                this.adjust_split(window, cx, |g| g.first + 16.)
            }))
            .on_action(cx.listener(|this, _: &DividerStart, window, cx| {
                this.adjust_split(window, cx, |g| g.min)
            }))
            .on_action(cx.listener(|this, _: &DividerEnd, window, cx| {
                this.adjust_split(window, cx, |g| g.extent - g.min)
            }))
            .on_action(cx.listener(|this, _: &DividerCancel, window, cx| {
                this.cancel_resize();
                this.focus.focus(window, cx);
                cx.notify();
            }))
    }

    fn change_view(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut FolderView),
    ) {
        let width = self.file_width(pane, window);
        let reduce_motion = self.reduce_motion(cx);
        let Some(model) = self.state.get_mut(pane) else {
            return;
        };
        let tab = model.tab_mut();
        let previous = tab.view;
        change(&mut tab.view);
        #[cfg(target_os = "linux")]
        let changed = previous != tab.view;
        if previous.layout != tab.view.layout {
            self.view_motion[zoom_owner(pane)].start(
                (pane, tab.id),
                previous.layout,
                tab.view.layout,
                Instant::now(),
                reduce_motion,
            );
        }
        if (previous.sort, previous.descending, previous.filter)
            != (tab.view.sort, tab.view.descending, tab.view.filter)
        {
            tab.refresh_view();
        }
        let stride = self.zoom[zoom_owner(pane)]
            .level
            .geometry(tab.view.layout, width)
            .columns;
        let selected = tab
            .visual_focus()
            .and_then(|focus| tab.display_index(focus));
        let handle = self.scroll.entry((pane, tab.id)).or_default();
        handle.scroll_to_item(selected.unwrap_or(0) / stride, ScrollStrategy::Top);
        // Do not let a same-geometry layout/filter round-trip retain an
        // authorization while UniformList still has the old paint stamp.
        #[cfg(target_os = "linux")]
        if changed && pane == self.state.active_id() {
            self.revoke_grid_thumbnails(window);
        }
        cx.notify();
    }

    fn close(&mut self, id: u64, cx: &mut Context<Self>) {
        self.sort_menu = None;
        let previous = self.state.primary().active;
        self.state.primary_mut().close_tab(id);
        if self.state.primary().active != previous {
            self.tab_reveal = Some(self.state.primary().active);
        }
        self.open_restored_tab(PaneId::Primary, cx);
        if !self.state.primary().tabs.iter().any(|tab| tab.id == id) {
            self.tab_motion.removed_or_inserted(
                &self.tab_slots(),
                Instant::now(),
                self.reduce_motion(cx),
            );
            self.scroll.remove(&(PaneId::Primary, id));
            self.find.remove(&(PaneId::Primary, id));
        }
        cx.notify();
    }

    fn row(
        &self,
        pane: PaneId,
        row: &Row,
        index: usize,
        grid: bool,
        zoom: Zoom,
        modified_column: Option<ModifiedColumn>,
        selection: (Option<&VisualSelectionOrigin>, bool, Option<bool>),
        #[cfg(target_os = "linux")] thumbnail: Option<&grid_thumbnail_view::Body>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let (origin, display_only, preview_member) = selection;
        #[cfg(target_os = "linux")]
        let thumbnail = thumbnail.filter(|body| !display_only && body.candidate(index));
        let tab = self.state.get(pane).map(|workspace| workspace.tab());
        let selected = !display_only && preview_member
            .unwrap_or_else(|| tab.is_some_and(|tab| tab.visual_selected(&row.path)));
        let visual_mode = tab.is_some_and(|tab| tab.visual_selection_active());
        let focused = !display_only
            && preview_member.is_none()
            && tab.is_some_and(|tab| {
                if visual_mode {
                    tab.visual_focus() == Some(row.path.as_path())
                } else {
                    selected
                }
            });
        let path = row.path.clone();
        let menu_path = path.clone();
        let click_origin = origin.cloned();
        let menu_origin = origin.cloned();
        let icon = |width| {
            if display_only {
                div()
                    .size(px(width))
                    .flex_shrink_0()
                    .child(file_kind_icons::entry(cx, row.kind, &row.name, width))
            } else {
                #[cfg(target_os = "linux")]
                let draw_glyph = thumbnail.is_none_or(|body| !body.ready(index));
                #[cfg(not(target_os = "linux"))]
                let draw_glyph = true;
                let icon = self.preview_icon(pane, row, width, draw_glyph, cx);
                #[cfg(target_os = "linux")]
                let icon = icon.when_some(thumbnail, |icon, body| {
                    let body = body.clone();
                    icon.child(canvas(|_,_,_| (), move |bounds, (), window, _| body.observe(index, true, bounds, window)).absolute().inset_0())
                });
                icon
            }
        };
        #[cfg(target_os = "linux")]
        let folder_size = self.pane_folder_size(pane, row, display_only);
        #[cfg(not(target_os = "linux"))]
        let folder_size: Option<(String, &'static str)> = None;
        let accessible_size = folder_size.as_ref().map(|(_, label)| *label);
        let row_namespace: SharedString = "file-row".into();
        #[cfg(target_os = "linux")]
        let row_namespace = match self.measured_namespace[zoom_owner(pane)] {
            0 => row_namespace,
            generation => format!("file-row-measured-{generation}").into(),
        };
        let tile = div();
        #[cfg(target_os = "linux")]
        let tile = tile.when_some(thumbnail.filter(|_| grid), |tile, body| {
            let body = body.clone();
            tile.relative().child(canvas(|_,_,_| (), move |bounds, (), window, _| body.observe(index, false, bounds, window)).absolute().inset_0())
        });
        tile.id((row_namespace, index))
            .when_some(accessible_size, |item, label| item.aria_description(label))
            .when_else(
                display_only,
                |item| {
                    item.role(gpui::Role::Label)
                        .aria_description("Hidden item, display only")
                        .text_color(rgb(palette.muted))
                },
                |item| {
                    item.role(gpui::Role::ListBoxOption)
                        .aria_selected(selected)
                        .cursor_pointer()
                },
            )
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(zoom.pixels(if grid { 12. } else { 13. })))
            .rounded_md()
            .border_l_2()
            .border_color(rgba(0))
            .when(!display_only && (!visual_mode || !selected), |row| {
                row.hover(|style| style.bg(rgb(palette.file_hover)))
            })
            .when(selected, |style| style.bg(rgb(palette.accent_soft)))
            .when(focused, |style| style.border_color(rgb(palette.accent)))
            .when(grid, |tile| {
                tile.w(px(zoom.pixels(112.) - 6.))
                    .h(px(zoom.pixels(97.) - 6.))
                    .mx(px(3.))
                    .flex_shrink_0()
                    .flex_col()
                    .justify_center()
                    .rounded_xl()
                    .gap(px(zoom.pixels(10.)))
                    .px_2()
                    .child(icon(zoom.pixels(32.)))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(row.name.clone()),
                    )
                    .when_some(folder_size.as_ref(), |tile, (label, _)| {
                        // Keep the existing fixed virtual tile geometry.
                        tile.gap_0().child(
                            div().w_full().truncate().text_center().text_xs()
                                .text_color(rgb(palette.muted)).child(label.clone()),
                        )
                    })
            })
            .when(!grid, |list| {
                list.w_full()
                    .h(px(zoom.pixels(36.)))
                    .rounded_lg()
                    .px_3()
                    .child(
                        div()
                            .w(px(LIST_ICON_WIDTH))
                            .flex_shrink_0()
                            .child(icon(zoom.pixels(21.).min(LIST_ICON_WIDTH))),
                    )
                    .child(div().flex_1().min_w_0().truncate().font_weight(gpui::FontWeight::MEDIUM).child(row.name.clone()))
                    .when_some(modified_column, |list, column| {
                        list.child(
                            div()
                                .w(px(column.width()))
                                .flex_shrink_0()
                                .text_right()
                                .text_size(px(zoom.pixels(12.)))
                                .truncate()
                                .text_color(rgb(palette.muted))
                                .child(modified_label(row.modified)),
                        )
                    })
                    .child(
                        div()
                            .w(px(LIST_SIZE_WIDTH))
                            .flex_shrink_0()
                            .text_right()
                            .text_size(px(zoom.pixels(12.)))
                            .truncate()
                            .text_color(rgb(palette.muted))
                            .child(folder_size.as_ref().map_or_else(|| file_size(row.size), |(label, _)| label.clone())),
                    )
            })
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    if !display_only && let Some(origin) = &menu_origin {
                        this.row_context(origin, menu_path.clone(), event.position, window, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    #[cfg(all(test, target_os = "linux"))]
                    if let Some(probe) = &this.native_fence {
                        probe.row(pane, &path, event);
                    }
                    if display_only {
                        this.last_plain_row_click = None;
                    } else if let Some(origin) = &click_origin {
                        this.click_visible_row(origin, &path, event, window, cx);
                    }
                }),
            )
    }
}

fn file_icon(cx: &App, kind: Kind, width: f32) -> gpui::Svg {
    let palette = workspace_palette::get(cx);
    let (data, color): (&[u8], _) = match kind {
        Kind::Folder => (b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path d='M3 5h6l2 2h10v12H3z' fill='none' stroke='black' stroke-width='1.6' stroke-linejoin='round'/></svg>", palette.folder),
        Kind::File => (b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path d='M6 3h8l4 4v14H6z M14 3v5h4 M9 12h6 M9 16h6' fill='none' stroke='black' stroke-width='1.5' stroke-linejoin='round' stroke-linecap='round'/></svg>", palette.muted),
        Kind::Link => (b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path d='M12 5h7v7 M19 5l-8 8 M9 7H5v12h12v-4' fill='none' stroke='black' stroke-width='1.6' stroke-linejoin='round' stroke-linecap='round'/></svg>", palette.muted),
    };
    svg()
        .data(data)
        .size(px(width))
        .flex_shrink_0()
        .text_color(rgb(color))
}

fn button_body(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .child(label.into())
}

fn button(
    cx: &App,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let hover = workspace_palette::get(cx).control_hover;
    button_body(id, label)
        .cursor_pointer()
        .hover(|style| style.bg(rgb(hover)))
}

fn pane_header_icon(
    cx: &App,
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    glyph: title_toolbar::Glyph,
    size: f32,
) -> Stateful<Div> {
    let palette = workspace_palette::get(cx);
    div()
        .id(id)
        .w(px(25.))
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_label(label)
        .hover(|style| style.bg(rgb(palette.control_hover)))
        .child(glyph.icon(palette.muted).size(px(size)))
}

fn list_sort_heading(
    pane: PaneId,
    view: FolderView,
    sort: Sort,
    name: &'static str,
    cx: &Context<Browser>,
) -> Stateful<Div> {
    let direction = if view.sort != sort {
        ""
    } else if view.descending {
        " ↓"
    } else {
        " ↑"
    };
    button(cx, name, format!("{name}{direction}"))
        .when(pane == PaneId::Primary && view.sort == sort, |heading| {
            heading.text_color(rgb(workspace_palette::get(cx).ink))
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.change_view(pane, window, cx, |view| view.sort_by(sort));
        }))
}

fn panel(cx: &App, color: u32) -> Div {
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .bg(rgb(color))
        .border_1()
        .border_color(rgb(workspace_palette::get(cx).line))
        .rounded_xl()
}

impl Browser {
    fn workspace_panel(&self, cx: &App, color: u32) -> Div {
        panel(cx, color)
            .when(self.settings.panel_layout().is_islands(), |panel| {
                let seam = gpui::Hsla::from(rgb(workspace_palette::get(cx).line)).opacity(0.82);
                panel.border_color(seam)
            })
            .when(!self.settings.panel_layout().is_islands(), |panel| {
                panel.rounded_none()
            })
    }
}

fn empty_details(palette: wanderer_gpui::theme_palette::Palette) -> Div {
    const INFO: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01" stroke-width="2.6"/></svg>"#;
    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_center()
        .px_2()
        .child(
            div()
                .size(px(55.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(16.))
                .bg(rgb(palette.preview))
                .child(
                    gpui::svg()
                        .data(INFO)
                        .size(px(28.))
                        .text_color(rgb(palette.symbol)),
                ),
        )
        .child(
            div()
                .mt(px(17.))
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Nothing selected"),
        )
        .child(
            div()
                .mt(px(6.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .text_color(rgb(palette.muted))
                .child("Choose a file or folder to see its details here."),
        )
}

fn selection_details(summary: wanderer_gpui::workspace::SelectionSummary) -> [Option<String>; 2] {
    let kinds = [
        (summary.files, "file"),
        (summary.folders, "folder"),
        (summary.links, "link"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, name)| format!("{n} {name}{}", if n == 1 { "" } else { "s" }))
    .collect::<Vec<_>>();
    let sizes = match (
        summary.files,
        summary.files_with_size,
        summary.size_overflow,
    ) {
        (0, _, _) => None,
        (_, _, true) => Some("Total file size unavailable".into()),
        (_, 0, _) => Some("File sizes unavailable".into()),
        (n, measured, _) if n == measured && summary.folders == 0 && summary.links == 0 => Some(
            format!("{} total", file_size(Some(summary.known_file_bytes))),
        ),
        (n, measured, _) if n == measured => Some(format!(
            "File sizes only: {}",
            file_size(Some(summary.known_file_bytes))
        )),
        _ => Some(format!(
            "Known file size: {}",
            file_size(Some(summary.known_file_bytes))
        )),
    };
    [(!kinds.is_empty()).then(|| kinds.join(" · ")), sizes]
}

fn file_size(size: Option<u64>) -> String {
    match size {
        None => "—".into(),
        Some(bytes) if bytes < 1024 => format!("{bytes} B"),
        Some(bytes) if bytes < 1024 * 1024 => format!("{:.1} KB", bytes as f64 / 1024.),
        Some(bytes) => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

impl Browser {
    #[cfg(target_os = "linux")]
    fn hidden_toggle(&self, pane: PaneId, shown: bool, cx: &Context<Self>) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let label = if shown {
            "Hide hidden items"
        } else {
            "Show hidden items"
        };
        let art: &'static [u8] = if shown {
            b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path d='M2 12q10-14 20 0-10 14-20 0Z' fill='none' stroke='black' stroke-width='1.6'/><circle cx='12' cy='12' r='3' fill='none' stroke='black' stroke-width='1.6'/></svg>"
        } else {
            b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path d='M2 12q3-4 6-5m3-1q6-1 11 6-2 3-5 4m-3 2q-7 1-12-6m2-8 16 16' fill='none' stroke='black' stroke-width='1.6' stroke-linecap='round'/></svg>"
        };
        let button = button(cx, "hidden-items", "")
            .role(gpui::Role::Button)
            .aria_label(label)
            .aria_description("Hidden items are display only")
            .aria_toggled(if shown {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .when(shown, |button| button.bg(rgb(palette.accent_soft)))
            .child(svg().data(art).size(px(17.)).text_color(rgb(if shown {
                palette.accent
            } else {
                palette.muted
            })))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.workspace_modal_open() {
                    return;
                }
                let stride = this.state.get(pane).map(|pane_model| {
                    this.zoom[zoom_owner(pane)]
                        .level
                        .geometry(pane_model.tab().view.layout, this.file_width(pane, window))
                        .columns
                });
                let Some((tab, stride)) = this
                    .state
                    .get_mut(pane)
                    .map(|model| model.tab_mut())
                    .zip(stride)
                else {
                    return;
                };
                if !tab.toggle_hidden() {
                    return;
                }
                this.last_plain_row_click = None;
                let index = tab
                    .visual_focus()
                    .and_then(|path| tab.display_index(path))
                    .unwrap_or(0);
                this.scroll
                    .entry((pane, tab.id))
                    .or_default()
                    .scroll_to_item(index / stride, ScrollStrategy::Top);
                cx.notify();
            }));
        self.file_toolbar_tool(pane, Tool::Hidden, button, cx)
    }

    fn reset_file_zoom(
        &mut self,
        origin: &VisualSelectionOrigin,
        zoom: Zoom,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = origin.pane();
        let owner = zoom_owner(pane);
        if self.file_keyboard_blocked()
            || self.marquee.is_some()
            || self.tab_motion.grabbing()
            || self.sidebar.grabbing()
            || cx.has_active_drag()
            || self.zoom[owner].level != zoom
            || zoom == Zoom::default()
            || self.file_width(pane, window) != width
            || !self.state.is_visual_selection_current(origin)
        {
            return;
        }
        let Some(tab) = self.state.get(pane).map(|current| current.tab()) else {
            return;
        };
        let count = tab.display_order().len();
        if count > 0 {
            let Some(scroll) = self.scroll.get(&(pane, tab.id)) else {
                return;
            };
            let handle = scroll.0.borrow();
            if handle.deferred_scroll_to_item.is_some() {
                return;
            }
            let base = &handle.base_handle;
            let height = f32::from(base.bounds().size.height);
            let offset = f32::from(base.offset().y);
            if !height.is_finite() || height <= 0. || !offset.is_finite() {
                return;
            }
            let layout = tab.view.layout;
            let next = anchored_scroll(
                zoom.geometry(layout, width),
                Zoom::default().geometry(layout, width),
                count,
                -offset,
                height,
                0.,
                0.,
            );
            base.set_offset(point(px(0.), px(-next)));
        }
        self.zoom[owner] = PaneZoom::default();
        if self.state.active_id() == pane {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn files(
        &mut self,
        pane: PaneId,
        frame: FileFrame,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let tab = self.state.get(pane).expect("rendered pane exists").tab();
        let active_tab = tab.id;
        let current = tab.location.clone();
        let order = tab.display_order();
        let selection_origin = self.state.visual_selection_origin(pane);
        let count = order.len();
        let total = current.as_ref().map_or(0, |folder| {
            let public = folder.rows.len();
            #[cfg(target_os = "linux")]
            if tab.show_hidden() {
                return public + folder.hidden_rows.len();
            }
            public
        });
        #[cfg(target_os = "linux")]
        let can_show_hidden = current.is_some() && !tab.pending;
        #[cfg(not(target_os = "linux"))]
        let can_show_hidden = false;
        let view = tab.view;
        let grid = view.layout == Layout::Grid;
        let owner = zoom_owner(pane);
        let reduce_motion = self.reduce_motion(cx);
        let (view_slot, view_moving) =
            self.view_motion[owner].sample((pane, active_tab), view.layout, Instant::now(), reduce_motion);
        if view_moving {
            window.request_animation_frame();
        }
        let zoom = self.zoom[owner].level;
        let zoom_origin = (zoom != Zoom::default()).then(|| selection_origin.clone()).flatten();
        let (pane_width, pane_height) = frame.pane_size(pane);
        let width = (pane_width - PANE_INSETS).max(0.);
        let geometry = zoom.geometry(view.layout, width);
        let rem = f32::from(window.rem_size());
        let modified_column = (!grid).then(|| {
            // Content width already excludes the list wrapper. Reserve the
            // row's horizontal padding, left border, and both existing gaps.
            ModifiedColumn::fit(
                width,
                LIST_ICON_WIDTH + LIST_SIZE_WIDTH + 2.5 * rem + LIST_ROUNDING_SPACE,
                0.5 * rem,
                zoom,
            )
        }).flatten();
        let stride = geometry.columns;
        let status = tab
            .error
            .clone()
            .or_else(|| self.home_error.clone())
            .unwrap_or_else(|| {
                if current.is_none() && tab.pending {
                    "Opening folder…".into()
                } else if tab.visual_selection_active() && tab.visual_selection_count() > 0 {
                    format!("{} selected", tab.visual_selection_count())
                } else if count != total {
                    format!("{count} of {total} items")
                } else {
                    format!("{count} items")
                }
            });
        #[cfg(target_os = "linux")]
        let status = self.linux_document_status(pane).unwrap_or(status);
        #[cfg(target_os = "linux")]
        let status = self.pane_sizes_status(pane).map_or(status.clone(), |sizes| {
            format!("{sizes} · {status}")
        });
        let find = self
            .find
            .get(&(pane, active_tab))
            .map(|(input, _)| input.clone());
        let scroll = self.scroll.entry((pane, active_tab)).or_default().clone();
        let base_scroll = scroll.0.borrow().base_handle.clone();
        let wheel_blocked = self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.type_picker.is_some()
            || self.sort_menu.is_some();
        let browser = cx.entity().downgrade();
        let selected = self.state.active_id() == pane;
        let split = self.state.other_id().is_some();
        #[cfg(target_os = "linux")]
        let thumbnail_basis = (selected && !view_moving && !wheel_blocked && self.visible_preview_control_available(pane))
            .then(|| Some(grid_thumbnail_view::Basis {
                folder: self.state.active_folder_origin()?,
                origin: self.state.folder_types_origin()?,
                location: current.clone()?,
                order: order.clone(), scroll: scroll.clone(), geometry, layout: view.layout, zoom,
            })).flatten();
        #[cfg(target_os = "linux")]
        let production_thumbnails = thumbnail_basis.as_ref().and_then(|basis| self.grid_thumbnail_body(basis, window));
        let marquee = selection_origin
            .as_ref()
            .filter(|_| selected && !view_moving && !wheel_blocked)
            .map(|origin| {
                marquee_view::Body::new(
                    origin.clone(),
                    order.clone(),
                    geometry,
                    grid,
                    scroll.clone(),
                )
            });
        let preview_selection = marquee
            .as_ref()
            .and_then(|body| body.preview_members(self));
        #[cfg(all(test, target_os = "linux"))]
        let native_body = self.native_fence.as_ref().zip(selection_origin.as_ref())
            .zip(current.as_ref()).map(|((probe, origin), location)| browser_fence_test::Body {
                probe: probe.weak(), origin: origin.clone(), pane, tab: active_tab, layout: view.layout,
                location: location.clone(), order: order.clone(), geometry, scroll: scroll.clone(),
                active_scope: selected.then(|| self.state.folder_types_origin()).flatten(),
                settled: !view_moving, zoom,
            });
        #[cfg(target_os = "linux")]
        let measured_body = self.measured_tracker.as_ref().filter(|_| selected)
            .zip(selection_origin.as_ref()).map(|(tracker, origin)| {
                (tracker.clone(), origin.clone(), order.clone(), scroll.clone())
            });
        #[cfg(all(test, target_os = "linux"))]
        let thumbnail_rows = self.native_fence.as_ref()
            .filter(|probe| probe.nominates_thumbnails())
            .and_then(|_| native_body.clone());
        let file_location = current.clone();
        let label = tab.caption();
        let id = match pane {
            PaneId::Primary => ("primary-pane", 0),
            PaneId::Split(lifetime) => ("right-pane", lifetime),
        };

        self.workspace_panel(cx, palette.canvas)
            .id(id)
            .flex_shrink_0()
            .w(px(pane_width))
            .h(px(pane_height))
            .overflow_hidden()
            .when(split && selected, |p| p.border_color(rgb(palette.accent)))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if this.state.activate(pane) {
                        this.focus.focus(window, cx);
                        cx.notify();
                    }
                }),
            )
            .when(split, |p| {
                p.child(
                    div()
                        .h(px(45.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(10.))
                        .border_b_1()
                        .border_color(gpui::Hsla::from(rgb(palette.line)).opacity(0.82))
                        .bg(rgb(title_toolbar::mix_srgb(palette.canvas, palette.toolbar, 40)))
                        .child(
                            pane_header_icon(
                                cx,
                                "pane-back",
                                if pane == PaneId::Primary {
                                    "Back in main pane"
                                } else {
                                    "Back in other pane"
                                },
                                title_toolbar::Glyph::Back,
                                15.,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_in_pane(pane, Intent::Back, cx)
                            })),
                        )
                        .child(
                            pane_header_icon(
                                cx,
                                "pane-forward",
                                if pane == PaneId::Primary {
                                    "Forward in main pane"
                                } else {
                                    "Forward in other pane"
                                },
                                title_toolbar::Glyph::Forward,
                                15.,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_in_pane(pane, Intent::Forward, cx)
                            })),
                        )
                        .child(
                            pane_header_icon(
                                cx,
                                "pane-up",
                                if pane == PaneId::Primary {
                                    "Parent folder in main pane"
                                } else {
                                    "Parent folder in other pane"
                                },
                                title_toolbar::Glyph::Parent,
                                16.,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_in_pane(pane, Intent::Open, cx)
                            })),
                        )
                        .child(div().flex_1().min_w_0().truncate().px_1().child(label))
                        .when(can_show_hidden, |header| {
                            #[cfg(target_os = "linux")]
                            let header =
                                header.child(self.hidden_toggle(pane, tab.show_hidden(), cx));
                            header
                        })
                        .when(pane != PaneId::Primary, |header| {
                            header.child(
                                pane_header_icon(
                                    cx,
                                    "close-right-pane",
                                    "Close other folder",
                                    title_toolbar::Glyph::Close,
                                    15.,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_split(cx))),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .min_h(px(52.))
                    .flex_shrink_0()
                    .flex_wrap()
                    .pt(px(12.))
                    .pb(px(10.))
                    .border_b_1()
                    .border_color(gpui::Hsla::from(rgb(palette.line)).opacity(0.68))
                    .justify_end()
                    .child(self.view_switch(pane, view.layout, view_slot, palette, cx))
                    .child(div().flex_1().min_w_0())
                    .when(current.is_some() && find.is_none(), |toolbar| {
                        let button = button(cx, "find-folder", "Find")
                            .role(gpui::Role::Button)
                            .aria_label("Find in folder")
                            .aria_keyshortcuts("Control+F")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_find(pane, window, cx)
                            }));
                        toolbar.child(self.file_toolbar_tool(pane, Tool::Find, button, cx))
                    })
                    .children(self.folder_toolbar_action(
                        pane,
                        file_toolbar_focus::FolderAction::Search,
                        width,
                        cx,
                    ))
                    .when(current.is_some(), |toolbar| {
                        let types = tab.folder_types();
                        let selected_types = types.extensions().len() + usize::from(types.folders());
                        toolbar.child(self.type_picker(
                            pane, view.filter, selected_types, !tab.pending, cx,
                        ))
                    })
                    .children({
                        #[cfg(target_os = "linux")]
                        { self.pane_sizes_control(pane, cx) }
                        #[cfg(not(target_os = "linux"))]
                        { None::<Stateful<Div>> }
                    })
                    .children({
                        #[cfg(target_os = "linux")]
                        {
                            self.folder_toolbar_action(
                                pane,
                                file_toolbar_focus::FolderAction::NewFolder,
                                width,
                                cx,
                            )
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            None::<Stateful<Div>>
                        }
                    })
                    .when(current.is_some(), |toolbar| {
                        toolbar.child(self.sort_picker(pane, view, !tab.pending, cx))
                    })
                    .when(can_show_hidden && !split, |toolbar| {
                        #[cfg(target_os = "linux")]
                        let toolbar =
                            toolbar.child(self.hidden_toggle(pane, tab.show_hidden(), cx));
                        toolbar
                    }),
            )
            .when_some(find, |panel, input| {
                #[cfg(target_os = "linux")]
                let clear = self.inline_find_clear(pane, &input, cx);
                #[cfg(not(target_os = "linux"))]
                let clear = None::<Stateful<Div>>;
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .child(div().flex_1().min_w_0().child(input))
                        .children(clear)
                        .child(
                            button(cx, "close-find", "×")
                                .aria_label("Close Find in folder")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_find_query((pane, active_tab), String::new());
                                    this.find.remove(&(pane, active_tab));
                                    this.focus.focus(window, cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(!grid, |pane_el| {
                let primary = pane == PaneId::Primary;
                pane_el.child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .h(px(33.))
                        .border_b_1()
                        // Keep the original 1 px reservation; only the rule paint moves.
                        .border_color(if primary { rgba(0) } else { rgb(palette.line).into() })
                        .when(primary, |header| {
                            header.child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, (), window, _| {
                                        if bounds.size.width > px(0.) {
                                            window.paint_quad(gpui::fill(
                                                bounds,
                                                rgba((palette.line << 8) | 0xd1),
                                            ));
                                        }
                                    },
                                )
                                .absolute()
                                .left(px(8.))
                                .right(px(8.))
                                .bottom(px(-1.))
                                .h(px(1.)),
                            )
                        })
                        .text_color(rgb(palette.muted))
                        .child(list_sort_heading(pane, view, Sort::Name, "Name", cx))
                        .when_some(modified_column, |heading, date| {
                            heading.child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        list_sort_heading(
                                            pane, view, Sort::Modified, "Date modified", cx,
                                        )
                                        .w(px(date.width()))
                                        .flex_shrink_0()
                                        .justify_end()
                                        .role(gpui::Role::Button)
                                        .aria_label("Sort by Date modified"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .justify_end()
                                            .w(px(LIST_SIZE_WIDTH))
                                            .child(list_sort_heading(
                                                pane, view, Sort::Size, "Size", cx,
                                            )),
                                    ),
                            )
                        })
                        .when(modified_column.is_none(), |heading| {
                            heading.child(list_sort_heading(pane, view, Sort::Size, "Size", cx))
                        }),
                )
            })
            .child(
                div()
                    .id(("file-list-background", active_tab as usize))
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                            this.background_context(pane, event.position, window, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .when(count != 0, |view_el| {
                        #[cfg(target_os = "linux")]
                        let thumbnail_rows_production = production_thumbnails.clone();
                        let body = div()
                                .relative()
                                .size_full()
                                .id("file-virtual-body")
                                .child(
                                    uniform_list(
                                        ("files", active_tab as usize),
                                        count.div_ceil(stride),
                                        cx.processor(move |this, range: Range<usize>, _, cx| {
                                            let Some(folder) = &file_location else {
                                                return Vec::new();
                                            };
                                            range
                                                .map(|index| {
                                                    let start = index * stride;
                                                    let end = (start + stride).min(count);
                                                    let line = div()
                                                        .w_full()
                                                        .flex()
                                                        .when(grid, |line| {
                                                            line.h(px(geometry.row_height))
                                                                .items_center()
                                                        })
                                                        .children((start..end).map(|i| {
                                                            let (row, display_only) =
                                                                folder.display_entry(order[i]);
                                                            this.row(
                                                                pane,
                                                                row,
                                                                i,
                                                                grid,
                                                                zoom,
                                                                modified_column,
                                                                (
                                                                    selection_origin.as_ref(),
                                                                    display_only,
                                                                    preview_selection
                                                                        .as_ref()
                                                                        .map(|slots| slots.binary_search(&i).is_ok()),
                                                                ),
                                                                #[cfg(target_os = "linux")]
                                                                thumbnail_rows_production.as_ref(),
                                                                cx,
                                                            )
                                                        }));
                                                    #[cfg(target_os = "linux")]
                                                    let line = line.when_some(
                                                        thumbnail_rows_production.as_ref()
                                                            .filter(|body| !grid && body.candidate(index)),
                                                        |line, body| {
                                                            let body = body.clone();
                                                            // The paint witness is the full-width virtual line, not
                                                            // the bordered row's inner decoration or the measured row.
                                                            line.relative().child(
                                                                canvas(
                                                                    |_, _, _| (),
                                                                    move |bounds, (), window, _| body.observe(index, false, bounds, window),
                                                                ).absolute().inset_0()
                                                            )
                                                        },
                                                    );
                                                    #[cfg(all(test, target_os = "linux"))]
                                                    let line = line.when_some(
                                                        thumbnail_rows.as_ref().filter(|body| body.active_scope.is_some()),
                                                        |line, body| {
                                                            let body = body.clone();
                                                            line.relative().child(
                                                                canvas(
                                                                    |_, _, _| (),
                                                                    move |bounds, (), window, _| body.paint_thumbnail_line(index, bounds, window),
                                                                )
                                                                .absolute()
                                                                .inset_0(),
                                                            )
                                                        },
                                                    );
                                                    line
                                                })
                                                .collect()
                                        }),
                                    )
                                    .size_full()
                                    .track_scroll(&scroll),
                                )
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |bounds, (), window, _cx| {
                                            #[cfg(target_os = "linux")]
                                            if let Some(body) = &production_thumbnails {
                                                body.finish(bounds, browser.clone(), window, _cx);
                                                let weak = browser.clone();
                                                let clip = bounds.intersect(&window.content_mask().bounds);
                                                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                                                    if phase == DispatchPhase::Capture && clip.contains(&event.position) {
                                                        let _ = weak.update(cx, |this, cx| {
                                                            if this.revoke_grid_thumbnails(window) { cx.notify(); }
                                                        });
                                                    }
                                                });
                                            }
                                            #[cfg(all(test, target_os = "linux"))]
                                            if let Some(body) = &native_body {
                                                body.paint(bounds, window);
                                            }
                                            #[cfg(target_os = "linux")]
                                            if let Some((tracker, origin, order, scroll)) = &measured_body {
                                                tracker.paint(pane, active_tab, origin, order, scroll, bounds, window);
                                            }
                                            window.on_mouse_event(
                                                move |event: &ScrollEvent, phase, _, cx| {
                                                    if phase != DispatchPhase::Capture
                                                        || wheel_blocked
                                                        || !event.modifiers.control
                                                        || !bounds.contains(&event.position)
                                                    {
                                                        return;
                                                    }
                                                    // Consume the wheel before UniformList can scroll the old layout.
                                                    cx.stop_propagation();
                                                    let _ = browser.update(cx, |this, cx| {
                                                        if this.zoom[owner].level != zoom
                                                            || this.state.get(pane).is_none_or(
                                                                |p| p.tab().id != active_tab,
                                                            )
                                                        {
                                                            return;
                                                        }
                                                        let Some(next) =
                                                            this.zoom[owner].wheel(event)
                                                        else {
                                                            return;
                                                        };
                                                        let old_offset = base_scroll.offset();
                                                        let relative =
                                                            event.position - bounds.origin;
                                                        let offset = anchored_scroll(
                                                            geometry,
                                                            next.geometry(view.layout, width),
                                                            count,
                                                            -f32::from(old_offset.y),
                                                            f32::from(bounds.size.height),
                                                            f32::from(relative.x),
                                                            f32::from(relative.y),
                                                        );
                                                        base_scroll.set_offset(point(
                                                            old_offset.x,
                                                            px(-offset),
                                                        ));
                                                        this.zoom[owner].level = next;
                                                        cx.notify();
                                                    });
                                                },
                                            );
                                        },
                                    )
                                    .absolute()
                                    .inset_0(),
                                );
                        let body = match marquee {
                            Some(marquee) => marquee.decorate(body, self, cx),
                            None => body,
                        };
                        view_el.child(body)
                    })
                    .when(current.is_none(), |view_el| {
                        #[cfg(target_os = "linux")]
                        let retry = self.failed_split_retry_button(pane, width, cx);
                        #[cfg(not(target_os = "linux"))]
                        let retry = None::<Stateful<Div>>;
                        view_el.when_some(retry, |view_el, retry| {
                            view_el.child(
                                div()
                                    .size_full()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .text_color(rgb(palette.muted))
                                    .child("Couldn’t open saved folder")
                                    .child(retry),
                            )
                        })
                    })
                    .when(count == 0 && current.is_some(), |view_el| {
                        #[cfg(target_os = "linux")]
                        let reset = self.no_match_button(pane, width, cx);
                        #[cfg(not(target_os = "linux"))]
                        let reset = None::<Stateful<Div>>;
                        // The toolbar can wrap, so pane height alone does not tell us
                        // whether the filtered-state reset will fit. Keep its original
                        // compact layout, and keep stacked split panes compact too.
                        let spacious_empty = total == 0
                            && reset.is_none()
                            && !split
                            && pane_height >= 360.
                            && width >= 260.;
                        view_el.when(spacious_empty, |view_el| {
                            view_el.child(
                            div()
                                .size_full()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .text_center()
                                .px(px(25.))
                                .text_color(rgb(palette.muted))
                                .child(
                                    div()
                                        .size(px(64.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(19.))
                                        .bg(rgb(palette.preview))
                                        .child(
                                            title_toolbar::Glyph::Folder
                                                .icon(palette.symbol)
                                                .size(px(30.)),
                                        ),
                                )
                                .child(
                                    div()
                                        .mt(px(19.))
                                        .text_size(px(16.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(palette.ink))
                                        .child("This folder is empty"),
                                ),
                            )
                        }).when(!spacious_empty, |view_el| {
                            view_el.child(div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(palette.muted))
                                .child(if total == 0 {
                                    "This folder is empty"
                                } else {
                                    "No matching items"
                                })
                                .when_some(reset, |state, reset| {
                                    state.flex_col().gap_2().child(reset)
                                }),
                            )
                        })
                    }),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(palette.line))
                    .h(px(30.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child(div().flex_1().truncate().child(status))
                    .children({
                        #[cfg(target_os = "linux")]
                        { thumbnail_basis.as_ref().map(|basis| self.grid_thumbnail_control(basis, width < 190., cx)) }
                        #[cfg(not(target_os = "linux"))]
                        { None::<Stateful<Div>> }
                    })
                    .when_some(self.session.error.filter(|_| selected), |bar, message| {
                        bar.child(div().truncate().child(message))
                    })
                    .when(zoom != Zoom::default(), |bar| {
                        let label = format!("{}%", zoom.percent());
                        if let Some(origin) = zoom_origin {
                            let reset = button(cx, "reset-file-zoom", label)
                                .h(px(22.))
                                .px_1()
                                .flex_shrink_0()
                                .role(gpui::Role::Button)
                                .aria_label(format!("Reset file zoom, currently {} percent", zoom.percent()))
                                // Like wheel zoom, this changes the pointer's pane
                                // without selecting it or moving another pane's focus.
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, event, window, cx| {
                                    if let gpui::ClickEvent::Mouse(event) = event
                                        && (event.down.button != gpui::MouseButton::Left
                                            || event.up.button != gpui::MouseButton::Left)
                                    {
                                        return;
                                    }
                                    this.reset_file_zoom(&origin, zoom, width, window, cx);
                                }));
                            bar.child(self.file_toolbar_tool(pane, Tool::ResetZoom, reset, cx))
                        } else {
                            bar.child(label)
                        }
                    }),
            )
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, target_os = "linux"))]
        if let Some(probe) = &self.native_fence {
            probe.validate_thumbnail(self, window);
        }
        #[cfg(target_os = "linux")]
        self.check_grid_thumbnails(window);
        self.preview_anchor.clear();
        self.sync_marquee(window, cx);
        let palette = self.settings.palette(settings_view::system_dark(window));
        workspace_palette::set(palette, cx);
        #[cfg(target_os = "linux")]
        let (terminal_above, terminal_below) = self
            .terminal_edge
            .surround(self.embedded_terminal_panel(window, cx));
        #[cfg(target_os = "linux")]
        let terminal_focused = self
            .terminal
            .as_ref()
            .is_some_and(|terminal| terminal.focused_handle(window).is_some());
        #[cfg(not(target_os = "linux"))]
        let terminal_focused = false;
        let quick_preview = self.quick_preview_overlay(window, cx);
        let file_activity = self.file_activity_overlay(window, cx);
        let workspace_dialog = self.workspace_dialog_overlay(window, cx);
        let compare_overlay = self.compare_overlay(window, cx);
        let settings_overlay = self.settings_overlay(window, cx);
        let batch_rename_overlay = self.batch_rename_overlay(window, cx);
        #[cfg(target_os = "linux")]
        let appimage_overlay = self.appimage_overlay(window, cx);
        let search_overlay = self.search_overlay(window, cx);
        let row_context_overlay = self.row_context_overlay(window, cx);
        let path_edit_overlay = self.path_edit_overlay(window, cx);
        #[cfg(target_os = "linux")]
        let new_folder_open = self.new_folder.is_some() || self.zip_create.is_some();
        #[cfg(not(target_os = "linux"))]
        let new_folder_open = false;
        let file_action_overlay = self.file_action_overlay(window, cx);
        #[cfg(target_os = "linux")]
        let linux_open_with_open = self.linux_open_with.is_some();
        #[cfg(not(target_os = "linux"))]
        let linux_open_with_open = false;
        self.sync_sort_picker(window, cx);
        self.sync_type_picker(window, cx);
        self.sync_file_toolbar(window, cx);
        let frame = self.file_frame(window);
        let details_visible = self.details_dock_rendered(&frame);
        let ordinary_details_visible = details_visible;
        #[cfg(all(test, target_os = "linux"))]
        let ordinary_details_visible = {
            self.sync_tags_fixture(window);
            ordinary_details_visible
                && !self.native_tags.as_ref().is_some_and(browser_tags_test::Fixture::owns_input)
        };
        #[cfg(target_os = "linux")]
        self.sync_details_quick_preview(&frame, ordinary_details_visible, window);
        #[cfg(target_os = "linux")]
        self.sync_details_duplicate(&frame, ordinary_details_visible, window);
        #[cfg(target_os = "linux")]
        self.sync_no_match_recovery(window);
        self.sync_folder_usage(ordinary_details_visible, cx);
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        self.sync_details_photo(ordinary_details_visible, window, cx);
        if self
            .dock_resize
            .as_ref()
            .is_some_and(|gesture| gesture.layout.is_some() && frame.placement.is_none())
        {
            self.cancel_dock_resize();
        }
        for (index, dock) in Dock::ALL.into_iter().enumerate() {
            if !self.dock_can_resize(dock, frame) {
                if self
                    .dock_resize
                    .as_ref()
                    .is_some_and(|gesture| gesture.dock == dock)
                {
                    self.cancel_dock_resize();
                }
                if self.dock_focus[index].is_focused(window) {
                    self.focus.focus(window, cx);
                }
            }
        }
        let places_visible = frame.panel(Panel::Dock(Dock::Places)).is_some()
            || self.dock_drag.as_ref().is_some_and(|drag| drag.lifted && drag.dock == Dock::Places);
        if places_visible {
            self.sync_tree(cx);
        } else if self.tree_focus_active(window) && !self.workspace_modal_open() {
            self.focus.focus(window, cx);
        }
        self.checkpoint_session(cx);
        let lift = self
            .dock_drag
            .as_ref()
            .filter(|drag| drag.lifted)
            .map(|drag| (drag.dock, drag.overlay(frame.area)));
        let sidebar_rect = lift
            .filter(|(dock, _)| *dock == Dock::Places)
            .map(|(_, rect)| rect)
            .or_else(|| frame.panel(Panel::Dock(Dock::Places)));
        let sidebar = if let Some(rect) = sidebar_rect {
            Some(if self.tree.open {
                self.folder_tree_panel(rect.width, false, window, cx)
            } else {
                self.sidebar_view(rect.width, window, cx)
            })
        } else {
            self.cancel_sidebar_drag(cx);
            None
        };
        let mut preview_sidebar = lift
            .filter(|(dock, _)| *dock == Dock::Places)
            .and_then(|_| frame.placement?.panel(Panel::Dock(Dock::Places)))
            .map(|rect| {
                if self.tree.open {
                    self.folder_tree_panel(rect.width, true, window, cx)
                } else {
                    self.sidebar_view(rect.width, window, cx)
                }
            });
        #[cfg(target_os = "linux")]
        self.sync_inline_find_clear(window, cx);
        #[cfg(not(all(test, target_os = "linux")))]
        let (left, right) = {
            let left = self.files(PaneId::Primary, frame, window, cx);
            let right = self.state.other_id().map(|pane| self.files(pane, frame, window, cx));
            (left, right)
        };
        #[cfg(all(test, target_os = "linux"))]
        let (left, right) = {
            let peer = self.state.other_id();
            let mut file_surface = |pane| self.tags_fixture_center(pane, frame, window, cx)
                .unwrap_or_else(|| self.files(pane, frame, window, cx));
            (file_surface(PaneId::Primary), peer.map(file_surface))
        };
        let has_right = right.is_some();
        #[cfg(target_os = "linux")]
        let previous_crumb_anchor = self.crumb_picker.begin_frame();
        let tabs = self.tab_strip(window, cx);
        let tab = self.state.active().tab();
        let current = tab.location.clone();
        let chosen = tab.actionable_single();
        let visual_count = tab.visual_selection_count();
        let crumb_scope = self.state.active_folder_origin();
        let crumbs = current
            .iter()
            .flat_map(|folder| folder.crumbs.iter().map(move |crumb| (folder, crumb)))
            .enumerate()
            .map(|(index, (folder, (label, path)))| {
                let id = ("crumb", index);
                if path == &folder.path {
                    let item = title_toolbar::nav_label(
                        id,
                        label.clone(),
                        format!("Current folder: {}", folder.display_path),
                        true,
                    );
                    #[cfg(target_os = "linux")]
                    let item = match crumb_scope.clone() {
                        Some(origin) => self.bind_current_crumb(item, origin, folder, cx),
                        None => item,
                    };
                    item
                } else if let Some(origin) = crumb_scope.clone() {
                    let path = path.clone();
                    title_toolbar::nav_ancestor(cx, id, label.clone(), |control| {
                        control
                            .role(gpui::Role::Button)
                            .aria_label(format!("Open ancestor {label}"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.state.is_active_folder_current(&origin)
                                    && !this.workspace_modal_open()
                                {
                                    this.go_in(origin.key().0, path.clone(), Intent::Open, cx);
                                }
                            }))
                    })
                } else {
                    title_toolbar::nav_label(id, label.clone(), label.clone(), false)
                }
            })
            .collect::<Vec<_>>();
        let files_rect = frame.panel(Panel::Files).expect("file workspace");
        let mut body = div().relative().size_full().overflow_hidden().child(
            dock_view::dock_slot(files_rect)
                .flex()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .when(
                    frame.split.is_some_and(|split| split.axis == Axis::Down),
                    |p| p.flex_col(),
                )
                .child(left)
                .when_some(frame.split, |p, split| {
                    p.child(self.split_divider(split, window, cx))
                })
                .children(right),
        );
        if frame.placement.is_none() && lift.is_none() {
            for dock in Dock::ALL {
                if let Some(rect) = frame.panel(Panel::Dock(dock)) {
                    let x = if dock == Dock::Places {
                        rect.x + rect.width
                    } else {
                        rect.x - DIVIDER
                    };
                    body = body.child(
                        dock_view::dock_slot(Rect {
                            x,
                            y: 0.,
                            width: DIVIDER,
                            height: rect.height,
                        })
                        .child(self.dock_divider(dock, rect.width, None, window, cx)),
                    );
                }
            }
        } else if self.dock_drag.is_none() {
            for dock in Dock::ALL {
                let Some(resizer) = self.custom_dock_resizer(dock, frame) else {
                    continue;
                };
                body = body.child(
                    dock_view::dock_slot(resizer.divider).child(self.dock_divider(
                        dock,
                        resizer.size,
                        Some(resizer),
                        window,
                        cx,
                    )),
                );
            }
        }
        let details_rect = lift
            .filter(|(dock, _)| *dock == Dock::Details)
            .map(|(_, rect)| rect)
            .or_else(|| frame.panel(Panel::Dock(Dock::Details)));
        let details_empty = chosen.is_none() && visual_count == 0;
        let details_view = || {
            let panel = self.workspace_panel(cx, palette.inspector)
                .relative()
                .size_full()
                .overflow_hidden()
                .flex_shrink_0()
                .p_3()
                .gap_2()
                .children(details_surface::wash(
                    self.settings.panel_layout().is_islands(),
                    palette,
                ))
                .child(self.dock_header(Dock::Details, cx));
            #[cfg(all(test, target_os = "linux"))]
            if let Some(details) = self.tags_fixture_details() {
                return panel.child(details);
            }
            panel.children({
                    #[cfg(any(target_os = "linux", target_os = "windows"))]
                    { self.details_photo_control(cx) }
                    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                    { None::<Div> }
                })
                .when(details_empty, |panel| panel.child(empty_details(palette)))
                .when(!details_empty, |panel| {
                    panel.child(
                        div()
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(if visual_count > 0 && tab.visual_selection_active() {
                                format!("{visual_count} selected")
                            } else {
                                chosen.map_or("Nothing selected".into(), |row| row.name.clone())
                            }),
                    )
                })
                .children(
                    tab.visual_selection_summary()
                        .into_iter()
                        .flat_map(selection_details)
                        .flatten()
                        .map(|line| div().text_color(rgb(palette.muted)).child(line)),
                )
                .when_some(chosen, |view, row| {
                    view.child(div().text_color(rgb(palette.muted)).child(match row.kind {
                        Kind::Folder => "Folder".into(),
                        Kind::Link => "Link".into(),
                        Kind::File => file_size(row.size),
                    }))
                })
                .when(chosen.is_some_and(|row| row.kind == Kind::Folder), |view| {
                    view.child(self.folder_usage_control(cx))
                })
                .children(chosen.and_then(|row| self.open_with_control(row, cx)))
                .children(self.desktop_terminal_control(cx))
                .children({
                    #[cfg(target_os = "linux")]
                    {
                        chosen.and_then(|row| self.appimage_control(row, cx))
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        None::<Stateful<Div>>
                    }
                })
                .when_some(
                    current.as_deref().zip(chosen).filter(|(folder, row)| {
                        let name = std::ffi::OsStr::new(&row.name);
                        row.kind != Kind::Link
                            && row.path.parent().map(|path| path.as_os_str())
                                == Some(folder.path.as_os_str())
                            && row.path.file_name() == Some(name)
                            && folder.path.join(name).as_os_str() == row.path.as_os_str()
                    }),
                    |panel, (folder, row)| {
                        // Only the current listing snapshot supplies these facts.
                        // The panel never refreshes metadata or follows a path.
                        let fact = |label: &'static str, value: String, description: Option<String>| {
                            div()
                                .flex()
                                .min_w_0()
                                .flex_shrink_0()
                                .gap_2()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(palette.muted))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .max_w(px(130.))
                                        .truncate()
                                        .text_right()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(palette.ink))
                                        .id(if description.is_some() {
                                            "details-location-value"
                                        } else {
                                            "details-modified-value"
                                        })
                                        .role(gpui::Role::Label)
                                        .when_some(description, |value, description| {
                                            let value = value.aria_description(description.clone());
                                            match self.state.ordinary_selection_origin() {
                                                Some((origin, live)) if std::ptr::eq(live, row) => {
                                                    view_switch::passive_details_location_hint(
                                                        value,
                                                        origin,
                                                        description,
                                                        cx,
                                                    )
                                                }
                                                _ => value,
                                            }
                                        })
                                        .child(value),
                                )
                        };
                        panel.child(
                            div()
                                .flex()
                                .flex_col()
                                // A shallow dock keeps its existing controls;
                                // metadata uses only the remaining height.
                                .flex_1()
                                .min_h_0()
                                .min_w_0()
                                .overflow_hidden()
                                .border_t_1()
                                .border_color(rgb(palette.line))
                                .gap_1()
                                .text_xs()
                                .child(fact("Modified", modified_label(row.modified), None))
                                .child(fact(
                                    "Location",
                                    folder.name.clone(),
                                    Some(folder.display_path.clone()),
                                ))
                                .children({
                                    #[cfg(target_os = "linux")]
                                    { self.details_quick_preview_control(cx) }
                                    #[cfg(not(target_os = "linux"))]
                                    { None::<Stateful<Div>> }
                                })
                                .children({
                                    #[cfg(target_os = "linux")]
                                    { self.details_duplicate_control(row, cx) }
                                    #[cfg(not(target_os = "linux"))]
                                    { None::<Stateful<Div>> }
                                }),
                        )
                    },
                )
        };
        let details = details_rect.map(|_| details_view());
        let mut lifted_panel = None;
        for (dock, view) in [
            (Dock::Places, sidebar.zip(sidebar_rect)),
            (Dock::Details, details.zip(details_rect)),
        ] {
            let Some((view, rect)) = view else {
                continue;
            };
            if lift.is_some_and(|(moving, _)| moving == dock) {
                if let Some(target) = frame.placement.and_then(|g| g.panel(Panel::Dock(dock))) {
                    let preview = match dock {
                        Dock::Places => preview_sidebar.take(),
                        Dock::Details => Some(details_view()),
                    };
                    if let Some(preview) = preview {
                        body = body.child(dock_view::dock_slot(target).child(preview.size_full()));
                    }
                }
                lifted_panel = Some(
                    dock_view::dock_slot(rect)
                        .occlude()
                        .shadow_lg()
                        .rounded_xl()
                        .child(view.size_full()),
                );
            } else {
                body = body.child(dock_view::dock_slot(rect).child(view.size_full()));
            }
        }
        body = body
            .children(lifted_panel)
            .when(self.dock_drag.is_some(), |body| {
                body.child(self.dock_drag_events(cx))
            });

        let crumb_count = crumbs.len();
        let path_ready = current.is_some() && !tab.pending;
        let (mut nav_left, nav_right) = self.nav_contents(
            path_ready,
            chosen.is_some_and(|row| row.kind == Kind::File),
            [sidebar_rect.is_some(), details_visible],
            has_right,
            frame.width,
            f32::from(window.viewport_size().width),
            crumbs,
            cx,
        );
        let crumb_end = nav_left.len() - usize::from(path_ready);
        let crumb_start = crumb_end - crumb_count;
        let rail_key = title_toolbar::rail_key(window, &nav_left, &nav_right, crumb_start..crumb_end, crumb_scope);
        self.desktop_rail.request(&rail_key);
        // Don't shift the title's tab track underneath a captured drag.
        // If its measured environment changed, cancel first, never use an
        // out-of-date fit to shove existing navigation controls off-screen.
        if self.tab_motion.grabbing() && self.desktop_rail.needs_measurement(&rail_key) {
            self.cancel_tab_drag(cx);
        }
        let rail_frozen = self.desktop_rail_frozen();
        let measured = self.desktop_rail.current(&rail_key, rail_frozen);
        let placement = measured.placement;
        #[cfg(target_os = "linux")]
        let crumb_overlay = self.reconcile_crumb_picker(
            previous_crumb_anchor, rail_key.clone(), &measured,
            !self.desktop_rail.needs_measurement(&rail_key), window, cx,
        );
        #[cfg(target_os = "linux")]
        let crumb_input = self.crumb_picker.owns_input(window);
        #[cfg(not(target_os = "linux"))]
        let crumb_input = false;
        let compact_crumbs = measured.suffix.is_some();
        let nav_middle = measured.suffix.map_or_else(
            || div().flex_1(),
            |suffix| {
                let path = if path_ready { nav_left.pop() } else { None };
                title_toolbar::nav_track(nav_left.split_off(crumb_start), path, suffix)
            },
        );
        let moved = placement != title_toolbar::Placement::Title;
        let measure = !rail_frozen && self.desktop_rail.needs_measurement(&rail_key);

        let root = div();
        #[cfg(target_os = "linux")]
        let root = root
            .children(self.measured_tracker.as_ref().map(measured_sort_view::Tracker::capture))
            .on_key_down(cx.listener(Browser::measured_key_down))
            .on_key_up(cx.listener(Browser::measured_key_up))
            .on_modifiers_changed(cx.listener(Browser::measured_modifiers))
            .on_key_down(cx.listener(Browser::crumb_picker_key_down))
            .on_key_up(cx.listener(Browser::crumb_picker_key_up))
            .on_key_down(cx.listener(Browser::single_rename_key_down))
            .capture_key_up(cx.listener(Browser::single_rename_key_up))
            // Passive revocation only. Existing routing and button ownership
            // stay with the same controls; nothing consumes these events.
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                this.details_quick_preview.revoke();
                this.details_duplicate.revoke();
                this.no_match_recovery.revoke();
                this.revoke_inline_find_press();
            }))
            .capture_any_mouse_up(cx.listener(|this, event: &gpui::MouseUpEvent, _, _| {
                if event.button != gpui::MouseButton::Left || event.modifiers.modified() {
                    this.details_quick_preview.revoke();
                    this.details_duplicate.revoke();
                    this.no_match_recovery.revoke();
                    this.revoke_inline_find_press();
                }
            }))
            .capture_key_down(cx.listener(|this, _, _, _| {
                this.details_quick_preview.revoke();
                this.details_duplicate.revoke();
                this.no_match_recovery.revoke();
                this.revoke_inline_find_press();
            }))
            .capture_key_up(cx.listener(|this, _, _, _| {
                this.details_duplicate.revoke();
                this.revoke_inline_find_press();
            }))
            .on_modifiers_changed(cx.listener(|this, _, _, _| {
                this.details_quick_preview.revoke();
                this.details_duplicate.revoke();
                this.no_match_recovery.revoke();
                this.revoke_inline_find_press();
            }));
        #[cfg(all(test, target_os = "linux"))]
        let root = root
            .children(self.native_fence.as_ref().map(browser_fence_test::Probe::capture))
            .on_key_down(cx.listener(browser_fence_test::Probe::probe_key))
            .on_key_down(cx.listener(Browser::draft_fixture_key))
            .on_key_down(cx.listener(Browser::tags_fixture_key));
        root.relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.backdrop))
            .text_sm()
            .text_color(rgb(palette.ink))
            .key_context(
                if !terminal_focused
                    && self.batch_rename.is_none()
                    && !self.settings.is_open()
                    && self.path_edit.is_none()
                    && !new_folder_open
                    && self.row_menu.is_none()
                    && !crumb_input
                    && self.type_picker.is_none()
                    && self.search_dialog.is_none()
                    && !linux_open_with_open
                    && {
                        #[cfg(all(test, target_os = "linux"))]
                        { !self.native_draft.as_ref().is_some_and(browser_draft_test::Fixture::owns_input)
                            && !self.native_tags.as_ref().is_some_and(browser_tags_test::Fixture::owns_input) }
                        #[cfg(not(all(test, target_os = "linux")))]
                        { true }
                    }
                {
                    "Wanderer"
                } else {
                    "WandererModal"
                },
            )
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Browser::file_toolbar_key))
            .on_key_down(cx.listener(Browser::select_all_file_rows_key))
            .on_key_down(cx.listener(Browser::select_file_boundary_key))
            .on_action(cx.listener(move |this, _: &OpenSettings, window, cx| {
                if !new_folder_open {
                    this.open_settings(window, cx);
                }
            }))
            .on_action(cx.listener(move |this, _: &EditPath, window, cx| {
                if !new_folder_open {
                    this.open_path_edit(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenTypePicker, window, cx| {
                this.toggle_type_picker(this.state.active_id(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &FileContext, window, cx| {
                this.keyboard_row_context(window, cx)
            }))
            .on_action(cx.listener(|this, _: &DismissSort, window, cx| {
                #[cfg(target_os = "linux")]
                if this.appimage_dialog.is_some() {
                    this.close_appimage_dialog(window, cx);
                    return;
                }
                #[cfg(target_os = "linux")]
                if this.zip_create.is_some() {
                    this.dismiss_zip_create(window, cx);
                    return;
                }
                if this.compare_dialog.is_some() {
                    this.escape_compare(window, cx);
                    return;
                }
                if this.workspace_dialog.is_some() {
                    this.close_workspace_dialog(window, cx);
                    return;
                }
                if this.file_activity.is_some() {
                    this.close_file_activity(window, cx);
                    return;
                }
                if this.quick_preview.is_some() {
                    this.close_quick_preview(window, cx);
                    return;
                }
                if this.file_action_dialog.is_some() {
                    this.close_file_action_dialog(window, cx);
                    return;
                }
                if this.search_dialog.is_some() {
                    this.close_search_dialog(window, cx);
                    return;
                }
                if !this.cancel_dock_drag(cx)
                    && !this.cancel_tab_drag(cx)
                    && !this.cancel_sidebar_drag(cx)
                    && this.sort_menu.take().is_some()
                {
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &FocusDivider, window, cx| {
                this.sort_menu = None;
                #[cfg(target_os = "linux")]
                if this.sidebar_keyboard_focused(window) {
                    this.leave_sidebar_keyboard(window, cx);
                    return;
                }
                let frame = this.file_frame(window);
                let mut available = vec![];
                if frame.split.is_some() {
                    available.push(&this.divider_focus);
                }
                available.extend(
                    Dock::ALL
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, dock)| {
                            this.dock_can_resize(dock, frame).then_some(&this.dock_focus[index])
                        }),
                );
                #[cfg(target_os = "linux")]
                if let Some(focus) = this.terminal.as_ref().and_then(|term| term.grip_handle()) {
                    available.push(focus);
                }
                let next = available
                    .iter()
                    .position(|focus| focus.is_focused(window))
                    .map_or(0, |index| index + 1);
                if let Some(next) = available.get(next).copied() {
                    next.focus(window, cx);
                } else {
                    #[cfg(target_os = "linux")]
                    if this.enter_sidebar_keyboard(window, cx) {
                        return;
                    }
                    this.focus.focus(window, cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleQuickPreview, window, cx| {
                #[cfg(target_os = "linux")]
                if this.single_rename.is_some() {
                    return;
                }
                this.toggle_quick_preview(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindInFolder, window, cx| {
                this.close_search_dialog(window, cx);
                this.start_find(this.state.active_id(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenIndexedSearch, window, cx| {
                if !this.file_keyboard_blocked() {
                    this.open_indexed_search_dialog(window, cx);
                }
            }))
            .on_action(cx.listener(|_this, _: &OpenNewFolder, _window, _cx| {
                #[cfg(target_os = "linux")]
                if !_this.file_keyboard_blocked() {
                    _this.open_new_folder(_window, _cx);
                }
            }))
            .on_action(cx.listener(|_this, _: &FocusTerminal, _window, _cx| {
                #[cfg(target_os = "linux")]
                _this.focus_or_open_embedded_terminal(_window, _cx);
            }))
            .on_action(cx.listener(|this, _: &NewTab, _, cx| this.new_tab(cx)))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| this.cycle_tabs(false, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, _, cx| this.cycle_tabs(true, cx)))
            .on_action(cx.listener(|this, _: &ListView, window, cx| {
                this.change_view(this.state.active_id(), window, cx, |view| {
                    view.layout = Layout::List
                });
            }))
            .on_action(cx.listener(|this, _: &GridView, window, cx| {
                this.change_view(this.state.active_id(), window, cx, |view| {
                    view.layout = Layout::Grid
                });
            }))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                this.close(this.state.primary().active, cx);
            }))
            .on_action(cx.listener(|this, _: &Back, _, cx| this.move_in_history(Intent::Back, cx)))
            .on_action(
                cx.listener(|this, _: &Forward, _, cx| this.move_in_history(Intent::Forward, cx)),
            )
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_in_history(Intent::Open, cx)))
            .on_action(
                cx.listener(|this, _: &Refresh, _, cx| this.move_in_history(Intent::Refresh, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| {
                if !this.commit_sort_cursor(window, cx) {
                    this.open_selection(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectUp, window, cx| {
                if !this.move_sort_cursor(-1, cx) {
                    this.select_row(-1, true, false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectDown, window, cx| {
                if !this.move_sort_cursor(1, cx) {
                    this.select_row(1, true, false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| {
                this.select_row(-1, false, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| {
                this.select_row(1, false, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExtendSelectUp, window, cx| {
                this.select_row(-1, true, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExtendSelectDown, window, cx| {
                this.select_row(1, true, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExtendSelectLeft, window, cx| {
                this.select_row(-1, false, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExtendSelectRight, window, cx| {
                this.select_row(1, false, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleFocusedSelection, _, cx| {
                this.toggle_focused_row_membership(cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleSplit, _, cx| this.toggle_split(cx)))
            .on_action(cx.listener(|this, _: &TogglePlaces, window, cx| {
                this.toggle_dock_visibility(Dock::Places, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleDetails, window, cx| {
                this.toggle_dock_visibility(Dock::Details, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchPane, window, cx| {
                this.focus.focus(window, cx);
                this.switch_pane(cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(TITLE_HEIGHT))
                    .flex_shrink_0()
                    .px_3()
                    .bg(title_toolbar::title_background(palette))
                    .overflow_hidden()
                    .child(settings_view::brand_icon(self.settings.logo(), 26.))
                    .child(tabs)
                    .children({
                        #[cfg(target_os = "linux")]
                        {
                            self.embedded_terminal_button(cx)
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            None::<Stateful<Div>>
                        }
                    })
                    .when(!moved, |title| {
                        title.child(title_toolbar::desktop_actions(placement, cx))
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(NAV_HEIGHT))
                    .flex_shrink_0()
                    .px_3()
                    .bg(title_toolbar::navigation_background(palette))
                    .overflow_hidden()
                    .children(nav_left.into_iter().map(|item| item.control(moved || compact_crumbs)))
                    .child(nav_middle)
                    .children(nav_right.into_iter().map(|item| item.control(moved || compact_crumbs)))
                    .when(moved, |nav| nav.child(title_toolbar::desktop_actions(placement, cx)))
                    .when(measure, |nav| nav.child(title_toolbar::measure_rail(rail_key, cx))),
            )
            .children({
                #[cfg(target_os = "linux")]
                {
                    terminal_above
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None::<Div>
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(self.settings.panel_layout().inset()))
                    .child(body),
            )
            .children({
                #[cfg(target_os = "linux")]
                {
                    terminal_below
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None::<Div>
                }
            })
            .children({
                #[cfg(target_os = "linux")]
                { crumb_overlay }
                #[cfg(not(target_os = "linux"))]
                { None::<Div> }
            })
            .children(row_context_overlay)
            .children(search_overlay)
            .children(path_edit_overlay)
            .children({
                #[cfg(target_os = "linux")]
                {
                    self.new_folder_overlay(window, cx).or_else(|| self.zip_create_overlay(window, cx)).or_else(|| self.single_rename_overlay(window, cx))
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None::<Div>
                }
            })
            .children(file_action_overlay)
            .children(quick_preview)
            .children(file_activity)
            .children(workspace_dialog)
            .children(compare_overlay)
            .children(batch_rename_overlay)
            .children(settings_overlay)
            .children({
                #[cfg(all(test, target_os = "linux"))]
                { self.native_draft.as_ref().and_then(browser_draft_test::Fixture::overlay) }
                #[cfg(not(all(test, target_os = "linux")))]
                { None::<gpui::AnyElement> }
            })
            .children({
                #[cfg(target_os = "linux")]
                {
                    self.linux_open_with_overlay(window, cx)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None::<Div>
                }
            })
            .children({
                #[cfg(target_os = "linux")]
                {
                    appimage_overlay
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None::<Div>
                }
            })
    }
}

/// Open one complete startup map. Never append replacement bindings to an
/// already active map: that would leave the old effective key active too.
fn build_startup_keys(
    cx: &App,
    prefs: Option<&shortcut_preferences::Preferences>,
) -> Option<Vec<KeyBinding>> {
    macro_rules! fixed {
        ($keys:expr, $action:expr, $context:expr $(,)?) => {
            Some(KeyBinding::new($keys, $action, $context))
        };
    }
    macro_rules! user {
        ($id:ident, $action:expr, $context:expr $(,)?) => {{
            let id = shortcut_keys::ShortcutAction::$id;
            let default = id.default_key();
            match prefs.map_or(Some(default), |prefs| prefs.effective(id)) {
                Some(key) if key == default => fixed!(default, $action, $context),
                Some(key) => {
                    let predicate = match $context {
                        Some(context) => Some(Rc::new(
                            gpui::KeyBindingContextPredicate::parse(context).ok()?,
                        )),
                        None => None,
                    };
                    Some(
                        KeyBinding::load(key, Box::new($action), predicate, false, None, cx)
                            .ok()?,
                    )
                }
                None => None,
            }
        }};
    }
    let dock_toggle_keys = "Wanderer && !SingleRename && !EmbeddedTerminal && !FindInput && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport";
    let tab_keys = "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport";
    let row_keys = "Wanderer && !SingleRename && !SidebarRow && !FilePaneToolbar && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport";
    let preview_base = "Wanderer && !SingleRename && !SidebarRow && !PhotoCrop && !PhotoCropControl && !DetailsPhotoControl && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport";
    let preview_on_space = prefs.map_or(Some(shortcut_keys::PREVIEW), |prefs| {
        prefs.effective(shortcut_keys::ShortcutAction::Preview)
    }) == Some("space");
    Some([
        fixed!("shift-up", ExtendSelectUp, Some(row_keys)),
        fixed!("shift-down", ExtendSelectDown, Some(row_keys)),
        fixed!("shift-left", ExtendSelectLeft, Some(row_keys)),
        fixed!("shift-right", ExtendSelectRight, Some(row_keys)),
        fixed!("ctrl-space", ToggleFocusedSelection, Some(row_keys)),
        fixed!("alt-down", OpenTypePicker, Some(tab_keys)),
        user!(Sidebar, TogglePlaces, Some(dock_toggle_keys)),
        user!(Details, ToggleDetails, Some(dock_toggle_keys)),
        user!(SystemSearch, OpenIndexedSearch, Some(dock_toggle_keys)),
        if cfg!(target_os = "linux") {
            user!(NewFolder, OpenNewFolder, Some(dock_toggle_keys))
        } else {
            None
        },
        user!(NextTab, NextTab, Some(tab_keys)),
        user!(PreviousTab, PreviousTab, Some(tab_keys)),
        user!(EditPath, EditPath, Some(tab_keys)),
        fixed!("shift-f10", FileContext, Some(tab_keys)),
        if cfg!(target_os = "linux") {
            user!(Terminal, FocusTerminal, Some(tab_keys))
        } else {
            None
        },
        user!(Settings, OpenSettings, Some("Wanderer && !SingleRename && !FindInput && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport")),
        fixed!(
            shortcut_keys::DIVIDER,
            FocusDivider,
            Some("Wanderer && !SingleRename && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport"),
        ),
        fixed!("left", DividerBack, Some("SplitDivider")),
        fixed!("left", DividerBack, Some("DockDivider")),
        fixed!("up", DividerBack, Some("SplitDivider")),
        fixed!("up", DividerBack, Some("DockDivider")),
        fixed!("right", DividerForward, Some("SplitDivider")),
        fixed!("right", DividerForward, Some("DockDivider")),
        fixed!("down", DividerForward, Some("SplitDivider")),
        fixed!("down", DividerForward, Some("DockDivider")),
        fixed!("home", DividerStart, Some("SplitDivider")),
        fixed!("home", DividerStart, Some("DockDivider")),
        fixed!("end", DividerEnd, Some("SplitDivider")),
        fixed!("end", DividerEnd, Some("DockDivider")),
        fixed!("escape", DividerCancel, Some("SplitDivider")),
        fixed!("escape", DividerCancel, Some("DockDivider")),
        user!(
            Preview,
            ToggleQuickPreview,
            Some(if preview_on_space {
                "Wanderer && !SingleRename && !SidebarRow && !PhotoCrop && !PhotoCropControl && !DetailsPhotoControl && !FilePaneToolbar && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport"
            } else {
                preview_base
            }),
        ),
        user!(
            Find,
            FindInFolder,
            Some("Wanderer && !SingleRename && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport"),
        ),
        fixed!(
            "escape",
            DismissSort,
            Some("Wanderer && !SingleRename && !SidebarRow && !FilePaneToolbar && !FindInput && !SplitDivider && !DockDivider && !FolderTree && !PhotoCrop"),
        ),
        user!(
            NewTab,
            NewTab,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            CloseTab,
            CloseTab,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            Back,
            Back,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            Forward,
            Forward,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            Parent,
            Up,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            Refresh,
            Refresh,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        fixed!(
            "enter",
            OpenFolder,
            Some(
                "Wanderer && !SingleRename && !SidebarRow && !DetailsPhotoControl && !FilePaneToolbar && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        fixed!(
            "up",
            SelectUp,
            Some(
                "Wanderer && !SingleRename && !SidebarRow && !FilePaneToolbar && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        fixed!(
            "down",
            SelectDown,
            Some(
                "Wanderer && !SingleRename && !SidebarRow && !FilePaneToolbar && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            List,
            ListView,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            Grid,
            GridView,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        fixed!(
            "left",
            SelectLeft,
            Some(
                "Wanderer && !SingleRename && !SidebarRow && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        fixed!(
            "right",
            SelectRight,
            Some(
                "Wanderer && !SingleRename && !SidebarRow && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !FolderTree && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        user!(
            ToggleSplit,
            ToggleSplit,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
        fixed!(
            shortcut_keys::PANE,
            SwitchPane,
            Some(
                "Wanderer && !SingleRename && !FindInput && !SplitDivider && !DockDivider && !FileActionDialog && !QuickPreview && !FileActivity && !NamedWorkspace && !CompareFolders && !AppImageExport",
            ),
        ),
    ].into_iter().flatten().collect())
}

/// Called once before the first workspace window. Failure to build a custom
/// key installs clean defaults rather than a partially overridden map.
fn bind_startup_shortcuts(cx: &mut App, prefs: Option<&shortcut_preferences::Preferences>) -> bool {
    find_input::bind(cx);
    let keys = build_startup_keys(cx, prefs);
    let applied = keys.is_some();
    cx.bind_keys(keys.unwrap_or_else(|| {
        build_startup_keys(cx, None).expect("known static workspace shortcuts")
    }));
    applied
}

fn main() {
    let start = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_platform::application().run(move |cx: &mut App| {
        let boot = cx.background_executor().spawn(async move {
            let home = navigation::home_path();
            let session = if start.is_some() {
                session_view::Session::default()
            } else {
                session_view::Session::load(home.as_ref().ok().map(PathBuf::as_path))
            };
            let settings = settings_view::Settings::load(home.as_ref().ok().map(PathBuf::as_path));
            let desktop_terminal = desktop_terminal_view::DesktopTerminal::load();
            (start, home, session, settings, desktop_terminal)
        });
        cx.spawn(async move |cx| {
            let (start, home, session, mut settings, desktop_terminal) = boot.await;
            let _ = cx.update(|cx| {
                if !bind_startup_shortcuts(cx, Some(settings.shortcuts.active())) {
                    settings.shortcuts.use_defaults_on_startup();
                }
                let bounds = Bounds::centered(None, size(px(1200.), px(770.)), cx);
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(TitlebarOptions {
                            title: Some("Wanderer · GPUI".into()),
                            ..Default::default()
                        }),
                        app_id: Some("dev.khayal.wanderer.gpui".into()),
                        ..Default::default()
                    },
                    |window, cx| {
                        let browser = cx.new(|cx| {
                            Browser::new(
                                window,
                                start,
                                home,
                                session,
                                settings_view::Settings::from_loaded(settings),
                                desktop_terminal,
                                cx,
                            )
                        });
                        #[cfg(target_os = "linux")]
                        {
                            let weak = browser.downgrade();
                            window.on_window_should_close(cx, move |_, app| {
                                weak.read_with(app, |browser, _| !browser.tag_labels_writing() && !browser.whole_archive_writing() && !browser.single_rename_writing())
                                    .unwrap_or(true)
                            });
                        }
                        browser
                    },
                )
                .detach_and_log_err(cx);
                cx.activate(true);
            });
        })
        .detach();
    });
}
