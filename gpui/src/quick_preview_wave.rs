//! Explicit Linux/X11 waveform card. No audio transport, background discovery,
//! clipboard, file launch or newly acquired paths enter the view.
use super::*;
use gpui::{
    ClickEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, fill,
};
use wanderer_gpui::quick_preview::wav_waveform::{
    Waveform,
    checked::{ReadError, read_wav_waveform},
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Viewport {
    size: gpui::Size<Pixels>,
    scale: f32,
}

impl Viewport {
    fn capture(window: &Window) -> Self {
        Self {
            size: window.viewport_size(),
            scale: window.scale_factor(),
        }
    }
}

#[derive(Clone)]
struct Painted {
    cookie: Rc<()>,
    window: Viewport,
    bounds: Bounds<Pixels>,
}

impl Painted {
    fn same_place(&self, other: &Self) -> bool {
        self.window == other.window && self.bounds == other.bounds
    }
}

struct Pressed {
    paint: Painted,
    down: Point<Pixels>,
    up: Option<Point<Pixels>>,
}

#[derive(Default)]
struct Gesture {
    visible: Option<Painted>,
    press: Option<Pressed>,
}

impl Gesture {
    fn paint(&mut self, now: Option<Painted>) {
        if !self
            .visible
            .as_ref()
            .zip(now.as_ref())
            .is_some_and(|(old, new)| old.same_place(new))
        {
            self.press = None;
        }
        self.visible = now;
    }

    fn arm(&mut self, cookie: &Rc<()>, viewport: Viewport, event: &MouseDownEvent) {
        self.press = None;
        if event.button != MouseButton::Left
            || event.click_count != 1
            || event.first_mouse
            || event.modifiers.modified()
        {
            return;
        }
        if let Some(paint) = self.visible.as_ref().filter(|paint| {
            Rc::ptr_eq(cookie, &paint.cookie)
                && paint.window == viewport
                && paint.bounds.contains(&event.position)
        }) {
            self.press = Some(Pressed {
                paint: paint.clone(),
                down: event.position,
                up: None,
            });
        }
    }

    fn owns_paint(&self, cookie: &Rc<()>) -> bool {
        self.visible
            .as_ref()
            .is_some_and(|paint| Rc::ptr_eq(cookie, &paint.cookie))
    }

    fn release(&mut self, cookie: &Rc<()>, event: &MouseUpEvent) {
        if !self.owns_paint(cookie) {
            return;
        }
        let Some(mut press) = self.press.take() else {
            return;
        };
        if event.button == MouseButton::Left
            && event.click_count == 1
            && !event.modifiers.modified()
            && press.paint.bounds.contains(&event.position)
        {
            press.up = Some(event.position);
            self.press = Some(press);
        }
    }

    fn claim(&mut self, cookie: &Rc<()>, viewport: Viewport, event: &ClickEvent) -> bool {
        let press = self.press.take();
        let ClickEvent::Mouse(click) = event else {
            return false;
        };
        if click.down.button != MouseButton::Left
            || click.up.button != MouseButton::Left
            || click.down.click_count != 1
            || click.up.click_count != 1
            || click.down.first_mouse
            || click.down.modifiers.modified()
            || click.up.modifiers.modified()
        {
            return false;
        }
        self.visible
            .as_ref()
            .zip(press)
            .is_some_and(|(now, press)| {
                Rc::ptr_eq(cookie, &now.cookie)
                    && now.window == viewport
                    && now.same_place(&press.paint)
                    && press.down == click.down.position
                    && press.up == Some(click.up.position)
                    && now.bounds.contains(&click.up.position)
            })
    }
}

enum State {
    Offer,
    Reading,
    Done(Arc<Waveform>),
    Failed(ReadError),
}

pub(super) struct Card {
    ordinary: OrdinarySelectionOrigin,
    view: VisualSelectionOrigin,
    parent: PathBuf,
    row: Row,
    source_bounds: IconBounds,
    viewport: Viewport,
    state: State,
    cancel: Arc<AtomicBool>,
    gesture: Rc<RefCell<Gesture>>,
    _watch: (Subscription, Subscription, Subscription),
}

impl Drop for Card {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.gesture.borrow_mut().paint(None);
    }
}

