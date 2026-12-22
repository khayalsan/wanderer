//! Pointer-only, visual file selection on the already-rendered uniform body.
//! No edge autoscroll in this first slice: a wheel/offset/layout change
//! cancels rather than guessing at unpainted geometry or taking over scrolling.
use super::{Browser, PaneId, VisualSelectionOrigin};
use gpui::{
    App, Bounds, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, ScrollHandle, Stateful,
    Subscription, WeakEntity, Window, canvas, point, prelude::*, px, rgb, rgba, size,
};
use std::{cell::Cell, rc::Rc, sync::Arc};
use wanderer_gpui::{marquee, pane_zoom::Geometry};

pub(super) struct Marquee {
    origin: VisualSelectionOrigin,
    order: Arc<[usize]>,
    initial: marquee::Viewport,
    layout: marquee::Layout,
    gesture: marquee::Gesture,
    baseline: Vec<usize>,
    preview: Option<Preview>,
}

struct Preview {
    paint: marquee::Rect,
    // Sorted slots for complete, non-mutating preview of virtual rows.
    slots: Arc<[usize]>,
}

pub(super) struct Body {
    origin: VisualSelectionOrigin,
    order: Arc<[usize]>,
    geometry: Geometry,
    grid: bool,
    scroll: ScrollHandle,
}

fn pointer(p: gpui::Point<Pixels>) -> marquee::Point {
    marquee::Point {
        x: f64::from(f32::from(p.x)),
        y: f64::from(f32::from(p.y)),
    }
}

fn window_contains(window: &Window, point: gpui::Point<Pixels>) -> bool {
    Bounds::new(gpui::Point::default(), window.viewport_size()).contains(&point)
}

fn capture<E: MouseEvent>(
    entity: &WeakEntity<Browser>,
    window: &mut Window,
    mut handle: impl FnMut(&mut Browser, &E, &mut Window, &mut Context<Browser>) + 'static,
) {
    let entity = entity.clone();
    window.on_mouse_event(move |event: &E, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            let _ = entity.update(cx, |this, cx| handle(this, event, window, cx));
        }
    });
}

impl Body {
    pub fn new(
        origin: VisualSelectionOrigin,
        order: Arc<[usize]>,
        geometry: Geometry,
        grid: bool,
        scroll: ScrollHandle,
    ) -> Self {
        Self {
            origin,
            order,
            geometry,
            grid,
            scroll,
        }
    }

    fn viewport(&self, bounds: Bounds<Pixels>) -> marquee::Viewport {
        let top_left = pointer(bounds.origin);
        let bottom_right = pointer(bounds.bottom_right());
        marquee::Viewport {
            bounds: marquee::Rect {
                left: top_left.x,
                top: top_left.y,
                right: bottom_right.x,
                bottom: bottom_right.y,
            },
            scroll_y: -f64::from(f32::from(self.scroll.offset().y)),
        }
    }

    fn layout(&self, viewport: marquee::Viewport) -> marquee::Layout {
        let margin = if self.grid { 3. } else { 0. };
        let width = if self.grid {
            f64::from(self.geometry.tile_width)
        } else {
            viewport.bounds.right - viewport.bounds.left
        };
        let height = f64::from(self.geometry.row_height);
        marquee::Layout {
            first_cell: marquee::Point {
                x: margin,
                y: margin,
            },
            columns: self.geometry.columns,
            column_pitch: width,
            row_pitch: height,
            cell_width: width - 2. * margin,
            cell_height: height - 2. * margin,
        }
    }

    pub fn preview_members(&self, browser: &Browser) -> Option<Arc<[usize]>> {
        let live = browser.marquee.as_ref()?;
        if live.origin.pane() != self.origin.pane() || !Arc::ptr_eq(&live.order, &self.order) {
            return None;
        }
        live.preview.as_ref().map(|preview| preview.slots.clone())
    }

