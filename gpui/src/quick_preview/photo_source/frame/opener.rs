//! Read-only bridge from a checked ordinary photo opener. A normal preview
//! keeps its existing fallback, and only the exact decoder result can carry
//! crop provenance. The public workflow moves that sealed frame through an
//! explicit no-write review and a one-use, sibling-only Save.
#[cfg(feature = "dev-crop-scene")]
pub use super::projection::dev_scene::{
    DevCropPresented, DevCropReviewEpoch, DevCropReviewSummary, DevCropReviewWork, DevCropScene,
    DevCropSceneTicket, DevCropSceneWork,
};
pub use super::projection::rotation_scene::{
    CropRotation, CropRotationEpoch, CropRotationPresented, CropRotationReviewWork,
    CropRotationStep, CropRotationTicket, CropRotationWork, ReviewedRotation, RotationSavePermit,
};
pub use super::publish::CropSaveOutcome;
use super::{
    super::read_preview_with_receipt,
    Admission, BoundFrame, SourceReceipt, checkpoint, decode_image,
    publish::{ReviewedCrop, leaf_name},
};
use crate::{
    image_preview,
    navigation::Row,
    photo_crop::{ImageSize, PhotoCrop, Transform, TransformAction},
    quick_preview::{Data, browse, neighbor_eligible},
};
use gpui::{App, Image, RenderImage, SvgRenderer, Window};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// The library keeps receipt construction and crop pixels sealed. Preview
/// paints this exact Arc; the review consumes this only from the opener.
pub struct CheckedCropFrame(BoundFrame);

impl CheckedCropFrame {
    pub fn image(&self) -> &Arc<RenderImage> {
        self.0.frame()
    }

    #[cfg(feature = "dev-crop-scene")]
    pub fn prepare_dev_scene(
        &self,
        before: PhotoCrop,
    ) -> Result<(DevCropSceneTicket, DevCropSceneWork), String> {
        let (ticket, work) = self.prepare_rotation(before)?;
        Ok((DevCropSceneTicket(ticket), DevCropSceneWork(work)))
    }

    #[cfg(feature = "dev-crop-scene")]
    pub fn run_dev_scene(self, work: DevCropSceneWork) -> (Self, Result<DevCropScene, String>) {
        let (original, scene) = self.run_rotation(work.0);
        (original, scene.map(DevCropScene))
    }

    #[cfg(feature = "dev-crop-scene")]
    pub fn dev_scene_source_current(&self) -> bool {
        self.rotation_source_current()
    }

    #[cfg(feature = "dev-crop-scene")]
    pub fn freeze_dev_review(
        &self,
        painted: DevCropPresented,
        window: &gpui::Window,
        cx: &gpui::App,
    ) -> Result<DevCropReviewWork, String> {
        self.freeze_rotation(painted.0, window, cx)
            .map(DevCropReviewWork)
    }

    #[cfg(feature = "dev-crop-scene")]
    pub fn review_dev_scene(
        self,
        work: DevCropReviewWork,
        name: &str,
        stop: &AtomicBool,
    ) -> Result<DevCropReviewSummary, String> {
        let reviewed = self.review_rotation(work.0, name, stop)?;
        Ok(DevCropReviewSummary {
            destination: reviewed.destination().to_path_buf(),
            size: reviewed.size(),
        })
    }

    pub fn prepare_rotation(
        &self,
        before: PhotoCrop,
    ) -> Result<(CropRotationTicket, CropRotationWork), String> {
        self.0.prepare_rotation(before)
    }

    pub fn prepare_horizontal_flip(
        &self,
        before: PhotoCrop,
    ) -> Result<(CropRotationTicket, CropRotationWork), String> {
        self.0.prepare_horizontal_flip(before)
    }

    pub fn prepare_vertical_flip(
        &self,
        before: PhotoCrop,
    ) -> Result<(CropRotationTicket, CropRotationWork), String> {
        self.0.prepare_vertical_flip(before)
    }

