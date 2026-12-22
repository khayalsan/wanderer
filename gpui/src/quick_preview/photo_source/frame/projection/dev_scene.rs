//! Default-off fixture wrappers. No reviewed publishing capability escapes.
use super::rotation_scene::*;
use crate::photo_crop::{ImageSize, PhotoCrop};
use gpui::{App, Bounds, Pixels, RenderImage, Rgba, Window};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone)]
pub struct DevCropScene(pub(in crate::quick_preview) CropRotation);
#[derive(Clone)]
pub struct DevCropSceneTicket(pub(in crate::quick_preview) CropRotationTicket);
pub struct DevCropSceneWork(pub(in crate::quick_preview) CropRotationWork);
pub struct DevCropPresented(pub(in crate::quick_preview) CropRotationPresented);
pub type DevCropReviewEpoch = CropRotationEpoch;
pub struct DevCropReviewWork(pub(in crate::quick_preview) CropRotationReviewWork);

pub struct DevCropReviewSummary {
    pub destination: PathBuf,
    pub size: ImageSize,
}

impl DevCropSceneTicket {
    pub fn cancel(&self) {
        self.0.cancel();
    }
    pub fn accepts(&self, scene: &DevCropScene) -> bool {
        self.0.accepts(&scene.0)
    }
}

impl DevCropScene {
    pub fn image(&self) -> &Arc<RenderImage> {
        self.0.image()
    }
    pub fn draft(&self) -> PhotoCrop {
        self.0.draft()
    }
    pub fn paint_for_review(
        &self,
        window: &mut Window,
        cx: &App,
        canvas: Bounds<Pixels>,
        photo: Bounds<Pixels>,
        scrim: Rgba,
        accent: Rgba,
    ) -> Option<DevCropPresented> {
        self.0
            .paint_for_review(window, cx, canvas, photo, scrim, accent)
            .map(DevCropPresented)
    }
}

impl DevCropPresented {
    pub fn epoch(&self) -> DevCropReviewEpoch {
        self.0.epoch()
    }
}
