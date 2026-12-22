//! Browser host for checked, explicitly submitted single-file operations.
use super::*;
use wanderer_gpui::file_action_view::{ActionEvent, FileActionView};
#[cfg(target_os = "linux")]
use wanderer_gpui::panes::OrdinarySelectionOrigin;

pub(super) struct FileActionDialog {
    view: Entity<FileActionView>,
    duplicate_only: bool,
    _subscription: Subscription,
    #[cfg(target_os = "linux")]
    _duplicate_window: Vec<Subscription>,
}

#[cfg(target_os = "linux")]
pub(super) struct DuplicateOffer {
    proposal: wanderer_gpui::file_action_request::NumberedDuplicate,
    ordinary: OrdinarySelectionOrigin,
    projection: VisualSelectionOrigin,
}

#[cfg(target_os = "linux")]
impl DuplicateOffer {
    fn still_current(&self, browser: &Browser) -> bool {
        browser.state.is_visual_selection_current(&self.projection)
            && browser
                .state
                .ordinary_selection_origin()
                .is_some_and(|(origin, _)| origin == self.ordinary)
    }
}

enum FileActionMode {
    Choose,
    #[cfg(target_os = "linux")]
    Duplicate(DuplicateOffer),
}

impl Browser {
    #[cfg(target_os = "linux")]
    pub(super) fn duplicate_offer(&self) -> Option<DuplicateOffer> {
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        let location = tab.location.as_ref().filter(|_| !tab.pending)?;
        let projection = self.state.visual_selection_origin(pane)?;
        let (ordinary, row) = self.state.ordinary_selection_origin()?;
        let file = tab.actionable_single()?;
        if !std::ptr::eq(row, file) {
            return None;
        }
        let proposal = wanderer_gpui::file_action_request::NumberedDuplicate::for_duplicate(
            pane, location, row,
        )?;
        Some(DuplicateOffer {
            proposal,
            ordinary,
            projection,
        })
    }

    #[cfg(target_os = "linux")]
    pub(super) fn open_duplicate_dialog(
        &mut self,
        offer: DuplicateOffer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.is_window_active() && offer.still_current(self) && !self.workspace_modal_open() {
            self.open_file_action_mode(FileActionMode::Duplicate(offer), window, cx);
        }
    }

