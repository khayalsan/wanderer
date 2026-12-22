//! A single non-Tab focus stop for the already visible Places/Pinned rows.
use super::*;
use gpui::{FocusHandle, Size};
use std::cell::RefCell;
use wanderer_gpui::panes::ActiveFolderOrigin;

#[derive(Clone)]
pub(super) struct Row {
    section: Section,
    path: PathBuf,
    bounds: Bounds<Pixels>,
    owns_handle: bool,
}
impl Row {
    fn matches(&self, section: Section, path: &Path) -> bool {
        self.section == section && self.path.as_os_str() == path.as_os_str()
    }
}

pub(super) type Painted = Rc<RefCell<Vec<Row>>>;
#[derive(Default)]
pub(super) struct State {
    painted: Painted,
    focused: Option<Focused>,
}
struct Focused {
    handle: FocusHandle,
    row: Row,
    origin: ActiveFolderOrigin,
    revision: u64,
    viewport: Size<Pixels>,
}

impl State {
    pub(super) fn begin_frame(&mut self) {
        self.painted = Painted::default();
    }

    pub(super) fn painted(&self) -> Painted {
        self.painted.clone()
    }

    pub(super) fn handle(&self, section: Section, path: &Path) -> Option<&FocusHandle> {
        self.focused
            .as_ref()
            .filter(|focus| focus.row.matches(section, path))
            .map(|focus| &focus.handle)
    }

    fn held(&self, window: &Window) -> bool {
        self.focused
            .as_ref()
            .is_some_and(|focus| focus.handle.is_focused(window))
    }
}

pub(super) fn note_row(
    painted: Painted,
    section: Section,
    path: PathBuf,
    owns_handle: bool,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let clipped = bounds.intersect(&window.content_mask().bounds);
            if clipped.size.width >= px(24.)
                && bounds.size.height > px(0.)
                && clipped.size.height == bounds.size.height
            {
                painted.borrow_mut().push(Row {
                    section,
                    path,
                    bounds: clipped,
                    owns_handle,
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

impl Browser {
    pub(crate) fn sidebar_keyboard_focused(&self, window: &Window) -> bool {
        self.sidebar.keyboard.held(window)
    }

    // This asks only about the committed UI projection, never the filesystem.
    fn sidebar_keyboard_available(&self, window: &Window) -> bool {
        window.is_visible()
            && window.is_window_active()
            && !self.file_keyboard_blocked()
            && self.marquee.is_none()
            && !self.sidebar.grabbing()
            && !self.tab_motion.grabbing()
            && self.state.active_folder_origin().is_some()
    }

    pub(crate) fn enter_sidebar_keyboard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sidebar_keyboard_available(window) {
            return false;
        }
        let Some(origin) = self.state.active_folder_origin() else {
            return false;
        };
        let visible = self.sidebar.keyboard.painted.borrow();
        let heading_row = visible
            .iter()
            .find(|row| row.path.as_os_str() == origin.folder().as_os_str())
            .or_else(|| visible.first())
            .cloned();
        drop(visible);
        let Some(row) = heading_row else { return false };
        let Some(revision) = self.sidebar_tab_row_revision(row.section, &row.path, window) else {
            return false;
        };
        let handle = cx.focus_handle().tab_stop(false);
        handle.focus(window, cx);
        self.sidebar.keyboard.focused = Some(Focused {
            handle,
            row,
            origin,
            revision,
            viewport: window.viewport_size(),
        });
        cx.notify();
        true
    }

    pub(crate) fn leave_sidebar_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar_keyboard_focused(window) {
            self.sidebar.keyboard.focused = None;
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn checked_keyboard_sidebar_row(&self, window: &Window) -> Option<Row> {
        let focus = self.sidebar.keyboard.focused.as_ref()?;
        if !self.sidebar_keyboard_available(window)
            || focus.viewport != window.viewport_size()
            || !self.state.is_active_folder_current(&focus.origin)
            || self.sidebar_tab_row_revision(focus.row.section, &focus.row.path, window)
                != Some(focus.revision)
        {
            return None;
        }
        self.sidebar
            .keyboard
            .painted
            .borrow()
            .iter()
            .find(|row| row.owns_handle && row.matches(focus.row.section, &focus.row.path))
            .cloned()
    }

    pub(crate) fn restore_sidebar_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checked_keyboard_sidebar_row(window).is_some()
            && let Some(focus) = &self.sidebar.keyboard.focused
        {
            focus.handle.focus(window, cx);
            cx.notify();
        } else {
            self.sidebar.keyboard.focused = None;
        }
    }

    pub(crate) fn open_focused_sidebar_context(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sidebar_keyboard_focused(window) {
            return false;
        }
        if let Some(row) = self.checked_keyboard_sidebar_row(window) {
            let point = gpui::point(row.bounds.left() + px(18.), row.bounds.center().y);
            self.sidebar_context(row.section, row.path, point, true, window, cx);
        } else {
            self.leave_sidebar_keyboard(window, cx);
        }
        // This was a sidebar gesture, even if its focused row is now stale.
        true
    }

    pub(super) fn sidebar_keyboard_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sidebar_keyboard_focused(window) {
            return;
        }
        let key = &event.keystroke;
        let mods = key.modifiers;
        if mods.control
            || mods.alt
            || mods.platform
            || mods.function
            || (mods.shift && key.key != "tab")
        {
            return;
        }
        match key.key.as_str() {
            "tab" | "escape" => self.leave_sidebar_keyboard(window, cx),
            "menu" => {
                if !event.is_held {
                    self.open_focused_sidebar_context(window, cx);
                }
            }
            "enter" => {
                if !event.is_held {
                    let row = self.checked_keyboard_sidebar_row(window);
                    self.leave_sidebar_keyboard(window, cx);
                    if let Some(row) = row {
                        self.go(row.path, Intent::Open, cx);
                    }
                }
            }
            "up" | "down" => {
                if let Some(current) = self.checked_keyboard_sidebar_row(window) {
                    let visible = self.sidebar.keyboard.painted.borrow();
                    let next = visible
                        .iter()
                        .position(|row| row.matches(current.section, &current.path))
                        .and_then(|i| {
                            let next = match key.key.as_str() {
                                "up" => i.saturating_sub(1),
                                _ => i.saturating_add(1).min(visible.len().saturating_sub(1)),
                            };
                            visible.get(next).cloned()
                        });
                    drop(visible);
                    if let Some(row) = next
                        && let Some(focused) = &mut self.sidebar.keyboard.focused
                    {
                        // The same handle moves to the verified row in the next paint.
                        focused.row = row;
                        cx.notify();
                    }
                } else {
                    self.leave_sidebar_keyboard(window, cx);
                }
            }
            // Don't send plain Space to Quick Preview or auto-activate the row.
            "space" => {}
            _ => return,
        }
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focused_sidebar_rows_keep_exact_native_spelling_and_section() {
        let row = Row {
            section: Section::Pins,
            path: PathBuf::from("/synthetic/Documents"),
            bounds: Default::default(),
            owns_handle: true,
        };
        assert!(row.matches(Section::Pins, Path::new("/synthetic/Documents")));
        assert!(!row.matches(Section::Places, Path::new("/synthetic/Documents")));
        assert!(!row.matches(Section::Pins, Path::new("/synthetic/documents")));
        assert!(!row.matches(Section::Pins, Path::new("/synthetic/Documents/")));
        assert!(!row.matches(Section::Pins, Path::new("/distinct/Documents")));
    }
}
