//! Opt-in image previews for one already-settled X11 Grid viewport. Nothing
//! is persisted. Changing the viewport revokes the entire bounded batch.
use super::*;
use gpui::{Bounds, Corners, ObjectFit, Pixels, RenderImage, Size};
use std::{cell::RefCell, collections::BTreeMap, ops::Range};
use wanderer_gpui::{
    navigation::Location,
    pane_zoom::Geometry,
    panes::{ActiveFolderOrigin, PaneTypesOrigin},
    quick_preview::thumbnail,
    thumbnail_jobs::{Job, Jobs},
    thumbnail_plan::{Viewport, planned_slots},
};

const MAX: usize = 2;

#[derive(Default)]
pub(super) struct GridThumbnails {
    active: Option<Activation>,
    jobs: Jobs,
}

struct Activation {
    ticket: Ticket,
    proof: Option<Proof>,
    images: Vec<(usize, Arc<RenderImage>)>,
}

// Only exact ordinary activation, never a path-derived authority.
#[derive(Clone)]
struct Ticket {
    identity: Rc<Cell<bool>>, // true only until first revocation
    basis: Basis,
    stamp: Stamp,
    window: Size<Pixels>,
    scale: f32,
}

#[derive(Clone)]
pub(super) struct Basis {
    pub folder: ActiveFolderOrigin,
    pub origin: PaneTypesOrigin,
    pub location: Arc<Location>,
    pub order: Arc<[usize]>,
    pub scroll: UniformListScrollHandle,
    pub geometry: Geometry,
    pub zoom: Zoom,
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    offset: gpui::Point<Pixels>,
    limit: gpui::Point<Pixels>,
    item: Size<Pixels>,
    contents: Size<Pixels>,
}

impl Stamp {
    fn measure(scroll: &UniformListScrollHandle) -> Option<Self> {
        let state = scroll.0.borrow();
        let measured = state.last_item_size?;
        let offset = state.base_handle.offset();
        let limit = state.base_handle.max_offset();
        if state.deferred_scroll_to_item.is_some()
            || state.y_flipped
            || offset.x != px(0.)
            || offset.y > px(0.)
            || ![
                offset.y,
                limit.x,
                limit.y,
                measured.item.width,
                measured.item.height,
                measured.contents.width,
                measured.contents.height,
            ]
            .into_iter()
            .all(|p| f32::from(p).is_finite())
        {
            return None;
        }
        Some(Self {
            offset,
            limit,
            item: measured.item,
            contents: measured.contents,
        })
    }
}

impl Ticket {
    fn live(&self, browser: &Browser, window: &Window) -> bool {
        self.identity.get()
            && self.window == window.viewport_size()
            && self.scale == window.scale_factor()
            && self.basis.current(browser, window)
            && Stamp::measure(&self.basis.scroll) == Some(self.stamp)
    }
}

impl Basis {
    fn current(&self, browser: &Browser, window: &Window) -> bool {
        let key = self.folder.key();
        let active = browser.state.active().tab();
        window.is_window_active()
            && !browser.file_keyboard_blocked()
            && browser.state.is_active_folder_current(&self.folder)
            && browser.state.is_folder_types_current(&self.origin)
            && active.view.layout == Layout::Grid
            && browser.zoom[zoom_owner(key.0)].level == self.zoom
            && active
                .location
                .as_ref()
                .is_some_and(|loc| Arc::ptr_eq(loc, &self.location))
            && Arc::ptr_eq(&active.display_order(), &self.order)
            && browser
                .scroll
                .get(&key)
                .is_some_and(|scroll| Rc::ptr_eq(&scroll.0, &self.scroll.0))
    }

