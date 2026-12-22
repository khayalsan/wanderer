use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use wanderer_gpui::{
    panes::EditPathOrigin,
    path_suggestions::{self, Suggestion},
};

const SUGGEST_DELAY: Duration = Duration::from_millis(170);
static SCANNING: AtomicBool = AtomicBool::new(false);

// One synchronous probe may be inside filesystem I/O after cancellation.
// Keep it from multiplying across edits or a closed/reopened modal.
struct ScanSlot;
impl ScanSlot {
    fn try_acquire() -> Option<Self> {
        SCANNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}
impl Drop for ScanSlot {
    fn drop(&mut self) {
        SCANNING.store(false, Ordering::Release);
    }
}

#[derive(Default)]
struct Suggestions {
    generation: u64,
    draft: Option<String>,
    items: Vec<Suggestion>,
    selected: Option<usize>,
    cancel: Option<Arc<AtomicBool>>,
    task: Option<gpui::Task<()>>,
}
impl Suggestions {
    fn clear(&mut self) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("path suggestion revision");
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        self.task.take();
        self.draft = None;
        self.items.clear();
        self.selected = None;
    }

    fn step(&mut self, down: bool) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        self.selected = Some(match self.selected {
            Some(index) => (index + if down { 1 } else { n - 1 }) % n,
            None if down => 0,
            None => n - 1,
        });
    }

    fn accepts(&self, generation: u64, draft: Option<&str>) -> bool {
        self.generation == generation
            && self
                .draft
                .as_deref()
                .is_some_and(|value| Some(value) == draft)
    }
}
impl Drop for Suggestions {
    fn drop(&mut self) {
        self.clear();
    }
}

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
    suggestions: Suggestions,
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
                    FindEvent::Changed(value) => {
                        dialog.error = None;
                        dialog.read.change();
                        this.queue_path_suggestions(value.clone(), window, cx);
                    }
                    FindEvent::Done => {
                        if let Some(index) = dialog.suggestions.selected {
                            let generation = dialog.suggestions.generation;
                            this.insert_path_suggestion(generation, index, window, cx);
                        } else {
                            this.submit_path_edit(window, cx);
                        }
                    }
                    FindEvent::Dismiss => this.dismiss_path_suggestions_or_close(window, cx),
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
            suggestions: Suggestions::default(),
            error: None,
        });
        cx.notify();
    }

    fn queue_path_suggestions(
        &mut self,
        draft: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.path_edit.as_mut() else {
            return;
        };
        dialog.suggestions.clear();
        let Some(home) = self
            .home
            .clone()
            .filter(|_| self.state.is_edit_path_current(&dialog.origin))
        else {
            cx.notify();
            return;
        };
        let generation = dialog.suggestions.generation;
        let lifetime = dialog.lifetime.clone();
        let origin = dialog.origin.clone();
        let base = origin.base().to_path_buf();
        let cancel = Arc::new(AtomicBool::new(false));
        dialog.suggestions.draft = Some(draft.clone());
        dialog.suggestions.cancel = Some(cancel.clone());

        let executor = cx.background_executor().clone();
        dialog.suggestions.task = Some(cx.spawn_in(window, async move |browser, cx| {
            executor.timer(SUGGEST_DELAY).await;
            // If an old scan is returning, wait briefly for its slot.
            // This wait is canceled with the editor/input, and cannot start
            // unbounded extra probes even on an unavailable mount.
            let mut slot = None;
            for _ in 0..20 {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                slot = ScanSlot::try_acquire();
                if slot.is_some() {
                    break;
                }
                executor.timer(Duration::from_millis(50)).await;
            }
            let Some(slot) = slot else { return };
            let pending = browser
                .update_in(cx, |this, _, cx| {
                    this.state.is_edit_path_current(&origin)
                        && this.path_edit.as_ref().is_some_and(|dialog| {
                            Rc::ptr_eq(&dialog.lifetime, &lifetime)
                                && dialog
                                    .suggestions
                                    .accepts(generation, dialog.input.read(cx).submission())
                        })
                })
                .unwrap_or(false);
            if !pending {
                return;
            }

            let job = executor.spawn(async move {
                let _slot = slot;
                path_suggestions::suggest(&home, &base, &draft, &cancel).unwrap_or_default()
            });
            let hints = job.await;
            let _ = browser.update_in(cx, |this, _, cx| {
                let Some(dialog) = this.path_edit.as_mut().filter(|dialog| {
                    Rc::ptr_eq(&dialog.lifetime, &lifetime)
                        && this.state.is_edit_path_current(&origin)
                        && dialog
                            .suggestions
                            .accepts(generation, dialog.input.read(cx).submission())
                }) else {
                    return;
                };
                dialog.suggestions.items = hints;
                dialog.suggestions.selected = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn insert_path_suggestion(
        &mut self,
        generation: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.path_edit.as_mut().filter(|dialog| {
            self.state.is_edit_path_current(&dialog.origin)
                && dialog
                    .suggestions
                    .accepts(generation, dialog.input.read(cx).submission())
        }) else {
            return;
        };
        let Some(next) = dialog
            .suggestions
            .items
            .get(index)
            .map(|item| item.value.clone())
        else {
            return;
        };
        dialog.suggestions.clear();
        dialog.error = None;
        dialog.read.change();
        let input = dialog.input.clone();
        let focus = input.read(cx).focus.clone();
        input.update(cx, |input, cx| input.replace_value(next, cx));
        focus.focus(window, cx);
        window.notify_text_input_changed(&focus);
        cx.notify();
    }

    fn dismiss_path_suggestions_or_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self
            .path_edit
            .as_mut()
            .filter(|dialog| !dialog.suggestions.items.is_empty())
        {
            dialog.suggestions.clear();
            cx.notify();
        } else {
            self.close_path_edit(window, cx);
        }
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
        dialog.suggestions.clear();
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
        let generation = dialog.suggestions.generation;
        let items = dialog.suggestions.items.clone();
        let selected = dialog.suggestions.selected;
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
                            "up" | "down" if !event.keystroke.modifiers.shift
                                && !event.keystroke.modifiers.control
                                && !event.keystroke.modifiers.alt
                                && !event.keystroke.modifiers.platform =>
                            {
                                let Some(dialog) = this.path_edit.as_mut().filter(|dialog| {
                                    dialog.input.read(cx).focus.is_focused(window)
                                        && !dialog.suggestions.items.is_empty()
                                        && dialog.suggestions.accepts(dialog.suggestions.generation, dialog.input.read(cx).submission())
                                        && this.state.is_edit_path_current(&dialog.origin)
                                }) else { return };
                                dialog.suggestions.step(event.keystroke.key == "down");
                                cx.notify();
                            }
                            "escape" => this.dismiss_path_suggestions_or_close(window, cx),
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
                        .when(!items.is_empty(), |panel| {
                            panel.child(
                                div().id("path-suggestions")
                                    .role(gpui::Role::ListBox)
                                    .aria_label("Child folders")
                                    .flex().flex_col().gap_1()
                                    .children(items.into_iter().enumerate().map(|(index, item)| {
                                        div().id(("path-suggestion", index))
                                            .role(gpui::Role::ListBoxOption)
                                            .aria_selected(selected == Some(index))
                                            .rounded_md().px_2().h(px(25.))
                                            .flex().items_center().cursor_pointer().truncate()
                                            .when(selected == Some(index), |row| row.bg(rgb(palette.accent_soft)).text_color(rgb(palette.accent_ink)))
                                            .hover(|row| row.bg(rgb(palette.control_hover)))
                                            .child(item.name)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.insert_path_suggestion(generation, index, window, cx)
                                            }))
                                    }))
                                    .child(div().text_xs().text_color(rgb(palette.muted))
                                        .child("↑ ↓ to select, Enter to fill the path. Enter again to open.")),
                            )
                        })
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
    #[test]
    fn suggestion_generation_and_exact_draft_fence_stale_clicks_and_results() {
        let mut state = Suggestions::default();
        let old = Arc::new(AtomicBool::new(false));
        state.cancel = Some(old.clone());
        state.draft = Some("draft".into());
        state.items = ["Draft Arm", "Draft Book"]
            .into_iter()
            .map(|name| Suggestion {
                name: name.into(),
                value: name.into(),
            })
            .collect();
        let generation = state.generation;
        assert!(state.accepts(generation, Some("draft")));
        assert!(!state.accepts(generation, Some("newer")));
        assert!(!state.accepts(generation, None));
        state.step(false);
        assert_eq!(state.selected, Some(1));
        state.step(true);
        assert_eq!(state.selected, Some(0));
        state.clear();
        assert!(old.load(Ordering::Acquire));
        assert!(!state.accepts(generation, Some("draft")));
        assert!(state.items.is_empty());
        assert!(state.selected.is_none());
    }
}
