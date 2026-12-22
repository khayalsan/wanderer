//! Passive, bounded pointer accounting shared by the native Browser proof and any future adapter.
//! It never installs listeners, owns input, identifies platform gestures, or changes a viewport.
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point};

#[derive(Debug, Default, Eq, PartialEq)]
pub(super) enum Readiness {
    #[default]
    Unseeded,
    Idle,
    Held,
    Lost,
}

/// A paint is not current merely because repaint or a scroll event has been requested.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ScrollStamp {
    epoch: u64,
    offset: Point<Pixels>,
    limit: Point<Pixels>,
}

struct Press<Hit> {
    epoch: u64,
    event: MouseDownEvent,
    hit: Option<Hit>,
    exclusive: bool,
}

struct Release<Hit> {
    down: Press<Hit>,
    up: MouseUpEvent,
    // Only for comparing the raw event borrowed by the same synchronous bubble dispatch.
    dispatch_address: usize,
    hit: Option<Hit>,
}

pub(super) struct Fence<Hit> {
    seeded: bool,
    lost: bool,
    event_epoch: u64,
    scroll_epoch: u64,
    // GPUI has five MouseButton cases; duplicates invalidate, never add a slot.
    held: Vec<Press<Hit>>,
    released: Option<Release<Hit>>,
}

impl<Hit> Default for Fence<Hit> {
    fn default() -> Self {
        Self {
            seeded: false,
            lost: false,
            event_epoch: 0,
            scroll_epoch: 0,
            held: Vec::new(),
            released: None,
        }
    }
}

impl<Hit> Fence<Hit> {
    /// The adapter calls this only from the first root capture paint before interactive rows exist.
    pub(super) fn seed_before_input(&mut self) {
        self.seeded = true;
    }

    pub(super) fn readiness(&self) -> Readiness {
        if self.lost {
            Readiness::Lost
        } else if !self.seeded {
            Readiness::Unseeded
        } else if self.held.is_empty() {
            Readiness::Idle
        } else {
            Readiness::Held
        }
    }

    pub(super) fn held_count(&self) -> usize {
        self.held.len()
    }

    fn advance(&mut self) {
        self.released = None;
        if let Some(next) = self.event_epoch.checked_add(1) {
            self.event_epoch = next;
        } else {
            self.lost = true;
        }
    }

    pub(super) fn blur(&mut self) {
        self.advance();
        self.lost |= !self.held.is_empty();
    }

    pub(super) fn down(&mut self, event: &MouseDownEvent, hit: Option<Hit>) -> u64 {
        self.advance();
        if !self.seeded
            || self
                .held
                .iter()
                .any(|press| press.event.button == event.button)
        {
            self.lost = true;
            return self.event_epoch;
        }

        let exclusive = self.readiness() == Readiness::Idle;
        for press in &mut self.held {
            press.exclusive = false;
        }
        self.held.push(Press {
            epoch: self.event_epoch,
            event: event.clone(),
            hit,
            exclusive,
        });
        self.event_epoch
    }

    pub(super) fn up(&mut self, event: &MouseUpEvent, hit: Option<Hit>) -> Option<u64> {
        self.advance();
        let Some(index) = self
            .held
            .iter()
            .position(|press| press.event.button == event.button)
        else {
            self.lost = true;
            return None;
        };
        let down = self.held.remove(index);
        let epoch = down.epoch;
        if self.readiness() == Readiness::Idle
            && down.exclusive
            && event.button == MouseButton::Left
        {
            self.released = Some(Release {
                down,
                up: event.clone(),
                dispatch_address: std::ptr::from_ref(event).addr(),
                hit,
            });
        }
        Some(epoch)
    }

    pub(super) fn wheel(&mut self) -> u64 {
        self.advance();
        for press in &mut self.held {
            press.exclusive = false;
        }
        if let Some(next) = self.scroll_epoch.checked_add(1) {
            self.scroll_epoch = next;
        } else {
            self.lost = true;
        }
        self.scroll_epoch
    }

