//! Recent file outcomes are display metadata only. They cannot authorize writes or retries.
use crate::{
    file_action_request::{Action, Request},
    profile,
};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 100;
const MAX_LABEL: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub unix_seconds: u64,
    pub action: String,
    pub source: String,
    pub destination: String,
    pub error: Option<String>,
}

fn display(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if out.len() + c.len_utf8() > MAX_LABEL {
            break;
        }
        out.push(c);
    }
    out
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn location_label(home: &Path, path: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(relative) if relative.as_os_str().is_empty() => "~".into(),
        Ok(relative) => display(&format!(
            "~{}{}",
            std::path::MAIN_SEPARATOR,
            relative.display()
        )),
        Err(_) => display(&path.to_string_lossy()),
    }
}

impl Receipt {
    pub fn from_action(request: &Request, result: &Result<PathBuf, String>) -> Self {
        let target = request.folder.join(&request.name);
        let destination = result.as_deref().unwrap_or(target.as_path());
        Self {
            unix_seconds: now(),
            action: match request.action {
                Action::Copy => "Copy",
                Action::Move => "Move",
            }
            .into(),
            source: location_label(&request.home, &request.source),
            destination: location_label(&request.home, destination),
            error: result.as_ref().err().map(|error| display(error)),
        }
    }

    #[cfg(target_os = "linux")]
    pub fn from_batch_rename(
        home: &Path,
        folder: &Path,
        outcome: &crate::checked_batch_rename::Outcome,
    ) -> Self {
        use crate::checked_batch_rename::ResultKind;
        let renamed = outcome
            .rows
            .iter()
            .filter(|row| row.kind == ResultKind::Renamed)
            .count();
        let total = outcome.rows.len();
        let notice = outcome.warning.as_deref().or((renamed != total)
            .then_some("Some names were not changed. Check the folder for the current names."));
        Self {
            unix_seconds: now(),
            action: "Rename".into(),
            source: location_label(home, folder),
            destination: format!("{renamed} of {total} names changed"),
            error: notice.map(display),
        }
    }

    #[cfg(target_os = "linux")]
    pub fn from_verified_single_rename(
        home: &Path,
        folder: &Path,
        outcome: &crate::checked_batch_rename::Outcome,
    ) -> Option<Self> {
        use crate::checked_batch_rename::ResultKind;
        let [row] = outcome.rows.as_slice() else {
            return None;
        };
        if outcome.warning.is_some() || row.kind != ResultKind::Renamed {
            return None;
        }
        let location = |leaf: &str| {
            let path = folder.join(leaf);
            let label = if let Ok(relative) = path.strip_prefix(home) {
                format!("~/{}", relative.display())
            } else {
                path.to_string_lossy().into_owned()
            };
            // Receipt labels are display only. Make edge whitespace visible,
            // and preserve the changed basename if the folder is very long.
            let escape = |text: &str| {
                let (stem, trailing) = text.split_at(text.trim_end().len());
                let mut shown = crate::tag_catalog::projection::display_label(stem)
                    .text()
                    .to_owned();
                for ch in trailing.chars() {
                    shown.extend(ch.escape_unicode());
                }
                shown
            };
            let mut shown = escape(&label);
            if shown.len() > MAX_LABEL {
                shown = format!("…/{}", escape(leaf));
            }
            display(&shown)
        };
        Some(Self {
            unix_seconds: now(),
            action: "Rename".into(),
            source: location(&row.before),
            destination: location(&row.after),
            error: None,
        })
    }

    fn valid(&self) -> bool {
        fn label(text: &str) -> bool {
            !text.is_empty() && text.len() <= MAX_LABEL && !text.chars().any(char::is_control)
        }
        matches!(self.action.as_str(), "Copy" | "Move" | "Rename")
            && label(&self.source)
            && label(&self.destination)
            && self.error.as_deref().is_none_or(label)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    version: u8,
    records: Vec<Receipt>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            version: 1,
            records: Vec::new(),
        }
    }
}

impl History {
    pub fn newest_first(&self) -> impl Iterator<Item = &Receipt> {
        self.records.iter().rev()
    }

    fn push(&mut self, record: Receipt) {
        if self.records.len() == LIMIT {
            self.records.remove(0);
        }
        self.records.push(record);
    }

    fn valid(&self) -> bool {
        self.version == 1 && self.records.len() <= LIMIT && self.records.iter().all(Receipt::valid)
    }
}

#[derive(Clone)]
pub struct ActivityStore(PathBuf);

impl ActivityStore {
    pub fn for_user(home: Option<&Path>) -> Option<Self> {
        Some(Self(profile::directory(home)?.join("file-activity.json")))
    }

    pub fn load(&self) -> io::Result<Option<History>> {
        profile::load(&self.0, History::valid)
    }

