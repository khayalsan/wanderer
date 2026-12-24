use super::*;
#[cfg(target_os = "linux")]
#[path = "settings_import_view.rs"]
mod profile_import;
#[cfg(target_os = "linux")]
#[path = "settings_tags_view.rs"]
mod tag_settings;
#[path = "settings_custom_view.rs"]
mod custom_theme;
use std::sync::OnceLock;
use wanderer_gpui::{
    appearance::{LogoColor, PanelLayout, Preferences, Store},
    theme_palette::{CustomColors, Palette, ThemeChoice},
};

pub(super) struct Settings {
    store: Option<Store>,
    persisted: Option<Preferences>,
    custom_palette: Option<Palette>,
    readable: bool,
    dialog: Option<SettingsDialog>,
    #[cfg(target_os = "linux")]
    import_read: Arc<std::sync::atomic::AtomicBool>,
    pub(super) shortcuts: shortcut_edit_view::ShortcutSettings,
}

pub(super) struct LoadedSettings {
    pub(super) shortcuts: shortcut_edit_view::LoadedShortcuts,
    store: Option<Store>,
    persisted: Option<Preferences>,
    readable: bool,
}

struct SettingsDialog {
    close: FocusHandle,
    page_switch: FocusHandle,
    theme_switch: FocusHandle,
    page: SettingsPage,
    themes: Vec<FocusHandle>,
    theme_scroll: gpui::ScrollHandle,
    custom_editor: Option<custom_theme::Editor>,
    shortcuts: shortcut_edit_view::ShortcutPage,
    logos: [FocusHandle; LogoColor::ALL.len()],
    layout: FocusHandle,
    automatic_folder_sizes: FocusHandle,
    appearance_scroll: gpui::ScrollHandle,
    #[cfg(target_os = "linux")]
    import_opener: FocusHandle,
    #[cfg(target_os = "linux")]
    pins_import_opener: FocusHandle,
    #[cfg(target_os = "linux")]
    profile_import: Option<profile_import::TransferImport>,
    #[cfg(target_os = "linux")]
    tags_opener: FocusHandle,
    #[cfg(target_os = "linux")]
    tag_labels: Option<tag_settings::Labels>,
    motion: FocusHandle,
    saving: bool,
    status: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsPage {
    Appearance,
    Shortcuts,
    Themes,
}

enum Change {
    Logo(LogoColor),
    Motion,
    Layout,
    AutomaticFolderSizes,
    Theme(ThemeChoice),
    Custom(CustomColors),
}

impl Settings {
    pub(super) fn load(home: Option<&std::path::Path>) -> LoadedSettings {
        let store = Store::for_user(home);
        let (persisted, readable) = match store.as_ref().map(Store::load) {
            Some(Ok(prefs)) => (prefs, true),
            _ => (None, false),
        };
        LoadedSettings {
            shortcuts: shortcut_edit_view::LoadedShortcuts::load(home),
            store,
            persisted,
            readable,
        }
    }

    pub(super) fn from_loaded(
        LoadedSettings {
            shortcuts,
            store,
            persisted,
            readable,
        }: LoadedSettings,
    ) -> Self {
        let custom_palette = persisted
            .as_ref()
            .filter(|prefs| prefs.theme == ThemeChoice::Custom)
            .and_then(|prefs| prefs.resolved_palette(false));
        Self {
            store,
            persisted,
            custom_palette,
            readable,
            dialog: None,
            #[cfg(target_os = "linux")]
            import_read: Default::default(),
            shortcuts: shortcut_edit_view::ShortcutSettings::new(shortcuts),
        }
    }

    pub(super) fn logo(&self) -> LogoColor {
        self.persisted
            .as_ref()
            .map_or(LogoColor::default(), |prefs| prefs.logo)
    }

    pub(super) fn theme(&self) -> ThemeChoice {
        self.persisted
            .as_ref()
            .map_or_else(ThemeChoice::default, |prefs| prefs.theme)
    }

