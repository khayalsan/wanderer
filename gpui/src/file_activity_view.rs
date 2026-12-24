use super::*;
use gpui::{ClickEvent, KeyDownEvent, KeyUpEvent, Pixels, Point, ScrollHandle};
use wanderer_gpui::file_activity::{ActivityStore, History, Receipt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RecordKey {
    dialog: u64,
    snapshot: u64,
    ordinal: usize,
}

struct RecordDisclosure {
    snapshot: u64,
    expanded: Option<usize>,
    cursor: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
    // The outer value owns a physical Enter press; the inner receipt may
    // be revoked without exposing a held Enter to the workspace below.
    enter: Option<Option<(RecordKey, Point<Pixels>)>>,
    close_on_release: bool,
    _focus_leases: [Subscription; 2],
}

impl RecordDisclosure {
    fn new(dialog: u64, window: &mut Window, cx: &mut Context<Browser>) -> Self {
        let focus = cx.focus_handle().tab_stop(false);
        let activation = cx.observe_window_activation(window, move |this, window, cx| {
            let Some(activity) = this.file_activity.as_mut().filter(|a| a.id == dialog) else {
                return;
            };
            if !window.is_window_active() {
                activity.disclosure.revoke();
            } else if activity.disclosure.enter.is_some() {
                // A native release may have gone to a different window.
                // Relock this exact modal before any returning Enter reaches
                // file actions, even if its previous row lost logical focus.
                this.file_activity_focus.focus(window, cx);
            }
        });
        let blur = cx.on_blur(&focus, window, move |this, _, _| {
            if let Some(activity) = this.file_activity.as_mut().filter(|a| a.id == dialog) {
                activity.disclosure.revoke();
            }
        });
        Self {
            snapshot: 0,
            expanded: None,
            cursor: 0,
            focus,
            scroll: Default::default(),
            enter: None,
            close_on_release: false,
            _focus_leases: [activation, blur],
        }
    }

    fn replace_snapshot(&mut self) {
        self.snapshot = self
            .snapshot
            .checked_add(1)
            .expect("activity snapshots exhausted");
        self.expanded = None;
        self.cursor = 0;
        self.scroll = Default::default();
        self.revoke();
    }

    fn revoke(&mut self) {
        if let Some(press) = &mut self.enter {
            *press = None;
        }
    }
}

pub(super) struct FileActivity {
    id: u64,
    loaded: Option<Result<History, String>>,
    confirm: bool,
    clearing: bool,
    status: Option<String>,
    confirm_focus: [FocusHandle; 2],
    disclosure: RecordDisclosure,
}

impl FileActivity {
    fn record_key(&self, ordinal: usize) -> Option<RecordKey> {
        if self.confirm || self.clearing || self.disclosure.close_on_release {
            return None;
        }
        self.loaded
            .as_ref()?
            .as_ref()
            .ok()?
            .newest_first()
            .nth(ordinal)?;
        Some(RecordKey {
            dialog: self.id,
            snapshot: self.disclosure.snapshot,
            ordinal,
        })
    }

    fn accept_record(&mut self, key: RecordKey) -> bool {
        let Some(expanded) =
            next_expanded(self.disclosure.expanded, self.record_key(key.ordinal), key)
        else {
            return false;
        };
        self.disclosure.cursor = key.ordinal;
        self.disclosure.expanded = expanded;
        true
    }
}

fn next_expanded(
    expanded: Option<usize>,
    live: Option<RecordKey>,
    requested: RecordKey,
) -> Option<Option<usize>> {
    (live == Some(requested))
        .then_some((expanded != Some(requested.ordinal)).then_some(requested.ordinal))
}

#[derive(Debug, PartialEq, Eq)]
struct Labels {
    title: &'static str,
    source: &'static str,
    destination: &'static str,
    note: &'static str,
}

fn record_labels(record: &Receipt) -> Labels {
    let failed = record.error.is_some();
    // Version-one batch receipts store the exact summary grammar. Keep that
    // label without changing the wire format or treating display text as a path.
    let batch = record.action == "Rename" && record.destination
        .strip_suffix(" names changed")
        .and_then(|value| value.split_once(" of "))
        .and_then(|(changed, total)| Some((changed.parse::<u16>().ok()?, total.parse::<u16>().ok()?)))
        .is_some_and(|(changed, total)| changed <= total);
    let title = match (record.action.as_str(), failed) {
        ("Copy", false) => "Copied",
        ("Move", false) => "Moved",
        ("Copy", true) => "Copy failed",
        ("Move", true) => "Move failed",
        ("Rename", false) if batch => "Batch rename",
        ("Rename", true) if batch => "Batch rename needs review",
        ("Rename", false) => "Renamed",
        ("Rename", true) => "Rename needs review",
        _ => "File operation",
    };
    if batch {
        Labels {
            title,
            source: "Folder",
            destination: "Summary",
            note: "Note",
        }
    } else {
        Labels {
            title,
            source: "From",
            destination: if failed {
                "Requested destination"
            } else {
                "To"
            },
            note: "Error",
        }
    }
}

fn labelled_field(label: &'static str, value: &str, muted: u32) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1()
        .child(div().text_xs().text_color(rgb(muted)).child(label))
        // This is the entire *stored display label*, not a reconstructed
        // path. Native wrapping breaks long tokens at grapheme boundaries.
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_sm()
                .whitespace_normal()
                .child(value.to_owned()),
        )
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
            disclosure: RecordDisclosure::new(id, window, cx),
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
                    activity.disclosure.replace_snapshot();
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
        if let Some(activity) = &mut self.file_activity
            && activity.disclosure.enter.is_some()
        {
            activity.disclosure.revoke();
            activity.disclosure.close_on_release = true;
            // Pending close removes the record's interactive focus node.
            // Keep the next physical release on the rendered modal path.
            self.file_activity_focus.focus(window, cx);
            cx.notify();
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
        if activity.disclosure.enter.is_some() {
            activity.disclosure.revoke();
            return;
        }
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
                        activity.disclosure.replace_snapshot();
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

    fn activity_record_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(activity) = &mut self.file_activity else {
            return;
        };
        if activity.confirm {
            // Preserve the existing confirmation trap and actions.
            if event.keystroke.key == "tab" {
                let index = usize::from(activity.confirm_focus[0].is_focused(window));
                activity.confirm_focus[index].focus(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if activity.clearing {
            return;
        }
        let key = event.keystroke.key.as_str();
        let row = activity.disclosure.focus.is_focused(window);
        let root = self.file_activity_focus.is_focused(window);
        if key == "enter" && (row || root || activity.disclosure.enter.is_some()) {
            if !event.is_held && activity.disclosure.enter.is_none() {
                let key =
                    if !event.keystroke.modifiers.modified() && row && window.is_window_active() {
                        activity.record_key(activity.disclosure.cursor)
                    } else {
                        None
                    };
                activity.disclosure.enter =
                    Some(key.map(|k| (k, activity.disclosure.scroll.offset())));
            } else if event.keystroke.modifiers.modified() {
                activity.disclosure.revoke();
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        activity.disclosure.revoke();
        let mods = event.keystroke.modifiers;
        if key == "tab" && !mods.alt && !mods.control && !mods.function && !mods.platform {
            if row {
                self.file_activity_focus.focus(window, cx);
            } else if root && activity.record_key(activity.disclosure.cursor).is_some() {
                activity.disclosure.focus.focus(window, cx);
                // Direct scroll child zero is the existing status (possibly empty).
                activity
                    .disclosure
                    .scroll
                    .scroll_to_item(activity.disclosure.cursor + 1);
            } else {
                return;
            }
        } else if row && !mods.modified() {
            let next = match key {
                "up" => activity.disclosure.cursor.saturating_sub(1),
                "down" => activity.disclosure.cursor + 1,
                "space" => {
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            };
            if activity.record_key(next).is_some() {
                activity.disclosure.cursor = next;
                activity.disclosure.scroll.scroll_to_item(next + 1);
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn activity_record_key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "enter" {
            return;
        }
        let Some(activity) = &mut self.file_activity else {
            return;
        };
        let Some(press) = activity.disclosure.enter.take() else {
            return;
        };
        window.prevent_default();
        cx.stop_propagation();
        if std::mem::take(&mut activity.disclosure.close_on_release) {
            self.close_file_activity(window, cx);
        } else if let Some((key, offset)) = press
            && !event.keystroke.modifiers.modified()
            && window.is_window_active()
            && activity.disclosure.focus.is_focused(window)
            && activity.disclosure.cursor == key.ordinal
            && activity.disclosure.scroll.offset() == offset
            && activity.accept_record(key)
        {
            cx.notify();
        }
    }

    fn activity_record(
        &self,
        activity: &FileActivity,
        ordinal: usize,
        record: &Receipt,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let labels = record_labels(record);
        let expanded = activity.disclosure.expanded == Some(ordinal);
        let time = i64::try_from(record.unix_seconds)
            .ok()
            .and_then(|unix| chrono::DateTime::<chrono::Utc>::from_timestamp(unix, 0))
            .map_or_else(
                || "Date unavailable".to_owned(),
                |time| {
                    time.with_timezone(&chrono::Local)
                        .format("%b %e, %Y · %H:%M")
                        .to_string()
                },
            );
        let key = activity.record_key(ordinal);
        let header = div()
            .id(("activity-record-summary", ordinal))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .py_1()
            .px_2()
            .rounded_md()
            .when_some(key, |header, key| {
                header
                    .role(gpui::Role::Button)
                    .aria_expanded(expanded)
                    .aria_label(format!("{} · {}", labels.title, time))
                    .aria_keyshortcuts("Enter")
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.file_hover)))
                    .focus_visible(|style| style.bg(rgb(palette.file_hover)))
                    .when(activity.disclosure.cursor == ordinal, |row| {
                        row.track_focus(&activity.disclosure.focus)
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if !matches!(event, ClickEvent::Mouse(e)
                            if e.down.button == gpui::MouseButton::Left
                               && e.up.button == gpui::MouseButton::Left
                               && !e.down.modifiers.modified() && !e.up.modifiers.modified()
                               && !e.down.first_mouse)
                            || !window.is_window_active()
                        {
                            return;
                        }
                        if let Some(activity) = &mut this.file_activity
                            && activity.disclosure.enter.is_none()
                            && activity.accept_record(key)
                        {
                            activity.disclosure.focus.focus(window, cx);
                            cx.notify();
                        }
                    }))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(if expanded { "▾" } else { "›" }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(if record.error.is_some() {
                                palette.warning()
                            } else {
                                palette.ink
                            }))
                            .child(labels.title),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child(time),
            );
        div()
            .id(("activity-record", ordinal))
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(4.))
            .py(px(7.))
            .border_b_1()
            .border_color(rgb(palette.line))
            .child(header)
            .when(expanded, |entry| {
                entry.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .gap_2()
                        .px_2()
                        .pb_2()
                        .child(labelled_field(labels.source, &record.source, palette.muted))
                        .child(labelled_field(
                            labels.destination,
                            &record.destination,
                            palette.muted,
                        ))
                        .when_some(record.error.as_deref(), |detail, note| {
                            detail.child(labelled_field(labels.note, note, palette.warning()))
                        }),
                )
            })
            .when(!expanded, |entry| {
                entry
                    .child(
                        div()
                            .truncate()
                            .px_2()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(record.source.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .px_2()
                            .text_xs()
                            .child(record.destination.clone()),
                    )
                    .when_some(record.error.clone(), |entry, note| {
                        entry.child(
                            div()
                                .truncate()
                                .px_2()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child(note),
                        )
                    })
            })
    }

    pub(super) fn file_activity_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let activity = self.file_activity.as_ref()?;
        let status = activity
            .disclosure
            .close_on_release
            .then(|| {
                "Release Enter to close. If it’s already up, press and release again.".to_owned()
            })
            .or_else(|| activity.status.clone())
            .or_else(|| match &activity.loaded {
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
        let width = (f32::from(window.viewport_size().width) - 36.).clamp(180., 660.);
        // The 1.5 activity sheet grows with its records, then scrolls. Leave
        // empty and confirmation states compact rather than filling the view.
        let record_count = records.map_or(0, |history| history.newest_first().count());
        let desired_height = if activity.confirm || activity.clearing {
            216.
        } else {
            120. + 68. * record_count.min(7) as f32
        };
        let height = desired_height
            .max(180.)
            .min((f32::from(window.viewport_size().height) - 36.).max(160.))
            .min(640.);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .key_context("FileActivity")
                .track_focus(&self.file_activity_focus)
                .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                    if let Some(activity) = &mut this.file_activity {
                        activity.disclosure.revoke();
                    }
                }))
                .on_key_down(cx.listener(Self::activity_record_key_down))
                .on_key_up(cx.listener(Self::activity_record_key_up))
                .on_modifiers_changed(cx.listener(
                    |this, event: &gpui::ModifiersChangedEvent, _, _| {
                        if event.modifiers.modified()
                            && let Some(activity) = &mut this.file_activity
                        {
                            activity.disclosure.revoke();
                        }
                    },
                ))
                .bg(rgba(palette.scrim))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel(cx, palette.canvas)
                        .id(("file-activity-dialog", activity.id))
                        .w(px(width))
                        .h(px(height))
                        .overflow_hidden()
                        .rounded(px(16.))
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
                                .child(
                                    div()
                                        .text_size(px(17.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("File activity"),
                                )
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
                                .id(("file-activity-snapshot", activity.disclosure.snapshot))
                                .flex_1()
                                .overflow_y_scroll()
                                .min_h_0()
                                .px_4()
                                .py(px(10.))
                                .track_scroll(&activity.disclosure.scroll)
                                .on_scroll(cx.listener(|this, _, _, _| {
                                    if let Some(activity) = &mut this.file_activity {
                                        activity.disclosure.revoke();
                                    }
                                }))
                                .child(div().when_some(status, |body, status| {
                                    body.text_color(rgb(palette.muted)).child(status)
                                }))
                                .children(
                                    records
                                        .into_iter()
                                        .flat_map(|r| r.newest_first())
                                        .enumerate()
                                        .map(|(ordinal, record)| {
                                            self.activity_record(activity, ordinal, record, cx)
                                        }),
                                ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disclosure_keeps_identical_summaries_on_their_own_snapshot_ordinal() {
        let newest = RecordKey {
            dialog: 4,
            snapshot: 1,
            ordinal: 0,
        };
        let older = RecordKey {
            ordinal: 2,
            ..newest
        };
        assert_eq!(next_expanded(None, Some(newest), newest), Some(Some(0)));
        assert_eq!(next_expanded(Some(0), Some(older), older), Some(Some(2)));
        assert_eq!(next_expanded(Some(2), Some(older), older), Some(None));
        assert_eq!(next_expanded(Some(0), Some(newest), older), None);
        assert_eq!(
            next_expanded(
                Some(0),
                Some(RecordKey {
                    dialog: 5,
                    ..newest
                }),
                newest
            ),
            None
        );
        assert_eq!(
            next_expanded(
                Some(0),
                Some(RecordKey {
                    snapshot: 2,
                    ..newest
                }),
                newest
            ),
            None
        );
        assert_eq!(next_expanded(Some(0), None, newest), None);
    }

    #[test]
    fn stored_failed_targets_and_rename_summaries_are_not_successful_destinations() {
        let mut record = Receipt {
            unix_seconds: 1,
            action: "Copy".into(),
            source: "~/before".into(),
            destination: "~/requested".into(),
            error: None,
        };
        assert_eq!(record_labels(&record).destination, "To");
        record.error = Some("No change recorded".into());
        assert_eq!(record_labels(&record).destination, "Requested destination");
        assert_eq!(record_labels(&record).title, "Copy failed");
        record.action = "Rename".into();
        record.destination = "1 of 3 names changed".into();
        assert_eq!(
            record_labels(&record),
            Labels {
                title: "Batch rename needs review",
                source: "Folder",
                destination: "Summary",
                note: "Note",
            }
        );
        assert_eq!(record.destination, "1 of 3 names changed");

        record.destination = "~/Review/1 of 3 names changed".into();
        record.error = None;
        assert_eq!(
            record_labels(&record),
            Labels {
                title: "Renamed",
                source: "From",
                destination: "To",
                note: "Error",
            }
        );
    }
}
