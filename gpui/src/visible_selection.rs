//! Presentation-only membership in an already checked, ordered folder view.
//! A row path is not an operation review or filesystem identity receipt.
use crate::navigation::{Kind, Row};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionEdit {
    Replace,
    Toggle,
    Range { add: bool },
}

/// Summary of already-listed public selected rows. Never a file action plan.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SelectionSummary {
    pub files: usize,
    pub folders: usize,
    pub links: usize,
    pub files_with_size: usize,
    pub known_file_bytes: u64,
    pub size_overflow: bool,
}

impl SelectionSummary {
    fn include(&mut self, row: &Row) {
        match row.kind {
            Kind::Folder => self.folders += 1,
            Kind::Link => self.links += 1,
            Kind::File => {
                self.files += 1;
                if let Some(bytes) = row.size {
                    self.files_with_size += 1;
                    if let Some(total) = self.known_file_bytes.checked_add(bytes) {
                        self.known_file_bytes = total;
                    } else {
                        self.size_overflow = true;
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct VisibleSelection {
    revision: Arc<()>,
    members: HashSet<PathBuf>,
    focus: Option<PathBuf>,
    anchor: Option<PathBuf>,
    summary: SelectionSummary,
}

impl VisibleSelection {
    pub(crate) fn from_legacy(path: Option<PathBuf>) -> Self {
        if let Some(path) = path {
            return Self {
                revision: Arc::new(()),
                members: HashSet::from([path.clone()]),
                focus: Some(path.clone()),
                anchor: Some(path),
                summary: SelectionSummary::default(),
            };
        }
        Self::default()
    }

    /// Each row comes from an exact, validated visible projection.
    pub(crate) fn from_projected_rows<'a>(
        rows: impl IntoIterator<Item = &'a Row>,
        preferred_focus: Option<&Path>,
    ) -> Self {
        let mut selection = Self::default();
        for row in rows {
            if selection.members.insert(row.path.clone()) {
                selection.summary.include(row);
                if selection.focus.is_none() || preferred_focus == Some(row.path.as_path()) {
                    selection.focus = Some(row.path.clone());
                }
            }
        }
        selection.anchor = selection.focus.clone();
        selection
    }

    /// A retained witness cannot alias a later presentation selection, even
    /// if the same members are removed and selected again.
    pub(crate) fn revision(&self) -> Arc<()> {
        self.revision.clone()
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

    pub(crate) fn summary(&self) -> SelectionSummary {
        self.summary
    }

    fn recompute_summary(&mut self, rows: &[Row], order: &[usize]) {
        let mut summary = SelectionSummary::default();
        for row in order.iter().map(|&i| &rows[i]) {
            if self.members.contains(&row.path) {
                summary.include(row);
            }
        }
        self.summary = summary;
    }

    /// The target has already been located in this exact projection.
    pub(crate) fn edit(
        &mut self,
        rows: &[Row],
        order: &[usize],
        target: usize,
        edit: SelectionEdit,
    ) {
        self.revision = Arc::new(());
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
        self.recompute_summary(rows, order);
    }

    /// Membership survives reordering but not removal from the current
    /// projection. A later broadened filter does not restore hidden rows.
    pub(crate) fn reconcile(&mut self, rows: &[Row], order: &[usize]) {
        self.revision = Arc::new(());
        let mut previous = std::mem::take(&mut self.members);
        let mut first = None;
        let mut focus_visible = false;
        let mut anchor_visible = false;
        let mut summary = SelectionSummary::default();
        for row in order.iter().map(|&i| &rows[i]) {
            let path = &row.path;
            focus_visible |= self.focus.as_ref() == Some(path);
            anchor_visible |= self.anchor.as_ref() == Some(path);
            if let Some(member) = previous.take(path) {
                if first.is_none() {
                    first = Some(member.clone());
                }
                self.members.insert(member);
                summary.include(row);
            }
        }
        self.summary = summary;
        if !focus_visible {
            self.focus = first;
        }
        if !anchor_visible {
            self.anchor = self.focus.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, kind: Kind, size: Option<u64>) -> Row {
        Row {
            name: name.into(),
            path: PathBuf::from(name),
            kind,
            size,
            modified: None,
        }
    }

    #[test]
    fn derives_only_public_selected_metadata_and_prunes_the_summary() {
        let rows = [
            row("file", Kind::File, Some(40)),
            row("unknown", Kind::File, None),
            row("folder", Kind::Folder, Some(500)),
            row("link", Kind::Link, Some(500)),
            row("not selected", Kind::File, Some(500)),
        ];
        let order = [0, 1, 2, 3, 4];
        let mut selection = VisibleSelection::default();
        selection.edit(&rows, &order, 0, SelectionEdit::Replace);
        selection.edit(&rows, &order, 3, SelectionEdit::Range { add: false });
        assert_eq!(
            selection.summary(),
            SelectionSummary {
                files: 2,
                folders: 1,
                links: 1,
                files_with_size: 1,
                known_file_bytes: 40,
                size_overflow: false,
            }
        );
        selection.reconcile(&rows, &[1, 2, 4]);
        assert_eq!(
            selection.summary(),
            SelectionSummary {
                files: 1,
                folders: 1,
                ..SelectionSummary::default()
            }
        );
    }

    #[test]
    fn detects_unrepresentable_size_without_wrapping() {
        let rows = [
            row("a", Kind::File, Some(u64::MAX)),
            row("b", Kind::File, Some(8)),
        ];
        let mut selection = VisibleSelection::default();
        selection.edit(&rows, &[0, 1], 0, SelectionEdit::Replace);
        selection.edit(&rows, &[0, 1], 1, SelectionEdit::Range { add: false });
        assert!(selection.summary().size_overflow);
    }
}
