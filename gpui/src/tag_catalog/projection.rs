//! Dormant, read-only presentation of canonical transfer metadata.
//! Output contains no stored reference, path hint, or verified file status.
use super::{
    ReferenceId, TagId,
    transfer::{DeclaredSource, Readiness, Summary, TransferReview},
};
use std::{borrow::Cow, collections::HashMap, fmt};

/// Plain, separate widget text. Keep IDs in their own fields and do not
/// reinterpret any label as a path, URI, markup or action. The original
/// stored text is not changed. Debug omits user-supplied label text.
#[derive(Clone, Eq, PartialEq)]
pub struct Label<'a>(Cow<'a, str>);

impl Label<'_> {
    pub fn text(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Label<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Label(<display text omitted>)")
    }
}

fn escape_scalar(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{00ad}' | '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
        )
}

pub fn display_label(value: &str) -> Label<'_> {
    if !value.chars().any(|ch| ch == '\\' || escape_scalar(ch)) {
        return Label(Cow::Borrowed(value));
    }
    let mut safe = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch == '\\' {
            // Keep a source spelling of an escape distinct from an emitted one.
            safe.push_str(r"\\");
        } else if escape_scalar(ch) {
            safe.extend(ch.escape_unicode());
        } else {
            safe.push(ch);
        }
    }
    Label(Cow::Owned(safe))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TagCount<'a> {
    pub id: &'a TagId,
    pub label: Label<'a>,
    pub reference_count: usize,
}

