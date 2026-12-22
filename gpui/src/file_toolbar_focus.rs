//! Plain Tab travels through only the active file pane's visible controls.
use super::*;
use wanderer_gpui::panes::EditPathOrigin;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Tool {
    List,
    Grid,
    Find,
    Types,
    Sort,
    Hidden,
}

impl Tool {
    const ALL: [Self; 6] = [
        Self::List,
        Self::Grid,
        Self::Find,
        Self::Types,
        Self::Sort,
        Self::Hidden,
    ];
}

pub(super) struct FileToolbarFocus {
    handles: [FocusHandle; Tool::ALL.len()],
    origin: Option<EditPathOrigin>,
}

impl FileToolbarFocus {
    pub(super) fn new(cx: &mut Context<Browser>) -> Self {
        Self {
            handles: Tool::ALL.map(|_| cx.focus_handle()),
            origin: None,
        }
    }

    fn active(&self, window: &Window) -> Option<Tool> {
        Tool::ALL
            .into_iter()
            .find(|&tool| self.handles[tool as usize].is_focused(window))
    }
}

fn toolbar_order(find: bool, split: bool, hidden: bool) -> Vec<Tool> {
    let mut order = Vec::with_capacity(Tool::ALL.len());
    if split && hidden {
        order.push(Tool::Hidden);
    }
    order.extend([Tool::List, Tool::Grid]);
    if find {
        order.push(Tool::Find);
    }
    order.extend([Tool::Types, Tool::Sort]);
    if !split && hidden {
        order.push(Tool::Hidden);
    }
    order
}

fn next(order: &[Tool], current: Option<Tool>, backward: bool) -> Option<Tool> {
    match current {
        Some(tool) => {
            let index = order.iter().position(|&candidate| candidate == tool)?;
            let index = if backward {
                index.checked_sub(1)?
            } else {
                index + 1
            };
            order.get(index).copied()
        }
        None if backward => order.last().copied(),
        None => order.first().copied(),
    }
}

impl Browser {
    pub(super) fn file_keyboard_blocked(&self) -> bool {
        self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.sort_menu.is_some()
            || self.type_picker.is_some()
            || self.resize.is_some()
            || self.dock_resize.is_some()
            || self.dock_drag.is_some()
    }

    fn toolbar_tools(&self, origin: &EditPathOrigin) -> Vec<Tool> {
        toolbar_order(
            !self.find.contains_key(&origin.key()),
            self.state.other_id().is_some(),
            cfg!(target_os = "linux"),
        )
    }

    pub(super) fn file_toolbar_tool(
        &self,
        pane: PaneId,
        tool: Tool,
        button: Stateful<Div>,
        cx: &App,
    ) -> Stateful<Div> {
        // There must be only one copy of each handle in the painted tree.
        if pane != self.state.active_id() || self.state.edit_path_origin().is_none() {
            return button;
        }
        let palette = workspace_palette::get(cx);
        button
            .track_focus(&self.file_toolbar_focus.handles[tool as usize])
            .key_context("FilePaneToolbar")
            .focus_visible(|style| {
                if matches!(tool, Tool::List | Tool::Grid) {
                    // Focus must not cover the separate, moving selection thumb.
                    style.border_color(rgb(palette.focus))
                } else {
                    style
                        .bg(rgb(palette.control_hover))
                        .border_color(rgb(palette.line))
                }
            })
    }

    pub(super) fn sync_file_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.file_toolbar_focus.active(window) else {
            self.file_toolbar_focus.origin = None;
            return;
        };
        let valid = self
            .file_toolbar_focus
            .origin
            .as_ref()
            .is_some_and(|origin| {
                self.state.is_edit_path_current(origin)
                    && self.toolbar_tools(origin).contains(&current)
            });
        if !valid || self.file_keyboard_blocked() {
            self.file_toolbar_focus.origin = None;
            // Do not pull focus back through a pending modal transition.
            if !self.workspace_modal_open() {
                self.focus.focus(window, cx);
            }
        }
    }

    pub(super) fn file_toolbar_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let mods = stroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        let current = self.file_toolbar_focus.active(window);
        if stroke.key == "escape" && !mods.shift && current.is_some() {
            self.file_toolbar_focus.origin = None;
            self.focus.focus(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if stroke.key != "tab"
            || self.file_keyboard_blocked()
            || (current.is_none() && !self.focus.is_focused(window))
        {
            return;
        }
        if event.is_held {
            cx.stop_propagation();
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        if current.is_some() && self.file_toolbar_focus.origin.as_ref() != Some(&origin) {
            self.file_toolbar_focus.origin = None;
            self.focus.focus(window, cx);
        } else if let Some(tool) = next(&self.toolbar_tools(&origin), current, mods.shift) {
            self.file_toolbar_focus.origin = Some(origin);
            self.file_toolbar_focus.handles[tool as usize].focus(window, cx);
        } else {
            self.file_toolbar_focus.origin = None;
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            if !mods.shift && self.focus_details_photo_action(window, cx) {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            self.focus.focus(window, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_traversal_follows_visible_order_and_exits_at_edges() {
        use Tool::*;
        let split = toolbar_order(true, true, true);
        assert_eq!(split, [Hidden, List, Grid, Find, Types, Sort]);
        assert_eq!(next(&split, None, false), Some(Hidden));
        assert_eq!(next(&split, None, true), Some(Sort));
        assert_eq!(next(&split, Some(Hidden), true), None);
        assert_eq!(next(&split, Some(Sort), false), None);
        assert_eq!(next(&split, Some(List), false), Some(Grid));
        assert_eq!(
            toolbar_order(false, false, true),
            [List, Grid, Types, Sort, Hidden]
        );
        let windows = toolbar_order(false, true, false);
        assert_eq!(windows, [List, Grid, Types, Sort]);
        assert_eq!(next(&windows, Some(Grid), false), Some(Types));
        assert_eq!(next(&windows, Some(Hidden), true), None);
    }
}
