//! Original-editor ratio choices, with one-shot Fit and an exact optional
//! lock. Neither selection nor pending numeric text grants write authority.
use super::*;
use wanderer_gpui::photo_crop::{AspectRatio, CROP_RATIOS, locked::LockedCrop};

const MODE_CHOICE: usize = CROP_RATIOS.len();
const FREE_CHOICE: usize = MODE_CHOICE + 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Fit,
    Lock,
}

struct Menu {
    id: Rc<()>,
    before: Crop,
    selected: Option<usize>,
    mode: Mode,
}

#[derive(Clone, Copy)]
struct Undo {
    before: Crop,
    applied: Crop,
    before_lock: Option<LockedCrop>,
    applied_lock: Option<LockedCrop>,
}

pub(super) struct State {
    focus: FocusHandle,
    undo_focus: FocusHandle,
    menu: Option<Menu>,
    undo: Option<Undo>,
    pub(super) lock: Option<lock_edit::LockEdit>,
}

impl State {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            focus: cx.focus_handle(),
            undo_focus: cx.focus_handle(),
            menu: None,
            undo: None,
            lock: None,
        }
    }

    pub(super) fn open(&self) -> bool {
        self.menu.is_some()
    }

    pub(super) fn close(&mut self) -> bool {
        self.menu.take().is_some()
    }

    pub(super) fn edited(&mut self) {
        self.close();
        self.undo = None;
    }

    fn can_undo(&self, current: Option<PhotoCrop>) -> bool {
        self.undo.is_some_and(|undo| {
            current.is_some_and(|d| d.crop() == undo.applied)
                && self.lock.map(lock_edit::LockEdit::committed) == undo.applied_lock
        })
    }

    pub(super) fn focus_order(
        &self,
        current: Option<PhotoCrop>,
    ) -> impl Iterator<Item = FocusHandle> {
        std::iter::once(self.focus.clone())
            .chain(self.can_undo(current).then(|| self.undo_focus.clone()))
    }
}

fn available(grid: ImageSize, ratio: AspectRatio) -> bool {
    let (w, h) = ratio.parts();
    w <= grid.width && h <= grid.height
}

fn fitted(before: PhotoCrop, ratio: AspectRatio) -> Option<Crop> {
    if !available(before.source_size(), ratio) {
        return None;
    }
    let crop = before.choose_aspect(Some(ratio))?.crop();
    // Rebuild the same strict untagged rectangle as a manual edit.
    (draft(before.source_size(), crop)?.crop() == crop).then_some(crop)
}

fn step(
    grid: ImageSize,
    from: Option<usize>,
    key: &str,
    can_lock: bool,
    can_unlock: bool,
) -> Option<usize> {
    let choices: Vec<_> = CROP_RATIOS
        .iter()
        .enumerate()
        .filter_map(|(i, &ratio)| available(grid, ratio).then_some(i))
        .chain(can_lock.then_some(MODE_CHOICE))
        .chain(can_unlock.then_some(FREE_CHOICE))
        .collect();
    let at = from.and_then(|i| choices.iter().position(|&v| v == i));
    match (key, at) {
        ("home", _) | ("down" | "right", None) => choices.first().copied(),
        ("end", _) | ("up" | "left", None) => choices.last().copied(),
        ("down" | "right", Some(i)) => choices.get(i + 1).or_else(|| choices.first()).copied(),
        ("up" | "left", Some(i)) => i
            .checked_sub(1)
            .and_then(|j| choices.get(j))
            .or_else(|| choices.last())
            .copied(),
        _ => from,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_fit_is_centered_and_never_transfers_aspect_authority() {
        let grid = ImageSize {
            width: 100,
            height: 140,
        };
        let before = Crop {
            x: 12,
            y: 19,
            width: 23,
            height: 31,
        };
        let original = draft(grid, before).unwrap();
        let square = AspectRatio::preset(1, 1).unwrap();
        let applied = fitted(original, square).unwrap();
        assert_eq!(
            applied,
            Crop {
                x: 12,
                y: 23,
                width: 23,
                height: 23
            }
        );
        assert_eq!(original.crop(), before);
        assert!(draft(grid, applied).unwrap().aspect().is_none());
    }

    #[test]
    fn mode_and_free_are_explicit_choices_after_available_ratios() {
        let grid = ImageSize {
            width: 1,
            height: 2,
        };
        assert_eq!(step(grid, None, "home", true, false), Some(0));
        assert_eq!(step(grid, None, "end", true, false), Some(MODE_CHOICE));
        assert_eq!(step(grid, None, "end", true, true), Some(FREE_CHOICE));
        assert_eq!(
            step(grid, Some(FREE_CHOICE), "up", true, true),
            Some(MODE_CHOICE)
        );
        assert_eq!(step(grid, Some(MODE_CHOICE), "up", true, true), Some(1));
    }

    #[test]
    fn small_grid_skips_impossible_options() {
        let grid = ImageSize {
            width: 1,
            height: 2,
        };
        assert_eq!(step(grid, None, "down", false, false), Some(0));
        assert_eq!(step(grid, None, "up", false, false), Some(1));
        assert_eq!(step(grid, Some(1), "down", false, false), Some(0));
        assert_eq!(step(grid, Some(0), "up", false, false), Some(1));
        let original = PhotoCrop::new(ImageBounds::new(1, 2).unwrap());
        assert!(fitted(original, AspectRatio::preset(16, 9).unwrap()).is_none());
    }
}

pub(super) fn trigger(form: &Form, window: &Window, cx: &Context<Browser>) -> Div {
    let id = form.id.clone();
    let undo_id = id.clone();
    let state = &form.ratio;
    let palette = workspace_palette::get(cx);
    let title = state.lock.map_or_else(
        || "Fit ratio".into(),
        |lock| {
            let (w, h) = lock.committed().ratio().parts();
            format!("Ratio {w}:{h} locked")
        },
    );
    div()
        .flex()
        .gap_2()
        .child(
            button(cx, "crop-fit-ratio", title)
                .track_focus(&state.focus)
                .role(gpui::Role::Button)
                .aria_expanded(state.open())
                .when(state.focus.is_focused(window), |b| {
                    b.bg(rgb(palette.control_hover))
                })
                .on_click(
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        if rotation::single_left_click(event) {
                            this.ratio_action(&id, Action::Open, window, cx);
                        }
                    }),
                ),
        )
        .when(state.can_undo(form.draft(cx)), |row| {
            row.child(
                button(cx, "undo-crop-fit", "Undo fit")
                    .track_focus(&state.undo_focus)
                    .role(gpui::Role::Button)
                    .when(state.undo_focus.is_focused(window), |b| {
                        b.bg(rgb(palette.control_hover))
                    })
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            if rotation::single_left_click(event) {
                                this.ratio_action(&undo_id, Action::Undo, window, cx);
                            }
                        }),
                    ),
            )
        })
}

