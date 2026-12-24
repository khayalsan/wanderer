use super::*;
use wanderer_gpui::{
    named_workspaces::{NamedWorkspaceStore, NamedWorkspaces},
    session::{NamedWorkspaceLayoutError, NamedWorkspaceOpenError, Snapshot},
};

#[derive(Clone, Debug, Default)]
enum WorkspaceEdit {
    #[default]
    Save,
    Rename(String),
    Remove(String),
}

pub(super) struct WorkspaceDialog {
    id: u64,
    store: NamedWorkspaceStore,
    input: Entity<FindInput>,
    name: String,
    _subscription: Subscription,
    saved: Option<NamedWorkspaces>,
    loaded: bool,
    saving: bool,
    edit: WorkspaceEdit,
    cancel_focus: FocusHandle,
    remove_focus: FocusHandle,
    layout_focus: FocusHandle,
    open_focus: Vec<FocusHandle>,
    use_saved_layout: bool,
    #[cfg(target_os = "linux")]
    terminal_focus: Option<FocusHandle>,
    status: Option<String>,
}

impl WorkspaceDialog {
    fn ready_to_open(&self) -> bool {
        self.loaded && !self.saving && matches!(self.edit, WorkspaceEdit::Save)
    }

    fn set_saved(&mut self, saved: Option<NamedWorkspaces>, cx: &mut Context<Browser>) {
        let count = saved.as_ref().map_or(0, |set| set.entries().len());
        self.open_focus.resize_with(count, || cx.focus_handle());
        self.saved = saved;
    }
}

