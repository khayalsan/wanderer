//! Test-only provenance for the pure thumbnail planner. Rows observed during
//! layout/probing cannot enter this recorder: only row canvas paint calls it.
use super::{Body, ScrollStamp, side};
use crate::{Browser, Window, zoom_owner};
use gpui::{Bounds, Pixels, Size};
use std::{collections::BTreeMap, ops::Range, rc::Rc, sync::Arc};
use wanderer_gpui::thumbnail_plan::{Viewport, planned_slots};

const GEOMETRY_TOLERANCE: f32 = 0.51;

#[derive(Default)]
pub(super) struct Observation {
    frame: u64,
    lines: BTreeMap<usize, Line>,
    duplicate: bool,
    current: Option<Snapshot>,
    prior: Option<u64>,
}

struct Line {
    body: Body,
    rect: Bounds<Pixels>,
    mask: Bounds<Pixels>,
}

struct Snapshot {
    frame: u64,
    body: Body,
    scroll: ScrollStamp,
    window: Size<Pixels>,
    clip: Bounds<Pixels>,
    viewport: Viewport,
    slots: Vec<usize>,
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
        self.current = Some(Snapshot {
            frame: self.frame,
            body: body.clone(),
            scroll: stamp,
            window,
            clip,
            viewport,
            slots,
        });
    }

    fn verified(
        &self,
        browser: &Browser,
        window: &Window,
        scroll: Option<ScrollStamp>,
    ) -> Option<&Snapshot> {
        let snapshot = self.current.as_ref()?;
        let body = &snapshot.body;
        if snapshot.frame != self.frame
            || window.viewport_size() != snapshot.window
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
            return None;
        }
        let tab = browser.state.active().tab();
        let scroll = browser.scroll.get(&(body.pane, body.tab))?;
        (tab.id == body.tab
            && tab.view.layout == body.layout
            && Arc::ptr_eq(tab.location.as_ref()?, &body.location)
            && Arc::ptr_eq(&tab.display_order(), &body.order)
            && Rc::ptr_eq(&scroll.0, &body.scroll.0))
        .then_some(snapshot)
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
