//! A finite, ignored Browser copy witness. Only its own pointer-confirmed
//! synthetic proposal can become a job; F11 merely releases the test latch.
use super::*;
use gpui::{ClickEvent, MouseButton};
use wanderer_gpui::{
    checked_text_draft::{ReviewedTextCopy, SaveAsOutcome, TextCopyProposal},
    text_draft_buffer::{Motion, exit::DraftVersion},
};

pub(super) const LEAF: &str = "Synthetic reviewed copy.txt";
const SUFFIX: &str = "\rAdded β\tkept\r\n";
const EDITED: &[u8] =
    b"\xef\xbb\xbfSynthetic draft\r\nAnother line\nLast line\rAdded \xce\xb2\tkept\r\n";

pub(super) struct Requested {
    epoch: u64,
    serial: u64,
}

impl EventEmitter<Requested> for DraftView {}

struct Review {
    serial: u64,
    reviewed: ReviewedTextCopy,
}

struct Ticket {
    serial: u64,
    version: DraftVersion,
}

struct Job {
    ticket: Ticket,
    proposal: TextCopyProposal,
}

#[derive(Default)]
enum State {
    #[default]
    Edit,
    Admitted(Job),
    Running(Ticket),
    Verified(DraftVersion),
    Refused,
    Uncertain,
}

#[derive(Default)]
pub(super) struct Mode {
    next: u64,
    review: Option<Review>,
    state: State,
}

impl Mode {
    pub(super) fn status(&self) -> CopyStatus {
        match &self.state {
            State::Edit | State::Refused => CopyStatus::Idle,
            State::Admitted(_) | State::Running(_) => CopyStatus::Saving,
            State::Verified(version) => CopyStatus::Verified(version.clone()),
            State::Uncertain => CopyStatus::Uncertain,
        }
    }

    fn label(&self) -> &'static str {
        if self.review.is_some() {
            return "review";
        }
        match self.state {
            State::Edit => "edit",
            State::Admitted(_) => "admitted",
            State::Running(_) => "running",
            State::Verified(_) => "verified",
            State::Refused => "refused",
            State::Uncertain => "uncertain",
        }
    }

    pub(super) fn report(&self, view: &DraftView) {
        println!(
            "COPY_STATUS epoch={} state={} dirty={} exact={}",
            view.epoch,
            self.label(),
            view.surface.draft().dirty(),
            view.surface.draft().exact_bytes() == EDITED,
        );
    }

    pub(super) fn cancel_review(&mut self) -> bool {
        self.review.take().is_some()
    }
}

// The generic GPUI click may pair a primary press with another button's
// logical release on X11. Only a matching, single, unmodified primary pair
// is acceptable; keyboard activation is deliberately unimplemented here.
fn single_left(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Mouse(m)
        if m.down.button == MouseButton::Left
            && m.up.button == MouseButton::Left
            && m.down.click_count == 1 && m.up.click_count == 1
            && !m.down.first_mouse
            && !m.down.modifiers.modified() && !m.up.modifiers.modified())
}

impl DraftView {
    fn copy_insert(&mut self, revision: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(copy) = &self.copy else { return };
        if self.closed
            || self.pending.is_some()
            || !window.is_window_active()
            || !self.controls.is_focused(window)
            || !matches!(copy.state, State::Edit | State::Refused)
            || copy.review.as_ref().map(|review| review.serial) != revision
        {
            return;
        }
        let mut draft = TextDraft::from_bytes(self.held_snapshot.text().as_bytes()).unwrap();
        draft.move_caret(Motion::DocumentEnd, false);
        draft.insert(SUFFIX).unwrap();
        assert_eq!(draft.exact_bytes(), EDITED);
        self.surface = DraftSurface::new(draft, self.surface.focus_handle().clone());
        if let Some(serial) = revision {
            println!(
                "COPY_REVISION_REPLACED epoch={} serial={serial} exact=true",
                self.epoch
            );
        } else {
            println!("COPY_EDITED epoch={} exact=true", self.epoch);
        }
        cx.notify();
    }

