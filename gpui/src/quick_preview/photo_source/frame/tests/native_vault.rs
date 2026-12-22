//! Explicitly ignored developer fixture, not an application route. Run the
//! exact test under disposable X11 (e.g. Xvfb + llvmpipe), with a capture/input
//! driver: compare the image pairs, press R, verify the reference and slate
//! replacements, then press Q. See the fixed pane coordinates below.
use super::*;
use gpui::{
    Bounds, Context, Corners, FocusHandle, KeyDownEvent, Render, TitlebarOptions, Window,
    WindowBounds, WindowOptions, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::{cell::Cell, rc::Rc, sync::Weak, time::Duration};

const TITLE: &str = "Synthetic crop projection vault";
const MATTE: u32 = 0x253649;
const RETIRED: u32 = 0x58a894;
const PATCH: u32 = 48;
const A: [u8; 4] = [231, 25, 33, 255];
const B: [u8; 4] = [96, 96, 96, 255];
const C: [u8; 4] = [24, 207, 76, 128];
const D: [u8; 4] = [29, 47, 241, 255];
const E: [u8; 4] = [252, 11, 205, 0];
const F: [u8; 4] = [228, 179, 42, 255];

fn tile_png<const N: usize>(colors: &[[u8; 4]; N], columns: u32, exif_rotate: bool) -> Vec<u8> {
    let rows = N as u32 / columns;
    assert_eq!(N as u32, columns * rows);
    let (width, height) = (columns * PATCH, rows * PATCH);
    let bytes: Vec<_> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| colors[(y / PATCH * columns + x / PATCH) as usize])
        })
        .collect();
    png(width, height, &bytes, exif_rotate, false)
}

struct Vault {
    focus: FocusHandle,
    derived: Option<(Arc<RenderImage>, projection::ProjectionGeneration)>,
    original_render_id: gpui::ImageId,
    derivative_weak: Weak<RenderImage>,
    expected: Arc<RenderImage>,
    painted: Rc<Cell<u8>>,
    success: Rc<Cell<bool>>,
}

impl Vault {
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.is_held || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "r" if self.painted.get() == 1 => {
                if let Some((derived, generation)) = self.derived.take() {
                    generation.cancel();
                    assert_ne!(derived.id, self.original_render_id);
                    assert_ne!(derived.id, self.expected.id);
                    // One Arc/ImageId appeared in both panels. Retire only
                    // it, then invalidate the view and paint replacements.
                    window.drop_image(derived).unwrap();
                    cx.notify();
                }
            }
            "q" if self.painted.get() == 2 => {
                assert!(self.derived.is_none());
                assert!(self.derivative_weak.upgrade().is_none());
                self.success.set(true);
                cx.quit();
            }
            _ => {}
        }
    }
}

impl Render for Vault {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let derived = self.derived.as_ref().map(|(image, _)| image.clone());
        let expected = self.expected.clone();
        let painted = self.painted.clone();
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        window.paint_quad(fill(bounds, rgb(MATTE)));
                        // Left = derived, right = independent PNG. First
                        // row colour, second grayscale. Test uses logical
                        // 1:1 sampling relative to source.
                        for (y, grey) in [(16., false), (176., true)] {
                            for (x, source) in [(16., derived.as_ref()), (144., Some(&expected))] {
                                let pane = Bounds::new(
                                    bounds.origin + point(px(x), px(y)),
                                    size(px(96.), px(144.)),
                                );
                                if let Some(image) = source {
                                    window
                                        .paint_image(
                                            pane,
                                            pane,
                                            Corners::all(px(0.)),
                                            image.clone(),
                                            0,
                                            grey,
                                        )
                                        .unwrap();
                                } else {
                                    window.paint_quad(fill(pane, rgb(RETIRED)));
                                }
                            }
                        }
                        painted.set(if derived.is_some() { 1 } else { 2 });
                    },
                )
                .size_full(),
            )
    }
}

#[test]
#[ignore = "requires a synthetic X11 display and external capture/input driver"]
fn painted_projection_vault() {
    use crate::photo_crop::Transform;

    let original_png = tile_png(&[A, B, C, D, E, F], 3, true);
    let fixture = Fixture::new("Synthetic.png", &original_png);
    let original = decode(fixture.prepare()).unwrap();
    assert_eq!(
        (
            original.frame().size(0).width.0,
            original.frame().size(0).height.0
        ),
        (96, 144)
    );

    let (generation, work) = original.request_projection(Transform {
        turns: 2,
        flip_x: true,
        flip_y: false,
    });
    let projected = original.project_full(work).unwrap();
    let rendered = original
        .take_projection_render(&generation, projected)
        .unwrap();
    let derivative = original
        .projection_render_image(&generation, &rendered)
        .unwrap()
        .clone();
    let derivative_weak = Arc::downgrade(&derivative);
    drop(rendered);
    // Hand-authored expected order. Source A B C / D E F, after EXIF
    // D A / E B / F C, then two clockwise turns and flip X -> F C / E B / D A.
    let expected = Image::from_bytes(ImageFormat::Png, tile_png(&[F, C, E, B, D, A], 2, false))
        .to_image_data(SvgRenderer::new(Arc::new(())))
        .unwrap();
    let original_render_id = original.frame().id;
    let painted = Rc::new(Cell::new(0));
    let success = Rc::new(Cell::new(false));
    let run_result = success.clone();

    gpui_platform::application().run(move |cx| {
        assert_eq!(
            cx.compositor_name(),
            "X11",
            "the vault needs a synthetic X11 display"
        );
        let bounds = Bounds::centered(None, size(px(256.), px(340.)), cx);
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
                    Vault {
                        focus,
                        derived: Some((derivative, generation)),
                        derivative_weak,
                        original_render_id,
                        expected,
                        painted,
                        success: run_result,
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
        success.get(),
        "native vault timed out before verified repaint/retirement"
    );
    assert_eq!(fs::read(&fixture.source).unwrap(), original_png);
    assert_eq!(
        fs::read_dir(fixture.source.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
}
