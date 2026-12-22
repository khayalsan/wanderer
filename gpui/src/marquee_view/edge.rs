//! Bounded Linux-only scrolling owned by an observed primary marquee drag.
//! GPUI capture is an application routing receipt, not a USB-disconnect
//! notification. A stationary pointer gets at most one short lease after any
//! observed held movement; painting or generated scrolling never renews it.
use super::{Body, Browser, Paint, PaneId, pointer};
use gpui::{Context, Pixels, Point, UniformListScrollHandle, WeakEntity, Window, point, px};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use wanderer_gpui::marquee;

const LEASE: Duration = Duration::from_millis(650);

struct Ticket {
    paint: Cell<Paint>,
    pending: Cell<bool>,
}

#[derive(Clone)]
pub(super) struct Session {
    owner: UniformListScrollHandle,
    ticket: Rc<Ticket>,
    motion: Option<(Point<Pixels>, Instant)>,
}

impl Session {
    pub(super) fn begin(body: &Body, paint: Paint, window: &mut Window) -> Option<Self> {
        // The press handler runs after hit testing the real blank body.
        // If GPUI is already routing another capture, leave it alone.
        if window.captured_hitbox().is_some() || body.scroll.bounds() != paint.bounds {
            return None;
        }
        window.capture_pointer(paint.hitbox);
        Some(Self {
            owner: body.scroll_owner.clone(),
            ticket: Rc::new(Ticket {
                paint: Cell::new(paint),
                pending: Cell::new(false),
            }),
            motion: None,
        })
    }

    pub(super) fn is_current(&self, app: &Browser, pane: PaneId, window: &Window) -> bool {
        window.captured_hitbox() == Some(self.ticket.paint.get().hitbox)
            && app
                .scroll
                .get(&(pane, app.state.active().tab().id))
                .is_some_and(|owner| Rc::ptr_eq(&owner.0, &self.owner.0))
    }

    pub(super) fn release(&self, window: &mut Window) {
        if window.captured_hitbox() == Some(self.ticket.paint.get().hitbox) {
            window.release_pointer();
        }
    }

    pub(super) fn observed_primary_move(&mut self, position: Point<Pixels>) {
        self.motion = Some((position, Instant::now()));
    }

    pub(super) fn paint(
        &self,
        body: &Rc<Body>,
        paint: Paint,
        entity: &WeakEntity<Browser>,
        window: &mut Window,
        active: bool,
    ) {
        if window.captured_hitbox() != Some(self.ticket.paint.get().hitbox)
            || !Rc::ptr_eq(&body.scroll_owner.0, &self.owner.0)
            || body.scroll.bounds() != paint.bounds
        {
            return;
        }
        // GPUI hitbox IDs change each layout. Transfer only our exact held
        // capture to the next paint of the same checked body.
        window.capture_pointer(paint.hitbox);
        self.ticket.paint.set(paint);
        if !active
            || self.step(body, paint, window, Instant::now()).is_none()
            || self.ticket.pending.replace(true)
        {
            return;
        }

        let ticket = self.ticket.clone();
        let body = body.clone();
        let entity = entity.clone();
        window.on_next_frame(move |window, cx| {
            ticket.pending.set(false);
            let _ = entity.update(cx, |this, cx| {
                this.edge_marquee(&ticket, &body, ticket.paint.get(), window, cx)
            });
        });
    }

    fn step(
        &self,
        body: &Body,
        paint: Paint,
        window: &Window,
        now: Instant,
    ) -> Option<(Point<Pixels>, Point<Pixels>)> {
        let (position, observed) = self.motion?;
        if !lease_fresh(now, observed)
            || position != window.mouse_position()
            || !paint.bounds.contains(&position)
            || body.scroll.bounds() != paint.bounds
        {
            return None;
        }
        let old = body.scroll.offset();
        let limit = body.scroll.max_offset().y;
        let delta =
            marquee::edge_scroll_delta(body.viewport(paint.bounds), pointer(position).y).ok()?;
        let next = clamped_offset(old.y, limit, delta)?;
        Some((old, point(old.x, next)))
    }
}

fn lease_fresh(now: Instant, observed: Instant) -> bool {
    now.checked_duration_since(observed)
        .is_some_and(|elapsed| elapsed < LEASE)
}

fn clamped_offset(old: Pixels, limit: Pixels, requested: f64) -> Option<Pixels> {
    if !f32::from(limit).is_finite()
        || !f32::from(old).is_finite()
        || limit <= px(0.)
        || old < -limit
        || old > px(0.)
        || !requested.is_finite()
    {
        return None;
    }
    let next = (old - px(requested as f32)).clamp(-limit, px(0.));
    (next != old).then_some(next)
}

impl Browser {
    fn edge_marquee(
        &mut self,
        ticket: &Rc<Ticket>,
        body: &Body,
        paint: Paint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = self
            .marquee
            .as_ref()
            .filter(|live| live.origin.pane() == body.origin.pane() && live.preview.is_some())
        else {
            return;
        };
        let Some(edge) = live
            .edge
            .as_ref()
            .filter(|edge| Rc::ptr_eq(ticket, &edge.ticket))
        else {
            return;
        };
        let canvas = body.viewport(paint.bounds);
        if !self.marquee_is_current(live, window, cx)
            || live.expected != canvas
            || live.layout != body.layout(canvas)
            || !Rc::ptr_eq(&body.scroll_owner.0, &edge.owner.0)
            || window.captured_hitbox() != Some(paint.hitbox)
        {
            self.cancel_marquee(window, cx);
            return;
        }
        let Some((old, next)) = edge.step(body, paint, window, Instant::now()) else {
            return;
        };
        let Some(folder) = &self.state.active().tab().location else {
            return;
        };

        // Sole owned scroll write. Geometry only consumes its real readback.
        // Any unrelated change to this offset is rejected on the next event
        // or tick; a manual wheel cancels before UniformList updates.
        body.scroll.set_offset(next);
        let actual = body.scroll.offset();
        if actual != next || actual == old {
            self.cancel_marquee(window, cx);
            return;
        }
        let exact = body.viewport(paint.bounds);
        let Some(frame) = live.frame(exact, pointer(window.mouse_position()), folder.rows.len())
        else {
            self.cancel_marquee(window, cx);
            return;
        };
        let live = self.marquee.as_mut().expect("exact live edge");
        live.expected = exact;
        live.set_preview(frame);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_lease_is_strict_and_monotonic() {
        let now = Instant::now();
        assert!(lease_fresh(now, now));
        assert!(!lease_fresh(now, now + Duration::from_millis(1)));
        assert!(lease_fresh(now + LEASE - Duration::from_millis(1), now));
        assert!(!lease_fresh(now + LEASE, now));
        assert!(!lease_fresh(now + LEASE + LEASE, now));
    }

    #[test]
    fn one_delta_cannot_cross_an_actual_scroll_endpoint() {
        assert_eq!(clamped_offset(px(-95.), px(100.), 7.), Some(px(-100.)));
        assert_eq!(clamped_offset(px(-100.), px(100.), 7.), None);
        assert_eq!(clamped_offset(px(-3.), px(100.), -7.), Some(px(0.)));
        assert_eq!(clamped_offset(px(0.), px(100.), -7.), None);
        assert_eq!(clamped_offset(px(0.), px(0.), 7.), None);
        assert_eq!(clamped_offset(px(-102.), px(100.), 7.), None);
        assert_eq!(clamped_offset(px(0.), px(100.), f64::NAN), None);
    }
}
