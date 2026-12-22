//! Default-off bridge for the private Browser no-XIM XKB fixture. No app route
//! selects it. A marked callback is presentation only; commits may run without
//! a fresh paint, using exact current logical offsets and a fresh shape check.
use super::*;
use crate::text_draft_buffer::ime::{CompositionToken, FocusToken, ImeOverlay};

struct Marked {
    token: CompositionToken,
    sequence: u64,
    range: Range<usize>,
}

pub(super) struct Ingress {
    overlay: ImeOverlay,
    focus: Option<FocusToken>,
    marked: Option<Marked>,
    status: &'static str,
}

impl Ingress {
    fn clear(&mut self) {
        if let Some(focus) = self.focus.take() {
            self.overlay.blur(&focus);
        }
        self.marked = None;
    }
}

impl DraftSurface {
    #[doc(hidden)]
    pub fn use_dev_committed_input(&mut self) {
        self.committed_input = Some(Ingress {
            overlay: ImeOverlay::default(),
            focus: None,
            marked: None,
            status: "Ready for native text",
        });
    }

    #[doc(hidden)]
    pub fn dev_input_status(&self) -> Option<&'static str> {
        Some(self.committed_input.as_ref()?.status)
    }

    #[doc(hidden)]
    pub fn dev_input_is_marked(&self) -> bool {
        self.committed_input
            .as_ref()
            .is_some_and(|mode| mode.marked.is_some())
    }

    #[doc(hidden)]
    pub fn dev_cancel_input(&mut self) {
        if let Some(mode) = &mut self.committed_input {
            if mode.marked.is_some() {
                mode.status = "Composition canceled";
            }
            mode.clear();
        }
    }

    #[doc(hidden)]
    pub fn dev_refuse_input(&mut self) {
        if let Some(mode) = &mut self.committed_input {
            mode.clear();
            mode.status = "Native text not supported";
        }
    }

    #[doc(hidden)]
    pub fn dev_marked_utf16(&self) -> Option<Range<usize>> {
        let mode = self.committed_input.as_ref()?;
        let projection = mode
            .overlay
            .projection(
                &self.draft,
                mode.focus.as_ref()?,
                &mode.marked.as_ref()?.token,
            )
            .ok()??;
        Some(projection.marked_utf16())
    }

    #[doc(hidden)]
    pub fn dev_mark<V: 'static>(&mut self, text: &str, window: &Window, cx: &mut Context<V>) {
        if !self.activity(window) || !self.supported_document() {
            return;
        }
        let Some(mode) = &mut self.committed_input else {
            return;
        };
        if text.is_empty() {
            mode.clear();
            mode.status = "Composition canceled";
        } else {
            let result = (|| {
                let focus = mode.focus.get_or_insert_with(|| mode.overlay.focus());
                if mode.marked.is_none() {
                    let token = mode.overlay.begin(&self.draft, focus, None).ok()?;
                    mode.marked = Some(Marked {
                        token,
                        sequence: 0,
                        range: self.draft.selection().range(),
                    });
                }
                let marked = mode.marked.as_mut()?;
                let next = marked.sequence.checked_add(1)?;
                mode.overlay
                    .update(&self.draft, focus, &marked.token, next, text, None)
                    .ok()?;
                marked.sequence = next;
                Some(())
            })();
            if result.is_some() {
                mode.status = "Composition pending";
            } else {
                mode.clear();
                mode.status = "Composition not supported";
            }
        }
        cx.notify();
    }

    #[doc(hidden)]
    pub fn dev_insert_commit<V: 'static>(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        if !self.activity(window) || !self.supported_document() {
            return;
        }
        let Some(mode) = &mut self.committed_input else {
            return;
        };
        if text.is_empty() {
            mode.clear();
            mode.status = "Composition canceled";
            cx.notify();
            return;
        }
        let range = mode
            .marked
            .as_ref()
            .map_or_else(|| self.draft.selection().range(), |m| m.range.clone());
        let body = self.draft.text();
        let before = body.get(..range.start);
        let after = body.get(range.end..);
        // Binding gives authoritative current logical byte boundaries, not
        // caller pixels. Prove the entire bounded candidate before mutation.
        let supported_candidate = text.chars().all(supported)
            && before.zip(after).is_some_and(|(before, after)| {
                range.start <= range.end
                    && (self.draft.exact_bytes().len() - range.len())
                        .checked_add(text.len())
                        .is_some_and(|size| size <= crate::text_draft_buffer::MAX_DRAFT_BYTES)
                    && {
                        let left = before.rsplit(['\r', '\n']).next().unwrap_or("");
                        let right = after.split(['\r', '\n']).next().unwrap_or("");
                        left.len() + text.len() + right.len() <= MAX_SHAPE_BYTES && {
                            let row = format!("{left}{text}{right}");
                            precise_clusters(&shape_text(&row, window), &row)
                        }
                    }
            });
        let edited = supported_candidate
            && if let Some(marked) = mode.marked.take() {
                mode.focus
                    .as_ref()
                    .zip(marked.sequence.checked_add(1))
                    .is_some_and(|(focus, next)| {
                        mode.overlay
                            .prepare_commit(&self.draft, focus, &marked.token, next, text)
                            .and_then(|ticket| mode.overlay.commit(&mut self.draft, ticket))
                            .is_ok()
                    })
            } else {
                self.draft.replace(range, text).is_ok()
            };
        mode.clear();
        mode.status = if edited {
            "Native text committed"
        } else {
            "Native text not supported"
        };
        if edited {
            self.after_edit(window, cx);
        } else {
            cx.notify();
        }
    }
}
