//! One explicit selected-photo preview in Details. This never thumbnails rows
//! or queues work when the user browses or selects a file.
use super::*;
use gpui::{Corners, Image, ImageFormat, ObjectFit, RenderImage, Role};
use std::sync::atomic::{AtomicBool, Ordering};
use wanderer_gpui::{panes::OrdinarySelectionOrigin, quick_preview::details_photo};

#[derive(Clone, Debug, Eq, PartialEq)]
struct Owner {
    origin: OrdinarySelectionOrigin,
    row: Row,
}

enum View {
    Idle,
    Loading,
    Failed(String),
    Ready(Arc<RenderImage>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Show,
    Clear,
}

pub(super) struct DetailsPhoto {
    focus: FocusHandle,
    owner: Option<Owner>,
    epoch: u64,
    running: Option<Arc<AtomicBool>>,
    view: View,
}

impl DetailsPhoto {
    pub(super) fn new(cx: &mut Context<Browser>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            owner: None,
            epoch: 0,
            running: None,
            view: View::Idle,
        }
    }

    fn cancel(&self) {
        if let Some(running) = &self.running {
            running.store(true, Ordering::Relaxed);
        }
    }

    fn reset(&mut self, window: &mut Window) {
        self.cancel();
        self.epoch = self.epoch.checked_add(1).expect("photo epochs exhausted");
        if let View::Ready(frame) = std::mem::replace(&mut self.view, View::Idle) {
            // The frame has its own ID; no Quick Preview or asset-cache frame
            // shares it. GPUI safely reaps it after its last painted frame.
            let _ = window.drop_image(frame);
        }
    }

    fn action(&self) -> Option<Action> {
        match self.view {
            View::Loading | View::Ready(_) => Some(Action::Clear),
            View::Idle | View::Failed(_) if self.running.is_none() => Some(Action::Show),
            _ => None,
        }
    }
}

impl Drop for DetailsPhoto {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Browser {
    fn details_photo_owner(&self, details_visible: bool) -> Option<Owner> {
        if !details_visible || self.workspace_modal_open() {
            return None;
        }
        let (origin, row) = self.state.ordinary_selection_origin()?;
        details_photo::candidate(row).then(|| Owner {
            origin,
            row: row.clone(),
        })
    }

    fn details_photo_live(&self, window: &Window) -> Option<Owner> {
        self.details_photo_owner(self.details_dock_rendered(&self.file_frame(window)))
    }

    pub(super) fn sync_details_photo(
        &mut self,
        details_visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.details_photo_owner(details_visible);
        if owner != self.details_photo.owner {
            self.details_photo.reset(window);
            if !self.workspace_modal_open() && self.details_photo.focus.is_focused(window) {
                self.focus.focus(window, cx);
            }
            self.details_photo.owner = owner;
        }
    }

