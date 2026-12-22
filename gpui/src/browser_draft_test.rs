//! Ignored actual Browser X11 proofs for checked drafts on disposable data.
//! No production entry, clipboard/IME installation, or recovery. The original
//! memory-only test never writes, and the separate copy test can only create one
//! explicitly reviewed synthetic sibling.
use super::*;
use gpui::{EventEmitter, KeyDownEvent, WeakEntity};
use std::{os::unix::fs::MetadataExt, path::Path};
use wanderer_gpui::{
    checked_text_draft::{self, PreparedTextDraft},
    draft_surface::DraftSurface,
    navigation::Location,
    panes::OrdinarySelectionOrigin,
    text_draft_buffer::{
        TextDraft,
        exit::{CloseIntent, CopyStatus, Decision, ExitConfirm, ExitFacts, ExitGate},
    },
};

mod copy;
mod typed_review;
#[cfg(feature = "dev-xkb-ingress")]
mod xkb_input;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Draft,
    FixedCopy,
    TypedReview,
    #[cfg(feature = "dev-xkb-ingress")]
    XkbReview,
}

const SOURCE: &str = "Synthetic draft.txt";
const PEER_FILE: &str = "Peer note.txt";
const ORIGINAL: &[u8] = b"\xef\xbb\xbfSynthetic draft\r\nAnother line\nLast line";

impl Scenario {
    fn typed(self) -> bool {
        match self {
            Self::TypedReview => true,
            #[cfg(feature = "dev-xkb-ingress")]
            Self::XkbReview => true,
            _ => false,
        }
    }
}

#[derive(Clone)]
struct PaneWitness {
    pane: PaneId,
    tab: u64,
    tabs: usize,
    view: FolderView,
    zoom: Zoom,
    location: Arc<Location>,
    order: Arc<[usize]>,
    picked: Option<PathBuf>,
}

impl PaneWitness {
    fn capture(browser: &Browser, pane: PaneId) -> Option<Self> {
        let workspace = browser.state.get(pane)?;
        let tab = workspace.tab();
        Some(Self {
            pane,
            tab: tab.id,
            tabs: workspace.tabs.len(),
            view: tab.view,
            zoom: browser.zoom[zoom_owner(pane)].level,
            location: tab.location.as_ref()?.clone(),
            order: tab.display_order(),
            picked: tab.actionable_single().map(|row| row.path.clone()),
        })
    }

    fn matches(&self, browser: &Browser) -> bool {
        Self::capture(browser, self.pane).is_some_and(|now| {
            now.tab == self.tab
                && now.tabs == self.tabs
                && now.view == self.view
                && now.zoom == self.zoom
                && Arc::ptr_eq(&now.location, &self.location)
                && Arc::ptr_eq(&now.order, &self.order)
                && now.picked == self.picked
        })
    }
}

struct Request {
    epoch: u64,
    row: Row,
    origin: OrdinarySelectionOrigin,
    pane: PaneWitness,
    peer: PaneWitness,
    opener: Option<FocusHandle>,
    cancelled: bool,
}

impl Request {
    fn still_current(&self, browser: &Browser) -> bool {
        browser.state.active_id() == self.pane.pane
            && browser.state.other_id() == Some(self.peer.pane)
            && self.pane.matches(browser)
            && self.peer.matches(browser)
            && browser
                .state
                .ordinary_selection_origin()
                .is_some_and(|(origin, row)| origin == self.origin && row == &self.row)
    }
}

struct Installed {
    view: Entity<DraftView>,
    request: Request,
    _subscription: Subscription,
    _copy_subscription: Option<Subscription>,
}

pub(super) struct Fixture {
    source: PathBuf,
    scenario: Scenario,
    epoch: u64,
    pending: Option<Request>,
    installed: Option<Installed>,
    window_discarded: Rc<Cell<bool>>,
}

impl Fixture {
    fn active(&self) -> bool {
        self.installed.is_some()
    }

    pub(super) fn owns_input(&self) -> bool {
        self.active() || self.pending.is_some()
    }

