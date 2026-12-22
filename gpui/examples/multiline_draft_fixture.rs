//! Disposable native fixture only. No paths, clipboard, save, or IME commits.
use gpui::{
    App, Bounds, ContentMask, Context, CursorStyle, ElementInputHandler, EntityInputHandler,
    FocusHandle, FontFeatures, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    Point, ScrollEvent, ShapedLine, TextAlign, TextRun, TitlebarOptions, UTF16Selection, Window,
    WindowBounds, WindowOptions, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::{ops::Range, sync::Arc};
use wanderer_gpui::text_draft_buffer::{LineBreak, LineMap, LineViewport, Motion, TextDraft};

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

struct DraftFixture {
    draft: TextDraft,
    map: LineMap,
    view: Option<LineViewport>,
    frame: Option<Painted>,
    focus: FocusHandle,
    outside: FocusHandle,
    drag: bool,
    reveal: bool,
    y: f64,
    x: Pixels,
    preferred_x: Option<Pixels>,
    title: String,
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

impl DraftFixture {
    fn new(cx: &mut Context<Self>, unsupported: bool) -> Self {
        let mut text = if unsupported {
            "\u{feff}Readonly layout: אבג\r\nThis row does not authorize edits.\n".to_owned()
        } else {
            format!(
                "\u{feff}Wide WWW narrow iii café {}\r\nabc\nsecond é row\r",
                "M wide i small ".repeat(11)
            )
        };
        for n in 4..=30 {
            text.push_str(&format!("Fixture row {n:02}: exact draft bytes\n"));
        }
        text.push_str("Last line has no newline");
        let draft = TextDraft::new(text).expect("bounded synthetic text");
        let map = draft.line_map();
        Self {
            draft,
            map,
            view: None,
            frame: None,
            focus: cx.focus_handle(),
            outside: cx.focus_handle(),
            drag: false,
            reveal: true,
            x: px(0.),
            y: 0.0,
            preferred_x: None,
            title: String::new(),
        }
    }

    fn supported_document(&self) -> bool {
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

    fn activity(&self, window: &Window) -> bool {
        self.focus.is_focused(window) && window.is_window_active()
    }

    fn current_range(&self, range: Range<usize>) -> Option<Range<usize>> {
        if !self.map.is_current(&self.draft) || range.start > range.end {
            return None;
        }
        Some(
            self.draft.utf16_to_byte(range.start).ok()?
                ..self.draft.utf16_to_byte(range.end).ok()?,
        )
    }

    fn at_point(&self, p: Point<Pixels>) -> Option<usize> {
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

    fn relocate(&mut self, byte: usize, extend: bool, window: &Window, cx: &mut Context<Self>) {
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

    fn after_edit(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.map = self.draft.line_map();
        self.frame = None;
        self.view = None;
        self.reveal = true;
        self.preferred_x = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn vertical_move(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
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

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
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

    fn scroll(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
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

    fn paint(&mut self, region: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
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
            return;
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
        if active && live {
            window.handle_input(
                &self.focus,
                ElementInputHandler::new(region, cx.entity()),
                cx,
            );
        }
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
        // Synthetic fixture only: observable facts for native tests, no text
        // or external filenames in the window title.
        let stamp = self.draft.exact_bytes().iter().fold(0_u64, |sum, &byte| {
            sum.wrapping_mul(131).wrapping_add(u64::from(byte))
        });
        let title = format!(
            "Multiline draft fixture | {} | {} | caret={} sel={}..{} x={} y={} bom={} stamp={stamp:016x}",
            if live { "editable" } else { "read-only" },
            if active { "focused" } else { "blurred" },
            selection.caret(),
            range.start,
            range.end,
            f32::from(self.x).round(),
            self.y.round(),
            self.draft.has_initial_bom()
        );
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }
}

impl EntityInputHandler for DraftFixture {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *actual = None;
        if !self.activity(window) || self.frame.is_none() {
            return None;
        }
        let bytes = self.current_range(range.clone())?;
        let text = self.draft.text().get(bytes)?;
        *actual = Some(range);
        Some(text.to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if !self.activity(window) || self.frame.is_none() {
            return None;
        }
        let selection = self.draft.selection();
        let range = selection.range();
        Some(UTF16Selection {
            range: self.draft.byte_to_utf16(range.start).ok()?
                ..self.draft.byte_to_utf16(range.end).ok()?,
            reversed: selection.reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn paste(&mut self, _: gpui::ClipboardItem, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if !self.activity(window) {
            return None;
        }
        let bytes = self.current_range(range)?;
        let byte = if self.draft.selection().range() == bytes {
            self.draft.selection().caret()
        } else {
            bytes.start
        };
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

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.activity(window) {
            return None;
        }
        self.draft.byte_to_utf16(self.at_point(point)?).ok()
    }

    fn text_length_utf16(&mut self, window: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        (self.activity(window) && self.frame.is_some())
            .then(|| self.draft.text().encode_utf16().count())
    }
}

impl Render for DraftFixture {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        div()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(0x111823))
            .text_color(rgb(0xdbe5f4))
            .child(
                div()
                    .id("outside-fixture")
                    .track_focus(&self.outside)
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.outside.focus(window, cx);
                        this.drag = false;
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "tab" {
                            this.focus.focus(window, cx);
                            this.reveal = true;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .child("Native multiline draft fixture · no files or clipboard"),
            )
            .child(
                div()
                    .id("editor-fixture")
                    .role(gpui::Role::TextInput)
                    .aria_label("Synthetic multiline draft")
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
                        cx.listener(|this, e: &MouseDownEvent, window, cx| {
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
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                        if this.drag
                            && e.pressed_button == Some(MouseButton::Left)
                            && let Some(byte) = this.at_point(e.position)
                        {
                            this.relocate(byte, true, window, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = false),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = false),
                    )
                    .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| this.scroll(e, cx)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "tab" {
                            this.outside.focus(window, cx);
                            this.drag = false;
                            cx.stop_propagation();
                            cx.notify();
                        } else if this.key(event, window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |region, _, window, cx| {
                                entity.update(cx, |view, cx| view.paint(region, window, cx));
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(div().h(px(26.)).text_sm().text_color(rgb(0xa9b8cf)).child(
                if self.supported_document() {
                    "Plain key input · click or drag to select · Shift+wheel scrolls sideways"
                } else {
                    "Read only: this fixture contains a layout the prototype cannot edit."
                },
            ))
    }
}

fn main() {
    let unsupported = std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--unsupported");
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(target_os = "linux")]
        if cx.compositor_name() != "X11" {
            cx.quit();
            return;
        }
        let bounds = Bounds::centered(None, size(px(660.), px(435.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Multiline draft fixture".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let fixture = DraftFixture::new(cx, unsupported);
                    fixture.focus.focus(window, cx);
                    fixture
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
