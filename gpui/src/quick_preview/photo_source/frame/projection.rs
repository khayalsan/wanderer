//! Dormant full-grid viewport derivation. A projection is display-only and
//! cannot become a BoundFrame, CropProposal, or destination receipt.
use super::*;

use crate::{
    photo_crop::{ImageBounds, Transform, TransformAction},
    photo_pixels::Pixels,
};
use std::sync::Weak;

const OBSOLETE: &str = "This photo projection is no longer current.";

/// The editor keeps only its current generation. Fresh allocation, not a
/// caller-provided counter or transform equality, distinguishes repeated
/// requests, including when a transform returns to a previous orientation.
pub(super) struct ProjectionGeneration(Arc<Stamp>);

struct Stamp {
    original: Weak<RenderImage>,
    transform: Transform,
    cancelled: AtomicBool,
}

/// One worker input. Cannot be cloned or created from arbitrary pixel bytes.
pub(super) struct ProjectionRequest(Arc<Stamp>);

/// An opaque, not-yet-adopted straight-alpha BGRA viewport (not a new source).
pub(super) struct ProjectedFrame {
    stamp: Arc<Stamp>,
    pixels: Pixels,
}

impl Stamp {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn check(&self, original: &Arc<RenderImage>) -> Result<(), String> {
        if self.stopped() {
            Err(CROP_STOPPED.into())
        } else if !Weak::ptr_eq(&self.original, &Arc::downgrade(original)) {
            Err(OBSOLETE.into())
        } else {
            Ok(())
        }
    }
}

impl ProjectionGeneration {
    pub(super) fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for ProjectionGeneration {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn full_draft(size: ImageSize, descriptor: Transform) -> Option<PhotoCrop> {
    if descriptor.turns >= 4 {
        return None;
    }
    let mut draft = PhotoCrop::new(ImageBounds::new(size.width, size.height)?);
    for _ in 0..descriptor.turns {
        draft = draft.transform_by(TransformAction::RotateClockwise);
    }
    if descriptor.flip_x {
        draft = draft.transform_by(TransformAction::FlipHorizontal);
    }
    if descriptor.flip_y {
        draft = draft.transform_by(TransformAction::FlipVertical);
    }
    Some(draft)
}

impl BoundFrame {
    pub(super) fn request_projection(
        &self,
        transform: Transform,
    ) -> (ProjectionGeneration, ProjectionRequest) {
        let stamp = Arc::new(Stamp {
            original: Arc::downgrade(&self.frame),
            transform,
            cancelled: AtomicBool::new(false),
        });
        (
            ProjectionGeneration(stamp.clone()),
            ProjectionRequest(stamp),
        )
    }

    /// One checked original BGRA plane plus one transformed BGRA plane (each
    /// at most 16,000,000 bytes); no encoder, GPU allocation, or image reread.
    /// Does not account for other results held elsewhere. The future caller
    /// must admit at most one worker and retire superseded projections.
    pub(super) fn project_full(
        &self,
        request: ProjectionRequest,
    ) -> Result<ProjectedFrame, String> {
        let stamp = request.0;
        stamp.check(&self.frame)?;
        if self.frame.frame_count() != 1 {
            return Err(INVALID_CROP.into());
        }
        let dimensions = self.frame.size(0);
        let size = ImageSize {
            width: u32::try_from(dimensions.width.0).map_err(|_| INVALID_CROP)?,
            height: u32::try_from(dimensions.height.0).map_err(|_| INVALID_CROP)?,
        };
        if !within_frame_budget(size.width, size.height) {
            return Err(TOO_LARGE.into());
        }
        let full = full_draft(size, stamp.transform).ok_or(INVALID_CROP)?;
        let target = full.oriented_size();
        if !within_frame_budget(target.width, target.height) {
            return Err(TOO_LARGE.into());
        }
        let bytes = self.frame.as_bytes(0).ok_or(INVALID_CROP)?;
        self.revalidate()?;
        let pixels = transform_crop(
            Plane {
                size,
                layout: Layout::Bgra8,
                bytes,
            },
            full,
            || stamp.stopped(),
        )
        .map_err(|error| match error {
            PixelError::Cancelled => CROP_STOPPED,
            PixelError::AllocationUnavailable => CROP_FAILED,
            PixelError::BudgetExceeded => TOO_LARGE,
            _ => INVALID_CROP,
        })?;
        stamp.check(&self.frame)?;
        self.revalidate()?;
        stamp.check(&self.frame)?;
        Ok(ProjectedFrame { stamp, pixels })
    }

    /// Adoption requires the current generation and exact original frame.
    /// Checks receipt metadata again, not file contents. A caller must still
    /// hold the current UI origin and generation, and discard a result on
    /// any subsequent cancellation or scope change.
    pub(super) fn projection_pixels<'a>(
        &self,
        expected: &ProjectionGeneration,
        projected: &'a ProjectedFrame,
    ) -> Result<&'a Pixels, String> {
        if !Arc::ptr_eq(&expected.0, &projected.stamp) {
            return Err(OBSOLETE.into());
        }
        expected.0.check(&self.frame)?;
        self.revalidate()?;
        expected.0.check(&self.frame)?;
        Ok(&projected.pixels)
    }
}