impl Browser {
    pub(super) fn bind_named_workspaces_button(
        &self,
        trigger: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        #[cfg(target_os = "linux")]
        let trigger = trigger.on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, window, _| {
                if this
                    .terminal
                    .as_ref()
                    .is_some_and(|terminal| terminal.focused_handle(window).is_some())
                {
                    // Keep the live terminal's focus until the click opens the
                    // dialog; the root hitbox would otherwise take it first.
                    window.prevent_default();
                }
            }),
        );
        trigger.on_click(cx.listener(|this, _, window, cx| this.open_workspace_dialog(window, cx)))
    }

    pub(super) fn open_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace_modal_open() {
            return;
        }
        let Some(store) = NamedWorkspaceStore::for_user(self.home.as_deref()) else {
            return;
        };
        self.workspace_dialog_id = self
            .workspace_dialog_id
            .checked_add(1)
            .expect("workspace dialog IDs exhausted");
        let id = self.workspace_dialog_id;
        let input = cx.new(|cx| FindInput::new_labeled(String::new(), "Workspace name", cx));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                move |this, _, event: &FindEvent, window, cx| {
                    if this
                        .workspace_dialog
                        .as_ref()
                        .is_none_or(|dialog| dialog.id != id)
                    {
                        return;
                    }
                    match event {
                        FindEvent::Active => {}
                        FindEvent::Changed(value) => {
                            if let Some(dialog) = this.workspace_dialog.as_mut().filter(|d| {
                                !d.saving && !matches!(d.edit, WorkspaceEdit::Remove(_))
                            }) {
                                dialog.name = value.clone();
                                dialog.status = None;
                                cx.notify();
                            }
                        }
                        FindEvent::Dismiss => this.close_workspace_dialog(window, cx),
                        FindEvent::Done => this.save_named_workspace(window, cx),
                    }
                },
            );
        self.sort_menu = None;
        self.workspace_dialog = Some(WorkspaceDialog {
            id,
            store: store.clone(),
            input: input.clone(),
            name: String::new(),
            _subscription: subscription,
            saved: None,
            loaded: false,
            saving: false,
            edit: WorkspaceEdit::Save,
            cancel_focus: cx.focus_handle(),
            remove_focus: cx.focus_handle(),
            layout_focus: cx.focus_handle(),
            open_focus: Vec::new(),
            use_saved_layout: false,
            #[cfg(target_os = "linux")]
            terminal_focus: self
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.focused_handle(window)),
            status: None,
        });
        input.read(cx).focus.clone().focus(window, cx);
        let task = cx.background_executor().spawn(async move { store.load() });
        cx.spawn(async move |browser, cx| {
            let loaded = task.await;
            let _ = browser.update(cx, |this, cx| {
                let Some(dialog) = this
                    .workspace_dialog
                    .as_mut()
                    .filter(|dialog| dialog.id == id)
                else {
                    return;
                };
                match loaded {
                    Ok(records) => {
                        dialog.set_saved(records, cx);
                        dialog.loaded = true;
                    }
                    Err(_) => dialog.status = Some("Saved workspaces could not be read.".into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .workspace_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.saving)
        {
            return;
        }
        if let Some(_dialog) = self.workspace_dialog.take() {
            let focus = self.focus.clone();
            #[cfg(target_os = "linux")]
            let focus = _dialog
                .terminal_focus
                .filter(|handle| {
                    self.terminal
                        .as_ref()
                        .is_some_and(|term| term.owns_focus_handle(handle))
                })
                .unwrap_or(focus);
            focus.focus(window, cx);
            cx.notify();
        }
    }

    fn edit_named_workspace(
        &mut self,
        edit: WorkspaceEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self
            .workspace_dialog
            .as_mut()
            .filter(|d| d.loaded && !d.saving)
        else {
            return;
        };
        let prior = match &edit {
            WorkspaceEdit::Save => None,
            WorkspaceEdit::Rename(name) | WorkspaceEdit::Remove(name) => Some(name),
        };
        if prior.is_some_and(|name| {
            !dialog
                .saved
                .as_ref()
                .is_some_and(|saved| saved.entries().iter().any(|item| item.name() == name))
        }) {
            return;
        }
        dialog.status = None;
        dialog.name = match &edit {
            WorkspaceEdit::Rename(name) => name.clone(),
            _ => String::new(),
        };
        dialog.edit = edit;
        let input = dialog.input.clone();
        input.update(cx, |input, cx| input.replace_value(dialog.name.clone(), cx));
        if matches!(dialog.edit, WorkspaceEdit::Remove(_)) {
            dialog.cancel_focus.focus(window, cx);
        } else {
            input.read(cx).focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    fn save_named_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_workspace_change(false, window, cx);
    }

    fn commit_workspace_change(
        &mut self,
        confirmed_removal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self
            .workspace_dialog
            .as_mut()
            .filter(|dialog| dialog.loaded && !dialog.saving)
        else {
            return;
        };
        let previous = dialog.saved.clone();
        let mut next = previous.clone().unwrap_or_default();
        let change = match &dialog.edit {
            WorkspaceEdit::Save => {
                if confirmed_removal {
                    return;
                }
                if self.state.active().tab().pending {
                    dialog.status = Some("Wait for the current folder to load first.".into());
                    cx.notify();
                    return;
                }
                let snapshot = Snapshot::capture(&self.state, self.split_layout, self.dock_widths)
                    .with_dock_layout(self.dock_layout.clone());
                next.add(&dialog.name, snapshot).map(|_| "Workspace saved.")
            }
            WorkspaceEdit::Rename(name) => {
                if confirmed_removal {
                    return;
                }
                next.rename(name, &dialog.name)
                    .map(|_| "Workspace renamed.")
            }
            WorkspaceEdit::Remove(name) => {
                if !confirmed_removal {
                    return;
                }
                next.remove(name)
                    .then_some("Workspace removed.")
                    .ok_or("That workspace is no longer available")
            }
        };
        let success = match change {
            Ok(message) => message,
            Err(error) => {
                dialog.status = Some(error.into());
                cx.notify();
                return;
            }
        };
        let store = dialog.store.clone();
        let id = dialog.id;
        dialog.saving = true;
        dialog.status = None;
        let job = cx.background_executor().spawn(async move {
            let result = store.save(previous.as_ref(), &next);
            (result, next)
        });
        cx.spawn_in(window, async move |browser, cx| {
            let (result, next) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(dialog) = this
                    .workspace_dialog
                    .as_mut()
                    .filter(|dialog| dialog.id == id)
                else {
                    return;
                };
                dialog.saving = false;
                if result.is_ok() {
                    dialog.set_saved(Some(next), cx);
                    dialog.status = Some(success.into());
                    dialog.edit = WorkspaceEdit::Save;
                    dialog.name.clear();
                    dialog
                        .input
                        .update(cx, |input, cx| input.replace_value(String::new(), cx));
                    if confirmed_removal {
                        dialog.input.read(cx).focus.clone().focus(window, cx);
                    }
                } else {
                    if confirmed_removal {
                        dialog.cancel_focus.focus(window, cx);
                    }
                    dialog.status = Some(
                        "Workspace could not be changed. Close and reopen to reload it.".into(),
                    );
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn named_layout_busy(&self) -> bool {
        self.other_workspace_modal_open()
            || self.row_menu.is_some()
            || self.sort_menu.is_some()
            || self.type_picker.is_some()
            || self.resize.is_some()
            || self.dock_resize.is_some()
            || self.dock_drag.is_some()
            || self.tab_motion.grabbing()
            || self.sidebar.grabbing()
            || self.marquee.is_some()
            || {
                #[cfg(target_os = "linux")]
                {
                    self.terminal.as_ref().is_some_and(|term| term.resizing())
                }
                #[cfg(not(target_os = "linux"))]
                {
                    false
                }
            }
    }

    fn toggle_named_layout(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(dialog) = self.workspace_dialog.as_mut().filter(|dialog| {
            dialog.id == id && dialog.ready_to_open() && !dialog.open_focus.is_empty()
        }) {
            dialog.use_saved_layout = !dialog.use_saved_layout;
            dialog.status = None;
            cx.notify();
        }
    }

    fn named_open_status(&mut self, status: String, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.workspace_dialog {
            dialog.status = Some(status);
            cx.notify();
        }
    }

    fn open_named_workspace(
        &mut self,
        id: u64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self
            .workspace_dialog
            .as_ref()
            .filter(|dialog| dialog.id == id && dialog.ready_to_open())
            .and_then(|dialog| {
                let saved = dialog.saved.as_ref()?;
                let entry = saved.entries().iter().find(|entry| entry.name() == name)?;
                Some((entry.layout().clone(), dialog.use_saved_layout))
            });
        let Some((snapshot, apply_layout)) = snapshot else {
            return;
        };
        let layout = if apply_layout {
            if self.named_layout_busy() {
                self.named_open_status(
                    "Finish the current interaction before using the saved layout, or uncheck it."
                        .into(),
                    cx,
                );
                return;
            }
            match snapshot.named_layout(&self.state, self.dock_area(window)) {
                Ok(layout) => Some(layout),
                Err(error) => {
                    let status = match error {
                        NamedWorkspaceLayoutError::Invalid => "That saved workspace is invalid.",
                        NamedWorkspaceLayoutError::DoesNotFit => {
                            "Layout doesn’t fit. Enlarge the window or open without the saved layout."
                        }
                    };
                    self.named_open_status(status.into(), cx);
                    return;
                }
            }
        } else {
            None
        };
        let status = match snapshot.open_additively(&mut self.state) {
            Ok(opened) => {
                let mut messages = Vec::new();
                match opened.tabs_added {
                    0 => {}
                    1 => messages.push("1 tab added.".to_owned()),
                    count => messages.push(format!("{count} tabs added.")),
                }
                if opened.tabs_added > 0 {
                    self.tab_motion.removed_or_inserted(
                        &self.tab_slots(),
                        Instant::now(),
                        self.reduce_motion(cx),
                    );
                }
                if let Some(pane) = opened.opened_other {
                    self.open_restored_tab(pane, cx);
                    messages.push("Other pane added.".into());
                } else if opened.kept_current_other {
                    messages
                        .push("Current other pane kept; use the tab for the saved folder.".into());
                }
                if let Some(layout) = layout {
                    self.split_layout = layout.split;
                    self.dock_widths = layout.docks;
                    self.dock_layout = layout.placement;
                    messages.push("Dock layout applied.".into());
                }
                if messages.is_empty() {
                    "No new folders to open.".into()
                } else {
                    messages.join(" ")
                }
            }
            Err(NamedWorkspaceOpenError::Pending) => {
                "A folder is still opening. Try again once it finishes.".into()
            }
            Err(NamedWorkspaceOpenError::TooManyTabs) => {
                "Close some tabs before opening this workspace. No tabs were added.".into()
            }
            Err(NamedWorkspaceOpenError::Invalid) => "That saved workspace is invalid.".into(),
        };
        self.named_open_status(status, cx);
    }

    fn named_workspace_tab(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.keystroke.modifiers;
        if event.keystroke.key != "tab"
            || modifiers.control
            || modifiers.alt
            || modifiers.platform
            || modifiers.function
        {
            return;
        }
        let Some(dialog) = self
            .workspace_dialog
            .as_ref()
            .filter(|dialog| !dialog.saving)
        else {
            return;
        };
        let input = dialog.input.read(cx).focus.clone();
        let focus = if matches!(dialog.edit, WorkspaceEdit::Remove(_)) {
            vec![dialog.cancel_focus.clone(), dialog.remove_focus.clone()]
        } else if dialog.ready_to_open() && !dialog.open_focus.is_empty() {
            let mut focus = vec![input, dialog.layout_focus.clone()];
            focus.extend(dialog.open_focus.iter().cloned());
            focus
        } else {
            vec![input]
        };
        let current = focus.iter().position(|handle| handle.is_focused(window));
        let next = current.map_or(0, |i| {
            (i + if modifiers.shift { focus.len() - 1 } else { 1 }) % focus.len()
        });
        focus[next].focus(window, cx);
        cx.stop_propagation();
    }

    pub(super) fn workspace_dialog_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let dialog = self.workspace_dialog.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 36.).clamp(180., 550.);
        // The 1.5 workspace form and saved rows occupy only their content;
        // let the native sheet grow with the list, then scroll it.
        let rows = dialog.saved.as_ref().map_or(0, |set| set.entries().len());
        let desired_height = 260. + 47. * rows.min(6) as f32;
        let height = desired_height
            .min((f32::from(window.viewport_size().height) - 36.).max(160.))
            .min(500.);
        let ready = dialog.loaded && !dialog.saving;
        let dialog_id = dialog.id;
        let adding = matches!(dialog.edit, WorkspaceEdit::Save);
        let removing = match &dialog.edit {
            WorkspaceEdit::Remove(name) => Some(name.clone()),
            _ => None,
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .key_context("NamedWorkspace")
                .on_key_down(cx.listener(Browser::named_workspace_tab))
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(cx, palette.canvas)
                        .w(px(width))
                        .h(px(height))
                        .overflow_hidden()
                        .rounded(px(18.))
                        .shadow_lg()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_4()
                                .h(px(48.))
                                .flex_shrink_0()
                                .border_b_1()
                                .border_color(rgb(palette.line))
                                .child(
                                    div()
                                        .text_size(px(20.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("Workspaces"),
                                )
                                .when(!dialog.saving, |head| {
                                    head.child(button(cx, "close-workspaces", "Close").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.close_workspace_dialog(window, cx)
                                        }),
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .mx_4()
                                .my_3()
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .flex_shrink_0()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(palette.line))
                                .bg(rgb(palette.inspector))
                                .when(removing.is_none(), |form| {
                                    form.child(
                                        div().flex().gap_2().items_center()
                                            .child(div().flex_1().min_w_0().h(px(34.)).rounded_md()
                                                .px_2().border_1().border_color(rgb(palette.line)).bg(rgb(palette.canvas))
                                                .child(dialog.input.clone()))
                                            .child(button(cx, "save-workspace", if adding { "Save current" } else { "Save name" })
                                                .when(ready, |button| button.on_click(cx.listener(
                                                    |this, _, window, cx| this.save_named_workspace(window, cx),
                                                )))),
                                    )
                                })
                                .when_some(removing, |form, name| {
                                    form.child(div().text_color(rgb(palette.muted)).child(format!(
                                        "Remove the saved workspace “{name}”? This leaves open tabs and files unchanged.",
                                    )))
                                    .when(ready, |form| form.child(button(cx, "confirm-remove-workspace", "Remove saved workspace")
                                        .track_focus(&dialog.remove_focus)
                                        .role(gpui::Role::Button)
                                        .focus(|style| style.bg(rgb(palette.file_hover)))
                                        .text_color(rgb(palette.warning()))
                                        .on_click(cx.listener(|this, _, window, cx| this.commit_workspace_change(true, window, cx)))))
                                })
                                .when(!adding && ready, |form| form.child(
                                    button(cx, "cancel-workspace-edit", "Cancel")
                                        .track_focus(&dialog.cancel_focus)
                                        .role(gpui::Role::Button)
                                        .focus(|style| style.bg(rgb(palette.file_hover)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.edit_named_workspace(WorkspaceEdit::Save, window, cx);
                                        }))
                                ))
                                .when(dialog.ready_to_open() && !dialog.open_focus.is_empty(), |form| {
                                    let checked = dialog.use_saved_layout;
                                    form.child(
                                        div().id("workspace-use-layout")
                                            .track_focus(&dialog.layout_focus)
                                            .role(gpui::Role::CheckBox)
                                            .aria_toggled(if checked { gpui::Toggled::True } else { gpui::Toggled::False })
                                            .aria_label("Use saved dock layout when opening")
                                            .flex().items_center().gap_2().rounded_md().px_1()
                                            .min_h(px(30.)).cursor_pointer()
                                            .hover(|style| style.bg(rgb(palette.file_hover)))
                                            .focus(|style| style.bg(rgb(palette.file_hover)))
                                            .child(div().size(px(16.)).flex_shrink_0().flex()
                                                .items_center().justify_center()
                                                .border_1().rounded_sm().border_color(rgb(palette.muted))
                                                .when(checked, |box_| box_.bg(rgb(palette.accent_soft)).child("✓")))
                                            .child(div().min_w_0().child("Use saved dock layout when opening"))
                                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_named_layout(dialog_id, cx))),
                                    )
                                })
                                .when_some(dialog.status.clone(), |form, status| {
                                    form.child(div().text_color(rgb(palette.muted)).child(status))
                                })
                                .when(dialog.saving, |form| {
                                    form.child(
                                        div().text_color(rgb(palette.muted)).child("Saving workspace…"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id("workspace-list")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px_4()
                                .pb_3()
                                .when(
                                    ready
                                        && dialog
                                            .saved
                                            .as_ref()
                                            .is_none_or(|set| set.entries().is_empty()),
                                    |view| {
                                        view.child(
                                            div()
                                                .text_color(rgb(palette.muted))
                                                .child("No saved workspaces"),
                                        )
                                    },
                                )
                                .children(
                                    dialog
                                        .saved
                                        .iter()
                                        .flat_map(|saved| saved.entries())
                                        .enumerate()
                                        .map(|(i, entry)| {
                                            let name = entry.name().to_owned();
                                            let rename = name.clone();
                                            let remove = name.clone();
                                            div()
                                                .py(px(7.))
                                                .flex()
                                                .gap_2()
                                                .justify_between()
                                                .items_center()
                                                .border_b_1()
                                                .border_color(rgb(palette.line))
                                                .child(div().min_w_0().flex_1().truncate().child(name.clone()))
                                                .when(ready && adding, |row| row.child(
                                                    div().flex().flex_wrap().justify_end()
                                                        .child(button(cx, ("rename-workspace", i), "Rename")
                                                            .aria_label(format!("Rename workspace {rename}"))
                                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                                this.edit_named_workspace(WorkspaceEdit::Rename(rename.clone()), window, cx);
                                                            })))
                                                        .child(button(cx, ("remove-workspace", i), "Remove")
                                                            .aria_label(format!("Remove workspace {remove}"))
                                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                                this.edit_named_workspace(WorkspaceEdit::Remove(remove.clone()), window, cx);
                                                            })))
                                                ))
                                                .child(
                                                    button(cx, ("open-workspace", i), "Open")
                                                        .aria_label(format!(
                                                            "Open workspace {name}"
                                                        ))
                                                        .when(ready && adding, |item| {
                                                            item.track_focus(&dialog.open_focus[i])
                                                                .role(gpui::Role::Button)
                                                                .focus(|style| style.bg(rgb(palette.file_hover)))
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.open_named_workspace(dialog_id, &name, window, cx);
                                                                    },
                                                                ))
                                                        }),
                                                )
                                        }),
                                ),
                        ),
                ),
        )
    }
}
