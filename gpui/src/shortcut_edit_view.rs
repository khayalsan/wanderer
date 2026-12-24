use super::*;
use wanderer_gpui::{
    shortcut_keys::ShortcutAction,
    shortcut_preferences::{Preferences, Store, label},
    theme_palette::Palette,
};

fn effective_label(prefs: &Preferences, action: ShortcutAction) -> String {
    if !action.available() {
        "Unavailable on this platform".into()
    } else if let Some(chord) = prefs.effective(action) {
        label(chord)
    } else if let Some(owner) = prefs.default_owner(action) {
        format!("Default used by {}", owner.label())
    } else {
        "Disabled".into()
    }
}

pub(super) struct LoadedShortcuts {
    store: Option<Store>,
    persisted: Option<Preferences>,
    active: Preferences,
    readable: bool,
    fallback: bool,
}

impl LoadedShortcuts {
    pub(super) fn load(home: Option<&std::path::Path>) -> Self {
        let store = Store::for_user(home);
        let (persisted, readable) = match store.as_ref().map(Store::load) {
            Some(Ok(saved)) => (saved, true),
            _ => (None, false),
        };
        Self {
            store,
            active: persisted.clone().unwrap_or_default(),
            persisted,
            readable,
            fallback: false,
        }
    }

    pub(super) fn use_defaults_on_startup(&mut self) {
        self.active = Preferences::default();
        self.fallback = true;
    }

    pub(super) fn active(&self) -> &Preferences {
        &self.active
    }
}

pub(super) struct ShortcutSettings {
    loaded: LoadedShortcuts,
    saved: Preferences,
    pub(super) saving: bool,
    status: Option<String>,
}

impl ShortcutSettings {
    pub(super) fn new(loaded: LoadedShortcuts) -> Self {
        Self {
            saved: loaded.persisted.clone().unwrap_or_default(),
            loaded,
            saving: false,
            status: None,
        }
    }

    /// Reflect this process's bindings, not preferences saved for restart.
    pub(super) fn active_chord_label(&self, action: ShortcutAction) -> Option<String> {
        self.loaded.active().effective(action).map(label)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn active_keystroke(&self, action: ShortcutAction) -> Option<gpui::Keystroke> {
        self.loaded.active().effective(action)
            .and_then(|key| gpui::Keystroke::parse_with_os(key, gpui::OperatingSystem::Linux).ok())
    }

    fn warning(&self) -> Option<&str> {
        self.status.as_deref().or(if self.loaded.fallback {
            Some("Wanderer could not activate the saved shortcuts on this keyboard. Defaults are active for now.")
        } else { None }).or_else(|| {
            (!self.loaded.readable).then_some(
                "Could not read shortcut preferences. Defaults are active; editing is unavailable.",
            )
        })
    }
}

struct Recorder {
    action: ShortcutAction,
    candidate: Option<String>,
    error: Option<String>,
}

pub(super) struct ShortcutPage {
    rows: Vec<FocusHandle>,
    scroll: gpui::ScrollHandle,
    reset_all: FocusHandle,
    record: FocusHandle,
    save: FocusHandle,
    reset: FocusHandle,
    disable: FocusHandle,
    done: FocusHandle,
    editor: Option<Recorder>,
}

impl ShortcutPage {
    pub(super) fn new(cx: &mut Context<Browser>) -> Self {
        Self {
            rows: ShortcutAction::ALL
                .iter()
                .map(|_| cx.focus_handle())
                .collect(),
            scroll: gpui::ScrollHandle::new(),
            reset_all: cx.focus_handle(),
            record: cx.focus_handle(),
            save: cx.focus_handle(),
            reset: cx.focus_handle(),
            disable: cx.focus_handle(),
            done: cx.focus_handle(),
            editor: None,
        }
    }