    pub fn prepare_next_projection(
        &self,
        scene: &CropRotation,
        painted: &CropRotationPresented,
        action: TransformAction,
        window: &Window,
        cx: &App,
    ) -> Result<CropRotationStep, String> {
        if !painted.current_for(scene, window, cx) {
            return Err("The whole transformed photo must be visible to continue.".into());
        }
        self.0.prepare_next_projection(scene, action)
    }

    pub fn run_rotation(self, work: CropRotationWork) -> (Self, Result<CropRotation, String>) {
        let scene = self.0.run_rotation(work);
        (self, scene)
    }

    pub fn rotation_source_current(&self) -> bool {
        self.0.revalidate().is_ok()
    }

    pub fn freeze_rotation(
        &self,
        painted: CropRotationPresented,
        window: &gpui::Window,
        cx: &gpui::App,
    ) -> Result<CropRotationReviewWork, String> {
        painted.freeze(&self.0, window, cx)
    }

    pub fn review_rotation(
        self,
        work: CropRotationReviewWork,
        name: &str,
        stop: &AtomicBool,
    ) -> Result<ReviewedRotation, String> {
        work.run(self.0, name, stop)
    }

    /// No writes: checked geometry in the same visual grid, one generated
    /// proposal, and one safe literal sibling name. No transformed UI yet.
    pub fn review_crop(
        self,
        draft: PhotoCrop,
        name: &str,
        cancel: &AtomicBool,
    ) -> Result<ReviewedPhotoCrop, String> {
        validate_crop_name(name)?;
        if draft.transform() != Transform::default() {
            return Err("This crop must use the displayed photo orientation.".into());
        }
        let crop = draft.crop();
        let proposal = self.0.propose_crop(draft, cancel)?;
        checkpoint(cancel)?;
        let reviewed = proposal.review_destination(name)?;
        checkpoint(cancel)?;
        Ok(ReviewedPhotoCrop {
            reviewed,
            size: ImageSize {
                width: crop.width,
                height: crop.height,
            },
        })
    }
}

/// Use the same literal filename check before consuming the editor's frame.
/// No path, filesystem access or file reservation is involved.
pub fn validate_crop_name(name: &str) -> Result<(), String> {
    leaf_name(name).map(drop)
}

/// Exact sealed result plus the reviewed destination: cannot retarget, replace
/// bytes, clone a Save receipt, or apply twice.
pub struct ReviewedPhotoCrop {
    reviewed: ReviewedCrop,
    size: ImageSize,
}

impl ReviewedPhotoCrop {
    pub fn destination(&self) -> &Path {
        self.reviewed.destination()
    }

    pub fn size(&self) -> ImageSize {
        self.size
    }

    pub fn save(self, cancel: &AtomicBool) -> Result<CropSaveOutcome, String> {
        self.reviewed.apply(cancel)
    }
}

pub enum OpenerPhoto {
    Ordinary(Data),
    /// Defensive fallback when the fixed decoder did not prove the low crop
    /// geometry. Ordinary assets can still consume the very same input.
    OrdinaryImage(Arc<Image>),
    /// Bounded direct preview, but its receipt was stale after decode.
    Direct(Arc<RenderImage>),
    Checked(CheckedCropFrame),
}

/// Reuse the checked row reader. This is only for the Home-backed popup
/// opener, not stepped neighbors. Even a downgraded fallback is bound to the
/// original normal one-read result, never another open for image contents.
pub fn read_opener_photo(
    home: &Path,
    row: &Row,
    renderer: SvgRenderer,
    cancel: &AtomicBool,
) -> Result<OpenerPhoto, String> {
    checkpoint(cancel)?;
    if !neighbor_eligible(row) {
        return Ok(OpenerPhoto::Ordinary(Data::Unsupported));
    }
    let Some(format) = image_preview::format(&row.path) else {
        return browse::read_neighbor(row).map(OpenerPhoto::Ordinary);
    };
    browse::read_checked(row, |path, held| {
        checkpoint(cancel)?;
        let (data, receipt) = read_preview_with_receipt(home, path, held)?;
        finish_open(data, receipt, format, renderer, cancel)
    })
}

