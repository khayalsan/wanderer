//! Exact clockwise Crop display, scene witness, and reviewed Save handoff.
use super::rotation_review::{FrozenRotation, PaintEpoch, RotationPaintWitness};
use super::*;
use crate::photo_crop::{Transform, TransformAction};
use crate::quick_preview::photo_source::frame::publish::{CropSaveOutcome, ReviewedCrop};
use gpui::{App, Bounds, Corners, Pixels, Rgba, Size, Window, WindowId, fill, point, px, size};
use std::path::Path;

#[derive(Clone)]
pub struct CropRotationTicket(Arc<ProjectionGeneration>);

pub struct CropRotationWork {
    ticket: CropRotationTicket,
    request: ProjectionRequest,
    draft: PhotoCrop,
    base: PhotoCrop,
}

#[derive(Clone)]
pub struct CropRotation {
    stamp: Arc<Stamp>,
    ticket: CropRotationTicket,
    image: Arc<RenderImage>,
    draft: PhotoCrop,
    base: PhotoCrop,
}

/// Exact identity is never a derivative or transformed Review.
pub enum CropRotationStep {
    Project(CropRotationTicket, CropRotationWork),
    Original,
}

impl CropRotationTicket {
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn accepts(&self, scene: &CropRotation) -> bool {
        Arc::ptr_eq(&self.0, &scene.ticket.0) && !self.0.0.stopped()
    }
}

impl CropRotation {
    pub fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }

    pub fn draft(&self) -> PhotoCrop {
        self.draft
    }

    /// Revoke a displaced scene, not a scene intentionally transferred to
    /// Review. Subsequent turns never reuse this generation.
    pub fn retire(&self) {
        self.ticket.cancel();
    }

    /// Actual GPUI scene paint. Empty/clipped/inactive
    /// canvases cannot mint a proof. This is not a display-server ack.
    pub fn paint_for_review(
        &self,
        window: &mut Window,
        cx: &App,
        canvas: Bounds<Pixels>,
        photo: Bounds<Pixels>,
        scrim: Rgba,
        accent: Rgba,
    ) -> Option<CropRotationPresented> {
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        if cx.compositor_name() != "X11"
            || !window.is_window_active()
            || accent.a != 1.
            || [accent.r, accent.g, accent.b]
                .into_iter()
                .any(|v| !(0. ..=1.).contains(&v))
            || !scale.is_finite()
            || scale <= 0.
            || f32::from(photo.size.width) * scale < 1.
            || f32::from(photo.size.height) * scale < 1.
            || !self.ticket.accepts(self)
        {
            return None;
        }
        let frame = Bounds::new(point(px(0.), px(0.)), viewport);
        if ![canvas, window.content_mask().bounds, frame]
            .into_iter()
            .all(|limit| {
                limit.left() <= photo.left()
                    && limit.right() >= photo.right()
                    && limit.top() <= photo.top()
                    && limit.bottom() >= photo.bottom()
            })
        {
            return None;
        }
        let grid = self.draft.oriented_size();
        let frame_size = self.image.size(0);
        if self.image.frame_count() != 1
            || frame_size.width.0 != grid.width as i32
            || frame_size.height.0 != grid.height as i32
        {
            return None;
        }
        let crop = self.draft.crop();
        let sx = f32::from(photo.size.width) / grid.width as f32;
        let sy = f32::from(photo.size.height) / grid.height as f32;
        let selected = Bounds::new(
            photo.origin + point(px(crop.x as f32 * sx), px(crop.y as f32 * sy)),
            size(px(crop.width as f32 * sx), px(crop.height as f32 * sy)),
        );
        if f32::from(selected.size.width) * scale < 1.
            || f32::from(selected.size.height) * scale < 1.
        {
            return None;
        }
        window
            .paint_image(
                canvas,
                photo,
                Corners::all(px(0.)),
                self.image.clone(),
                0,
                false,
            )
            .ok()?;
        for (left, top, right, bottom) in [
            (photo.left(), photo.top(), photo.right(), selected.top()),
            (
                photo.left(),
                selected.bottom(),
                photo.right(),
                photo.bottom(),
            ),
            (
                photo.left(),
                selected.top(),
                selected.left(),
                selected.bottom(),
            ),
            (
                selected.right(),
                selected.top(),
                photo.right(),
                selected.bottom(),
            ),
        ] {
            if left < right && top < bottom {
                window.paint_quad(fill(
                    Bounds::from_corners(point(left, top), point(right, bottom)),
                    scrim,
                ));
            }
        }
        window.paint_quad(
            fill(selected, gpui::rgba(0))
                .border_widths(px(1.))
                .border_color(accent),
        );
        let epoch = Arc::new(AtomicBool::new(false));
        Some(CropRotationPresented {
            window: window.window_handle().window_id(),
            viewport,
            scale,
            witness: RotationPaintWitness {
                epoch,
                generation: self.ticket.0.clone(),
                stamp: self.stamp.clone(),
                painted_size: grid,
                painted_draft: self.draft,
            },
        })
    }
}

