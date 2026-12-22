//! In-app Custom theme draft. Only an explicit Save invokes Settings' writer.
use super::*;
use wanderer_gpui::theme_palette::{CustomPalette, RgbHex};

const FIELDS: [&str; 4] = ["Workspace", "Panels", "Text", "Accent"];
const SAMPLE: [&str; 4] = ["#f8fafc", "#e9eff5", "#202733", "#34678b"];

pub(super) struct Editor {
    pub(super) baseline: Option<Preferences>,
    inputs: [Entity<FindInput>; 4],
    _subscriptions: Vec<Subscription>,
    scroll: gpui::ScrollHandle,
    sample: FocusHandle,
    cancel: FocusHandle,
    save: FocusHandle,
}

impl Editor {
    fn colors(&self, cx: &App) -> Option<CustomColors> {
        let [workspace, panels, text, accent] = self
            .inputs
            .each_ref()
            .map(|input| input.read(cx).submission());
        CustomColors::parse(workspace?, panels?, text?, accent?).ok()
    }
}

impl Browser {
    pub(super) fn open_custom_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let baseline = self.settings.persisted.clone();
        let Some(dialog) = self.settings.dialog.as_mut().filter(|d| {
            d.page == SettingsPage::Themes
                && d.custom_editor.is_none()
                && !d.saving
                && self.settings.readable
                && self.settings.store.is_some()
        }) else {
            return;
        };
        let initial = baseline
            .as_ref()
            .and_then(Preferences::custom_colors)
            .map_or_else(
                || std::array::from_fn(|_| String::new()),
                |colors| {
                    [colors.workspace, colors.panels, colors.text, colors.accent]
                        .map(|color| color.to_string())
                },
            );
        let inputs = std::array::from_fn(|i| {
            cx.new(|cx| FindInput::new_bounded_labeled(initial[i].clone(), FIELDS[i], 7, cx))
        });
        let mut subscriptions = Vec::new();
        for input in &inputs {
            // React to composing/rejected text too, without allowing a
            // previous valid preview to stand in for those unfinished edits.
            subscriptions.push(cx.observe(input, |_, _, cx| cx.notify()));
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &FindEvent, window, cx| match event {
                    FindEvent::Dismiss => {
                        this.dismiss_custom_theme(window, cx);
                    }
                    FindEvent::Changed(_) => {
                        if let Some(dialog) = this
                            .settings
                            .dialog
                            .as_mut()
                            .filter(|d| d.custom_editor.is_some() && !d.saving)
                        {
                            dialog.status = None;
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            ));
        }
        let first = inputs[0].read(cx).focus.clone();
        dialog.status = None;
        dialog.custom_editor = Some(Editor {
            baseline,
            inputs,
            _subscriptions: subscriptions,
            scroll: gpui::ScrollHandle::new(),
            sample: cx.focus_handle(),
            cancel: cx.focus_handle(),
            save: cx.focus_handle(),
        });
        first.focus(window, cx);
        cx.notify();
    }

    pub(super) fn dismiss_custom_theme(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self
            .settings
            .dialog
            .as_mut()
            .filter(|d| d.custom_editor.is_some())
        else {
            return false;
        };
        if !dialog.saving {
            dialog.custom_editor = None;
            dialog.status = None;
            if let Some(custom) = dialog.themes.last() {
                custom.focus(window, cx);
            }
            cx.notify();
        }
        true
    }

    fn use_sample_colors(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.settings.dialog.as_mut().filter(|d| !d.saving) else {
            return;
        };
        let Some(editor) = &dialog.custom_editor else {
            return;
        };
        for (input, hint) in editor.inputs.iter().zip(SAMPLE) {
            input.update(cx, |field, cx| field.replace_value(hint.to_owned(), cx));
        }
        dialog.status = None;
        cx.notify();
    }

    fn save_custom_theme(&mut self, cx: &mut Context<Self>) {
        let Some(colors) = self
            .settings
            .dialog
            .as_ref()
            .and_then(|d| d.custom_editor.as_ref())
            .and_then(|editor| editor.colors(cx))
        else {
            return;
        };
        self.change_settings(Change::Custom(colors), cx);
    }

