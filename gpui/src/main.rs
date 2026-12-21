#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::{
    App, Bounds, Context, Div, FocusHandle, KeyBinding, Render, ScrollStrategy, SharedString,
    Stateful, TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions,
    actions, div, prelude::*, px, rgb, size, uniform_list,
};
use std::{collections::HashMap, ops::Range, path::PathBuf};
use wanderer_gpui::{
    navigation::{self, Kind, Row},
    panes::{PaneId, Panes},
    workspace::Intent,
};

const FRAME: u32 = 0x050506;
const TOOLBAR: u32 = 0x101114;
const SIDE: u32 = 0x121316;
const CANVAS: u32 = 0x0a0a0c;
const DETAILS: u32 = 0x141519;
const LINE: u32 = 0x343740;
const INK: u32 = 0xf0f1f4;
const MUTED: u32 = 0xb5b8c4;
const HOVER: u32 = 0x1a1d23;
const SELECTED: u32 = 0x26334a;
const ACCENT: u32 = 0x9ab8ee;

actions!(
    workspace,
    [
        NewTab,
        CloseTab,
        Back,
        Forward,
        Up,
        Refresh,
        OpenFolder,
        SelectUp,
        SelectDown,
        ToggleSplit,
        SwitchPane
    ]
);

struct Browser {
    home: Option<PathBuf>,
    home_error: Option<String>,
    focus: FocusHandle,
    state: Panes,
    scroll: HashMap<(PaneId, u64), UniformListScrollHandle>,
}

impl Browser {
    fn new(window: &mut Window, start: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (home, home_error) = match navigation::home_path() {
            Ok(path) => (Some(path), None),
            Err(error) => (None, Some(error)),
        };
        let mut browser = Self {
            home,
            home_error,
            focus,
            state: Panes::new(),
            scroll: HashMap::new(),
        };
        if let Some(path) = start {
            if path.is_absolute() {
                browser.go(path, Intent::Open, cx);
            } else {
                browser.state.active_mut().tab_mut().error =
                    Some("Use an absolute startup folder path".into());
            }
        } else {
            browser.home(cx);
        }
        browser
    }

    fn go(&mut self, path: PathBuf, intent: Intent, cx: &mut Context<Self>) {
        self.go_in(self.state.active_id(), path, intent, cx);
    }

