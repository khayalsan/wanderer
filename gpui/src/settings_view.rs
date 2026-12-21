use super::*;
use std::sync::OnceLock;
use wanderer_gpui::appearance::{LogoColor, Preferences, Store};

pub(super) struct Settings {
    store: Option<Store>,
    persisted: Option<Preferences>,
    readable: bool,
    dialog: Option<SettingsDialog>,
}

struct SettingsDialog {
    close: FocusHandle,
    page_switch: FocusHandle,
    show_shortcuts: bool,
    logos: [FocusHandle; LogoColor::ALL.len()],
    motion: FocusHandle,
    saving: bool,
    status: Option<&'static str>,
}

impl Settings {
    pub(super) fn load(home: Option<&std::path::Path>) -> Self {
        let store = Store::for_user(home);
        let (persisted, readable) = match store.as_ref().map(Store::load) {
            Some(Ok(prefs)) => (prefs, true),
            _ => (None, false),
        };
        Self {
            store,
            persisted,
            readable,
            dialog: None,
        }
    }

    pub(super) fn logo(&self) -> LogoColor {
        self.persisted
            .as_ref()
            .map_or(LogoColor::default(), |prefs| prefs.logo)
    }

    fn reduce_motion(&self) -> bool {
        self.persisted
            .as_ref()
            .is_some_and(|prefs| prefs.reduce_motion)
    }

    pub(super) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }
}

pub(super) fn brand_icon(color: LogoColor, size: f32) -> gpui::Img {
    static IMAGES: OnceLock<[Arc<gpui::Image>; LogoColor::ALL.len()]> = OnceLock::new();
    let images = IMAGES.get_or_init(|| {
        LogoColor::ALL.map(|color| {
            Arc::new(if color == LogoColor::Blue {
                gpui::Image::from_bytes(
                    gpui::ImageFormat::Png,
                    include_bytes!("../../assets/wanderer-icon.png").to_vec(),
                )
            } else {
                let svg = color
                    .artwork()
                    .replace("viewBox=", "width=\"512\" height=\"512\" viewBox=");
                gpui::Image::from_bytes(gpui::ImageFormat::Svg, svg.into_bytes())
            })
        })
    });
    img(images[color as usize].clone())
        .size(px(size))
        .flex_shrink_0()
}

