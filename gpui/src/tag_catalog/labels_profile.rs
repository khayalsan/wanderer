//! Strict label-only codec for a native GPUI profile. No file or UI authority.
use super::{MAX_TAGS, Tag, TagId, normalized_name};
use serde::{Deserialize, Serialize};

const FORMAT: &str = "wanderer-native-tag-labels";
const VERSION: u64 = 1;
// The limit leaves room for all 64 names (32 UTF-16 units each) as JSON escapes.
pub const MAX_BYTES: usize = 20 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    TooLarge,
    Malformed,
    UnsupportedVersion,
    TooManyLabels,
    InvalidLabel,
    DuplicateId,
    DuplicateName,
}

#[derive(Clone, Default, Eq, PartialEq)]
pub struct Labels(Vec<Tag>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    format: String,
    version: u64,
    labels: Vec<RawLabel>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLabel {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct Output<'a> {
    format: &'static str,
    version: u64,
    labels: Vec<OutputLabel<'a>>,
}

#[derive(Serialize)]
struct OutputLabel<'a> {
    id: &'a str,
    name: &'a str,
}

impl Labels {
    pub fn labels(&self) -> &[Tag] {
        &self.0
    }

    /// Callers provide canonical, already trimmed 1.x label spelling and
    /// stable identifiers. The same validation applies to input from disk.
    pub fn from_labels(input: Vec<(TagId, String)>) -> Result<Self, Error> {
        if input.len() > MAX_TAGS {
            return Err(Error::TooManyLabels);
        }
        let mut labels = Vec::<Tag>::with_capacity(input.len());
        for (id, name) in input {
            if normalized_name(&name) != Some(name.as_str()) {
                return Err(Error::InvalidLabel);
            }
            if labels.iter().any(|label| label.id() == &id) {
                return Err(Error::DuplicateId);
            }
            let folded = name.to_lowercase();
            if labels
                .iter()
                .any(|label| label.name().to_lowercase() == folded)
            {
                return Err(Error::DuplicateName);
            }
            labels.push(Tag { id, name });
        }
        Ok(Self(labels))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        let wire: Wire = serde_json::from_slice(bytes).map_err(|_| Error::Malformed)?;
        if wire.format != FORMAT {
            return Err(Error::Malformed);
        }
        if wire.version != VERSION {
            return Err(Error::UnsupportedVersion);
        }
        if wire.labels.len() > MAX_TAGS {
            return Err(Error::TooManyLabels);
        }
        let input = wire
            .labels
            .into_iter()
            .map(|label| {
                let id = TagId::parse(&label.id).ok_or(Error::InvalidLabel)?;
                Ok((id, label.name))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Self::from_labels(input)
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let bytes = serde_json::to_vec(&Output {
            format: FORMAT,
            version: VERSION,
            labels: self
                .labels()
                .iter()
                .map(|label| OutputLabel {
                    id: label.id().as_str(),
                    name: label.name(),
                })
                .collect(),
        })
        .map_err(|_| Error::Malformed)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn id(n: usize) -> TagId {
        TagId::parse(&format!("{n:032x}")).unwrap()
    }

    fn wire(version: u64, labels: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"format": FORMAT, "version": version, "labels": labels}))
            .unwrap()
    }

