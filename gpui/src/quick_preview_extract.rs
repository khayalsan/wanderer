//! Explicit Linux extraction from a checked ZIP preview. The preview itself never writes.
use super::*;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use wanderer_gpui::{
    panes::{EditPathOrigin, ExtractPeerOrigin},
    zip_extract_member::{self, Publication, Receipt, ReviewedMember},
};

const STALE: &str = "This ZIP preview is no longer current. Open it again to review extraction.";
const STALE_PEER: &str = "The other pane changed. Cancel and reopen Extract As to choose it again.";

#[derive(Clone)]
enum Destination {
    ThisFolder,
    OtherPane(ExtractPeerOrigin),
}

pub(super) struct Form {
    id: Rc<()>,
    origin: EditPathOrigin,
    peer: Option<ExtractPeerOrigin>,
    destination: Destination,
    archive: PathBuf,
    member: String,
    size: u64,
    stamp: quick_preview::ArchiveStamp,
    input: Entity<FindInput>,
    this_folder: FocusHandle,
    other_pane: FocusHandle,
    cancel: FocusHandle,
    review: FocusHandle,
    confirm: FocusHandle,
    _events: Subscription,
    phase: ExtractPhase,
    error: Option<String>,
}

struct ReviewSlot(Arc<AtomicBool>);
impl Drop for ReviewSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

enum ExtractPhase {
    Draft,
    Checking,
    Ready(ReviewedMember),
    Applying(String),
    Finished(String),
}

impl Form {
    pub(super) fn started_write(&self) -> bool {
        matches!(self.phase, ExtractPhase::Applying(_))
    }

    pub(super) fn preserve_status(&self) -> bool {
        matches!(
            self.phase,
            ExtractPhase::Applying(_) | ExtractPhase::Finished(_)
        )
    }

    fn destination_path(&self) -> &Path {
        match &self.destination {
            Destination::ThisFolder => self.origin.base(),
            Destination::OtherPane(peer) => peer.folder(),
        }
    }

    fn context(&self) -> (&Path, &str, u64) {
        (&self.archive, &self.member, self.size)
    }
}

impl Browser {
    fn archive_member_selected(
        &mut self,
        id: u64,
        flat_generation: &Rc<()>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = self.preview_scope();
        let Some(preview) = self.quick_preview.as_mut().filter(|preview| {
            preview.id == id
                && current.as_ref() == Some(&preview.scope)
                && preview.extract.is_none() && preview.extract_all.is_none()
                && !preview.zip_folders.in_folders()
                && Rc::ptr_eq(&preview.zip_folders.generation, flat_generation)
        }) else {
            return false;
        };
        let Phase::Archive(entries) = &preview.phase else {
            return false;
        };
        if !entries
            .entries
            .get(index)
            .is_some_and(|entry| !entry.directory)
        {
            return false;
        }
        preview.archive_selected = Some(index);
        cx.notify();
        true
    }

