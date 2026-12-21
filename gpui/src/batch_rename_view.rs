use super::*;
use wanderer_gpui::batch_rename::{MAX_FILES, Names, Rules, Status};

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
}

fn action(id: impl Into<gpui::ElementId>, title: impl Into<SharedString>) -> Stateful<Div> {
    button(id, title)
        .focusable()
        .tab_stop(true)
        .role(gpui::Role::Button)
        .focus(|style| style.bg(rgb(HOVER)))
}

impl Browser {
    pub(super) fn can_batch_rename(&self) -> bool {
        let tab = self.state.active().tab();
        !tab.pending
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
        let names = Names::from_folder(folder.rows.iter().map(|row| row.name.as_str()));
        let mut eligible = tab.visible_rows().filter(|row| {
            row.kind == Kind::File
                && row.path.file_name().and_then(|name| name.to_str()) == Some(row.name.as_str())
        });
        let sources: Vec<_> = eligible
            .by_ref()
            .take(MAX_FILES)
            .map(|row| (row.name.clone(), tab.chosen.as_ref() == Some(&row.path)))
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
                            if let Some(view) = this.batch_rename.as_mut() {
                                *field.value(&mut view.rules) = value.clone();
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
        });
        self.batch_rename_focus.focus(window, cx);
        cx.notify();
    }

    fn close_batch_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.batch_rename.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_rename_source(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut() else {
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
        cx.notify();
    }

    fn toggle_all_rename_sources(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut() else {
            return;
        };
        let include = view.selected_count != view.sources.len();
        for (_, selected) in &mut view.sources {
            *selected = include;
        }
        view.selected_count = if include { view.sources.len() } else { 0 };
        cx.notify();
    }

    fn toggle_rename_rule(&mut self, numbering: bool, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_mut() else {
            return;
        };
        if numbering {
            view.rules.numbering = !view.rules.numbering;
        } else {
            view.rules.keep_extension = !view.rules.keep_extension;
        }
        cx.notify();
    }

    fn step_rename_focus(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.batch_rename.as_ref() else {
            return;
        };
        let mut stops = vec![view.close_focus.clone()];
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
        if next >= first_row {
            // Scroll container children before the file list: scope, rules,
            // options, selection, optional messages, and column headings.
            let selected: Vec<_> = view
                .sources
                .iter()
                .filter_map(|(name, chosen)| chosen.then_some(name.as_str()))
                .collect();
            let rule_error = view.names.preview(&selected, &view.rules).is_err();
            view.scroll.scroll_to_item(
                5 + usize::from(rule_error) + usize::from(view.truncated) + next - first_row,
            );
        } else {
            let item = match next {
                0 => 0,
                n if n <= field_count => 1,
                n if n == field_count + 3 => 3,
                _ => 2,
            };
            view.scroll.scroll_to_item(item);
        }
        stops[next].focus(window, cx);
        cx.notify();
    }

    pub(super) fn batch_rename_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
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
        let mut proposed = result.into_iter().flatten();
        let rows = view
            .sources
            .iter()
            .enumerate()
            .map(|(index, (name, included))| {
                let preview = if *included { proposed.next() } else { None };
                let label = if *included {
                    format!("✓  {name}")
                } else {
                    format!("    {name}")
                };
                let name = action(("rename-source", index), label)
                    .track_focus(&view.row_focus[index])
                    .w_1_2()
                    .justify_start()
                    .overflow_hidden()
                    .aria_selected(*included)
                    .when(*included, |row| row.bg(rgb(SELECTED)))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_rename_source(index, cx)),
                    );
                let (after, status) =
                    preview.map_or((String::new(), None), |row| (row.after, Some(row.status)));
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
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
                                        MUTED
                                    } else {
                                        0xe9bb82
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
                                    .text_color(rgb(MUTED))
                                    .child(Field::ALL[index].label()),
                            )
                            .child(div().h(px(30.)).child(view.inputs[index].0.clone()))
                    })),
            );
        }
        let toggles = [
            (true, view.rules.numbering, "Number files"),
            (false, view.rules.keep_extension, "Keep extensions"),
        ];
        Some(div().absolute().inset_0().occlude().bg(rgba(0x000000b0))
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
            .child(panel(DETAILS).w(px(width)).h(px(height)).shadow_lg().overflow_hidden()
                .child(div().px_4().h(px(48.)).flex_shrink_0().flex().items_center().justify_between()
                    .border_b_1().border_color(rgb(LINE))
                    .child(div().text_lg().child("Batch rename preview"))
                    .child(action("close-rename-preview", "Close")
                        .track_focus(&view.close_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.close_batch_rename(window, cx)))))
                .child(div().id("rename-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&view.scroll).p_4()
                    .flex().flex_col().gap_2()
                    .child(div().text_color(rgb(MUTED)).truncate().child(format!("{} · Preview only. No files will be renamed.", view.folder)))
                    .child(fields)
                    .child(div().flex().flex_wrap().gap_2().children(toggles.into_iter().map(|(numbering, active, label)| {
                        action(("rename-option", usize::from(numbering)), format!("{} {label}", if active { "✓" } else { "○" }))
                            .track_focus(&view.controls[usize::from(!numbering)])
                            .aria_selected(active)
                            .when(active, |row| row.bg(rgb(SELECTED)))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_rename_rule(numbering, cx)))
                    })))
                    .child(div().flex().items_center().justify_between()
                        .child(format!("{} selected", view.selected_count))
                        .child(action("toggle-rename-all", if view.selected_count == view.sources.len() { "Clear selection" } else { "Select all shown" })
                            .track_focus(&view.controls[2])
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_all_rename_sources(cx)))))
                    .when_some(status, |view, status| view.child(div().text_color(rgb(0xe9bb82)).child(status)))
                    .when(view.truncated, |view| view.child(div().text_color(rgb(MUTED)).child("First 256 matching files. Use Find in folder to narrow the list.")))
                    .child(div().flex().gap_2().text_xs().text_color(rgb(MUTED))
                        .child(div().w_1_2().px_2().child("Before"))
                        .child("After"))
                    .children(rows))))
    }
}
