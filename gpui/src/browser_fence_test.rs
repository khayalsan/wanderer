//! Ignored native test for the actual Browser. No reorder command, file launch, or normal-build hooks.
use super::viewport_fence::{Fence, Readiness, ScrollStamp};
use super::*;
#[path = "thumbnail_viewport_test.rs"]
mod thumbnail_viewport;
use gpui::{ClickEvent, KeyDownEvent, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point};
use std::{cell::RefCell, path::Path};
use wanderer_gpui::{navigation::Location, pane_zoom::Geometry};

#[derive(Clone)]
pub(super) struct Probe(Rc<RefCell<Observation>>);

#[derive(Clone)]
pub(super) struct WeakProbe(std::rc::Weak<RefCell<Observation>>);

#[derive(Clone)]
pub(super) struct Body {
    pub probe: WeakProbe,
    pub origin: VisualSelectionOrigin,
    pub pane: PaneId,
    pub tab: u64,
    pub layout: Layout,
    pub location: Arc<Location>,
    pub order: Arc<[usize]>,
    pub geometry: Geometry,
    pub scroll: UniformListScrollHandle,
    pub active_scope: Option<wanderer_gpui::panes::PaneTypesOrigin>,
    pub settled: bool,
    pub zoom: Zoom,
}

struct Painted {
    body: Body,
    clip: Bounds<Pixels>,
    origin: Point<Pixels>,
    y: Pixels,
    scroll: Option<ScrollStamp>,
}

#[derive(Clone)]
struct Hit {
    body: Body,
    path: PathBuf,
    scroll: ScrollStamp,
    clip: Bounds<Pixels>,
    origin: Point<Pixels>,
}

impl Hit {
    fn matches(&self, other: &Self) -> bool {
        let (a, b) = (&self.body, &other.body);
        self.path == other.path
            && a.pane == b.pane
            && a.tab == b.tab
            && a.layout == b.layout
            && Arc::ptr_eq(&a.location, &b.location)
            && Arc::ptr_eq(&a.order, &b.order)
            && Rc::ptr_eq(&a.scroll.0, &b.scroll.0)
            && self.scroll == other.scroll
            && self.clip == other.clip
            && self.origin == other.origin
            && a.geometry.columns == b.geometry.columns
            && a.geometry.tile_width == b.geometry.tile_width
            && a.geometry.row_height == b.geometry.row_height
    }
}

struct RowClick {
    pane: PaneId,
    path: PathBuf,
    down: MouseDownEvent,
    up: MouseUpEvent,
}

type PeerBasis = (PaneId, Arc<Location>, Arc<[usize]>, Option<PathBuf>);

#[derive(Default)]
struct Observation {
    installed: bool,
    fence: Fence<Hit>,
    body: HashMap<PaneId, Painted>,
    previous_body: HashMap<PaneId, Painted>,
    row_click: Option<RowClick>,
    peer: Option<PeerBasis>,
    thumbnail: Option<thumbnail_viewport::Observation>,
}

fn name(name: &Path) -> &str {
    name.file_name().and_then(|s| s.to_str()).unwrap_or("?")
}

fn side(pane: PaneId) -> &'static str {
    if pane == PaneId::Primary {
        "left"
    } else {
        "right"
    }
}

fn describe(hit: Option<&Hit>) -> String {
    hit.map_or_else(
        || "outside".into(),
        |hit| {
            format!(
                "{}:{}:{}",
                side(hit.body.pane),
                hit.body.tab,
                name(&hit.path)
            )
        },
    )
}

impl Observation {
    fn scroll_stamp(&self, scroll: &UniformListScrollHandle) -> Option<ScrollStamp> {
        let handle = scroll.0.borrow();
        self.fence.stamp(
            handle.base_handle.offset(),
            handle.base_handle.max_offset(),
            handle.deferred_scroll_to_item.is_some(),
        )
    }

    fn hit(&self, position: Point<Pixels>) -> Option<Hit> {
        let mut matches = self.body.values().filter(|paint| {
            paint.scroll.is_some()
                && paint.scroll == self.scroll_stamp(&paint.body.scroll)
                && paint.clip.contains(&position)
        });
        let paint = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let body = &paint.body;
        let row =
            (f32::from(position.y - paint.origin.y - paint.y) / body.geometry.row_height).floor();
        let col = if body.layout == Layout::Grid {
            (f32::from(position.x - paint.origin.x) / body.geometry.tile_width).floor()
        } else {
            0.
        };
        if !row.is_finite() || row < 0. || col < 0. || col >= body.geometry.columns as f32 {
            return None;
        }
        let index = (row as usize)
            .checked_mul(body.geometry.columns)?
            .checked_add(col as usize)?;
        let &slot = body.order.get(index)?;
        let row = body.location.rows.get(slot)?; // Display-only slots are never targets.
        Some(Hit {
            body: body.clone(),
            path: row.path.clone(),
            scroll: paint.scroll?,
            clip: paint.clip,
            origin: paint.origin,
        })
    }
}

