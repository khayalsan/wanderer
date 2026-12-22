//! Ignored native test for the actual Browser. No reorder command, file launch, or normal-build hooks.
use super::*;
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
}

struct Painted {
    body: Body,
    clip: Bounds<Pixels>,
    origin: Point<Pixels>,
    y: Pixels,
    scroll_serial: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Hit(PaneId, u64, PathBuf);

struct Press {
    id: u64,
    hit: Option<Hit>,
    position: Point<Pixels>,
}

struct LeftRelease {
    down: Press,
    hit: Option<Hit>,
    position: Point<Pixels>,
}

type PeerBasis = (PaneId, Arc<Location>, Arc<[usize]>, Option<PathBuf>);

#[derive(Default)]
struct Observation {
    installed: bool,
    seeded: bool,
    lost: bool,
    serial: u64,
    scroll_serial: u64,
    body: HashMap<PaneId, Painted>,
    held: HashMap<MouseButton, Press>,
    left_release: Option<LeftRelease>,
    peer: Option<PeerBasis>,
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
        |Hit(pane, tab, path)| format!("{}:{tab}:{}", side(*pane), name(path)),
    )
}

impl Observation {
    fn hit(&self, position: Point<Pixels>) -> Option<Hit> {
        let mut matches = self.body.values().filter(|paint| {
            paint.scroll_serial == self.scroll_serial
                && paint.y == paint.body.scroll.0.borrow().base_handle.offset().y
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
        Some(Hit(body.pane, body.tab, row.path.clone()))
    }
}

impl Body {
    pub(super) fn paint(&self, bounds: Bounds<Pixels>, window: &Window) {
        let y = self.scroll.0.borrow().base_handle.offset().y;
        let Some(probe) = self.probe.0.upgrade() else {
            return;
        };
        let mut obs = probe.borrow_mut();
        assert!(
            obs.installed,
            "Browser observer must paint before real rows"
        );
        let scroll_serial = obs.scroll_serial;
        if obs.body.get(&self.pane).is_none_or(|old| {
            !Arc::ptr_eq(&old.body.location, &self.location)
                || !Arc::ptr_eq(&old.body.order, &self.order)
                || old.body.layout != self.layout
                || old.y != y
                || old.scroll_serial != scroll_serial
        }) {
            println!(
                "BROWSER_PAINT pane={} path={} tab={} layout={:?} scroll={scroll_serial} y={} seeded={} held={}",
                side(self.pane),
                name(&self.location.path),
                self.tab,
                self.layout,
                f32::from(y),
                obs.seeded,
                obs.held.len()
            );
        }
        obs.body.insert(
            self.pane,
            Painted {
                body: self.clone(),
                clip: bounds.intersect(&window.content_mask().bounds),
                origin: bounds.origin,
                y,
                scroll_serial,
            },
        );
    }
}

impl Probe {
    pub(super) fn weak(&self) -> WeakProbe {
        WeakProbe(Rc::downgrade(&self.0))
    }

    fn new() -> Self {
        Self(Rc::default())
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
                            obs.seeded = true; // This empty observer paints before any file-row handlers.
                            println!("BROWSER_OBSERVER first root paint");
                        }
                    }
                    let down = probe.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let mut obs = down.borrow_mut();
                        obs.serial += 1;
                        obs.left_release = None;
                        let hit = obs.hit(event.position);
                        let id = obs.serial;
                        println!(
                            "BROWSER_DOWN {id} {:?} {}",
                            event.button,
                            describe(hit.as_ref())
                        );
                        let previous = obs.held.insert(
                            event.button,
                            Press {
                                id,
                                hit,
                                position: event.position,
                            },
                        );
                        obs.lost |= previous.is_some();
                    });
                    let up = probe.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let mut obs = up.borrow_mut();
                        let hit = obs.hit(event.position);
                        let down = obs.held.remove(&event.button);
                        println!(
                            "BROWSER_UP {:?} from={:?} {} still_held={}",
                            event.button,
                            down.as_ref().map(|d| d.id),
                            describe(hit.as_ref()),
                            obs.held.len()
                        );
                        if event.button == MouseButton::Left {
                            obs.left_release = down.map(|down| LeftRelease {
                                down,
                                hit,
                                position: event.position,
                            });
                        }
                    });
                    let wheel = probe.clone();
                    window.on_mouse_event(move |event: &ScrollEvent, phase, _, _| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let mut obs = wheel.borrow_mut();
                        let hit = obs.hit(event.position);
                        obs.scroll_serial += 1;
                        println!(
                            "BROWSER_WHEEL {} {}",
                            obs.scroll_serial,
                            describe(hit.as_ref())
                        );
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    pub(super) fn row(&self, pane: PaneId, path: &Path, event: &ClickEvent) {
        let obs = self.0.borrow();
        let exact = match (event, &obs.left_release) {
            (ClickEvent::Mouse(click), Some(release))
                if click.down.button == MouseButton::Left
                    && click.up.button == MouseButton::Left
                    && click.down.position == release.down.position
                    && click.up.position == release.position =>
            {
                release.hit.as_ref().is_some_and(|hit| {
                    release.down.hit.as_ref() == Some(hit) && hit.0 == pane && hit.2 == path
                })
            }
            _ => false,
        };
        println!(
            "BROWSER_ROW {}:{} exact_left={exact}",
            side(pane),
            name(path)
        );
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
                && body.scroll.0.borrow().deferred_scroll_to_item.is_none()
                && paint.scroll_serial == obs.scroll_serial
                && paint.y == body.scroll.0.borrow().base_handle.offset().y
        });
        let verdict = if !obs.seeded || obs.lost || !window.is_window_active() {
            "lost"
        } else if !obs.held.is_empty() {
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
        match event.keystroke.key.as_str() {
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
                    browser.native_fence = Some(Probe::new());
                    cx.observe_window_activation(window, |browser: &mut Browser, window, _| {
                        if !window.is_window_active()
                            && let Some(probe) = browser.native_fence.as_ref()
                        {
                            let mut obs = probe.0.borrow_mut();
                            obs.lost |= !obs.held.is_empty();
                            obs.left_release = None;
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
