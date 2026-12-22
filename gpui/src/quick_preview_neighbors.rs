use super::*;
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Previous,
    Next,
}

pub(super) struct Neighbors<'a> {
    previous: Option<&'a Row>,
    next: Option<&'a Row>,
}

impl<'a> Neighbors<'a> {
    pub(super) fn get(&self, direction: Direction) -> Option<&'a Row> {
        match direction {
            Direction::Previous => self.previous,
            Direction::Next => self.next,
        }
    }
}

/// The iterator is exactly the originating pane's confirmed visible public
/// rows (already filtered and sorted). No wrap or filesystem enumeration.
pub(super) fn eligible_neighbors<'a>(
    rows: impl IntoIterator<Item = &'a Row>,
    current: &Path,
) -> Neighbors<'a> {
    let parent = current.parent();
    let mut previous = None;
    let mut found = false;
    for row in rows {
        if row.path == current {
            found = true;
        } else if row.path.parent() == parent && quick_preview::neighbor_eligible(row) {
            if found {
                return Neighbors {
                    previous,
                    next: Some(row),
                };
            }
            previous = Some(row);
        }
    }
    Neighbors {
        previous: if found { previous } else { None },
        next: None,
    }
}

pub(super) fn neighbor_key(stroke: &gpui::Keystroke) -> Option<Direction> {
    let modifiers = stroke.modifiers;
    if !modifiers.alt
        || modifiers.control
        || modifiers.shift
        || modifiers.platform
        || modifiers.function
    {
        return None;
    }
    match stroke.key.as_str() {
        "left" => Some(Direction::Previous),
        "right" => Some(Direction::Next),
        _ => None,
    }
}

pub(super) fn step_button(
    cx: &Context<Browser>,
    id: u64,
    direction: Direction,
    enabled: bool,
) -> gpui::Stateful<Div> {
    let (element, label, shortcut) = match direction {
        Direction::Previous => ("preview-previous", "Previous", "Alt+ArrowLeft"),
        Direction::Next => ("preview-next", "Next", "Alt+ArrowRight"),
    };
    button(cx, element, label)
        .flex_shrink_0()
        .aria_keyshortcuts(shortcut)
        .when(!enabled, |control| {
            control
                .opacity(0.42)
                .aria_label("No neighbor in this direction")
        })
        .when(enabled, |control| {
            control.on_click(cx.listener(move |browser, _, window, cx| {
                browser.step_preview(id, direction, window, cx)
            }))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str, kind: Kind, size: u64) -> Row {
        Row {
            path: PathBuf::from(path),
            name: Path::new(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            kind,
            size: Some(size),
            modified: Some(10),
        }
    }

    #[test]
    fn preserves_actual_view_order_skipping_remote_folder_link_unsupported_and_oversize() {
        let rows = [
            row("/fixture/Z.txt", Kind::File, 10),
            row("/fixture/Link.txt", Kind::Link, 5),
            row("/fixture/B.zip", Kind::File, 5),
            row("/fixture/C.PNG", Kind::File, 10),
            row("/fixture/D.jpg", Kind::File, 100_000_000),
            row("/peer/E.txt", Kind::File, 1),
            row("/fixture/F.txt", Kind::Folder, 1),
            row("/fixture/A.txt", Kind::File, 2),
        ];
        let at = eligible_neighbors(&rows, Path::new("/fixture/C.PNG"));
        assert_eq!(
            at.get(Direction::Previous).map(|r| r.name.as_str()),
            Some("Z.txt")
        );
        assert_eq!(
            at.get(Direction::Next).map(|r| r.name.as_str()),
            Some("A.txt")
        );
        let at = eligible_neighbors(&rows, Path::new("/fixture/Z.txt"));
        assert!(at.get(Direction::Previous).is_none());
        let at = eligible_neighbors(&rows[2..], Path::new("/fixture/Z.txt"));
        assert!(at.get(Direction::Previous).is_none() && at.get(Direction::Next).is_none());
        let at = eligible_neighbors(&rows, Path::new("/missing.txt"));
        assert!(at.get(Direction::Previous).is_none() && at.get(Direction::Next).is_none());
    }
}
