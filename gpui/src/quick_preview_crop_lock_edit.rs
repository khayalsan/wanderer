//! Numeric edit state for an editor-only aspect lock. It owns no text
//! entity, projected scene, file receipt, encoder or Save state.
use wanderer_gpui::photo_crop::{Crop, Field, locked::LockedCrop};

pub(super) const FIELDS: [Field; 4] = [Field::Left, Field::Top, Field::Width, Field::Height];

pub(super) fn pixels(value: Option<&str>) -> Option<u32> {
    let value = value?;
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

pub(super) fn values(crop: Crop) -> [u32; 4] {
    [crop.x, crop.y, crop.width, crop.height]
}

#[derive(Clone, Copy)]
pub(super) struct LockEdit {
    committed: LockedCrop,
    pending: Option<usize>,
}

impl LockEdit {
    pub(super) fn new(committed: LockedCrop) -> Self {
        Self {
            committed,
            pending: None,
        }
    }

    pub(super) fn committed(self) -> LockedCrop {
        self.committed
    }

    pub(super) fn pending(self) -> Option<usize> {
        self.pending
    }

    pub(super) fn mark(&mut self, field: usize) -> bool {
        if field >= FIELDS.len() || self.pending.is_some_and(|prior| prior != field) {
            return false;
        }
        self.pending = Some(field);
        true
    }

    pub(super) fn candidate(self, raw: [Option<u32>; 4]) -> Option<LockedCrop> {
        let expected = values(self.committed.bounds());
        // Except for the single owned live field, all submitted bounds
        // must still match the exact committed edit. Extra edits are not
        // silently overwritten on a transition to Review or projection.
        for index in 0..expected.len() {
            if self.pending != Some(index) && raw[index] != Some(expected[index]) {
                return None;
            }
        }
        match self.pending {
            Some(index) => self.committed.edit(FIELDS[index], raw[index]?).ok(),
            None => Some(self.committed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wanderer_gpui::photo_crop::{AspectRatio, ImageBounds};

    fn edit() -> LockEdit {
        LockEdit::new(
            LockedCrop::new(
                ImageBounds::new(100, 140).unwrap(),
                AspectRatio::preset(4, 3).unwrap(),
                Crop {
                    x: 14,
                    y: 27,
                    width: 20,
                    height: 15,
                },
            )
            .unwrap(),
        )
    }

    #[test]
    fn unfinished_raw_field_never_replaces_the_committed_crop() {
        let mut lock = edit();
        let exact = lock.committed();
        assert!(lock.mark(2));
        for raw in [
            None,
            pixels(Some("")),
            pixels(Some("😀")),
            pixels(Some("4294967296")),
            pixels(Some("00")),
            pixels(Some("1")),
        ] {
            assert!(
                lock.candidate([Some(14), Some(27), raw, Some(15)])
                    .is_none()
            );
            assert_eq!(lock.committed(), exact);
        }
        let current = lock
            .candidate([Some(14), Some(27), pixels(Some("027")), Some(15)])
            .unwrap();
        assert_eq!(values(current.bounds()), [14, 27, 28, 21]);
        assert_eq!(values(lock.committed().bounds()), [14, 27, 20, 15]);
        let applied = LockEdit::new(current);
        assert_eq!(applied.pending(), None);
        assert_eq!(
            applied.candidate([Some(14), Some(27), Some(28), Some(21)]),
            Some(current)
        );
    }

    #[test]
    fn extra_pending_field_or_stale_snapshot_is_not_admitted() {
        let mut lock = edit();
        assert!(
            lock.candidate([Some(13), Some(27), Some(20), Some(15)])
                .is_none()
        );
        assert!(lock.mark(3));
        assert!(!lock.mark(2));
        assert!(!lock.mark(4));
        assert!(
            lock.candidate([Some(14), Some(27), Some(28), Some(19)])
                .is_none()
        );
        let current = lock
            .candidate([Some(14), Some(27), Some(20), Some(19)])
            .unwrap();
        assert_eq!(values(current.bounds()), [14, 27, 24, 18]);
    }
}
