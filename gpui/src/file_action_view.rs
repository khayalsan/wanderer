//! Isolated GPUI Copy/Move chooser. A host supplies checked folder snapshots.
use crate::{
    file_action_request::{self, Action, Draft, Request, Status},
    file_activity::{ActivityStore, Receipt},
    navigation::{Kind, Location, Row},
    panes::PaneId,
};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, KeyDownEvent, Render, Stateful, Window, div,
    prelude::*, px, rgb,
};
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use crate::file_action_request::NumberedDuplicate;
#[cfg(target_os = "linux")]
type NumberedOriginCheck = Box<dyn Fn(&gpui::App) -> bool>;

const INK: u32 = 0xf0f1f4;
const MUTED: u32 = 0xb5b8c4;
const SURFACE: u32 = 0x141519;
const CHOSEN: u32 = 0x26334a;

/// Every completed operation is reported, including one whose result is too
/// old to change this view. The host may refresh the request's old folder.
pub struct ActionEvent {
    pub request: Request,
    pub result: Result<PathBuf, String>,
    pub shown_in_view: bool,
}

pub struct FileActionView {
    home: PathBuf,
    focus: FocusHandle,
    draft: Draft,
    sources: Vec<Row>,
    folders: Vec<Location>,
    history_error: bool,
    #[cfg(target_os = "linux")]
    numbered: Option<(NumberedDuplicate, NumberedOriginCheck)>,
    #[cfg(target_os = "linux")]
    duplicate_name: Option<String>,
}
impl EventEmitter<ActionEvent> for FileActionView {}

impl FileActionView {
    /// `source_location` and `destinations` come from `navigation::read_location`.
    /// Selection is still rechecked by the Copy/Move service at execution.
    pub fn new(
        home: PathBuf,
        pane: PaneId,
        source_location: Location,
        mut destinations: Vec<Location>,
        cx: &mut Context<Self>,
    ) -> Self {
        if !destinations
            .iter()
            .any(|folder| folder.path == source_location.path)
        {
            destinations.insert(0, source_location.clone());
        }
        Self {
            home,
            focus: cx.focus_handle(),
            draft: Draft::new(pane),
            sources: source_location
                .rows
                .into_iter()
                .filter(|row| row.kind == Kind::File)
                .collect(),
            folders: destinations,
            history_error: false,
            #[cfg(target_os = "linux")]
            numbered: None,
            #[cfg(target_os = "linux")]
            duplicate_name: None,
        }
    }

    #[cfg(target_os = "linux")]
    pub fn offer_numbered_duplicate(
        &mut self,
        proposal: NumberedDuplicate,
        current_origin: impl Fn(&gpui::App) -> bool + 'static,
    ) {
        self.numbered = Some((proposal, Box::new(current_origin)));
    }

    #[cfg(target_os = "linux")]
    pub fn prepare_duplicate(
        &mut self,
        proposal: NumberedDuplicate,
        current_origin: impl Fn(&gpui::App) -> bool + 'static,
    ) -> bool {
        let Some(folder) = self.folders.first() else {
            return false;
        };
        self.draft.choose_folder(folder);
        if !self.draft.choose_numbered_duplicate(&proposal) {
            return false;
        }
        self.duplicate_name = Some(proposal.name().to_owned());
        self.offer_numbered_duplicate(proposal, current_origin);
        true
    }

    #[cfg(target_os = "linux")]
    fn choose_numbered_duplicate(&mut self, cx: &mut Context<Self>) {
        let Some((proposal, current_origin)) = self.numbered.as_ref() else {
            return;
        };
        if self.draft.choose_numbered_duplicate(proposal) && !current_origin(cx) {
            self.draft.refuse_stale_numbered_duplicate();
            self.numbered = None;
        }
        cx.notify();
    }

    pub fn select_current_file(&mut self, cx: &mut Context<Self>) {
        if self.sources.len() == 1 {
            self.choose_source(0, cx);
        }
    }

    pub fn working(&self) -> bool {
        self.draft.status() == &Status::Working
    }