    pub(super) fn palette(&self, system_dark: bool) -> Palette {
        let palette = self.persisted.as_ref().and_then(|prefs| {
            if prefs.theme == ThemeChoice::Custom {
                self.custom_palette
            } else {
                prefs.resolved_palette(system_dark)
            }
        });
        palette.unwrap_or_else(|| {
            ThemeChoice::Obsidian
                .preset(false)
                .expect("built-in palette")
        })
    }

    fn accept_persisted(&mut self, prefs: Preferences) {
        self.custom_palette = (prefs.theme == ThemeChoice::Custom)
            .then(|| prefs.resolved_palette(false))
            .flatten();
        self.persisted = Some(prefs);
    }

    pub(super) fn panel_layout(&self) -> PanelLayout {
        self.persisted
            .as_ref()
            .map_or_else(PanelLayout::default, |prefs| prefs.layout)
    }

    pub(super) fn automatic_folder_sizes(&self) -> bool {
        self.persisted
            .as_ref()
            .is_some_and(|prefs| prefs.automatic_folder_sizes)
    }

    fn reduce_motion(&self) -> bool {
        self.persisted
            .as_ref()
            .is_some_and(|prefs| prefs.reduce_motion)
    }

    pub(super) fn shortcut_page(&self) -> Option<&shortcut_edit_view::ShortcutPage> {
        Some(
            &self
                .dialog
                .as_ref()
                .filter(|d| d.page == SettingsPage::Shortcuts)?
                .shortcuts,
        )
    }

    pub(super) fn shortcut_page_mut(&mut self) -> Option<&mut shortcut_edit_view::ShortcutPage> {
        Some(
            &mut self
                .dialog
                .as_mut()
                .filter(|d| d.page == SettingsPage::Shortcuts)?
                .shortcuts,
        )
    }

    pub(super) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }
}

pub(super) fn system_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
    )
}

fn gallery_themes() -> impl Iterator<Item = ThemeChoice> {
    ThemeChoice::ALL.into_iter()
}

const THEME_GAP: f32 = 6.;
const THEME_INSETS: f32 = 34.; // panel borders and grid's two 16 px insets

fn theme_grid(panel_width: f32) -> (usize, f32) {
    let columns = match panel_width {
        width if width >= 536. => 4,
        width if width >= 406. => 3,
        width if width >= 270. => 2,
        _ => 1,
    };
    let width = (panel_width - THEME_INSETS - THEME_GAP * (columns - 1) as f32) / columns as f32;
    (columns, width)
}

fn theme_grid_step(choice: usize, columns: usize, count: usize, key: &str) -> Option<usize> {
    let column = choice % columns;
    match key {
        "left" if column > 0 => Some(choice - 1),
        "right" if column + 1 < columns && choice + 1 < count => Some(choice + 1),
        "up" => choice.checked_sub(columns),
        "down" if (choice / columns + 1) * columns < count => {
            Some((choice + columns).min(count - 1))
        }
        "home" => Some(0),
        "end" => count.checked_sub(1),
        _ => None,
    }
}