/// Kind claimed by the saved record, not a check of a current object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordedKind {
    File,
    Folder,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedRow<'a> {
    pub id: &'a ReferenceId,
    pub label: Label<'a>,
    pub kind: RecordedKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Selection<'a> {
    None,
    UnknownTag,
    /// This matching tag has no retained assignments in the snapshot. It
    /// makes no claim about unretained rows or references outside it.
    NoAssignments {
        tag: &'a TagId,
    },
    SavedReferences {
        tag: &'a TagId,
        rows: Vec<SavedRow<'a>>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Contents<'a> {
    /// The supplied arrays were genuinely empty.
    Empty,
    /// The supplied arrays were not empty, but nothing survived review.
    FilteredNone,
    Ready {
        tags: Vec<TagCount<'a>>,
        selection: Selection<'a>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot<'a> {
    pub declared_source: DeclaredSource,
    pub summary: Summary,
    pub contents: Contents<'a>,
}

/// Project a previously validated review, never a raw/forgiving V1 decode.
/// This borrows stable IDs only; the caller's selection key is not retained.
/// Returns None for an inconsistent revision (e.g. readiness was changed
/// after review), never disguising it as an empty snapshot.
pub fn project<'a>(review: &'a TransferReview, selected: Option<&TagId>) -> Option<Snapshot<'a>> {
    let contents = match (review.readiness, review.candidate()) {
        (Readiness::Empty, None)
            if review.summary.tags.received == 0 && review.summary.references.received == 0 =>
        {
            Contents::Empty
        }
        (Readiness::FilteredNone, None)
            if review.summary.tags.received != 0 || review.summary.references.received != 0 =>
        {
            Contents::FilteredNone
        }
        (Readiness::Ready, Some(catalog)) => {
            let chosen = selected.and_then(|id| catalog.tags().iter().find(|tag| tag.id() == id));
            let mut counts = HashMap::<&TagId, usize>::with_capacity(catalog.tags().len());
            let mut rows = Vec::new();
            for row in catalog.assignments() {
                for id in row.tag_ids() {
                    *counts.entry(id).or_default() += 1;
                }
                if chosen.is_some_and(|tag| row.tag_ids().contains(tag.id())) {
                    rows.push(SavedRow {
                        id: row.id(),
                        label: display_label(row.name()),
                        kind: if row.reference().object().is_directory() {
                            RecordedKind::Folder
                        } else {
                            RecordedKind::File
                        },
                    });
                }
            }
            let tags = catalog
                .tags()
                .iter()
                .map(|tag| TagCount {
                    id: tag.id(),
                    label: display_label(tag.name()),
                    reference_count: counts.get(tag.id()).copied().unwrap_or(0),
                })
                .collect();
            let selection = match (selected, chosen) {
                (None, _) => Selection::None,
                (Some(_), None) => Selection::UnknownTag,
                (Some(_), Some(tag)) if rows.is_empty() => {
                    Selection::NoAssignments { tag: tag.id() }
                }
                (Some(_), Some(tag)) => Selection::SavedReferences {
                    tag: tag.id(),
                    rows,
                },
            };
            Contents::Ready { tags, selection }
        }
        _ => return None,
    };
    Some(Snapshot {
        declared_source: review.declared_source,
        summary: review.summary,
        contents,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::{
        MAX_REFERENCES, MAX_TAGS, MAX_TAGS_PER_REFERENCE, Platform,
        transfer::{self, FORMAT, SOURCE_RELEASE, VERSION},
    };
    use serde_json::{Value, json};

    fn identifier(n: usize) -> String {
        format!("{n:032x}")
    }

    fn reviewed(tags: Value, assignments: Value) -> TransferReview {
        let bytes = serde_json::to_vec(&json!({
            "format": FORMAT, "version": VERSION, "source": SOURCE_RELEASE, "platform": "linux",
            "catalog": {"version": 1, "tags": tags, "assignments": assignments}
        }))
        .unwrap();
        transfer::review(&bytes, Platform::Linux).unwrap()
    }

    fn tag(n: usize, label: &str) -> Value {
        json!({"id": identifier(n), "name": label})
    }

    fn row(n: usize, label: &str, hints: Value, folder: bool) -> Value {
        json!({
            "id": identifier(n), "name": label, "tagIds": hints,
            "identity": {
                "path": format!("/never-expose-saved-hint-{n}.jpg"),
                "filesystemId": "10000000000000000000000000000001",
                "objectId": "0000ef53:00000001:01", "birth": "1", "isDirectory": folder
            }
        })
    }

    #[test]
    fn preserves_review_order_ids_counts_and_inert_declared_kinds() {
        let review = reviewed(
            json!([tag(7, "Seven"), tag(2, "Two"), tag(1, "Unassigned")]),
            json!([
                row(
                    90,
                    "Folder row",
                    json!([identifier(7), identifier(2), identifier(7)]),
                    true
                ),
                row(9, "File row", json!([identifier(7)]), false),
                row(3, "Two only", json!([identifier(2)]), false)
            ]),
        );
        let key = TagId::parse(&identifier(7)).unwrap();
        let view = project(&review, Some(&key)).unwrap();
        drop(key); // no caller-owned selection string is retained
        assert_eq!(view.declared_source.release, SOURCE_RELEASE);
        assert_eq!(view.summary.links.skipped, 1);
        let Contents::Ready { tags, selection } = &view.contents else {
            panic!("review must be ready")
        };
        assert_eq!(
            tags.iter()
                .map(|tag| (tag.id.as_str(), tag.label.text(), tag.reference_count))
                .collect::<Vec<_>>(),
            [
                (identifier(7).as_str(), "Seven", 2),
                (identifier(2).as_str(), "Two", 2),
                (identifier(1).as_str(), "Unassigned", 0)
            ]
        );
        let Selection::SavedReferences { tag, rows } = selection else {
            panic!("known populated tag")
        };
        assert_eq!(tag.as_str(), identifier(7));
        assert_eq!(
            rows.iter()
                .map(|row| (row.id.as_str(), row.label.text(), row.kind))
                .collect::<Vec<_>>(),
            [
                (identifier(90).as_str(), "Folder row", RecordedKind::Folder),
                (identifier(9).as_str(), "File row", RecordedKind::File)
            ]
        );
        let debug = format!("{view:?}");
        assert!(debug.contains(&identifier(90)));
        assert!(!debug.contains("Folder row"));
        assert!(!debug.contains("never-expose-saved-hint"));
        assert!(!debug.contains("0000ef53"));
    }

    #[test]
    fn distinguishes_empty_filtered_unknown_and_no_assignments() {
        let empty = reviewed(json!([]), json!([]));
        assert!(matches!(
            project(&empty, None).unwrap().contents,
            Contents::Empty
        ));
        let mut filtered = reviewed(json!([{"id": "bad", "name": "Filtered"}]), json!([]));
        assert!(matches!(
            project(&filtered, None).unwrap().contents,
            Contents::FilteredNone
        ));
        filtered.readiness = Readiness::Empty;
        assert!(project(&filtered, None).is_none());

        let ready = reviewed(
            json!([tag(1, "Present")]),
            json!([row(5, "lost link", json!([identifier(99)]), false)]),
        );
        assert!(matches!(
            project(&ready, None).unwrap().contents,
            Contents::Ready {
                selection: Selection::None,
                ..
            }
        ));
        let existing = TagId::parse(&identifier(1)).unwrap();
        let absent = TagId::parse(&identifier(2)).unwrap();
        let selected = project(&ready, Some(&existing)).unwrap();
        assert_eq!(selected.summary.references.skipped, 1);
        assert!(
            matches!(selected.contents, Contents::Ready { selection: Selection::NoAssignments { tag }, .. } if tag == &existing)
        );
        assert!(matches!(
            project(&ready, Some(&absent)).unwrap().contents,
            Contents::Ready {
                selection: Selection::UnknownTag,
                ..
            }
        ));
    }

    #[test]
    fn label_escapes_spoofing_controls_without_changing_catalog_or_ids() {
        let label = "أ\u{061c}文\u{202e}x\u{2069}\u{0085}";
        let name = "saved\u{2028}\u{007f}\\u{202e}";
        let review = reviewed(
            json!([tag(1, label)]),
            json!([row(8, name, json!([identifier(1)]), false)]),
        );
        let id = TagId::parse(&identifier(1)).unwrap();
        let view = project(&review, Some(&id)).unwrap();
        let Contents::Ready {
            tags,
            selection: Selection::SavedReferences { rows, .. },
        } = &view.contents
        else {
            panic!("checked labels must survive")
        };
        assert_eq!(tags[0].label.text(), r"أ\u{61c}文\u{202e}x\u{2069}\u{85}");
        assert_eq!(rows[0].label.text(), r"saved\u{2028}\u{7f}\\u{202e}");
        assert!(tags[0].label.text().chars().all(|ch| !escape_scalar(ch)));
        assert_ne!(display_label(r"\u{202e}"), display_label("\u{202e}"));
        assert_eq!(review.candidate().unwrap().tags()[0].name(), label);
        assert_eq!(review.candidate().unwrap().assignments()[0].name(), name);
        assert_eq!(rows[0].id.as_str(), identifier(8));
        assert!(!format!("{view:?}").contains(label));
        assert_eq!(display_label("نور・A\u{200d}B").text(), "نور・A\u{200d}B");
    }

    #[test]
    fn projects_the_bounded_canonical_limits_without_expanding_rows_per_tag() {
        let tags = (1..=MAX_TAGS)
            .map(|n| tag(n, &format!("Tag {n}")))
            .collect::<Vec<_>>();
        let links = (1..=MAX_TAGS_PER_REFERENCE)
            .map(identifier)
            .collect::<Vec<_>>();
        let rows = (1..=MAX_REFERENCES)
            .map(|n| row(n, "Still one saved row", json!(links), false))
            .collect::<Vec<_>>();
        let review = reviewed(json!(tags), json!(rows));
        let key = TagId::parse(&identifier(1)).unwrap();
        let view = project(&review, Some(&key)).unwrap();
        let Contents::Ready {
            tags,
            selection: Selection::SavedReferences { rows, .. },
        } = view.contents
        else {
            panic!("projection of bounded focused tag")
        };
        assert_eq!(tags.len(), MAX_TAGS);
        assert_eq!(rows.len(), MAX_REFERENCES);
        assert!(
            tags[..MAX_TAGS_PER_REFERENCE]
                .iter()
                .all(|tag| tag.reference_count == MAX_REFERENCES)
        );
        assert!(
            tags[MAX_TAGS_PER_REFERENCE..]
                .iter()
                .all(|tag| tag.reference_count == 0)
        );
        assert_eq!(rows.last().unwrap().id.as_str(), identifier(MAX_REFERENCES));
    }
}
