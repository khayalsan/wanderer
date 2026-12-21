//! An explicitly opened Bash session in a bottom panel. Output is inert text;
//! it does not change browser navigation, launch links, or access the clipboard.
use super::{terminal_display::TerminalDisplay, *};
use std::{
    io::Read,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
};
use wanderer_gpui::terminal_linux_pty::TerminalState;

const OWNER: &str = "gpui-window";
const LINE_HEIGHT: f32 = 17.;

#[derive(Default)]
struct Output {
    revision: u64,
    screen: SharedString,
    history: SharedString,
    status: Option<String>,
    ended: bool,
}

pub(super) struct TerminalPane {
    focus: FocusHandle,
    cwd: SharedString,
    input: SyncSender<Vec<u8>>,
    closing: Arc<AtomicBool>,
    dimensions: Arc<AtomicU32>,
    output: Arc<Mutex<Output>>,
    notice: Option<&'static str>,
    from_latest: usize,
}

impl Drop for TerminalPane {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
    }
}

impl TerminalPane {
    fn scroll_history(&mut self, amount: isize, rows: usize) {
        if let Ok(data) = self.output.lock() {
            let max = data.history.lines().count().saturating_sub(rows);
            self.from_latest = self.from_latest.saturating_add_signed(amount).min(max);
        }
    }

    pub(super) fn focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }
}

fn recent_lines(text: &str, from_latest: usize, rows: usize) -> String {
    let count = text.lines().count();
    let end = count.saturating_sub(from_latest.min(count.saturating_sub(rows)));
    text.lines()
        .skip(end.saturating_sub(rows))
        .take(rows)
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_session(
    cwd: PathBuf,
    home: PathBuf,
    input: Receiver<Vec<u8>>,
    closing: Arc<AtomicBool>,
    dimensions: Arc<AtomicU32>,
    output: &Mutex<Output>,
) -> Result<(), String> {
    let mut random = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut random))
        .map_err(|_| "Could not initialize the terminal session")?;
    let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    if closing.load(Ordering::Acquire) {
        return Ok(());
    }
    let state = TerminalState::default();
    let id = state.start(OWNER, &cwd, &home, &token)?.id();
    let mut size = 0;
    let mut display = TerminalDisplay::new(24, 80);
    while !closing.load(Ordering::Acquire) {
        let next_size = dimensions.load(Ordering::Relaxed);
        let resized = next_size != size;
        if resized {
            size = next_size;
            let (rows, cols) = ((size >> 16) as u16, size as u16);
            state.resize(OWNER, id, cols, rows)?;
            display.resize(rows, cols);
        }
        let send_error = match input.recv_timeout(Duration::from_millis(24)) {
            Ok(bytes) if !closing.load(Ordering::Acquire) => state.input(OWNER, id, &bytes).err(),
            Ok(_) => break,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => None,
        };
        let (bytes, dropped, ended) = state.take_output(OWNER, id)?.into_parts();
        if dropped {
            display.note_gap();
        }
        if !bytes.is_empty() {
            display.feed(&bytes);
        }
        if resized || !bytes.is_empty() || dropped || ended || send_error.is_some() {
            let screen = display.screen_text();
            let history = display.text();
            let mut data = output
                .lock()
                .map_err(|_| "Terminal display is unavailable")?;
            data.revision += 1;
            data.screen = screen.into();
            data.history = history.into();
            if send_error.is_some() {
                data.status = send_error;
            }
            if dropped {
                data.status = Some("Some terminal output was dropped.".into());
            }
            data.ended = ended;
        }
        if ended {
            break;
        }
    }
    state.close(OWNER, id)
}

fn key_bytes(key: &gpui::Keystroke) -> Option<Vec<u8>> {
    if key.modifiers.platform || key.modifiers.function {
        return None;
    }
    if key.modifiers.control && !key.modifiers.alt && !key.modifiers.shift {
        let bytes = key.key.as_bytes();
        if bytes.len() == 1 && bytes[0].is_ascii_lowercase() {
            return Some(vec![bytes[0] & 31]);
        }
        return None;
    }
    if key.modifiers.control {
        return None;
    }
    let value: &[u8] = match key.key.as_str() {
        "enter" => b"\r",
        "backspace" => b"\x7f",
        "tab" if key.modifiers.shift => b"\x1b[Z",
        "tab" => b"\t",
        "escape" => b"\x1b",
        "left" => b"\x1b[D",
        "right" => b"\x1b[C",
        "up" => b"\x1b[A",
        "down" => b"\x1b[B",
        "home" => b"\x1b[H",
        "end" => b"\x1b[F",
        "delete" => b"\x1b[3~",
        "space" if !key.modifiers.alt => b" ",
        _ => {
            let text = key.key_char.as_ref()?;
            if text.is_empty() || text.len() > 64 || text.chars().any(char::is_control) {
                return None;
            }
            text.as_bytes()
        }
    };
    Some(value.to_vec())
}

