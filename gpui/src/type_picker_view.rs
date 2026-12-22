//! The file-pane type picker only changes the originating tab's view.
use super::*;
use wanderer_gpui::panes::EditPathOrigin;

const TYPES: [Filter; 3] = [Filter::All, Filter::Files, Filter::Folders];
const WIDTH: f32 = 88.;
const FADE: f32 = 0.11;

fn label(filter: Filter) -> &'static str {
    match filter {
        Filter::All => "All types",
        Filter::Files => "Files",
        Filter::Folders => "Folders",
    }
}

fn stepped(filter: Filter, delta: isize) -> Filter {
    let at = TYPES
        .iter()
        .position(|&option| option == filter)
        .unwrap_or(0);
    TYPES[(at as isize + delta).rem_euclid(TYPES.len() as isize) as usize]
}

pub(super) struct TypePicker {
    origin: EditPathOrigin,
    committed: Filter,
    cursor: Option<Filter>,
    focus: FocusHandle,
    started: Instant,
}

impl Browser {
    fn type_picker_current(&self, picker: &TypePicker) -> bool {
        self.state.is_edit_path_current(&picker.origin)
            && self.state.active().tab().view.filter == picker.committed
            && !self.workspace_modal_open()
            && self.row_menu.is_none()
            && self.sort_menu.is_none()
    }

    fn dismiss_type_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.type_picker.take() {
            if picker.focus.is_focused(window) {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn sync_type_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.type_picker.as_ref() {
            if !self.type_picker_current(picker) || !picker.focus.is_focused(window) {
                self.dismiss_type_picker(window, cx);
            } else if !self.reduce_motion(cx) && picker.started.elapsed().as_secs_f32() < FADE {
                window.request_animation_frame();
            }
        }
    }

    pub(super) fn toggle_type_picker(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open() || self.row_menu.is_some() {
            return;
        }
        if self
            .type_picker
            .as_ref()
            .is_some_and(|picker| picker.origin.key().0 == pane)
        {
            self.dismiss_type_picker(window, cx);
            return;
        }
        if !self.state.activate(pane) {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let committed = self.state.active().tab().view.filter;
        self.sort_menu = None;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.type_picker = Some(TypePicker {
            origin,
            committed,
            cursor: None,
            focus,
            started: Instant::now(),
        });
        cx.notify();
    }

    fn commit_type_picker(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.type_picker.as_ref() else {
            return;
        };
        let valid = self.type_picker_current(picker);
        let (pane, _) = picker.origin.key();
        let changed = picker.committed != filter;
        self.dismiss_type_picker(window, cx);
        if valid && changed {
            self.change_view(pane, window, cx, |view| view.filter = filter);
        }
    }

    fn type_picker_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.type_picker.as_mut() else {
            return;
        };
        let current = picker.cursor.unwrap_or(picker.committed);
        let mods = event.keystroke.modifiers;
        if !mods.control && !mods.platform && !mods.alt && !mods.function {
            match event.keystroke.key.as_str() {
                "up" => picker.cursor = Some(stepped(current, -1)),
                "down" => picker.cursor = Some(stepped(current, 1)),
                "home" => picker.cursor = TYPES.first().copied(),
                "end" => picker.cursor = TYPES.last().copied(),
                "enter" | "space" => {
                    self.commit_type_picker(current, window, cx);
                    cx.stop_propagation();
                    return;
                }
                "escape" | "tab" => {
                    self.dismiss_type_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(super) fn type_picker(
        &self,
        pane: PaneId,
        committed: Filter,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let opened = self
            .type_picker
            .as_ref()
            .filter(|picker| picker.origin.key().0 == pane);
        let trigger = Rc::new(Cell::new(None::<Bounds<gpui::Pixels>>));
        let measured = trigger.clone();
        div()
            .id("kind-filter-picker")
            .relative()
            .w(px(WIDTH))
            .flex_shrink_0()
            .child(
                button(cx, "kind-filter", label(committed))
                    .w_full()
                    .justify_between()
                    .role(gpui::Role::Button)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .aria_label(format!("Filter types: {}", label(committed)))
                    .aria_expanded(opened.is_some())
                    .aria_keyshortcuts("Alt+ArrowDown")
                    .when(opened.is_some(), |button| {
                        button.bg(rgb(palette.accent_soft))
                    })
                    .when(!enabled, |button| {
                        button
                            .text_color(rgb(palette.muted))
                            .cursor(gpui::CursorStyle::Arrow)
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(if opened.is_some() { "▴" } else { "▾" }),
                    )
                    .when(enabled, |button| {
                        self.file_toolbar_tool(
                            pane,
                            Tool::Types,
                            button.on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_type_picker(pane, window, cx);
                            })),
                            cx,
                        )
                    }),
            )
            .when_some(opened, |root, picker| {
                let t = if self.reduce_motion(cx) {
                    1.
                } else {
                    (picker.started.elapsed().as_secs_f32() / FADE).clamp(0., 1.)
                };
                root.child(
                    canvas(
                        move |bounds, _, _| measured.set(Some(bounds)),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .position(point(px(WIDTH), px(34. - (1. - t) * 4.)))
                            .anchor(Anchor::TopRight)
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .id("kind-filter-menu")
                                    .role(gpui::Role::Menu)
                                    .aria_label("Filter by type")
                                    .track_focus(&picker.focus)
                                    .occlude()
                                    .flex()
                                    .flex_col()
                                    .w(px(142.))
                                    .p_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.line))
                                    .bg(rgb(palette.toolbar))
                                    .shadow_lg()
                                    .opacity(0.72 + 0.28 * t)
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_mouse_down_out(cx.listener(
                                        move |this, event: &gpui::MouseDownEvent, window, cx| {
                                            if !trigger
                                                .get()
                                                .is_some_and(|rect| rect.contains(&event.position))
                                            {
                                                this.dismiss_type_picker(window, cx);
                                            }
                                        },
                                    ))
                                    .on_key_down(cx.listener(
                                        |this, event: &gpui::KeyDownEvent, window, cx| {
                                            this.type_picker_key(event, window, cx);
                                        },
                                    ))
                                    .children(TYPES.iter().copied().enumerate().map(
                                        |(index, filter)| {
                                            let active = filter == picker.committed;
                                            button(cx, ("kind-filter-option", index), label(filter))
                                                .role(gpui::Role::MenuItem)
                                                .aria_selected(active)
                                                .justify_start()
                                                .border_l_2()
                                                .border_color(if active {
                                                    rgb(palette.accent).into()
                                                } else {
                                                    rgba(0)
                                                })
                                                .when(picker.cursor == Some(filter), |option| {
                                                    option.bg(rgb(palette.control_hover))
                                                })
                                                .on_mouse_move(cx.listener(|this, _, _, cx| {
                                                    if this
                                                        .type_picker
                                                        .as_mut()
                                                        .and_then(|picker| picker.cursor.take())
                                                        .is_some()
                                                    {
                                                        cx.notify();
                                                    }
                                                }))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.commit_type_picker(filter, window, cx);
                                                    },
                                                ))
                                        },
                                    )),
                            ),
                    )
                    .priority(1),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_order_wraps_without_committing() {
        assert_eq!(stepped(Filter::All, 1), Filter::Files);
        assert_eq!(stepped(Filter::Files, 1), Filter::Folders);
        assert_eq!(stepped(Filter::Folders, 1), Filter::All);
        assert_eq!(stepped(Filter::All, -1), Filter::Folders);
    }
}
