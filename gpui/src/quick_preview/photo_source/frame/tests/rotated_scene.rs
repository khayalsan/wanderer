//! Private synthetic scene proof, not a claim about compositor presentation.
//! X11 driver: compare the first scene, resize, check witness/scene cleared,
//! press P for a new fitted paint, compare again, then Q to finish.
use super::*;
use crate::photo_crop::{Point as PhotoPoint, Viewport};
use gpui::{
    Bounds, Context, Corners, FocusHandle, KeyDownEvent, Pixels, Render, Size, Subscription,
    TitlebarOptions, Window, WindowBounds, WindowId, WindowOptions, canvas, div, fill, point,
    prelude::*, px, rgb, rgba, size,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

const TITLE: &str = "Synthetic rotated crop scene";
const MATTE: u32 = 0x253649;
const ACCENT: u32 = 0xff30af;

#[derive(Clone, Copy)]
struct Witness {
    epoch: usize,
    window: WindowId,
    viewport: Size<Pixels>,
    scale: f32,
    image: gpui::ImageId,
    target: Bounds<Pixels>,
    draft: PhotoCrop,
}

impl Witness {
    fn matches(
        &self,
        epoch: usize,
        window: &Window,
        image: gpui::ImageId,
        draft: PhotoCrop,
    ) -> bool {
        self.epoch == epoch
            && self.window == window.window_handle().window_id()
            && self.viewport == window.viewport_size()
            && self.scale == window.scale_factor()
            && self.image == image
            && self.draft == draft
            && window.is_window_active()
    }
}

#[derive(Default)]
struct Scene {
    epoch: usize,
    current: Option<Witness>,
    first: Option<Witness>,
    suspended: bool,
    resized: bool,
    passed: bool,
}

fn full_fit(
    image: &RenderImage,
    grid: ImageSize,
    canvas: Bounds<Pixels>,
    window: &Window,
) -> Option<Bounds<Pixels>> {
    if image.frame_count() != 1 || !window.is_window_active() {
        return None;
    }
    let s = image.size(0);
    if (
        u32::try_from(s.width.0).ok()?,
        u32::try_from(s.height.0).ok()?,
    ) != (grid.width, grid.height)
    {
        return None;
    }
    let w = f32::from(canvas.size.width);
    let h = f32::from(canvas.size.height);
    let scale = window.scale_factor();
    if [w, h, scale].iter().any(|v| !v.is_finite() || *v <= 0.)
        || grid.width == 0
        || grid.height == 0
    {
        return None;
    }
    let iw = grid.width as f32;
    let ih = grid.height as f32;
    // Match normal Crop fit: center the exact derivative, never upscale.
    let fit = 1f32.min(w / iw).min(h / ih);
    let (pw, ph) = (iw * fit, ih * fit);
    if pw * scale < 1. || ph * scale < 1. {
        return None;
    }
    let target = Bounds::new(
        canvas.origin + point(px((w - pw) / 2.), px((h - ph) / 2.)),
        size(px(pw), px(ph)),
    );
    let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
    for limit in [canvas, window.content_mask().bounds, viewport] {
        if !(limit.left() <= target.left()
            && limit.right() >= target.right()
            && limit.top() <= target.top()
            && limit.bottom() >= target.bottom())
        {
            return None;
        }
    }
    Some(target)
}

struct FixtureView {
    image: Arc<RenderImage>,
    _generation: projection::ProjectionGeneration,
    draft: PhotoCrop,
    focus: FocusHandle,
    state: Rc<RefCell<Scene>>,
    _observers: Vec<Subscription>,
}

impl FixtureView {
    fn invalidate(&self, window: &Window, cx: &mut Context<Self>) {
        let mut state = self.state.borrow_mut();
        if let Some(witness) = state.current.take() {
            state.epoch += 1;
            state.suspended = true;
            state.resized |= witness.viewport != window.viewport_size();
            // The old scene is unavailable immediately, before a new draw.
            assert!(!witness.matches(state.epoch, window, self.image.id, self.draft));
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.is_held || event.keystroke.modifiers.modified() {
            return;
        }
        let mut state = self.state.borrow_mut();
        match event.keystroke.key.as_str() {
            "p" if state.suspended && state.resized && window.is_window_active() => {
                assert!(state.current.is_none());
                state.suspended = false;
                cx.notify();
            }
            "q" if state.resized && !state.suspended => {
                let first = state.first.unwrap();
                let current = state.current.unwrap();
                assert!(current.matches(state.epoch, window, self.image.id, self.draft));
                assert!(!first.matches(state.epoch, window, self.image.id, self.draft));
                assert!(!current.matches(first.epoch, window, self.image.id, self.draft));
                assert_ne!(first.target, current.target);
                state.passed = true;
                cx.quit();
            }
            _ => {}
        }
    }
}

impl Render for FixtureView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        let image = self.image.clone();
        let draft = self.draft;
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        window.paint_quad(fill(bounds, rgb(MATTE)));
                        let mut state = state.borrow_mut();
                        state.current = None;
                        if state.suspended {
                            return;
                        }
                        let grid = draft.oriented_size();
                        let stage = Bounds::from_corners(
                            bounds.origin + point(px(20.), px(24.)),
                            bounds.bottom_right() - point(px(20.), px(24.)),
                        );
                        let Some(target) = full_fit(&image, grid, stage, window) else {
                            return;
                        };
                        let view = Viewport::new(
                            f32::from(target.left()).into(),
                            f32::from(target.top()).into(),
                            f32::from(target.size.width).into(),
                            f32::from(target.size.height).into(),
                        )
                        .unwrap();
                        let crop = draft.crop();
                        let sx = f32::from(target.size.width) / grid.width as f32;
                        let sy = f32::from(target.size.height) / grid.height as f32;
                        let bbox = Bounds::new(
                            target.origin + point(px(crop.x as f32 * sx), px(crop.y as f32 * sy)),
                            size(px(crop.width as f32 * sx), px(crop.height as f32 * sy)),
                        );
                        for (screen, x, y) in [
                            (bbox.origin, crop.x, crop.y),
                            (
                                bbox.bottom_right(),
                                crop.x + crop.width,
                                crop.y + crop.height,
                            ),
                        ] {
                            assert_eq!(
                                draft.map_point(
                                    view,
                                    f32::from(screen.x).into(),
                                    f32::from(screen.y).into()
                                ),
                                Some(PhotoPoint { x, y })
                            );
                        }
                        let id = image.id;
                        if window
                            .paint_image(
                                stage,
                                target,
                                Corners::all(px(0.)),
                                image.clone(),
                                0,
                                false,
                            )
                            .is_err()
                        {
                            return;
                        }
                        window.paint_quad(
                            fill(bbox, rgba(0))
                                .border_widths(px(1.))
                                .border_color(rgb(ACCENT)),
                        );
                        // The checked image and corresponding outline were
                        // emitted into this active, fully visible GPUI scene.
                        let witness = Witness {
                            epoch: state.epoch,
                            window: window.window_handle().window_id(),
                            viewport: window.viewport_size(),
                            scale: window.scale_factor(),
                            image: id,
                            target,
                            draft,
                        };
                        state.first.get_or_insert(witness);
                        state.current = Some(witness);
                    },
                )
                .size_full(),
            )
    }
}