impl Card {
    pub(super) fn scope_is_current(&self, browser: &Browser) -> bool {
        browser.state.is_visual_selection_current(&self.view)
            && browser
                .state
                .ordinary_selection_origin()
                .is_some_and(|(origin, row)| self.ordinary == origin && self.row == *row)
    }

    fn window_is_current(&self, browser: &Browser, window: &Window) -> bool {
        !self.cancel.load(Ordering::Relaxed)
            && window.is_window_active()
            && browser.preview_focus.is_focused(window)
            && self.viewport == Viewport::capture(window)
            && self.scope_is_current(browser)
            && browser
                .preview_scope()
                .as_ref()
                .and_then(|scope| browser.wav_source_paint(scope))
                == Some(self.source_bounds)
    }
}

fn revoke(cancel: &AtomicBool, gesture: &RefCell<Gesture>) -> bool {
    gesture.borrow_mut().paint(None);
    !cancel.swap(true, Ordering::Relaxed)
}

pub(super) fn wav_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
}

impl Browser {
    fn wav_source_paint(&self, scope: &Scope) -> Option<IconBounds> {
        let cached = self.preview_anchor.0.borrow();
        let source = cached.as_ref().filter(|paint| paint.scope == *scope)?;
        self.state
            .is_visual_selection_current(source.wav_view.as_ref()?)
            .then_some(source.bounds)
    }

