//! Private no-XIM XKB driver: the marked title is only an indication of
//! composition, not an editable projection or authority to save.
use super::*;
use gpui::{ElementInputHandler, EntityInputHandler, Pixels, UTF16Selection};
use std::ops::Range;

pub(super) fn configure(
    mut surface: DraftSurface,
    scenario: Scenario,
    window: &mut Window,
    cx: &mut Context<DraftView>,
) -> (DraftSurface, Option<[Subscription; 2]>) {
    if scenario != Scenario::XkbReview {
        return (surface, None);
    }
    surface.use_dev_committed_input();
    let blur = cx.on_blur(surface.focus_handle(), window, |view, _, cx| {
        cancel(view, cx)
    });
    let activation = cx.observe_window_activation(window, |view: &mut DraftView, window, cx| {
        if !window.is_window_active() {
            cancel(view, cx);
        }
    });
    (surface, Some([blur, activation]))
}

fn cancel(view: &mut DraftView, cx: &mut Context<DraftView>) {
    let was_marked = view.surface.dev_input_is_marked();
    view.surface.dev_cancel_input();
    if was_marked {
        println!("XKB_MARK_CANCEL epoch={}", view.epoch);
        cx.notify();
    }
}

pub(super) fn register(
    view: &mut DraftView,
    region: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<DraftView>,
) {
    if view.editor_active(window) && view.surface.has_painted() {
        window.handle_input(
            view.surface.focus_handle(),
            ElementInputHandler::new(region, cx.entity()),
            cx,
        );
    }
}

impl DraftView {
    fn editor_active(&self, window: &Window) -> bool {
        self.surface.dev_input_status().is_some()
            && !self.closed
            && self.pending.is_none()
            && !self
                .typed
                .as_ref()
                .is_some_and(typed_review::Form::has_review)
            && self.surface.activity(window)
            && self.surface.supported_document()
    }

    fn logical_query_allowed(&self, window: &Window) -> bool {
        self.editor_active(window) && !self.surface.dev_input_is_marked()
    }
}

impl EntityInputHandler for DraftView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *adjusted = None;
        if !self.logical_query_allowed(window) {
            return None;
        }
        let valid = self.surface.current_range(range.clone())?;
        let body = self.surface.draft().text().get(valid)?;
        *adjusted = Some(range);
        Some(body.into())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if !self.logical_query_allowed(window) {
            return None;
        }
        let draft = self.surface.draft();
        let selection = draft.selection();
        let range = selection.range();
        Some(UTF16Selection {
            range: draft.byte_to_utf16(range.start).ok()?..draft.byte_to_utf16(range.end).ok()?,
            reversed: selection.reversed(),
        })
    }

    fn marked_text_range(
        &self,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.editor_active(window)
            .then(|| self.surface.dev_marked_utf16())
            .flatten()
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cancel(self, cx);
    }

    fn paste(&mut self, _: gpui::ClipboardItem, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editor_active(window) {
            return;
        }
        if range.is_some() {
            // This restricted X11 fixture's explicit replacement is only the
            // native marked-delete cleanup, never a document deletion.
            if text.is_empty() && range == self.surface.dev_marked_utf16() {
                cancel(self, cx);
            } else {
                self.surface.dev_refuse_input();
                cx.notify();
            }
            return;
        }
        self.surface.dev_insert_commit(text, window, cx);
        println!(
            "XKB_INSERT epoch={} result={:?}",
            self.epoch,
            self.surface.dev_input_status()
        );
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editor_active(window) {
            return;
        }
        if range.is_none() && selection.is_none() {
            self.surface.dev_mark(text, window, cx);
            println!(
                "XKB_MARK epoch={} result={:?}",
                self.epoch,
                self.surface.dev_input_status()
            );
        } else {
            self.surface.dev_refuse_input();
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if !self.logical_query_allowed(window) {
            return None;
        }
        self.surface
            .bounds_for_byte(self.surface.current_range(range)?.start)
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.logical_query_allowed(window) {
            return None;
        }
        self.surface
            .draft()
            .byte_to_utf16(self.surface.at_point(point)?)
            .ok()
    }

    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        self.editor_active(window)
    }
}