/// One measured, revocable scene. The caller must replace/revoke on every
/// new scene, resize, activation loss, or selection change.
pub struct CropRotationPresented {
    window: WindowId,
    viewport: Size<Pixels>,
    scale: f32,
    witness: RotationPaintWitness,
}

#[derive(Clone)]
pub struct CropRotationEpoch(Arc<AtomicBool>);

impl CropRotationEpoch {
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn current(&self) -> bool {
        !self.0.load(Ordering::Relaxed)
    }

    pub fn revoke(&self) {
        PaintEpoch(self.0.clone()).invalidate();
    }
}

impl CropRotationPresented {
    pub fn epoch(&self) -> CropRotationEpoch {
        CropRotationEpoch(self.witness.epoch.clone())
    }

    /// Observational only: a repeat can only begin from its own fully
    /// painted current scene. This does not consume or mint a Review permit.
    pub fn current_for(&self, scene: &CropRotation, window: &Window, cx: &App) -> bool {
        self.epoch().current()
            && scene.ticket.accepts(scene)
            && Arc::ptr_eq(&self.witness.stamp, &scene.stamp)
            && Arc::ptr_eq(&self.witness.generation, &scene.ticket.0)
            && self.witness.painted_draft == scene.draft
            && self.witness.painted_size == scene.draft.oriented_size()
            && self.witness.stamp.transform == scene.draft.transform()
            && cx.compositor_name() == "X11"
            && window.is_window_active()
            && self.window == window.window_handle().window_id()
            && self.viewport == window.viewport_size()
            && self.scale == window.scale_factor()
    }

    pub(in crate::quick_preview) fn freeze(
        self,
        original: &BoundFrame,
        window: &Window,
        cx: &App,
    ) -> Result<CropRotationReviewWork, String> {
        if cx.compositor_name() != "X11"
            || !window.is_window_active()
            || self.window != window.window_handle().window_id()
            || self.viewport != window.viewport_size()
            || self.scale != window.scale_factor()
        {
            return Err(OBSOLETE.into());
        }
        let saved_epoch = self.epoch();
        let epoch = PaintEpoch(self.witness.epoch.clone());
        let draft = self.witness.painted_draft;
        FrozenRotation::freeze(original, &epoch, Some(self.witness), draft).map(|frozen| {
            CropRotationReviewWork {
                frozen,
                scene: WindowStamp {
                    window: self.window,
                    viewport: self.viewport,
                    scale: self.scale,
                },
                epoch: saved_epoch,
                size: ImageSize {
                    width: draft.crop().width,
                    height: draft.crop().height,
                },
            }
        })
    }
}

pub struct CropRotationReviewWork {
    frozen: FrozenRotation,
    scene: WindowStamp,
    epoch: CropRotationEpoch,
    size: ImageSize,
}

struct WindowStamp {
    window: WindowId,
    viewport: Size<Pixels>,
    scale: f32,
}

impl WindowStamp {
    fn current(&self, window: &Window, cx: &App) -> bool {
        cx.compositor_name() == "X11"
            && window.is_window_active()
            && self.window == window.window_handle().window_id()
            && self.viewport == window.viewport_size()
            && self.scale == window.scale_factor()
    }
}