    pub(super) fn overlay(&self) -> Option<gpui::AnyElement> {
        self.installed
            .as_ref()
            .map(|installed| installed.view.clone().into_any_element())
    }
}

struct Dismissed {
    epoch: u64,
    intent: CloseIntent,
    dirty: bool,
}

struct DraftView {
    epoch: u64,
    held_snapshot: Arc<PreparedTextDraft>,
    copy: Option<copy::Mode>,
    typed: Option<typed_review::Form>,
    surface: DraftSurface,
    controls: FocusHandle,
    gate: ExitGate,
    pending: Option<ExitConfirm>,
    closed: bool,
    close_requests: u32,
    prompts: u32,
    #[cfg(feature = "dev-xkb-ingress")]
    _input_observers: Option<[Subscription; 2]>,
}

impl EventEmitter<Dismissed> for DraftView {}

impl DraftView {
    fn facts(&self) -> ExitFacts {
        ExitFacts::capture(
            self.epoch,
            self.surface.draft(),
            self.copy
                .as_ref()
                .map_or(CopyStatus::Idle, copy::Mode::status),
        )
    }

    fn request_close(&mut self, intent: CloseIntent, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        #[cfg(feature = "dev-xkb-ingress")]
        self.surface.dev_cancel_input();
        if intent == CloseIntent::Modal {
            if self
                .typed
                .as_ref()
                .is_some_and(typed_review::Form::has_review)
                && self.pending.is_none()
            {
                self.typed_back(window, cx);
                return;
            }
            if self.copy.as_mut().is_some_and(copy::Mode::cancel_review) {
                println!("COPY_BACK epoch={} escape=true", self.epoch);
                cx.notify();
                return;
            }
        }
        self.close_requests += 1;
        match self.gate.request(intent, &self.facts()) {
            Decision::CloseNow(intent) => self.dismiss(intent, cx),
            Decision::Ask(token) => {
                if self.pending.is_none() {
                    self.prompts += 1;
                }
                println!(
                    "DRAFT_PROMPT epoch={} asked={intent:?} intent={:?} requests={} prompts={} dirty={}",
                    self.epoch,
                    token.intent(),
                    self.close_requests,
                    self.prompts,
                    self.surface.draft().dirty()
                );
                self.pending = Some(token);
                self.surface.cancel_drag();
                self.controls.focus(window, cx);
                cx.notify();
            }
            Decision::WaitForSave => {
                println!("COPY_WAIT_CLOSE epoch={} intent={intent:?}", self.epoch);
            }
        }
    }

    fn keep(&mut self, token: &ExitConfirm, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closed && self.gate.keep_editing(token) {
            self.pending = None;
            if let Some(typed) = self.typed.as_ref().filter(|typed| typed.has_review()) {
                typed.focus_back(window, cx);
            } else if self.copy.is_some() {
                self.controls.focus(window, cx);
            } else {
                self.surface.focus_handle().focus(window, cx);
                self.surface.request_reveal();
            }
            println!("DRAFT_KEEP epoch={}", self.epoch);
            cx.notify();
        }
    }

    fn discard(&mut self, token: &ExitConfirm, cx: &mut Context<Self>) {
        let facts = self.facts();
        if !self.closed
            && let Some(intent) = self.gate.discard(token, &facts)
        {
            assert!(self.gate.discard(token, &facts).is_none());
            self.dismiss(intent, cx);
        }
    }

    fn dismiss(&mut self, intent: CloseIntent, cx: &mut Context<Self>) {
        self.closed = true;
        self.pending = None;
        self.surface.cancel_drag();
        cx.emit(Dismissed {
            epoch: self.epoch,
            intent,
            dirty: self.surface.draft().dirty(),
        });
        cx.notify();
    }
}