    #[test]
    fn empty_is_data_and_order_spelling_and_ids_round_trip() {
        let empty = Labels::decode(&wire(VERSION, json!([]))).unwrap();
        assert!(empty.labels().is_empty());
        assert!(Labels::decode(&empty.encode().unwrap()).unwrap() == empty);
        let labels =
            Labels::from_labels(vec![(id(20), "Zéro".into()), (id(2), "a  b / ㊙".into())])
                .unwrap();
        let bytes = labels.encode().unwrap();
        let again = Labels::decode(&bytes).unwrap();
        assert!(again == labels);
        let ids_and_labels = again
            .labels()
            .iter()
            .map(|label| (label.id().as_str(), label.name()))
            .collect::<Vec<_>>();
        assert_eq!(
            ids_and_labels,
            vec![
                ("00000000000000000000000000000014", "Zéro"),
                ("00000000000000000000000000000002", "a  b / ㊙")
            ]
        );
        assert_eq!(again.encode().unwrap(), bytes);
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap(),
            json!({"format": FORMAT, "version": VERSION, "labels":[
                {"id": id(20), "name": "Zéro"},
                {"id": id(2), "name":"a  b / ㊙"}
            ]})
        );
    }

    #[test]
    fn wrong_or_ambiguous_documents_never_become_empty() {
        assert_eq!(
            Labels::decode(&wire(2, json!([]))).err(),
            Some(Error::UnsupportedVersion)
        );
        assert_eq!(
            Labels::decode(&vec![b' '; MAX_BYTES + 1]).err(),
            Some(Error::TooLarge)
        );
        for input in [
            r#"{}"#,
            r#"{"format":"wanderer-tags-transfer","version":1,"labels":[]}"#,
            r#"{"format":"wanderer-native-tag-labels","version":1,"labels":[],"assignments":[]}"#,
            r#"{"format":"wanderer-native-tag-labels","version":1,"labels":[],"version":1}"#,
            r#"{"format":"wanderer-native-tag-labels","version":1,"labels":[{"id":"00000000000000000000000000000001","name":"X","path":"/synthetic"}]}"#,
            r#"{"format":"wanderer-native-tag-labels","version":1,"labels":[{"id":"00000000000000000000000000000001","name":"X","name":"Y"}]}"#,
        ] {
            assert_eq!(
                Labels::decode(input.as_bytes()).err(),
                Some(Error::Malformed)
            );
        }
    }

    #[test]
    fn a_maximal_escaped_wire_still_fits_the_byte_budget() {
        // Each label is 32 UTF-16 units, with distinct leading characters.
        // Use fully escaped wire rather than letting serde choose raw UTF-8.
        let labels = (0..MAX_TAGS)
            .map(|n| {
                let name = format!("\\u{:04x}{}", 0x4e00 + n, "\\u4e99".repeat(31));
                format!(r#"{{"id":"{}","name":"{}"}}"#, id(n).as_str(), name)
            })
            .collect::<Vec<_>>()
            .join(",");
        let record = format!(r#"{{"format":"{FORMAT}","version":{VERSION},"labels":[{labels}]}}"#);
        assert!(record.len() <= MAX_BYTES);
        let decoded = Labels::decode(record.as_bytes()).unwrap();
        assert_eq!(decoded.labels().len(), MAX_TAGS);
        assert_eq!(decoded.labels()[MAX_TAGS - 1].id(), &id(MAX_TAGS - 1));
        assert!(Labels::decode(&decoded.encode().unwrap()).unwrap() == decoded);
    }

    #[test]
    fn invalid_labels_do_not_get_filtered() {
        assert_eq!(
            Labels::from_labels(vec![(id(1), "one".into()), (id(1), "two".into())]).err(),
            Some(Error::DuplicateId)
        );
        assert_eq!(
            Labels::from_labels(vec![(id(1), "Élan".into()), (id(2), "éLAN".into())]).err(),
            Some(Error::DuplicateName)
        );
        for name in ["", " padded", "line\nbreak", "\0", "   "] {
            assert_eq!(
                Labels::decode(&wire(VERSION, json!([{"id": id(3), "name": name}]))).err(),
                Some(Error::InvalidLabel)
            );
        }
        assert_eq!(
            Labels::decode(&wire(
                VERSION,
                json!([{"id": "A0000000000000000000000000000000", "name": "Valid"}])
            ))
            .err(),
            Some(Error::InvalidLabel)
        );
        assert!(Labels::from_labels(vec![(id(1), "🧭".repeat(16))]).is_ok());
        assert_eq!(
            Labels::from_labels(vec![(id(1), "🧭".repeat(17))]).err(),
            Some(Error::InvalidLabel)
        );
        let make = |count| (0..count).map(|n| (id(n), format!("Label {n}"))).collect();
        assert!(Labels::from_labels(make(MAX_TAGS)).is_ok());
        assert_eq!(
            Labels::from_labels(make(MAX_TAGS + 1)).err(),
            Some(Error::TooManyLabels)
        );
    }
}
