//! X11-only draw, interior move and resize grips. This owns only a pending editor rectangle and
//! never creates a name, review receipt or file. Numeric fields are committed
//! atomically from a real left release on the same fully painted image.
use super::*;
use gpui::{
    CursorStyle, DispatchPhase, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Size, WeakEntity,
};
use std::cell::Cell;
use wanderer_gpui::photo_crop::{Delta, Handle, Point as ImagePoint, Viewport, locked::LockedCrop};

#[derive(Clone, Copy, PartialEq)]
struct Fit {
    photo: Bounds<Pixels>,
    viewport: Size<Pixels>,
    scale: f32,
    image_id: usize,
}

fn encloses(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    outer.left() <= inner.left()
        && outer.top() <= inner.top()
        && outer.right() >= inner.right()
        && outer.bottom() >= inner.bottom()
}

impl Fit {
    fn visible(
        photo: Bounds<Pixels>,
        canvas: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        viewport: Size<Pixels>,
        scale: f32,
        image_id: usize,
    ) -> Option<Self> {
        let window = Bounds::new(point(px(0.), px(0.)), viewport);
        let fit = Self {
            photo,
            viewport,
            scale,
            image_id,
        };
        (scale.is_finite()
            && scale > 0.
            && encloses(canvas, photo)
            && encloses(clip, photo)
            && encloses(window, photo)
            && fit.crop_viewport().is_some())
        .then_some(fit)
    }

    fn crop_viewport(self) -> Option<Viewport> {
        let value = |p: Pixels| f64::from(f32::from(p));
        Viewport::new(
            value(self.photo.left()),
            value(self.photo.top()),
            value(self.photo.size.width),
            value(self.photo.size.height),
        )
    }

    fn at(self, draft: PhotoCrop, point: Point<Pixels>) -> Option<ImagePoint> {
        // The pure mapper clamps points beyond each edge. Do the explicit
        // hit test first so letterboxing never becomes an image coordinate.
        if !(self.photo.left() <= point.x
            && point.x <= self.photo.right()
            && self.photo.top() <= point.y
            && point.y <= self.photo.bottom())
        {
            return None;
        }
        draft.map_point(
            self.crop_viewport()?,
            f32::from(point.x).into(),
            f32::from(point.y).into(),
        )
    }

    fn current_window(self, window: &Window, image_id: usize) -> bool {
        // X11 hover can lag across a grab. The actual hit-checked down,
        // capture positions, MouseExited and activation observer decide,
        // not a cached hover bit.
        self.viewport == window.viewport_size()
            && self.scale == window.scale_factor()
            && self.image_id == image_id
            && window.is_window_active()
    }
}

#[derive(Clone, Copy, Default)]
struct Painted {
    fit: Option<Fit>,
    revision: u64,
}

impl Painted {
    fn observe(&mut self, fit: Option<Fit>) {
        if self.fit != fit {
            self.invalidate();
            self.fit = fit;
        }
    }

    fn invalidate(&mut self) {
        self.fit = None;
        self.revision = self
            .revision
            .checked_add(1)
            .expect("crop paint revisions exhausted");
    }