pub(super) fn menu(form: &Form, cx: &Context<Browser>) -> Option<gpui::Stateful<Div>> {
    let pending = form.ratio.menu.as_ref()?;
    let palette = workspace_palette::get(cx);
    let options = CROP_RATIOS
        .into_iter()
        .enumerate()
        .map(|(index, ratio)| {
            let (w, h) = ratio.parts();
            (index, format!("{w}:{h}"), available(form.grid, ratio))
        })
        .chain(form.pointer.is_some().then(|| {
            (
                MODE_CHOICE,
                if pending.mode == Mode::Fit {
                    "Lock ratio"
                } else {
                    "Fit once"
                }
                .into(),
                true,
            )
        }))
        .chain(
            form.ratio
                .lock
                .is_some()
                .then(|| (FREE_CHOICE, "Free".into(), true)),
        );
    Some(
        div()
            .id("crop-ratio-menu")
            .role(gpui::Role::ListBox)
            .aria_label("Crop aspect ratio")
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .bg(rgb(palette.control))
            .child(div().text_xs().text_color(rgb(palette.muted)).child(
                if pending.mode == Mode::Fit {
                    "Fits once. You can still edit the bounds."
                } else {
                    "Lock a preset. Width and height stay paired until you choose Free."
                },
            ))
            .child(div().flex().flex_wrap().gap_2().children(options.map(
                |(index, label, enabled)| {
                    let selected = pending.selected == Some(index);
                    let id = form.id.clone();
                    let menu_id = pending.id.clone();
                    button(cx, ("crop-ratio-choice", index), label)
                        .role(gpui::Role::ListBoxOption)
                        .aria_selected(selected)
                        .when(selected, |b| b.bg(rgb(palette.accent_soft)))
                        .when(!enabled, |b| {
                            b.text_color(rgb(palette.muted))
                                .cursor(gpui::CursorStyle::Arrow)
                        })
                        .when(enabled, |b| {
                            b.on_click(cx.listener(
                                move |this, event: &gpui::ClickEvent, window, cx| {
                                    if rotation::single_left_click(event) {
                                        this.ratio_action(
                                            &id,
                                            Action::Apply(&menu_id, index),
                                            window,
                                            cx,
                                        );
                                    }
                                },
                            ))
                        })
                },
            ))),
    )
}

enum Action<'a> {
    Open,
    Undo,
    Apply(&'a Rc<()>, usize),
}

impl Browser {
    fn ratio_form(&mut self, id: &Rc<()>) -> Option<&mut Form> {
        if !self.current_crop() || self.preview_reader_busy {
            return None;
        }
        let form = self.quick_preview.as_mut()?.crop.as_mut()?;
        (Rc::ptr_eq(&form.id, id)
            && matches!(form.phase, CropPhase::Edit)
            && form.rotation.original())
        .then_some(form)
    }

