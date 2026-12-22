//! Read-only comparison of two already-listed folders. Never opens file contents.
use crate::navigation::{Kind, Location, Row};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultKind {
    LeftOnly,
    RightOnly,
    Different,
    SameMetadata,
    NotCompared,
}

impl ResultKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftOnly => "Left only",
            Self::RightOnly => "Right only",
            Self::Different => "Different",
            Self::SameMetadata => "Same size and date",
            Self::NotCompared => "Not compared",
        }
    }

    pub fn difference(self) -> bool {
        matches!(self, Self::LeftOnly | Self::RightOnly | Self::Different)
    }
}

pub struct Pair {
    pub name: String,
    pub kind: ResultKind,
    pub left: String,
    pub right: String,
    pub left_modified: Option<u64>,
    pub right_modified: Option<u64>,
}

fn metadata(rows: &[&Row]) -> String {
    match rows {
        [] => "—".into(),
        [one] => match one.kind {
            Kind::Folder => "Folder".into(),
            Kind::Link => "Link".into(),
            Kind::File => one
                .size
                .map_or_else(|| "Unknown size".into(), |value| format!("{value} B")),
        },
        many => format!("{} entries", many.len()),
    }
}

fn modified(rows: &[&Row]) -> Option<u64> {
    match rows {
        [one] if one.kind == Kind::File => one.modified,
        _ => None,
    }
}

fn classify(left: &[&Row], right: &[&Row]) -> ResultKind {
    if left.len() > 1 || right.len() > 1 {
        return ResultKind::NotCompared;
    }
    let Some(a) = left.first() else {
        return ResultKind::RightOnly;
    };
    let Some(b) = right.first() else {
        return ResultKind::LeftOnly;
    };
    if a.kind != b.kind {
        return ResultKind::Different;
    }
    if a.kind != Kind::File {
        return ResultKind::NotCompared;
    }
    let size = a.size.zip(b.size);
    let time = a.modified.zip(b.modified);
    if size.is_some_and(|(x, y)| x != y) || time.is_some_and(|(x, y)| x != y) {
        ResultKind::Different
    } else if size.is_some() && time.is_some() {
        ResultKind::SameMetadata
    } else {
        ResultKind::NotCompared
    }
}

/// Only uses the two captured navigation snapshots. Hidden names can be
/// included symmetrically, but those rows never become action targets.
pub fn compare_locations(
    left: &Location,
    right: &Location,
    #[cfg(target_os = "linux")] include_hidden: bool,
) -> Vec<Pair> {
    #[cfg(target_os = "linux")]
    if include_hidden {
        return compare(
            left.rows.iter().chain(&left.hidden_rows),
            right.rows.iter().chain(&right.hidden_rows),
        );
    }
    compare(&left.rows, &right.rows)
}

