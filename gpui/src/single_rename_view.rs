//! One ordinary file, a checked literal review, then a deliberate rename.
use super::*;
use gpui::{Pixels, Point};
use std::cell::{Cell, RefCell};
use wanderer_gpui::{
    checked_batch_rename::{ResultKind, SingleRenameDraft, SingleRenameReview},
    panes::{EditPathOrigin, OrdinarySelectionOrigin},
    tag_catalog::projection::display_label,
};

const STALE: &str = "The file or window changed. Close this dialog and open Rename again.";

fn literal(value: &str) -> String {
    let past_front = value.len() - value.trim_start().len();
    let past_text = value.trim_end().len();
    let mut visible = String::new();
    for (offset, ch) in value.char_indices() {
        if (offset < past_front || offset >= past_text) && ch.is_whitespace() {
            visible.extend(ch.escape_unicode());
        } else {
            let mut scalar = [0; 4];
            visible.push_str(display_label(ch.encode_utf8(&mut scalar)).text());
        }
    }
    visible
}

enum Phase {
    Opening,
    Draft(SingleRenameDraft),
    Reviewing,
    Reviewed(SingleRenameReview),
    Writing,
    Finished { refresh: bool },
}

#[derive(Default)]
struct Gesture {
    summary: Option<Bounds<Pixels>>,
    button: Option<Bounds<Pixels>>,
    press: Option<(Option<FocusHandle>, Option<Subscription>)>,
    close_armed: bool,
}

impl Gesture {
    fn hits(&self, position: &Point<Pixels>) -> bool {
        self.summary.is_some() && self.button.is_some_and(|button| button.contains(position))
    }
}

