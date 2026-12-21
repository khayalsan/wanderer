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

impl Receipt {
    pub fn from_action(request: &Request, result: &Result<PathBuf, String>) -> Self {
        let target = request.folder.join(&request.name);
        let destination = result.as_deref().unwrap_or(target.as_path());
        let label = |path: &Path| match path.strip_prefix(&request.home) {
            Ok(relative) if relative.as_os_str().is_empty() => "~".into(),
            Ok(relative) => display(&format!(
                "~{}{}",
                std::path::MAIN_SEPARATOR,
                relative.display()
            )),
            Err(_) => display(&path.to_string_lossy()),
        };
        Self {
            unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            action: match request.action {
                Action::Copy => "Copy",
                Action::Move => "Move",
            }
            .into(),
            source: label(&request.source),
            destination: label(destination),
            error: result.as_ref().err().map(|error| display(error)),
        }
    }

    fn valid(&self) -> bool {
        fn label(text: &str) -> bool {
            !text.is_empty() && text.len() <= MAX_LABEL && !text.chars().any(char::is_control)
        }
        matches!(self.action.as_str(), "Copy" | "Move")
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
}
