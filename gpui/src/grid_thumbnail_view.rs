//! Opt-in image previews for one already-settled X11 List or Grid viewport. Nothing
//! is persisted. Changing the viewport revokes the entire bounded batch.
use super::*;
use gpui::{Bounds, Corners, ObjectFit, Pixels, RenderImage, Size};
use std::{cell::RefCell, collections::BTreeMap, ops::Range};
use wanderer_gpui::{
    navigation::Location,
    pane_zoom::Geometry,
    panes::{ActiveFolderOrigin, PaneTypesOrigin},
    quick_preview::thumbnail,
    thumbnail_jobs::{Job, Jobs, Settlement},
    thumbnail_plan::{Viewport, planned_slots},
};

// Attempted and retained sources per click, NOT simultaneous worker count.
// Jobs reserves at most two workers (including still-running revoked work).
const MAX_VISIBLE_ATTEMPTS: usize = 8;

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
    shell: Shell,
    window: Size<Pixels>,
    scale: f32,
    refill: Rc<PaintRefill>,
}

/// Compare the live workspace model too: a docking or terminal action can
/// change pane geometry before UniformList updates its last measured stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shell {
    files: Option<Rect>,
    pane_size: (f32, f32),
    split: Option<(Axis, f32, f32)>,
    terminal_top: f32,
    terminal_height: f32,
    find: bool,
}

