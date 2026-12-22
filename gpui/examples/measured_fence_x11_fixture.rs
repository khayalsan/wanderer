//! Run under a disposable X11 display: `cargo run --locked --manifest-path gpui/Cargo.toml --features ui --example measured_fence_x11_fixture`.
//! Synthetic rows only: F2 menu, F3 fresh row IDs, F4 repaint, F5 pending scroll.
//! Lost-release state deliberately stays fail-closed for the rest of this fixture run.
#[cfg(target_os = "linux")]
mod x11_fixture {
    use gpui::{
        App, Bounds, ClickEvent, Context, DispatchPhase, ElementId, FocusHandle, KeyDownEvent,
        MouseButton, MouseDownEvent, MouseExitEvent, MouseUpEvent, Pixels, Point, ScrollEvent,
        ScrollStrategy, Subscription, TitlebarOptions, UniformListScrollHandle, Window,
        WindowBounds, WindowOptions, canvas, div, point, prelude::*, px, rgb, size, uniform_list,
    };
    use std::{cell::RefCell, collections::HashMap, rc::Rc};

    const ROWS: usize = 64;
    const ROW_HEIGHT: f32 = 32.;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Hit {
        Row { epoch: u64, slot: usize },
        Menu(u64),
        Other,
    }

    #[derive(Clone, Copy)]
    struct Paint {
        clip: Bounds<Pixels>,
        epoch: u64,
        scroll_serial: u64,
        y: Pixels,
    }

    #[derive(Clone, Copy)]
    struct Press {
        serial: u64,
        hit: Hit,
        pos: Point<Pixels>,
    }

    #[derive(Clone, Copy)]
    struct Release {
        down: Press,
        hit: Hit,
        pos: Point<Pixels>,
    }

    #[derive(Default)]
    struct Trace {
        paint: Option<Paint>,
        menu: Option<(u64, Bounds<Pixels>)>,
        held: HashMap<MouseButton, Press>,
        primary_release: Option<Release>,
        lost: bool,
        serial: u64,
        scroll_serial: u64,
        paint_serial: u64,
    }

    impl Trace {
        fn hit(&self, pos: Point<Pixels>) -> Hit {
            if let Some((menu, bounds)) = self.menu
                && bounds.contains(&pos)
            {
                return Hit::Menu(menu);
            }
            if let Some(paint) = self.paint
                && paint.clip.contains(&pos)
                && paint.scroll_serial == self.scroll_serial
            {
                let slot = (f32::from(pos.y - paint.clip.top() - paint.y) / ROW_HEIGHT) as usize;
                if slot < ROWS {
                    return Hit::Row {
                        epoch: paint.epoch,
                        slot,
                    };
                }
            }
            Hit::Other
        }

        fn down(&mut self, event: &MouseDownEvent) {
            self.serial += 1;
            self.primary_release = None;
            let hit = self.hit(event.position);
            let old = self.held.insert(
                event.button,
                Press {
                    serial: self.serial,
                    hit,
                    pos: event.position,
                },
            );
            self.lost |= old.is_some();
            println!("CAPTURE down {} {:?} {:?}", self.serial, event.button, hit);
        }

        fn up(&mut self, event: &MouseUpEvent) {
            let hit = self.hit(event.position);
            let down = self.held.remove(&event.button);
            if event.button == MouseButton::Left {
                self.primary_release = down.map(|down| Release {
                    down,
                    hit,
                    pos: event.position,
                });
            }
            println!(
                "CAPTURE up {:?} from={:?} to={hit:?}",
                event.button,
                down.map(|d| d.serial)
            );
        }

        fn paint(&mut self, clip: Bounds<Pixels>, epoch: u64, y: Pixels) {
            self.paint_serial += 1;
            if !self.held.is_empty() {
                println!(
                    "REPAINT frame={} held={}",
                    self.paint_serial,
                    self.held.len()
                );
            }
            if self.paint.is_none_or(|paint| {
                paint.epoch != epoch || paint.scroll_serial != self.scroll_serial || paint.y != y
            }) {
                println!(
                    "PAINT epoch={epoch} scroll={} y={}",
                    self.scroll_serial,
                    f32::from(y)
                );
            }
            self.paint = Some(Paint {
                clip,
                epoch,
                scroll_serial: self.scroll_serial,
                y,
            });
        }
    }

