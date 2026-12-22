//! Linux Settings boundary for the fixed native label ledger. A detached
//! list is display data; only an explicit, move-only review can write.
use super::{
    Tag, TagId,
    labels_profile::{Error as LabelsError, Labels},
    labels_review::{self, Draft},
    labels_revisions::{
        Error as FormatError, Head,
        linux::{
            ReadError,
            append::{self, AppendError, PendingAppend, Publication},
            namespaced_scan::{
                ScanError,
                enrollment::{self, Enrollment, EnrollmentError, PreparedEnrollment},
                snapshot::{self, ProfileSnapshot, SnapshotError},
            },
            private_child::{self, CreateError, CreateReview, Created, Status},
        },
    },
};

pub struct Roster(Vec<Tag>);

impl Roster {
    pub fn labels(&self) -> &[Tag] {
        &self.0
    }

    fn from_labels(labels: &Labels) -> Self {
        Self(labels.labels().to_vec())
    }
}

pub enum Current {
    NeedsPrivateFolder,
    NeedsEnrollment,
    Ready(Roster),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    ProfileUnavailable,
    NeedsSetup,
    Busy,
    Changed,
    Expired,
    InvalidStore,
    LabelLimit,
    StoreLimit,
    InvalidLabel,
    DuplicateLabel,
    RandomnessUnavailable,
    PublicationUnavailable,
}

impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::ProfileUnavailable => {
                "Tag labels could not open an eligible local Wanderer profile."
            }
            Self::NeedsSetup => "Set up Tag labels before adding a label.",
            Self::Busy => "Tag labels are busy. Open them again to check the current list.",
            Self::Changed => {
                "Tag labels changed. Check the current list before making a new review."
            }
            Self::Expired => "This review expired. Open a new review before confirming.",
            Self::InvalidStore => "The saved Tag labels could not be verified.",
            Self::LabelLimit => "The Tag labels limit has been reached.",
            Self::StoreLimit => "The Tag labels store has reached its capacity.",
            Self::InvalidLabel => "Enter a valid tag label.",
            Self::DuplicateLabel => "A tag with that label already exists.",
            Self::RandomnessUnavailable => "A new tag identifier could not be created.",
            Self::PublicationUnavailable => "This local profile could not save the Tag labels.",
        }
    }
}

fn roster(snapshot: ProfileSnapshot) -> Option<Roster> {
    match snapshot {
        ProfileSnapshot::Uninitialized => None,
        ProfileSnapshot::Empty => Some(Roster(Vec::new())),
        ProfileSnapshot::Revision(record) => Some(Roster::from_labels(record.labels())),
    }
}

/// Read only the fixed private child of the currently configured native
/// profile. Never open item references or fall back to another tag format.
pub fn read() -> Result<Current, Error> {
    match private_child::status_current().map_err(read_error)? {
        Status::ProfileUnavailable => Err(Error::ProfileUnavailable),
        Status::Absent => Ok(Current::NeedsPrivateFolder),
        Status::Empty => Ok(Current::NeedsEnrollment),
        Status::Occupied => {
            let found = snapshot::read_private_child_current().map_err(snapshot_error)?;
            roster(found).map(Current::Ready).ok_or(Error::Changed)
        }
    }
}

pub struct FolderReview(CreateReview);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FolderCommit {
    PrivateFolderReady,
    NeedsVerification,
}

pub fn review_private_folder() -> Result<FolderReview, Error> {
    private_child::review_create_current()
        .map(FolderReview)
        .map_err(folder_error)
}

impl FolderReview {
    pub fn confirm(self) -> Result<FolderCommit, Error> {
        match self.0.create().map_err(folder_error)? {
            Created::PrivateEmptyChild => Ok(FolderCommit::PrivateFolderReady),
            Created::MayHaveCreated => Ok(FolderCommit::NeedsVerification),
        }
    }
}

fn folder_error(error: CreateError) -> Error {
    match error {
        CreateError::ProfileUnavailable => Error::ProfileUnavailable,
        CreateError::Changed | CreateError::Occupied => Error::Changed,
        CreateError::Refused => Error::PublicationUnavailable,
    }
}