impl Body {
    pub(super) fn paint_thumbnail_line(
        &self,
        line: usize,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) {
        let Some(probe) = self.probe.0.upgrade() else {
            return;
        };
        if let Some(observation) = probe.borrow_mut().thumbnail.as_mut() {
            observation.line(self, line, bounds, window.content_mask().bounds);
        }
    }

    pub(super) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let y = self.scroll.0.borrow().base_handle.offset().y;
        let Some(probe) = self.probe.0.upgrade() else {
            return;
        };
        let mut obs = probe.borrow_mut();
        assert!(
            obs.installed,
            "Browser observer must paint before real rows"
        );
        let scroll_serial = obs.fence.scroll_epoch();
        let scroll = obs.scroll_stamp(&self.scroll);
        if obs.previous_body.get(&self.pane).is_none_or(|old| {
            !Arc::ptr_eq(&old.body.location, &self.location)
                || !Arc::ptr_eq(&old.body.order, &self.order)
                || old.body.layout != self.layout
                || old.y != y
                || old.scroll != scroll
        }) {
            println!(
                "BROWSER_PAINT pane={} path={} tab={} layout={:?} scroll={scroll_serial} y={} seeded={} held={}",
                side(self.pane),
                name(&self.location.path),
                self.tab,
                self.layout,
                f32::from(y),
                !matches!(obs.fence.readiness(), Readiness::Unseeded | Readiness::Lost),
                obs.fence.held_count()
            );
        }
        let clip = bounds.intersect(&window.content_mask().bounds);
        if let Some(thumbnail) = obs
            .thumbnail
            .as_mut()
            .filter(|_| self.active_scope.is_some())
        {
            thumbnail.viewport(self, bounds, clip, window.viewport_size(), scroll);
            thumbnail.draw(window);
        }
        obs.body.insert(
            self.pane,
            Painted {
                body: self.clone(),
                clip,
                origin: bounds.origin,
                y,
                scroll,
            },
        );
    }
}

impl Probe {
    pub(super) fn weak(&self) -> WeakProbe {
        WeakProbe(Rc::downgrade(&self.0))
    }

    fn new(source: Option<PathBuf>) -> Self {
        let thumbnail = std::env::var_os("WANDERER_THUMBNAIL_PROBE")
            .is_some_and(|value| value == "1")
            .then(|| thumbnail_viewport::Observation::new(source));
        Self(Rc::new(RefCell::new(Observation {
            thumbnail,
            ..Observation::default()
        })))
    }

    pub(super) fn nominates_thumbnails(&self) -> bool {
        self.0.borrow().thumbnail.is_some()
    }

    pub(super) fn validate_thumbnail(&self, browser: &Browser, window: &mut Window) {
        let mut obs = self.0.borrow_mut();
        let active = browser.state.active_id();
        let scroll = obs
            .body
            .get(&active)
            .and_then(|p| obs.scroll_stamp(&p.body.scroll));
        if let Some(thumbnail) = &mut obs.thumbnail {
            thumbnail.check_live(browser, window, scroll);
        }
    }

    pub(super) fn settle_thumbnail(
        &self,
        browser: &Browser,
        window: &mut Window,
        job: wanderer_gpui::thumbnail_jobs::Job,
        frame: Option<Arc<gpui::RenderImage>>,
    ) {
        let mut obs = self.0.borrow_mut();
        let active = browser.state.active_id();
        let scroll = obs
            .body
            .get(&active)
            .and_then(|p| obs.scroll_stamp(&p.body.scroll));
        if let Some(thumbnail) = &mut obs.thumbnail {
            thumbnail.settle(browser, window, scroll, job, frame);
        }
    }

