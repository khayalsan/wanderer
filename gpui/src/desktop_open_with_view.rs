//! Linux scoped, one-time Open with chooser for registered desktop apps.
use super::*;
use wanderer_gpui::{
    desktop_open::{LinuxOpenWithReview, review_linux_open_with},
    panes::EditPathOrigin,
};

const STALE: &str = "The selected file changed. Open the app list again.";

enum Phase {
    Checking,
    Ready(LinuxOpenWithReview),
    Opening,
    Finished(String),
}

pub(super) struct LinuxAppPicker {
    nonce: Rc<()>,
    origin: EditPathOrigin,
    path: PathBuf,
    phase: Phase,
    selected: Option<usize>,
    list_focus: FocusHandle,
    open_focus: FocusHandle,
    close_focus: FocusHandle,
    scroll: gpui::ScrollHandle,
}

impl LinuxAppPicker {
    fn is_current(&self, state: &Panes) -> bool {
        state.is_edit_path_current(&self.origin) && visible_selection(state, &self.path)
    }

    fn can_open(&self) -> bool {
        matches!((&self.phase, self.selected), (Phase::Ready(review), Some(index))
            if index < review.choices().len())
    }
}

fn visible_selection(state: &Panes, path: &std::path::Path) -> bool {
    let tab = state.active().tab();
    !tab.pending
        && tab.chosen.as_deref() == Some(path)
        && tab
            .visible_rows()
            .any(|row| row.kind == Kind::File && row.path == path)
}

fn path_label(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .chars()
        .flat_map(|c| {
            if c.is_control()
                || matches!(
                    c,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}'
                )
            {
                c.escape_default().collect::<Vec<_>>()
            } else {
                vec![c]
            }
        })
        .collect()
}

