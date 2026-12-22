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
}

#[derive(Clone)]
pub struct CropRotation {
    stamp: Arc<Stamp>,
    ticket: CropRotationTicket,
    image: Arc<RenderImage>,
    draft: PhotoCrop,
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
        let ticket = CropRotationTicket(Arc::new(generation));
        Ok((
            ticket.clone(),
            CropRotationWork {
                ticket,
                request,
                draft,
            },
        ))
    }

    pub(in crate::quick_preview) fn run_rotation(
        &self,
        work: CropRotationWork,
    ) -> Result<CropRotation, String> {
        let CropRotationWork {
            ticket,
            request,
            draft,
        } = work;
        let projected = self.project_full(request)?;
        let render = self.take_projection_render(&ticket.0, projected)?;
        let image = self.projection_render_image(&ticket.0, &render)?.clone();
        Ok(CropRotation {
            stamp: render.stamp.clone(),
            ticket,
            image,
            draft,
        })
    }
}
