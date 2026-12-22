//! Strict review for an explicitly supplied 1.5 tag transfer. No storage,
//! application of changes, native identity proof, or access to any path.
#[cfg(target_os = "linux")]
pub mod linux;

use super::{Catalog, MAX_V1_UNITS, Platform, within_utf16};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};
use std::fmt;

pub const FORMAT: &str = "wanderer-tags-transfer";
pub const VERSION: u64 = 1;
pub const SOURCE_RELEASE: &str = "1.5.0";
pub const MAX_TRANSFER_UNITS: usize = MAX_V1_UNITS + 512;
/// An upper bound for UTF-8. The separate UTF-16 bound still applies.
pub const MAX_TRANSFER_BYTES: usize = 3 * MAX_TRANSFER_UNITS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewError {
    TooLarge,
    InvalidDocument,
    WrongFormat,
    UnsupportedVersion,
    UnsupportedCatalogVersion,
    UnsupportedSourceRelease,
    UnsupportedPlatform,
    TargetPlatformMismatch,
    ConflictingReferencePlatform,
}

impl fmt::Display for ReviewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::TooLarge => "This tags transfer is too large.",
            Self::InvalidDocument => "This tags transfer document is invalid.",
            Self::WrongFormat => "Choose a Wanderer tags transfer.",
            Self::UnsupportedVersion => "This tags transfer version is unsupported.",
            Self::UnsupportedCatalogVersion => "This tag catalog version is unsupported.",
            Self::UnsupportedSourceRelease => "This source release is unsupported.",
            Self::UnsupportedPlatform => "This source platform is unsupported.",
            Self::TargetPlatformMismatch => "This tags transfer declares a different platform.",
            Self::ConflictingReferencePlatform => {
                "This tags transfer contains conflicting platform references."
            }
        })
    }
}

impl std::error::Error for ReviewError {}

/// Claimed by the input envelope; not verified provenance or authentication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeclaredSource {
    pub release: &'static str,
    pub platform: Platform,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Readiness {
    /// Both supplied row arrays were empty.
    Empty,
    /// Rows were supplied but none passed canonical V1 row validation.
    FilteredNone,
    /// At least one metadata record survived; this is not approval to save.
    Ready,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Counts {
    pub received: usize,
    pub kept: usize,
    pub skipped: usize,
}

impl Counts {
    fn new(received: usize, kept: usize) -> Self {
        Self {
            received,
            kept,
            skipped: received - kept,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Summary {
    pub tags: Counts,
    pub references: Counts,
    /// Entries in recognizable tag-ID arrays, including entries of rows
    /// that were dropped, compared to surviving association edges.
    pub links: Counts,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransferReview {
    pub declared_source: DeclaredSource,
    pub readiness: Readiness,
    pub summary: Summary,
    catalog: Option<Catalog>,
}

impl TransferReview {
    /// Canonical detached metadata only. This is neither a verified selection
    /// nor authorization to apply, resolve hints, or access a native file.
    pub fn candidate(&self) -> Option<&Catalog> {
        self.catalog.as_ref()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    format: String,
    version: u64,
    source: String,
    platform: String,
    catalog: WireCatalog,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WireCatalog {
    version: u64,
    tags: Vec<UniqueValue>,
    assignments: Vec<UniqueValue>,
}

/// The JSON shape is strict, even in row extensions that canonical V1
/// validation will ignore. In particular, a repeated field cannot conceal
/// an earlier identity declaration before the platform check.
#[derive(Serialize)]
#[serde(transparent)]
struct UniqueValue(Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;

        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueValue;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("unambiguous JSON")
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(value)))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(value)))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(value)))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(value)))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(value)))
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::from(value)))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(UniqueValue(value)) = access.next_element()? {
                    values.push(value);
                }
                Ok(UniqueValue(Value::Array(values)))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut fields = Map::new();
                while let Some(key) = access.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(de::Error::custom("duplicate tags transfer field"));
                    }
                    let UniqueValue(value) = access.next_value()?;
                    fields.insert(key, value);
                }
                Ok(UniqueValue(Value::Object(fields)))
            }
        }

        deserializer.deserialize_any(UniqueVisitor)
    }
}

fn check_reference_platform(rows: &[UniqueValue], declared: Platform) -> Result<(), ReviewError> {
    for row in rows {
        let Some(identity) = row.0.get("identity") else {
            continue;
        };
        let linux = ["filesystemId", "objectId", "birth"]
            .into_iter()
            .any(|key| identity.get(key).is_some());
        let windows = ["volumeGuid", "volumeSerial", "fileId", "creationTime"]
            .into_iter()
            .any(|key| identity.get(key).is_some());
        if (linux && declared == Platform::Windows) || (windows && declared == Platform::Linux) {
            return Err(ReviewError::ConflictingReferencePlatform);
        }
    }
    Ok(())
}

