//! X11 clockwise Crop flow. The rotated scene is a frozen reading of the
//! current original crop; editing remains available via Back to original.
use super::*;
use gpui::canvas;
use std::cell::{Cell, RefCell};
use wanderer_gpui::quick_preview::{
    CropRotation, CropRotationEpoch, CropRotationPresented, CropRotationTicket, ReviewedRotation,
};

const PAINT_NEEDED: &str = "Wait until the whole rotated photo is visible before reviewing.";
const PRESENTATION_CHANGED: &str = "The crop view changed. Close and reopen Crop to try again.";

/// GPUI's X11 logical click can pair a Left press with a different button's
/// release. Never let that become a Rotate/Review/Save action.
pub(super) fn single_left_click(event: &gpui::ClickEvent) -> bool {
    matches!(event, gpui::ClickEvent::Mouse(mouse)
        if mouse.down.button == gpui::MouseButton::Left
            && mouse.up.button == gpui::MouseButton::Left
            && mouse.down.click_count == 1 && mouse.up.click_count == 1
            && !mouse.down.first_mouse
            && !mouse.down.modifiers.modified()
            && !mouse.up.modifiers.modified())
}

fn keyboard_save_chord(stroke: &gpui::Keystroke) -> bool {
    let m = stroke.modifiers;
    stroke.key == "s" && m.control && !m.shift && !m.alt && !m.platform && !m.function
}

/// Keep the down state for the whole form (including before Review). X11
/// marks auto-repeat presses is_held:false, so that flag cannot prove a
/// fresh press. A held S can't arm after focus or phase changes; a held
/// Enter/Space can't ever become Save because the physical key is different.
#[derive(Default)]
struct SaveKeys {
    s_down: Cell<bool>,
    armed: RefCell<Option<CropRotationEpoch>>,
}

impl SaveKeys {
    fn down(&self, permit: Option<CropRotationEpoch>) {
        if !self.s_down.replace(true) {
            *self.armed.borrow_mut() = permit;
        }
    }
    fn disarm(&self) {
        self.armed.borrow_mut().take();
    }
    fn up(&self) -> Option<CropRotationEpoch> {
        self.s_down.set(false);
        self.armed.borrow_mut().take()
    }
}

pub(super) fn track_keys(panel: Div, form: &Form, cx: &Context<Browser>) -> Div {
    let press_id = form.id.clone();
    let release_id = form.id.clone();
    panel
        .capture_key_down(
            cx.listener(move |this, event: &gpui::KeyDownEvent, window, _cx| {
                let Some(form) = this
                    .quick_preview
                    .as_ref()
                    .and_then(|p| p.crop.as_ref())
                    .filter(|f| Rc::ptr_eq(&f.id, &press_id))
                else {
                    return;
                };
                let stroke = &event.keystroke;
                if stroke.key == "tab" {
                    form.rotation.keys.disarm();
                } else if stroke.key == "s" {
                    let permit = match &form.rotation.phase {
                        Phase::Reviewed { epoch, .. }
                            if keyboard_save_chord(stroke)
                                && form.rotation.save.is_focused(window)
                                && window.is_window_active()
                                && epoch.current() =>
                        {
                            Some(epoch.clone())
                        }
                        _ => None,
                    };
                    form.rotation.keys.down(permit);
                }
            }),
        )
        .capture_key_up(
            cx.listener(move |this, event: &gpui::KeyUpEvent, window, cx| {
                if event.keystroke.key != "s" {
                    return;
                }
                let Some(form) = this
                    .quick_preview
                    .as_ref()
                    .and_then(|p| p.crop.as_ref())
                    .filter(|f| Rc::ptr_eq(&f.id, &release_id))
                else {
                    return;
                };
                let armed = form.rotation.keys.up();
                if keyboard_save_chord(&event.keystroke)
                    && form.rotation.save.is_focused(window)
                    && let Some(epoch) = armed
                {
                    cx.stop_propagation();
                    this.save_rotation(&release_id, &epoch, window, cx);
                }
            }),
        )
}

