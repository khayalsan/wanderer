//! Ignored local X11 proof for two fixed decomposed Latin fixtures. This is
//! only a painted, in-memory coordinate witness. It cannot edit a draft.
use super::*;
use gpui::{App, KeyDownEvent, TitlebarOptions, WindowBounds, WindowId, WindowOptions};
use std::{cell::RefCell, rc::Rc, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

const TITLE: &str = "Wanderer Grapheme Geometry Vault";
const MATTE: u32 = 0x142030;
const STOP: u32 = 0xe89a3c;
const FIXTURES: [(&str, &str, &[usize]); 2] = [
    ("Ae\u{301}B", "AéB", &[0, 1, 4, 5]),
    ("Le\u{301}", "Lé", &[0, 1, 4]),
];

#[derive(Clone, Copy)]
struct Endpoint {
    byte: usize,
    x: Pixels,
}

fn verified_stops(line: &ShapedLine, control: &ShapedLine) -> Option<Vec<Endpoint>> {
    let raw = line.text.as_ref();
    let composed = control.text.as_ref();
    // Exact glyph equivalence to the explicit precomposed control is useful
    // only for these known strings. Equal-looking arbitrary text isn't proof.
    if !FIXTURES.iter().any(|&(a, b, _)| raw == a && composed == b)
        || line.len() != raw.len()
        || control.len() != composed.len()
        || line.width() != control.width()
        || line.ascent != control.ascent
        || line.descent != control.descent
    {
        return None;
    }
    let [run] = line.runs.as_slice() else {
        return None;
    };
    let [known] = control.runs.as_slice() else {
        return None;
    };
    if run.font_id != known.font_id {
        return None;
    }
    let glyphs: Vec<_> = run.glyphs.iter().cloned().collect();
    let reference: Vec<_> = known.glyphs.iter().cloned().collect();
    if !glyph_equivalent(raw, composed, &glyphs, &reference) {
        return None;
    }
    validated_endpoints(
        glyphs.iter().map(|g| Endpoint {
            byte: g.index,
            x: g.position.x,
        }),
        line.len(),
        line.width(),
    )
}

fn glyph_equivalent(
    raw: &str,
    composed: &str,
    glyphs: &[gpui::ShapedGlyph],
    control: &[gpui::ShapedGlyph],
) -> bool {
    let byte_starts = raw.grapheme_indices(true).map(|(i, _)| i);
    let control_starts = composed.grapheme_indices(true).map(|(i, _)| i);
    glyphs.iter().map(|g| g.index).eq(byte_starts)
        && control.iter().map(|g| g.index).eq(control_starts)
        && glyphs.len() == control.len()
        && glyphs.iter().zip(control).all(|(a, b)| {
            a.id.0 != 0 && a.id == b.id && !a.is_emoji && !b.is_emoji && a.position == b.position
        })
}

fn validated_endpoints(
    starts: impl Iterator<Item = Endpoint>,
    end: usize,
    width: Pixels,
) -> Option<Vec<Endpoint>> {
    let stop: Vec<_> = starts
        .chain([Endpoint {
            byte: end,
            x: width,
        }])
        .collect();
    if stop.first().is_none_or(|s| s.byte != 0 || s.x != px(0.))
        || !stop.iter().all(|s| f32::from(s.x).is_finite())
        || !stop
            .windows(2)
            .all(|pair| pair[0].byte < pair[1].byte && pair[0].x < pair[1].x)
    {
        return None;
    }
    Some(stop)
}

fn nearest(stops: &[Endpoint], x: Pixels) -> Option<usize> {
    if !f32::from(x).is_finite() || x < px(0.) || x > stops.last()?.x {
        return None;
    }
    let idx = stops.partition_point(|stop| stop.x < x);
    if idx == 0 {
        return Some(stops.first()?.byte);
    }
    let (left, right) = (stops.get(idx - 1)?, stops.get(idx)?);
    Some(if x - left.x <= right.x - x {
        left.byte
    } else {
        right.byte
    })
}

fn check_stops(stops: &[Endpoint], expected: &[usize]) {
    assert_eq!(
        stops.iter().map(|stop| stop.byte).collect::<Vec<_>>(),
        expected
    );
    assert!(!stops.iter().any(|stop| stop.byte == 2 || stop.byte == 3));
    for stop in stops {
        assert_eq!(nearest(stops, stop.x), Some(stop.byte));
    }
    // Includes both sides of the midpoint of the final multibyte cluster.
    for pair in stops.windows(2) {
        let step = (pair[1].x - pair[0].x) / 4.;
        assert_eq!(nearest(stops, pair[0].x + step), Some(pair[0].byte));
        assert_eq!(nearest(stops, pair[1].x - step), Some(pair[1].byte));
    }
    assert_eq!(nearest(stops, px(-1.)), None);
    assert_eq!(nearest(stops, stops.last().unwrap().x + px(1.)), None);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Visible,
    Hidden,
    Clipped,
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    epoch: u64,
    window: WindowId,
    canvas: Bounds<Pixels>,
    mask: Bounds<Pixels>,
}

#[derive(Default)]
struct State {
    epoch: u64,
    mode: Option<Mode>,
    first: Option<Stamp>,
    latest: Option<Stamp>,
    saw_hidden: bool,
    saw_clip: bool,
    finished: bool,
}

struct Vault {
    state: Rc<RefCell<State>>,
    focus: FocusHandle,
    _activation: gpui::Subscription,
}

fn contains(container: Bounds<Pixels>, target: Bounds<Pixels>) -> bool {
    target.left() >= container.left()
        && target.top() >= container.top()
        && target.right() <= container.right()
        && target.bottom() <= container.bottom()
}

fn structural_negatives(line: &ShapedLine, control: &ShapedLine, window: &mut Window) {
    // Fixed unsupported source strings, shaped on the same native renderer.
    for unsupported in ["a\tb", "אב", "👩‍💻", "e\u{301}\u{308}"] {
        assert!(verified_stops(&shape_text(unsupported, window), control).is_none());
    }
    // Independently exercise the structural checks with perturbations of the
    // actually observed line: duplicate/multiple cluster glyph, missing
    // boundary (as in a ligature), and visual reorder. No claim that this
    // fixture font actually produced a particular unsupported shaping form.
    let glyphs: Vec<_> = line.runs[0].glyphs.iter().cloned().collect();
    let reference: Vec<_> = control.runs[0].glyphs.iter().cloned().collect();
    let equivalent = |g: &[gpui::ShapedGlyph]| {
        glyph_equivalent(line.text.as_ref(), control.text.as_ref(), g, &reference)
    };
    let mut duplicate = glyphs.clone();
    duplicate.insert(2, glyphs[1].clone());
    assert!(!equivalent(&duplicate));
    let mut missing = glyphs.clone();
    missing.remove(1);
    assert!(!equivalent(&missing));
    let mut reordered = glyphs;
    reordered.reverse();
    assert!(!equivalent(&reordered));
}

impl Render for Vault {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        div()
            .id("native-grapheme-vault")
            .size_full()
            .font_family("DejaVu Sans")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() || !window.is_window_active() {
                    return;
                }
                let mut state = this.state.borrow_mut();
                let mode = match event.keystroke.key.as_str() {
                    "h" => Mode::Hidden,
                    "c" => Mode::Clipped,
                    "p" => Mode::Visible,
                    "q" if state.saw_hidden && state.saw_clip => {
                        let first = state.first.unwrap();
                        let current = state.latest.unwrap();
                        assert_ne!(first.epoch, current.epoch);
                        assert_eq!(current.epoch, state.epoch);
                        state.finished = true;
                        cx.quit();
                        return;
                    }
                    _ => return,
                };
                if state.mode == Some(mode) {
                    return;
                }
                state.mode = Some(mode);
                state.latest = None;
                state.epoch += 1;
                assert!(state.first.is_none_or(|first| first.epoch != state.epoch));
                cx.notify();
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |region, (), window, cx| {
                        window.paint_quad(fill(region, rgb(MATTE)));
                        let mut state = state.borrow_mut();
                        state.latest = None;
                        if state.mode == Some(Mode::Hidden) || !window.is_window_active() {
                            if state.mode == Some(Mode::Hidden) && !state.saw_hidden {
                                state.saw_hidden = true;
                                println!("GRAPHEME_HIDDEN epoch={} witness=false", state.epoch);
                            }
                            return;
                        }
                        let clipped = state.mode == Some(Mode::Clipped);
                        let explicit_mask = clipped.then(|| ContentMask {
                            bounds: Bounds::new(region.origin, size(px(44.), region.size.height)),
                        });
                        window.with_content_mask(explicit_mask, |window| {
                            let mask = window.content_mask().bounds;
                            let mut painted_fixtures = 0;
                            for (idx, &(raw, precomposed, expected)) in FIXTURES.iter().enumerate()
                            {
                                let line = shape_text(raw, window);
                                let control = shape_text(precomposed, window);
                                let stop = verified_stops(&line, &control).expect(
                                    "font/shaper did not produce the exact bounded witness",
                                );
                                check_stops(&stop, expected);
                                let origin =
                                    region.origin + point(px(34.), px(22. + 74. * idx as f32));
                                let target = Bounds::new(
                                    origin - point(px(6.), px(6.)),
                                    size(line.width() + px(18.), px(55.)),
                                );
                                if !(contains(region, target) && contains(mask, target)) {
                                    assert!(clipped, "fixture row did not fit");
                                    continue;
                                }
                                assert!(
                                    !clipped,
                                    "clipped fixture must not publish any painted witness"
                                );
                                line.paint(
                                    origin,
                                    px(ROW as f32),
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                )
                                .expect("native shaped line did not paint");
                                for s in &stop {
                                    let at = origin + point(s.x, px(33.));
                                    window.paint_quad(fill(
                                        Bounds::new(at, size(px(3.), px(10.))),
                                        rgb(STOP),
                                    ));
                                }
                                if idx == 0 && state.first.is_none() {
                                    structural_negatives(&line, &control, window);
                                }
                                painted_fixtures += 1;
                            }
                            if clipped {
                                assert_eq!(painted_fixtures, 0);
                                if !state.saw_clip {
                                    state.saw_clip = true;
                                    println!(
                                        "GRAPHEME_CLIPPED epoch={} witness=false",
                                        state.epoch
                                    );
                                }
                                return;
                            }
                            assert_eq!(painted_fixtures, FIXTURES.len());
                            let stamp = Stamp {
                                epoch: state.epoch,
                                window: window.window_handle().window_id(),
                                canvas: region,
                                mask,
                            };
                            if state.first.is_none() {
                                state.first = Some(stamp);
                            }
                            state.latest = Some(stamp);
                            println!(
                                "GRAPHEME_PAINT epoch={} middle=[0,1,4,5] final=[0,1,4]",
                                stamp.epoch
                            );
                        });
                    },
                )
                .size_full(),
            )
    }
}

