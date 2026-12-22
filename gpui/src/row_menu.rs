//! Context actions on a confirmed visible row. Menu commands only open existing
//! checked workflows; no filesystem mutation is dispatched from the menu.
use super::*;
use wanderer_gpui::panes::EditPathOrigin;

const WIDTH: f32 = 220.;
const ROW_HEIGHT: f32 = 34.;
const PADDING: f32 = 6.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    OpenFolder,
    Preview,
    CopyOrMove,
}

impl Command {
    fn label(self) -> &'static str {
        match self {
            Self::OpenFolder => "Open folder",
            Self::Preview => "Quick Preview",
            Self::CopyOrMove => "Copy / Move…",
        }
    }
}

fn commands(kind: Kind) -> &'static [Command] {
    match kind {
        Kind::Folder => &[Command::OpenFolder],
        Kind::File => &[Command::Preview, Command::CopyOrMove],
        Kind::Link => &[],
    }
}

fn menu_axis(pointer: f32, extent: f32, length: f32) -> f32 {
    let wished = if pointer + length + PADDING > extent {
        pointer - length
    } else {
        pointer
    };
    wished.clamp(PADDING, (extent - length - PADDING).max(PADDING))
}

pub(super) struct RowMenu {
    origin: EditPathOrigin,
    row: PathBuf,
    kind: Kind,
    point: gpui::Point<gpui::Pixels>,
    focus: FocusHandle,
    current: usize,
}

impl Browser {
    pub(super) fn workspace_modal_open(&self) -> bool {
        self.settings.is_open()
            || self.batch_rename.is_some()
            || self.path_edit.is_some()
            || self.search_dialog.is_some()
            || self.file_action_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
            || self.workspace_dialog.is_some()
            || self.compare_dialog.is_some()
            || {
                #[cfg(target_os = "linux")]
                {
                    self.appimage_dialog.is_some() || self.new_folder.is_some()
                }
                #[cfg(not(target_os = "linux"))]
                {
                    false
                }
            }
    }

    pub(super) fn row_context(
        &mut self,
        pane: PaneId,
        path: PathBuf,
        point: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open() || !self.state.activate(pane) {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let Some(kind) = self
            .state
            .active()
            .tab()
            .visible_rows()
            .find(|row| row.path == path)
            .map(|row| row.kind)
        else {
            return;
        };
        self.state.active_mut().tab_mut().chosen = Some(path.clone());
        if commands(kind).is_empty() {
            self.dismiss_row_menu(window, cx);
            cx.notify();
            return;
        }
        self.cancel_tab_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_dock_drag(cx);
        self.cancel_resize();
        self.cancel_dock_resize();
        self.sort_menu = None;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.row_menu = Some(RowMenu {
            origin,
            row: path,
            kind,
            point,
            focus,
            current: 0,
        });
        cx.notify();
    }

    pub(super) fn keyboard_row_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.state.active_id();
        let Some(path) = self.state.active().tab().chosen.clone() else {
            return;
        };
        let viewport = window.viewport_size();
        self.row_context(
            pane,
            path,
            point(viewport.width / 2., viewport.height / 2.),
            window,
            cx,
        );
    }

    fn dismiss_row_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.row_menu.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn commit_row_menu(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.row_menu.take() else {
            return;
        };
        self.focus.focus(window, cx);
        cx.notify();
        if !commands(menu.kind).contains(&command)
            || !self.state.is_edit_path_current(&menu.origin)
            || self.workspace_modal_open()
        {
            return;
        }
        let tab = self.state.active().tab();
        if tab.chosen.as_ref() != Some(&menu.row)
            || !tab
                .visible_rows()
                .any(|row| row.path == menu.row && row.kind == menu.kind)
        {
            return;
        }
        match command {
            Command::OpenFolder => self.go(menu.row, Intent::Open, cx),
            Command::Preview => self.toggle_quick_preview(window, cx),
            Command::CopyOrMove => self.open_file_action_dialog(window, cx),
        }
    }

    pub(super) fn row_context_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let menu = self.row_menu.as_ref()?;
        let actions = commands(menu.kind);
        let palette = workspace_palette::get(cx);
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 2. * PADDING)
            .min(WIDTH)
            .max(1.);
        let height = actions.len() as f32 * ROW_HEIGHT + 2. * PADDING;
        let left = menu_axis(f32::from(menu.point.x), f32::from(viewport.width), width);
        let top = menu_axis(f32::from(menu.point.y), f32::from(viewport.height), height);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        this.dismiss_row_menu(w, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(|this, _, w, cx| {
                        this.dismiss_row_menu(w, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    panel(cx, palette.inspector)
                        .id("file-context-menu")
                        .role(gpui::Role::Menu)
                        .aria_label("File actions")
                        .track_focus(&menu.focus)
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .p(px(PADDING))
                        .shadow_lg()
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                            let Some(menu) = this.row_menu.as_mut() else {
                                return;
                            };
                            let actions = commands(menu.kind);
                            let key = event.keystroke.key.as_str();
                            match key {
                                "down" | "up" => {
                                    let step = if key == "down" { 1 } else { actions.len() - 1 };
                                    menu.current = (menu.current + step) % actions.len();
                                    cx.notify();
                                }
                                "home" => {
                                    menu.current = 0;
                                    cx.notify();
                                }
                                "end" => {
                                    menu.current = actions.len() - 1;
                                    cx.notify();
                                }
                                "enter" | "space" => {
                                    let action = actions[menu.current];
                                    this.commit_row_menu(action, w, cx);
                                }
                                "escape" | "tab" => this.dismiss_row_menu(w, cx),
                                _ => {}
                            }
                            cx.stop_propagation();
                        }))
                        .children(actions.iter().copied().enumerate().map(|(i, command)| {
                            div()
                                .id(("file-context-option", i))
                                .role(gpui::Role::MenuItem)
                                .aria_selected(menu.current == i)
                                .h(px(ROW_HEIGHT))
                                .px_2()
                                .flex()
                                .items_center()
                                .rounded_md()
                                .cursor_pointer()
                                .when(menu.current == i, |row| row.bg(rgb(palette.accent_soft)))
                                .hover(|s| s.bg(rgb(palette.control_hover)))
                                .child(command.label())
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.commit_row_menu(command, w, cx)
                                }))
                        })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_stays_on_screen_and_opens_inward_near_an_edge() {
        assert_eq!(menu_axis(50., 500., 220.), 50.);
        assert_eq!(menu_axis(485., 500., 220.), 265.);
        assert_eq!(menu_axis(0., 200., 196.), 6.);
    }

    #[test]
    fn links_are_not_offered_follow_or_write_actions() {
        assert!(commands(Kind::Link).is_empty());
        assert_eq!(commands(Kind::Folder), &[Command::OpenFolder]);
        assert!(commands(Kind::File).contains(&Command::Preview));
    }
}