fn mark(gesture: Rc<RefCell<Gesture>>, button: bool) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let value = (bounds == bounds.intersect(&window.content_mask().bounds)
                && bounds.size.width > px(0.)
                && bounds.size.height >= px(18.))
            .then_some(bounds);
            let mut gesture = gesture.borrow_mut();
            let prior = if button {
                &mut gesture.button
            } else {
                &mut gesture.summary
            };
            if *prior != value {
                *prior = value;
                gesture.press = None;
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

pub(super) struct Dialog {
    id: Rc<()>,
    origin: EditPathOrigin,
    selection: OrdinarySelectionOrigin,
    path: PathBuf,
    input: Entity<FindInput>,
    surface: FocusHandle,
    cancel: FocusHandle,
    next: FocusHandle,
    live: Rc<Cell<bool>>,
    gesture: Rc<RefCell<Gesture>>,
    _subscriptions: Vec<Subscription>,
    phase: Phase,
    message: Option<String>,
}

fn same_shortcut(key: &gpui::Keystroke, chord: &gpui::Keystroke) -> bool {
    key.key == chord.key && key.modifiers == chord.modifiers
}

impl Browser {
    pub(super) fn single_rename_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let available_workspace = self.focus.is_focused(window)
            && !self.file_keyboard_blocked()
            && self.marquee.is_none()
            && !self.tab_motion.grabbing()
            && !self.sidebar.grabbing()
            && !cx.has_active_drag()
            && !self
                .terminal
                .as_ref()
                .is_some_and(|terminal| terminal.resizing());
        if self
            .single_rename_key
            .as_ref()
            .is_some_and(|(key, modifiers)| key == &stroke.key && *modifiers == stroke.modifiers)
            && (self.single_rename.is_some() || available_workspace)
        {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let Some(chord) = self
            .settings
            .shortcuts
            .active_keystroke(crate::shortcut_keys::ShortcutAction::RenameFile)
        else {
            return;
        };
        if !available_workspace
            || !window.is_visible()
            || !window.is_window_active()
            || !same_shortcut(stroke, &chord)
        {
            return;
        }
        let Some((origin, row)) = self
            .state
            .ordinary_selection_origin()
            .filter(|(_, row)| row.kind == Kind::File)
        else {
            return;
        };
        let path = row.path.clone();
        window.prevent_default();
        cx.stop_propagation();
        if !event.is_held {
            self.single_rename_key = Some((stroke.key.clone(), stroke.modifiers));
            self.open_single_rename(origin, path, false, window, cx);
        }
    }

    pub(super) fn single_rename_key_up(
        &mut self,
        event: &gpui::KeyUpEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self
            .single_rename_key
            .as_ref()
            .is_some_and(|(key, _)| key == &event.keystroke.key)
        {
            self.single_rename_key = None;
        }
    }

    pub(super) fn single_rename_writing(&self) -> bool {
        self.single_rename
            .as_ref()
            .is_some_and(|d| matches!(d.phase, Phase::Writing))
    }

    fn single_rename_current(&self, dialog: &Dialog, window: &Window) -> bool {
        dialog.live.get()
            && !self.single_rename_conflicting_modal()
            && window.is_visible()
            && window.is_window_active()
            && self.state.is_edit_path_current(&dialog.origin)
            && self
                .state
                .ordinary_selection_origin()
                .is_some_and(|(origin, row)| {
                    origin == dialog.selection
                        && row.kind == Kind::File
                        && row.path.as_os_str() == dialog.path.as_os_str()
                })
    }

    fn single_rename_focused(dialog: &Dialog, window: &Window, cx: &Context<Self>) -> bool {
        dialog.surface.is_focused(window)
            || dialog.cancel.is_focused(window)
            || dialog.next.is_focused(window)
            || dialog.input.read(cx).focus.is_focused(window)
    }

    pub(super) fn open_single_rename(
        &mut self,
        selection: OrdinarySelectionOrigin,
        path: PathBuf,
        pointer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open() || !window.is_visible() || !window.is_window_active() {
            return;
        }
        let (Some(origin), Some((current, row))) = (
            self.state.edit_path_origin(),
            self.state.ordinary_selection_origin(),
        ) else {
            return;
        };
        if current != selection
            || row.kind != Kind::File
            || path.as_os_str() != row.path.as_os_str()
            || path.parent().map(std::path::Path::as_os_str) != Some(origin.base().as_os_str())
            || path.file_name().and_then(|leaf| leaf.to_str()) != Some(row.name.as_str())
        {
            return;
        }
        let input =
            cx.new(|cx| FindInput::new_selected_labeled(row.name.clone(), "New file name", cx));
        let id = Rc::new(());
        let live = Rc::new(Cell::new(true));
        let gesture = Rc::new(RefCell::new(Gesture::default()));
        let activation = live.clone();
        let visibility = live.clone();
        let subscriptions = vec![
            cx.observe_window_activation(window, move |this, w, cx| {
                if !w.is_window_active() {
                    activation.set(false);
                    this.revoke_single_rename_press();
                    cx.notify();
                }
            }),
            cx.observe_window_visibility(window, move |this, _, _, cx| {
                visibility.set(false);
                this.revoke_single_rename_press();
                cx.notify();
            }),
            cx.observe_window_bounds(window, |this, _, _| this.revoke_single_rename_press()),
            cx.subscribe_in(&input, window, {
                let id = id.clone();
                move |this, _, event, window, cx| match event {
                    FindEvent::Done => this.review_single_rename(&id, window, cx),
                    FindEvent::Dismiss => this.close_single_rename(&id, window, cx),
                    _ => {}
                }
            }),
        ];
        let parent = origin.base().to_path_buf();
        let worker_path = path.clone();
        let surface = cx.focus_handle();
        self.single_rename = Some(Dialog {
            id: id.clone(),
            origin,
            selection,
            path,
            input,
            surface: surface.clone(),
            cancel: cx.focus_handle(),
            next: cx.focus_handle(),
            live,
            gesture,
            _subscriptions: subscriptions,
            phase: Phase::Opening,
            message: None,
        });
        // Passive focus prevents the menu's opener from landing in the input.
        surface.focus(window, cx);
        let job = cx
            .background_executor()
            .spawn(async move { SingleRenameDraft::capture(&parent, &worker_path) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(dialog) = this
                    .single_rename
                    .as_ref()
                    .filter(|d| Rc::ptr_eq(&d.id, &id) && matches!(d.phase, Phase::Opening))
                else {
                    return;
                };
                let current = this.single_rename_current(dialog, window);
                let dialog = this.single_rename.as_mut().expect("same dialog");
                match (current, result) {
                    (true, Ok(draft)) => {
                        dialog.phase = Phase::Draft(draft);
                        if pointer {
                            dialog.input.read(cx).focus.clone().focus(window, cx);
                        } else {
                            dialog.surface.focus(window, cx);
                        }
                    }
                    (current, result) => {
                        dialog.message = Some(if current {
                            result.err().unwrap_or_else(|| STALE.into())
                        } else {
                            STALE.into()
                        });
                        dialog.phase = Phase::Finished { refresh: false };
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn review_single_rename(&mut self, id: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.single_rename.as_ref().filter(|d| {
            Rc::ptr_eq(&d.id, id)
                && matches!(d.phase, Phase::Draft(_))
                && self.single_rename_current(d, window)
                && Self::single_rename_focused(d, window, cx)
        }) else {
            return;
        };
        let Some(after) = dialog.input.read(cx).submission().map(str::to_owned) else {
            return;
        };
        let dialog = self.single_rename.as_mut().expect("same dialog");
        let Phase::Draft(draft) = std::mem::replace(&mut dialog.phase, Phase::Reviewing) else {
            return;
        };
        dialog.message = None;
        dialog.surface.focus(window, cx);
        let id = id.clone();
        let job = cx
            .background_executor()
            .spawn(async move { draft.review(&after) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(d) = this
                    .single_rename
                    .as_ref()
                    .filter(|d| Rc::ptr_eq(&d.id, &id) && matches!(d.phase, Phase::Reviewing))
                else {
                    return;
                };
                let current = this.single_rename_current(d, window);
                let dialog = this.single_rename.as_mut().expect("same dialog");
                dialog.phase = if !current {
                    dialog.message = Some(STALE.into());
                    Phase::Finished { refresh: false }
                } else {
                    match result {
                        Ok(review) => {
                            *dialog.gesture.borrow_mut() = Gesture::default();
                            Phase::Reviewed(review)
                        }
                        Err(refusal) => {
                            let (draft, message) = refusal.into_parts();
                            dialog.message = Some(message);
                            Phase::Draft(draft)
                        }
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn revoke_single_rename_press(&mut self) {
        if let Some(d) = &self.single_rename {
            let mut gesture = d.gesture.borrow_mut();
            gesture.press = None;
            gesture.close_armed = false;
        }
    }

    fn single_rename_press(
        &mut self,
        id: &Rc<()>,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.revoke_single_rename_press();
        let Some(d) = self.single_rename.as_ref().filter(|d| {
            Rc::ptr_eq(&d.id, id)
                && matches!(d.phase, Phase::Reviewed(_))
                && self.single_rename_current(d, window)
                && Self::single_rename_focused(d, window, cx)
        }) else {
            return;
        };
        if event.button != gpui::MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || window.modifiers().modified()
            || !d.gesture.borrow().hits(&event.position)
        {
            return;
        }
        let gesture = d.gesture.clone();
        let focus = window.focused(cx);
        let lease = focus
            .as_ref()
            .map(|f| cx.on_blur(f, window, |this, _, _| this.revoke_single_rename_press()));
        gesture.borrow_mut().press = Some((focus, lease));
    }

    fn single_rename_release(
        &mut self,
        id: &Rc<()>,
        event: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self
            .single_rename
            .as_ref()
            .filter(|d| Rc::ptr_eq(&d.id, id) && matches!(d.phase, Phase::Reviewed(_)))
        else {
            return;
        };
        let accepted = {
            let mut guard = d.gesture.borrow_mut();
            let press = guard.press.take();
            guard.hits(&event.position)
                && press.is_some_and(|(focus, _)| focus == window.focused(cx))
        };
        if !accepted
            || !self.single_rename_current(d, window)
            || !Self::single_rename_focused(d, window, cx)
            || event.button != gpui::MouseButton::Left
            || event.click_count != 1
            || event.modifiers.modified()
            || window.modifiers().modified()
        {
            return;
        }
        let dialog = self.single_rename.as_mut().expect("same dialog");
        let Phase::Reviewed(review) = std::mem::replace(&mut dialog.phase, Phase::Writing) else {
            return;
        };
        dialog.surface.focus(window, cx);
        let id = id.clone();
        let after = literal(review.names().1);
        let folder = review.folder().to_path_buf();
        let home = self.home.clone();
        let job = cx.background_executor().spawn(async move {
            use wanderer_gpui::file_activity::{ActivityStore, Receipt};
            let result = review.apply();
            let record_saved = match result.as_ref() {
                Ok(outcome) if outcome.warning.is_none()
                    && matches!(outcome.rows.as_slice(), [row] if row.kind == ResultKind::Renamed) =>
                {
                    home.as_deref().and_then(|home| {
                        let receipt = Receipt::from_verified_single_rename(home, &folder, outcome)?;
                        Some(ActivityStore::for_user(Some(home))?.append(receipt).is_ok())
                    }).unwrap_or(false)
                }
                _ => true,
            };
            (result, record_saved)
        });
        cx.spawn_in(window, async move |browser, cx| {
            let (result, record_saved) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(d) = this.single_rename.as_mut().filter(|d| {
                    Rc::ptr_eq(&d.id, &id) && matches!(d.phase, Phase::Writing)
                }) else { return; };
                let (message, refresh) = match result {
                    Ok(outcome) if outcome.warning.is_none() && matches!(outcome.rows.as_slice(), [row] if row.kind == ResultKind::Renamed) => {
                        let notice = if record_saved { "" } else { " Could not save this rename in Activity." };
                        (format!("Renamed to {after}.{notice}"), true)
                    }
                    Ok(outcome) => {
                        let message = outcome.warning.or_else(|| match outcome.rows.as_slice() {
                            [row] => match &row.kind {
                                ResultKind::Refused(reason) => Some(reason.clone()),
                                _ => None,
                            },
                            _ => None,
                        });
                        (message.unwrap_or_else(|| "Rename could not be verified. Check the folder before retrying.".into()), false)
                    }
                    Err(message) => (message, false),
                };
                d.message = Some(message);
                d.phase = Phase::Finished { refresh };
                if window.is_window_active() {
                    d.surface.focus(window, cx);
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn single_rename_edit(&mut self, id: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.single_rename.as_ref().filter(|d| {
            Rc::ptr_eq(&d.id, id)
                && matches!(d.phase, Phase::Reviewed(_))
                && self.single_rename_current(d, window)
        }) else {
            return;
        };
        d.gesture.borrow_mut().press = None;
        let d = self.single_rename.as_mut().expect("same dialog");
        let Phase::Reviewed(review) = std::mem::replace(&mut d.phase, Phase::Reviewing) else {
            return;
        };
        d.phase = Phase::Draft(review.edit());
        // Edit can be opened by Enter or Space. Keep key repeat off
        // the input until a distinct click or Tab goes to the filename.
        d.surface.focus(window, cx);
        cx.notify();
    }

    fn single_result_press(&mut self, id: &Rc<()>, e: &gpui::MouseDownEvent, w: &Window) {
        self.revoke_single_rename_press();
        if let Some(d) = self
            .single_rename
            .as_ref()
            .filter(|d| Rc::ptr_eq(&d.id, id) && matches!(d.phase, Phase::Finished { .. }))
        {
            d.gesture.borrow_mut().close_armed = w.is_window_active()
                && w.is_visible()
                && e.button == gpui::MouseButton::Left
                && e.click_count == 1
                && !e.first_mouse
                && !e.modifiers.modified()
                && !w.modifiers().modified();
        }
    }

    fn single_result_release(
        &mut self,
        id: &Rc<()>,
        e: &gpui::MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self
            .single_rename
            .as_ref()
            .filter(|d| Rc::ptr_eq(&d.id, id) && matches!(d.phase, Phase::Finished { .. }))
        else {
            return;
        };
        let armed = std::mem::take(&mut d.gesture.borrow_mut().close_armed);
        if armed
            && w.is_window_active()
            && w.is_visible()
            && e.button == gpui::MouseButton::Left
            && e.click_count == 1
            && !e.modifiers.modified()
            && !w.modifiers().modified()
        {
            self.close_single_rename(id, w, cx);
        }
    }

    fn close_single_rename(&mut self, id: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self
            .single_rename
            .as_ref()
            .filter(|d| Rc::ptr_eq(&d.id, id) && !matches!(d.phase, Phase::Writing))
        else {
            return;
        };
        let refresh = matches!(d.phase, Phase::Finished { refresh: true })
            && self.state.is_edit_path_current(&d.origin);
        let d = self.single_rename.take().expect("same dialog");
        self.focus.focus(window, cx);
        if refresh {
            self.go_in(
                d.origin.key().0,
                d.origin.base().to_path_buf(),
                Intent::Refresh,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn single_rename_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let d = self.single_rename.as_ref()?;
        let palette = workspace_palette::get(cx);
        let current = self.single_rename_current(d, window);
        let writing = matches!(d.phase, Phase::Writing);
        let draft = matches!(d.phase, Phase::Draft(_)) && current;
        let reviewed = matches!(d.phase, Phase::Reviewed(_)) && current;
        let finished = matches!(d.phase, Phase::Finished { .. });
        let mut stops = Vec::new();
        if draft {
            stops.push(d.input.read(cx).focus.clone());
        }
        stops.push(d.cancel.clone());
        if draft || reviewed {
            stops.push(d.next.clone());
        }

        let panel_width = (f32::from(window.viewport_size().width) - 24.).clamp(1., 580.);
        let panel_height = (f32::from(window.viewport_size().height) - 24.).clamp(1., 550.);
        let parent = literal(&d.origin.base().to_string_lossy());
        let mut panel = panel(cx, palette.inspector)
            .w(px(panel_width))
            .max_h(px(panel_height))
            .rounded(px(14.))
            .overflow_hidden()
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(div().text_lg().child("Rename file"))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .whitespace_normal()
                    .child(parent),
            );
        if draft {
            panel = panel.child(d.input.clone());
        }
        if let Phase::Reviewed(review) = &d.phase
            && reviewed
        {
            let (old, new) = review.names();
            panel = panel.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .whitespace_normal()
                            .child(format!("From: {}", literal(old))),
                    )
                    .child(
                        div()
                            .text_sm()
                            .whitespace_normal()
                            .child(format!("To: {}", literal(new))),
                    )
                    .child(mark(d.gesture.clone(), false)),
            );
        }
        if let Some(message) = &d.message {
            panel = panel.child(div().text_sm().whitespace_normal().child(message.clone()));
        } else if writing {
            panel = panel.child(div().child("Renaming…"));
        } else if !current && !finished {
            panel = panel.child(div().whitespace_normal().child(STALE));
        } else if matches!(d.phase, Phase::Opening | Phase::Reviewing) {
            panel = panel.child(div().child("Checking the file…"));
        }

        let close = d.id.clone();
        let edit = d.id.clone();
        let review = d.id.clone();
        let down = d.id.clone();
        let up = d.id.clone();
        let mut controls = div().flex_shrink_0().flex().gap_2().justify_end();
        if finished {
            // A fast completion can appear under the still-releasing Apply
            // pointer. Only a fresh press on the result may dismiss it.
            let press = close.clone();
            controls = controls.child(
                button(cx, "single-rename-finish-close", "Close")
                    .track_focus(&d.cancel)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, e, w, _| this.single_result_press(&press, e, w)),
                    )
                    .on_mouse_up(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, e, w, cx| {
                            this.single_result_release(&close, e, w, cx)
                        }),
                    )
                    .on_mouse_up_out(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, _| this.revoke_single_rename_press()),
                    ),
            );
        } else if !writing {
            controls = controls.child(
                button(cx, "single-rename-cancel", "Cancel")
                    .track_focus(&d.cancel)
                    .on_click(cx.listener(move |this, event, w, cx| {
                        if crate::zip_create_view::deliberate(event, w) {
                            this.close_single_rename(&close, w, cx);
                        }
                    })),
            );
        }
        if draft {
            controls = controls.child(
                button(cx, "single-rename-review", "Review rename")
                    .track_focus(&d.next)
                    .on_click(cx.listener(move |this, event, w, cx| {
                        if crate::zip_create_view::deliberate(event, w) {
                            this.review_single_rename(&review, w, cx);
                        }
                    })),
            );
        } else if reviewed {
            controls =
                controls
                    .child(
                        button(cx, "single-rename-edit", "Edit name")
                            .track_focus(&d.next)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.single_rename_edit(&edit, w, cx)
                            })),
                    )
                    .child(
                        button(cx, "single-rename-apply", "Rename")
                            .relative()
                            .child(mark(d.gesture.clone(), true))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, e, w, cx| {
                                    this.single_rename_press(&down, e, w, cx)
                                }),
                            )
                            .on_mouse_up(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, e, w, cx| {
                                    this.single_rename_release(&up, e, w, cx)
                                }),
                            )
                            .on_mouse_up_out(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, _| this.revoke_single_rename_press()),
                            )
                            .on_hover(cx.listener(|this, inside, _, _| {
                                if !inside {
                                    this.revoke_single_rename_press();
                                }
                            })),
                    );
        }
        let key_id = d.id.clone();
        let key_cancel = d.cancel.clone();
        let key_next = d.next.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .key_context("SingleRename")
                .track_focus(&d.surface)
                .on_modifiers_changed(
                    cx.listener(|this, _, _, _| this.revoke_single_rename_press()),
                )
                .capture_key_down(cx.listener(|this, _, _, _| this.revoke_single_rename_press()))
                .capture_any_mouse_down(cx.listener(|this, e: &gpui::MouseDownEvent, _, _| {
                    if e.button != gpui::MouseButton::Left {
                        this.revoke_single_rename_press();
                    }
                }))
                .capture_any_mouse_up(cx.listener(|this, e: &gpui::MouseUpEvent, _, _| {
                    if e.button != gpui::MouseButton::Left {
                        this.revoke_single_rename_press();
                    }
                }))
                .on_scroll(cx.listener(|this, _, _, _| this.revoke_single_rename_press()))
                .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, w, cx| {
                    match e.keystroke.key.as_str() {
                        "escape" if !writing => this.close_single_rename(&key_id, w, cx),
                        "tab" if !writing => {
                            let reverse = e.keystroke.modifiers.shift;
                            let next = match stops.iter().position(|h| h.is_focused(w)) {
                                Some(at) => {
                                    (at + if reverse { stops.len() - 1 } else { 1 }) % stops.len()
                                }
                                None => {
                                    if reverse {
                                        stops.len() - 1
                                    } else {
                                        0
                                    }
                                }
                            };
                            stops[next].focus(w, cx);
                        }
                        "enter"
                            if !writing
                                && !e.is_held
                                && !e.keystroke.modifiers.modified()
                                && key_cancel.is_focused(w) =>
                        {
                            this.close_single_rename(&key_id, w, cx);
                        }
                        "enter"
                            if !writing
                                && !e.is_held
                                && !e.keystroke.modifiers.modified()
                                && key_next.is_focused(w) =>
                        {
                            if draft {
                                this.review_single_rename(&key_id, w, cx);
                            } else if reviewed {
                                this.single_rename_edit(&key_id, w, cx);
                            }
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .child(panel.child(controls)),
        )
    }
}
