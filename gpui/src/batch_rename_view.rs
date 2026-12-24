use super::*;
#[cfg(target_os = "linux")]
use std::path::Path;
use wanderer_gpui::batch_rename::{MAX_FILES, Names, Rules, Status};
#[cfg(target_os = "linux")]
use wanderer_gpui::{
    checked_batch_rename::{
        self, BatchWithRecovery, Outcome, ResultKind, RetryOffer, ReviewedBatch, ReviewedUndo,
        UndoOffer, UndoOutcome,
    },
    panes::ActiveFolderOrigin,
};

#[cfg(target_os = "linux")]
enum ReviewPhase {
    Draft,
    Checking,
    Reviewed(ReviewedBatch),
    Applying,
    Finished(Outcome),
}

#[cfg(target_os = "linux")]
enum RetryStage {
    None,
    Offer(RetryOffer),
    Checking,
    Reviewed(ReviewedBatch),
    Applying,
}

#[cfg(target_os = "linux")]
enum UndoStage {
    None,
    Offer(UndoOffer),
    Checking,
    Reviewed(ReviewedUndo),
    Applying,
    Finished(UndoOutcome),
}

#[cfg(target_os = "linux")]
struct CheckedReview {
    path: PathBuf,
    phase: ReviewPhase,
    message: Option<String>,
    controls: [FocusHandle; 2],
    lifetime: Rc<()>,
    origin: ActiveFolderOrigin,
    window_live: Rc<std::cell::Cell<bool>>,
    _window: Vec<Subscription>,
    retry: RetryStage,
    undo: UndoStage,
    deferred_refresh: bool,
    refresh_peer: Option<VisualSelectionOrigin>,
}

#[cfg(target_os = "linux")]
impl CheckedReview {
    fn owns_recovery(&self, panes: &Panes, window: &Window) -> bool {
        self.window_live.get()
            && window.is_window_active()
            && panes.is_active_folder_current(&self.origin)
    }
}

#[derive(Clone, Copy)]
enum Field {
    Find,
    Replace,
    Prefix,
    Suffix,
    Start,
    Digits,
}

impl Field {
    const ALL: [Self; 6] = [
        Self::Find,
        Self::Replace,
        Self::Prefix,
        Self::Suffix,
        Self::Start,
        Self::Digits,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Find => "Find text",
            Self::Replace => "Replace with",
            Self::Prefix => "Prefix",
            Self::Suffix => "Suffix",
            Self::Start => "Start number",
            Self::Digits => "Minimum digits",
        }
    }

    fn value(self, rules: &mut Rules) -> &mut String {
        match self {
            Self::Find => &mut rules.find,
            Self::Replace => &mut rules.replace,
            Self::Prefix => &mut rules.prefix,
            Self::Suffix => &mut rules.suffix,
            Self::Start => &mut rules.start,
            Self::Digits => &mut rules.digits,
        }
    }
}

pub(super) struct BatchRenameView {
    folder: String,
    names: Names,
    sources: Vec<(String, bool)>,
    truncated: bool,
    rules: Rules,
    inputs: Vec<(Entity<FindInput>, Subscription)>,
    selected_count: usize,
    close_focus: FocusHandle,
    controls: [FocusHandle; 3],
    row_focus: Vec<FocusHandle>,
    scroll: gpui::ScrollHandle,
    #[cfg(target_os = "linux")]
    checked: CheckedReview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DraftChild {
    Scope,
    Fields,
    Options,
    Selection,
    RuleError,
    Truncated,
    CheckedMessage,
    Columns,
}

#[derive(Clone, Copy)]
struct DraftScrollLayout {
    rule_error: bool,
    truncated: bool,
    checked_message: bool,
}

impl DraftScrollLayout {
    fn new(rule_error: bool, truncated: bool, checked_message: bool) -> Self {
        Self { rule_error, truncated, checked_message }
    }

    fn visible(self) -> impl Iterator<Item = DraftChild> {
        [
            (DraftChild::Scope, true),
            (DraftChild::Fields, true),
            (DraftChild::Options, true),
            (DraftChild::Selection, true),
            (DraftChild::RuleError, self.rule_error),
            (DraftChild::Truncated, self.truncated),
            (DraftChild::CheckedMessage, self.checked_message),
            (DraftChild::Columns, true),
        ]
        .into_iter()
        .filter_map(|(child, visible)| visible.then_some(child))
    }

    fn index(self, child: DraftChild) -> usize {
        self.visible()
            .position(|candidate| candidate == child)
            .expect("visible draft child")
    }

    fn row_index(self, row: usize) -> usize {
        self.visible().count() + row
    }
}

#[cfg(test)]
mod scroll_layout_tests {
    use super::{DraftChild, DraftScrollLayout};

