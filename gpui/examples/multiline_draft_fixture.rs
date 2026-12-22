//! Disposable native fixture only. No paths, clipboard, save, or IME commits.
use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, FocusHandle, KeyDownEvent,
    Pixels, Point, TitlebarOptions, UTF16Selection, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use std::ops::Range;
use wanderer_gpui::{draft_surface::DraftSurface, text_draft_buffer::TextDraft};

struct DraftFixture {
    surface: DraftSurface,
    outside: FocusHandle,
    title: String,
}

impl DraftFixture {
    fn new(cx: &mut Context<Self>, unsupported: bool) -> Self {
        let mut text = if unsupported {
            "\u{feff}Readonly layout: אבג\r\nThis row does not authorize edits.\n".to_owned()
        } else {
            format!(
                "\u{feff}Wide WWW narrow iii café {}\r\nabc\nsecond é row\r",
                "M wide i small ".repeat(11)
            )
        };
        for n in 4..=30 {
            text.push_str(&format!("Fixture row {n:02}: exact draft bytes\n"));
        }
        text.push_str("Last line has no newline");
        let draft = TextDraft::new(text).expect("bounded synthetic text");
        Self {
            surface: DraftSurface::new(draft, cx.focus_handle()),
            outside: cx.focus_handle(),
            title: String::new(),
        }
    }

    fn on_painted(&mut self, region: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.surface.activity(window);
        let live = self.surface.supported_document();
        if active && live {
            window.handle_input(
                self.surface.focus_handle(),
                ElementInputHandler::new(region, cx.entity()),
                cx,
            );
        }
        let draft = self.surface.draft();
        let selection = draft.selection();
        let range = selection.range();
        let (x, y) = self.surface.scroll_offsets();
        // Synthetic fixture only: observable facts for native tests, no text
        // or external filenames in the window title.
        let stamp = draft.exact_bytes().iter().fold(0_u64, |sum, &byte| {
            sum.wrapping_mul(131).wrapping_add(u64::from(byte))
        });
        let title = format!(
            "Multiline draft fixture | {} | {} | caret={} sel={}..{} x={} y={} bom={} stamp={stamp:016x}",
            if live { "editable" } else { "read-only" },
            if active { "focused" } else { "blurred" },
            selection.caret(),
            range.start,
            range.end,
            f32::from(x).round(),
            y.round(),
            draft.has_initial_bom()
        );
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }
}

impl EntityInputHandler for DraftFixture {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *actual = None;
        if !self.surface.activity(window) || !self.surface.has_painted() {
            return None;
        }
        let bytes = self.surface.current_range(range.clone())?;
        let text = self.surface.draft().text().get(bytes)?;
        *actual = Some(range);
        Some(text.to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if !self.surface.activity(window) || !self.surface.has_painted() {
            return None;
        }
        let selection = self.surface.draft().selection();
        let range = selection.range();
        Some(UTF16Selection {
            range: self.surface.draft().byte_to_utf16(range.start).ok()?
                ..self.surface.draft().byte_to_utf16(range.end).ok()?,
            reversed: selection.reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn paste(&mut self, _: gpui::ClipboardItem, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        false
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if !self.surface.activity(window) {
            return None;
        }
        let bytes = self.surface.current_range(range)?;
        let byte = if self.surface.draft().selection().range() == bytes {
            self.surface.draft().selection().caret()
        } else {
            bytes.start
        };
        self.surface.bounds_for_byte(byte)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.surface.activity(window) {
            return None;
        }
        self.surface
            .draft()
            .byte_to_utf16(self.surface.at_point(point)?)
            .ok()
    }

    fn text_length_utf16(&mut self, window: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        (self.surface.activity(window) && self.surface.has_painted())
            .then(|| self.surface.draft().text().encode_utf16().count())
    }
}

impl Render for DraftFixture {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(0x111823))
            .text_color(rgb(0xdbe5f4))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "tab" {
                    return;
                }
                if this.surface.focus_handle().is_focused(window) {
                    this.outside.focus(window, cx);
                    this.surface.cancel_drag();
                } else if this.outside.is_focused(window) {
                    this.surface.focus_handle().focus(window, cx);
                    this.surface.request_reveal();
                } else {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .id("outside-fixture")
                    .track_focus(&self.outside)
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.outside.focus(window, cx);
                        this.surface.cancel_drag();
                        cx.notify();
                    }))
                    .child("Native multiline draft fixture · no files or clipboard"),
            )
            .child(self.surface.element(
                cx,
                |host| &mut host.surface,
                "editor-fixture",
                "Synthetic multiline draft",
                Some(Self::on_painted),
            ))
            .child(div().h(px(26.)).text_sm().text_color(rgb(0xa9b8cf)).child(
                if self.surface.supported_document() {
                    "Plain key input · click or drag to select · Shift+wheel scrolls sideways"
                } else {
                    "Read only: this fixture contains a layout the prototype cannot edit."
                },
            ))
    }
}

fn main() {
    let unsupported = std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--unsupported");
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(target_os = "linux")]
        if cx.compositor_name() != "X11" {
            cx.quit();
            return;
        }
        let bounds = Bounds::centered(None, size(px(660.), px(435.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Multiline draft fixture".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let fixture = DraftFixture::new(cx, unsupported);
                    fixture.surface.focus_handle().focus(window, cx);
                    fixture
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
