//! Single-line native editor for the folder filter. Platform text (including
//! IME composition) comes through GPUI's input handler, not raw key strings.
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, EntityInputHandler,
    EventEmitter, FocusHandle, KeyBinding, MouseButton, Pixels, Point, ShapedLine, TextRun,
    UTF16Selection, Window, actions, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    find,
    [
        Backspace,
        Delete,
        Left,
        Right,
        ExtendLeft,
        ExtendRight,
        Start,
        End,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Dismiss,
        Done
    ]
);

pub fn bind(cx: &mut App) {
    macro_rules! key {
        ($key:literal, $action:expr) => {
            KeyBinding::new($key, $action, Some("FindInput"))
        };
    }
    cx.bind_keys([
        key!("backspace", Backspace),
        key!("delete", Delete),
        key!("left", Left),
        key!("right", Right),
        key!("shift-left", ExtendLeft),
        key!("shift-right", ExtendRight),
        key!("home", Start),
        key!("end", End),
        key!("ctrl-a", SelectAll),
        key!("ctrl-c", Copy),
        key!("ctrl-x", Cut),
        key!("ctrl-v", Paste),
        key!("escape", Dismiss),
        key!("enter", Done),
    ]);
}

pub enum FindEvent {
    Active,
    Changed(String),
    Dismiss,
    Done,
}

pub struct FindInput {
    pub focus: FocusHandle,
    label: &'static str,
    text: String,
    anchor: usize,
    caret: usize,
    marked: Option<Range<usize>>,
    strict_limit: Option<usize>,
    limit_exceeded: bool,
    #[cfg(target_os = "linux")]
    text_revision: u64,
    line: Option<(ShapedLine, Bounds<Pixels>)>,
    scroll_x: Pixels,
    dragging: bool,
}
impl EventEmitter<FindEvent> for FindInput {}

impl FindInput {
    pub fn new(text: String, cx: &mut Context<Self>) -> Self {
        Self::new_labeled(text, "Find in folder", cx)
    }