    pub(super) fn wav_offer(
        &mut self,
        scope: &Scope,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Card> {
        if cx.compositor_name() != "X11"
            || !window.is_window_active()
            || self.file_keyboard_blocked()
            || row.kind != Kind::File
            || row.name.starts_with('.')
            || row.path.file_name().and_then(|part| part.to_str()) != Some(row.name.as_str())
            || !wav_path(&row.path)
        {
            return None;
        }
        let (ordinary, chosen) = self
            .state
            .ordinary_selection_origin()
            .filter(|(_, chosen)| *chosen == row)?;
        let location = self.state.edit_path_origin()?;
        let parent = location.base();
        if chosen.path.parent().map(Path::as_os_str) != Some(parent.as_os_str()) {
            return None;
        }
        let view = self.state.visual_selection_origin(self.state.active_id())?;
        let source_bounds = self.wav_source_paint(scope)?;
        let viewport = Viewport::capture(window);
        let cancel = Arc::new(AtomicBool::new(false));
        let gesture = Rc::new(RefCell::new(Gesture::default()));
        let blur = {
            let (cancel, gesture) = (cancel.clone(), gesture.clone());
            cx.on_blur(&self.preview_focus, window, move |_, _, cx| {
                if revoke(&cancel, &gesture) {
                    cx.notify();
                }
            })
        };
        let active = {
            let (cancel, gesture) = (cancel.clone(), gesture.clone());
            cx.observe_window_activation(window, move |_, window, cx| {
                if !window.is_window_active() && revoke(&cancel, &gesture) {
                    cx.notify();
                }
            })
        };
        let bounds = {
            let (cancel, gesture) = (cancel.clone(), gesture.clone());
            cx.observe_window_bounds(window, move |_, _, cx| {
                if revoke(&cancel, &gesture) {
                    cx.notify();
                }
            })
        };
        Some(Card {
            ordinary,
            view,
            parent: parent.to_owned(),
            row: row.clone(),
            source_bounds,
            viewport,
            state: State::Offer,
            cancel,
            gesture,
            _watch: (blur, active, bounds),
        })
    }

    fn arm_waveform(
        &mut self,
        id: u64,
        cookie: &Rc<()>,
        event: &MouseDownEvent,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if self.preview_reader_busy || cx.has_active_drag() {
            return;
        }
        let Some(preview) = self
            .quick_preview
            .as_ref()
            .filter(|preview| preview.id == id)
        else {
            return;
        };
        if let Phase::Wave(card) = &preview.phase
            && matches!(card.state, State::Offer)
            && card.window_is_current(self, window)
        {
            card.gesture
                .borrow_mut()
                .arm(cookie, Viewport::capture(window), event);
        }
    }

    fn begin_waveform(
        &mut self,
        id: u64,
        cookie: &Rc<()>,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self
            .quick_preview
            .as_ref()
            .filter(|preview| preview.id == id)
        else {
            return;
        };
        let Phase::Wave(card) = &preview.phase else {
            return;
        };
        if !card
            .gesture
            .borrow_mut()
            .claim(cookie, Viewport::capture(window), event)
            || self.preview_reader_busy
            || cx.has_active_drag()
            || !matches!(card.state, State::Offer)
            || !card.window_is_current(self, window)
            || !self.preview_is_current(preview)
            || preview.pending.is_some()
        {
            return;
        }
        let (parent, row, cancel) = (card.parent.clone(), card.row.clone(), card.cancel.clone());
        let Some(Phase::Wave(card)) = self
            .quick_preview
            .as_mut()
            .map(|preview| &mut preview.phase)
        else {
            return;
        };
        card.state = State::Reading;
        card.gesture.borrow_mut().paint(None);
        self.preview_reader_busy = true;
        let worker_cancel = cancel.clone();
        let task = cx
            .background_executor()
            .spawn(async move { read_wav_waveform(&parent, &row, &worker_cancel) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = task.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                // The shared lane remains reserved until this actual worker
                // settles, even when the original card was closed/revoked.
                browser.preview_reader_busy = false;
                let live = browser.quick_preview.as_ref().is_some_and(|preview| {
                    preview.id == id
                        && browser.preview_is_current(preview)
                        && matches!(&preview.phase, Phase::Wave(card)
                            if Arc::ptr_eq(&card.cancel, &cancel)
                            && matches!(card.state, State::Reading)
                            && card.window_is_current(browser, window))
                });
                if live
                    && let Some(Phase::Wave(card)) =
                        browser.quick_preview.as_mut().map(|p| &mut p.phase)
                {
                    card.state = match result {
                        Ok(summary) => State::Done(Arc::new(summary)),
                        Err(error) => State::Failed(error),
                    };
                }
                browser.read_latest_preview(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn track_paint(
    gesture: Rc<RefCell<Gesture>>,
    cancel: Arc<AtomicBool>,
    cookie: Rc<()>,
    viewport: Viewport,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if cancel.load(Ordering::Relaxed)
                || !window.is_window_active()
                || Viewport::capture(window) != viewport
                || bounds.intersect(&window.content_mask().bounds) != bounds
                || bounds.size.width < px(20.)
                || bounds.size.height < px(20.)
            {
                gesture.borrow_mut().paint(None);
                return;
            }
            gesture.borrow_mut().paint(Some(Painted {
                cookie: cookie.clone(),
                window: viewport,
                bounds,
            }));
            let (down_slot, down_cookie) = (gesture.clone(), cookie.clone());
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    let mut slot = down_slot.borrow_mut();
                    if slot.owns_paint(&down_cookie) {
                        slot.press = None;
                    }
                }
            });
            let (move_slot, move_cookie) = (gesture.clone(), cookie.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    let mut slot = move_slot.borrow_mut();
                    if slot.owns_paint(&move_cookie)
                        && slot.press.as_ref().is_some_and(|press| {
                            event.pressed_button != Some(MouseButton::Left)
                                || event.modifiers.modified()
                                || !press.paint.bounds.contains(&event.position)
                        })
                    {
                        slot.press = None;
                    }
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    gesture.borrow_mut().release(&cookie, event);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn duration_text(summary: &Waveform) -> String {
    let centiseconds = (u64::from(summary.frames()) * 100
        + u64::from(summary.sample_rate_hz()) / 2)
        / u64::from(summary.sample_rate_hz());
    if centiseconds == 0 {
        "<0.01 s".into()
    } else {
        format!("{}.{:02} s", centiseconds / 100, centiseconds % 100)
    }
}

fn lane(summary: Arc<Waveform>, channel: usize, ink: u32, axis: u32) -> Div {
    div()
        .w_full()
        .h(px(70.))
        .relative()
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let Some(bins) = summary.channel_envelope(channel) else {
                        return;
                    };
                    if bounds.size.width < px(1.) || bounds.size.height < px(3.) {
                        return;
                    }
                    let center = bounds.center().y;
                    let half_height = bounds.size.height * 0.46;
                    let step = bounds.size.width / bins.len() as f32;
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left(), center),
                            size(bounds.size.width, px(1.)),
                        ),
                        rgb(axis),
                    ));
                    for (i, bin) in bins.iter().enumerate() {
                        let top = center - half_height * (f32::from(bin.max) / 32768.);
                        let bottom = center - half_height * (f32::from(bin.min) / 32768.);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(bounds.left() + step * i as f32, top),
                                size(step.min(px(4.)).max(px(0.25)), (bottom - top).max(px(1.))),
                            ),
                            rgb(ink),
                        ));
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
}