    /// Adapters may also pass None for an unpainted, unaligned, or deferred viewport.
    pub(super) fn stamp(
        &self,
        offset: Point<Pixels>,
        limit: Point<Pixels>,
        deferred: bool,
    ) -> Option<ScrollStamp> {
        if deferred
            || self.lost
            || !self.seeded
            || ![offset.x, offset.y, limit.x, limit.y]
                .into_iter()
                .all(|v| f32::from(v).is_finite())
        {
            return None;
        }
        Some(ScrollStamp {
            epoch: self.scroll_epoch,
            offset,
            limit,
        })
    }

    #[cfg(test)]
    pub(super) fn scroll_epoch(&self) -> u64 {
        self.scroll_epoch
    }

    /// Must run in the raw bubble handler of this exact captured up, never asynchronously.
    /// A GPUI ClickEvent carries *clones*, not raw event identity; value matching alone isn't a
    /// production command receipt.
    pub(super) fn take_left(
        &mut self,
        raw_up: &MouseUpEvent,
        down_event: &MouseDownEvent,
        delivered_up: &MouseUpEvent,
    ) -> Option<(Option<Hit>, Option<Hit>)> {
        let release = self.released.take()?;
        if std::ptr::from_ref(raw_up).addr() != release.dispatch_address
            || !matches_down(&release.down.event, down_event)
            || !matches_up(&release.up, raw_up)
            || !matches_up(raw_up, delivered_up)
        {
            return None;
        }
        Some((release.down.hit, release.hit))
    }

    pub(super) fn finish_release(&mut self) {
        self.released = None;
    }
}

fn matches_down(a: &MouseDownEvent, b: &MouseDownEvent) -> bool {
    a.button == b.button
        && a.position == b.position
        && a.modifiers == b.modifiers
        && a.click_count == b.click_count
        && a.first_mouse == b.first_mouse
}