fn finish_open(
    data: Data,
    receipt: Option<SourceReceipt>,
    format: image_preview::Format,
    renderer: SvgRenderer,
    cancel: &AtomicBool,
) -> Result<OpenerPhoto, String> {
    checkpoint(cancel)?;
    let Some(receipt) = receipt else {
        return Ok(OpenerPhoto::Ordinary(data));
    };
    let admission = Admission::check(&data, format, cancel);
    checkpoint(cancel)?;
    let Ok(admission) = admission else {
        return Ok(OpenerPhoto::Ordinary(data));
    };
    let Data::Raster { bytes, .. } = data else {
        return Ok(OpenerPhoto::Ordinary(data));
    };
    let source = Image::from_bytes(admission.format, bytes);
    let frame = decode_image(&source, renderer, cancel)?;
    if !admission.accepts(&frame) {
        return Ok(OpenerPhoto::OrdinaryImage(Arc::new(source)));
    }
    let current = receipt.revalidate().is_ok();
    checkpoint(cancel)?;
    if current {
        Ok(OpenerPhoto::Checked(CheckedCropFrame(BoundFrame {
            receipt,
            frame,
        })))
    } else {
        Ok(OpenerPhoto::Direct(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::UNIX_EPOCH};

    #[test]
    fn ordinary_review_still_refuses_transforms_without_a_paint_gate() {
        use super::super::tests::{Fixture, decode, png};
        use crate::photo_crop::{ImageBounds, TransformAction};

        let f = Fixture::new(
            "Synthetic.png",
            &png(1, 2, &[13, 21, 34, 0, 14, 23, 35, 99], false, false),
        );
        let checked = CheckedCropFrame(decode(f.prepare()).unwrap());
        let draft = PhotoCrop::new(ImageBounds::new(1, 2).unwrap())
            .transform_by(TransformAction::RotateClockwise);
        assert!(
            matches!(checked.review_crop(draft, "Copy.png", &AtomicBool::new(false)),
            Err(err) if err == "This crop must use the displayed photo orientation.")
        );
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn cancelled_or_replaced_after_the_held_read_cannot_commit_an_opener() {
        let root = tempfile::tempdir().unwrap();
        let photo = root.path().join("Synthetic.png");
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut output = encoder.write_header().unwrap();
            output.write_image_data(&[13, 21, 34, 255]).unwrap();
            output.finish().unwrap();
        }
        fs::write(&photo, &png).unwrap();
        let metadata = fs::metadata(&photo).unwrap();
        let row = Row {
            path: photo.clone(),
            name: "Synthetic.png".into(),
            kind: crate::navigation::Kind::File,
            size: Some(metadata.len()),
            modified: Some(
                metadata
                    .modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        };
        for replaced in [false, true] {
            let cancel = AtomicBool::new(false);
            crate::quick_preview::RASTER_READS.with(|reads| reads.set(0));
            let result = browse::read_checked(&row, |path, held| {
                let (data, receipt) = read_preview_with_receipt(root.path(), path, held)?;
                assert!(receipt.is_some());
                if replaced {
                    fs::rename(path, root.path().join("Moved.png")).unwrap();
                    fs::write(path, &png).unwrap();
                } else {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                finish_open(
                    data,
                    receipt,
                    image_preview::format(path).unwrap(),
                    SvgRenderer::new(Arc::new(())),
                    &cancel,
                )
            });
            crate::quick_preview::RASTER_READS.with(|reads| assert_eq!(reads.get(), 1));
            if replaced {
                // The outer ordinary held/visible identity check must win
                // over any otherwise usable but stale direct render result.
                assert!(matches!(result, Err(message) if message == browse::CHANGED));
            } else {
                assert!(matches!(result, Err(message) if message == super::super::STOPPED));
            }
        }
        assert_eq!(fs::read(photo).unwrap(), png);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    }
}
