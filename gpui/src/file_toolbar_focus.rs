//! Plain Tab travels through only the active file pane's visible controls.
use super::*;
use wanderer_gpui::panes::ActiveFolderOrigin;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Tool {
    List,
    Grid,
    Find,
    Search,
    Types,
    Sizes,
    NewFolder,
    Sort,
    Hidden,
    ResetZoom,
    #[cfg(target_os = "linux")]
    VisibleImagePreview,
}

impl Tool {
    const ALL: [Self; 10 + cfg!(target_os = "linux") as usize] = [
        Self::List,
        Self::Grid,
        Self::Find,
        Self::Search,
        Self::Types,
        Self::Sizes,
        Self::NewFolder,
        Self::Sort,
        Self::Hidden,
        Self::ResetZoom,
        #[cfg(target_os = "linux")]
        Self::VisibleImagePreview,
    ];
}

pub(super) struct FileToolbarFocus {
    handles: [FocusHandle; Tool::ALL.len()],
    origin: Option<ActiveFolderOrigin>,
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

#[derive(Clone, Copy)]
pub(super) enum FolderAction {
    Search,
    #[cfg(target_os = "linux")]
    NewFolder,
}

const SEARCH_LABEL: &str = "Search subfolders";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SearchPresentation {
    Icon,
    Label,
    IconAndLabel,
}

impl SearchPresentation {
    fn for_width(content: f32) -> Self {
        // Keep the existing compact break point. Do not spend the extra
        // icon-and-gap width near a wrapping boundary: the original full
        // label already fits this intermediate presentation.
        if !content.is_finite() || content < 540. {
            Self::Icon
        } else if content < 768. {
            Self::Label
        } else {
            Self::IconAndLabel
        }
    }
}

#[cfg(target_os = "linux")]
fn show_new_folder_outline(content_width: f32) -> bool {
    // Leave extra room for both this outline and Search's wide glyph.
    content_width.is_finite() && content_width >= 816.
}

fn toolbar_order(
    find: bool,
    split: bool,
    hidden: bool,
    sizes: bool,
    new_folder: bool,
    reset_zoom: bool,
) -> Vec<Tool> {
    let mut order = Vec::with_capacity(Tool::ALL.len());
    if split && hidden {
        order.push(Tool::Hidden);
    }
    order.extend([Tool::List, Tool::Grid]);
    if find {
        order.push(Tool::Find);
    }
    order.extend([Tool::Search, Tool::Types]);
    if sizes {
        order.push(Tool::Sizes);
    }
    if new_folder {
        order.push(Tool::NewFolder);
    }
    order.push(Tool::Sort);
    if !split && hidden {
        order.push(Tool::Hidden);
    }
    if reset_zoom {
        order.push(Tool::ResetZoom);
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

    fn toolbar_tools(&self, origin: &ActiveFolderOrigin) -> Vec<Tool> {
        #[cfg(target_os = "linux")]
        let sizes = self.pane_size_tool_available();
        #[cfg(not(target_os = "linux"))]
        let sizes = false;
        let order = toolbar_order(
            !self.find.contains_key(&origin.key()),
            self.state.other_id().is_some(),
            cfg!(target_os = "linux"),
            sizes,
            cfg!(target_os = "linux"),
            self.zoom[zoom_owner(origin.key().0)].level != Zoom::default(),
        );
        #[cfg(target_os = "linux")]
        let order = {
            let mut order = order;
            if self.visible_preview_control_available(origin.key().0) {
                let index = order.iter().position(|tool| *tool == Tool::ResetZoom).unwrap_or(order.len());
                order.insert(index, Tool::VisibleImagePreview);
            }
            order
        };
        order
    }

    pub(super) fn folder_toolbar_action(
        &self,
        pane: PaneId,
        action: FolderAction,
        content_width: f32,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let origin = self
            .state
            .active_folder_origin()
            .filter(|origin| origin.key().0 == pane)?;
        let palette = workspace_palette::get(cx);
        let presentation = SearchPresentation::for_width(content_width);
        let (tool, label, control) = match action {
            FolderAction::Search => {
                let id = "subfolder-search";
                let control = match presentation {
                    SearchPresentation::Label => button(cx, id, SEARCH_LABEL),
                    SearchPresentation::Icon | SearchPresentation::IconAndLabel => {
                        title_toolbar::control(
                            cx,
                            id,
                            SEARCH_LABEL,
                            title_toolbar::Glyph::Search,
                            false,
                            presentation == SearchPresentation::Icon,
                        )
                    }
                };
                let control =
                    if presentation == SearchPresentation::Icon && !self.file_keyboard_blocked() {
                        view_switch::passive_toolbar_hint(
                            control.relative(),
                            origin.clone(),
                            SEARCH_LABEL,
                            cx,
                        )
                    } else {
                        control
                    };
                (Tool::Search, SEARCH_LABEL, control)
            }
            #[cfg(target_os = "linux")]
            FolderAction::NewFolder => (
                Tool::NewFolder,
                "New folder",
                button(cx, "new-folder", "New folder").when(
                    show_new_folder_outline(content_width),
                    |button| {
                        button
                            .flex_row_reverse()
                            .gap_1p5()
                            .child(title_toolbar::Glyph::Folder.icon(palette.folder))
                    },
                ),
            ),
        };
        let control = control
            .flex_shrink_0()
            .border_1()
            .border_color(rgb(palette.line))
            .role(gpui::Role::Button)
            .aria_label(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                // A GPUI mouse press can activate a pane before its click.
                // Never retarget this button to whichever pane ended active.
                if !this.state.is_active_folder_current(&origin) || this.file_keyboard_blocked() {
                    return;
                }
                match action {
                    FolderAction::Search => this.open_search_dialog(window, cx),
                    #[cfg(target_os = "linux")]
                    FolderAction::NewFolder => this.open_new_folder(window, cx),
                }
            }));
        Some(self.file_toolbar_tool(pane, tool, control, cx))
    }

