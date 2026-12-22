//! Focus and reveal controls for the last completed search. No filesystem access.
use super::{SearchView, SearchViewEvent, ViewResult};
use gpui::{
    Bounds, ClickEvent, Context, Div, FocusHandle, KeyDownEvent, KeyUpEvent, Pixels, Point, Size,
    Stateful, Subscription, Window, canvas, div, prelude::*, px, rgb,
};
use std::{cell::RefCell, rc::Rc};

type Painted = Rc<RefCell<PaintedRows>>;

#[derive(Default)]
struct PaintedRows {
    rows: Vec<Option<Bounds<Pixels>>>,
    epoch: u64,
}

impl PaintedRows {
    fn note(&mut self, index: usize, visible: Option<Bounds<Pixels>>) {
        let last = &mut self.rows[index];
        if *last != visible {
            *last = visible;
            self.epoch = self.epoch.wrapping_add(1);
        }
    }
}

/// The result and its handles are never replaced in place. An ordinal only
/// identifies a result together with its own run revision and original handle.
pub(super) struct Batch {
    revision: u64,
    result: ViewResult,
    handles: Vec<FocusHandle>,
    focused: usize,
    viewport: Size<Pixels>,
    painted: Painted,
}

impl Batch {
    pub(super) fn new(revision: u64, result: ViewResult, cx: &mut Context<SearchView>) -> Self {
        Self {
            revision,
            handles: (0..result.count())
                .map(|_| cx.focus_handle().tab_stop(false))
                .collect(),
            result,
            focused: 0,
            viewport: Default::default(),
            painted: Default::default(),
        }
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn result(&self) -> &ViewResult {
        &self.result
    }

    fn owned_index(&self, window: &Window) -> Option<usize> {
        self.handles
            .iter()
            .position(|handle| handle.is_focused(window))
    }

    fn is_painted(&self, index: usize, window: &Window) -> bool {
        self.viewport == window.viewport_size()
            && self
                .painted
                .borrow()
                .rows
                .get(index)
                .is_some_and(Option::is_some)
    }

    fn label(&self, index: usize) -> Option<(&str, String)> {
        match &self.result {
            ViewResult::Scoped(result) => {
                let hit = result.hits.get(index)?;
                Some((&hit.name, hit.parent.clone()))
            }
            ViewResult::Indexed(result) => {
                let hit = result.hits.get(index)?;
                Some((&hit.name, hit.parent().display().to_string()))
            }
        }
    }
}

impl ViewResult {
    fn reveal(&self, index: usize) -> Option<Result<SearchViewEvent, &'static str>> {
        let event = match self {
            ViewResult::Scoped(result) => {
                let hit = result.hits.get(index)?;
                if hit.name.starts_with('.') {
                    return Some(Err("This result is hidden in the current file view."));
                }
                SearchViewEvent::ShowInFolder {
                    parent: hit.parent.clone(),
                    path: hit.path.clone(),
                    directory: hit.directory,
                }
            }
            ViewResult::Indexed(result) => {
                SearchViewEvent::RevealIndexed(result.hits.get(index)?.clone())
            }
        };
        Some(Ok(event))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKey {
    MoveUp,
    MoveDown,
    Press,
    Ignore,
}

fn row_key(key: &str, modified: bool, held: bool) -> Option<RowKey> {
    if modified {
        return None;
    }
    match key {
        "up" => Some(RowKey::MoveUp),
        "down" => Some(RowKey::MoveDown),
        "enter" if !held => Some(RowKey::Press),
        // An auto-repeat never creates an owned press. Space is not an
        // activation and cannot fall through to browser Quick Preview.
        "enter" | "space" => Some(RowKey::Ignore),
        _ => None,
    }
}

pub(super) struct ResultPress {
    revision: u64,
    index: usize,
    scroll_offset: Point<Pixels>,
    painted: Painted,
    paint_epoch: u64,
    _blur: Subscription,
}

impl SearchView {
    pub(super) fn cancel_result_press(&mut self) {
        self.result_press = None;
    }

    pub(super) fn return_result_focus_to_query(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .result
            .as_ref()
            .and_then(|batch| batch.owned_index(window))
            .is_some()
        {
            self.focus_query(window, cx);
        }
    }