    pub(super) fn custom_theme_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.settings.dialog.as_ref()?;
        let editor = dialog.custom_editor.as_ref()?;
        let frame = self.settings.palette(system_dark(window));
        let colors = editor.colors(cx);
        let can_save = !dialog.saving
            && colors.is_some_and(|colors| {
                editor.baseline.as_ref().is_none_or(|prior| {
                    prior.theme != ThemeChoice::Custom || prior.custom_colors() != Some(colors)
                })
            });
        let preview = colors.map(CustomColors::derive);
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(196., 530.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(180., 480.);
        let input_focus = editor
            .inputs
            .each_ref()
            .map(|input| input.read(cx).focus.clone());
        let mut chain: Vec<_> = input_focus.iter().cloned().collect();
        let sample = editor.sample.clone();
        let cancel = editor.cancel.clone();
        let save = editor.save.clone();
        if !dialog.saving {
            chain.push(sample.clone());
        }
        chain.push(cancel.clone());
        if can_save {
            chain.push(save.clone());
        }
        let mut body = div()
            .id("custom-theme-scroll")
            .track_scroll(&editor.scroll)
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(frame.muted))
                    .child("Six hex digits per color. ‘#’ is optional."),
            );
        for (i, input) in editor.inputs.iter().enumerate() {
            let field = input.read(cx);
            let color = field.submission().and_then(RgbHex::parse);
            let invalid = field
                .submission()
                .is_some_and(|text| !text.is_empty() && color.is_none());
            body = body.child(
                div()
                    .flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .min_h(px(32.))
                    .child(div().w(px(76.)).text_sm().child(FIELDS[i]))
                    .child(
                        div()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(frame.control_border))
                            .bg(rgb(color.map_or(frame.control, RgbHex::rgb)))
                            .size(px(16.))
                            .flex_shrink_0(),
                    )
                    .child(div().w(px(102.)).child(input.clone()))
                    .when(invalid || field.limit_exceeded(), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(frame.warning()))
                                .child("Use six hex digits."),
                        )
                    }),
            );
        }
        body = body.child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(rgb(frame.line))
                .child(div().text_sm().mb_1().child("Preview"))
                .when_else(
                    preview.is_some(),
                    |view| {
                        let CustomPalette { palette, adjusted } =
                            preview.expect("validated colors");
                        view.child(preview_sample(palette))
                            .when(adjusted.any(), |view| {
                                view.child(
                                    div()
                                        .id("theme-contrast-status")
                                        .role(gpui::Role::Status)
                                        .text_xs()
                                        .pt_1()
                                        .text_color(rgb(frame.muted))
                                        .child("Some colors adjusted for contrast."),
                                )
                            })
                    },
                    |view| {
                        view.child(
                            div()
                                .rounded_md()
                                .bg(rgb(frame.control))
                                .px_2()
                                .py_2()
                                .text_xs()
                                .text_color(rgb(frame.muted))
                                .child("Enter four valid colors to preview."),
                        )
                    },
                ),
        );
        body = body.when_some(dialog.status, |body, message| {
            body.child(
                div()
                    .id("custom-theme-save-status")
                    .role(gpui::Role::Status)
                    .text_sm()
                    .child(message),
            )
        });

        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(frame.scrim))
                .key_context("CustomThemeSettings")
                .flex()
                .items_center()
                .justify_center()
                .on_key_down(
                    cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                        let modifiers = event.keystroke.modifiers;
                        match event.keystroke.key.as_str() {
                            "escape" => {
                                this.dismiss_custom_theme(window, cx);
                            }
                            "tab"
                                if !modifiers.control
                                    && !modifiers.platform
                                    && !modifiers.alt
                                    && !modifiers.function =>
                            {
                                let current =
                                    chain.iter().position(|handle| handle.is_focused(window));
                                let next = match (current, modifiers.shift) {
                                    (Some(index), false) => (index + 1) % chain.len(),
                                    (Some(index), true) => (index + chain.len() - 1) % chain.len(),
                                    (None, false) => 0,
                                    (None, true) => chain.len() - 1,
                                };
                                if let Some(index) =
                                    input_focus.iter().position(|focus| focus == &chain[next])
                                    && let Some(editor) = this
                                        .settings
                                        .dialog
                                        .as_ref()
                                        .and_then(|d| d.custom_editor.as_ref())
                                {
                                    editor.scroll.scroll_to_item(index + 1);
                                }
                                chain[next].focus(window, cx);
                                cx.notify();
                            }
                            "enter" | "space" if !modifiers.modified() && !event.is_held => {
                                if cancel.is_focused(window) {
                                    this.dismiss_custom_theme(window, cx);
                                } else if sample.is_focused(window) {
                                    this.use_sample_colors(cx);
                                } else if can_save && save.is_focused(window) {
                                    this.save_custom_theme(cx);
                                } else {
                                    return;
                                }
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(
                    panel(cx, frame.inspector)
                        .border_color(rgb(frame.line))
                        .text_color(rgb(frame.ink))
                        .w(px(width))
                        .max_h(px(height))
                        .overflow_hidden()
                        .shadow_lg()
                        .child(
                            div()
                                .px_4()
                                .py_2()
                                .border_b_1()
                                .border_color(rgb(frame.line))
                                .flex_shrink_0()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Custom theme"),
                        )
                        .child(body)
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .border_t_1()
                                .border_color(rgb(frame.line))
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .justify_between()
                                .gap_1()
                                .flex_shrink_0()
                                .child(
                                    settings_button(
                                        "custom-theme-sample",
                                        "Use sample colors",
                                        frame,
                                    )
                                    .role(gpui::Role::Button)
                                    .track_focus(&editor.sample)
                                    .focus_visible(|style| style.bg(rgb(frame.control_hover)))
                                    .when(
                                        !dialog.saving,
                                        |button| {
                                            button.on_click(cx.listener(|this, _, _, cx| {
                                                this.use_sample_colors(cx)
                                            }))
                                        },
                                    ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            settings_button("custom-theme-cancel", "Back", frame)
                                                .role(gpui::Role::Button)
                                                .track_focus(&editor.cancel)
                                                .focus_visible(|style| {
                                                    style.bg(rgb(frame.control_hover))
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.dismiss_custom_theme(window, cx);
                                                })),
                                        )
                                        .child(
                                            settings_button(
                                                "custom-theme-save",
                                                if dialog.saving { "Saving…" } else { "Save" },
                                                frame,
                                            )
                                            .role(gpui::Role::Button)
                                            .track_focus(&editor.save)
                                            .focus_visible(|style| {
                                                style.border_color(rgb(frame.focus))
                                            })
                                            .border_1()
                                            .border_color(rgb(if can_save {
                                                frame.accent
                                            } else {
                                                frame.line
                                            }))
                                            .text_color(rgb(if can_save {
                                                frame.accent_ink
                                            } else {
                                                frame.muted
                                            }))
                                            .when(
                                                can_save,
                                                |button| {
                                                    button.bg(rgb(frame.accent_soft)).on_click(
                                                        cx.listener(|this, _, _, cx| {
                                                            this.save_custom_theme(cx)
                                                        }),
                                                    )
                                                },
                                            ),
                                        ),
                                ),
                        ),
                ),
        )
    }
}

fn preview_sample(p: Palette) -> Div {
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(p.control_border))
        .overflow_hidden()
        .text_xs()
        .text_color(rgb(p.ink))
        .child(div().px_2().py_1().bg(rgb(p.toolbar)).child("Studio"))
        .child(
            div()
                .flex()
                .child(
                    div()
                        .w(px(68.))
                        .flex_shrink_0()
                        .p_2()
                        .bg(rgb(p.sidebar))
                        .child("Places"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .p_2()
                        .bg(rgb(p.canvas))
                        .child(div().px_1().py_0p5().child("Notes.txt"))
                        .child(
                            div()
                                .px_1()
                                .py_0p5()
                                .rounded_sm()
                                .bg(rgb(p.accent_soft))
                                .text_color(rgb(p.accent_ink))
                                .child("Pictures"),
                        ),
                )
                .child(
                    div()
                        .w(px(68.))
                        .flex_shrink_0()
                        .p_2()
                        .bg(rgb(p.inspector))
                        .child("Details"),
                ),
        )
}
