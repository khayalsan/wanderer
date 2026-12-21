use super::*;

impl Browser {
    pub(super) fn open_with_control(&self, row: &Row, cx: &Context<Self>) -> Option<Stateful<Div>> {
        #[cfg(target_os = "windows")]
        {
            let palette = crate::workspace_palette::get(cx);
            if row.kind != Kind::File || !wanderer_gpui::desktop_open::supports(&row.path) {
                return None;
            }
            Some(if self.open_with_working {
                button(cx, "open-with-busy", "App chooser open").text_color(rgb(palette.muted))
            } else {
                let path = row.path.clone();
                button(cx, "open-with", "Open with").on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.open_with(path.clone(), window, cx)
                    }),
                )
            })
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (row, cx);
            None
        }
    }

    #[cfg(target_os = "windows")]
    fn open_with(&mut self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if self.open_with_working {
            return;
        }
        let pane = self.state.active_id();
        let tab = self.state.active().tab();
        if tab.pending
            || tab.chosen.as_ref() != Some(&path)
            || !tab
                .visible_rows()
                .any(|row| row.kind == Kind::File && row.path == path)
        {
            return;
        }
        let window_owner = HasWindowHandle::window_handle(window)
            .ok()
            .and_then(|handle| match handle.as_raw() {
                RawWindowHandle::Win32(owner) => Some(owner.hwnd.get()),
                _ => None,
            });
        let Some(owner) = window_owner else {
            self.state.active_mut().tab_mut().error =
                Some("The Windows app chooser is unavailable in this window.".into());
            cx.notify();
            return;
        };
        let lifetime = self.state.lifetime();
        let tab_id = tab.id;
        self.open_with_working = true;
        let job = cx
            .background_executor()
            .spawn(async move { wanderer_gpui::desktop_open::open_with(&path, owner) });
        cx.spawn(async move |browser, cx| {
            let result = job.await;
            let _ = browser.update(cx, |this, cx| {
                this.open_with_working = false;
                if this.state.lifetime() == lifetime
                    && this.state.active_id() == pane
                    && this.state.active().tab().id == tab_id
                    && let Err(message) = result
                {
                    this.state.active_mut().tab_mut().error = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
