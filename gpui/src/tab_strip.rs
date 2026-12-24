use super::{Browser, button, file_icon};
use gpui::{
    Bounds, Context, DispatchPhase, Div, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Window, canvas, div, fill, linear_color_stop, linear_gradient, point,
    prelude::*, px, rgb, transparent_black,
};
use std::{cell::Cell, rc::Rc, time::Instant};
use wanderer_gpui::{
    navigation::Kind,
    panes::PaneId,
    reorder::{GAP, Slot},
};

const IDEAL_TAB_WIDTH: f32 = 208.;
const TITLE_TAB_GAP: f32 = 8.;

fn active_tab_glint(accent: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if bounds.size.width <= px(2.) || bounds.size.height <= px(0.) {
                return;
            }
            let center = bounds.left() + bounds.size.width * 0.5;
            let bright = Hsla::from(rgb(accent)).opacity(0.68);
            let clear = bright.opacity(0.);
            // The clear endpoints retain the same hue, and the halves
            // meet at the same snapped center.
            for (left, right, from, to) in [
                (bounds.left(), center, clear, bright),
                (center, bounds.right(), bright, clear),
            ] {
                window.paint_quad(fill(
                    Bounds::from_corners(point(left, bounds.top()), point(right, bounds.bottom())),
                    linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)),
                ));
            }
        },
    )
    .absolute()
    // Retain the 2px top border for layout. Its inner origin is y=2.
    .top(px(-1.))
    .left(px(13.))
    .right(px(13.))
    .h(px(1.))
}

impl Browser {
    pub fn tab_slots(&self) -> Vec<Slot> {
        let tabs = &self.state.primary().tabs;
        let bases: Vec<_> = tabs
            .iter()
            .map(|tab| (62. + tab.caption().chars().take(24).count() as f32 * 8.).clamp(156., 230.))
            .collect();
        let fraction = comfort_fraction(&bases, self.tab_width_budget);
        tabs.iter()
            .zip(bases)
            .map(|(tab, base)| Slot {
                id: tab.id,
                size: base + (IDEAL_TAB_WIDTH - base).max(0.) * fraction,
            })
            .collect()
    }