struct PaintSlot {
    open: Cell<bool>,
    current: RefCell<Option<CropRotationPresented>>,
}

impl PaintSlot {
    fn new() -> Self {
        Self {
            open: Cell::new(true),
            current: RefCell::new(None),
        }
    }
    fn clear(&self) {
        if let Some(painted) = self.current.borrow_mut().take() {
            painted.epoch().revoke();
        }
    }
    fn close(&self) {
        self.open.set(false);
        self.clear();
    }
}

impl Drop for PaintSlot {
    fn drop(&mut self) {
        self.clear();
    }
}

enum Phase {
    Original,
    Rotating(CropRotationTicket),
    Inspect {
        scene: CropRotation,
        paint: Rc<PaintSlot>,
    },
    Checking {
        epoch: CropRotationEpoch,
    },
    Reviewed {
        epoch: CropRotationEpoch,
        ready: ReviewedRotation,
        leaf: String,
    },
    Saving {
        epoch: CropRotationEpoch,
        target: String,
    },
    Finished {
        warning: bool,
        message: String,
    },
}

pub(super) struct State {
    phase: Phase,
    rotate: FocusHandle,
    back: FocusHandle,
    review: FocusHandle,
    save: FocusHandle,
    keys: SaveKeys,
}

pub(super) enum Back {
    Normal,
    Restored,
    Waiting,
    Dismiss,
}

impl State {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            phase: Phase::Original,
            rotate: cx.focus_handle(),
            back: cx.focus_handle(),
            review: cx.focus_handle(),
            save: cx.focus_handle(),
            keys: SaveKeys::default(),
        }
    }

    pub(super) fn original(&self) -> bool {
        matches!(self.phase, Phase::Original)
    }

    pub(super) fn rotate_focus(&self, cx: &App) -> Option<FocusHandle> {
        #[cfg(all(test, feature = "dev-crop-scene"))]
        if dev::fixture_mode(cx) {
            return None;
        }
        (self.original() && cx.compositor_name() == "X11").then(|| self.rotate.clone())
    }

    pub(super) fn finished(&self) -> bool {
        matches!(self.phase, Phase::Finished { .. })
    }

    pub(super) fn preserve_status(&self) -> bool {
        matches!(self.phase, Phase::Saving { .. } | Phase::Finished { .. })
    }

    pub(super) fn invalidate(&self) {
        self.keys.disarm();
        match &self.phase {
            Phase::Original | Phase::Finished { .. } => {}
            Phase::Rotating(ticket) => ticket.cancel(),
            Phase::Inspect { paint, .. } => paint.clear(),
            Phase::Checking { epoch }
            | Phase::Reviewed { epoch, .. }
            | Phase::Saving { epoch, .. } => epoch.revoke(),
        }
    }

    pub(super) fn back(&mut self, window: &mut Window) -> Back {
        match &self.phase {
            Phase::Original => Back::Normal,
            Phase::Rotating(ticket) => {
                ticket.cancel();
                Back::Waiting
            }
            Phase::Inspect { scene, paint } => {
                paint.close();
                let _ = window.drop_image(scene.image().clone());
                self.phase = Phase::Original;
                Back::Restored
            }
            Phase::Saving { epoch, .. } => {
                epoch.revoke();
                Back::Waiting
            }
            Phase::Checking { epoch } | Phase::Reviewed { epoch, .. } => {
                epoch.revoke();
                Back::Dismiss
            }
            Phase::Finished { .. } => Back::Dismiss,
        }
    }
}