fn compare<'a>(
    left: impl IntoIterator<Item = &'a Row>,
    right: impl IntoIterator<Item = &'a Row>,
) -> Vec<Pair> {
    let mut names: BTreeMap<&str, (Vec<&Row>, Vec<&Row>)> = BTreeMap::new();
    for entry in left {
        names.entry(&entry.name).or_default().0.push(entry);
    }
    for entry in right {
        names.entry(&entry.name).or_default().1.push(entry);
    }
    let mut rows = names
        .into_iter()
        .map(|(name, (left, right))| Pair {
            name: name.into(),
            kind: classify(&left, &right),
            left: metadata(&left),
            right: metadata(&right),
            left_modified: modified(&left),
            right_modified: modified(&right),
        })
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        crate::folder_view::natural_cmp(&a.name.to_lowercase(), &b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, kind: Kind, size: Option<u64>, modified: Option<u64>) -> Row {
        Row {
            name: name.into(),
            kind,
            size,
            modified,
            path: name.into(),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hidden_scope_compares_both_checked_slices_or_neither() {
        let location = |path: &str, hidden_rows| Location {
            name: path.into(),
            display_path: path.into(),
            path: path.into(),
            parent: None,
            crumbs: vec![],
            rows: vec![row("shared", Kind::File, Some(1), Some(1))],
            hidden_rows,
        };
        let left = location(
            "/left",
            vec![
                row(".settings", Kind::File, Some(3), Some(5)),
                row(".left-only", Kind::File, Some(2), Some(5)),
                row(".link", Kind::Link, None, None),
            ],
        );
        let right = location(
            "/right",
            vec![
                row(".settings", Kind::File, Some(3), Some(7)),
                row(".right-only", Kind::File, Some(2), Some(5)),
                row(".link", Kind::Link, None, None),
            ],
        );
        let without = compare_locations(&left, &right, false);
        assert_eq!(without.len(), 1);
        assert_eq!(without[0].name, "shared");
        let with = compare_locations(&left, &right, true);
        assert_eq!(
            with.iter()
                .map(|r| (r.name.as_str(), r.kind))
                .collect::<Vec<_>>(),
            [
                (".left-only", ResultKind::LeftOnly),
                (".link", ResultKind::NotCompared),
                (".right-only", ResultKind::RightOnly),
                (".settings", ResultKind::Different),
                ("shared", ResultKind::SameMetadata),
            ]
        );
        assert_eq!(left.rows.len(), 1);
        assert_eq!(left.hidden_rows.len(), 3);
        assert_eq!(right.rows.len(), 1);
        assert_eq!(right.hidden_rows.len(), 3);
    }

    #[test]
    fn metadata_matches_never_claim_contents_match() {
        let left = [
            row("a", Kind::File, Some(30), Some(40)),
            row("b", Kind::File, Some(30), None),
            row("c", Kind::Folder, None, None),
            row("d", Kind::File, None, Some(40)),
            row("f", Kind::Link, None, None),
        ];
        let right = [
            row("a", Kind::File, Some(30), Some(40)),
            row("b", Kind::File, Some(40), None),
            row("c", Kind::Folder, None, None),
            row("d", Kind::File, None, None),
            row("e", Kind::File, None, None),
            row("f", Kind::Folder, None, None),
        ];
        assert_eq!(
            compare(&left, &right)
                .into_iter()
                .map(|p| p.kind)
                .collect::<Vec<_>>(),
            [
                ResultKind::SameMetadata,
                ResultKind::Different,
                ResultKind::NotCompared,
                ResultKind::NotCompared,
                ResultKind::RightOnly,
                ResultKind::Different
            ]
        );
    }

    #[test]
    fn exact_names_remain_distinct_and_ambiguous_duplicates_are_not_compared() {
        let left = [
            row("A", Kind::File, Some(1), Some(1)),
            row("dup", Kind::File, Some(1), Some(1)),
            row("dup", Kind::File, Some(1), Some(1)),
            row("item10", Kind::File, None, None),
        ];
        let right = [
            row("a", Kind::File, Some(1), Some(1)),
            row("dup", Kind::File, Some(1), Some(1)),
            row("item2", Kind::File, None, None),
        ];
        let rows = compare(&left, &right);
        assert_eq!(
            rows.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["A", "a", "dup", "item2", "item10"]
        );
        assert_eq!(rows[0].kind, ResultKind::LeftOnly);
        assert_eq!(rows[1].kind, ResultKind::RightOnly);
        assert_eq!(rows[2].kind, ResultKind::NotCompared);
    }

    #[test]
    fn only_unambiguous_file_cells_retain_their_own_checked_timestamp() {
        let left = [
            row("both", Kind::File, Some(20), Some(100)),
            row("missing", Kind::File, Some(20), None),
            row("folder", Kind::Folder, None, Some(300)),
            row("dup", Kind::File, Some(20), Some(400)),
            row("dup", Kind::File, Some(20), Some(500)),
            row("link", Kind::Link, None, Some(600)),
        ];
        let right = [
            row("both", Kind::File, Some(20), Some(101)),
            row("folder", Kind::Folder, None, Some(301)),
            row("dup", Kind::File, Some(20), Some(401)),
        ];
        let rows = compare(&left, &right);
        let lookup = |name: &str| rows.iter().find(|pair| pair.name == name).unwrap();
        let same_size = lookup("both");
        assert_eq!(same_size.kind, ResultKind::Different);
        assert_eq!(same_size.left, same_size.right);
        assert_eq!(
            same_size.left_modified.zip(same_size.right_modified),
            Some((100, 101))
        );
        assert_eq!(lookup("dup").left, "2 entries");
        assert_eq!(lookup("dup").left_modified, None);
        assert_eq!(lookup("dup").right_modified, Some(401));
        for name in ["folder", "link", "missing"] {
            assert_eq!(lookup(name).left_modified, None);
            assert_eq!(lookup(name).right_modified, None);
        }
        assert_eq!(lookup("missing").right, "—");
    }
}
