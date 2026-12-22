//! An explicit whole-archive review bound to the current checked ZIP preview.
use super::*;
use gpui::Pixels;
use std::{
    cell::RefCell,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use wanderer_gpui::{
    panes::EditPathOrigin,
    tag_catalog::projection::display_label,
    zip_extract_member::whole_archive::{self, ExtractOutcome, OutputKind, PreparedPrivateStage},
};

const STALE: &str = "The selected ZIP changed. Reopen Quick Preview before extracting.";

struct Slot(Arc<AtomicBool>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

enum Phase {
    Draft,
    Reviewing,
    Ready(PreparedPrivateStage),
    Extracting,
    Finished(String),
}

#[derive(Clone, Copy)]
enum PaintPart {
    Summary,
    Entries,
    Button,
}

#[derive(Default)]
struct Gesture {
    summary: Option<Bounds<Pixels>>,
    entries: Option<Bounds<Pixels>>,
    button: Option<Bounds<Pixels>>,
    press: Option<(Option<FocusHandle>, Option<Subscription>)>,
}

impl Gesture {
    fn paint(&mut self, part: PaintPart, bounds: Option<Bounds<Pixels>>) {
        let target = match part {
            PaintPart::Summary => &mut self.summary,
            PaintPart::Entries => &mut self.entries,
            PaintPart::Button => &mut self.button,
        };
        if *target != bounds {
            *target = bounds;
            self.press = None;
        }
    }

    fn hits(&self, position: gpui::Point<Pixels>) -> bool {
        self.summary.is_some()
            && self.entries.is_some()
            && self.button.is_some_and(|button| button.contains(&position))
    }
}

fn painted(gesture: Rc<RefCell<Gesture>>, part: PaintPart) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let visible = (bounds == bounds.intersect(&window.content_mask().bounds)
                && bounds.size.width > px(0.)
                && bounds.size.height >= px(18.))
            .then_some(bounds);
            gesture.borrow_mut().paint(part, visible);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

pub(super) struct Form {
    id: Rc<()>,
    origin: EditPathOrigin,
    source: OrdinarySelectionOrigin,
    archive: PathBuf,
    stamp: quick_preview::ArchiveStamp,
    input: Entity<FindInput>,
    entry: FocusHandle,
    close: FocusHandle,
    review: FocusHandle,
    gesture: Rc<RefCell<Gesture>>,
    _leases: Vec<Subscription>,
    phase: Phase,
    error: Option<String>,
}

impl Form {
    pub(super) fn writing(&self) -> bool {
        matches!(self.phase, Phase::Extracting)
    }
    pub(super) fn preserve_status(&self) -> bool {
        matches!(self.phase, Phase::Extracting | Phase::Finished(_))
    }
}

fn visible(path: &Path) -> String {
    display_label(&path.to_string_lossy()).text().to_owned()
}

impl Browser {
    fn can_review_whole_archive(&self, preview: &QuickPreview) -> bool {
        preview.extract.is_none()
            && preview.extract_all.is_none()
            && !preview.zip_folders.in_folders()
            && preview.zip_source.as_ref().is_some_and(|orig| {
                self.state
                    .ordinary_selection_origin()
                    .is_some_and(|(now, row)| {
                        &now == orig && row.path.as_os_str() == preview.scope.path.as_os_str()
                    })
            })
            && self.preview_is_current(preview)
            && matches!(&preview.phase, super::Phase::Archive(entries) if !entries.entries.is_empty())
    }

    pub(super) fn whole_archive_control(
        &self,
        preview: &QuickPreview,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.can_review_whole_archive(preview) {
            return None;
        }
        let id = preview.id;
        let listing_generation = preview.zip_folders.generation.clone();
        Some(
            button(cx, "extract-all-zip-action", "Extract All…")
                .role(gpui::Role::Button)
                .on_click(
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        if crate::zip_create_view::deliberate(event, window) {
                            this.open_extract_all(id, &listing_generation, true, window, cx);
                        }
                    }),
                ),
        )
    }

    pub(super) fn open_extract_all(
        &mut self,
        id: u64,
        generation: &Rc<()>,
        focus_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.quick_preview.as_ref().filter(|p| {
            p.id == id
                && Rc::ptr_eq(&p.zip_folders.generation, generation)
                && self.can_review_whole_archive(p)
        }) else {
            return;
        };
        let (Some(origin), Some(source), super::Phase::Archive(entries)) = (
            self.state.edit_path_origin(),
            preview.zip_source.clone(),
            &preview.phase,
        ) else {
            return;
        };
        let archive = preview.scope.path.clone();
        if archive.parent().map(Path::as_os_str) != Some(origin.base().as_os_str()) {
            return;
        }
        let stamp = entries.stamp.clone();
        let suggested = archive
            .file_stem()
            .and_then(|leaf| leaf.to_str())
            .unwrap_or("Extracted")
            .to_owned();
        let input = cx.new(|cx| FindInput::new_selected_labeled(suggested, "New folder name", cx));
        // The row-menu shortcut may have been activated by Return or
        // Space. Its repeats must never land in a freshly focused input.
        let entry = cx.focus_handle();
        let focus = if focus_input { input.read(cx).focus.clone() } else { entry.clone() };
        let id = Rc::new(());
        let leases = vec![
            cx.observe_window_activation(window, |this, _, _| this.revoke_whole_press()),
            cx.observe_window_visibility(window, |this, _, _, _| this.revoke_whole_press()),
            cx.observe_window_bounds(window, |this, _, _| this.revoke_whole_press()),
            cx.subscribe_in(&input, window, {
                let id = id.clone();
                move |this, _, event, window, cx| match event {
                    FindEvent::Done => this.review_extract_all(&id, window, cx),
                    FindEvent::Dismiss => {
                        this.back_from_whole_id(&id, window, cx);
                    }
                    _ => {}
                }
            }),
        ];
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        preview.extract_all = Some(Form {
            id,
            origin,
            source,
            archive,
            stamp,
            input,
            entry,
            close: cx.focus_handle(),
            review: cx.focus_handle(),
            gesture: Default::default(),
            _leases: leases,
            phase: Phase::Draft,
            error: None,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    fn whole_form(&self) -> Option<&Form> {
        self.quick_preview.as_ref()?.extract_all.as_ref()
    }

    fn whole_form_mut(&mut self) -> Option<&mut Form> {
        self.quick_preview.as_mut()?.extract_all.as_mut()
    }

    fn whole_current(&self, form: &Form) -> bool {
        self.quick_preview.as_ref().is_some_and(|preview| {
            self.preview_is_current(preview)
                && preview.extract.is_none() && !preview.zip_folders.in_folders()
                && self.state.is_edit_path_current(&form.origin)
                && self.state.ordinary_selection_origin().is_some_and(|(source, row)| {
                    source == form.source && row.path.as_os_str() == form.archive.as_os_str()
                })
                && matches!(&preview.phase, super::Phase::Archive(entries) if entries.stamp == form.stamp)
        })
    }

    pub(crate) fn whole_archive_writing(&self) -> bool {
        self.whole_form().is_some_and(Form::writing)
    }

    pub(super) fn back_from_extract_all(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preview) = self.quick_preview.as_mut() else {
            return false;
        };
        let Some(form) = &preview.extract_all else {
            return false;
        };
        if !form.writing() {
            preview.extract_all = None;
            self.preview_focus.focus(window, cx);
            cx.notify();
        }
        true
    }

    fn back_from_whole_id(&mut self, id: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .whole_form()
            .is_some_and(|form| Rc::ptr_eq(&form.id, id))
        {
            self.back_from_extract_all(window, cx);
        }
    }

    fn review_extract_all(&mut self, id: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.whole_form().filter(|f| {
            Rc::ptr_eq(&f.id, id) && matches!(f.phase, Phase::Draft) && self.whole_current(f)
        }) else {
            return;
        };
        if !window.is_visible() || !window.is_window_active() {
            return;
        }
        let Some(name) = form.input.read(cx).submission().map(str::to_owned) else {
            return;
        };
        let archive = form.archive.clone();
        let stamp = form.stamp.clone();
        let origin = form.origin.clone();
        let slot = self.preview_zip_review.clone();
        if slot
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            if let Some(form) = self.whole_form_mut() {
                form.error = Some("The previous ZIP review is still finishing.".into());
                cx.notify();
            }
            return;
        }
        let guard = Slot(slot);
        let form = self.whole_form_mut().expect("review still owns form");
        form.phase = Phase::Reviewing;
        form.error = None;
        form.close.focus(window, cx);
        let job = cx.background_executor().spawn(async move {
            let _guard = guard;
            let checked = whole_archive::review(&archive, &name)?;
            if !checked.matches_preview(&stamp)
                || checked.plan().output().parent().map(Path::as_os_str)
                    != Some(origin.base().as_os_str())
                || checked.plan().output().file_name() != Some(std::ffi::OsStr::new(&name))
            {
                return Err(STALE.into());
            }
            checked.prepare_private_stage()
        });
        let id = id.clone();
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let current = this.whole_form().is_some_and(|f| this.whole_current(f));
                let Some(form) = this
                    .whole_form_mut()
                    .filter(|f| Rc::ptr_eq(&f.id, &id) && matches!(f.phase, Phase::Reviewing))
                else {
                    return;
                };
                if !current {
                    form.phase = Phase::Finished(STALE.into());
                } else {
                    match result {
                        Ok(ticket) => form.phase = Phase::Ready(ticket),
                        Err(error) => {
                            form.phase = Phase::Draft;
                            form.error = Some(error);
                        }
                    }
                }
                form.close.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn revoke_whole_press(&mut self) {
        if let Some(form) = self.whole_form() {
            form.gesture.borrow_mut().press = None;
        }
    }

    fn whole_press(
        &mut self,
        id: &Rc<()>,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.revoke_whole_press();
        let Some(form) = self.whole_form().filter(|f| {
            Rc::ptr_eq(&f.id, id) && matches!(f.phase, Phase::Ready(_)) && self.whole_current(f)
        }) else {
            return;
        };
        if !window.is_visible()
            || !window.is_window_active()
            || event.button != gpui::MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || window.modifiers().modified()
            || !form.gesture.borrow().hits(event.position)
        {
            return;
        }
        let gesture = form.gesture.clone();
        let focus = window.focused(cx);
        let blur = focus
            .as_ref()
            .map(|focus| cx.on_blur(focus, window, |this, _, _| this.revoke_whole_press()));
        gesture.borrow_mut().press = Some((focus, blur));
    }

    fn whole_release(
        &mut self,
        id: &Rc<()>,
        event: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self
            .whole_form()
            .filter(|f| Rc::ptr_eq(&f.id, id) && matches!(f.phase, Phase::Ready(_)))
        else {
            return;
        };
        let approved = {
            let mut gesture = form.gesture.borrow_mut();
            let press = gesture.press.take();
            gesture.hits(event.position)
                && press.is_some_and(|(focus, _)| focus == window.focused(cx))
        };
        if !approved
            || !window.is_visible()
            || !window.is_window_active()
            || !self.whole_current(form)
            || event.button != gpui::MouseButton::Left
            || event.click_count != 1
            || event.modifiers.modified()
            || window.modifiers().modified()
        {
            return;
        }

        let form = self.whole_form_mut().expect("apply still owns form");
        let Phase::Ready(prepared) = std::mem::replace(&mut form.phase, Phase::Extracting) else {
            return;
        };
        let origin = form.origin.clone();
        let id = form.id.clone();
        form.close.focus(window, cx);
        let task = cx
            .background_executor()
            .spawn(async move { prepared.extract() });
        cx.spawn_in(window, async move |browser, cx| {
            let result = task.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(preview) = this.quick_preview.as_mut() else {
                    return;
                };
                let Some(form) = preview
                    .extract_all
                    .as_mut()
                    .filter(|f| Rc::ptr_eq(&f.id, &id) && f.writing())
                else {
                    return;
                };
                form.phase = Phase::Finished(match result {
                    Ok(ExtractOutcome::Created(output)) => {
                        preview.refresh_after_extract = Some(origin);
                        format!("Created {}", visible(&output))
                    }
                    Ok(ExtractOutcome::StagingMayRemain { stage, reason }) => format!(
                        "{reason} Private staging may remain at {}. No automatic retry.",
                        visible(&stage)
                    ),
                    Ok(ExtractOutcome::MayHavePublished { folder }) => format!(
                        "The folder may have been created at {}. Check it before trying again.",
                        visible(&folder)
                    ),
                    Err(error) => error,
                });
                form.close.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn whole_archive_form(form: &Form, cx: &Context<Self>) -> Div {
        let id = form.id.clone();
        let review_id = id.clone();
        let close_id = id.clone();
        let press_id = id.clone();
        let release_id = id.clone();
        let draft = matches!(form.phase, Phase::Draft);
        let writing = form.writing();
        let close = form.close.clone();
        let review = form.review.clone();
        let mut stops = vec![close.clone()];
        if draft {
            stops.insert(0, form.input.read(cx).focus.clone());
            stops.push(review.clone());
        }
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_4()
            .overflow_hidden()
            .child(div().text_lg().child("Extract All"))
            .child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .child(visible(&form.archive)),
            );
        match &form.phase {
            Phase::Draft => {
                body = body
                    .child(div().flex_shrink_0().child(form.input.clone()))
                    .child(div().text_xs().child(
                        "Create a new folder beside the ZIP. Existing items are not replaced.",
                    ));
            }
            Phase::Reviewing => {
                body = body.child("Checking the whole ZIP…");
            }
            Phase::Ready(ticket) => {
                let summary = div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .min_h(px(24.))
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .whitespace_normal()
                            .child(format!("New folder: {}", visible(ticket.plan().output()))),
                    )
                    .child(div().text_xs().whitespace_normal().child(format!(
                        "Private staging may remain after an interruption: {}",
                        visible(ticket.staging_output())
                    )))
                    .child(div().text_xs().child(format!(
                        "{} files and folders · {} bytes",
                        ticket.plan().entries().len(),
                        ticket.plan().decoded_bytes()
                    )))
                    .child(painted(form.gesture.clone(), PaintPart::Summary));
                let entries = div()
                    .id("whole-extract-reviewed-entries")
                    .size_full()
                    .overflow_y_scroll()
                    .children(ticket.plan().entries().iter().map(|item| {
                        let is_folder = matches!(item.kind(), OutputKind::Directory);
                        div()
                            .text_xs()
                            .whitespace_normal()
                            .flex_shrink_0()
                            .child(format!(
                                "{}{}",
                                display_label(item.relative_name()).text(),
                                if is_folder { "/" } else { "" },
                            ))
                    }));
                body = body.child(summary).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(entries)
                        .child(painted(form.gesture.clone(), PaintPart::Entries)),
                );
            }
            Phase::Extracting => {
                body = body.child("Creating the reviewed folder…");
            }
            Phase::Finished(message) => {
                body = body.child(
                    div()
                        .id("whole-extract-status")
                        .role(gpui::Role::Status)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(div().whitespace_normal().child(message.clone())),
                );
            }
        }
        if let Some(error) = &form.error {
            body = body.child(
                div()
                    .id("whole-extract-error")
                    .role(gpui::Role::Alert)
                    .child(error.clone()),
            );
        }
        let controls = div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2()
            .child(
                button(
                    cx,
                    "whole-extract-close",
                    if writing { "Working…" } else { "Back to ZIP" },
                )
                .track_focus(&form.close)
                .when(!writing, |b| {
                    b.on_click(cx.listener(move |this, _, window, cx| {
                        this.back_from_whole_id(&close_id, window, cx);
                    }))
                }),
            )
            .when(draft, |row| {
                row.child(
                    button(cx, "whole-extract-review", "Review Extract All")
                        .track_focus(&form.review)
                        .on_click(cx.listener(move |this, event, window, cx| {
                            if crate::zip_create_view::deliberate(event, window) {
                                this.review_extract_all(&review_id, window, cx);
                            }
                        })),
                )
            })
            .when(matches!(form.phase, Phase::Ready(_)), |row| {
                row.child(
                    button(
                        cx,
                        gpui::ElementId::NamedChild(
                            Arc::new(gpui::ElementId::View(form.input.entity_id())),
                            "publish-extract-all".into(),
                        ),
                        "Create folder",
                    )
                    .relative()
                    .child(painted(form.gesture.clone(), PaintPart::Button))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, e, w, cx| this.whole_press(&press_id, e, w, cx)),
                    )
                    .on_mouse_up(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, e, w, cx| {
                            this.whole_release(&release_id, e, w, cx)
                        }),
                    )
                    .on_mouse_up_out(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, _| this.revoke_whole_press()),
                    )
                    .on_hover(cx.listener(|this, inside, _, _| {
                        if !inside {
                            this.revoke_whole_press();
                        }
                    })),
                )
            });
        body.child(controls)
            .track_focus(&form.entry)
            .capture_any_mouse_down(cx.listener(|this, e: &gpui::MouseDownEvent, _, _| {
                if e.button != gpui::MouseButton::Left {
                    this.revoke_whole_press();
                }
            }))
            .capture_any_mouse_up(cx.listener(|this, e: &gpui::MouseUpEvent, _, _| {
                if e.button != gpui::MouseButton::Left {
                    this.revoke_whole_press();
                }
            }))
            .on_modifiers_changed(cx.listener(|this, _, _, _| this.revoke_whole_press()))
            .on_scroll(cx.listener(|this, _, _, _| this.revoke_whole_press()))
            .on_key_down(
                cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                    this.revoke_whole_press();
                    match e.keystroke.key.as_str() {
                        "escape" => {
                            this.back_from_whole_id(&id, window, cx);
                        }
                        "tab" if !writing => {
                            let backward = e.keystroke.modifiers.shift;
                            let next = match stops.iter().position(|f| f.is_focused(window)) {
                                Some(at) => (at + if backward { stops.len() - 1 } else { 1 }) % stops.len(),
                                None => if backward { stops.len() - 1 } else { 0 },
                            };
                            stops[next].focus(window, cx);
                        }
                        "enter" | "space"
                            if !e.is_held
                                && !e.keystroke.modifiers.modified()
                                && draft
                                && review.is_focused(window) =>
                        {
                            this.review_extract_all(&id, window, cx)
                        }
                        "enter" | "space"
                            if !e.is_held
                                && !e.keystroke.modifiers.modified()
                                && close.is_focused(window) =>
                        {
                            this.back_from_whole_id(&id, window, cx);
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
            )
    }
}