fn picture(scene: &CropRotation, paint: &Rc<PaintSlot>, stable: bool, cx: &App) -> Div {
    let palette = workspace_palette::get(cx);
    let scrim = rgba(palette.scrim);
    let accent = rgb(palette.accent);
    let scene = scene.clone();
    let paint = paint.clone();
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(rgb(palette.canvas))
        .child(
            canvas(
                |bounds, _, _| bounds,
                move |_, bounds, window, cx| {
                    paint.clear();
                    if !stable || !paint.open.get() {
                        return;
                    }
                    if let Some(target) = picture::fit_image_bounds(scene.image(), bounds) {
                        *paint.current.borrow_mut() =
                            scene.paint_for_review(window, cx, bounds, target, scrim, accent);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
}

pub(super) fn surface(
    form: &Form,
    window: &Window,
    cx: &Context<Browser>,
    stable: bool,
) -> Option<Div> {
    let state = &form.rotation;
    let palette = workspace_palette::get(cx);
    let (title, primary, back_label) = match &state.phase {
        Phase::Original => return None,
        Phase::Rotating(_) => ("Rotating photo…", None, "Cancel rotation"),
        Phase::Inspect { .. } => (
            "Rotated 90° clockwise",
            Some(state.review.clone()),
            "Back to original",
        ),
        Phase::Checking { .. } => ("Checking crop and destination…", None, "Cancel"),
        Phase::Reviewed { .. } => ("Review rotated copy", Some(state.save.clone()), "Cancel"),
        Phase::Saving { .. } => ("Saving rotated copy…", None, "Stop saving"),
        Phase::Finished { .. } => ("Rotated copy", None, "Done"),
    };
    let back = state.back.clone();
    let key_back = back.clone();
    let key_primary = primary.clone();
    let review = matches!(state.phase, Phase::Inspect { .. });
    let save_epoch = match &state.phase {
        Phase::Reviewed { epoch, .. } => Some(epoch.clone()),
        _ => None,
    };
    let mouse_id = form.id.clone();
    let key_id = form.id.clone();
    let mut panel = div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .key_context("PhotoCrop")
        .track_focus(&form.status)
        .on_key_down(
            cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                let stroke = &e.keystroke;
                match stroke.key.as_str() {
                    "escape" if !e.is_held => {
                        this.back_from_crop(window, cx);
                    }
                    "tab"
                        if !stroke.modifiers.control
                            && !stroke.modifiers.alt
                            && !stroke.modifiers.platform
                            && !stroke.modifiers.function =>
                    {
                        if key_back.is_focused(window)
                            && let Some(primary) = &key_primary
                        {
                            primary.focus(window, cx);
                        } else if key_primary
                            .as_ref()
                            .is_some_and(|focus| focus.is_focused(window))
                            || !stroke.modifiers.shift
                        {
                            key_back.focus(window, cx);
                        } else if let Some(primary) = &key_primary {
                            primary.focus(window, cx);
                        } else {
                            key_back.focus(window, cx);
                        }
                    }
                    "enter" | "space" if !e.is_held && !stroke.modifiers.modified() => {
                        if key_back.is_focused(window) {
                            this.back_from_crop(window, cx);
                        } else if key_primary
                            .as_ref()
                            .is_some_and(|focus| focus.is_focused(window))
                        {
                            if review {
                                this.review_rotation(&key_id, window, cx);
                            }
                        }
                    }
                    _ => {}
                }
                cx.stop_propagation();
            }),
        )
        .child(div().text_lg().child(title));
    panel = track_keys(panel, form, cx);
    match &state.phase {
        Phase::Inspect { scene, paint } => {
            panel = panel.child(picture(scene, paint, stable, cx)).child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child("To adjust the crop or file name, go back to the original."),
            );
        }
        Phase::Reviewed { ready, epoch, .. } => {
            panel = panel.child(div().child(format!("{} × {} pixels · PNG copy", ready.size().width, ready.size().height)))
                .child(div().child(extract::visible_path(ready.destination())))
                .child(div().text_xs().text_color(rgb(palette.muted)).child(
                    if epoch.current() {
                        "The original stays unchanged. Existing files won’t be replaced. Source metadata isn’t copied."
                    } else { PRESENTATION_CHANGED }
                ));
            if epoch.current() {
                panel = panel.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child("Keyboard: focus Save copy, then press Ctrl+S."),
                );
            }
        }
        Phase::Saving { epoch, target } => {
            panel = panel.child(div().child(if epoch.current() {
                format!("Saving {target}…")
            } else {
                "Stopping if the copy hasn’t been created yet…".into()
            }));
        }
        Phase::Finished { warning, message } => {
            panel = panel.child(
                div()
                    .id("rotation-result")
                    .role(gpui::Role::Alert)
                    .text_color(rgb(if *warning {
                        palette.warning()
                    } else {
                        palette.ink
                    }))
                    .child(message.clone()),
            );
        }
        _ => {}
    }
    if let Some(message) = &form.message {
        panel = panel.child(
            div()
                .id("rotation-error")
                .role(gpui::Role::Alert)
                .text_color(rgb(palette.warning()))
                .child(message.clone()),
        );
    }
    let footer = div().flex().items_center().gap_2().child(
        button(cx, "rotated-crop-back", back_label)
            .track_focus(&back)
            .role(gpui::Role::Button)
            .when(back.is_focused(window), |b| {
                b.bg(rgb(palette.control_hover))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.back_from_crop(window, cx);
            })),
    );
    let footer = if let Some(focus) = primary {
        let enabled = !matches!(&state.phase, Phase::Reviewed { epoch, .. } if !epoch.current());
        footer.child(
            button(
                cx,
                if review {
                    "review-rotated-crop"
                } else {
                    "save-rotated-crop"
                },
                if review { "Review copy" } else { "Save copy" },
            )
            .track_focus(&focus)
            .role(gpui::Role::Button)
            .when(!review, |b| b.aria_keyshortcuts("Control+S"))
            .bg(rgb(if focus.is_focused(window) {
                palette.control_hover
            } else {
                palette.accent_soft
            }))
            .on_click(cx.listener(
                move |this, event: &gpui::ClickEvent, window, cx| {
                    if enabled && single_left_click(event) {
                        if review {
                            this.review_rotation(&mouse_id, window, cx);
                        }
                        if let Some(epoch) = &save_epoch {
                            this.save_rotation(&mouse_id, epoch, window, cx);
                        }
                    }
                },
            )),
        )
    } else {
        footer
    };
    Some(panel.child(footer))
}

