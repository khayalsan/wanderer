//! An explicitly opened Bash session in a full-width workspace band. Terminal output is
//! inert: only a deliberate UI copy can put the rendered text on the Clipboard.
use super::{
    terminal_display::{PaintedText, TerminalDisplay},
    *,
};
use std::{
    io::Read,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
};
use wanderer_gpui::terminal_linux_pty::TerminalState;

mod selection;

const OWNER: &str = "gpui-window";
const LINE_HEIGHT: f32 = 17.;
const GRIP_HEIGHT: f32 = 8.;
const GRIP_WIDTH: f32 = 34.;
const GRIP_MARK: f32 = 3.;
const GRIP_MARK_ACTIVE: f32 = 4.;
const GRIP_HOVER: &str = "terminal-resize-grip";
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
    screen: Arc<PaintedText>,
    history: Arc<PaintedText>,
    status: Option<String>,
    ended: bool,
    has_scrollback: bool,
}

pub(super) struct TerminalPane {
    focus: FocusHandle,
    grip_focus: FocusHandle,
    hidden: bool,
    drag: Option<HeightDrag>,
    cwd: SharedString,
    input: SyncSender<Vec<u8>>,
    closing: Arc<AtomicBool>,
    clear_scrollback: Arc<AtomicBool>,
    dimensions: Arc<AtomicU32>,
    output: Arc<Mutex<Output>>,
    notice: Option<&'static str>,
    from_latest: usize,
    selection: Option<selection::Slot>,
    _selection_watch: Option<(Subscription, Subscription)>,
}

impl Drop for TerminalPane {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
    }
}

impl TerminalPane {
    fn revoke_selection(&self) {
        if let Some(selection) = &self.selection {
            selection.borrow_mut().revoke();
        }
    }

    fn scroll_history(&mut self, amount: isize, rows: usize) {
        self.revoke_selection();
        if let Ok(data) = self.output.lock() {
            let max = data.history.plain().lines().count().saturating_sub(rows);
            self.from_latest = self.from_latest.saturating_add_signed(amount).min(max);
        }
    }

    pub(super) fn focused(&self, window: &Window) -> bool {
        !self.hidden && self.focus.is_focused(window)
    }

    pub(super) fn grip_handle(&self) -> Option<&FocusHandle> {
        (!self.hidden).then_some(&self.grip_focus)
    }

    pub(super) fn resizing(&self) -> bool {
        !self.hidden && self.drag.is_some()
    }

    pub(super) fn focused_handle(&self, window: &Window) -> Option<FocusHandle> {
        [&self.focus, self.grip_handle()?]
            .into_iter()
            .find(|handle| handle.is_focused(window))
            .cloned()
    }

    pub(super) fn owns_focus_handle(&self, handle: &FocusHandle) -> bool {
        !self.hidden && (&self.focus == handle || &self.grip_focus == handle)
    }
}

fn foreground_ink(palette: wanderer_gpui::theme_palette::Palette) -> [u32; 16] {
    // ANSI hue identities, adapted so "black" is still legible in dark
    // canvases and "white" is still legible in light ones.
    const DARK: [u32; 16] = [
        0xa2aab7, 0xf07c83, 0x86cb91, 0xe8be71, 0x91b5f6, 0xd2a0e9, 0x75c9d2, 0xd8dde8, 0xb9c0cc,
        0xffaeb5, 0xbbebaa, 0xfee0a0, 0xb5d3ff, 0xf1bbfc, 0xabedf4, 0xffffff,
    ];
    const LIGHT: [u32; 16] = [
        0x28303d, 0x9d2839, 0x28663b, 0x735313, 0x335693, 0x754486, 0x205e65, 0x606879, 0x475165,
        0xb22947, 0x1c7041, 0x815711, 0x2456a8, 0x892879, 0x006d72, 0x3d495d,
    ];
    let colors = if palette.dark { DARK } else { LIGHT };
    let canvas = luminance(palette.canvas);
    let endpoint = contrasting_endpoint(canvas);
    colors.map(|base| {
        (0..=16)
            .map(|step| mix_rgb(base, endpoint, step))
            .find(|candidate| contrast(luminance(*candidate), canvas) >= 4.5)
            .unwrap_or(palette.ink)
    })
}

