//! Current crumb only: project a committed public listing; no I/O until an explicit choice.
use super::*;
use gpui::{ClickEvent, KeyDownEvent, KeyUpEvent, Pixels, Point, ScrollHandle};
use std::{cell::RefCell, path::Path};
use title_toolbar::{MeasuredRail, NavItem, RailKey};
use wanderer_gpui::{navigation::Location, panes::ActiveFolderOrigin};

const DISPLAY_LIMIT: usize = 32;
const ROW_HEIGHT: f32 = 32.;
const HEADER: f32 = 40.;
const FOOTER: f32 = 30.;
const INSET: f32 = 8.;
const WIDTH: f32 = 260.;

type AnchorFrame = Rc<Cell<Option<Bounds<Pixels>>>>;
type PaintedRows = Rc<RefCell<RowPaint>>;

#[derive(Clone, Copy, Debug, PartialEq)]
struct PaintWitness {
    bounds: Bounds<Pixels>,
    epoch: u64,
}

struct RowPaint {
    rows: Vec<Option<Bounds<Pixels>>>,
    epoch: u64,
}

impl RowPaint {
    fn new(count: usize) -> Self {
        Self {
            rows: vec![None; count],
            epoch: 0,
        }
    }

    fn note(&mut self, index: usize, visible: Option<Bounds<Pixels>>) {
        let last = &mut self.rows[index];
        if *last != visible {
            *last = visible;
            self.epoch = self
                .epoch
                .checked_add(1)
                .expect("crumb row geometry generations exhausted");
        }
    }

    fn witness(&self, index: usize) -> Option<PaintWitness> {
        self.rows
            .get(index)
            .copied()
            .flatten()
            .map(|bounds| PaintWitness {
                bounds,
                epoch: self.epoch,
            })
    }
}

#[derive(Clone, PartialEq)]
struct Rail {
    key: RailKey,
    plan: MeasuredRail,
}

pub(super) struct Picker {
    anchor: FocusHandle,
    frame: AnchorFrame,
    rail: Option<Rail>,
    popup: Option<Popup>,
    next: u64,
    _window_leases: [Subscription; 3],
    // Outer Option means this private route consumed key-down. Inner None
    // means revoked. Do not expose a held Enter to the underlying file pane
    // just because Escape, resizing, outside click or a stale origin hid us.
    enter: Option<Option<EnterPress>>,
}

struct Popup {
    id: u64,
    focus: FocusHandle,
    origin: ActiveFolderOrigin,
    location: Arc<Location>,
    anchor: Bounds<Pixels>,
    rail: Rail,
    choices: Vec<usize>,
    count: usize,
    cursor: usize,
    scroll: ScrollHandle,
    painted: PaintedRows,
    pointer: Option<PointerPress>,
    _blur: Subscription,
}

struct PointerPress {
    cursor: usize,
    point: Point<Pixels>,
    paint: PaintWitness,
    offset: Point<Pixels>,
}

struct EnterPress {
    popup: u64,
    cursor: usize,
    paint: PaintWitness,
    offset: Point<Pixels>,
}

impl Picker {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Browser>) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.close_crumb_picker(false, window, cx);
            }
        });
        let visibility = cx.observe_window_visibility(window, |this, _, window, cx| {
            this.close_crumb_picker(false, window, cx);
        });
        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            this.close_crumb_picker(false, window, cx);
        });
        Self {
            anchor: cx.focus_handle().tab_stop(false),
            frame: Default::default(),
            rail: None,
            popup: None,
            next: 0,
            _window_leases: [activation, visibility, bounds],
            enter: None,
        }
    }

    pub(super) fn begin_frame(&mut self) -> Option<Bounds<Pixels>> {
        let last = self.frame.get();
        self.frame = Default::default();
        last
    }

    pub(super) fn open(&self) -> bool {
        self.popup.is_some()
    }

    pub(super) fn owns_input(&self, window: &Window) -> bool {
        self.open() || self.enter.is_some() || self.anchor.is_focused(window)
    }

    fn revoke(&mut self) {
        if let Some(pending) = &mut self.enter {
            *pending = None;
        }
        if let Some(popup) = &mut self.popup {
            popup.pointer = None;
        }
    }
}

