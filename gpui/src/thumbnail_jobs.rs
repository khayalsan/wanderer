//! Bounded, inert admission for planned thumbnail slots. Does not open files,
//! launch work, cache pixels, or derive authority from a displayed slot.
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::thumbnail_plan::MAX_THUMBNAILS as MAX_SLOTS;
const MAX_RUNNING: usize = 2;

#[derive(Default)]
pub struct Jobs {
    active: Option<Epoch>,
    running: HashMap<usize, Arc<AtomicBool>>,
}

#[derive(Default)]
struct Epoch {
    wanted: Vec<usize>,
    attempted: HashSet<usize>,
}

/// One bounded worker call. Drop alone does not free the reserved capacity;
/// the owner must observe completion after the worker has actually stopped.
pub struct Job {
    slot: usize,
    canceled: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Settlement {
    /// The matching worker stopped while its reservation was still current.
    Current,
    /// The matching worker stopped after its epoch was canceled, freeing capacity only.
    Revoked,
    /// No matching live reservation was removed (duplicate or foreign completion).
    Unknown,
}

impl Job {
    pub fn slot(&self) -> usize {
        self.slot
    }

    pub fn cancel_token(&self) -> &AtomicBool {
        &self.canceled
    }
}

impl Jobs {
    /// Install once for an exact validated viewport epoch, even if it has the
    /// same slot numbers as the previous view. Repaint of an unchanged
    /// epoch must not call this method. No old result is carried forward.
    pub fn install(&mut self, ordered_slots: impl IntoIterator<Item = usize>) {
        self.invalidate();
        let mut unique = HashSet::new();
        let wanted = ordered_slots
            .into_iter()
            .take(MAX_SLOTS)
            .filter(|slot| unique.insert(*slot))
            .collect();
        self.active = Some(Epoch {
            wanted,
            ..Epoch::default()
        });
    }

    /// Losing the viewport cancels but does not pretend a running codec has
    /// already settled. Callers should drop any retained frames immediately.
    pub fn invalidate(&mut self) {
        self.active = None;
        for canceled in self.running.values() {
            canceled.store(true, Ordering::Relaxed);
        }
    }

    pub fn has_pending(&self) -> bool {
        self.active.as_ref().is_some_and(|epoch| {
            epoch
                .wanted
                .iter()
                .any(|slot| !epoch.attempted.contains(slot))
        })
    }

    pub fn admit(&mut self) -> Option<Job> {
        if self.running.len() >= MAX_RUNNING {
            return None;
        }
        let epoch = self.active.as_mut()?;
        let slot = epoch
            .wanted
            .iter()
            .copied()
            .find(|slot| !epoch.attempted.contains(slot) && !self.running.contains_key(slot))?;
        epoch.attempted.insert(slot);
        let canceled = Arc::new(AtomicBool::new(false));
        self.running.insert(slot, canceled.clone());
        Some(Job { slot, canceled })
    }

    /// Call once the actual worker has settled, on success *or* failure.
    /// A true result only identifies the current reservation; the caller
    /// must still verify the active viewport and checked source result.
    pub fn settle(&mut self, job: &Job) -> bool {
        self.settle_outcome(job) == Settlement::Current
    }

    pub fn settle_outcome(&mut self, job: &Job) -> Settlement {
        if !self
            .running
            .get(&job.slot)
            .is_some_and(|reservation| Arc::ptr_eq(reservation, &job.canceled))
        {
            return Settlement::Unknown;
        }
        self.running.remove(&job.slot);
        if !job.canceled.load(Ordering::Relaxed)
            && self
                .active
                .as_ref()
                .is_some_and(|epoch| epoch.wanted.contains(&job.slot))
        {
            Settlement::Current
        } else {
            Settlement::Revoked
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        self.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_jobs_do_not_retry_even_a_missing_image_in_one_epoch() {
        let mut jobs = Jobs::default();
        jobs.install([3, 3, 5, 7]);
        let first = jobs.admit().unwrap();
        let second = jobs.admit().unwrap();
        assert_eq!((first.slot(), second.slot()), (3, 5));
        assert!(jobs.admit().is_none());
        assert!(jobs.settle(&first));
        let third = jobs.admit().unwrap();
        assert_eq!(third.slot(), 7);
        assert!(jobs.settle(&second));
        assert!(jobs.settle(&third));
        assert!(jobs.admit().is_none());
    }

    #[test]
    fn switching_away_and_back_cancels_old_slot_without_releasing_workers_early() {
        let mut jobs = Jobs::default();
        jobs.install([1, 2]);
        let old_one = jobs.admit().unwrap();
        let old_two = jobs.admit().unwrap();
        jobs.install([99]);
        jobs.install([1, 2]);
        assert!(jobs.admit().is_none());
        assert!(old_one.cancel_token().load(Ordering::Relaxed));
        assert!(!jobs.settle(&old_one));
        let new_one = jobs.admit().unwrap();
        assert_eq!(new_one.slot(), 1);
        assert!(!jobs.settle(&old_two));
        assert!(jobs.settle(&new_one));
        let new_two = jobs.admit().unwrap();
        assert_eq!(new_two.slot(), 2);
        jobs.invalidate();
        assert!(!jobs.settle(&new_two));
        assert!(jobs.admit().is_none());
    }

    #[test]
    fn dropping_the_owner_revokes_jobs_and_installed_slots_are_capped() {
        let mut jobs = Jobs::default();
        jobs.install(0..usize::MAX);
        for slot in 0..MAX_SLOTS - 1 {
            let job = jobs.admit().unwrap();
            assert_eq!(job.slot(), slot);
            assert!(jobs.settle(&job));
        }
        let last = jobs.admit().unwrap();
        assert_eq!(last.slot(), MAX_SLOTS - 1);
        assert!(jobs.admit().is_none());
        drop(jobs);
        assert!(last.cancel_token().load(Ordering::Relaxed));
    }

    #[test]
    fn same_slot_from_a_different_owner_cannot_settle_a_reservation() {
        let mut first = Jobs::default();
        let mut second = Jobs::default();
        first.install([6]);
        second.install([6]);
        let unrelated = first.admit().unwrap();
        let theirs = second.admit().unwrap();
        assert!(!second.settle(&unrelated));
        assert!(second.settle(&theirs));
        assert!(!second.settle(&theirs));
        assert!(second.admit().is_none());
        assert!(first.settle(&unrelated));
    }
}
