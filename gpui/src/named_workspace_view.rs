use super::*;
use wanderer_gpui::{
    named_workspaces::{NamedWorkspaceStore, NamedWorkspaces},
    session::{NamedWorkspaceOpenError, Snapshot},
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
    status: Option<String>,
}

impl Browser {
    pub(super) fn open_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace_dialog.is_some()
            || self.file_action_dialog.is_some()
            || self.search_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
        {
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
                        dialog.saved = records;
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
        if self.workspace_dialog.take().is_some() {
            self.focus.focus(window, cx);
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
                    dialog.saved = Some(next);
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

    fn open_named_workspace(&mut self, name: &str, cx: &mut Context<Self>) {
        let snapshot = self
            .workspace_dialog
            .as_ref()
            .filter(|dialog| !dialog.saving && matches!(dialog.edit, WorkspaceEdit::Save))
            .and_then(|dialog| dialog.saved.as_ref())
            .and_then(|saved| saved.entries().iter().find(|entry| entry.name() == name))
            .map(|entry| entry.layout().clone());
        let Some(snapshot) = snapshot else {
            return;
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
        if let Some(dialog) = &mut self.workspace_dialog {
            dialog.status = Some(status.into());
        }
        cx.notify();
    }

    pub(super) fn workspace_dialog_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let dialog = self.workspace_dialog.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(180., 550.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(200., 450.);
        let ready = dialog.loaded && !dialog.saving;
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
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    let Some(dialog) = this.workspace_dialog.as_ref().filter(|d| !d.saving
                        && matches!(d.edit, WorkspaceEdit::Remove(_))) else { return; };
                    if event.keystroke.key == "tab" {
                        let next = if dialog.cancel_focus.is_focused(window) {
                            dialog.remove_focus.clone()
                        } else {
                            dialog.cancel_focus.clone()
                        };
                        next.focus(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(cx, palette.inspector)
                        .w(px(width))
                        .h(px(height))
                        .overflow_hidden()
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
                                .child(div().text_lg().child("Workspaces"))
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
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .flex_shrink_0()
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
                                                .py_2()
                                                .flex()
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
                                                            item.on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.open_named_workspace(&name, cx);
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