fn choose_index(key: &str, current: Option<usize>, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let current = current.filter(|&index| index <= last);
    match key {
        "up" => Some(current.map_or(last, |index| index.saturating_sub(1))),
        "down" => Some(current.map_or(0, |index| (index + 1).min(last))),
        "pageup" => Some(current.map_or(last, |index| index.saturating_sub(5))),
        "pagedown" => Some(current.map_or(0, |index| (index + 5).min(last))),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

impl Browser {
    pub(super) fn open_linux_with(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.linux_open_with_review_running
            || self.workspace_modal_open()
            || !visible_selection(&self.state, &path)
            || !wanderer_gpui::desktop_open::supports_linux_default(&path)
        {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        self.cancel_resize();
        self.cancel_dock_resize();
        self.cancel_dock_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_tab_drag(cx);
        self.sort_menu = None;
        self.type_picker = None;
        let nonce = Rc::new(());
        let list_focus = cx.focus_handle();
        self.linux_open_with = Some(LinuxAppPicker {
            nonce: nonce.clone(),
            origin,
            path: path.clone(),
            phase: Phase::Checking,
            selected: None,
            list_focus: list_focus.clone(),
            open_focus: cx.focus_handle(),
            close_focus: cx.focus_handle(),
            scroll: gpui::ScrollHandle::new(),
        });
        list_focus.focus(window, cx);
        self.linux_open_with_review_running = true;
        let job = cx
            .background_executor()
            .spawn(async move { review_linux_open_with(&path) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                this.linux_open_with_review_running = false;
                let Some(dialog) = this
                    .linux_open_with
                    .as_mut()
                    .filter(|d| Rc::ptr_eq(&nonce, &d.nonce) && matches!(d.phase, Phase::Checking))
                else {
                    return;
                };
                if !dialog.is_current(&this.state) {
                    dialog.phase = Phase::Finished(STALE.into());
                } else {
                    dialog.phase = match result {
                        Ok(review) if review.document_path() == dialog.path => Phase::Ready(review),
                        Ok(_) => Phase::Finished(STALE.into()),
                        Err(error) => Phase::Finished(error),
                    };
                }
                if matches!(dialog.phase, Phase::Finished(_)) {
                    dialog.close_focus.focus(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_linux_with(&mut self, nonce: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        if self.linux_open_with.as_ref().is_some_and(|dialog| {
            Rc::ptr_eq(nonce, &dialog.nonce) && !matches!(dialog.phase, Phase::Opening)
        }) {
            self.linux_open_with = None;
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn select_linux_with(
        &mut self,
        nonce: &Rc<()>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self.linux_open_with.as_mut().filter(|dialog| {
            Rc::ptr_eq(nonce, &dialog.nonce)
                && dialog.is_current(&self.state)
                && matches!(&dialog.phase, Phase::Ready(review) if index < review.choices().len())
        }) {
            dialog.selected = Some(index);
            dialog.list_focus.focus(window, cx);
            cx.notify();
        }
    }

    fn confirm_linux_with(&mut self, nonce: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .linux_open_with
            .as_mut()
            .filter(|dialog| Rc::ptr_eq(nonce, &dialog.nonce) && dialog.can_open())
        else {
            return;
        };
        if !dialog.is_current(&self.state) {
            dialog.phase = Phase::Finished(STALE.into());
            dialog.close_focus.focus(window, cx);
            cx.notify();
            return;
        }
        let Some(index) = dialog.selected.take() else {
            return;
        };
        let Phase::Ready(review) = std::mem::replace(&mut dialog.phase, Phase::Opening) else {
            return;
        };
        let name = review.choices()[index].display_name().to_owned();
        let nonce = dialog.nonce.clone();
        // The source was checked before submission. Keep this modal and its
        // receipt visible once submitted; a GIO handoff isn't cancellable.
        dialog.list_focus.focus(window, cx);
        let job = cx
            .background_executor()
            .spawn(async move { review.open(index) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                if let Some(dialog) = this.linux_open_with.as_mut().filter(|dialog| {
                    Rc::ptr_eq(&nonce, &dialog.nonce) && matches!(dialog.phase, Phase::Opening)
                }) {
                    dialog.phase = Phase::Finished(match result {
                        Ok(()) => format!("Open requested from {name}."),
                        Err(error) => error,
                    });
                    dialog.close_focus.focus(window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn open_with_key(
        &mut self,
        nonce: &Rc<()>,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        let key = event.keystroke.key.as_str();
        let Some(dialog) = self
            .linux_open_with
            .as_mut()
            .filter(|dialog| Rc::ptr_eq(nonce, &dialog.nonce))
        else {
            return;
        };
        if key == "escape" {
            self.close_linux_with(nonce, window, cx);
            cx.stop_propagation();
            return;
        }
        if matches!(dialog.phase, Phase::Opening) {
            cx.stop_propagation();
            return;
        }
        if key == "tab" {
            let focus = if dialog.list_focus.is_focused(window) {
                if !mods.shift && dialog.can_open() {
                    &dialog.open_focus
                } else {
                    &dialog.close_focus
                }
            } else if dialog.open_focus.is_focused(window) {
                if mods.shift {
                    &dialog.list_focus
                } else {
                    &dialog.close_focus
                }
            } else if mods.shift && dialog.can_open() {
                &dialog.open_focus
            } else {
                &dialog.list_focus
            };
            focus.focus(window, cx);
            cx.stop_propagation();
            return;
        }
        // Do not turn Enter on the list into an Open. Open and Cancel/Close
        // are separate keyboard targets using GPUI's button activation.
        if dialog.list_focus.is_focused(window)
            && dialog.is_current(&self.state)
            && let Phase::Ready(review) = &dialog.phase
            && let Some(index) = choose_index(key, dialog.selected, review.choices().len())
        {
            dialog.selected = Some(index);
            dialog.scroll.scroll_to_item(index);
            cx.notify();
            cx.stop_propagation();
        }
    }

    pub(super) fn linux_open_with_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let dialog = self.linux_open_with.as_ref()?;
        let palette = workspace_palette::get(cx);
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 24.).clamp(0., 500.);
        let list_height = (f32::from(viewport.height) - 154.).clamp(0., 320.);
        let path = path_label(&dialog.path);
        let key_nonce = dialog.nonce.clone();
        let close_nonce = dialog.nonce.clone();
        let open_nonce = dialog.nonce.clone();
        let is_ready = matches!(dialog.phase, Phase::Ready(_));
        let is_opening = matches!(dialog.phase, Phase::Opening);
        let finished = matches!(dialog.phase, Phase::Finished(_));
        let content = match &dialog.phase {
            Phase::Checking => div().text_color(rgb(palette.muted)).child("Checking apps…"),
            Phase::Opening => div()
                .text_color(rgb(palette.muted))
                .child("Opening document…"),
            Phase::Finished(message) => div().child(message.clone()),
            Phase::Ready(review) => div()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .id("linux-open-with-app-list")
                        .role(gpui::Role::ListBox)
                        .aria_label("Registered apps")
                        .max_h(px(list_height))
                        .track_scroll(&dialog.scroll)
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(review.choices().iter().enumerate().map(|(index, app)| {
                            let nonce = dialog.nonce.clone();
                            let selected = dialog.selected == Some(index);
                            let name: SharedString = app.display_name().to_owned().into();
                            let id: SharedString = app.id().to_owned().into();
                            div()
                                .id(("linux-open-with-app", index))
                                .role(gpui::Role::ListBoxOption)
                                .aria_label(format!("{name}, {id}"))
                                .aria_selected(selected)
                                .flex_shrink_0()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .border_l_2()
                                .border_color(rgb(if selected {
                                    palette.accent
                                } else {
                                    palette.inspector
                                }))
                                .when(selected, |style| style.bg(rgb(palette.accent_soft)))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(palette.control_hover)))
                                .child(div().truncate().child(name))
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(palette.muted))
                                        .child(id),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_linux_with(&nonce, index, window, cx)
                                }))
                        })),
                )
                .when(review.limited(), |style| {
                    style.child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child("Showing a limited list of compatible apps."),
                    )
                }),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(cx, palette.inspector)
                        .id("linux-open-with-dialog")
                        .key_context("LinuxOpenWith")
                        .role(gpui::Role::Dialog)
                        .aria_label("Open with")
                        .w(px(width))
                        .max_h(viewport.height - px(16.))
                        .overflow_hidden()
                        .on_key_down(cx.listener(move |this, event, window, cx| {
                            this.open_with_key(&key_nonce, event, window, cx)
                        }))
                        .child(
                            div()
                                .flex_shrink_0()
                                .p_3()
                                .border_b_1()
                                .border_color(rgb(palette.line))
                                .child(div().text_lg().child("Open with"))
                                .child(
                                    div()
                                        .id("linux-open-with-path")
                                        .line_clamp(2)
                                        .text_xs()
                                        .text_color(rgb(palette.muted))
                                        .aria_label(path.clone())
                                        .child(path),
                                ),
                        )
                        .child(
                            div()
                                .id("linux-open-with-list-focus")
                                .track_focus(&dialog.list_focus)
                                .min_h_0()
                                .p_3()
                                .child(content),
                        )
                        .when(!is_opening, |view| {
                            view.child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .justify_end()
                                    .gap_2()
                                    .px_3()
                                    .py_2()
                                    .border_t_1()
                                    .border_color(rgb(palette.line))
                                    .child(
                                        button(
                                            cx,
                                            "linux-open-with-close",
                                            if finished { "Close" } else { "Cancel" },
                                        )
                                        .role(gpui::Role::Button)
                                        .track_focus(&dialog.close_focus)
                                        .focus_visible(|style| style.bg(rgb(palette.control_hover)))
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.close_linux_with(&close_nonce, window, cx)
                                            }),
                                        ),
                                    )
                                    .when(is_ready, |view| {
                                        view.child(if dialog.can_open() {
                                            button(cx, "linux-open-with-submit", "Open")
                                                .role(gpui::Role::Button)
                                                .bg(rgb(palette.accent_soft))
                                                .track_focus(&dialog.open_focus)
                                                .focus_visible(|style| {
                                                    style.bg(rgb(palette.control_hover))
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.confirm_linux_with(
                                                            &open_nonce,
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                ))
                                        } else {
                                            div()
                                                .id("linux-open-with-disabled")
                                                .h(px(30.))
                                                .px_2()
                                                .flex()
                                                .items_center()
                                                .text_color(rgb(palette.muted))
                                                .child("Open")
                                        })
                                    }),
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
    fn keyboard_moves_selection_without_implied_open() {
        assert_eq!(choose_index("down", None, 6), Some(0));
        assert_eq!(choose_index("up", None, 6), Some(5));
        assert_eq!(choose_index("pagedown", Some(3), 6), Some(5));
        assert_eq!(choose_index("home", Some(4), 6), Some(0));
        assert_eq!(choose_index("end", None, 6), Some(5));
        assert_eq!(choose_index("enter", Some(4), 6), None);
        assert_eq!(choose_index("down", None, 0), None);
    }

    #[test]
    fn displayed_paths_escape_hidden_direction_controls() {
        let path = std::path::Path::new("/a [b]/Invoice\u{202e}name.txt");
        assert_eq!(path_label(path), "/a [b]/Invoice\\u{202e}name.txt");
    }
}
