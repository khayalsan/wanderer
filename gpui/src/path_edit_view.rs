use super::*;
use wanderer_gpui::panes::EditPathOrigin;

const STALE: &str = "The active folder changed. Reopen Edit path to try again.";

#[derive(Default)]
struct ReadFence {
    revision: u64,
    busy: bool,
}

impl ReadFence {
    fn begin(&mut self) -> Option<u64> {
        if self.busy {
            return None;
        }
        self.revision = self.revision.checked_add(1).expect("path edit revision");
        self.busy = true;
        Some(self.revision)
    }

    fn change(&mut self) {
        self.busy = false;
    }

    fn finish(&mut self, revision: u64) -> bool {
        if self.revision != revision || !self.busy {
            return false;
        }
        self.busy = false;
        true
    }
}

pub(super) struct PathEditor {
    lifetime: Rc<()>,
    origin: EditPathOrigin,
    input: Entity<FindInput>,
    _events: Subscription,
    open: FocusHandle,
    cancel: FocusHandle,
    read: ReadFence,
    error: Option<String>,
}

impl Browser {
    pub(super) fn open_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.path_edit.is_some()
            || self.search_dialog.is_some()
            || self.settings.is_open()
            || self.file_action_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
            || self.workspace_dialog.is_some()
            || self.compare_dialog.is_some()
            || self.batch_rename.is_some()
        {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.appimage_dialog.is_some() {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let Some(location) = self.state.active().tab().location.as_ref() else {
            return;
        };
        let current = location.display_path.clone();
        self.cancel_tab_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_dock_drag(cx);
        self.cancel_resize();
        self.cancel_dock_resize();
        self.sort_menu = None;

        let input = cx.new(|cx| FindInput::new_selected_labeled(current, "Folder path", cx));
        let lifetime = Rc::new(());
        let events = cx.subscribe_in(&input, window, {
            let lifetime = lifetime.clone();
            move |this, _, event: &FindEvent, window, cx| {
                let Some(dialog) = this
                    .path_edit
                    .as_mut()
                    .filter(|dialog| Rc::ptr_eq(&dialog.lifetime, &lifetime))
                else {
                    return;
                };
                match event {
                    FindEvent::Changed(_) => {
                        dialog.error = None;
                        dialog.read.change();
                        cx.notify();
                    }
                    FindEvent::Done => this.submit_path_edit(window, cx),
                    FindEvent::Dismiss => this.close_path_edit(window, cx),
                    FindEvent::Active => {}
                }
            }
        });
        input.read(cx).focus.clone().focus(window, cx);
        self.path_edit = Some(PathEditor {
            lifetime,
            origin,
            input,
            _events: events,
            open: cx.focus_handle(),
            cancel: cx.focus_handle(),
            read: ReadFence::default(),
            error: None,
        });
        cx.notify();
    }

    fn close_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.path_edit.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn submit_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.path_edit.as_mut() else {
            return;
        };
        let Some(home) = self.home.clone() else {
            return;
        };
        if !self.state.is_edit_path_current(&dialog.origin) {
            dialog.error = Some(STALE.into());
            cx.notify();
            return;
        }
        let Some(value) = dialog.input.read(cx).submission().map(str::to_owned) else {
            return; // Respect unfinished IME composition.
        };
        let Some(revision) = dialog.read.begin() else {
            return;
        };
        let base = dialog.origin.base().to_path_buf();
        let lifetime = dialog.lifetime.clone();
        dialog.error = None;
        let submitted = value.clone();
        let job = cx
            .background_executor()
            .spawn(async move { navigation::read_path_edit(&home, &base, &value) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(dialog) = this
                    .path_edit
                    .as_mut()
                    .filter(|d| Rc::ptr_eq(&d.lifetime, &lifetime))
                else {
                    return;
                };
                if !dialog.read.finish(revision) {
                    return;
                }
                // Starting an IME composition does not emit Changed until
                // committed. Never apply a result behind an active editor.
                if dialog.input.read(cx).submission() != Some(submitted.as_str()) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(folder) if this.state.is_edit_path_current(&dialog.origin) => {
                        let key = dialog.origin.key();
                        let moved = folder.path != dialog.origin.base();
                        if this.state.commit_edit_path(&dialog.origin, folder) {
                            if moved {
                                this.scroll.remove(&key);
                                this.find.remove(&key);
                            }
                            this.close_path_edit(window, cx);
                            return;
                        }
                        dialog.error = Some(
                            "The active folder changed. Reopen Edit path to try again.".into(),
                        );
                    }
                    Ok(_) => dialog.error = Some(STALE.into()),
                    Err(error) => dialog.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn path_edit_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.path_edit.as_ref()?;
        let palette = workspace_palette::get(cx);
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(190., 560.);
        let handles = [
            dialog.input.read(cx).focus.clone(),
            dialog.open.clone(),
            dialog.cancel.clone(),
        ];
        let busy = dialog.read.busy;
        let error = dialog.error.clone();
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
                            "tab" => {
                                let current = handles
                                    .iter()
                                    .position(|handle| handle.is_focused(window))
                                    .unwrap_or(0);
                                let step = if event.keystroke.modifiers.shift {
                                    handles.len() - 1
                                } else {
                                    1
                                };
                                handles[(current + step) % handles.len()].focus(window, cx);
                            }
                            "escape" => this.close_path_edit(window, cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(
                    panel(cx, palette.inspector)
                        .w(px(width))
                        .p_4()
                        .gap_3()
                        .shadow_lg()
                        .child(div().text_lg().child("Edit path"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child("Enter a full path or a path relative to this folder."),
                        )
                        .child(dialog.input.clone())
                        .when_some(error, |panel, error| {
                            panel.child(
                                div()
                                    .id("edit-path-error")
                                    .role(gpui::Role::Alert)
                                    .text_color(rgb(palette.warning()))
                                    .child(error),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap_2()
                                .child(
                                    button(cx, "cancel-edit-path", "Cancel")
                                        .track_focus(&dialog.cancel)
                                        .role(gpui::Role::Button)
                                        .focus(|style| style.bg(rgb(palette.control_hover)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_path_edit(window, cx)
                                        })),
                                )
                                .child(
                                    button(
                                        cx,
                                        "open-edited-path",
                                        if busy { "Checking…" } else { "Open folder" },
                                    )
                                    .track_focus(&dialog.open)
                                    .role(gpui::Role::Button)
                                    .focus(|style| style.bg(rgb(palette.control_hover)))
                                    .when(!busy, |control| {
                                        control.on_click(cx.listener(|this, _, window, cx| {
                                            this.submit_path_edit(window, cx)
                                        }))
                                    }),
                                ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_cancels_old_reads_without_consuming_the_next_submission() {
        let mut fence = ReadFence::default();
        let first = fence.begin().unwrap();
        assert_eq!(fence.begin(), None);
        fence.change();
        assert!(!fence.finish(first));
        let next = fence.begin().unwrap();
        assert!(!fence.finish(first));
        assert!(fence.finish(next));
        assert!(!fence.finish(next));
    }
}
