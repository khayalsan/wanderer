//! Explicit Linux label-only settings. No associated files or migration.
use super::*;
use gpui::Pixels;
use std::cell::RefCell;
use wanderer_gpui::tag_catalog::label_settings::{
    self as tags, AddCommit, AddReview, AddVerification, Current, FolderCommit, FolderReview,
    Roster, SetupCommit, SetupReview, SetupVerification,
};
use wanderer_gpui::tag_catalog::projection::display_label;

enum Phase {
    Observe(Current),
    Folder(FolderReview),
    Setup(SetupReview),
    Add(AddReview),
    Busy { writing: bool },
    VerifyFolder,
    VerifySetup(SetupVerification),
    VerifyLabel(AddVerification),
    Refresh,
}

enum Job {
    Read,
    ReviewFolder,
    ReviewSetup,
    ReviewLabel(String),
    CreateFolder(FolderReview),
    Enroll(SetupReview),
    Add(AddReview),
    VerifySetup(SetupVerification),
    VerifyLabel(AddVerification),
}

impl Job {
    fn writing(&self) -> bool {
        matches!(self, Self::CreateFolder(_) | Self::Enroll(_) | Self::Add(_))
    }

    fn run(self) -> (Phase, Option<&'static str>) {
        let outcome = match self {
            Self::Read => tags::read().map(Phase::Observe),
            Self::ReviewFolder => tags::review_private_folder().map(Phase::Folder),
            Self::ReviewSetup => tags::review_setup().map(Phase::Setup),
            Self::ReviewLabel(input) => tags::review_add(input).map(Phase::Add),
            Self::CreateFolder(review) => review.confirm().map(|result| match result {
                FolderCommit::PrivateFolderReady => Phase::Observe(Current::NeedsEnrollment),
                FolderCommit::NeedsVerification => Phase::VerifyFolder,
            }),
            Self::Enroll(review) => review.confirm().map(|result| match result {
                SetupCommit::Initialized => Phase::Refresh,
                SetupCommit::NeedsVerification(check) => Phase::VerifySetup(check),
            }),
            Self::Add(review) => review.confirm().map(|result| match result {
                AddCommit::Added(roster) => Phase::Observe(Current::Ready(roster)),
                AddCommit::NeedsVerification(check) => Phase::VerifyLabel(check),
            }),
            Self::VerifySetup(check) => {
                return match check.verify() {
                    Ok(Some(roster)) => (
                        Phase::Observe(Current::Ready(roster)),
                        Some("The current label store was verified."),
                    ),
                    Ok(None) => (
                        Phase::VerifySetup(check),
                        Some("Setup is not confirmed. Nothing was retried."),
                    ),
                    Err(error) => (Phase::VerifySetup(check), Some(error.message())),
                };
            }
            Self::VerifyLabel(check) => {
                return match check.verify() {
                    Ok(Some(roster)) => (
                        Phase::Observe(Current::Ready(roster)),
                        Some("The reviewed label is in the current store."),
                    ),
                    Ok(None) => (
                        Phase::VerifyLabel(check),
                        Some("The reviewed change could not be confirmed. Nothing was retried."),
                    ),
                    Err(error) => (Phase::VerifyLabel(check), Some(error.message())),
                };
            }
        };
        match outcome {
            Ok(next) => (next, None),
            Err(err) => (Phase::Refresh, Some(err.message())),
        }
    }
}

#[derive(Default)]
struct Activation {
    summary: Option<Bounds<Pixels>>,
    button: Option<Bounds<Pixels>>,
    press: Option<(Option<FocusHandle>, Option<Subscription>)>,
}

impl Activation {
    fn paint(&mut self, summary: bool, bounds: Option<Bounds<Pixels>>) {
        let value = if summary {
            &mut self.summary
        } else {
            &mut self.button
        };
        if *value != bounds {
            *value = bounds;
            self.press = None;
        }
    }

    fn hit(&self, position: gpui::Point<Pixels>) -> bool {
        self.summary.is_some() && self.button.is_some_and(|bounds| bounds.contains(&position))
    }
}

fn paint_receipt(activation: Rc<RefCell<Activation>>, summary: bool) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let exact = (bounds == bounds.intersect(&window.content_mask().bounds)
                && bounds.size.width > px(0.)
                && bounds.size.height >= px(18.))
            .then_some(bounds);
            activation.borrow_mut().paint(summary, exact);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

pub(super) struct Labels {
    id: Rc<()>,
    generation: usize,
    activation: Rc<RefCell<Activation>>,
    _leases: [Subscription; 3],
    input: Entity<FindInput>,
    close: FocusHandle,
    primary: FocusHandle,
    phase: Phase,
    notice: Option<&'static str>,
}