pub struct ReviewedRotation {
    reviewed: ReviewedCrop,
    scene: WindowStamp,
    epoch: CropRotationEpoch,
    size: ImageSize,
    literal: String,
}

impl CropRotationReviewWork {
    pub(in crate::quick_preview) fn run(
        self,
        original: BoundFrame,
        name: &str,
        stop: &AtomicBool,
    ) -> Result<ReviewedRotation, String> {
        let reviewed = self.frozen.review(original, name, stop)?;
        Ok(ReviewedRotation {
            reviewed,
            scene: self.scene,
            epoch: self.epoch,
            size: self.size,
            literal: name.into(),
        })
    }
}

impl ReviewedRotation {
    pub fn destination(&self) -> &Path {
        self.reviewed.destination()
    }

    pub fn size(&self) -> ImageSize {
        self.size
    }

    /// One explicit confirmation, not the earlier paint or Review input.
    /// It cannot retarget the reviewed name or create any other file.
    pub fn confirm(
        self,
        window: &Window,
        cx: &App,
        literal: &str,
    ) -> Result<RotationSavePermit, String> {
        if !self.epoch.current()
            || !self.scene.current(window, cx)
            || self.literal != literal
            || self.reviewed.destination().file_name() != Some(literal.as_ref())
        {
            return Err(OBSOLETE.into());
        }
        Ok(RotationSavePermit {
            reviewed: self.reviewed,
            epoch: self.epoch,
        })
    }
}

pub struct RotationSavePermit {
    reviewed: ReviewedCrop,
    epoch: CropRotationEpoch,
}

impl RotationSavePermit {
    pub fn save(self) -> Result<CropSaveOutcome, String> {
        self.reviewed.apply(&self.epoch.0)
    }
}

impl BoundFrame {
    pub(in crate::quick_preview) fn prepare_rotation(
        &self,
        before: PhotoCrop,
    ) -> Result<(CropRotationTicket, CropRotationWork), String> {
        self.prepare_original_transform(before, TransformAction::RotateClockwise)
    }

    pub(in crate::quick_preview) fn prepare_horizontal_flip(
        &self,
        before: PhotoCrop,
    ) -> Result<(CropRotationTicket, CropRotationWork), String> {
        self.prepare_original_transform(before, TransformAction::FlipHorizontal)
    }

    pub(in crate::quick_preview) fn prepare_vertical_flip(
        &self,
        before: PhotoCrop,
    ) -> Result<(CropRotationTicket, CropRotationWork), String> {
        self.prepare_original_transform(before, TransformAction::FlipVertical)
    }

    fn prepare_original_transform(
        &self,
        before: PhotoCrop,
        action: TransformAction,
    ) -> Result<(CropRotationTicket, CropRotationWork), String> {
        if before.transform() != Transform::default() || before.aspect().is_some() {
            return Err(INVALID_CROP.into());
        }
        let original = self.frame.size(0);
        let size = ImageSize {
            width: u32::try_from(original.width.0).map_err(|_| INVALID_CROP)?,
            height: u32::try_from(original.height.0).map_err(|_| INVALID_CROP)?,
        };
        if before.source_size() != size {
            return Err(INVALID_CROP.into());
        }
        let draft = before
            .transform_by(action)
            .canonical_checked_pose()
            .ok_or(INVALID_CROP)?;
        Ok(self.rotation_work(before, draft))
    }

    pub(in crate::quick_preview) fn prepare_next_projection(
        &self,
        scene: &CropRotation,
        action: TransformAction,
    ) -> Result<CropRotationStep, String> {
        self.revalidate_projection(&scene.ticket.0, &scene.stamp)?;
        if scene.draft.canonical_checked_pose() != Some(scene.draft)
            || scene.draft.transform() == Transform::default()
            || scene.draft.aspect().is_some()
            || scene.draft.transform() != scene.stamp.transform
        {
            return Err(INVALID_CROP.into());
        }
        let draft = scene
            .draft
            .transform_by(action)
            .canonical_checked_pose()
            .ok_or(INVALID_CROP)?;
        if draft.transform() == Transform::default() {
            if draft != scene.base {
                return Err(INVALID_CROP.into());
            }
            return Ok(CropRotationStep::Original);
        }
        let (ticket, work) = self.rotation_work(scene.base, draft);
        Ok(CropRotationStep::Project(ticket, work))
    }

