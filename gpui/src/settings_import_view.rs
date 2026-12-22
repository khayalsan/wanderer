//! Explicit Linux-only Settings review for a selected 1.5 transfer file.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use wanderer_gpui::{
    appearance_import_linux::{Publication, ReviewedInitialImport},
    legacy_appearance::{FieldChange, ReviewPlan, Unsupported},
    legacy_appearance_linux::{review_file, review_pins_file},
    legacy_pins,
    sidebar_import_linux::ReviewedInitialPins,
};

const STALE: &str = "Appearance changed while reviewing. Open a new review.";

#[derive(Clone, Debug, Eq, PartialEq)]
struct Baseline {
    persisted: Option<Preferences>,
    readable: bool,
}

impl Baseline {
    fn current(&self) -> Preferences {
        self.persisted.clone().unwrap_or_default()
    }

    fn can_create(&self) -> bool {
        self.readable && self.persisted.is_none()
    }
}

struct ReadSlot(Arc<AtomicBool>);

impl Drop for ReadSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct AppearanceReady {
    plan: ReviewPlan,
    baseline: Baseline,
    permission: Option<ReviewedInitialImport>,
    blocked: Option<String>,
}

struct PinsReady {
    review: legacy_pins::Review,
    permission: Option<ReviewedInitialPins>,
    blocked: Option<String>,
}

enum Ready {
    Appearance(AppearanceReady),
    Pins(PinsReady),
}