#[test]
#[ignore = "private X11 grapheme geometry vault; use a disposable authenticated native runner"]
fn native_latin_grapheme_geometry_x11() {
    let root = std::path::PathBuf::from(
        std::env::var_os("WANDERER_GRAPHEME_TEST_ROOT").expect("private X11 fixture root"),
    );
    assert!(root.starts_with("/workspace/scratch"));
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("wanderer-grapheme-native.")
    );
    assert_eq!(
        std::env::var_os("HOME").as_deref(),
        Some(root.join("home").as_os_str())
    );
    assert_eq!(
        std::env::var_os("XAUTHORITY").as_deref(),
        Some(root.join("auth").as_os_str())
    );
    assert!(std::env::var("DISPLAY").is_ok_and(|display| display.starts_with("127.0.0.1:")));

    let state = Rc::new(RefCell::new(State::default()));
    let for_window = state.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        assert_eq!(cx.compositor_name(), "X11");
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(300.), px(200.)),
                    cx,
                ))),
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
                    let activation =
                        cx.observe_window_activation(window, |this: &mut Vault, window, cx| {
                            if !window.is_window_active() {
                                let mut state = this.state.borrow_mut();
                                if state.latest.take().is_some() {
                                    state.epoch += 1;
                                }
                            }
                            cx.notify();
                        });
                    Vault {
                        state: for_window,
                        focus,
                        _activation: activation,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
        let timer = cx.background_executor().timer(Duration::from_secs(35));
        cx.spawn(async move |cx| {
            timer.await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
    assert!(state.borrow().finished, "native fixture was not completed");
}