    fn ratio_action(
        &mut self,
        id: &Rc<()>,
        action: Action<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() {
            return;
        }
        let Some(form) = self.ratio_form(id) else {
            return;
        };
        if matches!(action, Action::Open) && !form.commit_locked_bounds(cx) {
            return;
        }
        let current = form.draft(cx);
        match action {
            Action::Open if form.ratio.close() => {}
            Action::Open => {
                let Some(before) = current else {
                    form.message = Some(BOUNDS.into());
                    cx.notify();
                    return;
                };
                form.ratio.menu = Some(Menu {
                    id: Rc::new(()),
                    before: before.crop(),
                    selected: None,
                    mode: if form.ratio.lock.is_some() {
                        Mode::Lock
                    } else {
                        Mode::Fit
                    },
                });
            }
            Action::Apply(menu_id, index) => {
                let Some(menu) = form
                    .ratio
                    .menu
                    .as_mut()
                    .filter(|m| Rc::ptr_eq(&m.id, menu_id))
                else {
                    return;
                };
                let Some(before) = current.filter(|d| d.crop() == menu.before) else {
                    return;
                };
                if index == MODE_CHOICE && form.pointer.is_some() {
                    menu.mode = if menu.mode == Mode::Fit {
                        Mode::Lock
                    } else {
                        Mode::Fit
                    };
                    menu.id = Rc::new(());
                    menu.selected = None;
                    cx.notify();
                    return;
                }
                let old_lock = form.ratio.lock.map(lock_edit::LockEdit::committed);
                let (applied, new_lock) = if index == FREE_CHOICE && old_lock.is_some() {
                    (before.crop(), None)
                } else {
                    let Some(&ratio) = CROP_RATIOS.get(index) else {
                        return;
                    };
                    if menu.mode == Mode::Lock {
                        if form.pointer.is_none() {
                            return;
                        }
                        let Some(lock) = LockedCrop::fit(before, ratio) else {
                            return;
                        };
                        (lock.bounds(), Some(lock))
                    } else {
                        let Some(crop) = fitted(before, ratio) else {
                            return;
                        };
                        (crop, None)
                    }
                };
                form.ratio.close();
                if before.crop() != applied || old_lock != new_lock {
                    form.ratio.undo = Some(Undo {
                        before: before.crop(),
                        applied,
                        before_lock: old_lock,
                        applied_lock: new_lock,
                    });
                    form.ratio.lock = new_lock.map(lock_edit::LockEdit::new);
                    form.replace_bounds(applied, cx);
                }
            }
            Action::Undo if !form.ratio.open() && form.ratio.can_undo(current) => {
                let Some(undo) = form.ratio.undo.take() else {
                    return;
                };
                form.ratio.lock = undo.before_lock.map(lock_edit::LockEdit::new);
                form.replace_bounds(undo.before, cx);
            }
            Action::Undo => return,
        }
        form.message = None;
        form.ratio.focus.focus(window, cx);
        self.invalidate_crop_draw(id, cx);
        cx.notify();
    }

    pub(super) fn crop_ratio_key(
        &mut self,
        id: &Rc<()>,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = self.ratio_form(id) else {
            return false;
        };
        let stroke = &event.keystroke;
        if form.ratio.open() && stroke.key == "tab" {
            form.ratio.close();
            cx.notify();
            return false;
        }
        if stroke.modifiers.modified() || !window.is_window_active() {
            return false;
        }
        if form.ratio.undo_focus.is_focused(window)
            && matches!(stroke.key.as_str(), "enter" | "space")
        {
            if !event.is_held {
                self.ratio_action(id, Action::Undo, window, cx);
            }
            return true;
        }
        if !form.ratio.focus.is_focused(window) {
            return false;
        }
        let can_lock = form.pointer.is_some();
        let can_unlock = form.ratio.lock.is_some();
        match (form.ratio.menu.as_mut(), stroke.key.as_str()) {
            (Some(_), "escape") => {
                form.ratio.close();
                cx.notify();
            }
            (Some(menu), "up" | "down" | "left" | "right" | "home" | "end") => {
                menu.selected = step(
                    form.grid,
                    menu.selected,
                    stroke.key.as_str(),
                    can_lock,
                    can_unlock,
                );
                cx.notify();
            }
            (Some(menu), "enter" | "space") => {
                if !event.is_held
                    && let Some(index) = menu.selected
                {
                    let menu_id = menu.id.clone();
                    self.ratio_action(id, Action::Apply(&menu_id, index), window, cx);
                }
            }
            (None, "enter" | "space") => {
                if !event.is_held {
                    self.ratio_action(id, Action::Open, window, cx);
                }
            }
            _ => return false,
        }
        true
    }
}
