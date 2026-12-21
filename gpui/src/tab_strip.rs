use super::{ACCENT, Browser, CANVAS, LINE, SELECTED, TOOLBAR, button, file_icon};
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

    fn finish_tab_drag(&mut self, accept: bool, cx: &mut Context<Self>) -> bool {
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

    pub fn tab_strip(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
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
        let sensor = canvas(
            move |bounds, _, _| {
                grab_bounds.set(Some(bounds));
                bounds
            },
            move |_, bounds, window, _| {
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
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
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
                        // A wide tab grabbed by its leading edge may need to go
                        // left of the numbered slots before its center reaches
                        // the first target. Keep the title rail valid there.
                        let valid = event.position.y >= bounds.origin.y
                            && event.position.y < bounds.origin.y + bounds.size.height
                            && event.position.x >= px(0.)
                            && event.position.x
                                < (bounds.origin.x + bounds.size.width + px(115.))
                                    .min(window.viewport_size().width);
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
                        .bg(rgb(TOOLBAR))
                        .when(id == active, |style| {
                            style.bg(rgb(CANVAS)).border_t_2().border_color(rgb(ACCENT))
                        })
                        .when(id != active, |style| {
                            style.border_t_2().border_color(rgb(TOOLBAR))
                        })
                        .when(dragged, |style| {
                            style.bg(rgb(SELECTED)).border_color(rgb(LINE))
                        })
                        .child(
                            button(("tab", id as usize), "")
                                .flex_1()
                                .min_w_0()
                                .justify_start()
                                .aria_label(format!("Open tab {label}"))
                                .child(file_icon(Kind::Folder, 15.))
                                .child(div().w_full().truncate().child(label))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                        if show_close && let Some(bounds) = bounds.get() {
                                            this.focus.focus(window, cx);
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
                                button(("close-tab", id as usize), "×")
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
        let width = slots.iter().map(|slot| slot.size).sum::<f32>()
            + GAP * slots.len().saturating_sub(1) as f32;
        div()
            .relative()
            .overflow_hidden()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .child(sensor)
            .children(controls.into_iter().map(|(_, tab)| tab))
    }
}
