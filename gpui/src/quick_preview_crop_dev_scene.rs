//! In-process, ignored Browser smoke fixture. This file is absent from the
//! binary regardless of the dev library feature. No profile writes or review.
use super::*;
use gpui::{Global, Pixels, Size, WindowId};
use std::cell::RefCell;
use wanderer_gpui::quick_preview::{DevCropScene, DevCropSceneTicket};

struct Harness {
    synthetic: PathBuf,
    track: Rc<RefCell<Track>>,
}
impl Global for Harness {}

pub(super) fn initial_fields(path: &Path, original: [u32; 4], cx: &App) -> [u32; 4] {
    if cx
        .try_global::<Harness>()
        .is_some_and(|h| h.synthetic == path)
        && original == [0, 0, 96, 144]
    {
        [12, 19, 23, 31]
    } else {
        original
    }
}

pub(super) fn fixture_mode(cx: &App) -> bool {
    cx.try_global::<Harness>().is_some()
}

#[derive(Default)]
struct Track {
    epoch: usize,
    before: Option<(PhotoCrop, String, gpui::ImageId)>,
    first: Option<Fact>,
    current: Option<Fact>,
    returned: bool,
    returned_paint: Option<Fact>,
    resized: bool,
    finished: bool,
    dispatched: u8,
}

#[derive(Clone, Copy)]
struct Fact {
    epoch: usize,
    window: WindowId,
    viewport: Size<Pixels>,
    photo: Bounds<Pixels>,
    image: usize,
}

pub(super) struct State {
    track: Option<Rc<RefCell<Track>>>,
    phase: Phase,
}

enum Phase {
    Original,
    Pending(DevCropSceneTicket),
    Rotated(DevCropScene),
}

impl State {
    pub(super) fn for_opener(path: &Path, cx: &App) -> Self {
        let track = cx
            .try_global::<Harness>()
            .filter(|h| path == h.synthetic && cx.compositor_name() == "X11")
            .map(|h| h.track.clone());
        Self {
            track,
            phase: Phase::Original,
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.track.is_some() && matches!(self.phase, Phase::Original)
    }

    pub(super) fn cancel(&self) {
        if let Phase::Pending(ticket) = &self.phase {
            ticket.cancel();
        }
    }

    pub(super) fn back(&mut self, window: &mut Window, cx: &mut Context<Browser>) -> bool {
        match &self.phase {
            Phase::Original => return false,
            Phase::Pending(ticket) => ticket.cancel(),
            Phase::Rotated(_) => {
                let Phase::Rotated(scene) = std::mem::replace(&mut self.phase, Phase::Original)
                else {
                    unreachable!()
                };
                window.drop_image(scene.image().clone()).unwrap();
                let mut track = self.track.as_ref().unwrap().borrow_mut();
                track.epoch += 1;
                track.current = None;
                track.returned = true;
            }
        }
        cx.notify();
        true
    }

    pub(super) fn original_paint(&self, form: &Form, cx: &App) -> Option<Paint> {
        let track = self.track.as_ref()?.clone();
        if !track.borrow().returned {
            return None;
        }
        let draft = form.draft(cx)?;
        Some(Paint {
            track,
            draft,
            image: form.source.id.0,
            rotated: false,
        })
    }
}

pub(super) struct Paint {
    track: Rc<RefCell<Track>>,
    draft: PhotoCrop,
    image: usize,
    rotated: bool,
}

impl Paint {
    pub(super) fn clear(&self) {
        let mut track = self.track.borrow_mut();
        if self.rotated {
            track.current = None;
        } else {
            track.returned_paint = None;
        }
    }

