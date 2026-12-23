//! Pane-local List/Grid presentation. Layout and focus remain owned by the
//! existing workspace/view change handler, not by the animation.
use super::*;
use gpui::{Role, Toggled};
use wanderer_gpui::{shortcut_keys::ShortcutAction, theme_palette::Palette};

mod hover_tip;

// Reuse the same mouse-only lifecycle for an icon-only Browse control. No
// stock tooltip (which reserves touch long press), input or layout changes.
pub(super) fn passive_toolbar_hint(
    button: Stateful<Div>,
    origin: wanderer_gpui::panes::ActiveFolderOrigin,
    label: &'static str,
    cx: &Context<Browser>,
) -> Stateful<Div> {
    hover_tip::decorate(
        button,
        cx.entity().downgrade(),
        hover_tip::Scope::Folder(origin),
        label.into(),
        workspace_palette::get(cx),
    )
}

// Archive controls and other workspace overlays never join the preview
// focus scope. This carries labels only, not a path or a preview request.
#[cfg(target_os = "linux")]
pub(super) fn passive_preview_neighbor_hint(
    control: Stateful<Div>,
    preview: u64,
    focus: &gpui::FocusHandle,
    title: &'static str,
    chord: &'static str,
    cx: &Context<Browser>,
) -> Stateful<Div> {
    hover_tip::decorate(
        control.relative(),
        cx.entity().downgrade(),
        hover_tip::Scope::PreviewNeighbor {
            id: preview,
            focus: focus.clone(),
        },
        hover_tip::caption(title, Some(chord)),
        workspace_palette::get(cx),
    )
}

// The location caption is supplied only by the existing Details fact from
// its committed checked listing. This does not select, resolve or open a path.
pub(super) fn passive_details_location_hint(
    value: Stateful<Div>,
    origin: wanderer_gpui::panes::OrdinarySelectionOrigin,
    path: String,
    cx: &Context<Browser>,
) -> Stateful<Div> {
    hover_tip::decorate(
        value.relative(),
        cx.entity().downgrade(),
        hover_tip::Scope::Details(origin),
        path.into(),
        workspace_palette::get(cx),
    )
}

// A tab's hint is only a label of a committed, already held folder. An
// unopened restore target is not a source and must not be probed on hover.
#[cfg(target_os = "linux")]
pub(super) fn passive_tab_location_hint(
    value: Stateful<Div>,
    workspace: u64,
    tab: wanderer_gpui::workspace::TabId,
    location: &Arc<wanderer_gpui::navigation::Location>,
    cx: &Context<Browser>,
) -> Stateful<Div> {
    hover_tip::decorate(
        value.relative(),
        cx.entity().downgrade(),
        hover_tip::Scope::CommittedTab(hover_tip::TabSource {
            workspace,
            id: tab,
            location: Arc::downgrade(location),
        }),
        location.display_path.clone().into(),
        workspace_palette::get(cx),
    )
}

const DURATION: Duration = Duration::from_millis(215);
// The 1.5 pane uses compact icon segments while retaining named controls.
const CELL: f32 = 29.;
const GAP: f32 = 2.;
const INSET: f32 = 2.;
const HEIGHT: f32 = 27.;
const WIDTH: f32 = CELL * 2. + GAP + INSET * 2. + 2.;
const LIST_GLYPH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 5h13M8 12h13M8 19h13"/><path d="M3 5h.01M3 12h.01M3 19h.01" stroke-width="3"/></svg>"#;
const GRID_GLYPH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/></svg>"#;

fn offset_factor(layout: Layout) -> f32 {
    match layout {
        Layout::List => 0.,
        Layout::Grid => 1.,
    }
}

type Owner = (PaneId, u64);

#[derive(Clone, Copy)]
struct Slide {
    owner: Owner,
    from: f32,
    to: Layout,
    began: Instant,
}

#[derive(Default)]
pub(super) struct Motion(Option<Slide>);

impl Motion {
    pub(super) fn start(
        &mut self,
        owner: Owner,
        from: Layout,
        to: Layout,
        now: Instant,
        reduced: bool,
    ) {
        if from == to {
            return;
        }
        if reduced {
            self.0 = None;
            return;
        }
        let (from, _) = self.sample(owner, from, now, false);
        self.0 = Some(Slide {
            owner,
            from,
            to,
            began: now,
        });
    }

    pub(super) fn sample(
        &mut self,
        owner: Owner,
        layout: Layout,
        now: Instant,
        reduced: bool,
    ) -> (f32, bool) {
        let end = offset_factor(layout);
        if let Some(slide) = self
            .0
            .filter(|s| !reduced && s.owner == owner && s.to == layout)
        {
            let elapsed = now.saturating_duration_since(slide.began);
            if elapsed < DURATION {
                let progress = elapsed.as_secs_f32() / DURATION.as_secs_f32();
                let ease = 1. - (1. - progress).powi(3);
                return (slide.from + (end - slide.from) * ease, true);
            }
        }
        // Never carry a stale animation through a tab replacement, pane
        // lifetime change, final frame or runtime reduced-motion switch.
        self.0 = None;
        (end, false)
    }
}