    fn rotation_work(
        &self,
        base: PhotoCrop,
        draft: PhotoCrop,
    ) -> (CropRotationTicket, CropRotationWork) {
        let (generation, request) = self.request_projection(draft.transform());
        let ticket = CropRotationTicket(Arc::new(generation));
        (
            ticket.clone(),
            CropRotationWork {
                ticket,
                request,
                draft,
                base,
            },
        )
    }

    pub(in crate::quick_preview) fn run_rotation(
        &self,
        work: CropRotationWork,
    ) -> Result<CropRotation, String> {
        let CropRotationWork {
            ticket,
            request,
            draft,
            base,
        } = work;
        let projected = self.project_full(request)?;
        let render = self.take_projection_render(&ticket.0, projected)?;
        let image = self.projection_render_image(&ticket.0, &render)?.clone();
        Ok(CropRotation {
            stamp: render.stamp.clone(),
            ticket,
            image,
            draft,
            base,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        photo_crop::{Field, ImageBounds},
        quick_preview::photo_source::frame::tests::{Fixture, decode, png},
    };

    #[test]
    fn horizontal_flip_only_projects_a_checked_original_once() {
        let bytes = png(140, 100, &vec![0; 140 * 100 * 4], true, false);
        let fixture = Fixture::new("Synthetic.png", &bytes);
        let original = decode(fixture.prepare()).unwrap();
        let other_read = decode(fixture.prepare()).unwrap();
        let base = PhotoCrop::new(ImageBounds::new(100, 140).unwrap())
            .set_pixel(Field::Width, 23.)
            .unwrap()
            .set_pixel(Field::Height, 31.)
            .unwrap()
            .set_pixel(Field::Left, 12.)
            .unwrap()
            .set_pixel(Field::Top, 19.)
            .unwrap();
        crate::quick_preview::RASTER_READS.with(|reads| reads.set(0));
        let (ticket, work) = original.prepare_horizontal_flip(base).unwrap();
        let (_, wrong_work) = original.prepare_horizontal_flip(base).unwrap();
        assert!(other_read.run_rotation(wrong_work).is_err());
        let scene = original.run_rotation(work).unwrap();
        assert!(ticket.accepts(&scene));
        let draft = scene.draft();
        assert_eq!(
            draft.transform(),
            Transform {
                turns: 0,
                flip_x: true,
                flip_y: false
            }
        );
        let crop = draft.crop();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (65, 19, 23, 31));
        assert_eq!(scene.base, base);
        assert!(original.prepare_horizontal_flip(draft).is_err());
        assert!(matches!(
            original
                .prepare_next_projection(&scene, TransformAction::FlipHorizontal)
                .unwrap(),
            CropRotationStep::Original,
        ));
        let mut displaced_base = scene.clone();
        displaced_base.base = base.set_pixel(Field::Left, 13.).unwrap();
        assert!(
            original
                .prepare_next_projection(&displaced_base, TransformAction::FlipHorizontal)
                .is_err()
        );

        let (cancel, work) = original.prepare_horizontal_flip(base).unwrap();
        cancel.cancel();
        assert!(original.run_rotation(work).is_err());
        crate::quick_preview::RASTER_READS.with(|reads| assert_eq!(reads.get(), 0));
    }

    #[test]
    fn vertical_projection_keeps_its_checked_original_and_returns_exact_identity() {
        let bytes = png(140, 100, &vec![0; 140 * 100 * 4], true, false);
        let fixture = Fixture::new("Synthetic.png", &bytes);
        let original = decode(fixture.prepare()).unwrap();
        let other_read = decode(fixture.prepare()).unwrap();
        let base = PhotoCrop::new(ImageBounds::new(100, 140).unwrap())
            .set_pixel(Field::Width, 23.)
            .unwrap()
            .set_pixel(Field::Height, 31.)
            .unwrap()
            .set_pixel(Field::Left, 12.)
            .unwrap()
            .set_pixel(Field::Top, 19.)
            .unwrap();
        let (ticket, work) = original.prepare_vertical_flip(base).unwrap();
        let (_, wrong_work) = original.prepare_vertical_flip(base).unwrap();
        assert!(other_read.run_rotation(wrong_work).is_err());
        let scene = original.run_rotation(work).unwrap();
        assert!(ticket.accepts(&scene));
        let draft = scene.draft();
        assert_eq!(
            draft.transform(),
            Transform {
                turns: 0,
                flip_x: false,
                flip_y: true
            }
        );
        let crop = draft.crop();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (12, 90, 23, 31));
        assert_eq!(scene.base, base);
        assert!(original.prepare_vertical_flip(draft).is_err());
        assert!(original.prepare_horizontal_flip(draft).is_err());
        assert!(matches!(
            original
                .prepare_next_projection(&scene, TransformAction::FlipVertical)
                .unwrap(),
            CropRotationStep::Original,
        ));
        let (cancel, work) = original.prepare_vertical_flip(base).unwrap();
        cancel.cancel();
        assert!(original.run_rotation(work).is_err());
    }

