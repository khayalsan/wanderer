//! Linux X11 adapter for applying a completed Sizes report. No worker or file action.
use super::*;
use crate::viewport_fence::{Fence, Readiness, ScrollStamp};
use gpui::{
    KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
};

#[derive(Clone)]
pub(super) struct Painted {
    pub pane: PaneId,
    pub tab: u64,
    pub origin: VisualSelectionOrigin,
    pub order: Arc<[usize]>,
    pub scroll: UniformListScrollHandle,
    pub bounds: Bounds<Pixels>,
    stamp: ScrollStamp,
}

impl Painted {
    fn same_view(&self, other: &Self) -> bool {
        self.pane == other.pane
            && self.tab == other.tab
            && self.bounds == other.bounds
            && self.stamp == other.stamp
            && Arc::ptr_eq(&self.order, &other.order)
            && Rc::ptr_eq(&self.scroll.0, &other.scroll.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Keys {
    Available,
    Armed,
    Blocked,
}

impl Keys {
    fn initial(a_already_observed_down: bool) -> Self {
        if a_already_observed_down {
            Self::Blocked
        } else {
            Self::Available
        }
    }

    fn interrupted(self) -> Self {
        match self {
            Self::Armed => Self::Blocked,
            other => other,
        }
    }

    fn observe_down(self, key: &str, modified: bool) -> Self {
        match (key, modified, self) {
            // An A before M disqualifies this menu; its repeated downs cannot
            // become confirmation after a late M, even across fake key ups.
            ("a", _, Self::Available) => Self::Blocked,
            ("m" | "a", false, _) => self,
            _ => self.interrupted(),
        }
    }

    fn arm(self, fresh_m: bool) -> Self {
        if self == Self::Available && fresh_m {
            Self::Armed
        } else {
            self
        }
    }

    fn confirm(self, fresh_a: bool) -> bool {
        self == Self::Armed && fresh_a
    }
}

pub(super) struct Candidate {
    pub id: Rc<()>,
    paint: Painted,
    order: folder_usage_view::ReportedSort,
    keys: Rc<Cell<Keys>>,
}

impl Candidate {
    pub(super) fn label(&self) -> &'static str {
        match self.keys.get() {
            Keys::Available => "Use measured sizes · M, then A",
            Keys::Armed => "Press A to apply · Esc cancels",
            Keys::Blocked => "Use measured sizes · reopen for keys",
        }
    }

    pub(super) fn explanation(&self) -> &'static str {
        match self.keys.get() {
            Keys::Available => "Press M to prepare, then A to apply.",
            Keys::Armed => "Press A to apply measured folder sizes. Escape cancels.",
            Keys::Blocked => "Keyboard confirmation canceled. Reopen Sort to try again.",
        }
    }
}

#[derive(Default)]
struct Observed {
    installed: bool,
    pointer: Fence<()>,
    paint: Option<Painted>,
    mouse: Option<(Rc<()>, MouseDownEvent)>,
    m_down: bool,
    a_down: bool,
    fresh_m: bool,
    fresh_a: bool,
    // One scope per open menu. Never create or apply a command here.
    keys: Option<std::rc::Weak<Cell<Keys>>>,
}

impl Observed {
    fn change_keys(&self, update: impl FnOnce(Keys) -> Keys) -> bool {
        let Some(keys) = self.keys.as_ref().and_then(std::rc::Weak::upgrade) else {
            return false;
        };
        let next = update(keys.get());
        keys.replace(next) != next
    }

    fn observe_key_down(&mut self, key: &str, modified: bool) -> bool {
        self.fresh_m = key == "m" && !std::mem::replace(&mut self.m_down, true);
        self.fresh_a = key == "a" && !std::mem::replace(&mut self.a_down, true);
        self.change_keys(|keys| keys.observe_down(key, modified))
    }

