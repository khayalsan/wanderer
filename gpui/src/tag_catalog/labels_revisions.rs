//! Private, transport-free format checks for native label snapshots. No filesystem
//! authority, hash/signature, rollback protection, or profile migration.
use super::{labels_profile::Labels, lowercase_hex};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// No production caller until the fixed writer lifecycle is reviewed.
#[cfg(target_os = "linux")]
#[allow(dead_code)]
pub(crate) mod linux;

// Planned alternative roster for fixed leaves in the already-held profile.
#[allow(dead_code)]
pub(crate) mod namespace;

const FORMAT: &str = "wanderer-native-label-revision";
const VERSION: u32 = 1;
pub const MAX_RECORD_BYTES: usize = 48 * 1024;
// Bound validation. Retention/compaction and its UI are out of scope here.
pub const MAX_REVISIONS: u32 = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    TooLarge,
    Malformed,
    UnsupportedVersion,
    Capacity,
    WrongSlot,
    InvalidToken,
    WrongPrevious,
    ReusedToken,
    InvalidLabels,
    InvalidChain,
    UnexpectedEntry,
    MissingLock,
}

/// Validated names only, not directory entries or read/write permissions.
/// A future reader first validates a bounded enumeration before opening a record.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Slot(u32);

impl Slot {
    pub fn number(self) -> u32 {
        self.0
    }

    pub fn filename(self) -> String {
        format!("{:08}.json", self.0)
    }

    fn parse(name: &[u8]) -> Result<Self, Error> {
        let digits = name.strip_suffix(b".json").ok_or(Error::UnexpectedEntry)?;
        if digits.len() != 8 || !digits.iter().all(u8::is_ascii_digit) {
            return Err(Error::UnexpectedEntry);
        }
        let n = digits
            .iter()
            .fold(0u32, |n, b| 10 * n + u32::from(b - b'0'));
        if !(1..=MAX_REVISIONS).contains(&n) {
            return Err(Error::WrongSlot);
        }
        Ok(Self(n))
    }
}

#[derive(Default)]
pub struct SlotNames {
    slots: Vec<Slot>,
    lock_seen: bool,
    invalid: bool,
}

impl SlotNames {
    pub fn add(&mut self, name: &[u8]) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::InvalidChain);
        }
        let result = match name {
            b"commit.lock" if self.lock_seen => Err(Error::UnexpectedEntry),
            b"commit.lock" => {
                self.lock_seen = true;
                Ok(())
            }
            _ if self.slots.len() >= MAX_REVISIONS as usize => Err(Error::Capacity),
            _ => Slot::parse(name).map(|slot| self.slots.push(slot)),
        };
        self.invalid = result.is_err();
        result
    }

    pub fn finish(mut self) -> Result<Vec<Slot>, Error> {
        if self.invalid {
            return Err(Error::InvalidChain);
        }
        if !self.slots.is_empty() && !self.lock_seen {
            return Err(Error::MissingLock);
        }
        self.slots.sort_unstable();
        if self
            .slots
            .iter()
            .enumerate()
            .any(|(i, slot)| slot.0 != i as u32 + 1)
        {
            return Err(Error::WrongSlot);
        }
        Ok(self.slots)
    }
}

#[derive(Clone, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Token(String);

impl Token {
    pub fn parse(s: &str) -> Result<Self, Error> {
        lowercase_hex(s, 32)
            .then(|| Self(s.to_owned()))
            .ok_or(Error::InvalidToken)
    }
}

#[derive(Clone, Eq, PartialEq, Serialize)]
pub struct Head {
    slot: u32,
    token: Token,
}

impl Head {
    pub fn slot(&self) -> u32 {
        self.slot
    }
}

pub struct Record {
    head: Head,
    previous: Option<Head>,
    labels: Labels,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    format: String,
    version: u32,
    slot: u32,
    token: String,
    #[serde(deserialize_with = "require_nullable")]
    previous: Option<RawHead>,
    labels_json: String,
}