impl Ready {
    fn can_apply(&self) -> bool {
        match self {
            Self::Appearance(view) => view.permission.is_some(),
            Self::Pins(view) => view.permission.is_some(),
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Kind {
    Appearance,
    Pins,
}

enum Phase {
    Draft,
    Reading,
    Ready(Box<Ready>),
    Applying,
    Finished(Outcome),
}

enum Outcome {
    Created(Kind),
    Restart,
    NeedsVerification(Kind),
    Refused(String),
}

impl Outcome {
    fn message(&self) -> &str {
        match self {
            Self::Created(Kind::Appearance) => {
                "Appearance imported. Other settings were left unchanged."
            }
            Self::Created(Kind::Pins) => {
                "Pins imported. Other sidebar settings and open folders were left unchanged."
            }
            Self::Restart => "Appearance was created. Restart Wanderer to load it.",
            Self::NeedsVerification(Kind::Appearance) => {
                "The appearance file was published, but its location or durability could not be verified. Check your settings before trying again."
            }
            Self::NeedsVerification(Kind::Pins) => {
                "The sidebar file was published, but its location or durability could not be verified. Pins were not applied to this window. Check the sidebar settings before trying again."
            }
            Self::Refused(message) => message,
        }
    }
}

pub(super) struct TransferImport {
    id: Rc<()>,
    kind: Kind,
    input: Entity<FindInput>,
    _events: Subscription,
    cancel: FocusHandle,
    primary: FocusHandle,
    edit: FocusHandle,
    scroll: gpui::ScrollHandle,
    phase: Phase,
    draft_error: Option<String>,
}

impl TransferImport {
    fn busy(&self) -> bool {
        matches!(self.phase, Phase::Applying)
    }
}

impl Settings {
    fn appearance_baseline(&self) -> Baseline {
        Baseline {
            persisted: self.persisted.clone(),
            readable: self.readable,
        }
    }

    pub(super) fn import(&self) -> Option<&TransferImport> {
        self.dialog.as_ref()?.profile_import.as_ref()
    }

    fn import_mut(&mut self) -> Option<&mut TransferImport> {
        self.dialog.as_mut()?.profile_import.as_mut()
    }
}

impl Browser {
    pub(super) fn open_profile_import(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.settings.dialog.as_mut().filter(|d| {
            d.page == SettingsPage::Appearance && !d.saving && d.profile_import.is_none()
        }) else {
            return;
        };
        if self.settings.shortcuts.saving {
            return;
        }
        let input = cx.new(|cx| match kind {
            Kind::Appearance => {
                FindInput::new_labeled(String::new(), "Absolute path to a .json file", cx)
            }
            Kind::Pins => FindInput::new_bounded_labeled(
                String::new(),
                "Absolute path to a .json file",
                4095,
                cx,
            ),
        });
        let id = Rc::new(());
        let events = cx.subscribe_in(&input, window, {
            let id = id.clone();
            move |this, _, event: &FindEvent, window, cx| {
                let Some(form) = this
                    .settings
                    .import_mut()
                    .filter(|f| Rc::ptr_eq(&f.id, &id) && matches!(f.phase, Phase::Draft))
                else {
                    return;
                };
                match event {
                    FindEvent::Changed(_) => {
                        form.draft_error = None;
                        cx.notify();
                    }
                    FindEvent::Done => this.review_profile_import(window, cx),
                    FindEvent::Dismiss => {
                        this.dismiss_profile_import(window, cx);
                    }
                    _ => {}
                }
            }
        });
        let focus = input.read(cx).focus.clone();
        dialog.profile_import = Some(TransferImport {
            id,
            kind,
            input,
            _events: events,
            cancel: cx.focus_handle(),
            primary: cx.focus_handle(),
            edit: cx.focus_handle(),
            scroll: gpui::ScrollHandle::new(),
            phase: Phase::Draft,
            draft_error: None,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn dismiss_profile_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.settings.dialog.as_mut() else {
            return false;
        };
        let Some(form) = dialog.profile_import.as_ref() else {
            return false;
        };
        if !form.busy() {
            let kind = form.kind;
            dialog.profile_import = None;
            match kind {
                Kind::Appearance => &dialog.import_opener,
                Kind::Pins => &dialog.pins_import_opener,
            }
            .focus(window, cx);
            cx.notify();
        }
        true
    }

    fn edit_import_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .settings
            .import_mut()
            .filter(|form| matches!(form.phase, Phase::Ready(_)))
        else {
            return;
        };
        // Drop the held destination review. The unchanged input is only a
        // draft and must be checked again after any path edit.
        form.phase = Phase::Draft;
        form.draft_error = None;
        form.input.read(cx).focus.clone().focus(window, cx);
        cx.notify();
    }

    fn review_profile_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let baseline = self.settings.appearance_baseline();
        let store = self.settings.store.clone();
        let sidebar = self.sidebar.initial_import_store();
        let slot = self.settings.import_read.clone();
        let Some(form) = self
            .settings
            .import_mut()
            .filter(|form| matches!(form.phase, Phase::Draft))
        else {
            return;
        };
        let Some(input) = form.input.read(cx).submission() else {
            if form.input.read(cx).limit_exceeded() {
                form.draft_error = Some("The transfer file path is too long.".into());
                cx.notify();
            }
            return;
        };
        let path = PathBuf::from(input);
        if input.len() > 4095
            || !path.is_absolute()
            || !path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            form.draft_error = Some("Enter the full path to a local .json transfer file.".into());
            cx.notify();
            return;
        }
        if slot
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            form.draft_error =
                Some("The previous check is still finishing. Try Review again.".into());
            cx.notify();
            return;
        }

        let permit = ReadSlot(slot);
        let id = form.id.clone();
        let kind = form.kind;
        form.phase = Phase::Reading;
        form.draft_error = None;
        form.cancel.focus(window, cx);
        let worker = cx.background_executor().spawn(async move {
            let _permit = permit;
            if kind == Kind::Pins {
                let review = review_pins_file(&path)?;
                let (permission, blocked) = if review.references().is_empty() {
                    (None, Some("There are no Pins to add.".into()))
                } else if let Some(sidebar) = sidebar {
                    match sidebar.prepare_initial_pins(review.clone()) {
                        Ok(permission) => (Some(permission), None),
                        Err(error) => (None, Some(error.to_string())),
                    }
                } else {
                    (None, Some("Initial sidebar settings are not available. Existing settings cannot be replaced.".into()))
                };
                return Ok(Ready::Pins(PinsReady { review, permission, blocked }));
            }
            let current = baseline.current();
            let plan = review_file(&path, &current)?;
            let (permission, blocked) = if !baseline.readable {
                (None, Some("Saved appearance could not be read. This comparison uses defaults; Apply is unavailable.".into()))
            } else if baseline.persisted.is_some() {
                (None, Some("Appearance settings already exist. Review only; nothing will be replaced.".into()))
            } else if plan.candidate().is_none() {
                (None, Some("No supported appearance settings would change.".into()))
            } else if let Some(store) = store {
                match store.prepare_initial_import(plan.clone()) {
                    Ok(permission) => (Some(permission), None),
                    Err(error) => (None, Some(error.to_string())),
                }
            } else {
                (None, Some("The native appearance settings location is unavailable.".into()))
            };
            Ok(Ready::Appearance(AppearanceReady {
                plan,
                baseline,
                permission,
                blocked,
            }))
        });
        cx.spawn_in(window, async move |browser, cx| {
            let result = worker.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let current = this.settings.appearance_baseline();
                let Some(form) = this.settings.import_mut().filter(|form| {
                    Rc::ptr_eq(&form.id, &id) && matches!(form.phase, Phase::Reading)
                }) else {
                    return;
                };
                match result {
                    Ok(ready)
                        if match &ready {
                            Ready::Appearance(view) => view.baseline == current,
                            Ready::Pins(_) => true,
                        } =>
                    {
                        form.phase = Phase::Ready(Box::new(ready));
                        // A repeated Enter cannot submit the newly shown Apply.
                        form.cancel.focus(window, cx);
                    }
                    result => {
                        form.phase = Phase::Draft;
                        form.draft_error = Some(result.err().map_or_else(
                            || STALE.into(),
                            |error: wanderer_gpui::legacy_appearance_linux::ReviewFileError| {
                                error.to_string()
                            },
                        ));
                        form.input.read(cx).focus.clone().focus(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_profile_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .settings
            .import()
            .is_some_and(|view| view.kind == Kind::Pins)
        {
            self.apply_pins_import(window, cx);
            return;
        }
        let current = self.settings.appearance_baseline();
        let Some(form) = self.settings.import_mut() else {
            return;
        };
        let Phase::Ready(ready) = &mut form.phase else {
            return;
        };
        let Ready::Appearance(ready) = ready.as_mut() else {
            return;
        };
        if !current.can_create() || ready.baseline != current {
            form.phase = Phase::Finished(Outcome::Refused(STALE.into()));
            form.cancel.focus(window, cx);
            cx.notify();
            return;
        }
        let Some(permission) = ready.permission.take() else {
            return;
        };
        let Some(next) = permission.review().candidate().cloned() else {
            return;
        };
        let id = form.id.clone();
        form.phase = Phase::Applying;
        form.primary.focus(window, cx);
        let worker = cx
            .background_executor()
            .spawn(async move { (permission.apply(), next) });
        cx.spawn_in(window, async move |browser, cx| {
            let (result, next) = worker.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let same = this
                    .settings
                    .import()
                    .is_some_and(|form| Rc::ptr_eq(&form.id, &id) && form.busy());
                if !same {
                    return;
                }
                let result = match result {
                    Ok(Publication::Created) if this.settings.appearance_baseline() == current => {
                        // The Apply backend verified exactly these named
                        // settings. Reload the controller like an ordinary
                        // settings save, without a second disk read/write or
                        // changing independent folder-size/motion preferences.
                        this.settings.accept_persisted(next);
                        Outcome::Created(Kind::Appearance)
                    }
                    Ok(Publication::Created) => Outcome::Restart,
                    Ok(Publication::CreatedNeedsVerification) => {
                        Outcome::NeedsVerification(Kind::Appearance)
                    }
                    Err(error) => Outcome::Refused(error.to_string()),
                };
                if let Some(form) = this.settings.import_mut() {
                    form.phase = Phase::Finished(result);
                    form.cancel.focus(window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_pins_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.settings.import_mut() else {
            return;
        };
        let Phase::Ready(ready) = &mut form.phase else {
            return;
        };
        let Ready::Pins(ready) = ready.as_mut() else {
            return;
        };
        let Some(permission) = ready.permission.take() else {
            return;
        };
        // Shares the live sidebar's writer gate; the backend independently
        // locks and checks the exact unchanged absent destination.
        if !self.sidebar.begin_initial_import() {
            form.phase = Phase::Finished(Outcome::Refused(
                "Sidebar settings changed while reviewing. Open a new review.".into(),
            ));
            form.cancel.focus(window, cx);
            cx.notify();
            return;
        }
        let id = form.id.clone();
        form.phase = Phase::Applying;
        form.primary.focus(window, cx);
        let worker = cx.background_executor().spawn(async move {
            let candidate = permission.candidate().clone();
            (permission.apply(), candidate)
        });
        cx.spawn_in(window, async move |browser, cx| {
            let (result, candidate) = worker.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                // Reuse only the sealed bytes' matching candidate, only
                // after verified publication, with no new read or navigation.
                this.sidebar.finish_initial_import(
                    matches!(result, Ok(Publication::Created)).then_some(candidate),
                );
                let Some(form) = this
                    .settings
                    .import_mut()
                    .filter(|form| Rc::ptr_eq(&form.id, &id) && form.busy())
                else {
                    cx.notify();
                    return;
                };
                form.phase = Phase::Finished(match result {
                    Ok(Publication::Created) => Outcome::Created(Kind::Pins),
                    Ok(Publication::CreatedNeedsVerification) => {
                        Outcome::NeedsVerification(Kind::Pins)
                    }
                    Err(error) => Outcome::Refused(error.to_string()),
                });
                form.cancel.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn profile_import_overlay(
        &self,
        window: &Window,
        frame: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let form = self.settings.import()?;
        let pins = form.kind == Kind::Pins;
        let draft = matches!(form.phase, Phase::Draft);
        let writing = form.busy();
        let ready = match &form.phase {
            Phase::Ready(ready) => Some(ready),
            _ => None,
        };
        let can_apply = ready.is_some_and(|view| view.can_apply());
        let pins_review = pins && ready.is_some();
        let cancel = form.cancel.clone();
        let primary = form.primary.clone();
        let edit = form.edit.clone();
        let mut chain = vec![cancel.clone()];
        if draft {
            chain.insert(0, form.input.read(cx).focus.clone());
        }
        if ready.is_some() {
            chain.push(edit.clone());
        }
        if draft || can_apply {
            chain.push(primary.clone());
        }
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(196., 570.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(200., 530.);
        let scroll = form.scroll.clone();
        let mut content = div()
            .id("profile-transfer-scroll")
            .when(pins, |body| body.track_scroll(&form.scroll))
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(text_hint(frame, if pins {
                "Only creates initial sidebar Pins. Existing sidebar settings are never replaced."
            } else {
                "Only creates initial Appearance settings. Existing settings are never replaced."
            }))
            .child(text_hint(frame, if pins {
                "Requires an explicitly prepared 1.5 Pins transfer JSON. Released Wanderer 1.5 does not include a Pins exporter."
            } else {
                "Requires a compatible 1.5 transfer JSON. Released Wanderer 1.5 does not include an exporter yet."
            }));
        match &form.phase {
            Phase::Draft => {
                content = content
                    .child(div().text_xs().child("Transfer file path"))
                    .child(form.input.clone());
            }
            Phase::Reading => {
                content = content.child(
                    div()
                        .id("profile-transfer-checking")
                        .role(gpui::Role::Status)
                        .child("Checking transfer file…"),
                );
            }
            Phase::Ready(ready) => {
                match ready.as_ref() {
                    Ready::Appearance(ready) => {
                        let old = ready.baseline.current();
                        let plan = &ready.plan;
                        content = content
                            .child(text_hint(
                                frame,
                                format!(
                                    "Declared source: Wanderer {} · {}",
                                    plan.declared_source.release,
                                    plan.declared_source.platform.label()
                                ),
                            ))
                            .child(field_row(
                                frame,
                                "Theme",
                                old.theme,
                                plan.theme,
                                ThemeChoice::label,
                            ))
                            .child(field_row(
                                frame,
                                "Layout",
                                old.layout,
                                plan.layout,
                                |value| {
                                    if value.is_islands() {
                                        "Islands"
                                    } else {
                                        "Joined"
                                    }
                                },
                            ))
                            .child(field_row(
                                frame,
                                "App logo",
                                old.logo,
                                plan.logo,
                                LogoColor::label,
                            ));
                        if plan.skipped_appearance_fields != 0 {
                            let count = plan.skipped_appearance_fields;
                            content = content.child(text_hint(
                                frame,
                                format!(
                                    "{count} unsupported extra {} skipped.",
                                    if count == 1 { "field" } else { "fields" }
                                ),
                            ));
                        }
                        content = content
                    .child(text_hint(
                        frame,
                        "Reduced motion, automatic folder sizes and other settings stay unchanged.",
                    ))
                    .when_some(ready.blocked.clone(), |body, reason| {
                        body.child(status(frame, reason))
                    });
                    }
                    Ready::Pins(ready) => {
                        let count = ready.review.references().len();
                        let duplicates = ready.review.duplicates();
                        content =
                            content
                                .child(text_hint(
                                    frame,
                                    "Declared source: Wanderer 1.5.0 · Linux · Native Pins",
                                ))
                                .child(div().child(format!(
                                    "{count} {}",
                                    if count == 1 { "Pin" } else { "Pins" }
                                )))
                                .when(duplicates != 0, |body| {
                                    body.child(text_hint(frame, format!(
                        "{duplicates} exact {} skipped; kept the first occurrence.",
                        if duplicates == 1 { "duplicate" } else { "duplicates" }
                    )))
                                })
                                .child(text_hint(
                                    frame,
                                    "Folders are not checked or opened during import.",
                                ))
                                .when_some(ready.blocked.clone(), |body, reason| {
                                    body.child(status(frame, reason))
                                })
                                .children(ready.review.references().iter().enumerate().map(
                                    |(row, reference)| {
                                        div()
                                            .id(("pin-reference", row))
                                            .min_w_0()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(frame.line))
                                            .bg(rgb(frame.canvas))
                                            .px_2()
                                            .py_1()
                                            .flex()
                                            .items_start()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .flex_shrink_0()
                                                    .text_color(rgb(frame.muted))
                                                    .child(format!("{}.", row + 1)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .whitespace_normal()
                                                    .child(reference.clone()),
                                            )
                                    },
                                ));
                    }
                }
            }
            Phase::Applying => {
                content = content.child(
                    div()
                        .id("profile-transfer-progress")
                        .track_focus(&form.primary)
                        .role(gpui::Role::Status)
                        .child(if pins {
                            "Creating sidebar Pins…"
                        } else {
                            "Creating appearance settings…"
                        }),
                );
            }
            Phase::Finished(outcome) => {
                content = content.child(status(frame, outcome.message().to_owned()));
            }
        }
        if let Some(error) = &form.draft_error {
            content = content.child(status(frame, error.clone()));
        }
        let controls = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .justify_end()
            .flex_shrink_0()
            .p_3()
            .border_t_1()
            .border_color(rgb(frame.line))
            .when(!writing, |buttons| {
                buttons.child(
                    settings_button(
                        "cancel-profile-transfer",
                        if matches!(form.phase, Phase::Finished(_)) {
                            "Back to Settings"
                        } else {
                            "Cancel"
                        },
                        frame,
                    )
                    .track_focus(&form.cancel)
                    .role(gpui::Role::Button)
                    .focus(|style| style.bg(rgb(frame.control_hover)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_profile_import(window, cx);
                    })),
                )
            })
            .when(ready.is_some(), |buttons| {
                buttons.child(
                    settings_button("edit-profile-transfer-path", "Edit path", frame)
                        .track_focus(&form.edit)
                        .role(gpui::Role::Button)
                        .focus(|style| style.bg(rgb(frame.control_hover)))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.edit_import_path(window, cx)),
                        ),
                )
            })
            .when(draft || can_apply, |buttons| {
                buttons.child(
                    settings_button(
                        "confirm-profile-transfer",
                        if draft {
                            "Review file"
                        } else if pins {
                            "Apply Pins"
                        } else {
                            "Apply appearance"
                        },
                        frame,
                    )
                    .track_focus(&form.primary)
                    .role(gpui::Role::Button)
                    .bg(rgb(frame.accent_soft))
                    .focus(|style| style.bg(rgb(frame.control_hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if draft {
                            this.review_profile_import(window, cx);
                        } else {
                            this.apply_profile_import(window, cx);
                        }
                    })),
                )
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
                .on_key_down(
                    cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                        let stroke = &event.keystroke;
                        if event.is_held && matches!(stroke.key.as_str(), "enter" | "space") {
                            cx.stop_propagation();
                            return;
                        }
                        match stroke.key.as_str() {
                            "tab" if !writing => {
                                let active = chain
                                    .iter()
                                    .position(|item| item.is_focused(window))
                                    .unwrap_or(0);
                                let step = if stroke.modifiers.shift {
                                    chain.len() - 1
                                } else {
                                    1
                                };
                                chain[(active + step) % chain.len()].focus(window, cx);
                            }
                            "up" | "down" | "pageup" | "pagedown" | "home" | "end"
                                if pins_review && !stroke.modifiers.modified() =>
                            {
                                let current = scroll.offset().y;
                                let end = -scroll.max_offset().y;
                                let page = (height - 150.).max(48.);
                                let next = match stroke.key.as_str() {
                                    "up" => current + px(34.),
                                    "down" => current - px(34.),
                                    "pageup" => current + px(page),
                                    "pagedown" => current - px(page),
                                    "home" => px(0.),
                                    _ => end,
                                };
                                scroll.set_offset(point(px(0.), next.clamp(end, px(0.))));
                                cx.notify();
                            }
                            "escape" => {
                                this.dismiss_profile_import(window, cx);
                            }
                            "enter" | "space"
                                if !stroke.modifiers.modified() && cancel.is_focused(window) =>
                            {
                                this.dismiss_profile_import(window, cx);
                            }
                            "enter" | "space"
                                if !stroke.modifiers.modified() && edit.is_focused(window) =>
                            {
                                this.edit_import_path(window, cx);
                            }
                            "enter" | "space"
                                if !stroke.modifiers.modified() && primary.is_focused(window) =>
                            {
                                if draft {
                                    this.review_profile_import(window, cx);
                                } else if can_apply {
                                    this.apply_profile_import(window, cx);
                                }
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
                        .child(
                            div()
                                .px_4()
                                .py_3()
                                .flex_shrink_0()
                                .text_lg()
                                .border_b_1()
                                .border_color(rgb(frame.line))
                                .child(match (pins, ready.is_some()) {
                                    (true, true) => "Review Pins transfer",
                                    (true, false) => "Import Pins",
                                    (false, true) => "Review appearance changes",
                                    (false, false) => "Import appearance",
                                }),
                        )
                        .child(content)
                        .when(!writing, |panel| panel.child(controls)),
                ),
        )
    }
}

fn text_hint(frame: Palette, label: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(rgb(frame.muted))
        .child(label.into())
}

fn status(frame: Palette, label: String) -> Stateful<Div> {
    div()
        .id("profile-transfer-status")
        .role(gpui::Role::Status)
        .rounded_md()
        .border_1()
        .border_color(rgb(frame.line))
        .bg(rgb(frame.canvas))
        .p_2()
        .child(label)
}

fn field_row<T: Copy>(
    frame: Palette,
    field: &'static str,
    base: T,
    change: FieldChange<T>,
    label: impl Fn(T) -> &'static str,
) -> Div {
    let detail = match change {
        FieldChange::Change { before, after } => format!("{} → {}", label(before), label(after)),
        FieldChange::Unchanged(value) => format!("{} (unchanged)", label(value)),
        FieldChange::NotIncluded => format!("Not in the file; keeps {}", label(base)),
        FieldChange::Unsupported(Unsupported::CustomTheme) => {
            format!("Custom is not supported; keeps {}", label(base))
        }
        FieldChange::Unsupported(Unsupported::UnknownValue) => {
            format!("Unrecognized value; keeps {}", label(base))
        }
    };
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(frame.line))
        .bg(rgb(frame.canvas))
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_xs().text_color(rgb(frame.muted)).child(field))
        .child(div().child(detail))
}
