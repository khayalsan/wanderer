//! The Type radio group edits only this SearchView's draft, independent of searches.
use super::{Kind, SearchView};
use gpui::{
    Context, Div, FocusHandle, KeyDownEvent, Role, Toggled, Window, div, prelude::*, px, rgb, rgba,
};
use std::time::{Duration, Instant};
use wanderer_gpui::search::SearchMode;

const SLIDE: Duration = Duration::from_millis(215);
const KINDS: [Kind; 3] = [Kind::Any, Kind::Files, Kind::Folders];
const CELL: f32 = 52.;
const GAP: f32 = 2.;
const INSET: f32 = 2.;
const HEIGHT: f32 = 32.;
const WIDTH: f32 = 3. * CELL + 2. * GAP + 2. * INSET + 2.;

fn index(kind: Kind) -> usize {
    match kind {
        Kind::Any => 0,
        Kind::Files => 1,
        Kind::Folders => 2,
    }
}

fn choice_at(kind: Kind, key: &str) -> Option<Kind> {
    let at = index(kind);
    match key {
        "left" | "up" => Some(KINDS[(at + KINDS.len() - 1) % KINDS.len()]),
        "right" | "down" => Some(KINDS[(at + 1) % KINDS.len()]),
        "home" => KINDS.first().copied(),
        "end" => KINDS.last().copied(),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Slide {
    from: f32,
    to: f32,
    start: Instant,
}

impl Slide {
    fn position(self, now: Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= SLIDE {
            return (self.to, false);
        }
        let t = elapsed.as_secs_f32() / SLIDE.as_secs_f32();
        let eased = 1. - (1. - t).powi(3);
        (self.from + (self.to - self.from) * eased, true)
    }
}

pub(super) struct TypeSegments {
    focus: [FocusHandle; KINDS.len()],
    reduce_motion: bool,
    slide: Option<Slide>,
}

impl TypeSegments {
    pub(super) fn new(reduce_motion: bool, cx: &mut Context<SearchView>) -> Self {
        Self {
            focus: std::array::from_fn(|_| cx.focus_handle()),
            reduce_motion,
            slide: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.slide = None;
    }

    fn position(&self, chosen: Kind, now: Instant, cx: &Context<SearchView>) -> (f32, bool) {
        if self.reduce_motion || cx.reduce_motion() {
            (index(chosen) as f32, false)
        } else {
            self.slide
                .map_or((index(chosen) as f32, false), |slide| slide.position(now))
        }
    }

    fn select(&mut self, from: Kind, to: Kind, cx: &Context<SearchView>) {
        if self.reduce_motion || cx.reduce_motion() {
            self.slide = None;
        } else {
            let start = Instant::now();
            self.slide = Some(Slide {
                from: self.position(from, start, cx).0,
                to: index(to) as f32,
                start,
            });
        }
    }
}

impl SearchView {
    fn change_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.is_some() || self.draft.mode != SearchMode::Names {
            return;
        }
        if self.draft.kind != kind {
            self.type_segments.select(self.draft.kind, kind, cx);
            self.draft.kind = kind;
            self.invalidate();
        }
        self.type_segments.focus[index(kind)].focus(window, cx);
        cx.notify();
    }

    pub(super) fn search_draft_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = event.keystroke.modifiers;
        if self.calendar.is_some() || modifiers.control || modifiers.platform || modifiers.function
        {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let names = self.draft.mode == SearchMode::Names;
        let type_focus = &self.type_segments.focus[index(self.draft.kind)];
        if modifiers.alt {
            if names && key == "t" {
                type_focus.focus(window, cx);
                cx.notify();
                return true;
            }
            return false;
        }
        if key == "tab" {
            let input = |i: usize| self.inputs[i].read(cx).focus.clone();
            let mut order = vec![input(0)];
            if names {
                order.push(type_focus.clone());
            }
            order.push(input(2));
            if self.draft.kind != Kind::Folders {
                order.extend([1, 3, 4].map(input));
            }
            if self.clear_filters_available() || self.clear_filters_focus.is_focused(window) {
                order.push(self.clear_filters_focus.clone());
            }
            if self.presets_open
                && self.submitted.is_some()
                && self.presets_loaded
                && !self.presets_busy
                && self.removing_preset.is_none()
            {
                order.push(input(5));
            }
            let result_stop = self.result_tab_stop(window);
            if let Some((_, handle)) = &result_stop {
                order.push(handle.clone());
            }
            let step = if modifiers.shift { order.len() - 1 } else { 1 };
            let next = order
                .iter()
                .position(|item| item.is_focused(window))
                .map_or(if modifiers.shift { order.len() - 1 } else { 0 }, |at| {
                    (at + step) % order.len()
                });
            if let Some((index, _)) = result_stop
                && next == order.len() - 1
            {
                self.focus_result(index, window, cx);
            } else {
                order[next].focus(window, cx);
            }
            return true;
        }
        if names
            && self
                .type_segments
                .focus
                .iter()
                .any(|focus| focus.is_focused(window))
            && let Some(kind) = choice_at(self.draft.kind, key)
        {
            self.change_kind(kind, window, cx);
            return true;
        }
        false
    }

    pub(super) fn type_selector(&self, window: &Window, cx: &Context<Self>) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let chosen = self.draft.kind;
        let (slot, moving) = self.type_segments.position(chosen, Instant::now(), cx);
        if moving {
            window.request_animation_frame();
        }
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(div().text_xs().text_color(rgb(palette.muted)).child("Type"))
            .child(
                div()
                    .id("search-type-segments")
                    .role(Role::RadioGroup)
                    .aria_label("Search types")
                    .aria_keyshortcuts("Alt+T")
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(GAP))
                    .w(px(WIDTH))
                    .h(px(HEIGHT))
                    .p(px(INSET))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(palette.control_border))
                    .bg(rgb(palette.control))
                    .child(
                        div()
                            .absolute()
                            .left(px(INSET + slot * (CELL + GAP)))
                            .top(px(INSET))
                            .w(px(CELL))
                            .h(px(HEIGHT - 2. * INSET - 2.))
                            .rounded_full()
                            .bg(rgb(palette.accent_soft)),
                    )
                    .children(KINDS.into_iter().enumerate().map(|(i, kind)| {
                        let active = chosen == kind;
                        div()
                            .id(("search-type-segment", i))
                            .role(Role::RadioButton)
                            .aria_label(kind.label())
                            .aria_toggled(if active {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                            .track_focus(&self.type_segments.focus[i])
                            .flex_shrink_0()
                            .w(px(CELL))
                            .h(px(HEIGHT - 2. * INSET - 2.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0))
                            .text_color(rgb(if active {
                                palette.accent_ink
                            } else {
                                palette.muted
                            }))
                            .when(active, |label| {
                                label.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .when(!active, |label| {
                                label.hover(|style| style.text_color(rgb(palette.ink)))
                            })
                            .focus_visible(|style| style.border_color(rgb(palette.muted)))
                            .cursor_pointer()
                            .child(kind.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.change_kind(kind, window, cx)
                            }))
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_has_exact_ends_and_retargets_from_rendered_position() {
        let start = Instant::now();
        let slide = Slide {
            from: 0.,
            to: 2.,
            start,
        };
        assert_eq!(slide.position(start), (0., true));
        assert_eq!(slide.position(start + SLIDE), (2., false));
        let mid = start + SLIDE / 2;
        let (position, moving) = slide.position(mid);
        assert!(moving && position > 0. && position < 2.);
        let reversed = Slide {
            from: position,
            to: 0.,
            start: mid,
        };
        assert_eq!(reversed.position(mid), (position, true));
        assert_eq!(reversed.position(mid + SLIDE), (0., false));
    }

    #[test]
    fn keyboard_choices_cover_all_types_without_mutating_other_filters() {
        assert_eq!(choice_at(Kind::Any, "right"), Some(Kind::Files));
        assert_eq!(choice_at(Kind::Files, "right"), Some(Kind::Folders));
        assert_eq!(choice_at(Kind::Folders, "right"), Some(Kind::Any));
        assert_eq!(choice_at(Kind::Any, "left"), Some(Kind::Folders));
        assert_eq!(choice_at(Kind::Folders, "home"), Some(Kind::Any));
        assert_eq!(choice_at(Kind::Files, "end"), Some(Kind::Folders));
        assert_eq!(choice_at(Kind::Files, "enter"), None);
    }
}