    pub(super) fn record(
        &self,
        window: &Window,
        canvas: Bounds<Pixels>,
        photo: Bounds<Pixels>,
        image: usize,
        grid: ImageSize,
        crop: Option<Crop>,
    ) {
        let scale = window.scale_factor();
        if !window.is_window_active()
            || image != self.image
            || crop != Some(self.draft.crop())
            || grid != self.draft.oriented_size()
            || !scale.is_finite()
            || scale <= 0.
            || f32::from(photo.size.width) * scale < 1.
            || f32::from(photo.size.height) * scale < 1.
        {
            return;
        }
        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
        if ![canvas, window.content_mask().bounds, viewport]
            .into_iter()
            .all(|limit| {
                limit.left() <= photo.left()
                    && limit.right() >= photo.right()
                    && limit.top() <= photo.top()
                    && limit.bottom() >= photo.bottom()
            })
        {
            return;
        }
        let mut track = self.track.borrow_mut();
        let fact = Fact {
            epoch: track.epoch,
            window: window.window_handle().window_id(),
            viewport: window.viewport_size(),
            photo,
            image,
        };
        if self.rotated {
            track.first.get_or_insert(fact);
            track.current = Some(fact);
        } else {
            track.returned_paint = Some(fact);
        }
    }
}

pub(super) fn inspect(form: &Form, cx: &Context<Browser>) -> Option<Div> {
    let (caption, scene) = match &form.dev.phase {
        Phase::Original => return None,
        Phase::Pending(_) => ("Preparing fixture rotation…", None),
        Phase::Rotated(scene) => ("Rotation preview · no file changes", Some(scene)),
    };
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p_4()
        .gap_3()
        .key_context("PhotoCrop")
        .track_focus(&form.status)
        .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
            if e.keystroke.key == "escape" && !e.is_held {
                this.back_from_crop(window, cx);
            }
            cx.stop_propagation();
        }))
        .child(div().text_lg().child(caption));
    if let Some(scene) = scene {
        let draft = scene.draft();
        panel = panel.child(crop_picture(
            scene.image().clone(),
            draft.oriented_size(),
            Some(draft.crop()),
            None,
            None,
            false,
            Some(Paint {
                track: form.dev.track.as_ref()?.clone(),
                draft,
                image: scene.image().id.0,
                rotated: true,
            }),
            cx,
        ));
    }
    Some(
        panel.child(
            button(
                cx,
                "fixture-back-to-original",
                if scene.is_some() {
                    "Back to original"
                } else {
                    "Cancel rotation"
                },
            )
            .role(gpui::Role::Button)
            .on_click(cx.listener(|this, _, window, cx| {
                this.back_from_crop(window, cx);
            })),
        ),
    )
}

impl Browser {
    pub(super) fn invalidate_dev_crop_scene(
        &mut self,
        id: &Rc<()>,
        deactivate: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self
            .quick_preview
            .as_mut()
            .and_then(|p| p.crop.as_mut())
            .filter(|form| Rc::ptr_eq(id, &form.id))
        else {
            return;
        };
        let Some(track) = &form.dev.track else {
            return;
        };
        let mut t = track.borrow_mut();
        t.epoch += 1;
        if t.current.take().is_some() && !deactivate {
            t.resized = true;
        }
        t.returned_paint = None;
        if deactivate {
            form.dev.cancel();
        }
        cx.notify();
    }

