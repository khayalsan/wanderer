//! Hit testing uses committed slot centers, not the moving paint coordinates.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub const GAP: f32 = 8.;
const THRESHOLD: f32 = 5.;
const SLIDE: Duration = Duration::from_millis(145);
const SETTLE: Duration = Duration::from_millis(185);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub id: u64,
    pub size: f32,
}

#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    started: Instant,
    duration: Duration,
}

impl Tween {
    fn sample(self, now: Instant) -> f32 {
        let t = (now.saturating_duration_since(self.started).as_secs_f32()
            / self.duration.as_secs_f32())
        .clamp(0., 1.);
        self.to + (self.from - self.to) * (1. - t).powi(3)
    }
}

struct Grab {
    id: u64,
    start_pointer: f32,
    start_paint: f32,
    paint: f32,
    armed: bool,
    target: usize,
    committed: Vec<Slot>,
}

pub struct Motion {
    gap: f32,
    tweens: HashMap<u64, Tween>,
    last_painted: HashMap<u64, f32>,
    grab: Option<Grab>,
}

fn offsets(slots: &[Slot], gap: f32) -> impl Iterator<Item = (Slot, f32)> + '_ {
    slots.iter().copied().scan(0., move |offset, slot| {
        let position = *offset;
        *offset += slot.size + gap;
        Some((slot, position))
    })
}

fn changed_slots(slots: &[Slot], id: u64, target: usize) -> Vec<Slot> {
    let mut slots = slots.to_vec();
    if let Some(source) = slots.iter().position(|slot| slot.id == id) {
        let slot = slots.remove(source);
        let target = target.min(slots.len());
        slots.insert(target, slot);
    }
    slots
}

impl Default for Motion {
    fn default() -> Self {
        Self::with_gap(GAP)
    }
}

impl Motion {
    pub fn with_gap(gap: f32) -> Self {
        Self {
            gap,
            tweens: HashMap::new(),
            last_painted: HashMap::new(),
            grab: None,
        }
    }

    pub fn grabbing(&self) -> bool {
        self.grab.is_some()
    }

    pub fn dragged(&self) -> Option<u64> {
        self.grab
            .as_ref()
            .filter(|grab| grab.armed)
            .map(|grab| grab.id)
    }

    pub fn press(&mut self, slots: &[Slot], id: u64, pointer: f32) {
        if let Some(target) = slots.iter().position(|slot| slot.id == id) {
            let start_paint = self
                .last_painted
                .get(&id)
                .copied()
                .or_else(|| offsets(slots, self.gap).nth(target).map(|(_, x)| x))
                .unwrap_or(0.);
            self.grab = Some(Grab {
                id,
                start_pointer: pointer,
                start_paint,
                paint: start_paint,
                armed: false,
                target,
                committed: slots.to_vec(),
            });
        }
    }

    pub fn move_pointer(&mut self, pointer: f32, now: Instant, reduced: bool) -> bool {
        let Some(grab) = &mut self.grab else {
            return false;
        };
        let delta = pointer - grab.start_pointer;
        if !grab.armed && delta.abs() < THRESHOLD {
            return false;
        }
        grab.armed = true;
        grab.paint = grab.start_paint + delta;
        let Some(dragged) = grab.committed.iter().find(|slot| slot.id == grab.id) else {
            return false;
        };
        let center = grab.paint + dragged.size / 2.;
        let target = offsets(&grab.committed, self.gap)
            .filter(|(slot, x)| slot.id != grab.id && center > x + slot.size / 2.)
            .count();
        if target != grab.target {
            grab.target = target;
            let id = grab.id;
            let preview = changed_slots(&grab.committed, id, target);
            self.retarget(&preview, Some(id), now, SLIDE, reduced);
        }
        true
    }

    /// Returns the requested ordering change; the caller commits by stable ID.
    pub fn release(
        &mut self,
        slots: &[Slot],
        accept: bool,
        now: Instant,
        reduced: bool,
    ) -> (bool, Option<(u64, usize)>) {
        let Some(grab) = self.grab.take() else {
            return (false, None);
        };
        let committed = accept
            && grab.armed
            && slots.len() == grab.committed.len()
            && slots.iter().zip(&grab.committed).all(|(a, b)| a.id == b.id);
        let preview = if committed {
            changed_slots(slots, grab.id, grab.target)
        } else {
            slots.to_vec()
        };
        if grab.armed {
            // The rendered map already reflects the visible pointer/neighbor positions.
            self.retarget(&preview, None, now, SETTLE, reduced);
        } else if self.tweens.contains_key(&grab.id) {
            self.retarget(slots, None, now, SETTLE, reduced);
        }
        (grab.armed, committed.then_some((grab.id, grab.target)))
    }

    pub fn removed_or_inserted(&mut self, slots: &[Slot], now: Instant, reduced: bool) {
        self.grab = None;
        self.retarget(slots, None, now, SETTLE, reduced);
    }

