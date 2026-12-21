//! Standalone GPUI search panel. The workspace can mount this view later.
use crate::find_input::{FindEvent, FindInput};
use gpui::{Context, Entity, EventEmitter, Render, Subscription, Window, div, prelude::*, px, rgb};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wanderer_gpui::search::{SearchResult, search_subfolders};

const INK: u32 = 0xf0f1f4;
const MUTED: u32 = 0xb5b8c4;
const SIDE: u32 = 0x121316;
const LINE: u32 = 0x343740;
const HOVER: u32 = 0x1a1d23;
const SELECTED: u32 = 0x26334a;
const ACCENT: u32 = 0x9ab8ee;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Kind {
    #[default]
    Any,
    Files,
    Folders,
}
impl Kind {
    fn next(self) -> Self {
        match self {
            Self::Any => Self::Files,
            Self::Files => Self::Folders,
            Self::Folders => Self::Any,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Any => "Any",
            Self::Files => "Files",
            Self::Folders => "Folders",
        }
    }
    fn value(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Files => "files",
            Self::Folders => "folders",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Unit {
    Bytes,
    Kb,
    #[default]
    Mb,
    Gb,
}
impl Unit {
    fn next(self) -> Self {
        match self {
            Self::Bytes => Self::Kb,
            Self::Kb => Self::Mb,
            Self::Mb => Self::Gb,
            Self::Gb => Self::Bytes,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Bytes => "B",
            Self::Kb => "KB",
            Self::Mb => "MB",
            Self::Gb => "GB",
        }
    }
    fn multiplier(self) -> u64 {
        match self {
            Self::Bytes => 1,
            Self::Kb => 1_000,
            Self::Mb => 1_000_000,
            Self::Gb => 1_000_000_000,
        }
    }
}

#[derive(Clone, Default)]
struct Draft {
    fields: [String; 5], // query, extensions, modified date, minimum, maximum
    kind: Kind,
    min_unit: Unit,
    max_unit: Unit,
    hidden: bool,
}

fn bytes(value: &str, unit: Unit) -> Result<Option<String>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let parts: Vec<_> = value.split(['.', ',']).collect();
    if parts.len() > 2
        || parts[0].is_empty()
        || parts[0].len() > 20
        || !parts[0].bytes().all(|b| b.is_ascii_digit())
        || parts.get(1).is_some_and(|part| {
            part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return Err("Enter a file size such as 5 or 2.5.".into());
    }
    let whole: u64 = parts[0].parse().map_err(|_| "File size is too large.")?;
    let multiplier = unit.multiplier();
    let fraction = if let Some(part) = parts.get(1) {
        let digits: u64 = part.parse().map_err(|_| "Enter a valid file size.")?;
        let scaled = digits * 10u64.pow((3 - part.len()) as u32);
        let total = scaled * multiplier;
        if total % 1000 != 0 {
            return Err("Enter the size in whole bytes.".into());
        }
        total / 1000
    } else {
        0
    };
    whole
        .checked_mul(multiplier)
        .and_then(|n| n.checked_add(fraction))
        .map(|n| Some(n.to_string()))
        .ok_or_else(|| "File size is too large.".into())
}

fn local_midnight(value: &str) -> Result<Option<i64>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let parts: Vec<_> = value.split('-').collect();
    if parts.len() != 3
        || parts[0].len() != 4
        || parts[1].len() != 2
        || parts[2].len() != 2
        || !value.bytes().all(|ch| ch.is_ascii_digit() || ch == b'-')
    {
        return Err("Enter a valid date as YYYY-MM-DD.".into());
    }
    let year: i32 = parts[0].parse().map_err(|_| "Enter a valid date.")?;
    let month: i32 = parts[1].parse().map_err(|_| "Enter a valid date.")?;
    let day: i32 = parts[2].parse().map_err(|_| "Enter a valid date.")?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    };
    if year < 1970 || day < 1 || day > days {
        return Err("Enter a valid date.".into());
    }
    platform_midnight(year, month, day).map(Some)
}

