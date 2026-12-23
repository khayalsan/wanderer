//! Coarse kind and explicit extension Types filters for the originating pane.
use super::*;
use wanderer_gpui::{
    folder_types::{FolderTypes, TypeChoices},
    panes::{EditPathOrigin, PaneTypesOrigin},
};

const TYPES: [Filter; 3] = [Filter::All, Filter::Files, Filter::Folders];
const WIDTH: f32 = 88.;
const FADE: f32 = 0.155;

fn reveal(progress: f32, reduced_motion: bool) -> (f32, f32) {
    let t = if reduced_motion {
        1.
    } else {
        progress.clamp(0., 1.)
    };
    let eased = 1. - (1. - t).powi(3);
    (4. * eased, 0.72 + 0.28 * eased)
}

fn label(filter: Filter) -> &'static str {
    match filter {
        Filter::All => "All types",
        Filter::Files => "Files",
        Filter::Folders => "Folders",
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Item {
    Coarse(Filter),
    Extensions,
    Back,
    Folders,
    Extension(Box<str>),
    Clear,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Coarse,
    Extensions,
}

pub(super) struct TypePicker {
    location: EditPathOrigin,
    exact: PaneTypesOrigin,
    committed: Filter,
    checked: FolderTypes,
    choices: TypeChoices,
    error: bool,
    page: Page,
    cursor: Option<usize>,
    scroll: gpui::ScrollHandle,
    receipt: Rc<()>,
    focus: FocusHandle,
    started: Instant,
}

impl TypePicker {
    fn items(&self) -> Vec<Item> {
        match self.page {
            Page::Coarse => TYPES
                .map(Item::Coarse)
                .into_iter()
                .chain([Item::Extensions])
                .collect(),
            Page::Extensions => [Item::Back, Item::Folders]
                .into_iter()
                .chain(self.choices.extensions.iter().cloned().map(Item::Extension))
                .chain([Item::Clear])
                .collect(),
        }
    }

    fn index(&self) -> usize {
        self.cursor.unwrap_or_else(|| match self.page {
            Page::Coarse => TYPES
                .iter()
                .position(|&kind| kind == self.committed)
                .unwrap_or(0),
            Page::Extensions => 1,
        })
    }

    fn checked(&self, item: &Item) -> bool {
        match item {
            Item::Coarse(kind) => *kind == self.committed,
            Item::Folders => self.checked.folders(),
            Item::Extension(ext) => self.checked.extensions().any(|selected| selected == &**ext),
            _ => false,
        }
    }

    fn candidate(
        &self,
        item: &Item,
    ) -> Result<FolderTypes, wanderer_gpui::folder_types::InvalidTypes> {
        if item == &Item::Clear {
            return Ok(FolderTypes::default());
        }
        let mut folders = self.checked.folders();
        let mut extensions = self.checked.extensions().collect::<Vec<_>>();
        match item {
            Item::Folders => folders = !folders,
            Item::Extension(ext) => {
                if let Some(at) = extensions.iter().position(|&selected| selected == &**ext) {
                    extensions.remove(at);
                } else if self.choices.extensions.contains(ext) {
                    extensions.push(ext);
                } else {
                    return Err(wanderer_gpui::folder_types::InvalidTypes::InvalidExtension);
                }
            }
            _ => return Err(wanderer_gpui::folder_types::InvalidTypes::InvalidExtension),
        }
        FolderTypes::checked(folders, extensions)
    }

    fn move_cursor(&mut self, index: usize) {
        self.cursor = Some(index);
        if self.page == Page::Extensions {
            self.scroll.scroll_to_item(index);
        }
    }

    fn open_page(&mut self, page: Page) {
        self.page = page;
        self.cursor = if page == Page::Coarse {
            Some(TYPES.len())
        } else {
            None
        };
        self.scroll = gpui::ScrollHandle::new();
        self.error = false;
    }
}

fn stepped(index: usize, len: usize, delta: isize) -> usize {
    (index as isize + delta).rem_euclid(len as isize) as usize
}

/// Display escaped control or directional overrides without changing the
/// canonical bytes used to match a real POSIX file name.
fn visible_extension(ext: &str) -> String {
    let suffix = ext.trim_end_matches(char::is_whitespace).len();
    let mut display = String::new();
    for (index, ch) in ext.char_indices() {
        if index >= suffix
            || ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            display.extend(ch.escape_unicode());
        } else {
            display.push(ch);
        }
    }
    display
}