    fn result_controls_available(&self, window: &Window) -> bool {
        window.is_visible()
            && window.is_window_active()
            && self.calendar.is_none()
            && !self.presets_open
            && self.reveal_revision().is_some()
    }

    pub(super) fn result_tab_stop(&self, window: &Window) -> Option<(usize, FocusHandle)> {
        if !self.result_controls_available(window) {
            return None;
        }
        let batch = self.result.as_ref()?;
        // Do not take an invisible Tab stop when the filters consume all space.
        if !batch.painted.borrow().rows.iter().any(Option::is_some)
            || batch.viewport != window.viewport_size()
        {
            return None;
        }
        let index = batch.owned_index(window).unwrap_or(batch.focused);
        Some((index, batch.handles.get(index)?.clone()))
    }

    pub(super) fn focus_result(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_result_press();
        if !self.result_controls_available(window) {
            return;
        }
        if let Some(batch) = &mut self.result
            && let Some(handle) = batch.handles.get(index)
        {
            batch.focused = index;
            self.result_scroll.scroll_to_item(index);
            handle.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn search_result_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(batch) = &self.result else {
            return false;
        };
        let Some(index) = batch.owned_index(window) else {
            return false;
        };
        let Some(key) = row_key(
            &event.keystroke.key,
            event.keystroke.modifiers.modified(),
            event.is_held,
        ) else {
            return false;
        };
        window.prevent_default();
        if self.result_controls_available(window) {
            match key {
                RowKey::MoveUp => self.focus_result(index.saturating_sub(1), window, cx),
                RowKey::MoveDown => {
                    let next = (index + 1).min(batch.handles.len() - 1);
                    self.focus_result(next, window, cx);
                }
                RowKey::Press if batch.is_painted(index, window) => {
                    let revision = batch.revision;
                    let blur = cx.on_blur(&batch.handles[index], window, |view, _, _| {
                        view.cancel_result_press();
                    });
                    self.result_press = Some(ResultPress {
                        revision,
                        index,
                        scroll_offset: self.result_scroll.offset(),
                        painted: batch.painted.clone(),
                        paint_epoch: batch.painted.borrow().epoch,
                        _blur: blur,
                    });
                }
                RowKey::Press => self.cancel_result_press(),
                RowKey::Ignore => {}
            }
        }
        true
    }

    pub(super) fn search_result_key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "enter" {
            return;
        }
        let Some(press) = self.result_press.take() else {
            return;
        };
        window.prevent_default();
        cx.stop_propagation();
        if event.keystroke.modifiers.modified()
            || !self.result_controls_available(window)
            || self.result_scroll.offset() != press.scroll_offset
        {
            return;
        }
        if let Some(batch) = &self.result
            && batch.revision == press.revision
            && Rc::ptr_eq(&batch.painted, &press.painted)
            && batch.painted.borrow().epoch == press.paint_epoch
            && batch.owned_index(window) == Some(press.index)
            && batch.is_painted(press.index, window)
        {
            // Commit only on a paired release. Closing the modal on key-down
            // would let a held Enter repeat into file activation behind it.
            self.reveal_result(press.revision, press.index, window, cx);
        }
    }

    fn reveal_result(
        &mut self,
        revision: u64,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.result_controls_available(window) || self.reveal_revision() != Some(revision) {
            return;
        }
        match self
            .result
            .as_ref()
            .and_then(|batch| batch.result.reveal(index))
        {
            Some(Ok(event)) => cx.emit(event),
            Some(Err(error)) => {
                self.error = Some(error.into());
                cx.notify();
            }
            None => {}
        }
    }

