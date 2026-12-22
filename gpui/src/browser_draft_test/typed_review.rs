//! Ignored fixture for real draft/name typing and read-only review. Drop the
//! backend review immediately after copying its display data; this view cannot
//! consume a proposal or dispatch a filesystem operation.
use super::*;
use std::fmt::Write as _;

struct Frozen {
    name: String,
    bytes: Box<[u8]>,
}

pub(super) struct Form {
    name: Entity<FindInput>,
    review: FocusHandle,
    back: FocusHandle,
    frozen: Option<Frozen>,
    error: Option<String>,
    _name_events: Subscription,
}

impl Form {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DraftView>) -> Self {
        let name =
            cx.new(|cx| FindInput::new_bounded_labeled(String::new(), "New .txt name", 200, cx));
        let events =
            cx.subscribe_in(
                &name,
                window,
                |this, _, event: &FindEvent, window, cx| match event {
                    FindEvent::Done => this.typed_review(window, cx),
                    FindEvent::Dismiss => this.request_close(CloseIntent::Modal, window, cx),
                    FindEvent::Changed(_) => {
                        if let Some(form) = this.typed.as_mut() {
                            form.error = None;
                            cx.notify();
                        }
                    }
                    _ => {}
                },
            );
        Self {
            name,
            review: cx.focus_handle(),
            back: cx.focus_handle(),
            frozen: None,
            error: None,
            _name_events: events,
        }
    }

    pub(super) fn has_review(&self) -> bool {
        self.frozen.is_some()
    }

    pub(super) fn focus_back(&self, window: &mut Window, cx: &mut Context<DraftView>) {
        self.back.focus(window, cx);
    }

    pub(super) fn report(
        &self,
        view: &DraftView,
        panes_same: bool,
        window: &Window,
        cx: &Context<Browser>,
    ) {
        let stage = if view.pending.is_some() {
            "confirm"
        } else if self.has_review() {
            "review"
        } else {
            "edit"
        };
        let live = view.surface.draft().exact_bytes();
        let frozen = self.frozen.as_ref();
        println!(
            "TYPED_STATUS epoch={} stage={stage} dirty={} body={} name={:?} frozen={:?} exact={} focus={} panes_same={panes_same}",
            view.epoch,
            view.surface.draft().dirty(),
            hex(live),
            self.name.read(cx).submission(),
            frozen.map(|review| review.name.as_str()),
            frozen.is_some_and(|review| review.bytes.as_ref() == live),
            if self.name.read(cx).focus.is_focused(window) {
                "name"
            } else if self.review.is_focused(window) {
                "review"
            } else if self.back.is_focused(window) {
                "back"
            } else if view.surface.activity(window) {
                "editor"
            } else {
                "controls"
            },
        );
    }
}

impl DraftView {
    fn typed_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.typed.as_mut() else {
            return;
        };
        if self.closed || self.pending.is_some() || !window.is_window_active() || form.has_review()
        {
            return;
        }
        #[cfg(feature = "dev-xkb-ingress")]
        if self.surface.dev_input_is_marked() {
            return;
        }
        let draft = self.surface.draft();
        if !draft.dirty() || !self.surface.supported_document() {
            return;
        }
        let input = form.name.read(cx);
        let Some(name) = input.submission() else {
            return;
        };
        let frozen = match self.held_snapshot.review_copy(draft, name) {
            Ok(review) => {
                let display = review.proposal();
                // No retained review permit, no Save route even in this test.
                Frozen {
                    name: display.file_name().to_owned(),
                    bytes: display.exact_bytes().into(),
                }
            }
            Err(error) => {
                form.error = Some(error);
                cx.notify();
                return;
            }
        };
        assert_eq!(frozen.bytes.as_ref(), draft.exact_bytes());
        println!(
            "TYPED_REVIEW epoch={} leaf={:?} bytes={}",
            self.epoch,
            frozen.name,
            hex(&frozen.bytes)
        );
        form.frozen = Some(frozen);
        self.surface.cancel_drag();
        form.focus_back(window, cx);
        cx.notify();
    }

    pub(super) fn typed_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed
            || self.pending.is_some()
            || !window.is_window_active()
            || self
                .typed
                .as_mut()
                .and_then(|form| form.frozen.take())
                .is_none()
        {
            return;
        }
        self.surface.focus_handle().focus(window, cx);
        self.surface.request_reveal();
        println!("TYPED_BACK epoch={}", self.epoch);
        cx.notify();
    }

    pub(super) fn render_typed(&self, cx: &mut Context<Self>) -> Div {
        let form = self.typed.as_ref().unwrap();
        let mut body = div().flex_1().min_h_0().flex().flex_col().gap_2();
        if let Some(review) = form.frozen.as_ref() {
            return body
                .child(format!("Reviewed copy: {}", review.name))
                .child(format!(
                    "{} exact UTF-8 bytes. No writes.",
                    review.bytes.len()
                ))
                .child(
                    button(cx, "typed-review-back", "Back to draft")
                        .track_focus(&form.back)
                        .role(gpui::Role::Button)
                        .on_click(cx.listener(|this, _, window, cx| this.typed_back(window, cx))),
                );
        }
        let focus = [
            self.surface.focus_handle().clone(),
            form.name.read(cx).focus.clone(),
            form.review.clone(),
        ];
        #[cfg(feature = "dev-xkb-ingress")]
        let paint = self.surface.dev_input_status().map(|_| {
            super::xkb_input::register as wanderer_gpui::draft_surface::SurfacePainted<DraftView>
        });
        #[cfg(not(feature = "dev-xkb-ingress"))]
        let paint = None;
        body = body
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                if stroke.key != "tab"
                    || stroke.modifiers.alt
                    || stroke.modifiers.control
                    || stroke.modifiers.platform
                {
                    return;
                }
                if let Some(index) = focus.iter().position(|handle| handle.is_focused(window)) {
                    let step = if stroke.modifiers.shift {
                        focus.len() - 1
                    } else {
                        1
                    };
                    focus[(index + step) % focus.len()].focus(window, cx);
                    this.surface.cancel_drag();
                    cx.stop_propagation();
                }
            }))
            .child(self.surface.element(
                cx,
                |view| &mut view.surface,
                "typed-draft-editor",
                "Synthetic typed draft",
                paint,
            ))
            .child(div().child("New .txt name"))
            .child(form.name.clone())
            .child(
                button(cx, "typed-draft-review", "Review typed copy")
                    .track_focus(&form.review)
                    .role(gpui::Role::Button)
                    .on_click(cx.listener(|this, _, window, cx| this.typed_review(window, cx))),
            );
        #[cfg(feature = "dev-xkb-ingress")]
        if let Some(status) = self.surface.dev_input_status() {
            body = body.child(div().id("draft-native-ingress-state").child(status));
        }
        if let Some(error) = &form.error {
            body = body.child(
                div()
                    .id("typed-review-error")
                    .role(gpui::Role::Alert)
                    .child(error.clone()),
            );
        }
        body
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut result = String::new();
    for byte in bytes {
        write!(&mut result, "{byte:02x}").unwrap();
    }
    result
}
