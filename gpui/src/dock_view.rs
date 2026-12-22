use super::*;
use wanderer_gpui::dock_placement::{Candidate, DragPlan, Geometry, Panel, Rect};

pub(super) struct DockDrag {
    pub dock: Dock,
    source: Rect,
    start_x: f32,
    start_y: f32,
    x: f32,
    y: f32,
    pub lifted: bool,
    original: DockLayout,
}

impl DockDrag {
    fn plan(&self, area: Rect, split: bool) -> Option<DragPlan> {
        self.original.plan(self.dock, self.source, area, split)
    }

    pub fn preview(&self, area: Rect, split: bool) -> Option<Geometry> {
        let plan = self.plan(area, split)?;
        Some(
            plan.at(self.x, self.y, true)
                .map_or(plan.geometry, |c| c.geometry),
        )
    }

    fn candidate(&self, area: Rect, split: bool) -> Option<Candidate> {
        self.plan(area, split)?.at(self.x, self.y, true)
    }

    pub fn overlay(&self, area: Rect) -> Rect {
        let distance = (self.x - self.start_x).hypot(self.y - self.start_y);
        let scale = 1. - ((distance - 6.) / 100.).clamp(0., 1.) * 0.32;
        let width = self.source.width * scale;
        let height = self.source.height * scale;
        Rect {
            x: (self.x - (self.start_x - self.source.x) * scale)
                .clamp(0., (area.width - width).max(0.)),
            y: (self.y - (self.start_y - self.source.y) * scale)
                .clamp(0., (area.height - height).max(0.)),
            width,
            height,
        }
    }

    fn position(&mut self, pos: gpui::Point<gpui::Pixels>) {
        (self.x, self.y) = local(pos);
    }
}

fn local(pos: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    (
        f32::from(pos.x) - 8.,
        f32::from(pos.y) - TITLE_HEIGHT - NAV_HEIGHT - 8.,
    )
}

pub(super) fn dock_slot(rect: Rect) -> Div {
    div()
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.width))
        .h(px(rect.height))
}

impl Browser {
    pub(super) fn dock_area(&self, window: &Window) -> Rect {
        let viewport = window.viewport_size();
        #[cfg(target_os = "linux")]
        let terminal_height = self.embedded_terminal_height(window);
        #[cfg(not(target_os = "linux"))]
        let terminal_height = 0.;
        let frame_margin = self.settings.panel_layout().inset() * 2.;
        Rect::workspace(
            (f32::from(viewport.width) - frame_margin).max(0.),
            (f32::from(viewport.height)
                - TITLE_HEIGHT
                - NAV_HEIGHT
                - terminal_height
                - frame_margin)
                .max(0.),
        )
    }

    fn begin_dock_drag(
        &mut self,
        dock: Dock,
        pos: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dock_drag.is_some() {
            return;
        }
        let frame = self.file_frame(window);
        let Some(source) = frame.panel(Panel::Dock(dock)) else {
            return;
        };
        let original = self
            .dock_layout
            .clone()
            .filter(|layout| layout.geometry(frame.area, frame.split.is_some()).is_some())
            .unwrap_or_else(|| {
                DockLayout::sides(
                    frame
                        .docks
                        .width(Dock::Places)
                        .unwrap_or(self.dock_widths.preferred(Dock::Places)),
                    frame
                        .docks
                        .width(Dock::Details)
                        .unwrap_or(self.dock_widths.preferred(Dock::Details)),
                )
            });
        if original
            .plan(dock, source, frame.area, frame.split.is_some())
            .is_none()
        {
            return;
        }
        let (x, y) = local(pos);
        self.cancel_resize();
        self.cancel_dock_resize();
        self.cancel_tab_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.focus.focus(window, cx);
        self.sort_menu = None;
        self.dock_drag = Some(DockDrag {
            dock,
            source,
            start_x: x,
            start_y: y,
            x,
            y,
            lifted: false,
            original,
        });
        cx.notify();
    }

    pub(super) fn cancel_dock_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let cancelled = self.dock_drag.take().is_some();
        if cancelled {
            cx.notify();
        }
        cancelled
    }

    pub(super) fn dock_header(&self, dock: Dock, cx: &Context<Self>) -> Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let (key, name) = match dock {
            Dock::Places => (
                "places-dock-header",
                if self.tree.open { "TREE" } else { "PLACES" },
            ),
            Dock::Details => ("details-dock-header", "DETAILS"),
        };
        div()
            .id(key)
            .w_full()
            .h(px(20.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .rounded_sm()
            .cursor(gpui::CursorStyle::OpenHand)
            .hover(|header| header.bg(rgb(palette.file_hover)))
            .text_xs()
            .text_color(rgb(palette.muted))
            .child(name)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |browser, event: &gpui::MouseDownEvent, window, cx| {
                    browser.begin_dock_drag(dock, event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
    }

    pub(super) fn dock_drag_events(&self, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let release = weak.clone();
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = weak.update(cx, |browser, cx| {
                        if event.pressed_button != Some(gpui::MouseButton::Left) {
                            browser.cancel_dock_drag(cx);
                            return;
                        }
                        let Some(gesture) = &mut browser.dock_drag else {
                            return;
                        };
                        gesture.position(event.position);
                        gesture.lifted |=
                            (gesture.x - gesture.start_x).hypot(gesture.y - gesture.start_y) > 6.;
                        cx.stop_propagation();
                        cx.notify();
                    });
                });
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.button != gpui::MouseButton::Left {
                        return;
                    }
                    let _ = release.update(cx, |browser, cx| {
                        let Some(mut gesture) = browser.dock_drag.take() else {
                            return;
                        };
                        if gesture.lifted {
                            gesture.position(event.position);
                            let area = browser.dock_area(window);
                            if let Some(next) =
                                gesture.candidate(area, browser.state.other_id().is_some())
                            {
                                browser.dock_layout = Some(next.layout);
                            }
                            cx.stop_propagation();
                        }
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
