//! Browser-owned search dialog. A result is actionable only in its source pane,
//! tab, and confirmed folder; navigation reuses the checked folder reader.
use super::*;
use search_view::{SearchView, SearchViewEvent};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SearchScope {
    pane: PaneId,
    tab: u64,
    folder: PathBuf,
}

impl SearchScope {
    fn current(&self, state: &Panes) -> bool {
        state.active_id() == self.pane
            && state.get(self.pane).is_some_and(|workspace| {
                let tab = workspace.tab();
                tab.id == self.tab
                    && !tab.pending
                    && tab
                        .location
                        .as_ref()
                        .is_some_and(|folder| folder.path == self.folder)
            })
    }
}

pub(super) struct SearchDialog {
    scope: SearchScope,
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
        if self.appimage_dialog.is_some() {
            return;
        }
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        let Some(folder) = tab.location.as_ref().filter(|_| !tab.pending) else {
            return;
        };
        let scope = SearchScope {
            pane,
            tab: tab.id,
            folder: folder.path.clone(),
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
                scope.folder.clone(),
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
                    SearchViewEvent::RevealIndexed(hit) if indexed => {
                        browser.reveal_indexed_result(&context, hit.clone(), window, cx);
                    }
                    SearchViewEvent::RevealIndexed(_) => {}
                    SearchViewEvent::ShowInFolder { parent, path } => {
                        browser.reveal_search_result(&context, parent, path, window, cx);
                    }
                }
            });
        self.search_dialog = Some(SearchDialog {
            scope,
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
        scope: &SearchScope,
        hit: wanderer_gpui::indexed_search::Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !scope.current(&self.state) {
            self.close_search_dialog(window, cx);
            return;
        }
        let pane = scope.pane;
        let width = self.file_width(pane, window);
        let stride = self.zoom[zoom_owner(pane)]
            .level
            .geometry(self.state.active().tab().view.layout, width)
            .columns;
        let parent = hit.parent().to_path_buf();
        let selection = hit.path().to_path_buf();
        self.close_search_dialog(window, cx);
        self.go_in_with_reader(
            pane,
            parent,
            Intent::Open,
            Some((selection, stride)),
            move |home| wanderer_gpui::indexed_search::reveal(&home, &hit),
            cx,
        );
    }

    fn reveal_search_result(
        &mut self,
        source: &SearchScope,
        parent: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !source.current(&self.state) {
            self.close_search_dialog(window, cx);
            return;
        }
        let parent = PathBuf::from(parent);
        let hit = PathBuf::from(path);
        if !parent.starts_with(&source.folder) || hit.parent() != Some(parent.as_path()) {
            return;
        }
        if hit
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.'))
        {
            return;
        }
        let pane = source.pane;
        let width = self.file_width(pane, window);
        let stride = self.zoom[zoom_owner(pane)]
            .level
            .geometry(self.state.active().tab().view.layout, width)
            .columns;
        self.close_search_dialog(window, cx);
        self.go_in_with_reveal(pane, parent, Intent::Open, Some((hit, stride)), cx);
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
            .is_some_and(|dialog| !dialog.scope.current(&self.state))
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
                        .rounded_xl()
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
        let scope = SearchScope {
            pane: PaneId::Primary,
            tab: panes.active().tab().id,
            folder: "/one".into(),
        };
        assert!(scope.current(&panes));
        let other = panes.open_split();
        panes.activate(other);
        assert!(!scope.current(&panes));
        panes.activate(PaneId::Primary);
        panes.primary_mut().open_tab();
        assert!(!scope.current(&panes));
        panes.primary_mut().activate(scope.tab);
        let read = panes
            .begin(PaneId::Primary, "/two".into(), Intent::Open)
            .unwrap();
        assert!(!scope.current(&panes));
        assert!(panes.finish(read, Ok(location("/two"))));
        assert!(!scope.current(&panes));
    }
}
