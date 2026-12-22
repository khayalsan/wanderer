//! Ignored actual Linux/X11 Browser proof. No Sidebar entry, reveal,
//! ordinary file-row conversion or target authority.
use super::*;
use gpui::KeyDownEvent;
use std::{os::unix::fs::MetadataExt, path::Path};
use wanderer_gpui::{
    navigation::Location,
    panes::{ActiveFolderOrigin, PaneTypesOrigin},
    tag_catalog::{
        ReferenceId, TagId,
        projection::{self, Contents, RecordedKind, Selection},
        transfer::linux::{ReviewedTagTransfer, review_file},
    },
};

#[derive(Clone)]
struct Owner {
    generation: u64,
    folder: ActiveFolderOrigin,
    view: PaneTypesOrigin,
    opener: Option<FocusHandle>,
}

impl Owner {
    fn current(&self, browser: &Browser, window: &Window) -> bool {
        window.is_window_active()
            && browser.state.is_active_folder_current(&self.folder)
            && browser.state.is_folder_types_current(&self.view)
            && !browser.file_keyboard_blocked()
    }
}

struct Staged {
    owner: Owner,
    source: ReviewedTagTransfer,
}

struct Shown {
    owner: Owner,
    source: ReviewedTagTransfer,
    tag: Option<TagId>,
    selected: Option<ReferenceId>,
}

#[derive(Clone)]
struct Witness {
    pane: PaneId,
    tab: u64,
    tabs: usize,
    layout: FolderView,
    location: Arc<Location>,
    order: Arc<[usize]>,
    chosen: Option<PathBuf>,
    back: Option<PathBuf>,
    forward: Option<PathBuf>,
    offset: gpui::Point<gpui::Pixels>,
    zoom: Zoom,
}

impl Witness {
    fn capture(browser: &Browser, pane: PaneId) -> Option<Self> {
        let model = browser.state.get(pane)?;
        let tab = model.tab();
        Some(Self {
            pane,
            tab: tab.id,
            tabs: model.tabs.len(),
            layout: tab.view,
            location: tab.location.as_ref()?.clone(),
            order: tab.display_order(),
            chosen: tab.actionable_single().map(|row| row.path.clone()),
            back: tab.back(),
            forward: tab.forward(),
            offset: browser
                .scroll
                .get(&(pane, tab.id))?
                .0
                .borrow()
                .base_handle
                .offset(),
            zoom: browser.zoom[zoom_owner(pane)].level,
        })
    }

    fn current(&self, browser: &Browser) -> bool {
        Self::capture(browser, self.pane).is_some_and(|now| {
            self.tab == now.tab
                && self.tabs == now.tabs
                && self.layout == now.layout
                && Arc::ptr_eq(&self.location, &now.location)
                && Arc::ptr_eq(&self.order, &now.order)
                && self.chosen == now.chosen
                && self.offset == now.offset
                && self.zoom == now.zoom
                && self.back == now.back
                && self.forward == now.forward
        })
    }
}

pub(super) struct Fixture {
    source: PathBuf,
    focus: FocusHandle,
    generation: u64,
    running: bool,
    staged: Option<Staged>,
    shown: Option<Shown>,
    baseline: Option<[Witness; 2]>,
}

impl Fixture {
    fn tick(&mut self) -> u64 {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("fixture generation exhausted");
        self.generation
    }

    pub(super) fn owns_input(&self) -> bool {
        self.shown.is_some()
    }
}

impl Browser {
    fn tags_fixture_report(&mut self) {
        let Some(right) = self.state.other_id() else {
            return;
        };
        let Some(observed) = Witness::capture(self, PaneId::Primary)
            .zip(Witness::capture(self, right))
            .map(|(a, b)| [a, b])
        else {
            println!("TAGS_MODEL awaiting");
            return;
        };
        let fixture = self.native_tags.as_mut().unwrap();
        let baseline = fixture.baseline.get_or_insert(observed).clone();
        let same = baseline.iter().all(|pane| pane.current(self));
        let active = if self.state.active_id() == PaneId::Primary {
            "left"
        } else {
            "right"
        };
        let fixture = self.native_tags.as_ref().unwrap();
        println!(
            "TAGS_MODEL active={active} unchanged={same} shown={}",
            fixture.owns_input()
        );
    }

