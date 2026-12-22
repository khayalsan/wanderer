//! Presentation order is independent of the checked folder snapshot.
use crate::navigation::{Kind, Row};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Layout {
    #[default]
    List,
    Grid,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Sort {
    #[default]
    Name,
    Modified,
    Size,
    Kind,
}

impl Sort {
    pub const ALL: [Self; 4] = [Self::Name, Self::Modified, Self::Size, Self::Kind];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Modified => "Modified",
            Self::Size => "Size",
            Self::Kind => "Kind",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Filter {
    #[default]
    All,
    Files,
    Folders,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FolderView {
    pub layout: Layout,
    pub sort: Sort,
    pub descending: bool,
    pub filter: Filter,
}

impl FolderView {
    pub fn sort_by(&mut self, sort: Sort) {
        self.descending = if sort == self.sort {
            !self.descending
        } else {
            matches!(sort, Sort::Modified | Sort::Size)
        };
        self.sort = sort;
    }

    pub fn project(&self, rows: &[Row], query: &str) -> Vec<usize> {
        self.project_with_display_only(rows, &[], query)
    }

    pub(crate) fn project_with_display_only(
        &self,
        rows: &[Row],
        extra: &[Row],
        query: &str,
    ) -> Vec<usize> {
        let term = query.trim().to_lowercase();
        let combined = || rows.iter().chain(extra);
        let at = |index: usize| {
            if index < rows.len() {
                &rows[index]
            } else {
                &extra[index - rows.len()]
            }
        };
        let keys = combined()
            .map(|row| row.name.to_lowercase())
            .collect::<Vec<_>>();
        let mut order: Vec<_> = combined()
            .enumerate()
            .filter(|(index, row)| {
                keys[*index].contains(&term)
                    && match self.filter {
                        Filter::All => true,
                        Filter::Files => row.kind == Kind::File,
                        Filter::Folders => row.kind == Kind::Folder,
                    }
            })
            .map(|(index, _)| index)
            .collect();
        order.sort_unstable_by(|&a, &b| {
            let left = at(a);
            let right = at(b);
            (right.kind == Kind::Folder)
                .cmp(&(left.kind == Kind::Folder))
                .then_with(|| match self.sort {
                    Sort::Name => self.direction(natural_cmp(&keys[a], &keys[b])),
                    Sort::Size => self.optional(left.size, right.size),
                    Sort::Modified => self.optional(left.modified, right.modified),
                    Sort::Kind => {
                        let kind_rank = |kind| match kind {
                            Kind::Folder => 0,
                            Kind::File => 1,
                            Kind::Link => 2,
                        };
                        self.direction(kind_rank(left.kind).cmp(&kind_rank(right.kind)))
                    }
                })
                .then_with(|| natural_cmp(&keys[a], &keys[b]))
                .then_with(|| left.path.cmp(&right.path))
                .then_with(|| a.cmp(&b))
        });
        order
    }

    fn optional(&self, left: Option<u64>, right: Option<u64>) -> Ordering {
        match (left, right) {
            (Some(a), Some(b)) => self.direction(a.cmp(&b)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }

    fn direction(&self, order: Ordering) -> Ordering {
        if self.descending {
            order.reverse()
        } else {
            order
        }
    }
}

// Compare digit runs without parsing them into fixed-width integers.
pub(crate) fn natural_cmp(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left.as_bytes(), right.as_bytes());
    while let (Some(&a), Some(&b)) = (left.first(), right.first()) {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let a_end = left.iter().take_while(|c| c.is_ascii_digit()).count();
            let b_end = right.iter().take_while(|c| c.is_ascii_digit()).count();
            let digits = |n: &[u8]| n.iter().take_while(|c| **c == b'0').count();
            let a_run = &left[digits(&left[..a_end])..a_end];
            let b_run = &right[digits(&right[..b_end])..b_end];
            let cmp = a_run.len().cmp(&b_run.len()).then_with(|| a_run.cmp(b_run));
            if cmp != Ordering::Equal {
                return cmp;
            }
            left = &left[a_end..];
            right = &right[b_end..];
        } else {
            let cmp = a.cmp(&b);
            if cmp != Ordering::Equal {
                return cmp;
            }
            left = &left[1..];
            right = &right[1..];
        }
    }
    left.len().cmp(&right.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorting_keeps_folders_first_and_unknown_sizes_last() {
        let row = |name: &str, kind, size| Row {
            name: name.into(),
            path: name.into(),
            kind,
            size,
            modified: None,
        };
        let rows = [
            row("File10", Kind::File, Some(1)),
            row("file2", Kind::File, Some(2)),
            row("dir", Kind::Folder, None),
            row("link", Kind::Link, None),
        ];
        let mut view = FolderView::default();
        assert_eq!(view.project(&rows, ""), [2, 1, 0, 3]);
        view.sort_by(Sort::Name);
        assert_eq!(view.project(&rows, ""), [2, 3, 0, 1]);
        view.sort_by(Sort::Size);
        assert_eq!(view.project(&rows, ""), [2, 1, 0, 3]);
        view.sort_by(Sort::Size);
        assert_eq!(view.project(&rows, ""), [2, 0, 1, 3]);
        view.filter = Filter::Files;
        assert_eq!(view.project(&rows, ""), [0, 1]);
        assert_eq!(view.project(&rows, " fIlE2 "), [1]);
        assert!(view.project(&rows, "dir").is_empty());
    }

    #[test]
    fn metadata_sort_keeps_folders_first_unknowns_last_and_natural_ties() {
        let item = |name: &str, kind, modified| Row {
            name: name.into(),
            path: name.into(),
            kind,
            size: None,
            modified,
        };
        let rows = [
            item("dir10", Kind::Folder, Some(50)),
            item("dir2", Kind::Folder, Some(50)),
            item("dir1", Kind::Folder, None),
            item("doc10", Kind::File, Some(10)),
            item("doc2", Kind::File, Some(10)),
            item("a-old", Kind::File, Some(1)),
            item("jump", Kind::Link, Some(20)),
            item("aaa", Kind::File, None),
        ];
        let mut view = FolderView::default();
        view.sort_by(Sort::Modified);
        assert_eq!(view.project(&rows, ""), [1, 0, 2, 6, 4, 3, 5, 7]);
        view.sort_by(Sort::Modified);
        assert_eq!(view.project(&rows, ""), [1, 0, 2, 5, 4, 3, 6, 7]);
        view.sort_by(Sort::Kind);
        assert_eq!(view.project(&rows, ""), [2, 1, 0, 5, 7, 4, 3, 6]);
        view.sort_by(Sort::Kind);
        assert_eq!(view.project(&rows, ""), [2, 1, 0, 6, 5, 7, 4, 3]);
    }

    #[test]
    fn numeric_runs_are_not_limited_by_integer_size() {
        assert_eq!(
            natural_cmp("file2", "file100000000000000000000000"),
            Ordering::Less
        );
        assert_eq!(natural_cmp("file0002a", "file2b"), Ordering::Less);
    }
}