fn read_notice(error: ReadError) -> &'static str {
    match error {
        ReadError::Unsupported => "Only simple 16-bit PCM WAV files are supported.",
        ReadError::Malformed => "This WAV file has an inconsistent header or data length.",
        ReadError::Limit => "Waveform preview is limited to WAV files up to 8 MiB.",
        ReadError::Stale => "The file changed. Refresh its folder and reopen Quick Preview.",
        ReadError::Cancelled => "Waveform preview was canceled.",
        ReadError::Unavailable | ReadError::Ineligible => {
            "This checked WAV file could not be read."
        }
    }
}

pub(super) fn render(
    card: &Card,
    id: u64,
    settled: bool,
    busy: bool,
    cx: &mut Context<Browser>,
) -> Div {
    let palette = crate::workspace_palette::get(cx);
    let mut body = div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("WAV waveform"),
        )
        .child(
            div()
                .text_color(rgb(palette.muted))
                .text_xs()
                .child("Read-only preview · no playback"),
        );
    if card.cancel.load(Ordering::Relaxed) {
        return body.child("Preview expired. Close and reopen Quick Preview.");
    }
    match &card.state {
        State::Offer => {
            body = body.child("Inspect the duration and waveform of a simple 16-bit PCM WAV.");

            if settled && !busy {
                let cookie = Rc::new(());
                let down = cookie.clone();
                let clicked = cookie.clone();
                body.child(
                    div().flex().child(
                        button(cx, "wav-show-waveform", "Show waveform")
                            .relative()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette.control_border))
                            .bg(rgb(palette.control))
                            .role(gpui::Role::Button)
                            .aria_label("Show waveform without playback")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |browser, e, window, cx| {
                                    browser.arm_waveform(id, &down, e, window, cx);
                                }),
                            )
                            .on_click(cx.listener(move |browser, e, window, cx| {
                                browser.begin_waveform(id, &clicked, e, window, cx);
                            }))
                            .child(track_paint(
                                card.gesture.clone(),
                                card.cancel.clone(),
                                cookie,
                                card.viewport,
                            )),
                    ),
                )
            } else if busy {
                body.child("Waiting for the previous preview to finish.")
            } else {
                body
            }
        }
        State::Reading => body.child(
            div()
                .id("wav-reader-status")
                .role(gpui::Role::Status)
                .child("Reading waveform…"),
        ),
        State::Failed(error) => body.child(read_notice(*error)),
        State::Done(summary) => {
            let channels = summary.channels();
            let channel_name = if channels == 1 { "Mono" } else { "Stereo" };
            let info = format!(
                "{} · {channel_name} · {} Hz",
                duration_text(summary),
                summary.sample_rate_hz(),
            );
            body = body.child(
                div()
                    .id("wav-summary-status")
                    .role(gpui::Role::Status)
                    .child(info),
            );
            for channel in 0..usize::from(channels) {
                let name = if channels == 1 {
                    "Mono channel"
                } else if channel == 0 {
                    "Left channel"
                } else {
                    "Right channel"
                };
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_2()
                        .rounded_md()
                        .bg(rgb(palette.canvas))
                        .child(div().text_xs().text_color(rgb(palette.muted)).child(name))
                        .child(lane(summary.clone(), channel, palette.accent, palette.line)),
                );
            }
            body
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::MouseClickEvent;

    fn viewport() -> Viewport {
        Viewport {
            size: size(px(640.), px(480.)),
            scale: 1.,
        }
    }

    fn paint(cookie: Rc<()>, x: f32) -> Painted {
        Painted {
            cookie,
            window: viewport(),
            bounds: Bounds::new(point(px(x), px(20.)), size(px(85.), px(30.))),
        }
    }

    fn left() -> (MouseDownEvent, MouseUpEvent) {
        (
            MouseDownEvent {
                button: MouseButton::Left,
                position: point(px(33.), px(32.)),
                click_count: 1,
                ..Default::default()
            },
            MouseUpEvent {
                button: MouseButton::Left,
                position: point(px(35.), px(32.)),
                click_count: 1,
                ..Default::default()
            },
        )
    }

    #[test]
    fn raw_painted_pointer_pair_is_once_and_survives_equivalent_repaint_only() {
        let (down, up) = left();
        let first = Rc::new(());
        let after = Rc::new(());
        let mut gesture = Gesture::default();
        let click = ClickEvent::Mouse(MouseClickEvent {
            down: down.clone(),
            up: up.clone(),
        });
        gesture.arm(&first, viewport(), &down);
        gesture.release(&first, &up);
        assert!(!gesture.claim(&first, viewport(), &click));
        gesture.paint(Some(paint(first.clone(), 20.)));
        gesture.arm(&first, viewport(), &down);
        gesture.paint(Some(paint(after.clone(), 20.)));
        gesture.release(&after, &up);
        assert!(gesture.claim(&after, viewport(), &click));
        assert!(!gesture.claim(&after, viewport(), &click));
        gesture.arm(&after, viewport(), &down);
        gesture.paint(Some(paint(after.clone(), 22.)));
        gesture.release(&after, &up);
        assert!(!gesture.claim(&after, viewport(), &click));
    }

    #[test]
    fn no_raw_release_wrong_button_stale_paint_and_keyboard_are_inert() {
        let (down, up) = left();
        let current = Rc::new(());
        let old = Rc::new(());
        let mut gesture = Gesture::default();
        let click = ClickEvent::Mouse(MouseClickEvent {
            down: down.clone(),
            up: up.clone(),
        });
        gesture.paint(Some(paint(current.clone(), 20.)));
        gesture.arm(&current, viewport(), &down);
        assert!(!gesture.claim(&current, viewport(), &click));
        gesture.arm(&current, viewport(), &down);
        gesture.release(
            &current,
            &MouseUpEvent {
                button: MouseButton::Right,
                ..up.clone()
            },
        );
        assert!(!gesture.claim(&current, viewport(), &click));
        gesture.arm(&old, viewport(), &down);
        gesture.release(&current, &up);
        assert!(!gesture.claim(&current, viewport(), &click));
        gesture.arm(&current, viewport(), &down);
        gesture.release(&current, &up);
        assert!(!gesture.claim(&current, viewport(), &ClickEvent::default()));
        assert!(!gesture.claim(&current, viewport(), &click));
    }

    #[test]
    fn a_revoked_offer_cannot_reuse_the_prior_raw_pair_and_viewport() {
        let (down, up) = left();
        let id = Rc::new(());
        let mut gesture = Gesture::default();
        let click = ClickEvent::Mouse(MouseClickEvent {
            down: down.clone(),
            up: up.clone(),
        });
        gesture.paint(Some(paint(id.clone(), 20.)));
        gesture.arm(&id, viewport(), &down);
        gesture.release(&id, &up);
        assert!(!gesture.claim(
            &id,
            Viewport {
                scale: 1.25,
                ..viewport()
            },
            &click
        ));
        gesture.arm(&id, viewport(), &down);
        gesture.release(&id, &up);
        let cancel = AtomicBool::new(false);
        let gesture = RefCell::new(gesture);
        assert!(revoke(&cancel, &gesture));
        assert!(cancel.load(Ordering::Relaxed));
        assert!(!gesture.borrow_mut().claim(&id, viewport(), &click));
    }
}