    pub(super) fn start_dev_crop_scene(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview_reader_busy || !self.current_crop() || !window.is_window_active() {
            return;
        }
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let Some(form) = preview.crop.as_mut().filter(|f| {
            f.dev.ready()
                && matches!(f.phase, CropPhase::Edit)
                && !f.pointer.as_ref().is_some_and(pointer::Pointer::editing)
        }) else {
            return;
        };
        let (Some(draft), Some(name)) = (
            form.draft(cx),
            form.leaf.read(cx).submission().map(str::to_owned),
        ) else {
            return;
        };
        let Some(opener) = preview.crop_opener.as_mut() else {
            return;
        };
        let Some(bound) = opener.bound.as_ref() else {
            return;
        };
        let Ok((ticket, work)) = bound.prepare_dev_scene(draft) else {
            return;
        };
        let bound = opener.bound.take().unwrap();
        let id = form.id.clone();
        let preview_id = preview.id;
        let track = form.dev.track.as_ref().unwrap().clone();
        {
            let mut track = track.borrow_mut();
            track.before = Some((draft, name, form.source.id));
            track.dispatched += 1;
            track.epoch += 1;
            track.current = None;
        }
        form.dev.phase = Phase::Pending(ticket);
        form.status.focus(window, cx);
        self.preview_reader_busy = true;
        let job = cx
            .background_executor()
            .spawn(async move { bound.run_dev_scene(work) });
        cx.spawn_in(window, async move |browser, cx| {
            let (bound, result) = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                this.preview_reader_busy = false;
                if this.current_crop()
                    && let Some(preview) =
                        this.quick_preview.as_mut().filter(|p| p.id == preview_id)
                    && let Some(form) = preview.crop.as_mut().filter(|f| Rc::ptr_eq(&f.id, &id))
                    && let Phase::Pending(ticket) = &form.dev.phase
                    && let Some(opener) = preview.crop_opener.as_mut()
                    && opener.bound.is_none()
                    && Arc::ptr_eq(bound.image(), &form.source)
                {
                    let source_current = bound.dev_scene_source_current();
                    opener.bound = source_current.then_some(bound);
                    form.dev.phase = match result {
                        Ok(scene)
                            if source_current
                                && window.is_window_active()
                                && ticket.accepts(&scene) =>
                        {
                            Phase::Rotated(scene)
                        }
                        _ => Phase::Original,
                    };
                    form.status.focus(window, cx);
                    cx.notify();
                }
                this.read_latest_preview(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn finish_dev_crop_scene(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(h) = cx.try_global::<Harness>() else {
            return false;
        };
        let mut track = h.track.borrow_mut();
        let Some(form) = self.quick_preview.as_ref().and_then(|p| p.crop.as_ref()) else {
            return false;
        };
        let (Some((draft, name, original)), Some(first), Some(returned)) =
            (&track.before, track.first, track.returned_paint)
        else {
            return false;
        };
        assert!(track.returned && track.resized && track.current.is_none());
        assert!(form.dev.ready() && !self.preview_reader_busy && self.current_crop());
        assert_eq!(track.dispatched, 1);
        assert_eq!(form.draft(cx), Some(*draft));
        assert_eq!(form.leaf.read(cx).submission(), Some(name.as_str()));
        assert_eq!(form.source.id, *original);
        assert_ne!(first.image, returned.image);
        assert!(
            returned.epoch > first.epoch
                && returned.photo != first.photo
                && returned.viewport != first.viewport
        );
        assert_eq!(returned.window, window.window_handle().window_id());
        track.finished = true;
        drop(track);
        cx.quit();
        true
    }
}

#[test]
#[ignore = "requires a disposable X11 profile and native input/capture driver"]
fn browser_rotated_crop_scene_returns_to_exact_original() {
    use std::{fs, time::Duration};
    // Explicitly require a fresh developer-run profile. Reject a normal HOME
    // or XDG dir before touching Browser setup. No arbitrary source input.
    let temp = std::env::temp_dir().canonicalize().unwrap();
    assert!(temp != Path::new("/") && temp != Path::new("/tmp"));
    for var in [
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        let value =
            PathBuf::from(std::env::var_os(var).expect("missing isolated profile environment"));
        let canonical = value.canonicalize().unwrap();
        assert!(canonical.starts_with(&temp) && canonical != temp);
        assert!(
            fs::read_dir(canonical).unwrap().next().is_none(),
            "profile not fresh"
        );
    }
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("Home");
    let folder = home.join("Pictures");
    let source = folder.join("Scene.png");
    fs::create_dir_all(&folder).unwrap();
    let pixels = [
        [231, 25, 33, 255],
        [96, 96, 96, 255],
        [24, 207, 76, 128],
        [29, 47, 241, 255],
        [252, 11, 205, 0],
        [228, 179, 42, 255],
    ];
    let bytes: Vec<_> = (0..96)
        .flat_map(|y| (0..144).flat_map(move |x| pixels[y / 48 * 3 + x / 48]))
        .collect();
    let mut png = Vec::new();
    {
        let mut info = png::Info::with_size(144, 96);
        info.color_type = png::ColorType::Rgba;
        info.bit_depth = png::BitDepth::Eight;
        info.exif_metadata = Some(std::borrow::Cow::Borrowed(&[
            0x49, 0x49, 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0,
            0,
        ]));
        let mut writer = png::Encoder::with_info(&mut png, info)
            .unwrap()
            .write_header()
            .unwrap();
        writer.write_image_data(&bytes).unwrap();
        writer.finish().unwrap();
    }
    fs::write(&source, &png).unwrap();
    let track = Rc::new(RefCell::new(Track::default()));
    let fixture = Harness {
        synthetic: source.clone(),
        track: track.clone(),
    };
    gpui_platform::application().run(move |cx| {
        assert_eq!(cx.compositor_name(), "X11");
        cx.set_global(fixture);
        let loaded = settings_view::Settings::load(Some(&home));
        assert!(bind_startup_shortcuts(cx, Some(loaded.shortcuts.active())));
        let bounds = Bounds::centered(None, size(px(1160.), px(760.)), cx);
        cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Synthetic Browser crop rotation".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    Browser::new(
                        window,
                        Some(folder),
                        Ok(home),
                        session_view::Session::default(),
                        settings_view::Settings::from_loaded(loaded),
                        desktop_terminal_view::DesktopTerminal::load(),
                        cx,
                    )
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
        let timer = cx.background_executor().timer(Duration::from_secs(28));
        cx.spawn(async move |cx| {
            timer.await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
    assert!(
        track.borrow().finished,
        "Browser did not complete native inspect/return smoke"
    );
    assert_eq!(fs::read(&source).unwrap(), png);
    assert_eq!(fs::read_dir(source.parent().unwrap()).unwrap().count(), 1);
}
