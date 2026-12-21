use super::{Browser, button, file_icon};
use gpui::{
    Bounds, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Window, canvas, div, prelude::*, px, rgb,
};
use std::{cell::Cell, rc::Rc, time::Instant};
use wanderer_gpui::{
    navigation::Kind,
    panes::PaneId,
    reorder::{GAP, Slot},
};

impl Browser {
    pub fn tab_slots(&self) -> Vec<Slot> {
        self.state
            .primary()
            .tabs
            .iter()
            .map(|tab| Slot {
                id: tab.id,
                size: (62. + tab.caption().chars().take(24).count() as f32 * 8.).clamp(156., 230.),
            })
            .collect()
    }

    pub fn cancel_tab_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let was_grabbing = self.tab_motion.grabbing();
        if was_grabbing {
            self.suppress_tab_release = self.finish_tab_drag(false, cx);
        }
        was_grabbing
    }

    pub(super) fn cycle_tabs(&mut self, backwards: bool, cx: &mut Context<Self>) {
        self.cancel_tab_drag(cx);
        self.sort_menu = None;
        self.state.activate(PaneId::Primary);
        let workspace = self.state.primary();
        let count = workspace.tabs.len();
        let Some(index) = workspace
            .tabs
            .iter()
            .position(|tab| tab.id == workspace.active)
        else {
            return;
        };
        let step = if backwards { count - 1 } else { 1 };
        let next = workspace.tabs[(index + step) % count].id;
        self.state.primary_mut().activate(next);
        self.tab_reveal = Some(next);
        self.open_restored_tab(PaneId::Primary, cx);
        cx.notify();
    }

    fn finish_tab_drag(&mut self, accept: bool, cx: &mut Context<Self>) -> bool {
        self.tab_pointer = None;
        let slots = self.tab_slots();
        let (dragged, target) =
            self.tab_motion
                .release(&slots, accept, Instant::now(), self.reduce_motion(cx));
        if let Some((id, index)) = target {
            self.state.primary_mut().reorder_tab(id, index);
        }
        cx.notify();
        dragged
    }

    pub fn tab_strip(&mut self, window: &mut Window, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let slots = self.tab_slots();
        let now = Instant::now();
        let painted = self.tab_motion.paint(&slots, now, self.reduce_motion(cx));
        if self.tab_motion.animating() && !self.reduce_motion(cx) {
            window.request_animation_frame();
        }
        let active = self.state.primary().active;
        let drag = self.tab_motion.dragged();
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let browser = cx.entity().downgrade();
        let grab_bounds = bounds.clone();
        let viewport = self.tab_scroll.clone();
        let content_origin = self.tab_content_origin.clone();
        let reveal = self.tab_reveal.take().and_then(|id| {
            let mut start = 0.;
            for slot in &slots {
                if slot.id == id {
                    return Some((start, start + slot.size));
                }
                start += slot.size + GAP;
            }
            None
        });
        let total_width = slots.iter().map(|slot| slot.size).sum::<f32>()
            + GAP * slots.len().saturating_sub(1) as f32;
        let sensor = canvas(
            move |bounds, _, _| {
                grab_bounds.set(Some(bounds));
                bounds
            },
            move |_, bounds, window, _| {
                if let Some((left, right)) = reveal {
                    let viewport = viewport.clone();
                    let redraw = browser.clone();
                    window.on_next_frame(move |_, cx| {
                        let width = f32::from(viewport.bounds().size.width);
                        if width <= 0. {
                            return;
                        }
                        let current = -f32::from(viewport.offset().x);
                        let max = (total_width - width).max(0.);
                        let target = reveal_offset(current, width, left, right).clamp(0., max);
                        if (target - current).abs() >= 0.5 {
                            viewport.set_offset(gpui::point(px(-target), px(0.)));
                            let _ = redraw.update(cx, |_, cx| cx.notify());
                        }
                    });
                }
                if content_origin
                    .replace(Some(bounds.origin.x))
                    .is_some_and(|old| old != bounds.origin.x)
                {
                    let drag = browser.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = drag.update(cx, |this, cx| {
                            if this.tab_motion.dragged().is_some()
                                && let Some(x) = this.tab_pointer
                            {
                                let reduced = this.reduce_motion(cx);
                                this.tab_motion.move_pointer(
                                    f32::from(x - bounds.origin.x),
                                    Instant::now(),
                                    reduced,
                                );
                                cx.notify();
                            }
                        });
                    });
                }
                let moves = browser.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = moves.update(cx, |this, cx| {
                        if !this.tab_motion.grabbing() {
                            return;
                        }
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.finish_tab_drag(false, cx);
                            return;
                        }
                        this.tab_pointer = Some(event.position.x);
                        let pointer = f32::from(event.position.x - bounds.origin.x);
                        if this.tab_motion.move_pointer(
                            pointer,
                            Instant::now(),
                            this.reduce_motion(cx),
                        ) {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    });
                });
                let reset = browser.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = reset.update(cx, |this, _| {
                            this.suppress_tab_release = false;
                        });
                    }
                });
                let release = browser.clone();
                let drop_zone = viewport.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let _ = release.update(cx, |this, cx| {
                        if std::mem::take(&mut this.suppress_tab_release) {
                            cx.stop_propagation();
                            return;
                        }
                        if !this.tab_motion.grabbing() {
                            return;
                        }
                        // Only the visible scroller is a valid target. Its
                        // content origin already includes its scroll offset.
                        let valid = drop_zone.bounds().contains(&event.position);
                        if valid && this.tab_motion.dragged().is_some() {
                            let reduced = this.reduce_motion(cx);
                            this.tab_motion.move_pointer(
                                f32::from(event.position.x - bounds.origin.x),
                                Instant::now(),
                                reduced,
                            );
                        }
                        if this.finish_tab_drag(valid, cx) {
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0();
        let mut controls = self
            .state
            .primary()
            .tabs
            .iter()
            .zip(&slots)
            .map(|(tab, slot)| {
                let id = slot.id;
                let bounds = bounds.clone();
                let dragged = drag == Some(id);
                let label = tab.caption();
                let show_close = slots.len() > 1;
                (
                    dragged,
                    div()
                        .id(("tab-shell", id as usize))
                        .absolute()
                        .top_0()
                        .left(px(painted[&id]))
                        .w(px(slot.size))
                        .h_full()
                        .flex()
                        .items_center()
                        .rounded_t_md()
                        .bg(rgb(palette.toolbar))
                        .when(id == active, |style| {
                            style
                                .bg(rgb(palette.canvas))
                                .border_t_2()
                                .border_color(rgb(palette.accent))
                        })
                        .when(id != active, |style| {
                            style.border_t_2().border_color(rgb(palette.toolbar))
                        })
                        .when(dragged, |style| {
                            style
                                .bg(rgb(palette.accent_soft))
                                .border_color(rgb(palette.line))
                        })
                        .child(
                            button(cx, ("tab", id as usize), "")
                                .flex_1()
                                .min_w_0()
                                .justify_start()
                                .aria_label(format!("Open tab {label}"))
                                .child(file_icon(cx, Kind::Folder, 15.))
                                .child(div().w_full().truncate().child(label))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                        if show_close && let Some(bounds) = bounds.get() {
                                            this.focus.focus(window, cx);
                                            this.tab_pointer = Some(event.position.x);
                                            let slots = this.tab_slots();
                                            this.tab_motion.press(
                                                &slots,
                                                id,
                                                f32::from(event.position.x - bounds.origin.x),
                                            );
                                            cx.notify();
                                        }
                                    }),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.activate(PaneId::Primary);
                                    this.state.primary_mut().activate(id);
                                    this.open_restored_tab(PaneId::Primary, cx);
                                    cx.notify();
                                })),
                        )
                        .when(show_close, |style| {
                            style.child(
                                button(cx, ("close-tab", id as usize), "×")
                                    .flex_shrink_0()
                                    .aria_label("Close tab")
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.close(id, cx)),
                                    ),
                            )
                        }),
                )
            })
            .collect::<Vec<_>>();
        // The lifted tab paints last, above sliding neighbors.
        controls.sort_by_key(|(dragged, _)| *dragged);
        div()
            .id("tab-overflow")
            .w(px(total_width))
            .h_full()
            .min_w_0()
            .flex_shrink(1.)
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .child(
                div()
                    .relative()
                    .w(px(total_width))
                    .h_full()
                    .flex_shrink_0()
                    .child(sensor)
                    .children(controls.into_iter().map(|(_, tab)| tab)),
            )
    }
}

fn reveal_offset(current: f32, viewport: f32, left: f32, right: f32) -> f32 {
    if left < current || right - left > viewport {
        left
    } else if right > current + viewport {
        right - viewport
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::reveal_offset;
    #[test]
    fn reveals_a_tab_by_the_smallest_scroll_distance() {
        assert_eq!(reveal_offset(90., 100., 20., 65.), 20.);
        assert_eq!(reveal_offset(90., 100., 100., 145.), 90.);
        assert_eq!(reveal_offset(90., 100., 145., 245.), 145.);
        assert_eq!(reveal_offset(90., 100., 160., 320.), 160.);
    }
}