fn mix_rgb(base: u32, target: u32, amount: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |rgb, shift| {
        let byte = ((base >> shift) & 255) * (16 - amount) + ((target >> shift) & 255) * amount;
        rgb | ((byte / 16) << shift)
    })
}

fn background_ink(canvas: u32, roles: [u32; 16]) -> [u32; 16] {
    // Backgrounds are quiet variants of the existing trusted ANSI hue
    // roles, not raw colors or palette changes supplied by the terminal.
    std::array::from_fn(|index| mix_rgb(canvas, roles[index], if index < 8 { 6 } else { 9 }))
}

fn contrasting_endpoint(background: f32) -> u32 {
    if contrast(1., background) > contrast(0., background) {
        0xffffff
    } else {
        0
    }
}

fn background_text_ink(preferred: u32, background: u32) -> u32 {
    let background = luminance(background);
    if contrast(luminance(preferred), background) >= 4.5 {
        preferred
    } else {
        contrasting_endpoint(background)
    }
}

fn luminance(rgb: u32) -> f32 {
    let linear = |shift| {
        let value = ((rgb >> shift) & 255u32) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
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
    clear_scrollback: Arc<AtomicBool>,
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
        // This trusted UI intent never goes through the PTY input channel.
        let cleared = clear_scrollback.swap(false, Ordering::AcqRel)
            && display.clear_scrollback();
        if resized || cleared || !bytes.is_empty() || dropped || ended || send_error.is_some() {
            let screen = Arc::new(display.painted_text(false));
            let history = Arc::new(display.painted_text(true));
            let mut data = output
                .lock()
                .map_err(|_| "Terminal display is unavailable")?;
            data.revision += 1;
            data.screen = screen;
            data.history = history;
            if send_error.is_some() {
                data.status = send_error;
            }
            if dropped {
                data.status = Some("Some terminal output was dropped.".into());
            }
            data.ended = ended;
            data.has_scrollback = display.has_scrollback();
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
    fn terminal_visible(&self) -> bool {
        self.terminal.as_ref().is_some_and(|pane| !pane.hidden)
    }

    fn terminal_frame_current(&self, presentation: u64, window: &Window) -> bool {
        self.terminal_presentation == presentation
            && self.terminal_visible()
            && window.is_window_active()
            && !self.workspace_modal_open()
    }

    fn terminal_controls_available(&self, window: &Window, cx: &Context<Self>) -> bool {
        window.is_window_active()
            && !self.file_keyboard_blocked()
            && self.marquee.is_none()
            && !self.tab_motion.grabbing()
            && !self.sidebar.grabbing()
            && !cx.has_active_drag()
            && !self.terminal.as_ref().is_some_and(TerminalPane::resizing)
    }

    fn terminal_header_current(
        &self,
        presentation: u64,
        window: &Window,
        cx: &Context<Self>,
    ) -> bool {
        self.terminal_frame_current(presentation, window)
            && self.terminal_controls_available(window, cx)
    }

    fn advance_terminal_presentation(&mut self) {
        // A retained element/action from before Hide, Show or End cannot
        // target the successor presentation, even when it is the same PTY.
        self.terminal_presentation = self.terminal_presentation.wrapping_add(1);
    }

    pub(super) fn embedded_terminal_height(&self, window: &Window) -> f32 {
        if self.terminal_visible() {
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
        terminal.revoke_selection();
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
        let presentation = self.terminal_presentation;
        let visible = self.terminal_visible();
        let description = if visible {
            "Hide terminal"
        } else if self.terminal.is_some() {
            "Show terminal"
        } else {
            "Open terminal"
        };
        Some(
            title_toolbar::control(
                cx,
                ("embedded-terminal", presentation),
                "Terminal",
                title_toolbar::Glyph::Terminal,
                false,
                false,
            )
            .aria_selected(visible)
            .aria_description(description)
            .when(visible, |b| b.bg(rgb(palette.accent_soft)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if presentation != this.terminal_presentation
                    || !this.terminal_controls_available(window, cx)
                {
                    return;
                }
                if visible {
                    this.hide_embedded_terminal(window, cx);
                } else {
                    this.focus_or_open_embedded_terminal(window, cx);
                }
            })),
        )
    }

    pub(super) fn focus_or_open_embedded_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.terminal_controls_available(window, cx) {
            return;
        }
        let Some(pane) = self.terminal.as_mut() else {
            self.start_embedded_terminal(window, cx);
            return;
        };
        let focus = pane.focus.clone();
        if pane.hidden {
            let (selection, watch) = Self::terminal_selection_context(&focus, window, cx);
            pane.hidden = false;
            pane.selection = selection;
            pane._selection_watch = watch;
            self.advance_terminal_presentation();
            cx.notify();
        }
        focus.focus(window, cx);
    }

    fn hide_embedded_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.terminal.as_mut().filter(|pane| !pane.hidden) else {
            return;
        };
        // Do not retain a now invisible selection or let an old paint
        // callback address the selection slot of a later presentation.
        pane.revoke_selection();
        pane.selection = None;
        pane._selection_watch = None;
        pane.hidden = true;
        self.advance_terminal_presentation();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn end_embedded_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.terminal_visible() {
            return;
        }
        drop(self.terminal.take()); // The existing TerminalPane::Drop owns shutdown.
        self.advance_terminal_presentation();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn start_embedded_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let clear_scrollback = Arc::new(AtomicBool::new(false));
        let output = Arc::new(Mutex::new(Output::default()));
        let (selection, selection_watch) = Self::terminal_selection_context(&focus, window, cx);
        self.advance_terminal_presentation();
        self.terminal = Some(TerminalPane {
            focus: focus.clone(),
            grip_focus: cx.focus_handle(),
            hidden: false,
            drag: None,
            cwd: cwd
                .to_string_lossy()
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .into(),
            input,
            closing: closing.clone(),
            clear_scrollback: clear_scrollback.clone(),
            dimensions: dimensions.clone(),
            output: output.clone(),
            notice: None,
            from_latest: 0,
            selection,
            _selection_watch: selection_watch,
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
                if let Err(error) = run_session(cwd, home, incoming, closing, clear_scrollback, dimensions, &target) {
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
                        let Some(current) = this
                            .terminal
                            .as_ref()
                            .filter(|current| Arc::ptr_eq(&current.output, &output))
                        else {
                            return false;
                        };
                        let Ok(data) = output.lock() else {
                            return false;
                        };
                        if data.revision != revision {
                            revision = data.revision;
                            if !current.hidden {
                                cx.notify();
                            }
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

    fn terminal_selection_context(
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<selection::Slot>, Option<(Subscription, Subscription)>) {
        let selection: Option<selection::Slot> =
            (cx.compositor_name() == "X11").then(Default::default);
        let selection_watch = selection.as_ref().map(|slot| {
            let focus_slot = slot.clone();
            let blur = cx.on_blur(focus, window, move |_, _, cx| {
                if focus_slot.borrow_mut().revoke() {
                    cx.notify();
                }
            });
            let active_slot = slot.clone();
            let activation = cx.observe_window_activation(window, move |_, window, cx| {
                if !window.is_window_active() && active_slot.borrow_mut().revoke() {
                    cx.notify();
                }
            });
            (blur, activation)
        });
        (selection, selection_watch)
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
        let presentation = self.terminal_presentation;
        div()
            .id(("terminal-height-grip", presentation))
            .role(gpui::Role::Splitter)
            .aria_label("Resize terminal")
            .aria_keyshortcuts("Control+F6")
            .aria_orientation(gpui::Orientation::Horizontal)
            .aria_value(format!("{} pixels", height.round()))
            .track_focus(&terminal.grip_focus)
            .key_context("EmbeddedTerminal")
            .h(px(GRIP_HEIGHT))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .items_center()
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .group(GRIP_HOVER)
            .child(
                div()
                    .w(px(GRIP_WIDTH))
                    .h(px(if active { GRIP_MARK_ACTIVE } else { GRIP_MARK }))
                    .rounded_full()
                    .bg(rgb(if active {
                        palette.accent
                    } else {
                        palette.control_border
                    }))
                    .group_hover(GRIP_HOVER, |pill| pill.bg(rgb(palette.accent))),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    if !this.terminal_header_current(presentation, window, cx)
                    {
                        return;
                    }
                    if let Some(pane) = this.terminal.as_mut() {
                        pane.revoke_selection();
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
                    if !this.terminal_frame_current(presentation, window)
                        || !this.terminal.as_ref().and_then(TerminalPane::grip_handle)
                            .is_some_and(|grip| grip.is_focused(window))
                    {
                        return;
                    }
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
                                            if this.terminal_presentation != presentation {
                                                return;
                                            }
                                            if let Some(pane) = this.terminal.as_mut().filter(|p| !p.hidden) {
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
                                        if !this.terminal_frame_current(presentation, window) {
                                            return;
                                        }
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

    fn clear_terminal_scrollback(
        &mut self,
        output: &Arc<Mutex<Output>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() || self.workspace_modal_open() {
            return;
        }
        let Some(terminal) = self
            .terminal
            .as_mut()
            .filter(|terminal| Arc::ptr_eq(&terminal.output, output) && !terminal.resizing())
        else {
            return;
        };
        let has_scrollback = terminal
            .output
            .lock()
            .ok()
            .is_some_and(|data| data.has_scrollback && !data.ended);
        if has_scrollback {
            terminal.revoke_selection();
            terminal.clear_scrollback.store(true, Ordering::Release);
            terminal.from_latest = 0;
            terminal.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn embedded_terminal_panel(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let terminal = self.terminal.as_ref().filter(|pane| !pane.hidden)?;
        let presentation = self.terminal_presentation;
        let (live, history, status, ended, has_scrollback, revision) = terminal
            .output
            .lock()
            .ok()
            .map(|data| {
                (
                    data.screen.clone(),
                    data.history.clone(),
                    data.status.clone(),
                    data.ended,
                    data.has_scrollback,
                    data.revision,
                )
            })
            .unwrap_or_default();
        let message = terminal.notice.map(String::from).or(status);
        let grid = self.terminal_grid(window, message.is_some());
        terminal
            .dimensions
            .store(grid.pty_dimensions(), Ordering::Relaxed);
        let rows = grid.rows.max(1);
        let source = if terminal.from_latest == 0 {
            &live
        } else {
            &history
        };
        let screen = source.visible(terminal.from_latest, grid.rows, grid.columns);
        // GPUI dispatches against this rendered frame. Copy is only its
        // plain text, never color metadata or a newer/unseen scrollback.
        let button_screen: SharedString = screen.plain().to_owned().into();
        let shortcut_screen = button_screen.clone();
        let has_output = !button_screen.is_empty();
        let clear_output = terminal.output.clone();
        let return_output = terminal.output.clone();
        let painted_screen = gpui::StyledText::new(button_screen.clone());
        let painted_screen = if screen.colors().next().is_some() {
            let foregrounds = foreground_ink(palette);
            let backgrounds = background_ink(palette.canvas, foregrounds);
            painted_screen.with_highlights(screen.colors().map(|run| {
                let explicit = run
                    .colors
                    .foreground
                    .map(|color| foregrounds[color.index()]);
                let background = run
                    .colors
                    .background
                    .map(|color| backgrounds[color.index()]);
                let foreground = match background {
                    Some(fill) => Some(background_text_ink(explicit.unwrap_or(palette.ink), fill)),
                    None => explicit,
                };
                (
                    run.bytes.clone(),
                    gpui::HighlightStyle {
                        color: foreground.map(|color| rgb(color).into()),
                        background_color: background.map(|color| rgb(color).into()),
                        ..Default::default()
                    },
                )
            }))
        } else {
            painted_screen
        };
        let focused = terminal.focused(window);
        let inset = self.settings.panel_layout().inset();
        let edge = self.terminal_edge;
        let compact_header = window.viewport_size().width < px(600.);
        let pointer_receipt = terminal
            .selection
            .as_ref()
            .map(|slot| (slot.clone(), std::rc::Rc::new(())));
        let shortcut_receipt = pointer_receipt.clone();
        let painted_screen = if let Some((slot, paint)) = pointer_receipt.clone() {
            selection::Screen {
                text: painted_screen,
                plain: button_screen.clone(),
                basis: selection::ScreenBasis {
                    revision,
                    source: source.clone(),
                    from_latest: terminal.from_latest,
                    edge,
                    inset,
                    height: self.embedded_terminal_height(window),
                    viewport: window.viewport_size(),
                    scale: window.scale_factor(),
                    rows: grid.rows,
                    columns: grid.columns,
                },
                paint,
                slot,
                browser: cx.entity().downgrade(),
                highlight: rgba((palette.accent << 8) | 0x52),
            }
            .into_any_element()
        } else {
            painted_screen.into_any_element()
        };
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
                        .child(
                            div()
                                .h(px(HEADER_HEIGHT))
                                .flex_shrink_0()
                                .px_3()
                                .gap_2()
                                .when(compact_header, |header| header.px_1().gap_1())
                                .flex()
                                .items_center()
                                .bg(rgb(if focused {
                                    palette.control_hover
                                } else {
                                    palette.toolbar
                                }))
                                .border_b_1()
                                .border_color(rgb(if focused {
                                    palette.control_border
                                } else {
                                    palette.line
                                }))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .id("embedded-terminal-title")
                                        .role(gpui::Role::Heading)
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(if ended { "Bash · ended" } else { "Bash" }),
                                )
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
                                        button(
                                            cx,
                                            ("return-live-terminal", presentation),
                                            if compact_header { "Live" } else { "Back to live" },
                                        )
                                            .h(px(24.))
                                            .text_xs()
                                            .flex_shrink_0()
                                            .role(gpui::Role::Button)
                                            .aria_label("Return to live terminal output")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if !this.terminal_header_current(presentation, window, cx)
                                                {
                                                    return;
                                                }
                                                let Some(current) = this.terminal.as_mut().filter(|live|
                                                    Arc::ptr_eq(&live.output, &return_output)
                                                        && !live.resizing()
                                                        && live.from_latest != 0
                                                ) else { return };
                                                current.revoke_selection();
                                                current.from_latest = 0;
                                                current.focus.focus(window, cx);
                                                cx.notify();
                                            })),
                                    )
                                })
                                .when(has_output, |header| {
                                    header.child(
                                        button(
                                            cx,
                                            ("copy-terminal-output", presentation),
                                            if compact_header { "Copy" } else { "Copy output" },
                                        )
                                            .h(px(24.))
                                            .text_xs()
                                            .flex_shrink_0()
                                            .role(gpui::Role::Button)
                                            .aria_label("Copy visible terminal output")
                                            .aria_description(if terminal.selection.is_some() {
                                                "In the terminal, select text and press Control+Shift+C to copy the selection. Control+C interrupts the shell."
                                            } else {
                                                "In the terminal, Control+Shift+C copies visible output. Control+C interrupts the shell."
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if this.terminal_header_current(presentation, window, cx)
                                                {
                                                    copy_output(&button_screen, cx);
                                                }
                                            })),
                                    )
                                })
                                .when(
                                    has_scrollback && !ended && window.viewport_size().width >= px(520.),
                                    |header| {
                                        header.child(
                                            button(cx, ("clear-terminal-scrollback", presentation), "Clear scrollback")
                                                .h(px(24.))
                                                .text_xs()
                                                .flex_shrink_0()
                                                .role(gpui::Role::Button)
                                                .aria_label("Clear terminal scrollback")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    if this.terminal_header_current(presentation, window, cx)
                                                    {
                                                        this.clear_terminal_scrollback(&clear_output, window, cx);
                                                    }
                                                })),
                                        )
                                    },
                                )
                                .child(
                                    button(
                                        cx,
                                        ("move-terminal-edge", presentation),
                                        if compact_header {
                                            match edge {
                                                TerminalEdge::Top => "Bottom",
                                                TerminalEdge::Bottom => "Top",
                                            }
                                        } else {
                                            edge.move_label()
                                        },
                                    )
                                        .h(px(24.))
                                        .text_xs()
                                        .flex_shrink_0()
                                        .role(gpui::Role::Button)
                                        .aria_label(format!("{} of workspace", edge.move_label()))
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, window, cx| {
                                                if this.terminal_header_current(presentation, window, cx) {
                                                    cx.stop_propagation();
                                                }
                                            }),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if this.terminal_header_current(presentation, window, cx)
                                            {
                                                this.move_terminal_to_other_edge(cx);
                                            }
                                        })),
                                )
                                .child(
                                    button(cx, ("hide-embedded-terminal", presentation), "Hide")
                                        .h(px(24.))
                                        .text_xs()
                                        .flex_shrink_0()
                                        .role(gpui::Role::Button)
                                        .aria_label("Hide terminal without ending its session")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if this.terminal_header_current(presentation, window, cx)
                                            {
                                                this.hide_embedded_terminal(window, cx);
                                            }
                                        })),
                                )
                                .child(
                                    button(
                                        cx,
                                        ("end-embedded-terminal", presentation),
                                        if compact_header { "End" } else { "End session" },
                                    )
                                    .h(px(24.))
                                    .text_xs()
                                    .flex_shrink_0()
                                    .role(gpui::Role::Button)
                                    .aria_label("End terminal session")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.terminal_header_current(presentation, window, cx)
                                        {
                                            this.end_embedded_terminal(window, cx);
                                        }
                                    })),
                                ),
                        )
                        .child(
                            div()
                                .id(("embedded-terminal-screen", presentation))
                                .flex_1()
                                .min_h_0()
                                .overflow_hidden()
                                .track_focus(&terminal.focus)
                                .key_context("EmbeddedTerminal")
                                .p(px(SCREEN_PADDING))
                                .font_family("DejaVu Sans Mono")
                                .text_size(px(13.))
                                .line_height(px(LINE_HEIGHT))
                                .whitespace_nowrap()
                                .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                                    if !this.terminal_frame_current(presentation, window) {
                                        return;
                                    }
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
                                    cx.listener(move |this, event, window, cx| {
                                        if !this.terminal_frame_current(presentation, window) {
                                            return;
                                        }
                                        if let Some(terminal) = this.terminal.as_ref() {
                                            terminal.focus.focus(window, cx);
                                            cx.notify();
                                        }
                                        if let Some((slot, paint)) = &pointer_receipt {
                                            this.terminal_selection_press(
                                                slot, paint, event, window, cx,
                                            );
                                        }
                                    }),
                                )
                                .on_key_down(cx.listener(
                                    move |this, event: &gpui::KeyDownEvent, window, cx| {
                                        if !this.terminal_frame_current(presentation, window)
                                            || !this.terminal.as_ref().is_some_and(|p| p.focused(window))
                                        {
                                            return;
                                        }
                                        cx.stop_propagation();
                                        if copy_keystroke(&event.keystroke) {
                                            if !event.is_held {
                                                if let Some((slot, paint)) = &shortcut_receipt {
                                                    this.copy_terminal_selection(
                                                        slot, paint, window, cx,
                                                    );
                                                } else {
                                                    copy_output(&shortcut_screen, cx);
                                                }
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
                                            terminal.revoke_selection();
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
                                .child(painted_screen),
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
    fn ansi_backgrounds_remain_readable_in_light_and_dark_palettes() {
        use wanderer_gpui::theme_palette::ThemeChoice;
        for theme in ThemeChoice::ALL {
            for dark in [false, true] {
                let Some(palette) = theme.preset(dark) else {
                    continue;
                };
                let foregrounds = foreground_ink(palette);
                let backgrounds = background_ink(palette.canvas, foregrounds);
                for hue in 0..8 {
                    assert_ne!(backgrounds[hue], backgrounds[hue + 8], "{}", theme.label());
                    assert_ne!(backgrounds[hue], palette.canvas, "{}", theme.label());
                }
                assert_ne!(backgrounds[1], backgrounds[2], "{}", theme.label());
                for fill in backgrounds {
                    for requested in foregrounds.into_iter().chain([palette.ink]) {
                        let ink = background_text_ink(requested, fill);
                        let measured = contrast(luminance(ink), luminance(fill));
                        assert!(measured >= 4.5, "{}: {measured}", theme.label());
                        if contrast(luminance(requested), luminance(fill)) >= 4.5 {
                            assert_eq!(ink, requested, "{}", theme.label());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn all_native_palettes_keep_ansi_foregrounds_readable() {
        use wanderer_gpui::theme_palette::ThemeChoice;
        for theme in ThemeChoice::ALL {
            for dark in [false, true] {
                if let Some(palette) = theme.preset(dark) {
                    let canvas = luminance(palette.canvas);
                    let colors = foreground_ink(palette);
                    assert!(
                        colors
                            .into_iter()
                            .all(|color| contrast(luminance(color), canvas) >= 4.5),
                        "Unreadable color in {}",
                        theme.label()
                    );
                    assert_ne!(colors[1], colors[2], "Red and green must remain distinct");
                }
            }
        }
    }
}
