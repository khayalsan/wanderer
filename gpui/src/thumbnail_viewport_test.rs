//! Test-only provenance for the pure thumbnail planner. Rows observed during
//! layout/probing cannot enter this recorder: only row canvas paint calls it.
use super::{Body, ScrollStamp, side};
use crate::{Browser, Context, Window, zoom_owner};
use gpui::{Bounds, Corners, ObjectFit, Pixels, RenderImage, Size, point, px, size};
use std::{collections::BTreeMap, ops::Range, path::PathBuf, rc::Rc, sync::Arc};
use wanderer_gpui::{
    quick_preview::thumbnail,
    thumbnail_jobs::{Job, Jobs},
    thumbnail_plan::{Viewport, planned_slots},
};

const GEOMETRY_TOLERANCE: f32 = 0.51;

#[derive(Default)]
pub(super) struct Observation {
    frame: u64,
    lines: BTreeMap<usize, Line>,
    duplicate: bool,
    current: Option<Snapshot>,
    prior: Option<u64>,
    render: Option<RenderProbe>,
}

struct Line {
    body: Body,
    rect: Bounds<Pixels>,
    mask: Bounds<Pixels>,
}

#[derive(Clone)]
struct Snapshot {
    frame: u64,
    body: Body,
    scroll: ScrollStamp,
    window: Size<Pixels>,
    clip: Bounds<Pixels>,
    viewport: Viewport,
    slots: Vec<usize>,
    decoded_rects: BTreeMap<usize, Bounds<Pixels>>,
}

/// Exactly one synthetic fixture path in the ignored test, never a real profile.
/// The independent driver releases an already settled result with F11; the gap
/// makes stale-disposal testing deterministic without racing the image codec.
struct RenderProbe {
    source: PathBuf,
    jobs: Jobs,
    live: Option<(Snapshot, usize, Bounds<Pixels>)>,
    staged: Option<Arc<RenderImage>>,
    shown: Option<Arc<RenderImage>>,
}

impl RenderProbe {
    fn clear(&mut self, window: &mut Window) {
        if self.live.take().is_some() {
            println!("THUMBNAIL_DECODE revoked");
        }
        self.jobs.invalidate();
        self.staged.take();
        if let Some(frame) = self.shown.take() {
            let _ = window.drop_image(frame);
        }
    }

    fn same_paint(&self, current: Option<&Snapshot>) -> bool {
        self.live.as_ref().is_none_or(|(seen, slot, cell)| {
            current.is_some_and(|now| {
                same_geometry(&seen.body, &now.body)
                    && now.scroll == seen.scroll
                    && now.window == seen.window
                    && now.clip == seen.clip
                    && now.viewport == seen.viewport
                    && now.slots == seen.slots
                    && now.decoded_rects.get(slot) == Some(cell)
            })
        })
    }
}

fn render_image(image: thumbnail::Thumbnail) -> Option<Arc<RenderImage>> {
    let (w, h) = image.dimensions();
    let mut bgra = image.rgba().to_vec();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let frame = image::RgbaImage::from_raw(w, h, bgra)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(frame)])))
}

fn near(a: Pixels, b: Pixels) -> bool {
    (f32::from(a) - f32::from(b)).abs() < GEOMETRY_TOLERANCE
}

fn live_rect(bounds: Bounds<Pixels>) -> bool {
    [
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
    ]
    .into_iter()
    .all(|p| f32::from(p).is_finite())
        && f32::from(bounds.size.height) > 0.
        && f32::from(bounds.size.width) > 0.
}

fn same_geometry(a: &Body, b: &Body) -> bool {
    a.pane == b.pane
        && a.tab == b.tab
        && a.layout == b.layout
        && a.zoom == b.zoom
        && a.geometry.columns == b.geometry.columns
        && a.geometry.tile_width == b.geometry.tile_width
        && a.geometry.row_height == b.geometry.row_height
        && Arc::ptr_eq(&a.location, &b.location)
        && Arc::ptr_eq(&a.order, &b.order)
        && Rc::ptr_eq(&a.scroll.0, &b.scroll.0)
}

fn virtual_range(
    virtual_lines: usize,
    height: f32,
    offset: f32,
    row_height: f32,
) -> Option<Range<usize>> {
    if virtual_lines == 0
        || !height.is_finite()
        || height <= 0.
        || !offset.is_finite()
        || offset > 0.
        || !row_height.is_finite()
        || row_height <= 0.
    {
        return None;
    }
    // GPUI 0.3 selects its extent in double precision after converting the
    // scroll position and measured item height, with zero list padding.
    let top = f64::from(-offset);
    let h = f64::from(row_height);
    let start = ((top / h).floor() as usize).min(virtual_lines);
    let end = (((top + f64::from(height)) / h).ceil() as usize).min(virtual_lines);
    (start < end).then_some(start..end)
}