fn require_nullable<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<RawHead>, D::Error> {
    Option::deserialize(deserializer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHead {
    slot: u32,
    token: String,
}

#[derive(Serialize)]
struct Output<'a> {
    format: &'static str,
    version: u32,
    slot: u32,
    token: &'a Token,
    previous: Option<&'a Head>,
    labels_json: &'a str,
}

impl Record {
    pub fn next(previous: Option<&Head>, token: Token, labels: Labels) -> Result<Self, Error> {
        let slot = previous.map_or(1, |before| before.slot + 1);
        if slot > MAX_REVISIONS {
            return Err(Error::Capacity);
        }
        if previous.is_some_and(|before| before.token == token) {
            return Err(Error::ReusedToken);
        }
        Ok(Self {
            head: Head { slot, token },
            previous: previous.cloned(),
            labels,
        })
    }

    pub fn head(&self) -> &Head {
        &self.head
    }

    pub fn labels(&self) -> &Labels {
        &self.labels
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let labels = self.labels.encode().map_err(|_| Error::InvalidLabels)?;
        let labels_json = std::str::from_utf8(&labels).map_err(|_| Error::InvalidLabels)?;
        let bytes = serde_json::to_vec(&Output {
            format: FORMAT,
            version: VERSION,
            slot: self.head.slot,
            token: &self.head.token,
            previous: self.previous.as_ref(),
            labels_json,
        })
        .map_err(|_| Error::Malformed)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(Error::TooLarge);
        }
        let raw: Wire = serde_json::from_slice(bytes).map_err(|_| Error::Malformed)?;
        if raw.format != FORMAT {
            return Err(Error::Malformed);
        }
        if raw.version != VERSION {
            return Err(Error::UnsupportedVersion);
        }
        if !(1..=MAX_REVISIONS).contains(&raw.slot) {
            return Err(Error::WrongSlot);
        }
        let previous = raw
            .previous
            .map(|raw| {
                Ok(Head {
                    slot: raw.slot,
                    token: Token::parse(&raw.token)?,
                })
            })
            .transpose()?;
        match (raw.slot, previous.as_ref()) {
            (1, None) => {}
            (slot, Some(prev)) if slot > 1 && prev.slot == slot - 1 => {}
            _ => return Err(Error::WrongPrevious),
        }
        let labels =
            Labels::decode(raw.labels_json.as_bytes()).map_err(|_| Error::InvalidLabels)?;
        if labels.encode().ok().as_deref() != Some(raw.labels_json.as_bytes()) {
            return Err(Error::InvalidLabels);
        }
        Self::next(previous.as_ref(), Token::parse(&raw.token)?, labels)
    }
}

/// Validates fixed existing slots in filename order as records arrive. Any
/// failed witness invalidates the full read, not just one record.
#[derive(Default)]
pub struct Index {
    latest: Option<Record>,
    tokens: HashSet<Token>,
    invalid: bool,
}

