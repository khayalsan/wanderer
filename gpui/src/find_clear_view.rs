//! Inline Find clear: current painted pointer target, never a key binding.
use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point};
use std::cell::RefCell;
use wanderer_gpui::panes::PaneTypesOrigin;

#[derive(Clone)]
pub(super) struct Offer {
    view: PaneTypesOrigin,
    pane: PaneId,
    input: Entity<FindInput>,
    focus: FocusHandle,
    revision: u64,
    gesture: Rc<RefCell<Gesture>>,
}

#[derive(Default)]
struct Gesture {
    painted: Option<Bounds<Pixels>>,
    press: Option<Press>,
}

struct Press {
    instance: Rc<()>,
    _guards: [Subscription; 4],
}

impl Offer {
    fn revoke(&self) {
        self.gesture.borrow_mut().press = None;
    }

    fn hit(&self, point: Point<Pixels>) -> bool {
        self.gesture
            .borrow()
            .painted
            .is_some_and(|bounds| bounds.contains(&point))
    }
}

fn plain(modifiers: gpui::Modifiers) -> bool {
    !modifiers.control
        && !modifiers.shift
        && !modifiers.alt
        && !modifiers.platform
        && !modifiers.function
}

impl Browser {
    pub(super) fn revoke_inline_find_press(&self) {
        if let Some(offer) = &self.inline_find_offer {
            offer.revoke();
        }
    }

    fn inline_find_inputs(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<(PaneId, Entity<FindInput>, FocusHandle, u64)> {
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        if tab.pending
            || tab.error.is_some()
            || !window.is_visible()
            || !window.is_window_active()
            || self.file_keyboard_blocked()
            || self.marquee.is_some()
            || self.tab_motion.grabbing()
            || self.sidebar.grabbing()
            || cx.has_active_drag()
        {
            return None;
        }
        let width = self.file_frame(window).pane_size(pane).0;
        if !width.is_finite() || width < 176. {
            return None;
        }
        let (input, _) = self.find.get(&(pane, tab.id))?;
        let editor = input.read(cx);
        let focus = if editor.focus.is_focused(window) {
            editor.focus.clone()
        } else if self.focus.is_focused(window) {
            self.focus.clone()
        } else {
            return None;
        };
        Some((
            pane,
            input.clone(),
            focus,
            editor.inline_clear_revision(tab.query())?,
        ))
    }

    fn inline_find_live(&self, offer: &Offer, window: &Window, cx: &Context<Self>) -> bool {
        self.state.is_folder_types_current(&offer.view)
            && self
                .inline_find_inputs(window, cx)
                .as_ref()
                .is_some_and(|inputs| {
                    *inputs
                        == (
                            offer.pane,
                            offer.input.clone(),
                            offer.focus.clone(),
                            offer.revision,
                        )
                })
    }

    fn owns_inline_find_offer(&self, offer: &Offer) -> bool {
        self.inline_find_offer
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(&current.gesture, &offer.gesture))
    }

    pub(super) fn sync_inline_find_clear(&mut self, window: &Window, cx: &Context<Self>) {
        if self
            .inline_find_offer
            .as_ref()
            .is_some_and(|offer| self.inline_find_live(offer, window, cx))
        {
            return;
        }
        self.revoke_inline_find_press();
        self.inline_find_offer = self
            .inline_find_inputs(window, cx)
            .zip(self.state.folder_types_origin())
            .map(|((pane, input, focus, revision), view)| Offer {
                view,
                pane,
                input,
                focus,
                revision,
                gesture: Default::default(),
            });
    }

    fn inline_find_down(
        &mut self,
        offer: &Offer,
        down: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.owns_inline_find_offer(offer) {
            return;
        }
        offer.revoke();
        if down.button != MouseButton::Left
            || down.click_count != 1
            || down.first_mouse
            || !plain(down.modifiers)
            || !offer.hit(down.position)
            || !self.inline_find_live(offer, window, cx)
        {
            return;
        }
        let instance = Rc::new(());
        let gesture = Rc::downgrade(&offer.gesture);
        let owned_instance = Rc::downgrade(&instance);
        let cancel = move || {
            if let Some(gesture) = gesture.upgrade() {
                let mut gesture = gesture.borrow_mut();
                if gesture
                    .press
                    .as_ref()
                    .is_some_and(|press| owned_instance.ptr_eq(&Rc::downgrade(&press.instance)))
                {
                    gesture.press = None;
                }
            }
        };
        let (blur, activate, visible) = (cancel.clone(), cancel.clone(), cancel.clone());
        offer.gesture.borrow_mut().press = Some(Press {
            instance,
            _guards: [
                cx.on_blur(&offer.focus, window, move |_, _, _| blur()),
                cx.observe_window_activation(window, move |_, _, _| activate()),
                cx.observe_window_visibility(window, move |_, _, _, _| visible()),
                cx.observe_window_bounds(window, move |_, _, _| cancel()),
            ],
        });
    }

    fn inline_find_up(
        &mut self,
        offer: &Offer,
        up: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Stale callbacks only carry their own offer, never a successor's press.
        if !self.owns_inline_find_offer(offer) || offer.gesture.borrow_mut().press.take().is_none()
        {
            return;
        }
        if up.button != MouseButton::Left
            || up.click_count != 1
            || !plain(up.modifiers)
            || !offer.hit(up.position)
            || !self.inline_find_live(offer, window, cx)
        {
            return;
        }
        let tab = self.state.active_mut().tab_mut();
        let key = (offer.pane, tab.id);
        if !tab.clear_inline_find() {
            return;
        }
        self.inline_find_offer = None;
        self.last_plain_row_click = None;
        self.reset_find_scroll(key);
        let focus = offer.input.update(cx, |editor, cx| {
            editor.clear_inline_value(window, cx);
            editor.focus.clone()
        });
        if !focus.is_focused(window) {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn inline_find_clear(
        &self,
        pane: PaneId,
        input: &Entity<FindInput>,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let offer = self
            .inline_find_offer
            .as_ref()
            .filter(|offer| offer.pane == pane && offer.input == *input)?
            .clone();
        let (down, up, outside, hover) =
            (offer.clone(), offer.clone(), offer.clone(), offer.clone());
        let palette = workspace_palette::get(cx);
        Some(
            button(cx, "clear-inline-find", "Clear")
                .relative()
                .flex_shrink_0()
                .border_1()
                .border_color(rgb(palette.control_border))
                .bg(rgb(palette.control))
                .text_color(rgb(palette.ink))
                .text_xs()
                .role(gpui::Role::Button)
                .aria_label("Clear Find query")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        cx.stop_propagation();
                        this.inline_find_down(&down, event, window, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        cx.stop_propagation();
                        this.inline_find_up(&up, event, window, cx);
                    }),
                )
                .on_mouse_up_out(MouseButton::Left, move |_, _, _| outside.revoke())
                .on_hover(move |inside, _, _| {
                    if !inside {
                        hover.revoke();
                    }
                })
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let painted = (bounds
                                == bounds.intersect(&window.content_mask().bounds)
                                && bounds.size.width >= px(32.)
                                && bounds.size.height >= px(24.))
                            .then_some(bounds);
                            let mut gesture = offer.gesture.borrow_mut();
                            if gesture.painted != painted {
                                gesture.painted = painted;
                                gesture.press = None;
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
    }
}