impl Browser {
    pub(super) fn reduce_motion(&self, cx: &App) -> bool {
        self.settings.reduce_motion() || cx.reduce_motion()
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_open()
            || self.batch_rename.is_some()
            || self.search_dialog.is_some()
            || self.file_action_dialog.is_some()
            || self.quick_preview.is_some()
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
        self.cancel_tab_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_dock_drag(cx);
        self.cancel_resize();
        self.cancel_dock_resize();
        self.sort_menu = None;
        let close = cx.focus_handle();
        close.focus(window, cx);
        self.settings.dialog = Some(SettingsDialog {
            close,
            page_switch: cx.focus_handle(),
            show_shortcuts: false,
            logos: std::array::from_fn(|_| cx.focus_handle()),
            motion: cx.focus_handle(),
            saving: false,
            status: (!self.settings.readable).then_some(
                "Appearance settings could not be read. Existing preferences were left unchanged.",
            ),
        });
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.dialog.as_ref().is_some_and(|d| d.saving) {
            return;
        }
        if self.settings.dialog.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn change_settings(&mut self, color: Option<LogoColor>, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .settings
            .dialog
            .as_mut()
            .filter(|d| !d.saving && self.settings.readable)
        else {
            return;
        };
        let Some(store) = self.settings.store.clone() else {
            return;
        };
        let prior = self.settings.persisted.clone();
        let mut next = prior.clone().unwrap_or_default();
        if let Some(color) = color {
            if next.logo == color {
                return;
            }
            next.logo = color;
        } else {
            next.reduce_motion = !next.reduce_motion;
        }
        dialog.saving = true;
        dialog.status = None;
        let task = cx
            .background_executor()
            .spawn(async move { (store.save(prior.as_ref(), &next), next) });
        cx.spawn(async move |browser, cx| {
            let (result, next) = task.await;
            let _ = browser.update(cx, |this, cx| {
                let Some(dialog) = this.settings.dialog.as_mut() else {
                    return;
                };
                dialog.saving = false;
                if result.is_ok() {
                    this.settings.persisted = Some(next);
                } else {
                    dialog.status =
                        Some("Could not save the change. Your previous setting is still active.");
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.settings.dialog.as_mut().filter(|d| !d.saving) {
            dialog.show_shortcuts = !dialog.show_shortcuts;
            dialog.page_switch.focus(window, cx);
            cx.notify();
        }
    }

    fn shortcut_guide() -> Div {
        div().flex().flex_col().min_h_0().child(
            div()
                .id("shortcut-settings-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .text_xs()
                        .pb_2()
                        .child("Current shortcuts"),
                )
                .children(shortcut_keys::SHOWN.iter().map(|(action, shortcut)| {
                    div()
                        .min_h(px(34.))
                        .gap_2()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(div().py_1().child(*action))
                        .child(div().flex().items_center().gap_1().children(
                            shortcut.split('-').map(|key| {
                                div()
                                    .rounded_md()
                                    .bg(rgb(CANVAS))
                                    .border_1()
                                    .border_color(rgb(LINE))
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .child(shortcut_keys::key_label(key))
                            }),
                        ))
                })),
        )
    }

    pub(super) fn settings_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.settings.dialog.as_ref()?;
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(196., 570.);
        let height = (f32::from(window.viewport_size().height) - 24.).clamp(200., 465.);
        let enabled = self.settings.readable && !dialog.saving;
        let active = self.settings.logo();
        let motion = self.settings.reduce_motion();
        let mut focus_chain = vec![dialog.close.clone(), dialog.page_switch.clone()];
        if !dialog.show_shortcuts {
            focus_chain.extend(dialog.logos.iter().cloned());
            focus_chain.push(dialog.motion.clone());
        }
        let choices = LogoColor::ALL
            .into_iter()
            .enumerate()
            .map(|(index, color)| {
                let chosen = color == active;
                div()
                    .id(("logo-color", index))
                    .w(px(119.))
                    .h(px(62.))
                    .track_focus(&dialog.logos[index])
                    .role(gpui::Role::Button)
                    .aria_label(color.label())
                    .aria_selected(chosen)
                    .bg(rgb(if chosen { SELECTED } else { CANVAS }))
                    .border_1()
                    .border_color(rgb(if chosen { ACCENT } else { LINE }))
                    .rounded_md()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .focus(|style| style.border_color(rgb(ACCENT)))
                    .child(brand_icon(color, 28.))
                    .child(div().text_xs().child(color.label()))
                    .when(enabled, |choice| {
                        choice
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(HOVER)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_settings(Some(color), cx)
                            }))
                    })
            });
        Some(div().absolute().inset_0().occlude().bg(rgba(0x000000b0))
            .key_context("AppearanceSettings").flex().items_center().justify_center()
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => this.close_settings(window, cx),
                    "tab" => {
                        let count = focus_chain.len();
                        let i = focus_chain.iter().position(|handle| handle.is_focused(window)).unwrap_or(0);
                        let step = if event.keystroke.modifiers.shift { count - 1 } else { 1 };
                        focus_chain[(i + step) % count].focus(window, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(panel(DETAILS).w(px(width)).max_h(px(height)).overflow_hidden().shadow_lg()
                .child(div().px_4().h(px(48.)).flex_shrink_0().flex().items_center().justify_between()
                    .border_b_1().border_color(rgb(LINE))
                    .child(div().text_lg().child("Settings"))
                    .child(button("settings-page-switch", if dialog.show_shortcuts { "Appearance" } else { "Keyboard shortcuts" })
                        .track_focus(&dialog.page_switch).role(gpui::Role::Button)
                        .focus(|style| style.bg(rgb(HOVER)))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_settings_page(window, cx))))
                    .child(button("close-settings", "Close").track_focus(&dialog.close).role(gpui::Role::Button)
                        .focus(|style| style.bg(rgb(HOVER)))
                        .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx)))))
                .when(dialog.show_shortcuts, |panel| panel.child(Self::shortcut_guide()))
                .when(!dialog.show_shortcuts, |panel| panel.child(div().id("appearance-settings-scroll").min_h_0().overflow_y_scroll().p_4()
                    .flex().flex_col().gap_2()
                    .child("App logo")
                    .child(div().text_xs().text_color(rgb(MUTED)).child("Changes the logo in the title bar."))
                    .child(div().flex().flex_wrap().gap_2().children(choices))
                    .child(div().mt_2().border_t_1().border_color(rgb(LINE)).pt_2().child("Motion"))
                    .child(div().flex().gap_2().items_center()
                        .child(button("reduce-motion", if motion { "✓ Reduce motion" } else { "○ Reduce motion" })
                            .track_focus(&dialog.motion).role(gpui::Role::Button).aria_selected(motion)
                            .focus(|style| style.bg(rgb(HOVER)))
                            .when(motion, |row| row.bg(rgb(SELECTED)))
                            .when(enabled, |row| row.on_click(cx.listener(|this, _, _, cx| this.change_settings(None, cx)))))
                        .child(div().text_xs().text_color(rgb(MUTED)).child("Stops tab and sidebar settling and Quick Preview animations.")))
                    .when(dialog.saving, |body| body.child(div().text_color(rgb(MUTED)).child("Saving settings…")))
                    .when_some(dialog.status, |body, message| body.child(div().text_color(rgb(MUTED)).child(message)))))))
    }
}
