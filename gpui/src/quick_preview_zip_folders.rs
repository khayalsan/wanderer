//! Archive-internal navigation over the already validated, display-only ZIP listing.
use super::*;
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
struct Child {
    name: String,
    // An implicit or explicit directory has no file size to display.
    size: Option<u64>,
}

fn children(entries: &[quick_preview::ArchiveEntry], folder: &str) -> Vec<Child> {
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    let mut found = BTreeMap::new();
    for entry in entries {
        let Some(relative) = entry
            .name
            .strip_prefix(&prefix)
            .filter(|rest| !rest.is_empty())
        else {
            continue;
        };
        let (name, size) = match relative.split_once('/') {
            Some((component, _)) => (component, None),
            None => (relative, (!entry.directory).then_some(entry.size)),
        };
        // Keep exact names (case variants of implicit directories may coexist).
        // An explicit directory and its implied prefix share one row.
        found
            .entry(name)
            .and_modify(|previous| {
                if size.is_none() {
                    *previous = None;
                }
            })
            .or_insert(size);
    }
    let mut rows: Vec<_> = found
        .into_iter()
        .map(|(name, size)| Child {
            name: name.to_owned(),
            size,
        })
        .collect();
    rows.sort_by_key(|row| row.size.is_some()); // stable: exact-name order per group
    rows
}

struct Folder {
    prefix: String,
    rows: Arc<[Child]>,
    scroll: UniformListScrollHandle,
}

#[derive(Default)]
pub(super) struct View {
    pub(super) generation: Rc<()>,
    folder: Option<Folder>,
    press: Rc<RefCell<Option<Press>>>,
    keyboard: Rc<RefCell<Keyboard>>,
}

impl View {
    pub(super) fn in_folders(&self) -> bool {
        self.folder.is_some()
    }

    pub(super) fn scroll(&self) -> Option<&UniformListScrollHandle> {
        self.folder.as_ref().map(|folder| &folder.scroll)
    }

    pub(super) fn cancel_press(&self) {
        self.press.borrow_mut().take();
    }

    pub(super) fn clear_keyboard_cursor(&self) {
        self.keyboard.borrow_mut().chosen = None;
    }

    fn show(&mut self, listing: &quick_preview::ArchiveListing, prefix: Option<String>) {
        self.generation = Rc::new(());
        self.cancel_press();
        self.keyboard = Rc::new(RefCell::new(Keyboard::default()));
        self.folder = prefix.map(|prefix| Folder {
            rows: children(&listing.entries, &prefix).into(),
            prefix,
            scroll: UniformListScrollHandle::new(),
        });
    }
}

#[derive(Clone)]
pub(super) struct Owner {
    id: u64,
    listing: Arc<quick_preview::ArchiveListing>,
    generation: Rc<()>,
    selection: OrdinarySelectionOrigin,
    press: Rc<RefCell<Option<Press>>>,
    keyboard: Rc<RefCell<Keyboard>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Move {
    Toggle,
    Parent,
    Child(usize),
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    action: Move,
    bounds: Bounds<gpui::Pixels>,
}

#[derive(Default)]
struct Keyboard {
    painted: Vec<Target>,
    chosen: Option<Target>,
    leases: Vec<gpui::Subscription>,
}

impl Keyboard {
    fn step(&mut self, backwards: bool) {
        self.painted.sort_unstable_by_key(|target| target.action);
        let len = self.painted.len();
        let current = self
            .chosen
            .and_then(|c| self.painted.iter().position(|t| *t == c));
        self.chosen = match (len, current, backwards) {
            (0, _, _) => None,
            (_, None, false) => self.painted.first().copied(),
            (_, None, true) => self.painted.last().copied(),
            (_, Some(i), false) => self.painted.get((i + 1) % len).copied(),
            (_, Some(i), true) => self
                .painted
                .get(if i == 0 { len - 1 } else { i - 1 })
                .copied(),
        };
    }

    fn take_current(&mut self) -> Option<Move> {
        let target = self.chosen.take()?;
        self.painted.contains(&target).then_some(target.action)
    }
}

struct Press {
    id: Rc<()>,
    generation: Rc<()>,
    action: Move,
    position: gpui::Point<gpui::Pixels>,
    bounds: Bounds<gpui::Pixels>,
    _leases: [gpui::Subscription; 4],
}

impl Owner {
    pub(super) fn begin_key_frame(&self) {
        self.keyboard.borrow_mut().painted.clear();
    }