/// Strictly examine supplied transfer bytes, before using the existing
/// forgiving catalog decoder on the validated in-memory V1 payload. A caller
/// reading a file in future must independently limit the read itself.
pub fn review(bytes: &[u8], target: Platform) -> Result<TransferReview, ReviewError> {
    if bytes.len() > MAX_TRANSFER_BYTES {
        return Err(ReviewError::TooLarge);
    }
    let raw = std::str::from_utf8(bytes).map_err(|_| ReviewError::InvalidDocument)?;
    if !within_utf16(raw, MAX_TRANSFER_UNITS) {
        return Err(ReviewError::TooLarge);
    }
    let wire: Wire = serde_json::from_str(raw).map_err(|_| ReviewError::InvalidDocument)?;
    if wire.format != FORMAT {
        return Err(ReviewError::WrongFormat);
    }
    if wire.version != VERSION {
        return Err(ReviewError::UnsupportedVersion);
    }
    if wire.source != SOURCE_RELEASE {
        return Err(ReviewError::UnsupportedSourceRelease);
    }
    let platform = match wire.platform.as_str() {
        "linux" => Platform::Linux,
        "windows" => Platform::Windows,
        _ => return Err(ReviewError::UnsupportedPlatform),
    };
    if platform != target {
        return Err(ReviewError::TargetPlatformMismatch);
    }
    if wire.catalog.version != 1 {
        return Err(ReviewError::UnsupportedCatalogVersion);
    }

    // Check every row, including rows a canonical decoder will skip or cap.
    // Do not guess platform by shape; reject contradictions to the declaration.
    check_reference_platform(&wire.catalog.assignments, platform)?;
    let tags = wire.catalog.tags.len();
    let references = wire.catalog.assignments.len();
    let links = wire
        .catalog
        .assignments
        .iter()
        .filter_map(|row| row.0.get("tagIds").and_then(Value::as_array).map(Vec::len))
        .sum();

    let canonical_input =
        serde_json::to_string(&wire.catalog).map_err(|_| ReviewError::InvalidDocument)?;
    if !within_utf16(&canonical_input, MAX_V1_UNITS) {
        return Err(ReviewError::TooLarge);
    }
    let catalog = Catalog::decode_v1(platform, &canonical_input);
    let summary = Summary {
        tags: Counts::new(tags, catalog.tags().len()),
        references: Counts::new(references, catalog.assignments().len()),
        links: Counts::new(
            links,
            catalog
                .assignments()
                .iter()
                .map(|row| row.tag_ids().len())
                .sum(),
        ),
    };
    let readiness = if tags == 0 && references == 0 {
        Readiness::Empty
    } else if catalog.tags().is_empty() && catalog.assignments().is_empty() {
        Readiness::FilteredNone
    } else {
        Readiness::Ready
    };
    Ok(TransferReview {
        declared_source: DeclaredSource {
            release: SOURCE_RELEASE,
            platform,
        },
        readiness,
        summary,
        catalog: (readiness == Readiness::Ready).then_some(catalog),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::MAX_REFERENCES;
    use serde_json::json;

    const TAG: &str = "00000000000000000000000000000001";
    const OTHER_TAG: &str = "00000000000000000000000000000002";
    const REFERENCE: &str = "000000000000000000000000000000a1";

    fn empty(platform: &str) -> Value {
        json!({
            "format": FORMAT, "version": VERSION, "source": SOURCE_RELEASE, "platform": platform,
            "catalog": {"version": 1, "tags": [], "assignments": []}
        })
    }

    fn review_value(value: &Value, target: Platform) -> Result<TransferReview, ReviewError> {
        review(value.to_string().as_bytes(), target)
    }

    fn linux() -> Value {
        json!({
            "path":"/synthetic/private-to-fixture.txt",
            "filesystemId":"10000000000000000000000000000000",
            "objectId":"00000001:00000002:3478","birth":"1700000000","isDirectory":false
        })
    }

    fn windows() -> Value {
        json!({
            "path":r"C:\fixture\synthetic.txt",
            "volumeGuid":"Synthetic Volume","volumeSerial":"101","creationTime":"-20",
            "fileId":[12.0,1,0,0,0,0,0,0,0,0,0,0,0,0,0,9],"isDirectory":false
        })
    }

    #[test]
    fn distinguishes_malformed_wrong_format_unsupported_versions_and_platform() {
        let source = empty("linux");
        assert_eq!(
            review(b"\xff", Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
        assert_eq!(
            review(b"{broken", Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
        assert_eq!(
            review_value(&source["catalog"], Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
        for (field, value, error) in [
            (
                "format",
                json!("wanderer-transfer"),
                ReviewError::WrongFormat,
            ),
            ("version", json!(2), ReviewError::UnsupportedVersion),
            (
                "source",
                json!("2.0.0"),
                ReviewError::UnsupportedSourceRelease,
            ),
            ("platform", json!("macos"), ReviewError::UnsupportedPlatform),
            (
                "platform",
                json!("windows"),
                ReviewError::TargetPlatformMismatch,
            ),
        ] {
            let mut payload = source.clone();
            payload[field] = value;
            assert_eq!(review_value(&payload, Platform::Linux), Err(error));
        }
        let mut versioned = source.clone();
        versioned["catalog"]["version"] = json!(2);
        assert_eq!(
            review_value(&versioned, Platform::Linux),
            Err(ReviewError::UnsupportedCatalogVersion)
        );

        let mut payload = source.clone();
        payload["catalog"]["tags"] = json!({});
        assert_eq!(
            review_value(&payload, Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
        let mut missing = source;
        missing.as_object_mut().unwrap().remove("platform");
        assert_eq!(
            review_value(&missing, Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
    }

    #[test]
    fn true_empty_and_filtered_none_do_not_offer_a_candidate_but_tag_only_is_ready() {
        let source = empty("linux");
        let result = review_value(&source, Platform::Linux).unwrap();
        assert_eq!(
            result.declared_source,
            DeclaredSource {
                release: "1.5.0",
                platform: Platform::Linux
            }
        );
        assert_eq!(result.readiness, Readiness::Empty);
        assert!(result.candidate().is_none());
        assert_eq!(result.summary.tags, Counts::new(0, 0));
        assert_eq!(result.summary.references, Counts::new(0, 0));

        let mut skipped = source.clone();
        skipped["catalog"]["tags"] = json!([null, {"id":"bad","name":"Malformed"}]);
        skipped["catalog"]["assignments"] = json!([{
            "id":REFERENCE, "name":"Detached label", "identity":linux(), "tagIds":[TAG]
        }]);
        let result = review_value(&skipped, Platform::Linux).unwrap();
        assert_eq!(result.readiness, Readiness::FilteredNone);
        assert!(result.candidate().is_none());
        assert_eq!(result.summary.tags, Counts::new(2, 0));
        assert_eq!(result.summary.references, Counts::new(1, 0));
        assert_eq!(result.summary.links, Counts::new(1, 0));

        let mut tag_only = source;
        tag_only["catalog"]["tags"] = json!([{"id":TAG, "name":"  Review  "}]);
        let result = review_value(&tag_only, Platform::Linux).unwrap();
        assert_eq!(result.readiness, Readiness::Ready);
        let candidate = result.candidate().unwrap();
        assert_eq!(candidate.tags()[0].id().as_str(), TAG);
        assert_eq!(candidate.tags()[0].name(), "Review");
        assert!(candidate.assignments().is_empty());
    }

    #[test]
    fn reports_broad_counts_and_reuses_canonical_v1_metadata_on_both_platforms() {
        for (platform, label, object) in [
            (Platform::Linux, "linux", linux()),
            (Platform::Windows, "windows", windows()),
        ] {
            let mut source = empty(label);
            source["catalog"]["tags"] = json!([
                {"id": TAG,"name":"  Review  ","unknown":"ignored"},
                {"id": OTHER_TAG,"name":"review"},
                null
            ]);
            let reference = json!({
                "id":REFERENCE, "name":"Original label", "identity":object,
                "tagIds":[TAG, TAG, OTHER_TAG, null]
            });
            source["catalog"]["assignments"] = json!([reference.clone(), reference, null]);
            let result = review_value(&source, platform).unwrap();
            assert_eq!(result.readiness, Readiness::Ready);
            assert_eq!(
                result.summary.tags,
                Counts {
                    received: 3,
                    kept: 1,
                    skipped: 2
                }
            );
            assert_eq!(
                result.summary.references,
                Counts {
                    received: 3,
                    kept: 1,
                    skipped: 2
                }
            );
            assert_eq!(
                result.summary.links,
                Counts {
                    received: 8,
                    kept: 1,
                    skipped: 7
                }
            );
            let legacy = Catalog::decode_v1(platform, &source["catalog"].to_string());
            assert_eq!(result.candidate(), Some(&legacy));
            assert_eq!(legacy.assignments()[0].id().as_str(), REFERENCE);
        }
    }

    #[test]
    fn caps_preserve_the_first_v1_rows_and_count_every_skipped_link() {
        let mut source = empty("linux");
        let tag_ids = (1..=65)
            .map(|index| format!("{index:032x}"))
            .collect::<Vec<_>>();
        source["catalog"]["tags"] = json!(
            tag_ids
                .iter()
                .enumerate()
                .map(|(i, id)| json!({
                    "id": id, "name": format!("Tag {i}")
                }))
                .collect::<Vec<_>>()
        );
        source["catalog"]["assignments"] = json!([{
            "id":REFERENCE, "name":"One reference", "identity":linux(), "tagIds":tag_ids
        }]);
        let result = review_value(&source, Platform::Linux).unwrap();
        assert_eq!(result.summary.tags, Counts::new(65, 64));
        assert_eq!(result.summary.references, Counts::new(1, 1));
        assert_eq!(result.summary.links, Counts::new(65, 12));
        let kept = result.candidate().unwrap();
        assert_eq!(
            kept.tags().last().unwrap().id().as_str(),
            format!("{:032x}", 64)
        );
        assert_eq!(
            kept.assignments()[0].tag_ids().last().unwrap().as_str(),
            format!("{:032x}", 12)
        );
    }

    #[test]
    fn refuses_mixed_or_conflicting_identities_before_any_filtering() {
        let mut source = empty("linux");
        // Even a row beyond the canonical scan cap, with malformed id and no
        // membership, may not silently contradict the platform declaration.
        let mut refs = vec![Value::Null; MAX_REFERENCES];
        refs.push(json!({"id":"invalid", "identity":windows()}));
        source["catalog"]["assignments"] = json!(refs);
        assert_eq!(
            review_value(&source, Platform::Linux),
            Err(ReviewError::ConflictingReferencePlatform)
        );
        let mut mixed = linux();
        mixed["volumeGuid"] = json!(null);
        source["catalog"]["assignments"] = json!([{"identity":mixed}]);
        assert_eq!(
            review_value(&source, Platform::Linux),
            Err(ReviewError::ConflictingReferencePlatform)
        );
        let mut foreign = empty("windows");
        foreign["catalog"]["assignments"] = json!([{"identity":linux()}]);
        assert_eq!(
            review_value(&foreign, Platform::Windows),
            Err(ReviewError::ConflictingReferencePlatform)
        );
    }

    #[test]
    fn rejects_unknown_structural_and_repeated_fields_instead_of_using_last_value() {
        let good = empty("linux");
        let raw = good.to_string();
        for broken in [
            raw.replace("\"platform\":\"linux\"", "\"platform\":\"windows\",\"platform\":\"linux\""),
            raw.replace("\"assignments\":[]", "\"assignments\":[],\"assignments\":[]"),
            raw.replace("\"assignments\":[]", r#""assignments":[{"identity":{"filesystemId":"old"},"identity":{"volumeGuid":"new"}}]"#),
            raw.replace("\"tags\":[]", r#""tags":[{"extra":{"foo":1,"foo":2}}]"#),
            format!("{raw} null"),
        ] {
            assert_eq!(review(broken.as_bytes(), Platform::Linux), Err(ReviewError::InvalidDocument));
        }
        let mut unknown = good.clone();
        unknown["platformHint"] = json!("linux");
        assert_eq!(
            review_value(&unknown, Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
        let mut unknown = good;
        unknown["catalog"]["extension"] = json!(true);
        assert_eq!(
            review_value(&unknown, Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
    }

    #[test]
    fn preflight_bounds_wire_and_payload_and_refuses_excessive_json_depth() {
        assert_eq!(
            review(&vec![b' '; MAX_TRANSFER_BYTES + 1], Platform::Linux),
            Err(ReviewError::TooLarge)
        );
        assert_eq!(
            review(&vec![b' '; MAX_TRANSFER_UNITS + 1], Platform::Linux),
            Err(ReviewError::TooLarge)
        );
        let mut source = empty("linux");
        let padding = "é".repeat(600_000);
        source["catalog"]["tags"] =
            json!([{"id": TAG, "name":"Private fixture label", "ignored":padding}]);
        let accepted = review_value(&source, Platform::Linux).unwrap();
        assert_eq!(accepted.readiness, Readiness::Ready);
        source["catalog"]["tags"][0]["ignored"] = json!("A".repeat(MAX_V1_UNITS));
        let within_transfer = source.to_string();
        assert!(within_utf16(&within_transfer, MAX_TRANSFER_UNITS));
        assert_eq!(
            review(within_transfer.as_bytes(), Platform::Linux),
            Err(ReviewError::TooLarge)
        );

        let payload = empty("linux").to_string().replace(
            "\"tags\":[]",
            &format!("\"tags\":{}0{}", "[".repeat(160), "]".repeat(160)),
        );
        assert_eq!(
            review(payload.as_bytes(), Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
    }
}
