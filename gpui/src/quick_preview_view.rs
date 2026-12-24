use super::*;
use gpui::ScrollHandle;
#[cfg(target_os = "linux")]
#[path = "quick_preview_crop.rs"]
mod crop;
#[cfg(target_os = "linux")]
#[path = "quick_preview_extract.rs"]
mod extract;
#[cfg(target_os = "linux")]
#[path = "quick_preview_extract_all.rs"]
mod extract_all;
#[cfg(target_os = "linux")]
#[path = "quick_preview_zip_folders.rs"]
mod zip_folders;
#[path = "quick_preview_picture.rs"]
mod picture;
#[cfg(target_os = "linux")]
#[path = "quick_preview_wave.rs"]
mod wave;
use std::{cell::RefCell, sync::Arc};
#[cfg(target_os = "linux")]
use std::{
    cell::Cell,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(target_os = "linux")]
use wanderer_gpui::{
    panes::OrdinarySelectionOrigin,
    quick_preview::{CheckedCropFrame, OpenerPhoto},
};
use wanderer_gpui::{
    panes::VisualSelectionOrigin,
    quick_preview::{self, Data},
};

#[path = "quick_preview_neighbors.rs"]
mod neighbors;
use neighbors::{Direction, eligible_neighbors, neighbor_key};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    pane: PaneId,
    tab: u64,
    path: PathBuf,
}

type IconBounds = Bounds<gpui::Pixels>;

struct IconPaint {
    scope: Scope,
    bounds: IconBounds,
    #[cfg(target_os = "linux")]
    wav_view: Option<VisualSelectionOrigin>,
}

#[derive(Default)]
pub(super) struct PreviewAnchor(Rc<RefCell<Option<IconPaint>>>);

impl PreviewAnchor {
    pub fn clear(&self) {
        self.0.borrow_mut().take();
    }

