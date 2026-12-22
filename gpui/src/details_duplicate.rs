//! Details entry to the existing exact-name Duplicate review. No operation
//! is performed here and a completed gesture never nominates a new file.
use super::*;
use crate::file_action_dialog::DuplicateOffer;
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, Pixels};
use std::cell::RefCell;
use wanderer_gpui::panes::{OrdinarySelectionOrigin, PaneTypesOrigin};

const MIN_DOCK_WIDTH: f32 = 154.;
const MIN_DOCK_HEIGHT: f32 = 374.;

struct Owner {
    selection: OrdinarySelectionOrigin,
    projection: PaneTypesOrigin,
    dock: Rect,
}

#[derive(Default)]
struct Route {
    owner: Option<Rc<Owner>>,
    offer: Option<DuplicateOffer>,
    painted: Option<Bounds<Pixels>>,
    press: Option<Press>,
}

struct Press {
    focus: Option<FocusHandle>,
    _blur: Option<Subscription>,
}

pub(super) struct DetailsDuplicate {
    route: Rc<RefCell<Route>>,
    _leases: [Subscription; 3],
}

fn roomy(dock: Rect) -> bool {
    dock.width >= MIN_DOCK_WIDTH && dock.height >= MIN_DOCK_HEIGHT
}

impl Route {
    fn owns(&self, owner: &Rc<Owner>) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|now| Rc::ptr_eq(now, owner))
            && self.offer.is_some()
    }

    fn paint(&mut self, owner: &Rc<Owner>, bounds: Option<Bounds<Pixels>>) {
        if self.owns(owner) && self.painted != bounds {
            self.painted = bounds;
            self.press = None;
        }
    }

    fn hits(&self, owner: &Rc<Owner>, position: gpui::Point<Pixels>) -> bool {
        self.owns(owner)
            && self
                .painted
                .is_some_and(|bounds| bounds.contains(&position))
    }
}

impl DetailsDuplicate {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Browser>) -> Self {
        let activation = cx.observe_window_activation(window, |browser, _, _| {
            browser.details_duplicate.revoke();
        });
        let visibility = cx.observe_window_visibility(window, |browser, _, _, _| {
            browser.details_duplicate.revoke();
        });
        let bounds = cx.observe_window_bounds(window, |browser, _, _| {
            browser.details_duplicate.revoke();
        });
        Self {
            route: Default::default(),
            _leases: [activation, visibility, bounds],
        }
    }

    pub(super) fn revoke(&self) {
        self.route.borrow_mut().press = None;
    }
}

impl Browser {
    fn duplicate_details_dock(&self, dock: Option<Rect>, window: &Window) -> Option<Rect> {
        let dock = dock.filter(|dock| roomy(*dock))?;
        if !window.is_visible()
            || !window.is_window_active()
            || self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.type_picker.is_some()
            || self.sort_menu.is_some()
            || self.dock_drag.is_some()
            || self.dock_resize.is_some()
            || self.resize.is_some()
            || self.sidebar.grabbing()
            || self.tab_motion.grabbing()
            || self.marquee.is_some()
        {
            return None;
        }
        #[cfg(test)]
        if self
            .native_tags
            .as_ref()
            .is_some_and(browser_tags_test::Fixture::owns_input)
        {
            return None;
        }
        Some(dock)
    }

    fn details_duplicate_owner_current(&self, owner: &Owner, window: &Window) -> bool {
        self.duplicate_details_dock(
            self.file_frame(window).panel(Panel::Dock(Dock::Details)),
            window,
        ) == Some(owner.dock)
            && self.state.is_folder_types_current(&owner.projection)
            && self
                .state
                .ordinary_selection_origin()
                .is_some_and(|(now, row)| now == owner.selection && row.kind == Kind::File)
    }

