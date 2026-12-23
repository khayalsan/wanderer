use super::{Browser, button, button_body, title_toolbar::Glyph};
use gpui::{
    Bounds, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, ScrollHandle, SharedString, Window, canvas, div, prelude::*, px, rgb,
};
use std::{
    cell::Cell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};
use wanderer_gpui::{
    panes::Panes,
    reorder::{Motion, Slot},
    sidebar::{self, Place, SidebarPrefs, SidebarStore},
    workspace::Intent,
};

#[cfg(target_os = "linux")]
mod keyboard;

const ROW: f32 = 30.;
const GAP: f32 = 4.;

fn is_current_folder(panes: &Panes, path: &Path) -> bool {
    // Location is the committed listing, even while a different folder is
    // being read. Compare the paths as stored, without guessing aliases.
    panes
        .active()
        .tab()
        .location
        .as_ref()
        .is_some_and(|folder| folder.path.as_os_str() == path.as_os_str())
}

#[derive(Default)]
pub struct Sidebar {
    discovered: Vec<Place>,
    prefs: SidebarPrefs,
    preview: Option<SidebarPrefs>,
    #[cfg(target_os = "linux")]
    tab_row_revision: u64,
    #[cfg(target_os = "linux")]
    keyboard: keyboard::State,
    store: Option<SidebarStore>,
    saving: bool,
    error: Option<&'static str>,
    scroll: ScrollHandle,
    motion: [RowsMotion; 2],
    suppress_release: bool,
}

impl Sidebar {
    #[cfg(target_os = "linux")]
    fn invalidate_tab_rows(&mut self) {
        self.tab_row_revision = self
            .tab_row_revision
            .checked_add(1)
            .expect("sidebar generations exhausted");
    }

