//! Pane-scoped visual selection. Only an ordinary single choice can enter
//! the existing, separately checked single-file actions.
use super::*;
use wanderer_gpui::{panes::VisualSelectionOrigin, workspace::SelectionEdit};

pub(super) struct PlainRowClick {
    view: VisualSelectionOrigin,
    path: PathBuf,
}

fn select_all_chord(stroke: &gpui::Keystroke) -> bool {
    let mods = stroke.modifiers;
    stroke.key == "a"
        && mods.control
        && !mods.shift
        && !mods.alt
        && !mods.platform
        && !mods.function
}

/// Shift+A is the 1.5 Types-only alias, not a general text shortcut.
fn scoped_select_all_chord(
    stroke: &gpui::Keystroke,
    matching_types: bool,
    prefer_character_input: bool,
) -> bool {
    let mods = stroke.modifiers;
    select_all_chord(stroke)
        || (matching_types
            && !prefer_character_input
            && stroke.key == "a"
            && matches!(stroke.key_char.as_deref(), Some("A" | "a"))
            && mods.shift
            && !mods.control
            && !mods.alt
            && !mods.platform
            && !mods.function)
}

fn plain_modifiers(mods: gpui::Modifiers) -> bool {
    !mods.control && !mods.shift && !mods.alt && !mods.platform && !mods.function
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Boundary {
    First,
    Last,
}

impl Boundary {
    fn key(stroke: &gpui::Keystroke, prefer_character_input: bool) -> Option<Self> {
        let mods = stroke.modifiers;
        if prefer_character_input || mods.control || mods.alt || mods.platform || mods.function {
            return None;
        }
        match stroke.key.as_str() {
            "home" => Some(Self::First),
            "end" => Some(Self::Last),
            _ => None,
        }
    }

    fn target(
        self,
        public: &[usize],
        display: &[usize],
        row_count: usize,
        extend: bool,
    ) -> Option<(usize, usize)> {
        // An existing visual range can span the whole projection. Do not
        // allocate or partially change membership past the existing set cap.
        if extend && public.len() > wanderer_gpui::marquee::MAX_SLOTS {
            return None;
        }
        let &row = match self {
            Self::First => public.first(),
            Self::Last => public.last(),
        }?;
        if row >= row_count {
            return None;
        }
        // Hidden slots are not in public. Their real painted positions still
        // count when mapping the public endpoint back to a scroll line.
        let index = match self {
            Self::First => display.iter().position(|&slot| slot == row),
            Self::Last => display.iter().rposition(|&slot| slot == row),
        }?;
        Some((row, index))
    }
}

/// Find a real public cell using the rendered geometry, not compressed selection indices.
fn next_display_row(
    order: &[usize],
    public_count: usize,
    current: Option<usize>,
    offset: isize,
) -> Option<usize> {
    let public = |&index: &usize| order[index] < public_count;
    let Some(last) = order.len().checked_sub(1) else {
        return None;
    };
    let Some(current) = current else {
        return if offset > 0 {
            (0..=last).find(public)
        } else {
            (0..=last).rev().find(public)
        };
    };
    let target = current.saturating_add_signed(offset).min(last);
    if offset > 0 {
        (target..=last)
            .find(public)
            .or_else(|| (current..target).rev().find(public))
    } else {
        (0..=target)
            .rev()
            .find(public)
            .or_else(|| (target + 1..=current).find(public))
    }
}

impl Browser {
    pub(super) fn file_select_all_chord(
        &self,
        stroke: &gpui::Keystroke,
        prefer_character_input: bool,
    ) -> bool {
        let tab = self.state.active().tab();
        scoped_select_all_chord(
            stroke,
            tab.folder_types().is_active() && !tab.visible_order().is_empty(),
            prefer_character_input,
        )
    }

    pub(super) fn select_all_file_rows_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Both chords can be input elsewhere. Match file focus itself,
        // never an input, child control, terminal, or adjacent modal.
        if !self.focus.is_focused(window)
            || !self.file_select_all_chord(&event.keystroke, event.prefer_character_input)
            || self.file_keyboard_blocked()
            || self.marquee.is_some()
            || cx.has_active_drag()
        {
            return;
        }
        let Some(origin) = self.state.visual_selection_origin(self.state.active_id()) else {
            return;
        };
        cx.stop_propagation();
        if !event.is_held {
            self.last_plain_row_click = None;
            if self.state.select_all_visible(&origin) {
                cx.notify();
            }
        }
    }

    pub(super) fn select_file_boundary_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(boundary) = Boundary::key(&event.keystroke, event.prefer_character_input) else {
            return;
        };
        // No Home/End binding on the shared root. Input, editor, drawer,
        // Terminal, and divider handlers keep their own native routing.
        if !self.focus.is_focused(window)
            || self.file_keyboard_blocked()
            || self.marquee.is_some()
            || self.tab_motion.grabbing()
            || self.sidebar.grabbing()
            || cx.has_active_drag()
        {
            return;
        }
        let pane = self.state.active_id();
        let Some(origin) = self.state.visual_selection_origin(pane) else {
            return;
        };
        let tab = self.state.active().tab();
        let Some(folder) = &tab.location else {
            return;
        };
        let extend = event.keystroke.modifiers.shift;
        let Some((row, index)) = boundary.target(
            &tab.visible_order(),
            &tab.display_order(),
            folder.rows.len(),
            extend,
        ) else {
            return;
        };
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        let path = folder.rows[row].path.clone();
        let tab_id = tab.id;
        let width = self.file_width(pane, window);
        let stride = self.zoom[zoom_owner(pane)]
            .level
            .geometry(tab.view.layout, width)
            .columns;
        self.last_plain_row_click = None;
        let accepted = if extend {
            self.state
                .edit_visual_selection(&origin, &path, SelectionEdit::Range { add: false })
        } else {
            self.state.choose_visible_single(&origin, &path)
        };
        if accepted {
            self.scroll
                .entry((pane, tab_id))
                .or_default()
                .scroll_to_item(
                    index / stride,
                    match boundary {
                        Boundary::First => ScrollStrategy::Top,
                        Boundary::Last => ScrollStrategy::Bottom,
                    },
                );
            cx.notify();
        }
    }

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
        let order = tab.display_order();
        let Some(folder) = &tab.location else {
            return;
        };
        let current = tab.visual_focus().and_then(|path| tab.display_index(path));
        let offset = delta * if vertical { stride as isize } else { 1 };
        let Some(index) = next_display_row(&order, folder.rows.len(), current, offset) else {
            return;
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

#[cfg(test)]
mod display_navigation_tests {
    use super::{Boundary, next_display_row, scoped_select_all_chord, select_all_chord};

    #[test]
    fn home_end_allow_only_bare_and_shift_canvas_commands() {
        for (key, boundary) in [
            ("home", Boundary::First),
            ("shift-home", Boundary::First),
            ("end", Boundary::Last),
            ("shift-end", Boundary::Last),
        ] {
            let key = gpui::Keystroke::parse(key).unwrap();
            assert_eq!(Boundary::key(&key, false), Some(boundary));
            assert_eq!(Boundary::key(&key, true), None);
        }
        for key in [
            "left",
            "ctrl-home",
            "alt-end",
            "super-end",
            "ctrl-shift-end",
        ] {
            assert_eq!(
                Boundary::key(&gpui::Keystroke::parse(key).unwrap(), false),
                None
            );
        }
    }

    #[test]
    fn endpoints_select_public_order_but_scroll_by_true_display_index() {
        let public = [7, 5, 3];
        let display = [12, 7, 13, 5, 3, 14];
        assert_eq!(
            Boundary::First.target(&public, &display, 8, false),
            Some((7, 1))
        );
        assert_eq!(
            Boundary::Last.target(&public, &display, 8, true),
            Some((3, 4))
        );
        assert_eq!(Boundary::First.target(&public, &[5, 3], 8, false), None);
        assert_eq!(Boundary::Last.target(&public, &display, 3, false), None);
        assert_eq!(Boundary::First.target(&[], &display, 8, false), None);
    }

    #[test]
    fn extended_endpoint_refuses_an_over_budget_projection_without_partial_range() {
        let max = wanderer_gpui::marquee::MAX_SLOTS;
        let order = (0..=max).collect::<Vec<_>>();
        assert_eq!(
            Boundary::Last.target(&order[..max], &order, max + 1, true),
            Some((max - 1, max - 1))
        );
        assert_eq!(Boundary::Last.target(&order, &order, max + 1, true), None);
        assert_eq!(
            Boundary::Last.target(&order, &order, max + 1, false),
            Some((max, max))
        );
    }

    #[test]
    fn only_exact_control_a_is_the_file_pane_chord() {
        let control_a = gpui::Keystroke::parse("ctrl-a").unwrap();
        assert!(select_all_chord(&control_a));
        for other in ["a", "ctrl-shift-a", "alt-a", "ctrl-alt-a", "ctrl-b"] {
            assert!(!select_all_chord(&gpui::Keystroke::parse(other).unwrap()));
        }
        let mut platform_a = control_a;
        platform_a.modifiers.control = false;
        platform_a.modifiers.platform = true;
        assert!(!select_all_chord(&platform_a));
    }

    #[test]
    fn shift_a_requires_a_literal_host_key_and_matching_explicit_types() {
        let mut shifted = gpui::Keystroke::parse("shift-a").unwrap();
        shifted.key_char = Some("A".into());
        assert!(scoped_select_all_chord(&shifted, true, false));
        assert!(!scoped_select_all_chord(&shifted, false, false));
        assert!(!scoped_select_all_chord(&shifted, true, true));
        shifted.key_char = Some("a".into());
        assert!(scoped_select_all_chord(&shifted, true, false)); // Caps Lock may invert the case.
        for other in [None, Some("Á"), Some("Ａ"), Some("あ"), Some("Aq")] {
            shifted.key_char = other.map(str::to_string);
            assert!(!scoped_select_all_chord(&shifted, true, false));
        }
        for extra_modifier in ["ctrl-shift-a", "alt-shift-a", "super-shift-a", "a"] {
            let mut other = gpui::Keystroke::parse(extra_modifier).unwrap();
            other.key_char = Some("A".into());
            assert!(!scoped_select_all_chord(&other, true, false));
        }
        let control = gpui::Keystroke::parse("ctrl-a").unwrap();
        assert!(scoped_select_all_chord(&control, false, false));
        assert!(scoped_select_all_chord(&control, true, true));
    }

    #[test]
    fn next_row_uses_visible_geometry_but_ignores_display_only_cells() {
        let order = [4, 0, 1, 5, 2, 6, 3, 7];
        assert_eq!(next_display_row(&order, 4, None, 3), Some(1));
        assert_eq!(next_display_row(&order, 4, None, -3), Some(6));
        assert_eq!(next_display_row(&order, 4, Some(2), 1), Some(4));
        assert_eq!(next_display_row(&order, 4, Some(1), 3), Some(4));
        assert_eq!(next_display_row(&order, 4, Some(4), -3), Some(1));
        assert_eq!(next_display_row(&order, 4, Some(6), 3), Some(6));
        assert_eq!(next_display_row(&order, 4, Some(1), -3), Some(1));
        assert_eq!(next_display_row(&order, 0, None, 3), None);
    }
}