fn settings_button(id: &'static str, label: &'static str, frame: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded_lg()
        .border_1()
        .border_color(rgb(frame.control_border))
        .bg(rgb(frame.control))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(frame.control_hover)))
        .child(label)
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
            theme_switch: cx.focus_handle(),
            page: SettingsPage::Appearance,
            themes: gallery_themes().map(|_| cx.focus_handle()).collect(),
            theme_scroll: gpui::ScrollHandle::new(),
            custom_editor: None,
            shortcuts: shortcut_edit_view::ShortcutPage::new(cx),
            logos: std::array::from_fn(|_| cx.focus_handle()),
            layout: cx.focus_handle(),
            automatic_folder_sizes: cx.focus_handle(),
            appearance_scroll: gpui::ScrollHandle::new(),
            #[cfg(target_os = "linux")]
            import_opener: cx.focus_handle(),
            #[cfg(target_os = "linux")]
            pins_import_opener: cx.focus_handle(),
            #[cfg(target_os = "linux")]
            profile_import: None,
            #[cfg(target_os = "linux")]
            tags_opener: cx.focus_handle(),
            #[cfg(target_os = "linux")]
            tag_labels: None,
            motion: cx.focus_handle(),
            saving: false,
            status: (!self.settings.readable).then_some(
                "Appearance settings could not be read. Existing preferences were left unchanged.",
            ),
        });
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismiss_custom_theme(window, cx) {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.dismiss_tag_labels(window, cx) || self.dismiss_profile_import(window, cx) {
            return;
        }
        if self.settings.shortcuts.saving || self.settings.dialog.as_ref().is_some_and(|d| d.saving)
        {
            return;
        }
        if self.settings.dialog.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn change_settings(&mut self, change: Change, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.settings.import().is_some() {
            return;
        }
        let custom = matches!(change, Change::Custom(_));
        let Some(dialog) =
            self.settings.dialog.as_mut().filter(|d| {
                !d.saving && self.settings.readable && d.custom_editor.is_some() == custom
            })
        else {
            return;
        };
        let Some(store) = self.settings.store.clone() else {
            return;
        };
        let prior = self.settings.persisted.clone();
        if let Some(editor) = &dialog.custom_editor
            && editor.baseline != prior
        {
            dialog.status = Some("Appearance changed. Reopen Custom to review it again.");
            cx.notify();
            return;
        }
        let mut next = prior.clone().unwrap_or_default();
        match change {
            Change::Logo(color) if next.logo != color => next.logo = color,
            Change::Motion => next.reduce_motion = !next.reduce_motion,
            Change::AutomaticFolderSizes => {
                next.automatic_folder_sizes = !next.automatic_folder_sizes
            }
            Change::Layout => {
                next.layout = if next.layout.is_islands() {
                    PanelLayout::Joined
                } else {
                    PanelLayout::Islands
                }
            }
            Change::Theme(theme) if theme.is_available() && next.theme != theme => {
                next.theme = theme
            }
            Change::Custom(colors)
                if next.theme != ThemeChoice::Custom || next.custom_colors() != Some(colors) =>
            {
                next = next.with_custom_theme(colors);
            }
            _ => return,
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
                match result {
                    Ok(()) => {
                        if let Some(editor) = dialog.custom_editor.as_mut() {
                            editor.baseline = Some(next.clone());
                            dialog.status = Some("Custom theme saved.");
                        }
                        this.settings.accept_persisted(next);
                    }
                    Err(error) => {
                        dialog.status = Some(match error.kind() {
                            std::io::ErrorKind::AlreadyExists if custom =>
                                "Appearance changed in another window. Restart Wanderer before saving.",
                            std::io::ErrorKind::WouldBlock if custom =>
                                "Appearance is being saved in another window. Try again when it finishes.",
                            _ => "Could not save the change. Your previous setting is still active.",
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_settings_page(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.shortcuts.saving {
            return;
        }
        if let Some(dialog) = self.settings.dialog.as_mut().filter(|d| !d.saving) {
            if dialog.page == page {
                dialog.page = SettingsPage::Appearance;
            } else {
                dialog.page = page;
            }
            let switch = if page == SettingsPage::Themes {
                &dialog.theme_switch
            } else {
                &dialog.page_switch
            };
            switch.focus(window, cx);
            cx.notify();
        }
    }

    fn theme_swatch(choice: ThemeChoice, palette: Palette, frame: Palette, selected: bool) -> Div {
        let triple = |palette: Palette| {
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .h_full()
                .min_w_0()
                .flex_1()
                .bg(rgb(palette.canvas))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w_1_4()
                        .bg(rgb(palette.sidebar)),
                )
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .w_1_4()
                        .bg(rgb(palette.inspector)),
                )
                .child(
                    div()
                        .w_1_3()
                        .h(px(13.))
                        .rounded_sm()
                        .bg(rgb(palette.accent)),
                )
        };

        div()
            .relative()
            .w_full()
            .h(px(27.))
            .border_1()
            .border_color(rgb(palette.line))
            .rounded_md()
            .overflow_hidden()
            .flex()
            .items_center()
            .when_else(
                choice == ThemeChoice::System,
                |swatch| {
                    swatch
                        .child(triple(
                            ThemeChoice::Light.preset(false).expect("built-in palette"),
                        ))
                        .child(triple(
                            ThemeChoice::Dark.preset(true).expect("built-in palette"),
                        ))
                },
                |swatch| swatch.child(triple(palette)),
            )
            .when(selected, |swatch| {
                swatch.child(
                    div()
                        .absolute()
                        .right(px(3.))
                        .top(px(3.))
                        .size(px(18.))
                        .rounded_full()
                        .bg(rgb(frame.accent))
                        .text_color(rgb(frame.canvas))
                        .text_xs()
                        .line_height(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child("✓"),
                )
            })
    }

    fn choose_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        if choice == ThemeChoice::Custom {
            self.open_custom_theme(window, cx);
        } else {
            self.change_settings(Change::Theme(choice), cx);
        }
    }

    fn theme_picker(
        &self,
        dialog: &SettingsDialog,
        columns: usize,
        choice_width: f32,
        dark: bool,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Div {
        let chosen = self.settings.theme();
        let frame = self.settings.palette(dark);
        let choices: Vec<_> = gallery_themes().enumerate().collect();
        let remembered = self
            .settings
            .persisted
            .as_ref()
            .and_then(Preferences::custom_colors)
            .map(|colors| colors.derive().palette);

        div()
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Theme"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(frame.muted))
                            .child("System follows your operating system’s appearance."),
                    ),
            )
            .child(
                div()
                    .id("theme-settings-scroll")
                    .track_scroll(&dialog.theme_scroll)
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap(px(THEME_GAP))
                    .children(choices.chunks(columns).map(|row| {
                        div().flex().gap(px(THEME_GAP)).flex_shrink_0().children(
                            row.iter().copied().map(|(index, choice)| {
                                let selected = choice == chosen;
                                let swatch = choice
                                    .preset(dark)
                                    .or_else(|| {
                                        (choice == ThemeChoice::Custom)
                                            .then_some(remembered)
                                            .flatten()
                                    })
                                    .map_or_else(
                                        || {
                                            div()
                                                .h(px(27.))
                                                .w_full()
                                                .bg(rgb(frame.control))
                                                .rounded_md()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child("+")
                                        },
                                        |colors| {
                                            Self::theme_swatch(choice, colors, frame, selected)
                                        },
                                    );
                                div()
                                    .id(("theme-choice", index))
                                    .w(px(choice_width))
                                    .min_h(px(58.))
                                    .min_w_0()
                                    .px_1p5()
                                    .py_1p5()
                                    .track_focus(&dialog.themes[index])
                                    .role(gpui::Role::Button)
                                    .aria_label(choice.label())
                                    .aria_selected(selected)
                                    .border_1()
                                    .rounded_md()
                                    .bg(rgb(if selected {
                                        frame.accent_soft
                                    } else {
                                        frame.inspector
                                    }))
                                    .border_color(if selected {
                                        rgb(frame.accent).into()
                                    } else {
                                        rgba(0)
                                    })
                                    .text_color(rgb(if selected { frame.ink } else { frame.muted }))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .focus_visible(|style| {
                                        if selected {
                                            style.border_color(rgb(frame.accent))
                                        } else {
                                            style.bg(rgb(frame.control_hover))
                                        }
                                    })
                                    .child(swatch)
                                    .child(
                                        div()
                                            .text_xs()
                                            .line_height(px(15.))
                                            .when(selected, |label| {
                                                label.font_weight(gpui::FontWeight::SEMIBOLD)
                                            })
                                            .child(choice.label()),
                                    )
                                    .when(enabled, |button| {
                                        button
                                            .cursor_pointer()
                                            .when(!selected, |button| {
                                                button.hover(|style| {
                                                    style
                                                        .bg(rgb(frame.control_hover))
                                                        .text_color(rgb(frame.ink))
                                                })
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.choose_theme(choice, window, cx);
                                            }))
                                    })
                            }),
                        )
                    })),
            )
            .when(dialog.saving, |picker| {
                picker.child(
                    div()
                        .text_color(rgb(frame.muted))
                        .px_4()
                        .pb_2()
                        .child("Saving settings…"),
                )
            })
            .when_some(dialog.status, |picker, message| {
                picker.child(
                    div()
                        .text_color(rgb(frame.muted))
                        .px_4()
                        .pb_2()
                        .child(message),
                )
            })
    }

    pub(super) fn settings_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.settings.dialog.as_ref()?;
        if dialog.custom_editor.is_some() {
            return self.custom_theme_overlay(window, cx);
        }
        #[cfg(target_os = "linux")]
        if dialog.tag_labels.is_some() {
            return self.tag_labels_overlay(window, self.settings.palette(system_dark(window)), cx);
        }
        #[cfg(target_os = "linux")]
        if dialog.profile_import.is_some() {
            return self.profile_import_overlay(
                window,
                self.settings.palette(system_dark(window)),
                cx,
            );
        }
        let gallery = dialog.page == SettingsPage::Themes;
        let width = (f32::from(window.viewport_size().width) - 24.)
            .clamp(196., if gallery { 606. } else { 596. });
        let height = (f32::from(window.viewport_size().height) - 24.)
            .clamp(200., if gallery { 600. } else { 620. });
        let enabled = self.settings.readable && !dialog.saving;
        let active = self.settings.logo();
        let motion = self.settings.reduce_motion();
        let auto_sizes = self.settings.automatic_folder_sizes();
        let islands = self.settings.panel_layout().is_islands();
        let dark = system_dark(window);
        let frame = self.settings.palette(dark);
        let mut focus_chain = vec![
            dialog.close.clone(),
            dialog.page_switch.clone(),
            dialog.theme_switch.clone(),
        ];
        let header_focus_count = focus_chain.len();
        let (columns, theme_card_width) = theme_grid(width);
        match dialog.page {
            SettingsPage::Appearance => {
                focus_chain.extend(dialog.logos.iter().cloned());
                focus_chain.push(dialog.layout.clone());
                focus_chain.push(dialog.automatic_folder_sizes.clone());
                focus_chain.push(dialog.motion.clone());
                #[cfg(target_os = "linux")]
                focus_chain.extend([dialog.import_opener.clone(), dialog.pins_import_opener.clone(), dialog.tags_opener.clone()]);
            }
            SettingsPage::Themes => focus_chain.extend(dialog.themes.iter().cloned()),
            SettingsPage::Shortcuts => {
                focus_chain.extend(dialog.shortcuts.focus_targets(&self.settings.shortcuts))
            }
        }
        let choices = LogoColor::ALL
            .into_iter()
            .enumerate()
            .map(|(index, color)| {
                let chosen = color == active;
                div()
                    .id(("logo-color", index))
                    .w(px(76.))
                    .h(px(56.))
                    .track_focus(&dialog.logos[index])
                    .role(gpui::Role::Button)
                    .aria_label(color.label())
                    .aria_selected(chosen)
                    .bg(rgb(if chosen {
                        frame.accent_soft
                    } else {
                        frame.canvas
                    }))
                    .border_1()
                    .border_color(if chosen { rgb(frame.accent).into() } else { rgba(0) })
                    .rounded_lg()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .focus(|style| style.border_color(rgb(frame.accent)))
                    .child(brand_icon(color, 28.))
                    .child(div().text_xs().child(color.label()))
                    .when(enabled, |choice| {
                        choice
                            .cursor_pointer()
                            .when(!chosen, |choice| choice.hover(|style| style.bg(rgb(frame.control_hover))))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_settings(Change::Logo(color), cx)
                            }))
                    })
            });
        #[cfg(target_os = "linux")]
        let transfer = [
            div()
                .mt_2()
                .border_t_1()
                .border_color(rgb(frame.line))
                .pt_2()
                .child("Transfer"),
            div()
                .flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(
                    settings_button("open-appearance-transfer", "Import appearance…", frame)
                        .track_focus(&dialog.import_opener)
                        .role(gpui::Role::Button)
                        .focus(|style| style.bg(rgb(frame.control_hover)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_profile_import(profile_import::Kind::Appearance, window, cx)
                        })),
                )
                .child(
                    settings_button("open-pins-transfer", "Import Pins…", frame)
                        .track_focus(&dialog.pins_import_opener)
                        .role(gpui::Role::Button)
                        .focus(|style| style.bg(rgb(frame.control_hover)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_profile_import(profile_import::Kind::Pins, window, cx)
                        })),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(frame.muted))
                        .child("Review a compatible 1.5 transfer file."),
                ),
            div().mt_2().border_t_1().border_color(rgb(frame.line)).pt_2().child("Tags"),
            div().child(
                settings_button("open-tag-labels", "Tag labels…", frame)
                    .track_focus(&dialog.tags_opener).role(gpui::Role::Button)
                    .focus(|style| style.bg(rgb(frame.control_hover)))
                    .on_click(cx.listener(|this, _, window, cx| this.open_tag_labels(window, cx)))
            ),
        ];
        #[cfg(not(target_os = "linux"))]
        let transfer = std::iter::empty::<Div>();
        Some(div().absolute().inset_0().occlude().bg(rgba(frame.scrim))
            .key_context("AppearanceSettings").flex().items_center().justify_center()
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                if this.route_shortcut_recording_key(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => {
                        if !this.stop_shortcut_recording(window, cx) {
                            this.close_settings(window, cx);
                        }
                    },
                    "tab" => {
                        let count = focus_chain.len();
                        let i = focus_chain.iter().position(|handle| handle.is_focused(window)).unwrap_or(0);
                        let step = if event.keystroke.modifiers.shift { count - 1 } else { 1 };
                        let next = (i + step) % count;
                        if let Some(dialog) = this.settings.dialog.as_ref().filter(|d| d.page == SettingsPage::Themes) {
                            if let Some(choice) = next.checked_sub(header_focus_count) {
                                dialog.theme_scroll.scroll_to_item(choice / columns);
                                cx.notify();
                            }
                        }
                        if let Some(dialog) = this.settings.dialog.as_ref().filter(|d| d.page == SettingsPage::Appearance) {
                            let target = &focus_chain[next];
                            let item = if dialog.logos.contains(target) { Some(2) }
                                else if target == &dialog.layout { Some(4) }
                                else if target == &dialog.automatic_folder_sizes { Some(6) }
                                else if target == &dialog.motion { Some(8) }
                                else { None };
                            #[cfg(target_os = "linux")]
                            let item = item.or_else(|| (target == &dialog.import_opener || target == &dialog.pins_import_opener).then_some(10)).or_else(|| (target == &dialog.tags_opener).then_some(12));
                            if let Some(item) = item {
                                dialog.appearance_scroll.scroll_to_item(item);
                                cx.notify();
                            }
                        }
                        if let Some(page) = this.settings.shortcut_page() {
                            page.scroll_to(&focus_chain[next]);
                            cx.notify();
                        }
                        focus_chain[next].focus(window, cx);
                    }
                    key @ ("up" | "down" | "left" | "right" | "home" | "end") => {
                        let Some(dialog) = this.settings.dialog.as_ref().filter(|d| d.page == SettingsPage::Themes) else { return; };
                        let Some(choice) = dialog.themes.iter().position(|handle| handle.is_focused(window)) else { return; };
                        let modifiers = event.keystroke.modifiers;
                        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
                            return;
                        }
                        if let Some(next) = theme_grid_step(choice, columns, dialog.themes.len(), key) {
                            dialog.theme_scroll.scroll_to_item(next / columns);
                            dialog.themes[next].focus(window, cx);
                            cx.notify();
                        }
                    }
                    "enter" | "space" if !event.is_held && !event.keystroke.modifiers.modified()
                        && this.settings.dialog.as_ref().is_some_and(|d| d.page == SettingsPage::Themes) =>
                    {
                        let Some(index) = this.settings.dialog.as_ref().and_then(|d| {
                            d.themes.iter().position(|handle| handle.is_focused(window))
                        }) else { return; };
                        if let Some(choice) = gallery_themes().nth(index) {
                            this.choose_theme(choice, window, cx);
                        }
                    }
                    #[cfg(target_os = "linux")]
                    "enter" | "space" if !event.keystroke.modifiers.modified()
                        && this.settings.dialog.as_ref().is_some_and(|d| d.page == SettingsPage::Appearance && d.tags_opener.is_focused(window)) =>
                    {
                        if !event.is_held {
                            this.open_tag_labels(window, cx);
                        }
                    }
                    #[cfg(target_os = "linux")]
                    "enter" | "space" if !event.keystroke.modifiers.modified()
                        && this.settings.dialog.as_ref().is_some_and(|d| d.page == SettingsPage::Appearance && (d.import_opener.is_focused(window) || d.pins_import_opener.is_focused(window))) =>
                    {
                        if !event.is_held {
                            let kind = if this.settings.dialog.as_ref().is_some_and(|dialog| dialog.pins_import_opener.is_focused(window)) {
                                profile_import::Kind::Pins
                            } else {
                                profile_import::Kind::Appearance
                            };
                            this.open_profile_import(kind, window, cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(panel(cx, frame.inspector).border_color(rgb(frame.line)).text_color(rgb(frame.ink)).w(px(width)).max_h(px(height)).overflow_hidden().shadow_lg()
                .child(div().px_4().py_2().min_h(px(54.)).flex_shrink_0().flex().flex_col().gap_2()
                    .border_b_1().border_color(rgb(frame.line))
                    .child(div().flex().flex_wrap().items_center().justify_between().gap_2()
                        .child(div().flex().items_center().gap_2()
                            .child(div().size(px(34.)).rounded_lg().bg(rgb(frame.accent_soft))
                                .flex().items_center().justify_center()
                                .child(title_toolbar::Glyph::Settings.icon(frame.accent_ink).size(px(19.))))
                            .child(div().text_size(px(21.)).font_weight(gpui::FontWeight::SEMIBOLD).child("Settings")))
                        .child(div().id("close-settings").size(px(25.)).flex_shrink_0()
                            .flex().items_center().justify_center().rounded_md()
                            .border_1().border_color(rgba(0)).cursor_pointer()
                            .track_focus(&dialog.close).role(gpui::Role::Button).aria_label("Close settings")
                            .hover(|style| style.bg(rgb(frame.control_hover)))
                            .focus(|style| style.bg(rgb(frame.control_hover)).border_color(rgb(frame.accent)))
                            .child(title_toolbar::Glyph::Close.icon(frame.muted).size(px(15.)))
                            .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx)))))
                    .child(div().flex().flex_wrap().gap_2()
                        .child(settings_button("settings-page-switch", if dialog.page == SettingsPage::Shortcuts { "Appearance" } else { "Keyboard shortcuts" }, frame)
                            .track_focus(&dialog.page_switch).role(gpui::Role::Button)
                            .focus(|style| style.bg(rgb(frame.control_hover)))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_settings_page(SettingsPage::Shortcuts, window, cx))))
                        .child(settings_button("settings-theme-switch", if dialog.page == SettingsPage::Themes { "Appearance" } else { "Themes" }, frame)
                            .track_focus(&dialog.theme_switch).role(gpui::Role::Button)
                            .focus(|style| style.bg(rgb(frame.control_hover)))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_settings_page(SettingsPage::Themes, window, cx))))))
                .when(dialog.page == SettingsPage::Shortcuts, |panel| panel.child(self.shortcut_guide(&dialog.shortcuts, frame, cx)))
                .when(dialog.page == SettingsPage::Themes, |panel| panel.child(self.theme_picker(dialog, columns, theme_card_width, dark, enabled, cx)))
                .when(dialog.page == SettingsPage::Appearance, |panel| panel.child(div().id("appearance-settings-scroll").track_scroll(&dialog.appearance_scroll).min_h_0().overflow_y_scroll().px_4().pt_3().pb_4()
                    .flex().flex_col().gap_2()
                    .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child("App logo"))
                    .child(div().text_xs().text_color(rgb(frame.muted)).child("Changes the logo in the title bar."))
                    .child(div().flex().flex_wrap().gap_2().children(choices))
                    .child(div().mt_3().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child("Workspace layout"))
                    .child(div().flex().flex_wrap().gap_2().items_center().p_3().rounded_lg()
                        .border_1().border_color(rgb(frame.line)).bg(rgb(frame.canvas))
                        .child(settings_button("workspace-layout", if islands { "Islands" } else { "Joined" }, frame)
                            .track_focus(&dialog.layout).role(gpui::Role::Button)
                            .aria_label(if islands { "Workspace layout: Islands. Switch to Joined" } else { "Workspace layout: Joined. Switch to Islands" })
                            .focus(|style| style.bg(rgb(frame.control_hover)))
                            .when(enabled, |row| row.on_click(cx.listener(|this, _, _, cx| this.change_settings(Change::Layout, cx)))))
                        .child(div().text_xs().text_color(rgb(frame.muted)).child(if islands { "Separated panels with rounded edges" } else { "Edge-to-edge panels with straight edges" })))
                    .child(div().mt_3().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child("Folders"))
                    .child(div().flex().flex_wrap().gap_2().items_center().p_3().rounded_lg()
                        .border_1().border_color(rgb(frame.line)).bg(rgb(frame.canvas))
                        .child(settings_button("automatic-folder-sizes", if auto_sizes { "✓ Automatic folder sizes" } else { "○ Automatic folder sizes" }, frame)
                            .track_focus(&dialog.automatic_folder_sizes).role(gpui::Role::Button).aria_selected(auto_sizes)
                            .focus(|style| style.bg(rgb(frame.control_hover)))
                            .when(auto_sizes, |row| row.bg(rgb(frame.accent_soft)))
                            .when(enabled, |row| row.on_click(cx.listener(|this, _, _, cx| this.change_settings(Change::AutomaticFolderSizes, cx)))))
                        .child(div().text_xs().text_color(rgb(frame.muted)).child("Measures only the selected folder in Details.")))
                    .child(div().mt_3().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child("Motion"))
                    .child(div().flex().flex_wrap().gap_2().items_center().p_3().rounded_lg()
                        .border_1().border_color(rgb(frame.line)).bg(rgb(frame.canvas))
                        .child(settings_button("reduce-motion", if motion { "✓ Reduce motion" } else { "○ Reduce motion" }, frame)
                            .track_focus(&dialog.motion).role(gpui::Role::Button).aria_selected(motion)
                            .focus(|style| style.bg(rgb(frame.control_hover)))
                            .when(motion, |row| row.bg(rgb(frame.accent_soft)))
                            .when(enabled, |row| row.on_click(cx.listener(|this, _, _, cx| this.change_settings(Change::Motion, cx)))))
                        .child(div().text_xs().text_color(rgb(frame.muted)).child("Stops tab and sidebar settling and Quick Preview animations.")))
                    .children(transfer)
                    .when(dialog.saving, |body| body.child(div().text_color(rgb(frame.muted)).child("Saving settings…")))
                    .when_some(dialog.status, |body, message| body.child(div().text_color(rgb(frame.muted)).child(message)))))))
    }
}