    fn save(&self, expected: Option<&History>, next: &History) -> io::Result<()> {
        profile::save(
            &self.0,
            || Ok(self.load()?.as_ref() == expected),
            next,
            History::valid,
        )
    }

    /// Clears only the reviewed display list. Separate recovery receipts are not touched.
    pub fn clear_reviewed(&self, expected: &History) -> io::Result<()> {
        self.save(Some(expected), &History::default())
    }

    /// Call on a worker. Concurrent appenders reread and retry; corrupt or
    /// future versions are never replaced, even after a successful file action.
    pub fn append(&self, record: Receipt) -> io::Result<()> {
        for attempt in 0..4 {
            let before = self.load()?;
            let mut next = before.clone().unwrap_or_default();
            next.push(record.clone());
            match self.save(before.as_ref(), &next) {
                Err(err)
                    if attempt < 3
                        && matches!(
                            err.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::AlreadyExists
                        ) =>
                {
                    std::thread::sleep(Duration::from_millis(8 * (attempt + 1)));
                }
                outcome => return outcome,
            }
        }
        unreachable!("last attempt returns")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn receipt(index: u64) -> Receipt {
        Receipt {
            unix_seconds: index,
            action: "Copy".into(),
            source: format!("/source/{index}"),
            destination: format!("/target/{index}"),
            error: None,
        }
    }
    #[test]
    fn clearing_requires_the_exact_reviewed_history_and_keeps_other_records() {
        let fixture = tempfile::tempdir().unwrap();
        let store = ActivityStore(fixture.path().join("activity.json"));
        let separate = fixture.path().join("batch-recovery.jsonl");
        std::fs::write(&separate, b"recovery fixture").unwrap();
        store.append(receipt(1)).unwrap();
        let old = store.load().unwrap().unwrap();
        store.append(receipt(2)).unwrap();
        assert_eq!(
            store.clear_reviewed(&old).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let updated = store.load().unwrap().unwrap();
        assert_eq!(updated.newest_first().count(), 2);
        store.clear_reviewed(&updated).unwrap();
        assert_eq!(store.load().unwrap().unwrap().newest_first().count(), 0);
        assert_eq!(std::fs::read(separate).unwrap(), b"recovery fixture");
    }

    #[test]
    fn caps_receipts_and_refuses_future_data() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("activity.json");
        let store = ActivityStore(path.clone());
        assert!(store.load().unwrap().is_none());
        let mut history = History::default();
        for number in 0..105 {
            history.push(receipt(number));
        }
        store.save(None, &history).unwrap();
        store.append(receipt(105)).unwrap();
        let loaded = store.load().unwrap().unwrap();
        let saved = loaded
            .newest_first()
            .map(|r| r.unix_seconds)
            .collect::<Vec<_>>();
        assert_eq!(saved.len(), LIMIT);
        assert_eq!((saved[0], saved[99]), (105, 6));
        let future = br#"{"version":5,"records":[]}"#;
        std::fs::write(&path, future).unwrap();
        assert!(store.append(receipt(106)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), future);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn only_verified_one_file_rename_becomes_display_activity() {
        use crate::checked_batch_rename::{Outcome, ResultKind, ResultRow};
        let home = Path::new("/fixture-home");
        let folder = home.join("Review");
        let mut outcome = Outcome {
            rows: vec![ResultRow {
                before: "Old.txt".into(),
                after: "New.txt ".into(),
                kind: ResultKind::Renamed,
            }],
            warning: None,
        };
        let receipt = Receipt::from_verified_single_rename(home, &folder, &outcome).unwrap();
        assert_eq!(receipt.action, "Rename");
        assert_eq!(receipt.source, "~/Review/Old.txt");
        assert_eq!(
            receipt.destination,
            format!("~/Review/New.txt{}", ' '.escape_unicode())
        );
        assert_eq!(receipt.error, None);
        assert!(receipt.valid());
        assert_eq!(
            serde_json::from_str::<Receipt>(&serde_json::to_string(&receipt).unwrap()).unwrap(),
            receipt
        );

        outcome.warning = Some("Could not verify".into());
        assert!(Receipt::from_verified_single_rename(home, &folder, &outcome).is_none());
        outcome.warning = None;
        outcome.rows[0].kind = ResultKind::Refused("already exists".into());
        assert!(Receipt::from_verified_single_rename(home, &folder, &outcome).is_none());
        outcome.rows[0].kind = ResultKind::Renamed;
        outcome.rows.push(ResultRow {
            before: "Other.txt".into(),
            after: "Another.txt".into(),
            kind: ResultKind::Renamed,
        });
        assert!(Receipt::from_verified_single_rename(home, &folder, &outcome).is_none());
    }
}