#[test]
#[ignore = "requires synthetic X11 and external pixel/resize driver"]
fn fitted_rotated_scene_rejects_pre_resize_and_wrong_epochs() {
    // Asymmetric opaque/partial/zero-alpha grid. Independent screen oracle
    // expects F E D / C B A after embedded EXIF=6 then one clockwise turn.
    let colors = [
        [231, 25, 33, 255],
        [96, 96, 96, 255],
        [24, 207, 76, 128],
        [29, 47, 241, 255],
        [252, 11, 205, 0],
        [228, 179, 42, 255],
    ];
    let bytes: Vec<_> = (0..96)
        .flat_map(|y| (0..144).flat_map(move |x| colors[y / 48 * 3 + x / 48]))
        .collect();
    let original_png = png(144, 96, &bytes, true, false);
    let fixture = Fixture::new("Scene.png", &original_png);
    let original = decode(fixture.prepare()).unwrap();
    let draft = PhotoCrop::new(ImageBounds::new(96, 144).unwrap())
        .set_pixel(Field::Width, 23.)
        .unwrap()
        .set_pixel(Field::Height, 31.)
        .unwrap()
        .set_pixel(Field::Left, 12.)
        .unwrap()
        .set_pixel(Field::Top, 19.)
        .unwrap()
        .transform_by(TransformAction::RotateClockwise);
    let (generation, request) = original.request_projection(draft.transform());
    let derivative = original.project_full(request).unwrap();
    let render = original
        .take_projection_render(&generation, derivative)
        .unwrap();
    let image = original
        .projection_render_image(&generation, &render)
        .unwrap()
        .clone();
    drop(render);

    let state = Rc::new(RefCell::new(Scene::default()));
    let for_window = state.clone();
    gpui_platform::application().run(move |cx| {
        assert_eq!(cx.compositor_name(), "X11");
        let bounds = Bounds::centered(None, size(px(320.), px(250.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(TITLE.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    let bounds = cx
                        .observe_window_bounds(window, |this: &mut FixtureView, window, cx| {
                            this.invalidate(window, cx)
                        });
                    let active = cx.observe_window_activation(
                        window,
                        |this: &mut FixtureView, window, cx| {
                            if !window.is_window_active() {
                                this.invalidate(window, cx);
                            }
                        },
                    );
                    FixtureView {
                        image,
                        draft,
                        focus,
                        _generation: generation,
                        state: for_window,
                        _observers: vec![bounds, active],
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
        let timer = cx.background_executor().timer(Duration::from_secs(20));
        cx.spawn(async move |cx| {
            timer.await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
    assert!(
        state.borrow().passed,
        "scene did not prove resize invalidation and repaint"
    );
    assert_eq!(fs::read(&fixture.source).unwrap(), original_png);
    assert_eq!(
        fs::read_dir(fixture.source.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
}