    fn same(&self, other: &Self) -> bool {
        self.folder == other.folder
            && Arc::ptr_eq(&self.location, &other.location)
            && Arc::ptr_eq(&self.order, &other.order)
            && Rc::ptr_eq(&self.scroll.0, &other.scroll.0)
            && self.zoom == other.zoom
            && self.geometry.columns == other.geometry.columns
            && self.geometry.row_height == other.geometry.row_height
            && self.geometry.tile_width == other.geometry.tile_width
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Proof {
    clip: Bounds<Pixels>,
    viewport: Viewport,
    wells: Vec<(usize, Bounds<Pixels>)>,
}

#[derive(Clone, Copy)]
struct Painted {
    rect: Bounds<Pixels>,
    mask: gpui::ContentMask<Pixels>,
}
#[derive(Default)]
struct Tile {
    cell: Option<Painted>,
    well: Option<Painted>,
}
#[derive(Default)]
struct Paint {
    tiles: BTreeMap<usize, Tile>,
    invalid: bool,
}

#[derive(Clone)]
pub(super) struct Body {
    ticket: Ticket,
    paint: Rc<RefCell<Paint>>,
    proof: Option<Proof>,
    images: Vec<(usize, Arc<RenderImage>)>,
}

fn near(a: Pixels, b: Pixels) -> bool {
    (f32::from(a) - f32::from(b)).abs() < 0.51
}

fn inside(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    inner.size.width > px(0.) && inner.size.height > px(0.) && inner.intersect(&outer) == inner
}

fn visible_lines(lines: usize, height: f32, offset: f32, row_height: f32) -> Option<Range<usize>> {
    if height <= 0.
        || row_height <= 0.
        || offset > 0.
        || ![height, offset, row_height].into_iter().all(f32::is_finite)
    {
        return None;
    }
    let top = f64::from(-offset);
    let row = f64::from(row_height);
    let start = ((top / row).floor() as usize).min(lines);
    let end = (((top + f64::from(height)) / row).ceil() as usize).min(lines);
    (start < end).then_some(start..end)
}

impl Body {
    pub(super) fn candidate(&self, slot: usize) -> bool {
        self.ticket
            .basis
            .order
            .get(slot)
            .and_then(|i| self.ticket.basis.location.rows.get(*i))
            .is_some_and(|row| {
                row.kind == Kind::File
                    && row.modified.is_some()
                    && row.size.is_some_and(|n| n > 0 && n <= 4 * 1024 * 1024)
                    && !row.name.starts_with('.')
                    && row.name.rsplit_once('.').is_some_and(|(_, ext)| {
                        ["png", "jpg", "jpeg"]
                            .iter()
                            .any(|value| ext.eq_ignore_ascii_case(value))
                    })
            })
    }

    pub(super) fn ready(&self, slot: usize) -> bool {
        self.images.iter().any(|(index, _)| *index == slot)
    }

    pub(super) fn observe(&self, slot: usize, well: bool, bounds: Bounds<Pixels>, window: &Window) {
        // Canvas paint only: UniformList processor and measurement construct
        // these elements but do not call this recorder.
        let mut paint = self.paint.borrow_mut();
        if !paint.tiles.contains_key(&slot) && paint.tiles.len() == 256 {
            paint.invalid = true;
            return;
        }
        let tile = paint.tiles.entry(slot).or_default();
        let part = if well { &mut tile.well } else { &mut tile.cell };
        if part
            .replace(Painted {
                rect: bounds,
                mask: window.content_mask(),
            })
            .is_some()
        {
            paint.invalid = true;
        }
    }

    fn verify(
        &self,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        observed: &Paint,
    ) -> Option<Proof> {
        let ticket = &self.ticket;
        let stamp = ticket.stamp;
        if observed.invalid
            || !ticket.identity.get()
            || Stamp::measure(&ticket.basis.scroll) != Some(stamp)
            || !near(stamp.item.height, bounds.size.height)
            || !near(stamp.item.width, bounds.size.width)
            || !near(clip.origin.x, bounds.origin.x)
            || !near(clip.size.width, bounds.size.width)
        {
            return None;
        }
        let geometry = ticket.basis.geometry;
        let columns = geometry.columns;
        let total = ticket.basis.order.len().div_ceil(columns);
        if total == 0 {
            return None;
        }
        let measured_row = f32::from(stamp.contents.height) / total as f32;
        if (measured_row - geometry.row_height).abs() >= 0.51 {
            return None;
        }
        let rendered = visible_lines(
            total,
            f32::from(bounds.size.height),
            f32::from(stamp.offset.y),
            measured_row,
        )?;
        let visible = visible_lines(
            total,
            f32::from(clip.size.height),
            f32::from(stamp.offset.y - (clip.origin.y - bounds.origin.y)),
            measured_row,
        )?;
        let viewport = Viewport {
            columns,
            rendered,
            visible,
        };
        let wells = planned_slots(
            &ticket.basis.location,
            &ticket.basis.order,
            &viewport,
            true,
            None,
        )
        .into_iter()
        .filter_map(|slot| {
            if !viewport.visible.contains(&(slot / columns)) {
                return None;
            }
            let (cell, well) = {
                let tile = observed.tiles.get(&slot)?;
                (tile.cell?, tile.well?)
            };
            let x = bounds.origin.x + px((slot % columns) as f32 * geometry.tile_width);
            let y = bounds.origin.y + stamp.offset.y + px((slot / columns) as f32 * measured_row);
            let expected_tile =
                Bounds::new(point(x, y), size(px(geometry.tile_width), px(measured_row)));
            // Actual complete tile and actual icon well both have to fit.
            // Never treat the measured range or a slot number as a paint.
            if !inside(expected_tile, cell.rect)
                || !inside(clip.intersect(&cell.mask.bounds), cell.rect)
                || !inside(cell.rect.intersect(&well.mask.bounds), well.rect)
            {
                return None;
            }
            Some((slot, well.rect))
        })
        .take(MAX)
        .collect();
        Some(Proof {
            clip,
            viewport,
            wells,
        })
    }

    pub(super) fn finish(
        &self,
        bounds: Bounds<Pixels>,
        browser: gpui::WeakEntity<Browser>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let observed = std::mem::take(&mut *self.paint.borrow_mut());
        let clip = bounds.intersect(&window.content_mask().bounds);
        let proof = self.verify(bounds, clip, &observed);
        let compatible = proof.is_some()
            && self
                .proof
                .as_ref()
                .is_none_or(|p| proof.as_ref() == Some(p));
        let first = compatible && self.proof.is_none();
        if !compatible {
            self.ticket.identity.set(false);
        }
        for (slot, image) in &self.images {
            let presented = compatible
                && proof
                    .as_ref()
                    .and_then(|p| p.wells.iter().find(|(index, _)| index == slot))
                    .is_some_and(|(_, well)| {
                        let target = ObjectFit::Contain.get_bounds(*well, image.size(0));
                        window
                            .paint_image(
                                *well,
                                target,
                                Corners::all(px(0.)),
                                image.clone(),
                                0,
                                false,
                            )
                            .is_ok()
                    });
            if !presented && let Some(well) = observed.tiles.get(slot).and_then(|value| value.well)
            {
                window.with_content_mask(Some(well.mask), |window| {
                    file_kind_icons::paint_image_fallback(window, cx, well.rect);
                });
            }
        }
        if first || !compatible {
            let ticket = self.ticket.clone();
            window.defer(cx, move |window, cx| {
                let _ = browser.update(cx, |this, cx| {
                    this.accept_grid_thumbnail_paint(&ticket, proof, window, cx)
                });
            });
        }
    }
}

fn to_frame(thumb: thumbnail::Thumbnail) -> Option<Arc<RenderImage>> {
    let (w, h) = thumb.dimensions();
    let mut pixels = thumb.rgba().to_vec();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let rgba_wrapper = image::RgbaImage::from_raw(w, h, pixels)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(
        rgba_wrapper,
    )])))
}

