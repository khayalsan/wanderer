//! A bounded single-worker size scan tied to a continuous checked selection.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use wanderer_gpui::{
    folder_usage::{self, Total},
    panes::EditPathOrigin,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    origin: EditPathOrigin,
    path: PathBuf,
}

struct Selection<T> {
    scope: Option<T>,
    epoch: u64,
    attempted: bool,
}

impl<T> Default for Selection<T> {
    fn default() -> Self {
        Self {
            scope: None,
            epoch: 0,
            attempted: false,
        }
    }
}

impl<T: PartialEq> Selection<T> {
    fn observe(&mut self, scope: Option<T>) -> bool {
        if self.scope == scope {
            return false;
        }
        self.scope = scope;
        self.epoch = self
            .epoch
            .checked_add(1)
            .expect("folder size selection generation");
        self.attempted = false;
        true
    }

    fn should_start(&self, automatic: bool, details_visible: bool, busy: bool) -> bool {
        automatic && details_visible && !busy && self.scope.is_some() && !self.attempted
    }

    fn current(&self, epoch: u64, scope: Option<&T>) -> bool {
        self.epoch == epoch && self.scope.as_ref() == scope
    }
}

struct Running {
    epoch: u64,
    automatic: bool,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct FolderUsage {
    selection: Selection<Scope>,
    running: Option<Running>,
    done: Option<Result<Total, String>>,
}

impl Drop for FolderUsage {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl FolderUsage {
    fn cancel(&self) {
        if let Some(job) = &self.running {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    fn observe(&mut self, scope: Option<Scope>) {
        if self.selection.observe(scope) {
            self.cancel();
            self.done = None;
        }
    }
}

fn size_label(value: Total) -> String {
    let size = u64::try_from(value.bytes).map_or_else(
        |_| format!("{} B", value.bytes),
        |bytes| file_size(Some(bytes)),
    );
    if value.complete() {
        size
    } else {
        format!("{size} · Partial")
    }
}

impl Browser {
    fn folder_usage_scope(&self) -> Option<Scope> {
        let origin = self.state.edit_path_origin()?;
        let tab = self.state.active().tab();
        let target = tab.chosen.as_ref()?;
        tab.visible_rows()
            .find(|row| row.kind == Kind::Folder && &row.path == target)?;
        Some(Scope {
            origin,
            path: target.clone(),
        })
    }

    pub(super) fn sync_folder_usage(&mut self, details_visible: bool, cx: &mut Context<Self>) {
        let scope = self.folder_usage_scope();
        self.folder_usage.observe(scope);
        let automatic = self.settings.automatic_folder_sizes();
        if self
            .folder_usage
            .running
            .as_ref()
            .is_some_and(|job| job.automatic && (!automatic || !details_visible))
        {
            self.folder_usage.cancel();
        }
        if self.folder_usage.selection.should_start(
            automatic,
            details_visible,
            self.folder_usage.running.is_some(),
        ) {
            self.measure_folder_usage(true, cx);
        }
    }

    fn start_folder_usage(&mut self, cx: &mut Context<Self>) {
        if self.settings.automatic_folder_sizes() {
            return; // The automatic view never retries silently or via old controls.
        }
        let scope = self.folder_usage_scope();
        self.folder_usage.observe(scope);
        if self.measure_folder_usage(false, cx) {
            cx.notify();
        }
    }

    fn measure_folder_usage(&mut self, automatic: bool, cx: &mut Context<Self>) -> bool {
        if self.folder_usage.running.is_some() {
            return false;
        }
        let Some(scope) = self.folder_usage.selection.scope.clone() else {
            return false;
        };
        let epoch = self.folder_usage.selection.epoch;
        self.folder_usage.selection.attempted = true;
        let file = scope.path.clone();
        let token = Arc::new(AtomicBool::new(false));
        self.folder_usage.done = None;
        self.folder_usage.running = Some(Running {
            epoch,
            automatic,
            cancelled: token.clone(),
        });
        let worker = token.clone();
        let job = cx.background_executor().spawn(async move {
            if automatic {
                folder_usage::measure_selected(&file, &worker)
            } else {
                folder_usage::measure(&file, &worker)
            }
        });
        cx.spawn(async move |browser, cx| {
            let result = job.await;
            let _ = browser.update(cx, |this, cx| {
                if this
                    .folder_usage
                    .running
                    .as_ref()
                    .is_none_or(|job| !Arc::ptr_eq(&job.cancelled, &token))
                {
                    return;
                }
                this.folder_usage.running = None;
                if this.folder_usage.selection.current(epoch, Some(&scope))
                    && this.folder_usage_scope().as_ref() == Some(&scope)
                {
                    let result = if token.load(Ordering::Relaxed) {
                        Err("Calculation stopped".into())
                    } else {
                        result
                    };
                    this.folder_usage.done = Some(result);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    pub(super) fn folder_usage_control(&self, cx: &Context<Self>) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let automatic = self.settings.automatic_folder_sizes();
        let scope = self.folder_usage.selection.scope.as_ref();
        let waiting = self.folder_usage.running.as_ref();
        let result = self.folder_usage.done.as_ref().filter(|_| scope.is_some());
        let busy_here = waiting.is_some_and(|job| job.epoch == self.folder_usage.selection.epoch);
        let stopped = waiting.is_some_and(|job| job.cancelled.load(Ordering::Relaxed));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when_some(result, |view, result| {
                view.child(match result {
                    Ok(value) => {
                        let detail = if value.limited {
                            Some("Calculation limit reached")
                        } else if value.skipped > 0 {
                            Some("Some items were skipped")
                        } else {
                            None
                        };
                        div()
                            .child(size_label(*value))
                            .when_some(detail, |label, detail| {
                                label.child(
                                    div().text_xs().text_color(rgb(palette.muted)).child(detail),
                                )
                            })
                    }
                    Err(error) => div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child(error.clone()),
                })
            })
            .when(!automatic && waiting.is_none() && scope.is_some(), |view| {
                view.child(
                    button(
                        cx,
                        "folder-size",
                        if result.is_some() {
                            "Recalculate"
                        } else {
                            "Calculate size"
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.start_folder_usage(cx))),
                )
            })
            .when(busy_here && !stopped, |view| {
                view.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child("Calculating size…"),
                )
                .child(
                    button(cx, "cancel-folder-size", "Stop").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.folder_usage.cancel();
                            cx.notify();
                        },
                    )),
                )
            })
            .when(waiting.is_some() && (stopped || !busy_here), |view| {
                view.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child("Stopping calculation…"),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Selection;

    #[test]
    fn automatic_attempt_is_not_repeated_by_stop_error_show_or_mode_change() {
        let mut selected = Selection::default();
        assert!(!selected.should_start(true, true, false));
        assert!(selected.observe(Some("left folder:revision 1")));
        assert!(!selected.should_start(false, true, false));
        assert!(!selected.should_start(true, false, false));
        assert!(!selected.should_start(true, true, true));
        assert!(selected.should_start(true, true, false));
        selected.attempted = true;
        assert!(!selected.observe(Some("left folder:revision 1")));
        assert!(!selected.should_start(true, true, false));
        assert!(!selected.should_start(false, false, false));
        assert!(!selected.should_start(true, true, false));
        assert!(selected.observe(Some("left folder:revision 2")));
        assert!(selected.should_start(true, true, false));
    }

    #[test]
    fn late_completion_does_not_reappear_after_switch_away_and_back() {
        let mut selected = Selection::default();
        selected.observe(Some("left folder"));
        let old = selected.epoch;
        selected.attempted = true;
        selected.observe(Some("right folder"));
        assert!(!selected.current(old, Some(&"left folder")));
        assert!(!selected.should_start(true, true, true)); // old worker drains first
        selected.observe(Some("left folder"));
        assert!(!selected.current(old, Some(&"left folder")));
        assert!(selected.should_start(true, true, false));
        selected.observe(None);
        assert!(!selected.should_start(true, true, false));
    }
}