    fn retarget(
        &mut self,
        targets: &[Slot],
        except: Option<u64>,
        now: Instant,
        duration: Duration,
        reduced: bool,
    ) {
        self.tweens = if reduced {
            HashMap::new()
        } else {
            offsets(targets, self.gap)
                .filter_map(|(slot, to)| {
                    if except == Some(slot.id) {
                        return None;
                    }
                    let from = self.last_painted.get(&slot.id).copied().unwrap_or(to);
                    ((from - to).abs() >= 0.25).then_some((
                        slot.id,
                        Tween {
                            from,
                            to,
                            started: now,
                            duration,
                        },
                    ))
                })
                .collect()
        };
    }

    pub fn paint(&mut self, slots: &[Slot], now: Instant, reduced: bool) -> HashMap<u64, f32> {
        self.tweens.retain(|_, tween| {
            !reduced && now.saturating_duration_since(tween.started) < tween.duration
        });
        let preview = self
            .grab
            .as_ref()
            .filter(|grab| grab.armed)
            .map(|grab| changed_slots(slots, grab.id, grab.target));
        let position = offsets(preview.as_deref().unwrap_or(slots), self.gap)
            .map(|(slot, x)| {
                let x = if let Some(grab) = self.grab.as_ref().filter(|grab| grab.id == slot.id) {
                    grab.paint
                } else {
                    self.tweens
                        .get(&slot.id)
                        .map_or(x, |tween| tween.sample(now))
                };
                (slot.id, x)
            })
            .collect::<HashMap<_, _>>();
        self.last_painted = position.clone();
        position
    }

    pub fn animating(&self) -> bool {
        !self.tweens.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> [Slot; 3] {
        [
            Slot { id: 1, size: 120. },
            Slot { id: 2, size: 180. },
            Slot { id: 3, size: 140. },
        ]
    }

    #[test]
    fn unequal_width_drag_tracks_center_and_stable_slots_at_either_grab_edge() {
        let slots = slots();
        let now = Instant::now();
        for grab in [3., 116.] {
            let mut motion = Motion::default();
            motion.paint(&slots, now, false);
            motion.press(&slots, 1, grab);
            motion.move_pointer(grab + 166., now, false);
            let first = motion.paint(&slots, now, false);
            let midway = motion.paint(&slots, now + Duration::from_millis(45), false);
            assert_eq!(first[&1], 166.);
            assert!(midway[&2] < first[&2] && midway[&2] > 0.);
            motion.move_pointer(grab + 166., now + SLIDE, false);
            assert_eq!(motion.paint(&slots, now + SLIDE, false)[&2], 0.);
            motion.move_pointer(grab + 60., now + SLIDE, false);
            motion.paint(&slots, now + SLIDE, false);
            assert_eq!(
                motion.release(&slots, true, now + SLIDE, false).1,
                Some((1, 0))
            );
        }
    }

    #[test]
    fn regrab_and_rapid_removal_start_at_last_painted_position() {
        let slots = slots();
        let now = Instant::now();
        let mut motion = Motion::default();
        motion.paint(&slots, now, false);
        motion.press(&slots, 1, 5.);
        motion.move_pointer(171., now, false);
        motion.paint(&slots, now + SLIDE, false);
        let (_, target) = motion.release(&slots, true, now + SLIDE, false);
        let (id, target) = target.unwrap();
        let reordered = changed_slots(&slots, id, target);
        let mid = now + SLIDE + Duration::from_millis(40);
        let painted = motion.paint(&reordered, mid, false);
        motion.press(&reordered, 1, painted[&1] + 8.);
        assert_eq!(motion.paint(&reordered, mid, false)[&1], painted[&1]);
        motion.move_pointer(painted[&1] + 26., mid, false);
        assert_eq!(motion.paint(&reordered, mid, false)[&1], painted[&1] + 18.);
        assert_eq!(motion.release(&reordered, false, mid, false), (true, None));
        let before = motion.paint(&reordered, mid, false)[&3];
        let twice = [slots[2]];
        motion.removed_or_inserted(&reordered[1..], mid, false);
        motion.removed_or_inserted(&twice, mid, false);
        assert_eq!(motion.paint(&twice, mid, false)[&3], before);
        assert_eq!(motion.paint(&twice, mid + SETTLE, false)[&3], 0.);
    }

    #[test]
    fn reduced_motion_tracks_the_pointer_but_never_interpolates() {
        let slots = slots();
        let now = Instant::now();
        let mut m = Motion::default();
        m.paint(&slots, now, true);
        m.press(&slots, 1, 5.);
        m.move_pointer(171., now, true);
        let p = m.paint(&slots, now, true);
        assert_eq!(p[&1], 166.);
        assert_eq!(p[&2], 0.);
        assert!(!m.animating());
        assert_eq!(m.release(&slots, false, now, true), (true, None));
        assert_eq!(m.paint(&slots, now, true)[&1], 0.);
    }
}
