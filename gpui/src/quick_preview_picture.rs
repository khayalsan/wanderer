//! Geometry only: keep the existing checked PNG/JPEG snapshot and use its
//! already cached decoded frame. Zoom never opens, re-decodes, or edits a file.
use super::*;
use gpui::{
    Corners, CursorStyle, Image, ImageFormat, MouseButton, Pixels, Point, RenderImage, StyledImage,
};

const LEVELS: [f32; 6] = [1., 1.25, 1.5, 2., 3., 4.];
const WHEEL_STEP: f32 = 40.;
type Pair = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    origin: Pair,
    size: Pair,
}

#[derive(Clone, Copy, Debug, Default)]
struct View {
    level: usize,
    pan: Pair,
}

#[derive(Clone, Copy)]
enum Zoom {
    In,
    Out,
    Fit,
}

impl View {
    fn sizes(self, image: Pair, frame: Pair) -> Option<Pair> {
        if image
            .into_iter()
            .chain(frame)
            .any(|v| !v.is_finite() || v <= 0.)
        {
            return None;
        }
        let fit = 1f32.min(frame[0] / image[0]).min(frame[1] / image[1]);
        let scale = fit * LEVELS[self.level];
        Some(image.map(|value| value * scale))
    }

    fn rect(self, image: Pair, frame: Pair) -> Option<Rect> {
        let size = self.sizes(image, frame)?;
        let origin = std::array::from_fn(|i| {
            if size[i] <= frame[i] {
                (frame[i] - size[i]) / 2.
            } else {
                self.pan[i].clamp(frame[i] - size[i], 0.)
            }
        });
        Some(Rect { origin, size })
    }

    fn can_pan(self, image: Pair, frame: Pair) -> bool {
        self.sizes(image, frame)
            .is_some_and(|size| size[0] > frame[0] || size[1] > frame[1])
    }

    fn zoom(&mut self, change: Zoom, image: Pair, frame: Pair, anchor: Pair) -> bool {
        let level = match change {
            Zoom::In => (self.level + 1).min(LEVELS.len() - 1),
            Zoom::Out => self.level.saturating_sub(1),
            Zoom::Fit => 0,
        };
        if level == self.level || anchor.into_iter().any(|value| !value.is_finite()) {
            return false;
        }
        let Some(old) = self.rect(image, frame) else {
            return false;
        };
        self.level = level;
        if level == 0 {
            self.pan = [0., 0.];
        } else if let Some(next) = self.sizes(image, frame) {
            for i in 0..2 {
                let pointer = anchor[i].clamp(old.origin[i], old.origin[i] + old.size[i]);
                let pixel = (pointer - old.origin[i]) / old.size[i];
                self.pan[i] = pointer - pixel * next[i];
            }
            self.pan = self.rect(image, frame).expect("valid viewport").origin;
        }
        true
    }

    fn pan(&mut self, delta: Pair, image: Pair, frame: Pair) -> bool {
        if delta.into_iter().any(|value| !value.is_finite()) || !self.can_pan(image, frame) {
            return false;
        }
        let old = self.rect(image, frame).expect("valid viewport");
        self.pan = std::array::from_fn(|i| old.origin[i] + delta[i]);
        self.pan = self.rect(image, frame).expect("valid viewport").origin;
        self.pan != old.origin
    }
}

#[derive(Default)]
struct Wheel {
    delta: f32,
    at: Option<Instant>,
}

impl Wheel {
    fn push(&mut self, delta: f32) -> Option<Zoom> {
        if !delta.is_finite() || delta == 0. {
            return None;
        }
        let now = Instant::now();
        if self
            .at
            .is_none_or(|at| now.duration_since(at) > Duration::from_millis(250))
            || self.delta.signum() != delta.signum()
        {
            self.delta = 0.;
        }
        self.at = Some(now);
        self.delta += delta.clamp(-120., 120.);
        if self.delta.abs() < WHEEL_STEP {
            return None;
        }
        self.delta = 0.;
        Some(if delta > 0. { Zoom::In } else { Zoom::Out })
    }
}