    pub(super) fn focus_targets(&self, settings: &ShortcutSettings) -> Vec<FocusHandle> {
        if self.editor.is_some() {
            return [
                &self.record,
                &self.save,
                &self.reset,
                &self.disable,
                &self.done,
            ]
            .into_iter()
            .cloned()
            .collect();
        }
        if !settings.loaded.readable {
            return vec![];
        }
        self.rows
            .iter()
            .zip(ShortcutAction::ALL)
            .filter(|(_, action)| action.is_editable() && action.available())
            .map(|(focus, _)| focus.clone())
            .chain(std::iter::once(self.reset_all.clone()))
            .collect()
    }

    pub(super) fn scroll_to(&self, focus: &FocusHandle) {
        if self.editor.is_none() {
            if let Some(index) = self.rows.iter().position(|row| row == focus) {
                self.scroll.scroll_to_item(index);
            }
        }
    }
}

enum Change {
    Assign(ShortcutAction, String),
    Reset(ShortcutAction),
    Disable(ShortcutAction),
    ResetAll,
}

fn chord_for_event(key: &gpui::Keystroke) -> Option<String> {
    if matches!(
        key.key.as_str(),
        "ctrl" | "control" | "shift" | "alt" | "super" | "meta" | "command" | "win"
    ) {
        return None;
    }
    let mods = key.modifiers;
    let mut chord = String::new();
    for (pressed, part) in [
        (mods.control, "ctrl-"),
        (mods.alt, "alt-"),
        (mods.shift, "shift-"),
        (mods.platform, "super-"),
        (mods.function, "fn-"),
    ] {
        if pressed {
            chord.push_str(part);
        }
    }
    chord.push_str(&key.key);
    Some(chord)
}

impl Browser {
    fn start_shortcut_recording(
        &mut self,
        action: ShortcutAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = &mut self.settings.shortcuts;
        if !action.available()
            || !action.is_editable()
            || !settings.loaded.readable
            || settings.saving
        {
            return;
        }
        let Some(page) = self.settings.shortcut_page_mut() else {
            return;
        };
        page.editor = Some(Recorder {
            action,
            candidate: None,
            error: None,
        });
        page.record.focus(window, cx);
        cx.notify();
    }

    pub(super) fn stop_shortcut_recording(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings.shortcuts.saving {
            return true;
        }
        let Some(page) = self.settings.shortcut_page_mut() else {
            return false;
        };
        let Some(editor) = page.editor.take() else {
            return false;
        };
        if let Some(index) = ShortcutAction::ALL
            .iter()
            .position(|&action| action == editor.action)
        {
            page.scroll.scroll_to_item(index);
            page.rows[index].focus(window, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn route_shortcut_recording_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(event.keystroke.key.as_str(), "tab" | "escape")
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform
        {
            return false;
        }
        let Some(page) = self.settings.shortcut_page() else {
            return false;
        };
        if !page.record.is_focused(window) || page.editor.is_none() {
            return false;
        }
        if self.settings.shortcuts.saving {
            return true;
        }
        if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
            self.apply_recorded_shortcut(window, cx);
            return true;
        }
        if let Some(chord) = chord_for_event(&event.keystroke) {
            let action = page.editor.as_ref().expect("recording").action;
            let outcome = self.settings.shortcuts.saved.validate(action, &chord);
            if let Some(editor) = self
                .settings
                .shortcut_page_mut()
                .and_then(|page| page.editor.as_mut())
            {
                match outcome {
                    Ok(candidate) => {
                        editor.candidate = Some(candidate);
                        editor.error = None;
                    }
                    Err(error) => {
                        editor.candidate = None;
                        editor.error = Some(error.to_string());
                    }
                }
            }
            cx.notify();
        }
        true
    }

    fn apply_recorded_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self
            .settings
            .shortcut_page()
            .and_then(|page| page.editor.as_ref())
        else {
            return;
        };
        let Some(chord) = editor.candidate.clone() else {
            return;
        };
        self.change_shortcut(Change::Assign(editor.action, chord), window, cx);
    }