impl Browser {
    pub(super) fn embedded_terminal_height(&self, window: &Window) -> f32 {
        if self.terminal.is_some() {
            (f32::from(window.viewport_size().height) * 0.32).clamp(138., 228.)
        } else {
            0.
        }
    }

    fn terminal_dimensions(&self, window: &Window) -> u32 {
        let cols = ((f32::from(window.viewport_size().width) - 40.) / 8.).clamp(20., 300.) as u32;
        let rows =
            ((self.embedded_terminal_height(window) - 56.) / LINE_HEIGHT).clamp(5., 100.) as u32;
        (rows << 16) | cols
    }

    pub(super) fn embedded_terminal_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let palette = crate::workspace_palette::get(cx);
        if self.terminal.is_none()
            && (self.home.is_none() || self.state.active().tab().location.is_none())
        {
            return None;
        }
        Some(
            button(cx, "embedded-terminal", "Terminal")
                .flex_shrink_0()
                .role(gpui::Role::Button)
                .aria_selected(self.terminal.is_some())
                .when(self.terminal.is_some(), |b| b.bg(rgb(palette.accent_soft)))
                .on_click(
                    cx.listener(|this, _, window, cx| this.toggle_embedded_terminal(window, cx)),
                ),
        )
    }

    fn toggle_embedded_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        let (Some(home), Some(folder)) = (
            self.home.clone(),
            self.state
                .active()
                .tab()
                .location
                .as_ref()
                .filter(|_| !self.state.active().tab().pending),
        ) else {
            return;
        };
        let cwd = folder.path.clone();
        self.cancel_resize();
        self.cancel_dock_resize();
        let focus = cx.focus_handle();
        let (input, incoming) = mpsc::sync_channel(64);
        let dimensions = Arc::new(AtomicU32::new((24 << 16) | 80));
        let closing = Arc::new(AtomicBool::new(false));
        let output = Arc::new(Mutex::new(Output::default()));
        self.terminal = Some(TerminalPane {
            focus: focus.clone(),
            cwd: cwd
                .to_string_lossy()
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .into(),
            input,
            closing: closing.clone(),
            dimensions: dimensions.clone(),
            output: output.clone(),
            notice: None,
            from_latest: 0,
        });
        dimensions.store(self.terminal_dimensions(window), Ordering::Relaxed);
        focus.focus(window, cx);
        let target = output.clone();
        if std::thread::Builder::new()
            .name("wanderer-embedded-terminal".into())
            .spawn(move || {
                if let Err(error) = run_session(cwd, home, incoming, closing, dimensions, &target) {
                    if let Ok(mut data) = target.lock() {
                        data.revision += 1;
                        data.status = Some(error);
                        data.ended = true;
                    }
                }
            })
            .is_err()
        {
            if let Ok(mut data) = output.lock() {
                data.status = Some("Could not start the terminal worker.".into());
                data.ended = true;
            }
        }
        let executor = cx.background_executor().clone();
        cx.spawn(async move |browser, cx| {
            let mut revision = 0;
            loop {
                executor.timer(Duration::from_millis(40)).await;
                let alive = browser
                    .update(cx, |this, cx| {
                        if !this
                            .terminal
                            .as_ref()
                            .is_some_and(|current| Arc::ptr_eq(&current.output, &output))
                        {
                            return false;
                        }
                        let Ok(data) = output.lock() else {
                            return false;
                        };
                        if data.revision != revision {
                            revision = data.revision;
                            cx.notify();
                        }
                        !data.ended
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn embedded_terminal_panel(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let terminal = self.terminal.as_ref()?;
        terminal
            .dimensions
            .store(self.terminal_dimensions(window), Ordering::Relaxed);
        let (live, history, status, ended) = terminal
            .output
            .lock()
            .ok()
            .map(|data| {
                (
                    data.screen.clone(),
                    data.history.clone(),
                    data.status.clone(),
                    data.ended,
                )
            })
            .unwrap_or_default();
        let rows = (self.terminal_dimensions(window) >> 16) as usize;
        let screen = if terminal.from_latest == 0 {
            live
        } else {
            recent_lines(&history, terminal.from_latest, rows).into()
        };
        let message = terminal.notice.map(String::from).or(status);
        let focused = terminal.focused(window);
        Some(
            div()
                .h(px(self.embedded_terminal_height(window)))
                .flex_shrink_0()
                .px_2()
                .pb_2()
                .child(
                    panel(cx, palette.canvas)
                        .size_full()
                        .overflow_hidden()
                        .border_color(rgb(if focused {
                            palette.accent
                        } else {
                            palette.line
                        }))
                        .child(
                            div()
                                .h(px(34.))
                                .flex_shrink_0()
                                .px_2()
                                .gap_2()
                                .flex()
                                .items_center()
                                .border_b_1()
                                .border_color(rgb(palette.line))
                                .child(div().flex_shrink_0().child(if ended {
                                    "Bash · ended"
                                } else {
                                    "Bash"
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(rgb(palette.muted))
                                        .child(terminal.cwd.clone()),
                                )
                                .when(terminal.from_latest != 0, |header| {
                                    header.child(
                                        div().text_color(rgb(palette.muted)).child("Scrollback"),
                                    )
                                })
                                .child(button(cx, "close-embedded-terminal", "Close").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.toggle_embedded_terminal(window, cx);
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .id("embedded-terminal-screen")
                                .flex_1()
                                .min_h_0()
                                .overflow_hidden()
                                .track_focus(&terminal.focus)
                                .p_2()
                                .font_family("DejaVu Sans Mono")
                                .text_size(px(13.))
                                .line_height(px(LINE_HEIGHT))
                                .whitespace_nowrap()
                                .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                                    let amount = match event.delta {
                                        gpui::ScrollDelta::Lines(delta) => delta.y.round() as isize,
                                        gpui::ScrollDelta::Pixels(delta) => {
                                            (f32::from(delta.y) / LINE_HEIGHT).round() as isize
                                        }
                                    };
                                    if let Some(terminal) = this.terminal.as_mut() {
                                        terminal.scroll_history(amount, rows);
                                        cx.notify();
                                    }
                                    cx.stop_propagation();
                                }))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        if let Some(terminal) = this.terminal.as_ref() {
                                            terminal.focus.focus(window, cx);
                                            cx.notify();
                                        }
                                    }),
                                )
                                .on_key_down(cx.listener(
                                    move |this, event: &gpui::KeyDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        if event.keystroke.key == "f6"
                                            && !event.keystroke.modifiers.modified()
                                        {
                                            this.focus.focus(window, cx);
                                            cx.notify();
                                            return;
                                        }
                                        let Some(terminal) = this.terminal.as_mut() else {
                                            return;
                                        };
                                        if event.keystroke.modifiers.shift {
                                            match event.keystroke.key.as_str() {
                                                "pageup" => {
                                                    terminal.scroll_history(rows as isize, rows)
                                                }
                                                "pagedown" => {
                                                    terminal.scroll_history(-(rows as isize), rows)
                                                }
                                                _ => {}
                                            }
                                            if matches!(
                                                event.keystroke.key.as_str(),
                                                "pageup" | "pagedown"
                                            ) {
                                                cx.notify();
                                                return;
                                            }
                                        }
                                        if let Some(bytes) = key_bytes(&event.keystroke) {
                                            terminal.from_latest = 0;
                                            terminal.notice = match terminal.input.try_send(bytes) {
                                                Ok(()) => None,
                                                Err(TrySendError::Full(_)) => Some(
                                                    "Terminal input is busy. Try that key again.",
                                                ),
                                                Err(TrySendError::Disconnected(_)) => {
                                                    Some("The Bash session has ended.")
                                                }
                                            };
                                            cx.notify();
                                        }
                                    },
                                ))
                                .child(screen),
                        )
                        .when_some(message, |panel, message| {
                            panel.child(
                                div()
                                    .px_2()
                                    .text_xs()
                                    .text_color(rgb(palette.muted))
                                    .child(message),
                            )
                        }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keyboard_input_preserves_text_and_limits_terminal_controls() {
        assert_eq!(
            key_bytes(&gpui::Keystroke::parse("ctrl-c").unwrap()),
            Some(vec![3])
        );
        assert_eq!(
            key_bytes(&gpui::Keystroke::parse("enter").unwrap()),
            Some(vec![13])
        );
        let mut typed = gpui::Keystroke::parse("u").unwrap();
        typed.key_char = Some("ü".into());
        assert_eq!(key_bytes(&typed), Some("ü".as_bytes().to_vec()));
        typed.key_char = Some("bad\nline".into());
        assert!(key_bytes(&typed).is_none());
    }

    #[test]
    fn history_windows_stay_in_order_and_clamp_to_the_oldest_page() {
        let text = "top\nA\nB\nC\nD\nend";
        assert_eq!(recent_lines(text, 0, 3), "C\nD\nend");
        assert_eq!(recent_lines(text, 1, 3), "B\nC\nD");
        assert_eq!(recent_lines(text, 100, 2), "top\nA");
    }
}
