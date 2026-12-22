//! X11 terminal view selection. Bytes and coordinates are from the actual
//! StyledText paint, not the terminal transport grid or a second shaper.
use super::*;
use gpui::{
    Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Size, StyledText, TextAlign, WeakEntity, fill,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

const CELL_ADVANCE_TOLERANCE: f32 = 1. / 16.;

#[derive(Clone)]
pub(super) struct ScreenBasis {
    pub(super) revision: u64,
    pub(super) source: Arc<PaintedText>,
    pub(super) from_latest: usize,
    pub(super) edge: TerminalEdge,
    pub(super) inset: f32,
    pub(super) height: f32,
    pub(super) viewport: Size<Pixels>,
    pub(super) scale: f32,
    pub(super) rows: usize,
    pub(super) columns: usize,
}

impl ScreenBasis {
    fn same(&self, other: &Self) -> bool {
        self.revision == other.revision
            && Arc::ptr_eq(&self.source, &other.source)
            && self.from_latest == other.from_latest
            && self.edge == other.edge
            && self.inset == other.inset
            && self.height == other.height
            && self.viewport == other.viewport
            && self.scale == other.scale
            && self.rows == other.rows
            && self.columns == other.columns
    }
}

#[derive(PartialEq)]
struct Row {
    bytes: Range<usize>,
    y: Pixels,
    // Absolute UTF-8 byte offsets and x positions, including the exact
    // line end. No byte ordinal is treated as a painted cell number.
    boundaries: Option<Vec<Boundary>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Boundary {
    byte: usize,
    x: Pixels,
}

impl Row {
    fn x_at(&self, byte: usize) -> Option<Pixels> {
        let bounds = self.boundaries.as_ref()?;
        let index = bounds
            .binary_search_by_key(&byte, |bound| bound.byte)
            .ok()?;
        Some(bounds[index].x)
    }
}

struct Frame {
    paint: Rc<()>,
    basis: ScreenBasis,
    text: SharedString,
    clip: Bounds<Pixels>,
    line_height: Pixels,
    rows: Vec<Row>,
    shown: Option<Range<usize>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Hit {
    row: usize,
    byte: usize,
}

impl Frame {
    fn same(&self, other: &Self) -> bool {
        self.basis.same(&other.basis)
            && self.text == other.text
            && self.clip == other.clip
            && self.line_height == other.line_height
            && self.rows == other.rows
    }

    fn hit(&self, point: Point<Pixels>, require_glyph: bool) -> Option<Hit> {
        if !self.clip.contains(&point) {
            return None;
        }
        let row = self
            .rows
            .iter()
            .position(|row| point.y >= row.y && point.y < row.y + self.line_height)?;
        let span = &self.rows[row];
        let xs = span.boundaries.as_ref()?;
        if require_glyph && (point.x < xs[0].x || point.x > xs.last()?.x) {
            return None;
        }
        let split = xs.partition_point(|boundary| boundary.x <= point.x);
        let stop = match split {
            0 => 0,
            after if after == xs.len() => xs.len() - 1,
            after => {
                if point.x - xs[after - 1].x < xs[after].x - point.x {
                    after - 1
                } else {
                    after
                }
            }
        };
        Some(Hit {
            row,
            byte: xs[stop].byte,
        })
    }

    fn range(&self, a: Hit, b: Hit) -> Option<Range<usize>> {
        let low = a.row.min(b.row);
        let high = a.row.max(b.row);
        if self
            .rows
            .get(low..=high)?
            .iter()
            .any(|row| row.boundaries.is_none())
        {
            return None;
        }
        self.rows.get(a.row)?.x_at(a.byte)?;
        self.rows.get(b.row)?.x_at(b.byte)?;
        let range = a.byte.min(b.byte)..a.byte.max(b.byte);
        self.text
            .get(range.clone())
            .is_some_and(|text| text.bytes().any(|byte| byte != b'\n'))
            .then_some(range)
    }
}

#[derive(Default)]
enum Intent {
    #[default]
    None,
    Held {
        down: Point<Pixels>,
        anchor: Hit,
        drag: bool,
        shown: Option<Range<usize>>,
    },
    Selected(Range<usize>),
    // An invalidated/unsupported gesture must not become Copy All just
    // because a replacement paint no longer shows the earlier highlight.
    Revoked,
}

#[derive(Default)]
pub(super) struct Selection {
    frame: Option<Frame>,
    intent: Intent,
}

impl Selection {
    pub(super) fn revoke(&mut self) -> bool {
        let changed = matches!(self.intent, Intent::Held { .. } | Intent::Selected(_));
        if changed {
            self.intent = Intent::Revoked;
        }
        changed
    }

    fn replace_frame(&mut self, frame: Frame) {
        if !self
            .frame
            .as_ref()
            .is_some_and(|previous| previous.same(&frame))
        {
            self.revoke();
        }
        self.frame = Some(frame);
    }

    fn begins(&mut self, point: Point<Pixels>, valid: bool) {
        let hit = valid
            .then(|| self.frame.as_ref()?.hit(point, true))
            .flatten();
        self.intent = hit.map_or(Intent::Revoked, |anchor| Intent::Held {
            down: point,
            anchor,
            drag: false,
            shown: None,
        });
    }

    fn held(&self) -> bool {
        matches!(self.intent, Intent::Held { .. })
    }

    fn movement(&mut self, point: Point<Pixels>, release: bool) {
        let Intent::Held {
            down, anchor, drag, ..
        } = self.intent
        else {
            return;
        };
        let Some((frame, focus)) = self
            .frame
            .as_ref()
            .and_then(|frame| frame.hit(point, false).map(|focus| (frame, focus)))
        else {
            self.intent = Intent::Revoked;
            return;
        };
        let moved = (point.x - down.x).abs().max((point.y - down.y).abs()) >= px(4.);
        if release && moved && !drag {
            self.intent = Intent::Revoked;
            return;
        }
        let drag = drag || moved;
        let shown = frame.range(anchor, focus);
        if anchor != focus && drag && shown.is_none() {
            self.intent = Intent::Revoked;
        } else if release {
            self.intent = if drag {
                shown.map_or(Intent::Revoked, Intent::Selected)
            } else if frame.hit(point, true).is_some() {
                // A complete, unmodified click on currently verified text
                // is a deliberate deselect (and only then allows legacy copy).
                Intent::None
            } else {
                Intent::Revoked
            };
        } else {
            self.intent = Intent::Held {
                down,
                anchor,
                drag,
                shown: if drag { shown } else { None },
            };
        }
    }

    fn evidence(&self) -> Option<Range<usize>> {
        match &self.intent {
            Intent::Held { shown, .. } => shown.clone(),
            Intent::Selected(range) => Some(range.clone()),
            _ => None,
        }
    }

    fn copy_bytes(&self) -> Option<SharedString> {
        let frame = self.frame.as_ref()?;
        match &self.intent {
            Intent::None if frame.shown.is_none() => Some(frame.text.clone()),
            Intent::Selected(range) if frame.shown.as_ref() == Some(range) => frame
                .text
                .get(range.clone())
                .map(|text| text.to_owned().into()),
            _ => None,
        }
    }
}

pub(super) type Slot = Rc<RefCell<Selection>>;

/// This wrapper paints the very same text/layout as the former direct child.
/// Only this paint stage can publish coordinates for the event handlers.
pub(super) struct Screen {
    pub(super) text: StyledText,
    pub(super) plain: SharedString,
    pub(super) basis: ScreenBasis,
    pub(super) paint: Rc<()>,
    pub(super) slot: Slot,
    pub(super) browser: WeakEntity<Browser>,
    pub(super) highlight: gpui::Rgba,
}

fn latin_letter(ch: char) -> bool {
    // Extend the closed Latin-1 set by exactly the remaining Azerbaijani
    // precomposed Latin letters. Measured primary-font checks still apply.
    matches!(
        ch,
        '\u{00c0}'..='\u{00d6}' | '\u{00d8}'..='\u{00f6}' | '\u{00f8}'..='\u{00ff}'
            | 'Ə' | 'ə' | 'Ğ' | 'ğ' | 'İ' | 'ı' | 'Ş' | 'ş'
    )
}

fn row_has_single_cell_letters(line: &str) -> bool {
    line.chars()
        .all(|ch| ch == ' ' || ch.is_ascii_graphic() || latin_letter(ch))
}

fn within_actual_clip(measured: &[Boundary], clip: Bounds<Pixels>) -> bool {
    measured.first().is_some_and(|first| first.x >= clip.left())
        && measured.last().is_some_and(|last| last.x <= clip.right())
        && measured.iter().all(|point| f32::from(point.x).is_finite())
        && measured
            .windows(2)
            .all(|pair| pair[0].byte < pair[1].byte && pair[0].x < pair[1].x)
}

fn single_cell_advances(measured: &[Boundary], origin: Pixels, nominal: Pixels) -> bool {
    // Compare positions from the actual paint to the primary font's nominal
    // advance. This is only a refusal predicate, never a hit-test estimate.
    let nominal = f32::from(nominal);
    nominal.is_finite()
        && nominal >= 1.
        && measured
            .first()
            .is_some_and(|first| f32::from(first.x - origin).abs() <= CELL_ADVANCE_TOLERANCE)
        && measured.windows(2).all(|pair| {
            (f32::from(pair[1].x - pair[0].x) - nominal).abs() <= CELL_ADVANCE_TOLERANCE
        })
}

fn measure(
    text: &gpui::TextLayout,
    plain: &str,
    clip: Bounds<Pixels>,
    window: &Window,
) -> Vec<Row> {
    let align = window.text_style().text_align;
    let layouts = text.line_layouts();
    let mut lines = plain.split('\n');
    if plain.is_empty()
        || align != TextAlign::Left
        || lines.clone().count() != layouts.len()
        || layouts.len() > 100
    {
        return Vec::new();
    }
    let height = text.line_height();
    let origin = text.bounds().origin;
    if !f32::from(height).is_finite() || height <= px(0.) {
        return Vec::new();
    }
    let mut at = 0;
    let mut y = origin.y;
    let mut rows = Vec::with_capacity(layouts.len());
    for shaped in layouts {
        let line = lines.next().expect("line count was checked");
        let end = at + line.len();
        if shaped.len() != line.len() {
            return Vec::new();
        }
        let ascii = line.is_ascii();
        let bounds = (|| {
            // Keep the existing ASCII byte/visibility cap. Extended rows
            // are restricted to unambiguously one scalar per modeled cell.
            if line.is_empty()
                || (if ascii {
                    line.len()
                } else {
                    line.chars().count()
                }) > 300
                || !row_has_single_cell_letters(line)
                || !shaped.wrap_boundaries().is_empty()
                || y < clip.top()
                || y + height > clip.bottom()
            {
                return None;
            }
            let glyphs = || shaped.runs().iter().flat_map(|run| run.glyphs.iter());
            if !glyphs()
                .map(|glyph| glyph.index)
                .eq(line.char_indices().map(|(byte, _)| byte))
            {
                return None;
            }
            let measured = glyphs()
                .map(|glyph| Boundary {
                    byte: at + glyph.index,
                    x: origin.x + glyph.position.x,
                })
                .chain([Boundary {
                    byte: end,
                    x: origin.x + shaped.unwrapped_layout.width,
                }])
                .collect::<Vec<_>>();
            if !within_actual_clip(&measured, clip) {
                return None;
            }
            if !ascii {
                let font = window.text_style().font();
                let system = window.text_system();
                let primary = system.resolve_font(&font);
                if !system
                    .get_font_for_id(primary)
                    .is_some_and(|actual| actual.family == font.family)
                    || shaped.runs().iter().any(|run| run.font_id != primary)
                    || glyphs().any(|glyph| glyph.id.0 == 0 || glyph.is_emoji)
                {
                    return None;
                }
                let nominal = system
                    .advance(primary, shaped.unwrapped_layout.font_size, 'M')
                    .ok()?
                    .width;
                if !single_cell_advances(&measured, origin.x, nominal) {
                    return None;
                }
            }
            Some(measured)
        })();
        rows.push(Row {
            bytes: at..end,
            y,
            boundaries: bounds,
        });
        at = end + 1;
        y += shaped.size(height).height;
    }
    rows
}

impl Element for Screen {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.text.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(id, inspector, bounds, state, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.text.layout();
        let clip = bounds.intersect(&window.content_mask().bounds);
        let rows = measure(layout, &self.plain, clip, window);
        let mut item = self.slot.borrow_mut();
        item.replace_frame(Frame {
            paint: self.paint.clone(),
            basis: self.basis.clone(),
            text: self.plain.clone(),
            clip,
            rows,
            line_height: layout.line_height(),
            shown: None,
        });
        let shown = item.evidence();
        let frame = item.frame.as_mut().expect("just installed exact paint");
        if let Some(range) = shown {
            let quads: Option<Vec<_>> = frame
                .rows
                .iter()
                .filter_map(|row| {
                    let start = range.start.max(row.bytes.start);
                    let end = range.end.min(row.bytes.end);
                    (start < end).then(|| {
                        let first = row.x_at(start)?;
                        let last = row.x_at(end)?;
                        Some(Bounds::new(
                            point(first, row.y),
                            size(last - first, frame.line_height),
                        ))
                    })
                })
                .collect();
            if let Some(quads) = quads.filter(|quads| !quads.is_empty()) {
                // Use the same shaped runs as StyledText::paint; preserve
                // SGR backgrounds and preflight every measured endpoint.
                let background_painted = layout.paint_background(window, cx).is_ok();
                for quad in quads {
                    window.paint_quad(fill(quad, self.highlight));
                }
                if layout.paint_foreground(window, cx).is_ok() && background_painted {
                    frame.shown = Some(range);
                } else {
                    item.revoke();
                }
            } else {
                item.revoke();
                self.text
                    .paint(id, inspector, bounds, state, prepaint, window, cx);
            }
        } else {
            self.text
                .paint(id, inspector, bounds, state, prepaint, window, cx);
        }
        drop(item);
        watch_pointer(&self.browser, &self.slot, &self.paint, window);
    }
}

fn watch_pointer(browser: &WeakEntity<Browser>, slot: &Slot, paint: &Rc<()>, window: &mut Window) {
    let press_browser = browser.clone();
    let press_slot = slot.clone();
    let press_paint = paint.clone();
    window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let mut state = press_slot.borrow_mut();
        let current = state
            .frame
            .as_ref()
            .is_some_and(|frame| Rc::ptr_eq(&frame.paint, &press_paint));
        let changed = current && state.revoke();
        drop(state);
        if changed {
            let _ = press_browser.update(cx, |_, cx| cx.notify());
        }
    });
    let moving_browser = browser.clone();
    let moving_slot = slot.clone();
    let moving_paint = paint.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        let held = moving_slot.borrow().held();
        if phase == DispatchPhase::Capture && held {
            let _ = moving_browser.update(cx, |this, cx| {
                this.terminal_selection_move(
                    &moving_slot,
                    &moving_paint,
                    event.position,
                    event.pressed_button == Some(MouseButton::Left) && !event.modifiers.modified(),
                    false,
                    window,
                    cx,
                );
            });
        }
    });
    let release_browser = browser.clone();
    let release_slot = slot.clone();
    let release_paint = paint.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        let held = release_slot.borrow().held();
        if phase == DispatchPhase::Capture && held {
            let _ = release_browser.update(cx, |this, cx| {
                this.terminal_selection_move(
                    &release_slot,
                    &release_paint,
                    event.position,
                    event.button == MouseButton::Left && !event.modifiers.modified(),
                    true,
                    window,
                    cx,
                );
            });
        }
    });
}