fn admit_batch(jobs: &mut Jobs, slots: impl IntoIterator<Item = usize>) -> Vec<Job> {
    jobs.install(slots);
    (0..MAX).map_while(|_| jobs.admit()).collect()
}

impl Browser {
    pub(super) fn grid_preview_control_available(&self, pane: PaneId) -> bool {
        self.grid_thumbnails.is_some()
            && pane == self.state.active_id()
            && self.state.active_folder_origin().is_some()
            && self.state.active().tab().view.layout == Layout::Grid
    }

    pub(super) fn grid_thumbnail_control(
        &self,
        basis: &Basis,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let expected = basis.clone();
        let active = self
            .grid_thumbnails
            .as_ref()
            .is_some_and(|view| view.active.is_some());
        let pane = expected.folder.key().0;
        let title = if active {
            "Hide image previews"
        } else {
            "Preview visible images"
        };
        let short = if active { "Hide" } else { "Previews" };
        let control = button(cx, "preview-visible-images", if compact { short } else { title })
            .aria_label(title).flex_shrink_0().h(px(22.)).px_2().role(gpui::Role::Button)
            .on_click(cx.listener(move |this, event, window, cx| {
                if matches!(event, gpui::ClickEvent::Mouse(event)
                    if event.down.button != gpui::MouseButton::Left || event.up.button != gpui::MouseButton::Left)
                    || !expected.current(this, window) { return; }
                let Some(stamp) = Stamp::measure(&expected.scroll) else { return };
                let hide = this.grid_thumbnails.as_ref().is_some_and(|state| state.active.is_some());
                if hide {
                    this.revoke_grid_thumbnails(window);
                } else if let Some(state) = &mut this.grid_thumbnails {
                    state.active = Some(Activation {
                        ticket: Ticket { identity: Rc::new(Cell::new(true)), basis: expected.clone(),
                            stamp, window: window.viewport_size(), scale: window.scale_factor() },
                        proof: None,
                        images: Vec::new(),
                    });
                }
                cx.notify();
            }));
        self.file_toolbar_tool(pane, Tool::GridPreview, control, cx)
    }