    pub(super) fn file_toolbar_tool(
        &self,
        pane: PaneId,
        tool: Tool,
        button: Stateful<Div>,
        cx: &App,
    ) -> Stateful<Div> {
        // There must be only one copy of each handle in the painted tree.
        if pane != self.state.active_id() || self.state.active_folder_origin().is_none() {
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
                self.state.is_active_folder_current(origin)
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
        let Some(origin) = self.state.active_folder_origin() else {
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
    fn search_reserves_room_before_adding_the_glyph_to_the_full_label() {
        use SearchPresentation::*;
        for (width, expected) in [
            (f32::NAN, Icon),
            (384., Icon),
            (540_f32.next_down(), Icon),
            (540., Label),
            (700., Label),
            (768_f32.next_down(), Label),
            (768., IconAndLabel),
            (980., IconAndLabel),
        ] {
            assert_eq!(SearchPresentation::for_width(width), expected, "{width}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn new_folder_outline_only_spends_width_in_a_roomy_pane() {
        assert!(!show_new_folder_outline(400.));
        assert!(!show_new_folder_outline(768.));
        assert!(!show_new_folder_outline(816_f32.next_down()));
        assert!(show_new_folder_outline(816.));
        assert!(show_new_folder_outline(960.));
        assert!(!show_new_folder_outline(f32::INFINITY));
        assert!(!show_new_folder_outline(f32::NAN));
    }

    #[test]
    fn toolbar_traversal_follows_visible_order_and_exits_at_edges() {
        use Tool::*;
        let split = toolbar_order(true, true, true, true, true, false);
        assert_eq!(
            split,
            [
                Hidden, List, Grid, Find, Search, Types, Sizes, NewFolder, Sort
            ]
        );
        assert_eq!(next(&split, None, false), Some(Hidden));
        assert_eq!(next(&split, None, true), Some(Sort));
        assert_eq!(next(&split, Some(Hidden), true), None);
        assert_eq!(next(&split, Some(Sort), false), None);
        assert_eq!(next(&split, Some(List), false), Some(Grid));
        assert_eq!(
            toolbar_order(false, false, true, false, true, false),
            [List, Grid, Search, Types, NewFolder, Sort, Hidden]
        );
        let windows = toolbar_order(false, true, false, false, false, false);
        assert_eq!(windows, [List, Grid, Search, Types, Sort]);
        assert_eq!(next(&windows, Some(Grid), false), Some(Search));
        assert_eq!(next(&windows, Some(Hidden), true), None);
        let zoomed = toolbar_order(false, false, true, false, false, true);
        assert_eq!(next(&zoomed, Some(Hidden), false), Some(ResetZoom));
        assert_eq!(next(&zoomed, Some(ResetZoom), false), None);
    }
}