impl Observation {
    pub(super) fn new(source: Option<PathBuf>) -> Self {
        Self {
            render: source.map(|source| RenderProbe {
                source,
                jobs: Jobs::default(),
                live: None,
                staged: None,
                shown: None,
            }),
            ..Self::default()
        }
    }

    pub(super) fn renders_thumbnail(&self) -> bool {
        self.render.is_some()
    }

    pub(super) fn revoke(&mut self, window: &mut Window) {
        if let Some(render) = &mut self.render {
            render.clear(window);
        }
    }

    pub(super) fn check_live(
        &mut self,
        browser: &Browser,
        window: &mut Window,
        scroll: Option<ScrollStamp>,
    ) {
        if self
            .render
            .as_ref()
            .and_then(|r| r.live.as_ref())
            .is_some_and(|(seen, _, _)| !Self::live(seen, browser, window, scroll))
        {
            self.revoke(window);
        }
    }

    pub(super) fn arm(
        &mut self,
        browser: &Browser,
        window: &mut Window,
        scroll: Option<ScrollStamp>,
        cx: &mut Context<Browser>,
    ) {
        let paint = self.verified(browser, window, scroll).cloned();
        let Some(render) = &mut self.render else {
            return;
        };
        render.clear(window);
        let selected = paint.and_then(|paint| {
            let picked = paint.slots.iter().find_map(|&slot| {
                let &cell = paint.decoded_rects.get(&slot)?;
                let row = paint.body.location.rows.get(*paint.body.order.get(slot)?)?;
                (row.path == render.source).then(|| (slot, cell, row.clone()))
            });
            picked.map(|(slot, cell, row)| (paint, slot, cell, row))
        });
        let Some((seen, slot, cell, row)) = selected else {
            println!("THUMBNAIL_DECODE refused");
            cx.notify();
            return;
        };
        render.jobs.install([slot]);
        let Some(job) = render.jobs.admit() else {
            println!("THUMBNAIL_DECODE busy");
            cx.notify();
            return;
        };
        let folder = seen.body.location.path.clone();
        render.live = Some((seen, slot, cell));
        println!("THUMBNAIL_DECODE armed {slot}");
        let worker = cx.background_executor().spawn(async move {
            let result = thumbnail::load(&folder, &row, job.cancel_token())
                .ok()
                .and_then(render_image);
            (job, result)
        });
        cx.spawn_in(window, async move |browser, cx| {
            let (job, result) = worker.await;
            let _ = browser.update_in(cx, |this, window, _| {
                if let Some(probe) = &this.native_fence {
                    probe.settle_thumbnail(this, window, job, result);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn settle(
        &mut self,
        browser: &Browser,
        window: &mut Window,
        scroll: Option<ScrollStamp>,
        job: Job,
        result: Option<Arc<RenderImage>>,
    ) {
        self.check_live(browser, window, scroll);
        let current = self.verified(browser, window, scroll).cloned();
        let Some(render) = &mut self.render else {
            return;
        };
        if render.jobs.settle(&job)
            && render.same_paint(current.as_ref())
            && render
                .live
                .as_ref()
                .is_some_and(|(_, slot, _)| *slot == job.slot())
        {
            render.staged = result;
            println!(
                "THUMBNAIL_DECODE {}",
                if render.staged.is_some() {
                    "staged"
                } else {
                    "failed"
                }
            );
        } else {
            println!("THUMBNAIL_DECODE stale worker");
        }
    }

    pub(super) fn expose(
        &mut self,
        browser: &Browser,
        window: &mut Window,
        scroll: Option<ScrollStamp>,
        cx: &mut Context<Browser>,
    ) {
        self.check_live(browser, window, scroll);
        let current = self.verified(browser, window, scroll).cloned();
        let Some(render) = &mut self.render else {
            return;
        };
        if render.same_paint(current.as_ref())
            && let Some(frame) = render.staged.take()
        {
            render.shown = Some(frame);
            println!("THUMBNAIL_EXPOSE approved");
            cx.notify();
        } else {
            println!("THUMBNAIL_EXPOSE absent");
        }
    }

    // Runs after actual virtual rows have painted, never during the row measurement
    // callbacks. An invalid body frame can revoke a held job but never gains a slot.
    pub(super) fn draw(&mut self, window: &mut Window) {
        let Some(render) = &mut self.render else {
            return;
        };
        if !render.same_paint(self.current.as_ref()) {
            render.clear(window);
            return;
        }
        if let (Some(frame), Some((_, _, bounds))) = (&render.shown, &render.live) {
            let target = ObjectFit::Contain.get_bounds(*bounds, frame.size(0));
            if window
                .paint_image(
                    *bounds,
                    target,
                    Corners::all(px(0.)),
                    frame.clone(),
                    0,
                    false,
                )
                .is_ok()
            {
                println!(
                    "THUMBNAIL_DRAW {:.0},{:.0},{:.0},{:.0}",
                    f32::from(target.origin.x),
                    f32::from(target.origin.y),
                    f32::from(target.size.width),
                    f32::from(target.size.height)
                );
            }
        }
    }

    pub(super) fn begin_frame(&mut self) {
        self.frame = self
            .frame
            .checked_add(1)
            .expect("test paint epoch exhausted");
        self.lines.clear();
        self.duplicate = false;
        self.current = None;
    }

    pub(super) fn line(
        &mut self,
        body: &Body,
        index: usize,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
    ) {
        if self.frame == 0 || body.active_scope.is_none() || !body.settled {
            return;
        }
        if self
            .lines
            .insert(
                index,
                Line {
                    body: body.clone(),
                    rect: bounds,
                    mask,
                },
            )
            .is_some()
        {
            self.duplicate = true;
        }
    }

    pub(super) fn viewport(
        &mut self,
        body: &Body,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        window: Size<Pixels>,
        stamp: Option<ScrollStamp>,
    ) {
        if self.frame == 0
            || body.active_scope.is_none()
            || !body.settled
            || self.duplicate
            || !live_rect(bounds)
            || !live_rect(clip)
            // The pure planner is row-based. Refuse a body clipped in X
            // rather than nominating horizontally invisible Grid slots.
            || !near(bounds.origin.x, clip.origin.x)
            || !near(bounds.size.width, clip.size.width)
        {
            return;
        }
        let columns = body.geometry.columns;
        let Some(stamp) = stamp else { return };
        if columns == 0 || body.order.is_empty() {
            return;
        }

        let virtual_lines = body.order.len().div_ceil(columns);
        let scroll = body.scroll.0.borrow();
        let Some(measured) = scroll.last_item_size else {
            return;
        };
        let offset = scroll.base_handle.offset();
        if scroll.deferred_scroll_to_item.is_some()
            || scroll.y_flipped
            || f32::from(offset.x) != 0.
            || !near(measured.item.height, bounds.size.height)
            || !near(measured.item.width, bounds.size.width)
        {
            return;
        }
        // Compare actual paint callbacks with the current measured list
        // extent, not with any processor/measurement callback range.
        let line_height = f32::from(measured.contents.height) / virtual_lines as f32;
        let Some(rendered) = virtual_range(
            virtual_lines,
            f32::from(bounds.size.height),
            f32::from(offset.y),
            line_height,
        ) else {
            return;
        };
        if !self.lines.keys().copied().eq(rendered.clone()) {
            return;
        }
        let mut visible = None::<Range<usize>>;
        for (&index, line) in &self.lines {
            let expected_y =
                f32::from(bounds.origin.y) + f32::from(offset.y) + index as f32 * line_height;
            if !live_rect(line.rect)
                || !same_geometry(body, &line.body)
                || (f32::from(line.rect.origin.y) - expected_y).abs() >= GEOMETRY_TOLERANCE
                || (f32::from(line.rect.size.height) - line_height).abs() >= GEOMETRY_TOLERANCE
                || !near(line.rect.origin.x, bounds.origin.x)
                || !near(line.rect.size.width, bounds.size.width)
            {
                return;
            }
            let visible_line = line.rect.intersect(&line.mask).intersect(&clip);
            if live_rect(visible_line) {
                if !near(visible_line.origin.x, bounds.origin.x)
                    || !near(visible_line.size.width, bounds.size.width)
                {
                    return;
                }
                if let Some(range) = &mut visible {
                    if range.end != index {
                        return;
                    }
                    range.end += 1;
                } else {
                    visible = Some(index..index + 1);
                }
            }
        }

        let Some(visible) = visible else { return };
        let viewport = Viewport {
            columns,
            rendered,
            visible,
        };
        // This test only probes the painted viewport. It does not route the
        // pure planner's optional priority from Details or any automatic I/O.
        let slots = planned_slots(&body.location, &body.order, &viewport, true, None);
        let mut decoded_rects = BTreeMap::new();
        if self.render.is_some() && body.layout == crate::Layout::Grid {
            for &slot in &slots {
                let line_index = slot / columns;
                if !viewport.visible.contains(&line_index) {
                    continue;
                }
                let Some(line) = self.lines.get(&line_index) else {
                    continue;
                };
                // A deliberately small synthetic paint well within the cell;
                // leave tile sizing, semantics, focus and hit testing unchanged.
                let tile_width = body.geometry.tile_width;
                if tile_width < 60. || f32::from(line.rect.size.height) < 55. {
                    continue;
                }
                let cell = Bounds::new(
                    point(
                        line.rect.origin.x
                            + px(tile_width * (slot % columns) as f32 + (tile_width - 48.) / 2.),
                        line.rect.origin.y + px(4.),
                    ),
                    size(px(48.), px(32.)),
                );
                if cell
                    .intersect(&line.rect)
                    .intersect(&line.mask)
                    .intersect(&clip)
                    == cell
                {
                    decoded_rects.insert(slot, cell);
                }
            }
        }
        self.current = Some(Snapshot {
            frame: self.frame,
            body: body.clone(),
            scroll: stamp,
            window,
            clip,
            viewport,
            slots,
            decoded_rects,
        });
    }

    fn verified(
        &self,
        browser: &Browser,
        window: &Window,
        scroll: Option<ScrollStamp>,
    ) -> Option<&Snapshot> {
        let snapshot = self.current.as_ref()?;
        (snapshot.frame == self.frame && Self::live(snapshot, browser, window, scroll))
            .then_some(snapshot)
    }

    fn live(
        snapshot: &Snapshot,
        browser: &Browser,
        window: &Window,
        scroll: Option<ScrollStamp>,
    ) -> bool {
        let body = &snapshot.body;
        if window.viewport_size() != snapshot.window
            || !window.is_window_active()
            || browser.workspace_modal_open()
            || browser.sort_menu.is_some()
            || browser.row_menu.is_some()
            || browser.type_picker.is_some()
            || browser.state.active_id() != body.pane
            || !body
                .active_scope
                .as_ref()
                .is_some_and(|scope| browser.state.is_folder_types_current(scope))
            || !browser.state.is_visual_selection_current(&body.origin)
            || browser.zoom[zoom_owner(body.pane)].level != body.zoom
            || scroll != Some(snapshot.scroll)
        {
            return false;
        }
        let tab = browser.state.active().tab();
        let Some(scroll) = browser.scroll.get(&(body.pane, body.tab)) else {
            return false;
        };
        tab.id == body.tab
            && tab.view.layout == body.layout
            && tab
                .location
                .as_ref()
                .is_some_and(|loc| Arc::ptr_eq(loc, &body.location))
            && Arc::ptr_eq(&tab.display_order(), &body.order)
            && Rc::ptr_eq(&scroll.0, &body.scroll.0)
    }

    pub(super) fn report(
        &mut self,
        key: &str,
        browser: &Browser,
        window: &Window,
        scroll: Option<ScrollStamp>,
    ) {
        let accepted = self.verified(browser, window, scroll);
        match key {
            "f9" => {
                self.prior = accepted.map(|snapshot| snapshot.frame);
                println!(
                    "THUMBNAIL_WITNESS {}",
                    if self.prior.is_some() {
                        "captured"
                    } else {
                        "absent"
                    }
                );
            }
            "f10" => {
                // A strictly frame-scoped receipt also refuses ABA through
                // intermediate paints that return to equivalent geometry.
                let valid = accepted.is_some_and(|snapshot| self.prior == Some(snapshot.frame));
                println!(
                    "THUMBNAIL_REUSE {}",
                    if valid { "current" } else { "stale" }
                );
            }
            _ => {
                let Some(snapshot) = accepted else {
                    println!("THUMBNAIL_VIEW unpainted");
                    return;
                };
                println!(
                    "THUMBNAIL_VIEW pane={} tab={} mode={:?} frame={} cols={} rendered={}..{} visible={}..{} rect={:.0},{:.0},{:.0},{:.0} slots={:?}",
                    side(snapshot.body.pane),
                    snapshot.body.tab,
                    snapshot.body.layout,
                    snapshot.frame,
                    snapshot.viewport.columns,
                    snapshot.viewport.rendered.start,
                    snapshot.viewport.rendered.end,
                    snapshot.viewport.visible.start,
                    snapshot.viewport.visible.end,
                    f32::from(snapshot.clip.origin.x),
                    f32::from(snapshot.clip.origin.y),
                    f32::from(snapshot.clip.size.width),
                    f32::from(snapshot.clip.size.height),
                    snapshot.slots,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_scroll_and_partial_tail_require_exact_rendered_lines() {
        assert_eq!(virtual_range(40, 100., 0., 30.), Some(0..4));
        assert_eq!(virtual_range(40, 100., -63.75, 30.), Some(2..6));
        assert_eq!(virtual_range(40, 100., -1100., 30.), Some(36..40));
        assert_eq!(virtual_range(0, 100., 0., 30.), None);
        assert_eq!(virtual_range(40, 100., 0., 0.), None);
        assert_eq!(virtual_range(40, f32::NAN, 0., 30.), None);
        assert_eq!(virtual_range(40, 100., 0.1, 30.), None);
    }
}
