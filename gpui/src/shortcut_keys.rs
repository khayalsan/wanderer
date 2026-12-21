//! User-visible shortcuts and their GPUI keystrokes share these definitions.
macro_rules! shortcuts {
    ($($id:ident: $keys:literal => $label:literal),+ $(,)?) => {
        $(pub const $id: &str = $keys;)+
        pub const SHOWN: &[(&str, &str)] = &[$(($label, $id)),+];
    };
}

shortcuts! {
    NEW_TAB: "ctrl-t" => "New tab",
    CLOSE_TAB: "ctrl-w" => "Close tab",
    NEXT_TAB: "ctrl-tab" => "Next tab",
    PREVIOUS_TAB: "ctrl-shift-tab" => "Previous tab",
    BACK: "alt-left" => "Back",
    FORWARD: "alt-right" => "Forward",
    UP: "alt-up" => "Parent folder",
    EDIT_PATH: "ctrl-l" => "Edit path",
    REFRESH: "f5" => "Refresh folder",
    FIND: "ctrl-f" => "Find in folder",
    LIST: "ctrl-1" => "List view",
    GRID: "ctrl-2" => "Grid view",
    PREVIEW: "space" => "Quick Preview",
    SPLIT: "ctrl-shift-f6" => "Toggle split view",
    PANE: "f6" => "Switch pane",
    DIVIDER: "ctrl-f6" => "Focus workspace dividers",
    SETTINGS: "ctrl-," => "Settings",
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