    pub(super) fn capture(&self) -> Div {
        let probe = self.0.clone();
        div().absolute().inset_0().child(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    {
                        let mut obs = probe.borrow_mut();
                        if !obs.installed {
                            obs.installed = true;
                            obs.fence.seed_before_input();
                            println!("BROWSER_OBSERVER first root paint");
                        }
                        let Observation {
                            body,
                            previous_body,
                            ..
                        } = &mut *obs;
                        std::mem::swap(body, previous_body);
                        body.clear();
                        if let Some(thumbnail) = obs.thumbnail.as_mut() {
                            thumbnail.begin_frame();
                        }
                    }
                    let down = probe.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let mut obs = down.borrow_mut();
                        let hit = obs.hit(event.position);
                        let id = obs.fence.down(event, hit.clone());
                        println!(
                            "BROWSER_DOWN {id} {:?} {}",
                            event.button,
                            describe(hit.as_ref())
                        );
                    });
                    let up = probe.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                        let mut obs = up.borrow_mut();
                        match phase {
                            DispatchPhase::Capture => {
                                obs.row_click = None;
                                let hit = obs.hit(event.position);
                                let from = obs.fence.up(event, hit.clone());
                                println!(
                                    "BROWSER_UP {:?} from={from:?} {} still_held={}",
                                    event.button,
                                    describe(hit.as_ref()),
                                    obs.fence.held_count()
                                );
                            }
                            DispatchPhase::Bubble => {
                                if let Some(click) = obs.row_click.take() {
                                    let exact = obs
                                        .fence
                                        .take_left(event, &click.down, &click.up)
                                        .is_some_and(|(down, up)| {
                                            up.as_ref().is_some_and(|up| {
                                                down.as_ref().is_some_and(|down| down.matches(up))
                                                    && up.body.pane == click.pane
                                                    && up.path == click.path
                                            })
                                        });
                                    println!(
                                        "BROWSER_ROW {}:{} exact_left={exact}",
                                        side(click.pane),
                                        name(&click.path),
                                    );
                                }
                                obs.fence.finish_release();
                            }
                        }
                    });
                    let wheel = probe.clone();
                    window.on_mouse_event(move |event: &ScrollEvent, phase, _, _| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let mut obs = wheel.borrow_mut();
                        let hit = obs.hit(event.position);
                        let epoch = obs.fence.wheel();
                        println!("BROWSER_WHEEL {epoch} {}", describe(hit.as_ref()));
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    pub(super) fn row(&self, pane: PaneId, path: &Path, event: &ClickEvent) {
        let mut obs = self.0.borrow_mut();
        if let ClickEvent::Mouse(click) = event
            && click.down.button == MouseButton::Left
            && click.up.button == MouseButton::Left
            && obs.row_click.is_none()
        {
            obs.row_click = Some(RowClick {
                pane,
                path: path.to_owned(),
                down: click.down.clone(),
                up: click.up.clone(),
            });
        } else {
            // GPUI can deliver a cloned click on a different button's actual release.
            println!("BROWSER_ROW {}:{} exact_left=false", side(pane), name(path));
            obs.fence.finish_release();
        }
    }

    fn status(&self, browser: &Browser, window: &Window) {
        let mut obs = self.0.borrow_mut();
        if let Some(pane) = browser.state.other_id()
            && let Some(tab) = browser.state.get(pane).map(|p| p.tab())
            && let Some(folder) = tab.location.as_ref()
            && obs.peer.is_none()
        {
            obs.peer = Some((
                pane,
                folder.clone(),
                tab.display_order(),
                tab.actionable_single().map(|row| row.path.clone()),
            ));
        }
        let peer = obs
            .peer
            .as_ref()
            .is_some_and(|(pane, folder, display, chosen)| {
                browser.state.get(*pane).is_some_and(|p| {
                    let tab = p.tab();
                    tab.location
                        .as_ref()
                        .is_some_and(|now| Arc::ptr_eq(now, folder))
                        && Arc::ptr_eq(display, &tab.display_order())
                        && chosen.as_deref() == tab.actionable_single().map(|r| r.path.as_path())
                })
            });
        let active = browser.state.active_id();
        let tab = browser.state.active().tab();
        let paint = obs.body.get(&active);
        let aligned = paint.is_some_and(|paint| {
            let body = &paint.body;
            body.tab == tab.id
                && body.layout == tab.view.layout
                && browser.state.is_visual_selection_current(&body.origin)
                && Arc::ptr_eq(&body.order, &tab.display_order())
                && browser
                    .scroll
                    .get(&(active, tab.id))
                    .is_some_and(|scroll| Rc::ptr_eq(&scroll.0, &body.scroll.0))
                && paint.scroll.is_some()
                && paint.scroll == obs.scroll_stamp(&body.scroll)
        });
        let verdict = if matches!(obs.fence.readiness(), Readiness::Unseeded | Readiness::Lost)
            || !window.is_window_active()
        {
            "lost"
        } else if obs.fence.readiness() == Readiness::Held {
            "held"
        } else if !aligned {
            "unpainted"
        } else if browser.workspace_modal_open()
            || browser.row_menu.is_some()
            || browser.sort_menu.is_none()
        {
            "outside-menu"
        } else {
            "ready"
        };
        println!(
            "BROWSER_PROBE {verdict} pane={} path={} tab={} layout={:?} peer_same={peer} chosen={} y={}",
            side(active),
            tab.location.as_ref().map_or("?", |l| name(&l.path)),
            tab.id,
            tab.view.layout,
            tab.actionable_single()
                .map_or("none", |row| name(&row.path)),
            paint.map_or(0., |paint| f32::from(paint.y))
        );
    }

    pub(super) fn probe_key(
        browser: &mut Browser,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Browser>,
    ) {
        let Some(probe) = browser.native_fence.as_ref() else {
            return;
        };
        if event.keystroke.modifiers.modified() || event.is_held {
            return;
        }
        let key = event.keystroke.key.as_str();
        if matches!(key, "f8" | "f11") {
            let mut obs = probe.0.borrow_mut();
            let active = browser.state.active_id();
            let scroll = obs
                .body
                .get(&active)
                .and_then(|p| obs.scroll_stamp(&p.body.scroll));
            if let Some(thumbnail) = obs.thumbnail.as_mut().filter(|t| t.renders_thumbnail()) {
                if key == "f8" {
                    thumbnail.arm(browser, window, scroll, cx);
                } else {
                    thumbnail.expose(browser, window, scroll, cx);
                }
                cx.stop_propagation();
                return;
            }
        }
        if matches!(key, "f7" | "f9" | "f10") {
            let mut obs = probe.0.borrow_mut();
            if obs.thumbnail.is_some() {
                let active = browser.state.active_id();
                let scroll = obs
                    .body
                    .get(&active)
                    .and_then(|p| obs.scroll_stamp(&p.body.scroll));
                obs.thumbnail
                    .as_mut()
                    .unwrap()
                    .report(key, browser, window, scroll);
                cx.stop_propagation();
                return;
            }
        }
        match key {
            "f8" => probe.status(browser, window),
            "f12" => cx.quit(),
            _ => return,
        }
        cx.stop_propagation();
    }
}

