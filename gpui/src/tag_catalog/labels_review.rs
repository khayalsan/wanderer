//! A native label review proposes data only. An edit's identity/order/canonical
//! values are explicit; a review never grants a save or filesystem authority.
use super::{
    TagId,
    labels_profile::{Error as LabelsError, Labels},
    normalized_name,
};

// Bound raw submitted text separately from the stored 32 UTF-16 units.
const MAX_INPUT_BYTES: usize = 4 * 1024;

pub enum Draft {
    Create { id: TagId, input: String },
    Delete { id: TagId },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidInput,
    MissingLabel,
    InvalidProposal(LabelsError),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Action {
    Create,
    Delete,
}

/// Inert, non-cloneable data for one review surface. A caller still has to
/// bind its own live review generation and exact checked storage receipt.
pub struct Review {
    action: Action,
    id: TagId,
    label: String,
    before: Labels,
    after: Labels,
}

impl Review {
    pub fn action(&self) -> Action {
        self.action
    }

    pub fn id(&self) -> &TagId {
        &self.id
    }

    /// The literal canonical label, not markup or display-escaped text.
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn compares_to(&self, current: &Labels) -> bool {
        &self.before == current
    }

    pub fn into_proposal(self) -> Labels {
        self.after
    }
}

pub fn review(current: &Labels, draft: Draft) -> Result<Review, Error> {
    let mut rows = current
        .labels()
        .iter()
        .map(|label| (label.id().clone(), label.name().to_owned()))
        .collect::<Vec<_>>();
    let (action, id, label) = match draft {
        Draft::Create { id, input } => {
            // Trim 1.5 whitespace, but never silently accept control-bearing
            // pasted input or a valid-looking prefix from such a submission.
            if input.len() > MAX_INPUT_BYTES || input.chars().any(char::is_control) {
                return Err(Error::InvalidInput);
            }
            let label = normalized_name(&input)
                .ok_or(Error::InvalidInput)?
                .to_owned();
            rows.push((id.clone(), label.clone()));
            (Action::Create, id, label)
        }
        Draft::Delete { id } => {
            let index = rows
                .iter()
                .position(|(existing, _)| existing == &id)
                .ok_or(Error::MissingLabel)?;
            let (_, label) = rows.remove(index);
            (Action::Delete, id, label)
        }
    };
    let after = Labels::from_labels(rows).map_err(Error::InvalidProposal)?;
    Ok(Review {
        action,
        id,
        label,
        before: current.clone(),
        after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::MAX_TAGS;

    fn id(n: usize) -> TagId {
        TagId::parse(&format!("{n:032x}")).unwrap()
    }

    fn create(n: usize, input: &str) -> Draft {
        Draft::Create {
            id: id(n),
            input: input.into(),
        }
    }

    #[test]
    fn create_shows_canonical_inert_spelling_and_preserves_existing_order() {
        let current =
            Labels::from_labels(vec![(id(4), "Earlier".into()), (id(2), "Prior".into())]).unwrap();
        let draft = review(&current, create(3, "  a / b  ")).unwrap();
        assert!(draft.action() == Action::Create);
        assert_eq!(draft.id(), &id(3));
        assert_eq!(draft.label(), "a / b");
        assert!(draft.compares_to(&current));
        let after = draft.into_proposal();
        assert_eq!(current.labels().len(), 2);
        assert_eq!(
            after
                .labels()
                .iter()
                .map(|label| label.name())
                .collect::<Vec<_>>(),
            ["Earlier", "Prior", "a / b"]
        );
    }

    #[test]
    fn delete_uses_stable_id_and_cannot_retarget_a_same_name_replacement() {
        let current =
            Labels::from_labels(vec![(id(1), "Work".into()), (id(2), "Archive".into())]).unwrap();
        let edit = review(&current, Draft::Delete { id: id(1) }).unwrap();
        assert!(edit.action() == Action::Delete);
        assert_eq!(edit.label(), "Work");
        let replacement =
            Labels::from_labels(vec![(id(17), "Work".into()), (id(2), "Archive".into())]).unwrap();
        assert!(!edit.compares_to(&replacement));
        assert_eq!(
            review(&replacement, Draft::Delete { id: id(1) }).err(),
            Some(Error::MissingLabel)
        );
        assert_eq!(current.labels().len(), 2);
        let after = edit.into_proposal();
        assert_eq!(after.labels().len(), 1);
        assert_eq!(after.labels()[0].id(), &id(2));
    }

    #[test]
    fn input_cap_and_duplicate_checks_do_not_generate_partial_proposals() {
        let labels = Labels::from_labels(vec![(id(3), "Élan".into())]).unwrap();
        for input in ["\nlabel", "label\r", "la\tbel", "\0", "   "] {
            assert_eq!(
                review(&labels, create(5, input)).err(),
                Some(Error::InvalidInput)
            );
        }
        assert_eq!(
            review(
                &labels,
                create(5, &format!("{}Good", " ".repeat(MAX_INPUT_BYTES)))
            )
            .err(),
            Some(Error::InvalidInput)
        );
        assert!(review(&labels, create(5, &"🧭".repeat(16))).is_ok());
        assert_eq!(
            review(&labels, create(5, &"🧭".repeat(17))).err(),
            Some(Error::InvalidInput)
        );
        assert_eq!(
            review(&labels, create(5, "éLAN")).err(),
            Some(Error::InvalidProposal(LabelsError::DuplicateName))
        );
        assert_eq!(
            review(&labels, create(3, "Other")).err(),
            Some(Error::InvalidProposal(LabelsError::DuplicateId))
        );
        let full = Labels::from_labels(
            (0..MAX_TAGS)
                .map(|n| (id(n), format!("Label {n}")))
                .collect(),
        )
        .unwrap();
        assert_eq!(
            review(&full, create(MAX_TAGS, "Extra")).err(),
            Some(Error::InvalidProposal(LabelsError::TooManyLabels))
        );
        assert_eq!(full.labels().len(), MAX_TAGS);
    }
}