    #[test]
    fn first_and_last_rows_follow_every_optional_warning_child() {
        for rule_error in [false, true] {
            for truncated in [false, true] {
                for checked_message in [false, true] {
                    let layout = DraftScrollLayout::new(rule_error, truncated, checked_message);
                    let visible: Vec<_> = layout.visible().collect();
                    assert_eq!(
                        visible[..4],
                        [
                            DraftChild::Scope,
                            DraftChild::Fields,
                            DraftChild::Options,
                            DraftChild::Selection,
                        ]
                    );
                    assert_eq!(visible.last(), Some(&DraftChild::Columns));
                    assert_eq!(visible.contains(&DraftChild::RuleError), rule_error);
                    assert_eq!(visible.contains(&DraftChild::Truncated), truncated);
                    assert_eq!(visible.contains(&DraftChild::CheckedMessage), checked_message);
                    assert_eq!(layout.row_index(0), visible.len());
                    assert_eq!(layout.row_index(255), visible.len() + 255);
                    assert_eq!(layout.index(DraftChild::Columns) + 1, layout.row_index(0));
                    if rule_error && truncated && checked_message {
                        assert_eq!(layout.row_index(0), 8);
                        assert_eq!(layout.row_index(255), 263);
                    }
                }
            }
        }
    }
}

impl BatchRenameView {
    fn draft_scroll_layout(&self) -> DraftScrollLayout {
        let selected: Vec<_> = self.sources.iter().filter_map(|(name, included)| included.then_some(name.as_str())).collect();
        DraftScrollLayout::new(
            self.names.preview(&selected, &self.rules).is_err(),
            self.truncated,
            {
                #[cfg(target_os = "linux")]
                { self.checked.message.is_some() }
                #[cfg(not(target_os = "linux"))]
                { false }
            },
        )
    }

    fn editable(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            matches!(self.checked.phase, ReviewPhase::Draft)
        }
        #[cfg(not(target_os = "linux"))]
        {
            true
        }
    }

    fn draft_changed(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.checked.message = None;
        }
    }

    #[cfg(target_os = "linux")]
    fn proposals(&self) -> Option<Vec<(String, String)>> {
        let selected: Vec<_> = self
            .sources
            .iter()
            .filter_map(|(name, included)| included.then_some(name.as_str()))
            .collect();
        if selected.len() < 2 {
            return None;
        }
        let rows = self.names.preview(&selected, &self.rules).ok()?;
        let mut proposals = Vec::new();
        for (name, row) in selected.into_iter().zip(rows) {
            match row.status {
                Status::Changed => proposals.push((name.to_owned(), row.after)),
                Status::Unchanged => {}
                _ => return None,
            }
        }
        (!proposals.is_empty()).then_some(proposals)
    }
}

#[cfg(target_os = "linux")]
fn plain_recovery_click(event: &gpui::ClickEvent) -> bool {
    matches!(event, gpui::ClickEvent::Mouse(click)
        if click.down.button == gpui::MouseButton::Left
            && click.up.button == gpui::MouseButton::Left
            && click.down.click_count == 1
            && click.up.click_count == 1
            && !click.down.first_mouse
            && !click.down.modifiers.modified()
            && !click.up.modifiers.modified())
}

fn action(
    cx: &App,
    id: impl Into<gpui::ElementId>,
    title: impl Into<SharedString>,
) -> Stateful<Div> {
    let palette = crate::workspace_palette::get(cx);
    button(cx, id, title)
        .focusable()
        .tab_stop(true)
        .role(gpui::Role::Button)
        .focus(|style| style.bg(rgb(palette.file_hover)))
}

impl Browser {
    pub(super) fn can_batch_rename(&self) -> bool {
        let tab = self.state.active().tab();
        !tab.pending
            && !tab.visual_selection_active()
            && tab
                .visible_rows()
                .filter(|r| r.kind == Kind::File)
                .take(2)
                .count()
                == 2
    }