impl Browser {
    fn terminal_selection_current(
        &self,
        slot: &Slot,
        paint: &Rc<()>,
        window: &Window,
        cx: &Context<Self>,
    ) -> bool {
        if !window.is_window_active()
            || self.file_keyboard_blocked()
            || self.marquee.is_some()
            || self.tab_motion.grabbing()
            || self.sidebar.grabbing()
            || cx.has_active_drag()
        {
            return false;
        }
        let Some(terminal) = self.terminal.as_ref().filter(|terminal| {
            !terminal.resizing()
                && terminal.focused(window)
                && terminal
                    .selection
                    .as_ref()
                    .is_some_and(|own| Rc::ptr_eq(own, slot))
        }) else {
            return false;
        };
        let state = slot.borrow();
        let Some(frame) = state
            .frame
            .as_ref()
            .filter(|frame| Rc::ptr_eq(&frame.paint, paint))
        else {
            return false;
        };
        let basis = &frame.basis;
        let Ok(data) = terminal.output.lock() else {
            return false;
        };
        let latest = if terminal.from_latest == 0 {
            &data.screen
        } else {
            &data.history
        };
        let grid = self.terminal_grid(window, terminal.notice.is_some() || data.status.is_some());
        data.revision == basis.revision
            && Arc::ptr_eq(latest, &basis.source)
            && terminal.from_latest == basis.from_latest
            && self.terminal_edge == basis.edge
            && self.settings.panel_layout().inset() == basis.inset
            && self.embedded_terminal_height(window) == basis.height
            && window.viewport_size() == basis.viewport
            && window.scale_factor() == basis.scale
            && grid.rows == basis.rows
            && grid.columns == basis.columns
    }

