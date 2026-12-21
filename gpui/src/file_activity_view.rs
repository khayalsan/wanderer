use super::*;
use wanderer_gpui::file_activity::{ActivityStore, History};

pub(super) struct FileActivity {
    id: u64,
    loaded: Option<Result<History, String>>,
    confirm: bool,
    clearing: bool,
    status: Option<String>,
    confirm_focus: [FocusHandle; 2],
}

impl Browser {
    pub(super) fn open_file_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_activity.is_some()
            || self.file_action_dialog.is_some()
            || self.quick_preview.is_some()
            || self.search_dialog.is_some()
        {
            return;
        }
        self.file_activity_id = self
            .file_activity_id
            .checked_add(1)
            .expect("activity IDs exhausted");
        let id = self.file_activity_id;
        self.file_activity = Some(FileActivity {
            id,
            loaded: None,
            confirm: false,
            clearing: false,
            status: None,
            confirm_focus: std::array::from_fn(|_| cx.focus_handle()),
        });
        self.file_activity_focus.focus(window, cx);
        self.sort_menu = None;
        let store = ActivityStore::for_user(self.home.as_deref());
        let worker = cx.background_executor().spawn(async move {
            store
                .ok_or("File activity is unavailable for this profile".to_owned())?
                .load()
                .map(|history| history.unwrap_or_default())
                .map_err(|_| "File activity could not be read".to_owned())
        });
        cx.spawn(async move |browser, cx| {
            let loaded = worker.await;
            let _ = browser.update(cx, |browser, cx| {
                if let Some(activity) = browser.file_activity.as_mut().filter(|a| a.id == id) {
                    activity.loaded = Some(loaded);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_file_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_activity.as_ref().is_some_and(|a| a.clearing) {
            return;
        }
        if let Some(activity) = self.file_activity.as_mut().filter(|a| a.confirm) {
            activity.confirm = false;
            self.file_activity_focus.focus(window, cx);
            cx.notify();
            return;
        }
        if self.file_activity.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn confirm_clear_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(activity) = self.file_activity.as_mut().filter(|a| !a.clearing) else {
            return;
        };
        if !activity
            .loaded
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .is_some_and(|h| h.newest_first().next().is_some())
        {
            return;
        }
        activity.confirm = true;
        activity.status = None;
        activity.confirm_focus[0].focus(window, cx);
        cx.notify();
    }

    fn clear_file_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(activity) = self
            .file_activity
            .as_mut()
            .filter(|a| a.confirm && !a.clearing)
        else {
            return;
        };
        let Some(history) = activity
            .loaded
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .cloned()
        else {
            return;
        };
        let Some(store) = ActivityStore::for_user(self.home.as_deref()) else {
            return;
        };
        let id = activity.id;
        activity.clearing = true;
        activity.confirm = false;
        self.file_activity_focus.focus(window, cx);
        let task = cx
            .background_executor()
            .spawn(async move { store.clear_reviewed(&history) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = task.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let Some(activity) = this.file_activity.as_mut().filter(|a| a.id == id) else {
                    return;
                };
                activity.clearing = false;
                activity.status = Some(match result {
                    Ok(()) => {
                        activity.loaded = Some(Ok(History::default()));
                        "Activity history cleared.".into()
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        "Activity changed. Reopen this list before clearing it.".into()
                    }
                    Err(_) => "Could not clear activity. Your entries were kept.".into(),
                });
                this.file_activity_focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn file_activity_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let activity = self.file_activity.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(180., 660.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(200., 580.);
        let status = activity.status.clone().or_else(|| match &activity.loaded {
            None => Some("Loading file activity…".to_owned()),
            Some(Err(error)) => Some(error.clone()),
            Some(Ok(history)) if history.newest_first().next().is_none() => {
                Some("No file activity yet".to_owned())
            }
            _ => None,
        });
        let records = activity
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.as_ref().ok());
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .key_context("FileActivity")
                .track_focus(&self.file_activity_focus)
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    let Some(activity) = this.file_activity.as_ref().filter(|a| a.confirm) else {
                        return;
                    };
                    if event.keystroke.key == "tab" {
                        let index = usize::from(activity.confirm_focus[0].is_focused(window));
                        activity.confirm_focus[index].focus(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(cx, palette.inspector)
                        .w(px(width))
                        .h(px(height))
                        .overflow_hidden()
                        .shadow_lg()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_4()
                                .h(px(49.))
                                .flex_shrink_0()
                                .border_b_1()
                                .border_color(rgb(palette.line))
                                .child(div().text_lg().child("File activity"))
                                .when(
                                    !activity.confirm
                                        && !activity.clearing
                                        && records.is_some_and(|history| {
                                            history.newest_first().next().is_some()
                                        }),
                                    |header| {
                                        header.child(
                                            button(cx, "ask-clear-activity", "Clear history")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.confirm_clear_activity(window, cx)
                                                })),
                                        )
                                    },
                                )
                                .when(!activity.clearing, |header| {
                                    header.child(button(cx, "close-activity", "Close").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.close_file_activity(window, cx)
                                        }),
                                    ))
                                }),
                        )
                        .when(activity.confirm, |panel| {
                            panel.child(
                                div()
                                    .p_4()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child("Clear this activity history?")
                                    .child(
                                        div().text_xs().text_color(rgb(palette.muted)).child(
                                            "Files and batch recovery records won’t change.",
                                        ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap_2()
                                            .child(
                                                button(cx, "cancel-clear-activity", "Cancel")
                                                    .track_focus(&activity.confirm_focus[0])
                                                    .role(gpui::Role::Button)
                                                    .focus(|row| row.bg(rgb(palette.file_hover)))
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.close_file_activity(window, cx)
                                                        },
                                                    )),
                                            )
                                            .child(
                                                button(
                                                    cx,
                                                    "confirm-clear-activity",
                                                    "Clear history",
                                                )
                                                .track_focus(&activity.confirm_focus[1])
                                                .role(gpui::Role::Button)
                                                .focus(|row| row.bg(rgb(palette.file_hover)))
                                                .text_color(rgb(palette.warning()))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.clear_file_activity(window, cx)
                                                })),
                                            ),
                                    ),
                            )
                        })
                        .when(activity.clearing, |panel| {
                            panel.child(div().p_4().child("Clearing activity…"))
                        })
                        .child(
                            div()
                                .id("file-activity-scroll")
                                .flex_1()
                                .overflow_y_scroll()
                                .min_h_0()
                                .p_4()
                                .when_some(status, |body, status| {
                                    body.child(div().text_color(rgb(palette.muted)).child(status))
                                })
                                .children(records.into_iter().flat_map(|r| r.newest_first()).map(
                                    |record| {
                                        let time = i64::try_from(record.unix_seconds)
                                            .ok()
                                            .and_then(|unix| {
                                                chrono::DateTime::<chrono::Utc>::from_timestamp(
                                                    unix, 0,
                                                )
                                            })
                                            .map_or_else(String::new, |time| {
                                                time.with_timezone(&chrono::Local)
                                                    .format("%b %e · %H:%M")
                                                    .to_string()
                                            });
                                        let kind = match (
                                            record.action.as_str(),
                                            record.error.is_some(),
                                        ) {
                                            ("Copy", false) => "Copied",
                                            ("Move", false) => "Moved",
                                            ("Copy", true) => "Copy failed",
                                            ("Rename", false) => "Batch rename",
                                            ("Rename", true) => "Batch rename needs review",
                                            _ => "Move failed",
                                        };
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .py_3()
                                            .border_b_1()
                                            .border_color(rgb(palette.line))
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .gap_2()
                                                    .child(kind)
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(palette.muted))
                                                            .child(time),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(rgb(palette.muted))
                                                    .child(record.source.clone()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .child(record.destination.clone()),
                                            )
                                            .when_some(record.error.clone(), |entry, error| {
                                                entry.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(palette.muted))
                                                        .child(error),
                                                )
                                            })
                                    },
                                )),
                        ),
                ),
        )
    }
}