    #[test]
    fn repeated_turns_keep_the_sealed_original_and_restore_exact_identity() {
        let bytes = png(140, 100, &vec![0; 140 * 100 * 4], true, false);
        let fixture = Fixture::new("Synthetic.png", &bytes);
        let original = decode(fixture.prepare()).unwrap();
        let other_read = decode(fixture.prepare()).unwrap();
        let base = PhotoCrop::new(ImageBounds::new(100, 140).unwrap())
            .set_pixel(Field::Width, 23.)
            .unwrap()
            .set_pixel(Field::Height, 31.)
            .unwrap()
            .set_pixel(Field::Left, 12.)
            .unwrap()
            .set_pixel(Field::Top, 19.)
            .unwrap();
        let (first_ticket, work) = original.prepare_rotation(base).unwrap();
        let mut scene = original.run_rotation(work).unwrap();
        assert!(first_ticket.accepts(&scene));
        assert!(original.prepare_rotation(scene.draft()).is_err());
        assert!(
            other_read
                .prepare_next_projection(&scene, TransformAction::RotateClockwise)
                .is_err()
        );
        crate::quick_preview::RASTER_READS.with(|reads| reads.set(0));
        for expected in [(65, 90, 23, 31), (19, 65, 31, 23)] {
            let old_id = scene.image().id;
            let CropRotationStep::Project(ticket, work) = original
                .prepare_next_projection(&scene, TransformAction::RotateClockwise)
                .unwrap()
            else {
                panic!("quarter-turn skipped a projection");
            };
            scene = original.run_rotation(work).unwrap();
            assert!(ticket.accepts(&scene));
            assert!(!first_ticket.accepts(&scene));
            assert_ne!(scene.image().id, old_id);
            let r = scene.draft().crop();
            assert_eq!((r.x, r.y, r.width, r.height), expected);
        }
        assert!(matches!(
            original
                .prepare_next_projection(&scene, TransformAction::RotateClockwise)
                .unwrap(),
            CropRotationStep::Original
        ));
        assert_ne!(scene.image().id, original.frame().id);
        crate::quick_preview::RASTER_READS.with(|reads| assert_eq!(reads.get(), 0));

        let (_, first_work) = original.prepare_rotation(base).unwrap();
        let first_scene = original.run_rotation(first_work).unwrap();
        let CropRotationStep::Project(canceled, repeat_work) = original
            .prepare_next_projection(&first_scene, TransformAction::RotateClockwise)
            .unwrap()
        else {
            panic!("expected a repeated worker");
        };
        first_scene.retire();
        canceled.cancel();
        assert!(original.run_rotation(repeat_work).is_err());
        assert!(
            original
                .prepare_next_projection(&first_scene, TransformAction::RotateClockwise)
                .is_err()
        );

        let (cancel, work) = original.prepare_rotation(base).unwrap();
        let scene = original.run_rotation(work).unwrap();
        cancel.cancel();
        assert!(
            original
                .prepare_next_projection(&scene, TransformAction::RotateClockwise)
                .is_err()
        );
        assert_eq!(std::fs::read(&fixture.source).unwrap(), bytes);
        assert_eq!(
            std::fs::read_dir(fixture.source.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
    }
}