    pub(super) fn terminal_selection_press(
        &mut self,
        slot: &Slot,
        paint: &Rc<()>,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let valid = !event.first_mouse
            && event.click_count == 1
            && !event.modifiers.modified()
            && self.terminal_selection_current(slot, paint, window, cx);
        slot.borrow_mut().begins(event.position, valid);
        cx.notify();
    }

    fn terminal_selection_move(
        &mut self,
        slot: &Slot,
        paint: &Rc<()>,
        position: Point<Pixels>,
        valid_button: bool,
        release: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.terminal_selection_current(slot, paint, window, cx);
        let mut state = slot.borrow_mut();
        if current && valid_button {
            state.movement(position, release);
        } else {
            state.revoke();
        }
        cx.notify();
    }

    pub(super) fn copy_terminal_selection(
        &mut self,
        slot: &Slot,
        paint: &Rc<()>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.terminal_selection_current(slot, paint, window, cx) {
            if slot.borrow_mut().revoke() {
                cx.notify();
            }
            return;
        }
        let text = slot.borrow().copy_bytes();
        if let Some(text) = text {
            copy_output(&text, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(revision: u64) -> Frame {
        let text = "RED GREEN\nBLUE CYAN";
        Frame {
            paint: Rc::new(()),
            basis: ScreenBasis {
                revision,
                source: Arc::new(PaintedText::default()),
                from_latest: 0,
                edge: TerminalEdge::Bottom,
                inset: 6.,
                height: 210.,
                viewport: size(px(900.), px(700.)),
                scale: 1.,
                rows: 7,
                columns: 80,
            },
            text: text.into(),
            clip: Bounds::new(point(px(0.), px(0.)), size(px(110.), px(50.))),
            line_height: px(17.),
            rows: [0..9, 10..19]
                .into_iter()
                .enumerate()
                .map(|(row, range)| Row {
                    y: px(8. + row as f32 * 17.),
                    boundaries: Some(
                        range
                            .clone()
                            .chain([range.end])
                            .enumerate()
                            .map(|(i, byte)| Boundary {
                                byte,
                                x: px(8. + i as f32 * 7.5),
                            })
                            .collect(),
                    ),
                    bytes: range,
                })
                .collect(),
            shown: None,
        }
    }

    #[test]
    fn only_closed_latin_and_exact_azerbaijani_letters_are_admitted() {
        let added = [
            0x011e, 0x011f, 0x0130, 0x0131, 0x015e, 0x015f, 0x018f, 0x0259,
        ];
        for code in 0x80..=0x2ff {
            let Some(ch) = char::from_u32(code) else {
                continue;
            };
            assert_eq!(
                latin_letter(ch),
                ((0xc0..=0xd6).contains(&code)
                    || (0xd8..=0xf6).contains(&code)
                    || (0xf8..=0xff).contains(&code)
                    || added.contains(&code))
            );
        }
        assert!(row_has_single_cell_letters("LEFT éÉñÞ right"));
        assert!(row_has_single_cell_letters(
            "Şəkil və ölçü Əə Ğğ İı Çç Öö Üü Şş"
        ));
        for unsupported in [
            "e\u{301}",
            "S\u{327}",
            "مرحبا",
            "中",
            "אב",
            "👩‍💻",
            "×",
            "÷",
            "a\x1bb",
            "\t",
            "\u{202e}",
        ] {
            assert!(!row_has_single_cell_letters(unsupported));
        }
    }

    #[test]
    fn utf8_hits_and_highlights_use_painted_edges_not_byte_ordinals() {
        let mut measured_frame = frame(8);
        measured_frame.text = "AéÉñÞ\nENDé".into();
        let rows = [("AéÉñÞ", 0), ("ENDé", 10)];
        for (row, (text, at)) in measured_frame.rows.iter_mut().zip(rows) {
            row.bytes = at..at + text.len();
            row.boundaries = Some(
                text.char_indices()
                    .map(|(offset, _)| offset)
                    .chain([text.len()])
                    .enumerate()
                    .map(|(i, byte)| Boundary {
                        byte: at + byte,
                        x: px(8. + i as f32 * 7.5),
                    })
                    .collect(),
            );
        }
        // Reverse drag through the last accented cell of the bottom row.
        let end = point(px(38.), px(32.));
        let start = point(px(16.), px(14.));
        let mut selection = Selection::default();
        selection.replace_frame(measured_frame);
        selection.begins(end, true);
        selection.movement(start, false);
        selection.movement(start, true);
        assert_eq!(selection.evidence(), Some(1..15));
        let frame = selection.frame.as_mut().unwrap();
        assert_eq!(frame.rows[0].x_at(1), Some(px(15.5)));
        assert_eq!(frame.rows[0].x_at(2), None);
        assert_eq!(frame.rows[0].x_at(3), Some(px(23.)));
        assert_eq!(frame.rows[1].x_at(15), Some(px(38.)));
        frame.shown = Some(1..15);
        assert_eq!(selection.copy_bytes().as_deref(), Some("éÉñÞ\nENDé"));
    }

    #[test]
    fn azerbaijani_reverse_range_keeps_exact_byte_endpoints_and_final_cell() {
        let first = "Şəkil və ölçü";
        let last = "Ğğ İı Çç Öö Üü";
        let mut screen = frame(9);
        screen.clip.size.width = px(140.);
        screen.text = format!("{first}\n{last}").into();
        let total = screen.text.len();
        let mut row_end = px(0.);
        for (row, (text, start)) in screen
            .rows
            .iter_mut()
            .zip([(first, 0), (last, first.len() + 1)])
        {
            row.bytes = start..start + text.len();
            let bounds: Vec<_> = text
                .char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .enumerate()
                .map(|(i, byte)| Boundary {
                    byte: start + byte,
                    x: px(8. + i as f32 * 7.5),
                })
                .collect();
            row_end = bounds.last().unwrap().x;
            row.boundaries = Some(bounds);
        }
        assert_eq!(screen.rows[0].x_at(1), None);
        assert_eq!(screen.rows[1].x_at(total - 1), None);
        let mut selected = Selection::default();
        selected.replace_frame(screen);
        let a = point(row_end, px(32.));
        let b = point(px(8.), px(14.));
        selected.begins(a, true);
        selected.movement(b, false);
        selected.movement(b, true);
        assert_eq!(selected.evidence(), Some(0..total));
        selected.frame.as_mut().unwrap().shown = Some(0..total);
        assert_eq!(
            selected.copy_bytes().as_deref(),
            Some("Şəkil və ölçü\nĞğ İı Çç Öö Üü")
        );
    }

    #[test]
    fn actual_endpoint_refusal_handles_clipping_and_non_single_cell_advances() {
        let good = [
            Boundary { byte: 0, x: px(8.) },
            Boundary {
                byte: 2,
                x: px(15.5),
            },
            Boundary {
                byte: 4,
                x: px(23.),
            },
        ];
        let clip = Bounds::new(point(px(8.), px(0.)), size(px(15.), px(50.)));
        assert!(within_actual_clip(&good, clip));
        assert!(single_cell_advances(&good, px(8.), px(7.5)));
        assert!(!single_cell_advances(&good, px(6.), px(7.5)));
        assert!(!single_cell_advances(&good, px(8.), px(0.)));
        let mut wider = good;
        wider[2].x = px(30.5);
        assert!(!single_cell_advances(&wider, px(8.), px(7.5)));
        assert!(!within_actual_clip(&wider, clip));
        wider[2].x = px(f32::NAN);
        assert!(!within_actual_clip(&wider, clip));
        let mut duplicate = good;
        duplicate[1].byte = 0;
        assert!(!within_actual_clip(&duplicate, clip));
    }

    #[test]
    fn confirmed_reverse_row_range_requires_an_exact_highlight_paint() {
        let mut selection = Selection::default();
        selection.replace_frame(frame(7));
        assert_eq!(
            selection.copy_bytes().as_deref(),
            Some("RED GREEN\nBLUE CYAN")
        );
        let a = point(px(38.), px(14.));
        let b = point(px(38.), px(30.));
        selection.begins(b, true);
        selection.movement(a, false);
        assert!(selection.copy_bytes().is_none());
        selection.movement(a, true);
        assert!(selection.copy_bytes().is_none());
        let shown = selection.evidence().unwrap();
        selection.frame.as_mut().unwrap().shown = Some(shown);
        assert_eq!(selection.copy_bytes().as_deref(), Some("GREEN\nBLUE"));
    }

    #[test]
    fn unsupported_or_clipped_intent_never_falls_back_on_a_fresh_frame() {
        let mut selection = Selection::default();
        let mut initial = frame(8);
        initial.rows[1].boundaries = None;
        selection.replace_frame(initial);
        selection.begins(point(px(38.), px(30.)), true);
        assert!(selection.copy_bytes().is_none());
        selection.replace_frame(frame(9));
        assert!(selection.copy_bytes().is_none());
        let clean = point(px(16.), px(14.));
        selection.begins(clean, true);
        selection.movement(clean, true);
        assert!(selection.copy_bytes().is_some());
        selection.begins(clean, true);
        selection.movement(point(px(16.), px(65.)), false);
        assert!(selection.copy_bytes().is_none());
        selection.movement(clean, true);
        assert!(selection.copy_bytes().is_none());
    }

    #[test]
    fn equivalent_repaint_preserves_owned_range_but_new_revision_revokes() {
        let mut selection = Selection::default();
        selection.replace_frame(frame(7));
        let a = point(px(8.), px(14.));
        let b = point(px(30.5), px(14.));
        selection.begins(a, true);
        selection.movement(b, false);
        let mut repaint = frame(7);
        repaint.basis.source = selection.frame.as_ref().unwrap().basis.source.clone();
        selection.replace_frame(repaint);
        selection.movement(b, true);
        let shown = selection.evidence();
        selection.frame.as_mut().unwrap().shown = shown;
        assert_eq!(selection.copy_bytes().as_deref(), Some("RED"));
        let mut newer = frame(8);
        newer.basis.source = selection.frame.as_ref().unwrap().basis.source.clone();
        selection.replace_frame(newer);
        assert!(selection.copy_bytes().is_none());
    }

    #[test]
    fn release_without_observed_left_drag_cannot_claim_a_range() {
        let mut selection = Selection::default();
        selection.replace_frame(frame(1));
        selection.begins(point(px(8.), px(14.)), true);
        selection.movement(point(px(38.), px(14.)), true);
        assert!(selection.evidence().is_none());
        assert!(selection.copy_bytes().is_none());
    }
}
