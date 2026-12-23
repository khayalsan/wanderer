use super::*;
use wanderer_gpui::{
    new_folder::{self, Creation, ReviewedParent},
    panes::ActiveFolderOrigin,
};

const STALE: &str = "The active folder changed. Reopen New Folder to review it again.";

enum Phase {
    Checking,
    Ready(ReviewedParent),
    Creating,
    Finished,
}

pub(super) struct NewFolderDialog {
    lifetime: Rc<()>,
    origin: ActiveFolderOrigin,
    parent_label: SharedString,
    input: Entity<FindInput>,
    cancel: FocusHandle,
    confirm: FocusHandle,
    _events: Subscription,
    phase: Phase,
    submitted: Option<String>,
    status: Option<String>,
}

impl Browser {
    pub(super) fn open_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_folder.is_some()
            || self.zip_create.is_some()
            || self.path_edit.is_some()
            || self.search_dialog.is_some()
            || self.settings.is_open()
            || self.file_action_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
            || self.workspace_dialog.is_some()
            || self.compare_dialog.is_some()
            || self.batch_rename.is_some()
            || self.appimage_dialog.is_some()
        {
            return;
        }
        let (Some(home), Some(origin), Some(location)) = (
            self.home.clone(),
            self.state.active_folder_origin(),
            self.state.active().tab().location.as_ref(),
        ) else {
            return;
        };
        let parent_label: SharedString = location
            .display_path
            .chars()
            .map(|ch| if ch.is_control() { '�' } else { ch })
            .collect::<String>()
            .into();
        let path = origin.folder().to_path_buf();
        self.cancel_tab_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_dock_drag(cx);
        self.cancel_resize();
        self.cancel_dock_resize();
        self.sort_menu = None;

