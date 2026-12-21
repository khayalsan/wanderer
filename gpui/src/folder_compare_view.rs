use super::*;
use wanderer_gpui::folder_compare::{self, Pair, ResultKind};

const PAGE: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterChoice {
    Differences,
    Kind(ResultKind),
    All,
}

const FILTERS: [FilterChoice; 7] = [
    FilterChoice::Differences,
    FilterChoice::Kind(ResultKind::LeftOnly),
    FilterChoice::Kind(ResultKind::RightOnly),
    FilterChoice::Kind(ResultKind::Different),
    FilterChoice::Kind(ResultKind::NotCompared),
    FilterChoice::Kind(ResultKind::SameMetadata),
    FilterChoice::All,
];

impl FilterChoice {
    fn contains(self, kind: ResultKind) -> bool {
        match self {
            Self::Differences => kind.difference(),
            Self::Kind(filter) => kind == filter,
            Self::All => true,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Differences => "Differences",
            Self::Kind(kind) => kind.label(),
            Self::All => "All names",
        }
    }
}

pub(super) struct CompareDialog {
    id: u64,
    left: String,
    right: String,
    rows: Option<Vec<Pair>>,
    totals: [usize; 7],
    filter: FilterChoice,
    page: usize,
}

impl Browser {
    fn compare_folders(
        &self,
    ) -> Option<(
        std::sync::Arc<navigation::Location>,
        std::sync::Arc<navigation::Location>,
    )> {
        let left = self.state.primary().tab();
        let right = self.state.get(self.state.other_id()?)?.tab();
        let left = left.location.as_ref().filter(|_| !left.pending)?;
        let right = right.location.as_ref().filter(|_| !right.pending)?;
        (left.path != right.path).then(|| (left.clone(), right.clone()))
    }

    pub(super) fn can_compare(&self) -> bool {
        self.compare_folders().is_some()
    }

