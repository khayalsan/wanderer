use super::*;
use wanderer_gpui::{
    named_workspaces::{NamedWorkspaceStore, NamedWorkspaces},
    session::Snapshot,
};

pub(super) struct WorkspaceDialog {
    id: u64,
    store: NamedWorkspaceStore,
    input: Entity<FindInput>,
    name: String,
    _subscription: Subscription,
    saved: Option<NamedWorkspaces>,
    loaded: bool,
    saving: bool,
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
        let subscription = cx.subscribe_in(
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
                        if let Some(dialog) = &mut this.workspace_dialog {
                            dialog.name = value.clone();
                            dialog.status = None;
                            cx.notify();
                        }
                    }
                    FindEvent::Dismiss => this.close_workspace_dialog(window, cx),
                    FindEvent::Done => this.save_named_workspace(cx),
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

    fn save_named_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .workspace_dialog
            .as_mut()
            .filter(|dialog| dialog.loaded && !dialog.saving)
        else {
            return;
        };
        if self.state.active().tab().pending {
            dialog.status = Some("Wait for the current folder to load first.".into());
            cx.notify();
            return;
        }
        let snapshot = Snapshot::capture(&self.state, self.split_layout, self.dock_widths)
            .with_dock_layout(self.dock_layout.clone());
        let previous = dialog.saved.clone();
        let mut next = previous.clone().unwrap_or_default();
        if let Err(error) = next.add(&dialog.name, snapshot) {
            dialog.status = Some(error.into());
            cx.notify();
            return;
        }
        let store = dialog.store.clone();
        let id = dialog.id;
        dialog.saving = true;
        dialog.status = None;
        let job = cx.background_executor().spawn(async move {
            let result = store.save(previous.as_ref(), &next);
            (result, next)
        });
        cx.spawn(async move |browser, cx| {
            let (result, next) = job.await;
            let _ = browser.update(cx, |this, cx| {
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
                    dialog.status = Some("Workspace saved.".into());
                } else {
                    dialog.status =
                        Some("Workspace could not be saved. Close and reopen to reload it.".into());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn restore_named_workspace(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self
            .workspace_dialog
            .as_ref()
            .filter(|dialog| !dialog.saving)
            .and_then(|dialog| dialog.saved.as_ref())
            .and_then(|saved| saved.entries().iter().find(|entry| entry.name() == name))
            .map(|entry| entry.layout().clone());
        let Some(snapshot) = snapshot else {
            return;
        };
        let (panes, split_layout, dock_widths) = snapshot.restore();
        self.cancel_resize();
        self.cancel_dock_resize();
        self.cancel_dock_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_tab_drag(cx);
        self.sort_menu = None;
        self.sort_cursor = None;
        self.state = panes;
        self.split_layout = split_layout;
        self.dock_widths = dock_widths;
        self.dock_layout = snapshot.dock_layout();
        self.scroll.clear();
        self.find.clear();
        self.zoom = Default::default();
        self.tab_motion = Default::default();
        self.suppress_tab_release = false;
        self.preview_anchor.clear();
        let opened_tree = self.tree.open;
        self.tree = folder_tree_view::TreeState::new(cx);
        self.tree.open = opened_tree;
        self.close_workspace_dialog(window, cx);
        let right = self.state.other_id();
        self.open_restored_tab(PaneId::Primary, cx);
        if let Some(pane) = right {
            self.open_restored_tab(pane, cx);
        }
        cx.notify();
    }

    pub(super) fn workspace_dialog_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let dialog = self.workspace_dialog.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(180., 550.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(200., 450.);
        let ready = dialog.loaded && !dialog.saving;
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .key_context("NamedWorkspace")
                .bg(rgba(0x000000b0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(DETAILS)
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
                                .border_color(rgb(LINE))
                                .child(div().text_lg().child("Workspaces"))
                                .when(!dialog.saving, |head| {
                                    head.child(button("close-workspaces", "Close").on_click(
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
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(34.))
                                                .rounded_md()
                                                .px_2()
                                                .border_1()
                                                .border_color(rgb(LINE))
                                                .bg(rgb(CANVAS))
                                                .child(dialog.input.clone()),
                                        )
                                        .child(button("save-workspace", "Save current").when(
                                            ready,
                                            |button| {
                                                button.on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_named_workspace(cx)
                                                }))
                                            },
                                        )),
                                )
                                .when_some(dialog.status.clone(), |form, status| {
                                    form.child(div().text_color(rgb(MUTED)).child(status))
                                })
                                .when(dialog.saving, |form| {
                                    form.child(
                                        div().text_color(rgb(MUTED)).child("Saving workspace…"),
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
                                                .text_color(rgb(MUTED))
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
                                            div()
                                                .py_2()
                                                .flex()
                                                .justify_between()
                                                .items_center()
                                                .border_b_1()
                                                .border_color(rgb(LINE))
                                                .child(div().truncate().child(name.clone()))
                                                .child(
                                                    button(("open-workspace", i), "Open")
                                                        .aria_label(format!(
                                                            "Open workspace {name}"
                                                        ))
                                                        .when(ready, |item| {
                                                            item.on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.restore_named_workspace(
                                                                        &name, window, cx,
                                                                    );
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
