//! An explicitly opened Bash session in a full-width workspace band. Terminal output is
//! inert: only a deliberate UI copy can put the rendered text on the Clipboard.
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
const GRIP_HEIGHT: f32 = 8.;
const HEADER_HEIGHT: f32 = 34.;
const STATUS_HEIGHT: f32 = 16.;
const SCREEN_PADDING: f32 = 8.;
const CELL_WIDTH: f32 = 8.;
const PANEL_BORDER: f32 = 2.;

struct Grid {
    rows: usize,
    columns: usize,
}

impl Grid {
    fn for_panel(width: f32, height: f32, inset: f32, has_status: bool) -> Self {
        let available_height = height
            - inset
            - GRIP_HEIGHT
            - HEADER_HEIGHT
            - PANEL_BORDER
            - 2. * SCREEN_PADDING
            - if has_status { STATUS_HEIGHT } else { 0. };
        let available_width = width - 2. * inset - PANEL_BORDER - 2. * SCREEN_PADDING;
        Self {
            rows: (available_height / LINE_HEIGHT).clamp(0., 100.) as usize,
            columns: (available_width / CELL_WIDTH).clamp(0., 300.) as usize,
        }
    }

    fn pty_dimensions(&self) -> u32 {
        // Constrain the transport separately. A briefly undersized window
        // still needs a usable shell, but its clipped cells are not copied.
        ((self.rows.max(5) as u32) << 16) | self.columns.max(20) as u32
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum TerminalEdge {
    Top,
    #[default]
    Bottom,
}

impl TerminalEdge {
    fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    pub(super) fn surround<T>(self, band: Option<T>) -> (Option<T>, Option<T>) {
        match self {
            Self::Top => (band, None),
            Self::Bottom => (None, band),
        }
    }

    fn height_delta(self, pointer_delta: f32) -> f32 {
        match self {
            Self::Top => pointer_delta,
            Self::Bottom => -pointer_delta,
        }
    }

    fn move_label(self) -> &'static str {
        match self {
            Self::Top => "Move to bottom",
            Self::Bottom => "Move to top",
        }
    }
}

#[derive(Clone, Copy)]
struct HeightDrag {
    pointer: f32,
    height: f32,
    previous: Option<f32>,
}

fn terminal_height(viewport: f32, preference: Option<f32>) -> f32 {
    let min = (viewport * 0.46).min(148.);
    let max = (viewport * 0.58).min(560.);
    let default = (viewport * 0.32).min(228.);
    preference.unwrap_or(default).clamp(min, max)
}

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
    pub(super) grip_focus: FocusHandle,
    drag: Option<HeightDrag>,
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

fn rendered_output(live: &str, history: &str, from_latest: usize, grid: &Grid) -> SharedString {
    if grid.rows == 0 || grid.columns == 0 {
        return SharedString::default();
    }
    let visible = if from_latest == 0 {
        recent_lines(live, 0, grid.rows)
    } else {
        recent_lines(history, from_latest, grid.rows)
    };
    let mut screen = String::new();
    for (index, line) in visible.split('\n').enumerate() {
        if index != 0 {
            screen.push('\n');
        }
        // Use the same text for painting and copying. A resize can precede
        // the PTY's new snapshot, so also crop its old line/column projection.
        screen.extend(
            line.chars()
                .filter(|ch| !ch.is_control())
                .take(grid.columns),
        );
    }
    screen.into()
}

fn copy_keystroke(key: &gpui::Keystroke) -> bool {
    key.key.eq_ignore_ascii_case("c")
        && key.modifiers.control
        && key.modifiers.shift
        && !key.modifiers.alt
        && !key.modifiers.platform
        && !key.modifiers.function
}

fn copy_output(screen: &str, cx: &mut App) {
    if !screen.is_empty() {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(screen.to_owned()));
    }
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
            terminal_height(
                f32::from(window.viewport_size().height),
                self.terminal_height_preference,
            )
        } else {
            0.
        }
    }

    pub(super) fn embedded_terminal_top_height(&self, window: &Window) -> f32 {
        if self.terminal_edge == TerminalEdge::Top {
            self.embedded_terminal_height(window)
        } else {
            0.
        }
    }

    fn move_terminal_to_other_edge(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.as_mut() else {
            return;
        };
        // Moving changes the view slot only. The same PTY and FocusHandles
        // stay alive, and this preference belongs only to the current window.
        if let Some(drag) = terminal.drag.take() {
            self.terminal_height_preference = drag.previous;
        }
        self.cancel_resize();
        self.cancel_dock_resize();
        self.cancel_dock_drag(cx);
        self.cancel_sidebar_drag(cx);
        self.cancel_tab_drag(cx);
        self.sort_menu = None;
        self.terminal_edge = self.terminal_edge.opposite();
        cx.notify();
    }

    fn terminal_grid(&self, window: &Window, has_status: bool) -> Grid {
        Grid::for_panel(
            f32::from(window.viewport_size().width),
            self.embedded_terminal_height(window),
            self.settings.panel_layout().inset(),
            has_status,
        )
    }

    pub(super) fn embedded_terminal_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let palette = crate::workspace_palette::get(cx);
        if self.terminal.is_none()
            && (self.home.is_none() || self.state.active().tab().location.is_none())
        {
            return None;
        }
        Some(
            title_toolbar::control(
                cx,
                "embedded-terminal",
                "Terminal",
                title_toolbar::Glyph::Terminal,
                false,
            )
            .aria_selected(self.terminal.is_some())
            .when(self.terminal.is_some(), |b| b.bg(rgb(palette.accent_soft)))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_embedded_terminal(window, cx))),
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
            grip_focus: cx.focus_handle(),
            drag: None,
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
        dimensions.store(
            self.terminal_grid(window, false).pty_dimensions(),
            Ordering::Relaxed,
        );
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

    fn terminal_grip(
        &self,
        window: &Window,
        cx: &Context<Self>,
        terminal: &TerminalPane,
    ) -> Stateful<Div> {
        let palette = crate::workspace_palette::get(cx);
        let height = self.embedded_terminal_height(window);
        let dragging = terminal.drag.is_some();
        let active = dragging || terminal.grip_focus.is_focused(window);
        let browser = cx.entity().downgrade();
        div()
            .id("terminal-height-grip")
            .role(gpui::Role::Splitter)
            .aria_label("Resize terminal")
            .aria_keyshortcuts("Control+F6")
            .aria_orientation(gpui::Orientation::Horizontal)
            .aria_value(format!("{} pixels", height.round()))
            .track_focus(&terminal.grip_focus)
            .h(px(GRIP_HEIGHT))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .items_center()
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .hover(|grip| grip.bg(rgb(palette.file_hover)))
            .child(div().w(px(32.)).h(px(2.)).rounded_full().bg(rgb(if active {
                palette.accent
            } else {
                palette.line
            })))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    if let Some(pane) = this.terminal.as_mut() {
                        pane.grip_focus.focus(window, cx);
                        pane.drag = Some(HeightDrag {
                            pointer: f32::from(event.position.y),
                            height,
                            previous: this.terminal_height_preference,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "f6"
                        && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.shift
                        && !event.keystroke.modifiers.platform
                    {
                        this.focus.focus(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if event.keystroke.modifiers.control
                        || event.keystroke.modifiers.alt
                        || event.keystroke.modifiers.platform
                    {
                        return;
                    }
                    let Some(pane) = this.terminal.as_mut() else {
                        return;
                    };
                    match event.keystroke.key.as_str() {
                        "up" | "down" | "home" | "end" => {
                            let target = match event.keystroke.key.as_str() {
                                "up" => height + this.terminal_edge.height_delta(-LINE_HEIGHT),
                                "down" => height + this.terminal_edge.height_delta(LINE_HEIGHT),
                                "home" => 0.,
                                _ => f32::MAX,
                            };
                            this.terminal_height_preference = Some(terminal_height(
                                f32::from(window.viewport_size().height),
                                Some(target),
                            ));
                        }
                        "escape" => {
                            if let Some(drag) = pane.drag.take() {
                                this.terminal_height_preference = drag.previous;
                            } else {
                                this.focus.focus(window, cx);
                            }
                        }
                        "enter" => pane.focus.focus(window, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .when(dragging, |grip| {
                grip.child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, _| {
                            let release = browser.clone();
                            window.on_mouse_event(
                                move |event: &gpui::MouseUpEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.button == gpui::MouseButton::Left
                                    {
                                        let _ = release.update(cx, |this, cx| {
                                            if let Some(pane) = this.terminal.as_mut() {
                                                pane.drag = None;
                                                cx.notify();
                                            }
                                        });
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                                    if phase != DispatchPhase::Capture {
                                        return;
                                    }
                                    let _ = browser.update(cx, |this, cx| {
                                        let Some(pane) = this.terminal.as_mut() else {
                                            return;
                                        };
                                        let Some(drag) = pane.drag else {
                                            return;
                                        };
                                        if event.pressed_button != Some(gpui::MouseButton::Left) {
                                            pane.drag = None;
                                            cx.notify();
                                            return;
                                        }
                                        let wanted = drag.height
                                            + this.terminal_edge.height_delta(
                                                f32::from(event.position.y) - drag.pointer,
                                            );
                                        this.terminal_height_preference = Some(terminal_height(
                                            f32::from(window.viewport_size().height),
                                            Some(wanted),
                                        ));
                                        cx.notify();
                                    });
                                },
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }

    pub(super) fn embedded_terminal_panel(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let terminal = self.terminal.as_ref()?;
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
        let message = terminal.notice.map(String::from).or(status);
        let grid = self.terminal_grid(window, message.is_some());
        terminal
            .dimensions
            .store(grid.pty_dimensions(), Ordering::Relaxed);
        let rows = grid.rows.max(1);
        let screen = rendered_output(&live, &history, terminal.from_latest, &grid);
        // GPUI dispatches against this rendered frame. Do not reread the
        // PTY queue from a key handler or copy a newer/unseen scrollback.
        let button_screen = screen.clone();
        let shortcut_screen = screen.clone();
        let focused = terminal.focused(window);
        let inset = self.settings.panel_layout().inset();
        let edge = self.terminal_edge;
        let grip = self.terminal_grip(window, cx, terminal);
        let (grip_before, grip_after) = edge.opposite().surround(Some(grip));
        Some(
            div()
                .h(px(self.embedded_terminal_height(window)))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .px(px(inset))
                .when(edge == TerminalEdge::Top, |band| band.pt(px(inset)))
                .when(edge == TerminalEdge::Bottom, |band| band.pb(px(inset)))
                .children(grip_before)
                .child(
                    self.workspace_panel(cx, palette.canvas)
                        .flex_1()
                        .overflow_hidden()
                        .border_color(rgb(if focused {
                            palette.accent
                        } else {
                            palette.line
                        }))
                        .child(
                            div()
                                .h(px(HEADER_HEIGHT))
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
                                .when(!screen.is_empty(), |header| {
                                    header.child(
                                        button(cx, "copy-terminal-output", "Copy output")
                                            .h(px(24.))
                                            .text_xs()
                                            .flex_shrink_0()
                                            .role(gpui::Role::Button)
                                            .aria_label("Copy visible terminal output")
                                            .aria_keyshortcuts("Control+Shift+C")
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                copy_output(&button_screen, cx);
                                            })),
                                    )
                                })
                                .child(
                                    button(cx, "move-terminal-edge", edge.move_label())
                                        .h(px(24.))
                                        .text_xs()
                                        .flex_shrink_0()
                                        .role(gpui::Role::Button)
                                        .aria_label(format!("{} of workspace", edge.move_label()))
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.move_terminal_to_other_edge(cx)
                                        })),
                                )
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
                                .p(px(SCREEN_PADDING))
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
                                        if copy_keystroke(&event.keystroke) {
                                            if !event.is_held {
                                                copy_output(&shortcut_screen, cx);
                                            }
                                            return; // Never emit this shortcut to the shell.
                                        }
                                        if event.keystroke.key == "f6"
                                            && event.keystroke.modifiers.control
                                            && !event.keystroke.modifiers.alt
                                            && !event.keystroke.modifiers.shift
                                            && !event.keystroke.modifiers.platform
                                        {
                                            if let Some(terminal) = this.terminal.as_ref() {
                                                terminal.grip_focus.focus(window, cx);
                                                cx.notify();
                                            }
                                            return;
                                        }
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
                                    .h(px(STATUS_HEIGHT))
                                    .flex_shrink_0()
                                    .px_2()
                                    .text_xs()
                                    .truncate()
                                    .text_color(rgb(palette.muted))
                                    .child(message),
                            )
                        }),
                )
                .children(grip_after),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_edge_reverses_band_order_and_grip_delta() {
        let bottom = TerminalEdge::default();
        let top = bottom.opposite();
        assert_eq!(bottom.surround(Some("shell")), (None, Some("shell")));
        assert_eq!(top.surround(Some("shell")), (Some("shell"), None));
        assert_eq!(top.opposite(), bottom);
        assert_eq!(top.height_delta(25.), 25.);
        assert_eq!(bottom.height_delta(25.), -25.);
        assert_eq!(top.height_delta(-17.), -17.);
        assert_eq!(bottom.height_delta(-17.), 17.);
    }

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
    fn preferred_terminal_height_is_bounded_without_losing_the_preference() {
        let preference = Some(415.);
        assert_eq!(terminal_height(800., preference), 415.);
        assert!((terminal_height(400., preference) - 232.).abs() < 0.01);
        assert_eq!(terminal_height(800., preference), 415.);
        assert_eq!(terminal_height(770., None), 228.);
        assert_eq!(terminal_height(1000., Some(-100.)), 148.);
    }

    #[test]
    fn history_windows_stay_in_order_and_clamp_to_the_oldest_page() {
        let text = "top\nA\nB\nC\nD\nend";
        assert_eq!(recent_lines(text, 0, 3), "C\nD\nend");
        assert_eq!(recent_lines(text, 1, 3), "B\nC\nD");
        assert_eq!(recent_lines(text, 100, 2), "top\nA");
    }
    #[test]
    fn copy_chord_is_disjoint_from_foreground_interrupt_and_shell_input() {
        let copy = gpui::Keystroke::parse("ctrl-shift-c").unwrap();
        let interrupt = gpui::Keystroke::parse("ctrl-c").unwrap();
        assert!(copy_keystroke(&copy));
        assert!(!copy_keystroke(&interrupt));
        assert!(!copy_keystroke(
            &gpui::Keystroke::parse("ctrl-shift-alt-c").unwrap()
        ));
        assert!(key_bytes(&copy).is_none());
        assert_eq!(key_bytes(&interrupt), Some(vec![3]));
    }

    #[test]
    fn copied_screen_projection_never_includes_hidden_history_or_raw_controls() {
        let mut display = TerminalDisplay::new(4, 30);
        display.feed(b"previous\r\nline-1\r\nline-2\r\nline-3\r\nline-4");
        display.feed(b"\x1b]52;c;not-output\x07");
        let live = display.screen_text();
        let history = display.text();
        let grid = Grid {
            rows: 2,
            columns: 7,
        };
        assert_eq!(
            rendered_output(&live, &history, 0, &grid).as_ref(),
            "line-3\nline-4"
        );
        assert_eq!(
            rendered_output(&live, &history, 2, &grid).as_ref(),
            "line-1\nline-2"
        );
        assert_eq!(
            rendered_output(&live, &history, 1000, &grid).as_ref(),
            "previou\nline-1"
        );
        assert_eq!(
            rendered_output("A\u{007f}B\u{009b}C\nNext", "", 0, &grid).as_ref(),
            "ABC\nNext",
        );
        assert!(
            rendered_output(
                &live,
                &history,
                0,
                &Grid {
                    rows: 0,
                    columns: 7
                }
            )
            .is_empty()
        );
    }
}