    fn still_matches(self, drag: Drag) -> bool {
        self.revision == drag.revision && self.fit == Some(drag.snap)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Gesture {
    Draw,
    Move,
    Resize(Handle),
}

/// Use the same projected rectangle for paint, cursors and the press hit
/// test. Hitting the border (not strictly inside it) still draws anew.
pub(super) fn projected(photo: Bounds<Pixels>, grid: ImageSize, crop: Crop) -> Bounds<Pixels> {
    let sx = f32::from(photo.size.width) / grid.width as f32;
    let sy = f32::from(photo.size.height) / grid.height as f32;
    Bounds::from_corners(
        point(
            photo.left() + px(crop.x as f32 * sx),
            photo.top() + px(crop.y as f32 * sy),
        ),
        point(
            photo.left() + px((crop.x + crop.width) as f32 * sx),
            photo.top() + px((crop.y + crop.height) as f32 * sy),
        ),
    )
}

pub(super) fn movable(grid: ImageSize, crop: Crop) -> bool {
    crop.width < grid.width || crop.height < grid.height
}

#[derive(Clone, Copy)]
pub(super) struct Grip {
    pub(super) handle: Handle,
    pub(super) hit: Bounds<Pixels>,
}

impl Grip {
    pub(super) fn mark(self) -> Bounds<Pixels> {
        let center = self.hit.center();
        Bounds::new(center - point(px(2.5), px(2.5)), size(px(5.), px(5.)))
    }

    pub(super) fn cursor(self) -> CursorStyle {
        match self.handle {
            Handle::NorthWest | Handle::SouthEast => CursorStyle::ResizeUpLeftDownRight,
            Handle::NorthEast | Handle::SouthWest => CursorStyle::ResizeUpRightDownLeft,
            Handle::North | Handle::South => CursorStyle::ResizeUpDown,
            Handle::East | Handle::West => CursorStyle::ResizeLeftRight,
        }
    }
}

/// Eight disjoint inward hit boxes, or no handles. Use actual projected
/// lengths and screen scale, not source pixel dimensions, so a tiny crop
/// remains unambiguously numeric/movable. Keep drag-to-draw on the untouched
/// full image. Callers only show/use these on the fully visible fit.
pub(super) fn grips(
    photo: Bounds<Pixels>,
    grid: ImageSize,
    crop: Crop,
    scale: f32,
) -> Option<[Grip; 8]> {
    let hit = px(12.);
    let gap = px(4.);
    if !movable(grid, crop) || !scale.is_finite() || 12. * scale < 8. || 4. * scale < 2. {
        return None;
    }
    let rect = projected(photo, grid, crop);
    if !encloses(photo, rect) {
        return None;
    }
    let columns = [rect.left(), rect.center().x - hit / 2., rect.right() - hit];
    let rows = [rect.top(), rect.center().y - hit / 2., rect.bottom() - hit];
    for axis in [columns, rows] {
        if !(axis[0] + hit + gap <= axis[1] && axis[1] + hit + gap <= axis[2]) {
            return None;
        }
    }
    let at = |handle, x: usize, y: usize| Grip {
        handle,
        hit: Bounds::new(point(columns[x], rows[y]), size(hit, hit)),
    };
    use Handle::*;
    let all = [
        at(NorthWest, 0, 0),
        at(North, 1, 0),
        at(NorthEast, 2, 0),
        at(East, 2, 1),
        at(SouthEast, 2, 2),
        at(South, 1, 2),
        at(SouthWest, 0, 2),
        at(West, 0, 1),
    ];
    // Reject even a rounding/scale anomaly that would clip one of the set.
    all.iter()
        .all(|grip| encloses(rect, grip.hit))
        .then_some(all)
}

fn gesture(fit: Fit, draft: PhotoCrop, press: Point<Pixels>) -> Gesture {
    let original = draft.source_size();
    let crop = draft.crop();
    if let Some(grip) = grips(fit.photo, original, crop, fit.scale)
        .and_then(|all| all.into_iter().find(|grip| grip.hit.contains(&press)))
    {
        return Gesture::Resize(grip.handle);
    }
    let selected = projected(fit.photo, original, crop);
    if movable(original, crop)
        && selected.left() < press.x
        && press.x < selected.right()
        && selected.top() < press.y
        && press.y < selected.bottom()
    {
        Gesture::Move
    } else {
        Gesture::Draw
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct OutsideCrop;

/// Integer whole-edge geometry. Do not reuse the clamping/ratio behavior
/// of the general geometry helper: this interaction refuses an invalid
/// edge instead of snapping to an edge or switching the opposite anchor.
fn resize_exact(
    grid: ImageSize,
    crop: Crop,
    handle: Handle,
    delta: Delta,
) -> Result<Option<Crop>, OutsideCrop> {
    use Handle::*;
    let mut l = i64::from(crop.x);
    let mut r = l + i64::from(crop.width);
    let mut t = i64::from(crop.y);
    let mut b = t + i64::from(crop.height);
    if matches!(handle, NorthWest | West | SouthWest) {
        l += delta.x;
    }
    if matches!(handle, NorthEast | East | SouthEast) {
        r += delta.x;
    }
    if matches!(handle, NorthWest | North | NorthEast) {
        t += delta.y;
    }
    if matches!(handle, SouthWest | South | SouthEast) {
        b += delta.y;
    }
    if l < 0 || t < 0 || r > i64::from(grid.width) || b > i64::from(grid.height) || r <= l || b <= t
    {
        return Err(OutsideCrop);
    }
    let resized = Crop {
        x: l as u32,
        y: t as u32,
        width: (r - l) as u32,
        height: (b - t) as u32,
    };
    Ok((resized != crop).then_some(resized))
}
#[derive(Clone, Copy)]
struct Drag {
    snap: Fit,
    revision: u64,
    anchor: ImagePoint,
    base: PhotoCrop,
    lock: Option<LockedCrop>,
    gesture: Gesture,
    pending: Option<Crop>,
}

impl Drag {
    fn sample(self, point: ImagePoint) -> Result<Option<Crop>, OutsideCrop> {
        let delta = Delta {
            x: i64::from(point.x) - i64::from(self.anchor.x),
            y: i64::from(point.y) - i64::from(self.anchor.y),
        };
        if delta == (Delta { x: 0, y: 0 }) {
            return Ok(None);
        }
        match (self.gesture, self.lock) {
            (Gesture::Draw, Some(lock)) => lock
                .draw(self.anchor, delta)
                .map(|p| p.map(LockedCrop::bounds))
                .map_err(|_| OutsideCrop),
            (Gesture::Resize(handle), Some(lock)) => lock
                .resize(handle, delta)
                .map(|p| p.map(LockedCrop::bounds))
                .map_err(|_| OutsideCrop),
            (Gesture::Draw, None) => Ok(self
                .base
                .draw(self.anchor, delta, false)
                .map(PhotoCrop::crop)),
            (Gesture::Resize(handle), None) => {
                resize_exact(self.base.source_size(), self.base.crop(), handle, delta)
            }
            (Gesture::Move, _) => {
                let crop = self.base.crop();
                let grid = self.base.source_size();
                let x = i64::from(crop.x) + delta.x;
                let y = i64::from(crop.y) + delta.y;
                if x < 0
                    || y < 0
                    || x + i64::from(crop.width) > i64::from(grid.width)
                    || y + i64::from(crop.height) > i64::from(grid.height)
                {
                    // The pointer can still be inside the photo while the
                    // whole translated rectangle would leave it. Cancel,
                    // rather than snapping either axis or retaining a draft.
                    return Err(OutsideCrop);
                }
                Ok(Some(Crop {
                    x: x as u32,
                    y: y as u32,
                    ..crop
                }))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Pointer {
    fit: Rc<Cell<Painted>>,
    drag: Option<Drag>,
}

impl Pointer {
    pub(super) fn editing(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn pending(&self, window: &Window, image_id: usize) -> Option<Crop> {
        let drag = self.drag?;
        (self.fit.get().still_matches(drag) && drag.snap.current_window(window, image_id))
            .then_some(drag.pending)
            .flatten()
    }

    pub(super) fn abort(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(super) fn invalidate(&mut self) -> bool {
        let mut painted = self.fit.get();
        painted.invalidate();
        self.fit.set(painted);
        self.abort()
    }
}

#[derive(Clone)]
pub(super) struct Drawing {
    fit: Rc<Cell<Painted>>,
    owner: WeakEntity<Browser>,
    form_id: Rc<()>,
}

impl Drawing {
    pub(super) fn new(form: &Form, cx: &Context<Browser>) -> Option<Self> {
        Some(Self {
            fit: form.pointer.as_ref()?.fit.clone(),
            owner: cx.entity().downgrade(),
            form_id: form.id.clone(),
        })
    }

    pub(super) fn stage(&self, stage: Div) -> Div {
        let hook = self.clone();
        stage.on_mouse_down(MouseButton::Left, move |event, window, cx| {
            // The down must actually hit the stage, unlike capture of later
            // motion and release. Do not start on a window-activation click.
            if event.first_mouse || event.modifiers.modified() {
                return;
            }
            let _ = hook.owner.update(cx, |browser, cx| {
                browser.crop_draw_begin(&hook.form_id, event, window, cx);
            });
        })
    }

    pub(super) fn has_fit(&self) -> bool {
        self.fit.get().fit.is_some()
    }

    pub(super) fn paint(
        &self,
        window: &mut Window,
        canvas: Bounds<Pixels>,
        target: Option<(Bounds<Pixels>, usize)>,
    ) -> bool {
        let mut painted = self.fit.get();
        let fit = target.and_then(|(photo, image_id)| {
            Fit::visible(
                photo,
                canvas,
                window.content_mask().bounds,
                window.viewport_size(),
                window.scale_factor(),
                image_id,
            )
        });
        let stable = painted.fit == fit;
        painted.observe(fit);
        self.fit.set(painted);
        // Track real in-window capture events regardless of stage hover.
        // X11's own MouseExited event and window activation/bounds observers
        // abort on departure. We never invent a release or infer its point.
        let motion = self.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let _ = motion.owner.update(cx, |browser, cx| {
                    browser.crop_draw_motion(&motion.form_id, event, window, cx);
                });
            }
        });
        let released = self.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let _ = released.owner.update(cx, |browser, cx| {
                    browser.crop_draw_release(&released.form_id, event, window, cx);
                });
            }
        });
        let exited = self.clone();
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                let _ = exited.owner.update(cx, |browser, cx| {
                    browser.invalidate_crop_draw(&exited.form_id, cx);
                });
            }
        });
        let pressed = self.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && event.button != MouseButton::Left {
                let _ = pressed.owner.update(cx, |browser, cx| {
                    browser.abort_crop_draw(&pressed.form_id, cx);
                });
            }
        });
        stable
    }
}