pub(super) struct Raster {
    source: Option<Arc<Image>>,
    frame: Option<Arc<RenderImage>>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    view: View,
    wheel: Wheel,
    drag: Option<Point<Pixels>>,
}

fn extent(bounds: Bounds<Pixels>) -> Pair {
    [f32::from(bounds.size.width), f32::from(bounds.size.height)]
}

fn dimensions(frame: &RenderImage) -> Pair {
    let size = frame.size(0);
    [size.width.0 as f32, size.height.0 as f32]
}

#[cfg(target_os = "linux")]
pub(super) fn fit_image_bounds(
    frame: &RenderImage,
    bounds: Bounds<Pixels>,
) -> Option<Bounds<Pixels>> {
    let rect = View::default().rect(dimensions(frame), extent(bounds))?;
    Some(Bounds {
        origin: bounds.origin + point(px(rect.origin[0]), px(rect.origin[1])),
        size: size(px(rect.size[0]), px(rect.size[1])),
    })
}

impl Raster {
    pub(super) fn new(bytes: Vec<u8>, png: bool) -> Self {
        let format = if png {
            ImageFormat::Png
        } else {
            ImageFormat::Jpeg
        };
        Self::from_source(Arc::new(Image::from_bytes(format, bytes)))
    }

    pub(super) fn from_source(source: Arc<Image>) -> Self {
        Self::new_state(Some(source), None)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn from_direct(frame: Arc<RenderImage>) -> Self {
        Self::new_state(None, Some(frame))
    }

    fn new_state(source: Option<Arc<Image>>, frame: Option<Arc<RenderImage>>) -> Self {
        Self {
            source,
            frame,
            bounds: Default::default(),
            view: View::default(),
            wheel: Wheel::default(),
            drag: None,
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn retire_direct_frame(&self, window: &mut Window) {
        if self.source.is_none()
            && let Some(frame) = &self.frame
        {
            // This unique render image was never in GPUI's shared asset cache.
            let _ = window.drop_image(frame.clone());
        }
    }

    pub(super) fn prepare(&mut self, window: &mut Window, cx: &mut App) {
        if self.frame.is_none()
            && let Some(source) = &self.source
        {
            self.frame = source.clone().use_render_image(window, cx);
        }
    }

    fn measured(&self) -> Option<(Bounds<Pixels>, Pair)> {
        Some((self.bounds.get()?, dimensions(self.frame.as_ref()?)))
    }

    fn zoom(&mut self, zoom: Zoom, position: Option<Point<Pixels>>) -> bool {
        let Some((bounds, image)) = self.measured() else {
            return false;
        };
        let p = position.unwrap_or_else(|| bounds.center()) - bounds.origin;
        self.view.zoom(
            zoom,
            image,
            extent(bounds),
            [f32::from(p.x), f32::from(p.y)],
        )
    }

    fn pan(&mut self, delta: Pair) -> bool {
        let Some((bounds, image)) = self.measured() else {
            return false;
        };
        self.view.pan(delta, image, extent(bounds))
    }

    fn can_pan(&self) -> bool {
        self.measured()
            .is_some_and(|(bounds, image)| self.view.can_pan(image, extent(bounds)))
    }

    fn drag_start(&mut self, point: Point<Pixels>) -> bool {
        if !self.can_pan() {
            return false;
        }
        self.drag = Some(point);
        true
    }

    fn drag_move(&mut self, position: Point<Pixels>, down: Option<MouseButton>) -> bool {
        let Some(old) = self.drag else {
            return false;
        };
        if down != Some(MouseButton::Left) {
            self.drag = None;
            return true;
        }
        self.drag = Some(position);
        let delta = position - old;
        self.pan([f32::from(delta.x), f32::from(delta.y)])
    }

    fn scroll(&mut self, event: &ScrollEvent) -> bool {
        if self.drag.is_some() {
            return false;
        }
        let (dx, dy) = match event.delta {
            gpui::ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
            gpui::ScrollDelta::Lines(delta) => (delta.x * WHEEL_STEP, delta.y * WHEEL_STEP),
        };
        let mods = event.modifiers;
        if !mods.control && !mods.platform && (dx.abs() > dy.abs() || mods.shift) {
            self.wheel = Wheel::default();
            return self.pan(if mods.shift && dx.abs() <= dy.abs() {
                [dy, 0.]
            } else {
                [dx, dy]
            });
        }
        self.wheel
            .push(dy)
            .is_some_and(|zoom| self.zoom(zoom, Some(event.position)))
    }

    fn key(&mut self, event: &gpui::KeyDownEvent) -> Option<bool> {
        let stroke = &event.keystroke;
        if stroke.modifiers.alt
            || stroke.modifiers.control
            || stroke.modifiers.platform
            || stroke.modifiers.function
        {
            return None;
        }
        match stroke.key.as_str() {
            "+" | "=" => Some(self.zoom(Zoom::In, None)),
            "-" if !stroke.modifiers.shift => Some(self.zoom(Zoom::Out, None)),
            "0" if !stroke.modifiers.shift => Some(self.zoom(Zoom::Fit, None)),
            "left" if !stroke.modifiers.shift => Some(self.pan([48., 0.])),
            "right" if !stroke.modifiers.shift => Some(self.pan([-48., 0.])),
            "up" if !stroke.modifiers.shift => Some(self.pan([0., 48.])),
            "down" if !stroke.modifiers.shift => Some(self.pan([0., -48.])),
            _ => None,
        }
    }

    pub(super) fn render(&self, cx: &Context<Browser>) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let muted = palette.muted;
        let level = self.view.level;
        let here: SharedString = if level == 0 {
            "Fit".into()
        } else {
            format!("{:.0}%", LEVELS[level] * 100.).into()
        };
        let control = |id: &'static str,
                       text: SharedString,
                       name: &'static str,
                       enabled: bool,
                       zoom: Zoom| {
            button(cx, id, text)
                .role(gpui::Role::Button)
                .aria_label(name)
                .when(!enabled, |button| {
                    button
                        .text_color(rgb(muted))
                        .cursor(gpui::CursorStyle::Arrow)
                })
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        if this
                            .preview_raster()
                            .is_some_and(|raster| raster.zoom(zoom, None))
                        {
                            cx.notify();
                        }
                    }))
                })
        };
        let ready = self.frame.is_some();
        let stage = div()
            .id("preview-picture-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .cursor(if self.drag.is_some() {
                CursorStyle::ClosedHand
            } else if self.can_pan() {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Arrow
            })
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if this
                    .preview_raster()
                    .is_some_and(|raster| raster.scroll(event))
                {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    if this
                        .preview_raster()
                        .is_some_and(|raster| raster.drag_start(event.position))
                    {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if this
                    .preview_raster()
                    .is_some_and(|raster| raster.drag_move(event.position, event.pressed_button))
                {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this
                        .preview_raster()
                        .and_then(|raster| raster.drag.take())
                        .is_some()
                    {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this
                        .preview_raster()
                        .and_then(|raster| raster.drag.take())
                        .is_some()
                    {
                        cx.notify();
                    }
                }),
            );
        let stage = if let Some(frame) = self.frame.clone() {
            let image = dimensions(&frame);
            let view = self.view;
            let measured = self.bounds.clone();
            stage.child(
                canvas(
                    move |bounds, _, _| {
                        measured.set(Some(bounds));
                        view.rect(image, extent(bounds))
                    },
                    move |bounds, rect, window, _| {
                        if let Some(rect) = rect {
                            let target = Bounds {
                                origin: bounds.origin
                                    + point(px(rect.origin[0]), px(rect.origin[1])),
                                size: size(px(rect.size[0]), px(rect.size[1])),
                            };
                            let _ = window.paint_image(
                                bounds,
                                target,
                                Corners::all(px(0.)),
                                frame,
                                0,
                                false,
                            );
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        } else if let Some(source) = &self.source {
            stage.child(
                img(source.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain)
                    .with_loading(move || {
                        div()
                            .p_4()
                            .text_color(rgb(muted))
                            .child("Decoding image…")
                            .into_any_element()
                    })
                    .with_fallback(move || {
                        div()
                            .p_4()
                            .text_color(rgb(muted))
                            .child("This image could not be decoded.")
                            .into_any_element()
                    }),
            )
        } else {
            stage
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(palette.canvas))
            .child(
                div()
                    .flex()
                    .h(px(40.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(palette.line))
                    .child(control(
                        "preview-zoom-out",
                        "−".into(),
                        "Zoom out (minus)",
                        ready && level > 0,
                        Zoom::Out,
                    ))
                    .child(control(
                        "preview-zoom-fit",
                        here,
                        "Fit image (0)",
                        ready && level > 0,
                        Zoom::Fit,
                    ))
                    .child(control(
                        "preview-zoom-in",
                        "+".into(),
                        "Zoom in (plus)",
                        ready && level + 1 < LEVELS.len(),
                        Zoom::In,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .p_3()
                    .child(stage),
            )
    }
}

impl Browser {
    fn preview_raster(&mut self) -> Option<&mut Raster> {
        match &mut self.quick_preview.as_mut()?.phase {
            Phase::Raster(raster) => Some(raster),
            _ => None,
        }
    }

    pub(super) fn image_preview_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(changed) = self.preview_raster().and_then(|raster| raster.key(event)) else {
            return false;
        };
        if changed {
            cx.notify();
        }
        cx.stop_propagation();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_fit_without_upscaling_and_rejects_unusable_viewports() {
        let view = View::default();
        assert_eq!(
            view.rect([200., 100.], [600., 600.]),
            Some(Rect {
                origin: [200., 250.],
                size: [200., 100.]
            })
        );
        assert_eq!(
            view.rect([1600., 1000.], [800., 600.]),
            Some(Rect {
                origin: [0., 50.],
                size: [800., 500.]
            })
        );
        assert_eq!(view.rect([0., 2.], [20., 20.]), None);
        assert_eq!(view.rect([2., 2.], [20., f32::NAN]), None);
    }

    #[test]
    fn anchored_zoom_keeps_pointer_pixel_and_fit_recenters() {
        let image = [1200., 1000.];
        let frame = [720., 600.];
        let pointer = [400., 220.];
        let mut view = View::default();
        let before = view.rect(image, frame).unwrap();
        assert!(view.zoom(Zoom::In, image, frame, pointer));
        let after = view.rect(image, frame).unwrap();
        for i in 0..2 {
            let source = (pointer[i] - before.origin[i]) / before.size[i];
            assert!((after.origin[i] + source * after.size[i] - pointer[i]).abs() < 0.01);
        }
        assert!(view.zoom(Zoom::Fit, image, frame, [0., 0.]));
        assert_eq!(view.rect(image, frame), Some(before));
        assert!(!view.zoom(Zoom::Out, image, frame, pointer));
    }

    #[test]
    fn caps_pan_on_each_axis_and_layout_changes_stay_bounded() {
        let image = [1100., 600.];
        let frame = [550., 320.];
        let mut view = View::default();
        for _ in 0..20 {
            view.zoom(Zoom::In, image, frame, [275., 160.]);
        }
        assert_eq!(view.level, LEVELS.len() - 1);
        assert!(!view.zoom(Zoom::In, image, frame, [275., 160.]));
        assert!(view.pan([9000., -9000.], image, frame));
        let rect = view.rect(image, frame).unwrap();
        assert_eq!(rect.origin, [0., frame[1] - rect.size[1]]);
        let resized_frame = [1200., 300.];
        let resized = view.rect(image, resized_frame).unwrap();
        assert!(resized.origin[0] <= 0.);
        assert!(resized.origin[1] >= resized_frame[1] - resized.size[1]);
        assert!(!view.pan([f32::INFINITY, 0.], image, frame));
    }
}
