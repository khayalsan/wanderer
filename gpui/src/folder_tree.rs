//! Lazy folder tree state. The caller performs checked reads off the render path,
//! then returns their results with the original ticket.
use crate::navigation::{self, Kind, Location, Row};
use crate::panes::PaneId;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_CHILDREN: usize = 500;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Context {
    pub pane: PaneId,
    pub tab: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadTicket {
    pub context: Context,
    pub epoch: u64,
    pub revision: u64,
    pub path: PathBuf,
}

impl ReadTicket {
    /// Run on a worker. `read_location` enforces checked folder identity and
    /// refuses links on both supported platforms.
    pub fn read(&self, home: &Path) -> Result<Location, String> {
        navigation::read_location(home, &self.path)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Children {
    Unloaded,
    Loading,
    Loaded { rows: Vec<Row>, truncated: bool },
    Failed(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VisibleRow {
    pub row: Row,
    pub depth: usize,
    pub expanded: bool,
    pub focused: bool,
    pub children: Children,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FocusMove {
    Up,
    Down,
    Home,
    End,
    Parent,
    Child,
}

pub struct FolderTree {
    context: Context,
    epoch: u64,
    next_revision: u64,
    root: Row,
    focused: PathBuf,
    expanded: HashSet<PathBuf>,
    states: HashMap<PathBuf, Children>,
    pending: HashMap<PathBuf, u64>,
}

impl FolderTree {
    /// The root must come from a checked `read_location` result.
    pub fn new(context: Context, root: &Location) -> Self {
        Self {
            context,
            epoch: 1,
            next_revision: 1,
            root: Row {
                name: root.name.clone(),
                path: root.path.clone(),
                kind: Kind::Folder,
                size: None,
                modified: None,
            },
            focused: root.path.clone(),
            expanded: HashSet::new(),
            states: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    pub fn context(&self) -> Context {
        self.context
    }

    pub fn focused(&self) -> &Path {
        &self.focused
    }

    pub fn focus(&mut self, path: &Path) -> bool {
        if !self.visible_rows().iter().any(|item| item.row.path == path) {
            return false;
        }
        self.focused = path.to_path_buf();
        true
    }

    pub fn move_focus(&mut self, direction: FocusMove) -> bool {
        let rows = self.visible_rows();
        let Some(index) = rows.iter().position(|item| item.row.path == self.focused) else {
            return false;
        };
        let next = match direction {
            FocusMove::Up => index.saturating_sub(1),
            FocusMove::Down => (index + 1).min(rows.len() - 1),
            FocusMove::Home => 0,
            FocusMove::End => rows.len() - 1,
            FocusMove::Parent => rows
                .iter()
                .position(|item| Some(item.row.path.as_path()) == self.focused.parent())
                .unwrap_or(index),
            FocusMove::Child => {
                if rows[index].expanded
                    && rows
                        .get(index + 1)
                        .is_some_and(|row| row.depth > rows[index].depth)
                {
                    index + 1
                } else {
                    index
                }
            }
        };
        self.focused = rows[next].row.path.clone();
        next != index
    }

    /// Call when the tab, pane lifetime, or root location changes.
    pub fn reset(&mut self, context: Context, root: &Location) {
        let next_epoch = self.epoch.wrapping_add(1);
        *self = Self::new(context, root);
        self.epoch = next_epoch;
    }

    /// Expands a visible folder. Returns a request only for an uncached direct
    /// listing. Repeated calls while loading do not launch another read.
    pub fn expand(&mut self, path: &Path) -> Option<ReadTicket> {
        if !self.visible_folder(path) {
            return None;
        }
        self.expanded.insert(path.to_path_buf());
        if matches!(
            self.states.get(path),
            Some(Children::Loaded { .. } | Children::Loading)
        ) {
            return None;
        }
        self.request(path)
    }

    pub fn retry(&mut self, path: &Path) -> Option<ReadTicket> {
        if !self.expanded.contains(path) || !self.visible_folder(path) {
            return None;
        }
        if !matches!(self.states.get(path), Some(Children::Failed(_))) {
            return None;
        }
        self.request(path)
    }

    /// Recheck an already opened branch after a transfer or external change.
    /// Any child reads from the previous snapshot lose their authority.
    pub fn refresh(&mut self, path: &Path) -> Option<ReadTicket> {
        if !self.expanded.contains(path) || !self.visible_folder(path) {
            return None;
        }
        self.expanded
            .retain(|item| item == path || !item.starts_with(path));
        self.pending
            .retain(|item, _| item == path || !item.starts_with(path));
        self.states
            .retain(|item, _| item == path || !item.starts_with(path));
        if self.focused != path && self.focused.starts_with(path) {
            self.focused = path.to_path_buf();
        }
        self.request(path)
    }

    fn request(&mut self, path: &Path) -> Option<ReadTicket> {
        let revision = self.next_revision;
        self.next_revision = self.next_revision.wrapping_add(1);
        self.pending.insert(path.to_path_buf(), revision);
        self.states.insert(path.to_path_buf(), Children::Loading);
        Some(ReadTicket {
            context: self.context,
            epoch: self.epoch,
            revision,
            path: path.to_path_buf(),
        })
    }

    pub fn collapse(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            return;
        }
        if self.focused.starts_with(path) {
            self.focused = path.to_path_buf();
        }
        // Closing a branch invalidates every outstanding descendant reply.
        self.expanded.retain(|item| !item.starts_with(path));
        self.pending.retain(|item, _| !item.starts_with(path));
        self.states.retain(|item, _| !item.starts_with(path));
    }

    /// Returns true only if a current, still-visible request changed the tree.
    pub fn finish(&mut self, ticket: ReadTicket, result: Result<Location, String>) -> bool {
        if ticket.context != self.context
            || ticket.epoch != self.epoch
            || !self.expanded.contains(&ticket.path)
            || self.pending.get(&ticket.path) != Some(&ticket.revision)
            || !self.visible_folder(&ticket.path)
        {
            return false;
        }
        self.pending.remove(&ticket.path);
        let state = match result {
            Ok(location) if location.path == ticket.path => {
                // A checked read is authoritative. Only its direct rows enter
                // the tree; an unexpected path is never offered for expansion.
                let mut rows: Vec<Row> = location
                    .rows
                    .into_iter()
                    .filter(|row| {
                        row.kind == Kind::Folder && row.path.parent() == Some(ticket.path.as_path())
                    })
                    .take(MAX_CHILDREN + 1)
                    .collect();
                let truncated = rows.len() > MAX_CHILDREN;
                rows.truncate(MAX_CHILDREN);
                Children::Loaded { rows, truncated }
            }
            Ok(_) => Children::Failed("The folder changed while opening it".into()),
            Err(error) => Children::Failed(error),
        };
        self.states.insert(ticket.path, state);
        true
    }

    pub fn visible_rows(&self) -> Vec<VisibleRow> {
        let mut output = Vec::new();
        self.push_visible(self.root.clone(), 0, &mut output);
        output
    }

    fn push_visible(&self, row: Row, depth: usize, output: &mut Vec<VisibleRow>) {
        let expanded = self.expanded.contains(&row.path);
        let children = self
            .states
            .get(&row.path)
            .cloned()
            .unwrap_or(Children::Unloaded);
        let loaded = if expanded {
            match &children {
                Children::Loaded { rows, .. } => Some(rows.clone()),
                _ => None,
            }
        } else {
            None
        };
        let focused = row.path == self.focused;
        output.push(VisibleRow {
            row,
            depth,
            expanded,
            focused,
            children,
        });
        if let Some(rows) = loaded {
            for child in rows {
                self.push_visible(child, depth + 1, output);
            }
        }
    }

    fn visible_folder(&self, path: &Path) -> bool {
        self.visible_rows()
            .iter()
            .any(|item| item.row.path == path && item.row.kind == Kind::Folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(path: &str, rows: &[(&str, Kind)]) -> Location {
        Location {
            name: path.into(),
            display_path: path.into(),
            path: PathBuf::from(path),
            parent: None,
            crumbs: vec![],
            #[cfg(target_os = "linux")]
            hidden_rows: vec![],
            rows: rows
                .iter()
                .map(|(name, kind)| Row {
                    name: (*name).into(),
                    path: PathBuf::from(path).join(name),
                    kind: *kind,
                    size: None,
                    modified: None,
                })
                .collect(),
        }
    }

    #[test]
    fn only_visible_folders_expand_and_collapsed_replies_are_discarded() {
        let context = Context {
            pane: PaneId::Primary,
            tab: 7,
        };
        let root = location("/home", &[("A", Kind::Folder), ("link", Kind::Link)]);
        let mut tree = FolderTree::new(context, &root);
        let root_ticket = tree.expand(Path::new("/home")).unwrap();
        assert!(tree.finish(root_ticket, Ok(root.clone())));
        assert!(tree.expand(Path::new("/home/link")).is_none());
        let ticket = tree.expand(Path::new("/home/A")).unwrap();
        tree.collapse(Path::new("/home"));
        assert!(!tree.finish(ticket, Ok(location("/home/A", &[("B", Kind::Folder)]))));
        assert_eq!(tree.visible_rows().len(), 1);
    }

    #[test]
    fn tab_lifetime_and_retry_reject_superseded_results() {
        let context = Context {
            pane: PaneId::Split(2),
            tab: 8,
        };
        let root = location("/home", &[]);
        let mut tree = FolderTree::new(context, &root);
        let first = tree.expand(Path::new("/home")).unwrap();
        assert!(tree.finish(first.clone(), Err("offline".into())));
        let retry = tree.retry(Path::new("/home")).unwrap();
        assert!(!tree.finish(first, Ok(root.clone())));
        tree.reset(
            Context {
                pane: PaneId::Split(3),
                tab: 8,
            },
            &root,
        );
        assert!(!tree.finish(retry, Ok(root)));
    }

    #[test]
    fn direct_children_are_bounded() {
        let context = Context {
            pane: PaneId::Primary,
            tab: 1,
        };
        let root = location("/home", &[]);
        let mut listing = location("/home", &[]);
        listing.rows = (0..510)
            .map(|i| Row {
                name: i.to_string(),
                path: PathBuf::from(format!("/home/{i}")),
                kind: Kind::Folder,
                size: None,
                modified: None,
            })
            .collect();
        listing.rows.push(Row {
            name: "outside".into(),
            path: "/elsewhere".into(),
            kind: Kind::Folder,
            size: None,
            modified: None,
        });
        let mut tree = FolderTree::new(context, &root);
        let ticket = tree.expand(Path::new("/home")).unwrap();
        assert!(tree.finish(ticket, Ok(listing)));
        assert_eq!(tree.visible_rows().len(), MAX_CHILDREN + 1);
        assert!(matches!(
            &tree.visible_rows()[0].children,
            Children::Loaded {
                truncated: true,
                ..
            }
        ));
    }

    #[test]
    fn keyboard_focus_stays_on_visible_rows() {
        let context = Context {
            pane: PaneId::Primary,
            tab: 1,
        };
        let root = location("/home", &[("A", Kind::Folder)]);
        let mut tree = FolderTree::new(context, &root);
        let ticket = tree.expand(Path::new("/home")).unwrap();
        tree.finish(ticket, Ok(root));
        assert!(tree.move_focus(FocusMove::Down));
        assert_eq!(tree.focused(), Path::new("/home/A"));
        tree.collapse(Path::new("/home"));
        assert_eq!(tree.focused(), Path::new("/home"));
        assert!(!tree.move_focus(FocusMove::Down));
    }
}
