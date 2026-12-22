//! Developer-only synthetic close fixture. No files, paste, IME, or actual save.
#[cfg(target_os = "linux")]
mod fixture {
    use gpui::{
        App, Bounds, Context, FocusHandle, TitlebarOptions, Window, WindowBounds, WindowOptions,
        div, point, prelude::*, px, rgb, size,
    };
    use wanderer_gpui::{
        draft_surface::DraftSurface,
        text_draft_buffer::{
            TextDraft,
            exit::{CloseIntent, CopyStatus, Decision, ExitConfirm, ExitFacts, ExitGate},
        },
    };

    struct Fixture {
        surface: DraftSurface,
        gate: ExitGate,
        pending: Option<ExitConfirm>,
        saving: bool,
        controls: FocusHandle,
        requested: u32,
        confirmations: u32,
        title: String,
    }

    impl Fixture {
        fn new(cx: &mut Context<Self>) -> Self {
            Self {
                surface: DraftSurface::new(
                    TextDraft::from_bytes(b"\xef\xbb\xbfSynthetic draft\r\nStill synthetic")
                        .expect("bounded synthetic text"),
                    cx.focus_handle(),
                ),
                gate: ExitGate::default(),
                pending: None,
                saving: false,
                controls: cx.focus_handle(),
                requested: 0,
                confirmations: 0,
                title: String::new(),
            }
        }

        fn facts(&self) -> ExitFacts {
            ExitFacts::capture(
                1,
                self.surface.draft(),
                if self.saving {
                    CopyStatus::Saving
                } else {
                    CopyStatus::Idle
                },
            )
        }

        fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
            self.requested += 1;
            let facts = self.facts();
            match self.gate.request(CloseIntent::Window, &facts) {
                Decision::CloseNow(CloseIntent::Window) => true,
                Decision::Ask(token) => {
                    if self.pending.is_none() {
                        self.confirmations += 1;
                        self.pending = Some(token);
                    }
                    self.surface.cancel_drag();
                    self.controls.focus(window, cx);
                    cx.notify();
                    false
                }
                Decision::WaitForSave | Decision::CloseNow(CloseIntent::Modal) => {
                    cx.notify();
                    false
                }
            }
        }

        fn keep(&mut self, shown: &ExitConfirm, window: &mut Window, cx: &mut Context<Self>) {
            if self.gate.keep_editing(shown) {
                self.pending = None;
                self.surface.focus_handle().focus(window, cx);
                self.surface.request_reveal();
                cx.notify();
            }
        }

        fn discard(&mut self, shown: &ExitConfirm, window: &mut Window, cx: &mut Context<Self>) {
            let facts = self.facts();
            if self.gate.discard(shown, &facts) == Some(CloseIntent::Window) {
                assert_eq!(self.gate.discard(shown, &facts), None);
                println!("draft exit fixture: replay refused");
                window.remove_window();
                cx.notify();
            }
        }

        fn set_saving(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
            if self.pending.is_some() || self.saving == next {
                return;
            }
            self.saving = next;
            self.surface.cancel_drag();
            if next {
                self.controls.focus(window, cx);
            } else {
                self.surface.focus_handle().focus(window, cx);
                self.surface.request_reveal();
            }
            cx.notify();
        }
    }

    fn button(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .w(px(180.))
            .h(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .bg(rgb(0x314663))
            .cursor_pointer()
            .child(label)
    }

    impl Render for Fixture {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let phase = if self.saving {
                "saving"
            } else if self.pending.is_some() {
                "confirm"
            } else {
                "edit"
            };
            let stamp = self
                .surface
                .draft()
                .exact_bytes()
                .iter()
                .fold(0_u64, |sum, &b| {
                    sum.wrapping_mul(131).wrapping_add(u64::from(b))
                });
            let title = format!(
                "Draft exit fixture | phase={phase} | requested={} | confirmations={} | stamp={stamp:016x}",
                self.requested, self.confirmations,
            );
            if title != self.title {
                window.set_window_title(&title);
                self.title = title;
            }
            let body = div()
                .size_full()
                .flex()
                .flex_col()
                .p_4()
                .gap_3()
                .track_focus(&self.controls)
                .bg(rgb(0x111823))
                .text_color(rgb(0xdbe5f4));
            if let Some(keep) = self.pending.clone() {
                let discard = keep.clone();
                body.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(button("keep", "Keep editing").on_click(
                            cx.listener(move |this, _, window, cx| this.keep(&keep, window, cx)),
                        ))
                        .child(button("discard", "Discard and close").on_click(cx.listener(
                            move |this, _, window, cx| this.discard(&discard, window, cx),
                        ))),
                )
            } else if self.saving {
                body.child(button("finish", "Finish simulated save").on_click(
                    cx.listener(|this, _, window, cx| this.set_saving(false, window, cx)),
                ))
            } else {
                body.child(
                    button("start", "Start simulated save").on_click(
                        cx.listener(|this, _, window, cx| this.set_saving(true, window, cx)),
                    ),
                )
                .child(self.surface.element(
                    cx,
                    |host| &mut host.surface,
                    "synthetic-editor",
                    "Synthetic draft",
                    None,
                ))
            }
        }
    }

    struct Sentinel;

    impl Render for Sentinel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(rgb(0x111823))
                .text_color(rgb(0xdbe5f4))
                .child("Independent fixture window")
        }
    }

    fn options(title: &str, x: f32, w: f32) -> WindowOptions {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(x), px(80.)),
                size(px(w), px(340.)),
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(title.to_owned().into()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    pub fn run() {
        gpui_platform::application().run(|cx: &mut App| {
            if cx.compositor_name() != "X11" {
                cx.quit();
                return;
            }
            cx.open_window(options("Draft exit fixture", 40., 660.), |window, cx| {
                let entity = cx.new(Fixture::new);
                let weak = entity.downgrade();
                window.on_window_should_close(cx, move |window, app| {
                    weak.update(app, |fixture, cx| fixture.request_close(window, cx))
                        .unwrap_or(false)
                });
                entity.update(cx, |fixture, cx| {
                    fixture.surface.focus_handle().focus(window, cx)
                });
                entity
            })
            .detach_and_log_err(cx);
            cx.open_window(options("Draft exit sentinel", 780., 280.), |_, cx| {
                cx.new(|_| Sentinel)
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    }
}

#[cfg(target_os = "linux")]
fn main() {
    fixture::run();
}

#[cfg(not(target_os = "linux"))]
fn main() {}