fn is_public_child(parent: &Path, row: &navigation::Row) -> bool {
    row.kind == Kind::Folder && row.path.parent().map(Path::as_os_str) == Some(parent.as_os_str())
}

fn child_options(location: &Location) -> (Vec<usize>, usize) {
    let mut choices = Vec::new();
    let mut count = 0;
    // The native checked listing is already sorted by folder/name; keep its
    // order independently of the display pane's Find, Types and sort state.
    for (index, row) in location.rows.iter().enumerate() {
        if is_public_child(&location.path, row) {
            count += 1;
            if choices.len() < DISPLAY_LIMIT {
                choices.push(index);
            }
        }
    }
    (choices, count)
}

fn plain_mouse(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Mouse(m)
        if m.down.button == gpui::MouseButton::Left
           && m.up.button == gpui::MouseButton::Left
           && m.down.click_count == 1 && m.up.click_count == 1
           && !m.down.first_mouse
           && !m.down.modifiers.modified() && !m.up.modifiers.modified())
}

fn popup_rect(anchor: Bounds<Pixels>, window: &Window) -> Option<(f32, f32, f32, f32)> {
    let size = window.viewport_size();
    let width = WIDTH.min(f32::from(size.width) - 2. * INSET);
    let left =
        f32::from(anchor.left()).clamp(INSET, (f32::from(size.width) - width - INSET).max(INSET));
    let top = f32::from(anchor.bottom()) + 5.;
    let height = (f32::from(size.height) - top - INSET).min(360.);
    (width >= 148. && height >= 2. + HEADER + ROW_HEIGHT + FOOTER)
        .then_some((left, top, width, height))
}

impl Browser {
    fn crumb_base_current(
        &self,
        origin: &ActiveFolderOrigin,
        location: &Arc<Location>,
        window: &Window,
    ) -> bool {
        window.is_visible()
            && window.is_window_active()
            && !self.other_workspace_modal_open()
            && self.workspace_dialog.is_none()
            && self.row_menu.is_none()
            && self.type_picker.is_none()
            && self.sort_menu.is_none()
            && !self.sidebar.grabbing()
            && !self.tab_motion.grabbing()
            && self.dock_drag.is_none()
            && self.dock_resize.is_none()
            && self.resize.is_none()
            && self.marquee.is_none()
            && self.state.is_active_folder_current(origin)
            && self
                .state
                .active()
                .tab()
                .location
                .as_ref()
                .is_some_and(|live| Arc::ptr_eq(live, location))
    }