    fn copy_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(copy) = &mut self.copy else { return };
        if self.closed
            || self.pending.is_some()
            || !window.is_window_active()
            || !self.controls.is_focused(window)
            || copy.review.is_some()
            || !matches!(copy.state, State::Edit | State::Refused)
            || self.surface.draft().exact_bytes() != EDITED
        {
            return;
        }
        let Some(serial) = copy.next.checked_add(1) else {
            return;
        };
        let Ok(reviewed) = self.held_snapshot.review_copy(self.surface.draft(), LEAF) else {
            return;
        };
        assert_eq!(reviewed.proposal().file_name(), LEAF);
        assert_eq!(reviewed.proposal().exact_bytes(), EDITED);
        copy.next = serial;
        copy.review = Some(Review { serial, reviewed });
        println!(
            "COPY_REVIEW epoch={} serial={serial} exact=true",
            self.epoch
        );
        cx.notify();
    }

    fn copy_back(&mut self, serial: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(copy) = &mut self.copy else { return };
        if !self.closed
            && self.pending.is_none()
            && window.is_window_active()
            && self.controls.is_focused(window)
            && copy
                .review
                .as_ref()
                .is_some_and(|review| review.serial == serial)
            && copy.cancel_review()
        {
            println!("COPY_BACK epoch={} serial={serial}", self.epoch);
            cx.notify();
        }
    }

    fn copy_admit(&mut self, event: &Requested, window: &Window, cx: &mut Context<Self>) {
        let Some(copy) = &mut self.copy else { return };
        if self.closed
            || self.pending.is_some()
            || self.epoch != event.epoch
            || !window.is_window_active()
            || !self.controls.is_focused(window)
            || !matches!(copy.state, State::Edit | State::Refused)
            || !copy
                .review
                .as_ref()
                .is_some_and(|review| review.serial == event.serial)
        {
            return;
        }
        let Some(Review { serial, reviewed }) = copy.review.take() else {
            return;
        };
        let live_draft = self.surface.draft();
        let Some(proposal) = reviewed.take_if_current(&self.held_snapshot, live_draft, LEAF) else {
            copy.state = State::Refused;
            println!(
                "COPY_REVIEW_REJECTED epoch={} serial={serial} changed_revision=true",
                self.epoch
            );
            cx.notify();
            return;
        };
        assert_eq!(proposal.exact_bytes(), EDITED);
        copy.state = State::Admitted(Job {
            ticket: Ticket {
                serial,
                version: DraftVersion::capture(self.epoch, live_draft),
            },
            proposal,
        });
        println!(
            "COPY_ADMITTED epoch={} serial={serial} latched=true",
            self.epoch
        );
        cx.notify();
    }

    fn copy_release(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(u64, TextCopyProposal)> {
        let copy = self.copy.as_mut()?;
        if self.closed
            || self.pending.is_some()
            || !window.is_window_active()
            || !self.controls.is_focused(window)
            || !matches!(copy.state, State::Admitted(_))
        {
            return None;
        }
        let State::Admitted(job) = std::mem::take(&mut copy.state) else {
            unreachable!("admitted state was just checked")
        };
        let serial = job.ticket.serial;
        copy.state = State::Running(job.ticket);
        println!("COPY_DISPATCH epoch={} serial={serial}", self.epoch);
        cx.notify();
        Some((serial, job.proposal))
    }

    fn copy_finish(
        &mut self,
        serial: u64,
        result: Result<SaveAsOutcome, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(copy) = &mut self.copy else { return };
        if self.closed
            || self.pending.is_some()
            || !matches!(&copy.state, State::Running(ticket) if ticket.serial == serial)
        {
            return;
        }
        let State::Running(ticket) = std::mem::take(&mut copy.state) else {
            unreachable!("running ticket was just checked")
        };
        match result {
            Ok(SaveAsOutcome::Created(path)) => {
                assert_eq!(path, self.held_snapshot.source().with_file_name(LEAF));
                copy.state = State::Verified(ticket.version);
                println!(
                    "COPY_RESULT epoch={} serial={serial} outcome=verified",
                    self.epoch
                );
            }
            Ok(SaveAsOutcome::CreatedNeedsVerification) => {
                copy.state = State::Uncertain;
                println!(
                    "COPY_RESULT epoch={} serial={serial} outcome=uncertain",
                    self.epoch
                );
            }
            Err(reason) => {
                copy.state = State::Refused;
                // Fixture uses only a checked synthetic path. Avoid logging
                // anything arbitrary that might come from a filesystem error.
                let category = if reason == "A file or folder with that name already exists." {
                    "collision"
                } else if reason
                    == "The source file or its folder changed. Reopen it to start a new draft."
                {
                    "stale"
                } else {
                    "other"
                };
                println!(
                    "COPY_RESULT epoch={} serial={serial} outcome=refused reason={category}",
                    self.epoch
                );
            }
        }
        cx.notify();
    }

    pub(super) fn render_copy(&self, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap_3();
        let Some(copy) = &self.copy else { return body };
        if let Some(review) = &copy.review {
            let (epoch, serial) = (self.epoch, review.serial);
            return body
                .child(LEAF)
                .child("Fixed UTF-8 payload; source stays unchanged.")
                .child(
                    div()
                        .flex()
                        .gap_4()
                        .child(button(cx, "native-copy-back", "Back to draft").on_click(
                            cx.listener(move |view, e, window, cx| {
                                if single_left(e) {
                                    view.copy_back(serial, window, cx);
                                }
                            }),
                        ))
                        .child(button(cx, "native-copy-create", "Create Copy").on_click(
                            cx.listener(move |view, e, window, cx| {
                                if single_left(e)
                                    && window.is_window_active()
                                    && view.controls.is_focused(window)
                                    && !view.closed
                                {
                                    cx.emit(Requested { epoch, serial });
                                }
                            }),
                        ))
                        .child(
                            button(cx, "native-copy-revise", "Replace draft revision").on_click(
                                cx.listener(move |view, e, window, cx| {
                                    if single_left(e) {
                                        view.copy_insert(Some(serial), window, cx);
                                    }
                                }),
                            ),
                        ),
                );
        }
        if matches!(copy.state, State::Edit | State::Refused) {
            let label = if matches!(copy.state, State::Refused) {
                "Copy not created"
            } else {
                "Fixed fixture document"
            };
            body =
                body.child(label).child(
                    div()
                        .flex()
                        .gap_4()
                        .child(
                            button(cx, "native-copy-edit", "Insert fixture text").on_click(
                                cx.listener(|view, e, window, cx| {
                                    if single_left(e) {
                                        view.copy_insert(None, window, cx);
                                    }
                                }),
                            ),
                        )
                        .child(button(cx, "native-copy-review", "Review copy").on_click(
                            cx.listener(|view, e, window, cx| {
                                if single_left(e) {
                                    view.copy_review(window, cx);
                                }
                            }),
                        )),
                );
        } else {
            body = body.child(match copy.state {
                State::Admitted(_) | State::Running(_) => "Creating copy…",
                State::Verified(_) => "Copy verified",
                State::Uncertain => "Copy may exist. Verify it before trying again.",
                _ => unreachable!(),
            });
        }
        body
    }
}

