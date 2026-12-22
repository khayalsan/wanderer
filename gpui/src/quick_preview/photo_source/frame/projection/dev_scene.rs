//! Default-off Browser smoke bridge. No destination or review capability is
//! produced; the checked original is returned separately by the one worker.
use super::*;
use crate::photo_crop::{Transform, TransformAction};

#[derive(Clone)]
pub struct DevCropSceneTicket(Arc<ProjectionGeneration>);

pub struct DevCropSceneWork {
    ticket: DevCropSceneTicket,
    request: ProjectionRequest,
    draft: PhotoCrop,
}

pub struct DevCropScene {
    ticket: DevCropSceneTicket,
    image: Arc<RenderImage>,
    draft: PhotoCrop,
}

impl DevCropSceneTicket {
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn accepts(&self, scene: &DevCropScene) -> bool {
        Arc::ptr_eq(&self.0, &scene.ticket.0) && !self.0.0.stopped()
    }
}

impl DevCropScene {
    pub fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }

    pub fn draft(&self) -> PhotoCrop {
        self.draft
    }
}

impl BoundFrame {
    pub(in crate::quick_preview) fn prepare_dev_scene(
        &self,
        before: PhotoCrop,
    ) -> Result<(DevCropSceneTicket, DevCropSceneWork), String> {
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
        let draft = before.transform_by(TransformAction::RotateClockwise);
        let (generation, request) = self.request_projection(draft.transform());
        let ticket = DevCropSceneTicket(Arc::new(generation));
        Ok((
            ticket.clone(),
            DevCropSceneWork {
                ticket,
                request,
                draft,
            },
        ))
    }

    pub(in crate::quick_preview) fn run_dev_scene(
        &self,
        work: DevCropSceneWork,
    ) -> Result<DevCropScene, String> {
        let DevCropSceneWork {
            ticket,
            request,
            draft,
        } = work;
        let projected = self.project_full(request)?;
        let render = self.take_projection_render(&ticket.0, projected)?;
        let image = self.projection_render_image(&ticket.0, &render)?.clone();
        Ok(DevCropScene {
            ticket,
            image,
            draft,
        })
    }
}