#[cfg(target_os = "linux")]
fn platform_midnight(year: i32, month: i32, day: i32) -> Result<i64, String> {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month - 1;
    tm.tm_mday = day;
    tm.tm_isdst = -1;
    let seconds = unsafe { libc::mktime(&mut tm) };
    if seconds == -1
        || tm.tm_year != year - 1900
        || tm.tm_mon != month - 1
        || tm.tm_mday != day
        || tm.tm_hour != 0
    {
        return Err("Local midnight is unavailable for this date.".into());
    }
    Ok(seconds)
}

#[cfg(target_os = "windows")]
fn platform_midnight(year: i32, month: i32, day: i32) -> Result<i64, String> {
    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        day: i32,
        month: i32,
        year: i32,
        weekday: i32,
        yearday: i32,
        isdst: i32,
    }
    unsafe extern "C" {
        fn _mktime64(time: *mut Tm) -> i64;
    }
    let mut tm = Tm {
        sec: 0,
        min: 0,
        hour: 0,
        day,
        month: month - 1,
        year: year - 1900,
        weekday: 0,
        yearday: 0,
        isdst: -1,
    };
    let seconds = unsafe { _mktime64(&mut tm) };
    if seconds == -1
        || tm.year != year - 1900
        || tm.month != month - 1
        || tm.day != day
        || tm.hour != 0
    {
        return Err("Local midnight is unavailable for this date.".into());
    }
    Ok(seconds)
}

impl Draft {
    fn prepare(&self) -> Result<(Value, String), String> {
        let mut filters = json!({"kind": self.kind.value()});
        let mut labels = vec![self.kind.label().to_string()];
        if self.kind != Kind::Folders {
            let source = self.fields[1].trim();
            if source.len() > 16 * 35 {
                return Err("Enter up to 16 extensions.".into());
            }
            let extensions: Vec<String> = source
                .split(|ch: char| ch.is_whitespace() || ch == ',' || ch == ';')
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            if extensions.len() > 16 {
                return Err("Enter up to 16 extensions.".into());
            }
            if !extensions.is_empty() {
                labels.push(extensions.join(", "));
                filters["extensions"] = json!(extensions);
            }
            if let Some(min) = bytes(&self.fields[3], self.min_unit)? {
                labels.push(format!(
                    "At least {} {}",
                    self.fields[3].trim(),
                    self.min_unit.label()
                ));
                filters["minimumBytes"] = json!(min);
            }
            if let Some(max) = bytes(&self.fields[4], self.max_unit)? {
                labels.push(format!(
                    "At most {} {}",
                    self.fields[4].trim(),
                    self.max_unit.label()
                ));
                filters["maximumBytes"] = json!(max);
            }
        }
        if let Some(since) = local_midnight(&self.fields[2])? {
            labels.push(format!("Modified since {}", self.fields[2].trim()));
            filters["modifiedSince"] = json!(since);
        }
        if self.hidden {
            labels.push("Hidden items included".into());
        }
        Ok((filters, labels.join(" · ")))
    }
}

pub enum SearchViewEvent {
    Close,
    ShowInFolder { parent: String, path: String },
}

#[derive(Default)]
struct RunGate {
    revision: u64,
    token: Option<Arc<AtomicBool>>,
}
impl RunGate {
    fn cancel(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        if let Some(token) = self.token.take() {
            token.store(true, Ordering::Relaxed);
        }
    }
    fn start(&mut self) -> (u64, Arc<AtomicBool>) {
        self.cancel();
        let token = Arc::new(AtomicBool::new(false));
        self.token = Some(token.clone());
        (self.revision, token)
    }
    fn accepts(&self, revision: u64) -> bool {
        self.revision == revision
    }
}

pub struct SearchView {
    scope: PathBuf,
    inputs: Vec<Entity<FindInput>>,
    _subscriptions: Vec<Subscription>,
    draft: Draft,
    gate: RunGate,
    searching: bool,
    result: Option<SearchResult>,
    applied: String,
    applied_query: String,
    error: Option<String>,
}
impl EventEmitter<SearchViewEvent> for SearchView {}
impl Drop for SearchView {
    fn drop(&mut self) {
        self.gate.cancel();
    }
}