    fn change_shortcut(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &mut self.settings.shortcuts;
        if !settings.loaded.readable || settings.saving {
            return;
        }
        let Some(store) = settings.loaded.store.clone() else {
            return;
        };
        let mut next = settings.saved.clone();
        let result = match change {
            Change::Assign(action, key) => next.set(action, &key),
            Change::Reset(action) => next.reset(action),
            Change::Disable(action) => next.disable(action),
            Change::ResetAll => {
                next.reset_all();
                Ok(())
            }
        };
        if let Err(error) = result {
            settings.status = Some(error.to_string());
            cx.notify();
            return;
        }
        if settings.saved == next {
            self.stop_shortcut_recording(window, cx);
            return;
        }
        let prior = settings.loaded.persisted.clone();
        settings.saving = true;
        settings.status = None;
        let job = cx
            .background_executor()
            .spawn(async move { (store.save(prior.as_ref(), &next), next) });
        cx.spawn_in(window, async move |browser, cx| {
            let (result, next) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                let settings = &mut this.settings.shortcuts;
                settings.saving = false;
                if result.is_ok() {
                    settings.loaded.persisted = Some(next.clone());
                    settings.saved = next;
                    this.stop_shortcut_recording(window, cx);
                } else {
                    settings.status = Some(
                        "Could not save the shortcut. Existing preferences were left unchanged."
                            .into(),
                    );
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn shortcut_guide(
        &self,
        page: &ShortcutPage,
        frame: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let prefs = &self.settings.shortcuts;
        let enabled = !prefs.saving && prefs.loaded.readable;
        let changes_pending = prefs.saved != *prefs.loaded.active();
        let mut guide = div()
            .flex()
            .flex_col()
            .min_h_0()
            .p_4()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(frame.muted))
                    .child(if changes_pending {
                        "Saved changes take effect after restarting Wanderer."
                    } else {
                        "Select a shortcut to edit it. Changes take effect after restart."
                    }),
            )
            .when_some(prefs.warning().map(str::to_owned), |guide, text| {
                guide.child(div().text_xs().text_color(rgb(frame.warning())).child(text))
            })
            .when(prefs.saving, |guide| {
                guide.child(div().text_xs().child("Saving…"))
            });
        if let Some(editor) = page.editor.as_ref() {
            let action = editor.action;
            let current = effective_label(&prefs.saved, action);
            let instruction = editor
                .candidate
                .as_deref()
                .map(label)
                .unwrap_or_else(|| "Press the new shortcut".into());
            let can_save = enabled && editor.candidate.is_some();
            return guide
                .child(
                    div()
                        .text_sm()
                        .child(format!("{} · {}", action.label(), current)),
                )
                .child(
                    div()
                        .id("record-shortcut")
                        .track_focus(&page.record)
                        .role(gpui::Role::Button)
                        .aria_label("Record new shortcut")
                        .min_h(px(29.))
                        .px_2()
                        .py_1()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(frame.control_border))
                        .bg(rgb(frame.control))
                        .focus(|s| s.border_color(rgb(frame.focus)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(page) = this.settings.shortcut_page() {
                                page.record.focus(window, cx);
                            }
                        }))
                        .child(instruction),
                )
                .when_some(editor.error.clone(), |guide, text| {
                    guide.child(div().text_xs().text_color(rgb(frame.warning())).child(text))
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            button(cx, "save-shortcut", "Save shortcut")
                                .track_focus(&page.save)
                                .role(gpui::Role::Button)
                                .focus(|s| s.bg(rgb(frame.control_hover)))
                                .when(!can_save, |b| b.text_color(rgb(frame.muted)))
                                .when(can_save, |b| {
                                    b.on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_recorded_shortcut(window, cx)
                                    }))
                                }),
                        )
                        .child(
                            button(cx, "reset-shortcut", "Use default")
                                .track_focus(&page.reset)
                                .role(gpui::Role::Button)
                                .focus(|s| s.bg(rgb(frame.control_hover)))
                                .when(enabled, |b| {
                                    b.on_click(cx.listener(move |this, _, window, cx| {
                                        this.change_shortcut(Change::Reset(action), window, cx)
                                    }))
                                }),
                        )
                        .child(
                            button(cx, "disable-shortcut", "Disable")
                                .track_focus(&page.disable)
                                .role(gpui::Role::Button)
                                .focus(|s| s.bg(rgb(frame.control_hover)))
                                .when(enabled, |b| {
                                    b.on_click(cx.listener(move |this, _, window, cx| {
                                        this.change_shortcut(Change::Disable(action), window, cx)
                                    }))
                                }),
                        )
                        .child(
                            button(cx, "done-shortcut", "Back")
                                .track_focus(&page.done)
                                .role(gpui::Role::Button)
                                .focus(|s| s.bg(rgb(frame.control_hover)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.stop_shortcut_recording(window, cx);
                                })),
                        ),
                );
        }
        guide = guide.child(
            div()
                .id("shortcut-settings-scroll")
                .track_scroll(&page.scroll)
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px_2()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(frame.muted))
                        .child("Select all visible items in the file pane: Ctrl+A, or Shift+A with explicit Types active (fixed)."),
                )
                .children(ShortcutAction::ALL.iter().copied().enumerate().map(
                    |(index, action)| {
                        let editable = action.is_editable() && action.available();
                        let active = effective_label(&prefs.saved, action);
                        div()
                            .id(("shortcut-row", index))
                            .px_2()
                            .min_h(px(37.))
                            .gap(px(10.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.))
                            .border_b_1()
                            .border_color(rgb(frame.line))
                            .child(div().py_1().child(action.label()))
                            .child(
                                div()
                                    .min_w(px(105.))
                                    .rounded_lg()
                                    .bg(rgb(frame.control))
                                    .border_1()
                                    .border_color(rgb(frame.control_border))
                                    .px_2()
                                    .py_1()
                                    .text_right()
                                    .text_size(px(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(if editable || !action.available() {
                                        active
                                    } else {
                                        format!("{active} · fixed")
                                    }),
                            )
                            .when(enabled && editable, |row| {
                                row.track_focus(&page.rows[index])
                                    .role(gpui::Role::Button)
                                    .aria_label(format!("Edit shortcut for {}", action.label()))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(frame.control_hover)))
                                    .focus(|s| s.bg(rgb(frame.accent_soft)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_shortcut_recording(action, window, cx)
                                    }))
                            })
                    },
                )),
        );
        guide.when(prefs.loaded.readable, |guide| {
            guide.child(
                button(cx, "reset-all-shortcuts", "Reset all shortcuts")
                    .track_focus(&page.reset_all)
                    .role(gpui::Role::Button)
                    .focus(|s| s.bg(rgb(frame.control_hover)))
                    .when(enabled, |b| {
                        b.on_click(cx.listener(|this, _, window, cx| {
                            this.change_shortcut(Change::ResetAll, window, cx)
                        }))
                    }),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hint_labels_use_only_the_activated_shortcuts() {
        let mut custom = Preferences::default();
        custom.set(ShortcutAction::List, "ctrl-shift-8").unwrap();
        custom.disable(ShortcutAction::Grid).unwrap();
        let loaded = |active, persisted| LoadedShortcuts {
            store: None,
            persisted: Some(persisted),
            active,
            readable: true,
            fallback: false,
        };

        let pending = ShortcutSettings::new(loaded(Preferences::default(), custom.clone()));
        assert_eq!(
            pending.active_chord_label(ShortcutAction::List).as_deref(),
            Some("Ctrl+1")
        );
        assert_eq!(
            pending.active_chord_label(ShortcutAction::Grid).as_deref(),
            Some("Ctrl+2")
        );

        let active = ShortcutSettings::new(loaded(custom, Preferences::default()));
        assert_eq!(
            active.active_chord_label(ShortcutAction::List).as_deref(),
            Some("Ctrl+Shift+8")
        );
        assert!(active.active_chord_label(ShortcutAction::Grid).is_none());
    }

    #[test]
    fn recorder_preserves_modifier_state_in_an_unambiguous_order() {
        let key = gpui::Keystroke::parse("ctrl-shift-k").unwrap();
        assert_eq!(chord_for_event(&key).as_deref(), Some("ctrl-shift-k"));
        let key = gpui::Keystroke::parse("shift").unwrap();
        assert_eq!(chord_for_event(&key), None);
    }
}