    fn update_details_photo(
        &mut self,
        owner: &Owner,
        presented_epoch: u64,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.details_photo.epoch != presented_epoch
            || self.details_photo.owner.as_ref() != Some(owner)
            || self.details_photo_live(window).as_ref() != Some(owner)
            || self.details_photo.action() != Some(action)
        {
            return;
        }
        self.details_photo.reset(window);
        if action == Action::Clear {
            if self.details_photo.running.is_some() && self.details_photo.focus.is_focused(window) {
                self.focus.focus(window, cx);
            }
            cx.notify();
            return;
        }
        let epoch = self.details_photo.epoch;
        let token = Arc::new(AtomicBool::new(false));
        self.details_photo.running = Some(token.clone());
        self.details_photo.view = View::Loading;
        let worker_token = token.clone();
        let owner = owner.clone();
        let row = owner.row.clone();
        let renderer = cx.svg_renderer();
        let worker = cx.background_executor().spawn(async move {
            details_photo::load(&row, &worker_token, |bytes, png| {
                let format = if png {
                    ImageFormat::Png
                } else {
                    ImageFormat::Jpeg
                };
                Image::from_bytes(format, bytes)
                    .to_image_data(renderer)
                    .map_err(|_| "This photo could not be decoded.".into())
            })
        });
        cx.spawn_in(window, async move |browser, cx| {
            let result = worker.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                if !this
                    .details_photo
                    .running
                    .as_ref()
                    .is_some_and(|live| Arc::ptr_eq(live, &token))
                {
                    return;
                }
                this.details_photo.running = None;
                if this.details_photo.epoch == epoch
                    && !token.load(Ordering::Relaxed)
                    && this.details_photo.owner.as_ref() == Some(&owner)
                    && this.details_photo_live(window).as_ref() == Some(&owner)
                {
                    this.details_photo.view = match result {
                        Ok(frame) => View::Ready(frame),
                        Err(error) => View::Failed(error),
                    };
                } else if this.details_photo.epoch == epoch {
                    // Geometry/visibility or selection changed before the
                    // next render could observe it. Never accept old pixels.
                    this.details_photo.reset(window);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn focus_details_photo_action(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.details_photo.action().is_none()
            || self.details_photo.owner.is_none()
            || self.details_photo_live(window) != self.details_photo.owner
        {
            return false;
        }
        self.details_photo.focus.focus(window, cx);
        true
    }

    pub(super) fn details_photo_control(&self, cx: &Context<Self>) -> Option<Div> {
        let photo = &self.details_photo;
        let owner = photo.owner.as_ref()?;
        let palette = workspace_palette::get(cx);
        let mut control = div().flex().flex_col().gap_1().flex_shrink_0();
        match &photo.view {
            View::Loading => {
                control = control.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child("Loading photo…"),
                );
            }
            View::Failed(error) => {
                control = control.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child(error.clone()),
                );
            }
            View::Ready(frame) => {
                let frame = frame.clone();
                control = control.child(
                    div()
                        .id("details-photo-tile")
                        .role(Role::Image)
                        .aria_label("Selected photo preview")
                        .relative()
                        .w_full()
                        // Match the 1.5 inspector image tile as the Details
                        // dock changes width, while keeping a bounded height.
                        .aspect_ratio(16. / 9.)
                        .min_h(px(112.))
                        .max_h(px(220.))
                        .overflow_hidden()
                        .rounded_xl()
                        .bg(rgb(palette.preview))
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, (), window, _| {
                                    if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                                        let target =
                                            ObjectFit::Contain.get_bounds(bounds, frame.size(0));
                                        let _ = window.paint_image(
                                            bounds,
                                            target,
                                            Corners::all(px(0.)),
                                            frame,
                                            0,
                                            false,
                                        );
                                    }
                                },
                            )
                            .absolute()
                            .inset_2(),
                        ),
                );
            }
            View::Idle => {}
        }
        let Some(action) = photo.action() else {
            return Some(
                control.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child("Finishing previous preview…"),
                ),
            );
        };
        let title = match (&photo.view, action) {
            (View::Loading, Action::Clear) => "Cancel photo preview",
            (_, Action::Clear) => "Hide photo preview",
            (_, Action::Show) => "Show photo preview",
        };
        let epoch = photo.epoch;
        let focus = photo.focus.clone();
        let owner = owner.clone();
        Some(
            control.child(
                button(cx, "details-photo-action", title)
                    .role(Role::Button)
                    .aria_label(title)
                    .track_focus(&focus)
                    .key_context("DetailsPhotoControl")
                    .rounded(px(8.))
                    .bg(rgb(palette.control))
                    .border_1()
                    .border_color(rgb(palette.control_border))
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .focus_visible(|style| style.bg(rgb(palette.control_hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.update_details_photo(&owner, epoch, action, window, cx);
                    }))
                    .on_key_down(cx.listener(
                        move |this, event: &gpui::KeyDownEvent, window, cx| {
                            let key = &event.keystroke;
                            if focus.is_focused(window)
                                && !key.modifiers.control
                                && !key.modifiers.alt
                                && !key.modifiers.platform
                                && !key.modifiers.function
                                && matches!(key.key.as_str(), "tab" | "escape")
                            {
                                cx.stop_propagation();
                                if !event.is_held {
                                    this.focus.focus(window, cx);
                                    cx.notify();
                                }
                                return;
                            }
                        },
                    )),
            ),
        )
    }
}
