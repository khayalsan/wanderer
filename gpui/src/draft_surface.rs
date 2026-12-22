//! Reusable bounded native draft surface. No source paths, file or clipboard I/O,
//! IME commit registration, or window title handling.
use crate::text_draft_buffer::{LineBreak, LineMap, LineViewport, Motion, TextDraft};
use gpui::{
    Bounds, ContentMask, Context, CursorStyle, Div, FocusHandle, FontFeatures, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, ShapedLine, Stateful,
    TextAlign, TextRun, Window, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::{ops::Range, sync::Arc};

const ROW: f64 = 26.0;
const FONT: f32 = 17.0;
const MAX_SHAPE_BYTES: usize = 4096;

struct Row {
    index: usize,
    line: ShapedLine,
    precise: bool,
    y: Pixels,
}

struct Painted {
    region: Bounds<Pixels>,
    scroll_x: Pixels,
    max_x: Pixels,
    rows: Vec<Row>,
}

pub struct DraftSurface {
    draft: TextDraft,
    map: LineMap,
    view: Option<LineViewport>,
    frame: Option<Painted>,
    focus: FocusHandle,
    drag: bool,
    reveal: bool,
    y: f64,
    x: Pixels,
    preferred_x: Option<Pixels>,
    #[cfg(feature = "dev-xkb-ingress")]
    committed_input: Option<xkb_ingress::Ingress>,
}

fn supported(ch: char) -> bool {
    ch == ' ' || ch.is_ascii_graphic() || matches!(ch, 'é' | 'É')
}

fn shape_text(text: &str, window: &mut Window) -> ShapedLine {
    let mut font = window.text_style().font();
    font.features = FontFeatures(Arc::new(vec![
        ("liga".into(), 0),
        ("clig".into(), 0),
        ("calt".into(), 0),
    ]));
    window.text_system().shape_line(
        text.to_owned().into(),
        px(FONT),
        &[TextRun {
            len: text.len(),
            font,
            color: rgb(0xdbe5f4).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    )
}

fn precise_clusters(line: &ShapedLine, text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    if !text.chars().all(supported) {
        return false;
    }
    let glyphs = || line.runs.iter().flat_map(|run| run.glyphs.iter());
    let mut order: Vec<_> = glyphs().map(|glyph| glyph.index).collect();
    if !order.is_sorted() {
        return false;
    }
    order.dedup();
    order
        .into_iter()
        .eq(text.char_indices().map(|(byte, _)| byte))
        && glyphs().map(|glyph| glyph.position.x).is_sorted()
}

pub type SurfaceMember<V> = fn(&mut V) -> &mut DraftSurface;
pub type SurfacePainted<V> = fn(&mut V, Bounds<Pixels>, &mut Window, &mut Context<V>);

impl DraftSurface {
    pub fn new(draft: TextDraft, focus: FocusHandle) -> Self {
        let map = draft.line_map();
        Self {
            draft,
            map,
            view: None,
            frame: None,
            focus,
            drag: false,
            reveal: true,
            x: px(0.),
            y: 0.0,
            preferred_x: None,
            #[cfg(feature = "dev-xkb-ingress")]
            committed_input: None,
        }
    }

    pub fn draft(&self) -> &TextDraft {
        &self.draft
    }
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }
    pub fn scroll_offsets(&self) -> (Pixels, f64) {
        (self.x, self.y)
    }
    pub fn has_painted(&self) -> bool {
        self.frame.is_some()
    }
    pub fn request_reveal(&mut self) {
        self.reveal = true;
    }
    pub fn cancel_drag(&mut self) {
        self.drag = false;
    }

    pub fn bounds_for_byte(&self, byte: usize) -> Option<Bounds<Pixels>> {
        let (index, local) = self.map.caret_line(&self.draft, byte)?;
        let frame = self.frame.as_ref()?;
        let row = frame
            .rows
            .iter()
            .find(|row| row.index == index && row.precise)?;
        let p = point(
            frame.region.left() - frame.scroll_x + row.line.x_for_index(local),
            row.y,
        );
        let top = p.y.max(frame.region.top());
        let bottom = (p.y + px(ROW as f32)).min(frame.region.bottom());
        (p.x >= frame.region.left() && p.x < frame.region.right() && bottom > top)
            .then(|| Bounds::new(point(p.x, top), size(px(2.), bottom - top)))
    }

    pub fn supported_document(&self) -> bool {
        self.draft
            .text()
            .chars()
            .all(|ch| supported(ch) || matches!(ch, '\r' | '\n'))
            && (0..self.map.line_count()).all(|i| {
                self.map
                    .line(i)
                    .is_some_and(|span| span.content.len() <= MAX_SHAPE_BYTES)
            })
    }

    pub fn activity(&self, window: &Window) -> bool {
        self.focus.is_focused(window) && window.is_window_active()
    }

    pub fn current_range(&self, range: Range<usize>) -> Option<Range<usize>> {
        if !self.map.is_current(&self.draft) || range.start > range.end {
            return None;
        }
        Some(
            self.draft.utf16_to_byte(range.start).ok()?
                ..self.draft.utf16_to_byte(range.end).ok()?,
        )
    }

    pub fn at_point(&self, p: Point<Pixels>) -> Option<usize> {
        let frame = self.frame.as_ref()?;
        if !frame.region.contains(&p) {
            return None;
        }
        let row = self
            .view
            .as_ref()?
            .line_for_y(&self.map, f64::from(f32::from(p.y - frame.region.top())))
            .ok()??;
        let row = frame
            .rows
            .iter()
            .find(|shown| shown.index == row && shown.precise)?;
        let x = p.x - frame.region.left() + frame.scroll_x;
        self.map
            .caret_from_shaped_byte(&self.draft, row.index, row.line.closest_index_for_x(x))
    }

    fn relocate<V: 'static>(
        &mut self,
        byte: usize,
        extend: bool,
        window: &Window,
        cx: &mut Context<V>,
    ) {
        let anchor = if extend {
            self.draft.selection().anchor()
        } else {
            byte
        };
        if self.draft.select(anchor, byte).is_ok() {
            self.reveal = true;
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }

    fn after_edit<V: 'static>(&mut self, window: &Window, cx: &mut Context<V>) {
        self.map = self.draft.line_map();
        self.frame = None;
        self.view = None;
        self.reveal = true;
        self.preferred_x = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn vertical_move<V: 'static>(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let Some((row, byte)) = self
            .map
            .caret_line(&self.draft, self.draft.selection().caret())
        else {
            return;
        };
        let target = if down {
            row.checked_add(1)
        } else {
            row.checked_sub(1)
        };
        let Some(target) = target.filter(|&index| index < self.map.line_count()) else {
            return;
        };
        let Some(current_text) = self.map.line_text(&self.draft, row) else {
            return;
        };
        let Some(target_text) = self.map.line_text(&self.draft, target) else {
            return;
        };
        if current_text.len().max(target_text.len()) > MAX_SHAPE_BYTES {
            return;
        }
        let current = shape_text(current_text, window);
        let next = shape_text(target_text, window);
        if !precise_clusters(&current, current_text) || !precise_clusters(&next, target_text) {
            return;
        }
        let x = self
            .preferred_x
            .unwrap_or_else(|| current.x_for_index(byte));
        if let Some(offset) =
            self.map
                .caret_from_shaped_byte(&self.draft, target, next.closest_index_for_x(x))
        {
            self.preferred_x = Some(x);
            self.relocate(offset, extend, window, cx);
        }
    }

    fn key<V: 'static>(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        if !self.activity(window) || !self.supported_document() {
            return false;
        }
        // Require the current row to expose exact monotone shaped boundaries;
        // no typing/editing from an invalid rendered geometry or cluster.
        let mut safe_row = |point: usize| {
            let Some((row, _)) = self.map.caret_line(&self.draft, point) else {
                return false;
            };
            let Some(text) = self.map.line_text(&self.draft, row) else {
                return false;
            };
            text.len() <= MAX_SHAPE_BYTES && precise_clusters(&shape_text(text, window), text)
        };
        let selected = self.draft.selection();
        if !safe_row(selected.anchor()) || !safe_row(selected.caret()) {
            return false;
        }
        let key = &event.keystroke;
        let m = key.modifiers;
        if m.alt || m.platform {
            return false;
        }
        let motion = match key.key.as_str() {
            "left" if !m.control => Some(Motion::PreviousScalar),
            "right" if !m.control => Some(Motion::NextScalar),
            "home" if m.control => Some(Motion::DocumentStart),
            "end" if m.control => Some(Motion::DocumentEnd),
            "home" => Some(Motion::LineStart),
            "end" => Some(Motion::LineEnd),
            _ => None,
        };
        if let Some(motion) = motion {
            self.draft.move_caret(motion, m.shift);
            self.preferred_x = None;
            self.reveal = true;
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
            return true;
        }
        match key.key.as_str() {
            "up" | "down" if !m.control => {
                self.vertical_move(key.key == "down", m.shift, window, cx)
            }
            "backspace" if !m.control => {
                if self.draft.delete_backward().is_ok() {
                    self.after_edit(window, cx);
                }
            }
            "delete" if !m.control => {
                if self.draft.delete_forward().is_ok() {
                    self.after_edit(window, cx);
                }
            }
            "enter" if !m.control => {
                let kind = self
                    .map
                    .caret_line(&self.draft, selected.caret())
                    .and_then(|(row, _)| self.map.line(row)?.ending)
                    .unwrap_or(LineBreak::Lf);
                if self.draft.insert_line_break(kind).is_ok() {
                    self.after_edit(window, cx);
                }
            }
            "a" if m.control => {
                self.draft.select_all();
                self.preferred_x = None;
                window.notify_text_selection_changed(&self.focus);
                cx.notify();
            }
            "z" if m.control => {
                let changed = if m.shift {
                    self.draft.redo()
                } else {
                    self.draft.undo()
                };
                if changed {
                    self.after_edit(window, cx);
                }
            }
            _ if !m.control => {
                #[cfg(feature = "dev-xkb-ingress")]
                if self.committed_input.is_some() {
                    return false;
                }
                let Some(text) = key.key_char.as_deref() else {
                    return false;
                };
                // This standalone prototype deliberately accepts basic key
                // events, not platform replacements/marked/paste callbacks.
                if text.chars().count() != 1 || !text.chars().all(supported) {
                    return false;
                }
                if self.draft.insert(text).is_ok() {
                    self.after_edit(window, cx);
                }
            }
            _ => return false,
        }
        true
    }

    fn scroll<V: 'static>(&mut self, e: &ScrollEvent, cx: &mut Context<V>) {
        let Some(view) = &mut self.view else {
            return;
        };
        let Some(frame) = &self.frame else {
            return;
        };
        let delta = e.delta.pixel_delta(px(ROW as f32));
        if e.modifiers.shift {
            self.x = (self.x - delta.y - delta.x).clamp(px(0.), frame.max_x);
        } else {
            self.x = (self.x - delta.x).clamp(px(0.), frame.max_x);
            if view
                .scroll_to(&self.map, self.y - f64::from(f32::from(delta.y)))
                .is_ok()
            {
                self.y = view.offset();
            }
        }
        self.frame = None;
        self.reveal = false;
        cx.notify();
    }

    fn paint<V: 'static>(
        &mut self,
        region: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let h = f64::from(f32::from(region.size.height));
        let active = self.activity(window);
        let selection = self.draft.selection();
        let range = selection.range();
        let caret = self.map.caret_line(&self.draft, selection.caret());
        let sticky = if self.reveal && active {
            caret.map(|(row, _)| row)
        } else {
            None
        };
        let Ok(view) = self.map.viewport(ROW, h, self.y, sticky) else {
            return false;
        };
        self.y = view.offset();
        let mut widest = px(0.);
        let mut rows = Vec::new();
        for index in view.visible_rows(&self.map).unwrap_or_default() {
            let Some(text) = self.map.line_text(&self.draft, index) else {
                continue;
            };
            let clipped = text.len() > MAX_SHAPE_BYTES;
            let display = if clipped {
                "[Long line: display only]"
            } else {
                text
            };
            let line = shape_text(display, window);
            let precise = !clipped && precise_clusters(&line, display);
            let Ok(top) = view.y_for_line(&self.map, index) else {
                continue;
            };
            widest = widest.max(line.width());
            rows.push(Row {
                index,
                line,
                precise,
                y: region.top() + px(top as f32),
            });
        }
        let right = (region.size.width - px(3.)).max(px(0.));
        let max_x = (widest - right).max(px(0.));
        if self.reveal
            && let Some((row, byte)) = caret
            && let Some(line) = rows
                .iter()
                .find(|shown| shown.index == row && shown.precise)
        {
            let at = line.line.x_for_index(byte);
            if at < self.x {
                self.x = at;
            }
            if at > self.x + right {
                self.x = at - right;
            }
        }
        self.x = self.x.clamp(px(0.), max_x);
        let left = region.left() - self.x;
        let live = self.supported_document();
        window.with_content_mask(Some(ContentMask { bounds: region }), |window| {
            for row in &rows {
                if let Some(span) = self.map.line(row.index) {
                    let start = range.start.max(span.content.start);
                    let end = range.end.min(span.content.end);
                    let break_selected = !span.terminator.is_empty()
                        && range.start < span.terminator.end
                        && range.end >= span.terminator.end;
                    if active && row.precise && (start < end || break_selected) {
                        let startx = row
                            .line
                            .x_for_index(start.min(span.content.end) - span.content.start);
                        let endx = row.line.x_for_index(end.saturating_sub(span.content.start))
                            + if break_selected { px(6.) } else { px(0.) };
                        window.paint_quad(fill(
                            Bounds::new(
                                point(left + startx, row.y),
                                size(endx - startx, px(ROW as f32)),
                            ),
                            rgb(0x334d72),
                        ));
                    }
                }
                let _ = row.line.paint(
                    point(left, row.y),
                    px(ROW as f32),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                if active
                    && live
                    && row.precise
                    && let Some((index, byte)) = caret
                    && row.index == index
                {
                    let x = row.line.x_for_index(byte);
                    window.paint_quad(fill(
                        Bounds::new(point(left + x, row.y + px(2.)), size(px(2.), px(22.))),
                        rgb(0x8fbfff),
                    ));
                }
            }
        });
        self.frame = Some(Painted {
            region,
            scroll_x: self.x,
            max_x,
            rows,
        });
        self.view = Some(view);
        self.reveal = false;
        true
    }
    pub fn element<V: 'static>(
        &self,
        cx: &mut Context<V>,
        access: SurfaceMember<V>,
        id: &'static str,
        label: &'static str,
        after_paint: Option<SurfacePainted<V>>,
    ) -> Stateful<Div> {
        let entity = cx.entity();
        div()
            .id(id)
            .role(gpui::Role::TextInput)
            .aria_label(label)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(0x344258))
            .rounded_md()
            .bg(rgb(0x1b2534))
            .p_3()
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host, e: &MouseDownEvent, window, cx| {
                    let this = access(host);
                    this.focus.focus(window, cx);
                    this.preferred_x = None;
                    if let Some(byte) = this.at_point(e.position) {
                        this.drag = true;
                        this.relocate(byte, e.modifiers.shift, window, cx);
                    } else {
                        this.drag = false;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |host, e: &MouseMoveEvent, window, cx| {
                let this = access(host);
                if this.drag
                    && e.pressed_button == Some(MouseButton::Left)
                    && let Some(byte) = this.at_point(e.position)
                {
                    this.relocate(byte, true, window, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |host, _, _, _| access(host).drag = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |host, _, _, _| access(host).drag = false),
            )
            .on_scroll(cx.listener(move |host, e: &ScrollEvent, _, cx| access(host).scroll(e, cx)))
            .on_key_down(cx.listener(move |host, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "tab" && access(host).key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |region, _, window, cx| {
                        entity.update(cx, |host, cx| {
                            let painted = access(host).paint(region, window, cx);
                            if painted && let Some(hook) = after_paint {
                                hook(host, region, window, cx);
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(all(test, target_os = "linux"))]
mod grapheme_vault;

#[cfg(feature = "dev-xkb-ingress")]
mod xkb_ingress;