    pub fn decorate(
        self,
        body: Stateful<Div>,
        browser: &Browser,
        cx: &Context<Browser>,
    ) -> Stateful<Div> {
        let viewport = Rc::new(Cell::new(None));
        let painted_bounds = viewport.clone();
        let press_body = Rc::new(self);
        let paint_body = press_body.clone();
        let pane = press_body.origin.pane();
        let preview = browser
            .marquee
            .as_ref()
            .filter(|live| {
                live.origin.pane() == pane && Arc::ptr_eq(&live.order, &press_body.order)
            })
            .and_then(|live| {
                live.preview
                    .as_ref()
                    .map(|preview| (live.initial, live.layout, preview.paint))
            });
        let palette = super::workspace_palette::get(cx);
        let entity = cx.entity().downgrade();
        body.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                // Bubble: actual file tiles/rows (including display-only
                // hidden entries) stop this event before it reaches the body.
                let Some(bounds) = viewport.get() else { return };
                if this.begin_marquee(&press_body, bounds, event, window, cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    painted_bounds.set(Some(bounds));
                    let exact_view = paint_body.viewport(bounds);
                    let layout = paint_body.layout(exact_view);
                    if let Some((initial, old_layout, rect)) = preview
                        && initial == exact_view
                        && old_layout == layout
                    {
                        let clipped = Bounds::new(
                            point(px(rect.left as f32), px(rect.top as f32)),
                            size(
                                px((rect.right - rect.left) as f32),
                                px((rect.bottom - rect.top) as f32),
                            ),
                        );
                        if clipped.size.width > px(0.) && clipped.size.height > px(0.) {
                            window.paint_quad(
                                gpui::fill(clipped, rgba(palette.accent << 8 | 0x22))
                                    .border_widths(px(1.))
                                    .border_color(rgb(palette.accent)),
                            );
                        }
                    }
                    let advance_body = paint_body.clone();
                    capture(
                        &entity,
                        window,
                        move |this, event: &MouseMoveEvent, window, cx| {
                            if event.dragging() {
                                this.advance_marquee(
                                    &advance_body,
                                    bounds,
                                    event.position,
                                    false,
                                    window,
                                    cx,
                                );
                            } else {
                                this.cancel_marquee_in(pane, cx);
                            }
                        },
                    );
                    let finish_body = paint_body;
                    capture(
                        &entity,
                        window,
                        move |this, event: &MouseUpEvent, window, cx| {
                            if event.button == MouseButton::Left {
                                if this.advance_marquee(
                                    &finish_body,
                                    bounds,
                                    event.position,
                                    true,
                                    window,
                                    cx,
                                ) {
                                    cx.stop_propagation();
                                }
                            } else {
                                this.cancel_marquee_in(pane, cx);
                            }
                        },
                    );
                    capture(&entity, window, move |this, _: &MouseDownEvent, _, cx| {
                        this.cancel_marquee_in(pane, cx);
                    });
                    capture(&entity, window, move |this, _: &MouseExitEvent, _, cx| {
                        this.cancel_marquee_in(pane, cx);
                    });
                    capture(&entity, window, move |this, _: &ScrollEvent, _, cx| {
                        this.cancel_marquee_in(pane, cx);
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}

impl Browser {
    fn marquee_available(&self, pane: PaneId, window: &Window, cx: &App) -> bool {
        self.state.active_id() == pane
            && window.is_window_active()
            && window.is_window_hovered()
            && !cx.has_active_drag()
            && !self.workspace_modal_open()
            && self.row_menu.is_none()
            && self.sort_menu.is_none()
            && self.type_picker.is_none()
            && self.resize.is_none()
            && self.dock_resize.is_none()
            && self.dock_drag.is_none()
    }

    fn marquee_is_current(&self, live: &Marquee, window: &Window, cx: &App) -> bool {
        self.marquee_available(live.origin.pane(), window, cx)
            && self.focus.is_focused(window)
            && self.state.is_visual_selection_current(&live.origin)
            && Arc::ptr_eq(&self.state.active().tab().display_order(), &live.order)
    }

    pub fn sync_marquee(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self
            .marquee
            .as_ref()
            .is_some_and(|live| !self.marquee_is_current(live, window, cx))
        {
            self.cancel_marquee(cx);
        }
    }

    fn begin_marquee(
        &mut self,
        body: &Body,
        bounds: Bounds<Pixels>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pane = body.origin.pane();
        if event.first_mouse
            || event.modifiers.alt
            || event.modifiers.function
            || !self.marquee_available(pane, window, cx)
            || !self.state.is_visual_selection_current(&body.origin)
        {
            return false;
        }
        let tab = self.state.active().tab();
        if !Arc::ptr_eq(&tab.display_order(), &body.order) {
            return false;
        }
        let viewport = body.viewport(bounds);
        let layout = body.layout(viewport);
        let Ok(gesture) = marquee::Gesture::begin(viewport, layout, pointer(event.position)) else {
            return false;
        };
        let mut baseline = vec![];
        if event.modifiers.control || event.modifiers.platform {
            let Some(folder) = &tab.location else {
                return false;
            };
            if tab.visual_selection_count() > marquee::MAX_SLOTS {
                return false;
            }
            if tab.visual_selection_count() > 0 {
                for (slot, &raw) in body.order.iter().enumerate() {
                    if folder
                        .rows
                        .get(raw)
                        .is_some_and(|row| tab.visual_selected(&row.path))
                    {
                        baseline.push(slot);
                    }
                }
            }
        }
        self.focus.focus(window, cx);
        self.last_plain_row_click = None;
        self.marquee = Some(Marquee {
            origin: body.origin.clone(),
            order: body.order.clone(),
            initial: viewport,
            layout,
            gesture,
            baseline,
            preview: None,
        });
        cx.notify();
        true
    }

    fn advance_marquee(
        &mut self,
        body: &Body,
        bounds: Bounds<Pixels>,
        position: gpui::Point<Pixels>,
        release: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .marquee
            .as_ref()
            .is_some_and(|live| live.origin.pane() == body.origin.pane())
        {
            return false;
        }
        let now = body.viewport(bounds);
        let layout = body.layout(now);
        let mut live = self.marquee.take().expect("matching gesture");
        let mut committed = false;
        let update = || {
            if live.initial != now
                || live.layout != layout
                || !window_contains(window, position)
                || !self.marquee_is_current(&live, window, cx)
            {
                return None;
            }
            let public_count = self.state.active().tab().location.as_ref()?.rows.len();
            let p = pointer(position);
            let active = live.preview.is_some() || live.gesture.crossed_threshold(now, p).ok()?;
            if !active {
                return (!release).then_some(live);
            }
            let frame = live
                .gesture
                .frame(now, p, live.order.len(), &live.baseline, |slot| {
                    live.order[slot] < public_count
                })
                .ok()?;
            if release {
                committed =
                    self.state
                        .replace_from_marquee(&live.origin, &live.order, &frame.slots);
                return None;
            }
            let mut sorted = frame.slots;
            sorted.sort_unstable();
            live.preview = Some(Preview {
                paint: frame.paint,
                slots: sorted.into(),
            });
            Some(live)
        };
        self.marquee = update();
        cx.notify();
        committed
    }

    fn cancel_marquee_in(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        if self
            .marquee
            .as_ref()
            .is_some_and(|live| live.origin.pane() == pane)
        {
            self.cancel_marquee(cx);
        }
    }

    fn cancel_marquee(&mut self, cx: &mut Context<Self>) -> bool {
        if self.marquee.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }
}

pub(super) fn window_guards(window: &mut Window, cx: &mut Context<Browser>) -> [Subscription; 3] {
    let entity = cx.entity().downgrade();
    let id = window.window_handle().window_id();
    [
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.cancel_marquee(cx);
            }
        }),
        cx.observe_window_bounds(window, |this, _, cx| {
            this.cancel_marquee(cx);
        }),
        cx.intercept_keystrokes(move |event, window, cx| {
            if id != window.window_handle().window_id() || event.keystroke.is_modifier_key() {
                return;
            }
            let cancelled = entity
                .update(cx, |this, cx| this.cancel_marquee(cx))
                .unwrap_or(false);
            if cancelled && event.keystroke.key == "escape" && !event.keystroke.modifiers.modified()
            {
                cx.stop_propagation();
            }
        }),
    ]
}
