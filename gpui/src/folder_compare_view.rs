use super::*;
use wanderer_gpui::folder_compare::{self, Pair, ResultKind};
use wanderer_gpui::list_columns::comparison_modified_label;

const PAGE: usize = 100;
const FILTER_WIDTH: f32 = 226.;
const FILTER_ROW: f32 = 30.;
const FILTER_GAP: f32 = 4.;
const REVEAL: f32 = 0.11;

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
    fn index(self) -> usize {
        FILTERS
            .iter()
            .position(|choice| *choice == self)
            .expect("known comparison filter")
    }

    fn stepped(self, delta: isize) -> Self {
        FILTERS[(self.index() as isize + delta).rem_euclid(FILTERS.len() as isize) as usize]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Differences => "Differences",
            Self::Kind(kind) => kind.label(),
            Self::All => "All names",
        }
    }
}

struct ComparePicker {
    cursor: Option<FilterChoice>,
    opened: Instant,
    scroll: gpui::ScrollHandle,
}

fn filter_reveal(elapsed: f32, reduced: bool) -> (f32, f32) {
    let progress = if reduced {
        1.
    } else {
        (elapsed / REVEAL).clamp(0., 1.)
    };
    (FILTER_GAP * progress, 0.72 + 0.28 * progress)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageDirection {
    Previous,
    Next,
}

impl PageDirection {
    fn index(self) -> usize {
        match self {
            Self::Previous => 0,
            Self::Next => 1,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Previous => "Previous",
            Self::Next => "Next",
        }
    }

    fn destination(self, page: usize, count: usize) -> Option<usize> {
        let last = count.saturating_sub(1) / PAGE;
        if last == 0 || page > last {
            return None;
        }
        match self {
            Self::Previous => page.checked_sub(1),
            Self::Next => (page < last).then(|| page + 1),
        }
    }
}

#[derive(Clone, Copy)]
struct PageReceipt {
    dialog: u64,
    filter: FilterChoice,
    page: usize,
}

pub(super) struct CompareDialog {
    id: u64,
    left: String,
    right: String,
    #[cfg(target_os = "linux")]
    include_hidden: bool,
    rows: Option<Vec<Pair>>,
    totals: [usize; 7],
    filter: FilterChoice,
    page: usize,
    pager_focus: [FocusHandle; 2],
    picker: Option<ComparePicker>,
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
        #[cfg(target_os = "linux")]
        let include_hidden = self.state.primary().tab().show_hidden()
            && self
                .state
                .other_id()
                .and_then(|id| self.state.get(id))
                .is_some_and(|pane| pane.tab().show_hidden());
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
            #[cfg(target_os = "linux")]
            include_hidden,
            rows: None,
            totals: [0; 7],
            filter: FilterChoice::Differences,
            page: 0,
            pager_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(false)),
            picker: None,
        });
        self.sort_menu = None;
        self.compare_focus.focus(window, cx);
        let job = cx.background_executor().spawn(async move {
            let rows = folder_compare::compare_locations(
                &left,
                &right,
                #[cfg(target_os = "linux")]
                include_hidden,
            );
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

    fn toggle_compare_picker(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(dialog) = self
            .compare_dialog
            .as_mut()
            .filter(|dialog| dialog.id == id && dialog.rows.is_some())
        {
            dialog.picker = if dialog.picker.is_some() {
                None
            } else {
                let scroll = gpui::ScrollHandle::new();
                scroll.scroll_to_item(dialog.filter.index());
                Some(ComparePicker {
                    cursor: None,
                    opened: Instant::now(),
                    scroll,
                })
            };
            cx.notify();
        }
    }

    fn dismiss_compare_picker(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let removed = self
            .compare_dialog
            .as_mut()
            .filter(|dialog| dialog.id == id)
            .and_then(|dialog| dialog.picker.take())
            .is_some();
        if removed {
            cx.notify();
        }
        removed
    }

    pub(super) fn escape_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.compare_dialog.as_ref().map(|dialog| dialog.id) {
            if !self.dismiss_compare_picker(id, cx) {
                self.close_compare(window, cx);
            }
        }
    }

    fn commit_compare_filter(&mut self, id: u64, filter: FilterChoice, cx: &mut Context<Self>) {
        if !self.dismiss_compare_picker(id, cx) {
            return;
        }
        let dialog = self
            .compare_dialog
            .as_mut()
            .expect("picker belonged to the current dialog");
        if dialog.filter != filter {
            dialog.filter = filter;
            dialog.page = 0;
        }
        cx.notify();
    }

    fn compare_filter_key(&mut self, id: u64, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .compare_dialog
            .as_mut()
            .filter(|dialog| dialog.id == id && dialog.rows.is_some())
        else {
            return;
        };
        let mods = event.keystroke.modifiers;
        if mods.control || mods.platform || mods.function {
            return;
        }
        let key = event.keystroke.key.as_str();
        if mods.alt {
            if key == "down" && dialog.picker.is_none() {
                self.toggle_compare_picker(id, cx);
                cx.stop_propagation();
            }
            return;
        }
        let Some(picker) = dialog.picker.as_mut() else {
            if key == "down" {
                self.toggle_compare_picker(id, cx);
                cx.stop_propagation();
            }
            return;
        };
        let current = picker.cursor.unwrap_or(dialog.filter);
        match key {
            "up" => picker.cursor = Some(current.stepped(-1)),
            "down" => picker.cursor = Some(current.stepped(1)),
            "home" => picker.cursor = FILTERS.first().copied(),
            "end" => picker.cursor = FILTERS.last().copied(),
            "escape" | "tab" => {
                self.dismiss_compare_picker(id, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        }
        if let Some(choice) = picker.cursor {
            picker.scroll.scroll_to_item(choice.index());
        }
        cx.notify();
        cx.stop_propagation();
    }

    fn compare_filter_picker(
        &self,
        dialog: &CompareDialog,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let id = dialog.id;
        let opened = dialog.picker.as_ref();
        let label = |choice: FilterChoice| {
            format!("{} ({})", choice.label(), dialog.totals[choice.index()])
        };
        let trigger = Rc::new(Cell::new(None::<Bounds<gpui::Pixels>>));
        let measured = Rc::clone(&trigger);
        let selected = label(dialog.filter);

        div()
            .id("compare-filter-picker")
            .relative()
            .w(px(FILTER_WIDTH))
            .max_w_full()
            .child(
                div()
                    .id("compare-filter-trigger")
                    .w_full()
                    .h(px(30.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.control_hover)))
                    .justify_between()
                    .gap_2()
                    .border_1()
                    .border_color(rgb(palette.control_border))
                    .bg(rgb(palette.control))
                    .role(gpui::Role::Button)
                    .aria_label(format!("Show {selected}"))
                    .aria_expanded(opened.is_some())
                    .aria_keyshortcuts("Alt+ArrowDown")
                    .track_focus(&self.compare_focus)
                    .focus_visible(|style| style.bg(rgb(palette.control_hover)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(div().text_xs().text_color(rgb(palette.muted)).child("Show"))
                            .child(div().truncate().child(selected)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(if opened.is_some() { "▴" } else { "▾" }),
                    )
                    .when(opened.is_some(), |button| {
                        button.bg(rgb(palette.accent_soft))
                    })
                    .when(dialog.rows.is_none(), |button| {
                        button
                            .cursor(gpui::CursorStyle::Arrow)
                            .text_color(rgb(palette.muted))
                    })
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        // GPUI synthesizes Enter/Space as a single activation on key-up.
                        // Handling those as raw key-downs as well would reopen the picker.
                        let selection = this
                            .compare_dialog
                            .as_ref()
                            .filter(|dialog| dialog.id == id && event.is_keyboard())
                            .and_then(|dialog| {
                                dialog
                                    .picker
                                    .as_ref()
                                    .map(|picker| picker.cursor.unwrap_or(dialog.filter))
                            });
                        if let Some(choice) = selection {
                            this.commit_compare_filter(id, choice, cx);
                        } else {
                            this.toggle_compare_picker(id, cx);
                        }
                    }))
                    .on_key_down(cx.listener(move |this, event, _, cx| {
                        this.compare_filter_key(id, event, cx)
                    })),
            )
            .when_some(opened, |root, picker| {
                let elapsed = picker.opened.elapsed().as_secs_f32();
                let reduced = self.reduce_motion(cx);
                if !reduced && elapsed < REVEAL {
                    window.request_animation_frame();
                }
                let (gap, opacity) = filter_reveal(elapsed, reduced);
                let height = f32::from(window.viewport_size().height);
                let menu_height = (height - 18.)
                    .max(FILTER_ROW + 10.)
                    .min(FILTER_ROW * FILTERS.len() as f32 + 10.);
                root.child(
                    canvas(
                        move |bounds, _, _| measured.set(Some(bounds)),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .position(point(px(0.), px(gap)))
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .id("compare-filter-menu")
                                    .role(gpui::Role::Menu)
                                    .aria_label("Show comparison results")
                                    .w(px(FILTER_WIDTH))
                                    .max_h(px(menu_height))
                                    .track_scroll(&picker.scroll)
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .p_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.control_border))
                                    .bg(rgb(palette.picker_surface()))
                                    .shadow_lg()
                                    .opacity(opacity)
                                    .occlude()
                                    // Keep key focus on the trigger while interacting with rows.
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_mouse_down_out(cx.listener(
                                        move |this, event: &gpui::MouseDownEvent, _, cx| {
                                            if !trigger
                                                .get()
                                                .is_some_and(|box_| box_.contains(&event.position))
                                            {
                                                this.dismiss_compare_picker(id, cx);
                                            }
                                        },
                                    ))
                                    .children(FILTERS.into_iter().map(|choice| {
                                        let active = choice == dialog.filter;
                                        let hover = palette.control_hover;
                                        div()
                                            .id(("compare-filter-option", choice.index()))
                                            .role(gpui::Role::MenuItem)
                                            .aria_selected(active)
                                            .relative()
                                            .h(px(FILTER_ROW))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .px_2()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .when(picker.cursor.is_none(), |row| {
                                                row.hover(move |style| style.bg(rgb(hover)))
                                            })
                                            .when(picker.cursor == Some(choice), |option| {
                                                option.bg(rgb(hover))
                                            })
                                            .child(label(choice))
                                            .when(active, |option| {
                                                option
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(palette.accent))
                                                            .child("✓"),
                                                    )
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .left(px(1.))
                                                            .top(px(5.))
                                                            .bottom(px(5.))
                                                            .w(px(2.))
                                                            .rounded_full()
                                                            .bg(rgb(palette.accent)),
                                                    )
                                            })
                                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                                if this
                                                    .compare_dialog
                                                    .as_mut()
                                                    .filter(|dialog| dialog.id == id)
                                                    .and_then(|dialog| dialog.picker.as_mut())
                                                    .and_then(|picker| picker.cursor.take())
                                                    .is_some()
                                                {
                                                    cx.notify();
                                                }
                                            }))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.commit_compare_filter(id, choice, cx);
                                            }))
                                    })),
                            ),
                    )
                    .priority(1),
                )
            })
    }

    fn compare_pager_tab(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = event.keystroke.modifiers;
        if event.keystroke.key != "tab"
            || mods.control
            || mods.alt
            || mods.platform
            || mods.function
            || !window.is_window_active()
        {
            return;
        }
        let Some(dialog) = self
            .compare_dialog
            .as_ref()
            .filter(|dialog| dialog.picker.is_none() && dialog.rows.is_some())
        else {
            // The open Show picker keeps its existing Tab dismissal.
            return;
        };
        let count = dialog.totals[dialog.filter.index()];
        if count <= PAGE {
            return;
        }
        let stops = [
            (&self.compare_focus, true),
            (
                &dialog.pager_focus[0],
                PageDirection::Previous.destination(dialog.page, count).is_some(),
            ),
            (
                &dialog.pager_focus[1],
                PageDirection::Next.destination(dialog.page, count).is_some(),
            ),
        ];
        let Some(current) = stops.iter().position(|(handle, _)| handle.is_focused(window)) else {
            return;
        };
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        // A button that just reached an endpoint remains the current
        // focus until deliberate Tab, but isn't newly offered as a stop.
        let step = if mods.shift { stops.len() - 1 } else { 1 };
        if let Some((focus, _)) = (1..=stops.len())
            .map(|offset| stops[(current + offset * step) % stops.len()])
            .find(|(_, enabled)| *enabled)
        {
            focus.focus(window, cx);
            cx.notify();
        }
    }

    fn compare_page_button(
        &self,
        dialog: &CompareDialog,
        direction: PageDirection,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let count = dialog.totals[dialog.filter.index()];
        let enabled = direction.destination(dialog.page, count).is_some();
        let focus = &dialog.pager_focus[direction.index()];
        let receipt = PageReceipt {
            dialog: dialog.id,
            filter: dialog.filter,
            page: dialog.page,
        };
        let id = match direction {
            PageDirection::Previous => "compare-prev",
            PageDirection::Next => "compare-next",
        };
        // Stable across neutral repaints, not across a new dialog, result
        // filter or page. GPUI pairs input by element ID; the independent
        // FocusHandle stays owned after a successful page change.
        let id = format!("{id}-{}-{}-{}", receipt.dialog, receipt.filter.index(), receipt.page);
        button(cx, id, direction.label())
            .role(gpui::Role::Button)
            .track_focus(focus)
            .focus_visible(|style| style.bg(rgb(palette.control_hover)))
            .when(!enabled, |button| {
                button.cursor_default().text_color(rgb(palette.muted)).aria_description(
                    match direction {
                        PageDirection::Previous => "Already on the first page",
                        PageDirection::Next => "Already on the last page",
                    },
                )
            })
            .on_click(cx.listener(move |this, event, window, cx| {
                this.step_compare_page(receipt, direction, event, window, cx)
            }))
    }

    fn step_compare_page(
        &mut self,
        receipt: PageReceipt,
        direction: PageDirection,
        event: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() {
            return;
        }
        let Some(dialog) = self.compare_dialog.as_mut().filter(|dialog| {
            dialog.id == receipt.dialog
                && dialog.filter == receipt.filter
                && dialog.page == receipt.page
                && dialog.rows.is_some()
                && dialog.picker.is_none()
        }) else {
            return;
        };
        let focus = &dialog.pager_focus[direction.index()];
        if event.modifiers().modified()
            || (event.is_keyboard() && !focus.is_focused(window))
            || matches!(event, gpui::ClickEvent::Mouse(mouse)
                if mouse.down.button != gpui::MouseButton::Left
                    || mouse.up.button != gpui::MouseButton::Left
                    || mouse.down.modifiers.modified())
        {
            return;
        }
        let count = dialog.totals[dialog.filter.index()];
        if let Some(page) = direction.destination(dialog.page, count) {
            dialog.page = page;
            // GPUI supplies the ordinary paired Click. Preserve its focus
            // owner even when the same direction becomes unavailable.
            focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn compare_overlay(&self, window: &mut Window, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let dialog = self.compare_dialog.as_ref()?;
        let w = (f32::from(window.viewport_size().width) - 24.).clamp(260., 860.);
        let h = (f32::from(window.viewport_size().height) - 24.).clamp(250., 600.);
        let count = dialog.totals[dialog.filter.index()];
        let first = dialog.page * PAGE;
        let column = |value: String| div().flex_1().min_w_0().truncate().child(value);
        let metadata_column = |value: &str, modified: Option<u64>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .text_color(rgb(palette.muted))
                .child(div().truncate().child(value.to_owned()))
                .when_some(comparison_modified_label(modified), |cell, (date, time)| {
                    cell.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x_1()
                            .text_xs()
                            .child(div().min_w_0().truncate().child(date))
                            .child(div().min_w_0().truncate().child(time)),
                    )
                })
        };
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
                    .child(metadata_column(&row.left, row.left_modified))
                    .child(metadata_column(&row.right, row.right_modified))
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

        #[cfg(target_os = "linux")]
        let hidden_caption = if dialog.include_hidden {
            "Hidden names included."
        } else {
            "Hidden names excluded. Turn on Show Hidden in both panes to include them."
        };
        let scope = div().px_4().py_2().flex_shrink_0().text_xs().text_color(rgb(palette.muted))
            .child(div().child("Direct children only. Matches use size and modified time, not file contents."));
        #[cfg(target_os = "linux")]
        let scope = scope.child(div().child(hidden_caption));

        Some(div().absolute().inset_0().occlude().key_context("CompareFolders")
            .on_key_down(cx.listener(Self::compare_pager_tab))
            .bg(rgba(palette.scrim)).flex().items_center().justify_center()
            .child(panel(cx, palette.inspector).w(px(w)).h(px(h)).rounded(px(16.)).overflow_hidden().shadow_lg()
                .child(div().px_4().h(px(48.)).flex_shrink_0().flex().items_center().justify_between()
                    .border_b_1().border_color(rgb(palette.line)).child(div().text_lg().child("Compare folders"))
                    .child(button(cx, "close-compare", "Close").on_click(cx.listener(|this, _, window, cx| this.close_compare(window, cx)))))
                .child(div().px_4().pt_3().flex_shrink_0().flex().gap_3()
                    .child(column(format!("Left: {}", dialog.left)))
                    .child(column(format!("Right: {}", dialog.right))))
                .child(scope)
                .child(div().px_4().pb_2().flex_shrink_0().flex().items_center().gap_3()
                    .child(self.compare_filter_picker(dialog, window, cx))
                     .when(dialog.totals[FilterChoice::Kind(ResultKind::NotCompared).index()] > 0, |controls| controls.child(
                        div().min_w_0().truncate().text_xs().text_color(rgb(palette.muted))
                            .child(format!("{} not compared", dialog.totals[FilterChoice::Kind(ResultKind::NotCompared).index()]))
                    )))
                .child(div().flex_shrink_0().flex().gap_3().px_4().py_1().bg(rgb(palette.toolbar)).text_color(rgb(palette.muted))
                    .children(["Name","Left","Right","Result"].into_iter().map(|s| column(s.into()))))
                .child(div().id(format!("compare-scroll-{}-{}", dialog.filter.index(), dialog.page)).flex_1().min_h_0().overflow_y_scroll().px_4()
                    .when(dialog.rows.is_none(), |body| body.child(div().py_3().child("Comparing folders…")))
                    .when(dialog.rows.is_some() && count == 0, |body| body.child(div().py_3().child(
                        if dialog.filter == FilterChoice::Differences { "No differences in the compared entries." } else { "No names in this group." }
                    )))
                    .children(rows))
                .child(div().px_4().h(px(38.)).flex_shrink_0().flex().items_center().gap_2()
                    .border_t_1().border_color(rgb(palette.line))
                    .child(div().flex_1().text_xs().text_color(rgb(palette.muted)).child(page_label))
                    .when(count > PAGE, |bar| bar
                        .child(self.compare_page_button(dialog, PageDirection::Previous, cx))
                        .child(self.compare_page_button(dialog, PageDirection::Next, cx))))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pager_uses_exact_group_size_and_never_leaves_its_bounds() {
        use PageDirection::{Next, Previous};
        for count in [0, 1, PAGE] {
            assert_eq!(Previous.destination(0, count), None);
            assert_eq!(Next.destination(0, count), None);
        }
        assert_eq!(Previous.destination(0, PAGE + 1), None);
        assert_eq!(Next.destination(0, PAGE + 1), Some(1));
        assert_eq!(Next.destination(1, PAGE + 1), None);
        assert_eq!(Previous.destination(1, PAGE + 1), Some(0));
        assert_eq!(Next.destination(1, 2 * PAGE + 1), Some(2));
        assert_eq!(Next.destination(2, 2 * PAGE + 1), None);
        assert_eq!(Previous.destination(3, 2 * PAGE + 1), None);
    }

    #[test]
    fn compare_picker_cycles_all_counted_groups() {
        for (i, filter) in FILTERS.into_iter().enumerate() {
            assert_eq!(filter.index(), i);
            assert!(filter.stepped(1) == FILTERS[(i + 1) % FILTERS.len()]);
            assert!(filter.stepped(-1) == FILTERS[(i + FILTERS.len() - 1) % FILTERS.len()]);
        }
        assert!(FilterChoice::Differences.contains(ResultKind::LeftOnly));
        assert!(!FilterChoice::Differences.contains(ResultKind::NotCompared));
        assert!(FilterChoice::All.contains(ResultKind::SameMetadata));
    }

    #[test]
    fn reduced_motion_shows_complete_filter_without_animating() {
        assert_eq!(filter_reveal(0., true), (4., 1.));
        assert_eq!(filter_reveal(0., false), (0., 0.72));
        assert_eq!(filter_reveal(REVEAL * 0.5, false).0, 2.);
        assert_eq!(filter_reveal(REVEAL * 2., false), (4., 1.));
    }
}
