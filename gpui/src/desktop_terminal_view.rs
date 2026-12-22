use super::*;
use wanderer_gpui::desktop_terminal;

pub(super) struct DesktopTerminal {
    available: bool,
    opening: Option<PathBuf>,
    outcome: Option<(PathBuf, String)>,
}

impl DesktopTerminal {
    pub(super) fn load() -> Self {
        Self {
            available: desktop_terminal::available(),
            opening: None,
            outcome: None,
        }
    }
}

impl Browser {
    fn terminal_target(&self) -> Option<PathBuf> {
        if !self.desktop_terminal.available {
            return None;
        }
        let tab = self.state.active().tab();
        if tab.visual_selection_active() {
            return None;
        }
        let folder = tab.location.as_ref().filter(|_| !tab.pending)?;
        Some(
            tab.actionable_single()
                .filter(|row| row.kind == Kind::Folder)
                .map_or_else(|| folder.path.clone(), |row| row.path.clone()),
        )
    }

    fn open_terminal_here(&mut self, expected: PathBuf, cx: &mut Context<Self>) {
        if self.desktop_terminal.opening.is_some()
            || self.terminal_target().as_ref() != Some(&expected)
        {
            return;
        }
        self.desktop_terminal.opening = Some(expected.clone());
        self.desktop_terminal.outcome = None;
        let work = cx.background_executor().spawn(async move {
            let result = desktop_terminal::open(&expected);
            (expected, result)
        });
        cx.spawn(async move |browser, cx| {
            let (path, result) = work.await;
            let _ = browser.update(cx, |this, cx| {
                if this.desktop_terminal.opening.as_ref() != Some(&path) {
                    return;
                }
                this.desktop_terminal.opening = None;
                this.desktop_terminal.outcome = Some((
                    path,
                    result.map_or_else(|error| error, |_| "Terminal launch requested.".into()),
                ));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn desktop_terminal_control(&self, cx: &Context<Self>) -> Option<Div> {
        let palette = crate::workspace_palette::get(cx);
        let path = self.terminal_target()?;
        let pending = self.desktop_terminal.opening.as_ref() == Some(&path);
        let busy = self.desktop_terminal.opening.is_some();
        let message = self
            .desktop_terminal
            .outcome
            .as_ref()
            .filter(|(target, _)| target == &path)
            .map(|(_, message)| message.clone());
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    button(
                        cx,
                        "desktop-terminal",
                        if pending {
                            "Opening Terminal…"
                        } else {
                            "Open in Terminal"
                        },
                    )
                    .role(gpui::Role::Button)
                    .aria_label("Open a desktop terminal in this folder")
                    .when(!busy, |button| {
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.open_terminal_here(path.clone(), cx);
                        }))
                    }),
                )
                .when_some(message, |view, message| {
                    view.child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(message),
                    )
                }),
        )
    }
}