    // Only this action of this display generation may revoke this receipt.
    fn cancel_action(&self, action: Move) {
        let mut pending = self.press.borrow_mut();
        if pending.as_ref().is_some_and(|press| {
            press.action == action && Rc::ptr_eq(&press.generation, &self.generation)
        }) {
            pending.take();
        }
    }
}

impl Browser {
    pub(super) fn zip_folder_owner(&self) -> Option<Owner> {
        let preview = self.quick_preview.as_ref()?;
        let Phase::Archive(listing) = &preview.phase else {
            return None;
        };
        if preview.extract.is_some() || preview.extract_all.is_some() || !self.preview_is_current(preview) {
            return None;
        }
        let (selection, _) = self.state.ordinary_selection_origin()?;
        Some(Owner {
            id: preview.id,
            listing: listing.clone(),
            generation: preview.zip_folders.generation.clone(),
            selection,
            press: preview.zip_folders.press.clone(),
            keyboard: preview.zip_folders.keyboard.clone(),
        })
    }

    fn current_zip_folder_owner(&self, owner: &Owner, window: &Window) -> bool {
        window.is_visible()
            && window.is_window_active()
            && self.preview_focus.is_focused(window)
            && self.zip_folder_owner().is_some_and(|live| {
                live.id == owner.id
                    && Arc::ptr_eq(&live.listing, &owner.listing)
                    && Rc::ptr_eq(&live.generation, &owner.generation)
                    && live.selection == owner.selection
            })
    }

    pub(super) fn zip_folder_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        let mods = key.modifiers;
        if mods.control || mods.platform || mods.alt || mods.function {
            return false;
        }
        let Some(owner) = self
            .zip_folder_owner()
            .filter(|owner| self.current_zip_folder_owner(owner, window))
        else {
            return false;
        };
        if key.key == "tab" {
            let mut keyboard = owner.keyboard.borrow_mut();
            if keyboard.painted.is_empty() {
                return false;
            }
            owner.press.borrow_mut().take();
            keyboard.step(mods.shift);
            if keyboard.leases.is_empty() {
                let weak = Rc::downgrade(&owner.keyboard);
                let revoke = move || {
                    if let Some(keyboard) = weak.upgrade() {
                        keyboard.borrow_mut().chosen = None;
                    }
                };
                keyboard.leases = vec![
                    cx.observe_window_activation(window, {
                        let revoke = revoke.clone();
                        move |_, _, cx| {
                            revoke();
                            cx.notify();
                        }
                    }),
                    cx.observe_window_visibility(window, {
                        let revoke = revoke.clone();
                        move |_, _, _, cx| {
                            revoke();
                            cx.notify();
                        }
                    }),
                    cx.observe_window_bounds(window, {
                        let revoke = revoke.clone();
                        move |_, _, cx| {
                            revoke();
                            cx.notify();
                        }
                    }),
                    cx.on_blur(&self.preview_focus.clone(), window, move |_, _, cx| {
                        revoke();
                        cx.notify();
                    }),
                ];
            }
            cx.notify();
            return true;
        }
        if mods.shift || owner.keyboard.borrow().chosen.is_none() {
            return false;
        }
        match key.key.as_str() {
            "right" => {
                // A move always clears the nomination, including when a key
                // repeats as independent events on X11. Return doesn't move.
                let move_to = owner.keyboard.borrow_mut().take_current();
                if let Some(action) = move_to {
                    self.move_zip_folder(&owner, action, window, cx);
                }
                cx.notify();
                true
            }
            "enter" => true, // never fall into flat extraction while choosing folders
            "up" | "down" | "left" | "home" | "end" | "pageup" | "pagedown" => {
                owner.keyboard.borrow_mut().chosen = None;
                cx.notify();
                false // keep the existing preview scroll keys
            }
            _ => false,
        }
    }