    pub(super) fn open_batch_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_batch_rename()
            || self.batch_rename.is_some()
            || self.compare_dialog.is_some()
            || self.file_action_dialog.is_some()
            || self.search_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
            || self.workspace_dialog.is_some()
        {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.appimage_dialog.is_some() {
            return;
        }
        let tab = self.state.active().tab();
        let Some(folder) = tab.location.as_ref() else {
            return;
        };
        let folder_label = folder.name.clone();
        #[cfg(target_os = "linux")]
        let checked_path = folder.path.clone();
        #[cfg(target_os = "linux")]
        let Some(checked_origin) = self.state.active_folder_origin() else {
            return;
        };
        #[cfg(target_os = "linux")]
        let refresh_peer = self.state.other_id().and_then(|other| {
            let peer = if self.state.active_id() == PaneId::Primary {
                other
            } else {
                PaneId::Primary
            };
            let tab = self.state.get(peer)?.tab();
            (!tab.pending && tab.location.as_ref()?.path == checked_path)
                .then(|| self.state.visual_selection_origin(peer))
                .flatten()
        });
        let names = Names::from_folder(folder.rows.iter().map(|row| row.name.as_str()));
        let mut eligible = tab.visible_rows().filter(|row| {
            row.kind == Kind::File
                && row.path.file_name().and_then(|name| name.to_str()) == Some(row.name.as_str())
        });
        let chosen = tab.actionable_single().map(|row| &row.path);
        let sources: Vec<_> = eligible
            .by_ref()
            .take(MAX_FILES)
            .map(|row| (row.name.clone(), chosen == Some(&row.path)))
            .collect();
        if sources.len() < 2 {
            return;
        }
        let selected_count = sources.iter().filter(|(_, included)| *included).count();
        let truncated = eligible.next().is_some();
        let mut rules = Rules::default();
        let inputs = Field::ALL
            .into_iter()
            .map(|field| {
                let initial = field.value(&mut rules).clone();
                let input = cx.new(|cx| FindInput::new_labeled(initial, field.label(), cx));
                let sub = cx.subscribe_in(
                    &input,
                    window,
                    move |this, _, event: &FindEvent, window, cx| match event {
                        FindEvent::Changed(value) => {
                            if let Some(view) = this.batch_rename.as_mut().filter(|v| v.editable())
                            {
                                *field.value(&mut view.rules) = value.clone();
                                view.draft_changed();
                                cx.notify();
                            }
                        }
                        FindEvent::Dismiss => this.close_batch_rename(window, cx),
                        _ => {}
                    },
                );
                (input, sub)
            })
            .collect();
        self.sort_menu = None;
        let row_focus = sources.iter().map(|_| cx.focus_handle()).collect();
        #[cfg(target_os = "linux")]
        let window_live = Rc::new(std::cell::Cell::new(window.is_window_active()));
        #[cfg(target_os = "linux")]
        let subscriptions = {
            let active = window_live.clone();
            let visible = window_live.clone();
            vec![
                cx.observe_window_activation(window, move |_, window, cx| {
                    if !window.is_window_active() {
                        active.set(false);
                        cx.notify();
                    }
                }),
                cx.observe_window_visibility(window, move |_, _, _, cx| {
                    visible.set(false);
                    cx.notify();
                }),
            ]
        };
        self.batch_rename = Some(BatchRenameView {
            folder: folder_label,
            names,
            sources,
            truncated,
            rules,
            inputs,
            selected_count,
            close_focus: cx.focus_handle(),
            controls: std::array::from_fn(|_| cx.focus_handle()),
            row_focus,
            scroll: gpui::ScrollHandle::new(),
            #[cfg(target_os = "linux")]
            checked: CheckedReview {
                path: checked_path,
                phase: ReviewPhase::Draft,
                message: None,
                controls: std::array::from_fn(|_| cx.focus_handle()),
                lifetime: Rc::new(()),
                origin: checked_origin,
                window_live,
                _window: subscriptions,
                retry: RetryStage::None,
                undo: UndoStage::None,
                deferred_refresh: false,
                refresh_peer,
            },
        });
        self.batch_rename_focus.focus(window, cx);
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn start_checked_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(home) = self.home.clone() else {
            return;
        };
        let Some(view) = self
            .batch_rename
            .as_mut()
            .filter(|v| matches!(v.checked.phase, ReviewPhase::Draft))
        else {
            return;
        };
        let Some(proposals) = view.proposals() else {
            return;
        };
        let folder = view.checked.path.clone();
        let life = view.checked.lifetime.clone();
        view.checked.phase = ReviewPhase::Checking;
        view.checked.message = None;
        let job = cx
            .background_executor()
            .spawn(async move { checked_batch_rename::review(&home, &folder, proposals) });
        self.batch_rename_focus.focus(window, cx);
        cx.spawn_in(window, async move |browser, cx| {
            let outcome = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(view) = this.batch_rename.as_mut().filter(|v| {
                    Rc::ptr_eq(&v.checked.lifetime, &life)
                        && matches!(v.checked.phase, ReviewPhase::Checking)
                }) else {
                    return;
                };
                view.checked.phase = match outcome {
                    Ok(plan) => ReviewPhase::Reviewed(plan),
                    Err(message) => {
                        view.checked.message = Some(message);
                        ReviewPhase::Draft
                    }
                };
                view.checked.controls[0].focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn apply_checked_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let activity_home = self.home.clone();
        let capture_recovery = self
            .batch_rename
            .as_ref()
            .is_some_and(|view| view.checked.owns_recovery(&self.state, window));
        let Some(view) = self
            .batch_rename
            .as_mut()
            .filter(|v| matches!(v.checked.phase, ReviewPhase::Reviewed(_)))
        else {
            return;
        };
        let ReviewPhase::Reviewed(review) =
            std::mem::replace(&mut view.checked.phase, ReviewPhase::Applying)
        else {
            return;
        };
        let folder = view.checked.path.clone();
        let life = view.checked.lifetime.clone();
        let saved_folder = folder.clone();
        let job = cx.background_executor().spawn(async move {
            let result = if capture_recovery {
                review.apply_with_recovery()
            } else {
                review.apply().map(|outcome| BatchWithRecovery {
                    outcome,
                    retry: None,
                    undo: None,
                })
            };
            let recorded = result.as_ref().map_or(true, |value| {
                Self::record_batch_result(activity_home.as_deref(), &saved_folder, &value.outcome)
            });
            (result, recorded)
        });
        self.batch_rename_focus.focus(window, cx);
        cx.spawn_in(window, async move |browser, cx| {
            let (outcome, recorded) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let still_owned = this
                    .batch_rename
                    .as_ref()
                    .is_some_and(|view| view.checked.owns_recovery(&this.state, window));
                let Some(view) = this.batch_rename.as_mut().filter(|v| {
                    Rc::ptr_eq(&v.checked.lifetime, &life)
                        && matches!(v.checked.phase, ReviewPhase::Applying)
                }) else {
                    return;
                };
                let refresh = outcome.is_ok();
                view.checked.phase = match outcome {
                    Ok(result) => {
                        if still_owned && recorded {
                            // The originating snapshot remains until Close for
                            // the one live recovery action.
                            if let Some(undo) = result.undo {
                                view.checked.undo = UndoStage::Offer(undo);
                                view.checked.deferred_refresh = true;
                            } else if let Some(retry) = result.retry {
                                view.checked.retry = RetryStage::Offer(retry);
                                view.checked.deferred_refresh = true;
                            }
                        }
                        ReviewPhase::Finished(result.outcome)
                    }
                    Err(message) => {
                        view.checked.message = Some(message);
                        ReviewPhase::Draft
                    }
                };
                if !recorded {
                    view.checked.message = Some(
                        "The batch finished, but its summary could not be added to File Activity."
                            .into(),
                    );
                }
                if view.checked.deferred_refresh {
                    this.batch_rename_focus.focus(window, cx);
                } else {
                    view.close_focus.focus(window, cx);
                    if refresh {
                        this.refresh_batch_folder(&folder, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn record_batch_result(home: Option<&Path>, folder: &Path, outcome: &Outcome) -> bool {
        home.and_then(|home| {
            let store = wanderer_gpui::file_activity::ActivityStore::for_user(Some(home))?;
            Some(
                store
                    .append(wanderer_gpui::file_activity::Receipt::from_batch_rename(
                        home, folder, outcome,
                    ))
                    .is_ok(),
            )
        })
        .unwrap_or(false)
    }

    #[cfg(target_os = "linux")]
    fn refresh_batch_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        for pane in [Some(PaneId::Primary), self.state.other_id()]
            .into_iter()
            .flatten()
        {
            let tab = self.state.get(pane).map(|value| value.tab());
            if tab.is_some_and(|value| {
                !value.pending
                    && value
                        .location
                        .as_ref()
                        .is_some_and(|dir| dir.path == folder)
            }) {
                self.go_in(pane, folder.to_owned(), Intent::Refresh, cx);
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn start_live_batch_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut().filter(|view| {
            view.checked.owns_recovery(&self.state, window)
                && matches!(&view.checked.retry, RetryStage::Offer(_))
        }) else {
            return;
        };
        let RetryStage::Offer(offer) =
            std::mem::replace(&mut view.checked.retry, RetryStage::Checking)
        else {
            return;
        };
        let life = view.checked.lifetime.clone();
        view.checked.message = None;
        self.batch_rename_focus.focus(window, cx);
        let job = cx
            .background_executor()
            .spawn(async move { offer.prepare() });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(view) = this.batch_rename.as_mut().filter(|view| {
                    Rc::ptr_eq(&view.checked.lifetime, &life)
                        && matches!(&view.checked.retry, RetryStage::Checking)
                }) else {
                    return;
                };
                if view.checked.owns_recovery(&this.state, window) {
                    match result {
                        Ok(plan) => view.checked.retry = RetryStage::Reviewed(plan),
                        Err(reason) => {
                            view.checked.retry = RetryStage::None;
                            view.checked.message = Some(reason);
                        }
                    }
                } else {
                    view.checked.retry = RetryStage::None;
                    view.checked.message = Some(
                        "This Retry review expired. Close the batch to refresh the folder.".into(),
                    );
                }
                this.batch_rename_focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn apply_live_batch_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let activity_home = self.home.clone();
        let Some(view) = self.batch_rename.as_mut().filter(|view| {
            view.checked.owns_recovery(&self.state, window)
                && matches!(&view.checked.retry, RetryStage::Reviewed(_))
        }) else {
            return;
        };
        let RetryStage::Reviewed(plan) =
            std::mem::replace(&mut view.checked.retry, RetryStage::Applying)
        else {
            return;
        };
        let life = view.checked.lifetime.clone();
        let folder = view.checked.path.clone();
        let job = cx.background_executor().spawn(async move {
            let result = plan.apply();
            let recorded = result.as_ref().map_or(true, |outcome| {
                Self::record_batch_result(activity_home.as_deref(), &folder, outcome)
            });
            (result, recorded)
        });
        self.batch_rename_focus.focus(window, cx);
        cx.spawn_in(window, async move |browser, cx| {
            let (result, recorded) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(view) = this.batch_rename.as_mut().filter(|view| {
                    Rc::ptr_eq(&view.checked.lifetime, &life)
                        && matches!(&view.checked.retry, RetryStage::Applying)
                }) else {
                    return;
                };
                view.checked.retry = RetryStage::None;
                match result {
                    Ok(outcome) => view.checked.phase = ReviewPhase::Finished(outcome),
                    Err(reason) => view.checked.message = Some(reason),
                }
                if !recorded {
                    view.checked.message = Some(
                        "The retry finished, but its summary could not be added to File Activity."
                            .into(),
                    );
                }
                this.batch_rename_focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn review_live_batch_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut().filter(|view| {
            view.checked.owns_recovery(&self.state, window)
                && matches!(&view.checked.undo, UndoStage::Offer(_))
        }) else {
            return;
        };
        let UndoStage::Offer(offer) =
            std::mem::replace(&mut view.checked.undo, UndoStage::Checking)
        else {
            return;
        };
        let life = view.checked.lifetime.clone();
        view.checked.message = None;
        self.batch_rename_focus.focus(window, cx);
        let job = cx
            .background_executor()
            .spawn(async move { offer.prepare() });
        cx.spawn_in(window, async move |browser, cx| {
            let prepared = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(view) = this.batch_rename.as_mut().filter(|view| {
                    Rc::ptr_eq(&view.checked.lifetime, &life)
                        && matches!(&view.checked.undo, UndoStage::Checking)
                }) else {
                    return;
                };
                if view.checked.owns_recovery(&this.state, window) {
                    view.checked.undo = match prepared {
                        Ok(review) => UndoStage::Reviewed(review),
                        Err(reason) => {
                            view.checked.message = Some(reason);
                            UndoStage::None
                        }
                    };
                } else {
                    view.checked.undo = UndoStage::None;
                    view.checked.message = Some(
                        "This Undo review expired. Close the result to refresh the folder.".into(),
                    );
                }
                this.batch_rename_focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn apply_live_batch_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut().filter(|view| {
            view.checked.owns_recovery(&self.state, window)
                && matches!(&view.checked.undo, UndoStage::Reviewed(_))
        }) else {
            return;
        };
        let UndoStage::Reviewed(review) =
            std::mem::replace(&mut view.checked.undo, UndoStage::Applying)
        else {
            return;
        };
        let life = view.checked.lifetime.clone();
        self.batch_rename_focus.focus(window, cx);
        let job = cx
            .background_executor()
            .spawn(async move { review.apply() });
        cx.spawn_in(window, async move |browser, cx| {
            let outcome = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(view) = this.batch_rename.as_mut().filter(|view| {
                    Rc::ptr_eq(&view.checked.lifetime, &life)
                        && matches!(&view.checked.undo, UndoStage::Applying)
                }) else {
                    return;
                };
                view.checked.undo = UndoStage::Finished(outcome);
                this.batch_rename_focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn edit_checked_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = &mut self.batch_rename
            && matches!(view.checked.phase, ReviewPhase::Reviewed(_))
        {
            view.checked.phase = ReviewPhase::Draft;
            view.checked.controls[0].focus(window, cx);
            view.checked.message = None;
            cx.notify();
        }
    }

    fn close_batch_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.batch_rename.as_ref().is_some_and(|view| {
            matches!(view.checked.phase, ReviewPhase::Applying)
                || matches!(view.checked.retry, RetryStage::Applying)
                || matches!(view.checked.undo, UndoStage::Applying)
        }) {
            return;
        }
        if let Some(_view) = self.batch_rename.take() {
            #[cfg(target_os = "linux")]
            {
                let CheckedReview {
                    origin,
                    path,
                    retry,
                    undo,
                    deferred_refresh,
                    refresh_peer,
                    ..
                } = _view.checked;
                // The one-shot offer or checked plan does not survive Close.
                drop(retry);
                drop(undo);
                if deferred_refresh && self.state.is_active_folder_current(&origin) {
                    let pane = self.state.active_id();
                    let peer = refresh_peer
                        .filter(|receipt| self.state.is_visual_selection_current(receipt))
                        .map(|receipt| receipt.pane());
                    self.go_in(pane, path.clone(), Intent::Refresh, cx);
                    if let Some(peer) = peer {
                        self.go_in(peer, path, Intent::Refresh, cx);
                    }
                }
            }
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_rename_source(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut().filter(|v| v.editable()) else {
            return;
        };
        let Some((_, selected)) = view.sources.get_mut(index) else {
            return;
        };
        *selected = !*selected;
        if *selected {
            view.selected_count += 1;
        } else {
            view.selected_count -= 1;
        }
        view.draft_changed();
        cx.notify();
    }

    fn toggle_all_rename_sources(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut().filter(|v| v.editable()) else {
            return;
        };
        let include = view.selected_count != view.sources.len();
        for (_, selected) in &mut view.sources {
            *selected = include;
        }
        view.selected_count = if include { view.sources.len() } else { 0 };
        view.draft_changed();
        cx.notify();
    }

    fn toggle_rename_rule(&mut self, numbering: bool, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut().filter(|v| v.editable()) else {
            return;
        };
        if numbering {
            view.rules.numbering = !view.rules.numbering;
        } else {
            view.rules.keep_extension = !view.rules.keep_extension;
        }
        view.draft_changed();
        cx.notify();
    }

    fn step_rename_focus(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_ref() else {
            return;
        };
        let mut stops = vec![view.close_focus.clone()];
        #[cfg(target_os = "linux")]
        match &view.checked.phase {
            ReviewPhase::Draft if view.proposals().is_some() => {
                stops.push(view.checked.controls[0].clone())
            }
            ReviewPhase::Reviewed(_) => stops.extend(view.checked.controls.iter().cloned()),
            _ => {}
        }
        let header_count = stops.len();
        if !view.editable() {
            let count = stops.len();
            let index = stops
                .iter()
                .position(|handle| handle.is_focused(window))
                .unwrap_or(0);
            stops[(index + if backwards { count - 1 } else { 1 }) % count].focus(window, cx);
            return;
        }
        let field_count = if view.rules.numbering { 6 } else { 4 };
        stops.extend(
            view.inputs
                .iter()
                .take(field_count)
                .map(|(field, _)| field.read(cx).focus.clone()),
        );
        stops.extend(view.controls.iter().cloned());
        let first_row = stops.len();
        stops.extend(view.row_focus.iter().cloned());
        let current = stops.iter().position(|handle| handle.is_focused(window));
        let next = match (current, backwards) {
            (Some(i), true) => (i + stops.len() - 1) % stops.len(),
            (Some(i), false) => (i + 1) % stops.len(),
            (None, true) => stops.len() - 1,
            (None, false) => 1,
        };
        let layout = view.draft_scroll_layout();
        if next >= first_row {
            view.scroll.scroll_to_item(layout.row_index(next - first_row));
        } else {
            let item = match next {
                n if n < header_count => layout.index(DraftChild::Scope),
                n if n < header_count + field_count => layout.index(DraftChild::Fields),
                n if n == header_count + field_count + 2 => layout.index(DraftChild::Selection),
                _ => layout.index(DraftChild::Options),
            };
            view.scroll.scroll_to_item(item);
        }
        stops[next].focus(window, cx);
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn checked_rename_header(
        &self,
        view: &BatchRenameView,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let mut controls = div().flex().items_center().gap_2();
        match &view.checked.phase {
            ReviewPhase::Draft if view.proposals().is_some() => {
                controls =
                    controls.child(
                        action(cx, "review-rename", "Review names")
                            .track_focus(&view.checked.controls[0])
                            .bg(rgb(palette.accent_soft))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_checked_review(window, cx)
                            })),
                    );
            }
            ReviewPhase::Reviewed(plan) => {
                controls =
                    controls
                        .child(
                            action(cx, "edit-rename-draft", "Back")
                                .track_focus(&view.checked.controls[0])
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.edit_checked_review(window, cx)
                                })),
                        )
                        .child(
                            action(
                                cx,
                                "apply-reviewed-rename",
                                format!("Rename {}", plan.count()),
                            )
                            .track_focus(&view.checked.controls[1])
                            .bg(rgb(palette.accent_soft))
                            .on_click(cx.listener(
                                |this, _, window, cx| this.apply_checked_review(window, cx),
                            )),
                        );
            }
            ReviewPhase::Finished(_) if view.checked.owns_recovery(&self.state, window) => {
                controls = match &view.checked.undo {
                    UndoStage::Offer(_) => controls.child(
                        action(cx, "review-live-batch-undo", "Review undo").on_click(cx.listener(
                            |this, event: &gpui::ClickEvent, window, cx| {
                                if plain_recovery_click(event) {
                                    this.review_live_batch_undo(window, cx);
                                }
                            },
                        )),
                    ),
                    UndoStage::Reviewed(_) => controls.child(
                        action(cx, "apply-live-batch-undo", "Apply undo")
                            .bg(rgb(palette.accent_soft))
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                                if plain_recovery_click(event) {
                                    this.apply_live_batch_undo(window, cx);
                                }
                            })),
                    ),
                    _ => controls,
                };
                controls = match &view.checked.retry {
                    RetryStage::Offer(offer) => controls.child(
                        action(
                            cx,
                            "review-live-batch-retry",
                            format!("Review retry ({})", offer.count()),
                        )
                        .on_click(cx.listener(
                            |this, event: &gpui::ClickEvent, window, cx| {
                                if plain_recovery_click(event) {
                                    this.start_live_batch_retry(window, cx)
                                }
                            },
                        )),
                    ),
                    RetryStage::Reviewed(plan) => controls.child(
                        action(
                            cx,
                            "apply-live-batch-retry",
                            format!("Apply retry ({})", plan.count()),
                        )
                        .bg(rgb(palette.accent_soft))
                        .on_click(cx.listener(
                            |this, event: &gpui::ClickEvent, window, cx| {
                                if plain_recovery_click(event) {
                                    this.apply_live_batch_retry(window, cx)
                                }
                            },
                        )),
                    ),
                    _ => controls,
                };
            }
            _ => {}
        }
        controls
    }

    #[cfg(target_os = "linux")]
    fn checked_rename_result(cx: &App, outcome: &Outcome) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let renamed = outcome
            .rows
            .iter()
            .filter(|row| row.kind == ResultKind::Renamed)
            .count();
        let mut body = div().flex().flex_col().gap_2().child(format!(
            "{renamed} of {} names changed.",
            outcome.rows.len()
        ));
        if let Some(warning) = &outcome.warning {
            body = body.child(
                div()
                    .text_color(rgb(palette.warning()))
                    .child(warning.clone()),
            );
        }
        body.children(outcome.rows.iter().map(|row| {
            let label = match &row.kind {
                ResultKind::Renamed => "Renamed".to_string(),
                ResultKind::Refused(reason) => reason.clone(),
                ResultKind::Unverified => "Could not verify. Check this folder.".into(),
                ResultKind::NotAttempted => "Not attempted".into(),
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .py_2()
                .border_b_1()
                .border_color(rgb(palette.line))
                .child(
                    div()
                        .truncate()
                        .child(format!("{} → {}", row.before, row.after)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(if row.kind == ResultKind::Renamed {
                            palette.muted
                        } else {
                            palette.warning()
                        }))
                        .child(label),
                )
        }))
    }

    pub(super) fn batch_rename_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let view = self.batch_rename.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(280., 820.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(240., 620.);
        let selected: Vec<_> = view
            .sources
            .iter()
            .filter_map(|(name, included)| included.then_some(name.as_str()))
            .collect();
        let result = view.names.preview(&selected, &view.rules);
        let status = result.as_ref().err().copied();
        let checked_message = {
            #[cfg(target_os = "linux")]
            { view.checked.message.clone() }
            #[cfg(not(target_os = "linux"))]
            { None::<String> }
        };
        let layout = DraftScrollLayout::new(status.is_some(), view.truncated, checked_message.is_some());
        let mut proposed = result.into_iter().flatten();
        let rows = view
            .sources
            .iter()
            .enumerate()
            .filter(|(_, (_, included))| view.editable() || *included)
            .map(|(index, (name, included))| {
                let preview = if *included { proposed.next() } else { None };
                let label = if *included {
                    format!("✓  {name}")
                } else {
                    format!("    {name}")
                };
                let name = action(cx, ("rename-source", index), label)
                    .track_focus(&view.row_focus[index])
                    .w_1_2()
                    .justify_start()
                    .overflow_hidden()
                    .aria_selected(*included)
                    .when(*included, |row| row.bg(rgb(palette.accent_soft)))
                    .when(view.editable(), |row| {
                        row.on_click(
                            cx.listener(move |this, _, _, cx| this.toggle_rename_source(index, cx)),
                        )
                    });
                let (after, status) =
                    preview.map_or((String::new(), None), |row| (row.after, Some(row.status)));
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(rgb(palette.line))
                    .child(name)
                    .child(div().flex_1().min_w_0().truncate().child(after))
                    .when_some(
                        status.filter(|state| *state != Status::Changed),
                        |row, state| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(rgb(if state == Status::Unchanged {
                                        palette.muted
                                    } else {
                                        palette.warning()
                                    }))
                                    .child(state.label()),
                            )
                        },
                    )
            });
        let mut fields = div().flex().flex_col().gap_2();
        for start in [0, 2, 4] {
            if start == 4 && !view.rules.numbering {
                continue;
            }
            fields = fields.child(
                div()
                    .flex()
                    .gap_2()
                    .children((start..start + 2).map(|index| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.muted))
                                    .child(Field::ALL[index].label()),
                            )
                            .child(div().h(px(30.)).child(view.inputs[index].0.clone()))
                    })),
            );
        }
        #[cfg(target_os = "linux")]
        let (heading, hint, allow_close, completed) = match &view.checked.phase {
            ReviewPhase::Draft => (
                "Batch rename preview",
                "Review names before applying changes.",
                true,
                None,
            ),
            ReviewPhase::Checking => (
                "Checking rename",
                "Checking the original files and proposed names…",
                true,
                None,
            ),
            ReviewPhase::Reviewed(_) => (
                "Review batch rename",
                "The files will stay in this folder. Existing names will not be replaced.",
                true,
                None,
            ),
            ReviewPhase::Applying => (
                "Renaming files",
                "Applying the reviewed names…",
                false,
                None,
            ),
            ReviewPhase::Finished(_) if matches!(&view.checked.undo, UndoStage::Applying) => (
                "Applying undo",
                "Restoring the reviewed name…",
                false,
                Some(div()),
            ),
            ReviewPhase::Finished(_) if matches!(&view.checked.undo, UndoStage::Checking) => (
                "Checking undo",
                "Checking the renamed file and original name…",
                true,
                Some(div()),
            ),
            ReviewPhase::Finished(_) if let UndoStage::Reviewed(review) = &view.checked.undo => {
                let (from, to) = review.names();
                (
                    "Review undo",
                    "Only this unchanged file will be renamed. The original name will not be replaced.",
                    true,
                    Some(div().child(format!("{from} → {to}"))),
                )
            }
            ReviewPhase::Finished(_) if let UndoStage::Finished(outcome) = &view.checked.undo => {
                let status = match outcome {
                    UndoOutcome::Restored { to, .. } => format!("Restored {to}"),
                    UndoOutcome::Refused(reason) => reason.clone(),
                    UndoOutcome::Unverified => "The file may have moved. Close this result and check both names before making further changes.".to_owned(),
                };
                (
                    "Undo result",
                    "No other files were selected for Undo.",
                    true,
                    Some(div().child(status)),
                )
            }
            ReviewPhase::Finished(result) => match &view.checked.retry {
                RetryStage::Applying => (
                    "Applying retry",
                    "Renaming the reviewed files…",
                    false,
                    Some(div()),
                ),
                RetryStage::Checking => (
                    "Checking retry",
                    "Checking the original files and exact names…",
                    true,
                    Some(div()),
                ),
                RetryStage::Reviewed(plan) => (
                    "Review retry",
                    "Only these unchanged files will be renamed. No names will be replaced.",
                    true,
                    Some(
                        div().flex().flex_col().gap_2().children(
                            plan.reviewed_pairs()
                                .map(|(before, after)| div().child(format!("{before} → {after}"))),
                        ),
                    ),
                ),
                _ => (
                    "Batch rename result",
                    "Check the results before starting another batch.",
                    true,
                    Some(Self::checked_rename_result(cx, result)),
                ),
            },
        };
        #[cfg(not(target_os = "linux"))]
        let (heading, hint, allow_close, completed) = (
            "Batch rename preview",
            "Preview only. No files will be renamed.",
            true,
            None::<Div>,
        );
        let toggles = [
            (true, view.rules.numbering, "Number files"),
            (false, view.rules.keep_extension, "Keep extensions"),
        ];
        Some(div().absolute().inset_0().occlude().bg(rgba(palette.scrim))
            .key_context("BatchRenamePreview")
            .track_focus(&self.batch_rename_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => this.close_batch_rename(window, cx),
                    "tab" => this.step_rename_focus(event.keystroke.modifiers.shift, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .flex().items_center().justify_center()
            .child(panel(cx, palette.inspector).w(px(width)).h(px(height)).shadow_lg().overflow_hidden()
                .child(div().px_4().h(px(48.)).flex_shrink_0().flex().items_center().justify_between()
                    .border_b_1().border_color(rgb(palette.line))
                    .child(div().text_lg().child(heading))
                    .child({
                        #[cfg(target_os = "linux")]
                        { self.checked_rename_header(view, window, cx) }
                        #[cfg(not(target_os = "linux"))]
                        { div() }
                    })
                    .when(allow_close, |header| header.child(action(cx, "close-rename-preview", "Close")
                        .track_focus(&view.close_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.close_batch_rename(window, cx))))))
                .child(div().id("rename-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&view.scroll).p_4()
                    .flex().flex_col().gap_2()
                    .child(div().text_color(rgb(palette.muted)).truncate().child(format!("{} · {hint}", view.folder)))
                    .when(view.editable(), |body| body.child(fields)
                    .child(div().flex().flex_wrap().gap_2().children(toggles.into_iter().map(|(numbering, active, label)| {
                        action(cx, ("rename-option", usize::from(numbering)), format!("{} {label}", if active { "✓" } else { "○" }))
                            .track_focus(&view.controls[usize::from(!numbering)])
                            .aria_selected(active)
                            .when(active, |row| row.bg(rgb(palette.accent_soft)))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_rename_rule(numbering, cx)))
                    })))
                    .child(div().flex().items_center().justify_between()
                        .child(format!("{} selected", view.selected_count))
                        .child(action(cx, "toggle-rename-all", if view.selected_count == view.sources.len() { "Clear selection" } else { "Select all shown" })
                            .track_focus(&view.controls[2])
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_all_rename_sources(cx)))))
                    .when_some(status, |view, status| view.child(div().text_color(rgb(palette.warning())).child(status)))
                    .when(layout.truncated, |view| view.child(div().text_color(rgb(palette.muted)).child("First 256 matching files. Use Find in folder to narrow the list."))))
                    .when_some(checked_message, |body, message| body.child(div().text_color(rgb(palette.warning())).child(message)))
                    .when(completed.is_none(), |body| body
                    .child(div().w_full().h(px(30.)).flex_shrink_0().flex().items_center().gap_2()
                        .rounded_t_md().border_1().border_color(rgb(palette.line))
                        .bg(rgb(palette.control)).text_xs().text_color(rgb(palette.muted))
                        .child(div().w_1_2().px_2().child("Before"))
                        .child("After"))
                    .children(rows))
                    .children(completed))))
    }
}