impl Render for DraftView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = if self.pending.is_some() {
            "Discard unsaved draft?"
        } else if self.copy.is_some() {
            "Synthetic draft copy"
        } else if self.typed.is_some() {
            "Typed draft review (no writes)"
        } else {
            "Synthetic draft (memory only)"
        };
        let mut body = div()
            .id("native-draft-dialog")
            .role(gpui::Role::Dialog)
            .aria_label(title)
            .relative()
            .flex()
            .flex_col()
            .w(px(560.))
            .h(px(if self.typed.is_some() { 440. } else { 275. }))
            .gap_3()
            .p_4()
            .rounded_lg()
            .bg(rgb(0x111823))
            .text_color(rgb(0xdbe5f4))
            .track_focus(&self.controls)
            .child(div().child(title));
        if let Some(keep) = self.pending.clone() {
            let discard = keep.clone();
            body = body.child(
                div()
                    .flex()
                    .gap_4()
                    .child(button(cx, "native-draft-keep", "Keep editing").on_click(
                        cx.listener(move |this, _, window, cx| this.keep(&keep, window, cx)),
                    ))
                    .child(
                        button(cx, "native-draft-discard", "Discard draft").on_click(
                            cx.listener(move |this, _, _, cx| this.discard(&discard, cx)),
                        ),
                    ),
            );
        } else if !self.closed && self.typed.is_some() {
            body = body.child(self.render_typed(cx));
        } else if !self.closed && self.copy.is_some() {
            body = body.child(self.render_copy(cx));
        } else if !self.closed {
            // A stable entity/member, not an Option borrowed from Browser; old
            // paint/input callbacks can only ever see this own draft surface.
            body = body.child(self.surface.element(
                cx,
                |view| &mut view.surface,
                "native-draft-editor",
                "Synthetic draft",
                None,
            ));
        }
        div()
            .id("native-draft-shield")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x0a0e16ba))
            .child(body)
    }
}