    fn tags_fixture_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || self.file_keyboard_blocked() {
            return;
        }
        let Some(folder) = self.state.active_folder_origin() else {
            return;
        };
        let Some(view) = self.state.folder_types_origin() else {
            return;
        };
        let fixture = self.native_tags.as_mut().unwrap();
        if fixture.running || fixture.shown.is_some() {
            return;
        }
        fixture.staged.take();
        fixture.running = true;
        let owner = Owner {
            generation: fixture.tick(),
            folder,
            view,
            opener: window.focused(cx),
        };
        let source = fixture.source.clone();
        let work = cx
            .background_executor()
            .spawn(async move { review_file(&source) });
        cx.spawn_in(window, async move |this, cx| {
            let review = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let live = owner.current(this, window);
                let Some(fixture) = &mut this.native_tags else {
                    return;
                };
                fixture.running = false;
                if !live || fixture.generation != owner.generation {
                    println!("TAGS_REVIEW stale owner");
                } else if let Ok(source) = review {
                    fixture.staged = Some(Staged { owner, source });
                    println!("TAGS_REVIEW staged");
                } else {
                    println!("TAGS_REVIEW refused source");
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn tags_fixture_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fixture) = &mut self.native_tags else {
            return;
        };
        if fixture.running {
            return;
        }
        let Some(staged) = fixture.staged.take() else {
            println!("TAGS_RELEASE absent");
            return;
        };
        if staged.owner.generation != fixture.generation || !staged.owner.current(self, window) {
            println!("TAGS_RELEASE stale owner");
            return;
        }
        self.native_tags.as_mut().unwrap().running = true;
        let work = cx.background_executor().spawn(async move {
            let current = staged.source.revalidate().is_ok();
            (staged, current)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (staged, current) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let live = staged.owner.current(this, window);
                let Some(fixture) = &mut this.native_tags else {
                    return;
                };
                fixture.running = false;
                if !live || fixture.generation != staged.owner.generation {
                    println!("TAGS_RELEASE stale owner");
                } else if !current {
                    println!("TAGS_RELEASE changed source");
                } else {
                    let tag =
                        projection::project(staged.source.review(), None).and_then(|snapshot| {
                            if let Contents::Ready { tags, .. } = snapshot.contents {
                                tags.first().map(|tag| tag.id.clone())
                            } else {
                                None
                            }
                        });
                    fixture.shown = Some(Shown {
                        owner: staged.owner,
                        source: staged.source,
                        tag,
                        selected: None,
                    });
                    fixture.focus.focus(window, cx);
                    println!("TAGS_RELEASE shown");
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn tags_fixture_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fixture = self.native_tags.as_mut().unwrap();
        let Some(owner) = fixture
            .shown
            .take()
            .map(|view| view.owner)
            .or_else(|| fixture.staged.take().map(|staged| staged.owner))
        else {
            // Still invalidate a real in-flight request without releasing its worker.
            if fixture.running {
                fixture.tick();
                println!("TAGS_HIDE");
                cx.notify();
            }
            return;
        };
        fixture.tick();
        if owner.current(self, window) {
            owner
                .opener
                .as_ref()
                .unwrap_or(&self.focus)
                .focus(window, cx);
        }
        println!("TAGS_HIDE");
        cx.notify();
    }

    pub(super) fn sync_tags_fixture(&mut self, window: &Window) {
        let gone = self
            .native_tags
            .as_ref()
            .and_then(|f| f.shown.as_ref())
            .is_some_and(|view| !view.owner.current(self, window));
        if gone {
            let fixture = self.native_tags.as_mut().unwrap();
            fixture.shown.take();
            fixture.tick();
            println!("TAGS_HIDE scope");
        }
    }

    pub(super) fn tags_fixture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.native_tags.is_none() || event.is_held || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "f7" => self.tags_fixture_report(),
            "f8" => self.tags_fixture_start(window, cx),
            "f11" => self.tags_fixture_release(window, cx),
            "f12" => cx.quit(),
            "escape"
                if self.native_tags.as_ref().is_some_and(|fixture| {
                    fixture.running || fixture.staged.is_some() || fixture.shown.is_some()
                }) =>
            {
                self.tags_fixture_hide(window, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tags_fixture_select(
        &mut self,
        generation: u64,
        id: &ReferenceId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let live = self
            .native_tags
            .as_ref()
            .and_then(|fixture| fixture.shown.as_ref())
            .is_some_and(|view| {
                view.owner.generation == generation && view.owner.current(self, window)
            });
        if !live {
            return;
        }
        let view = self.native_tags.as_mut().unwrap().shown.as_mut().unwrap();
        if let Some(snapshot) = projection::project(view.source.review(), view.tag.as_ref())
            && let Contents::Ready {
                selection: Selection::SavedReferences { rows, .. },
                ..
            } = snapshot.contents
            && rows.iter().any(|row| row.id == id)
        {
            view.selected = Some(id.clone());
            println!("TAGS_PICK inert");
            cx.notify();
        }
    }

    pub(super) fn tags_fixture_center(
        &self,
        pane: PaneId,
        frame: FileFrame,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let view = self.native_tags.as_ref()?.shown.as_ref()?;
        if view.owner.folder.key().0 != pane || !view.owner.current(self, window) {
            return None;
        }
        let (width, height) = frame.pane_size(pane);
        let palette = workspace_palette::get(cx);
        let snapshot = projection::project(view.source.review(), view.tag.as_ref())?;
        let (label, rows) = match snapshot.contents {
            Contents::Ready { tags, selection } => (
                tags.first().map_or("Tags snapshot".to_owned(), |tag| {
                    tag.label.text().to_owned()
                }),
                if let Selection::SavedReferences { rows, .. } = selection {
                    rows
                } else {
                    Vec::new()
                },
            ),
            _ => ("Tags snapshot".into(), Vec::new()),
        };
        let generation = view.owner.generation;
        let generation_id = generation as usize;
        let selected = view.selected.as_ref();
        Some(self.workspace_panel(cx, palette.canvas)
            .id(("fixture-tags-pane", generation_id))
            .track_focus(&self.native_tags.as_ref()?.focus)
            .w(px(width)).h(px(height)).flex_shrink_0().overflow_hidden()
            .p_3().gap_2()
            .child(div().text_xs().text_color(rgb(palette.muted)).child("Read-only tags snapshot"))
            .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).truncate().child(label))
            .child(div().id(("fixture-tags-rows", generation_id)).min_h_0().flex_1().overflow_y_scroll()
                .children(rows.into_iter().enumerate().map(|(slot, row)| {
                    let id = row.id.clone();
                    let picked = Some(&id) == selected;
                    div().id(("fixture-tag-row", slot)).role(gpui::Role::ListBoxOption)
                        .aria_selected(picked).px_2().h(px(34.)).flex().items_center().gap_2().rounded_md()
                        .when(picked, |row| row.bg(rgb(palette.accent_soft)))
                        .hover(|style| style.bg(rgb(palette.file_hover)))
                        .child(div().min_w_0().flex_1().truncate().child(row.label.text().to_owned()))
                        .child(div().text_xs().text_color(rgb(palette.muted)).child(kind(row.kind)))
                        .on_click(cx.listener(move |this, event, window, cx| {
                            if matches!(event, gpui::ClickEvent::Mouse(click)
                                if click.down.button == gpui::MouseButton::Left && click.up.button == gpui::MouseButton::Left)
                            {
                                this.tags_fixture_select(generation, &id, window, cx);
                            }
                        }))
                }))))
    }

    pub(super) fn tags_fixture_details(&self) -> Option<Div> {
        let view = self.native_tags.as_ref()?.shown.as_ref()?;
        let snapshot = projection::project(view.source.review(), view.tag.as_ref())?;
        let selected = match snapshot.contents {
            Contents::Ready {
                selection: Selection::SavedReferences { rows, .. },
                ..
            } => rows
                .into_iter()
                .find(|row| view.selected.as_ref() == Some(row.id)),
            _ => None,
        };
        let result = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child("Saved metadata only");
        Some(if let Some(row) = selected {
            result
                .child(div().truncate().child(row.label.text().to_owned()))
                .child(kind(row.kind))
                .child("Not verified")
        } else {
            result.child("Choose a saved reference")
        })
    }
}

fn kind(recorded: RecordedKind) -> &'static str {
    match recorded {
        RecordedKind::File => "Recorded file",
        RecordedKind::Folder => "Recorded folder",
    }
}

#[test]
#[ignore = "requires fixture-owned authenticated private X11 and external native input"]
fn actual_browser_checked_tags_snapshot_x11() {
    let root = PathBuf::from(
        std::env::var_os("WANDERER_BROWSER_TAGS_FIXTURE").expect("private fixture root"),
    );
    assert!(root.starts_with("/workspace/scratch"));
    assert!(
        root.file_name()
            .and_then(|part| part.to_str())
            .is_some_and(|part| part.starts_with("wanderer-tags-browser."))
    );
    // SAFETY: obtains the current effective UID with no dereferences.
    let uid = unsafe { libc::geteuid() };
    let checked = |path: &Path, mode| {
        assert_eq!(path.canonicalize().unwrap(), path);
        let meta = std::fs::symlink_metadata(path).unwrap();
        assert_eq!(meta.uid(), uid);
        assert_eq!(meta.mode() & 0o777, mode);
    };
    checked(&root, 0o700);
    for (var, part) in [
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_RUNTIME_DIR", "run"),
        ("XDG_CONFIG_DIRS", "config-empty"),
        ("XDG_DATA_DIRS", "data-empty"),
    ] {
        let path = root.join(part);
        assert_eq!(std::env::var_os(var).as_deref(), Some(path.as_os_str()));
        checked(&path, 0o700);
    }
    let auth = root.join("auth");
    assert_eq!(
        std::env::var_os("XAUTHORITY").as_deref(),
        Some(auth.as_os_str())
    );
    checked(&auth, 0o600);
    assert!(std::env::var("DISPLAY").is_ok_and(|d| d.starts_with("127.0.0.1:")));
    assert!(!root.join("config/wanderer-gpui").exists());
    let home = root.join("home");
    let left = home.join("left");
    let right = home.join("right");
    let transfers = root.join("transfers");
    let source = transfers.join("Tags.json");
    for directory in [&left, &right, &transfers] {
        checked(directory, 0o700);
    }
    checked(&source, 0o600);
    assert!(std::fs::symlink_metadata(&source).unwrap().is_file());

    gpui_platform::application().run(move |cx| {
        assert_eq!(cx.compositor_name(), "X11");
        bind_startup_shortcuts(cx, None);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Wanderer Tags Snapshot Fixture".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(28.), px(26.)),
                    size(px(1140.), px(735.)),
                ))),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let settings = settings_view::Settings::from_loaded(
                        settings_view::Settings::load(Some(&home)),
                    );
                    let mut browser = Browser::new(
                        window,
                        Some(left),
                        Ok(home),
                        Default::default(),
                        settings,
                        desktop_terminal_view::DesktopTerminal::load(),
                        cx,
                    );
                    browser.native_tags = Some(Fixture {
                        source,
                        focus: cx.focus_handle(),
                        generation: 0,
                        running: false,
                        staged: None,
                        shown: None,
                        baseline: None,
                    });
                    cx.observe_window_activation(window, |browser: &mut Browser, window, cx| {
                        if !window.is_window_active() {
                            browser.tags_fixture_hide(window, cx);
                        }
                    })
                    .detach();
                    let peer = browser.state.open_split();
                    browser.go_in(peer, right, Intent::Open, cx);
                    browser
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