impl Browser {
    pub(super) fn invalidate_rotation(&mut self, id: &Rc<()>, cx: &mut Context<Self>) {
        if let Some(form) = self
            .quick_preview
            .as_ref()
            .and_then(|p| p.crop.as_ref())
            .filter(|f| Rc::ptr_eq(&f.id, id))
            && !form.rotation.original()
        {
            form.rotation.invalidate();
            cx.notify();
        }
    }

    pub(super) fn rotate_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.compositor_name() != "X11"
            || !window.is_window_active()
            || self.preview_reader_busy
            || !self.current_crop()
        {
            return;
        }
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let Some(form) = preview.crop.as_mut().filter(|f| {
            f.rotation.rotate_focus(cx).is_some()
                && matches!(f.phase, CropPhase::Edit)
                && !f.pointer.as_ref().is_some_and(pointer::Pointer::editing)
        }) else {
            return;
        };
        let Some(draft) = form.draft(cx) else {
            form.message = Some(BOUNDS.into());
            cx.notify();
            return;
        };
        if form.leaf.read(cx).submission().is_none() {
            return;
        }
        let Some(opener) = preview.crop_opener.as_mut() else {
            return;
        };
        let Some(bound) = opener.bound.as_ref() else {
            return;
        };
        let Ok((ticket, work)) = bound.prepare_rotation(draft) else {
            return;
        };
        let bound = opener.bound.take().unwrap();
        let id = form.id.clone();
        let preview_id = preview.id;
        form.rotation.phase = Phase::Rotating(ticket);
        form.message = None;
        form.status.focus(window, cx);
        self.preview_reader_busy = true;
        let job = cx
            .background_executor()
            .spawn(async move { bound.run_rotation(work) });
        cx.spawn_in(window, async move |browser, cx| {
            let (bound, result) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                this.preview_reader_busy = false;
                if this.current_crop()
                    && let Some(preview) =
                        this.quick_preview.as_mut().filter(|p| p.id == preview_id)
                    && let Some(form) = preview.crop.as_mut().filter(|f| Rc::ptr_eq(&f.id, &id))
                    && let Phase::Rotating(ticket) = &form.rotation.phase
                    && let Some(opener) = preview.crop_opener.as_mut().filter(|o| o.bound.is_none())
                    && Arc::ptr_eq(bound.image(), &form.source)
                {
                    let checked = bound.rotation_source_current();
                    opener.bound = checked.then_some(bound);
                    form.rotation.phase = match result {
                        Ok(scene)
                            if checked && window.is_window_active() && ticket.accepts(&scene) =>
                        {
                            Phase::Inspect {
                                scene,
                                paint: Rc::new(PaintSlot::new()),
                            }
                        }
                        Ok(_) if !checked => Phase::Finished {
                            warning: true,
                            message: STALE.into(),
                        },
                        Err(reason) if !checked => Phase::Finished {
                            warning: true,
                            message: reason,
                        },
                        _ => Phase::Original,
                    };
                    form.status.focus(window, cx);
                    cx.notify();
                }
                this.read_latest_preview(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn review_rotation(
        &mut self,
        expected_id: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview_reader_busy || !self.current_crop() || !window.is_window_active() {
            return;
        }
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let Some(form) = preview
            .crop
            .as_mut()
            .filter(|f| Rc::ptr_eq(&f.id, expected_id))
        else {
            return;
        };
        let Phase::Inspect { scene, paint } = &form.rotation.phase else {
            return;
        };
        let Some(name) = form.leaf.read(cx).submission().map(str::to_owned) else {
            return;
        };
        if let Err(reason) = validate_crop_name(&name) {
            form.message = Some(reason);
            cx.notify();
            return;
        }
        let Some(opener) = preview.crop_opener.as_mut() else {
            return;
        };
        let Some(bound) = opener.bound.as_ref() else {
            return;
        };
        let Some(painted) = paint.current.borrow_mut().take() else {
            form.message = Some(PAINT_NEEDED.into());
            cx.notify();
            return;
        };
        let epoch = painted.epoch();
        let work = match bound.freeze_rotation(painted, window, cx) {
            Ok(work) => work,
            Err(reason) => {
                epoch.revoke();
                form.message = Some(reason);
                cx.notify();
                return;
            }
        };
        paint.close();
        let _ = window.drop_image(scene.image().clone());
        let bound = opener.bound.take().unwrap();
        let id = form.id.clone();
        let preview_id = preview.id;
        let stop = form.stop.clone();
        form.rotation.phase = Phase::Checking {
            epoch: epoch.clone(),
        };
        form.message = None;
        form.status.focus(window, cx);
        self.preview_reader_busy = true;
        let job = cx.background_executor().spawn(async move {
            let result = bound.review_rotation(work, &name, &stop);
            (result, name)
        });
        cx.spawn_in(window, async move |browser, cx| {
            let (result, leaf) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                this.preview_reader_busy = false;
                let current = this.current_crop();
                if let Some(preview) = this.quick_preview.as_mut().filter(|p| p.id == preview_id)
                    && let Some(form) = preview.crop.as_mut().filter(|f| Rc::ptr_eq(&f.id, &id))
                    && matches!(form.rotation.phase, Phase::Checking { .. })
                {
                    form.rotation.phase = match result {
                        Ok(ready) if current && epoch.current() && window.is_window_active() => {
                            Phase::Reviewed { ready, leaf, epoch }
                        }
                        Ok(_) => Phase::Finished {
                            warning: true,
                            message: PRESENTATION_CHANGED.into(),
                        },
                        Err(message) => Phase::Finished {
                            warning: true,
                            message,
                        },
                    };
                    form.status.focus(window, cx);
                    cx.notify();
                }
                this.read_latest_preview(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn save_rotation(
        &mut self,
        expected_id: &Rc<()>,
        expected_epoch: &CropRotationEpoch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview_reader_busy || !self.current_crop() || !window.is_window_active() {
            return;
        }
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let Some(form) = preview.crop.as_mut().filter(|f| {
            Rc::ptr_eq(&f.id, expected_id)
                && matches!(&f.rotation.phase,
                Phase::Reviewed { epoch, .. } if epoch.same(expected_epoch) && epoch.current())
        }) else {
            return;
        };
        let state = std::mem::replace(
            &mut form.rotation.phase,
            Phase::Finished {
                warning: true,
                message: PRESENTATION_CHANGED.into(),
            },
        );
        let Phase::Reviewed { epoch, ready, leaf } = state else {
            unreachable!()
        };
        if form.stop.load(Ordering::Relaxed)
            || form.leaf.read(cx).submission() != Some(leaf.as_str())
        {
            epoch.revoke();
            form.status.focus(window, cx);
            cx.notify();
            return;
        }
        let target = extract::visible_path(ready.destination());
        let permit = match ready.confirm(window, cx, &leaf) {
            Ok(permit) => permit,
            Err(_) => {
                epoch.revoke();
                form.status.focus(window, cx);
                cx.notify();
                return;
            }
        };
        let id = form.id.clone();
        let preview_id = preview.id;
        let origin = form.origin.clone();
        form.rotation.phase = Phase::Saving {
            epoch,
            target: target.clone(),
        };
        form.status.focus(window, cx);
        self.preview_reader_busy = true;
        let job = cx.background_executor().spawn(async move { permit.save() });
        cx.spawn_in(window, async move |browser,cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this,window,cx| {
                this.preview_reader_busy = false;
                if let Some(preview) = this.quick_preview.as_mut().filter(|p| p.id == preview_id)
                    && let Some(form) = preview.crop.as_mut().filter(|f| Rc::ptr_eq(&f.id,&id))
                    && matches!(form.rotation.phase, Phase::Saving { .. })
                {
                    let (message, warning) = match result {
                        Ok(CropSaveOutcome::Created(path)) => {
                            preview.refresh_after_crop = Some(origin);
                            (format!("Created {}", extract::visible_path(&path)), false)
                        }
                        Ok(CropSaveOutcome::MayExist) => (
                            format!("A copy may exist at {target}. The final location or sync could not be verified. Check the folder before trying again."), true),
                        Err(message) => (message,true),
                    };
                    form.rotation.phase = Phase::Finished { warning, message };
                    form.status.focus(window,cx);
                    cx.notify();
                }
                this.read_latest_preview(cx);
            });
        }).detach();
        cx.notify();
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;
    use gpui::{ClickEvent, MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent};

    #[test]
    fn rotated_actions_require_matching_left_press_and_release() {
        let click = |down, up, count| {
            ClickEvent::Mouse(MouseClickEvent {
                down: MouseDownEvent {
                    button: down,
                    click_count: count,
                    ..Default::default()
                },
                up: MouseUpEvent {
                    button: up,
                    click_count: count,
                    ..Default::default()
                },
            })
        };
        assert!(single_left_click(&click(
            MouseButton::Left,
            MouseButton::Left,
            1
        )));
        for (down, up, clicks) in [
            (MouseButton::Left, MouseButton::Right, 1),
            (MouseButton::Right, MouseButton::Left, 1),
            (MouseButton::Right, MouseButton::Right, 1),
            (MouseButton::Left, MouseButton::Left, 2),
        ] {
            assert!(!single_left_click(&click(down, up, clicks)));
        }
        assert!(!single_left_click(&ClickEvent::default()));
    }

    #[test]
    fn keyboard_save_uses_distinct_unambiguous_chord() {
        let parsed = |s| gpui::Keystroke::parse(s).unwrap();
        assert!(keyboard_save_chord(&parsed("ctrl-s")));
        for wrong in [
            "enter",
            "space",
            "ctrl-enter",
            "s",
            "alt-s",
            "ctrl-shift-s",
            "ctrl-alt-s",
        ] {
            assert!(!keyboard_save_chord(&parsed(wrong)), "{wrong}");
        }
    }
}