    pub(super) fn sync_details_duplicate(&self, frame: &FileFrame, visible: bool, window: &Window) {
        let dock = visible
            .then(|| frame.panel(Panel::Dock(Dock::Details)))
            .flatten();
        let state = self
            .duplicate_details_dock(dock, window)
            .zip(self.state.ordinary_selection_origin())
            .filter(|(_, (_, row))| row.kind == Kind::File);
        let mut route = self.details_duplicate.route.borrow_mut();
        let Some((dock, (selection, _))) = state else {
            *route = Route::default();
            return;
        };
        if route.owner.as_ref().is_some_and(|owner| {
            owner.dock == dock
                && owner.selection == selection
                && self.state.is_folder_types_current(&owner.projection)
        }) {
            return;
        }
        *route = match (self.state.folder_types_origin(), self.duplicate_offer()) {
            (Some(projection), Some(offer)) => Route {
                owner: Some(Rc::new(Owner {
                    selection,
                    projection,
                    dock,
                })),
                offer: Some(offer),
                ..Route::default()
            },
            _ => Route::default(),
        };
    }

    fn details_duplicate_down(
        &mut self,
        owner: &Rc<Owner>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.details_duplicate.revoke();
        if event.button != MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || !self
                .details_duplicate
                .route
                .borrow()
                .hits(owner, event.position)
            || !self.details_duplicate_owner_current(owner, window)
        {
            return;
        }
        let focus = window.focused(cx);
        let blur = focus.as_ref().map(|focus| {
            cx.on_blur(focus, window, |browser, _, _| {
                browser.details_duplicate.revoke()
            })
        });
        self.details_duplicate.route.borrow_mut().press = Some(Press { focus, _blur: blur });
    }

    fn details_duplicate_up(
        &mut self,
        owner: &Rc<Owner>,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let approved = {
            let mut route = self.details_duplicate.route.borrow_mut();
            let press = route.press.take();
            route.hits(owner, event.position)
                && press.is_some_and(|press| press.focus == window.focused(cx))
        };
        if !approved
            || event.button != MouseButton::Left
            || event.click_count != 1
            || event.modifiers.modified()
            || !self.details_duplicate_owner_current(owner, window)
        {
            return;
        }
        let offer = {
            let mut route = self.details_duplicate.route.borrow_mut();
            route.owner = None;
            route.painted = None;
            route.offer.take()
        };
        if let Some(offer) = offer {
            self.open_duplicate_dialog(offer, window, cx);
        }
    }

    pub(super) fn details_duplicate_control(
        &self,
        shown: &wanderer_gpui::navigation::Row,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (_, actual) = self.state.ordinary_selection_origin()?;
        if !std::ptr::eq(shown, actual) {
            return None;
        }
        let route = &self.details_duplicate.route;
        let owner = route.borrow().owner.clone()?;
        let down = owner.clone();
        let up = owner.clone();
        let paint = route.clone();
        let palette = workspace_palette::get(cx);
        Some(
            button(cx, "details-duplicate", "Duplicate…")
                .relative()
                .min_w_0()
                .flex_shrink_0()
                .border_1()
                .border_color(rgb(palette.control_border))
                .bg(rgb(palette.control))
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .role(gpui::Role::Button)
                .aria_label("Duplicate…")
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |browser, event, window, cx| {
                        browser.details_duplicate_down(&down, event, window, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |browser, event, window, cx| {
                        browser.details_duplicate_up(&up, event, window, cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|browser, _, _, _| browser.details_duplicate.revoke()),
                )
                .on_hover(cx.listener(|browser, inside, _, _| {
                    if !inside {
                        browser.details_duplicate.revoke();
                    }
                }))
                .child(
                    canvas(
                        move |bounds, window, _| {
                            paint.borrow_mut().paint(
                                &owner,
                                crate::details_quick_preview::fully_painted(
                                    bounds,
                                    window.content_mask().bounds,
                                ),
                            );
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_duplicate_requires_extra_room_not_available_in_a_shallow_preview_dock() {
        let mut dock = Rect {
            x: 0.,
            y: 0.,
            width: 154.,
            height: 374.,
        };
        assert!(roomy(dock));
        dock.height -= 1.;
        assert!(!roomy(dock));
        dock.height += 1.;
        dock.width -= 1.;
        assert!(!roomy(dock));
    }
}
