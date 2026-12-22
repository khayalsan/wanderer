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
#[cfg(target_os = "linux")]
use wanderer_gpui::{
    folder_usage::{ChildMeasurement, GroupFailure, GroupMeasurement},
    measured_order::{Observation, Outcome},
    pane_sizes::{Plan, Rejected},
    panes::{PaneTypesOrigin, PreparedPaneMeasuredOrder},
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

enum Owner {
    Details {
        epoch: u64,
        automatic: bool,
    },
    #[cfg(target_os = "linux")]
    Pane(PaneTypesOrigin),
}

struct Running {
    owner: Owner,
    cancelled: Arc<AtomicBool>,
}

/// Shared by manual pane sizes and Details. Stopping is cooperative; only
/// the exact worker's completion can release this admission slot.
#[derive(Default)]
struct Slot(Option<Running>);

impl Slot {
    fn current(&self) -> Option<&Running> {
        self.0.as_ref()
    }

    fn begin(&mut self, owner: Owner) -> Option<Arc<AtomicBool>> {
        if self.0.is_some() {
            return None;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.0 = Some(Running {
            owner,
            cancelled: cancelled.clone(),
        });
        Some(cancelled)
    }

    fn cancel_if(&self, check: impl FnOnce(&Running) -> bool) {
        if let Some(job) = self.current().filter(|job| check(job)) {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    fn finish(&mut self, token: &Arc<AtomicBool>) -> Option<Owner> {
        if self
            .current()
            .is_some_and(|job| Arc::ptr_eq(&job.cancelled, token))
        {
            self.0.take().map(|job| job.owner)
        } else {
            None
        }
    }
}

#[cfg(target_os = "linux")]
struct PaneDone {
    origin: PaneTypesOrigin,
    notice: Option<&'static str>,
    report: Option<Rc<CompletedPaneSizes>>,
    order_applied: bool,
}

#[cfg(target_os = "linux")]
struct CompletedPaneSizes {
    // The worker's exact dispatched plan, not a fresh projection reconstructed at menu opening.
    plan: Plan,
    report: GroupMeasurement,
}

#[cfg(target_os = "linux")]
pub(super) struct ReportedSort {
    report: Rc<CompletedPaneSizes>,
    prepared: PreparedPaneMeasuredOrder,
}

#[cfg(target_os = "linux")]
impl PaneDone {
    fn propose_order(&self, state: &Panes) -> Option<ReportedSort> {
        if self.order_applied
            || self.notice.is_some()
            || !state.is_folder_types_current(&self.origin)
        {
            return None;
        }
        let report = self.report.as_ref()?;
        if report.report.children.len() != report.plan.child_hints().len() {
            return None;
        }
        let observations = report
            .report
            .children
            .iter()
            .map(|(child, value)| Observation {
                child,
                outcome: match *value {
                    ChildMeasurement::Measured { bytes, partial } if partial.complete() => {
                        Outcome::Complete(bytes)
                    }
                    ChildMeasurement::Measured { .. } => Outcome::Partial,
                    ChildMeasurement::Unavailable(_) => Outcome::Unavailable,
                    ChildMeasurement::NotAttempted(_) => Outcome::NotAttempted,
                },
            })
            .collect::<Vec<_>>();
        if !observations
            .iter()
            .any(|row| matches!(row.outcome, Outcome::Complete(_)))
        {
            return None;
        }
        let prepared = state
            .prepare_pane_measured_order(&self.origin, &report.plan, &observations)
            .ok()?;
        Some(ReportedSort {
            report: Rc::clone(report),
            prepared,
        })
    }

    // Only called after a separately proven, synchronous release. Never call from a measurement
    // worker, a render, or a deferred callback. The proposal supplies no pointer or key authority.
    fn commit_order_after_input_gate(
        &mut self,
        state: &mut Panes,
        order: ReportedSort,
    ) -> Option<bool> {
        if self.order_applied
            || self.notice.is_some()
            || !self
                .report
                .as_ref()
                .is_some_and(|report| Rc::ptr_eq(report, &order.report))
            || !state.is_folder_types_current(&self.origin)
        {
            return None;
        }
        let commit = state.commit_pane_measured_order(order.prepared).ok()?;
        self.origin = commit.origin;
        self.order_applied = true;
        Some(commit.changed)
    }
}

#[derive(Default)]
pub(super) struct FolderUsage {
    selection: Selection<Scope>,
    slot: Slot,
    done: Option<Result<Total, String>>,
    #[cfg(target_os = "linux")]
    pane_done: Option<PaneDone>,
}

impl Drop for FolderUsage {
    fn drop(&mut self) {
        self.slot.cancel_if(|_| true);
    }
}

impl FolderUsage {
    fn cancel_details(&self) {
        self.slot
            .cancel_if(|job| matches!(job.owner, Owner::Details { .. }));
    }

    fn observe(&mut self, scope: Option<Scope>) {
        if self.selection.observe(scope) {
            self.cancel_details();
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
        let target = &tab
            .actionable_single()
            .filter(|row| row.kind == Kind::Folder)?
            .path;
        Some(Scope {
            origin,
            path: target.clone(),
        })
    }

    pub(super) fn sync_folder_usage(&mut self, details_visible: bool, cx: &mut Context<Self>) {
        let scope = self.folder_usage_scope();
        self.folder_usage.observe(scope);
        let automatic = self.settings.automatic_folder_sizes();
        self.folder_usage.slot.cancel_if(|job| {
            matches!(
                job.owner,
                Owner::Details {
                    automatic: true,
                    ..
                }
            ) && (!automatic || !details_visible)
        });
        #[cfg(target_os = "linux")]
        self.sync_pane_sizes(automatic);
        if self.folder_usage.selection.should_start(
            automatic,
            details_visible,
            self.folder_usage.slot.current().is_some(),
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
        let Some(scope) = self.folder_usage.selection.scope.clone() else {
            return false;
        };
        let epoch = self.folder_usage.selection.epoch;
        let Some(token) = self
            .folder_usage
            .slot
            .begin(Owner::Details { epoch, automatic })
        else {
            return false;
        };
        self.folder_usage.selection.attempted = true;
        let file = scope.path.clone();
        self.folder_usage.done = None;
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
                let Some(Owner::Details { .. }) = this.folder_usage.slot.finish(&token) else {
                    return;
                };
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
        let waiting = self
            .folder_usage
            .slot
            .current()
            .and_then(|job| match job.owner {
                Owner::Details { epoch, .. } => Some((job, epoch)),
                #[cfg(target_os = "linux")]
                Owner::Pane(_) => None,
            });
        let result = self.folder_usage.done.as_ref().filter(|_| scope.is_some());
        let busy_here =
            waiting.is_some_and(|(_, epoch)| epoch == self.folder_usage.selection.epoch);
        let stopped = waiting.is_some_and(|(job, _)| job.cancelled.load(Ordering::Relaxed));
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
            .when(
                !automatic && self.folder_usage.slot.current().is_none() && scope.is_some(),
                |view| {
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
                },
            )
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
                            this.folder_usage.cancel_details();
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

#[cfg(target_os = "linux")]
fn pane_sizes_rejection(error: Rejected) -> &'static str {
    match error {
        Rejected::TooManyFolders => "Limit: 16 folders. Narrow with Find or Types.",
        Rejected::TooManyVisibleSlots => "Too many visible items. Narrow with Find or Types.",
        Rejected::LexicalRoot => "Sizes are unavailable at a drive or mount root.",
        _ => "Sizes are unavailable for this folder.",
    }
}

#[cfg(target_os = "linux")]
fn pane_sizes_failure(error: GroupFailure) -> &'static str {
    match error {
        GroupFailure::Cancelled => "Size calculation stopped",
        GroupFailure::ParentIsRoot => "Sizes are unavailable at a drive or mount root.",
        GroupFailure::ParentChanged => "Folder changed during calculation. Try Sizes again.",
        GroupFailure::ParentUnavailable => "Sizes are unavailable for this folder.",
    }
}

#[cfg(target_os = "linux")]
fn observed_size(bytes: u128) -> String {
    u64::try_from(bytes).map_or_else(|_| format!("{bytes} B"), |bytes| file_size(Some(bytes)))
}

#[cfg(target_os = "linux")]
fn pane_sizes_summary(report: &GroupMeasurement) -> String {
    let mut complete = 0;
    let mut partial = 0;
    let mut unavailable = 0;
    let mut not_attempted = 0;
    for (_, measurement) in &report.children {
        match measurement {
            ChildMeasurement::Measured {
                partial: reason, ..
            } if reason.complete() => complete += 1,
            ChildMeasurement::Measured { .. } => partial += 1,
            ChildMeasurement::Unavailable(_) => unavailable += 1,
            ChildMeasurement::NotAttempted(_) => not_attempted += 1,
        }
    }
    let mut parts = vec![format!("{complete} measured")];
    if partial > 0 {
        parts.push(format!("{partial} partial"));
    }
    if unavailable > 0 {
        parts.push(format!("{unavailable} unavailable"));
    }
    if not_attempted > 0 {
        parts.push(format!("{not_attempted} not measured"));
    }
    parts.join(" · ")
}

#[cfg(target_os = "linux")]
impl Browser {
    pub(super) fn propose_reported_order(&self) -> Option<ReportedSort> {
        if self.settings.automatic_folder_sizes() {
            return None;
        }
        self.folder_usage
            .pane_done
            .as_ref()?
            .propose_order(&self.state)
    }

    pub(super) fn commit_reported_order(&mut self, order: ReportedSort) -> Option<bool> {
        if self.settings.automatic_folder_sizes() {
            return None;
        }
        self.folder_usage
            .pane_done
            .as_mut()?
            .commit_order_after_input_gate(&mut self.state, order)
    }

    pub(super) fn pane_size_tool_available(&self) -> bool {
        !self.settings.automatic_folder_sizes()
            && self.state.folder_types_origin().is_some()
            && self.folder_usage.slot.current().is_none_or(|job| {
                matches!(&job.owner, Owner::Pane(origin) if self.state.is_folder_types_current(origin))
                    && !job.cancelled.load(Ordering::Relaxed)
            })
    }

    fn sync_pane_sizes(&mut self, automatic: bool) {
        let state = &self.state;
        self.folder_usage.slot.cancel_if(|job| match &job.owner {
            Owner::Pane(origin) => automatic || !state.is_folder_types_current(origin),
            Owner::Details { .. } => false,
        });
        if self
            .folder_usage
            .pane_done
            .as_ref()
            .is_some_and(|value| automatic || !state.is_folder_types_current(&value.origin))
        {
            self.folder_usage.pane_done = None;
        }
    }

    fn pane_sizes_notice(&mut self, origin: PaneTypesOrigin, notice: &'static str) {
        self.folder_usage.pane_done = Some(PaneDone {
            origin,
            notice: Some(notice),
            report: None,
            order_applied: false,
        });
    }

    fn start_pane_sizes(&mut self, origin: &PaneTypesOrigin, cx: &mut Context<Self>) {
        if self.settings.automatic_folder_sizes()
            || self.file_keyboard_blocked()
            || !self.state.is_folder_types_current(origin)
        {
            return;
        }
        if self.folder_usage.slot.current().is_some() {
            // A stale start cannot queue behind an in-flight worker.
            return;
        }
        let plan = match self.state.plan_pane_sizes(origin) {
            Ok(plan) if plan.child_hints().len() != 0 => plan,
            Ok(_) => {
                self.pane_sizes_notice(origin.clone(), "No matching folders");
                cx.notify();
                return;
            }
            Err(error) => {
                self.pane_sizes_notice(origin.clone(), pane_sizes_rejection(error));
                cx.notify();
                return;
            }
        };
        let Some(token) = self.folder_usage.slot.begin(Owner::Pane(origin.clone())) else {
            return;
        };
        self.folder_usage.pane_done = None;
        let worker = token.clone();
        let job = cx.background_executor().spawn(async move {
            let result = folder_usage::measure_pane(&plan, &worker);
            (plan, result)
        });
        cx.spawn(async move |browser, cx| {
            let (plan, result) = job.await;
            let _ = browser.update(cx, |this, cx| {
                let Some(Owner::Pane(origin)) = this.folder_usage.slot.finish(&token) else {
                    return;
                };
                if !this.settings.automatic_folder_sizes()
                    && this.state.is_folder_types_current(&origin)
                {
                    if token.load(Ordering::Relaxed) {
                        this.pane_sizes_notice(origin, "Size calculation stopped");
                    } else {
                        match result {
                            Ok(report) => {
                                this.folder_usage.pane_done = Some(PaneDone {
                                    origin,
                                    notice: None,
                                    report: Some(Rc::new(CompletedPaneSizes { plan, report })),
                                    order_applied: false,
                                });
                            }
                            Err(error) => this.pane_sizes_notice(origin, pane_sizes_failure(error)),
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn pane_sizes_control(
        &self,
        pane: PaneId,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if pane != self.state.active_id() || self.settings.automatic_folder_sizes() {
            return None;
        }
        let origin = self.state.folder_types_origin()?;
        let palette = workspace_palette::get(cx);
        let (label, accessible, token, available) = match self.folder_usage.slot.current() {
            Some(job) if matches!(&job.owner, Owner::Pane(mark) if self.state.is_folder_types_current(mark)) => {
                if job.cancelled.load(Ordering::Relaxed) {
                    ("Stop", "Stopping folder size calculation", None, false)
                } else {
                    (
                        "Stop",
                        "Stop calculating folder sizes",
                        Some(job.cancelled.clone()),
                        true,
                    )
                }
            }
            Some(_) => ("Sizes", "Folder size worker is busy", None, false),
            None => ("Sizes", "Calculate sizes of matching folders", None, true),
        };
        let control = button(cx, "pane-folder-sizes", label)
            .w(px(56.))
            .flex_shrink_0()
            .border_1()
            .border_color(rgb(palette.line))
            .role(gpui::Role::Button)
            .aria_label(accessible)
            .when(!available, |control| {
                control.text_color(rgb(palette.muted)).cursor_default()
            })
            .when(available, |control| {
                control.on_click(cx.listener(move |this, _, _, cx| {
                    if !this.state.is_folder_types_current(&origin) {
                        return;
                    }
                    if let Some(token) = &token {
                        this.folder_usage
                            .slot
                            .cancel_if(|running| Arc::ptr_eq(&running.cancelled, token));
                        cx.notify();
                    } else {
                        this.start_pane_sizes(&origin, cx);
                    }
                }))
            });
        Some(self.file_toolbar_tool(pane, Tool::Sizes, control, cx))
    }

    pub(super) fn pane_sizes_status(&self, pane: PaneId) -> Option<String> {
        if pane != self.state.active_id() || self.settings.automatic_folder_sizes() {
            return None;
        }
        if let Some(job) = self.folder_usage.slot.current()
            && matches!(&job.owner, Owner::Pane(origin) if self.state.is_folder_types_current(origin))
        {
            return Some(
                if job.cancelled.load(Ordering::Relaxed) {
                    "Stopping folder size calculation…"
                } else {
                    "Calculating folder sizes…"
                }
                .to_owned(),
            );
        }
        let done = self
            .folder_usage
            .pane_done
            .as_ref()
            .filter(|done| self.state.is_folder_types_current(&done.origin))?;
        done.notice.map(str::to_owned).or_else(|| {
            done.report
                .as_ref()
                .map(|completed| pane_sizes_summary(&completed.report))
        })
    }

    pub(super) fn pane_folder_size(
        &self,
        pane: PaneId,
        row: &Row,
        display_only: bool,
    ) -> Option<(String, &'static str)> {
        if display_only
            || row.kind != Kind::Folder
            || pane != self.state.active_id()
            || self.settings.automatic_folder_sizes()
        {
            return None;
        }
        let done = self
            .folder_usage
            .pane_done
            .as_ref()
            .filter(|done| self.state.is_folder_types_current(&done.origin))?;
        let child = row.path.file_name()?;
        let (_, value) = done
            .report
            .as_ref()?
            .report
            .children
            .iter()
            .find(|(name, _)| name == child)?;
        Some(match value {
            ChildMeasurement::Measured { bytes, partial } if partial.complete() => {
                (observed_size(*bytes), "Observed logical size")
            }
            ChildMeasurement::Measured { bytes, .. } => (
                format!("≥ {}", observed_size(*bytes)),
                "Partial folder size, some entries were skipped",
            ),
            ChildMeasurement::Unavailable(_) => ("—".into(), "Folder size unavailable"),
            ChildMeasurement::NotAttempted(_) => (
                "—".into(),
                "Folder size not measured within the calculation limit",
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Selection;

    #[test]
    fn cancelling_does_not_release_slot_until_exact_worker_settles() {
        use super::{Ordering, Owner, Slot};
        let mut slot = Slot::default();
        let first = slot
            .begin(Owner::Details {
                epoch: 1,
                automatic: true,
            })
            .unwrap();
        slot.cancel_if(|_| true);
        assert!(first.load(Ordering::Relaxed));
        assert!(
            slot.begin(Owner::Details {
                epoch: 2,
                automatic: false
            })
            .is_none()
        );
        assert!(slot.finish(&first).is_some());
        let second = slot
            .begin(Owner::Details {
                epoch: 2,
                automatic: false,
            })
            .unwrap();
        assert!(slot.finish(&first).is_none());
        assert!(slot.current().is_some());
        assert!(!second.load(Ordering::Relaxed));
        assert!(slot.finish(&second).is_some());
        assert!(slot.current().is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pane_and_details_share_admission_but_details_cancellation_cannot_stop_pane() {
        use super::{FolderUsage, Ordering, Owner};
        use wanderer_gpui::{
            navigation::Location,
            panes::{PaneId, Panes},
            workspace::Intent,
        };
        let mut state = Panes::new();
        let folder = Location {
            name: "fixture".into(),
            display_path: "/fixture".into(),
            path: "/fixture".into(),
            parent: Some("/".into()),
            crumbs: vec![],
            rows: vec![],
            hidden_rows: vec![],
        };
        let request = state
            .begin(PaneId::Primary, folder.path.clone(), Intent::Open)
            .unwrap();
        assert!(state.finish(request, Ok(folder)));
        let origin = state.folder_types_origin().unwrap();
        let mut usage = FolderUsage::default();
        let details = usage
            .slot
            .begin(Owner::Details {
                epoch: 1,
                automatic: true,
            })
            .unwrap();
        assert!(usage.slot.begin(Owner::Pane(origin.clone())).is_none());
        assert!(usage.slot.finish(&details).is_some());
        let pane = usage.slot.begin(Owner::Pane(origin.clone())).unwrap();
        usage.cancel_details();
        assert!(!pane.load(Ordering::Relaxed));
        assert!(
            usage
                .slot
                .begin(Owner::Details {
                    epoch: 2,
                    automatic: false
                })
                .is_none()
        );
        let peer = state.open_split();
        assert!(state.activate(peer));
        assert!(state.activate(PaneId::Primary));
        assert!(!state.is_folder_types_current(&origin));
        usage.slot.cancel_if(
            |job| matches!(&job.owner, Owner::Pane(scope) if !state.is_folder_types_current(scope)),
        );
        assert!(pane.load(Ordering::Relaxed));
        assert!(
            usage
                .slot
                .begin(Owner::Details {
                    epoch: 2,
                    automatic: false
                })
                .is_none()
        );
        assert!(usage.slot.finish(&pane).is_some());
        assert!(
            usage
                .slot
                .begin(Owner::Details {
                    epoch: 2,
                    automatic: false
                })
                .is_some()
        );
    }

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

#[cfg(all(test, target_os = "linux"))]
mod reported_order_tests {
    use super::*;
    use wanderer_gpui::{folder_usage::PartialReasons, navigation::Location};

    fn open(state: &mut Panes, pane: PaneId, display_path: &str) {
        let path = PathBuf::from(display_path);
        let listing = Location {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            display_path: display_path.into(),
            parent: path.parent().map(PathBuf::from),
            path: path.clone(),
            crumbs: vec![],
            rows: ["Alpha", "Beta", "Gamma"]
                .into_iter()
                .map(|name| Row {
                    path: path.join(name),
                    name: name.into(),
                    kind: Kind::Folder,
                    size: None,
                    modified: None,
                })
                .collect(),
            hidden_rows: vec![],
        };
        let request = state.begin(pane, path, Intent::Open).unwrap();
        assert!(state.finish(request, Ok(listing)));
    }

    fn state_and_report() -> (Panes, PaneId, PaneDone) {
        let mut state = Panes::new();
        open(&mut state, PaneId::Primary, "/fixtures/source");
        let peer = state.open_split();
        open(&mut state, peer, "/fixtures/peer");
        let tab = state.primary_mut().tab_mut();
        tab.view.sort_by(Sort::Size);
        tab.refresh_view();
        let origin = state.folder_types_origin().unwrap();
        let plan = state.plan_pane_sizes(&origin).unwrap();
        let report = GroupMeasurement {
            children: plan
                .child_hints()
                .map(|name| {
                    let (bytes, partial) = match name.to_str() {
                        Some("Alpha") => (
                            0,
                            PartialReasons {
                                special: 1,
                                ..PartialReasons::default()
                            },
                        ),
                        Some("Beta") => (6_001, PartialReasons::default()),
                        Some("Gamma") => (17, PartialReasons::default()),
                        _ => unreachable!(),
                    };
                    (
                        name.to_owned(),
                        ChildMeasurement::Measured { bytes, partial },
                    )
                })
                .collect(),
        };
        (
            state,
            peer,
            PaneDone {
                origin,
                notice: None,
                report: Some(Rc::new(CompletedPaneSizes { plan, report })),
                order_applied: false,
            },
        )
    }

    #[test]
    fn order_keeps_original_labels_peer_and_exact_postcommit_scope_once() {
        let (mut state, peer, mut done) = state_and_report();
        let peer_before = state.get(peer).unwrap().tab().display_order();
        let original = done.report.clone().unwrap();
        let once = done.propose_order(&state).unwrap();
        let replay = done.propose_order(&state).unwrap();
        assert_eq!(
            done.commit_order_after_input_gate(&mut state, once),
            Some(true)
        );
        assert!(state.is_folder_types_current(&done.origin));
        assert!(Rc::ptr_eq(&original, done.report.as_ref().unwrap()));
        assert!(Arc::ptr_eq(
            &peer_before,
            &state.get(peer).unwrap().tab().display_order()
        ));
        let tab = state.active().tab();
        let order = tab.display_order();
        let location = tab.location.as_ref().unwrap();
        assert_eq!(
            &order
                .iter()
                .map(|&i| location.rows[i].name.as_str())
                .collect::<Vec<_>>(),
            &["Beta", "Gamma", "Alpha"]
        );
        assert!(done.propose_order(&state).is_none());
        assert_eq!(done.commit_order_after_input_gate(&mut state, replay), None);
    }

    #[test]
    fn replacement_report_and_pane_reactivation_cannot_apply_same_payload() {
        let (mut state, peer, mut done) = state_and_report();
        let initial = state.active().tab().display_order();
        let old = done.propose_order(&state).unwrap();
        let report = done.report.as_ref().unwrap();
        done.report = Some(Rc::new(CompletedPaneSizes {
            plan: report.plan.clone(),
            report: report.report.clone(),
        }));
        assert_eq!(done.commit_order_after_input_gate(&mut state, old), None);
        let stale = done.propose_order(&state).unwrap();
        assert!(state.activate(peer));
        assert!(state.activate(PaneId::Primary));
        assert!(done.propose_order(&state).is_none());
        assert_eq!(done.commit_order_after_input_gate(&mut state, stale), None);
        assert!(Arc::ptr_eq(&initial, &state.active().tab().display_order()));
    }

    #[test]
    fn partial_only_wrong_plan_or_report_and_normal_sort_stay_unavailable() {
        let (mut state, _, mut done) = state_and_report();
        let report = Rc::get_mut(done.report.as_mut().unwrap()).unwrap();
        report.report.children[1].1 = report.report.children[0].1;
        report.report.children[2].1 = report.report.children[0].1;
        assert!(done.propose_order(&state).is_none());

        let missing = Rc::get_mut(done.report.as_mut().unwrap())
            .unwrap()
            .report
            .children
            .pop()
            .unwrap();
        assert!(done.propose_order(&state).is_none());
        let report = Rc::get_mut(done.report.as_mut().unwrap()).unwrap();
        report.report.children.push(missing);
        report.report.children[1].1 = ChildMeasurement::Measured {
            bytes: 1,
            partial: PartialReasons::default(),
        };
        report.report.children.swap(0, 1);
        assert!(done.propose_order(&state).is_none());
        Rc::get_mut(done.report.as_mut().unwrap())
            .unwrap()
            .report
            .children
            .swap(0, 1);
        assert!(done.propose_order(&state).is_some());
        let tab = state.primary_mut().tab_mut();
        tab.view.sort_by(Sort::Name);
        tab.refresh_view();
        assert!(done.propose_order(&state).is_none());
    }
}