    fn arm_zip_folder(
        &mut self,
        owner: &Owner,
        action: Move,
        at: gpui::Point<gpui::Pixels>,
        bounds: Bounds<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !bounds.contains(&at) || !self.current_zip_folder_owner(owner, window) {
            return;
        }
        let id = Rc::new(());
        // These leases exist only during one explicit press; no Window-wide
        // action route. A delayed callback cannot clear a successor press.
        let pending = Rc::downgrade(&owner.press);
        let cancel = {
            let id = id.clone();
            move || {
                if let Some(pending) = pending.upgrade() {
                    let mut pending = pending.borrow_mut();
                    if pending
                        .as_ref()
                        .is_some_and(|press| Rc::ptr_eq(&press.id, &id))
                    {
                        pending.take();
                    }
                }
            }
        };
        let activation = cx.observe_window_activation(window, {
            let cancel = cancel.clone();
            move |_, _, _| cancel()
        });
        let visibility = cx.observe_window_visibility(window, {
            let cancel = cancel.clone();
            move |_, _, _, _| cancel()
        });
        let bounds_event = cx.observe_window_bounds(window, {
            let cancel = cancel.clone();
            move |_, _, _| cancel()
        });
        let blur = cx.on_blur(&self.preview_focus.clone(), window, move |_, _, _| cancel());
        *owner.press.borrow_mut() = Some(Press {
            id,
            generation: owner.generation.clone(),
            action,
            position: at,
            bounds,
            _leases: [activation, visibility, bounds_event, blur],
        });
    }

    fn move_zip_folder(
        &mut self,
        owner: &Owner,
        action: Move,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.current_zip_folder_owner(owner, window) {
            return;
        }
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let prefix = match (action, &preview.zip_folders.folder) {
            (Move::Toggle, None) => Some(String::new()),
            (Move::Toggle, Some(_)) => None,
            (Move::Parent, Some(folder)) if !folder.prefix.is_empty() => Some(
                folder
                    .prefix
                    .rsplit_once('/')
                    .map_or("", |(parent, _)| parent)
                    .to_owned(),
            ),
            (Move::Child(index), Some(folder)) => {
                let Some(child) = folder.rows.get(index).filter(|row| row.size.is_none()) else {
                    return;
                };
                Some(if folder.prefix.is_empty() {
                    child.name.clone()
                } else {
                    format!("{}/{}", folder.prefix, child.name)
                })
            }
            _ => return,
        };
        preview.zip_folders.show(&owner.listing, prefix);
        // Never carry a flat extraction selection into or out of this view.
        preview.archive_selected = None;
        cx.notify();
    }

    pub(super) fn zip_folder_switch(
        owner: Owner,
        in_folders: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let control = button(
            cx,
            "zip-folder-mode",
            if in_folders {
                "All entries"
            } else {
                "Browse folders"
            },
        )
        .flex_shrink_0()
        .border_1()
        .border_color(rgb(palette.control_border))
        .bg(rgb(palette.control))
        .role(gpui::Role::Button);
        bind(
            control,
            owner,
            Move::Toggle,
            palette.accent_soft,
            cx.entity().downgrade(),
        )
    }

