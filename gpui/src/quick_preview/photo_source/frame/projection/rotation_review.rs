//! One-use transformed Review gate. The active X11 scene must paint both
//! image and outline; owning a projection is not a paint witness. The
//! synthetic constructor below exists only in tests. Review never saves.
use super::*;
use crate::quick_preview::photo_source::frame::publish::{ReviewedCrop, leaf_name};

const NOT_PRESENTED: &str = "The rotated crop has not been painted in its current view.";

pub(super) struct PaintEpoch(pub(super) Arc<AtomicBool>);

impl PaintEpoch {
    pub(super) fn invalidate(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn current_presentation(epoch: &AtomicBool) -> Result<(), String> {
    if epoch.load(Ordering::Relaxed) {
        Err(NOT_PRESENTED.into())
    } else {
        Ok(())
    }
}

pub(super) struct RotationPaintWitness {
    pub(super) epoch: Arc<AtomicBool>,
    pub(super) generation: Arc<ProjectionGeneration>,
    pub(super) stamp: Arc<Stamp>,
    pub(super) painted_size: ImageSize,
    pub(super) painted_draft: PhotoCrop,
}

pub(super) struct FrozenRotation {
    epoch: Arc<AtomicBool>,
    generation: Arc<ProjectionGeneration>,
    draft: PhotoCrop,
}

impl FrozenRotation {
    pub(super) fn freeze(
        original: &BoundFrame,
        current: &PaintEpoch,
        observed: Option<RotationPaintWitness>,
        requested: PhotoCrop,
    ) -> Result<Self, String> {
        let RotationPaintWitness {
            epoch,
            generation,
            stamp,
            painted_size,
            painted_draft,
        } = observed.ok_or(NOT_PRESENTED)?;
        if !Arc::ptr_eq(&current.0, &epoch)
            || requested != painted_draft
            || requested.transform() != stamp.transform
            || requested.oriented_size() != painted_size
        {
            return Err(NOT_PRESENTED.into());
        }
        let transform = requested.transform();
        let source = original.frame.size(0);
        let original_size = ImageSize {
            width: u32::try_from(source.width.0).map_err(|_| INVALID_CROP)?,
            height: u32::try_from(source.height.0).map_err(|_| INVALID_CROP)?,
        };
        let crop = requested.crop();
        // Admit only the exact no-composition transforms exposed by the
        // checked Crop scene. Continue refusing mirrors with any rotation
        // or a second mirror axis, even with a matching projected frame.
        let supported = matches!(
            (transform.turns, transform.flip_x, transform.flip_y),
            (0..=3, false, false) | (0, true, false) | (0, false, true)
        );
        if !supported
            || requested.aspect().is_some()
            || requested.source_size() != original_size
            || !within_frame_budget(original_size.width, original_size.height)
            || !within_frame_budget(painted_size.width, painted_size.height)
            || crop.width == 0
            || crop.height == 0
            || crop
                .x
                .checked_add(crop.width)
                .is_none_or(|right| right > painted_size.width)
            || crop
                .y
                .checked_add(crop.height)
                .is_none_or(|bottom| bottom > painted_size.height)
        {
            return Err(INVALID_CROP.into());
        }
        current_presentation(&epoch)?;
        original.revalidate_projection(&generation, &stamp)?;
        current_presentation(&epoch)?;
        Ok(Self {
            epoch,
            generation,
            draft: requested,
        })
    }

    fn propose(self, original: BoundFrame, stop: &AtomicBool) -> Result<CropProposal, String> {
        // Exact same sealed original must be present at the worker. A rotated
        // viewport or a new decode of the same file cannot stand in for it.
        checkpoint(stop)?;
        current_presentation(&self.epoch)?;
        self.generation.0.check(&original.frame)?;
        let proposal = original.propose_crop(self.draft, stop)?;
        self.generation.0.check(proposal.original.frame())?;
        current_presentation(&self.epoch)?;
        checkpoint(stop)?;
        Ok(proposal)
    }

    pub(super) fn review(
        self,
        original: BoundFrame,
        name: &str,
        stop: &AtomicBool,
    ) -> Result<ReviewedCrop, String> {
        leaf_name(name)?;
        let epoch = self.epoch.clone();
        let proposal = self.propose(original, stop)?;
        current_presentation(&epoch)?;
        checkpoint(stop)?;
        let reviewed = proposal.review_destination(name)?;
        current_presentation(&epoch)?;
        checkpoint(stop)?;
        Ok(reviewed)
    }
}

#[cfg(test)]
mod tests {
    mod synthetic_save;
    use super::*;
    use crate::photo_crop::Field;
    use crate::quick_preview::photo_source::frame::tests::{Fixture, decode, decode_proposal, png};
    use std::fs;

    impl PaintEpoch {
        fn synthetic() -> Self {
            Self(Arc::new(AtomicBool::new(false)))
        }
    }

    impl RotationPaintWitness {
        // Synthesizes only the paint fact. The stamped derivative below is
        // the actual checked projection result, not fabricated by the test.
        fn synthetic(
            original: &BoundFrame,
            epoch: &PaintEpoch,
            generation: ProjectionGeneration,
            rendered: &ProjectedRender,
            painted_draft: PhotoCrop,
        ) -> Self {
            let image = original
                .projection_render_image(&generation, rendered)
                .unwrap();
            let size = image.size(0);
            RotationPaintWitness {
                epoch: epoch.0.clone(),
                generation: Arc::new(generation),
                stamp: rendered.stamp.clone(),
                painted_size: ImageSize {
                    width: size.width.0.try_into().unwrap(),
                    height: size.height.0.try_into().unwrap(),
                },
                painted_draft,
            }
        }
    }

    const PIXELS: [[u8; 4]; 6] = [
        [11, 21, 31, 0],
        [12, 22, 32, 128],
        [13, 23, 33, 255],
        [14, 24, 34, 90],
        [15, 25, 35, 0],
        [16, 26, 36, 250],
    ];

    fn fixture() -> Fixture {
        Fixture::new(
            "Original.png",
            &png(3, 2, PIXELS.as_flattened(), true, false),
        )
    }

    fn rotated() -> PhotoCrop {
        PhotoCrop::new(ImageBounds::new(2, 3).unwrap())
            .set_pixel(Field::Width, 1.)
            .unwrap()
            .set_pixel(Field::Height, 2.)
            .unwrap()
            .set_pixel(Field::Left, 1.)
            .unwrap()
            .transform_by(TransformAction::RotateClockwise)
    }

    fn witness(
        original: &BoundFrame,
        epoch: &PaintEpoch,
        draft: PhotoCrop,
    ) -> Option<RotationPaintWitness> {
        let (generation, work) = original.request_projection(draft.transform());
        let projected = original.project_full(work).unwrap();
        let rendered = original
            .take_projection_render(&generation, projected)
            .unwrap();
        Some(RotationPaintWitness::synthetic(
            original, epoch, generation, &rendered, draft,
        ))
    }

    #[test]
    fn rotated_review_freezes_exact_rect_from_original_and_creates_no_destination() {
        let f = fixture();
        let data = fs::read(&f.source).unwrap();
        let draft = rotated();
        let epoch = PaintEpoch::synthetic();
        let original = decode(f.prepare()).unwrap();
        let painted = witness(&original, &epoch, draft);
        let ready = FrozenRotation::freeze(&original, &epoch, painted, draft).unwrap();
        let proposal = ready.propose(original, &AtomicBool::new(false)).unwrap();
        // Input is A B C / D E F; EXIF=6 then one display turn makes
        // F E D / C B A. Old right/top 1x2 crop is now x=1/y=1 2x1.
        let crop = proposal.draft().crop();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (1, 1, 2, 1));
        assert_eq!(
            decode_proposal(&proposal),
            [PIXELS[1], PIXELS[0]].as_flattened()
        );

        let original = decode(f.prepare()).unwrap();
        let ready =
            FrozenRotation::freeze(&original, &epoch, witness(&original, &epoch, draft), draft)
                .unwrap();
        let receipt = ready
            .review(original, "Crop copy.png", &AtomicBool::new(false))
            .unwrap();
        assert_eq!(
            receipt.destination(),
            f.source.with_file_name("Crop copy.png")
        );
        assert!(!receipt.destination().exists());
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
        assert_eq!(fs::read(&f.source).unwrap(), data);
    }

    #[test]
    fn rotated_review_refuses_obsolete_overlay_unpainted_match_and_other_sources() {
        let f = fixture();
        let original = decode(f.prepare()).unwrap();
        let other = decode(f.prepare()).unwrap();
        let epoch = PaintEpoch::synthetic();
        let stale = PaintEpoch::synthetic();
        let draft = rotated();
        let other_rect = draft.set_pixel(Field::Width, 1.).unwrap();
        let (generation, work) = original.request_projection(draft.transform());
        let rendered = original
            .take_projection_render(&generation, original.project_full(work).unwrap())
            .unwrap();
        // Possession of the actual render result/working generation still
        // does not carry a witness, even when its transform is the right one.
        assert!(
            matches!(FrozenRotation::freeze(&original, &epoch, None, draft),
            Err(message) if message == NOT_PRESENTED)
        );
        drop(rendered);
        drop(generation);

        assert!(
            FrozenRotation::freeze(&original, &epoch, witness(&original, &stale, draft), draft)
                .is_err()
        );
        assert!(
            FrozenRotation::freeze(
                &original,
                &epoch,
                witness(&original, &epoch, draft),
                other_rect
            )
            .is_err()
        );
        assert!(
            FrozenRotation::freeze(&other, &epoch, witness(&original, &epoch, draft), draft)
                .is_err()
        );

        let matching = witness(&original, &epoch, draft);
        assert!(
            FrozenRotation::freeze(&original, &epoch, matching, draft)
                .unwrap()
                .review(other, "No.png", &AtomicBool::new(false))
                .is_err()
        );
    }

    #[test]
    fn horizontal_review_outputs_only_exact_original_pixels_without_publishing() {
        let f = fixture();
        let data = fs::read(&f.source).unwrap();
        let original = decode(f.prepare()).unwrap();
        let epoch = PaintEpoch::synthetic();
        let draft = PhotoCrop::new(crate::photo_crop::ImageBounds::new(2, 3).unwrap())
            .set_pixel(Field::Width, 1.)
            .unwrap()
            .set_pixel(Field::Height, 2.)
            .unwrap()
            .set_pixel(Field::Left, 1.)
            .unwrap()
            .transform_by(TransformAction::FlipHorizontal);
        let painted = witness(&original, &epoch, draft);
        let ready = FrozenRotation::freeze(&original, &epoch, painted, draft).unwrap();
        let proposal = ready.propose(original, &AtomicBool::new(false)).unwrap();
        // EXIF=6: D A / E B / F C becomes A D / B E / C F. Right-top
        // selection becomes left-top, including hidden and partial alpha.
        let crop = proposal.draft().crop();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (0, 0, 1, 2));
        assert_eq!(
            decode_proposal(&proposal),
            [PIXELS[0], PIXELS[1]].as_flattened()
        );
        assert_eq!(fs::read(&f.source).unwrap(), data);
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn vertical_review_outputs_exact_original_pixels_without_publishing() {
        let f = fixture();
        let data = fs::read(&f.source).unwrap();
        let original = decode(f.prepare()).unwrap();
        let epoch = PaintEpoch::synthetic();
        let draft = PhotoCrop::new(crate::photo_crop::ImageBounds::new(2, 3).unwrap())
            .set_pixel(Field::Width, 1.)
            .unwrap()
            .set_pixel(Field::Height, 2.)
            .unwrap()
            .set_pixel(Field::Left, 1.)
            .unwrap()
            .transform_by(TransformAction::FlipVertical);
        let painted = witness(&original, &epoch, draft);
        let ready = FrozenRotation::freeze(&original, &epoch, painted, draft).unwrap();
        let proposal = ready.propose(original, &AtomicBool::new(false)).unwrap();
        // EXIF=6: D A / E B / F C becomes F C / E B / D A.
        let crop = proposal.draft().crop();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (1, 1, 1, 2));
        assert_eq!(
            decode_proposal(&proposal),
            [PIXELS[1], PIXELS[0]].as_flattened()
        );
        assert_eq!(fs::read(&f.source).unwrap(), data);
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn rotated_review_refuses_an_epoch_invalidated_after_freeze() {
        let f = fixture();
        let original = decode(f.prepare()).unwrap();
        let epoch = PaintEpoch::synthetic();
        let draft = rotated();
        let painted = witness(&original, &epoch, draft);
        let frozen = FrozenRotation::freeze(&original, &epoch, painted, draft).unwrap();
        // A view owner can invalidate the epoch after handing the lone
        // frozen receipt to its worker. Merely retaining it isn't approval.
        epoch.invalidate();
        assert!(
            matches!(frozen.review(original, "No copy.png", &AtomicBool::new(false)),
            Err(err) if err == NOT_PRESENTED)
        );
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn rotated_review_refuses_unsupported_transform_cancel_bad_name_and_replaced_source() {
        let f = fixture();
        let epoch = PaintEpoch::synthetic();
        let original = decode(f.prepare()).unwrap();
        let draft = rotated();
        let flip = draft.transform_by(TransformAction::FlipHorizontal);
        let aspect = draft
            .choose_aspect(crate::photo_crop::AspectRatio::preset(1, 1))
            .unwrap();
        let rotated_vertical = draft.transform_by(TransformAction::FlipVertical);
        let two_axes = PhotoCrop::new(crate::photo_crop::ImageBounds::new(2, 3).unwrap())
            .transform_by(TransformAction::FlipVertical)
            .transform_by(TransformAction::FlipHorizontal);
        for unsupported in [flip, rotated_vertical, two_axes, aspect] {
            assert!(
                FrozenRotation::freeze(
                    &original,
                    &epoch,
                    witness(&original, &epoch, unsupported),
                    unsupported
                )
                .is_err()
            );
        }
        let stopped = witness(&original, &epoch, draft).unwrap();
        stopped.generation.cancel();
        assert!(FrozenRotation::freeze(&original, &epoch, Some(stopped), draft).is_err());

        for (name, stop) in [("Interrupted.png", true), ("../Elsewhere.png", false)] {
            let original = decode(f.prepare()).unwrap();
            let frozen =
                FrozenRotation::freeze(&original, &epoch, witness(&original, &epoch, draft), draft)
                    .unwrap();
            assert!(
                frozen
                    .review(original, name, &AtomicBool::new(stop))
                    .is_err()
            );
        }

        let frozen =
            FrozenRotation::freeze(&original, &epoch, witness(&original, &epoch, draft), draft)
                .unwrap();
        let bytes = fs::read(&f.source).unwrap();
        fs::rename(&f.source, f.source.with_file_name("Replaced.png")).unwrap();
        fs::write(&f.source, &bytes).unwrap();
        assert!(
            frozen
                .review(original, "Refuse.png", &AtomicBool::new(false))
                .is_err()
        );
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 2);
    }
}