impl Labels {
    fn button(&self) -> Option<&'static str> {
        match self.phase {
            Phase::Observe(Current::NeedsPrivateFolder) => Some("Review private folder"),
            Phase::Observe(Current::NeedsEnrollment) => Some("Review setup"),
            Phase::Observe(Current::Ready(_)) => Some("Review label"),
            Phase::Folder(_) => Some("Create private folder"),
            Phase::Setup(_) => Some("Initialize labels"),
            Phase::Add(_) => Some("Add label"),
            Phase::VerifyFolder | Phase::VerifySetup(_) | Phase::VerifyLabel(_) => Some("Verify"),
            Phase::Refresh => Some("Read labels"),
            Phase::Busy { .. } => None,
        }
    }

    fn confirming(&self) -> bool {
        matches!(
            self.phase,
            Phase::Folder(_) | Phase::Setup(_) | Phase::Add(_)
        )
    }

    fn writing(&self) -> bool {
        matches!(self.phase, Phase::Busy { writing: true })
    }

    fn editing(&self) -> bool {
        matches!(self.phase, Phase::Observe(Current::Ready(_)))
    }
}

impl Browser {
    fn tag_labels(&self) -> Option<&Labels> {
        self.settings.dialog.as_ref()?.tag_labels.as_ref()
    }

    fn tag_labels_mut(&mut self) -> Option<&mut Labels> {
        self.settings.dialog.as_mut()?.tag_labels.as_mut()
    }