    pub(super) fn bind_current_crumb(
        &self,
        mut item: NavItem,
        origin: ActiveFolderOrigin,
        location: &Arc<Location>,
        cx: &Context<Self>,
    ) -> NavItem {
        let marked = self.crumb_picker.frame.clone();
        let frame = marked.clone();
        let location = location.clone();
        let palette = workspace_palette::get(cx);
        let expected = self.crumb_picker.popup.as_ref().map(|p| (p.id, p.anchor));
        let weak = cx.entity().downgrade();
        item.control = item.control
            .relative()
            .role(gpui::Role::Button)
            .aria_label(format!("Folders in {}", location.display_path))
            .aria_expanded(expected.is_some())
            .track_focus(&self.crumb_picker.anchor)
            .cursor_pointer()
            .focus_visible(|style| style.bg(rgb(palette.control_hover)))
            .hover(|style| style.bg(rgb(palette.control_hover)))
            .child(
                div().absolute().right(px(1.)).top(px(12.))
                    .child(svg()
                        .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="m2 4 4 4 4-4" fill="none" stroke="black" stroke-width="2" stroke-linecap="round"/></svg>"#.as_slice())
                        .size(px(6.)).text_color(rgb(palette.muted))),
            )
            .child(canvas(
                move |bounds, window, _| {
                    let clipped = bounds.intersect(&window.content_mask().bounds);
                    let anchor = (bounds == clipped
                        && bounds.size.width >= px(22.)
                        && bounds.size.height >= px(20.)
                        && popup_rect(bounds, window).is_some()).then_some(bounds);
                    marked.set(anchor);
                    if let Some((id, expected)) = expected
                        && anchor != Some(expected)
                    {
                        let weak = weak.clone();
                        window.on_next_frame(move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if this.crumb_picker.popup.as_ref().is_some_and(|popup| popup.id == id)
                                    && this.crumb_picker.frame.get() != Some(expected)
                                {
                                    this.close_crumb_picker(false, window, cx);
                                }
                            });
                        });
                    }
                },
                |_, (), _, _| {},
            ).absolute().inset_0())
            .on_click(cx.listener(move |this, event, window, cx| {
                if plain_mouse(event) && Rc::ptr_eq(&frame, &this.crumb_picker.frame) {
                    this.open_crumb_picker(origin.clone(), location.clone(), window, cx);
                }
            }));
        item
    }

    fn open_crumb_picker(
        &mut self,
        origin: ActiveFolderOrigin,
        location: Arc<Location>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(anchor) = self.crumb_picker.frame.get() else {
            return;
        };
        let Some(rail) = self.crumb_picker.rail.clone() else {
            return;
        };
        if self.crumb_picker.popup.is_some()
            || self.crumb_picker.enter.is_some()
            || !self.crumb_base_current(&origin, &location, window)
        {
            return;
        }
        let (choices, count) = child_options(&location);
        self.crumb_picker.next = self
            .crumb_picker
            .next
            .checked_add(1)
            .expect("crumb popup generations exhausted");
        let focus = cx.focus_handle().tab_stop(false);
        let id = self.crumb_picker.next;
        let blur = cx.on_blur(&focus, window, move |this, window, cx| {
            if this
                .crumb_picker
                .popup
                .as_ref()
                .is_some_and(|popup| popup.id == id)
            {
                this.close_crumb_picker(false, window, cx);
            }
        });
        focus.focus(window, cx);
        self.crumb_picker.popup = Some(Popup {
            id,
            focus,
            origin,
            location,
            anchor,
            rail,
            painted: Rc::new(RefCell::new(RowPaint::new(choices.len()))),
            choices,
            count,
            cursor: 0,
            scroll: Default::default(),
            pointer: None,
            _blur: blur,
        });
        cx.notify();
    }

    fn close_crumb_picker(
        &mut self,
        restore_anchor: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(popup) = self.crumb_picker.popup.take() {
            self.crumb_picker.revoke();
            if popup.focus.is_focused(window) {
                if restore_anchor
                    && self.crumb_picker.frame.get() == Some(popup.anchor)
                    && self.crumb_picker.rail.as_ref() == Some(&popup.rail)
                    && self.crumb_base_current(&popup.origin, &popup.location, window)
                {
                    self.crumb_picker.anchor.focus(window, cx);
                } else {
                    self.focus.focus(window, cx);
                }
            }
            cx.notify();
        }
    }

    pub(super) fn reconcile_crumb_picker(
        &mut self,
        previous: Option<Bounds<Pixels>>,
        key: RailKey,
        plan: &MeasuredRail,
        measured: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let rail = measured.then(|| Rail {
            key,
            plan: plan.clone(),
        });
        if self.crumb_picker.popup.as_ref().is_some_and(|p| {
            previous != Some(p.anchor)
                || rail.as_ref() != Some(&p.rail)
                || !p.focus.is_focused(window)
                || !self.crumb_base_current(&p.origin, &p.location, window)
        }) {
            self.close_crumb_picker(false, window, cx);
        }
        if self.crumb_picker.anchor.is_focused(window)
            && (previous.is_none() || self.crumb_picker.rail != rail)
        {
            self.focus.focus(window, cx);
        }
        self.crumb_picker.rail = rail;
        self.crumb_picker_overlay(window, cx)
    }

    fn choose_crumb_child(
        &mut self,
        id: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(popup) = self.crumb_picker.popup.as_ref().filter(|p| {
            p.id == id
                && p.focus.is_focused(window)
                && self.crumb_picker.frame.get() == Some(p.anchor)
                && self.crumb_picker.rail.as_ref() == Some(&p.rail)
                && self.crumb_base_current(&p.origin, &p.location, window)
        }) else {
            return;
        };
        let Some(row) = popup
            .choices
            .get(index)
            .and_then(|slot| popup.location.rows.get(*slot))
            .filter(|row| is_public_child(popup.origin.folder(), row))
        else {
            return;
        };
        let pane = popup.origin.key().0;
        let path = row.path.clone();
        self.close_crumb_picker(false, window, cx);
        self.go_in(pane, path, Intent::Open, cx);
    }

    pub(super) fn crumb_picker_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.crumb_picker.owns_input(window) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modal_owned = self
            .crumb_picker
            .popup
            .as_ref()
            .is_some_and(|p| p.focus.is_focused(window));
        let anchor_owned = self.crumb_picker.anchor.is_focused(window);
        if key == "enter" {
            if self.crumb_picker.enter.is_none() && !event.is_held {
                let press = self
                    .crumb_picker
                    .popup
                    .as_ref()
                    .filter(|_| modal_owned && !event.keystroke.modifiers.modified())
                    .and_then(|p| {
                        p.painted
                            .borrow()
                            .witness(p.cursor)
                            .map(|paint| EnterPress {
                                popup: p.id,
                                cursor: p.cursor,
                                paint,
                                offset: p.scroll.offset(),
                            })
                    });
                // Already in the crumb key context and nothing painted changed.
                self.crumb_picker.enter = Some(press);
            } else if !modal_owned && !anchor_owned && !event.is_held {
                // Lost native key-up e.g. after window deactivation. A fresh
                // press clears the fence, but is never a file activation.
                self.crumb_picker.enter = None;
                cx.notify();
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        self.crumb_picker.revoke();
        if key == "escape" || key == "tab" {
            if modal_owned {
                self.close_crumb_picker(key == "escape", window, cx);
            } else if anchor_owned {
                self.focus.focus(window, cx);
                cx.notify();
            } else {
                return;
            }
        } else if !event.keystroke.modifiers.modified() {
            if modal_owned {
                let Some(popup) = &mut self.crumb_picker.popup else {
                    return;
                };
                let Some(last) = popup.choices.len().checked_sub(1) else {
                    cx.stop_propagation();
                    return;
                };
                let next = match key {
                    "up" => popup.cursor.saturating_sub(1),
                    "down" => (popup.cursor + 1).min(last),
                    _ => return,
                };
                popup.cursor = next;
                popup.scroll.scroll_to_item(next);
                cx.notify();
            } else if anchor_owned && key == "down" {
                if let Some(origin) = self.state.active_folder_origin()
                    && let Some(location) = self.state.active().tab().location.clone()
                {
                    self.open_crumb_picker(origin, location, window, cx);
                }
            } else {
                return;
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn crumb_picker_key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "enter" {
            return;
        }
        let Some(press) = self.crumb_picker.enter.take() else {
            return;
        };
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
        if event.keystroke.modifiers.modified() {
            return;
        }
        if let Some(press) = press
            && self.crumb_picker.popup.as_ref().is_some_and(|p| {
                p.id == press.popup
                    && p.cursor == press.cursor
                    && p.scroll.offset() == press.offset
                    && p.painted.borrow().witness(p.cursor) == Some(press.paint)
            })
        {
            self.choose_crumb_child(press.popup, press.cursor, window, cx);
        }
    }

    fn crumb_pointer_down(&mut self, id: u64, index: usize, event: &gpui::MouseDownEvent) {
        let Some(popup) = self.crumb_picker.popup.as_mut().filter(|p| p.id == id) else {
            return;
        };
        popup.pointer = None;
        if event.button == gpui::MouseButton::Left
            && event.click_count == 1
            && !event.first_mouse
            && !event.modifiers.modified()
            && let Some(paint) = popup.painted.borrow().witness(index)
            && paint.bounds.contains(&event.position)
        {
            popup.pointer = Some(PointerPress {
                cursor: index,
                point: event.position,
                paint,
                offset: popup.scroll.offset(),
            });
        }
    }

    fn crumb_pointer_release(
        &mut self,
        id: u64,
        index: usize,
        event: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(popup) = self.crumb_picker.popup.as_mut().filter(|p| p.id == id) else {
            return;
        };
        let Some(press) = popup.pointer.take() else {
            return;
        };
        // The scoped raw left down is our receipt; no synthetic GPUI click
        // is needed. A hover repaint is fine; changed geometry is not.
        if event.button == gpui::MouseButton::Left
            && event.click_count == 1
            && !event.modifiers.modified()
            && press.cursor == index
            && press.offset == popup.scroll.offset()
            && popup.painted.borrow().witness(index) == Some(press.paint)
            && press.paint.bounds.contains(&press.point)
            && press.paint.bounds.contains(&event.position)
        {
            self.choose_crumb_child(id, index, window, cx);
        }
    }

    fn crumb_picker_overlay(&mut self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let popup = self.crumb_picker.popup.as_mut()?;
        let (left, top, width, available) = popup_rect(popup.anchor, window)?;
        let footer = popup.count > popup.choices.len();
        let rows = popup.choices.len().max(1);
        let height = (2. + HEADER + rows as f32 * ROW_HEIGHT + if footer { FOOTER } else { 0. })
            .min(available);
        let id = popup.id;
        let palette = workspace_palette::get(cx);
        let choices = popup
            .choices
            .iter()
            .enumerate()
            .map(|(index, slot)| {
                let row = &popup.location.rows[*slot];
                let painted = popup.painted.clone();
                div()
                    .id(("crumb-choice", index))
                    .relative()
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .role(gpui::Role::MenuItem)
                    .aria_label(row.name.clone())
                    .aria_selected(popup.cursor == index)
                    .when(popup.cursor == index, |r| r.bg(rgb(palette.accent_soft)))
                    .hover(|r| r.bg(rgb(palette.control_hover)))
                    .cursor_pointer()
                    .child(title_toolbar::Glyph::Folder.icon(palette.folder))
                    .child(div().min_w_0().truncate().child(row.name.clone()))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                let clip = bounds.intersect(&window.content_mask().bounds);
                                // Concrete Div children are all prepainted, even
                                // clipped rows. Equal snapshots do not revoke.
                                let visible = (clip.size.height == bounds.size.height
                                    && clip.size.width > px(24.))
                                .then_some(clip);
                                painted.borrow_mut().note(index, visible);
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, event, _, _| {
                            this.crumb_pointer_down(id, index, event);
                        }),
                    )
                    .on_mouse_up_out(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, _| {
                            if let Some(p) = &mut this.crumb_picker.popup
                                && p.id == id
                                && p.pointer
                                    .as_ref()
                                    .is_some_and(|press| press.cursor == index)
                            {
                                p.pointer = None;
                            }
                        }),
                    )
                    .on_mouse_up(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, event, w, cx| {
                            this.crumb_pointer_release(id, index, event, w, cx);
                        }),
                    )
            })
            .collect::<Vec<_>>();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_any_mouse_down(cx.listener(|this, _, w, cx| {
                    this.close_crumb_picker(true, w, cx);
                    cx.stop_propagation();
                }))
                .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, _| {
                    if let Some(p) = &mut this.crumb_picker.popup
                        && p.pointer.as_ref().is_some_and(|press| {
                            !press.paint.bounds.contains(&event.position)
                                || event.modifiers.modified()
                        })
                    {
                        p.pointer = None;
                    }
                }))
                .on_mouse_exit(cx.listener(|this, _, _, _| {
                    if let Some(p) = &mut this.crumb_picker.popup {
                        p.pointer = None;
                    }
                }))
                .child(
                    panel(cx, palette.control)
                        .id(("current-crumb-popup", id))
                        .track_focus(&popup.focus)
                        .role(gpui::Role::Menu)
                        .aria_label(format!("Folders in {}", popup.location.display_path))
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height))
                        .overflow_hidden()
                        .rounded(px(8.))
                        .border_color(rgb(palette.control_border))
                        .shadow_lg()
                        .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                            this.crumb_picker.revoke();
                        }))
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .capture_any_mouse_up(cx.listener(
                            |this, event: &gpui::MouseUpEvent, _, _| {
                                if event.button != gpui::MouseButton::Left
                                    || event.click_count != 1
                                    || event.modifiers.modified()
                                {
                                    this.crumb_picker.revoke();
                                }
                            },
                        ))
                        .on_modifiers_changed(cx.listener(
                            |this, event: &gpui::ModifiersChangedEvent, _, _| {
                                if event.modifiers.modified() {
                                    this.crumb_picker.revoke();
                                }
                            },
                        ))
                        .child(
                            div()
                                .flex_shrink_0()
                                .h(px(HEADER))
                                .flex()
                                .items_center()
                                .px_3()
                                .border_b_1()
                                .border_color(rgb(palette.line))
                                .child(
                                    div()
                                        .truncate()
                                        .child(format!("Folders in {}", popup.location.name)),
                                ),
                        )
                        .child(
                            div()
                                .id("crumb-children")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&popup.scroll)
                                .on_scroll(cx.listener(|this, _, _, _| this.crumb_picker.revoke()))
                                .when(choices.is_empty(), |list| {
                                    list.child(
                                        div()
                                            .text_color(rgb(palette.muted))
                                            .px_3()
                                            .py_2()
                                            .child("No subfolders"),
                                    )
                                })
                                .children(choices),
                        )
                        .when(footer, |panel| {
                            panel.child(
                                div()
                                    .flex_shrink_0()
                                    .h(px(FOOTER))
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(rgb(palette.muted))
                                    .child(div().truncate().child(format!(
                                        "First {} of {} · More in file pane",
                                        DISPLAY_LIMIT, popup.count
                                    ))),
                            )
                        }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_public_projection_preserves_checked_order_and_reports_remaining_folders() {
        let path = PathBuf::from("/synthetic/Current");
        let row = |parent: &Path, name: String, kind| Row {
            path: parent.join(&name),
            name,
            kind,
            size: None,
            modified: None,
        };
        let mut rows = vec![
            row(&path, "Link".into(), Kind::Link),
            row(&path, "File".into(), Kind::File),
            row(Path::new("/synthetic/Peer"), "Peer".into(), Kind::Folder),
            row(&path.join("Child"), "Nested".into(), Kind::Folder),
        ];
        rows.extend(
            (0..(DISPLAY_LIMIT + 5)).map(|i| row(&path, format!("Folder{i:02}"), Kind::Folder)),
        );
        let folder = Location {
            name: "Current".into(),
            display_path: path.display().to_string(),
            path: path.clone(),
            parent: path.parent().map(Path::to_owned),
            crumbs: Vec::new(),
            rows,
            hidden_rows: vec![row(&path, ".Hidden".into(), Kind::Folder)],
        };
        let (choices, count) = child_options(&folder);
        assert_eq!(count, DISPLAY_LIMIT + 5);
        assert_eq!(choices, (4..4 + DISPLAY_LIMIT).collect::<Vec<_>>());
    }

    #[test]
    fn identical_popup_repaint_retains_receipt_but_geometry_aba_revokes_it() {
        let mut painted = RowPaint::new(2);
        let first = Bounds::new(point(px(25.), px(80.)), size(px(220.), px(32.)));
        let second = Bounds::new(point(px(25.), px(112.)), size(px(220.), px(32.)));
        painted.note(0, Some(first));
        painted.note(1, Some(second));
        let press = painted.witness(0);
        painted.note(0, Some(first));
        painted.note(1, Some(second));
        assert_eq!(painted.witness(0), press);
        painted.note(0, None);
        painted.note(1, Some(first));
        painted.note(0, Some(first));
        painted.note(1, Some(second));
        assert_ne!(painted.witness(0), press);
        assert_eq!(painted.witness(0).unwrap().bounds, first);
    }
}
