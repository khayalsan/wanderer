//! Reset the current view's own filters, not the Search dialog or a folder.
use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point};
use std::cell::RefCell;
use wanderer_gpui::{panes::PaneTypesOrigin, workspace::NoMatchReset};

#[derive(Clone)]
struct Offer {
    exact: PaneTypesOrigin,
    key: (PaneId, u64),
    reset: NoMatchReset,
    instance: Rc<()>,
}

#[derive(Default)]
struct Route {
    offer: Option<Offer>,
    painted: Option<Bounds<Pixels>>,
    press: Option<Press>,
}

struct Press {
    focus: Option<FocusHandle>,
    _blur: Option<Subscription>,
}

pub(super) struct Recovery {
    route: Rc<RefCell<Route>>,
    _leases: [Subscription; 3],
}

impl Route {
    fn clear(&mut self) {
        *self = Self::default();
    }

    fn matches(&self, offer: &Offer) -> bool {
        self.offer
            .as_ref()
            .is_some_and(|live| Rc::ptr_eq(&offer.instance, &live.instance))
    }

    fn paint(&mut self, offer: &Offer, bounds: Option<Bounds<Pixels>>) {
        if self.matches(offer) && self.painted != bounds {
            self.painted = bounds;
            self.press = None;
        }
    }

    fn hit(&self, offer: &Offer, point: Point<Pixels>) -> bool {
        self.matches(offer) && self.painted.is_some_and(|bounds| bounds.contains(&point))
    }
}

impl Recovery {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Browser>) -> Self {
        Self {
            route: Default::default(),
            _leases: [
                cx.observe_window_activation(window, |this, _, _| this.no_match_recovery.revoke()),
                cx.observe_window_visibility(window, |this, _, _, _| {
                    this.no_match_recovery.revoke()
                }),
                cx.observe_window_bounds(window, |this, _, _| this.no_match_recovery.revoke()),
            ],
        }
    }

    pub(super) fn revoke(&self) {
        self.route.borrow_mut().press = None;
    }

    fn revoke_offer(&self, offer: &Offer) {
        let mut route = self.route.borrow_mut();
        if route.matches(offer) {
            route.press = None;
        }
    }
}

fn label(reset: NoMatchReset) -> &'static str {
    match reset {
        NoMatchReset::Search => "Clear search",
        NoMatchReset::Filters => "Clear filters",
        NoMatchReset::SearchAndFilters => "Clear search and filters",
    }
}

impl Browser {
    fn no_match_current(&self, offer: &Offer, window: &Window) -> bool {
        window.is_window_active()
            && window.is_visible()
            && !self.file_keyboard_blocked()
            && !self.tab_motion.grabbing()
            && !self.sidebar.grabbing()
            && self.marquee.is_none()
            && self.state.is_folder_types_current(&offer.exact)
            && self.state.active().tab().no_match_reset() == Some(offer.reset)
    }

    pub(super) fn sync_no_match_recovery(&self, window: &Window) {
        let mut route = self.no_match_recovery.route.borrow_mut();
        if route
            .offer
            .as_ref()
            .is_some_and(|offer| self.no_match_current(offer, window))
        {
            return;
        }
        route.clear();
        let (Some(exact), Some(origin), Some(reset)) = (
            self.state.folder_types_origin(),
            self.state.active_folder_origin(),
            self.state.active().tab().no_match_reset(),
        ) else {
            return;
        };
        let offer = Offer {
            exact,
            key: origin.key(),
            reset,
            instance: Rc::new(()),
        };
        if self.no_match_current(&offer, window) {
            route.offer = Some(offer);
        }
    }

    fn no_match_down(
        &mut self,
        offer: &Offer,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.no_match_recovery.revoke_offer(offer);
        if event.button != MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || cx.has_active_drag()
            || !self
                .no_match_recovery
                .route
                .borrow()
                .hit(offer, event.position)
            || !self.no_match_current(offer, window)
        {
            return;
        }
        let focus = window.focused(cx);
        let blur = focus.as_ref().map(|focus| {
            let offer = offer.clone();
            cx.on_blur(focus, window, move |this, _, _| {
                this.no_match_recovery.revoke_offer(&offer);
            })
        });
        self.no_match_recovery.route.borrow_mut().press = Some(Press { focus, _blur: blur });
    }

    fn no_match_up(
        &mut self,
        offer: &Offer,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let approved = {
            let mut route = self.no_match_recovery.route.borrow_mut();
            // A stale callback must not take a successor's press.
            if !route.matches(offer) {
                return;
            }
            let press = route.press.take();
            route.hit(offer, event.position)
                && press.is_some_and(|press| press.focus == window.focused(cx))
        };
        if !approved
            || event.button != MouseButton::Left
            || event.click_count != 1
            || event.modifiers.modified()
            || cx.has_active_drag()
            || !self.no_match_current(offer, window)
        {
            return;
        }
        let input = self.find.get(&offer.key).map(|(input, _)| input.clone());
        if input.as_ref().is_some_and(|input| {
            input.read(cx).submission() != Some(self.state.active().tab().query())
        }) {
            // Do not interact with preedit or an uncommitted editor update.
            return;
        }
        if !self.state.reset_no_match(&offer.exact, offer.reset) {
            return;
        }
        self.no_match_recovery.route.borrow_mut().clear();
        if let Some(input) = input {
            let find_focused = input.read(cx).focus.is_focused(window);
            if offer.reset.clears_search() {
                input.update(cx, |input, cx| input.replace_value(String::new(), cx));
            }
            if find_focused {
                self.focus.focus(window, cx);
            }
        }
        self.last_plain_row_click = None;
        if let Some(scroll) = self.scroll.get(&offer.key) {
            scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(0.)));
        }
        self.revoke_grid_thumbnails(window);
        cx.notify();
    }

    pub(super) fn no_match_button(
        &self,
        pane: PaneId,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if width < 195. || !width.is_finite() {
            return None;
        }
        let route = &self.no_match_recovery.route;
        let offer = route
            .borrow()
            .offer
            .as_ref()
            .filter(|offer| offer.key.0 == pane)?
            .clone();
        let down = offer.clone();
        let up = offer.clone();
        let outside = offer.clone();
        let hover = offer.clone();
        let paint = route.clone();
        let caption = label(offer.reset);
        let palette = workspace_palette::get(cx);
        Some(
            button(cx, "reset-empty-file-view", caption)
                .relative()
                .flex_shrink_0()
                .border_1()
                .border_color(rgb(palette.control_border))
                .bg(rgb(palette.control))
                .text_color(rgb(palette.ink))
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .role(gpui::Role::Button)
                .aria_label(caption)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        // The current pane's background normally grabs the
                        // file focus on down. Defer this button's scope/focus
                        // changes to valid release, including when Find owns it.
                        cx.stop_propagation();
                        this.no_match_down(&down, event, window, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        cx.stop_propagation();
                        this.no_match_up(&up, event, window, cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, _| {
                        this.no_match_recovery.revoke_offer(&outside);
                    }),
                )
                .on_hover(cx.listener(move |this, inside, _, _| {
                    if !inside {
                        this.no_match_recovery.revoke_offer(&hover);
                    }
                }))
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let clipped = bounds.intersect(&window.content_mask().bounds);
                            let whole = (clipped == bounds
                                && bounds.size.width >= px(80.)
                                && bounds.size.height >= px(24.))
                            .then_some(bounds);
                            paint.borrow_mut().paint(&offer, whole);
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
    }
}
