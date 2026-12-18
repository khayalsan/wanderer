//! Top-level item progress for a confirmed Paste or external drop.
use serde::Serialize;
use std::time::{Duration, Instant};
use tauri::{Emitter, Window};

#[derive(Clone, Serialize)]
struct ItemProgress<'a> {
    ticket: &'a str,
    name: &'a str,
    index: usize,
    total: usize,
}

pub(super) struct Progress {
    window: Window,
    ticket: String,
    last_sent: Option<Instant>,
}

impl Progress {
    pub(super) fn new(window: Window, ticket: String) -> Self {
        Self { window, ticket, last_sent: None }
    }

    pub(super) fn item(&mut self, name: &str, index: usize, total: usize) {
        let now = Instant::now();
        // A large batch of tiny files should not flood the render thread.
        if index != 1 && index != total &&
            self.last_sent.is_some_and(|previous| now.duration_since(previous) < Duration::from_millis(80)) {
            return;
        }
        self.last_sent = Some(now);
        let _ = self.window.emit_to("main", "wanderer:clipboard-transfer-progress",
            ItemProgress { ticket: &self.ticket, name, index, total });
    }
}
