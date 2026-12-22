use super::*;
use wanderer_gpui::dock_placement::{Candidate, DragPlan, Geometry, Panel, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
struct DockSurface {
    origin: gpui::Point<gpui::Pixels>,
    area: Rect,
}

impl DockSurface {
    fn new(
        viewport: gpui::Size<gpui::Pixels>,
        inset: f32,
        terminal_height: f32,
        top_height: f32,
    ) -> Self {
        Self {
            origin: point(
                px(inset),
                px(TITLE_HEIGHT + NAV_HEIGHT + inset + top_height),
            ),
            area: Rect::workspace(
                (f32::from(viewport.width) - inset * 2.).max(0.),
                (f32::from(viewport.height)
                    - TITLE_HEIGHT
                    - NAV_HEIGHT
                    - terminal_height
                    - inset * 2.)
                    .max(0.),
            ),
        }
    }

    fn local(self, point: gpui::Point<gpui::Pixels>) -> (f32, f32) {
        if cfg!(target_os = "linux") {
            (
                f32::from(point.x - self.origin.x),
                f32::from(point.y - self.origin.y),
            )
        } else {
            // Keep the existing coordinates on unverified desktop targets.
            (
                f32::from(point.x) - 8.,
                f32::from(point.y) - TITLE_HEIGHT - NAV_HEIGHT - 8.,
            )
        }
    }
}

pub(super) struct DockDrag {
    pub dock: Dock,
    source: Rect,
    start_x: f32,
    start_y: f32,
    x: f32,
    y: f32,
    pub lifted: bool,
    original: DockLayout,
    surface: DockSurface,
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

    fn position(&mut self, position: gpui::Point<gpui::Pixels>, surface: DockSurface) -> bool {
        // A resize or panel change must not move an in-flight gesture into
        // a different target coordinate system.
        if cfg!(target_os = "linux") && self.surface != surface {
            return false;
        }
        (self.x, self.y) = surface.local(position);
        true
    }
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
    fn dock_surface(&self, window: &Window) -> DockSurface {
        #[cfg(target_os = "linux")]
        let (term_height, top_height) = (
            self.embedded_terminal_height(window),
            self.embedded_terminal_top_height(window),
        );
        #[cfg(not(target_os = "linux"))]
        let (term_height, top_height) = (0., 0.);
        DockSurface::new(
            window.viewport_size(),
            self.settings.panel_layout().inset(),
            term_height,
            top_height,
        )
    }

    pub(super) fn dock_area(&self, window: &Window) -> Rect {
        self.dock_surface(window).area
    }

    fn begin_dock_drag(
        &mut self,
        dock: Dock,
        pos: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dock_drag.is_some() || !self.dock_visibility.is_all() {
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
        let surface = self.dock_surface(window);
        let (x, y) = surface.local(pos);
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
            surface,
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
            .when(self.dock_visibility.is_all(), |header| {
                header
                    .cursor(gpui::CursorStyle::OpenHand)
                    .hover(|header| header.bg(rgb(palette.file_hover)))
            })
            .text_xs()
            .text_color(rgb(palette.muted))
            .child(name)
            .when(dock == Dock::Details, |header| {
                // Match the quiet 1.5 header without changing the dock
                // grip, flex layout, or center of the content below it.
                let seam = gpui::Hsla::from(rgb(palette.line)).opacity(0.82);
                header.relative().font_weight(gpui::FontWeight(680.)).child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| window.paint_quad(gpui::fill(bounds, seam)),
                    )
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(1.)),
                )
            })
            .when(self.dock_visibility.is_all(), |header| {
                header.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |browser, event: &gpui::MouseDownEvent, window, cx| {
                        browser.begin_dock_drag(dock, event.position, window, cx);
                        cx.stop_propagation();
                    }),
                )
            })
    }

    pub(super) fn dock_drag_events(&self, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let release = weak.clone();
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = weak.update(cx, |browser, cx| {
                        if event.pressed_button != Some(gpui::MouseButton::Left) {
                            browser.cancel_dock_drag(cx);
                            return;
                        }
                        let surface = browser.dock_surface(window);
                        let Some(gesture) = &mut browser.dock_drag else {
                            return;
                        };
                        if !gesture.position(event.position, surface) {
                            browser.cancel_dock_drag(cx);
                            cx.stop_propagation();
                            return;
                        }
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
                            let surface = browser.dock_surface(window);
                            if browser.dock_visibility.is_all()
                                && gesture.position(event.position, surface)
                                && let Some(next) = gesture
                                    .candidate(surface.area, browser.state.other_id().is_some())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn terminal_above_only_translates_body_not_its_available_size() {
        for inset in [0., 8.] {
            let viewport = size(px(1200.), px(770.));
            let bottom = DockSurface::new(viewport, inset, 228., 0.);
            let top = DockSurface::new(viewport, inset, 228., 228.);
            assert_eq!(bottom.area, top.area);
            assert_eq!(f32::from(top.origin.y - bottom.origin.y), 228.);
            assert_eq!(
                top.local(point(px(inset + 100.), px(91. + inset + 228. + 35.))),
                (100., 35.)
            );
            assert_eq!(
                bottom.local(point(px(inset + 100.), px(91. + inset + 35.))),
                (100., 35.)
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_dock_gesture_cannot_commit_under_a_relocated_body() {
        let viewport = size(px(1200.), px(770.));
        let before = DockSurface::new(viewport, 8., 228., 0.);
        let after = DockSurface::new(viewport, 8., 228., 228.);
        let mut drag = DockDrag {
            dock: Dock::Places,
            source: Rect::workspace(182., before.area.height),
            start_x: 20.,
            start_y: 20.,
            x: 20.,
            y: 20.,
            lifted: true,
            original: DockLayout::sides(182., 218.),
            surface: before,
        };
        assert!(drag.position(point(px(80.), px(140.)), before));
        assert_eq!((drag.x, drag.y), (72., 41.));
        assert!(!drag.position(point(px(80.), px(140.)), after));
        assert_eq!((drag.x, drag.y), (72., 41.));
    }
    #[cfg(not(target_os = "linux"))]
    #[test]
    fn legacy_dock_drag_origin_is_unchanged_on_other_targets() {
        let viewport = size(px(1200.), px(770.));
        let position = point(px(80.), px(140.));
        for inset in [0., 8.] {
            let surface = DockSurface::new(viewport, inset, 0., 0.);
            assert_eq!(surface.local(position), (72., 41.));
        }
    }
}
