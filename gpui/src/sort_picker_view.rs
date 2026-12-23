//! Native pane-local sort picker; changing the cursor never commits a sort.
use super::*;
use wanderer_gpui::panes::EditPathOrigin;

const WIDTH: f32 = 116.;
const GAP: f32 = 4.;
const MENU_HEIGHT: f32 = Sort::ALL.len() as f32 * 30. + 10.;
const MARGIN: f32 = 8.;
const REVEAL_SECONDS: f32 = 0.11;

fn opens_above(top: f32, bottom: f32, viewport: f32, extra: f32) -> bool {
    let below = viewport - MARGIN - bottom;
    below < MENU_HEIGHT + extra + GAP && top - MARGIN > below
}

fn reveal(progress: f32, reduced_motion: bool) -> (f32, f32) {
    let t = if reduced_motion {
        1.
    } else {
        progress.clamp(0., 1.)
    };
    (GAP * t, 0.72 + 0.28 * t)
}

pub(super) struct SortPicker {
    origin: EditPathOrigin,
    sort: Sort,
    descending: bool,
    cursor: Option<Sort>,
    started: Instant,
    above: bool,
    #[cfg(target_os = "linux")]
    pub(super) measured: Option<measured_sort_view::Candidate>,
    #[cfg(target_os = "linux")]
    measurement_cursor: bool,
}

#[cfg(target_os = "linux")]
impl SortPicker {
    pub(super) fn highlighted_measurement(&self) -> Option<&measured_sort_view::Candidate> {
        self.measured.as_ref().filter(|_| self.measurement_cursor)
    }
}

impl Browser {
    fn sort_picker_current(&self, picker: &SortPicker) -> bool {
        if !self.state.is_edit_path_current(&picker.origin)
            || self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.type_picker.is_some()
        {
            return false;
        }
        let view = self.state.active().tab().view;
        view.sort == picker.sort && view.descending == picker.descending
    }

