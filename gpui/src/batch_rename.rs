//! Read-only filename preview. This is not an operation plan or authorization to write.
use std::collections::{HashMap, HashSet};

pub const MAX_FILES: usize = 256;
const MAX_RULE_BYTES: usize = 512;

#[derive(Clone, Debug)]
pub struct Rules {
    pub find: String,
    pub replace: String,
    pub prefix: String,
    pub suffix: String,
    pub numbering: bool,
    pub start: String,
    pub digits: String,
    pub keep_extension: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            find: String::new(),
            replace: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            numbering: false,
            start: "1".into(),
            digits: "2".into(),
            keep_extension: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Changed,
    Unchanged,
    Invalid,
    CaseOnly,
    Duplicate,
    Occupied,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Changed => "Changed",
            Self::Unchanged => "Unchanged",
            Self::Invalid => "Invalid file name",
            Self::CaseOnly => "Case-only change",
            Self::Duplicate => "Duplicate name",
            Self::Occupied => "Name already taken",
        }
    }
}

pub struct Proposed {
    pub after: String,
    pub status: Status,
}

#[derive(Default)]
pub struct Names {
    // Match the conservative 1.x review rule on both platforms.
    occupied: HashSet<String>,
}

impl Names {
    pub fn from_folder<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            occupied: names.into_iter().map(str::to_lowercase).collect(),
        }
    }

    pub fn preview(&self, selected: &[&str], rules: &Rules) -> Result<Vec<Proposed>, &'static str> {
        if selected.len() > MAX_FILES {
            return Err("Choose no more than 256 files.");
        }
        if [&rules.find, &rules.replace, &rules.prefix, &rules.suffix]
            .iter()
            .any(|text| text.len() > MAX_RULE_BYTES)
        {
            return Err("Rename rules are too long.");
        }
        let number = if rules.numbering {
            let start = rules.start.parse::<u32>().ok().filter(|n| *n <= 999_999);
            let digits = rules
                .digits
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=6).contains(n));
            Some(
                start
                    .zip(digits)
                    .ok_or("Enter a start from 0 to 999999 and 1 to 6 digits.")?,
            )
        } else {
            None
        };

        let names: Vec<_> = selected
            .iter()
            .enumerate()
            .map(|(index, &name)| {
                let (stem, extension) = if rules.keep_extension {
                    name.rsplit_once('.')
                        .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty())
                        .map_or((name, ""), |(stem, _)| (stem, &name[stem.len()..]))
                } else {
                    (name, "")
                };
                if !rules.find.is_empty() {
                    let matches = stem.matches(&rules.find).count();
                    let expanded =
                        stem.len() - matches * rules.find.len() + matches * rules.replace.len();
                    if expanded > 1020 {
                        return None;
                    }
                }
                let body = if rules.find.is_empty() {
                    stem.to_owned()
                } else {
                    stem.replace(&rules.find, &rules.replace)
                };
                let number = number.map_or_else(String::new, |(start, digits)| {
                    format!("{:0digits$}", start + index as u32)
                });
                Some(format!(
                    "{}{}{}{number}{extension}",
                    rules.prefix, body, rules.suffix
                ))
            })
            .collect();
        let folded: Vec<_> = names
            .iter()
            .map(|name| name.as_deref().map(str::to_lowercase))
            .collect();
        let mut occurrences = HashMap::new();
        for value in folded.iter().flatten() {
            *occurrences.entry(value).or_insert(0usize) += 1;
        }
        Ok(names
            .iter()
            .zip(&folded)
            .zip(selected)
            .map(|((after, key), before)| {
                let (Some(after), Some(key)) = (after, key) else {
                    return Proposed {
                        after: String::new(),
                        status: Status::Invalid,
                    };
                };
                let status = if after == before {
                    Status::Unchanged
                } else if !valid_name(after) {
                    Status::Invalid
                } else if key == &before.to_lowercase() {
                    Status::CaseOnly
                } else if occurrences[key] > 1 {
                    Status::Duplicate
                } else if self.occupied.contains(key) {
                    Status::Occupied
                } else {
                    Status::Changed
                };
                Proposed {
                    after: after.clone(),
                    status,
                }
            })
            .collect())
    }
}

#[cfg(target_os = "windows")]
fn valid_name(name: &str) -> bool {
    crate::workspace_paths_windows::check_component(name).is_ok()
        && !name.contains('~')
        && !name
            .split('.')
            .next()
            .is_some_and(|stem| stem.trim_end().eq_ignore_ascii_case("CLOCK$"))
}

#[cfg(not(target_os = "windows"))]
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !matches!(name, "." | "..")
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResultKind {
    Renamed,
    Refused(String),
    Unverified,
    NotAttempted,
}

#[derive(Debug)]
pub struct ResultRow {
    pub before: String,
    pub after: String,
    pub kind: ResultKind,
}

#[derive(Debug)]
pub struct Outcome {
    pub rows: Vec<ResultRow>,
    pub warning: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_literal_text_numbers_and_preserves_extension() {
        let input = ["draft+ç.tar.gz", ".profile", "plain"];
        let rules = Rules {
            find: "+".into(),
            replace: "-".into(),
            prefix: "Project ".into(),
            suffix: "-".into(),
            numbering: true,
            start: "8".into(),
            digits: "3".into(),
            ..Rules::default()
        };
        let result = Names::from_folder(input).preview(&input, &rules).unwrap();
        assert_eq!(result[0].after, "Project draft-ç.tar-008.gz");
        assert_eq!(result[1].after, "Project .profile-009");
        assert_eq!(result[2].after, "Project plain-010");
    }

    #[test]
    fn distinguishes_duplicate_occupied_invalid_unchanged_and_case_only() {
        let folder = Names::from_folder(["One.txt", "OneOne.txt", "two.txt"]);
        let p = |input: &[&str], find: &str, replace: &str| {
            folder
                .preview(
                    input,
                    &Rules {
                        find: find.into(),
                        replace: replace.into(),
                        ..Rules::default()
                    },
                )
                .unwrap()
                .into_iter()
                .map(|row| row.status)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            p(&["One.txt", "OneOne.txt"], "One", "a"),
            [Status::Changed, Status::Changed]
        );
        assert_eq!(
            p(&["bb.txt", "bbbb.txt"], "bb", ""),
            [Status::Duplicate, Status::Duplicate]
        );
        assert_eq!(p(&["OneOne.txt"], "OneOne", "TWO"), [Status::Occupied]);
        assert_eq!(p(&["One.txt"], "One", "one"), [Status::CaseOnly]);
        assert_eq!(p(&["One.txt"], "One", "/"), [Status::Invalid]);
        assert_eq!(p(&["two.txt"], "abc", ""), [Status::Unchanged]);
    }

    #[test]
    fn rejects_unbounded_rules_or_bad_number_format() {
        let folder = Names::default();
        assert!(
            folder
                .preview(&vec!["a"; MAX_FILES + 1], &Rules::default())
                .is_err()
        );
        assert!(
            folder
                .preview(
                    &["a"],
                    &Rules {
                        prefix: "a".repeat(513),
                        ..Rules::default()
                    }
                )
                .is_err()
        );
        assert!(
            folder
                .preview(
                    &["a"],
                    &Rules {
                        numbering: true,
                        start: "-1".into(),
                        ..Rules::default()
                    }
                )
                .is_err()
        );
    }
}