impl SearchView {
    pub fn new(scope: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut inputs = Vec::new();
        let mut subscriptions = Vec::new();
        for (index, label) in [
            "File or folder name",
            "Extensions, e.g. .pdf, .png",
            "Modified since (YYYY-MM-DD)",
            "Minimum file size",
            "Maximum file size",
        ]
        .into_iter()
        .enumerate()
        {
            let input = cx.new(|cx| FindInput::new_labeled(String::new(), label, cx));
            let subscription =
                cx.subscribe_in(&input, window, move |this, entity, event, _, cx| {
                    if this.inputs.get(index) != Some(entity) {
                        return;
                    }
                    match event {
                        FindEvent::Changed(value) => {
                            this.draft.fields[index] = value.clone();
                            this.invalidate();
                        }
                        FindEvent::Done => this.run(cx),
                        FindEvent::Dismiss => cx.emit(SearchViewEvent::Close),
                        FindEvent::Active => {}
                    }
                    cx.notify();
                });
            inputs.push(input);
            subscriptions.push(subscription);
        }
        Self {
            scope,
            inputs,
            _subscriptions: subscriptions,
            draft: Draft::default(),
            gate: RunGate::default(),
            searching: false,
            result: None,
            applied: String::new(),
            applied_query: String::new(),
            error: None,
        }
    }

    pub fn focus_query(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs[0].read(cx).focus.clone().focus(window, cx);
    }

