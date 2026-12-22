//! User-visible shortcuts and their GPUI keystrokes share these definitions.
macro_rules! shortcuts {
    ($($constant:ident: $action:ident($id:literal), $keys:literal => $label:literal),+ $(,)?) => {
        $(pub const $constant: &str = $keys;)+
        pub const SHOWN: &[(&str, &str)] = &[$(($label, $constant)),+];

        // main.rs still uses the default-only guide until preference binding is adopted.
        #[allow(dead_code)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize, serde::Serialize)]
        pub enum ShortcutAction {
            $(#[serde(rename = $id)] $action,)+
        }

        #[allow(dead_code)]
        impl ShortcutAction {
            pub const ALL: &[Self] = &[$(Self::$action),+];

            /// Stable, human-readable preference key. IDs shared with 1.x
            /// match that catalog, but GPUI uses its own versioned profile.
            pub const fn id(self) -> &'static str {
                match self {
                    $(Self::$action => $id),+
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$action => $label),+
                }
            }

            pub const fn default_key(self) -> &'static str {
                match self {
                    $(Self::$action => $constant),+
                }
            }

            /// Defaults added after the first native shortcut catalog may
            /// not steal an already-customized chord from a saved profile.
            pub const fn may_yield_default(self) -> bool {
                matches!(self, Self::SystemSearch | Self::NewFolder | Self::Sidebar | Self::Details | Self::Terminal | Self::RenameFile)
            }

            /// Keep reserved profile IDs across platforms without claiming
            /// native capability for an ordinary unavailable action.
            pub const fn available(self) -> bool {
                !matches!(self, Self::NewFolder | Self::Terminal | Self::RenameFile) || cfg!(target_os = "linux")
            }

            /// F6 and Ctrl+F6 also route focus out of the embedded Terminal.
            /// Keep them fixed until that routing has one consistent design.
            pub const fn is_editable(self) -> bool {
                !matches!(self, Self::SwitchPane | Self::FocusDivider)
            }
        }
    };
}

shortcuts! {
    NEW_TAB: NewTab("newTab"), "ctrl-t" => "New tab",
    CLOSE_TAB: CloseTab("closeTab"), "ctrl-w" => "Close tab",
    NEXT_TAB: NextTab("nextTab"), "ctrl-tab" => "Next tab",
    PREVIOUS_TAB: PreviousTab("previousTab"), "ctrl-shift-tab" => "Previous tab",
    BACK: Back("back"), "alt-left" => "Back",
    FORWARD: Forward("forward"), "alt-right" => "Forward",
    UP: Parent("parent"), "alt-up" => "Parent folder",
    EDIT_PATH: EditPath("path"), "ctrl-l" => "Edit path",
    REFRESH: Refresh("refresh"), "f5" => "Refresh folder",
    FIND: Find("find"), "ctrl-f" => "Find in folder",
    SYSTEM_SEARCH: SystemSearch("systemSearch"), "ctrl-shift-f" => "Search system index",
    NEW_FOLDER: NewFolder("newFolder"), "ctrl-shift-n" => "New folder",
    RENAME_FILE: RenameFile("renameFile"), "f2" => "Rename selected file",
    LIST: List("list"), "ctrl-1" => "List view",
    GRID: Grid("grid"), "ctrl-2" => "Grid view",
    PREVIEW: Preview("preview"), "space" => "Quick Preview",
    SIDEBAR: Sidebar("sidebar"), "ctrl-b" => "Toggle Places",
    DETAILS: Details("details"), "ctrl-i" => "Toggle Details",
    SPLIT: ToggleSplit("split"), "ctrl-shift-f6" => "Toggle split view",
    PANE: SwitchPane("pane"), "f6" => "Switch pane",
    DIVIDER: FocusDivider("divider"), "ctrl-f6" => "Focus workspace dividers",
    TERMINAL: Terminal("terminal"), "ctrl-`" => "Open or focus Terminal",
    SETTINGS: Settings("settings"), "ctrl-," => "Settings",
}

pub fn key_label(key: &str) -> String {
    match key {
        "ctrl" => "Ctrl".into(),
        "shift" => "Shift".into(),
        "alt" => "Alt".into(),
        "tab" => "Tab".into(),
        "left" => "Left".into(),
        "right" => "Right".into(),
        "up" => "Up".into(),
        "space" => "Space".into(),
        _ => key.to_ascii_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn guide_formats_modifiers_and_keys_and_does_not_duplicate_a_binding() {
        let seen: HashSet<_> = SHOWN.iter().map(|(_, key)| *key).collect();
        assert_eq!(seen.len(), SHOWN.len());
        assert_eq!(ShortcutAction::ALL.len(), SHOWN.len());
        for (action, (label, key)) in ShortcutAction::ALL.iter().zip(SHOWN) {
            assert_eq!(action.label(), *label);
            assert_eq!(action.default_key(), *key);
            assert_eq!(serde_json::to_value(action).unwrap(), action.id());
        }
        assert_eq!(
            SETTINGS.split('-').map(key_label).collect::<Vec<_>>(),
            ["Ctrl", ","]
        );
        assert_eq!(
            PREVIOUS_TAB.split('-').map(key_label).collect::<Vec<_>>(),
            ["Ctrl", "Shift", "Tab"]
        );
    }
}