pub struct SetupReview(PreparedEnrollment);

pub enum SetupCommit {
    /// The fixed lock was installed and verified; read again before editing.
    Initialized,
    NeedsVerification(SetupVerification),
}

pub struct SetupVerification {
    _private: (),
}

pub fn review_setup() -> Result<SetupReview, Error> {
    enrollment::prepare_private_child_current()
        .map(SetupReview)
        .map_err(enrollment_error)
}

impl SetupReview {
    pub fn confirm(self) -> Result<SetupCommit, Error> {
        match self.0.publish().map_err(enrollment_error)? {
            Enrollment::Initialized => Ok(SetupCommit::Initialized),
            Enrollment::MayHaveInitialized => {
                Ok(SetupCommit::NeedsVerification(SetupVerification {
                    _private: (),
                }))
            }
        }
    }
}

impl SetupVerification {
    /// Explicitly re-read. A positive result means the current store is
    /// readable and enrolled, not that the earlier operation enrolled it.
    pub fn verify(&self) -> Result<Option<Roster>, Error> {
        snapshot::read_private_child_current()
            .map(roster)
            .map_err(snapshot_error)
    }
}

pub struct AddReview {
    label: Tag,
    reviewed_roster: Roster,
    proposed: Labels,
    pending: PendingAppend,
}

pub enum AddCommit {
    Added(Roster),
    NeedsVerification(AddVerification),
}

pub struct AddVerification {
    head: Head,
    label: Tag,
    proposed: Labels,
}

/// Bind to the exact checked history at review time, independently of any
/// displayed roster. Cancel by dropping the preview; no disk write has begun.
pub fn review_add(input: String) -> Result<AddReview, Error> {
    let expected = append::expect_private_child_current().map_err(append_error)?;
    let empty = Labels::default();
    let before = expected
        .reviewed_head()
        .map_or(&empty, |record| record.labels());
    let reviewed_roster = Roster::from_labels(before);
    // This OS-random identifier draws its own bytes, separately from the
    // revision token allocated by Expected::prepare.
    let id = TagId::parse(&append::fresh_identifier().map_err(append_error)?)
        .ok_or(Error::RandomnessUnavailable)?;
    let preview =
        labels_review::review(before, Draft::Create { id, input }).map_err(review_error)?;
    let label = Tag {
        id: preview.id().clone(),
        name: preview.label().to_owned(),
    };
    let proposed = preview.into_proposal();
    let pending = expected.prepare(proposed.clone()).map_err(append_error)?;
    Ok(AddReview {
        label,
        reviewed_roster,
        proposed,
        pending,
    })
}

impl AddReview {
    /// Render this fresh roster with the canonical label in the confirmation;
    /// it replaces any earlier detached display, which the review did not trust.
    pub fn reviewed_roster(&self) -> &Roster {
        &self.reviewed_roster
    }

    pub fn label(&self) -> &str {
        self.label.name()
    }

    pub fn confirm(self) -> Result<AddCommit, Error> {
        match self.pending.publish().map_err(append_error)? {
            Publication::Appended(_) => Ok(AddCommit::Added(Roster::from_labels(&self.proposed))),
            Publication::PublishedNeedsVerification(head) => {
                Ok(AddCommit::NeedsVerification(AddVerification {
                    head,
                    label: self.label,
                    proposed: self.proposed,
                }))
            }
        }
    }
}

impl AddVerification {
    /// Explicit read only. A different head, including a later valid revision,
    /// does not prove this publication. None does not mean it failed; do not
    /// retry, roll back, or silently rebase the previous attempt.
    pub fn verify(&self) -> Result<Option<Roster>, Error> {
        let found = snapshot::read_private_child_current().map_err(snapshot_error)?;
        Ok(self.confirmed_roster(found))
    }

    fn confirmed_roster(&self, found: ProfileSnapshot) -> Option<Roster> {
        let ProfileSnapshot::Revision(record) = found else {
            return None;
        };
        let labels = record.labels();
        (record.head() == &self.head
            && labels == &self.proposed
            && labels.labels().contains(&self.label))
        .then(|| Roster::from_labels(labels))
    }
}

