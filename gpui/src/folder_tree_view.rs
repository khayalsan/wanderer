//! Read-only tree in the Places dock. Its root remains stable while navigating below it.
use super::*;
use std::path::Path;
use wanderer_gpui::folder_tree::{
    Children, Context as TreeContext, FocusMove, FolderTree, ReadTicket,
};

pub(super) struct TreeState {
    pub open: bool,
    root: Option<PathBuf>,
    model: Option<FolderTree>,
    focus: FocusHandle,
}

impl TreeState {
    pub fn new(cx: &mut Context<Browser>) -> Self {
        Self {
            open: false,
            root: None,
            model: None,
            focus: cx.focus_handle(),
        }
    }
}

impl Browser {
    pub(super) fn toggle_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_sidebar_drag(cx);
        self.tree.open = !self.tree.open;
        if self.tree.open {
            self.tree.focus.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn tree_focus_active(&self, window: &Window) -> bool {
        self.tree.focus.is_focused(window)
    }

    pub(super) fn sync_tree(&mut self, cx: &mut Context<Self>) {
        if !self.tree.open {
            return;
        }
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        let Some(folder) = &tab.location else {
            return;
        };
        let ctx = TreeContext { pane, tab: tab.id };
        if self
            .tree
            .model
            .as_ref()
            .is_some_and(|tree| tree.context() == ctx)
            && self
                .tree
                .root
                .as_ref()
                .is_some_and(|root| folder.path.starts_with(root))
        {
            return;
        }
        self.tree.root = Some(folder.path.clone());
        if let Some(tree) = self.tree.model.as_mut() {
            tree.reset(ctx, folder);
        } else {
            self.tree.model = Some(FolderTree::new(ctx, folder));
        }
        let root = folder.path.clone();
        self.tree_update_branch(&root, false, cx);
    }

    fn tree_update_branch(&mut self, path: &Path, refresh: bool, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree.model else {
            return;
        };
        let ticket = if refresh {
            tree.refresh(path)
        } else {
            tree.expand(path)
        };
        if let Some(ticket) = ticket {
            self.tree_read(ticket, cx);
        }
    }

    fn tree_read(&mut self, ticket: ReadTicket, cx: &mut Context<Self>) {
        let Some(home) = self.home.clone() else {
            return;
        };
        let lifetime = self.state.lifetime();
        let worker = ticket.clone();
        let job = cx
            .background_executor()
            .spawn(async move { worker.read(&home) });
        cx.spawn(async move |browser, cx| {
            let result = job.await;
            let _ = browser.update(cx, |browser, cx| {
                if browser.state.lifetime() != lifetime {
                    return;
                }
                if browser
                    .tree
                    .model
                    .as_mut()
                    .is_some_and(|tree| tree.finish(ticket, result))
                {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn tree_branch(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree.model else {
            return;
        };
        tree.focus(&path);
        let Some(row) = tree
            .visible_rows()
            .into_iter()
            .find(|row| row.row.path == path)
        else {
            return;
        };
        if row.expanded && matches!(row.children, Children::Failed(_)) {
            if let Some(ticket) = tree.retry(&path) {
                self.tree_read(ticket, cx);
            }
        } else if row.expanded {
            tree.collapse(&path);
        } else {
            self.tree_update_branch(&path, false, cx);
        }
        cx.notify();
    }

    fn tree_open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        let valid = self.tree.model.as_ref().is_some_and(|tree| {
            tree.context() == (TreeContext { pane, tab: tab.id })
                && tree
                    .visible_rows()
                    .iter()
                    .any(|row| row.row.path == path && row.row.kind == Kind::Folder)
        });
        if valid
            && !tab.pending
            && tab
                .location
                .as_ref()
                .is_none_or(|folder| folder.path != path)
        {
            self.go_in(pane, path, Intent::Open, cx);
        }
    }

    fn tree_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.shift
            || event.keystroke.modifiers.control
            || event.keystroke.modifiers.alt
            || event.keystroke.modifiers.platform
        {
            return;
        }
        let Some(tree) = &mut self.tree.model else {
            return;
        };
        let path = tree.focused().to_path_buf();
        let row = tree
            .visible_rows()
            .into_iter()
            .find(|row| row.row.path == path);
        let movement = match event.keystroke.key.as_str() {
            "up" => Some(FocusMove::Up),
            "down" => Some(FocusMove::Down),
            "home" => Some(FocusMove::Home),
            "end" => Some(FocusMove::End),
            "left" if row.as_ref().is_some_and(|row| row.expanded) => {
                tree.collapse(&path);
                None
            }
            "left" => Some(FocusMove::Parent),
            "right" if row.as_ref().is_some_and(|row| row.expanded) => Some(FocusMove::Child),
            "right" => {
                self.tree_update_branch(&path, false, cx);
                None
            }
            "space" => {
                self.tree_branch(path, cx);
                None
            }
            "enter" => {
                self.tree_open_path(path, cx);
                None
            }
            "f5" => {
                self.tree_update_branch(&path, true, cx);
                None
            }
            "escape" => {
                self.focus.focus(window, cx);
                None
            }
            _ => return,
        };
        if let Some(focus) = movement
            && let Some(tree) = self.tree.model.as_mut()
        {
            tree.move_focus(focus);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn folder_tree_panel(
        &self,
        width: f32,
        ghost: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let active = self
            .state
            .active()
            .tab()
            .location
            .as_ref()
            .map(|folder| &folder.path);
        let rows = self
            .tree
            .model
            .as_ref()
            .map_or_else(Vec::new, FolderTree::visible_rows);
        let focused = self.tree.focus.is_focused(window);
        let body = div()
            .id(if ghost {
                "folder-tree-preview"
            } else {
                "folder-tree-scroll"
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .w_full()
            .children(rows.into_iter().map(|visible| {
                let path = visible.row.path;
                let toggle = path.clone();
                let open = path.clone();
                let selected = active == Some(&path);
                let cursor = visible.focused && focused;
                let marker = if visible.expanded { "▾" } else { "›" };
                let status = match visible.children {
                    Children::Loading => Some("Loading…".to_owned()),
                    Children::Failed(error) => Some(error),
                    Children::Loaded {
                        truncated: true, ..
                    } => Some("Showing the first 500 folders".to_owned()),
                    _ => None,
                };
                div()
                    .id(std::sync::Arc::<Path>::from(path))
                    .pl(px((visible.depth.min(20) * 12) as f32))
                    .child(
                        div()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded_md()
                            .when(cursor || selected, |row| row.bg(rgb(palette.accent_soft)))
                            .child(
                                button(cx, "tree-expand", marker)
                                    .aria_label(if visible.expanded {
                                        "Collapse folder"
                                    } else {
                                        "Expand folder"
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.tree.focus.focus(window, cx);
                                        this.tree_branch(toggle.clone(), cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id("tree-open")
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .cursor_pointer()
                                    .aria_label(visible.row.name.clone())
                                    .aria_selected(selected)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.tree.focus.focus(window, cx);
                                        if let Some(model) = this.tree.model.as_mut() {
                                            model.focus(&open);
                                        }
                                        this.tree_open_path(open.clone(), cx);
                                        cx.notify();
                                    }))
                                    .child(visible.row.name),
                            )
                            .when(selected, |row| {
                                row.relative()
                                    .text_color(rgb(palette.accent_ink))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(2.))
                                            .top(px(5.))
                                            .bottom(px(5.))
                                            .w(px(2.))
                                            .rounded_full()
                                            .bg(rgb(palette.focus)),
                                    )
                            }),
                    )
                    .when_some(status, |row, status| {
                        row.child(
                            div()
                                .pl_2()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child(status),
                        )
                    })
            }));
        self.workspace_panel(cx, palette.sidebar)
            .w(px(width))
            .overflow_hidden()
            .flex_shrink_0()
            .p_3()
            .gap_1()
            .when(!ghost, |panel| {
                panel
                    .key_context("FolderTree")
                    .track_focus(&self.tree.focus)
                    .on_key_down(
                        cx.listener(|this, event, window, cx| this.tree_key(event, window, cx)),
                    )
            })
            .children(crate::details_surface::places_wash(
                self.settings.panel_layout().is_islands(),
                palette,
            ))
            .child(self.dock_header(Dock::Places, cx))
            .child(body)
    }
}
