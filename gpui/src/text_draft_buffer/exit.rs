//! Pure close policy for a bounded text draft. No UI, file, or save action.
use super::TextDraft;
use std::sync::Arc;

#[derive(Clone)]
pub struct DraftVersion {
    epoch: u64,
    generation: Arc<()>,
}

impl DraftVersion {
    /// Supply the unique lifetime of the owning editor, not a tab or path ID.
    pub fn capture(epoch: u64, draft: &TextDraft) -> Self {
        Self {
            epoch,
            generation: draft.generation.clone(),
        }
    }

    fn same(&self, other: &Self) -> bool {
        self.epoch == other.epoch && Arc::ptr_eq(&self.generation, &other.generation)
    }
}

#[derive(Clone)]
pub enum CopyStatus {
    Idle,
    Saving,
    /// Use the version issued at submission by the matching worker. Never
    /// manufacture a version from the draft at the time completion arrives.
    Verified(DraftVersion),
    Uncertain,
}

pub struct ExitFacts {
    version: DraftVersion,
    dirty: bool,
    copy: CopyStatus,
}

impl ExitFacts {
    pub fn capture(epoch: u64, draft: &TextDraft, copy: CopyStatus) -> Self {
        Self {
            version: DraftVersion::capture(epoch, draft),
            dirty: draft.dirty(),
            copy,
        }
    }

    fn reason(&self) -> Option<Reason> {
        if matches!(self.copy, CopyStatus::Uncertain) {
            return Some(Reason::CopyMayExist);
        }
        let current_copy = matches!(&self.copy, CopyStatus::Verified(v) if v.same(&self.version));
        (self.dirty && !current_copy).then_some(Reason::UnsavedRevision)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloseIntent {
    Modal,
    Window,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    UnsavedRevision,
    CopyMayExist,
}

#[derive(Clone)]
pub struct ExitConfirm(Arc<Pending>);

struct Pending {
    version: DraftVersion,
    intent: CloseIntent,
    reason: Reason,
}

impl ExitConfirm {
    pub fn intent(&self) -> CloseIntent {
        self.0.intent
    }

    pub fn reason(&self) -> Reason {
        self.0.reason
    }
}

pub enum Decision {
    CloseNow(CloseIntent),
    Ask(ExitConfirm),
    WaitForSave,
}

#[derive(Default)]
pub struct ExitGate {
    pending: Option<ExitConfirm>,
}

impl ExitGate {
    /// The first confirmation owns its intent. A later close request may
    /// not silently turn a modal confirmation into a window close.
    pub fn request(&mut self, intent: CloseIntent, facts: &ExitFacts) -> Decision {
        if matches!(facts.copy, CopyStatus::Saving) {
            return Decision::WaitForSave;
        }
        let Some(reason) = facts.reason() else {
            self.pending = None;
            return Decision::CloseNow(intent);
        };
        if let Some(pending) = &self.pending
            && pending.0.version.same(&facts.version)
            && pending.0.reason == reason
        {
            return Decision::Ask(pending.clone());
        }
        let confirm = ExitConfirm(Arc::new(Pending {
            version: facts.version.clone(),
            intent,
            reason,
        }));
        self.pending = Some(confirm.clone());
        Decision::Ask(confirm)
    }

    fn is_pending(&self, token: &ExitConfirm) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| Arc::ptr_eq(&pending.0, &token.0))
    }

    pub fn keep_editing(&mut self, token: &ExitConfirm) -> bool {
        if !self.is_pending(token) {
            return false;
        }
        self.pending = None;
        true
    }

