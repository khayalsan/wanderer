//! Pure virtual file-view marquee geometry; no selection or file authority.
//!
//! Geometry is in window pixels, except the layout origin and sticky anchor,
//! which are in content pixels. Hit tests use all intersected logical cells,
//! including ones scrolled offscreen; only the painted rectangle is clipped to
//! the captured viewport. Inputs must belong to one frozen pane/tab/order,
//! layout and row-eligibility projection. A caller cancels stale gestures,
//! viewport/layout changes and lost pointer capture before committing anything.

use std::{collections::HashSet, ops::RangeInclusive};

pub const ACTIVATION_PX: f64 = 6.0;
pub const EDGE_PX: f64 = 24.0;
pub const MAX_EDGE_STEP_PX: f64 = 20.0;
/// Maximum candidates scanned or selected by one frame. Overflows reject
/// the frame rather than returning a partial selection.
pub const MAX_SLOTS: usize = 16_384;

// Well beyond a real window or file-view scroll, but allows exact indices up
// to the conversion range even when a malformed layout uses tiny pitches.
const MAX_COORDINATE: f64 = 1_000_000_000_000.0;
const MIN_PITCH: f64 = 1.0 / 256.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    fn valid(self) -> bool {
        bounded(self.x) && bounded(self.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Rect {
    fn between(a: Point, b: Point) -> Self {
        Self {
            left: a.x.min(b.x),
            top: a.y.min(b.y),
            right: a.x.max(b.x),
            bottom: a.y.max(b.y),
        }
    }

    fn width(self) -> f64 {
        self.right - self.left
    }

    fn height(self) -> f64 {
        self.bottom - self.top
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub bounds: Rect,
    /// Positive vertical content offset. The native file views have no
    /// horizontal scroll; unfilled grid width remains blank.
    pub scroll_y: f64,
}

impl Viewport {
    fn valid(self) -> bool {
        let rect = self.bounds;
        [rect.left, rect.top, rect.right, rect.bottom, self.scroll_y]
            .into_iter()
            .all(bounded)
            && rect.width() > 0.0
            && rect.height() > 0.0
            && self.scroll_y >= 0.0
    }

    fn local(self, pointer: Point) -> Point {
        Point {
            x: pointer.x - self.bounds.left,
            y: pointer.y - self.bounds.top,
        }
    }
}

/// Uniform row-major layout. Use one column for List. Supply the actual
/// painted cell origin and size (e.g. account for Grid's tile margins), not
/// the whole slot. Pitch includes gaps. Missing cells on the final row are
/// never hits. Do not replace the layout after a gesture has begun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub first_cell: Point,
    pub columns: usize,
    pub column_pitch: f64,
    pub row_pitch: f64,
    pub cell_width: f64,
    pub cell_height: f64,
}

impl Layout {
    fn valid(self) -> bool {
        self.first_cell.valid()
            && self.columns > 0
            && [
                self.column_pitch,
                self.row_pitch,
                self.cell_width,
                self.cell_height,
            ]
            .into_iter()
            .all(|dimension| bounded(dimension) && dimension >= MIN_PITCH)
            && self.cell_width <= self.column_pitch
            && self.cell_height <= self.row_pitch
    }

    fn hit_bands(self, rect: Rect, count: usize) -> Option<HitBands> {
        let mut rows = bands(
            ((rect.top - self.first_cell.y) / self.row_pitch).floor(),
            ((rect.bottom - self.first_cell.y) / self.row_pitch).floor(),
            count.div_ceil(self.columns),
        )?;
        // The first band may start in a vertical gap. Match the 1.5 scan:
        // it starts at floor(top/pitch), so an exact top shared boundary
        // doesn't backtrack to the preceding band. Bottom/column edges touch.
        if self.first_cell.y + (*rows.start() as f64) * self.row_pitch + self.cell_height < rect.top
        {
            rows = *rows.start() + 1..=*rows.end();
        }
        if rows.is_empty() {
            return None;
        }
        let columns = bands(
            ((rect.left - self.first_cell.x - self.cell_width) / self.column_pitch).ceil(),
            ((rect.right - self.first_cell.x) / self.column_pitch).floor(),
            self.columns,
        )?;
        Some(HitBands {
            rows,
            columns,
            stride: self.columns,
            count,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidGeometry,
    OutsideViewport,
    WidthChanged,
    StaleBaseline,
    TooManySlots,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Overlay rectangle in window pixels, already clipped to the viewport.
    pub paint: Rect,
    /// Display-slot ordinals, not paths. Additive baseline order is preserved,
    /// followed by newly hit cells in render order. No duplicate slots.
    pub slots: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gesture {
    width: f64,
    initial_scroll: f64,
    local_start: Point,
    layout: Layout,
}

impl Gesture {
    /// The caller owns blank-canvas/primary-pointer eligibility and capture.
    pub fn begin(viewport: Viewport, layout: Layout, pointer: Point) -> Result<Self, Error> {
        if !viewport.valid() || !layout.valid() || !pointer.valid() {
            return Err(Error::InvalidGeometry);
        }
        let local = viewport.local(pointer);
        if local.x < 0.0
            || local.y < 0.0
            || local.x >= viewport.bounds.width()
            || local.y >= viewport.bounds.height()
        {
            return Err(Error::OutsideViewport);
        }
        Ok(Self {
            width: viewport.bounds.width(),
            initial_scroll: viewport.scroll_y,
            local_start: local,
            layout,
        })
    }

    fn check(self, viewport: Viewport, pointer: Point) -> Result<(), Error> {
        if !viewport.valid() || !pointer.valid() {
            return Err(Error::InvalidGeometry);
        }
        if viewport.bounds.width() != self.width {
            return Err(Error::WidthChanged);
        }
        Ok(())
    }

    /// Use only until the caller has latched activation. Once active, a drag
    /// that returns to its start is still active (as in Wanderer 1.5).
    pub fn crossed_threshold(self, viewport: Viewport, pointer: Point) -> Result<bool, Error> {
        self.check(viewport, pointer)?;
        let current = viewport.local(pointer);
        Ok((current.x - self.local_start.x).hypot(current.y - self.local_start.y) >= ACTIVATION_PX)
    }

    /// Frame for an already active drag. The baseline is captured at press
    /// for Ctrl/Meta; pass an empty slice for replacement. The predicate
    /// projects display slots onto the checked selectable set (e.g. ignore
    /// opt-in hidden rows without changing their physical positions).
    pub fn frame(
        self,
        viewport: Viewport,
        pointer: Point,
        count: usize,
        baseline: &[usize],
        eligible: impl Fn(usize) -> bool,
    ) -> Result<Frame, Error> {
        self.check(viewport, pointer)?;
        if baseline.len() > MAX_SLOTS {
            return Err(Error::TooManySlots);
        }
        if baseline.iter().any(|&slot| slot >= count) {
            return Err(Error::StaleBaseline);
        }
        let local = viewport.local(pointer);
        let height = viewport.bounds.height();
        let rect = Rect::between(
            Point {
                x: self.local_start.x,
                y: self.local_start.y + self.initial_scroll,
            },
            Point {
                x: local.x.clamp(0.0, self.width),
                y: local.y.clamp(0.0, height) + viewport.scroll_y,
            },
        );
        let paint = Rect {
            left: viewport.bounds.left + rect.left,
            right: viewport.bounds.left + rect.right,
            top: viewport.bounds.top + (rect.top - viewport.scroll_y).clamp(0.0, height),
            bottom: viewport.bounds.top + (rect.bottom - viewport.scroll_y).clamp(0.0, height),
        };

        let bands = self.layout.hit_bands(rect, count);
        let candidates = bands.as_ref().map_or(Ok(0), HitBands::size)?;
        let capacity = (baseline.len() + candidates).min(MAX_SLOTS);
        let mut seen = HashSet::with_capacity(capacity);
        let mut slots = Vec::with_capacity(capacity);
        let mut add = |slot| {
            if eligible(slot) && seen.insert(slot) {
                if slots.len() == MAX_SLOTS {
                    return Err(Error::TooManySlots);
                }
                slots.push(slot);
            }
            Ok(())
        };
        for &slot in baseline {
            add(slot)?;
        }
        if let Some(hits) = bands {
            for row in hits.rows {
                // row was bounded by count.div_ceil(stride), so multiplication
                // cannot exceed count - 1, even on a final partial grid row.
                let start = row * hits.stride;
                let occupied = (hits.count - start).min(hits.stride);
                for column in *hits.columns.start()..occupied.min(*hits.columns.end() + 1) {
                    add(start + column)?;
                }
            }
        }
        Ok(Frame { paint, slots })
    }
}

/// Request an edge-scroll step for a captured active drag. The caller clamps
/// it to the actual scroll extent, performs it on frame ticks, and feeds the
/// resulting offset back into `frame`. Capture and timing are not owned here.
pub fn edge_scroll_delta(viewport: Viewport, pointer_y: f64) -> Result<f64, Error> {
    if !viewport.valid() || !bounded(pointer_y) {
        return Err(Error::InvalidGeometry);
    }
    let upper = viewport.bounds.top + EDGE_PX;
    let lower = viewport.bounds.bottom - EDGE_PX;
    let step = |distance: f64| (distance / 3.0).ceil().min(MAX_EDGE_STEP_PX);
    // Preserve the V1 top-edge priority even in an unusually short pane.
    Ok(if pointer_y < upper {
        -step(upper - pointer_y)
    } else if pointer_y > lower {
        step(pointer_y - lower)
    } else {
        0.0
    })
}

fn bounded(value: f64) -> bool {
    value.is_finite() && value.abs() <= MAX_COORDINATE
}

fn bands(start: f64, end: f64, limit: usize) -> Option<RangeInclusive<usize>> {
    if limit == 0 || end < 0.0 {
        return None;
    }
    let first = start.max(0.0) as usize;
    let last = (end as usize).min(limit - 1);
    (first <= last).then_some(first..=last)
}

struct HitBands {
    rows: RangeInclusive<usize>,
    columns: RangeInclusive<usize>,
    stride: usize,
    count: usize,
}

impl HitBands {
    fn size(&self) -> Result<usize, Error> {
        let last_start = *self.rows.end() * self.stride;
        let last_occupied = (self.count - last_start).min(self.stride);
        let columns = self.columns.end() - self.columns.start() + 1;
        let last = last_occupied
            .min(*self.columns.end() + 1)
            .saturating_sub(*self.columns.start());
        let complete = self.rows.end() - self.rows.start();
        complete
            .checked_mul(columns)
            .and_then(|n| n.checked_add(last))
            .filter(|&n| n <= MAX_SLOTS)
            .ok_or(Error::TooManySlots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn rect(left: f64, top: f64, right: f64, bottom: f64) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn view(height: f64, scroll_y: f64) -> Viewport {
        Viewport {
            bounds: rect(100., 50., 430., 50. + height),
            scroll_y,
        }
    }

    fn list() -> Layout {
        Layout {
            first_cell: point(0., 0.),
            columns: 1,
            column_pitch: 330.,
            row_pitch: 36.,
            cell_width: 330.,
            cell_height: 36.,
        }
    }

    fn grid() -> Layout {
        Layout {
            // GPUI Grid at 100%: 112×97 pitch, actual cells inset by 3px.
            first_cell: point(3., 3.),
            columns: 3,
            column_pitch: 112.,
            row_pitch: 97.,
            cell_width: 106.,
            cell_height: 91.,
        }
    }

    #[test]
    fn reverse_grid_drag_unions_press_time_baseline_and_skips_display_only_slots() {
        let v = view(300., 0.);
        let gesture = Gesture::begin(v, grid(), point(320., 245.)).unwrap();
        let frame = gesture
            .frame(v, point(118., 58.), 7, &[6, 1, 6, 4], |i| i != 4)
            .unwrap();
        assert_eq!(frame.paint, rect(118., 58., 320., 245.));
        assert_eq!(frame.slots, [6, 1, 0, 3]);
        let forward = Gesture::begin(v, grid(), point(118., 58.)).unwrap();
        assert_eq!(
            forward
                .frame(v, point(320., 245.), 7, &[6, 1, 6, 4], |i| i != 4)
                .unwrap(),
            frame
        );
    }

    #[test]
    fn clips_only_the_overlay_and_keeps_scrolled_out_virtual_hits() {
        let gesture = Gesture::begin(view(100., 300.), list(), point(112., 120.)).unwrap();
        let result = gesture
            .frame(view(100., 500.), point(500., 311.), 100, &[], |_| true)
            .unwrap();
        assert_eq!(result.paint, rect(112., 50., 430., 150.));
        assert_eq!(result.slots, [10, 11, 12, 13, 14, 15, 16]);
        let back = gesture
            .frame(view(100., 220.), point(87., 30.), 100, &[], |_| true)
            .unwrap();
        assert_eq!(back.paint, rect(100., 50., 112., 150.));
        assert_eq!(back.slots, [6, 7, 8, 9, 10]);
    }

    #[test]
    fn grid_gaps_and_a_partial_final_row_do_not_produce_phantom_hits() {
        let v = view(300., 0.);
        let slots = |start, end| {
            Gesture::begin(v, grid(), start)
                .unwrap()
                .frame(v, end, 7, &[], |_| true)
                .unwrap()
                .slots
        };
        assert!(slots(point(210., 70.), point(214., 140.)).is_empty());
        assert!(slots(point(111., 145.), point(350., 149.)).is_empty());
        assert!(slots(point(219., 254.), point(410., 320.)).is_empty());
        assert_eq!(slots(point(105., 250.), point(215., 315.)), [6]);
    }

    #[test]
    fn matches_legacy_activation_clipping_touch_and_edge_steps() {
        let v = view(200., 0.);
        let gesture = Gesture::begin(v, list(), point(110., 86.)).unwrap();
        assert!(!gesture.crossed_threshold(v, point(115.99, 86.)).unwrap());
        assert!(gesture.crossed_threshold(v, point(116., 86.)).unwrap());
        assert!(gesture.crossed_threshold(v, point(114., 91.)).unwrap());
        // An exact top shared boundary doesn't backtrack to the previous band.
        assert_eq!(
            gesture
                .frame(v, point(116., 122.), 10, &[], |_| true)
                .unwrap()
                .slots,
            [1, 2]
        );
        for (y, delta) in [
            (50., -8.),
            (73., -1.),
            (74., 0.),
            (226., 0.),
            (227., 1.),
            (1000., 20.),
            (-1000., -20.),
        ] {
            assert_eq!(edge_scroll_delta(v, y).unwrap(), delta);
        }
        assert_eq!(edge_scroll_delta(view(20., 0.), 60.).unwrap(), -5.);
    }

    #[test]
    fn bounded_candidates_and_invalid_or_stale_inputs_fail_without_a_partial_set() {
        let v = view(100., 0.);
        let gesture = Gesture::begin(v, list(), point(102., 55.)).unwrap();
        assert_eq!(
            Gesture::begin(v, list(), point(430., 100.)).err(),
            Some(Error::OutsideViewport)
        );
        let small = Viewport {
            bounds: Rect {
                right: 429.,
                ..v.bounds
            },
            ..v
        };
        assert_eq!(
            gesture.frame(small, point(120., 65.), 10, &[], |_| true),
            Err(Error::WidthChanged)
        );
        assert_eq!(
            gesture.frame(v, point(f64::NAN, 65.), 10, &[], |_| true),
            Err(Error::InvalidGeometry)
        );
        assert_eq!(
            gesture.frame(v, point(120., 65.), 5, &[5], |_| true),
            Err(Error::StaleBaseline)
        );
        assert_eq!(
            gesture.frame(
                view(100., 5_000_000.),
                point(200., 150.),
                usize::MAX,
                &[],
                |_| panic!("must bound scan first")
            ),
            Err(Error::TooManySlots)
        );
        let scrolled = view(100., MAX_SLOTS as f64 * 36.);
        let later = Gesture::begin(scrolled, list(), point(102., 55.)).unwrap();
        let already = (0..MAX_SLOTS).collect::<Vec<_>>();
        assert_eq!(
            later.frame(scrolled, point(120., 65.), MAX_SLOTS + 2, &already, |_| {
                true
            }),
            Err(Error::TooManySlots)
        );
    }

    #[test]
    fn analytic_cell_bands_match_the_v1_virtual_row_loop() {
        for layout in [list(), grid()] {
            for scroll in [0., 17., 95., 250.] {
                let initial = view(220., 13.);
                let current = view(220., scroll);
                for press in [
                    point(100., 50.),
                    point(212., 146.),
                    point(220., 153.),
                    point(404., 252.),
                ] {
                    for pointer in [
                        point(0., 0.),
                        point(109., 70.),
                        point(206., 145.),
                        point(216., 147.),
                        point(205., 249.),
                        point(500., 900.),
                    ] {
                        let a = initial.local(press);
                        let b = current.local(pointer);
                        let rect = Rect::between(
                            point(a.x, a.y + initial.scroll_y),
                            point(
                                b.x.clamp(0., current.bounds.width()),
                                b.y.clamp(0., current.bounds.height()) + scroll,
                            ),
                        );
                        for count in [0usize, 1, 6, 7, 51] {
                            let mut expected = Vec::new();
                            let first = ((rect.top - layout.first_cell.y) / layout.row_pitch)
                                .floor()
                                .max(0.) as usize;
                            for row in first..count.div_ceil(layout.columns) {
                                let top = layout.first_cell.y + row as f64 * layout.row_pitch;
                                if top + layout.cell_height < rect.top || top > rect.bottom {
                                    continue;
                                }
                                for col in 0..layout.columns {
                                    let left =
                                        layout.first_cell.x + col as f64 * layout.column_pitch;
                                    let i = row * layout.columns + col;
                                    if i < count
                                        && left <= rect.right
                                        && left + layout.cell_width >= rect.left
                                    {
                                        expected.push(i);
                                    }
                                }
                            }
                            let actual = Gesture::begin(initial, layout, press)
                                .unwrap()
                                .frame(current, pointer, count, &[], |_| true)
                                .unwrap();
                            assert_eq!(actual.slots, expected, "{layout:?}, {rect:?}, {count}");
                        }
                    }
                }
            }
        }
    }
}
