use super::*;
use wanderer_gpui::file_activity::{ActivityStore, History};

pub(super) struct FileActivity {
    id: u64,
    loaded: Option<Result<History, String>>,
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
        self.file_activity = Some(FileActivity { id, loaded: None });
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
        if self.file_activity.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn file_activity_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let activity = self.file_activity.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(180., 660.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(200., 580.);
        let status = match &activity.loaded {
            None => Some("Loading file activity…".to_owned()),
            Some(Err(error)) => Some(error.clone()),
            Some(Ok(history)) if history.newest_first().next().is_none() => {
                Some("No file activity yet".to_owned())
            }
            _ => None,
        };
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
                .bg(rgba(0x000000b0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(DETAILS)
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
                                .border_color(rgb(LINE))
                                .child(div().text_lg().child("File activity"))
                                .child(button("close-activity", "Close").on_click(cx.listener(
                                    |this, _, window, cx| this.close_file_activity(window, cx),
                                ))),
                        )
                        .child(
                            div()
                                .id("file-activity-scroll")
                                .flex_1()
                                .overflow_y_scroll()
                                .min_h_0()
                                .p_4()
                                .when_some(status, |body, status| {
                                    body.child(div().text_color(rgb(MUTED)).child(status))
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
                                            _ => "Move failed",
                                        };
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .py_3()
                                            .border_b_1()
                                            .border_color(rgb(LINE))
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .gap_2()
                                                    .child(kind)
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(MUTED))
                                                            .child(time),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(rgb(MUTED))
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
                                                        .text_color(rgb(MUTED))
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