impl Browser {
    fn draft_fixture_begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fixture) = self.native_draft.as_ref() else {
            return;
        };
        if fixture.pending.is_some()
            || fixture.active()
            || self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.type_picker.is_some()
            || self.sort_menu.is_some()
            || !window.is_window_active()
            || !self.focus.is_focused(window)
        {
            return;
        }
        let Some((origin, row)) = self.state.ordinary_selection_origin().filter(|(_, row)| {
            row.kind == Kind::File && row.name == SOURCE && row.path == fixture.source
        }) else {
            println!("DRAFT_IGNORED no ordinary fixture selection");
            return;
        };
        let (Some(pane), Some(peer)) = (
            PaneWitness::capture(self, PaneId::Primary),
            self.state
                .other_id()
                .and_then(|id| PaneWitness::capture(self, id)),
        ) else {
            return;
        };
        if self.state.active_id() != pane.pane
            || !peer
                .picked
                .as_ref()
                .is_some_and(|path| path.file_name().is_some_and(|name| name == PEER_FILE))
        {
            return;
        }
        let Some(epoch) = fixture.epoch.checked_add(1) else {
            return;
        };
        let request = Request {
            epoch,
            row: row.clone(),
            origin,
            pane,
            peer,
            opener: window.focused(cx),
            cancelled: false,
        };
        let path = row.path.clone();
        if let Some(fixture) = self.native_draft.as_mut() {
            fixture.epoch = epoch;
            fixture.pending = Some(request);
        }
        let job = cx
            .background_executor()
            .spawn(async move { checked_text_draft::prepare(&path) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                this.draft_fixture_prepared(epoch, result, window, cx);
            });
        })
        .detach();
    }

    fn draft_fixture_prepared(
        &mut self,
        epoch: u64,
        result: Result<PreparedTextDraft, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.native_draft.as_mut().and_then(|fixture| {
            if fixture.installed.is_none()
                && fixture.epoch == epoch
                && fixture
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.epoch == epoch)
            {
                fixture.pending.take()
            } else {
                None
            }
        }) else {
            return;
        };
        if request.cancelled
            || !request.still_current(self)
            || !window.is_window_active()
            || window.focused(cx) != request.opener
            || self.workspace_modal_open()
            || self.row_menu.is_some()
            || self.type_picker.is_some()
            || self.sort_menu.is_some()
        {
            println!("DRAFT_REJECTED stale acquisition");
            return;
        }
        let Ok(held) = result else {
            println!("DRAFT_REJECTED checked source");
            return;
        };
        if held.source() != request.row.path || held.text().as_bytes() != ORIGINAL {
            println!("DRAFT_REJECTED unexpected fixture snapshot");
            return;
        }
        let Ok(draft) = TextDraft::from_bytes(held.text().as_bytes()) else {
            return;
        };
        let Some(scenario) = self.native_draft.as_ref().map(|fixture| fixture.scenario) else {
            return;
        };
        let is_copy = scenario == Scenario::FixedCopy;
        let view = cx.new(|cx| {
            let surface = DraftSurface::new(draft, cx.focus_handle());
            #[cfg(feature = "dev-xkb-ingress")]
            let (surface, input_observers) = xkb_input::configure(surface, scenario, window, cx);
            DraftView {
                epoch,
                held_snapshot: Arc::new(held),
                copy: is_copy.then(copy::Mode::default),
                typed: scenario
                    .typed()
                    .then(|| typed_review::Form::new(window, cx)),
                surface,
                controls: cx.focus_handle(),
                gate: Default::default(),
                pending: None,
                closed: false,
                close_requests: 0,
                prompts: 0,
                #[cfg(feature = "dev-xkb-ingress")]
                _input_observers: input_observers,
            }
        });
        if !view.read(cx).surface.supported_document() {
            return;
        }
        let subscription = cx.subscribe_in(&view, window, |browser, entity, event, window, cx| {
            browser.draft_fixture_dismissed(&entity, event, window, cx);
        });
        let copy_subscription = is_copy.then(|| {
            cx.subscribe_in(&view, window, |browser, entity, event, window, cx| {
                browser.draft_copy_requested(&entity, event, window, cx);
            })
        });
        let Some(fixture) = self.native_draft.as_mut() else {
            return;
        };
        fixture.installed = Some(Installed {
            view: view.clone(),
            request,
            _subscription: subscription,
            _copy_subscription: copy_subscription,
        });
        let child = view.read(cx);
        if is_copy {
            child.controls.clone().focus(window, cx);
        } else {
            child.surface.focus_handle().clone().focus(window, cx);
        }
        println!("DRAFT_OPEN epoch={epoch} checked=true source_unchanged=true");
        cx.notify();
    }

    fn draft_fixture_dismissed(
        &mut self,
        entity: &Entity<DraftView>,
        event: &Dismissed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .native_draft
            .as_ref()
            .and_then(|fixture| fixture.installed.as_ref());
        let Some(current) = current
            .filter(|current| current.request.epoch == event.epoch && &current.view == entity)
        else {
            return;
        };
        // The child cannot turn an old callback into a close for any new
        // editor or retarget to a later focus/navigation state.
        if !current.request.still_current(self) {
            println!("DRAFT_REJECTED stale dismissal");
            return;
        }
        let Some(fixture) = self.native_draft.as_mut() else {
            return;
        };
        let Some(closed) = fixture.installed.take() else {
            return;
        };
        println!(
            "DRAFT_DISMISSED epoch={} intent={:?} dirty={} panes_same=true",
            event.epoch, event.intent, event.dirty
        );
        match event.intent {
            CloseIntent::Modal => {
                closed
                    .request
                    .opener
                    .as_ref()
                    .filter(|opener| opener.is_rendered(window))
                    .unwrap_or(&self.focus)
                    .focus(window, cx);
                cx.notify();
            }
            CloseIntent::Window => {
                fixture.window_discarded.set(true);
                window.remove_window();
                cx.notify();
            }
        }
    }

    fn draft_fixture_report(&self, window: &Window, cx: &Context<Self>) {
        let Some(fixture) = self.native_draft.as_ref() else {
            return;
        };
        if let Some(active) = fixture.installed.as_ref() {
            let view = active.view.read(cx);
            if let Some(typed) = &view.typed {
                typed.report(view, active.request.still_current(self), window, cx);
                return;
            }
            if let Some(copy) = &view.copy {
                copy.report(view);
                println!(
                    "COPY_FOCUS epoch={} focused={} panes_same={}",
                    view.epoch,
                    view.controls.is_focused(window),
                    active.request.still_current(self)
                );
                return;
            }
            let bytes = view.surface.draft().exact_bytes();
            let suffix = bytes.strip_prefix(ORIGINAL);
            println!(
                "DRAFT_STATUS epoch={} state={} dirty={} appended={} focused={} panes_same={}",
                active.request.epoch,
                if view.pending.is_some() {
                    "confirm"
                } else {
                    "edit"
                },
                view.surface.draft().dirty(),
                suffix == Some(&b"q"[..]),
                view.surface.activity(window),
                active.request.still_current(self)
            );
        } else {
            println!(
                "DRAFT_STATUS epoch={} state={} root_focus={}",
                fixture.epoch,
                if fixture.pending.is_some() {
                    "loading"
                } else {
                    "closed"
                },
                self.focus.is_focused(window)
            );
        }
    }

    fn draft_fixture_ask(
        &mut self,
        intent: CloseIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pending) = self
            .native_draft
            .as_mut()
            .and_then(|fixture| fixture.pending.as_mut())
        {
            pending.cancelled = true;
            return;
        }
        let Some(view) = self
            .native_draft
            .as_ref()
            .and_then(|fixture| fixture.installed.as_ref())
            .filter(|active| active.request.still_current(self))
            .map(|installed| installed.view.clone())
        else {
            return;
        };
        view.update(cx, |view, cx| view.request_close(intent, window, cx));
    }

    pub(super) fn draft_fixture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fixture) = self.native_draft.as_ref() else {
            return;
        };
        if event.keystroke.modifiers.modified() || event.is_held {
            return;
        }
        match event.keystroke.key.as_str() {
            "f8" => self.draft_fixture_begin(window, cx),
            "f7" => self.draft_fixture_report(window, cx),
            "f11" if fixture.scenario == Scenario::FixedCopy && fixture.active() => {
                self.draft_copy_release(window, cx)
            }
            "escape" if fixture.active() => self.draft_fixture_ask(CloseIntent::Modal, window, cx),
            "escape" if fixture.pending.is_some() => {
                if let Some(request) = self
                    .native_draft
                    .as_mut()
                    .and_then(|fixture| fixture.pending.as_mut())
                {
                    request.cancelled = true;
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

struct Sentinel {
    focus: FocusHandle,
    observed_close: Rc<Cell<bool>>,
}

impl Render for Sentinel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x111823))
            .text_color(rgb(0xdbe5f4))
            .child("Independent synthetic sentinel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "f12" && this.observed_close.get() {
                    println!("DRAFT_SENTINEL Browser closed independently");
                    cx.quit();
                }
            }))
    }
}

