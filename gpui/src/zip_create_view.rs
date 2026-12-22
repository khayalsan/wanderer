//! Linux Create ZIP: a literal output review for explicitly nominated regular files.
use super::*;
use std::sync::Arc;
use wanderer_gpui::{
    navigation::{Location, Row},
    panes::{ActiveFolderOrigin, OrdinarySelectionOrigin, VisualSelectionOrigin},
    zip_create_single::{self, Publication, ReviewedZip, ReviewedZipGroup},
};

const STALE: &str = "The source view changed. Close this dialog and start again.";

enum Phase {
    Draft,
    Checking,
    Reviewed(CheckedArchive),
    Creating,
    Finished,
}

const MAX_ADDITIONAL: usize = 7;

enum CheckedArchive {
    One(ReviewedZip),
    Group(ReviewedZipGroup),
}

impl CheckedArchive {
    fn output(&self) -> &std::path::Path {
        match self {
            Self::One(reviewed) => &reviewed.receipt().output,
            Self::Group(reviewed) => &reviewed.receipt().output,
        }
    }

    fn matches(&self, rows: &[Row]) -> bool {
        match self {
            Self::One(reviewed) => {
                let receipt = reviewed.receipt();
                matches!(rows, [row] if receipt.source.as_os_str() == row.path.as_os_str()
                    && receipt.member == row.name && row.size == Some(receipt.size))
            }
            Self::Group(reviewed) => {
                let members = &reviewed.receipt().members;
                rows.len() == members.len()
                    && rows.iter().zip(members).all(|(row, member)| {
                        row.path.as_os_str() == member.source.as_os_str()
                            && row.name == member.member
                            && row.size == Some(member.size)
                    })
            }
        }
    }

    fn apply(self) -> Result<Publication, String> {
        match self {
            Self::One(reviewed) => reviewed.apply(),
            Self::Group(reviewed) => reviewed.apply(),
        }
    }
}

struct Picks {
    projection: VisualSelectionOrigin,
    location: Arc<Location>,
    available: Arc<[usize]>,
    chosen: Vec<usize>,
    revision: u64,
    open: bool,
}

impl Picks {
    fn advance(&mut self) {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("archive draft revisions exhausted");
    }

    fn toggle(&mut self, index: usize) -> bool {
        if !self.available.contains(&index) {
            return false;
        }
        if let Some(existing) = self.chosen.iter().position(|chosen| *chosen == index) {
            self.chosen.remove(existing);
        } else if self.chosen.len() < MAX_ADDITIONAL {
            self.chosen.push(index);
        } else {
            return false;
        }
        self.advance();
        true
    }

    fn rows(&self, source: &Row) -> Option<Vec<Row>> {
        let mut result = Vec::with_capacity(1 + self.chosen.len());
        result.push(source.clone());
        for &index in &self.chosen {
            result.push(self.location.rows.get(index)?.clone());
        }
        Some(result)
    }
}

pub(super) struct ZipCreateDialog {
    lifetime: Rc<()>,
    permit: Rc<Cell<bool>>,
    folder: ActiveFolderOrigin,
    ordinary: OrdinarySelectionOrigin,
    source: Row,
    picks: Picks,
    parent_label: SharedString,
    input: Entity<FindInput>,
    focus: FocusHandle,
    cancel_focus: FocusHandle,
    primary_focus: FocusHandle,
    _lease: Vec<Subscription>,
    phase: Phase,
    output_name: Option<String>,
    message: Option<String>,
    verified: bool,
}

fn deliberate(event: &gpui::ClickEvent, window: &Window) -> bool {
    window.is_window_active()
        && window.is_visible()
        && matches!(event, gpui::ClickEvent::Mouse(click)
            if click.down.button == gpui::MouseButton::Left
                && click.up.button == gpui::MouseButton::Left
                && click.down.click_count == 1
                && click.up.click_count == 1
                && !click.down.first_mouse
                && !click.down.modifiers.modified()
                && !click.up.modifiers.modified())
}

impl Browser {
    fn zip_create_owner_current(&self, dialog: &ZipCreateDialog) -> bool {
        dialog.permit.get()
            && self.state.is_active_folder_current(&dialog.folder)
            && self
                .state
                .is_visual_selection_current(&dialog.picks.projection)
            && self
                .state
                .ordinary_selection_origin()
                .is_some_and(|(origin, _)| origin == dialog.ordinary)
    }