impl Browser {
    fn type_picker_current(&self, picker: &TypePicker) -> bool {
        self.state.is_edit_path_current(&picker.location)
            && self.state.is_folder_types_current(&picker.exact)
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
            .is_some_and(|picker| picker.location.key().0 == pane)
        {
            self.dismiss_type_picker(window, cx);
            return;
        }
        if !self.state.activate(pane) {
            return;
        }
        let (Some(location), Some(exact)) = (
            self.state.edit_path_origin(),
            self.state.folder_types_origin(),
        ) else {
            return;
        };
        let tab = self.state.active().tab();
        let committed = tab.view.filter;
        let checked = tab.folder_types().clone();
        let choices = TypeChoices {
            extensions: Vec::new(),
            limited: false,
        };
        self.sort_menu = None;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.type_picker = Some(TypePicker {
            location,
            exact,
            committed,
            checked,
            choices,
            error: false,
            page: Page::Coarse,
            cursor: None,
            scroll: Default::default(),
            receipt: Rc::new(()),
            focus,
            started: Instant::now(),
        });
        cx.notify();
    }

    fn act_on_type(
        &mut self,
        receipt: &Rc<()>,
        item: Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self
            .type_picker
            .as_ref()
            .filter(|p| Rc::ptr_eq(&p.receipt, receipt))
        else {
            return;
        };
        if !self.type_picker_current(picker) || !picker.focus.is_focused(window) {
            self.dismiss_type_picker(window, cx);
            return;
        }
        match item {
            Item::Coarse(filter) if picker.page == Page::Coarse => {
                let (pane, _) = picker.location.key();
                let changed = filter != picker.committed;
                self.dismiss_type_picker(window, cx);
                if changed {
                    self.change_view(pane, window, cx, |view| view.filter = filter);
                }
            }
            Item::Extensions if picker.page == Page::Coarse => {
                let choices = self.state.active().tab().folder_type_choices();
                if let Some(picker) = &mut self.type_picker {
                    picker.choices = choices;
                    picker.open_page(Page::Extensions);
                    cx.notify();
                }
            }
            Item::Back if picker.page == Page::Extensions => {
                if let Some(picker) = &mut self.type_picker {
                    picker.open_page(Page::Coarse);
                    cx.notify();
                }
            }
            Item::Folders | Item::Extension(_) | Item::Clear if picker.page == Page::Extensions => {
                let Ok(next) = picker.candidate(&item) else {
                    if let Some(picker) = &mut self.type_picker {
                        picker.error = true;
                        cx.notify();
                    }
                    return;
                };
                if next == picker.checked || !self.state.set_folder_types(&picker.exact, next) {
                    return;
                }
                let Some(exact) = self.state.folder_types_origin() else {
                    self.dismiss_type_picker(window, cx);
                    return;
                };
                let tab = self.state.active().tab();
                if let Some(picker) = &mut self.type_picker {
                    picker.exact = exact;
                    picker.checked = tab.folder_types().clone();
                    picker.choices = tab.folder_type_choices();
                    // A retained label can disappear when unchecked. Keep the
                    // keyboard on the same surviving action, never on a moved
                    // index from the prior set.
                    picker.cursor = picker.items().iter().position(|choice| choice == &item);
                    if let Some(index) = picker.cursor {
                        picker.scroll.scroll_to_item(index);
                    }
                    picker.error = false;
                    cx.notify();
                }
            }
            _ => {}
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
        let mods = event.keystroke.modifiers;
        if !mods.control && !mods.platform && !mods.alt && !mods.function {
            let items = picker.items();
            let now = picker.index();
            let mut activate = None;
            match event.keystroke.key.as_str() {
                "up" => picker.move_cursor(stepped(now, items.len(), -1)),
                "down" => picker.move_cursor(stepped(now, items.len(), 1)),
                "home" => picker.move_cursor(0),
                "end" => picker.move_cursor(if picker.page == Page::Coarse {
                    TYPES.len() - 1
                } else {
                    items.len() - 1
                }),
                "right" if picker.page == Page::Coarse => activate = Some(Item::Extensions),
                "left" if picker.page == Page::Extensions => activate = Some(Item::Back),
                "enter" | "space" if !event.is_held => activate = items.get(now).cloned(),
                "escape" | "tab" => {
                    self.dismiss_type_picker(window, cx);
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
            if let Some(item) = activate {
                let receipt = picker.receipt.clone();
                self.act_on_type(&receipt, item, window, cx);
            }
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn type_menu_item(
        &self,
        picker: &TypePicker,
        index: usize,
        item: Item,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let text: SharedString = match &item {
            Item::Coarse(kind) => label(*kind).into(),
            Item::Extensions => "Extensions…  ›".into(),
            Item::Back => "‹  Back to types".into(),
            Item::Folders => "Folders".into(),
            Item::Extension(ext) => visible_extension(ext).into(),
            Item::Clear => "Clear extensions and folders".into(),
        };
        let checked = picker.checked(&item);
        let is_checkbox = matches!(item, Item::Folders | Item::Extension(_));
        let cursor = picker.cursor == Some(index);
        let enabled = item != Item::Clear || picker.checked.is_active();
        let receipt = picker.receipt.clone();
        button(cx, ("kind-filter-option", index), text)
            .role(if is_checkbox {
                gpui::Role::MenuItemCheckBox
            } else {
                gpui::Role::MenuItem
            })
            .when(is_checkbox, |item| {
                item.aria_toggled(if checked {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .child(
                    div()
                        .ml_auto()
                        .text_color(rgb(palette.accent))
                        .child(if checked { "✓" } else { " " }),
                )
            })
            .when(matches!(item, Item::Coarse(_)), |item| {
                item.aria_selected(checked)
            })
            .justify_start()
            .min_w_0()
            .overflow_hidden()
            .border_l_2()
            .border_color(if checked {
                rgb(palette.focus).into()
            } else {
                rgba(0)
            })
            .when(cursor, |item| {
                item.bg(rgb(palette.control_hover)).aria_active_descendant()
            })
            .when(checked, |item| {
                item.text_color(rgb(palette.accent_ink))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
            })
            .when(!enabled, |item| {
                item.text_color(rgb(palette.muted))
                    .cursor(gpui::CursorStyle::Arrow)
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
            .when(enabled, |row| {
                row.on_click(cx.listener(move |this, _, window, cx| {
                    this.act_on_type(&receipt, item.clone(), window, cx);
                }))
            })
    }

    pub(super) fn type_picker(
        &self,
        pane: PaneId,
        committed: Filter,
        selected_types: usize,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let opened = self
            .type_picker
            .as_ref()
            .filter(|picker| picker.location.key().0 == pane);
        let trigger = Rc::new(Cell::new(None::<Bounds<gpui::Pixels>>));
        let measured = trigger.clone();
        // Changing Types must not resize this trigger and wrap the split
        // pane toolbar while the picker is open.
        let title: SharedString = if selected_types == 0 {
            label(committed).into()
        } else {
            let short = if committed == Filter::All {
                "Types"
            } else {
                label(committed)
            };
            format!("{short} · {selected_types}").into()
        };
        div()
            .id("kind-filter-picker")
            .relative()
            .w(px(WIDTH))
            .flex_shrink_0()
            .child(
                button(cx, "kind-filter", title)
                    .w_full()
                    .when(selected_types != 0, |button| button.text_xs())
                    .justify_between()
                    .role(gpui::Role::Button)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .aria_label(format!("Filter types: {}, {selected_types} explicit choices", label(committed)))
                    .aria_expanded(opened.is_some())
                    .aria_keyshortcuts("Alt+ArrowDown")
                    .when(opened.is_some(), |button| button.bg(rgb(palette.accent_soft)))
                    .when(!enabled, |button| button.text_color(rgb(palette.muted)).cursor(gpui::CursorStyle::Arrow))
                    .child(div().text_xs().text_color(rgb(palette.muted)).child(if opened.is_some() { "▴" } else { "▾" }))
                    .when(enabled, |button| {
                        self.file_toolbar_tool(pane, Tool::Types, button.on_click(cx.listener(
                            move |this, _, window, cx| this.toggle_type_picker(pane, window, cx),
                        )), cx)
                    }),
            )
            .when_some(opened, |root, picker| {
                let (travel, opacity) = reveal(
                    picker.started.elapsed().as_secs_f32() / FADE,
                    self.reduce_motion(cx),
                );
                let extension_page = picker.page == Page::Extensions;
                root.child(
                    canvas(move |bounds, _, _| measured.set(Some(bounds)), |_, (), _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .child(
                    deferred(anchored()
                        .position_mode(AnchoredPositionMode::Local)
                        .position(point(px(WIDTH), px(30. + travel)))
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            div()
                                .id("kind-filter-menu")
                                .role(gpui::Role::Menu)
                                .aria_label(if extension_page { "Filter by file extension and folders" } else { "Filter by type" })
                                .track_focus(&picker.focus)
                                .occlude()
                                .flex()
                                .flex_col()
                                .w(px(if extension_page { 238. } else { 154. }))
                                .p_1()
                                .rounded(px(9.))
                                .border_1()
                                .border_color(rgb(palette.control_border))
                                .bg(rgb(palette.picker_surface()))
                                .shadow_lg()
                                .opacity(opacity)
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                                .on_mouse_down_out(cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                                    if !trigger.get().is_some_and(|rect| rect.contains(&event.position)) {
                                        this.dismiss_type_picker(window, cx);
                                    }
                                }))
                                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                                    this.type_picker_key(event, window, cx);
                                }))
                                .when(extension_page, |menu| menu.child(
                                    div().px_2().py_1().text_xs().text_color(rgb(palette.muted))
                                        .child("Match any checked extension or Folders."),
                                ))
                                .when(extension_page && picker.choices.limited, |menu| menu.child(
                                    div().px_2().py_1().text_xs().text_color(rgb(palette.muted))
                                        .child("Too many extensions to list. Previous choices are still available."),
                                ))
                                .when(extension_page && picker.error, |menu| menu.child(
                                    div().id("kind-filter-error").role(gpui::Role::Alert).px_2().py_1().text_xs()
                                        .child("Too many choices. Remove one before adding another."),
                                ))
                                .child(
                                    div().id("kind-filter-items").flex().flex_col()
                                        .when(extension_page, |items| items.max_h(px(280.)).overflow_y_scroll().track_scroll(&picker.scroll))
                                        .children(picker.items().into_iter().enumerate().map(|(i, item)| self.type_menu_item(picker, i, item, cx))),
                                ),
                        ))
                        .priority(1),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_reveal_eases_into_its_settled_gap_and_skips_for_reduced_motion() {
        assert_eq!(reveal(0., false), (0., 0.72));
        let halfway = reveal(0.5, false);
        assert_eq!(halfway.0, 3.5);
        assert!(halfway.1 > 0.72 && halfway.1 < 1.);
        assert_eq!(reveal(1., false), (4., 1.));
        assert_eq!(reveal(2., false), (4., 1.));
        assert_eq!(reveal(0., true), (4., 1.));
    }

    #[test]
    fn keyboard_order_wraps_without_committing() {
        assert_eq!(stepped(0, 4, 1), 1);
        assert_eq!(stepped(1, 4, 1), 2);
        assert_eq!(stepped(3, 4, 1), 0);
        assert_eq!(stepped(0, 4, -1), 3);
    }

    #[test]
    fn control_and_directional_labels_are_visible_but_match_original_bytes() {
        assert_eq!(visible_extension(".txt"), ".txt");
        assert_eq!(visible_extension(".x\u{202e}u "), ".x\\u{202e}u\\u{20}");
        assert_eq!(visible_extension(".a\\b"), ".a\\b");
    }
}