    pub(super) fn extract_archive_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preview) = self.quick_preview.as_ref() else {
            return false;
        };
        let Phase::Archive(entries) = &preview.phase else {
            return false;
        };
        let keys = &event.keystroke;
        if preview.zip_folders.in_folders() {
            // No archive member gets action authority in this display-only view.
            return keys.key == "enter"
                || (keys.modifiers.alt && matches!(keys.key.as_str(), "up" | "down"));
        }
        if !keys.modifiers.modified() && keys.key == "enter" {
            if preview.archive_selected.is_some() {
                self.open_extract_form(window, cx);
                return true;
            }
            return false;
        }
        if !keys.modifiers.alt
            || keys.modifiers.control
            || keys.modifiers.platform
            || keys.modifiers.shift
            || keys.modifiers.function
        {
            return false;
        }
        let down = match keys.key.as_str() {
            "down" => true,
            "up" => false,
            _ => return false,
        };
        // Never make a directory row the target. Plain arrows/Home/End/Page
        // scroll exactly as before, independently of the extraction selection.
        let selected = preview.archive_selected;
        let next = if down {
            let start = selected.map_or(0, |index| index.saturating_add(1));
            (start..entries.entries.len()).find(|&i| !entries.entries[i].directory)
        } else {
            (0..selected.unwrap_or(entries.entries.len()))
                .rev()
                .find(|&i| !entries.entries[i].directory)
        };
        let id = preview.id;
        let flat_generation = preview.zip_folders.generation.clone();
        let scroll = preview.archive_scroll.clone();
        if let Some(next) = next
            && self.archive_member_selected(id, &flat_generation, next, cx)
        {
            scroll.scroll_to_item(
                next,
                if down {
                    ScrollStrategy::Bottom
                } else {
                    ScrollStrategy::Top
                },
            );
        }
        true
    }

    pub(super) fn archive_member_row(
        row: Div,
        id: u64,
        flat_generation: Rc<()>,
        index: usize,
        selected: Option<usize>,
        ink: u32,
        accent: u32,
        hover: u32,
        browser: gpui::WeakEntity<Browser>,
    ) -> Div {
        let active = selected == Some(index);
        row.when(active, |row| row.bg(rgb(accent)))
            .text_color(rgb(ink))
            .hover(move |row| row.bg(rgb(if active { accent } else { hover })))
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                let _ = browser.update(cx, |this, cx| {
                    this.archive_member_selected(id, &flat_generation, index, cx);
                });
            })
    }

    fn open_extract_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.preview_scope();
        let Some(preview) = self
            .quick_preview
            .as_mut()
            .filter(|p| {
                current.as_ref() == Some(&p.scope)
                    && p.extract.is_none() && p.extract_all.is_none()
                    && !p.zip_folders.in_folders()
            })
        else {
            return;
        };
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let Phase::Archive(entries) = &preview.phase else {
            return;
        };
        let Some(entry) = preview
            .archive_selected
            .and_then(|index| entries.entries.get(index))
        else {
            return;
        };
        if entry.directory
            || preview.scope.path.parent() != Some(origin.base())
            || preview.scope.path.to_str().is_none()
        {
            return;
        }
        let archive = preview.scope.path.clone();
        let member = entry.name.clone();
        let size = entry.size;
        let stamp = entries.stamp.clone();
        let peer = preview
            .zip_source
            .as_ref()
            .and_then(|source| self.state.extract_peer_origin(source, &archive));
        let name = member.rsplit('/').next().unwrap_or_default().to_owned();
        let input = cx.new(|cx| FindInput::new_selected_labeled(name, "Output file name", cx));
        let id = Rc::new(());
        let events = cx.subscribe_in(&input, window, {
            let id = id.clone();
            move |this, _, event: &FindEvent, window, cx| {
                let Some(form) = this
                    .extract_form_mut()
                    .filter(|form| Rc::ptr_eq(&form.id, &id))
                else {
                    return;
                };
                match event {
                    FindEvent::Changed(_) if matches!(form.phase, ExtractPhase::Draft) => {
                        form.error = None;
                        cx.notify();
                    }
                    FindEvent::Done => this.review_extract(window, cx),
                    FindEvent::Dismiss => {
                        this.back_from_extract(window, cx);
                    }
                    _ => {}
                }
            }
        });
        let focus = input.read(cx).focus.clone();
        preview.extract = Some(Form {
            id,
            origin,
            peer,
            destination: Destination::ThisFolder,
            archive,
            member,
            size,
            stamp,
            input,
            this_folder: cx.focus_handle(),
            other_pane: cx.focus_handle(),
            cancel: cx.focus_handle(),
            review: cx.focus_handle(),
            confirm: cx.focus_handle(),
            _events: events,
            phase: ExtractPhase::Draft,
            error: None,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    fn extract_form_mut(&mut self) -> Option<&mut Form> {
        self.quick_preview.as_mut()?.extract.as_mut()
    }

    fn extract_current(&self) -> bool {
        let Some(preview) = self.quick_preview.as_ref() else {
            return false;
        };
        preview.extract.as_ref().is_some_and(|form| {
            self.preview_scope().as_ref() == Some(&preview.scope)
                && self.state.is_edit_path_current(&form.origin)
                && match &form.destination {
                    Destination::ThisFolder => true,
                    Destination::OtherPane(peer) => self.state.is_extract_peer_current(peer),
                }
        })
    }

    fn choose_extract_destination(
        &mut self,
        id: &Rc<()>,
        other: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let peer_current = self
            .quick_preview
            .as_ref()
            .and_then(|preview| preview.extract.as_ref())
            .and_then(|form| form.peer.as_ref())
            .is_some_and(|peer| self.state.is_extract_peer_current(peer));
        let Some(form) = self.extract_form_mut().filter(|form| {
            Rc::ptr_eq(&form.id, id)
                && matches!(form.phase, ExtractPhase::Draft)
                && form.peer.is_some()
        }) else {
            return;
        };
        if other {
            let Some(peer) = form.peer.as_ref().filter(|_| peer_current) else {
                form.error = Some(STALE_PEER.into());
                cx.notify();
                return;
            };
            form.destination = Destination::OtherPane(peer.clone());
            form.other_pane.focus(window, cx);
        } else {
            form.destination = Destination::ThisFolder;
            form.this_folder.focus(window, cx);
        }
        form.error = None;
        cx.notify();
    }

    pub(super) fn back_from_extract(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preview) = self.quick_preview.as_mut() else {
            return false;
        };
        let Some(form) = preview.extract.as_ref() else {
            return false;
        };
        if !form.started_write() {
            preview.extract = None;
            self.preview_focus.focus(window, cx);
            cx.notify();
        }
        true
    }

    fn review_extract(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.extract_current();
        let slot = self.preview_zip_review.clone();
        let Some(form) = self
            .extract_form_mut()
            .filter(|f| matches!(f.phase, ExtractPhase::Draft))
        else {
            return;
        };
        if !current {
            form.error = Some(STALE.into());
            cx.notify();
            return;
        }
        let Some(name) = form.input.read(cx).submission().map(str::to_owned) else {
            return;
        };
        if slot
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            form.error =
                Some("The previous ZIP check is still finishing. Try Review again.".into());
            cx.notify();
            return;
        }
        let permit = ReviewSlot(slot);
        let id = form.id.clone();
        let archive = form.archive.clone();
        let member = form.member.clone();
        let size = form.size;
        let stamp = form.stamp.clone();
        let destination = form.destination_path().to_path_buf();
        form.phase = ExtractPhase::Checking;
        form.error = None;
        form.cancel.focus(window, cx);
        let job = cx.background_executor().spawn(async move {
            let _permit = permit;
            let reviewed = zip_extract_member::review(&archive, &member, &destination, &name)?;
            if !reviewed.matches_preview(&stamp) || reviewed.receipt().size != size {
                return Err(
                    "The archive or member changed. Reopen the ZIP preview before extracting."
                        .into(),
                );
            }
            if reviewed.receipt().output.parent().map(Path::as_os_str)
                != Some(destination.as_os_str())
                || reviewed.receipt().output.file_name() != Some(std::ffi::OsStr::new(&name))
            {
                return Err("The reviewed output does not match the displayed destination.".into());
            }
            Ok(reviewed)
        });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let current = this.extract_current();
                let Some(form) = this.extract_form_mut().filter(|form| {
                    Rc::ptr_eq(&form.id, &id) && matches!(form.phase, ExtractPhase::Checking)
                }) else {
                    return;
                };
                match result {
                    Ok(reviewed) if current => {
                        form.phase = ExtractPhase::Ready(reviewed);
                        // Require fresh deliberate focus/navigation to Extract.
                        form.cancel.focus(window, cx);
                    }
                    other => {
                        form.phase = ExtractPhase::Draft;
                        form.error = Some(other.err().unwrap_or_else(|| STALE.into()));
                        form.input.read(cx).focus.clone().focus(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_extract(&mut self, id: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            return;
        }
        let current = self.extract_current();
        let Some(form) = self
            .extract_form_mut()
            .filter(|f| Rc::ptr_eq(&f.id, id) && matches!(f.phase, ExtractPhase::Ready(_)))
        else {
            return;
        };
        if !current {
            form.phase = ExtractPhase::Finished(STALE.into());
            form.cancel.focus(window, cx);
            cx.notify();
            return;
        }
        let ExtractPhase::Ready(reviewed) = std::mem::replace(&mut form.phase, ExtractPhase::Draft)
        else {
            return;
        };
        form.phase = ExtractPhase::Applying(visible_path(&reviewed.receipt().output));
        form.confirm.focus(window, cx);
        let id = form.id.clone();
        let origin = form.origin.clone();
        let destination = form.destination.clone();
        let job = cx
            .background_executor()
            .spawn(async move { reviewed.extract() });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(preview) = this.quick_preview.as_mut() else { return };
                let Some(form) = preview.extract.as_mut().filter(|form| {
                    Rc::ptr_eq(&form.id, &id) && form.started_write()
                }) else { return };
                let message = match result {
                    Ok(Publication::Created(path)) => {
                        match destination {
                            Destination::ThisFolder => preview.refresh_after_extract = Some(origin),
                            Destination::OtherPane(peer) => {
                                preview.refresh_after_peer_extract = Some(peer)
                            }
                        }
                        format!("Created {}", visible_path(&path))
                    }
                    Ok(Publication::CreatedNeedsVerification) => {
                        "A file was published, but its location or sync could not be verified. Check the reviewed folder before trying again.".into()
                    }
                    Err(error) => error,
                };
                form.phase = ExtractPhase::Finished(message);
                form.cancel.focus(window, cx);
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub(super) fn archive_extract_bar(preview: &QuickPreview, cx: &Context<Self>) -> Div {
        let palette = workspace_palette::get(cx);
        if !matches!(&preview.phase, Phase::Archive(entries) if entries.entries.iter().any(|entry| !entry.directory))
        {
            return div();
        }
        let enabled = preview.archive_selected.is_some();
        let id = preview.id;
        let flat_generation = preview.zip_folders.generation.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(rgb(palette.line))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child("Select one file · Alt+↑/↓, then Enter"),
            )
            .child(
                button(cx, "extract-archive-member", "Extract As…")
                    .role(gpui::Role::Button)
                    .when(!enabled, |button| button.opacity(0.55))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            if this.quick_preview.as_ref().is_some_and(|preview| {
                                preview.id == id
                                    && !preview.zip_folders.in_folders()
                                    && Rc::ptr_eq(&preview.zip_folders.generation, &flat_generation)
                            }) {
                                this.open_extract_form(window, cx);
                            }
                        }),
                    ),
            )
    }

    pub(super) fn archive_extract_form(form: &Form, cx: &Context<Self>) -> Div {
        let palette = workspace_palette::get(cx);
        let writing = form.started_write();
        let draft = matches!(form.phase, ExtractPhase::Draft);
        let ready = matches!(form.phase, ExtractPhase::Ready(_));
        let cancel = form.cancel.clone();
        let review = form.review.clone();
        let confirm = form.confirm.clone();
        let mut handles = vec![cancel.clone()];
        let offers_peer = draft && form.peer.is_some();
        let this_folder = form.this_folder.clone();
        let other_pane = form.other_pane.clone();
        if draft {
            handles.insert(0, form.input.read(cx).focus.clone());
            if offers_peer {
                handles.insert(1, this_folder.clone());
                handles.insert(2, other_pane.clone());
            }
            handles.push(review.clone());
        } else if ready {
            handles.push(confirm.clone());
        }
        let key_form = form.id.clone();
        // GPUI retains each element's pending mouse-down across frames.
        // Neither the Review button nor a reopened form owns this Extract button's state.
        let form_button = |name: &'static str| {
            gpui::ElementId::NamedChild(
                Arc::new(gpui::ElementId::View(form.input.entity_id())),
                name.into(),
            )
        };
        let (archive, member, size) = form.context();
        let mut body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .overflow_hidden()
            .on_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    if !this
                        .extract_form_mut()
                        .is_some_and(|live| Rc::ptr_eq(&live.id, &key_form))
                    {
                        return;
                    }
                    let stroke = &event.keystroke;
                    match stroke.key.as_str() {
                        "tab" if !writing => {
                            let active = handles
                                .iter()
                                .position(|f| f.is_focused(window))
                                .unwrap_or(0);
                            let step = if stroke.modifiers.shift {
                                handles.len() - 1
                            } else {
                                1
                            };
                            handles[(active + step) % handles.len()].focus(window, cx);
                        }
                        "escape" => {
                            this.back_from_extract(window, cx);
                        }
                        "enter" | "space"
                            if !stroke.modifiers.modified() && cancel.is_focused(window) =>
                        {
                            this.back_from_extract(window, cx);
                        }
                        "enter" | "space"
                            if offers_peer
                                && !stroke.modifiers.modified()
                                && (this_folder.is_focused(window) || other_pane.is_focused(window)) =>
                        {
                            this.choose_extract_destination(
                                &key_form, other_pane.is_focused(window), window, cx,
                            );
                        }
                        "enter" | "space"
                            if draft && !stroke.modifiers.modified() && review.is_focused(window) =>
                        {
                            this.review_extract(window, cx);
                        }
                        "enter" | "space"
                            if ready && !stroke.modifiers.modified() && confirm.is_focused(window) =>
                        {
                            this.apply_extract(&key_form, window, cx);
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
            )
            .child(div().text_lg().child("Extract one ZIP member"))
            .child(
                div()
                    .id("zip-extract-review-details")
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(match &form.phase {
                        ExtractPhase::Ready(reviewed) => {
                            receipt_rows(reviewed.receipt(), palette.muted)
                        }
                        _ => vec![
                            form_row("Archive", visible_path(archive), palette.muted),
                            form_row("Member", visible_text(member), palette.muted),
                            form_row("Size", exact_size(size), palette.muted),
                            form_row("Folder", visible_path(form.destination_path()), palette.muted),
                        ],
                    }),
            );
        match &form.phase {
            ExtractPhase::Draft => {
                if offers_peer {
                    let is_other = matches!(form.destination, Destination::OtherPane(_));
                    let choices = [
                        (false, "this-zip-folder", "This folder", &form.this_folder),
                        (true, "other-zip-pane", "Other pane", &form.other_pane),
                    ];
                    body = body.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(choices.into_iter().map(|(other, key, label, focus)| {
                                let id = form.id.clone();
                                button(cx, form_button(key), label)
                                    .track_focus(focus)
                                    .role(gpui::Role::Button)
                                    .aria_label(label)
                                    .aria_selected(other == is_other)
                                    .when(other == is_other, |button| {
                                        button.bg(rgb(palette.accent_soft))
                                    })
                                    .on_click(cx.listener(move |this, event, window, cx| {
                                        if is_primary_extract_activation(event) {
                                            this.choose_extract_destination(&id, other, window, cx);
                                        }
                                    }))
                            })),
                    );
                }
                body = body
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child("Output file name"),
                    )
                    .child(form.input.clone())
            }
            ExtractPhase::Checking => {
                body = body.child(div().child("Checking archive and destination…"))
            }
            ExtractPhase::Ready(_) => {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child("Creates one new file. An existing item will not be replaced."),
                )
            }
            ExtractPhase::Applying(path) => {
                body = body.child(div().child(format!("Extracting to {path}…")))
            }
            ExtractPhase::Finished(message) => {
                body = body.child(
                    div()
                        .id("zip-extract-result")
                        .role(gpui::Role::Alert)
                        .child(message.clone()),
                )
            }
        }
        body = body.when_some(form.error.clone(), |body, error| {
            body.child(
                div()
                    .id("zip-extract-error")
                    .role(gpui::Role::Alert)
                    .text_color(rgb(palette.warning()))
                    .child(error),
            )
        });
        if !writing {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        button(
                            cx,
                            "cancel-zip-extract",
                            if matches!(form.phase, ExtractPhase::Finished(_)) {
                                "Back to ZIP"
                            } else {
                                "Cancel"
                            },
                        )
                        .track_focus(&form.cancel)
                        .role(gpui::Role::Button)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.back_from_extract(window, cx);
                        })),
                    )
                    .when(draft, |footer| {
                        let id = form.id.clone();
                        footer.child(
                            button(cx, form_button("review-zip-extract"), "Review")
                                .track_focus(&form.review)
                                .role(gpui::Role::Button)
                                .bg(rgb(palette.accent_soft))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if this
                                        .extract_form_mut()
                                        .is_some_and(|live| Rc::ptr_eq(&live.id, &id))
                                    {
                                        this.review_extract(window, cx);
                                    }
                                })),
                        )
                    })
                    .when(ready, |footer| {
                        let id = form.id.clone();
                        footer.child(
                            button(cx, form_button("confirm-zip-extract"), "Extract")
                                .track_focus(&form.confirm)
                                .role(gpui::Role::Button)
                                .bg(rgb(palette.accent_soft))
                                .on_click(cx.listener(move |this, event, window, cx| {
                                    if is_primary_extract_activation(event) {
                                        this.apply_extract(&id, window, cx);
                                    }
                                })),
                        )
                    }),
            );
        }
        body
    }
}