    pub fn focus_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
    }

    /// Replace the entire chooser context when the owning pane or tab changes.
    /// Earlier workers may finish, but their result cannot update the new view.
    pub fn replace_context(
        &mut self,
        pane: PaneId,
        source_location: Location,
        mut destinations: Vec<Location>,
        cx: &mut Context<Self>,
    ) {
        if !destinations
            .iter()
            .any(|folder| folder.path == source_location.path)
        {
            destinations.insert(0, source_location.clone());
        }
        self.draft.replace_pane(pane);
        self.history_error = false;
        #[cfg(target_os = "linux")]
        {
            self.numbered = None;
        }
        self.sources = source_location
            .rows
            .into_iter()
            .filter(|row| row.kind == Kind::File)
            .collect();
        self.folders = destinations;
        cx.notify();
    }

    fn choose_source(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.sources.get(index) {
            let _ = self.draft.choose_file(row);
            cx.notify();
        }
    }

    fn choose_folder(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(folder) = self.folders.get(index) {
            #[cfg(target_os = "linux")]
            if !self.working()
                && self.draft.source().and_then(Path::parent) != Some(folder.path.as_path())
            {
                self.numbered = None;
            }
            self.draft.choose_folder(folder);
            cx.notify();
        }
    }

    fn choose_name(&mut self, name: String, cx: &mut Context<Self>) {
        let _ = self.draft.choose_name(name);
        cx.notify();
    }

    fn submit(&mut self, action: Action, cx: &mut Context<Self>) {
        if !matches!(self.draft.status(), Status::Ready) {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.duplicate_name.is_some()
            && (action != Action::Copy || !self.draft.is_numbered_duplicate())
        {
            return;
        }
        #[cfg(target_os = "linux")]
        let numbered = self.draft.is_numbered_duplicate();
        #[cfg(target_os = "linux")]
        if numbered {
            let approved = self
                .numbered
                .as_ref()
                .is_some_and(|(proposal, current_origin)| {
                    proposal.matches_draft(&self.draft)
                        && self.draft.name() == Some(proposal.name())
                        && current_origin(cx)
                });
            if !approved {
                self.draft.refuse_stale_numbered_duplicate();
                self.numbered = None;
                cx.notify();
                return;
            }
        }
        let Ok(request) = self.draft.begin(action, &self.home) else {
            return;
        };
        #[cfg(target_os = "linux")]
        if numbered {
            self.numbered = None;
        }
        let work = request.clone();
        self.history_error = false;
        let job = cx.background_executor().spawn(async move {
            let result = file_action_request::execute(&work);
            let history_error = ActivityStore::for_user(Some(&work.home))
                .is_none_or(|store| store.append(Receipt::from_action(&work, &result)).is_err());
            (result, history_error)
        });
        cx.spawn(async move |this, cx| {
            let (result, history_error) = job.await;
            let _ = this.update(cx, |view, cx| {
                let shown_in_view = view.draft.finish(&request, &result);
                cx.emit(ActionEvent {
                    request,
                    result,
                    shown_in_view,
                });
                if shown_in_view {
                    view.history_error = history_error;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

fn choice(id: impl Into<gpui::ElementId>, label: String, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        .role(gpui::Role::Button)
        .h(px(32.))
        .px_2()
        .flex()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(0x1a1d23)))
        .when(selected, |style| style.bg(rgb(CHOSEN)))
        .aria_label(label.clone())
        .aria_selected(selected)
        .child(label)
}

fn activated(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
}

fn display_path(home: &Path, path: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(relative) if relative.as_os_str().is_empty() => "~".to_owned(),
        Ok(relative) => format!("~{}{}", std::path::MAIN_SEPARATOR, relative.display()),
        Err(_) => path.display().to_string(),
    }
}

fn name_choices(source: &Path) -> Vec<String> {
    let Some(original) = source.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(original);
    let suffix = source
        .extension()
        .and_then(|name| name.to_str())
        .map(|value| format!(".{value}"))
        .unwrap_or_default();
    let alternate = format!("{stem} copy{suffix}");
    if alternate == original {
        vec![original.into()]
    } else {
        vec![original.into(), alternate]
    }
}

#[cfg(target_os = "linux")]
impl FileActionView {
    fn duplicate_content(&self, name: &str, cx: &Context<Self>) -> Div {
        let status = match self.draft.status() {
            Status::Choose => Some("This selection is no longer available.".to_owned()),
            Status::Ready => None,
            Status::Working => Some("Duplicating…".to_owned()),
            Status::Succeeded { path, .. } => {
                Some(format!("Created {}", display_path(&self.home, path)))
            }
            Status::Conflict => Some(
                "That name is already taken. Close this review and reopen Duplicate to check again."
                    .to_owned(),
            ),
            Status::Failed(error) if error.starts_with("The folder or selection changed.") => {
                Some("This review has expired. Close it and reopen Duplicate.".to_owned())
            }
            Status::Failed(error) => Some(error.clone()),
        };
        let source = self
            .draft
            .source()
            .map(|path| display_path(&self.home, path))
            .unwrap_or_default();
        let ready = matches!(self.draft.status(), Status::Ready);
        div()
            .key_context("FileActionDialog")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(SURFACE))
            .text_color(rgb(INK))
            .child(div().text_color(rgb(MUTED)).child("File"))
            .child(div().child(source))
            .child(div().text_color(rgb(MUTED)).child("Copy as"))
            .child(div().child(name.to_owned()))
            .when(ready, |view| {
                view.child(
                    choice("confirm-duplicate-action", "Duplicate".into(), false).on_click(
                        cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                            if window.is_window_active()
                                && matches!(event, gpui::ClickEvent::Mouse(click)
                                    if click.down.button == gpui::MouseButton::Left
                                        && click.up.button == gpui::MouseButton::Left
                                        && click.down.click_count == 1
                                        && click.up.click_count == 1
                                        && !click.down.first_mouse
                                        && !click.down.modifiers.modified()
                                        && !click.up.modifiers.modified())
                            {
                                this.submit(Action::Copy, cx);
                            }
                        }),
                    ),
                )
            })
            .when_some(status, |view, status| {
                view.child(div().text_color(rgb(MUTED)).child(status))
            })
            .when(self.history_error, |view| {
                view.child(
                    div()
                        .text_color(rgb(MUTED))
                        .child("File activity could not be saved."),
                )
            })
    }
}

impl Render for FileActionView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "linux")]
        if let Some(name) = self.duplicate_name.as_deref() {
            return self.duplicate_content(name, cx);
        }
        let mut sources = div().flex().flex_col().gap_1();
        for (index, row) in self.sources.iter().enumerate() {
            let selected = self.draft.source() == Some(row.path.as_path());
            sources = sources.child(
                choice(("source", index), row.name.clone(), selected)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_source(index, cx)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        if activated(event) {
                            this.choose_source(index, cx);
                        }
                    })),
            );
        }
        if self.sources.is_empty() {
            sources = sources.child("No regular files in this folder");
        }

        let mut folders = div().flex().flex_col().gap_1();
        for (index, folder) in self.folders.iter().enumerate() {
            let selected = self.draft.folder() == Some(folder.path.as_path());
            folders = folders.child(
                choice(
                    ("folder", index),
                    display_path(&self.home, &folder.path),
                    selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.choose_folder(index, cx)))
                .on_key_down(cx.listener(
                    move |this, event: &KeyDownEvent, _, cx| {
                        if activated(event) {
                            this.choose_folder(index, cx);
                        }
                    },
                )),
            );
        }

        let mut names = div().flex().flex_col().gap_1();
        if let Some(source) = self.draft.source() {
            for (index, name) in name_choices(source).into_iter().enumerate() {
                let selected = self.draft.name() == Some(name.as_str());
                names = names.child(
                    choice(("name", index), name.clone(), selected)
                        .on_click(cx.listener({
                            let name = name.clone();
                            move |this, _, _, cx| this.choose_name(name.clone(), cx)
                        }))
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                            if activated(event) {
                                this.choose_name(name.clone(), cx);
                            }
                        })),
                );
            }
        }

        #[cfg(target_os = "linux")]
        if let Some((proposal, _)) = self
            .numbered
            .as_ref()
            .filter(|(proposal, _)| proposal.matches_draft(&self.draft) && !self.working())
        {
            let selected = self.draft.is_numbered_duplicate();
            names = names.child(
                choice(
                    "numbered-duplicate-name",
                    format!("{} (Copy only)", proposal.name()),
                    selected,
                )
                .on_click(cx.listener(|this, _, _, cx| this.choose_numbered_duplicate(cx)))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if activated(event) {
                        this.choose_numbered_duplicate(cx);
                    }
                })),
            );
        }
        #[cfg(target_os = "linux")]
        let numbered = self.draft.is_numbered_duplicate();
        #[cfg(not(target_os = "linux"))]
        let numbered = false;
        let status = match self.draft.status() {
            Status::Choose => {
                "For another folder, open it in a tab or split pane first.".to_owned()
            }
            Status::Ready => "Ready".to_owned(),
            Status::Working if numbered => {
                format!("Copying as {}…", self.draft.name().unwrap_or(""))
            }
            Status::Working => "Working…".to_owned(),
            Status::Succeeded { action, path } => format!(
                "{} to {}",
                if *action == Action::Copy {
                    "Copied"
                } else {
                    "Moved"
                },
                display_path(&self.home, path)
            ),
            Status::Conflict => {
                "A file or folder with that name already exists. Choose another name or folder."
                    .to_owned()
            }
            Status::Failed(error) => error.clone(),
        };
        let ready = matches!(self.draft.status(), Status::Ready);
        let move_ready = ready && !numbered;
        div()
            .key_context("FileActionDialog")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(SURFACE))
            .text_color(rgb(INK))
            .child(div().text_color(rgb(MUTED)).child("File"))
            .child(sources)
            .child(div().text_color(rgb(MUTED)).child("Destination"))
            .child(folders)
            .child(div().text_color(rgb(MUTED)).child("Name"))
            .child(names)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        choice("copy-action", "Copy".into(), false)
                            .when(ready, |button| {
                                button
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.submit(Action::Copy, cx)),
                                    )
                                    .on_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, _, cx| {
                                            if activated(event) {
                                                this.submit(Action::Copy, cx);
                                            }
                                        },
                                    ))
                            })
                            .when(!ready, |button| button.text_color(rgb(MUTED))),
                    )
                    .child(
                        choice("move-action", "Move".into(), false)
                            .when(move_ready, |button| {
                                button
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.submit(Action::Move, cx)),
                                    )
                                    .on_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, _, cx| {
                                            if activated(event) {
                                                this.submit(Action::Move, cx);
                                            }
                                        },
                                    ))
                            })
                            .when(!move_ready, |button| button.text_color(rgb(MUTED))),
                    ),
            )
            .child(div().text_color(rgb(MUTED)).child(status))
            .when(self.history_error, |view| {
                view.child(
                    div()
                        .text_color(rgb(MUTED))
                        .child("File activity could not be saved."),
                )
            })
    }
}