    struct Fixture {
        trace: Rc<RefCell<Trace>>,
        scroll: UniformListScrollHandle,
        focus: FocusHandle,
        epoch: u64,
        menu: Option<u64>,
        menu_counter: u64,
        _activation: Subscription,
    }

    impl Fixture {
        fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            let activation = cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                if !window.is_window_active() {
                    let mut trace = this.trace.borrow_mut();
                    trace.lost |= !trace.held.is_empty();
                    trace.paint = None;
                    trace.menu = None;
                    trace.primary_release = None;
                    this.menu = None;
                    println!("ACTIVATION lost held={}", trace.held.len());
                    cx.notify();
                }
            });
            Self {
                trace: Rc::default(),
                scroll: UniformListScrollHandle::new(),
                focus,
                epoch: 1,
                menu: None,
                menu_counter: 0,
                _activation: activation,
            }
        }

        fn body_reason(&self, trace: &Trace, window: &Window) -> &'static str {
            if !window.is_window_active() || window.captured_hitbox().is_some() {
                "window"
            } else if trace.lost {
                "lost"
            } else if !trace.held.is_empty() {
                "held"
            } else if self.scroll.0.borrow().deferred_scroll_to_item.is_some() {
                "pending-scroll"
            } else if trace.paint.is_none_or(|paint| {
                paint.epoch != self.epoch
                    || paint.scroll_serial != trace.scroll_serial
                    || paint.y != self.scroll.0.borrow().base_handle.offset().y
            }) {
                "unpainted"
            } else {
                "ready"
            }
        }

        fn probe(&self, key: &'static str, click: Option<&ClickEvent>, window: &Window) {
            let trace = self.trace.borrow();
            let mut outcome = self.body_reason(&trace, window);
            if outcome == "ready" && key != "scripted-scroll" {
                if self.menu.is_none() || trace.menu.map(|(id, _)| id) != self.menu {
                    outcome = "menu";
                } else if let Some(click) = click {
                    let good = match (click, trace.primary_release, self.menu) {
                        (ClickEvent::Mouse(click), Some(seen), Some(menu)) => {
                            click.down.button == MouseButton::Left
                                && click.up.button == MouseButton::Left
                                && click.down.position == seen.down.pos
                                && click.up.position == seen.pos
                                && seen.down.hit == Hit::Menu(menu)
                                && seen.hit == Hit::Menu(menu)
                        }
                        _ => false,
                    };
                    if !good {
                        outcome = "receipt";
                    }
                }
            }
            println!("PROBE {key} {outcome}");
        }

        fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
            if event.is_held || event.keystroke.modifiers != gpui::Modifiers::default() {
                return;
            }
            match event.keystroke.key.as_str() {
                "f2" => {
                    self.trace.borrow_mut().menu = None;
                    if self.menu.take().is_none() {
                        self.menu_counter += 1;
                        self.menu = Some(self.menu_counter);
                    }
                    println!("MENU {:?}", self.menu);
                }
                "f3" => {
                    // Test retiring retained interactive IDs, not changing which slot is drawn.
                    self.epoch += 1;
                    println!("NEW_IDS {}", self.epoch);
                }
                "f4" => println!("REPAINT requested"),
                "f5" => {
                    self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
                    self.probe("scripted-scroll", None, window);
                }
                "enter" if self.menu.is_some() => self.probe("keyboard", None, window),
                _ => return,
            }
            cx.stop_propagation();
            cx.notify();
        }
    }

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let press = self.trace.clone();
            let release = self.trace.clone();
            let scroll_input = self.trace.clone();
            let exit = self.trace.clone();
            let body = self.trace.clone();
            let base = self.scroll.0.borrow().base_handle.clone();
            let epoch = self.epoch;
            let id_prefix = gpui::SharedString::from(format!("fixture row {epoch}"));
            let menu_paint = self.trace.clone();

            div()
                .relative()
                .size_full()
                .bg(rgb(0x151a21))
                .text_color(rgb(0xf2f3f6))
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::key))
                // First paint listener: passive observers never stop dispatch or request a redraw.
                .child(canvas(|_, _, _| (), move |_, (), window, _| {
                    let press = press.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture { press.borrow_mut().down(event); }
                    });
                    let release = release.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture { release.borrow_mut().up(event); }
                    });
                    let scroll_input = scroll_input.clone();
                    window.on_mouse_event(move |event: &ScrollEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture {
                            let mut trace = scroll_input.borrow_mut();
                            let target = trace.hit(event.position);
                            trace.scroll_serial += 1;
                            println!("CAPTURE wheel {} {target:?}", trace.scroll_serial);
                        }
                    });
                    let exit = exit.clone();
                    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture {
                            let mut trace = exit.borrow_mut();
                            trace.lost |= !trace.held.is_empty();
                        }
                    });
                }).absolute().inset_0())
                .child(div().h(px(46.)).px_4().flex().items_center().child("Synthetic rows · F2 menu · F3 IDs · F4 repaint · F5 scroll"))
                .child(div().relative().ml(px(18.)).w(px(530.)).h(px(290.))
                    .child(uniform_list("fixture-virtual-list", ROWS,
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| range.map(|slot|
                            div()
                                .id(ElementId::NamedInteger(id_prefix.clone(), slot as u64))
                                .h(px(ROW_HEIGHT)).w_full().px_3().flex().items_center()
                                .border_b_1().border_color(rgb(0x36414d))
                                .child(format!("Fixture row {slot:02}"))
                                .on_click(cx.listener(move |this, _, _, _| {
                                    let trace = this.trace.borrow();
                                    let expected = Hit::Row { epoch, slot };
                                    let same = trace.primary_release.is_some_and(|rel| rel.down.hit == expected && rel.hit == expected);
                                    println!("ROW callback epoch={epoch} slot={slot} same={same}");
                                }))
                        ).collect())
                    ).size_full().track_scroll(&self.scroll))
                    .child(canvas(|_, _, _| (), move |bounds, (), window, _| {
                        body.borrow_mut().paint(bounds.intersect(&window.content_mask().bounds), epoch, base.offset().y);
                    }).absolute().inset_0()))
                .when_some(self.menu, move |view, menu| {
                    view.child(gpui::deferred(div()
                        .id(("fixture-menu", menu as usize))
                        .absolute().left(px(356.)).top(px(82.)).w(px(175.)).h(px(95.))
                        .occlude().bg(rgb(0x405065)).p_2()
                        .child(canvas(|_, _, _| (), move |bounds, (), _, _| {
                            menu_paint.borrow_mut().menu = Some((menu, bounds));
                        }).absolute().inset_0())
                        .child(div().id("apply-fixture-probe").h(px(36.)).px_2().flex().items_center()
                            .role(gpui::Role::MenuItem).child("Check measured receipt")
                            .on_click(cx.listener(|this, event, window, _| {
                                this.probe("mouse", Some(event), window);
                            })))
                    ).priority(1))
                })
        }
    }

    pub fn run() {
        gpui_platform::application().run(|cx: &mut App| {
            if cx.compositor_name() != "X11" {
                eprintln!("Refusing non-X11 synthetic fixture runtime");
                cx.quit();
                return;
            }
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(33.), px(33.)),
                        size(px(600.), px(380.)),
                    ))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Wanderer X11 Fence Fixture".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| Fixture::new(window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    }
}

#[cfg(target_os = "linux")]
fn main() {
    x11_fixture::run();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Synthetic fixture is exercised under Linux/X11 only");
}
