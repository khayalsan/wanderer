//! Browser-owned search dialog. A checked result can be shown only in
//! its uninterrupted source pane/tab; it is not a file-action target.
use super::*;
use search_view::{SearchView, SearchViewEvent};
use wanderer_gpui::panes::ActiveFolderOrigin;

pub(super) struct SearchDialog {
    scope: ActiveFolderOrigin,
    revealing: bool,
    indexed: bool,
    view: Entity<SearchView>,
    _subscription: Subscription,
}

impl Browser {
    pub(super) fn open_search_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_search(false, window, cx);
    }

    pub(super) fn open_indexed_search_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search(true, window, cx);
    }

    fn open_search(&mut self, indexed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.batch_rename.is_some()
            || self.settings.is_open()
            || self.quick_preview.is_some()
            || self.file_action_dialog.is_some()
            || self.file_activity.is_some()
            || self.workspace_dialog.is_some()
            || self.compare_dialog.is_some()
        {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.appimage_dialog.is_some() || self.zip_create.is_some() {
            return;
        }
        let Some(scope) = self.state.active_folder_origin() else {
            return;
        };
        if let Some(dialog) = self
            .search_dialog
            .as_ref()
            .filter(|dialog| dialog.scope == scope && dialog.indexed == indexed)
        {
            let view = dialog.view.clone();
            view.update(cx, |view, cx| view.focus_query(window, cx));
            return;
        }
        self.search_dialog = None;
        self.sort_menu = None;
        let home = self.home.clone();
        let reduce_motion = self.reduce_motion(cx);
        let view = cx.new(|cx| {
            SearchView::new(
                scope.folder().to_owned(),
                indexed,
                home.as_deref(),
                reduce_motion,
                window,
                cx,
            )
        });
        let context = scope.clone();
        let subscription =
            cx.subscribe_in(&view, window, move |browser, entity, event, window, cx| {
                if browser
                    .search_dialog
                    .as_ref()
                    .is_none_or(|dialog| dialog.view != *entity)
                {
                    return;
                }
                match event {
                    SearchViewEvent::Close => browser.close_search_dialog(window, cx),
                    #[cfg(target_os = "linux")]
                    SearchViewEvent::RemoveRosterPreset(revision) => {
                        if !indexed
                            && window.is_visible()
                            && window.is_window_active()
                            && browser.state.is_active_folder_current(&context)
                            && browser
                                .search_dialog
                                .as_ref()
                                .is_some_and(|dialog| !dialog.revealing)
                        {
                            entity.update(cx, |view, cx| view.commit_roster_remove(*revision, cx));
                        }
                    }
                    SearchViewEvent::RevealIndexed(hit) if indexed => {
                        browser.reveal_indexed_result(&context, hit.clone(), window, cx);
                    }
                    SearchViewEvent::RevealIndexed(_) => {}
                    SearchViewEvent::ShowInFolder {
                        parent,
                        path,
                        directory,
                    } if !indexed => {
                        browser
                            .reveal_search_result(&context, parent, path, *directory, window, cx);
                    }
                    SearchViewEvent::ShowInFolder { .. } => {}
                }
            });
        self.search_dialog = Some(SearchDialog {
            scope,
            revealing: false,
            indexed,
            view: view.clone(),
            _subscription: subscription,
        });
        view.update(cx, |view, cx| view.focus_query(window, cx));
        cx.notify();
    }

    pub(super) fn close_search_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_dialog.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn reveal_indexed_result(
        &mut self,
        origin: &ActiveFolderOrigin,
        hit: wanderer_gpui::indexed_search::Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parent = hit.parent().to_owned();
        let selection = hit.path().to_owned();
        let kind = if hit.is_directory() {
            Kind::Folder
        } else {
            Kind::File
        };
        self.read_search_reveal(
            origin,
            parent,
            selection,
            kind,
            move |home| wanderer_gpui::indexed_search::reveal(&home, &hit),
            window,
            cx,
        );
    }

    fn reveal_search_result(
        &mut self,
        origin: &ActiveFolderOrigin,
        parent: &str,
        path: &str,
        directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parent = PathBuf::from(parent);
        let hit = PathBuf::from(path);
        if !parent.starts_with(origin.folder())
            || hit.parent() != Some(parent.as_path())
            || hit
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with('.'))
        {
            return;
        }
        let target = parent.clone();
        let kind = if directory { Kind::Folder } else { Kind::File };
        self.read_search_reveal(
            origin,
            parent,
            hit,
            kind,
            move |home| navigation::read_location(&home, &target),
            window,
            cx,
        );
    }

    fn read_search_reveal(
        &mut self,
        origin: &ActiveFolderOrigin,
        parent: PathBuf,
        hit: PathBuf,
        kind: Kind,
        read: impl FnOnce(PathBuf) -> Result<navigation::Location, String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.is_active_folder_current(origin) {
            self.close_search_dialog(window, cx);
            return;
        }
        let Some(home) = self.home.clone() else {
            return;
        };
        let Some(dialog) = self
            .search_dialog
            .as_mut()
            .filter(|d| d.scope == *origin && !d.revealing)
        else {
            return;
        };
        // Keep this dialog cancellable. A canceled read never starts a
        // navigation request or changes the active folder/filters.
        let view = dialog.view.clone();
        let Some(revision) = view.read(cx).reveal_revision() else {
            return;
        };
        dialog.revealing = true;
        let origin = origin.clone();
        let job = cx.background_executor().spawn(async move { read(home) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(dialog) = this.search_dialog.as_mut().filter(|d| d.view == view) else {
                    return;
                };
                dialog.revealing = false;
                if view.read(cx).reveal_revision() != Some(revision) {
                    return;
                }
                if !this.state.is_active_folder_current(&origin) {
                    this.close_search_dialog(window, cx);
                    return;
                }
                let selected = result.ok().and_then(|folder| {
                    this.state
                        .commit_search_reveal(&origin, folder, &parent, &hit, kind)
                });
                let Some(index) = selected else {
                    view.update(cx, |view, cx| view.report_reveal_failure(cx));
                    return;
                };
                let key @ (pane, _) = origin.key();
                this.find.remove(&key);
                if parent != origin.folder() {
                    this.scroll.remove(&key);
                }
                let width = this.file_width(pane, window);
                let stride = this.zoom[zoom_owner(pane)]
                    .level
                    .geometry(this.state.active().tab().view.layout, width)
                    .columns;
                this.scroll
                    .entry(key)
                    .or_default()
                    .scroll_to_item(index / stride.max(1), ScrollStrategy::Nearest);
                this.close_search_dialog(window, cx);
            });
        })
        .detach();
    }

    pub(super) fn search_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        if self
            .search_dialog
            .as_ref()
            .is_some_and(|dialog| !self.state.is_active_folder_current(&dialog.scope))
        {
            self.close_search_dialog(window, cx);
        }
        let dialog = self.search_dialog.as_ref()?;
        let width = (f32::from(window.bounds().size.width) - 24.).clamp(240., 820.);
        let height = (f32::from(window.bounds().size.height) - 24.).clamp(320., 690.);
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
                    div()
                        .w(px(width))
                        .h(px(height))
                        .border_1()
                        .border_color(rgb(palette.line))
                        .rounded(px(18.))
                        .shadow_lg()
                        .overflow_hidden()
                        .child(dialog.view.clone()),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn location(path: &str) -> wanderer_gpui::navigation::Location {
        wanderer_gpui::navigation::Location {
            name: path.into(),
            display_path: path.into(),
            path: path.into(),
            parent: None,
            crumbs: vec![],
            #[cfg(target_os = "linux")]
            hidden_rows: vec![],
            rows: vec![],
        }
    }
    #[test]
    fn scope_rejects_another_pane_tab_or_folder() {
        let mut panes = Panes::new();
        let read = panes
            .begin(PaneId::Primary, "/one".into(), Intent::Open)
            .unwrap();
        assert!(panes.finish(read, Ok(location("/one"))));
        let scope = panes.active_folder_origin().unwrap();
        assert!(panes.is_active_folder_current(&scope));
        let other = panes.open_split();
        panes.activate(other);
        assert!(!panes.is_active_folder_current(&scope));
        panes.activate(PaneId::Primary);
        panes.primary_mut().open_tab();
        assert!(!panes.is_active_folder_current(&scope));
        panes.primary_mut().activate(scope.key().1);
        let read = panes
            .begin(PaneId::Primary, "/two".into(), Intent::Open)
            .unwrap();
        assert!(!panes.is_active_folder_current(&scope));
        assert!(panes.finish(read, Ok(location("/two"))));
        assert!(!panes.is_active_folder_current(&scope));
    }
}