    fn invalidate(&mut self) {
        self.gate.cancel();
        self.searching = false;
        self.error = None;
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        self.invalidate();
        let (filters, description) = match self.draft.prepare() {
            Ok(prepared) => prepared,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let query = self.draft.fields[0].clone();
        let folder = self.scope.to_string_lossy().into_owned();
        let hidden = self.draft.hidden;
        let (revision, token) = self.gate.start();
        self.searching = true;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            search_subfolders(&folder, &query, hidden, Some(filters), &token)
        });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |view, cx| {
                if !view.gate.accepts(revision) {
                    return;
                }
                view.searching = false;
                view.gate.token = None;
                match found {
                    Ok(result) => {
                        view.applied_query = view.draft.fields[0].clone();
                        view.applied = description;
                        view.result = Some(result);
                        view.error = None;
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn button(
        id: impl Into<gpui::ElementId>,
        label: impl Into<gpui::SharedString>,
    ) -> gpui::Stateful<gpui::Div> {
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

    fn field(&self, index: usize, label: &'static str) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .child(div().text_xs().text_color(rgb(MUTED)).child(label))
            .child(self.inputs[index].clone())
    }
}

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folder_only = self.draft.kind == Kind::Folders;
        let status = if self.searching {
            "Searching…".to_string()
        } else if let Some(error) = &self.error {
            error.clone()
        } else if let Some(result) = &self.result {
            format!(
                "{} {} for “{}”{}",
                result.hits.len(),
                if result.hits.len() == 1 {
                    "match"
                } else {
                    "matches"
                },
                self.applied_query,
                if result.incomplete {
                    " · Search incomplete"
                } else {
                    ""
                }
            )
        } else {
            "Enter a name to search this folder and its subfolders.".into()
        };
        let rows = self
            .result
            .as_ref()
            .map(|result| {
                result
                    .hits
                    .iter()
                    .enumerate()
                    .map(|(index, hit)| {
                        let name = hit.name.clone();
                        let hidden = name.starts_with('.');
                        let parent = hit.parent.clone();
                        let path = hit.path.clone();
                        div()
                            .id(("search-hit", index))
                            .w_full()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(HOVER)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if hidden {
                                    this.error =
                                        Some("Hidden items are not shown in the file pane.".into());
                                    cx.notify();
                                    return;
                                }
                                cx.emit(SearchViewEvent::ShowInFolder {
                                    parent: parent.clone(),
                                    path: path.clone(),
                                });
                                this.error = None;
                            }))
                            .child(div().text_color(rgb(INK)).child(name))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(hit.parent.clone()),
                            )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        div()
            .size_full()
            .bg(rgb(SIDE))
            .text_color(rgb(INK))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().text_lg().child("Search subfolders"))
                    .child(div().flex_1())
                    .child(
                        Self::button("close-search", "Close")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchViewEvent::Close))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(self.scope.to_string_lossy().into_owned()),
            )
            .child(self.field(0, "Name"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Self::button("search-kind", format!("Type: {}", self.draft.kind.label()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.draft.kind = this.draft.kind.next();
                                this.invalidate();
                                cx.notify();
                            })),
                    )
                    .child(
                        Self::button(
                            "search-hidden",
                            if self.draft.hidden {
                                "Hidden: on"
                            } else {
                                "Hidden: off"
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.draft.hidden = !this.draft.hidden;
                            this.invalidate();
                            cx.notify();
                        })),
                    ),
            )
            .child(self.field(2, "Modified since"))
            .when(!folder_only, |view| {
                view.child(self.field(1, "Extensions")).child(
                    div()
                        .flex()
                        .gap_2()
                        .min_w_0()
                        .child(div().flex_1().child(self.field(3, "Minimum file size")))
                        .child(
                            Self::button("min-unit", self.draft.min_unit.label()).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.draft.min_unit = this.draft.min_unit.next();
                                    this.invalidate();
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(div().flex_1().child(self.field(4, "Maximum file size")))
                        .child(
                            Self::button("max-unit", self.draft.max_unit.label()).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.draft.max_unit = this.draft.max_unit.next();
                                    this.invalidate();
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Self::button("search-run", "Search")
                            .bg(rgb(SELECTED))
                            .text_color(rgb(ACCENT))
                            .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
                    )
                    .when(self.searching, |v| {
                        v.child(
                            Self::button("search-cancel", "Cancel").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.invalidate();
                                    this.error = Some("Search cancelled.".into());
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
            .child(div().border_b_1().border_color(rgb(LINE)))
            .child(
                div()
                    .text_color(rgb(if self.error.is_some() { ACCENT } else { MUTED }))
                    .child(status),
            )
            .when(!self.applied.is_empty() && self.result.is_some(), |v| {
                v.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(self.applied.clone()),
                )
            })
            .child(
                div()
                    .id("search-results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converts_si_bounds_and_local_date() {
        assert_eq!(bytes("2.5", Unit::Kb).unwrap(), Some("2500".into()));
        assert_eq!(bytes("0.001", Unit::Kb).unwrap(), Some("1".into()));
        assert!(bytes("0.001", Unit::Bytes).is_err());
        assert!(bytes("18446744073709551616", Unit::Bytes).is_err());
        assert!(local_midnight("2024-02-30").is_err());
        assert!(local_midnight("2024-02-29").unwrap().is_some());
    }
    #[test]
    fn prepares_existing_filter_contract() {
        let draft = Draft {
            fields: [
                "report".into(),
                ".pdf, .png".into(),
                String::new(),
                "2.5".into(),
                "3".into(),
            ],
            min_unit: Unit::Kb,
            max_unit: Unit::Kb,
            ..Default::default()
        };
        let (filters, _) = draft.prepare().unwrap();
        assert_eq!(filters["minimumBytes"], "2500");
        assert_eq!(filters["maximumBytes"], "3000");
        assert_eq!(filters["extensions"], json!([".pdf", ".png"]));
    }

    #[test]
    fn cancelled_and_superseded_runs_cannot_publish() {
        let mut gate = RunGate::default();
        let (old, old_token) = gate.start();
        let (new, new_token) = gate.start();
        assert!(old_token.load(Ordering::Relaxed));
        assert!(!gate.accepts(old));
        assert!(gate.accepts(new));
        gate.cancel();
        assert!(new_token.load(Ordering::Relaxed));
        assert!(!gate.accepts(new));
    }
}