    fn interrupt(&self) -> bool {
        self.change_keys(Keys::interrupted)
    }
}

#[derive(Clone)]
pub(super) struct Tracker {
    state: Rc<std::cell::RefCell<Observed>>,
    _interceptor: Rc<Subscription>,
}

impl Tracker {
    pub(super) fn x11(window: &mut Window, cx: &mut Context<Browser>) -> Option<Self> {
        if cx.compositor_name() != "X11" {
            return None;
        }
        let observed = Rc::new(std::cell::RefCell::new(Observed::default()));
        let before_keys = observed.clone();
        let id = window.window_handle().window_id();
        let interceptor = cx.intercept_keystrokes(move |event, window, _| {
            if window.window_handle().window_id() != id {
                return;
            }
            if before_keys
                .borrow_mut()
                .observe_key_down(&event.keystroke.key, event.keystroke.modifiers.modified())
            {
                window.refresh();
            }
        });
        let deactivate = observed.clone();
        cx.observe_window_activation(window, move |_, window, _| {
            if !window.is_window_active() {
                let mut state = deactivate.borrow_mut();
                state.pointer.blur();
                state.paint = None;
                state.mouse = None;
                state.change_keys(|_| Keys::Blocked);
                state.fresh_m = false;
                state.fresh_a = false;
            }
        })
        .detach();
        Some(Self {
            state: observed,
            _interceptor: Rc::new(interceptor),
        })
    }

