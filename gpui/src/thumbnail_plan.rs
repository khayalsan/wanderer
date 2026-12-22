//! Presentation-only planning for ordinary folder thumbnails. A planned slot
//! grants no permission to open a file and carries no path or saved state.
use crate::navigation::{Kind, Location, Row};
use std::ops::Range;

pub(crate) const MAX_THUMBNAILS: usize = 48;
const MAX_SOURCE_BYTES: u64 = 4 * 1024 * 1024;

/// Ranges are in virtual lines: one file per List line, or one Grid row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Viewport {
    pub columns: usize,
    pub rendered: Range<usize>,
    pub visible: Range<usize>,
}

fn eligible(row: &Row) -> bool {
    row.kind == Kind::File
        && row.size.is_some_and(|size| size <= MAX_SOURCE_BYTES)
        && row.name.rsplit_once('.').is_some_and(|(_, ext)| {
            ["png", "jpg", "jpeg"]
                .iter()
                .any(|format| ext.eq_ignore_ascii_case(format))
        })
}

/// Project the opt-in, active ordinary pane's existing sorted/filtered
/// snapshot. Return visual slot numbers, not filesystem identities. Details
/// photo loading, virtual search/tag results, and inactive panes stay separate.
/// Selected priority, when supplied by the visible Details panel, is permitted
/// outside the viewport but must still belong to the current projection.
pub fn planned_slots(
    folder: &Location,
    projection: &[usize],
    viewport: &Viewport,
    enabled: bool,
    details_selection: Option<usize>,
) -> Vec<usize> {
    if !enabled || projection.is_empty() || viewport.columns == 0 {
        return Vec::new();
    }
    let lines = projection.len().div_ceil(viewport.columns);
    let first = viewport.rendered.start.min(lines);
    let last = viewport.rendered.end.min(lines);
    let visible_start = viewport.visible.start.max(first);
    let visible_end = viewport.visible.end.min(last);
    // A not-yet-laid-out, hidden or completely clipped viewport queues nothing.
    if visible_start >= visible_end {
        return Vec::new();
    }
    let slot = |line: usize| line.saturating_mul(viewport.columns).min(projection.len());
    let mut planned = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for index in details_selection
        .into_iter()
        .chain(slot(visible_start)..slot(visible_end))
        .chain(slot(visible_end)..slot(last))
        .chain(slot(first)..slot(visible_start))
    {
        let Some(&source_index) = projection.get(index) else {
            continue;
        };
        // Public rows only; display-only rows are not action targets.
        if folder.rows.get(source_index).is_some_and(eligible) && seen.insert(source_index) {
            planned.push(index);
            if planned.len() == MAX_THUMBNAILS {
                break;
            }
        }
    }
    planned
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn folder(count: usize) -> Location {
        Location {
            name: "synthetic".into(),
            display_path: "/not-read".into(),
            path: "/not-read".into(),
            parent: None,
            crumbs: vec![],
            rows: (0..count)
                .map(|i| Row {
                    kind: Kind::File,
                    name: format!("{i}.JPEG"),
                    path: PathBuf::from(format!("/not-read/{i}.JPEG")),
                    size: Some(MAX_SOURCE_BYTES),
                    modified: None,
                })
                .collect(),
            #[cfg(target_os = "linux")]
            hidden_rows: vec![],
        }
    }

    #[test]
    fn follows_projected_grid_lines_details_visible_after_then_before() {
        let folder = folder(29);
        let projection: Vec<_> = (0..29).rev().collect();
        let viewport = Viewport {
            columns: 3,
            rendered: 1..8,
            visible: 3..5,
        };
        assert_eq!(
            planned_slots(&folder, &projection, &viewport, true, Some(28)),
            std::iter::once(28)
                .chain(9..24)
                .chain(3..9)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            planned_slots(&folder, &projection, &viewport, true, Some(10))[..4],
            [10, 9, 11, 12]
        );
    }

    #[test]
    fn skips_hidden_links_folders_non_photos_and_unknown_or_large_files() {
        let mut folder = folder(8);
        folder.rows[0].kind = Kind::Link;
        folder.rows[1].kind = Kind::Folder;
        folder.rows[2].size = Some(MAX_SOURCE_BYTES + 1);
        folder.rows[3].size = None;
        folder.rows[4].name = "looks.jpg.txt".into();
        folder.rows[5].name = "extensionless".into();
        folder.rows[6].name = "valid.PnG".into();
        let order = [8, 0, 1, 2, 3, 4, 5, 6, 6, 7, usize::MAX];
        let viewport = Viewport {
            columns: 1,
            rendered: 0..11,
            visible: 0..11,
        };
        assert_eq!(
            planned_slots(&folder, &order, &viewport, true, Some(0)),
            [7, 9]
        );
        assert_eq!(
            planned_slots(&folder, &order, &viewport, true, Some(8)),
            [8, 9]
        );
    }

    #[test]
    fn partial_last_grid_line_and_clipped_visible_range_keep_order() {
        let folder = folder(17);
        let order: Vec<_> = (0..17).rev().collect();
        let mut checked = 0;
        for columns in 1..=6 {
            let lines = order.len().div_ceil(columns);
            for start in 0..lines {
                for visible in 0..=lines {
                    let viewport = Viewport {
                        columns,
                        rendered: start..lines,
                        visible: visible..visible + 1,
                    };
                    let result = planned_slots(&folder, &order, &viewport, true, None);
                    let mut expected = (0..order.len())
                        .filter(|i| *i / columns >= start)
                        .collect::<Vec<_>>();
                    if visible < start || visible >= lines {
                        expected.clear();
                    } else {
                        expected.sort_by_key(|i| {
                            let line = *i / columns;
                            let priority = if line == visible {
                                0
                            } else if line > visible {
                                1
                            } else {
                                2
                            };
                            (priority, *i)
                        });
                    }
                    assert_eq!(result, expected, "{viewport:?}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 450);
    }

    #[test]
    fn remains_empty_when_off_or_not_laid_out_and_caps_wide_projection() {
        let folder = folder(99);
        let order: Vec<_> = (0..99).collect();
        let mut viewport = Viewport {
            columns: usize::MAX,
            rendered: 0..usize::MAX,
            visible: 0..1,
        };
        assert!(planned_slots(&folder, &order, &viewport, false, Some(98)).is_empty());
        let planned = planned_slots(&folder, &order, &viewport, true, Some(98));
        assert_eq!(planned.len(), 48);
        assert_eq!(planned[0], 98);
        assert_eq!(planned[47], 46);
        viewport.visible = 1..1;
        assert!(planned_slots(&folder, &order, &viewport, true, Some(98)).is_empty());
        viewport.visible = 1..3;
        assert!(planned_slots(&folder, &order, &viewport, true, Some(98)).is_empty());
        viewport.visible = 0..1;
        viewport.columns = 0;
        assert!(planned_slots(&folder, &order, &viewport, true, Some(98)).is_empty());
    }
}