pub(super) fn matches_up(a: &MouseUpEvent, b: &MouseUpEvent) -> bool {
    a.button == b.button
        && a.position == b.position
        && a.modifiers == b.modifiers
        && a.click_count == b.click_count
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{NavigationDirection, point, px};

    fn down(button: MouseButton) -> MouseDownEvent {
        MouseDownEvent {
            button,
            position: point(px(10.), px(20.)),
            click_count: 1,
            ..Default::default()
        }
    }

    fn up(event: &MouseDownEvent) -> MouseUpEvent {
        MouseUpEvent {
            button: event.button,
            position: event.position,
            modifiers: event.modifiers,
            click_count: event.click_count,
        }
    }

    fn seeded() -> Fence<u64> {
        let mut state = Fence::default();
        state.seed_before_input();
        state
    }

    #[test]
    fn unseeded_and_blur_while_held_fail_closed() {
        let mut state = Fence::<u64>::default();
        assert_eq!(state.readiness(), Readiness::Unseeded);
        let left = down(MouseButton::Left);
        state.down(&left, Some(1));
        state.seed_before_input();
        assert_eq!(state.readiness(), Readiness::Lost);
        assert_eq!(state.up(&up(&left), Some(1)), None);

        let mut state = seeded();
        let press = state.down(&left, Some(1));
        state.blur();
        let release = up(&left);
        assert_eq!(state.up(&release, Some(1)), Some(press));
        assert_eq!(state.readiness(), Readiness::Lost);
        assert_eq!(state.take_left(&release, &left, &release), None);
    }

    #[test]
    fn actual_left_bubble_needs_same_raw_up_full_fields_and_consumes_once() {
        let mut state = seeded();
        let left = down(MouseButton::Left);
        let release = up(&left);
        let press = state.down(&left, Some(1));
        assert_eq!(state.readiness(), Readiness::Held);
        assert_eq!(state.up(&release, Some(2)), Some(press));
        assert_eq!(state.readiness(), Readiness::Idle);
        assert_eq!(
            state.take_left(&release, &left.clone(), &release.clone()),
            Some((Some(1), Some(2)))
        );
        assert_eq!(state.take_left(&release, &left, &release), None);

        state.down(&left, Some(1));
        state.up(&release, Some(1));
        assert_eq!(state.take_left(&release.clone(), &left, &release), None);
        assert_eq!(state.take_left(&release, &left, &release), None);

        state.down(&left, Some(3));
        state.up(&release, Some(3));
        let mut altered = left.clone();
        altered.first_mouse = !left.first_mouse;
        assert_eq!(state.take_left(&release, &altered, &release), None);

        state.down(&left, Some(3));
        state.up(&release, Some(3));
        let mut stale_up = release.clone();
        stale_up.click_count += 1;
        assert_eq!(state.take_left(&release, &left, &stale_up), None);

        state.down(&left, Some(1));
        state.up(&release, Some(1));
        state.finish_release();
        assert_eq!(state.take_left(&release, &left, &release), None);
    }

    #[test]
    fn other_button_never_discharges_left_and_mixed_input_never_qualifies() {
        let mut state = seeded();
        let left = down(MouseButton::Left);
        let left_press = state.down(&left, Some(1));
        let right = down(MouseButton::Right);
        let right_press = state.down(&right, None);
        let right_up = up(&right);
        assert_eq!(state.up(&right_up, None), Some(right_press));
        assert_eq!(state.held_count(), 1);
        assert_eq!(state.readiness(), Readiness::Held);
        assert_eq!(state.take_left(&right_up, &left, &right_up), None);
        let left_up = up(&left);
        assert_eq!(state.up(&left_up, Some(1)), Some(left_press));
        assert_eq!(state.readiness(), Readiness::Idle);
        assert_eq!(state.take_left(&left_up, &left, &left_up), None);
    }

    #[test]
    fn five_button_bound_and_missing_or_repeated_event_cannot_reseed() {
        let mut state = seeded();
        for button in [
            MouseButton::Left,
            MouseButton::Right,
            MouseButton::Middle,
            MouseButton::Navigate(NavigationDirection::Back),
            MouseButton::Navigate(NavigationDirection::Forward),
        ] {
            state.down(&down(button), None);
        }
        assert_eq!(state.held_count(), 5);
        state.down(&down(MouseButton::Left), None);
        assert_eq!(state.held_count(), 5);
        assert_eq!(state.readiness(), Readiness::Lost);

        let mut state = seeded();
        assert_eq!(state.up(&up(&down(MouseButton::Right)), None), None);
        assert_eq!(state.readiness(), Readiness::Lost);
    }

    #[test]
    fn paint_scroll_stamp_rejects_missing_reflow_and_wheel_even_at_same_offset() {
        let mut state = seeded();
        let offset = point(px(0.), px(-8.));
        let limit = point(px(0.), px(128.));
        let original = state.stamp(offset, limit, false);
        assert!(original.is_some());
        assert!(state.stamp(offset, limit, true).is_none());
        assert!(state.stamp(offset, point(px(0.), px(256.)), false) != original);
        assert!(state.stamp(point(px(0.), px(-4.)), limit, false) != original);
        let left = down(MouseButton::Left);
        state.down(&left, Some(1));
        state.wheel();
        assert!(state.stamp(offset, limit, false) != original);
        let release = up(&left);
        state.up(&release, Some(1));
        assert_eq!(state.take_left(&release, &left, &release), None);
    }

    #[test]
    fn exhausted_epochs_never_wrap_or_arm_again() {
        let mut state = seeded();
        state.event_epoch = u64::MAX;
        state.scroll_epoch = u64::MAX;
        assert_eq!(state.wheel(), u64::MAX);
        assert_eq!(state.readiness(), Readiness::Lost);
        state.seed_before_input();
        assert_eq!(state.readiness(), Readiness::Lost);
    }
}