#[cfg(test)]
mod gallery_tests {
    use super::*;

    #[test]
    fn four_columns_appear_only_when_cards_can_stay_readable() {
        for (width, columns) in [
            (606., 4),
            (536., 4),
            (535., 3),
            (407., 3),
            (300., 2),
            (269., 1),
            (196., 1),
        ] {
            let (actual, card) = theme_grid(width);
            assert_eq!(actual, columns);
            assert!(card >= 110.);
            let occupied = card * columns as f32 + THEME_GAP * (columns - 1) as f32 + THEME_INSETS;
            assert!((occupied - width).abs() < 0.01);
        }
    }

    #[test]
    fn keyboard_grid_uses_visible_columns_without_wrapping_or_entering_incomplete_cell() {
        assert_eq!(theme_grid_step(1, 4, 19, "down"), Some(5));
        assert_eq!(theme_grid_step(1, 2, 19, "down"), Some(3));
        assert_eq!(theme_grid_step(3, 4, 19, "right"), None);
        assert_eq!(theme_grid_step(15, 4, 19, "down"), Some(18));
        assert_eq!(theme_grid_step(18, 4, 19, "right"), None);
        assert_eq!(theme_grid_step(18, 4, 19, "down"), None);
        assert_eq!(theme_grid_step(18, 4, 19, "home"), Some(0));
    }
}