impl Index {
    pub fn add(&mut self, expected_slot: u32, bytes: &[u8]) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::InvalidChain);
        }
        let result = self.check_next(expected_slot, bytes);
        self.invalid = result.is_err();
        result
    }

    fn check_next(&mut self, expected_slot: u32, bytes: &[u8]) -> Result<(), Error> {
        let next = Record::decode(bytes)?;
        if next.head.slot != expected_slot {
            return Err(Error::WrongSlot);
        }
        if next.previous.as_ref() != self.latest.as_ref().map(Record::head) {
            return Err(Error::WrongPrevious);
        }
        if !self.tokens.insert(next.head.token.clone()) {
            return Err(Error::ReusedToken);
        }
        self.latest = Some(next);
        Ok(())
    }

    pub fn into_latest(self) -> Result<Option<Record>, Error> {
        if self.invalid {
            Err(Error::InvalidChain)
        } else {
            Ok(self.latest)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::TagId;
    use serde_json::{Value, json};

    fn token(n: u32) -> Token {
        Token::parse(&format!("{n:032x}")).unwrap()
    }

    fn labels(name: &str) -> Labels {
        Labels::from_labels(vec![(
            TagId::parse(&format!("{:032x}", 17)).unwrap(),
            name.into(),
        )])
        .unwrap()
    }

    #[test]
    fn empty_is_separate_from_a_valid_genesis_and_later_snapshot() {
        assert!(Index::default().into_latest().unwrap().is_none());
        let first = Record::next(None, token(1), Labels::default()).unwrap();
        let second = Record::next(Some(first.head()), token(2), labels("Old work")).unwrap();
        let mut index = Index::default();
        index.add(1, &first.encode().unwrap()).unwrap();
        index.add(2, &second.encode().unwrap()).unwrap();
        let last = index.into_latest().unwrap().unwrap();
        assert_eq!(last.head().slot(), 2);
        assert_eq!(last.labels().labels()[0].name(), "Old work");
        assert_eq!(last.encode().unwrap(), second.encode().unwrap());
    }

    #[test]
    fn refuses_wrong_slot_fork_gap_and_nonadjacent_reuse() {
        let first = Record::next(None, token(1), Labels::default()).unwrap();
        let alternate = Record::next(None, token(9), Labels::default()).unwrap();
        let fork = Record::next(Some(alternate.head()), token(2), Labels::default()).unwrap();
        let next = Record::next(Some(first.head()), token(2), labels("Retained")).unwrap();
        let reused = Record::next(Some(next.head()), token(1), labels("Other")).unwrap();
        let first_bytes = first.encode().unwrap();
        let next_bytes = next.encode().unwrap();
        let mut forked = Index::default();
        forked.add(1, &first_bytes).unwrap();
        assert_eq!(
            forked.add(2, &fork.encode().unwrap()),
            Err(Error::WrongPrevious)
        );
        assert_eq!(forked.add(2, &next_bytes), Err(Error::InvalidChain));
        assert_eq!(forked.into_latest().err(), Some(Error::InvalidChain));
        let mut gapped = Index::default();
        gapped.add(1, &first_bytes).unwrap();
        assert_eq!(gapped.add(3, &next_bytes), Err(Error::WrongSlot));
        assert_eq!(gapped.into_latest().err(), Some(Error::InvalidChain));
        let mut reused_index = Index::default();
        reused_index.add(1, &first_bytes).unwrap();
        reused_index.add(2, &next_bytes).unwrap();
        assert_eq!(
            reused_index.add(3, &reused.encode().unwrap()),
            Err(Error::ReusedToken)
        );
        assert_eq!(reused_index.into_latest().err(), Some(Error::InvalidChain));
    }

    #[test]
    fn refuses_unknown_shape_missing_null_and_noncanonical_or_embedded_path_data() {
        let first = Record::next(None, token(1), labels("zero")).unwrap();
        let canonical = first.encode().unwrap();
        let mutate = |op: fn(&mut Value)| {
            let mut v: Value = serde_json::from_slice(&canonical).unwrap();
            op(&mut v);
            Record::decode(&serde_json::to_vec(&v).unwrap()).err()
        };
        assert_eq!(
            mutate(|v| {
                v.as_object_mut().unwrap().remove("previous");
            }),
            Some(Error::Malformed)
        );
        assert_eq!(
            mutate(|v| v["format"] = json!("wanderer-tags-transfer")),
            Some(Error::Malformed)
        );
        assert_eq!(
            mutate(|v| v["version"] = json!(2)),
            Some(Error::UnsupportedVersion)
        );
        assert_eq!(
            mutate(|v| v["path"] = json!("/synthetic")),
            Some(Error::Malformed)
        );
        assert_eq!(
            mutate(|v| v["token"] = json!("ABC")),
            Some(Error::InvalidToken)
        );
        assert_eq!(
            mutate(|v| {
                v["labels_json"] = json!(format!(" {}", v["labels_json"].as_str().unwrap()));
            }),
            Some(Error::InvalidLabels)
        );
        assert_eq!(
            mutate(|v| {
                let mut labels: Value =
                    serde_json::from_str(v["labels_json"].as_str().unwrap()).unwrap();
                labels["labels"][0]["path"] = json!("/synthetic");
                v["labels_json"] = json!(serde_json::to_string(&labels).unwrap());
            }),
            Some(Error::InvalidLabels)
        );
        assert_eq!(
            Record::decode(&vec![b' '; MAX_RECORD_BYTES + 1]).err(),
            Some(Error::TooLarge)
        );
    }

    #[test]
    fn only_fixed_names_are_sorted_and_numbered_before_any_record_opens() {
        let mut names = SlotNames::default();
        names.add(b"00000002.json").unwrap();
        names.add(b"commit.lock").unwrap();
        names.add(b"00000001.json").unwrap();
        let names = names.finish().unwrap();
        assert_eq!(names[0].number(), 1);
        assert_eq!(names[1].filename(), "00000002.json");
        assert!(SlotNames::default().finish().unwrap().is_empty());
    }

    #[test]
    fn unknown_duplicate_and_missing_slot_names_invalidate_the_entire_listing() {
        for name in [
            b"../00000001.json".as_slice(),
            b"00000001.json.bak",
            b"commit.LOCK",
            &[255],
        ] {
            let mut names = SlotNames::default();
            assert_eq!(names.add(name), Err(Error::UnexpectedEntry));
            assert_eq!(names.finish(), Err(Error::InvalidChain));
        }
        let mut no_lock = SlotNames::default();
        no_lock.add(b"00000001.json").unwrap();
        assert_eq!(no_lock.finish(), Err(Error::MissingLock));
        let mut gap = SlotNames::default();
        gap.add(b"commit.lock").unwrap();
        gap.add(b"00000002.json").unwrap();
        assert_eq!(gap.finish(), Err(Error::WrongSlot));
        let mut duplicate = SlotNames::default();
        duplicate.add(b"commit.lock").unwrap();
        duplicate.add(b"00000001.json").unwrap();
        duplicate.add(b"00000001.json").unwrap();
        assert_eq!(duplicate.finish(), Err(Error::WrongSlot));
    }

    #[test]
    fn at_capacity_does_not_produce_a_new_record() {
        let head = Head {
            slot: MAX_REVISIONS,
            token: token(1),
        };
        assert_eq!(
            Record::next(Some(&head), token(2), Labels::default()).err(),
            Some(Error::Capacity)
        );
    }
}
