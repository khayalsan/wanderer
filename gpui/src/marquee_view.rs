//! Pointer-only, visual file selection on the already-rendered uniform body.
//! Only Linux's explicitly owned edge tick may change the expected scroll
//! offset. Manual scrolling and any unrecognized geometry change cancel.
use super::{Browser, PaneId, VisualSelectionOrigin};
use gpui::{
    App, Bounds, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, ScrollHandle, Stateful,
    Subscription, WeakEntity, Window, canvas, point, prelude::*, px, rgb, rgba, size,
};
use std::{cell::Cell, rc::Rc, sync::Arc};
use wanderer_gpui::{marquee, pane_zoom::Geometry};

#[cfg(target_os = "linux")]
mod edge;

#[derive(Clone, Copy)]
struct Paint {
    bounds: Bounds<Pixels>,
    #[cfg(target_os = "linux")]
    hitbox: gpui::HitboxId,
}

pub(super) struct Marquee {
    origin: VisualSelectionOrigin,
    order: Arc<[usize]>,
    expected: marquee::Viewport,
    layout: marquee::Layout,
    gesture: marquee::Gesture,
    baseline: Vec<usize>,
    preview: Option<Preview>,
    #[cfg(target_os = "linux")]
    edge: Option<edge::Session>,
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
    #[cfg(target_os = "linux")]
    scroll_owner: gpui::UniformListScrollHandle,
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
        list: gpui::UniformListScrollHandle,
    ) -> Self {
        let scroll = list.0.borrow().base_handle.clone();
        Self {
            origin,
            order,
            geometry,
            grid,
            scroll,
            #[cfg(target_os = "linux")]
            scroll_owner: list,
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
        let live = browser.marquee.as_ref().filter(|live| {
            live.origin.pane() == pane && Arc::ptr_eq(&live.order, &press_body.order)
        });
        let preview = live.and_then(|live| {
            live.preview
                .as_ref()
                .map(|p| (live.expected, live.layout, p.paint))
        });
        #[cfg(target_os = "linux")]
        let edge = live.and_then(|live| {
            live.edge
                .as_ref()
                .map(|armed| (live.expected, live.layout, armed.clone()))
        });
        let palette = super::workspace_palette::get(cx);
        let entity = cx.entity().downgrade();
        body.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                // Bubble: actual file tiles/rows (including display-only
                // hidden entries) stop this event before it reaches the body.
                let Some(paint) = viewport.get() else { return };
                if this.begin_marquee(&press_body, paint, event, window, cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .child(
            canvas(
                |bounds, _window, _| Paint {
                    bounds,
                    #[cfg(target_os = "linux")]
                    hitbox: _window
                        .insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
                        .id,
                },
                move |bounds, paint, window, _| {
                    painted_bounds.set(Some(paint));
                    let exact_view = paint_body.viewport(bounds);
                    let layout = paint_body.layout(exact_view);
                    if let Some((expected, old_layout, rect)) = preview
                        && expected == exact_view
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
                    #[cfg(target_os = "linux")]
                    if let Some((expected, edge_layout, edge)) = edge
                        && expected == exact_view
                        && edge_layout == layout
                    {
                        edge.paint(&paint_body, paint, &entity, window, preview.is_some());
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
                                this.cancel_marquee_in(pane, window, cx);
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
                                this.cancel_marquee_in(pane, window, cx);
                            }
                        },
                    );
                    capture(
                        &entity,
                        window,
                        move |this, _: &MouseDownEvent, window, cx| {
                            this.cancel_marquee_in(pane, window, cx);
                        },
                    );
                    capture(
                        &entity,
                        window,
                        move |this, _: &MouseExitEvent, window, cx| {
                            this.cancel_marquee_in(pane, window, cx);
                        },
                    );
                    capture(&entity, window, move |this, _: &ScrollEvent, window, cx| {
                        this.cancel_marquee_in(pane, window, cx);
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
        #[cfg(target_os = "linux")]
        if live
            .edge
            .as_ref()
            .is_some_and(|edge| !edge.is_current(self, live.origin.pane(), window))
        {
            return false;
        }
        self.marquee_available(live.origin.pane(), window, cx)
            && self.focus.is_focused(window)
            && self.state.is_visual_selection_current(&live.origin)
            && Arc::ptr_eq(&self.state.active().tab().display_order(), &live.order)
    }

    pub fn sync_marquee(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .marquee
            .as_ref()
            .is_some_and(|live| !self.marquee_is_current(live, window, cx))
        {
            self.cancel_marquee(window, cx);
        }
    }

    fn begin_marquee(
        &mut self,
        body: &Body,
        paint: Paint,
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
        let viewport = body.viewport(paint.bounds);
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
        #[cfg(target_os = "linux")]
        self.revoke_grid_thumbnails(window);
        self.marquee = Some(Marquee {
            origin: body.origin.clone(),
            order: body.order.clone(),
            expected: viewport,
            layout,
            gesture,
            baseline,
            preview: None,
            #[cfg(target_os = "linux")]
            edge: edge::Session::begin(body, paint, window),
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(live) = self
            .marquee
            .as_ref()
            .filter(|live| live.origin.pane() == body.origin.pane())
        else {
            return false;
        };
        let now = body.viewport(bounds);
        let p = pointer(position);
        let active = live.preview.is_some() || live.gesture.crossed_threshold(now, p) == Ok(true);
        if live.expected != now
            || live.layout != body.layout(now)
            || !window_contains(window, position)
            || !self.marquee_is_current(live, window, cx)
        {
            self.cancel_marquee(window, cx);
            return false;
        }
        if !active {
            if release {
                self.cancel_marquee(window, cx);
            }
            return false;
        }
        let public_count = self
            .state
            .active()
            .tab()
            .location
            .as_ref()
            .map_or(0, |loc| loc.rows.len());
        let Some(frame) = live.frame(now, p, public_count) else {
            self.cancel_marquee(window, cx);
            return false;
        };
        if release {
            let committed =
                self.state
                    .replace_from_marquee(&live.origin, &live.order, &frame.slots);
            self.cancel_marquee(window, cx);
            return committed;
        }
        let live = self.marquee.as_mut().expect("matching gesture");
        #[cfg(target_os = "linux")]
        if let Some(edge) = &mut live.edge {
            edge.observed_primary_move(position);
        }
        live.set_preview(frame);
        cx.notify();
        false
    }

    fn cancel_marquee_in(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .marquee
            .as_ref()
            .is_some_and(|live| live.origin.pane() == pane)
        {
            self.cancel_marquee(window, cx);
        }
    }

    fn cancel_marquee(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(_live) = self.marquee.take() else {
            return false;
        };
        #[cfg(target_os = "linux")]
        if let Some(edge) = _live.edge {
            edge.release(_window);
        }
        cx.notify();
        true
    }
}

impl Marquee {
    fn frame(
        &self,
        viewport: marquee::Viewport,
        position: marquee::Point,
        public: usize,
    ) -> Option<marquee::Frame> {
        self.gesture
            .frame(
                viewport,
                position,
                self.order.len(),
                &self.baseline,
                |slot| self.order[slot] < public,
            )
            .ok()
    }

    fn set_preview(&mut self, frame: marquee::Frame) {
        let mut sorted = frame.slots;
        sorted.sort_unstable();
        self.preview = Some(Preview {
            paint: frame.paint,
            slots: sorted.into(),
        });
    }
}

pub(super) fn window_guards(window: &mut Window, cx: &mut Context<Browser>) -> [Subscription; 3] {
    let entity = cx.entity().downgrade();
    let id = window.window_handle().window_id();
    [
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.cancel_marquee(window, cx);
            }
        }),
        cx.observe_window_bounds(window, |this, window, cx| {
            this.cancel_marquee(window, cx);
        }),
        cx.intercept_keystrokes(move |event, window, cx| {
            if id != window.window_handle().window_id() || event.keystroke.is_modifier_key() {
                return;
            }
            let (cancelled, file_select_all) = entity
                .update(cx, |this, cx| {
                    let file_select_all = this.focus.is_focused(window)
                        && !this.file_keyboard_blocked()
                        && this.file_select_all_chord(
                            &event.keystroke,
                            event.input_preference == gpui::InputPreference::CharacterInput,
                        );
                    (this.cancel_marquee(window, cx), file_select_all)
                })
                .unwrap_or_default();
            if cancelled
                && ((event.keystroke.key == "escape" && !event.keystroke.modifiers.modified())
                    || file_select_all)
            {
                // Do not turn this cancellation into a different selection
                // on the underlying pane in the same keystroke.
                cx.stop_propagation();
            }
        }),
    ]
}