impl Browser {
    fn draw_form(&mut self, id: &Rc<()>) -> Option<&mut Form> {
        let form = self.quick_preview.as_mut()?.crop.as_mut()?;
        (Rc::ptr_eq(id, &form.id)
            && matches!(form.phase, CropPhase::Edit)
            && form.rotation.original())
        .then_some(form)
    }

    pub(super) fn invalidate_crop_draw(&mut self, id: &Rc<()>, cx: &mut Context<Self>) {
        if let Some(pointer) = self.draw_form(id).and_then(|form| form.pointer.as_mut()) {
            if pointer.invalidate() {
                cx.notify();
            }
        }
    }

    pub(super) fn abort_crop_draw(&mut self, id: &Rc<()>, cx: &mut Context<Self>) {
        if self
            .draw_form(id)
            .and_then(|form| form.pointer.as_mut())
            .is_some_and(Pointer::abort)
        {
            cx.notify();
        }
    }

    fn crop_draw_begin(
        &mut self,
        id: &Rc<()>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.current_crop() || self.preview_reader_busy {
            return;
        }
        let Some(form) = self.draw_form(id) else {
            return;
        };
        if form.ratio.open() || !form.commit_locked_bounds(cx) {
            return;
        }
        let lock = form.ratio.lock.map(lock_edit::LockEdit::committed);
        let Some(base) = form.draft(cx).or_else(|| {
            if lock.is_some() {
                return None;
            }
            ImageBounds::new(form.grid.width, form.grid.height).map(PhotoCrop::new)
        }) else {
            return;
        };
        if lock.is_some_and(|lock| lock.bounds() != base.crop()) {
            return;
        }
        let Some(pointer) = form.pointer.as_mut().filter(|pointer| !pointer.editing()) else {
            return;
        };
        let painted = pointer.fit.get();
        let Some(snap) = painted
            .fit
            .filter(|fit| fit.current_window(window, form.source.id.0))
        else {
            return;
        };
        let Some(anchor) = snap.at(base, event.position) else {
            return;
        };
        pointer.drag = Some(Drag {
            snap,
            revision: painted.revision,
            anchor,
            base,
            lock,
            gesture: gesture(snap, base, event.position),
            pending: None,
        });
        form.status.focus(window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    fn crop_draw_motion(
        &mut self,
        id: &Rc<()>,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.current_crop() && !self.preview_reader_busy && !cx.has_active_drag();
        let Some(form) = self.draw_form(id) else {
            return;
        };
        let image_id = form.source.id.0;
        let Some(pointer) = form.pointer.as_mut() else {
            return;
        };
        let Some(mut drag) = pointer.drag.take() else {
            return;
        };
        if current
            && form.ratio.lock.map(lock_edit::LockEdit::committed) == drag.lock
            && event.pressed_button == Some(MouseButton::Left)
            && pointer.fit.get().still_matches(drag)
            && drag.snap.current_window(window, image_id)
            && let Some(point) = drag.snap.at(drag.base, event.position)
            && let Ok(pending) = drag.sample(point)
        {
            drag.pending = pending;
            pointer.drag = Some(drag);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn crop_draw_release(
        &mut self,
        id: &Rc<()>,
        event: &MouseUpEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.current_crop() && !self.preview_reader_busy && !cx.has_active_drag();
        let Some(form) = self.draw_form(id) else {
            return;
        };
        let image_id = form.source.id.0;
        let Some(pointer) = form.pointer.as_mut() else {
            return;
        };
        let Some(drag) = pointer.drag.take() else {
            return;
        };
        if current
            && form.ratio.lock.map(lock_edit::LockEdit::committed) == drag.lock
            && event.button == MouseButton::Left
            && drag.pending.is_some()
            && pointer.fit.get().still_matches(drag)
            && drag.snap.current_window(window, image_id)
            && let Some(point) = drag.snap.at(drag.base, event.position)
            && let Ok(Some(crop)) = drag.sample(point)
        {
            let next_lock = drag.lock.and_then(|lock| {
                let grid = drag.base.source_size();
                LockedCrop::new(
                    ImageBounds::new(grid.width, grid.height)?,
                    lock.ratio(),
                    crop,
                )
            });
            if drag.lock.is_none() || next_lock.is_some() {
                if next_lock.is_some() {
                    pointer.invalidate();
                }
                form.ratio.edited();
                form.ratio.lock = next_lock.map(lock_edit::LockEdit::new);
                form.replace_bounds(crop, cx);
                form.message = None;
            }
        }
        // A press begun on the photo isn't a click on a footer control.
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_requires_whole_visible_image_and_maps_bounded_integer_edges() {
        let photo = Bounds::new(point(px(35.5), px(23.5)), size(px(50.), px(70.)));
        let canvas = Bounds::new(point(px(25.), px(20.)), size(px(75.), px(80.)));
        let viewport = size(px(120.), px(120.));
        let fit = Fit::visible(photo, canvas, canvas, viewport, 1.5, 12).unwrap();
        let base = PhotoCrop::new(ImageBounds::new(100, 140).unwrap());
        assert_eq!(
            fit.at(base, point(px(38.), px(27.))),
            Some(ImagePoint { x: 5, y: 7 })
        );
        assert_eq!(
            fit.at(base, point(px(85.5), px(93.5))),
            Some(ImagePoint { x: 100, y: 140 })
        );
        assert_eq!(fit.at(base, point(px(35.4), px(27.))), None);
        assert!(
            Fit::visible(
                photo,
                canvas,
                Bounds::new(point(px(36.), px(20.)), size(px(64.), px(80.))),
                viewport,
                1.,
                12
            )
            .is_none()
        );
        assert!(Fit::visible(photo, canvas, canvas, size(px(85.), px(120.)), 1., 12).is_none());
        assert!(Fit::visible(photo, canvas, canvas, viewport, f32::NAN, 12).is_none());
        let drag = Drag {
            snap: fit,
            revision: 1,
            anchor: ImagePoint { x: 24, y: 20 },
            base,
            lock: None,
            gesture: Gesture::Draw,
            pending: None,
        };
        assert_eq!(
            drag.sample(ImagePoint { x: 5, y: 7 }),
            Ok(Some(Crop {
                x: 5,
                y: 7,
                width: 19,
                height: 13
            }))
        );
        assert_eq!(drag.sample(drag.anchor), Ok(None));
        let mut painted = Painted::default();
        painted.observe(Some(fit));
        assert!(painted.still_matches(drag));
        painted.observe(Some(fit));
        assert!(painted.still_matches(drag));
        painted.observe(None);
        painted.observe(Some(fit));
        assert!(
            !painted.still_matches(drag),
            "never resurrect an invalid paint"
        );
    }

    #[test]
    fn locked_drag_samples_exact_edges_without_changing_the_free_path() {
        let grid = ImageBounds::new(100, 140).unwrap();
        let base = PhotoCrop::new(grid)
            .set_pixel(Field::Width, 24.)
            .unwrap()
            .set_pixel(Field::Height, 18.)
            .unwrap()
            .set_pixel(Field::Left, 23.)
            .unwrap()
            .set_pixel(Field::Top, 19.)
            .unwrap();
        let photo = Bounds::new(point(px(10.), px(10.)), size(px(100.), px(140.)));
        let lock = LockedCrop::new(
            grid,
            wanderer_gpui::photo_crop::AspectRatio::preset(4, 3).unwrap(),
            base.crop(),
        )
        .unwrap();
        let drag = Drag {
            snap: Fit::visible(photo, photo, photo, size(px(150.), px(170.)), 1., 7).unwrap(),
            revision: 1,
            base,
            lock: Some(lock),
            anchor: ImagePoint { x: 47, y: 28 },
            gesture: Gesture::Resize(Handle::East),
            pending: None,
        };
        let target = ImagePoint { x: 55, y: 60 };
        assert_eq!(
            drag.sample(target),
            Ok(Some(Crop {
                x: 23,
                y: 16,
                width: 32,
                height: 24
            }))
        );
        assert_eq!(
            Drag { lock: None, ..drag }.sample(target),
            Ok(Some(Crop {
                x: 23,
                y: 19,
                width: 32,
                height: 18
            }))
        );
        assert_eq!(drag.sample(ImagePoint { x: 23, y: 60 }), Err(OutsideCrop));
        assert_eq!(
            Drag {
                gesture: Gesture::Move,
                ..drag
            }
            .sample(target),
            Ok(Some(Crop {
                x: 31,
                y: 51,
                width: 24,
                height: 18
            }))
        );
    }

    #[test]
    fn strictly_interior_press_moves_only_non_full_crops_without_clamping() {
        let fit = Fit {
            photo: Bounds::new(point(px(35.), px(20.)), size(px(100.), px(140.))),
            viewport: size(px(200.), px(180.)),
            scale: 1.,
            image_id: 3,
        };
        let full = PhotoCrop::new(ImageBounds::new(100, 140).unwrap());
        let crop = Crop {
            x: 5,
            y: 7,
            width: 19,
            height: 13,
        };
        let base = super::draft(full.source_size(), crop).unwrap();
        assert_eq!(gesture(fit, full, point(px(49.), px(33.))), Gesture::Draw);
        assert_eq!(gesture(fit, base, point(px(40.), px(33.))), Gesture::Draw);
        assert_eq!(gesture(fit, base, point(px(49.), px(27.))), Gesture::Draw);
        assert_eq!(gesture(fit, base, point(px(60.), px(33.))), Gesture::Draw);
        assert_eq!(gesture(fit, base, point(px(49.), px(33.))), Gesture::Move);
        let drag = Drag {
            snap: fit,
            revision: 0,
            base,
            anchor: ImagePoint { x: 14, y: 13 },
            lock: None,
            gesture: Gesture::Move,
            pending: None,
        };
        assert_eq!(drag.sample(drag.anchor), Ok(None));
        assert_eq!(
            drag.sample(ImagePoint { x: 24, y: 25 }),
            Ok(Some(Crop {
                x: 15,
                y: 19,
                ..crop
            }))
        );
        assert_eq!(
            drag.sample(ImagePoint { x: 9, y: 6 }),
            Ok(Some(Crop { x: 0, y: 0, ..crop }))
        );
        assert_eq!(drag.sample(ImagePoint { x: 8, y: 13 }), Err(OutsideCrop));
        assert_eq!(drag.sample(ImagePoint { x: 14, y: 134 }), Err(OutsideCrop));
        assert_eq!(
            drag.sample(ImagePoint { x: 90, y: 133 }),
            Ok(Some(Crop {
                x: 81,
                y: 127,
                ..crop
            }))
        );
    }

    #[test]
    fn grips_exist_only_as_a_whole_disjoint_inward_set() {
        let photo = Bounds::new(point(px(11.5), px(7.25)), size(px(100.), px(140.)));
        let grid = ImageSize {
            width: 100,
            height: 140,
        };
        let crop = Crop {
            x: 20,
            y: 24,
            width: 60,
            height: 80,
        };
        let all = grips(photo, grid, crop, 1.25).unwrap();
        assert_eq!(all.len(), 8);
        let fit = Fit {
            photo,
            viewport: size(px(130.), px(155.)),
            scale: 1.25,
            image_id: 4,
        };
        let base = super::draft(grid, crop).unwrap();
        for (i, grip) in all.iter().enumerate() {
            assert!(encloses(projected(photo, grid, crop), grip.hit));
            assert_eq!(
                gesture(fit, base, grip.hit.center()),
                Gesture::Resize(grip.handle)
            );
            assert_eq!(
                all.iter()
                    .filter(|other| other.hit.contains(&grip.hit.center()))
                    .count(),
                1
            );
            for other in all.iter().skip(i + 1) {
                assert!(
                    grip.hit.right() < other.hit.left()
                        || other.hit.right() < grip.hit.left()
                        || grip.hit.bottom() < other.hit.top()
                        || other.hit.bottom() < grip.hit.top()
                );
            }
        }
        assert!(grips(photo, grid, Crop { width: 43, ..crop }, 1.25).is_none());
        assert!(grips(photo, grid, Crop { height: 19, ..crop }, 1.25).is_none());
        assert!(
            grips(
                photo,
                grid,
                Crop {
                    x: 0,
                    y: 0,
                    width: 100,
                    height: 140
                },
                1.
            )
            .is_none()
        );
        assert!(grips(photo, grid, crop, 0.5).is_none());
        let small = super::draft(grid, Crop { height: 19, ..crop }).unwrap();
        assert_eq!(gesture(fit, small, point(px(41.), px(39.))), Gesture::Move);
    }

    #[test]
    fn all_eight_moves_keep_the_opposite_edges_and_reject_invalid_geometry() {
        use Handle::*;
        let grid = ImageSize {
            width: 100,
            height: 140,
        };
        let crop = Crop {
            x: 20,
            y: 30,
            width: 60,
            height: 80,
        };
        let delta = Delta { x: 5, y: 7 };
        for (handle, (x, y, right, bottom)) in [
            (NorthWest, (25, 37, 80, 110)),
            (North, (20, 37, 80, 110)),
            (NorthEast, (20, 37, 85, 110)),
            (East, (20, 30, 85, 110)),
            (SouthEast, (20, 30, 85, 117)),
            (South, (20, 30, 80, 117)),
            (SouthWest, (25, 30, 80, 117)),
            (West, (25, 30, 80, 110)),
        ] {
            assert_eq!(
                resize_exact(grid, crop, handle, delta),
                Ok(Some(Crop {
                    x,
                    y,
                    width: right - x,
                    height: bottom - y
                }))
            );
        }
        assert_eq!(
            resize_exact(grid, crop, West, Delta { x: -20, y: 0 }),
            Ok(Some(Crop {
                x: 0,
                width: 80,
                ..crop
            }))
        );
        assert_eq!(
            resize_exact(grid, crop, West, Delta { x: 0, y: 50 }),
            Ok(None)
        );
        assert_eq!(
            resize_exact(grid, crop, West, Delta { x: -21, y: 0 }),
            Err(OutsideCrop)
        );
        assert_eq!(
            resize_exact(grid, crop, West, Delta { x: 60, y: 0 }),
            Err(OutsideCrop)
        );
        assert_eq!(
            resize_exact(grid, crop, East, Delta { x: 21, y: 0 }),
            Err(OutsideCrop)
        );
        assert_eq!(
            resize_exact(grid, crop, South, Delta { x: 0, y: 31 }),
            Err(OutsideCrop)
        );
    }
}