    pub fn tab_strip(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        let scroll = self.tab_scroller(window, cx);
        let plus_width = Rc::new(Cell::new(None::<Pixels>));
        let measured_plus = plus_width.clone();
        let browser = cx.entity().downgrade();
        let last_width = self.tab_width_budget;
        let freeze = self.tab_motion.grabbing();
        // The scroller shrink-wraps its content when it fits. Measure the
        // available outer track and actual New Tab button instead of feeding
        // the occupied scroller width back into the sizing calculation.
        let sensor = canvas(
            |bounds, _, _| bounds,
            move |_, rail, window, _| {
                let Some(plus) = plus_width.get() else { return };
                let width = (f32::from(rail.size.width - plus) - TITLE_TAB_GAP)
                    .max(0.)
                    .floor();
                if freeze || last_width == Some(width) {
                    return;
                }
                let owner = browser.clone();
                window.on_next_frame(move |_, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if this.tab_motion.grabbing() || this.tab_width_budget == Some(width) {
                            return;
                        }
                        this.tab_width_budget = Some(width);
                        this.tab_reveal = Some(this.state.primary().active);
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .inset_0();
        let plus_sensor = canvas(
            move |bounds, _, _| measured_plus.set(Some(bounds.size.width)),
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(TITLE_TAB_GAP))
            .overflow_hidden()
            .child(sensor)
            .child(scroll)
            .child(
                button(cx, "new-tab", "+")
                    .relative()
                    .w(px(28.))
                    .h(px(28.))
                    .px_0()
                    .text_size(px(19.))
                    .flex_shrink_0()
                    .role(gpui::Role::Button)
                    .aria_label("New tab")
                    .child(plus_sensor)
                    .on_click(cx.listener(|this, _, _, cx| this.new_tab(cx))),
            )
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

    fn tab_scroller(&mut self, window: &mut Window, cx: &Context<Self>) -> gpui::Stateful<Div> {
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
                let close_label = format!("Close {label} tab");
                let show_close = slots.len() > 1;
                #[cfg(target_os = "linux")]
                let committed = (!self.file_keyboard_blocked()
                    && !self.sidebar.grabbing()
                    && !self.tab_motion.grabbing()
                    && !self.tab_motion.animating()
                    && !tab.pending
                    && tab.error.is_none())
                .then_some(tab.location.as_ref())
                .flatten();
                let control = button(cx, ("tab", id as usize), "")
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .aria_label(format!("Open tab {label}"))
                    .child(file_icon(cx, Kind::Folder, 15.))
                    .child(div().w_full().truncate().child(label));
                #[cfg(target_os = "linux")]
                let control = control.when_some(committed, |tab, location| {
                    super::view_switch::passive_tab_location_hint(
                        tab,
                        self.state.lifetime(),
                        id,
                        location,
                        cx,
                    )
                });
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
                        // Inactive tabs belong to the title rail, not separate
                        // toolbar tiles. Keep their full bounds for drag/close.
                        .bg(transparent_black())
                        .when(id == active, |style| {
                            style
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(rgb(palette.toolbar), 0.),
                                    linear_color_stop(rgb(palette.canvas), 1.),
                                ))
                                .border_t_2()
                                .border_color(transparent_black())
                        })
                        .when(id != active, |style| {
                            style
                                .border_t_2()
                                .border_color(rgb(palette.toolbar))
                                .when(!dragged, |tab| {
                                    tab.hover(|hover| hover.bg(rgb(palette.control_hover)))
                                })
                        })
                        .when(dragged, |style| {
                            style
                                .bg(rgb(palette.accent_soft))
                                .border_color(rgb(palette.line))
                        })
                        .when(id == active && !dragged, |tab| {
                            tab.child(active_tab_glint(palette.accent))
                        })
                        .child(
                            control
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
                                button(cx, ("close-tab", id as usize), "")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .px_0()
                                    .mr(px(5.))
                                    .flex_shrink_0()
                                    .role(gpui::Role::Button)
                                    .aria_label(close_label)
                                    .child(
                                        super::title_toolbar::Glyph::Close
                                            .icon(palette.muted)
                                            .size(px(12.)),
                                    )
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

fn comfort_fraction(bases: &[f32], budget: Option<f32>) -> f32 {
    let Some(budget) = budget.filter(|width| width.is_finite() && *width >= 0.) else {
        return 0.;
    };
    let occupied = bases.iter().sum::<f32>() + GAP * bases.len().saturating_sub(1) as f32;
    let desired = bases
        .iter()
        .map(|base| (IDEAL_TAB_WIDTH - *base).max(0.))
        .sum::<f32>();
    if desired == 0. {
        return 0.;
    }
    ((budget - occupied) / desired).clamp(0., 1.)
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
    use super::{comfort_fraction, reveal_offset};

    #[test]
    fn short_tabs_use_only_spare_width_and_preserve_crowded_slots() {
        let widths = [156., 230., 178.];
        assert_eq!(comfort_fraction(&widths, None), 0.);
        assert_eq!(comfort_fraction(&widths, Some(579.)), 0.);
        assert_eq!(comfort_fraction(&widths, Some(621.)), 0.5);
        assert_eq!(comfort_fraction(&widths, Some(900.)), 1.);
        assert_eq!(comfort_fraction(&[230.], Some(900.)), 0.);
        assert_eq!(comfort_fraction(&[156.], Some(f32::NAN)), 0.);
    }

    #[test]
    fn reveals_a_tab_by_the_smallest_scroll_distance() {
        assert_eq!(reveal_offset(90., 100., 20., 65.), 20.);
        assert_eq!(reveal_offset(90., 100., 100., 145.), 90.);
        assert_eq!(reveal_offset(90., 100., 145., 245.), 145.);
        assert_eq!(reveal_offset(90., 100., 160., 320.), 160.);
    }
}
