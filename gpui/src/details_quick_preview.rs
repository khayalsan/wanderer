//! Pointer entry to the existing modal Quick Preview; no source authority.
use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, Pixels};
use std::cell::RefCell;
use wanderer_gpui::{panes::OrdinarySelectionOrigin, quick_preview};

const MIN_DOCK_WIDTH: f32 = 154.;
const MIN_DOCK_HEIGHT: f32 = 332.;

#[derive(Clone, PartialEq)]
struct Owner {
    selection: OrdinarySelectionOrigin,
    path: PathBuf,
    dock: Rect,
}

#[derive(Default)]
struct Route {
    owner: Option<Owner>,
    painted: Option<Bounds<Pixels>>,
    press: Option<Press>,
}

struct Press {
    focus: Option<FocusHandle>,
    _blur: Option<Subscription>,
}

pub(super) struct DetailsQuickPreview {
    route: Rc<RefCell<Route>>,
    _leases: [Subscription; 3],
}

impl Route {
    fn sync(&mut self, owner: Option<Owner>) {
        if self.owner != owner {
            self.owner = owner;
            self.painted = None;
            self.press = None;
        }
    }

    fn paint(&mut self, owner: &Owner, bounds: Option<Bounds<Pixels>>) {
        if self.owner.as_ref() == Some(owner) && self.painted != bounds {
            self.painted = bounds;
            self.press = None;
        }
    }

    fn hits(&self, owner: &Owner, position: gpui::Point<Pixels>) -> bool {
        self.owner.as_ref() == Some(owner)
            && self
                .painted
                .is_some_and(|bounds| bounds.contains(&position))
    }
}

impl DetailsQuickPreview {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Browser>) -> Self {
        let activation = cx.observe_window_activation(window, |browser, _, _| {
            browser.details_quick_preview.revoke();
        });
        let visibility = cx.observe_window_visibility(window, |browser, _, _, _| {
            browser.details_quick_preview.revoke();
        });
        let bounds = cx.observe_window_bounds(window, |browser, _, _| {
            browser.details_quick_preview.revoke();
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

fn roomy(dock: Rect) -> bool {
    dock.width >= MIN_DOCK_WIDTH && dock.height >= MIN_DOCK_HEIGHT
}

pub(super) fn fully_painted(bounds: Bounds<Pixels>, clip: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    (bounds == bounds.intersect(&clip)
        && bounds.size.width >= px(88.)
        && bounds.size.height >= px(24.))
    .then_some(bounds)
}

impl Browser {
    fn details_quick_preview_owner(&self, dock: Option<Rect>, window: &Window) -> Option<Owner> {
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
        let (selection, row) = self.state.ordinary_selection_origin()?;
        let folder = self.state.active().tab().location.as_ref()?;
        if !quick_preview::neighbor_eligible(row)
            || row.path.parent().map(|path| path.as_os_str()) != Some(folder.path.as_os_str())
        {
            return None;
        }
        Some(Owner {
            selection,
            path: row.path.clone(),
            dock,
        })
    }

    pub(super) fn sync_details_quick_preview(
        &self,
        frame: &FileFrame,
        visible: bool,
        window: &Window,
    ) {
        let dock = visible
            .then(|| frame.panel(Panel::Dock(Dock::Details)))
            .flatten();
        self.details_quick_preview
            .route
            .borrow_mut()
            .sync(self.details_quick_preview_owner(dock, window));
    }

    fn details_quick_preview_current(&self, owner: &Owner, window: &Window) -> bool {
        self.details_quick_preview_owner(
            self.file_frame(window).panel(Panel::Dock(Dock::Details)),
            window,
        )
        .as_ref()
            == Some(owner)
    }

    fn details_quick_preview_down(
        &mut self,
        owner: &Owner,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.details_quick_preview.revoke();
        if event.button != MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || !self
                .details_quick_preview
                .route
                .borrow()
                .hits(owner, event.position)
            || !self.details_quick_preview_current(owner, window)
        {
            return;
        }
        let focus = window.focused(cx);
        let blur = focus.as_ref().map(|focus| {
            cx.on_blur(focus, window, |browser, _, _| {
                browser.details_quick_preview.revoke();
            })
        });
        self.details_quick_preview.route.borrow_mut().press = Some(Press { focus, _blur: blur });
    }

    fn details_quick_preview_up(
        &mut self,
        owner: &Owner,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let approved = {
            let mut route = self.details_quick_preview.route.borrow_mut();
            let press = route.press.take();
            route.hits(owner, event.position)
                && press.is_some_and(|press| press.focus == window.focused(cx))
        };
        if approved
            && event.button == MouseButton::Left
            && event.click_count == 1
            && !event.modifiers.modified()
            && self.details_quick_preview_current(owner, window)
        {
            self.toggle_quick_preview(window, cx);
        }
    }

    pub(super) fn details_quick_preview_control(
        &self,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let route = &self.details_quick_preview.route;
        let owner = route.borrow().owner.clone()?;
        let down = owner.clone();
        let up = owner.clone();
        let paint = route.clone();
        let palette = workspace_palette::get(cx);
        Some(
            button(cx, "details-quick-preview", "Quick Preview")
                .relative()
                .min_w_0()
                .flex_shrink_0()
                .border_1()
                .border_color(rgb(palette.control_border))
                .bg(rgb(palette.control))
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .role(gpui::Role::Button)
                .aria_label("Quick Preview")
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |browser, event, window, cx| {
                        browser.details_quick_preview_down(&down, event, window, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |browser, event, window, cx| {
                        browser.details_quick_preview_up(&up, event, window, cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|browser, _, _, _| browser.details_quick_preview.revoke()),
                )
                .on_hover(cx.listener(|browser, inside, _, _| {
                    if !inside {
                        browser.details_quick_preview.revoke();
                    }
                }))
                .child(
                    canvas(
                        move |bounds, window, _| {
                            paint
                                .borrow_mut()
                                .paint(&owner, fully_painted(bounds, window.content_mask().bounds));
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
    fn details_preview_requires_room_and_the_whole_painted_control() {
        let mut dock = Rect {
            x: 0.,
            y: 0.,
            width: 154.,
            height: 332.,
        };
        assert!(roomy(dock));
        dock.height -= 1.;
        assert!(!roomy(dock));
        dock.height += 1.;
        dock.width -= 1.;
        assert!(!roomy(dock));

        let button = Bounds::new(point(px(12.), px(20.)), size(px(104.), px(30.)));
        assert_eq!(fully_painted(button, button), Some(button));
        for clip in [
            Bounds::new(button.origin, size(px(104.), px(29.))),
            Bounds::new(button.origin, size(px(103.), px(30.))),
        ] {
            assert_eq!(fully_painted(button, clip), None);
        }
    }
}
