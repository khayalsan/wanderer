//! Mouse-only, passive view-switch hints. GPUI's stock `Div::tooltip` also
//! consumes touch long presses; these segments keep their existing input.
use super::*;
use gpui::{AnyTooltip, AnyView, Bounds, Pixels, Point, Size, Subscription, Task};
use std::{cell::RefCell, rc::Weak};
use wanderer_gpui::panes::ActiveFolderOrigin;

const DELAY: Duration = Duration::from_millis(500);
type Owner = Rc<RefCell<Hover>>;

#[derive(Clone, PartialEq)]
struct Source {
    folder: ActiveFolderOrigin,
    clipped: Bounds<Pixels>,
    viewport: Size<Pixels>,
    scale: f32,
    palette: Palette,
    caption: SharedString,
}

impl Source {
    fn contains_hover(&self, window: &Window) -> bool {
        self.clipped.size.width > px(0.)
            && self.clipped.size.height > px(0.)
            && window.is_visible()
            && window.is_window_active()
            && window.is_window_hovered()
            && !window.last_input_was_keyboard()
            && window.viewport_size() == self.viewport
            && window.scale_factor() == self.scale
            && self.clipped.contains(&window.mouse_position())
    }
}

#[derive(Default)]
struct Hover {
    source: Option<Source>,
    stage: Stage,
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Waiting {
        receipt: Rc<()>,
        _timer: Task<()>,
    },
    Shown {
        position: Point<Pixels>,
        view: AnyView,
    },
}

impl Hover {
    fn invalidate(&mut self) -> bool {
        matches!(std::mem::take(&mut self.stage), Stage::Shown { .. })
    }

    fn pending(&self, receipt: &Rc<()>) -> bool {
        matches!(&self.stage, Stage::Waiting { receipt: live, .. } if Rc::ptr_eq(live, receipt))
    }
}

// These observers live only as long as the drawn segment. They revoke on
// the actual window event, including blur/resize away and back between paints.
struct Mount {
    owner: Owner,
    _activation: Subscription,
    _bounds: Subscription,
    _visibility: Subscription,
}

impl Mount {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            owner: Owner::default(),
            _activation: cx.observe_window_activation(window, |mount, window, _| {
                if !window.is_window_active() {
                    mount.clear(window);
                }
            }),
            _bounds: cx.observe_window_bounds(window, |mount, window, _| mount.clear(window)),
            _visibility: cx.observe_window_visibility(window, |mount, visibility, window, _| {
                if !visibility.is_visible() {
                    mount.clear(window);
                }
            }),
        }
    }

    fn clear(&self, window: &mut Window) {
        if self.owner.borrow_mut().invalidate() {
            window.refresh();
        }
    }
}

pub(super) fn caption(title: &'static str, chord: Option<&str>) -> SharedString {
    match chord {
        Some(chord) => format!("{title} ({chord})").into(),
        None => title.into(),
    }
}

struct Tip(SharedString, Palette);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(self.1.control_border))
            .bg(rgb(self.1.control))
            .text_color(rgb(self.1.ink))
            .text_xs()
            .child(self.0.clone())
    }
}