/// Use only the throwaway roots made by the separate Xvfb harness.
#[test]
#[ignore = "requires the disposable X11 browser-fence harness and external native input"]
fn actual_browser_x11_fence() {
    let root =
        PathBuf::from(std::env::var_os("WANDERER_FENCE_FIXTURE").expect("disposable fixture root"));
    assert_eq!(root.canonicalize().unwrap(), root);
    let home = root.join("home");
    assert_eq!(std::env::var_os("HOME").as_deref(), Some(home.as_os_str()));
    for (var, name) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_RUNTIME_DIR", "run"),
    ] {
        let directory = root.join(name);
        assert_eq!(
            std::env::var_os(var).as_deref(),
            Some(directory.as_os_str())
        );
        assert_eq!(directory.canonicalize().unwrap(), directory);
    }
    // No saved profiles or session store in this Browser.
    assert!(!root.join("config/wanderer-gpui").exists());
    let left = home.join("left");
    let right = home.join("right");
    assert_eq!(left.canonicalize().unwrap(), left);
    assert_eq!(right.canonicalize().unwrap(), right);

    let source = std::env::var_os("WANDERER_THUMBNAIL_RENDER")
        .is_some_and(|value| value == "1")
        .then(|| {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(root.parent(), Some(Path::new("/tmp")));
            assert!(
                root.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("wanderer-thumbnail-view-test-"))
            );
            assert_eq!(
                std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::env::var_os("XAUTHORITY").as_deref(),
                Some(root.join("xauth").as_os_str())
            );
            assert!(
                std::env::var("DISPLAY").is_ok_and(|display| display.starts_with("127.0.0.1:"))
            );
            left.join("Left001.jpg")
        });
    gpui_platform::application().run(move |cx| {
        assert_eq!(
            cx.compositor_name(),
            "X11",
            "this proof only exercises real X11 event dispatch"
        );
        bind_startup_shortcuts(cx, None);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(33.), px(33.)),
                    size(px(1160.), px(720.)),
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Wanderer Browser Fence Test".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let settings = settings_view::Settings::from_loaded(
                        settings_view::Settings::load(Some(&home)),
                    );
                    let mut browser = Browser::new(
                        window,
                        Some(left),
                        Ok(home),
                        Default::default(),
                        settings,
                        desktop_terminal_view::DesktopTerminal::load(),
                        cx,
                    );
                    browser.native_fence = Some(Probe::new(source));
                    cx.observe_window_activation(window, |browser: &mut Browser, window, _| {
                        if !window.is_window_active()
                            && let Some(probe) = browser.native_fence.as_ref()
                        {
                            let mut obs = probe.0.borrow_mut();
                            obs.fence.blur();
                            obs.row_click = None;
                            if let Some(thumbnail) = &mut obs.thumbnail {
                                thumbnail.revoke(window);
                            }
                        }
                    })
                    .detach();
                    let peer = browser.state.open_split();
                    browser.go_in(peer, right, Intent::Open, cx);
                    browser
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