    pub(super) fn open_zip_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace_modal_open() || !window.is_window_active() || !window.is_visible() {
            return;
        }
        let (Some(folder), Some((ordinary, source)), Some(location)) = (
            self.state.active_folder_origin(),
            self.state.ordinary_selection_origin(),
            self.state.active().tab().location.as_ref(),
        ) else {
            return;
        };
        if source.kind != Kind::File
            || !self
                .state
                .active()
                .tab()
                .actionable_single()
                .is_some_and(|row| std::ptr::eq(row, source))
        {
            return;
        }
        let Some(projection) = self.state.visual_selection_origin(folder.key().0) else {
            return;
        };
        let available = self
            .state
            .active()
            .tab()
            .visible_order()
            .iter()
            .copied()
            .filter(|index| {
                location
                    .rows
                    .get(*index)
                    .is_some_and(|row| row.kind == Kind::File && !std::ptr::eq(row, source))
            })
            .collect::<Arc<[usize]>>();
        let picks = Picks {
            projection,
            location: location.clone(),
            available,
            chosen: Vec::new(),
            revision: 0,
            open: false,
        };
        let source = source.clone();
        let parent_label: SharedString = location
            .display_path
            .chars()
            .map(|ch| if ch.is_control() { '�' } else { ch })
            .collect::<String>()
            .into();
        let proposed = source
            .path
            .file_stem()
            .and_then(std::ffi::OsStr::to_str)
            .map(|stem| format!("{stem}.zip"))
            .unwrap_or_default();
        let proposed = if proposed == source.name {
            source
                .path
                .file_stem()
                .and_then(std::ffi::OsStr::to_str)
                .map(|stem| format!("{stem} archive.zip"))
                .unwrap_or_default()
        } else {
            proposed
        };
        self.cancel_tab_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_dock_drag(cx);
        self.cancel_resize();
        self.cancel_dock_resize();
        self.sort_menu = None;

