use super::Browser;
use gpui::Context;
use wanderer_gpui::{
    panes::PaneId,
    session::{SessionStore, Snapshot},
    workspace::Intent,
};

#[derive(Default)]
pub struct Session {
    store: Option<SessionStore>,
    saved: Option<Snapshot>,
    attempted: Option<Snapshot>,
    writing: bool,
    pub error: Option<&'static str>,
}

impl Session {
    pub fn load(home: Option<&std::path::Path>) -> Self {
        let Some(store) = SessionStore::for_user(home) else {
            return Self {
                error: Some("Workspace settings are unavailable."),
                ..Self::default()
            };
        };
        match store.load() {
            Ok(saved) => Self {
                store: Some(store),
                saved,
                ..Self::default()
            },
            Err(_) => Self {
                error: Some("Couldn’t load the saved workspace."),
                ..Self::default()
            },
        }
    }

    pub fn restored(&self) -> Option<&Snapshot> {
        self.saved.as_ref()
    }
}

impl Browser {
    pub fn open_restored_tab(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let Some(tab) = self.state.get(pane).map(|workspace| workspace.tab()) else {
            return;
        };
        if tab.location.is_none() && !tab.pending && tab.error.is_none() {
            let path = tab
                .reopen_path()
                .map(std::path::Path::to_path_buf)
                .or_else(|| self.home.clone());
            if let Some(path) = path {
                self.go_in(pane, path, Intent::Open, cx);
            }
        }
    }

    pub fn checkpoint_session(&mut self, cx: &mut Context<Self>) {
        if self.session.writing
            || self.resize.is_some()
            || self.dock_resize.is_some()
            || self.dock_drag.is_some()
        {
            return;
        }
        let Some(store) = self.session.store.clone() else {
            return;
        };
        let next = Snapshot::capture(&self.state, self.split_layout, self.dock_widths)
            .with_dock_layout(self.dock_layout.clone());
        if self.session.saved.as_ref() == Some(&next)
            || self.session.attempted.as_ref() == Some(&next)
        {
            return;
        }
        let before = self.session.saved.clone();
        self.session.attempted = Some(next.clone());
        self.session.writing = true;
        let job = cx.background_executor().spawn(async move {
            let outcome = store.save(before.as_ref(), &next);
            (outcome, next)
        });
        cx.spawn(async move |this, cx| {
            let (outcome, next) = job.await;
            let _ = this.update(cx, |browser, cx| {
                let session = &mut browser.session;
                session.writing = false;
                match outcome {
                    Ok(()) => {
                        session.saved = Some(next);
                        session.error = None;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        session.store = None;
                        session.error =
                            Some("Workspace changed in another window. Reopen to resume saving.");
                    }
                    Err(_) => session.error = Some("Couldn’t save the workspace."),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