    #[cfg(target_os = "linux")]
    fn tab_row_revision(&self, section: Section, path: &Path) -> Option<u64> {
        if self.saving || self.preview.is_some() {
            return None;
        }
        let path = path.as_os_str();
        let exact = match section {
            Section::Places => self
                .discovered
                .iter()
                .any(|place| place.path.as_os_str() == path),
            Section::Pins => self.prefs.pins().iter().any(|pin| pin.as_os_str() == path),
        };
        exact.then_some(self.tab_row_revision)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn initial_import_store(&self) -> Option<SidebarStore> {
        (!self.saving && self.preview.is_none() && self.prefs == SidebarPrefs::default())
            .then(|| self.store.clone())
            .flatten()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn begin_initial_import(&mut self) -> bool {
        if self.initial_import_store().is_none() {
            return false;
        }
        self.invalidate_tab_rows();
        self.saving = true;
        true
    }

    #[cfg(target_os = "linux")]
    pub(super) fn finish_initial_import(&mut self, confirmed: Option<SidebarPrefs>) {
        debug_assert!(self.saving);
        self.invalidate_tab_rows();
        self.saving = false;
        if let Some(prefs) = confirmed {
            self.prefs = prefs;
            self.error = None;
        }
    }

    pub(super) fn grabbing(&self) -> bool {
        self.motion.iter().any(|rows| rows.motion.grabbing())
    }
}

struct RowsMotion {
    motion: Motion,
    ids: HashMap<PathBuf, u64>,
    next_id: u64,
    slots: Vec<Slot>,
    paint_origin: Rc<Cell<Option<Pixels>>>,
    pointer_y: Option<Pixels>,
}

impl Default for RowsMotion {
    fn default() -> Self {
        Self {
            motion: Motion::with_gap(GAP),
            ids: HashMap::new(),
            next_id: 0,
            slots: Vec::new(),
            paint_origin: Default::default(),
            pointer_y: None,
        }
    }
}

impl RowsMotion {
    fn configure(&mut self, rows: &[(PathBuf, String)], rollback: &[PathBuf], reduced: bool) {
        self.ids
            .retain(|path, _| rows.iter().any(|(row, _)| row == path) || rollback.contains(path));
        let next = rows
            .iter()
            .map(|(path, _)| {
                let id = *self.ids.entry(path.clone()).or_insert_with(|| {
                    self.next_id += 1;
                    self.next_id
                });
                Slot { id, size: ROW }
            })
            .collect::<Vec<_>>();
        if next != self.slots {
            self.motion
                .removed_or_inserted(&next, Instant::now(), reduced);
            self.slots = next;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Places = 0,
    Pins = 1,
}

impl Section {
    const ALL: [Self; 2] = [Self::Places, Self::Pins];
    fn row_icon(self, width: f32, home: Option<&Path>, path: &Path) -> Option<Glyph> {
        // Keep the readable label first when the fixed reorder/remove bank
        // would leave too little room. This only changes the decoration.
        let minimum = match self {
            Self::Places => 166.,
            Self::Pins => 186.,
        };
        if !width.is_finite() || width < minimum {
            return None;
        }
        Some(match self {
            Self::Pins => Glyph::Pin,
            Self::Places if home == Some(path) => Glyph::Home,
            Self::Places if path.parent() == home && home.is_some() => {
                match path.file_name().and_then(|leaf| leaf.to_str()) {
                    Some("Documents") => Glyph::Documents,
                    Some("Downloads") => Glyph::Downloads,
                    _ => Glyph::Folder,
                }
            }
            Self::Places => Glyph::Folder,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Places => "place",
            Self::Pins => "pin",
        }
    }
}

impl Browser {
    pub fn load_sidebar(&mut self, cx: &mut Context<Self>) {
        let home = self.home.clone();
        let load = cx.background_executor().spawn(async move {
            let store = SidebarStore::for_user(home.as_deref());
            let loaded = store.as_ref().map(SidebarStore::load);
            let places = home.as_deref().map_or_else(Vec::new, sidebar::discover);
            (store, loaded, places)
        });
        cx.spawn(async move |this, cx| {
            let (store, loaded, places) = load.await;
            let _ = this.update(cx, |browser, cx| {
                #[cfg(target_os = "linux")]
                browser.sidebar.invalidate_tab_rows();
                browser.sidebar.discovered = places;
                match loaded {
                    Some(Ok(prefs)) => {
                        browser.sidebar.prefs = prefs;
                        browser.sidebar.store = store;
                    }
                    Some(Err(_)) => browser.sidebar.error = Some("Couldn’t load sidebar settings."),
                    None => browser.sidebar.error = Some("Sidebar settings are unavailable."),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sidebar_row_current(&self, section: Section, path: &Path) -> bool {
        if self.tree.open {
            return false;
        }
        let prefs = self.sidebar.preview.as_ref().unwrap_or(&self.sidebar.prefs);
        match section {
            Section::Places => self
                .sidebar
                .discovered
                .iter()
                .any(|place| place.path == path),
            Section::Pins => prefs.pins().iter().any(|pin| pin == path),
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn sidebar_tab_row_revision(
        &self,
        section: Section,
        path: &Path,
        window: &Window,
    ) -> Option<u64> {
        if self.tree.open
            || self.dock_drag.is_some()
            || self
                .file_frame(window)
                .panel(super::Panel::Dock(super::Dock::Places))
                .is_none()
        {
            return None;
        }
        self.sidebar.tab_row_revision(section, path)
    }

    /// A new bookmark may name only the existing selection's exact path.
    /// This checks profile state without inspecting or opening that path.
    #[cfg(target_os = "linux")]
    pub(super) fn sidebar_pin_add_revision(&self, path: &Path) -> Option<u64> {
        (path.is_absolute()
            && self.sidebar.store.is_some()
            && !self.sidebar.saving
            && self.sidebar.preview.is_none()
            && self.sidebar.prefs.pins().len() < sidebar::MAX_PINS
            && !self.sidebar.prefs.pins().iter().any(|pin| pin == path))
        .then_some(self.sidebar.tab_row_revision)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn add_sidebar_pin_from_menu(
        &mut self,
        path: PathBuf,
        expected: u64,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar_pin_add_revision(&path) == Some(expected) {
            self.edit_sidebar(cx, |prefs, _| prefs.pin(path));
        }
    }

    pub(super) fn sidebar_pin_can_remove(&self, path: &Path) -> bool {
        self.sidebar.store.is_some()
            && !self.sidebar.saving
            && self.sidebar_row_current(Section::Pins, path)
            && self.sidebar.prefs.pins().iter().any(|pin| pin == path)
    }

    pub(super) fn remove_sidebar_pin(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.sidebar_pin_can_remove(path) {
            // Edit just the checked profile entry. Never open or delete the
            // underlying folder as part of removing a bookmark.
            self.edit_sidebar(cx, |prefs, _| prefs.unpin(path));
        }
    }

    fn edit_sidebar(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut SidebarPrefs, &[Place]),
    ) {
        let Some(store) = self.sidebar.store.clone().filter(|_| !self.sidebar.saving) else {
            return;
        };
        let before = self.sidebar.prefs.clone();
        let mut next = before.clone();
        edit(&mut next, &self.sidebar.discovered);
        if before == next {
            return;
        }
        #[cfg(target_os = "linux")]
        self.sidebar.invalidate_tab_rows();
        self.sidebar.saving = true;
        self.sidebar.preview = Some(next.clone());
        let save = cx.background_executor().spawn(async move {
            let result = store.save(&before, &next);
            let reloaded = result
                .as_ref()
                .err()
                .filter(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
                .and_then(|_| store.load().ok());
            (next, result, reloaded)
        });
        cx.spawn(async move |this, cx| {
            let (next, result, reloaded) = save.await;
            let _ = this.update(cx, |browser, cx| {
                let state = &mut browser.sidebar;
                #[cfg(target_os = "linux")]
                state.invalidate_tab_rows();
                state.saving = false;
                state.preview = None;
                state.error = match (result, reloaded) {
                    (Ok(()), _) => {
                        state.prefs = next;
                        None
                    }
                    (Err(_), Some(latest)) => {
                        state.prefs = latest;
                        Some("Sidebar changed in another window. Try again.")
                    }
                    _ => Some("Couldn’t save sidebar settings."),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn cancel_sidebar_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let mut canceled = false;
        for section in Section::ALL {
            if self.sidebar.motion[section as usize].motion.grabbing() {
                let dragged = self.finish_sidebar_drag(section, false, cx);
                self.sidebar.suppress_release |= dragged;
                canceled = true;
            }
        }
        canceled
    }

    fn finish_sidebar_drag(
        &mut self,
        section: Section,
        accept: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let reduce_motion = self.reduce_motion(cx);
        let rows = &mut self.sidebar.motion[section as usize];
        rows.pointer_y = None;
        let (dragged, target) =
            rows.motion
                .release(&rows.slots, accept, Instant::now(), reduce_motion);
        if let Some((id, index)) = target
            && let Some(path) = rows
                .ids
                .iter()
                .find_map(|(path, &v)| (v == id).then(|| path.clone()))
        {
            self.edit_sidebar(cx, |prefs, places| match section {
                Section::Places => prefs.reorder_place(places, &path, index),
                Section::Pins => prefs.reorder_pin(&path, index),
            });
        }
        cx.notify();
        dragged
    }

    pub fn sidebar_view(&mut self, width: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        #[cfg(target_os = "linux")]
        self.sidebar.keyboard.begin_frame();
        let palette = crate::workspace_palette::get(cx);
        let prefs = self.sidebar.preview.as_ref().unwrap_or(&self.sidebar.prefs);
        let places = prefs
            .ordered_places(&self.sidebar.discovered)
            .into_iter()
            .map(|place| (place.path, place.label))
            .collect::<Vec<_>>();
        let pins = prefs
            .pins()
            .iter()
            .map(|path| (path.clone(), sidebar::label(path)))
            .collect::<Vec<_>>();
        let rollback = self.sidebar.prefs.pins().to_vec();
        let editable = self.sidebar.store.is_some() && !self.sidebar.saving;
        let current = self
            .state
            .active()
            .tab()
            .location
            .as_ref()
            .map(|folder| folder.path.clone())
            .filter(|path| !prefs.pins().contains(path) && prefs.pins().len() < sidebar::MAX_PINS);
        let places =
            self.sidebar_section(Section::Places, places, &[], editable, width, window, cx);
        let pins =
            self.sidebar_section(Section::Pins, pins, &rollback, editable, width, window, cx);
        self.workspace_panel(cx, palette.sidebar)
            .w(px(width))
            .overflow_hidden()
            .flex_shrink_0()
            .children(crate::details_surface::places_wash(
                self.settings.panel_layout().is_islands(),
                palette,
            ))
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar.scroll)
                    .gap_1()
                    .px_3()
                    .pb_3()
                    .pt_5()
                    .child(self.dock_header(super::Dock::Places, cx)
                        .font_weight(gpui::FontWeight(680.)))
                    .child(places)
                    .child(
                        div()
                            .mt_5()
                            .h(px(ROW))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_xs().font_weight(gpui::FontWeight(680.))
                                .text_color(rgb(palette.muted)).child("PINS"))
                            .when_some(current, |header, path| {
                                header.child(
                                    button(cx, "pin-folder", "+")
                                        .w(px(30.))
                                        .px_0()
                                        .text_lg()
                                        .text_color(rgb(palette.muted))
                                        .aria_label("Pin current folder")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.edit_sidebar(cx, |prefs, _| {
                                                prefs.pin(path.clone())
                                            })
                                        })),
                                )
                            }),
                    )
                    .child(pins)
                    .when_some(self.sidebar.error, |body, error| {
                        body.child(div().text_xs().text_color(rgb(palette.muted)).child(error))
                    }),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn sidebar_section(
        &mut self,
        section: Section,
        items: Vec<(PathBuf, String)>,
        rollback: &[PathBuf],
        editable: bool,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let reduce_motion = self.reduce_motion(cx);
        let rows = &mut self.sidebar.motion[section as usize];
        rows.configure(&items, rollback, reduce_motion);
        let painted = rows
            .motion
            .paint(&rows.slots, Instant::now(), reduce_motion);
        if rows.motion.animating() && !reduce_motion {
            window.request_animation_frame();
        }
        let dragged = rows.motion.dragged();
        let paint_origin = rows.paint_origin.clone();
        let slots = rows.slots.clone();
        let viewport = self.sidebar.scroll.clone();
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let capture = bounds.clone();
        let browser = cx.entity().downgrade();
        let sensor = canvas(
            move |bounds, _, _| {
                capture.set(Some(bounds));
                bounds
            },
            move |_, bounds, window, _| {
                // Content bounds already include the scroll offset. A wheel
                // scroll can change that origin without moving the pointer.
                if paint_origin
                    .replace(Some(bounds.origin.y))
                    .is_some_and(|old| old != bounds.origin.y)
                {
                    let scroll_drag = browser.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = scroll_drag.update(cx, |this, cx| {
                            let reduce_motion = this.reduce_motion(cx);
                            let rows = &mut this.sidebar.motion[section as usize];
                            if rows.motion.dragged().is_some()
                                && let Some(pointer_y) = rows.pointer_y
                            {
                                rows.motion.move_pointer(
                                    f32::from(pointer_y - bounds.origin.y),
                                    Instant::now(),
                                    reduce_motion,
                                );
                                cx.notify();
                            }
                        });
                    });
                }
                let update = browser.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = update.update(cx, |this, cx| {
                        let reduce_motion = this.reduce_motion(cx);
                        let rows = &mut this.sidebar.motion[section as usize];
                        if !rows.motion.grabbing() {
                            return;
                        }
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.finish_sidebar_drag(section, false, cx);
                            return;
                        }
                        rows.pointer_y = Some(event.position.y);
                        let y = f32::from(event.position.y - bounds.origin.y);
                        if rows.motion.move_pointer(y, Instant::now(), reduce_motion) {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    });
                });
                let reset = browser.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = reset.update(cx, |this, _| this.sidebar.suppress_release = false);
                    }
                });
                let release = browser.clone();
                let viewport = viewport.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let _ = release.update(cx, |this, cx| {
                        let reduce_motion = this.reduce_motion(cx);
                        if std::mem::take(&mut this.sidebar.suppress_release) {
                            cx.stop_propagation();
                            return;
                        }
                        let motion = &mut this.sidebar.motion[section as usize].motion;
                        if !motion.grabbing() {
                            return;
                        }
                        let valid = viewport.bounds().contains(&event.position)
                            && bounds.contains(&event.position);
                        if valid && motion.dragged().is_some() {
                            motion.move_pointer(
                                f32::from(event.position.y - bounds.origin.y),
                                Instant::now(),
                                reduce_motion,
                            );
                        }
                        if this.finish_sidebar_drag(section, valid, cx) {
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0();
        let count = slots.len();
        let mut painted_rows = items
            .into_iter()
            .zip(slots)
            .enumerate()
            .map(|(index, ((path, label), slot))| {
                let lifted = dragged == Some(slot.id);
                let icon = section.row_icon(width, self.home.as_deref(), &path);
                let current = is_current_folder(&self.state, &path);
                let element = self
                    .sidebar_row(
                        section,
                        path,
                        &label,
                        icon,
                        index,
                        count,
                        editable,
                        slot.id,
                        bounds.clone(),
                        current,
                        lifted,
                        cx,
                    )
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(painted[&slot.id]))
                    .h(px(ROW))
                    .rounded_lg()
                    .when(lifted, |row| row.bg(rgb(palette.accent_soft)));
                (lifted, element)
            })
            .collect::<Vec<_>>();
        painted_rows.sort_by_key(|(lifted, _)| *lifted);
        let committed_height = ROW * count as f32 + GAP * count.saturating_sub(1) as f32;
        // Retiring a slot must not clip a survivor while it slides up.
        let height = painted
            .iter()
            .filter(|(id, _)| Some(**id) != dragged)
            .map(|(_, top)| top + ROW)
            .fold(committed_height, f32::max);
        div()
            .relative()
            .h(px(height))
            .flex_shrink_0()
            .overflow_hidden()
            .child(sensor)
            .children(painted_rows.into_iter().map(|(_, element)| element))
    }

    #[allow(clippy::too_many_arguments)]
    fn sidebar_row(
        &self,
        section: Section,
        path: PathBuf,
        label: &str,
        icon: Option<Glyph>,
        index: usize,
        count: usize,
        editable: bool,
        item_id: u64,
        bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        current: bool,
        lifted: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let kind = section.label();
        let palette = crate::workspace_palette::get(cx);
        let id: SharedString = format!("{kind}:{}", path.display()).into();
        let open = path.clone();
        let remove = path.clone();
        let context = path.clone();
        #[cfg(target_os = "linux")]
        let keyboard_handle = self.sidebar.keyboard.handle(section, &path);
        let move_row = |name: &'static str, glyph: &'static str, delta: isize, enabled: bool| {
            let path = path.clone();
            button_body(name, glyph)
                .cursor_pointer()
                .w(px(20.))
                .px_0()
                .flex_shrink_0()
                .text_color(rgb(palette.subtle))
                .hover(|style| style.bg(rgb(palette.control_hover)).text_color(rgb(palette.ink)))
                .aria_label(name)
                .when(!enabled, |button| button.opacity(0.3))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if enabled {
                        this.edit_sidebar(cx, |prefs, places| match section {
                            Section::Places => prefs.move_place(places, &path, delta),
                            Section::Pins => prefs.move_pin(&path, delta),
                        });
                    }
                }))
        };
        let open_button = button_body("open", "")
            .cursor_pointer()
            .flex_1()
            .min_w_0()
            .px_3()
            .gap_3()
            .justify_start()
            .rounded_lg()
            .text_color(rgb(palette.muted))
            .hover(|style| style.bg(rgb(palette.control_hover)).text_color(rgb(palette.ink)))
            .aria_label(format!("Open {label}"));
        #[cfg(target_os = "linux")]
        let open_button = open_button
            .role(gpui::Role::Button)
            .aria_keyshortcuts("Shift+F10")
            .when_some(keyboard_handle, |button, focus| {
                button
                    .track_focus(focus)
                    .key_context("SidebarRow")
                    .focus_visible(|style| style.bg(rgb(palette.control_hover)))
                    .on_key_down(cx.listener(Browser::sidebar_keyboard_key))
            });
        let row = div().id(id).flex();
        #[cfg(target_os = "linux")]
        let row = row.relative().child(keyboard::note_row(
            self.sidebar.keyboard.painted(),
            section,
            path.clone(),
            keyboard_handle.is_some(),
        ));
        row.min_w_0()
            .items_center()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.sidebar_context(
                        section,
                        context.clone(),
                        event.position,
                        false,
                        window,
                        cx,
                    );
                }),
            )
            .child(
                open_button
                    .when(current, |button| button.aria_description("Current folder"))
                    // Keep the drag fill on the lifted row and the action
                    // controls outside of the ordinary location highlight.
                    .when(current && !lifted, |button| {
                        button
                            .relative()
                            .bg(rgb(palette.accent_soft))
                            .text_color(rgb(palette.accent_ink))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(
                                div()
                                    .absolute()
                                    .left(px(2.))
                                    .top(px(8.))
                                    .bottom(px(8.))
                                    .w(px(2.))
                                    .rounded_full()
                                    .bg(rgb(palette.focus)),
                            )
                    })
                    .when_some(icon, |button, glyph| {
                        button
                            .child(glyph.icon(if current { palette.accent_ink } else { palette.muted })
                                .size(px(if section == Section::Places { 18. } else { 16. })))
                            .child(div().flex_1().min_w_0().truncate().child(label.to_owned()))
                    })
                    .when(icon.is_none(), |button| {
                        button.child(div().w_full().truncate().child(label.to_owned()))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if editable
                                && count > 1
                                && let Some(bounds) = bounds.get()
                            {
                                this.sidebar.suppress_release = false;
                                this.focus.focus(window, cx);
                                let rows = &mut this.sidebar.motion[section as usize];
                                rows.pointer_y = Some(event.position.y);
                                rows.motion.press(
                                    &rows.slots,
                                    item_id,
                                    f32::from(event.position.y - bounds.origin.y),
                                );
                                cx.notify();
                            }
                        }),
                    )
                    .on_click(cx.listener(move |this, _event, _, cx| {
                        #[cfg(target_os = "linux")]
                        if matches!(_event, gpui::ClickEvent::Keyboard(_)) {
                            return;
                        }
                        // A read can update its originating pane, never the saved sidebar.
                        this.go(open.clone(), Intent::Open, cx);
                    })),
            )
            .child(move_row("Move earlier", "↑", -1, editable && index > 0))
            .child(move_row(
                "Move later",
                "↓",
                1,
                editable && index + 1 < count,
            ))
            .when(matches!(section, Section::Pins), |row| {
                row.child(
                    button_body("unpin", "×")
                        .cursor_pointer()
                        .w(px(20.))
                        .px_0()
                        .flex_shrink_0()
                        .text_color(rgb(palette.subtle))
                        .hover(|style| style.bg(rgb(palette.control_hover)).text_color(rgb(palette.ink)))
                        .aria_label("Remove pin")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_sidebar_pin(&remove, cx);
                        })),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wanderer_gpui::{navigation::Location, panes::PaneId};

    fn location(path: &Path) -> Location {
        Location {
            name: sidebar::label(path),
            display_path: path.display().to_string(),
            path: path.to_path_buf(),
            parent: None,
            crumbs: Vec::new(),
            rows: Vec::new(),
            #[cfg(target_os = "linux")]
            hidden_rows: Vec::new(),
        }
    }

    #[test]
    fn highlights_only_the_exact_settled_folder_in_the_active_pane() {
        let home = Path::new("/synthetic/home");
        let settled = home.join("Documents");
        let unrelated = home.join("Other").join("Documents");
        let refused = home.join("Unavailable");
        let side = home.join("Downloads");
        let mut panes = Panes::new();
        let primary = PaneId::Primary;
        assert!(!is_current_folder(&panes, &settled));

        let load = panes.begin(primary, settled.clone(), Intent::Open).unwrap();
        assert!(panes.finish(load, Ok(location(&settled))));
        assert!(is_current_folder(&panes, &settled));
        assert!(!is_current_folder(&panes, &unrelated));
        assert!(!is_current_folder(&panes, &home.join("documents")));
        assert!(!is_current_folder(&panes, home));

        let stale = panes
            .begin(primary, unrelated.clone(), Intent::Open)
            .unwrap();
        let latest = panes.begin(primary, refused.clone(), Intent::Open).unwrap();
        assert!(is_current_folder(&panes, &settled));
        assert!(!is_current_folder(&panes, &refused));
        assert!(!panes.finish(stale, Ok(location(&unrelated))));
        assert!(panes.finish(latest, Err("unavailable".into())));
        assert!(is_current_folder(&panes, &settled));

        let split = panes.open_split();
        let split_load = panes.begin(split, side.clone(), Intent::Open).unwrap();
        assert!(panes.finish(split_load, Ok(location(&side))));
        assert!(is_current_folder(&panes, &settled));
        assert!(panes.activate(split));
        assert!(is_current_folder(&panes, &side));
        assert!(!is_current_folder(&panes, &settled));
        panes.active_mut().open_tab();
        assert!(!is_current_folder(&panes, &side));
        assert_eq!(panes.close_split(), Some(split));
        assert!(is_current_folder(&panes, &settled));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tab_rows_require_exact_section_and_spelling_and_reject_stale_saved_order() {
        let p = Path::new("/synthetic/Pinned");
        let mut sidebar = Sidebar::default();
        sidebar.prefs.pin(p.to_path_buf());
        let opened = sidebar.tab_row_revision(Section::Pins, p).unwrap();
        assert_eq!(sidebar.tab_row_revision(Section::Places, p), None);
        assert_eq!(
            sidebar.tab_row_revision(Section::Pins, Path::new("/synthetic/Pinned/")),
            None
        );
        sidebar.invalidate_tab_rows();
        sidebar.saving = true;
        assert_eq!(sidebar.tab_row_revision(Section::Pins, p), None);
        sidebar.saving = false;
        // Even a failed reorder restores the same visible row under a new revision.
        assert_ne!(sidebar.tab_row_revision(Section::Pins, p), Some(opened));
        sidebar.prefs.unpin(p);
        assert_eq!(sidebar.tab_row_revision(Section::Pins, p), None);
    }

    #[test]
    fn places_use_known_home_paths_and_pins_keep_separate_glyphs() {
        let home = Path::new("/synthetic/home");
        let documents = home.join("Documents");
        let downloads = home.join("Downloads");
        let other = Path::new("/synthetic/other/Documents");
        let icon = |section: Section, path: &Path| section.row_icon(190., Some(home), path);
        assert!(matches!(icon(Section::Places, home), Some(Glyph::Home)));
        assert!(matches!(
            icon(Section::Places, &documents),
            Some(Glyph::Documents)
        ));
        assert!(matches!(
            icon(Section::Places, &downloads),
            Some(Glyph::Downloads)
        ));
        assert!(matches!(icon(Section::Places, other), Some(Glyph::Folder)));
        assert!(matches!(icon(Section::Pins, &documents), Some(Glyph::Pin)));
    }

    #[test]
    fn decoration_yields_to_existing_label_and_action_space() {
        let home = Path::new("/synthetic/home");
        assert!(Section::Places.row_icon(165.9, Some(home), home).is_none());
        assert!(Section::Pins.row_icon(185.9, Some(home), home).is_none());
        assert!(
            Section::Places
                .row_icon(f32::NAN, Some(home), home)
                .is_none()
        );
        assert!(matches!(
            Section::Places.row_icon(166., Some(home), home),
            Some(Glyph::Home)
        ));
        assert!(matches!(
            Section::Pins.row_icon(186., Some(home), home),
            Some(Glyph::Pin)
        ));
    }
}