        let input = cx.new(|cx| FindInput::new_labeled(proposed, "Archive name (.zip)", cx));
        let input_focus = input.read(cx).focus.clone();
        let focus = cx.focus_handle();
        let lifetime = Rc::new(());
        let permit = Rc::new(Cell::new(true));
        let lease = vec![
            cx.observe_window_activation(window, {
                let permit = permit.clone();
                move |_, window, _| {
                    if !window.is_window_active() {
                        permit.set(false);
                    }
                }
            }),
            cx.observe_window_visibility(window, {
                let permit = permit.clone();
                move |_, _, _, _| permit.set(false)
            }),
            cx.observe_window_bounds(window, {
                let permit = permit.clone();
                move |_, _, _| permit.set(false)
            }),
            cx.subscribe_in(&input, window, {
                let lifetime = lifetime.clone();
                move |this, _, event, window, cx| {
                    if matches!(event, FindEvent::Dismiss) {
                        this.close_zip_create(&lifetime, window, cx);
                    }
                }
            }),
        ];
        self.zip_create = Some(ZipCreateDialog {
            lifetime,
            permit,
            folder,
            ordinary,
            source,
            picks,
            parent_label,
            input,
            focus,
            cancel_focus: cx.focus_handle(),
            primary_focus: cx.focus_handle(),
            _lease: lease,
            phase: Phase::Draft,
            output_name: None,
            message: None,
            verified: false,
        });
        input_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn dismiss_zip_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lifetime) = self
            .zip_create
            .as_ref()
            .map(|dialog| dialog.lifetime.clone())
        {
            self.close_zip_create(&lifetime, window, cx);
        }
    }

    fn close_zip_create(&mut self, lifetime: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        if self.zip_create.as_ref().is_none_or(|dialog| {
            !Rc::ptr_eq(&dialog.lifetime, lifetime) || matches!(dialog.phase, Phase::Creating)
        }) {
            return;
        }
        let Some(dialog) = self.zip_create.take() else {
            return;
        };
        if self.state.is_active_folder_current(&dialog.folder) {
            self.focus.focus(window, cx);
            if dialog.verified {
                self.go_in(
                    dialog.folder.key().0,
                    dialog.folder.folder().to_path_buf(),
                    Intent::Refresh,
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn review_zip_create(
        &mut self,
        lifetime: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.zip_create.as_ref().filter(|dialog| {
            Rc::ptr_eq(&dialog.lifetime, lifetime) && matches!(dialog.phase, Phase::Draft)
        }) else {
            return;
        };
        let valid = window.is_window_active()
            && window.is_visible()
            && self.zip_create_owner_current(dialog);
        let Some(dialog) = self.zip_create.as_mut() else {
            return;
        };
        if !valid {
            dialog.phase = Phase::Finished;
            dialog.message = Some(STALE.into());
            dialog.focus.focus(window, cx);
            cx.notify();
            return;
        }
        let Some(name) = dialog.input.read(cx).submission().map(str::to_owned) else {
            return;
        };
        if let Err(reason) = zip_create_single::validate_output_name(&name) {
            dialog.message = Some(reason);
            cx.notify();
            return;
        }
        let folder = dialog.folder.folder().to_path_buf();
        let Some(rows) = dialog.picks.rows(&dialog.source) else {
            dialog.message = Some(STALE.into());
            cx.notify();
            return;
        };
        dialog.picks.open = false;
        dialog.phase = Phase::Checking;
        dialog.output_name = Some(name.clone());
        dialog.message = None;
        dialog.focus.focus(window, cx);
        let lifetime = lifetime.clone();
        let task = cx.background_executor().spawn(async move {
            if let [only] = rows.as_slice() {
                zip_create_single::review(&folder, only, &name).map(CheckedArchive::One)
            } else {
                zip_create_single::review_group(&folder, &rows, &name).map(CheckedArchive::Group)
            }
        });
        cx.spawn_in(window, async move |browser, cx| {
            let outcome = task.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(dialog) = this.zip_create.as_ref().filter(|dialog| {
                    Rc::ptr_eq(&dialog.lifetime, &lifetime)
                        && matches!(dialog.phase, Phase::Checking)
                }) else {
                    return;
                };
                let valid = this.zip_create_owner_current(dialog)
                    && window.is_window_active()
                    && window.is_visible();
                let Some(dialog) = this.zip_create.as_mut() else {
                    return;
                };
                match outcome {
                    Ok(reviewed)
                        if valid
                            && dialog
                                .picks
                                .rows(&dialog.source)
                                .is_some_and(|rows| reviewed.matches(&rows))
                            && reviewed.output().parent() == Some(dialog.folder.folder())
                            && reviewed
                                .output()
                                .file_name()
                                .and_then(std::ffi::OsStr::to_str)
                                == dialog.output_name.as_deref() =>
                    {
                        dialog.phase = Phase::Reviewed(reviewed);
                    }
                    Err(error) if valid => {
                        dialog.phase = Phase::Draft;
                        dialog.output_name = None;
                        dialog.message = Some(error);
                        dialog.input.read(cx).focus.clone().focus(window, cx);
                    }
                    _ => {
                        dialog.phase = Phase::Finished;
                        dialog.message = Some(STALE.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_zip_create(&mut self, lifetime: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.zip_create.as_ref().filter(|dialog| {
            Rc::ptr_eq(&dialog.lifetime, lifetime) && matches!(dialog.phase, Phase::Reviewed(_))
        }) else {
            return;
        };
        let valid = window.is_window_active()
            && window.is_visible()
            && self.zip_create_owner_current(dialog);
        let Some(dialog) = self.zip_create.as_mut() else {
            return;
        };
        if !valid {
            dialog.phase = Phase::Finished;
            dialog.message = Some(STALE.into());
            cx.notify();
            return;
        }
        let Phase::Reviewed(reviewed) = std::mem::replace(&mut dialog.phase, Phase::Creating)
        else {
            return;
        };
        let lifetime = lifetime.clone();
        dialog.focus.focus(window, cx);
        let task = cx
            .background_executor()
            .spawn(async move { reviewed.apply() });
        cx.spawn_in(window, async move |browser, cx| {
            let result = task.await;
            let _ = browser.update_in(cx, |this, _, cx| {
                let Some(dialog) = this.zip_create.as_mut().filter(|dialog| {
                    Rc::ptr_eq(&dialog.lifetime, &lifetime) && matches!(dialog.phase, Phase::Creating)
                }) else { return; };
                dialog.phase = Phase::Finished;
                match result {
                    Ok(Publication::Created(_)) => {
                        dialog.verified = true;
                        dialog.message = Some("ZIP created.".into());
                    }
                    Ok(Publication::CreatedNeedsVerification) => {
                        dialog.message = Some("The ZIP may have been created. Check the reviewed folder before trying again.".into());
                    }
                    Err(error) => dialog.message = Some(error),
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn toggle_zip_picker(&mut self, lifetime: &Rc<()>, window: &Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.zip_create.as_ref().filter(|dialog| {
            Rc::ptr_eq(&dialog.lifetime, lifetime)
                && matches!(dialog.phase, Phase::Draft)
                && window.is_window_active()
                && window.is_visible()
                && self.zip_create_owner_current(dialog)
        }) else {
            return;
        };
        let next = !dialog.picks.open;
        if let Some(dialog) = self.zip_create.as_mut() {
            dialog.picks.open = next;
            dialog.picks.advance();
            cx.notify();
        }
    }

    fn set_zip_addition(
        &mut self,
        lifetime: &Rc<()>,
        revision: u64,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.zip_create.as_ref().is_some_and(|dialog| {
            Rc::ptr_eq(&dialog.lifetime, lifetime)
                && dialog.picks.open
                && dialog.picks.revision == revision
                && matches!(dialog.phase, Phase::Draft)
                && window.is_window_active()
                && window.is_visible()
                && self.zip_create_owner_current(dialog)
        }) {
            return;
        }
        if let Some(dialog) = self.zip_create.as_mut() {
            if dialog.picks.toggle(index) {
                dialog.message = None;
            } else {
                dialog.message = Some("Choose up to eight files for one ZIP.".into());
            }
            cx.notify();
        }
    }

    fn zip_picker_rows(dialog: &ZipCreateDialog, cx: &Context<Self>) -> Div {
        let palette = workspace_palette::get(cx);
        let available = dialog.picks.available.clone();
        let location = dialog.picks.location.clone();
        let chosen = dialog.picks.chosen.clone();
        let revision = dialog.picks.revision;
        let life = dialog.lifetime.clone();
        let browser = cx.entity().downgrade();
        let stamp = Rc::as_ptr(&life) as usize;
        div().child(
            uniform_list(
                "zip-available-files",
                available.len(),
                move |range, _, _| {
                    range
                        .filter_map(|i| {
                            let index = *available.get(i)?;
                            let row = location.rows.get(index)?;
                            let name = row.name.clone();
                            let included = chosen.contains(&index);
                            let life = life.clone();
                            let browser = browser.clone();
                            Some(
                                div()
                                    .id(format!("zip-member-{stamp}-{revision}-{index}"))
                                    .h(px(28.))
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .cursor_pointer()
                                    .role(gpui::Role::Button)
                                    .hover(move |style| style.bg(rgb(palette.control_hover)))
                                    .when(included, |style| style.bg(rgb(palette.accent_soft)))
                                    .child(if included { "✓" } else { "+" })
                                    .child(div().min_w_0().truncate().child(name))
                                    .on_click(move |event, window, cx| {
                                        if deliberate(event, window) {
                                            let _ = browser.update(cx, |this, cx| {
                                                this.set_zip_addition(
                                                    &life, revision, index, window, cx,
                                                )
                                            });
                                        }
                                    }),
                            )
                        })
                        .collect::<Vec<_>>()
                },
            )
            .h(px(168.))
            .w_full(),
        )
    }

    pub(super) fn zip_create_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.zip_create.as_ref()?;
        let palette = workspace_palette::get(cx);
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(190., 540.);
        let draft = matches!(dialog.phase, Phase::Draft);
        let reviewed = matches!(dialog.phase, Phase::Reviewed(_));
        let working = matches!(dialog.phase, Phase::Creating);
        let finished = matches!(dialog.phase, Phase::Finished);
        let stamp = Rc::as_ptr(&dialog.lifetime) as usize;
        let cancel = dialog.lifetime.clone();
        let key_cancel = cancel.clone();
        let review = cancel.clone();
        let apply = cancel.clone();
        let picking = cancel.clone();
        let count = 1 + dialog.picks.chosen.len();
        let input_focus = dialog.input.read(cx).focus.clone();
        let cancel_focus = dialog.cancel_focus.clone();
        let primary_focus = dialog.primary_focus.clone();
        let key_primary = dialog.primary_focus.clone();
        let key_close = dialog.cancel_focus.clone();
        let key_action = dialog.lifetime.clone();
        let mut stops = Vec::new();
        if draft {
            stops.push(input_focus);
        }
        if !working {
            stops.push(key_close.clone());
        }
        if draft || reviewed {
            stops.push(key_primary.clone());
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .key_context("ZipCreate")
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .on_key_down(
                    cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                        let key = &event.keystroke;
                        let plain = !key.modifiers.modified();
                        match key.key.as_str() {
                            "escape" if !working => this.close_zip_create(&key_cancel, window, cx),
                            "tab"
                                if !stops.is_empty()
                                    && !key.modifiers.control
                                    && !key.modifiers.alt
                                    && !key.modifiers.platform
                                    && !key.modifiers.function =>
                            {
                                let at =
                                    stops.iter().position(|control| control.is_focused(window));
                                let step = if key.modifiers.shift {
                                    stops.len() - 1
                                } else {
                                    1
                                };
                                let next = at.map_or(
                                    if key.modifiers.shift {
                                        stops.len() - 1
                                    } else {
                                        0
                                    },
                                    |at| (at + step) % stops.len(),
                                );
                                stops[next].focus(window, cx);
                            }
                            "enter" | "space"
                                if plain && !event.is_held && key_close.is_focused(window) =>
                            {
                                this.close_zip_create(&key_cancel, window, cx);
                            }
                            "enter" | "space"
                                if plain && !event.is_held && key_primary.is_focused(window) =>
                            {
                                if draft {
                                    this.review_zip_create(&key_action, window, cx);
                                } else if reviewed {
                                    this.apply_zip_create(&key_action, window, cx);
                                }
                            }
                            "tab" | "enter" | "space" if !draft => {}
                            _ => return,
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(
                    panel(cx, palette.inspector)
                        .w(px(width))
                        .p_4()
                        .gap_3()
                        .shadow_lg()
                        .track_focus(&dialog.focus)
                        .child(div().text_lg().child(if reviewed {
                            "Review ZIP"
                        } else {
                            "Create ZIP"
                        }))
                        .child(div().text_xs().truncate().child(dialog.source.name.clone()))
                        .child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(rgb(palette.muted))
                                .child(dialog.parent_label.clone()),
                        )
                        .when(draft, |panel| {
                            panel
                                .child(dialog.input.clone())
                                .when(!dialog.picks.available.is_empty(), |panel| {
                                    panel.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .child(format!("Files in ZIP: {count}")),
                                            )
                                            .child(
                                                button(
                                                    cx,
                                                    "zip-picker-switch",
                                                    if dialog.picks.open {
                                                        "Done choosing"
                                                    } else {
                                                        "Add files…"
                                                    },
                                                )
                                                .on_click(cx.listener(
                                                    move |this, event, window, cx| {
                                                        if deliberate(event, window) {
                                                            this.toggle_zip_picker(
                                                                &picking, window, cx,
                                                            );
                                                        }
                                                    },
                                                )),
                                            ),
                                    )
                                })
                                .when(dialog.picks.open, |panel| {
                                    panel.child(Self::zip_picker_rows(dialog, cx))
                                })
                        })
                        .when(!draft && count > 1, |panel| {
                            panel.children(dialog.picks.chosen.iter().filter_map(|index| {
                                dialog
                                    .picks
                                    .location
                                    .rows
                                    .get(*index)
                                    .map(|row| div().text_xs().truncate().child(row.name.clone()))
                            }))
                        })
                        .when_some(dialog.output_name.clone(), |panel, name| {
                            panel.child(div().text_xs().child(format!("Archive: {name}")))
                        })
                        .when(matches!(dialog.phase, Phase::Checking), |panel| {
                            panel.child("Checking the selected file…")
                        })
                        .when(working, |panel| panel.child("Creating the archive…"))
                        .when(reviewed, |panel| {
                            panel.child(
                                div()
                                    .text_xs()
                                    .child("Create one new ZIP without replacing other files."),
                            )
                        })
                        .when_some(dialog.message.clone(), |panel, message| {
                            panel.child(
                                div()
                                    .id("zip-create-status")
                                    .role(gpui::Role::Alert)
                                    .child(message),
                            )
                        })
                        .when(!working, |panel| {
                            panel.child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        button(
                                            cx,
                                            format!("zip-cancel-{stamp}"),
                                            if finished { "Close" } else { "Cancel" },
                                        )
                                        .track_focus(&cancel_focus)
                                        .focus_visible(|button| {
                                            button.bg(rgb(palette.control_hover))
                                        })
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.close_zip_create(&cancel, window, cx)
                                            }),
                                        ),
                                    )
                                    .when(draft, |row| {
                                        row.child(
                                            button(cx, format!("zip-review-{stamp}"), "Review ZIP")
                                                .track_focus(&primary_focus)
                                                .focus_visible(|button| {
                                                    button.bg(rgb(palette.control_hover))
                                                })
                                                .on_click(cx.listener(
                                                    move |this, event, window, cx| {
                                                        if deliberate(event, window) {
                                                            this.review_zip_create(
                                                                &review, window, cx,
                                                            );
                                                        }
                                                    },
                                                )),
                                        )
                                    })
                                    .when(reviewed, |row| {
                                        row.child(
                                            button(cx, format!("zip-apply-{stamp}"), "Create ZIP")
                                                .track_focus(&primary_focus)
                                                .focus_visible(|button| {
                                                    button.bg(rgb(palette.control_hover))
                                                })
                                                .on_click(cx.listener(
                                                    move |this, event, window, cx| {
                                                        if deliberate(event, window) {
                                                            this.apply_zip_create(
                                                                &apply, window, cx,
                                                            );
                                                        }
                                                    },
                                                )),
                                        )
                                    }),
                            )
                        }),
                ),
        )
    }
}