        let input = cx.new(|cx| FindInput::new_labeled(String::new(), "Folder name", cx));
        let lifetime = Rc::new(());
        let events = cx.subscribe_in(&input, window, {
            let lifetime = lifetime.clone();
            move |this, _, event: &FindEvent, window, cx| {
                let Some(dialog) = this
                    .new_folder
                    .as_mut()
                    .filter(|dialog| Rc::ptr_eq(&dialog.lifetime, &lifetime))
                else {
                    return;
                };
                match event {
                    FindEvent::Changed(_) if matches!(dialog.phase, Phase::Ready(_)) => {
                        dialog.status = None;
                        cx.notify();
                    }
                    FindEvent::Done => this.submit_new_folder(window, cx),
                    FindEvent::Dismiss => this.close_new_folder(window, cx),
                    _ => {}
                }
            }
        });
        let focus = input.read(cx).focus.clone();
        self.new_folder = Some(NewFolderDialog {
            lifetime: lifetime.clone(),
            origin,
            parent_label,
            input,
            cancel: cx.focus_handle(),
            confirm: cx.focus_handle(),
            _events: events,
            phase: Phase::Checking,
            submitted: None,
            status: None,
        });
        focus.focus(window, cx);
        let job = cx
            .background_executor()
            .spawn(async move { new_folder::review(&home, &path) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(dialog) = this
                    .new_folder
                    .as_mut()
                    .filter(|dialog| Rc::ptr_eq(&dialog.lifetime, &lifetime))
                else {
                    return;
                };
                match result {
                    Ok(reviewed) if this.state.is_active_folder_current(&dialog.origin) => {
                        dialog.phase = Phase::Ready(reviewed);
                    }
                    result => {
                        dialog.phase = Phase::Finished;
                        dialog.status = Some(result.err().unwrap_or_else(|| STALE.into()));
                        dialog.cancel.focus(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .new_folder
            .as_ref()
            .is_some_and(|dialog| matches!(dialog.phase, Phase::Creating))
        {
            return;
        }
        if let Some(dialog) = self.new_folder.take() {
            if self.state.is_active_folder_current(&dialog.origin) {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn submit_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .new_folder
            .as_mut()
            .filter(|dialog| matches!(dialog.phase, Phase::Ready(_)))
        else {
            return;
        };
        if !self.state.is_active_folder_current(&dialog.origin) {
            dialog.phase = Phase::Finished;
            dialog.status = Some(STALE.into());
            dialog.cancel.focus(window, cx);
            cx.notify();
            return;
        }
        let Some(name) = dialog.input.read(cx).submission().map(str::to_owned) else {
            return;
        };
        if let Err(message) = new_folder::validate_name(&name) {
            dialog.status = Some(message);
            dialog.input.read(cx).focus.clone().focus(window, cx);
            cx.notify();
            return;
        }
        let Phase::Ready(reviewed) = std::mem::replace(&mut dialog.phase, Phase::Creating) else {
            return;
        };
        dialog.submitted = Some(name.clone());
        dialog.status = None;
        dialog.confirm.focus(window, cx);
        let lifetime = dialog.lifetime.clone();
        let job = cx
            .background_executor()
            .spawn(async move { reviewed.create(&name) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(dialog) = this
                    .new_folder
                    .as_mut()
                    .filter(|item| Rc::ptr_eq(&item.lifetime, &lifetime))
                else {
                    return;
                };
                dialog.phase = Phase::Finished;
                match result {
                    Ok(Creation::Created(_)) if this.state.is_active_folder_current(&dialog.origin) => {
                        // Refresh the reviewed parent only. The returned child path
                        // isn't a selection or navigation receipt.
                        let pane = dialog.origin.key().0;
                        let parent = dialog.origin.folder().to_path_buf();
                        this.close_new_folder(window, cx);
                        this.go_in(pane, parent, Intent::Refresh, cx);
                        return;
                    }
                    Ok(Creation::Created(_)) => {
                        dialog.status = Some("Folder created. The active view changed and was not refreshed.".into());
                    }
                    Ok(Creation::ParentLocationChanged) => {
                        dialog.status = Some(
                            "The folder was created in the reviewed parent, but that parent’s location changed. Check its current location before trying again.".into(),
                        );
                    }
                    Err(error) => dialog.status = Some(error),
                }
                dialog.cancel.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn new_folder_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.new_folder.as_ref()?;
        let palette = workspace_palette::get(cx);
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(190., 540.);
        let ready = matches!(dialog.phase, Phase::Ready(_));
        let writing = matches!(dialog.phase, Phase::Creating);
        let finished = matches!(dialog.phase, Phase::Finished);
        let mut handles = if finished {
            vec![dialog.cancel.clone()]
        } else {
            vec![dialog.input.read(cx).focus.clone(), dialog.cancel.clone()]
        };
        if ready {
            handles.push(dialog.confirm.clone());
        }
        let cancel = dialog.cancel.clone();
        let confirm = dialog.confirm.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .on_key_down(
                    cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "tab" if !writing => {
                                let active = handles
                                    .iter()
                                    .position(|handle| handle.is_focused(window))
                                    .unwrap_or(0);
                                let step = if event.keystroke.modifiers.shift {
                                    handles.len() - 1
                                } else {
                                    1
                                };
                                handles[(active + step) % handles.len()].focus(window, cx);
                            }
                            "escape" if !writing => this.close_new_folder(window, cx),
                            "enter" | "space" if cancel.is_focused(window) => {
                                this.close_new_folder(window, cx)
                            }
                            "enter" | "space" if confirm.is_focused(window) => {
                                this.submit_new_folder(window, cx)
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(
                    panel(cx, palette.inspector)
                        .w(px(width))
                        .rounded(px(14.))
                        .p_4()
                        .gap_3()
                        .shadow_lg()
                        .child(div().text_lg().child("New Folder"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child("Create one folder in:"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.ink))
                                .truncate()
                                .child(dialog.parent_label.clone()),
                        )
                        .when(!writing && !finished, |panel| {
                            panel.child(dialog.input.clone())
                        })
                        .when_some(dialog.submitted.clone(), |panel, submitted| {
                            panel.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.muted))
                                    .child(format!("Name: {submitted}")),
                            )
                        })
                        .when_some(dialog.status.clone(), |panel, status| {
                            panel.child(
                                div()
                                    .id("new-folder-status")
                                    .role(gpui::Role::Alert)
                                    .text_color(rgb(palette.warning()))
                                    .child(status),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap_2()
                                .when(!writing, |row| {
                                    row.child(
                                        button(
                                            cx,
                                            "cancel-new-folder",
                                            if finished { "Close" } else { "Cancel" },
                                        )
                                        .track_focus(&dialog.cancel)
                                        .role(gpui::Role::Button)
                                        .focus(|style| style.bg(rgb(palette.control_hover)))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.close_new_folder(window, cx)
                                            }),
                                        ),
                                    )
                                })
                                .when(!finished, |row| {
                                    row.child(
                                        button(
                                            cx,
                                            "confirm-new-folder",
                                            match dialog.phase {
                                                Phase::Checking => "Checking…",
                                                Phase::Creating => "Creating…",
                                                _ => "Create folder",
                                            },
                                        )
                                        .track_focus(&dialog.confirm)
                                        .role(gpui::Role::Button)
                                        .focus(|style| style.bg(rgb(palette.control_hover)))
                                        .when(
                                            ready,
                                            |button| {
                                                button.on_click(cx.listener(
                                                    |this, _, window, cx| {
                                                        this.submit_new_folder(window, cx)
                                                    },
                                                ))
                                            },
                                        ),
                                    )
                                }),
                        ),
                ),
        )
    }
}