impl Shell {
    fn current(browser: &Browser, window: &Window, key: (PaneId, u64)) -> Self {
        let frame = browser.file_frame(window);
        Self {
            files: frame.panel(Panel::Files),
            pane_size: frame.pane_size(key.0),
            split: frame
                .split
                .map(|split| (split.axis, split.first, split.second)),
            terminal_top: browser.embedded_terminal_top_height(window),
            terminal_height: browser.embedded_terminal_height(window),
            find: browser.find.contains_key(&key),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum RefillPhase {
    #[default]
    Idle,
    Pending(u64),
    Painted(u64),
}

#[derive(Default)]
struct PaintRefill {
    serial: Cell<u64>,
    phase: Cell<RefillPhase>,
}

impl PaintRefill {
    // Only a real worker retirement requests admission. Repaint alone never
    // fattens the requested batch or recycles a worker.
    fn request(&self) {
        let serial = self
            .serial
            .get()
            .checked_add(1)
            .expect("thumbnail paint epoch exhausted");
        self.serial.set(serial);
        self.phase.set(RefillPhase::Pending(serial));
    }

    fn witness(&self) -> Option<u64> {
        let RefillPhase::Pending(serial) = self.phase.get() else {
            return None;
        };
        self.phase.set(RefillPhase::Painted(serial));
        Some(serial)
    }

    fn claim(&self, serial: u64) -> bool {
        if self.phase.get() != RefillPhase::Painted(serial) {
            return false;
        }
        self.phase.set(RefillPhase::Idle);
        true
    }
}

#[derive(Clone)]
pub(super) struct Basis {
    pub folder: ActiveFolderOrigin,
    pub origin: PaneTypesOrigin,
    pub location: Arc<Location>,
    pub order: Arc<[usize]>,
    pub scroll: UniformListScrollHandle,
    pub geometry: Geometry,
    pub layout: Layout,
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
            && self.shell == Shell::current(browser, window, self.basis.folder.key())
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
            && browser.marquee.is_none()
            && active.view.layout == self.layout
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
            && self.layout == other.layout
            && self.zoom == other.zoom
            && self.geometry.columns == other.geometry.columns
            && self.geometry.row_height == other.geometry.row_height
            && self.geometry.tile_width == other.geometry.tile_width
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Proof {
    layout: Layout,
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

fn accepted_list_well(
    expected: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    line: Painted,
    well: Painted,
    icon: Pixels,
) -> bool {
    // The List line is its entire viewport-width item, including its
    // decoration geometry. A square glyph may be visible on a clipped line,
    // but its visibility alone never grants a read.
    near(expected.origin.x, line.rect.origin.x)
        && near(expected.origin.y, line.rect.origin.y)
        && near(expected.size.width, line.rect.size.width)
        && near(expected.size.height, line.rect.size.height)
        && well.rect.size.width == icon
        && well.rect.size.height == icon
        && inside(clip.intersect(&line.mask.bounds), line.rect)
        && inside(line.rect.intersect(&well.mask.bounds), well.rect)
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
        if columns == 0 || (ticket.basis.layout == Layout::List && columns != 1) {
            return None;
        }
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
            let accepted = match ticket.basis.layout {
                Layout::Grid => {
                    let x = bounds.origin.x + px((slot % columns) as f32 * geometry.tile_width);
                    let y = bounds.origin.y + stamp.offset.y + px((slot / columns) as f32 * measured_row);
                    let expected_tile =
                        Bounds::new(point(x, y), size(px(geometry.tile_width), px(measured_row)));
                    // Actual complete tile and actual icon well both have to fit.
                    // Never treat the measured range or a slot number as a paint.
                    inside(expected_tile, cell.rect)
                        && inside(clip.intersect(&cell.mask.bounds), cell.rect)
                        && inside(cell.rect.intersect(&well.mask.bounds), well.rect)
                }
                Layout::List => {
                    let y = f64::from(measured_row) * slot as f64 + f64::from(f32::from(stamp.offset.y));
                    let expected_line = Bounds::new(
                        bounds.origin + point(px(0.), px(y as f32)),
                        size(bounds.size.width, px(measured_row)),
                    );
                    accepted_list_well(expected_line, clip, cell, well, px(ticket.basis.zoom.pixels(16.)))
                }
            };
            accepted.then_some((slot, well.rect))
        })
        .take(MAX_VISIBLE_ATTEMPTS)
        .collect();
        Some(Proof {
            layout: ticket.basis.layout,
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
        // Only this actual body-paint callback can issue a refill witness;
        // neither a measurement nor a worker callback can mint one.
        let refill = if compatible && !first {
            self.ticket.refill.witness()
        } else {
            None
        };
        if first || !compatible || refill.is_some() {
            let ticket = self.ticket.clone();
            window.defer(cx, move |window, cx| {
                let _ = browser.update(cx, |this, cx| {
                    this.accept_grid_thumbnail_paint(&ticket, proof, refill, window, cx)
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

fn admit_reviewed(jobs: &mut Jobs) -> Vec<Job> {
    std::iter::from_fn(|| jobs.admit()).collect()
}

/// Do not recycle a reservation from a duplicate/foreign completion. A
/// revoked worker really winding down can release *capacity*, never pixels or
/// authority: only the current explicitly reviewed batch can use that space.
fn finish_reviewed(jobs: &mut Jobs, job: &Job, refill: Option<&PaintRefill>) -> (Settlement, bool) {
    let outcome = jobs.settle_outcome(job);
    if outcome != Settlement::Unknown
        && jobs.has_pending()
        && let Some(refill) = refill
    {
        refill.request();
        return (outcome, true);
    }
    (outcome, false)
}

impl Browser {
    pub(super) fn visible_preview_control_available(&self, pane: PaneId) -> bool {
        self.grid_thumbnails.is_some()
            && pane == self.state.active_id()
            && self.state.active_folder_origin().is_some()
            && !self.state.active().tab().display_order().is_empty()
            && self.marquee.is_none()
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
                } else {
                    let shell = Shell::current(this, window, expected.folder.key());
                    let Some(state) = &mut this.grid_thumbnails else { return };
                    state.active = Some(Activation {
                        ticket: Ticket { identity: Rc::new(Cell::new(true)), basis: expected.clone(),
                            stamp, shell, window: window.viewport_size(), scale: window.scale_factor(),
                            refill: Rc::new(PaintRefill::default()) },
                        proof: None,
                        images: Vec::new(),
                    });
                }
                cx.notify();
            }));
        self.file_toolbar_tool(pane, Tool::VisibleImagePreview, control, cx)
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

    pub(super) fn check_grid_thumbnails(&mut self, window: &mut Window) -> bool {
        let expired = self
            .grid_thumbnails
            .as_ref()
            .and_then(|state| state.active.as_ref())
            .is_some_and(|active| !active.ticket.live(self, window));
        expired && self.revoke_grid_thumbnails(window)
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
        refill: Option<u64>,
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
        if let Some(frozen) = &active.proof {
            if *frozen != proof {
                self.revoke_grid_thumbnails(window);
                cx.notify();
                return;
            }
            if refill.is_some_and(|serial| ticket.refill.claim(serial)) {
                let jobs = admit_reviewed(&mut state.jobs);
                Self::run_grid_thumbnail_jobs(ticket, jobs, window, cx);
            }
            return;
        }
        if refill.is_some() {
            return;
        }
        // Only the first accepted paint installs a slot list.
        let slots = proof
            .wells
            .iter()
            .map(|(slot, _)| *slot)
            .collect::<Vec<_>>();
        active.proof = Some(proof);
        state.jobs.install(slots);
        let jobs = admit_reviewed(&mut state.jobs);
        if jobs.is_empty() {
            // If canceled work still owns both reservations, require a fresh
            // click; do not leave a delayed, never-started authorization.
            self.revoke_grid_thumbnails(window);
            cx.notify();
            return;
        }
        Self::run_grid_thumbnail_jobs(ticket, jobs, window, cx);
    }

    fn run_grid_thumbnail_jobs(
        ticket: &Ticket,
        jobs: Vec<Job>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
    }

    fn settle_grid_thumbnail(
        &mut self,
        ticket: &Ticket,
        job: Job,
        result: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revoked = self.check_grid_thumbnails(window);
        // A previous worker may settle while a new explicitly reviewed batch
        // is active. Test the current ticket; never use the finished worker's
        // ticket as proof that a new batch is now visible.
        let reviewed = self
            .grid_thumbnails
            .as_ref()
            .and_then(|state| state.active.as_ref())
            .filter(|active| active.proof.is_some() && active.ticket.live(self, window))
            .map(|active| active.ticket.clone());
        let Some(state) = &mut self.grid_thumbnails else {
            return;
        };
        let (outcome, repaint) = finish_reviewed(
            &mut state.jobs,
            &job,
            reviewed.as_ref().map(|ticket| ticket.refill.as_ref()),
        );
        if outcome == Settlement::Current
            && let Some(reviewed) = &reviewed
            && Rc::ptr_eq(&reviewed.identity, &ticket.identity)
            && let Some(active) = &mut state.active
            && active
                .proof
                .as_ref()
                .is_some_and(|proof| proof.wells.iter().any(|(slot, _)| *slot == job.slot()))
            && let Some(image) = result
        {
            active.images.push((job.slot(), image));
            cx.notify();
        }
        if repaint || revoked {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots(reserved: &[Job]) -> Vec<usize> {
        reserved.iter().map(Job::slot).collect()
    }

    fn admit_after_paint(jobs: &mut Jobs, refill: &PaintRefill) -> Vec<Job> {
        let witness = refill.witness().expect("pending refill");
        assert!(refill.claim(witness));
        admit_reviewed(jobs)
    }

    #[test]
    fn success_and_failure_both_refill_once_from_the_frozen_batch() {
        let mut jobs = Jobs::default();
        let refill = PaintRefill::default();
        jobs.install(0..MAX_VISIBLE_ATTEMPTS);
        let admitted = admit_reviewed(&mut jobs);
        assert_eq!(slots(&admitted), [0, 1]);
        // The fence sees only actual worker completion, not the raster result.
        assert_eq!(
            finish_reviewed(&mut jobs, &admitted[0], Some(&refill)),
            (Settlement::Current, true)
        );
        let two = admit_after_paint(&mut jobs, &refill);
        assert_eq!(slots(&two), [2]);
        assert_eq!(
            finish_reviewed(&mut jobs, &admitted[1], Some(&refill)),
            (Settlement::Current, true)
        );
        let three = admit_after_paint(&mut jobs, &refill);
        assert_eq!(slots(&three), [3]);
        assert_eq!(
            finish_reviewed(&mut jobs, &admitted[0], Some(&refill)),
            (Settlement::Unknown, false)
        );
        let mut waiting = vec![two, three];
        for expected in 4..8 {
            let done = waiting.remove(0);
            assert_eq!(
                finish_reviewed(&mut jobs, &done[0], Some(&refill)),
                (Settlement::Current, true)
            );
            let next = admit_after_paint(&mut jobs, &refill);
            assert_eq!(slots(&next), [expected]);
            waiting.push(next);
        }
        for done in waiting {
            assert_eq!(
                finish_reviewed(&mut jobs, &done[0], Some(&refill)),
                (Settlement::Current, false)
            );
        }
        assert!(refill.witness().is_none());
    }

    #[test]
    fn canceled_workers_release_only_on_actual_completion_with_no_epoch_replay() {
        let mut jobs = Jobs::default();
        let refill = PaintRefill::default();
        jobs.install([0, 1, 2]);
        let old = admit_reviewed(&mut jobs);
        jobs.invalidate();
        jobs.install([0, 1, 7]); // newer identical slots, both old workers held
        assert!(old.iter().all(|job| {
            job.cancel_token()
                .load(std::sync::atomic::Ordering::Relaxed)
        }));
        assert!(admit_reviewed(&mut jobs).is_empty());
        jobs.invalidate(); // a click that started no worker cannot linger
        assert_eq!(
            finish_reviewed(&mut jobs, &old[0], None),
            (Settlement::Revoked, false)
        );
        jobs.install([0, 1, 8]); // fresh explicit click while old slot 1 is held
        let new = admit_reviewed(&mut jobs);
        assert_eq!(slots(&new), [0]);
        assert!(admit_reviewed(&mut jobs).is_empty());
        assert_eq!(
            finish_reviewed(&mut jobs, &old[0], Some(&refill)),
            (Settlement::Unknown, false)
        );
        assert_eq!(
            finish_reviewed(&mut jobs, &old[1], Some(&refill)),
            (Settlement::Revoked, true)
        );
        let second = admit_after_paint(&mut jobs, &refill);
        assert_eq!(slots(&second), [1]);
        jobs.invalidate();
        assert_eq!(
            finish_reviewed(&mut jobs, &new[0], None),
            (Settlement::Revoked, false)
        );
        assert_eq!(
            finish_reviewed(&mut jobs, &second[0], None),
            (Settlement::Revoked, false)
        );
        assert!(admit_reviewed(&mut jobs).is_empty());
    }

    #[test]
    fn unknown_completion_does_not_request_a_refill_even_if_capacity_is_free() {
        let mut jobs = Jobs::default();
        let refill = PaintRefill::default();
        jobs.install([4, 5]);
        let mut foreign = Jobs::default();
        foreign.install([4]);
        let unrelated = foreign.admit().unwrap();
        assert_eq!(
            finish_reviewed(&mut jobs, &unrelated, Some(&refill)),
            (Settlement::Unknown, false)
        );
        assert!(refill.witness().is_none());
        assert_eq!(slots(&admit_reviewed(&mut jobs)), [4, 5]);
    }

    #[test]
    fn each_refill_requires_an_unconsumed_fresh_paint_after_latest_completion() {
        let fence = PaintRefill::default();
        assert!(fence.witness().is_none());
        fence.request();
        assert!(!fence.claim(1)); // last paint, before completion, cannot be used
        let old_paint = fence.witness().unwrap();
        fence.request();
        assert!(!fence.claim(old_paint)); // another completion required a newer paint
        let new_paint = fence.witness().unwrap();
        assert!(fence.claim(new_paint));
        assert!(!fence.claim(new_paint)); // duplicate deferred turn is inert
    }

    #[test]
    fn list_requires_the_actual_full_width_line_and_its_exposed_ordinary_well() {
        let rect = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let with_mask = |rect, bounds| Painted {
            rect,
            mask: gpui::ContentMask { bounds },
        };
        let body = rect(40., 100., 415., 384.);
        let line = rect(40., 135., 415., 36.);
        let well = rect(54., 145., 16., 16.);
        let check = |clip, line, well| accepted_list_well(
            rect(40., 135., 415., 36.), clip, line, well, px(16.),
        );
        let full_line = with_mask(line, body);
        let full_well = with_mask(well, body);
        assert!(check(body, full_line, full_well));
        // Both clips would reveal the entire thumbnail well, but not the
        // entire List line.
        assert!(!check(rect(40., 141., 415., 300.), full_line, full_well));
        assert!(!check(rect(40., 110., 415., 55.), full_line, full_well));
        assert!(!check(rect(44., 100., 411., 384.), full_line, full_well));
        assert!(!check(body, with_mask(rect(42., 135., 413., 36.), body), full_well));
        assert!(!check(body, with_mask(rect(40., 99., 415., 36.), body), full_well));
        assert!(!check(body, full_line, with_mask(well, rect(55., 139., 54., 38.))));
        assert!(!check(body, full_line, with_mask(rect(54., 145., 17., 16.), body)));
    }

    #[test]
    fn same_slot_and_geometry_cannot_reuse_another_layouts_paint() {
        let clip = Bounds::new(point(px(0.), px(0.)), size(px(150.), px(120.)));
        let grid = Proof {
            layout: Layout::Grid,
            clip,
            viewport: Viewport { columns: 1, rendered: 0..1, visible: 0..1 },
            wells: vec![(0, clip)],
        };
        let list = Proof { layout: Layout::List, ..grid.clone() };
        assert_ne!(grid, list);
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