impl Browser {
    pub(super) fn draft_copy_requested(
        &self,
        child: &Entity<DraftView>,
        event: &Requested,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self
            .native_draft
            .as_ref()
            .and_then(|fixture| fixture.installed.as_ref())
        else {
            return;
        };
        if &active.view == child
            && active.request.epoch == event.epoch
            && active.request.still_current(self)
            && window.is_window_active()
        {
            child.update(cx, |view, cx| view.copy_admit(event, window, cx));
        }
    }

    pub(super) fn draft_copy_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self
            .native_draft
            .as_ref()
            .and_then(|fixture| fixture.installed.as_ref())
            .filter(|active| active.request.still_current(self))
        else {
            return;
        };
        let (epoch, child) = (active.request.epoch, active.view.clone());
        let Some((serial, proposal)) = child.update(cx, |view, cx| view.copy_release(window, cx))
        else {
            return;
        };
        let child = child.downgrade();
        let job = cx
            .background_executor()
            .spawn(async move { proposal.publish() });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, _, cx| {
                let Some(child) = child.upgrade() else { return };
                if this
                    .native_draft
                    .as_ref()
                    .and_then(|fixture| fixture.installed.as_ref())
                    .is_some_and(|active| {
                        active.view == child
                            && active.request.epoch == epoch
                            && active.request.still_current(this)
                    })
                {
                    child.update(cx, |view, cx| view.copy_finish(serial, result, cx));
                }
            });
        })
        .detach();
    }
}