impl Browser {
    pub(super) fn view_switch(
        &self,
        pane: PaneId,
        active: Layout,
        position: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let hover_owner = (!self.file_keyboard_blocked() && pane == self.state.active_id())
            .then(|| self.state.active_folder_origin())
            .flatten();
        div()
            .id("files-layout-switch")
            .role(Role::Group)
            .aria_label("View mode")
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .overflow_hidden()
            .gap(px(GAP))
            .w(px(WIDTH))
            .h(px(HEIGHT + INSET * 2. + 2.))
            .p(px(INSET))
            .rounded_lg()
            .border_1()
            .border_color(rgb(palette.control_border))
            .bg(rgb(palette.control))
            .child(
                div()
                    .absolute()
                    .left(px(INSET + (CELL + GAP) * position))
                    .top(px(INSET))
                    .w(px(CELL))
                    .h(px(HEIGHT))
                    .rounded_md()
                    .bg(rgb(palette.accent_soft)),
            )
            .children(
                [
                    (Layout::List, Tool::List, "List"),
                    (Layout::Grid, Tool::Grid, "Grid"),
                ]
                .into_iter()
                .map(|(layout, tool, label)| {
                    let selected = active == layout;
                    let title = match layout {
                        Layout::List => "List view",
                        Layout::Grid => "Grid view",
                    };
                    let segment = div()
                        .id(label)
                        .role(Role::Button)
                        .aria_label(title)
                        .aria_toggled(if selected {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                        .aria_selected(selected)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .h(px(HEIGHT))
                        .w(px(CELL))
                        .border_1()
                        .border_color(rgba(0))
                        .rounded_md()
                        .cursor_pointer()
                        .when(!selected, |segment| {
                            segment.hover(|style| style.bg(rgb(palette.control_hover)))
                        })
                        .child(
                            gpui::svg()
                                .data(if layout == Layout::List {
                                    LIST_GLYPH
                                } else {
                                    GRID_GLYPH
                                })
                                .size(px(18.))
                                .text_color(rgb(if selected {
                                    palette.accent_ink
                                } else {
                                    palette.muted
                                })),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.change_view(pane, window, cx, |view| view.layout = layout);
                        }));
                    let segment = segment.when_some(hover_owner.clone(), |segment, folder| {
                        let action = match layout {
                            Layout::List => ShortcutAction::List,
                            Layout::Grid => ShortcutAction::Grid,
                        };
                        let chord = self.settings.shortcuts.active_chord_label(action);
                        let caption = hover_tip::caption(title, chord.as_deref());
                        hover_tip::decorate(
                            segment,
                            cx.entity().downgrade(),
                            hover_tip::Scope::Folder(folder),
                            caption,
                            palette,
                        )
                    });
                    self.file_toolbar_tool(pane, tool, segment, cx)
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_endpoints_no_idle_frames_and_continuous_reversal() {
        let mut motion = Motion::default();
        let t = Instant::now();
        let owner = (PaneId::Primary, 1);
        motion.start(owner, Layout::List, Layout::Grid, t, false);
        assert_eq!(motion.sample(owner, Layout::Grid, t, false), (0., true));
        let mid = t + DURATION / 2;
        let (x, moving) = motion.sample(owner, Layout::Grid, mid, false);
        assert!(moving && x > 0.8 && x < 0.95);
        motion.start(owner, Layout::Grid, Layout::List, mid, false);
        assert_eq!(motion.sample(owner, Layout::List, mid, false), (x, true));
        let (reverse, _) = motion.sample(owner, Layout::List, mid + DURATION / 2, false);
        assert!(reverse > 0. && reverse < x);
        let end = mid + DURATION;
        assert_eq!(motion.sample(owner, Layout::List, end, false), (0., false));
        assert_eq!(
            motion.sample(owner, Layout::List, end + DURATION, false),
            (0., false)
        );
        assert!(motion.0.is_none());
    }

    #[test]
    fn reduced_motion_and_real_view_state_win_over_old_motion() {
        let mut motion = Motion::default();
        let now = Instant::now();
        let owner = (PaneId::Primary, 1);
        motion.start(owner, Layout::List, Layout::Grid, now, true);
        assert_eq!(motion.sample(owner, Layout::Grid, now, false), (1., false));
        motion.start(owner, Layout::Grid, Layout::List, now, false);
        assert_eq!(motion.sample(owner, Layout::List, now, true), (0., false));
        assert_eq!(motion.sample(owner, Layout::List, now, false), (0., false));
        motion.start(owner, Layout::List, Layout::Grid, now, false);
        assert_eq!(motion.sample(owner, Layout::List, now, false), (0., false));
    }

    #[test]
    fn pane_and_tab_lifetimes_do_not_carry_or_share_an_indicator() {
        let mut motions = [Motion::default(), Motion::default()];
        let now = Instant::now();
        let a = (PaneId::Primary, 2);
        let b = (PaneId::Split(7), 2);
        motions[0].start(a, Layout::Grid, Layout::List, now, false);
        motions[1].start(b, Layout::List, Layout::Grid, now, false);
        assert_eq!(motions[0].sample(a, Layout::List, now, false), (1., true));
        assert_eq!(motions[1].sample(b, Layout::Grid, now, false), (0., true));
        assert_eq!(
            motions[0].sample((a.0, 3), Layout::List, now, false),
            (0., false)
        );
        assert_eq!(
            motions[1].sample((PaneId::Split(8), 2), Layout::Grid, now, false),
            (1., false)
        );
        assert_eq!(motions[0].sample(a, Layout::List, now, false), (0., false));
        assert_eq!(motions[1].sample(b, Layout::Grid, now, false), (1., false));
    }
}
