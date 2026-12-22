//! Linux Create ZIP: a literal output review for explicitly nominated regular files.
use super::*;
use gpui::Pixels;
use std::{cell::RefCell, sync::Arc};
use wanderer_gpui::{
    navigation::{Location, Row},
    panes::{
        ActiveFolderOrigin, CompressSelection, OrdinarySelectionOrigin, VisualSelectionOrigin,
    },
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

enum ArchiveSource {
    Single {
        ordinary: OrdinarySelectionOrigin,
        source: Row,
        picks: Picks,
    },
    Selection {
        origin: CompressSelection,
        rows: Vec<Row>,
    },
}

impl ArchiveSource {
    fn picks(&self) -> Option<&Picks> {
        match self {
            Self::Single { picks, .. } => Some(picks),
            _ => None,
        }
    }

    fn picks_mut(&mut self) -> Option<&mut Picks> {
        match self {
            Self::Single { picks, .. } => Some(picks),
            _ => None,
        }
    }

    fn rows(&self) -> Option<Vec<Row>> {
        match self {
            Self::Single { source, picks, .. } => picks.rows(source),
            Self::Selection { rows, .. } => Some(rows.clone()),
        }
    }
}

#[derive(Default)]
struct GroupGesture {
    summary: Option<Bounds<Pixels>>,
    button: Option<Bounds<Pixels>>,
    press: Option<(Option<FocusHandle>, Option<Subscription>)>,
}

impl GroupGesture {
    fn paint(&mut self, summary: bool, bounds: Option<Bounds<Pixels>>) {
        let current = if summary {
            &mut self.summary
        } else {
            &mut self.button
        };
        if *current != bounds {
            *current = bounds;
            self.press = None;
        }
    }

    fn contains(&self, position: gpui::Point<Pixels>) -> bool {
        self.summary.is_some() && self.button.is_some_and(|bounds| bounds.contains(&position))
    }
}

fn group_paint(gesture: Rc<RefCell<GroupGesture>>, summary: bool) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let painted = (bounds == bounds.intersect(&window.content_mask().bounds)
                && bounds.size.width > px(0.)
                && bounds.size.height >= px(18.))
            .then_some(bounds);
            gesture.borrow_mut().paint(summary, painted);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

pub(super) struct ZipCreateDialog {
    lifetime: Rc<()>,
    permit: Rc<Cell<bool>>,
    folder: ActiveFolderOrigin,
    archive: ArchiveSource,
    group_gesture: Rc<RefCell<GroupGesture>>,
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

pub(super) fn deliberate(event: &gpui::ClickEvent, window: &Window) -> bool {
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
            && match &dialog.archive {
                ArchiveSource::Single {
                    ordinary, picks, ..
                } => {
                    self.state.is_visual_selection_current(&picks.projection)
                        && self
                            .state
                            .ordinary_selection_origin()
                            .is_some_and(|(origin, _)| &origin == ordinary)
                }
                ArchiveSource::Selection { origin, .. } => {
                    self.state.is_compress_selection_current(origin)
                }
            }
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
        self.open_zip_form(
            folder,
            ArchiveSource::Single {
                ordinary,
                source,
                picks,
            },
            parent_label,
            proposed,
            window,
            cx,
        );
    }

    pub(super) fn open_compress_selection(
        &mut self,
        origin: CompressSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open() || !window.is_window_active() || !window.is_visible() {
            return;
        }
        let (Some(folder), Some(rows), Some(location)) = (
            self.state.active_folder_origin(),
            self.state.compress_selection_rows(&origin),
            self.state.active().tab().location.as_ref(),
        ) else {
            return;
        };
        let parent_label = location.display_path.clone().into();
        self.open_zip_form(
            folder,
            ArchiveSource::Selection { origin, rows },
            parent_label,
            "Archive.zip".into(),
            window,
            cx,
        );
    }

    fn open_zip_form(
        &mut self,
        folder: ActiveFolderOrigin,
        archive: ArchiveSource,
        parent_label: SharedString,
        proposed: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            archive,
            group_gesture: Default::default(),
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
        let Some(rows) = dialog.archive.rows() else {
            dialog.message = Some(STALE.into());
            cx.notify();
            return;
        };
        if let Some(picks) = dialog.archive.picks_mut() {
            picks.open = false;
        }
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
                                .archive
                                .rows()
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

    fn apply_zip_create(
        &mut self,
        lifetime: &Rc<()>,
        group_approved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.zip_create.as_ref().filter(|dialog| {
            Rc::ptr_eq(&dialog.lifetime, lifetime)
                && matches!(dialog.phase, Phase::Reviewed(_))
                && matches!(dialog.archive, ArchiveSource::Selection { .. }) == group_approved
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
        if dialog.archive.rows().is_none_or(
            |rows| !matches!(&dialog.phase, Phase::Reviewed(review) if review.matches(&rows)),
        ) {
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

    fn revoke_compress_press(&mut self, lifetime: &Rc<()>) {
        if let Some(dialog) = self
            .zip_create
            .as_ref()
            .filter(|dialog| Rc::ptr_eq(&dialog.lifetime, lifetime))
        {
            dialog.group_gesture.borrow_mut().press = None;
        }
    }

    fn group_press(
        &mut self,
        lifetime: &Rc<()>,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.revoke_compress_press(lifetime);
        let Some(dialog) = self.zip_create.as_ref().filter(|dialog| {
            Rc::ptr_eq(&dialog.lifetime, lifetime)
                && matches!(dialog.archive, ArchiveSource::Selection { .. })
                && matches!(dialog.phase, Phase::Reviewed(_))
                && self.zip_create_owner_current(dialog)
        }) else {
            return;
        };
        if !window.is_window_active()
            || !window.is_visible()
            || event.button != gpui::MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
            || !dialog.group_gesture.borrow().contains(event.position)
        {
            return;
        }
        let gesture = dialog.group_gesture.clone();
        let focus = window.focused(cx);
        let life = lifetime.clone();
        let blur = focus.as_ref().map(|focus| {
            cx.on_blur(focus, window, move |browser, _, _| {
                browser.revoke_compress_press(&life)
            })
        });
        gesture.borrow_mut().press = Some((focus, blur));
    }

    fn group_release(
        &mut self,
        lifetime: &Rc<()>,
        event: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self
            .zip_create
            .as_ref()
            .filter(|dialog| Rc::ptr_eq(&dialog.lifetime, lifetime))
        else {
            return;
        };
        let approved = {
            let mut gesture = dialog.group_gesture.borrow_mut();
            let press = gesture.press.take();
            gesture.contains(event.position)
                && press.is_some_and(|(focus, _)| focus == window.focused(cx))
        };
        if approved
            && !event.modifiers.modified()
            && event.click_count == 1
            && event.button == gpui::MouseButton::Left
        {
            self.apply_zip_create(lifetime, true, window, cx);
        }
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
        let Some(next) = dialog.archive.picks().map(|picks| !picks.open) else {
            return;
        };
        if let Some(picks) = self
            .zip_create
            .as_mut()
            .and_then(|dialog| dialog.archive.picks_mut())
        {
            picks.open = next;
            picks.advance();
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
                && dialog
                    .archive
                    .picks()
                    .is_some_and(|picks| picks.open && picks.revision == revision)
                && matches!(dialog.phase, Phase::Draft)
                && window.is_window_active()
                && window.is_visible()
                && self.zip_create_owner_current(dialog)
        }) {
            return;
        }
        if let Some(dialog) = self.zip_create.as_mut() {
            if dialog
                .archive
                .picks_mut()
                .is_some_and(|picks| picks.toggle(index))
            {
                dialog.message = None;
            } else {
                dialog.message = Some("Choose up to eight files for one ZIP.".into());
            }
            cx.notify();
        }
    }

    fn zip_picker_rows(dialog: &ZipCreateDialog, cx: &Context<Self>) -> Div {
        let palette = workspace_palette::get(cx);
        let Some(picks) = dialog.archive.picks() else {
            return div();
        };
        let available = picks.available.clone();
        let location = picks.location.clone();
        let chosen = picks.chosen.clone();
        let revision = picks.revision;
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
        let rows = dialog.archive.rows().unwrap_or_default();
        let count = rows.len();
        let fixed_group = matches!(dialog.archive, ArchiveSource::Selection { .. });
        let picker = dialog.archive.picks();
        let source = match &dialog.archive {
            ArchiveSource::Single { source, .. } => Some(source.name.clone()),
            _ => None,
        };
        let input_focus = dialog.input.read(cx).focus.clone();
        let cancel_focus = dialog.cancel_focus.clone();
        let primary_focus = dialog.primary_focus.clone();
        let key_primary = dialog.primary_focus.clone();
        let key_close = dialog.cancel_focus.clone();
        let key_action = dialog.lifetime.clone();
        let press = dialog.lifetime.clone();
        let release = press.clone();
        let outside = press.clone();
        let hover = press.clone();
        let reset_down = press.clone();
        let reset_up = press.clone();
        let reset_modifiers = press.clone();
        let reset_key = press.clone();
        let reset_scroll = press.clone();
        let mut stops = Vec::new();
        if draft {
            stops.push(input_focus);
        }
        if !working {
            stops.push(key_close.clone());
        }
        if draft || (reviewed && !fixed_group) {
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
                .capture_any_mouse_down(cx.listener(
                    move |this, event: &gpui::MouseDownEvent, _, _| {
                        if fixed_group && event.button != gpui::MouseButton::Left {
                            this.revoke_compress_press(&reset_down);
                        }
                    },
                ))
                .capture_any_mouse_up(cx.listener(move |this, event: &gpui::MouseUpEvent, _, _| {
                    if fixed_group && event.button != gpui::MouseButton::Left {
                        this.revoke_compress_press(&reset_up);
                    }
                }))
                .on_modifiers_changed(cx.listener(
                    move |this, _: &gpui::ModifiersChangedEvent, _, _| {
                        if fixed_group {
                            this.revoke_compress_press(&reset_modifiers);
                        }
                    },
                ))
                .on_scroll_wheel(cx.listener(move |this, _, _, _| {
                    if fixed_group {
                        this.revoke_compress_press(&reset_scroll);
                    }
                }))
                .on_key_down(
                    cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                        if fixed_group {
                            this.revoke_compress_press(&reset_key);
                        }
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
                                } else if reviewed && !fixed_group {
                                    this.apply_zip_create(&key_action, false, window, cx);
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
                        .when(fixed_group, |panel| {
                            panel
                                .max_h(window.viewport_size().height - px(24.))
                                .overflow_hidden()
                        })
                        .p_4()
                        .gap_3()
                        .shadow_lg()
                        .track_focus(&dialog.focus)
                        .child(div().text_lg().child(if reviewed {
                            "Review ZIP"
                        } else {
                            "Create ZIP"
                        }))
                        .when_some(source, |panel, name| {
                            panel.child(div().text_xs().truncate().child(name))
                        })
                        .when(fixed_group, |panel| {
                            panel.child(div().text_xs().child(format!("Files in ZIP: {count}")))
                        })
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
                                .when(
                                    picker.is_some_and(|picks| !picks.available.is_empty()),
                                    |panel| {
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
                                                        if picker.is_some_and(|picks| picks.open) {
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
                                    },
                                )
                                .when(picker.is_some_and(|picks| picks.open), |panel| {
                                    panel.child(Self::zip_picker_rows(dialog, cx))
                                })
                        })
                        .when(!draft && count > 1 && !fixed_group, |panel| {
                            panel.children(
                                rows.iter()
                                    .skip(1)
                                    .map(|row| div().text_xs().truncate().child(row.name.clone())),
                            )
                        })
                        .when(fixed_group, |panel| {
                            let members = div()
                                .relative()
                                .flex()
                                .flex_col()
                                .flex_shrink_0()
                                .gap_1()
                                .children(rows.iter().map(|row| {
                                    let name =
                                        wanderer_gpui::tag_catalog::projection::display_label(
                                            &row.name,
                                        )
                                        .text()
                                        .to_owned();
                                    div()
                                        .text_xs()
                                        .whitespace_normal()
                                        .flex_shrink_0()
                                        .child(name)
                                }))
                                .when_some(dialog.output_name.as_ref(), |summary, name| {
                                    let path = dialog.folder.folder().join(name);
                                    let output =
                                        wanderer_gpui::tag_catalog::projection::display_label(
                                            &path.to_string_lossy(),
                                        )
                                        .text()
                                        .to_owned();
                                    summary.child(
                                        div()
                                            .text_xs()
                                            .whitespace_normal()
                                            .flex_shrink_0()
                                            .child(format!("Archive: {output}")),
                                    )
                                })
                                .when(reviewed, |summary| {
                                    summary.child(group_paint(dialog.group_gesture.clone(), true))
                                });
                            panel.child(
                                div()
                                    .id("zip-selected-summary")
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .child(members),
                            )
                        })
                        .when_some(
                            dialog.output_name.clone().filter(|_| !fixed_group),
                            |panel, name| {
                                panel.child(div().text_xs().child(format!("Archive: {name}")))
                            },
                        )
                        .when(matches!(dialog.phase, Phase::Checking), |panel| {
                            panel.child(if fixed_group {
                                "Checking the selected files…"
                            } else {
                                "Checking the selected file…"
                            })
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
                                    .when(reviewed && !fixed_group, |row| {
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
                                                                &apply, false, window, cx,
                                                            );
                                                        }
                                                    },
                                                )),
                                        )
                                    })
                                    .when(reviewed && fixed_group, |row| {
                                        row.child(
                                            button(
                                                cx,
                                                format!("zip-group-apply-{stamp}"),
                                                "Create ZIP",
                                            )
                                            .relative()
                                            .child(group_paint(dialog.group_gesture.clone(), false))
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, event, window, cx| {
                                                    this.group_press(&press, event, window, cx);
                                                }),
                                            )
                                            .on_mouse_up(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, event, window, cx| {
                                                    this.group_release(&release, event, window, cx);
                                                }),
                                            )
                                            .on_mouse_up_out(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, _, _, _| {
                                                    this.revoke_compress_press(&outside)
                                                }),
                                            )
                                            .on_hover(
                                                cx.listener(move |this, inside, _, _| {
                                                    if !inside {
                                                        this.revoke_compress_press(&hover);
                                                    }
                                                }),
                                            ),
                                        )
                                    }),
                            )
                        }),
                ),
        )
    }
}