    /// Reconstruct facts from the live draft. Stale, foreign, canceled, or
    /// replayed confirmations change nothing. A caller still owns its live
    /// entity/window checks and is the only code that can actually close.
    pub fn discard(&mut self, token: &ExitConfirm, facts: &ExitFacts) -> Option<CloseIntent> {
        if matches!(facts.copy, CopyStatus::Saving)
            || !self.is_pending(token)
            || !token.0.version.same(&facts.version)
            || facts.reason() != Some(token.0.reason)
        {
            return None;
        }
        self.pending.take().map(|ticket| ticket.0.intent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CloseIntent::{Modal, Window};
    use CopyStatus::{Idle, Saving, Uncertain, Verified};

    fn ask(decision: Decision) -> ExitConfirm {
        let Decision::Ask(token) = decision else {
            panic!("explicit confirmation expected");
        };
        token
    }

    fn edited() -> TextDraft {
        let mut draft = TextDraft::new("before".into()).unwrap();
        draft.insert("edited ").unwrap();
        draft
    }

    #[test]
    fn clean_immediate_and_dirty_confirmation_is_one_use() {
        let mut gate = ExitGate::default();
        let clean = TextDraft::new(String::new()).unwrap();
        let facts = ExitFacts::capture(1, &clean, Idle);
        assert!(matches!(
            gate.request(Modal, &facts),
            Decision::CloseNow(Modal)
        ));
        let draft = edited();
        let facts = ExitFacts::capture(2, &draft, Idle);
        let token = ask(gate.request(Window, &facts));
        assert_eq!(token.reason(), Reason::UnsavedRevision);
        assert!(gate.keep_editing(&token));
        assert_eq!(gate.discard(&token, &facts), None);
        let current = ask(gate.request(Window, &facts));
        assert_eq!(gate.discard(&current, &facts), Some(Window));
        assert_eq!(gate.discard(&current, &facts), None);
    }

    #[test]
    fn existing_intent_stays_and_new_edit_or_epoch_refuses_old_discard() {
        let mut draft = edited();
        let mut gate = ExitGate::default();
        let before = ExitFacts::capture(1, &draft, Idle);
        let previous = ask(gate.request(Modal, &before));
        let still_modal = ask(gate.request(Window, &before));
        assert_eq!(still_modal.intent(), Modal);
        assert!(Arc::ptr_eq(&previous.0, &still_modal.0));
        draft.insert("another edit").unwrap();
        assert!(draft.undo());
        let now = ExitFacts::capture(1, &draft, Idle);
        assert_eq!(gate.discard(&previous, &now), None);
        let different_epoch = ExitFacts::capture(2, &draft, Idle);
        let current = ask(gate.request(Window, &different_epoch));
        assert!(!gate.keep_editing(&previous));
        assert_eq!(gate.discard(&current, &now), None);
        assert_eq!(gate.discard(&current, &different_epoch), Some(Window));
    }

    #[test]
    fn saving_blocks_exit_without_consuming_or_replacing_confirmation() {
        let draft = edited();
        let mut gate = ExitGate::default();
        let dirty = ExitFacts::capture(1, &draft, Idle);
        let confirm = ask(gate.request(Window, &dirty));
        let saving = ExitFacts::capture(1, &draft, Saving);
        assert!(matches!(
            gate.request(Modal, &saving),
            Decision::WaitForSave
        ));
        assert!(matches!(
            gate.request(Window, &saving),
            Decision::WaitForSave
        ));
        assert_eq!(gate.discard(&confirm, &saving), None);
        let again = ask(gate.request(Modal, &dirty));
        assert!(Arc::ptr_eq(&confirm.0, &again.0));
        let uncertain = ExitFacts::capture(1, &draft, Uncertain);
        assert_eq!(gate.discard(&again, &uncertain), None);
        assert_eq!(
            ask(gate.request(Window, &uncertain)).reason(),
            Reason::CopyMayExist
        );
    }

    #[test]
    fn verified_copy_only_satisfies_its_exact_live_revision() {
        let mut draft = edited();
        let verified = DraftVersion::capture(1, &draft);
        let mut gate = ExitGate::default();
        let facts = ExitFacts::capture(1, &draft, Verified(verified.clone()));
        assert!(matches!(
            gate.request(Window, &facts),
            Decision::CloseNow(Window)
        ));
        let later_epoch = ExitFacts::capture(2, &draft, Verified(verified.clone()));
        assert_eq!(
            ask(gate.request(Window, &later_epoch)).reason(),
            Reason::UnsavedRevision
        );
        draft.insert("yet another edit").unwrap();
        let later_bytes = ExitFacts::capture(1, &draft, Verified(verified));
        assert_eq!(
            ask(gate.request(Window, &later_bytes)).reason(),
            Reason::UnsavedRevision
        );
    }

    #[test]
    fn uncertain_result_always_requires_explicit_confirmation() {
        let draft = TextDraft::new(String::new()).unwrap();
        let mut gate = ExitGate::default();
        let facts = ExitFacts::capture(1, &draft, Uncertain);
        let previous = ask(gate.request(Modal, &facts));
        assert_eq!(previous.reason(), Reason::CopyMayExist);
        assert!(gate.keep_editing(&previous));
        assert_eq!(gate.discard(&previous, &facts), None);
        let current = ask(gate.request(Window, &facts));
        assert_eq!(gate.discard(&current, &facts), Some(Window));
        assert_eq!(gate.discard(&current, &facts), None);
    }
}
