//! Mouse-only, passive workspace hints. GPUI's stock `Div::tooltip` also
//! consumes touch long presses; these segments keep their existing input.
use super::*;
use gpui::{AnyTooltip, AnyView, Bounds, Pixels, Point, Size, Subscription, Task};
use std::{cell::RefCell, rc::Weak};
use wanderer_gpui::panes::{ActiveFolderOrigin, OrdinarySelectionOrigin};

const DELAY: Duration = Duration::from_millis(500);
type Owner = Rc<RefCell<Hover>>;

#[derive(Clone, PartialEq)]
pub(super) enum Scope {
    Folder(ActiveFolderOrigin),
    Details(OrdinarySelectionOrigin),
    #[cfg(target_os = "linux")]
    CommittedTab(TabSource),
    #[cfg(target_os = "linux")]
    PreviewNeighbor {
        id: u64,
        focus: gpui::FocusHandle,
    },
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
pub(super) struct TabSource {
    pub workspace: u64,
    pub id: wanderer_gpui::workspace::TabId,
    pub location: std::sync::Weak<wanderer_gpui::navigation::Location>,
}

#[cfg(target_os = "linux")]
impl PartialEq for TabSource {
    fn eq(&self, other: &Self) -> bool {
        self.workspace == other.workspace
            && self.id == other.id
            && self.location.ptr_eq(&other.location)
    }
}

#[cfg(target_os = "linux")]
impl TabSource {
    fn current(&self, browser: &Browser) -> bool {
        browser.state.lifetime() == self.workspace
            && !browser.sidebar.grabbing()
            && !browser.tab_motion.grabbing()
            && !browser.tab_motion.animating()
            && browser.state.primary().tabs.iter().any(|tab| {
                tab.id == self.id
                    && !tab.pending
                    && tab.error.is_none()
                    && tab
                        .location
                        .as_ref()
                        .is_some_and(|live| self.location.as_ptr() == Arc::as_ptr(live))
            })
    }
}

#[derive(Clone, PartialEq)]
struct Source {
    scope: Scope,
    clipped: Bounds<Pixels>,
    viewport: Size<Pixels>,
    scale: f32,
    palette: Palette,
    caption: SharedString,
}

impl Source {
    fn contains_hover(&self, window: &Window) -> bool {
        #[cfg(target_os = "linux")]
        if let Scope::PreviewNeighbor { focus, .. } = &self.scope
            && !focus.is_focused(window)
        {
            return false;
        }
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

    fn current(&self, browser: &gpui::WeakEntity<Browser>, window: &Window, cx: &App) -> bool {
        self.contains_hover(window)
            && !cx.has_active_drag()
            && browser.upgrade().is_some_and(|browser| {
                let this = browser.read(cx);
                match &self.scope {
                    Scope::Folder(origin) => {
                        !this.file_keyboard_blocked() && this.state.is_active_folder_current(origin)
                    }
                    #[cfg(target_os = "linux")]
                    Scope::CommittedTab(tab) => !this.file_keyboard_blocked() && tab.current(this),
                    Scope::Details(origin) => {
                        !this.file_keyboard_blocked()
                            && this.details_dock_rendered(&this.file_frame(window))
                            && this
                                .state
                                .ordinary_selection_origin()
                                .is_some_and(|(selection, _)| &selection == origin)
                    }
                    #[cfg(target_os = "linux")]
                    Scope::PreviewNeighbor { id, .. } => {
                        this.preview_neighbor_hint_current(*id, window)
                    }
                }
            })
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
    _focus: Option<Subscription>,
}

impl Mount {
    fn new(focus: Option<&gpui::FocusHandle>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            owner: Owner::default(),
            _activation: cx.observe_window_activation(window, |mount, window, _| {
                if !window.is_window_active() {
                    mount.clear(window);
                }
            }),
            _bounds: cx.observe_window_bounds(window, |mount, window, _| mount.clear(window)),
            _focus: focus
                .map(|focus| cx.on_blur(focus, window, |mount, window, _| mount.clear(window))),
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

struct Tip(SharedString, Palette, bool);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let max_width = px((f32::from(window.viewport_size().width) - 24.).max(64.));
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(self.1.control_border))
            .bg(rgb(self.1.control))
            .text_color(rgb(self.1.ink))
            .text_xs()
            .when(self.2, |tip| tip.max_w(max_width).whitespace_normal())
            .child(self.0.clone())
    }
}

pub(super) fn decorate(
    segment: Stateful<Div>,
    browser: gpui::WeakEntity<Browser>,
    scope: Scope,
    caption: SharedString,
    palette: Palette,
) -> Stateful<Div> {
    // The sibling Canvas only records existing clipped geometry. It adds no
    // hitbox or semantics; the original segment remains the hover/click target.
    let painted = Rc::new(RefCell::new(None::<Weak<RefCell<Hover>>>));
    let current = painted.clone();
    let hover = painted.clone();
    let press = painted.clone();
    let paint_browser = browser.clone();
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
                    let clipped = bounds.intersect(&window.content_mask().bounds);
                    #[cfg(target_os = "linux")]
                    let clipped = if matches!(
                        &scope,
                        Scope::CommittedTab(_) | Scope::PreviewNeighbor { .. }
                    ) && clipped != bounds
                    {
                        // No hints from a partly hidden tab or modal header control.
                        Bounds::new(bounds.origin, Size::default())
                    } else {
                        clipped
                    };
                    let source = Source {
                        scope,
                        clipped,
                        viewport: window.viewport_size(),
                        scale: window.scale_factor(),
                        palette,
                        caption,
                    };
                    let focus = match &source.scope {
                        #[cfg(target_os = "linux")]
                        Scope::PreviewNeighbor { focus, .. } => Some(focus),
                        _ => None,
                    };
                    let owner = window
                        .use_state(cx, |window, cx| Mount::new(focus, window, cx))
                        .read(cx)
                        .owner
                        .clone();
                    current.replace(Some(Rc::downgrade(&owner)));
                    let mut state = owner.borrow_mut();
                    if state.source.as_ref() != Some(&source) || !source.contains_hover(window) {
                        state.invalidate();
                    }
                    state.source = Some(source.clone());
                    if let Stage::Shown { position, view } = &state.stage {
                        let owner = Rc::downgrade(&owner);
                        let browser = paint_browser.clone();
                        window.set_tooltip(AnyTooltip {
                            view: view.clone(),
                            mouse_position: *position,
                            check_visible_and_update: Rc::new(move |_, window, cx| {
                                let Some(owner) = owner.upgrade() else {
                                    return false;
                                };
                                let mut state = owner.borrow_mut();
                                let live = state.source.as_ref() == Some(&source)
                                    && source.contains_hover(window)
                                    && (matches!(&source.scope, Scope::Folder(_))
                                        || source.current(&browser, window, cx));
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
                            && source.current(&browser, window, cx);
                        if !live {
                            state.invalidate();
                            return;
                        }
                        state.stage = Stage::Shown {
                            position: window.mouse_position(),
                            view: cx
                                .new(|_| {
                                    Tip(
                                        source.caption.clone(),
                                        source.palette,
                                        !matches!(&source.scope, Scope::Folder(_)),
                                    )
                                })
                                .into(),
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

    #[cfg(target_os = "linux")]
    #[test]
    fn committed_tab_hints_distinguish_the_exact_snapshot_and_tab() {
        use wanderer_gpui::navigation::Location;
        let open = Arc::new(Location {
            name: "Same".into(),
            display_path: "/synthetic/Same".into(),
            path: "/synthetic/Same".into(),
            parent: Some("/synthetic".into()),
            crumbs: Vec::new(),
            rows: Vec::new(),
            hidden_rows: Vec::new(),
        });
        let replacement = Arc::new((*open).clone());
        let tab = |workspace, id, location: &Arc<Location>| {
            Scope::CommittedTab(TabSource {
                workspace,
                id,
                location: Arc::downgrade(location),
            })
        };
        assert!(tab(1, 2, &open) == tab(1, 2, &open));
        assert!(tab(1, 2, &open) != tab(1, 2, &replacement));
        assert!(tab(1, 2, &open) != tab(1, 3, &open));
        assert!(tab(1, 2, &open) != tab(4, 2, &open));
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
