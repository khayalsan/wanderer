use super::{Browser, MUTED, SIDE, button, panel};
use gpui::{Context, Div, SharedString, div, prelude::*, px, rgb};
use std::path::PathBuf;
use wanderer_gpui::{
    sidebar::{self, Place, SidebarPrefs, SidebarStore},
    workspace::Intent,
};

#[derive(Default)]
pub struct Sidebar {
    discovered: Vec<Place>,
    prefs: SidebarPrefs,
    store: Option<SidebarStore>,
    saving: bool,
    error: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum Section {
    Places,
    Pins,
}

impl Browser {
    pub fn load_sidebar(&mut self, cx: &mut Context<Self>) {
        let home = self.home.clone();
        let load = cx.background_executor().spawn(async move {
            let store = SidebarStore::for_user(home.as_deref());
            let loaded = store.as_ref().map(SidebarStore::load);
            let places = home.as_deref().map_or_else(Vec::new, sidebar::discover);
            (store, loaded, places)
        });
        cx.spawn(async move |this, cx| {
            let (store, loaded, places) = load.await;
            let _ = this.update(cx, |browser, cx| {
                browser.sidebar.discovered = places;
                match loaded {
                    Some(Ok(prefs)) => {
                        browser.sidebar.prefs = prefs;
                        browser.sidebar.store = store;
                    }
                    Some(Err(_)) => browser.sidebar.error = Some("Couldn’t load sidebar settings."),
                    None => browser.sidebar.error = Some("Sidebar settings are unavailable."),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_sidebar(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut SidebarPrefs, &[Place]),
    ) {
        let Some(store) = self.sidebar.store.clone().filter(|_| !self.sidebar.saving) else {
            return;
        };
        let before = self.sidebar.prefs.clone();
        let mut next = before.clone();
        edit(&mut next, &self.sidebar.discovered);
        if before == next {
            return;
        }
        self.sidebar.saving = true;
        let save = cx.background_executor().spawn(async move {
            let result = store.save(&before, &next);
            let reloaded = result
                .as_ref()
                .err()
                .filter(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
                .and_then(|_| store.load().ok());
            (next, result, reloaded)
        });
        cx.spawn(async move |this, cx| {
            let (next, result, reloaded) = save.await;
            let _ = this.update(cx, |browser, cx| {
                let state = &mut browser.sidebar;
                state.saving = false;
                state.error = match (result, reloaded) {
                    (Ok(()), _) => {
                        state.prefs = next;
                        None
                    }
                    (Err(_), Some(latest)) => {
                        state.prefs = latest;
                        Some("Sidebar changed in another window. Try again.")
                    }
                    _ => Some("Couldn’t save sidebar settings."),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn sidebar_view(&self, width: f32, cx: &Context<Self>) -> Div {
        let places = self.sidebar.prefs.ordered_places(&self.sidebar.discovered);
        let pins = self.sidebar.prefs.pins();
        let editable = self.sidebar.store.is_some() && !self.sidebar.saving;
        let current = self
            .state
            .active()
            .tab()
            .location
            .as_ref()
            .map(|folder| folder.path.clone())
            .filter(|path| !pins.contains(path) && pins.len() < sidebar::MAX_PINS);
        panel(SIDE)
            .w(px(width))
            .overflow_hidden()
            .flex_shrink_0()
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_1()
                    .p_3()
                    .child(div().text_xs().text_color(rgb(MUTED)).child("PLACES"))
                    .children(places.iter().enumerate().map(|(index, place)| {
                        self.sidebar_row(
                            Section::Places,
                            place.path.clone(),
                            &place.label,
                            index,
                            places.len(),
                            editable,
                            cx,
                        )
                    }))
                    .child(
                        div()
                            .mt_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_xs().text_color(rgb(MUTED)).child("PINS"))
                            .when_some(current, |header, path| {
                                header.child(
                                    button("pin-folder", "+")
                                        .aria_label("Pin current folder")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.edit_sidebar(cx, |prefs, _| {
                                                prefs.pin(path.clone())
                                            });
                                        })),
                                )
                            }),
                    )
                    .children(pins.iter().enumerate().map(|(index, path)| {
                        self.sidebar_row(
                            Section::Pins,
                            path.clone(),
                            &sidebar::label(path),
                            index,
                            pins.len(),
                            editable,
                            cx,
                        )
                    }))
                    .when_some(self.sidebar.error, |body, error| {
                        body.child(div().text_xs().text_color(rgb(MUTED)).child(error))
                    }),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn sidebar_row(
        &self,
        section: Section,
        path: PathBuf,
        label: &str,
        index: usize,
        count: usize,
        editable: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let kind = match section {
            Section::Places => "place",
            Section::Pins => "pin",
        };
        let id: SharedString = format!("{kind}:{}", path.display()).into();
        let open = path.clone();
        let remove = path.clone();
        let move_row = |name: &'static str, glyph: &'static str, delta: isize, enabled: bool| {
            let path = path.clone();
            button(name, glyph)
                .w(px(20.))
                .px_0()
                .flex_shrink_0()
                .aria_label(name)
                .when(!enabled, |button| button.opacity(0.3))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if enabled {
                        this.edit_sidebar(cx, |prefs, places| match section {
                            Section::Places => prefs.move_place(places, &path, delta),
                            Section::Pins => prefs.move_pin(&path, delta),
                        });
                    }
                }))
        };
        div()
            .id(id)
            .flex()
            .min_w_0()
            .items_center()
            .child(
                button("open", "")
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .aria_label(format!("Open {label}"))
                    .child(div().w_full().truncate().child(label.to_owned()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // A read can update its originating pane, never the saved sidebar.
                        this.go(open.clone(), Intent::Open, cx);
                    })),
            )
            .child(move_row("Move earlier", "↑", -1, editable && index > 0))
            .child(move_row(
                "Move later",
                "↓",
                1,
                editable && index + 1 < count,
            ))
            .when(matches!(section, Section::Pins), |row| {
                row.child(
                    button("unpin", "×")
                        .w(px(20.))
                        .px_0()
                        .flex_shrink_0()
                        .aria_label("Remove pin")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_sidebar(cx, |prefs, _| prefs.unpin(&remove));
                        })),
                )
            })
    }
}