    pub(super) fn open_tag_labels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.shortcuts.saving {
            return;
        }
        let Some(dialog) = self.settings.dialog.as_mut().filter(|d| {
            d.page == SettingsPage::Appearance
                && !d.saving
                && d.custom_editor.is_none()
                && d.profile_import.is_none()
                && d.tag_labels.is_none()
        }) else {
            return;
        };
        let close = cx.focus_handle();
        close.focus(window, cx);
        dialog.tag_labels = Some(Labels {
            id: Rc::new(()),
            generation: 0,
            activation: Default::default(),
            _leases: [
                cx.observe_window_activation(window, |browser, _, _| browser.revoke_tag_press()),
                cx.observe_window_visibility(window, |browser, _, _, _| browser.revoke_tag_press()),
                cx.observe_window_bounds(window, |browser, _, _| browser.revoke_tag_press()),
            ],
            // Allow four UTF-8 bytes per permitted UTF-16 unit; the label
            // review remains responsible for the canonical 32-unit limit.
            input: cx.new(|cx| FindInput::new_bounded_labeled(String::new(), "New label", 128, cx)),
            close,
            primary: cx.focus_handle(),
            phase: Phase::Refresh,
            notice: None,
        });
        self.tag_labels_job(Job::Read, window, cx);
    }

    pub(crate) fn tag_labels_writing(&self) -> bool {
        self.tag_labels().is_some_and(Labels::writing)
    }

    pub(super) fn dismiss_tag_labels(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.settings.dialog.as_mut() else {
            return false;
        };
        let Some(labels) = dialog.tag_labels.as_ref() else {
            return false;
        };
        if !labels.writing() {
            dialog.tag_labels = None;
            dialog.tags_opener.focus(window, cx);
            cx.notify();
        }
        true
    }

    fn tag_labels_primary(
        &mut self,
        view: &Rc<()>,
        generation: usize,
        approved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self
            .tag_labels_mut()
            .filter(|f| Rc::ptr_eq(&f.id, view) && f.generation == generation)
        else {
            return;
        };
        if form.button().is_none() || form.confirming() != approved {
            return;
        }
        let input = if form.editing() {
            let Some(draft) = form.input.read(cx).submission() else {
                form.notice = Some("Finish entering a valid label.");
                cx.notify();
                return;
            };
            if wanderer_gpui::tag_catalog::normalized_name(draft).is_none() {
                form.notice = Some("Enter a label of at most 32 characters.");
                cx.notify();
                return;
            }
            draft.to_owned()
        } else {
            String::new()
        };
        let job = match std::mem::replace(&mut form.phase, Phase::Refresh) {
            Phase::Observe(Current::NeedsPrivateFolder) => Job::ReviewFolder,
            Phase::Observe(Current::NeedsEnrollment) => Job::ReviewSetup,
            Phase::Observe(Current::Ready(_)) => Job::ReviewLabel(input),
            Phase::Folder(review) => Job::CreateFolder(review),
            Phase::Setup(review) => Job::Enroll(review),
            Phase::Add(review) => Job::Add(review),
            Phase::VerifySetup(check) => Job::VerifySetup(check),
            Phase::VerifyLabel(check) => Job::VerifyLabel(check),
            Phase::VerifyFolder | Phase::Refresh => Job::Read,
            previous @ Phase::Busy { .. } => {
                form.phase = previous;
                return;
            }
        };
        self.tag_labels_job(job, window, cx);
    }

    fn tag_labels_job(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.tag_labels_mut() else {
            return;
        };
        let clear_input = matches!(&job, Job::Add(_) | Job::VerifyLabel(_));
        let id = form.id.clone();
        form.generation += 1;
        form.activation = Default::default();
        let job_generation = form.generation;
        form.phase = Phase::Busy {
            writing: job.writing(),
        };
        form.notice = None;
        form.close.focus(window, cx);
        let worker = cx.background_executor().spawn(async move { job.run() });
        cx.spawn_in(window, async move |browser, cx| {
            let (phase, notice) = worker.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(form) = this.tag_labels_mut().filter(|form| {
                    Rc::ptr_eq(&form.id, &id)
                        && form.generation == job_generation
                        && matches!(form.phase, Phase::Busy { .. })
                }) else {
                    return;
                };
                if clear_input && matches!(&phase, Phase::Observe(Current::Ready(_))) {
                    form.input
                        .update(cx, |input, cx| input.clear_inline_value(window, cx));
                }
                form.generation += 1;
                form.activation = Default::default();
                form.phase = phase;
                form.notice = notice;
                // Return and held keys from Review never activate Apply.
                form.close.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn revoke_tag_press(&mut self) {
        if let Some(form) = self.tag_labels() {
            form.activation.borrow_mut().press = None;
        }
    }

    fn tag_confirm_down(
        &mut self,
        id: &Rc<()>,
        generation: usize,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.revoke_tag_press();
        let Some(form) = self
            .tag_labels()
            .filter(|f| Rc::ptr_eq(&f.id, id) && f.generation == generation && f.confirming())
        else {
            return;
        };
        if !window.is_visible()
            || !window.is_window_active()
            || event.button != gpui::MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || !form.activation.borrow().hit(event.position)
        {
            return;
        }
        let activation = form.activation.clone();
        let focus = window.focused(cx);
        let blur = focus
            .as_ref()
            .map(|focus| cx.on_blur(focus, window, |browser, _, _| browser.revoke_tag_press()));
        activation.borrow_mut().press = Some((focus, blur));
    }

    fn tag_confirm_up(
        &mut self,
        id: &Rc<()>,
        generation: usize,
        event: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self
            .tag_labels()
            .filter(|f| Rc::ptr_eq(&f.id, id) && f.generation == generation && f.confirming())
        else {
            return;
        };
        let approved = {
            let mut gate = form.activation.borrow_mut();
            let press = gate.press.take();
            gate.hit(event.position) && press.is_some_and(|(focus, _)| focus == window.focused(cx))
        };
        if approved
            && window.is_visible()
            && window.is_window_active()
            && event.button == gpui::MouseButton::Left
            && event.click_count == 1
            && !event.modifiers.modified()
        {
            self.tag_labels_primary(id, generation, true, window, cx);
        }
    }

    pub(super) fn tag_labels_overlay(
        &self,
        window: &Window,
        frame: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let form = self.tag_labels()?;
        let id = form.id.clone();
        let click_id = id.clone();
        let confirm_down = id.clone();
        let confirm_up = id.clone();
        let confirming = form.confirming();
        let generation = form.generation;
        let available = form.button();
        let writing = form.writing();
        let mut focus = vec![form.close.clone()];
        if form.editing() {
            focus.push(form.input.read(cx).focus.clone());
        }
        if available.is_some() && !confirming {
            focus.push(form.primary.clone());
        }
        let close = form.close.clone();
        let primary = form.primary.clone();
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(196., 475.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(200., 530.);
        let mut body = div().id(("tag-labels-body", generation)).min_h_0().overflow_y_scroll()
            .p_3().flex().flex_col().gap_2()
            .child(div().text_xs().text_color(rgb(frame.muted))
                .child("Manage local label names. Tagging files and importing old tags are not available yet."));
        let summary = |message: String| {
            div()
                .relative()
                .flex_shrink_0()
                .min_h(px(20.))
                .whitespace_normal()
                .child(message)
                .child(paint_receipt(form.activation.clone(), true))
        };
        body = match &form.phase {
            Phase::Observe(Current::NeedsPrivateFolder) => {
                body.child("Set up a private folder for local tag labels.")
            }
            Phase::Observe(Current::NeedsEnrollment) => {
                body.child("The private folder is empty. Initialize it before adding a label.")
            }
            Phase::Observe(Current::Ready(roster)) => body.child(label_list(roster, frame)),
            Phase::Folder(_) => body.child(summary(
                "Create one private folder in your existing Wanderer profile?".into(),
            )),
            Phase::Setup(_) => body.child(summary(
                "Initialize tag labels in the reviewed empty folder?".into(),
            )),
            Phase::Add(review) => body
                .child(summary(format!(
                    "Add label: {}",
                    display_label(review.label()).text()
                )))
                .child(label_list(review.reviewed_roster(), frame)),
            Phase::Busy { writing } => {
                body.child(if *writing { "Saving…" } else { "Checking…" })
            }
            Phase::VerifyFolder | Phase::VerifySetup(_) | Phase::VerifyLabel(_) => body.child(
                "The change may have been saved. Verify the current state before trying again.",
            ),
            Phase::Refresh => body,
        };
        if let Some(note) = form.notice {
            body = body.child(
                div()
                    .id("tag-labels-status")
                    .role(gpui::Role::Status)
                    .text_color(rgb(frame.muted))
                    .child(note),
            );
        }
        let footer = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(rgb(frame.line))
            .child(
                settings_button(
                    "close-tag-labels",
                    if writing {
                        "Saving…"
                    } else {
                        "Back to Settings"
                    },
                    frame,
                )
                .track_focus(&form.close)
                .role(gpui::Role::Button)
                .focus(|style| style.bg(rgb(frame.control_hover)))
                .when(!writing, |button| {
                    button.on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_tag_labels(window, cx);
                    }))
                }),
            )
            .when_some(available, |buttons, text| {
                let primary = settings_button("tag-labels-primary", text, frame)
                    .id(("tag-labels-primary", generation))
                    .relative()
                    .role(gpui::Role::Button);
                buttons.child(if confirming {
                    primary
                        .child(paint_receipt(form.activation.clone(), false))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, event, window, cx| {
                                this.tag_confirm_down(&confirm_down, generation, event, window, cx);
                            }),
                        )
                        .on_mouse_up(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, event, window, cx| {
                                this.tag_confirm_up(&confirm_up, generation, event, window, cx);
                            }),
                        )
                        .on_mouse_up_out(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, _| this.revoke_tag_press()),
                        )
                        .on_hover(cx.listener(|this, inside, _, _| {
                            if !inside {
                                this.revoke_tag_press();
                            }
                        }))
                } else {
                    primary
                        .track_focus(&form.primary)
                        .focus(|style| style.bg(rgb(frame.control_hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.tag_labels_primary(&click_id, generation, false, window, cx)
                        }))
                })
            });
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(frame.scrim))
                .key_context("AppearanceSettings")
                .flex()
                .items_center()
                .justify_center()
                .capture_any_mouse_down(cx.listener(|this, event: &gpui::MouseDownEvent, _, _| {
                    if event.button != gpui::MouseButton::Left {
                        this.revoke_tag_press();
                    }
                }))
                .capture_any_mouse_up(cx.listener(|this, event: &gpui::MouseUpEvent, _, _| {
                    if event.button != gpui::MouseButton::Left {
                        this.revoke_tag_press();
                    }
                }))
                .on_modifiers_changed(cx.listener(|this, _: &gpui::ModifiersChangedEvent, _, _| {
                    this.revoke_tag_press();
                }))
                .on_key_down(
                    cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "escape" => {
                                this.dismiss_tag_labels(window, cx);
                            }
                            "tab" if !writing => {
                                let i =
                                    focus.iter().position(|f| f.is_focused(window)).unwrap_or(0);
                                let step = if event.keystroke.modifiers.shift {
                                    focus.len() - 1
                                } else {
                                    1
                                };
                                focus[(i + step) % focus.len()].focus(window, cx);
                            }
                            "enter" | "space" if event.is_held => {}
                            "enter" | "space"
                                if !event.keystroke.modifiers.modified()
                                    && primary.is_focused(window) =>
                            {
                                this.tag_labels_primary(&id, generation, false, window, cx);
                            }
                            "enter" | "space"
                                if !event.keystroke.modifiers.modified()
                                    && close.is_focused(window) =>
                            {
                                this.dismiss_tag_labels(window, cx);
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(
                    panel(cx, frame.inspector)
                        .border_color(rgb(frame.line))
                        .text_color(rgb(frame.ink))
                        .w(px(width))
                        .max_h(px(height))
                        .overflow_hidden()
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .p_3()
                                .border_b_1()
                                .border_color(rgb(frame.line))
                                .text_lg()
                                .child("Tag labels"),
                        )
                        .when(form.editing(), |panel| {
                            panel.child(
                                div()
                                    .flex_shrink_0()
                                    .px_3()
                                    .pt_3()
                                    .child(form.input.clone()),
                            )
                        })
                        .child(body)
                        .child(footer),
                ),
        )
    }
}

fn label_list(roster: &Roster, frame: Palette) -> Div {
    if roster.labels().is_empty() {
        return div().text_color(rgb(frame.muted)).child("No labels yet.");
    }
    div().flex().flex_col().gap_1().children(
        roster
            .labels()
            .iter()
            .map(|label| div().child(display_label(label.name()).text().to_owned())),
    )
}