    pub(super) fn open_file_action_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file_action_mode(FileActionMode::Choose, window, cx);
    }

    fn open_file_action_mode(
        &mut self,
        mode: FileActionMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let duplicate_only = !matches!(&mode, FileActionMode::Choose);
        if self.file_action_dialog.is_some() || self.search_dialog.is_some() {
            return;
        }
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        let Some(location) = tab.location.as_ref().filter(|_| !tab.pending) else {
            return;
        };
        let Some(home) = self.home.clone() else {
            return;
        };
        let Some(file) = tab.actionable_single().filter(|row| row.kind == Kind::File) else {
            return;
        };
        #[cfg(target_os = "linux")]
        let numbered = if let FileActionMode::Duplicate(offer) = mode {
            Some((offer.proposal, offer.ordinary, offer.projection))
        } else {
            self.state
                .ordinary_selection_origin()
                .zip(self.state.visual_selection_origin(pane))
                .and_then(|((ordinary, live), projection)| {
                    if !std::ptr::eq(file, live) {
                        return None;
                    }
                    let proposal =
                        wanderer_gpui::file_action_request::NumberedDuplicate::from_snapshot(
                            pane, location, live,
                        )?;
                    Some((proposal, ordinary, projection))
                })
        };
        let slim_folder =
            |location: &wanderer_gpui::navigation::Location| wanderer_gpui::navigation::Location {
                name: location.name.clone(),
                display_path: location.display_path.clone(),
                path: location.path.clone(),
                parent: None,
                crumbs: vec![],
                rows: vec![],
                #[cfg(target_os = "linux")]
                hidden_rows: vec![],
            };
        let mut source = slim_folder(location);
        source.rows.push(file.clone());
        let mut seen = std::collections::HashSet::new();
        seen.insert(source.path.clone());
        let mut folders = vec![slim_folder(location)];
        for id in [Some(PaneId::Primary), self.state.other_id()]
            .into_iter()
            .flatten()
        {
            let Some(model) = self.state.get(id) else {
                continue;
            };
            for tab in &model.tabs {
                if let Some(folder) = tab.location.as_ref().filter(|_| !tab.pending)
                    && seen.insert(folder.path.clone())
                {
                    folders.push(slim_folder(folder));
                }
            }
        }
        self.cancel_resize();
        self.cancel_dock_resize();
        self.cancel_dock_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_tab_drag(cx);
        self.sort_menu = None;
        #[cfg(target_os = "linux")]
        let permit = std::rc::Rc::new(std::cell::Cell::new(true));
        #[cfg(target_os = "linux")]
        let mut duplicate_window = Vec::new();
        #[cfg(target_os = "linux")]
        if duplicate_only {
            let resize = permit.clone();
            duplicate_window.push(cx.observe_window_bounds(window, move |_, _, _| {
                resize.set(false);
            }));
            let focus = permit.clone();
            duplicate_window.push(cx.observe_window_activation(window, move |_, window, _| {
                if !window.is_window_active() {
                    focus.set(false);
                }
            }));
            let visible = permit.clone();
            duplicate_window.push(cx.observe_window_visibility(window, move |_, _, _, _| {
                visible.set(false);
            }));
        }
        let view = cx.new(|cx| FileActionView::new(home, pane, source, folders, cx));
        view.update(cx, |view, cx| view.select_current_file(cx));
        #[cfg(target_os = "linux")]
        if let Some((proposal, ordinary, projection)) = numbered {
            let browser = cx.entity().downgrade();
            let owning_view = view.downgrade();
            let prepared = view.update(cx, |view, _| {
                let current = move |cx: &App| {
                    if !permit.get() {
                        return false;
                    }
                    let Some((browser, owning_view)) = browser.upgrade().zip(owning_view.upgrade())
                    else {
                        return false;
                    };
                    let browser = browser.read(cx);
                    browser.file_action_dialog.as_ref().is_some_and(|dialog| {
                        dialog.view == owning_view
                            && browser.state.is_visual_selection_current(&projection)
                            && browser
                                .state
                                .ordinary_selection_origin()
                                .is_some_and(|(current, _)| current == ordinary)
                    })
                };
                if duplicate_only {
                    view.prepare_duplicate(proposal, current)
                } else {
                    view.offer_numbered_duplicate(proposal, current);
                    true
                }
            });
            if !prepared {
                return;
            }
        }
        let sub = cx.subscribe_in(
            &view,
            window,
            |browser, entity, event: &ActionEvent, window, cx| {
                if browser
                    .file_action_dialog
                    .as_ref()
                    .is_none_or(|d| d.view != *entity)
                {
                    return;
                }
                if event.result.is_ok() {
                    let mut refresh = Vec::new();
                    for pane in [Some(PaneId::Primary), browser.state.other_id()]
                        .into_iter()
                        .flatten()
                    {
                        let Some(tab) = browser.state.get(pane).map(|w| w.tab()) else {
                            continue;
                        };
                        let Some(location) = tab.location.as_ref().filter(|_| !tab.pending) else {
                            continue;
                        };
                        if location.path == event.request.folder
                            || event.request.source.parent() == Some(location.path.as_path())
                        {
                            refresh.push((pane, location.path.clone()));
                        }
                    }
                    for (pane, path) in refresh {
                        browser.go_in(pane, path, Intent::Refresh, cx);
                    }
                }
                // Keep the chooser open for the checked success/error status.
                if event.shown_in_view {
                    entity.update(cx, |view, cx| view.focus_dialog(window, cx));
                }
                cx.notify();
            },
        );
        self.file_action_dialog = Some(FileActionDialog {
            view: view.clone(),
            duplicate_only,
            _subscription: sub,
            #[cfg(target_os = "linux")]
            _duplicate_window: duplicate_window,
        });
        view.update(cx, |view, cx| view.focus_dialog(window, cx));
        cx.notify();
    }

    pub(super) fn close_file_action_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .file_action_dialog
            .as_ref()
            .is_some_and(|d| d.view.read(cx).working())
        {
            return;
        }
        if self.file_action_dialog.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn file_action_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let dialog = self.file_action_dialog.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(240., 660.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(240., 620.);
        let busy = dialog.view.read(cx).working();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(cx, palette.inspector)
                        .w(px(width))
                        .max_h(px(height))
                        .overflow_hidden()
                        .shadow_lg()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .flex_shrink_0()
                                .px_4()
                                .pt_3()
                                .child(div().text_lg().child(if dialog.duplicate_only {
                                    "Duplicate file"
                                } else {
                                    "Copy or move a file"
                                }))
                                .when(!busy, |header| {
                                    header.child(button(cx, "close-file-action", "Close").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.close_file_action_dialog(window, cx)
                                        }),
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .id("file-action-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(dialog.view.clone()),
                        ),
                ),
        )
    }
}