    pub(super) fn grid_thumbnail_body(&self, basis: &Basis, window: &Window) -> Option<Body> {
        let active = self.grid_thumbnails.as_ref()?.active.as_ref()?;
        (active.ticket.basis.same(basis) && active.ticket.live(self, window)).then(|| Body {
            ticket: active.ticket.clone(),
            paint: Default::default(),
            proof: active.proof.clone(),
            images: active.images.clone(),
        })
    }

    pub(super) fn check_grid_thumbnails(&mut self, window: &mut Window) {
        let expired = self
            .grid_thumbnails
            .as_ref()
            .and_then(|state| state.active.as_ref())
            .is_some_and(|active| !active.ticket.live(self, window));
        if expired {
            self.revoke_grid_thumbnails(window);
        }
    }

    pub(super) fn revoke_grid_thumbnails(&mut self, window: &mut Window) -> bool {
        let Some(state) = &mut self.grid_thumbnails else {
            return false;
        };
        let Some(active) = state.active.take() else {
            return false;
        };
        active.ticket.identity.set(false);
        state.jobs.invalidate();
        for (_, image) in active.images {
            let _ = window.drop_image(image);
        }
        true
    }

    fn accept_grid_thumbnail_paint(
        &mut self,
        ticket: &Ticket,
        proof: Option<Proof>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live = ticket.live(self, window);
        let Some(state) = &mut self.grid_thumbnails else {
            return;
        };
        let Some(active) = &mut state.active else {
            return;
        };
        if !Rc::ptr_eq(&active.ticket.identity, &ticket.identity) {
            return;
        }
        let Some(proof) = proof.filter(|proof| live && !proof.wells.is_empty()) else {
            self.revoke_grid_thumbnails(window);
            cx.notify();
            return;
        };
        if active.proof.is_some() {
            return;
        } // exactly one admission batch
        let slots = proof
            .wells
            .iter()
            .map(|(slot, _)| *slot)
            .collect::<Vec<_>>();
        active.proof = Some(proof);
        let jobs = admit_batch(&mut state.jobs, slots);
        let started = !jobs.is_empty();
        for job in jobs {
            let folder = ticket.basis.location.path.clone();
            let row = ticket.basis.location.rows[ticket.basis.order[job.slot()]].clone();
            let ticket = ticket.clone();
            let task = cx.background_executor().spawn(async move {
                let result = thumbnail::load(&folder, &row, job.cancel_token())
                    .ok()
                    .and_then(to_frame);
                (job, result)
            });
            cx.spawn_in(window, async move |this, cx| {
                let (job, result) = task.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.settle_grid_thumbnail(&ticket, job, result, window, cx)
                });
            })
            .detach();
        }
        if !started {
            self.revoke_grid_thumbnails(window);
            cx.notify();
        }
    }

    fn settle_grid_thumbnail(
        &mut self,
        ticket: &Ticket,
        job: Job,
        result: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_grid_thumbnails(window);
        let Some(state) = &mut self.grid_thumbnails else {
            return;
        };
        let current = state.jobs.settle(&job);
        if current
            && let Some(active) = &mut state.active
            && Rc::ptr_eq(&active.ticket.identity, &ticket.identity)
            && let Some(image) = result
        {
            active.images.push((job.slot(), image));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_batch_does_not_reuse_a_canceled_worker_slot_before_settlement() {
        let mut jobs = Jobs::default();
        let old = admit_batch(&mut jobs, [9]).pop().unwrap();
        let now = admit_batch(&mut jobs, [11, 12, 13]);
        assert_eq!(now.iter().map(Job::slot).collect::<Vec<_>>(), [11]);
        assert!(!jobs.settle(&old));
        assert!(jobs.settle(&now[0]));
        // The controller never calls admit again until a fresh user action.
        let next = admit_batch(&mut jobs, [20, 21, 22]);
        assert_eq!(next.iter().map(Job::slot).collect::<Vec<_>>(), [20, 21]);
    }

    #[test]
    fn narrower_view_or_clipped_tile_cannot_be_fully_visible() {
        let rect = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        assert!(inside(rect(0., 0., 112., 97.), rect(3., 3., 106., 91.)));
        assert!(!inside(rect(0., 0., 108., 97.), rect(3., 3., 106., 91.)));
        assert!(!inside(rect(0., 70., 112., 97.), rect(3., 3., 106., 91.)));
        assert_eq!(visible_lines(6, 100., -97., 97.), Some(1..3));
    }
}
