//! Presentation-only membership in an already checked, ordered folder view.
//! A row path is not an operation review or filesystem identity receipt.
use crate::navigation::Row;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionEdit {
    Replace,
    Toggle,
    Range { add: bool },
}

#[derive(Default)]
pub(crate) struct VisibleSelection {
    members: HashSet<PathBuf>,
    focus: Option<PathBuf>,
    anchor: Option<PathBuf>,
}

impl VisibleSelection {
    pub(crate) fn from_legacy(path: Option<PathBuf>) -> Self {
        if let Some(path) = path {
            return Self {
                members: HashSet::from([path.clone()]),
                focus: Some(path.clone()),
                anchor: Some(path),
            };
        }
        Self::default()
    }

    pub(crate) fn focus(&self) -> Option<&Path> {
        self.focus.as_deref()
    }

    pub(crate) fn count(&self) -> usize {
        self.members.len()
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        self.members.contains(path)
    }

    /// The target has already been located in this exact projection.
    pub(crate) fn edit(
        &mut self,
        rows: &[Row],
        order: &[usize],
        target: usize,
        edit: SelectionEdit,
    ) {
        let path = &rows[order[target]].path;
        match edit {
            SelectionEdit::Replace => {
                self.members.clear();
                self.members.insert(path.clone());
                self.anchor = Some(path.clone());
            }
            SelectionEdit::Toggle => {
                if !self.members.remove(path) {
                    self.members.insert(path.clone());
                }
                // Logical focus and range anchor may be visible but unselected.
                self.anchor = Some(path.clone());
            }
            SelectionEdit::Range { add } => {
                let locate = |path: &PathBuf| order.iter().position(|&i| &rows[i].path == path);
                let anchor = self
                    .anchor
                    .as_ref()
                    .and_then(locate)
                    .or_else(|| self.focus.as_ref().and_then(locate))
                    .unwrap_or(target);
                if !add {
                    self.members.clear();
                }
                self.members.extend(
                    order[anchor.min(target)..=anchor.max(target)]
                        .iter()
                        .map(|&i| rows[i].path.clone()),
                );
                self.anchor = Some(rows[order[anchor]].path.clone());
            }
        }
        self.focus = Some(path.clone());
    }

    /// Membership survives reordering but not removal from the current
    /// projection. A later broadened filter does not restore hidden rows.
    pub(crate) fn reconcile(&mut self, rows: &[Row], order: &[usize]) {
        let mut previous = std::mem::take(&mut self.members);
        let mut first = None;
        let mut focus_visible = false;
        let mut anchor_visible = false;
        for path in order.iter().map(|&i| &rows[i].path) {
            focus_visible |= self.focus.as_ref() == Some(path);
            anchor_visible |= self.anchor.as_ref() == Some(path);
            if let Some(member) = previous.take(path) {
                if first.is_none() {
                    first = Some(member.clone());
                }
                self.members.insert(member);
            }
        }
        if !focus_visible {
            self.focus = first;
        }
        if !anchor_visible {
            self.anchor = self.focus.clone();
        }
    }
}
