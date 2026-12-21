//! Explicit local export. Never registers or executes the selected AppImage.
use super::*;
use wanderer_gpui::appimage_desktop;

pub(super) struct AppImageDialog {
    id: u64,
    source: PathBuf,
    folders: Vec<PathBuf>,
    target: usize,
    name: String,
    input: Entity<FindInput>,
    _subscription: Subscription,
    writing: bool,
    created: bool,
    status: Option<String>,
}

impl Browser {
    pub(super) fn appimage_control(&self, row: &Row, cx: &Context<Self>) -> Option<Stateful<Div>> {
        if row.kind != Kind::File || !appimage_desktop::supports(&row.path) {
            return None;
        }
        let source = row.path.clone();
        Some(
            button(cx, "create-desktop", "Create .desktop").on_click(cx.listener(
                move |this, _, window, cx| this.open_appimage_dialog(source.clone(), window, cx),
            )),
        )
    }

    fn open_appimage_dialog(
        &mut self,
        source: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.appimage_dialog.is_some()
            || self.file_action_dialog.is_some()
            || self.search_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
            || self.workspace_dialog.is_some()
            || self.compare_dialog.is_some()
        {
            return;
        }
        let tab = self.state.active().tab();
        if tab.pending
            || tab.chosen.as_ref() != Some(&source)
            || !tab
                .visible_rows()
                .any(|row| row.path == source && row.kind == Kind::File)
        {
            return;
        }
        let Some(default_name) = appimage_desktop::proposed_name(&source) else {
            return;
        };
        let Some(folder) = tab.location.as_ref() else {
            return;
        };
        let mut folders = vec![folder.path.clone()];
        for pane in [Some(PaneId::Primary), self.state.other_id()]
            .into_iter()
            .flatten()
        {
            if let Some(ws) = self.state.get(pane) {
                for tab in &ws.tabs {
                    if let Some(folder) = tab.location.as_ref().filter(|_| !tab.pending)
                        && !folders.contains(&folder.path)
                    {
                        folders.push(folder.path.clone());
                    }
                }
            }
        }
        self.appimage_dialog_id = self
            .appimage_dialog_id
            .checked_add(1)
            .expect("AppImage dialog IDs exhausted");
        let id = self.appimage_dialog_id;
        let input =
            cx.new(|cx| FindInput::new_labeled(default_name.clone(), ".desktop file name", cx));
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, _, event: &FindEvent, window, cx| {
                let Some(dialog) = this
                    .appimage_dialog
                    .as_mut()
                    .filter(|dialog| dialog.id == id && !dialog.writing)
                else {
                    return;
                };
                match event {
                    FindEvent::Changed(value) => {
                        dialog.name = value.clone();
                        dialog.status = None;
                        dialog.created = false;
                        cx.notify();
                    }
                    FindEvent::Done => this.export_appimage(cx),
                    FindEvent::Dismiss => this.close_appimage_dialog(window, cx),
                    FindEvent::Active => {}
                }
            },
        );
        self.sort_menu = None;
        self.appimage_dialog = Some(AppImageDialog {
            id,
            source,
            folders,
            target: 0,
            input: input.clone(),
            name: default_name,
            _subscription: subscription,
            writing: false,
            created: false,
            status: None,
        });
        input.read(cx).focus.clone().focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_appimage_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .appimage_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.writing)
        {
            return;
        }
        if self.appimage_dialog.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn export_appimage(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .appimage_dialog
            .as_mut()
            .filter(|d| !d.writing && !d.created)
        else {
            return;
        };
        let Some(target) = dialog.folders.get(dialog.target).cloned() else {
            return;
        };
        let Some(source) = dialog.source.to_str().map(str::to_owned) else {
            return;
        };
        let name = dialog.name.clone();
        let id = dialog.id;
        dialog.writing = true;
        dialog.status = None;
        let job = cx.background_executor().spawn(async move {
            let result = appimage_desktop::create(&source, &target, &name);
            (result, target)
        });
        cx.spawn(async move |browser, cx| {
            let (result, target) = job.await;
            let _ = browser.update(cx, |this, cx| {
                let Some(dialog) = this
                    .appimage_dialog
                    .as_mut()
                    .filter(|dialog| dialog.id == id)
                else {
                    return;
                };
                dialog.writing = false;
                match result {
                    Ok(_) => {
                        dialog.created = true;
                        dialog.status = Some("Desktop file created.".into());
                    }
                    Err(message) => dialog.status = Some(message),
                }
                if dialog.created {
                    for pane in [Some(PaneId::Primary), this.state.other_id()]
                        .into_iter()
                        .flatten()
                    {
                        let tab = this.state.get(pane).map(|model| model.tab());
                        if tab.is_some_and(|tab| {
                            !tab.pending
                                && tab
                                    .location
                                    .as_ref()
                                    .is_some_and(|folder| folder.path == target)
                        }) {
                            this.go_in(pane, target.clone(), Intent::Refresh, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn appimage_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let dialog = self.appimage_dialog.as_ref()?;
        let w = (f32::from(window.viewport_size().width) - 24.).clamp(240., 560.);
        let h = (f32::from(window.viewport_size().height) - 24.).clamp(240., 460.);
        let source_name = dialog.source.file_name()?.to_string_lossy().into_owned();
        let status = dialog.status.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .key_context("AppImageExport")
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(cx, palette.inspector)
                        .w(px(w))
                        .max_h(px(h))
                        .overflow_hidden()
                        .shadow_lg()
                        .child(
                            div()
                                .px_4()
                                .h(px(48.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .border_b_1()
                                .border_color(rgb(palette.line))
                                .child(div().text_lg().child("Create .desktop file"))
                                .when(!dialog.writing, |head| {
                                    head.child(
                                        button(cx, "close-appimage-export", "Close").on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.close_appimage_dialog(window, cx)
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id("appimage-export-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_color(rgb(palette.muted))
                                        .truncate()
                                        .child(source_name),
                                )
                                .child(div().child("Save to"))
                                .children(dialog.folders.iter().enumerate().map(|(i, path)| {
                                    let label = self
                                        .home
                                        .as_ref()
                                        .and_then(|home| path.strip_prefix(home).ok())
                                        .map_or_else(
                                            || path.display().to_string(),
                                            |rel| format!("~/{}", rel.display()),
                                        );
                                    button(cx, ("appimage-destination", i), label)
                                        .aria_selected(dialog.target == i)
                                        .when(dialog.target == i, |choice| {
                                            choice.bg(rgb(palette.accent_soft))
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(d) =
                                                this.appimage_dialog.as_mut().filter(|d| !d.writing)
                                            {
                                                d.target = i;
                                                d.created = false;
                                                d.status = None;
                                                cx.notify();
                                            }
                                        }))
                                }))
                                .child(
                                    div()
                                        .h(px(34.))
                                        .rounded_md()
                                        .px_2()
                                        .bg(rgb(palette.canvas))
                                        .border_1()
                                        .border_color(rgb(palette.line))
                                        .child(dialog.input.clone()),
                                )
                                .when(!dialog.writing && !dialog.created, |view| {
                                    view.child(
                                        button(cx, "save-desktop-entry", "Create file").on_click(
                                            cx.listener(|this, _, _, cx| this.export_appimage(cx)),
                                        ),
                                    )
                                })
                                .when(dialog.writing, |view| view.child("Writing desktop file…"))
                                .when_some(status, |view, status| {
                                    view.child(div().text_color(rgb(palette.muted)).child(status))
                                }),
                        ),
                ),
        )
    }
}