/// GPUI can pair a Left press with a different button's release. A normal
/// AccessKit action reaches this same callback as a synthesized primary click.
/// Keyboard Enter/Space is handled separately by the focused review form.
fn is_primary_extract_activation(event: &gpui::ClickEvent) -> bool {
    match event {
        gpui::ClickEvent::Mouse(mouse) => {
            mouse.down.button == gpui::MouseButton::Left
                && mouse.up.button == gpui::MouseButton::Left
                && mouse.down.click_count == 1
                && mouse.up.click_count == 1
                && !mouse.down.first_mouse
                && !mouse.down.modifiers.modified()
                && !mouse.up.modifiers.modified()
        }
        gpui::ClickEvent::Touch(tap) => tap.tap_count == 1 && !tap.long_press,
        gpui::ClickEvent::Keyboard(_) => false,
    }
}

fn visible_text(value: &str) -> String {
    // Escape non-printing and bidi-direction overrides so a checked path
    // cannot appear visually as a different name in the confirmation.
    value.chars().map(|ch| {
        if ch.is_control() || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            ch.escape_unicode().to_string()
        } else {
            ch.to_string()
        }
    }).collect()
}

pub(super) fn visible_path(path: &Path) -> String {
    visible_text(&path.to_string_lossy())
}

fn exact_size(size: u64) -> String {
    format!("{size} bytes")
}

