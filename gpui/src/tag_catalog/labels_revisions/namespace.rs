//! Pure raw names for a prospective label store in the native profile.
//! Input must come from a complete, independently bounded name scan. "Named"
//! makes no claims about file type, bytes, ownership, or enrollment.
use super::{Error, Slot, SlotNames};

const PREFIX: &str = "tag-labels-v1-";
const LOCK_SUFFIX: &str = "commit.lock";

pub(crate) fn lock_leaf() -> String {
    [PREFIX, LOCK_SUFFIX].concat()
}

pub(crate) fn revision_leaf(slot: Slot) -> String {
    [PREFIX, &slot.filename()].concat()
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Roster {
    NoReservedNames,
    LockNamed(Vec<Slot>),
}

#[derive(Default)]
pub(crate) struct NamespacedNames(SlotNames);

impl NamespacedNames {
    pub(crate) fn add(&mut self, leaf: &[u8]) -> Result<(), Error> {
        if self.0.invalid {
            return Err(Error::InvalidChain);
        }
        if let Some(suffix) = leaf.strip_prefix(PREFIX.as_bytes()) {
            self.0.add(suffix)
        } else if leaf
            .get(..PREFIX.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(PREFIX.as_bytes()))
        {
            // An alternate ASCII case could alias a fixed name on a
            // case-folded directory. Reject rather than ignore or normalize it.
            self.0.invalid = true;
            Err(Error::UnexpectedEntry)
        } else {
            // Unrelated profile siblings are not inputs to SlotNames.
            Ok(())
        }
    }

    pub(crate) fn finish(self) -> Result<Roster, Error> {
        let lock_named = self.0.lock_seen;
        let slots = self.0.finish()?;
        Ok(if lock_named {
            Roster::LockNamed(slots)
        } else {
            Roster::NoReservedNames
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::labels_revisions::MAX_REVISIONS;

    #[test]
    fn exactly_the_reserved_prefix_is_examined_and_named_empty_is_distinct() {
        let mut names = NamespacedNames::default();
        for sibling in [
            b"appearance.json".as_slice(),
            b"sidebar.lock",
            b"tag-labels",
            b"tag-labels-v1",
            b"tag-labels-v2-commit.lock",
            b"x-tag-labels-v1-00000001.json",
            b"notes-\xff",
        ] {
            names.add(sibling).unwrap();
        }
        assert_eq!(names.finish(), Ok(Roster::NoReservedNames));

        let mut names = NamespacedNames::default();
        assert_eq!(lock_leaf(), "tag-labels-v1-commit.lock");
        names.add(lock_leaf().as_bytes()).unwrap();
        names.add(b"commit.lock").unwrap();
        assert_eq!(names.finish(), Ok(Roster::LockNamed(Vec::new())));
    }

    #[test]
    fn returns_contiguous_typed_slots_and_exact_names_without_listing_order() {
        let mut names = NamespacedNames::default();
        for raw in [
            b"tag-labels-v1-00000002.json".as_slice(),
            b"00000050.json",
            b"tag-labels-v1-commit.lock",
            b"tag-labels-v1-00000001.json",
        ] {
            names.add(raw).unwrap();
        }
        let Roster::LockNamed(slots) = names.finish().unwrap() else {
            panic!()
        };
        let names = slots.into_iter().map(revision_leaf).collect::<Vec<_>>();
        assert_eq!(
            names,
            ["tag-labels-v1-00000001.json", "tag-labels-v1-00000002.json"]
        );
    }

    #[test]
    fn malformed_reserved_bytes_and_case_aliases_poison_the_listing() {
        for invalid in [
            b"tag-labels-v1-".as_slice(),
            b"tag-labels-v1-commIt.lock",
            b"Tag-Labels-v1-commit.lock",
            b"TAG-LABELS-V1-00000001.json",
            b"tag-labels-v1-00000001.JSON",
            b"tag-labels-v1-0000001.json",
            b"tag-labels-v1-00000001.json.bak",
            b"tag-labels-v1-\xff",
        ] {
            let mut names = NamespacedNames::default();
            assert_eq!(names.add(invalid), Err(Error::UnexpectedEntry));
            assert_eq!(names.add(b"appearance.json"), Err(Error::InvalidChain));
            assert_eq!(names.finish(), Err(Error::InvalidChain));
        }
    }

    #[test]
    fn rejects_missing_lock_gaps_dupes_and_out_of_range_leafs() {
        let lock = lock_leaf();
        let first = revision_leaf(Slot(1));
        let mut names = NamespacedNames::default();
        names.add(first.as_bytes()).unwrap();
        assert_eq!(names.finish(), Err(Error::MissingLock));

        let mut names = NamespacedNames::default();
        names.add(lock.as_bytes()).unwrap();
        assert_eq!(names.add(lock.as_bytes()), Err(Error::UnexpectedEntry));
        assert_eq!(names.finish(), Err(Error::InvalidChain));

        let mut gap = NamespacedNames::default();
        gap.add(lock.as_bytes()).unwrap();
        gap.add(revision_leaf(Slot(2)).as_bytes()).unwrap();
        assert_eq!(gap.finish(), Err(Error::WrongSlot));

        let mut duplicate = NamespacedNames::default();
        duplicate.add(lock.as_bytes()).unwrap();
        duplicate.add(first.as_bytes()).unwrap();
        duplicate.add(first.as_bytes()).unwrap();
        assert_eq!(duplicate.finish(), Err(Error::WrongSlot));

        for slot in [0, MAX_REVISIONS + 1] {
            let mut names = NamespacedNames::default();
            assert_eq!(
                names.add(revision_leaf(Slot(slot)).as_bytes()),
                Err(Error::WrongSlot)
            );
            assert_eq!(names.finish(), Err(Error::InvalidChain));
        }
    }

    #[test]
    fn caps_retained_reserved_slots_without_counting_unrelated_siblings() {
        let mut names = NamespacedNames::default();
        names.add(lock_leaf().as_bytes()).unwrap();
        for slot in 1..=MAX_REVISIONS {
            names.add(b"ordinary.json").unwrap();
            names.add(revision_leaf(Slot(slot)).as_bytes()).unwrap();
        }
        let Roster::LockNamed(slots) = names.finish().unwrap() else {
            panic!()
        };
        assert_eq!(slots.len(), MAX_REVISIONS as usize);

        let mut too_many = NamespacedNames::default();
        for slot in 1..=MAX_REVISIONS {
            too_many.add(revision_leaf(Slot(slot)).as_bytes()).unwrap();
        }
        assert_eq!(
            too_many.add(revision_leaf(Slot(1)).as_bytes()),
            Err(Error::Capacity)
        );
        assert_eq!(too_many.finish(), Err(Error::InvalidChain));
    }
}
