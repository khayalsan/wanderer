//! A single explicit, cancellable folder size scan tied to the visible selection.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use wanderer_gpui::folder_usage::{self, Total};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    lifetime: u64,
    pane: PaneId,
    tab: u64,
    path: PathBuf,
}

struct Running {
    scope: Scope,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct FolderUsage {
    running: Option<Running>,
    done: Option<(Scope, Result<Total, String>)>,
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
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        let target = tab.chosen.as_ref().filter(|_| !tab.pending)?;
        tab.visible_rows()
            .find(|row| row.kind == Kind::Folder && &row.path == target)?;
        Some(Scope {
            lifetime: self.state.lifetime(),
            pane,
            tab: tab.id,
            path: target.clone(),
        })
    }

    pub(super) fn sync_folder_usage(&mut self) {
        if self.folder_usage.running.is_none() && self.folder_usage.done.is_none() {
            return;
        }
        let scope = self.folder_usage_scope();
        if self
            .folder_usage
            .running
            .as_ref()
            .is_some_and(|job| Some(&job.scope) != scope.as_ref())
        {
            self.folder_usage.cancel();
        }
        if self
            .folder_usage
            .done
            .as_ref()
            .is_some_and(|(old, _)| Some(old) != scope.as_ref())
        {
            self.folder_usage.done = None;
        }
    }

    fn start_folder_usage(&mut self, cx: &mut Context<Self>) {
        if self.folder_usage.running.is_some() {
            return;
        }
        let Some(scope) = self.folder_usage_scope() else {
            return;
        };
        let file = scope.path.clone();
        let token = Arc::new(AtomicBool::new(false));
        self.folder_usage.done = None;
        self.folder_usage.running = Some(Running {
            scope: scope.clone(),
            cancelled: token.clone(),
        });
        let worker = token.clone();
        let job = cx
            .background_executor()
            .spawn(async move { folder_usage::measure(&file, &worker) });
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
                if this.folder_usage_scope().as_ref() == Some(&scope) {
                    let result = if token.load(Ordering::Relaxed) {
                        Err("Calculation stopped".into())
                    } else {
                        result
                    };
                    this.folder_usage.done = Some((scope, result));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn folder_usage_control(&self, cx: &Context<Self>) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let scope = self.folder_usage_scope();
        let waiting = self.folder_usage.running.as_ref();
        let result = self
            .folder_usage
            .done
            .as_ref()
            .filter(|(owner, _)| Some(owner) == scope.as_ref());
        let busy_here = waiting.is_some_and(|job| Some(&job.scope) == scope.as_ref());
        let stopped = waiting.is_some_and(|job| job.cancelled.load(Ordering::Relaxed));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when_some(result, |view, (_, result)| {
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
            .when(waiting.is_none(), |view| {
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