pub(super) fn decorate(
    segment: Stateful<Div>,
    browser: gpui::WeakEntity<Browser>,
    folder: ActiveFolderOrigin,
    caption: SharedString,
    palette: Palette,
) -> Stateful<Div> {
    // The sibling Canvas only records existing clipped geometry. It adds no
    // hitbox or semantics; the original segment remains the hover/click target.
    let painted = Rc::new(RefCell::new(None::<Weak<RefCell<Hover>>>));
    let current = painted.clone();
    let hover = painted.clone();
    let press = painted.clone();
    let revoke = |painted: &RefCell<Option<Weak<RefCell<Hover>>>>, window: &mut Window| {
        if let Some(owner) = painted.borrow().as_ref().and_then(Weak::upgrade)
            && owner.borrow_mut().invalidate()
        {
            window.refresh();
        }
    };
    segment
        .child(
            canvas(
                move |bounds, window, cx| {
                    let source = Source {
                        folder,
                        clipped: bounds.intersect(&window.content_mask().bounds),
                        viewport: window.viewport_size(),
                        scale: window.scale_factor(),
                        palette,
                        caption,
                    };
                    let owner = window.use_state(cx, Mount::new).read(cx).owner.clone();
                    current.replace(Some(Rc::downgrade(&owner)));
                    let mut state = owner.borrow_mut();
                    if state.source.as_ref() != Some(&source) || !source.contains_hover(window) {
                        state.invalidate();
                    }
                    state.source = Some(source.clone());
                    if let Stage::Shown { position, view } = &state.stage {
                        let owner = Rc::downgrade(&owner);
                        window.set_tooltip(AnyTooltip {
                            view: view.clone(),
                            mouse_position: *position,
                            check_visible_and_update: Rc::new(move |_, window, _| {
                                let Some(owner) = owner.upgrade() else {
                                    return false;
                                };
                                let mut state = owner.borrow_mut();
                                let live = state.source.as_ref() == Some(&source)
                                    && source.contains_hover(window);
                                if !live {
                                    state.invalidate();
                                }
                                live && matches!(state.stage, Stage::Shown { .. })
                            }),
                        });
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_hover(move |entered, window, _| {
            if !entered {
                revoke(&hover, window);
            }
        })
        .on_any_mouse_down(move |_, window, _| revoke(&press, window))
        .on_mouse_move(move |event, window, cx| {
            let Some(owner) = painted.borrow().as_ref().and_then(Weak::upgrade) else {
                return;
            };
            if event.pressed_button.is_some() || cx.has_active_drag() {
                if owner.borrow_mut().invalidate() {
                    window.refresh();
                }
                return;
            }
            let mut state = owner.borrow_mut();
            let Some(source) = state
                .source
                .clone()
                .filter(|source| source.contains_hover(window))
            else {
                return;
            };
            if !matches!(state.stage, Stage::Idle) {
                return;
            }
            let receipt = Rc::new(());
            let timer = window.spawn(cx, {
                let owner = Rc::downgrade(&owner);
                let receipt = receipt.clone();
                let browser = browser.clone();
                async move |cx| {
                    cx.background_executor().timer(DELAY).await;
                    let Some(owner) = owner.upgrade() else { return };
                    let _ = cx.update(|window, cx| {
                        let mut state = owner.borrow_mut();
                        if !state.pending(&receipt) {
                            return;
                        }
                        let live = state.source.as_ref() == Some(&source)
                            && source.contains_hover(window)
                            && !cx.has_active_drag()
                            && browser.upgrade().is_some_and(|browser| {
                                let this = browser.read(cx);
                                this.state.is_active_folder_current(&source.folder)
                                    && !this.file_keyboard_blocked()
                            });
                        if !live {
                            state.invalidate();
                            return;
                        }
                        state.stage = Stage::Shown {
                            position: window.mouse_position(),
                            view: cx.new(|_| Tip(source.caption.clone(), source.palette)).into(),
                        };
                        window.refresh();
                    });
                }
            });
            state.stage = Stage::Waiting {
                receipt,
                _timer: timer,
            };
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_has_no_suffix_for_an_unbound_shortcut() {
        assert_eq!(caption("Grid view", None).as_ref(), "Grid view");
        assert_eq!(
            caption("List view", Some("Ctrl+Shift+8")).as_ref(),
            "List view (Ctrl+Shift+8)"
        );
    }

    #[test]
    fn revoked_or_other_segment_receipts_cannot_complete_a_new_hover() {
        let mut list = Hover::default();
        let mut grid = Hover::default();
        let old = Rc::new(());
        let arm = |state: &mut Hover, receipt: &Rc<()>| {
            state.stage = Stage::Waiting {
                receipt: receipt.clone(),
                _timer: Task::ready(()),
            };
        };
        arm(&mut list, &old);
        assert!(list.pending(&old));
        assert!(!grid.pending(&old));
        assert!(!list.invalidate()); // pending: no visible tooltip needs repaint
        let new = Rc::new(());
        arm(&mut list, &new);
        let other = Rc::new(());
        arm(&mut grid, &other);
        assert!(!list.pending(&old));
        assert!(!list.pending(&other));
        assert!(list.pending(&new));
        assert!(grid.pending(&other));
        assert!(!grid.invalidate());
        assert!(list.pending(&new));
    }
}
