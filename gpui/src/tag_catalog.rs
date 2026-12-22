//! Pure V1 tag metadata. A tag, reference, path hint or object record never
//! authorizes a file operation. This module reads and writes no storage.
//!
//! V1 tag folders list reference metadata; availability is checked separately.
//! Tag glyphs and badges use the active theme, not a per-tag color field.
#[cfg(target_os = "linux")]
pub mod label_settings;
pub mod labels_profile;
pub mod labels_review;
pub mod labels_revisions;
pub mod projection;
pub mod transfer;

use serde::Serialize;
use serde_json::Value;

pub const MAX_TAGS: usize = 64;
pub const MAX_REFERENCES: usize = 1024;
pub const MAX_TAGS_PER_REFERENCE: usize = 12;
pub const MAX_V1_UNITS: usize = 1_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Platform {
    Linux,
    Windows,
}

fn lowercase_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

macro_rules! opaque_id {
    ($name:ident) => {
        #[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: &str) -> Option<Self> {
                lowercase_hex(value, 32).then(|| Self(value.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

opaque_id!(TagId);
opaque_id!(ReferenceId);

fn is_js_trim(ch: char) -> bool {
    matches!(
        ch,
        '\u{0009}'..='\u{000d}' | '\u{0020}' | '\u{00a0}' | '\u{1680}'
            | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}'
            | '\u{3000}' | '\u{feff}'
    )
}

fn within_utf16(value: &str, max: usize) -> bool {
    value.encode_utf16().take(max + 1).count() <= max
}

fn valid_text(value: &str, max: usize) -> bool {
    !value.is_empty() && within_utf16(value, max) && !value.bytes().any(|b| b < 0x20)
}

/// Preserve stored spelling. V1 trims ECMAScript whitespace and counts
/// UTF-16 units; it does not collapse whitespace or normalize Unicode.
pub fn normalized_name(value: &str) -> Option<&str> {
    let name = value.trim_matches(is_js_trim);
    valid_text(name, 32).then_some(name)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Tag {
    id: TagId,
    name: String,
}

impl Tag {
    pub fn id(&self) -> &TagId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxObject {
    filesystem_id: String,
    object_id: String,
    birth: String,
    is_directory: bool,
}

impl LinuxObject {
    pub fn new(
        filesystem_id: &str,
        object_id: &str,
        birth: &str,
        is_directory: bool,
    ) -> Option<Self> {
        let (filesystem_magic, suffix) = object_id.split_once(':')?;
        let (handle_kind, bytes) = suffix.split_once(':')?;
        if !lowercase_hex(filesystem_id, 32)
            || filesystem_id.bytes().all(|b| b == b'0')
            || !lowercase_hex(filesystem_magic, 8)
            || !lowercase_hex(handle_kind, 8)
            || !(2..=256).contains(&bytes.len())
            || bytes.len() % 2 != 0
            || !lowercase_hex(bytes, bytes.len())
            || birth.len() > 39
            || birth.starts_with('0')
            || !digits(birth)
        {
            return None;
        }
        Some(Self {
            filesystem_id: filesystem_id.to_owned(),
            object_id: object_id.to_owned(),
            birth: birth.to_owned(),
            is_directory,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsObject {
    volume_guid: String,
    volume_serial: String,
    file_id: [u8; 16],
    creation_time: String,
    is_directory: bool,
}

impl WindowsObject {
    pub fn new(
        volume_guid: &str,
        volume_serial: &str,
        file_id: [u8; 16],
        creation_time: &str,
        is_directory: bool,
    ) -> Option<Self> {
        if !valid_text(volume_guid, 64)
            || volume_serial.len() > 20
            || !digits(volume_serial)
            || file_id == [0; 16]
            || creation_time.len() > 20
            || !digits(creation_time.strip_prefix('-').unwrap_or(creation_time))
        {
            return None;
        }
        Some(Self {
            volume_guid: volume_guid.to_owned(),
            volume_serial: volume_serial.to_owned(),
            file_id,
            creation_time: creation_time.to_owned(),
            is_directory,
        })
    }
}

/// Bounded detached metadata, not an operating-system handle or identity check.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ObjectIdentity {
    Linux(LinuxObject),
    Windows(WindowsObject),
}

impl ObjectIdentity {
    pub fn platform(&self) -> Platform {
        match self {
            Self::Linux(_) => Platform::Linux,
            Self::Windows(_) => Platform::Windows,
        }
    }

    pub fn is_directory(&self) -> bool {
        match self {
            Self::Linux(value) => value.is_directory,
            Self::Windows(value) => value.is_directory,
        }
    }

    /// Model equality only. It says nothing about what exists on disk.
    pub fn same_object(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Linux(a), Self::Linux(b)) => a == b,
            (Self::Windows(a), Self::Windows(b)) => {
                a.volume_guid.to_lowercase() == b.volume_guid.to_lowercase()
                    && a.volume_serial == b.volume_serial
                    && a.file_id == b.file_id
                    && a.creation_time == b.creation_time
                    && a.is_directory == b.is_directory
            }
            _ => false,
        }
    }
}

/// A portable display hint and object record together match one V1 metadata
/// reference. The hint is deliberately text, not a path to follow or resolve.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Reference {
    #[serde(rename = "path")]
    display_hint: String,
    #[serde(flatten)]
    object: ObjectIdentity,
}

impl Reference {
    pub fn new(display_hint: &str, object: ObjectIdentity) -> Option<Self> {
        let valid_prefix = match object.platform() {
            Platform::Linux => display_hint.starts_with('/'),
            Platform::Windows => matches!(
                display_hint.strip_prefix(r"\\?\").unwrap_or(display_hint).as_bytes(),
                [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()
            ),
        };
        (valid_prefix && valid_text(display_hint, 4096)).then(|| Self {
            display_hint: display_hint.to_owned(),
            object,
        })
    }

    pub fn display_hint(&self) -> &str {
        &self.display_hint
    }

    pub fn object(&self) -> &ObjectIdentity {
        &self.object
    }

    pub fn same_reference(&self, other: &Self) -> bool {
        self.display_hint == other.display_hint && self.object.same_object(&other.object)
    }

    fn from_v1(value: &Value, platform: Platform) -> Option<Self> {
        let is_directory = value.get("isDirectory")?.as_bool()?;
        let object = match platform {
            Platform::Linux => ObjectIdentity::Linux(LinuxObject::new(
                value.get("filesystemId")?.as_str()?,
                value.get("objectId")?.as_str()?,
                value.get("birth")?.as_str()?,
                is_directory,
            )?),
            Platform::Windows => {
                // V1 identifies Linux by field presence, even in a mixed record.
                if value.get("filesystemId").is_some() {
                    return None;
                }
                let bytes = value.get("fileId")?.as_array()?;
                let mut id = [0; 16];
                if bytes.len() != id.len() {
                    return None;
                }
                for (target, raw) in id.iter_mut().zip(bytes) {
                    // JSON numbers like 12.0 are integers in JS too.
                    let number = raw.as_f64()?;
                    if !(0.0..=255.0).contains(&number) || number.fract() != 0.0 {
                        return None;
                    }
                    *target = number as u8;
                }
                ObjectIdentity::Windows(WindowsObject::new(
                    value.get("volumeGuid")?.as_str()?,
                    value.get("volumeSerial")?.as_str()?,
                    id,
                    value.get("creationTime")?.as_str()?,
                    is_directory,
                )?)
            }
        };
        Self::new(value.get("path")?.as_str()?, object)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    id: ReferenceId,
    name: String,
    #[serde(rename = "identity")]
    reference: Reference,
    tag_ids: Vec<TagId>,
}

impl Assignment {
    pub fn id(&self) -> &ReferenceId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn reference(&self) -> &Reference {
        &self.reference
    }

    pub fn tag_ids(&self) -> &[TagId] {
        &self.tag_ids
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditError {
    InvalidName,
    DuplicateName,
    DuplicateId,
    Limit,
    UnknownTag,
    WrongPlatform,
    MissingReferenceId,
    EncodedLimit,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Catalog {
    platform: Platform,
    tags: Vec<Tag>,
    assignments: Vec<Assignment>,
}

impl Catalog {
    pub fn empty(platform: Platform) -> Self {
        Self {
            platform,
            tags: Vec::new(),
            assignments: Vec::new(),
        }
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn assignments(&self) -> &[Assignment] {
        &self.assignments
    }

    fn contains_tag(&self, id: &TagId) -> bool {
        self.tags.iter().any(|tag| tag.id == *id)
    }

    fn contains_name(&self, name: &str) -> bool {
        let key = name.to_lowercase();
        self.tags.iter().any(|tag| tag.name.to_lowercase() == key)
    }

    /// Pure decoder for caller-supplied V1 metadata, with the same
    /// first-record-wins and first-N scan limits as the 1.5 model.
    pub fn decode_v1(platform: Platform, raw: &str) -> Self {
        let mut catalog = Self::empty(platform);
        // Any single UTF-16 unit can account for at most three UTF-8 bytes.
        // Gate both representations before parsing (serde's depth limit remains).
        if raw.len() > 3 * MAX_V1_UNITS || !within_utf16(raw, MAX_V1_UNITS) {
            return catalog;
        }
        let Ok(data) = serde_json::from_str::<Value>(raw) else {
            return catalog;
        };
        let (Some(tags), Some(references)) = (
            data.get("tags").and_then(Value::as_array),
            data.get("assignments").and_then(Value::as_array),
        ) else {
            return catalog;
        };
        if data.get("version").and_then(Value::as_f64) != Some(1.0) {
            return catalog;
        }
        for tag in tags.iter().take(MAX_TAGS) {
            let (Some(id), Some(name)) = (
                tag.get("id").and_then(Value::as_str).and_then(TagId::parse),
                tag.get("name")
                    .and_then(Value::as_str)
                    .and_then(normalized_name),
            ) else {
                continue;
            };
            if catalog.contains_tag(&id) || catalog.contains_name(name) {
                continue;
            }
            catalog.tags.push(Tag {
                id,
                name: name.to_owned(),
            });
        }
        for row in references.iter().take(MAX_REFERENCES) {
            let (Some(id), Some(name), Some(reference), Some(ids)) = (
                row.get("id")
                    .and_then(Value::as_str)
                    .and_then(ReferenceId::parse),
                row.get("name")
                    .and_then(Value::as_str)
                    .filter(|name| valid_text(name, 255)),
                row.get("identity")
                    .and_then(|value| Reference::from_v1(value, platform)),
                row.get("tagIds").and_then(Value::as_array),
            ) else {
                continue;
            };
            if catalog
                .assignments
                .iter()
                .any(|old| old.id == id || old.reference.same_reference(&reference))
            {
                continue;
            }
            let mut tag_ids = Vec::new();
            for raw_id in ids {
                let Some(tag_id) = raw_id.as_str().and_then(TagId::parse) else {
                    continue;
                };
                if catalog.contains_tag(&tag_id) && !tag_ids.contains(&tag_id) {
                    tag_ids.push(tag_id);
                    if tag_ids.len() == MAX_TAGS_PER_REFERENCE {
                        break;
                    }
                }
            }
            if !tag_ids.is_empty() {
                catalog.assignments.push(Assignment {
                    id,
                    name: name.to_owned(),
                    reference,
                    tag_ids,
                });
            }
        }
        if catalog.encode_v1().is_ok() {
            catalog
        } else {
            Self::empty(platform)
        }
    }

    /// Pure V1 encoding; does not save or migrate a profile.
    pub fn encode_v1(&self) -> Result<String, EditError> {
        #[derive(Serialize)]
        struct V1<'a> {
            version: u8,
            tags: &'a [Tag],
            assignments: &'a [Assignment],
        }
        let output = serde_json::to_string(&V1 {
            version: 1,
            tags: &self.tags,
            assignments: &self.assignments,
        })
        .map_err(|_| EditError::EncodedLimit)?;
        if !within_utf16(&output, MAX_V1_UNITS) {
            return Err(EditError::EncodedLimit);
        }
        Ok(output)
    }

    /// ID generation/persistence is outside this pure model.
    pub fn create_tag(&mut self, id: TagId, input: &str) -> Result<(), EditError> {
        let name = normalized_name(input).ok_or(EditError::InvalidName)?;
        if self.contains_tag(&id) {
            return Err(EditError::DuplicateId);
        }
        if self.contains_name(name) {
            return Err(EditError::DuplicateName);
        }
        if self.tags.len() == MAX_TAGS {
            return Err(EditError::Limit);
        }
        self.tags.push(Tag {
            id,
            name: name.to_owned(),
        });
        if let Err(error) = self.encode_v1() {
            self.tags.pop();
            return Err(error);
        }
        Ok(())
    }

    /// Associations change metadata only; matching a retained hint/identity
    /// here must not be mistaken for a checked OS selection.
    pub fn set_tag(
        &mut self,
        reference: &Reference,
        name: &str,
        tag: &TagId,
        assigned: bool,
        new_id: Option<ReferenceId>,
    ) -> Result<bool, EditError> {
        if self.platform != reference.object.platform() {
            return Err(EditError::WrongPlatform);
        }
        if !valid_text(name, 255) {
            return Err(EditError::InvalidName);
        }
        if !self.contains_tag(tag) {
            return Err(EditError::UnknownTag);
        }
        let entry = self
            .assignments
            .iter()
            .position(|row| row.reference.same_reference(reference));
        let tags: &[_] = entry.map_or(&[], |i| &self.assignments[i].tag_ids);
        if tags.contains(tag) == assigned {
            return Ok(false);
        }
        if assigned
            && (tags.len() == MAX_TAGS_PER_REFERENCE
                || entry.is_none() && self.assignments.len() == MAX_REFERENCES)
        {
            return Err(EditError::Limit);
        }
        let mut tags = tags.to_vec();
        if assigned {
            tags.push(tag.clone());
        } else {
            tags.retain(|id| id != tag);
        }
        let id = match entry {
            Some(i) => self.assignments[i].id.clone(),
            None => {
                let id = new_id.ok_or(EditError::MissingReferenceId)?;
                if self.assignments.iter().any(|row| row.id == id) {
                    return Err(EditError::DuplicateId);
                }
                id
            }
        };
        // V1 moves a changed association to the end. Remove+restore exactly
        // on size failure, without making the rejected mutation observable.
        let previous = entry.map(|i| self.assignments.remove(i));
        let appended = !tags.is_empty();
        if appended {
            self.assignments.push(Assignment {
                id,
                name: name.to_owned(),
                reference: reference.clone(),
                tag_ids: tags,
            });
        }
        if let Err(error) = self.encode_v1() {
            if appended {
                self.assignments.pop();
            }
            if let Some((i, row)) = entry.zip(previous) {
                self.assignments.insert(i, row);
            }
            return Err(error);
        }
        Ok(true)
    }

    pub fn delete_tag(&mut self, tag: &TagId) {
        self.tags.retain(|entry| &entry.id != tag);
        self.assignments.retain_mut(|row| {
            row.tag_ids.retain(|id| id != tag);
            !row.tag_ids.is_empty()
        });
    }

    pub fn remove_reference_tag(
        &mut self,
        id: &ReferenceId,
        tag: &TagId,
    ) -> Result<bool, EditError> {
        let Some(row) = self
            .assignments
            .iter()
            .find(|row| &row.id == id && row.tag_ids.contains(tag))
            .cloned()
        else {
            return Ok(false);
        };
        self.set_tag(&row.reference, &row.name, tag, false, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const V1_FIXTURE: &str = r###"{
      "version": 1,
      "tags": [
        {"id":"00000000000000000000000000000001","name":"  Review  ","color":"#13AABB"},
        {"id":"00000000000000000000000000000002","name":"review"},
        {"id":"00000000000000000000000000000001","name":"Duplicate id"},
        {"id":"00000000000000000000000000000003","name":"概念"}
      ],
      "assignments": [
        {"id":"00000000000000000000000000000101","name":"Synthetic notes.txt",
         "identity":{"path":"/fixture/Synthetic notes.txt","filesystemId":"10000000000000000000000000000000","objectId":"00000001:00000002:3478","birth":"1700000000","isDirectory":false},
         "tagIds":["00000000000000000000000000000001","00000000000000000000000000000001","00000000000000000000000000000002","00000000000000000000000000000003"]},
        {"id":"00000000000000000000000000000102","name":"Duplicated the same path and object",
         "identity":{"path":"/fixture/Synthetic notes.txt","filesystemId":"10000000000000000000000000000000","objectId":"00000001:00000002:3478","birth":"1700000000","isDirectory":false},
         "tagIds":["00000000000000000000000000000003"]},
        {"id":"00000000000000000000000000000103","name":"Synthetic directory",
         "identity":{"path":"C:\\Fixture\\Synthetic directory","volumeGuid":"Synthetic Volume","volumeSerial":"101","fileId":[12.0,1,0,0,0,0,0,0,0,0,0,0,0,0,0,9],"creationTime":"-20","isDirectory":true},
         "tagIds":["00000000000000000000000000000003"]}
      ]
    }"###;

    fn tag(index: u32) -> TagId {
        TagId::parse(&format!("{index:032x}")).unwrap()
    }

    fn reference_id(index: u32) -> ReferenceId {
        ReferenceId::parse(&format!("{index:032x}")).unwrap()
    }

    fn linux(hint: &str) -> Reference {
        Reference::new(
            hint,
            ObjectIdentity::Linux(
                LinuxObject::new(
                    "10000000000000000000000000000000",
                    "00000001:00000002:3478",
                    "1700000000",
                    false,
                )
                .unwrap(),
            ),
        )
        .unwrap()
    }

    fn windows(hint: &str, volume: &str, serial: &str) -> Reference {
        Reference::new(
            hint,
            ObjectIdentity::Windows(
                WindowsObject::new(volume, serial, [7; 16], "-20", false).unwrap(),
            ),
        )
        .unwrap()
    }

    #[test]
    fn ids_spelling_and_v1_name_normalization_match_reference_cases() {
        assert_eq!(
            normalized_name("\u{feff}\u{2009} Review \u{3000}"),
            Some("Review")
        );
        assert_eq!(normalized_name("\u{0085}J"), Some("\u{0085}J")); // JS trim isn't Unicode trim()
        assert_eq!(
            normalized_name(" Leading  and  internal  "),
            Some("Leading  and  internal")
        );
        assert!(normalized_name("space\ninside").is_none());
        assert!(normalized_name("\u{feff}  ").is_none());
        assert_eq!(
            normalized_name(&"🌙".repeat(16))
                .unwrap()
                .encode_utf16()
                .count(),
            32
        );
        assert!(normalized_name(&"🌙".repeat(17)).is_none());
        assert!(TagId::parse(&"a".repeat(32)).is_some());
        assert!(TagId::parse(&"A".repeat(32)).is_none());
        assert!(ReferenceId::parse(&"0".repeat(31)).is_none());
        let mut catalog = Catalog::empty(Platform::Linux);
        catalog.create_tag(tag(1), "ΟΣ").unwrap();
        assert_eq!(
            catalog.create_tag(tag(2), "ος"),
            Err(EditError::DuplicateName)
        );
        assert_eq!(
            catalog.create_tag(tag(1), "Different"),
            Err(EditError::DuplicateId)
        );
        catalog.create_tag(tag(2), "é").unwrap();
        catalog.create_tag(tag(3), "e\u{0301}").unwrap(); // no NFC folding
        assert_eq!(catalog.tags()[0].name(), "ΟΣ");
    }

    #[test]
    fn detached_object_matching_is_platform_specific_and_does_not_canonicalize_hints() {
        let a = linux("/fixture/one");
        let alias = linux("/fixture/a/../one");
        assert!(a.object().same_object(alias.object()));
        assert!(!a.same_reference(&alias));
        assert_eq!(alias.display_hint(), "/fixture/a/../one");
        assert!(LinuxObject::new(&"0".repeat(32), "00000001:00000002:34", "1", false).is_none());
        assert!(LinuxObject::new(&"a".repeat(32), "00000001:00000002:3", "1", false).is_none());
        assert!(LinuxObject::new(&"a".repeat(32), "00000001:00000002:34", "0", false).is_none());
        assert!(WindowsObject::new("Volume", "1", [0; 16], "0", false).is_none());
        assert!(WindowsObject::new("Volume", "1", [7; 16], "-01", false).is_some());
        let w = windows(r"\\?\C:\Fixture\same.txt", "Volume", "01");
        let guid_case = windows(r"\\?\C:\Fixture\same.txt", "vOLUME", "01");
        let path_case = windows(r"\\?\c:\Fixture\same.txt", "Volume", "01");
        assert!(w.same_reference(&guid_case));
        assert!(w.object().same_object(path_case.object()));
        assert!(!w.same_reference(&path_case));
        assert!(
            !w.object()
                .same_object(windows(r"C:\Fixture\same.txt", "Volume", "1").object())
        );
        assert!(!a.object().same_object(w.object()));
        assert!(Reference::new(r"\\Server\Share\x", w.object().clone()).is_none());
    }

    #[test]
    fn exact_v1_fixture_keeps_ids_first_records_and_separate_platforms() {
        let linux = Catalog::decode_v1(Platform::Linux, V1_FIXTURE);
        let windows = Catalog::decode_v1(Platform::Windows, V1_FIXTURE);
        for catalog in [&linux, &windows] {
            assert_eq!(
                catalog.tags().iter().map(Tag::name).collect::<Vec<_>>(),
                ["Review", "概念"]
            );
            assert_eq!(catalog.tags()[0].id(), &tag(1));
            assert_eq!(catalog.tags()[1].id(), &tag(3));
        }
        assert_eq!(linux.assignments().len(), 1);
        assert_eq!(linux.assignments()[0].id(), &reference_id(0x101));
        assert_eq!(linux.assignments()[0].tag_ids(), &[tag(1), tag(3)]);
        assert_eq!(windows.assignments().len(), 1);
        assert_eq!(windows.assignments()[0].id(), &reference_id(0x103));
        assert_eq!(windows.assignments()[0].tag_ids(), &[tag(3)]);
        assert!(windows.assignments()[0].reference().object().is_directory());
        assert_eq!(
            Catalog::decode_v1(Platform::Linux, &linux.encode_v1().unwrap()),
            linux
        );
        assert_eq!(
            Catalog::decode_v1(Platform::Windows, &windows.encode_v1().unwrap()),
            windows
        );
        assert!(!linux.encode_v1().unwrap().contains("color"));
        assert_eq!(
            Catalog::decode_v1(Platform::Linux, "{"),
            Catalog::empty(Platform::Linux)
        );
        assert_eq!(
            Catalog::decode_v1(
                Platform::Linux,
                &V1_FIXTURE.replace("\"version\": 1", "\"version\": 2")
            ),
            Catalog::empty(Platform::Linux)
        );
    }

    #[test]
    fn mutations_preserve_reference_id_and_apply_additive_limits_without_partial_changes() {
        let mut catalog = Catalog::empty(Platform::Linux);
        for i in 1..=MAX_TAGS as u32 {
            catalog.create_tag(tag(i), &format!("Tag {i}")).unwrap();
        }
        assert_eq!(catalog.create_tag(tag(100), "extra"), Err(EditError::Limit));
        let first = linux("/fixture/same.txt");
        let second = linux("/fixture/separate hint.txt");
        assert_eq!(
            catalog.set_tag(&first, "First", &tag(1), true, None),
            Err(EditError::MissingReferenceId)
        );
        assert!(
            catalog
                .set_tag(&first, "First", &tag(1), true, Some(reference_id(100)))
                .unwrap()
        );
        assert!(
            !catalog
                .set_tag(
                    &first,
                    "Do not change unchanged membership",
                    &tag(1),
                    true,
                    None
                )
                .unwrap()
        );
        assert_eq!(catalog.assignments()[0].name(), "First");
        assert_eq!(
            catalog.set_tag(&second, "Second", &tag(1), true, Some(reference_id(100))),
            Err(EditError::DuplicateId)
        );
        assert!(
            catalog
                .set_tag(&second, "Second", &tag(1), true, Some(reference_id(200)))
                .unwrap()
        );
        for i in 2..=MAX_TAGS_PER_REFERENCE as u32 {
            assert!(
                catalog
                    .set_tag(&first, "First", &tag(i), true, None)
                    .unwrap()
            );
        }
        assert_eq!(catalog.assignments()[1].id(), &reference_id(100));
        assert_eq!(catalog.assignments()[0].id(), &reference_id(200));
        let before = catalog.clone();
        assert_eq!(
            catalog.set_tag(&first, "First", &tag(40), true, None),
            Err(EditError::Limit)
        );
        assert_eq!(catalog, before);
        assert!(
            catalog
                .remove_reference_tag(&reference_id(100), &tag(1))
                .unwrap()
        );
        assert!(
            !catalog
                .remove_reference_tag(&reference_id(100), &tag(1))
                .unwrap()
        );
        assert_eq!(catalog.assignments()[1].tag_ids().len(), 11);
        catalog.delete_tag(&tag(1));
        assert_eq!(catalog.assignments().len(), 1);
        assert_eq!(catalog.assignments()[0].id(), &reference_id(100));
        assert_eq!(
            catalog.set_tag(
                &windows(r"C:\a", "Volume", "1"),
                "a",
                &tag(2),
                true,
                Some(reference_id(201))
            ),
            Err(EditError::WrongPlatform)
        );
    }

    #[test]
    fn decoder_scans_only_first_n_and_keeps_at_most_twelve_known_tags() {
        let mut tags = vec![json!(null)];
        tags.extend((1..=MAX_TAGS as u32).map(|i| json!({"id":tag(i),"name":format!("Tag {i}")})));
        let mut refs = (0..MAX_REFERENCES as u32).map(|i| json!({
            "id":reference_id(i), "name":"Ref", "identity":linux(&format!("/synthetic/{i}")),
            "tagIds":(1..=20).map(tag).collect::<Vec<_>>()
        })).collect::<Vec<_>>();
        let last = refs.pop().unwrap();
        refs.insert(0, json!(null));
        refs.push(last);
        let parsed = Catalog::decode_v1(
            Platform::Linux,
            &json!({"version":1,"tags":tags,"assignments":refs}).to_string(),
        );
        assert_eq!(parsed.tags().len(), MAX_TAGS - 1);
        assert!(!parsed.contains_tag(&tag(MAX_TAGS as u32)));
        assert_eq!(parsed.assignments().len(), MAX_REFERENCES - 1);
        assert!(
            parsed
                .assignments()
                .iter()
                .all(|row| row.tag_ids().len() == MAX_TAGS_PER_REFERENCE)
        );
        let mut at_cap = parsed;
        at_cap
            .set_tag(
                &linux("/synthetic/new"),
                "Last",
                &tag(1),
                true,
                Some(reference_id(2000)),
            )
            .unwrap();
        assert_eq!(at_cap.assignments().len(), MAX_REFERENCES);
        assert_eq!(
            at_cap.set_tag(
                &linux("/synthetic/overflow"),
                "Overflow",
                &tag(1),
                true,
                Some(reference_id(2001))
            ),
            Err(EditError::Limit)
        );
    }

    #[test]
    fn wire_budget_is_utf16_and_additions_fail_atomically_when_full() {
        let large_valid = V1_FIXTURE.replace(
            "\"version\": 1",
            &format!("\"pad\":\"{}\",\"version\": 1", "é".repeat(600_000)),
        );
        assert!(large_valid.len() > MAX_V1_UNITS);
        assert_eq!(
            Catalog::decode_v1(Platform::Linux, &large_valid)
                .tags()
                .len(),
            2
        );
        let too_large = format!("{V1_FIXTURE}{}", " ".repeat(MAX_V1_UNITS));
        assert!(
            Catalog::decode_v1(Platform::Linux, &too_large)
                .tags()
                .is_empty()
        );

        let row = |i| Assignment {
            id: reference_id(i),
            name: "item".into(),
            reference: linux(&format!("/{i:04}{}", "x".repeat(4091))),
            tag_ids: vec![tag(1)],
        };
        let mut catalog = Catalog::empty(Platform::Linux);
        catalog.create_tag(tag(1), "Primary").unwrap();
        let mut size = catalog.encode_v1().unwrap().len();
        for i in 0..MAX_REFERENCES as u32 {
            let add = serde_json::to_string(&row(i)).unwrap().len() + usize::from(i != 0);
            if size + add > MAX_V1_UNITS {
                break;
            }
            size += add;
            catalog.assignments.push(row(i));
        }
        assert_eq!(catalog.encode_v1().unwrap().len(), size);
        assert!(catalog.assignments().len() < MAX_REFERENCES);
        let before = catalog.clone();
        let extra = row(9999);
        assert_eq!(
            catalog.set_tag(
                extra.reference(),
                extra.name(),
                &tag(1),
                true,
                Some(extra.id().clone())
            ),
            Err(EditError::EncodedLimit)
        );
        assert_eq!(catalog, before);
    }
}