    pub fn new_labeled(text: String, label: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            label,
            anchor: text.len(),
            caret: text.len(),
            text,
            marked: None,
            strict_limit: None,
            limit_exceeded: false,
            #[cfg(target_os = "linux")]
            text_revision: 0,
            line: None,
            scroll_x: px(0.),
            dragging: false,
        }
    }

    pub fn new_selected_labeled(text: String, label: &'static str, cx: &mut Context<Self>) -> Self {
        let mut input = Self::new_labeled(text, label, cx);
        input.anchor = 0;
        input
    }

    /// A rejected edit cannot submit a still-visible valid prefix. Other
    /// FindInput users retain their original 4096-byte truncation behavior.
    pub fn new_bounded_labeled(
        text: String,
        label: &'static str,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::new_labeled(text, label, cx);
        input.strict_limit = Some(limit);
        input
    }

    pub fn submission(&self) -> Option<&str> {
        (self.marked.is_none() && !self.limit_exceeded).then_some(self.text.as_str())
    }

    pub fn limit_exceeded(&self) -> bool {
        self.limit_exceeded
    }

    pub fn set_label(&mut self, label: &'static str, cx: &mut Context<Self>) {
        self.label = label;
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn advance_text_revision(&mut self) {
        self.text_revision = self.text_revision.checked_add(1).expect("Find revisions exhausted");
    }

    /// Check the exact committed pane query, not a transient composition.
    #[cfg(target_os = "linux")]
    pub(super) fn inline_clear_revision(&self, committed: &str) -> Option<u64> {
        (!committed.is_empty() && self.submission() == Some(committed))
            .then_some(self.text_revision)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn clear_inline_value(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.replace_value(String::new(), cx);
        window.notify_text_input_changed(&self.focus);
    }

    pub fn replace_value(&mut self, value: String, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        self.advance_text_revision();
        self.text = value;
        self.anchor = self.text.len();
        self.caret = self.anchor;
        self.marked = None;
        self.limit_exceeded = self
            .strict_limit
            .is_some_and(|limit| self.text.len() > limit);
        self.scroll_x = px(0.);
        self.line = None;
        cx.notify();
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn select(&mut self, caret: usize, extend: bool, window: &Window, cx: &mut Context<Self>) {
        self.caret = caret;
        if !extend {
            self.anchor = caret;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn adjacent(&self, right: bool) -> usize {
        let mut indices = self.text.grapheme_indices(true).map(|(index, _)| index);
        if right {
            indices
                .find(|&index| index > self.caret)
                .unwrap_or(self.text.len())
        } else {
            indices.rev().find(|&index| index < self.caret).unwrap_or(0)
        }
    }

    fn move_caret(&mut self, right: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let range = self.selection();
        let caret = if extend || range.is_empty() {
            self.adjacent(right)
        } else if right {
            range.end
        } else {
            range.start
        };
        self.select(caret, extend, window, cx);
    }

    fn remove(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        if self.selection().is_empty() {
            self.anchor = self.adjacent(forward);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn publish(&mut self, window: &Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        self.advance_text_revision();
        window.notify_text_input_changed(&self.focus);
        if self.marked.is_none() {
            cx.emit(FindEvent::Changed(self.text.clone()));
        }
        cx.notify();
    }

    fn change(&mut self, range: Option<Range<usize>>, text: &str) -> Option<Range<usize>> {
        let range = range
            .map(|range| from_utf16(&self.text, range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let kept = self.text.len() - range.len();
        self.limit_exceeded = self
            .strict_limit
            .is_some_and(|limit| kept.saturating_add(text.len()) > limit);
        if self.limit_exceeded {
            return None;
        }
        let room = self.strict_limit.unwrap_or(4096).saturating_sub(kept);
        let mut single_line = String::new();
        for ch in text
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
        {
            if single_line.len() + ch.len_utf8() > room {
                break;
            }
            single_line.push(ch);
        }
        self.text.replace_range(range.clone(), &single_line);
        let inserted = range.start..range.start + single_line.len();
        self.caret = inserted.end;
        self.anchor = self.caret;
        Some(inserted)
    }
}

fn to_utf16(text: &str, byte: usize) -> usize {
    text[..byte].encode_utf16().count()
}

fn from_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let boundary = |wanted| {
        let mut n = 0;
        for (byte, ch) in text.char_indices() {
            if n + ch.len_utf16() > wanted {
                return byte;
            }
            n += ch.len_utf16();
        }
        text.len()
    };
    let start = boundary(range.start);
    start..boundary(range.end).max(start)
}

impl EntityInputHandler for FindInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = from_utf16(&self.text, range);
        *actual = Some(to_utf16(&self.text, range.start)..to_utf16(&self.text, range.end));
        Some(self.text[range].into())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.selection();
        Some(UTF16Selection {
            range: to_utf16(&self.text, range.start)..to_utf16(&self.text, range.end),
            reversed: self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|r| to_utf16(&self.text, r.start)..to_utf16(&self.text, r.end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.take().is_some() {
            self.publish(window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(range, text);
        self.marked = None;
        self.publish(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(inserted) = self.change(range, text) else {
            self.publish(window, cx);
            return;
        };
        if let Some(selection) = selection {
            let selection = from_utf16(&self.text[inserted.clone()], selection);
            self.anchor = inserted.start + selection.start;
            self.caret = inserted.start + selection.end;
        }
        self.marked = (!inserted.is_empty()).then_some(inserted);
        self.publish(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, bounds) = self.line.as_ref()?;
        if line.text.as_ref() != self.text {
            return None;
        }
        let range = from_utf16(&self.text, range);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (line, bounds) = self.line.as_ref()?;
        (line.text.as_ref() == self.text).then(|| {
            to_utf16(
                &self.text,
                line.closest_index_for_x(position.x - bounds.left()),
            )
        })
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = from_utf16(&self.text, range);
        self.anchor = range.start;
        self.select(range.end, true, window, cx);
    }
}

impl Render for FindInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let palette = crate::workspace_palette::get(cx);
        let focused = self.focus.is_focused(window);
        let display: gpui::SharedString = if self.text.is_empty() {
            self.label.into()
        } else {
            self.text.clone().into()
        };
        let color = rgb(if self.text.is_empty() {
            palette.muted
        } else {
            palette.ink
        });
        div()
            .w_full()
            .min_w_0()
            .h(px(32.))
            .px_2()
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded_md()
            .bg(rgb(palette.control))
            .border_1()
            .border_color(rgb(if focused {
                palette.focus
            } else {
                palette.control_border
            }))
            .id("folder-find-input")
            .role(gpui::Role::TextInput)
            .aria_label(self.label)
            .aria_value(self.text.clone())
            .key_context("FindInput")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus.focus(window, cx);
                    this.dragging = event.click_count == 1;
                    cx.emit(FindEvent::Active);
                    let index = this
                        .line
                        .as_ref()
                        .filter(|(line, _)| line.text.as_ref() == this.text)
                        .map_or(this.text.len(), |(line, bounds)| {
                            line.closest_index_for_x(event.position.x - bounds.left())
                        });
                    if event.click_count > 1 {
                        this.anchor = 0;
                        this.select(this.text.len(), true, window, cx);
                    } else {
                        this.select(index, event.modifiers.shift, window, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                    if this.dragging
                        && event.pressed_button == Some(MouseButton::Left)
                        && let Some((line, bounds)) = this.line.as_ref()
                        && line.text.as_ref() == this.text
                    {
                        this.select(
                            line.closest_index_for_x(event.position.x - bounds.left()),
                            true,
                            window,
                            cx,
                        );
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &Left, w, cx| this.move_caret(false, false, w, cx)))
            .on_action(cx.listener(|this, _: &Right, w, cx| this.move_caret(true, false, w, cx)))
            .on_action(
                cx.listener(|this, _: &ExtendLeft, w, cx| this.move_caret(false, true, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ExtendRight, w, cx| this.move_caret(true, true, w, cx)),
            )
            .on_action(cx.listener(|this, _: &Start, w, cx| this.select(0, false, w, cx)))
            .on_action(
                cx.listener(|this, _: &End, w, cx| this.select(this.text.len(), false, w, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectAll, w, cx| {
                this.anchor = 0;
                this.select(this.text.len(), true, w, cx);
            }))
            .on_action(cx.listener(|this, _: &Backspace, w, cx| this.remove(false, w, cx)))
            .on_action(cx.listener(|this, _: &Delete, w, cx| this.remove(true, w, cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                let range = this.selection();
                if !range.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.text[range].to_owned()));
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, w, cx| {
                let range = this.selection();
                if !range.is_empty() && this.marked.is_none() {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.text[range].to_owned()));
                    this.replace_text_in_range(None, "", w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, w, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.replace_text_in_range(None, &text, w, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(FindEvent::Dismiss)))
            .on_action(cx.listener(|this, _: &Done, w, cx| {
                if this.marked.is_some() {
                    this.unmark_text(w, cx);
                } else {
                    cx.emit(FindEvent::Done);
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let input = entity.read(cx);
                        let caret = input.caret;
                        let selection = input.selection();
                        let marked = input.marked.clone();
                        let mut offset = input.scroll_x;
                        let focus = input.focus.clone();
                        let font = window.text_style();
                        let height = window.line_height();
                        let run = TextRun {
                            len: display.len(),
                            font: font.font(),
                            color: color.into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(
                            display,
                            font.font_size.to_pixels(window.rem_size()),
                            &[run],
                            None,
                        );
                        let at = line.x_for_index(caret);
                        let limit = (bounds.size.width - px(2.)).max(px(1.));
                        if at < offset {
                            offset = at;
                        }
                        if at > offset + limit {
                            offset = at - limit;
                        }
                        offset = offset.min((line.width - limit).max(px(0.)));
                        let origin = point(bounds.left() - offset, bounds.top());
                        let range_bounds = |range: Range<usize>| {
                            let a = line.x_for_index(range.start);
                            let b = line.x_for_index(range.end);
                            Bounds::new(
                                point(origin.x + a.min(b), origin.y),
                                size((a - b).abs(), height),
                            )
                        };
                        if focused {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity.clone()),
                                cx,
                            );
                            if !selection.is_empty() {
                                window.paint_quad(fill(
                                    range_bounds(selection.clone()),
                                    rgb(palette.accent_soft),
                                ));
                            }
                            if let Some(mark) = marked {
                                let underline = range_bounds(mark);
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(underline.left(), underline.bottom() - px(1.)),
                                        size(underline.size.width, px(1.)),
                                    ),
                                    rgb(palette.accent),
                                ));
                            }
                        }
                        let _ = line.paint(origin, height, gpui::TextAlign::Left, None, window, cx);
                        if focused && selection.is_empty() {
                            window.paint_quad(fill(
                                Bounds::new(point(origin.x + at, origin.y), size(px(1.), height)),
                                rgb(palette.accent),
                            ));
                        }
                        entity.update(cx, |input, _| {
                            input.scroll_x = offset;
                            input.line =
                                Some((line, Bounds::new(origin, size(bounds.size.width, height))));
                        });
                    },
                )
                .w_full()
                .h(window.line_height()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_ranges_do_not_split_a_surrogate_pair() {
        assert_eq!(from_utf16("A🗂é", 1..3), 1..5);
        assert_eq!(from_utf16("A🗂é", 2..3), 1..5);
        assert_eq!(from_utf16("A🗂é", 99..100), 7..7);
        assert_eq!(to_utf16("A🗂é", 5), 3);
    }
}