    pub(super) fn sync_sort_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.sort_menu.as_ref() {
            if !self.sort_picker_current(picker) || !self.focus.is_focused(window) {
                self.sort_menu = None;
                cx.notify();
            } else if !self.reduce_motion(cx)
                && picker.started.elapsed().as_secs_f32() < REVEAL_SECONDS
            {
                window.request_animation_frame();
            }
        }
    }

    fn toggle_sort_picker(
        &mut self,
        pane: PaneId,
        bounds: Option<Bounds<gpui::Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_modal_open() || self.row_menu.is_some() {
            return;
        }
        if self
            .sort_menu
            .as_ref()
            .is_some_and(|picker| picker.origin.key().0 == pane)
        {
            self.sort_menu = None;
            cx.notify();
            return;
        }
        if !self.state.activate(pane) {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let view = self.state.active().tab().view;
        self.type_picker = None;
        self.focus.focus(window, cx);
        let extra_height = 0.;
        #[cfg(target_os = "linux")]
        let measured = self.propose_measured_sort(window, cx);
        #[cfg(target_os = "linux")]
        let extra_height = if measured.is_some() {
            30.
        } else {
            extra_height
        };
        self.sort_menu = Some(SortPicker {
            origin,
            sort: view.sort,
            descending: view.descending,
            cursor: None,
            #[cfg(target_os = "linux")]
            measured,
            #[cfg(target_os = "linux")]
            measurement_cursor: false,
            started: Instant::now(),
            above: bounds.is_some_and(|b| {
                opens_above(
                    f32::from(b.top()),
                    f32::from(b.bottom()),
                    f32::from(window.viewport_size().height),
                    extra_height,
                )
            }),
        });
        cx.notify();
    }

    pub(super) fn move_sort_cursor(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(picker) = self.sort_menu.as_mut() else {
            return false;
        };
        let sort = picker.cursor.unwrap_or(picker.sort);
        let index = Sort::ALL.iter().position(|&key| key == sort).unwrap_or(0);
        let count = Sort::ALL.len();
        #[cfg(target_os = "linux")]
        let (index, count) = (
            if picker.measurement_cursor {
                count
            } else {
                index
            },
            count + usize::from(picker.measured.is_some()),
        );
        let next = (index as isize + delta).rem_euclid(count as isize) as usize;
        #[cfg(target_os = "linux")]
        {
            picker.measurement_cursor = next == Sort::ALL.len();
        }
        // Ordinary rows keep the existing Sort cursor. The separate row
        // uses its own command guidance and never supplies an ordinary sort.
        picker.cursor = Sort::ALL.get(next).copied();
        cx.notify();
        true
    }

    pub(super) fn commit_sort_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(picker) = self.sort_menu.as_ref() else {
            return false;
        };
        #[cfg(target_os = "linux")]
        if picker.highlighted_measurement().is_some() {
            // Its visible M-then-A guidance stays in the menu. Do not apply a
            // measured order, toggle ordinary Size, or fall through to Open.
            return true;
        }
        self.commit_sort_picker(picker.cursor.unwrap_or(picker.sort), window, cx);
        true
    }

    fn commit_sort_picker(&mut self, sort: Sort, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.sort_menu.take() else {
            return;
        };
        if self.sort_picker_current(&picker) {
            self.change_view(picker.origin.key().0, window, cx, |view| view.sort_by(sort));
        }
        cx.notify();
    }

    pub(super) fn sort_picker(
        &self,
        pane: PaneId,
        view: FolderView,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = workspace_palette::get(cx);
        let opened = self
            .sort_menu
            .as_ref()
            .filter(|picker| picker.origin.key().0 == pane);
        let trigger = Rc::new(Cell::new(None::<Bounds<gpui::Pixels>>));
        let measured = Rc::clone(&trigger);
        let click_bounds = Rc::clone(&trigger);
        let direction = if view.descending { "↓" } else { "↑" };
        div()
            .id("sort-picker")
            .relative()
            .w(px(WIDTH))
            .flex_shrink_0()
            .child(
                button(
                    cx,
                    "sort-trigger",
                    format!("Sort {} {direction}", view.sort.label()),
                )
                .w_full()
                .role(gpui::Role::Button)
                .aria_label(format!(
                    "Sort by {}, {}",
                    view.sort.label(),
                    if view.descending {
                        "descending"
                    } else {
                        "ascending"
                    }
                ))
                .aria_expanded(opened.is_some())
                .when(opened.is_some(), |row| row.bg(rgb(palette.accent_soft)))
                .when(enabled, |button| {
                    self.file_toolbar_tool(
                        pane,
                        Tool::Sort,
                        button.on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_sort_picker(pane, click_bounds.get(), window, cx);
                        })),
                        cx,
                    )
                })
                .when(!enabled, |button| {
                    button
                        .text_color(rgb(palette.muted))
                        .cursor(gpui::CursorStyle::Arrow)
                }),
            )
            .child(
                canvas(
                    move |bounds, _, _| measured.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when_some(opened, |root, picker| {
                let (gap, alpha) = reveal(
                    picker.started.elapsed().as_secs_f32() / REVEAL_SECONDS,
                    self.reduce_motion(cx),
                );
                let (anchor, offset) = if picker.above {
                    (Anchor::BottomRight, -gap)
                } else {
                    (Anchor::TopRight, 30. + gap)
                };
                let menu_width = 142.;
                #[cfg(target_os = "linux")]
                let menu_width = if picker.measured.is_some() {
                    258.
                } else {
                    menu_width
                };
                root.child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .position(point(px(WIDTH), px(offset)))
                            .anchor(anchor)
                            .snap_to_window_with_margin(px(MARGIN))
                            .child(
                                div()
                                    .id("sort-menu")
                                    .role(gpui::Role::Menu)
                                    .aria_label("Sort files")
                                    .occlude()
                                    .flex()
                                    .flex_col()
                                    .w(px(menu_width))
                                    .p_1()
                                    .rounded(px(9.))
                                    .border_1()
                                    .border_color(rgb(palette.control_border))
                                    .bg(rgb(title_toolbar::mix_srgb(
                                        palette.control,
                                        palette.canvas,
                                        36,
                                    )))
                                    .shadow_lg()
                                    .opacity(alpha)
                                    .on_mouse_down_out(cx.listener(
                                        move |this, event: &gpui::MouseDownEvent, _, cx| {
                                            if !trigger.get().is_some_and(|bounds| {
                                                bounds.contains(&event.position)
                                            }) {
                                                this.sort_menu = None;
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .children(Sort::ALL.into_iter().map(|sort| {
                                        let committed = sort == view.sort;
                                        button(cx, ("sort-option", sort as usize), sort.label())
                                            .role(gpui::Role::MenuItem)
                                            .aria_selected(committed)
                                            .justify_between()
                                            .border_l_2()
                                            .border_color(if committed {
                                                rgb(palette.focus).into()
                                            } else {
                                                rgba(0)
                                            })
                                            .when(picker.cursor == Some(sort), |row| {
                                                row.bg(rgb(palette.control_hover))
                                            })
                                            .when(committed, |row| {
                                                row.text_color(rgb(palette.accent_ink))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                            })
                                            .when(committed, |row| row.child(direction))
                                            .on_mouse_move(cx.listener(|this, _, _, cx| {
                                                if let Some(menu) = this.sort_menu.as_mut() {
                                                    let changed = menu.cursor.take().is_some();
                                                    #[cfg(target_os = "linux")]
                                                    let changed = std::mem::take(
                                                        &mut menu.measurement_cursor,
                                                    ) || changed;
                                                    if changed {
                                                        cx.notify();
                                                    }
                                                }
                                            }))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.commit_sort_picker(sort, window, cx);
                                            }))
                                    }))
                                    .children({
                                        #[cfg(target_os = "linux")]
                                        {
                                            picker.measured.as_ref().map(|candidate| {
                                                let down = candidate.id.clone();
                                                let up = candidate.id.clone();
                                                button(
                                                    cx,
                                                    "measured-sort-option",
                                                    candidate.label(),
                                                )
                                                .role(gpui::Role::MenuItem)
                                                .aria_label("Use measured folder sizes")
                                                .aria_description(candidate.explanation())
                                                .aria_selected(picker.measurement_cursor)
                                                .when(picker.measurement_cursor, |row| {
                                                    row.bg(rgb(palette.control_hover))
                                                        .aria_active_descendant()
                                                })
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    cx.listener(move |this, event, _, _| {
                                                        this.measured_mouse_down(&down, event);
                                                    }),
                                                )
                                                .on_mouse_up(
                                                    gpui::MouseButton::Left,
                                                    cx.listener(move |this, event, window, cx| {
                                                        this.measured_mouse_up(
                                                            &up, event, window, cx,
                                                        );
                                                    }),
                                                )
                                            })
                                        }
                                        #[cfg(not(target_os = "linux"))]
                                        {
                                            None::<Stateful<Div>>
                                        }
                                    }),
                            ),
                    )
                    .priority(1),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_uses_available_room() {
        assert!(!opens_above(100., 130., 780., 0.));
        assert!(opens_above(640., 670., 780., 0.));
        assert!(!opens_above(12., 42., 100., 0.));
    }

    #[test]
    fn reduce_motion_jumps_to_final_position_and_opacity() {
        assert_eq!(reveal(0., true), (GAP, 1.));
        assert_eq!(reveal(0., false), (0., 0.72));
        assert_eq!(reveal(0.5, false).0, GAP / 2.);
        assert_eq!(reveal(2., false), (GAP, 1.));
    }
}