#[test]
#[ignore = "requires the disposable Browser draft X11 harness and external native input"]
fn actual_browser_checked_draft_x11() {
    actual_browser_draft(Scenario::Draft);
}

#[test]
#[ignore = "requires the disposable Browser draft-copy X11 harness and external native input"]
fn actual_browser_reviewed_sibling_copy_x11() {
    actual_browser_draft(Scenario::FixedCopy);
}

#[test]
#[ignore = "requires the disposable Browser typed-review X11 harness and external native input"]
fn actual_browser_typed_review_x11() {
    actual_browser_draft(Scenario::TypedReview);
}

#[cfg(feature = "dev-xkb-ingress")]
#[test]
#[ignore = "private no-XIM XKB driver with disposable Xauthority and known keymap"]
fn actual_browser_xkb_review_x11() {
    assert_eq!(std::env::var("XMODIFIERS").as_deref(), Ok("@im=none"));
    actual_browser_draft(Scenario::XkbReview);
}

fn actual_browser_draft(scenario: Scenario) {
    let is_copy = scenario == Scenario::FixedCopy;
    let (prefix, title) = match scenario {
        Scenario::Draft => (
            "wanderer-browser-draft-native.",
            "Wanderer Checked Draft Browser",
        ),
        Scenario::FixedCopy => (
            "wanderer-browser-copy-native.",
            "Wanderer Reviewed Copy Browser",
        ),
        Scenario::TypedReview => (
            "wanderer-browser-typed-native.",
            "Wanderer Typed Review Browser",
        ),
        #[cfg(feature = "dev-xkb-ingress")]
        Scenario::XkbReview => (
            "wanderer-browser-xkb-native.",
            "Wanderer XKB Review Browser",
        ),
    };
    let root = PathBuf::from(
        std::env::var_os("WANDERER_BROWSER_DRAFT_FIXTURE").expect("private fixture root"),
    );
    assert!(root.starts_with("/workspace/scratch"));
    assert!(
        root.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(prefix))
    );
    let owner = unsafe { libc::geteuid() }; // No dereferences; identifies this fixture owner.
    let validate = |path: &Path, mode| {
        assert_eq!(path.canonicalize().unwrap(), path);
        let meta = std::fs::symlink_metadata(path).unwrap();
        assert_eq!(meta.uid(), owner);
        assert_eq!(meta.mode() & 0o777, mode);
    };
    validate(&root, 0o700);
    let home = root.join("home");
    let notes = home.join("Notes");
    let right = home.join("Peer");
    let source = notes.join(SOURCE);
    for (var, name) in [
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_RUNTIME_DIR", "run"),
        ("XDG_CONFIG_DIRS", "config-empty"),
        ("XDG_DATA_DIRS", "data-empty"),
    ] {
        let path = root.join(name);
        assert_eq!(std::env::var_os(var).as_deref(), Some(path.as_os_str()));
        validate(&path, 0o700);
    }
    assert_eq!(
        std::env::var_os("XAUTHORITY").as_deref(),
        Some(root.join("auth").as_os_str())
    );
    validate(&root.join("auth"), 0o600);
    assert!(std::env::var("DISPLAY").is_ok_and(|display| display.starts_with("127.0.0.1:")));
    assert!(!root.join("config/wanderer-gpui").exists());
    for path in [&notes, &right] {
        validate(path, 0o700);
    }
    validate(&source, 0o600);
    if is_copy {
        assert!(matches!(
            std::fs::symlink_metadata(notes.join(copy::LEAF)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        ));
    }
    assert_eq!(
        std::fs::symlink_metadata(&source).unwrap().len(),
        ORIGINAL.len() as u64
    );

    gpui_platform::application().run(move |cx| {
        assert_eq!(cx.compositor_name(), "X11");
        bind_startup_shortcuts(cx, None);
        let passed = Rc::new(Cell::new(false));
        let window_discarded = passed.clone();
        cx.open_window(test_options(title, 30., 1110.), move |window, cx| {
            let browser = cx.new(|cx| {
                let settings = settings_view::Settings::from_loaded(settings_view::Settings::load(
                    Some(&home),
                ));
                let mut browser = Browser::new(
                    window,
                    Some(notes),
                    Ok(home),
                    Default::default(),
                    settings,
                    desktop_terminal_view::DesktopTerminal::load(),
                    cx,
                );
                browser.native_draft = Some(Fixture {
                    source,
                    scenario,
                    epoch: 0,
                    pending: None,
                    installed: None,
                    window_discarded,
                });
                let peer = browser.state.open_split();
                browser.go_in(peer, right, Intent::Open, cx);
                browser
            });
            let weak: WeakEntity<Browser> = browser.downgrade();
            window.on_window_should_close(cx, move |window, app| {
                let _ = weak.update(app, |browser, cx| {
                    browser.draft_fixture_ask(CloseIntent::Window, window, cx)
                });
                // This fixture closes the Browser only through an accepted
                // dismissal, not an implicit or superseding WM request.
                false
            });
            browser
        })
        .detach_and_log_err(cx);
        cx.open_window(
            test_options("Wanderer Checked Draft Sentinel", 1130., 220.),
            |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    Sentinel {
                        focus,
                        observed_close: passed,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn test_options(title: &str, left: f32, width: f32) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(left), px(40.)),
            size(px(width), px(700.)),
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.to_owned().into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}