    pub(super) fn zip_folder_body(
        view: &View,
        owner: Option<Owner>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let folder = view.folder.as_ref()?;
        let palette = workspace_palette::get(cx);
        let count = folder.rows.len();
        let prefix = if folder.prefix.is_empty() {
            "Archive root".to_owned()
        } else {
            format!("Archive root / {}", folder.prefix)
        };
        let parent = (!folder.prefix.is_empty()).then(|| owner.clone()).flatten();
        let rows = folder.rows.clone();
        let browser = cx.entity().downgrade();
        let wheel_owner = owner.clone();
        Some(
            div()
                .relative()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            if let Some(owner) = wheel_owner {
                                let visible = bounds.intersect(&window.content_mask().bounds);
                                window.on_mouse_event(
                                    move |event: &gpui::ScrollEvent, phase, window, _| {
                                        if phase == gpui::DispatchPhase::Capture
                                            && visible.contains(&event.position)
                                        {
                                            if owner.keyboard.borrow_mut().chosen.take().is_some() {
                                                window.refresh();
                                            }
                                            let mut pending = owner.press.borrow_mut();
                                            if pending.as_ref().is_some_and(|press| {
                                                Rc::ptr_eq(&press.generation, &owner.generation)
                                            }) {
                                                pending.take();
                                            }
                                        }
                                    },
                                );
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(palette.line))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child(prefix),
                        )
                        .when_some(parent, |bar, owner| {
                            let control = button(cx, "zip-parent-folder", "Parent folder")
                                .flex_shrink_0()
                                .border_1()
                                .border_color(rgb(palette.control_border))
                                .bg(rgb(palette.control))
                                .role(gpui::Role::Button);
                            bar.child(bind(
                                control,
                                owner,
                                Move::Parent,
                                palette.accent_soft,
                                browser.clone(),
                            ))
                        }),
                )
                .when(count == 0, |body| {
                    body.child(div().p_4().child("This archive folder is empty."))
                })
                .when(count > 0, |body| {
                    body.child(
                        uniform_list("zip-preview-folder-children", count, move |range, _, cx| {
                            range
                                .map(|index| {
                                    let entry = &rows[index];
                                    let kind = if entry.size.is_none() {
                                        Kind::Folder
                                    } else {
                                        Kind::File
                                    };
                                    let row = div()
                                        .id(("zip-folder-child", index))
                                        .w_full()
                                        .h(px(34.))
                                        .px_4()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .border_b_1()
                                        .border_color(rgb(palette.line))
                                        .child(file_kind_icons::entry(cx, kind, &entry.name, 16.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(entry.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(rgb(palette.muted))
                                                .child(entry.size.map_or_else(
                                                    || "Folder".into(),
                                                    |size| file_size(Some(size)),
                                                )),
                                        );
                                    if let Some(owner) =
                                        owner.clone().filter(|_| entry.size.is_none())
                                    {
                                        let row = row
                                            .cursor_pointer()
                                            .hover(move |row| row.bg(rgb(palette.file_hover)))
                                            .role(gpui::Role::Button);
                                        bind(
                                            row,
                                            owner,
                                            Move::Child(index),
                                            palette.accent_soft,
                                            browser.clone(),
                                        )
                                    } else {
                                        // File rows are inert even on Linux.
                                        row
                                    }
                                })
                                .collect::<Vec<_>>()
                        })
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .track_scroll(&folder.scroll),
                    )
                }),
        )
    }
}