    pub(super) fn open_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compare_dialog.is_some()
            || self.file_action_dialog.is_some()
            || self.search_dialog.is_some()
            || self.quick_preview.is_some()
            || self.file_activity.is_some()
            || self.workspace_dialog.is_some()
        {
            return;
        }
        let Some((left, right)) = self.compare_folders() else {
            return;
        };
        let label = |path: &std::path::Path| {
            self.home
                .as_ref()
                .and_then(|home| path.strip_prefix(home).ok())
                .map_or_else(
                    || path.display().to_string(),
                    |relative| format!("~{}{}", std::path::MAIN_SEPARATOR, relative.display()),
                )
        };
        self.compare_id = self
            .compare_id
            .checked_add(1)
            .expect("compare IDs exhausted");
        let id = self.compare_id;
        self.compare_dialog = Some(CompareDialog {
            id,
            left: label(&left.path),
            right: label(&right.path),
            rows: None,
            totals: [0; 7],
            filter: FilterChoice::Differences,
            page: 0,
        });
        self.sort_menu = None;
        self.compare_focus.focus(window, cx);
        let job = cx.background_executor().spawn(async move {
            let rows = folder_compare::compare(&left.rows, &right.rows);
            let mut totals = [0; 7];
            for row in &rows {
                for (i, filter) in FILTERS.into_iter().enumerate() {
                    if filter.contains(row.kind) {
                        totals[i] += 1;
                    }
                }
            }
            (rows, totals)
        });
        cx.spawn(async move |browser, cx| {
            let (rows, totals) = job.await;
            let _ = browser.update(cx, |this, cx| {
                let Some(dialog) = this
                    .compare_dialog
                    .as_mut()
                    .filter(|dialog| dialog.id == id)
                else {
                    return;
                };
                dialog.rows = Some(rows);
                dialog.totals = totals;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compare_dialog.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn compare_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let dialog = self.compare_dialog.as_ref()?;
        let w = (f32::from(window.viewport_size().width) - 24.).clamp(260., 860.);
        let h = (f32::from(window.viewport_size().height) - 24.).clamp(250., 600.);
        let count = dialog.totals[FILTERS
            .iter()
            .position(|choice| *choice == dialog.filter)
            .unwrap_or(0)];
        let first = dialog.page * PAGE;
        let more = count > first + PAGE;
        let column = |value: String| div().flex_1().min_w_0().truncate().child(value);
        let rows = dialog
            .rows
            .iter()
            .flatten()
            .filter(|row| dialog.filter.contains(row.kind))
            .skip(first)
            .take(PAGE)
            .map(|row| {
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(palette.line))
                    .py_2()
                    .child(column(row.name.clone()))
                    .child(column(row.left.clone()).text_color(rgb(palette.muted)))
                    .child(column(row.right.clone()).text_color(rgb(palette.muted)))
                    .child(column(row.kind.label().into()).text_color(rgb(
                        if row.kind.difference() {
                            palette.accent
                        } else {
                            palette.muted
                        },
                    )))
            });
        let page_label = if count == 0 {
            "0 names".into()
        } else {
            format!(
                "{}–{} of {} names",
                first + 1,
                (first + PAGE).min(count),
                count
            )
        };

        Some(div().absolute().inset_0().occlude().key_context("CompareFolders").track_focus(&self.compare_focus)
            .bg(rgba(palette.scrim)).flex().items_center().justify_center()
            .child(panel(cx, palette.inspector).w(px(w)).h(px(h)).overflow_hidden().shadow_lg()
                .child(div().px_4().h(px(48.)).flex_shrink_0().flex().items_center().justify_between()
                    .border_b_1().border_color(rgb(palette.line)).child(div().text_lg().child("Compare folders"))
                    .child(button(cx, "close-compare", "Close").on_click(cx.listener(|this, _, window, cx| this.close_compare(window, cx)))))
                .child(div().px_4().pt_3().flex_shrink_0().flex().gap_3()
                    .child(column(format!("Left: {}", dialog.left)))
                    .child(column(format!("Right: {}", dialog.right))))
                .child(div().px_4().py_2().flex_shrink_0().text_xs().text_color(rgb(palette.muted)).child("Direct children only. Matches use size and modified time, not file contents."))
                .child(div().px_3().pb_2().flex_shrink_0().flex().flex_wrap().gap_1()
                    .children(FILTERS.into_iter().enumerate().map(|(i, filter)| {
                        button(cx, ("compare-filter", i), format!("{} ({})", filter.label(), dialog.totals[i]))
                            .aria_selected(filter == dialog.filter)
                            .when(filter == dialog.filter, |selected| selected.bg(rgb(palette.accent_soft)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(dialog)= &mut this.compare_dialog {
                                    dialog.filter=filter; dialog.page=0; cx.notify();
                                }
                            }))
                    })))
                .child(div().flex_shrink_0().flex().gap_3().px_4().py_1().bg(rgb(palette.toolbar)).text_color(rgb(palette.muted))
                    .children(["Name","Left","Right","Result"].into_iter().map(|s| column(s.into()))))
                .child(div().id(("compare-scroll", dialog.page)).flex_1().min_h_0().overflow_y_scroll().px_4()
                    .when(dialog.rows.is_none(), |body| body.child(div().py_3().child("Comparing folders…")))
                    .when(dialog.rows.is_some() && count == 0, |body| body.child(div().py_3().child(
                        if dialog.filter == FilterChoice::Differences { "No differences in the compared entries." } else { "No names in this group." }
                    )))
                    .children(rows))
                .child(div().px_4().h(px(38.)).flex_shrink_0().flex().items_center().gap_2()
                    .border_t_1().border_color(rgb(palette.line))
                    .child(div().flex_1().text_xs().text_color(rgb(palette.muted)).child(page_label))
                    .when(dialog.page > 0, |bar| bar.child(button(cx, "compare-prev","Previous").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(dialog)= &mut this.compare_dialog { dialog.page=dialog.page.saturating_sub(1); cx.notify(); }
                    }))))
                    .when(more, |bar| bar.child(button(cx, "compare-next","Next").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(dialog)= &mut this.compare_dialog { dialog.page+=1; cx.notify(); }
                    })))))))
    }
}