    pub(super) fn result_rows(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        // Render active styling based on batch currency, not window activation:
        // refocusing should not leave an otherwise valid row without a hit target.
        let live =
            self.calendar.is_none() && !self.presets_open && self.reveal_revision().is_some();
        let Some(batch) = &mut self.result else {
            return Vec::new();
        };
        batch.viewport = window.viewport_size();
        batch.painted = Rc::new(RefCell::new(PaintedRows {
            rows: vec![None; batch.handles.len()],
            epoch: 0,
        }));
        let palette = crate::workspace_palette::get(cx);
        let revision = batch.revision;
        (0..batch.handles.len())
            .filter_map(|index| {
                let (name, parent) = batch.label(index)?;
                let handle = &batch.handles[index];
                let painted = batch.painted.clone();
                Some(
                    div()
                        .id(("search-hit", index))
                        .w_full()
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(live, |row| {
                            row.relative()
                                .role(gpui::Role::Button)
                                .aria_label(format!("Show {name} in folder, {parent}"))
                                .aria_keyshortcuts("Enter")
                                .track_focus(handle)
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(palette.file_hover)))
                                .focus_visible(|style| style.bg(rgb(palette.file_hover)))
                                .when(
                                    handle.is_focused(window) && window.is_window_active(),
                                    |row| {
                                        row.child(
                                            div()
                                                .absolute()
                                                .left(px(2.))
                                                .top(px(8.))
                                                .h(px(14.))
                                                .w(px(2.))
                                                .rounded_full()
                                                .bg(rgb(palette.accent)),
                                        )
                                    },
                                )
                                .child(
                                    canvas(
                                        move |bounds, window, _| {
                                            let clip =
                                                bounds.intersect(&window.content_mask().bounds);
                                            let visible = clip.size.width >= px(24.)
                                                && bounds.size.height > px(0.)
                                                && clip.size.height == bounds.size.height;
                                            painted
                                                .borrow_mut()
                                                .note(index, visible.then_some(clip));
                                        },
                                        |_, (), _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        if !event.is_keyboard() {
                                            this.reveal_result(revision, index, window, cx);
                                        }
                                    },
                                ))
                        })
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(palette.ink))
                                .child(name.to_owned()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child(parent),
                        ),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fresh_plain_enter_can_arm_a_search_hit() {
        assert_eq!(row_key("enter", false, false), Some(RowKey::Press));
        assert_eq!(row_key("enter", false, true), Some(RowKey::Ignore));
        assert_eq!(row_key("enter", true, false), None);
        for held in [false, true] {
            assert_eq!(row_key("space", false, held), Some(RowKey::Ignore));
            assert_eq!(row_key("up", false, held), Some(RowKey::MoveUp));
            assert_eq!(row_key("down", false, held), Some(RowKey::MoveDown));
            for other in ["tab", "escape", "a", "left", "f4"] {
                assert_eq!(row_key(other, false, held), None);
            }
        }
    }
    #[test]
    fn reveal_payload_is_bound_to_the_exact_ordinal_in_the_original_payload() {
        use wanderer_gpui::search::{SearchHit, SearchResult};
        let hit = |parent: &str, name: &str, directory| SearchHit {
            name: name.into(),
            parent: parent.into(),
            path: format!("{parent}/{name}"),
            directory,
        };
        let result = ViewResult::Scoped(SearchResult {
            hits: vec![
                hit("/synthetic/First", "Match.txt", false),
                hit("/synthetic/Second", "Match.txt", false),
                hit("/synthetic/Second", ".Match.txt", false),
                hit("/synthetic/Second", "Matching directory", true),
            ],
            incomplete: false,
        });
        assert!(
            matches!(result.reveal(1), Some(Ok(SearchViewEvent::ShowInFolder {
            parent, path, directory: false,
        })) if parent == "/synthetic/Second" && path == "/synthetic/Second/Match.txt")
        );
        assert!(matches!(result.reveal(2), Some(Err(_))));
        assert!(matches!(
            result.reveal(3),
            Some(Ok(SearchViewEvent::ShowInFolder {
                directory: true,
                ..
            }))
        ));
        assert!(result.reveal(4).is_none());
    }

    #[test]
    fn repaint_of_same_bounds_is_stable_but_scroll_away_and_back_revokes() {
        let mut paint = PaintedRows {
            rows: vec![None],
            epoch: 0,
        };
        let bounds = Bounds::new(gpui::point(px(8.), px(16.)), gpui::size(px(200.), px(40.)));
        paint.note(0, Some(bounds));
        let press = paint.epoch;
        paint.note(0, Some(bounds));
        assert_eq!(paint.epoch, press);
        paint.note(0, None);
        paint.note(0, Some(bounds));
        assert_eq!(paint.rows[0], Some(bounds));
        assert_ne!(paint.epoch, press);
    }
}