    fn capture(
        &self,
        scope: Scope,
        #[cfg(target_os = "linux")] wav_view: Option<VisualSelectionOrigin>,
    ) -> impl IntoElement {
        let bounds_cache = self.0.clone();
        canvas(
            |_, _, _| (),
            move |bounds, (), _window, _| {
                *bounds_cache.borrow_mut() = Some(IconPaint {
                    scope,
                    bounds,
                    #[cfg(target_os = "linux")]
                    wav_view: wav_view.filter(|_| {
                        bounds.size.width > px(0.)
                            && bounds.size.height > px(0.)
                            && bounds.intersect(&_window.content_mask().bounds) == bounds
                    }),
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

enum Phase {
    Loading,
    Text {
        value: SharedString,
        truncated: bool,
    },
    Raster(picture::Raster),
    Archive(Arc<quick_preview::ArchiveListing>),
    #[cfg(target_os = "linux")]
    Wave(wave::Card),
    Unsupported,
    Failed(String),
}

struct Browse {
    origin: VisualSelectionOrigin,
    current: Row,
}

enum ReadRequest {
    Existing(PathBuf),
    Plain(Row),
    #[cfg(target_os = "linux")]
    CheckedOpener {
        row: Row,
        home: PathBuf,
        cancel: Arc<AtomicBool>,
    },
}

enum ReadResult {
    Ordinary(Data),
    #[cfg(target_os = "linux")]
    Opener(OpenerPhoto),
}

impl ReadRequest {
    fn load(
        self,
        #[cfg(target_os = "linux")] renderer: gpui::SvgRenderer,
    ) -> Result<ReadResult, String> {
        match self {
            Self::Existing(path) => quick_preview::read(&path).map(ReadResult::Ordinary),
            Self::Plain(row) => quick_preview::read_neighbor(&row).map(ReadResult::Ordinary),
            #[cfg(target_os = "linux")]
            Self::CheckedOpener { row, home, cancel } => {
                quick_preview::read_opener_photo(&home, &row, renderer, &cancel)
                    .map(ReadResult::Opener)
            }
        }
    }
}

#[cfg(target_os = "linux")]
struct CropOpener {
    preview_id: u64,
    origin: OrdinarySelectionOrigin,
    row: Row,
    cancel: Arc<AtomicBool>,
    bound: Option<CheckedCropFrame>,
    control: FocusHandle,
}

#[cfg(target_os = "linux")]
impl Drop for CropOpener {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(target_os = "linux")]
struct DirectWholeDraft {
    // A one-shot read-only destination, never a Review or Create gesture.
    live: Rc<Cell<bool>>,
    _leases: Vec<gpui::Subscription>,
}

pub(super) struct QuickPreview {
    id: u64,
    scope: Scope,
    browse: Option<Browse>,
    pending: Option<ReadRequest>,
    opener: Option<FocusHandle>,
    name: String,
    phase: Phase,
    #[cfg(target_os = "linux")]
    crop_opener: Option<CropOpener>,
    #[cfg(target_os = "linux")]
    crop: Option<crop::Form>,
    origin: Option<IconBounds>,
    started: Instant,
    text_scroll: ScrollHandle,
    archive_scroll: UniformListScrollHandle,
    #[cfg(target_os = "linux")]
    archive_selected: Option<usize>,
    #[cfg(target_os = "linux")]
    zip_folders: zip_folders::View,
    #[cfg(target_os = "linux")]
    extract: Option<extract::Form>,
    #[cfg(target_os = "linux")]
    extract_all: Option<extract_all::Form>,
    #[cfg(target_os = "linux")]
    zip_source: Option<OrdinarySelectionOrigin>,
    #[cfg(target_os = "linux")]
    direct_whole_draft: Option<DirectWholeDraft>,
    #[cfg(target_os = "linux")]
    refresh_after_extract: Option<wanderer_gpui::panes::EditPathOrigin>,
    #[cfg(target_os = "linux")]
    refresh_after_peer_extract: Option<wanderer_gpui::panes::ExtractPeerOrigin>,
    #[cfg(target_os = "linux")]
    refresh_after_crop: Option<wanderer_gpui::panes::EditPathOrigin>,
}

fn ordinary_phase(data: Data, browsing: bool) -> Phase {
    match data {
        Data::Text { value, truncated } => Phase::Text {
            value: value.into(),
            truncated,
        },
        Data::Raster { bytes, png } => Phase::Raster(picture::Raster::new(bytes, png)),
        Data::Archive(entries) if !browsing => Phase::Archive(Arc::new(entries)),
        _ => Phase::Unsupported,
    }
}

fn key_scroll(key: &str, current: f32, limit: f32, viewport: f32, row: f32) -> Option<f32> {
    let page = (viewport - row).max(row);
    let next = match key {
        "up" => current + row,
        "down" => current - row,
        "pageup" => current + page,
        "pagedown" => current - page,
        "home" => 0.,
        "end" => -limit,
        _ => return None,
    };
    Some(next.clamp(-limit, 0.))
}

impl Browser {
    fn preview_scope(&self) -> Option<Scope> {
        let tab = self.state.active().tab();
        let path = &tab
            .actionable_single()
            .filter(|row| row.kind == Kind::File)?
            .path;
        Some(Scope {
            pane: self.state.active_id(),
            tab: tab.id,
            path: path.clone(),
        })
    }

    pub(super) fn preview_icon(&self, pane: PaneId, row: &Row, width: f32, draw_glyph: bool, cx: &App) -> Div {
        let tab = self.state.active().tab();
        let scope = (pane == self.state.active_id()
            && row.kind == Kind::File
            && !tab.pending
            && !tab.visual_selection_active()
            && tab.chosen.as_ref() == Some(&row.path))
        .then(|| Scope {
            pane,
            tab: tab.id,
            path: row.path.clone(),
        });
        // A layout-time probe records the actual visible icon or grid tile;
        // keyboard-selected offscreen files simply use a centered origin.
        div()
            .relative()
            .size(px(width))
            .flex_shrink_0()
            .when(draw_glyph, |icon| icon.child(file_kind_icons::entry(cx, row.kind, &row.name, width)))
            .when_some(scope, |icon, scope| {
                #[cfg(target_os = "linux")]
                let wav_view = (cx.compositor_name() == "X11" && wave::wav_path(&row.path))
                    .then(|| self.state.visual_selection_origin(pane))
                    .flatten();
                icon.child(self.preview_anchor.capture(
                    scope,
                    #[cfg(target_os = "linux")]
                    wav_view,
                ))
            })
    }

    pub(super) fn toggle_quick_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_preview.is_some() {
            self.close_quick_preview(window, cx);
            return;
        }
        self.open_fresh_quick_preview(false, window, cx);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn open_extract_all_from_row(
        &mut self,
        expected: OrdinarySelectionOrigin,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open()
            || !window.is_window_active()
            || !window.is_visible()
            || !self.state.ordinary_selection_origin().is_some_and(|(live, row)| {
                live == expected && row.kind == Kind::File && row.path.as_os_str() == path.as_os_str()
            })
        {
            return;
        }
        self.open_fresh_quick_preview(true, window, cx);
    }

    fn open_fresh_quick_preview(
        &mut self,
        #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] direct_whole: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quick_preview.is_some()
            || self.search_dialog.is_some()
            || self.file_action_dialog.is_some()
        {
            return;
        }
        let Some(scope) = self.preview_scope() else {
            return;
        };
        let Some(row) = self
            .state
            .active()
            .tab()
            .visible_rows()
            .find(|row| row.path == scope.path)
        else {
            return;
        };
        let row = row.clone();
        let origin = self
            .preview_anchor
            .0
            .borrow()
            .as_ref()
            .and_then(|painted| (painted.scope == scope).then_some(painted.bounds));
        let browse = quick_preview::neighbor_eligible(&row)
            .then(|| self.state.visual_selection_origin(scope.pane))
            .flatten()
            .map(|origin| Browse {
                origin,
                current: row.clone(),
            });
        let request = if browse.is_some() {
            ReadRequest::Plain(row.clone())
        } else {
            ReadRequest::Existing(scope.path.clone())
        };
        let id = self.next_preview_id();
        #[cfg(target_os = "linux")]
        let waveform_offer = self.wav_offer(&scope, &row, window, cx);
        #[cfg(target_os = "linux")]
        let (request, crop_opener) = if let Some((home, origin)) = self
            .home
            .as_ref()
            .filter(|home| home.as_path() != Path::new("/") && scope.path.starts_with(home))
            .zip(self.state.ordinary_selection_origin())
            .filter(|(_, (_, ordinary_row))| {
                // The ordinary row, not the modal's freely stepped cursor,
                // must be the requested original image in its own folder.
                browse.is_some()
                    && *ordinary_row == &row
                    && self
                        .state
                        .edit_path_origin()
                        .is_some_and(|place| scope.path.parent() == Some(place.base()))
                    && quick_preview::details_photo::candidate(ordinary_row)
            })
            .map(|(home, (origin, _))| (home.clone(), origin))
        {
            let cancel = Arc::new(AtomicBool::new(false));
            (
                ReadRequest::CheckedOpener {
                    row: row.clone(),
                    home,
                    cancel: cancel.clone(),
                },
                Some(CropOpener {
                    preview_id: id,
                    origin,
                    row: row.clone(),
                    cancel,
                    bound: None,
                    control: cx.focus_handle(),
                }),
            )
        } else {
            (request, None)
        };
        #[cfg(target_os = "linux")]
        let (phase, pending) = match waveform_offer {
            Some(card) => (Phase::Wave(card), None),
            None => (Phase::Loading, Some(request)),
        };
        #[cfg(not(target_os = "linux"))]
        let (phase, pending) = (Phase::Loading, Some(request));
        #[cfg(target_os = "linux")]
        let zip_source = row
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .filter(|ext| ext.eq_ignore_ascii_case("zip"))
            .and_then(|_| self.state.ordinary_selection_origin())
            .map(|(source, _)| source);
        #[cfg(target_os = "linux")]
        if direct_whole && (zip_source.is_none() || !matches!(&phase, Phase::Loading)) {
            return;
        }
        self.sort_menu = None;
        self.quick_preview = Some(QuickPreview {
            id,
            scope,
            browse,
            pending,
            opener: window.focused(cx),
            name: row.name,
            phase,
            #[cfg(target_os = "linux")]
            crop_opener,
            #[cfg(target_os = "linux")]
            crop: None,
            origin,
            started: Instant::now(),
            text_scroll: ScrollHandle::new(),
            archive_scroll: UniformListScrollHandle::new(),
            #[cfg(target_os = "linux")]
            archive_selected: None,
            #[cfg(target_os = "linux")]
            zip_folders: Default::default(),
            #[cfg(target_os = "linux")]
            extract: None,
            #[cfg(target_os = "linux")]
            extract_all: None,
            #[cfg(target_os = "linux")]
            zip_source,
            #[cfg(target_os = "linux")]
            direct_whole_draft: None,
            #[cfg(target_os = "linux")]
            refresh_after_extract: None,
            #[cfg(target_os = "linux")]
            refresh_after_peer_extract: None,
            #[cfg(target_os = "linux")]
            refresh_after_crop: None,
        });
        self.preview_focus.focus(window, cx);
        #[cfg(target_os = "linux")]
        if direct_whole {
            let live = Rc::new(Cell::new(true));
            let blur = live.clone();
            let activation = live.clone();
            let visibility = live.clone();
            let bounds = live.clone();
            let leases = vec![
                cx.on_blur(&self.preview_focus, window, move |_, _, _| blur.set(false)),
                cx.observe_window_activation(window, move |_, window, _| {
                    if !window.is_window_active() {
                        activation.set(false);
                    }
                }),
                cx.observe_window_visibility(window, move |_, _, _, _| visibility.set(false)),
                cx.observe_window_bounds(window, move |_, _, _| bounds.set(false)),
            ];
            if let Some(preview) = self.quick_preview.as_mut() {
                preview.direct_whole_draft = Some(DirectWholeDraft { live, _leases: leases });
            }
        }
        self.read_latest_preview(window, cx);
        cx.notify();
    }

    fn next_preview_id(&mut self) -> u64 {
        self.preview_epoch = self
            .preview_epoch
            .checked_add(1)
            .expect("preview IDs exhausted");
        self.preview_epoch
    }

    // The chosen workspace row stays the opener. A step changes only the
    // modal cursor, never the pane selection or action authority.
    fn preview_is_current(&self, preview: &QuickPreview) -> bool {
        self.preview_scope().as_ref() == Some(&preview.scope)
            && preview
                .browse
                .as_ref()
                .is_none_or(|browse| self.state.is_visual_selection_current(&browse.origin))
    }

    #[cfg(target_os = "linux")]
    fn crop_opener_is_current(&self, preview: &QuickPreview) -> bool {
        preview.crop_opener.as_ref().is_some_and(|opener| {
            opener.preview_id == preview.id
                && !opener.cancel.load(Ordering::Relaxed)
                && self.preview_is_current(preview)
                && self
                    .state
                    .ordinary_selection_origin()
                    .is_some_and(|(origin, row)| origin == opener.origin && row == &opener.row)
        })
    }

    fn step_preview(
        &mut self,
        expected: u64,
        direction: Direction,
        #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self
            .quick_preview
            .as_ref()
            .filter(|p| p.id == expected && self.preview_is_current(p))
        else {
            return;
        };
        #[cfg(target_os = "linux")]
        if preview.crop.is_some() {
            return;
        }
        let Some(browse) = &preview.browse else {
            return;
        };
        let next = eligible_neighbors(
            self.state.active().tab().visible_rows(),
            &browse.current.path,
        )
        .get(direction)
        .cloned();
        let Some(next) = next else {
            return;
        };
        let id = self.next_preview_id();
        let preview = self.quick_preview.as_mut().expect("preview remained open");
        preview.id = id;
        preview.name = next.name.clone();
        preview
            .browse
            .as_mut()
            .expect("checked browse cursor")
            .current = next.clone();
        preview.pending = Some(ReadRequest::Plain(next));
        #[cfg(target_os = "linux")]
        {
            preview.crop_opener.take();
            if let Phase::Raster(picture) = &preview.phase {
                picture.retire_direct_frame(window);
            }
        }
        preview.phase = Phase::Loading;
        preview.text_scroll = ScrollHandle::new();
        self.read_latest_preview(window, cx);
        cx.notify();
    }

    // Keep at most one native read in flight per browser and one pending
    // newest cursor. A held key must not queue unbounded reads or restore
    // results from an older cursor, even when revisiting the same path.
    #[cfg(target_os = "linux")]
    fn direct_whole_draft_is_current(&self, preview: &QuickPreview, window: &Window) -> bool {
        preview.direct_whole_draft.as_ref().is_some_and(|draft| draft.live.get())
            && window.is_window_active()
            && window.is_visible()
            && self.preview_focus.is_focused(window)
            && preview.zip_source.as_ref().is_some_and(|expected| {
                self.state.ordinary_selection_origin().is_some_and(|(live, row)| {
                    &live == expected && row.kind == Kind::File
                        && row.path.as_os_str() == preview.scope.path.as_os_str()
                })
            })
    }

    fn read_latest_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview_reader_busy
            || !self
                .quick_preview
                .as_ref()
                .is_some_and(|p| self.preview_is_current(p))
        {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.quick_preview.as_ref().is_some_and(|preview| {
            preview.pending.is_some() && preview.direct_whole_draft.is_some()
                && !self.direct_whole_draft_is_current(preview, window)
        }) {
            let preview = self.quick_preview.as_mut().expect("checked preview");
            preview.pending.take();
            preview.direct_whole_draft.take();
            preview.phase = Phase::Failed("Open Quick Preview again to view this ZIP.".into());
            cx.notify();
            return;
        }
        let preview = self.quick_preview.as_mut().expect("checked preview");
        let Some(request) = preview.pending.take() else {
            return;
        };
        let id = preview.id;
        self.preview_reader_busy = true;
        #[cfg(target_os = "linux")]
        let renderer = cx.svg_renderer();
        let task = cx.background_executor().spawn(async move {
            request.load(
                #[cfg(target_os = "linux")]
                renderer,
            )
        });
        cx.spawn_in(window, async move |browser, cx| {
            let result = task.await;
            let _ =
                browser.update_in(cx, |browser, window, cx| {
                    browser.preview_reader_busy = false;
                    if browser.quick_preview.as_ref().is_some_and(|preview| {
                        preview.id == id && browser.preview_is_current(preview)
                    }) {
                        #[cfg(target_os = "linux")]
                        let crop_current = browser
                            .quick_preview
                            .as_ref()
                            .is_some_and(|preview| browser.crop_opener_is_current(preview));
                        #[cfg(target_os = "linux")]
                        let offer_draft = browser.quick_preview.as_ref()
                            .is_some_and(|p| browser.direct_whole_draft_is_current(p, window));
                        let preview = browser.quick_preview.as_mut().expect("checked preview");
                        #[cfg(target_os = "linux")]
                        let direct_whole = preview.direct_whole_draft.take().is_some() && offer_draft;

                        #[cfg(target_os = "linux")]
                        if matches!(&result, Ok(ReadResult::Opener(_))) && !crop_current {
                            preview.crop_opener.take();
                            preview.phase = Phase::Failed(
                                "The file selection changed. Open Quick Preview again.".into(),
                            );
                            cx.notify();
                            browser.read_latest_preview(window, cx);
                            return;
                        }
                        #[cfg(target_os = "linux")]
                        if !matches!(
                            &result,
                            Ok(ReadResult::Opener(
                                OpenerPhoto::Checked(_) | OpenerPhoto::Direct(_)
                            ))
                        ) {
                            preview.crop_opener.take();
                        }

                        preview.phase = match result {
                            Ok(ReadResult::Ordinary(data)) => {
                                ordinary_phase(data, preview.browse.is_some())
                            }
                            #[cfg(target_os = "linux")]
                            Ok(ReadResult::Opener(OpenerPhoto::Ordinary(data))) => {
                                ordinary_phase(data, preview.browse.is_some())
                            }
                            #[cfg(target_os = "linux")]
                            Ok(ReadResult::Opener(OpenerPhoto::OrdinaryImage(source))) => {
                                Phase::Raster(picture::Raster::from_source(source))
                            }
                            #[cfg(target_os = "linux")]
                            Ok(ReadResult::Opener(OpenerPhoto::Direct(frame))) => {
                                Phase::Raster(picture::Raster::from_direct(frame))
                            }
                            #[cfg(target_os = "linux")]
                            Ok(ReadResult::Opener(OpenerPhoto::Checked(checked))) => {
                                let frame = Arc::clone(checked.image());
                                if let Some(opener) = preview.crop_opener.as_mut() {
                                    opener.bound = Some(checked);
                                }
                                Phase::Raster(picture::Raster::from_direct(frame))
                            }
                            Err(message) => Phase::Failed(message),
                        };
                        #[cfg(target_os = "linux")]
                        if direct_whole && matches!(&preview.phase, Phase::Archive(_)) {
                            let generation = preview.zip_folders.generation.clone();
                            browser.open_extract_all(id, &generation, false, window, cx);
                        }
                        cx.notify();
                    }
                    browser.read_latest_preview(window, cx);
                });
        })
        .detach();
    }

    pub(super) fn close_quick_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.back_from_crop(window, cx) || self.back_from_extract(window, cx) || self.back_from_extract_all(window, cx) {
            return;
        }
        if let Some(_preview) = self.quick_preview.take() {
            #[cfg(target_os = "linux")]
            if let Phase::Raster(picture) = &_preview.phase {
                picture.retire_direct_frame(window);
            }
            let origin_is_current = self.preview_is_current(&_preview);
            _preview
                .opener
                .as_ref()
                .filter(|opener| origin_is_current && opener.is_rendered(window))
                .unwrap_or(&self.focus)
                .focus(window, cx);
            #[cfg(target_os = "linux")]
            if let Some(peer) = _preview.refresh_after_peer_extract
                && self.state.is_extract_peer_current(&peer)
            {
                // A successful peer extraction refreshes only its reviewed
                // listing, not the active source, and never activates the peer.
                self.go_in(peer.pane(), peer.folder().to_path_buf(), Intent::Refresh, cx);
            }
            #[cfg(target_os = "linux")]
            if let Some(origin) = _preview
                .refresh_after_crop
                .or(_preview.refresh_after_extract)
                && self.state.is_edit_path_current(&origin)
            {
                self.go_in(
                    origin.key().0,
                    origin.base().to_path_buf(),
                    Intent::Refresh,
                    cx,
                );
            }
            cx.notify();
        }
    }

    fn copy_preview_text(&self, cx: &mut Context<Self>) -> bool {
        let Some(preview) = self.quick_preview.as_ref() else {
            return false;
        };
        if !self.preview_is_current(preview) {
            return false;
        }
        let Phase::Text { value, .. } = &preview.phase else {
            return false;
        };
        if value.is_empty() {
            return false;
        }
        // Copy the inert rendered snapshot or the already bounded excerpt.
        // Don't reread the path or publish file references to the OS.
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(value.to_string()));
        true
    }

    fn scroll_preview_with_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "linux")]
        if self.preview_crop_key(event, _window, cx) {
            return;
        }
        #[cfg(target_os = "linux")]
        if self
            .quick_preview
            .as_ref()
            .is_some_and(|p| p.extract.is_some() || p.extract_all.is_some())
        {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.zip_folder_key(event, _window, cx) {
            cx.stop_propagation();
            return;
        }
        #[cfg(target_os = "linux")]
        if self.extract_archive_key(event, _window, cx) {
            cx.stop_propagation();
            return;
        }
        let stroke = &event.keystroke;
        if let Some(direction) = neighbor_key(stroke)
            && let Some(preview) = self.quick_preview.as_ref().filter(|p| p.browse.is_some())
        {
            let id = preview.id;
            self.step_preview(id, direction, _window, cx);
            cx.stop_propagation();
            return;
        }
        if stroke.key == "c"
            && stroke.modifiers.control
            && !stroke.modifiers.alt
            && !stroke.modifiers.shift
            && !stroke.modifiers.platform
            && !stroke.modifiers.function
            && self.copy_preview_text(cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.image_preview_key(event, cx) {
            return;
        }
        let Some(preview) = self.quick_preview.as_ref() else {
            return;
        };
        if event.keystroke.modifiers.modified() {
            return;
        }
        let (scroll, row) = match &preview.phase {
            Phase::Text { .. } => (preview.text_scroll.clone(), 22.),
            Phase::Archive(_) => {
                #[cfg(target_os = "linux")]
                let scroll = preview.zip_folders.scroll().unwrap_or(&preview.archive_scroll);
                #[cfg(not(target_os = "linux"))]
                let scroll = &preview.archive_scroll;
                (scroll.0.borrow().base_handle.clone(), 34.)
            }
            _ => return,
        };
        let position = scroll.offset();
        let Some(next) = key_scroll(
            &event.keystroke.key,
            f32::from(position.y),
            f32::from(scroll.max_offset().y),
            f32::from(scroll.bounds().size.height),
            row,
        ) else {
            return;
        };
        #[cfg(target_os = "linux")]
        if preview.zip_folders.in_folders() {
            preview.zip_folders.cancel_press();
            preview.zip_folders.clear_keyboard_cursor();
        }
        scroll.set_offset(point(position.x, px(next)));
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn quick_preview_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        #[cfg(target_os = "linux")]
        self.cancel_stale_crop();
        if self.quick_preview.as_ref().is_some_and(|preview| {
            #[cfg(target_os = "linux")]
            if preview
                .crop
                .as_ref()
                .is_some_and(crop::Form::preserve_status)
            {
                return false;
            }
            #[cfg(target_os = "linux")]
            if preview
                .extract
                .as_ref()
                .is_some_and(extract::Form::preserve_status)
            {
                return false;
            }
            #[cfg(target_os = "linux")]
            if preview.extract_all.as_ref().is_some_and(extract_all::Form::preserve_status) {
                return false;
            }
            #[cfg(target_os = "linux")]
            if preview.crop_opener.is_some() && !self.crop_opener_is_current(preview) {
                return true;
            }
            #[cfg(target_os = "linux")]
            if let Phase::Wave(card) = &preview.phase && !card.scope_is_current(self) {
                return true;
            }
            !self.preview_is_current(preview)
        }) {
            self.close_quick_preview(window, cx);
        }
        let browse_buttons = self.quick_preview.as_ref().and_then(|preview| {
            #[cfg(target_os = "linux")]
            if preview.crop.is_some() {
                return None;
            }
            let browse = preview.browse.as_ref()?;
            if !self.preview_is_current(preview) {
                return None;
            }
            let available = eligible_neighbors(
                self.state.active().tab().visible_rows(),
                &browse.current.path,
            );
            Some((
                preview.id,
                available.get(Direction::Previous).is_some(),
                available.get(Direction::Next).is_some(),
            ))
        });
        let reduced = self.reduce_motion(cx);
        #[cfg(target_os = "linux")]
        let crop_control = self.visible_crop_control();
        #[cfg(target_os = "linux")]
        let zip_folder_owner = self.zip_folder_owner();
        #[cfg(target_os = "linux")]
        if let Some(owner) = &zip_folder_owner {
            owner.begin_key_frame();
        }
        #[cfg(target_os = "linux")]
        let whole_extract_control = self.quick_preview.as_ref()
            .and_then(|preview| self.whole_archive_control(preview, cx));
        let preview = self.quick_preview.as_mut()?;
        if let Phase::Raster(picture) = &mut preview.phase {
            picture.prepare(window, cx);
        }
        let viewport = window.viewport_size();
        let w = f32::from(viewport.width);
        let h = f32::from(viewport.height);
        let compact_chrome = w < 430. || h < 480.;
        let content_margin = if compact_chrome { 0. } else { 17. };
        let image_preview = matches!(preview.phase, Phase::Raster(_));
        let message_only = matches!(
            preview.phase,
            Phase::Loading | Phase::Unsupported | Phase::Failed(_)
        );
        #[cfg(target_os = "linux")]
        let image_preview = image_preview && preview.crop.is_none();
        let width = (w - 36.).clamp(120., 760.);
        let height = (h - 36.).clamp(
            120.,
            if image_preview { 690. } else { 600. },
        );
        let duration = 0.20;
        let position = if reduced {
            1.
        } else {
            (preview.started.elapsed().as_secs_f32() / duration).clamp(0., 1.)
        };
        if position < 1. {
            window.request_animation_frame();
        }
        let t = 1. - (1. - position).powi(3);
        let origin = preview
            .origin
            .map(|bounds| bounds.center())
            .filter(|point| {
                point.x >= px(0.)
                    && point.x <= viewport.width
                    && point.y >= px(TITLE_HEIGHT + NAV_HEIGHT)
                    && point.y <= viewport.height
            })
            .unwrap_or(point(px(w * 0.5), px(h * 0.5)));
        let lerp = |a, b| a + (b - a) * t;
        let x = lerp(f32::from(origin.x) - 28., (w - width) * 0.5);
        let y = lerp(f32::from(origin.y) - 20., (h - height) * 0.5);
        let pane_width = lerp(56., width);
        let pane_height = lerp(40., height);
        let copy_label = match &preview.phase {
            Phase::Text { value, truncated } if !value.is_empty() => Some(if *truncated {
                "Copy excerpt"
            } else {
                "Copy text"
            }),
            _ => None,
        };

        let content = match &preview.phase {
            Phase::Loading => div()
                .flex_1()
                .min_h(px(236.))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .text_center()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child("Loading preview…"),
            Phase::Unsupported => div()
                .flex_1()
                .min_h(px(236.))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .text_center()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child("No preview for this file type"),
            Phase::Failed(message) => div()
                .flex_1()
                .min_h(px(236.))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .text_center()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(message.clone()),
            Phase::Text { value, truncated } => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .when(*truncated, |body| {
                    body.child(
                        div()
                            .px_4()
                            .py_2()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child("Showing the first 64 KiB"),
                    )
                })
                .child(
                    div()
                        .id("preview-text-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&preview.text_scroll)
                        .p_4()
                        .bg(rgb(palette.preview))
                        .font_family("monospace")
                        .text_size(px(12.5))
                        .line_height(px(20.625))
                        .child(value.clone()),
                ),
            #[cfg(target_os = "linux")]
            Phase::Archive(_) if preview.zip_folders.in_folders() => {
                Self::zip_folder_body(&preview.zip_folders, zip_folder_owner.clone(), cx)
                    .unwrap_or_else(div)
            }
            Phase::Archive(entries) => {
                let count = entries.entries.len();
                let members = entries.clone();
                #[cfg(target_os = "linux")]
                let (selected, preview_id, flat_generation, browser) = (
                    preview.archive_selected,
                    preview.id,
                    preview.zip_folders.generation.clone(),
                    cx.entity().downgrade(),
                );
                #[cfg(target_os = "linux")]
                let controls = Self::archive_extract_bar(preview, cx).children(whole_extract_control);
                let archive = div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(rgb(palette.line))
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(format!(
                                "{count} {} · ZIP contents · read-only",
                                if count == 1 { "entry" } else { "entries" }
                            )),
                    )
                    .when(count == 0, |body| {
                        body.child(div().p_4().child("This archive is empty."))
                    })
                    .when(count > 0, |body| {
                        body.child(
                            uniform_list("zip-preview-members", count, move |range, _, cx| {
                                range
                                    .map(|index| {
                                        let item = &members.entries[index];
                                        let row = div()
                                            .w_full()
                                            .h(px(34.))
                                            .px_4()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .border_b_1()
                                            .border_color(rgb(palette.line))
                                            .child(file_kind_icons::entry(
                                                cx,
                                                if item.directory {
                                                    Kind::Folder
                                                } else {
                                                    Kind::File
                                                },
                                                &item.name,
                                                16.,
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(item.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .text_color(rgb(palette.muted))
                                                    .child(if item.directory {
                                                        "Folder".into()
                                                    } else {
                                                        file_size(Some(item.size))
                                                    }),
                                            );
                                        #[cfg(target_os = "linux")]
                                        if !item.directory {
                                            return Self::archive_member_row(
                                                row,
                                                preview_id,
                                                flat_generation.clone(),
                                                index,
                                                selected,
                                                palette.ink,
                                                palette.accent_soft,
                                                palette.file_hover,
                                                browser.clone(),
                                            );
                                        }
                                        row
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .track_scroll(&preview.archive_scroll),
                        )
                    });
                #[cfg(target_os = "linux")]
                let archive = archive.child(controls);
                archive
            }
            Phase::Raster(picture) => picture.render(cx),
            #[cfg(target_os = "linux")]
            Phase::Wave(card) => {
                wave::render(card, preview.id, position >= 1., self.preview_reader_busy, cx)
            }
        };
        #[cfg(target_os = "linux")]
        let content = if let Some(form) = &preview.crop {
            Self::photo_crop_form(form, window, cx, position >= 1.)
        } else if let Some(form) = &preview.extract {
            Self::archive_extract_form(form, cx)
        } else if let Some(form) = &preview.extract_all {
            Self::whole_archive_form(form, cx)
        } else {
            content
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .h(px(if compact_chrome { 48. } else { 64. }))
            .flex_shrink_0()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(19.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(preview.name.clone()),
            )
            .when_some(
                browse_buttons.filter(|_| pane_width >= 325.),
                |header, (id, previous, next)| {
                    header
                        .child(neighbors::step_button(
                            cx,
                            id,
                            Direction::Previous,
                            previous,
                            #[cfg(target_os = "linux")]
                            &self.preview_focus,
                        ))
                        .child(neighbors::step_button(
                            cx,
                            id,
                            Direction::Next,
                            next,
                            #[cfg(target_os = "linux")]
                            &self.preview_focus,
                        ))
                },
            )
            .when_some(copy_label, |header, label| {
                header.child(
                    button(cx, "copy-preview-text", label)
                        .flex_shrink_0()
                        .role(gpui::Role::Button)
                        .aria_keyshortcuts("Control+C")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.copy_preview_text(cx);
                        })),
                )
            });
        #[cfg(target_os = "linux")]
        let header = header.when_some(
            crop_control.filter(|_| pane_width >= 350.),
            |header, control| header.child(Self::crop_opener_button(control, window, cx)),
        );
        #[cfg(target_os = "linux")]
        let show_close = preview.crop.is_none();
        #[cfg(not(target_os = "linux"))]
        let show_close = true;
        #[cfg(target_os = "linux")]
        let header = header.when_some(
            zip_folder_owner.filter(|_| position >= 1. && pane_width >= 218. && preview.extract_all.is_none()),
            |header, owner| {
                header.child(Self::zip_folder_switch(owner, preview.zip_folders.in_folders(), cx))
            },
        );
        let header = header.when(show_close, |header| {
            header.child(
                button(cx, "close-preview", "Close")
                    .flex_shrink_0()
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_quick_preview(window, cx)),
                    ),
            )
        });
        let backdrop = div();
        #[cfg(target_os = "linux")]
        let backdrop = backdrop
            .on_modifiers_changed(cx.listener(|this, _, _, _| this.revoke_whole_press()))
            .capture_key_down(cx.listener(|this, _, _, _| this.revoke_whole_press()))
            .capture_any_mouse_down(cx.listener(|this, event: &gpui::MouseDownEvent, _, _| {
                if event.button != gpui::MouseButton::Left {
                    this.revoke_whole_press();
                }
            }))
            .capture_any_mouse_up(cx.listener(|this, event: &gpui::MouseUpEvent, _, _| {
                if event.button != gpui::MouseButton::Left {
                    this.revoke_whole_press();
                }
            }));
        Some(
            backdrop
                .absolute()
                .inset_0()
                .occlude()
                .key_context("QuickPreview")
                .track_focus(&self.preview_focus)
                .on_key_down(cx.listener(|this, event, window, cx| {
                    this.scroll_preview_with_key(event, window, cx)
                }))
                .bg(rgba(palette.scrim).opacity(t))
                .child(
                    panel(cx, palette.canvas)
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(pane_width))
                        .h(px(pane_height))
                        .overflow_hidden()
                        .rounded(px(16.))
                        .shadow_lg()
                        .child(header)
                        .child(
                            div()
                                .id("quick-preview-content")
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .mx(px(content_margin))
                                .mb(px(content_margin))
                                .when(message_only, |body| body.overflow_y_scroll())
                                .when(!message_only, |body| body.overflow_hidden())
                                .rounded(px(10.))
                                .border_1()
                                .border_color(rgb(palette.line))
                                .bg(rgb(palette.preview))
                                .child(content),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::key_scroll;

    #[test]
    fn preview_scrolls_a_row_or_page_without_crossing_the_bounds() {
        assert_eq!(key_scroll("down", 0., 1000., 250., 34.), Some(-34.));
        assert_eq!(key_scroll("pagedown", -34., 1000., 250., 34.), Some(-250.));
        assert_eq!(key_scroll("pageup", -34., 1000., 250., 34.), Some(0.));
        assert_eq!(key_scroll("down", -990., 1000., 250., 34.), Some(-1000.));
        assert_eq!(key_scroll("end", 0., 1000., 250., 34.), Some(-1000.));
        assert_eq!(key_scroll("home", -900., 1000., 250., 34.), Some(0.));
        assert_eq!(key_scroll("escape", -900., 1000., 250., 34.), None);
    }
}