fn form_row(label: &'static str, value: String, muted: u32) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1()
        .child(div().text_xs().text_color(rgb(muted)).child(label))
        .child(div().text_sm().whitespace_normal().child(value))
}

fn receipt_rows(receipt: &Receipt, muted: u32) -> Vec<Div> {
    vec![
        form_row("Archive", visible_path(&receipt.archive), muted),
        form_row("Member", visible_text(&receipt.member), muted),
        form_row("Size", exact_size(receipt.size), muted),
        form_row("Create at", visible_path(&receipt.output), muted),
    ]
}

#[cfg(test)]
mod tests {
    use super::is_primary_extract_activation;
    use gpui::{
        ClickEvent, MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent, TouchClickEvent,
    };

    #[test]
    fn extract_pointer_activation_must_be_a_matching_primary_pair_or_single_tap() {
        let plain = || MouseClickEvent {
            down: MouseDownEvent {
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            },
            up: MouseUpEvent {
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            },
        };
        assert!(is_primary_extract_activation(&ClickEvent::Mouse(plain())));
        // The GPUI keyboard click event is not itself a second commit route.
        assert!(!is_primary_extract_activation(&ClickEvent::default()));
        for change in [
            (|ev: &mut MouseClickEvent| ev.down.button = MouseButton::Right)
                as fn(&mut MouseClickEvent),
            |ev| ev.up.button = MouseButton::Right,
            |ev| ev.down.click_count = 2,
            |ev| ev.up.click_count = 2,
            |ev| ev.down.first_mouse = true,
            |ev| ev.down.modifiers.shift = true,
            |ev| ev.up.modifiers.control = true,
        ] {
            let mut click = plain();
            change(&mut click);
            assert!(!is_primary_extract_activation(&ClickEvent::Mouse(click)));
        }
        for (tap_count, long_press, allowed) in
            [(1, false, true), (2, false, false), (1, true, false)]
        {
            assert_eq!(
                is_primary_extract_activation(&ClickEvent::Touch(TouchClickEvent {
                    tap_count,
                    long_press,
                    ..Default::default()
                })),
                allowed
            );
        }
    }
}