    fn go_in(&mut self, pane: PaneId, path: PathBuf, intent: Intent, cx: &mut Context<Self>) {
        let Some(home) = self.home.clone() else {
            return;
        };
        let Some(request) = self.state.begin(pane, path.clone(), intent) else {
            return;
        };
        let background = cx
            .background_executor()
            .spawn(async move { navigation::read_location(&home, &path) });
        cx.spawn(async move |this, cx| {
            let response = background.await;
            let _ = this.update(cx, |browser, cx| {
                let reset = response.is_ok() && request.ticket.intent() != Intent::Refresh;
                let key = (request.pane, request.ticket.tab);
                if browser.state.finish(request, response) {
                    if reset {
                        browser.scroll.remove(&key);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn home(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.home.clone() {
            self.go(path, Intent::Open, cx);
        }
    }
    fn new_tab(&mut self, cx: &mut Context<Self>) {
        self.state.activate(PaneId::Primary);
        self.state.primary_mut().open_tab();
        self.home(cx);
        cx.notify();
    }
    fn toggle_split(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.state.close_split() {
            self.scroll.retain(|(owner, _), _| *owner != pane);
        } else {
            let pane = self.state.open_split();
            if self
                .state
                .get(pane)
                .is_some_and(|workspace| workspace.tab().location.is_none())
            {
                if let Some(path) = self.home.clone() {
                    self.go_in(pane, path, Intent::Open, cx);
                }
            }
        }
        cx.notify();
    }

    fn switch_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(other) = self.state.other_id() {
            let target = if self.state.active_id() == PaneId::Primary {
                other
            } else {
                PaneId::Primary
            };
            self.state.activate(target);
            cx.notify();
        }
    }

    fn move_in_history(&mut self, intent: Intent, cx: &mut Context<Self>) {
        self.move_in_pane(self.state.active_id(), intent, cx);
    }

    fn move_in_pane(&mut self, pane: PaneId, intent: Intent, cx: &mut Context<Self>) {
        if !self.state.activate(pane) {
            return;
        }
        let tab = self.state.active().tab();
        let path = match intent {
            Intent::Back => tab.back(),
            Intent::Forward => tab.forward(),
            Intent::Open => tab
                .location
                .as_ref()
                .and_then(|folder| folder.parent.clone()),
            Intent::Refresh => tab
                .location
                .as_ref()
                .map(|folder| folder.path.clone())
                .or_else(|| self.home.clone()),
        };
        if let Some(path) = path {
            self.go_in(pane, path, intent, cx);
        } else {
            cx.notify();
        }
    }
    fn open_selection(&mut self, cx: &mut Context<Self>) {
        let tab = self.state.active().tab();
        let target =
            tab.location
                .as_ref()
                .and_then(|folder| {
                    folder.rows.iter().find(|row| {
                        row.kind == Kind::Folder && tab.chosen.as_ref() == Some(&row.path)
                    })
                })
                .map(|row| row.path.clone());
        if let Some(path) = target {
            self.go(path, Intent::Open, cx);
        }
    }

    fn select_row(&mut self, down: bool, cx: &mut Context<Self>) {
        let pane = self.state.active_id();
        let tab = self.state.active_mut().tab_mut();
        let Some(folder) = &tab.location else {
            return;
        };
        if folder.rows.is_empty() {
            return;
        }
        let current = folder
            .rows
            .iter()
            .position(|row| tab.chosen.as_ref() == Some(&row.path));
        let index = match (current, down) {
            (Some(at), true) => (at + 1).min(folder.rows.len() - 1),
            (Some(at), false) => at.saturating_sub(1),
            (None, true) => 0,
            (None, false) => folder.rows.len() - 1,
        };
        tab.chosen = Some(folder.rows[index].path.clone());
        self.scroll
            .entry((pane, tab.id))
            .or_default()
            .scroll_to_item(
                index,
                if down {
                    ScrollStrategy::Bottom
                } else {
                    ScrollStrategy::Top
                },
            );
        cx.notify();
    }

    fn close(&mut self, id: u64, cx: &mut Context<Self>) {
        self.state.primary_mut().close_tab(id);
        if !self.state.primary().tabs.iter().any(|tab| tab.id == id) {
            self.scroll.remove(&(PaneId::Primary, id));
        }
        cx.notify();
    }

    fn row(&self, pane: PaneId, row: &Row, index: usize, cx: &Context<Self>) -> Stateful<Div> {
        let selected = self
            .state
            .get(pane)
            .is_some_and(|workspace| workspace.tab().chosen.as_ref() == Some(&row.path));
        let path = row.path.clone();
        let is_folder = row.kind == Kind::Folder;
        div()
            .id(("file-row", index))
            .w_full()
            .h(px(36.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .rounded_md()
            .hover(|style| style.bg(rgb(HOVER)))
            .when(selected, |style| {
                style
                    .bg(rgb(SELECTED))
                    .border_l_2()
                    .border_color(rgb(ACCENT))
            })
            .child(
                div()
                    .w(px(22.))
                    .text_color(rgb(if is_folder { ACCENT } else { MUTED }))
                    .child(match row.kind {
                        Kind::Folder => "▸",
                        Kind::Link => "↗",
                        Kind::File => "▫",
                    }),
            )
            .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
            .child(
                div()
                    .w(px(100.))
                    .flex_shrink_0()
                    .text_right()
                    .text_color(rgb(MUTED))
                    .child(file_size(row.size)),
            )
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if !this.state.activate(pane) {
                        return;
                    }
                    this.focus.focus(window, cx);
                    let tab = this.state.active_mut().tab_mut();
                    if !tab
                        .location
                        .as_ref()
                        .is_some_and(|folder| folder.rows.iter().any(|row| row.path == path))
                    {
                        cx.notify();
                        return;
                    }
                    tab.chosen = Some(path.clone());
                    if is_folder && event.click_count() > 1 {
                        this.go(path.clone(), Intent::Open, cx);
                    } else {
                        cx.notify();
                    }
                }),
            )
    }
}

fn button(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(HOVER)))
        .child(label.into())
}

fn panel(color: u32) -> Div {
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .bg(rgb(color))
        .border_1()
        .border_color(rgb(LINE))
        .rounded_xl()
}

fn file_size(size: Option<u64>) -> String {
    match size {
        None => "—".into(),
        Some(bytes) if bytes < 1024 => format!("{bytes} B"),
        Some(bytes) if bytes < 1024 * 1024 => format!("{:.1} KB", bytes as f64 / 1024.),
        Some(bytes) => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

impl Browser {
    fn files(&mut self, pane: PaneId, cx: &mut Context<Self>) -> Stateful<Div> {
        let tab = self.state.get(pane).expect("rendered pane exists").tab();
        let active_tab = tab.id;
        let current = tab.location.clone();
        let count = current.as_ref().map_or(0, |folder| folder.rows.len());
        let status = tab
            .error
            .clone()
            .or_else(|| self.home_error.clone())
            .unwrap_or_else(|| {
                if current.is_none() && tab.pending {
                    "Opening folder…".into()
                } else {
                    format!("{count} items")
                }
            });
        let scroll = self.scroll.entry((pane, active_tab)).or_default().clone();
        let selected = self.state.active_id() == pane;
        let split = self.state.other_id().is_some();
        let file_location = current.clone();
        let label = current
            .as_ref()
            .map_or("Home", |folder| folder.name.as_str())
            .to_owned();
        let id = match pane {
            PaneId::Primary => ("primary-pane", 0),
            PaneId::Split(lifetime) => ("right-pane", lifetime),
        };

        panel(CANVAS)
            .id(id)
            .flex_1()
            .flex_basis(px(0.))
            .when(split && selected, |p| p.border_color(rgb(ACCENT)))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if this.state.activate(pane) {
                        this.focus.focus(window, cx);
                        cx.notify();
                    }
                }),
            )
            .when(split, |p| {
                p.child(
                    div()
                        .h(px(36.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .bg(rgb(TOOLBAR))
                        .child(button("pane-back", "←").on_click(cx.listener(
                            move |this, _, _, cx| this.move_in_pane(pane, Intent::Back, cx),
                        )))
                        .child(button("pane-forward", "→").on_click(cx.listener(
                            move |this, _, _, cx| this.move_in_pane(pane, Intent::Forward, cx),
                        )))
                        .child(button("pane-up", "↑").on_click(cx.listener(
                            move |this, _, _, cx| this.move_in_pane(pane, Intent::Open, cx),
                        )))
                        .child(div().flex_1().min_w_0().truncate().px_1().child(label))
                        .when(pane != PaneId::Primary, |header| {
                            header.child(
                                button("close-right-pane", "×")
                                    .on_click(cx.listener(|this, _, _, cx| this.toggle_split(cx))),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .h(px(33.))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .text_color(rgb(MUTED))
                    .child("Name")
                    .child("Size"),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .when(count != 0, |view| {
                        view.child(
                            uniform_list(
                                ("files", active_tab as usize),
                                count,
                                cx.processor(move |this, range: Range<usize>, _, cx| {
                                    let Some(folder) = &file_location else {
                                        return Vec::new();
                                    };
                                    range
                                        .filter_map(|index| {
                                            folder
                                                .rows
                                                .get(index)
                                                .map(|row| this.row(pane, row, index, cx))
                                        })
                                        .collect()
                                }),
                            )
                            .size_full()
                            .track_scroll(&scroll),
                        )
                    })
                    .when(count == 0 && current.is_some(), |view| {
                        view.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(MUTED))
                                .child("This folder is empty"),
                        )
                    }),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .h(px(30.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(status),
            )
    }
}

impl Render for Browser {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let left = self.files(PaneId::Primary, cx);
        let right = self.state.other_id().map(|pane| self.files(pane, cx));
        let active = self.state.primary().active;
        let tab = self.state.active().tab();
        let current = tab.location.clone();
        let chosen = current.as_ref().and_then(|folder| {
            folder
                .rows
                .iter()
                .find(|row| tab.chosen.as_ref() == Some(&row.path))
        });
        let tabs =
            self.state
                .primary()
                .tabs
                .iter()
                .map(|tab| {
                    let id = tab.id;
                    let label = tab
                        .location
                        .as_ref()
                        .map_or("Home", |folder| folder.name.as_str())
                        .to_owned();
                    div()
                        .flex()
                        .items_center()
                        .w(px(160.))
                        .h_full()
                        .rounded_t_md()
                        .when(id == active, |style| {
                            style.bg(rgb(CANVAS)).border_t_2().border_color(rgb(ACCENT))
                        })
                        .child(
                            button(("tab", id as usize), label)
                                .flex_1()
                                .justify_start()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.activate(PaneId::Primary);
                                    this.state.primary_mut().activate(id);
                                    cx.notify();
                                })),
                        )
                        .when(self.state.primary().tabs.len() > 1, |style| {
                            style.child(button(("close-tab", id as usize), "×").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.close(id, cx);
                                }),
                            ))
                        })
                })
                .collect::<Vec<_>>();
        let crumbs = current
            .iter()
            .flat_map(|folder| folder.crumbs.iter())
            .enumerate()
            .map(|(index, (label, path))| {
                let path = path.clone();
                button(("crumb", index), label.clone()).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.go(path.clone(), Intent::Open, cx);
                    },
                ))
            })
            .collect::<Vec<_>>();
        let split_label = if right.is_some() {
            "Close split"
        } else {
            "Split"
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(FRAME))
            .text_sm()
            .text_color(rgb(INK))
            .key_context("Wanderer")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NewTab, _, cx| this.new_tab(cx)))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                this.close(this.state.primary().active, cx);
            }))
            .on_action(cx.listener(|this, _: &Back, _, cx| this.move_in_history(Intent::Back, cx)))
            .on_action(
                cx.listener(|this, _: &Forward, _, cx| this.move_in_history(Intent::Forward, cx)),
            )
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_in_history(Intent::Open, cx)))
            .on_action(
                cx.listener(|this, _: &Refresh, _, cx| this.move_in_history(Intent::Refresh, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenFolder, _, cx| this.open_selection(cx)))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.select_row(false, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.select_row(true, cx)))
            .on_action(cx.listener(|this, _: &ToggleSplit, _, cx| this.toggle_split(cx)))
            .on_action(cx.listener(|this, _: &SwitchPane, _, cx| this.switch_pane(cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(39.))
                    .px_3()
                    .bg(rgb(TOOLBAR))
                    .overflow_hidden()
                    .child(div().text_color(rgb(ACCENT)).child("W"))
                    .children(tabs)
                    .child(
                        button("new-tab", "+")
                            .on_click(cx.listener(|this, _, _, cx| this.new_tab(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(52.))
                    .px_3()
                    .bg(rgb(TOOLBAR))
                    .overflow_hidden()
                    .child(button("back", "←").on_click(
                        cx.listener(|this, _, _, cx| this.move_in_history(Intent::Back, cx)),
                    ))
                    .child(button("forward", "→").on_click(
                        cx.listener(|this, _, _, cx| this.move_in_history(Intent::Forward, cx)),
                    ))
                    .child(button("up", "↑").on_click(
                        cx.listener(|this, _, _, cx| this.move_in_history(Intent::Open, cx)),
                    ))
                    .children(crumbs)
                    .child(div().flex_1())
                    .child(
                        button("toggle-split", split_label)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_split(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .min_h_0()
                    .gap_2()
                    .p_2()
                    .child(
                        panel(SIDE)
                            .w(px(182.))
                            .flex_shrink_0()
                            .p_3()
                            .gap_2()
                            .child(div().text_xs().text_color(rgb(MUTED)).child("PLACES"))
                            .child(
                                button("home", "Home")
                                    .justify_start()
                                    .on_click(cx.listener(|this, _, _, cx| this.home(cx))),
                            ),
                    )
                    .child(left)
                    .children(right)
                    .child(
                        panel(DETAILS)
                            .w(px(218.))
                            .flex_shrink_0()
                            .p_3()
                            .gap_2()
                            .child(div().text_xs().text_color(rgb(MUTED)).child("DETAILS"))
                            .child(div().truncate().child(
                                chosen.map_or("Nothing selected".into(), |row| row.name.clone()),
                            ))
                            .when_some(chosen, |view, row| {
                                view.child(div().text_color(rgb(MUTED)).child(match row.kind {
                                    Kind::Folder => "Folder".into(),
                                    Kind::Link => "Link".into(),
                                    Kind::File => file_size(row.size),
                                }))
                            }),
                    ),
            )
    }
}

fn main() {
    let start = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_platform::application().run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("ctrl-t", NewTab, Some("Wanderer")),
            KeyBinding::new("ctrl-w", CloseTab, Some("Wanderer")),
            KeyBinding::new("alt-left", Back, Some("Wanderer")),
            KeyBinding::new("alt-right", Forward, Some("Wanderer")),
            KeyBinding::new("alt-up", Up, Some("Wanderer")),
            KeyBinding::new("f5", Refresh, Some("Wanderer")),
            KeyBinding::new("enter", OpenFolder, Some("Wanderer")),
            KeyBinding::new("up", SelectUp, Some("Wanderer")),
            KeyBinding::new("down", SelectDown, Some("Wanderer")),
            KeyBinding::new("ctrl-shift-f6", ToggleSplit, Some("Wanderer")),
            KeyBinding::new("f6", SwitchPane, Some("Wanderer")),
        ]);
        let bounds = Bounds::centered(None, size(px(1200.), px(770.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Wanderer · GPUI".into()),
                    ..Default::default()
                }),
                app_id: Some("dev.khayal.wanderer.gpui".into()),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Browser::new(window, start, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