    pub(super) fn capture(&self) -> Div {
        let state = self.state.clone();
        div().absolute().inset_0().child(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    {
                        let mut current = state.borrow_mut();
                        if !current.installed {
                            current.installed = true;
                            current.pointer.seed_before_input();
                        }
                        current.paint = None;
                    }
                    let down = state.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
                        if phase == DispatchPhase::Capture {
                            let mut current = down.borrow_mut();
                            current.pointer.down(event, None);
                            current.mouse = None;
                            if current.interrupt() {
                                window.refresh();
                            }
                        }
                    });
                    let up = state.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _| {
                        let mut current = up.borrow_mut();
                        match phase {
                            DispatchPhase::Capture => {
                                current.pointer.up(event, None);
                                if current.interrupt() {
                                    window.refresh();
                                }
                                if event.button != MouseButton::Left {
                                    current.mouse = None;
                                }
                            }
                            DispatchPhase::Bubble => {
                                current.pointer.finish_release();
                                current.mouse = None;
                            }
                        }
                    });
                    let motion = state.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
                        if phase == DispatchPhase::Capture {
                            let mut current = motion.borrow_mut();
                            if current.interrupt() {
                                window.refresh();
                            }
                            if current.mouse.as_ref().is_some_and(|(_, down)| {
                                event.pressed_button != Some(MouseButton::Left)
                                    || (event.position.x - down.position.x).abs() > px(5.)
                                    || (event.position.y - down.position.y).abs() > px(5.)
                            }) {
                                current.mouse = None;
                            }
                        }
                    });
                    let wheel = state.clone();
                    window.on_mouse_event(move |_: &ScrollEvent, phase, window, _| {
                        if phase == DispatchPhase::Capture {
                            let mut current = wheel.borrow_mut();
                            current.pointer.wheel();
                            current.mouse = None;
                            if current.interrupt() {
                                window.refresh();
                            }
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    /// Only an entirely visible, unscrolled, settled canvas is admitted. This
    /// intentionally does not anchor the contents of a scrollable viewport.
    fn full_stamp(pointer: &Fence<()>, scroll: &UniformListScrollHandle) -> Option<ScrollStamp> {
        let handle = scroll.0.borrow();
        let zero = point(px(0.), px(0.));
        let offset = handle.base_handle.offset();
        let max = handle.base_handle.max_offset();
        (offset == zero && max == zero)
            .then(|| pointer.stamp(offset, max, handle.deferred_scroll_to_item.is_some()))
            .flatten()
    }

    pub(super) fn paint(
        &self,
        pane: PaneId,
        tab: u64,
        origin: &VisualSelectionOrigin,
        order: &Arc<[usize]>,
        scroll: &UniformListScrollHandle,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) {
        let mut state = self.state.borrow_mut();
        if !state.installed
            || !window.is_window_active()
            || bounds != bounds.intersect(&window.content_mask().bounds)
        {
            return;
        }
        let Some(stamp) = Self::full_stamp(&state.pointer, scroll) else {
            return;
        };
        state.paint = Some(Painted {
            pane,
            tab,
            origin: origin.clone(),
            order: order.clone(),
            scroll: scroll.clone(),
            bounds,
            stamp,
        });
    }

    fn snapshot(&self) -> Option<Painted> {
        let state = self.state.borrow();
        let paint = state.paint.as_ref()?;
        if (state.pointer.readiness() != Readiness::Idle)
            || Self::full_stamp(&state.pointer, &paint.scroll) != Some(paint.stamp)
        {
            return None;
        }
        Some(paint.clone())
    }
}

impl Browser {
    fn measured_input_clear(&self, window: &Window, cx: &Context<Self>) -> bool {
        window.is_window_active()
            && self.focus.is_focused(window)
            && !self.workspace_modal_open()
            && self.row_menu.is_none()
            && self.type_picker.is_none()
            && self.marquee.is_none()
            && self.resize.is_none()
            && self.dock_resize.is_none()
            && self.dock_drag.is_none()
            && !self.tab_motion.grabbing()
            && !self.sidebar.grabbing()
            && self
                .terminal
                .as_ref()
                .is_none_or(|terminal| !terminal.resizing())
            && window.captured_hitbox().is_none()
            && !cx.has_active_drag()
    }

    fn exact_measured_paint(&self) -> Option<Painted> {
        let paint = self.measured_tracker.as_ref()?.snapshot()?;
        let active = self.state.active_id();
        let tab = self.state.active().tab();
        (paint.pane == active
            && paint.tab == tab.id
            && tab.view.sort == Sort::Size
            && !tab.pending
            && self.state.is_visual_selection_current(&paint.origin)
            && Arc::ptr_eq(&tab.display_order(), &paint.order)
            && self
                .scroll
                .get(&(active, tab.id))
                .is_some_and(|scroll| Rc::ptr_eq(&scroll.0, &paint.scroll.0)))
        .then_some(paint)
    }

    pub(super) fn propose_measured_sort(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Candidate> {
        if !self.measured_input_clear(window, cx) {
            return None;
        }
        let paint = self.exact_measured_paint()?;
        let order = self.propose_reported_order()?;
        let mut state = self.measured_tracker.as_ref()?.state.borrow_mut();
        let keys = Rc::new(Cell::new(Keys::initial(state.a_down)));
        state.keys = Some(Rc::downgrade(&keys));
        Some(Candidate {
            id: Rc::new(()),
            paint,
            order,
            keys,
        })
    }

    fn commit_measured_sort(
        &mut self,
        id: &Rc<()>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.measured_input_clear(window, cx) {
            return false;
        }
        let Some(paint) = self.exact_measured_paint() else {
            return false;
        };
        let Some(candidate) = self
            .sort_menu
            .as_ref()
            .and_then(|menu| menu.measured.as_ref())
        else {
            return false;
        };
        if !Rc::ptr_eq(&candidate.id, id) || !candidate.paint.same_view(&paint) {
            return false;
        }
        let namespace = if paint.pane == PaneId::Primary { 0 } else { 1 };
        let Some(next) = self.measured_namespace[namespace].checked_add(1) else {
            return false;
        };
        let Some(candidate) = self
            .sort_menu
            .as_mut()
            .and_then(|menu| menu.measured.take())
        else {
            return false;
        };
        let result = self.commit_reported_order(candidate.order);
        if result == Some(true) {
            self.measured_namespace[namespace] = next;
            self.last_plain_row_click = None;
        }
        if result.is_some() {
            self.sort_menu = None;
            cx.notify();
        }
        result.is_some()
    }

    pub(super) fn measured_mouse_down(&mut self, id: &Rc<()>, event: &MouseDownEvent) {
        let Some(track) = self.measured_tracker.as_ref() else {
            return;
        };
        if event.button != MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || !self
                .sort_menu
                .as_ref()
                .and_then(|menu| menu.measured.as_ref())
                .is_some_and(|current| Rc::ptr_eq(&current.id, id))
        {
            return;
        }
        let mut state = track.state.borrow_mut();
        if state.pointer.readiness() == Readiness::Held && state.pointer.held_count() == 1 {
            state.mouse = Some((id.clone(), event.clone()));
        }
    }

    pub(super) fn measured_mouse_up(
        &mut self,
        id: &Rc<()>,
        event: &MouseUpEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(track) = self.measured_tracker.as_ref() else {
            return;
        };
        let owned = {
            let mut state = track.state.borrow_mut();
            state.mouse.take().is_some_and(|(owner, down)| {
                Rc::ptr_eq(&owner, id)
                    && event.button == MouseButton::Left
                    && !event.modifiers.modified()
                    && event.click_count == 1
                    && state.pointer.take_left(event, &down, event).is_some()
            })
        };
        if owned && self.commit_measured_sort(id, window, cx) {
            cx.stop_propagation();
        }
    }

    pub(super) fn measured_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if !matches!(key, "m" | "a") || event.keystroke.modifiers.modified() {
            return;
        }
        let Some(track) = self.measured_tracker.as_ref() else {
            return;
        };
        let (fresh_m, fresh_a) = {
            let mut state = track.state.borrow_mut();
            (
                std::mem::take(&mut state.fresh_m),
                std::mem::take(&mut state.fresh_a),
            )
        };
        let Some(candidate) = self
            .sort_menu
            .as_ref()
            .and_then(|menu| menu.highlighted_measurement())
        else {
            return;
        };
        let exact = !event.is_held
            && self.measured_input_clear(window, cx)
            && self
                .exact_measured_paint()
                .is_some_and(|now| candidate.paint.same_view(&now));
        if key == "m" {
            if exact && candidate.keys.get() == Keys::Available {
                let next = candidate.keys.get().arm(fresh_m);
                if candidate.keys.replace(next) != next {
                    cx.notify();
                }
            }
            cx.stop_propagation();
        } else {
            // Only distinct, bare A down can commit. Never await/use a key-up
            // for either phase: GPUI X11 can deliver auto-repeat pseudo-ups.
            let confirmed = candidate.keys.replace(Keys::Blocked).confirm(fresh_a);
            let id = candidate.id.clone();
            if confirmed && exact {
                self.commit_measured_sort(&id, window, cx);
            }
            cx.notify();
            cx.stop_propagation();
        }
    }

    pub(super) fn measured_key_up(
        &mut self,
        event: &KeyUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.measured_tracker.as_ref() {
            let mut state = track.state.borrow_mut();
            match event.keystroke.key.as_str() {
                "m" => {
                    state.m_down = false;
                    state.fresh_m = false;
                }
                "a" => {
                    state.a_down = false;
                    state.fresh_a = false;
                }
                _ => {}
            }
        }
    }

    pub(super) fn measured_modifiers(
        &mut self,
        _: &gpui::ModifiersChangedEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .measured_tracker
            .as_ref()
            .is_some_and(|tracker| tracker.state.borrow().interrupt())
        {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fresh_distinct_a_down_can_follow_an_armed_m() {
        let mut state = Observed::default();
        let keys = Rc::new(Cell::new(Keys::initial(false)));
        state.keys = Some(Rc::downgrade(&keys));
        assert!(!state.observe_key_down("m", false));
        assert!(!keys.get().confirm(state.fresh_a));
        keys.set(keys.get().arm(state.fresh_m));
        assert_eq!(keys.get(), Keys::Armed);

        // Simulated GPUI auto-repeat pseudo-up and repeated down. Neither
        // reaches the A-triggered commit route, even if GPUI marks M fresh.
        state.m_down = false;
        assert!(!state.observe_key_down("m", false));
        assert!(state.fresh_m);
        assert!(!keys.get().confirm(state.fresh_a));
        assert_eq!(keys.get().arm(state.fresh_m), Keys::Armed);

        assert!(!state.observe_key_down("a", false));
        assert!(keys.replace(Keys::Blocked).confirm(state.fresh_a));
        state.a_down = false;
        assert!(!state.observe_key_down("a", false));
        assert!(!keys.get().confirm(state.fresh_a));
    }

    #[test]
    fn a_before_m_and_preexisting_a_cannot_confirm_this_menu() {
        let mut state = Observed::default();
        let keys = Rc::new(Cell::new(Keys::initial(false)));
        state.keys = Some(Rc::downgrade(&keys));
        assert!(state.observe_key_down("a", false));
        assert_eq!(keys.get(), Keys::Blocked);
        assert_eq!(Keys::initial(state.a_down), Keys::Blocked);
        state.a_down = false;
        assert!(!state.observe_key_down("m", false));
        assert_eq!(keys.get().arm(state.fresh_m), Keys::Blocked);
        assert!(!keys.get().confirm(true));
    }

    #[test]
    fn unrelated_key_modifiers_or_pointer_interrupt_disarms_but_navigation_before_m_does_not() {
        assert_eq!(Keys::Available.observe_down("down", false), Keys::Available);
        assert_eq!(Keys::Armed.observe_down("down", false), Keys::Blocked);
        assert_eq!(Keys::Armed.observe_down("a", true), Keys::Blocked);
        assert_eq!(Keys::Armed.interrupted(), Keys::Blocked);
        assert_eq!(Keys::Available.arm(false), Keys::Available);
        assert!(!Keys::Blocked.confirm(true));
    }
}