fn bind(
    control: Stateful<Div>,
    owner: Owner,
    action: Move,
    key_background: u32,
    browser: gpui::WeakEntity<Browser>,
) -> Stateful<Div> {
    let painted = Rc::new(RefCell::new(None::<Bounds<gpui::Pixels>>));
    let record = painted.clone();
    let paint_owner = owner.clone();
    let pressed_at = painted.clone();
    let pressed_owner = owner.clone();
    let keyboard_paint = owner.keyboard.clone();
    let key_highlight = owner
        .keyboard
        .borrow()
        .chosen
        .is_some_and(|target| target.action == action);
    let released_outside = owner.clone();
    let press_browser = browser.clone();
    control
        .relative()
        .child(
            canvas(
                move |bounds, window, _| {
                    let full = (bounds.size.width > px(0.)
                        && bounds.size.height > px(0.)
                        && bounds.intersect(&window.content_mask().bounds) == bounds)
                        .then_some(bounds);
                    *record.borrow_mut() = full;
                    {
                        let mut keyboard = keyboard_paint.borrow_mut();
                        keyboard.painted.retain(|target| target.action != action);
                        if let Some(bounds) = full {
                            keyboard.painted.push(Target { action, bounds });
                        }
                    }
                    let changed = paint_owner.press.borrow().as_ref().is_some_and(|press| {
                        Rc::ptr_eq(&press.generation, &paint_owner.generation)
                            && press.action == action
                            && full != Some(press.bounds)
                    });
                    if changed {
                        paint_owner.cancel_action(action);
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .when(key_highlight, |control| {
            control
                .bg(gpui::rgb(key_background))
                .child(div().absolute().right_2().bottom_1().text_xs().child("→"))
        })
        .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            if pressed_owner.keyboard.borrow_mut().chosen.take().is_some() {
                let _ = press_browser.update(cx, |_, cx| cx.notify());
            }
            pressed_owner.cancel_action(action);
            if event.click_count != 1 || event.first_mouse || event.modifiers.modified() {
                return;
            }
            let Some(bounds) = *pressed_at.borrow() else {
                return;
            };
            let _ = press_browser.update(cx, |this, cx| {
                this.arm_zip_folder(&pressed_owner, action, event.position, bounds, window, cx)
            });
        })
        .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, _| {
            released_outside.cancel_action(action);
        })
        .on_click(move |event, window, cx| {
            let Some(press) = owner.press.borrow_mut().take() else {
                return;
            };
            let gpui::ClickEvent::Mouse(click) = event else {
                return;
            };
            if !Rc::ptr_eq(&press.generation, &owner.generation)
                || press.action != action
                || press.position != click.down.position
                || click.down.button != gpui::MouseButton::Left
                || click.up.button != gpui::MouseButton::Left
                || click.down.click_count != 1
                || click.up.click_count != 1
                || click.down.first_mouse
                || click.down.modifiers.modified()
                || click.up.modifiers.modified()
                || !painted.borrow().is_some_and(|bounds| {
                    bounds == press.bounds && bounds.contains(&click.up.position)
                })
            {
                return;
            }
            let _ = browser.update(cx, |this, cx| {
                this.move_zip_folder(&owner, action, window, cx)
            });
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use quick_preview::ArchiveEntry;

    fn entry(name: &str, directory: bool, size: u64) -> ArchiveEntry {
        ArchiveEntry {
            name: name.to_owned(),
            directory,
            size,
        }
    }

    fn labels(rows: &[Child]) -> Vec<(&str, Option<u64>)> {
        rows.iter()
            .map(|row| (row.name.as_str(), row.size))
            .collect()
    }

    #[test]
    fn keyboard_nominates_only_painted_controls_and_consumes_one_move() {
        let target = |action, y| Target {
            action,
            bounds: Bounds {
                origin: point(px(20.), px(y)),
                size: size(px(100.), px(30.)),
            },
        };
        let mut keys = Keyboard::default();
        assert!(keys.take_current().is_none());
        keys.painted = vec![
            target(Move::Child(8), 500.),
            target(Move::Parent, 100.),
            target(Move::Toggle, 50.),
        ];
        keys.step(false);
        assert!(matches!(keys.take_current(), Some(Move::Toggle)));
        assert!(keys.take_current().is_none());
        keys.step(true);
        assert!(matches!(
            keys.chosen,
            Some(Target {
                action: Move::Child(8),
                ..
            })
        ));
        // Same action at a different viewport position is not the nomination.
        keys.painted.retain(|t| t.action != Move::Child(8));
        keys.painted.push(target(Move::Child(8), 430.));
        assert!(keys.take_current().is_none());
        keys.step(false);
        keys.step(false);
        assert!(matches!(keys.take_current(), Some(Move::Parent)));
        keys.painted.clear();
        keys.step(true);
        assert!(keys.chosen.is_none());
    }

    #[test]
    fn explicit_implicit_and_empty_folders_are_the_same_shape_without_duplicate_rows() {
        let list = [
            entry("a.txt", false, 42),
            entry("Docs/item.txt", false, 17),
            entry("Docs", true, 0),
            entry("Empty", true, 0),
            entry("Implicit/leaf.txt", false, 0),
        ];
        assert_eq!(
            labels(&children(&list, "")),
            [
                ("Docs", None),
                ("Empty", None),
                ("Implicit", None),
                ("a.txt", Some(42)),
            ]
        );
        assert_eq!(labels(&children(&list, "Docs")), [("item.txt", Some(17))]);
        assert!(children(&list, "Empty").is_empty());
        assert_eq!(
            labels(&children(&list, "Implicit")),
            [("leaf.txt", Some(0))]
        );
    }

    #[test]
    fn exact_component_prefix_and_same_leaf_do_not_bind_to_another_folder() {
        let list = [
            entry("A/Same.txt", false, 17),
            entry("Aa/Same.txt", false, 21),
            entry("a/SameOther.txt", false, 23),
            entry("A/deep/Same.txt", false, 27),
        ];
        assert_eq!(
            labels(&children(&list, "")),
            [("A", None), ("Aa", None), ("a", None)]
        );
        assert_eq!(
            labels(&children(&list, "A")),
            [("deep", None), ("Same.txt", Some(17))]
        );
        assert_eq!(labels(&children(&list, "Aa")), [("Same.txt", Some(21))]);
        assert_eq!(labels(&children(&list, "a")), [("SameOther.txt", Some(23))]);
        assert_eq!(labels(&children(&list, "A/deep")), [("Same.txt", Some(27))]);
    }
}