fn review_error(error: labels_review::Error) -> Error {
    match error {
        labels_review::Error::InvalidInput => Error::InvalidLabel,
        labels_review::Error::InvalidProposal(LabelsError::DuplicateName) => Error::DuplicateLabel,
        labels_review::Error::InvalidProposal(LabelsError::TooManyLabels) => Error::LabelLimit,
        labels_review::Error::InvalidProposal(LabelsError::DuplicateId) => {
            Error::RandomnessUnavailable
        }
        _ => Error::InvalidStore,
    }
}

fn read_error(error: ReadError) -> Error {
    match error {
        ReadError::Refused => Error::InvalidStore,
        ReadError::Changed => Error::Changed,
        ReadError::Busy => Error::Busy,
        ReadError::Malformed(FormatError::Capacity) => Error::StoreLimit,
        ReadError::Malformed(_) => Error::InvalidStore,
    }
}

fn scan_error(error: ScanError) -> Error {
    match error {
        ScanError::Unavailable => Error::ProfileUnavailable,
        ScanError::Changed => Error::Changed,
        ScanError::ScanCapacity => Error::StoreLimit,
        ScanError::Reserved(_) => Error::InvalidStore,
    }
}

fn snapshot_error(error: SnapshotError) -> Error {
    match error {
        SnapshotError::Names(error) => scan_error(error),
        SnapshotError::File(error) => read_error(error),
    }
}

fn append_error(error: AppendError) -> Error {
    match error {
        AppendError::Read(error) => read_error(error),
        AppendError::Namespaced(error) => snapshot_error(error),
        AppendError::MissingStore => Error::NeedsSetup,
        AppendError::Expired => Error::Expired,
        AppendError::Occupied => Error::Changed,
        AppendError::TokenUnavailable => Error::RandomnessUnavailable,
        AppendError::StageUnavailable | AppendError::LinkRefused => Error::PublicationUnavailable,
    }
}

fn enrollment_error(error: EnrollmentError) -> Error {
    match error {
        EnrollmentError::Scan(error) => scan_error(error),
        EnrollmentError::Expired => Error::Expired,
        EnrollmentError::Occupied => Error::Changed,
        EnrollmentError::StageUnavailable | EnrollmentError::LinkRefused => {
            Error::PublicationUnavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag_catalog::labels_revisions::{Record, Token};

    fn id(value: u8) -> TagId {
        TagId::parse(&format!("{value:032x}")).unwrap()
    }

    fn token(value: u8) -> Token {
        Token::parse(&format!("{value:032x}")).unwrap()
    }

    fn labels(prior: u8, created: u8) -> Labels {
        Labels::from_labels(vec![
            (id(prior), "Prior".into()),
            (id(created), "New".into()),
        ])
        .unwrap()
    }

    #[test]
    fn uncertain_add_resolves_only_to_exact_head_and_ordered_roster() {
        let attempted = labels(1, 2);
        let exact = Record::next(None, token(3), attempted.clone()).unwrap();
        let later = Record::next(Some(exact.head()), token(4), attempted.clone()).unwrap();
        let same_text_wrong_id = Record::next(None, token(3), labels(1, 5)).unwrap();
        let unchanged_new_label_wrong_prior = Record::next(None, token(3), labels(6, 2)).unwrap();
        let expected = AddVerification {
            head: exact.head().clone(),
            label: attempted.labels()[1].clone(),
            proposed: attempted.clone(),
        };
        assert!(expected.confirmed_roster(ProfileSnapshot::Empty).is_none());
        for observed in [later, same_text_wrong_id, unchanged_new_label_wrong_prior] {
            assert!(
                expected
                    .confirmed_roster(ProfileSnapshot::Revision(observed))
                    .is_none()
            );
        }
        let observed = expected
            .confirmed_roster(ProfileSnapshot::Revision(exact))
            .unwrap();
        assert!(observed.labels() == attempted.labels());
    }
}
