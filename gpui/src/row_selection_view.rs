//! Pane-scoped visual selection. Only an ordinary single choice can enter
//! the existing, separately checked single-file actions.
use super::*;
use wanderer_gpui::{panes::VisualSelectionOrigin, workspace::SelectionEdit};

pub(super) struct PlainRowClick {
    view: VisualSelectionOrigin,
    path: PathBuf,
}

fn plain_modifiers(mods: gpui::Modifiers) -> bool {
    !mods.control && !mods.shift && !mods.alt && !mods.platform && !mods.function
}

impl Browser {
    pub(super) fn click_visible_row(
        &mut self,
        origin: &VisualSelectionOrigin,
        path: &std::path::Path,
        event: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.last_plain_row_click.take();
        if self.workspace_modal_open() || self.row_menu.is_some() {
            return;
        }
        let mods = event.modifiers();
        if mods.alt || mods.platform || mods.function {
            return;
        }
        let edit = if mods.shift {
            Some(SelectionEdit::Range { add: mods.control })
        } else if mods.control {
            Some(SelectionEdit::Toggle)
        } else {
            None
        };
        let pane = origin.pane();
        let pointer_plain = match event {
            gpui::ClickEvent::Mouse(click) => {
                plain_modifiers(click.down.modifiers) && plain_modifiers(click.up.modifiers)
            }
            gpui::ClickEvent::Touch(_) => true,
            gpui::ClickEvent::Keyboard(_) => false,
        };
        // A platform click count can span modifier changes. Only two ordinary
        // pointer clicks on the exact same current singleton can open it.
        let open = edit.is_none()
            && pointer_plain
            && event.click_count() > 1
            && previous.as_ref().is_some_and(|first| {
                first.path == path
                    && first.view.pane() == pane
                    && self.state.is_visual_selection_current(&first.view)
            })
            && self
                .state
                .get(pane)
                .and_then(|workspace| workspace.tab().actionable_single())
                .is_some_and(|row| row.path == path);
        let accepted = if let Some(edit) = edit {
            self.state.edit_visual_selection(origin, path, edit)
        } else {
            self.state.choose_visible_single(origin, path)
        };
        if !accepted || !self.state.activate(pane) {
            return;
        }
        self.focus.focus(window, cx);
        if open {
            self.open_selection(cx);
        } else if edit.is_none() && pointer_plain && event.click_count() == 1 {
            self.last_plain_row_click = Some(PlainRowClick {
                view: origin.clone(),
                path: path.to_owned(),
            });
        }
        cx.notify();
    }

    pub(super) fn select_row(
        &mut self,
        delta: isize,
        vertical: bool,
        extend: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.last_plain_row_click = None;
        if self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.sort_menu.is_some()
            || self.type_picker.is_some()
        {
            return;
        }
        let pane = self.state.active_id();
        let Some(origin) = self.state.visual_selection_origin(pane) else {
            return;
        };
        let width = self.file_width(pane, window);
        let tab = self.state.active().tab();
        if !vertical && tab.view.layout == Layout::List {
            return;
        }
        let stride = self.zoom[zoom_owner(pane)]
            .level
            .geometry(tab.view.layout, width)
            .columns;
        let order = tab.visible_order();
        let Some(folder) = &tab.location else {
            return;
        };
        if order.is_empty() {
            return;
        }
        let current = tab
            .visual_focus()
            .and_then(|focus| order.iter().position(|&i| folder.rows[i].path == focus));
        let offset = delta * if vertical { stride as isize } else { 1 };
        let index = match current {
            Some(at) => at.saturating_add_signed(offset).min(order.len() - 1),
            None if delta > 0 => 0,
            None => order.len() - 1,
        };
        let path = folder.rows[order[index]].path.clone();
        let id = tab.id;
        let accepted = if extend {
            self.state
                .edit_visual_selection(&origin, &path, SelectionEdit::Range { add: false })
        } else {
            self.state.choose_visible_single(&origin, &path)
        };
        if accepted {
            self.scroll.entry((pane, id)).or_default().scroll_to_item(
                index / stride,
                if delta > 0 {
                    ScrollStrategy::Bottom
                } else {
                    ScrollStrategy::Top
                },
            );
            cx.notify();
        }
    }

    pub(super) fn toggle_focused_row_membership(&mut self, cx: &mut Context<Self>) {
        self.last_plain_row_click = None;
        if self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.sort_menu.is_some()
            || self.type_picker.is_some()
        {
            return;
        }
        let pane = self.state.active_id();
        let Some(origin) = self.state.visual_selection_origin(pane) else {
            return;
        };
        let Some(path) = self
            .state
            .active()
            .tab()
            .visual_focus()
            .map(std::path::Path::to_path_buf)
        else {
            return;
        };
        if self
            .state
            .edit_visual_selection(&origin, &path, SelectionEdit::Toggle)
        {
            cx.notify();
        }
    }
}
