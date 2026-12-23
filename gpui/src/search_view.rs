//! Checked scoped search and explicitly saved presets in the GPUI workspace.
use crate::find_input::{FindEvent, FindInput};
use chrono::Datelike;
#[path = "search_calendar.rs"]
mod calendar;
#[path = "search_result_controls.rs"]
mod result_controls;
#[path = "search_type_segments.rs"]
mod segments;
use gpui::{
    ClickEvent, Context, Entity, EventEmitter, FocusHandle, Render, Subscription, Window, div,
    prelude::*, px, rgb,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wanderer_gpui::indexed_search;
#[cfg(target_os = "linux")]
use wanderer_gpui::saved_searches::{BoundRoster, Preset};
use wanderer_gpui::saved_searches::{Presets, SavedSearchStore, SearchDraft};
use wanderer_gpui::search::{SearchMode, SearchResult, search_with_mode};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
enum Kind {
    #[default]
    Any,
    Files,
    Folders,
}
impl Kind {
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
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

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    fields: [String; 5], // query, extensions, modified date, minimum, maximum
    kind: Kind,
    min_unit: Unit,
    max_unit: Unit,
    hidden: bool,
    #[serde(default, skip_serializing_if = "names_mode")]
    mode: SearchMode,
}

fn names_mode(mode: &SearchMode) -> bool {
    *mode == SearchMode::Names
}

fn query_label(mode: SearchMode) -> &'static str {
    match mode {
        SearchMode::Names => "File or folder name",
        SearchMode::Contents => "Text in files",
    }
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
    calendar::parse_iso(value)?
        .map(|date| platform_midnight(date.year(), date.month() as i32, date.day() as i32))
        .transpose()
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
    fn unfiltered_kind(&self) -> Kind {
        match self.mode {
            SearchMode::Names => Kind::Any,
            SearchMode::Contents => Kind::Files,
        }
    }

    fn has_filter_draft(&self) -> bool {
        self.kind != self.unfiltered_kind()
            || self.fields[1..].iter().any(|field| !field.is_empty())
            || self.min_unit != Unit::default()
            || self.max_unit != Unit::default()
            || self.hidden
    }

    fn clear_filters(&mut self) -> bool {
        if !self.has_filter_draft() {
            return false;
        }
        self.kind = self.unfiltered_kind();
        for field in &mut self.fields[1..] {
            field.clear();
        }
        self.min_unit = Unit::default();
        self.max_unit = Unit::default();
        // Both native Search dialogs start with hidden inclusion off.
        self.hidden = false;
        true
    }

    fn prepare(&self) -> Result<(Value, String), String> {
        let mut filters = json!({"kind": self.kind.value()});
        let mut labels = vec![match self.mode {
            SearchMode::Names => self.kind.label().to_string(),
            SearchMode::Contents => "Contents · local text files".into(),
        }];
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

impl SearchDraft for Draft {
    fn valid_preset(&self) -> bool {
        let limits = [512, 560, 10, 24, 24];
        self.fields
            .iter()
            .zip(limits)
            .all(|(value, limit)| value.len() <= limit && !value.chars().any(char::is_control))
            && self.prepare().is_ok_and(|(filters, _)| {
                wanderer_gpui::search::validate(self.mode, &self.fields[0], Some(filters)).is_ok()
            })
    }
}

pub enum SearchViewEvent {
    Close,
    ShowInFolder {
        parent: String,
        path: String,
        directory: bool,
    },
    RevealIndexed(indexed_search::Hit),
    #[cfg(target_os = "linux")]
    RemoveRosterPreset(u64),
}

enum ViewResult {
    Scoped(SearchResult),
    Indexed(indexed_search::Results),
}

impl ViewResult {
    fn count(&self) -> usize {
        match self {
            Self::Scoped(r) => r.hits.len(),
            Self::Indexed(r) => r.hits.len(),
        }
    }

    fn incomplete(&self) -> bool {
        match self {
            Self::Scoped(r) => r.incomplete,
            Self::Indexed(r) => r.incomplete,
        }
    }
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

#[cfg(target_os = "linux")]
#[derive(Default)]
struct AllPresets {
    open: bool,
    revision: u64,
    roster: Option<BoundRoster<Draft>>,
    review: Option<Preset<Draft>>,
}

#[cfg(target_os = "linux")]
impl AllPresets {
    fn reset_review(&mut self) {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("saved search revisions exhausted");
        self.review = None;
    }

    fn close(&mut self) {
        self.reset_review();
        self.open = false;
        self.roster = None;
    }
}

#[cfg(target_os = "linux")]
fn plain_preset_click(event: &gpui::ClickEvent, window: &Window) -> bool {
    window.is_visible()
        && window.is_window_active()
        && matches!(event, gpui::ClickEvent::Mouse(click)
            if click.down.button == gpui::MouseButton::Left
                && click.up.button == gpui::MouseButton::Left
                && click.down.click_count == 1
                && click.up.click_count == 1
                && !click.down.first_mouse
                && !click.down.modifiers.modified()
                && !click.up.modifiers.modified())
}

pub struct SearchView {
    scope: PathBuf,
    indexed: bool,
    inputs: Vec<Entity<FindInput>>,
    _subscriptions: Vec<Subscription>,
    draft: Draft,
    type_segments: segments::TypeSegments,
    clear_filters_focus: FocusHandle,
    calendar: Option<calendar::Calendar>,
    date_anchor: calendar::DateAnchor,
    date_issue: Option<String>,
    gate: RunGate,
    searching: bool,
    result: Option<result_controls::Batch>,
    result_scroll: gpui::ScrollHandle,
    result_press: Option<result_controls::ResultPress>,
    applied: String,
    applied_query: String,
    error: Option<String>,
    submitted: Option<Draft>,
    presets_open: bool,
    preset_store: Option<SavedSearchStore>,
    presets_loaded: bool,
    presets_busy: bool,
    presets: Option<Presets<Draft>>,
    preset_name: String,
    removing_preset: Option<String>,
    preset_message: Option<String>,
    #[cfg(target_os = "linux")]
    all_presets: AllPresets,
}
impl EventEmitter<SearchViewEvent> for SearchView {}
impl Drop for SearchView {
    fn drop(&mut self) {
        self.gate.cancel();
    }
}

impl SearchView {
    pub fn new(
        scope: PathBuf,
        indexed: bool,
        profile_home: Option<&std::path::Path>,
        reduce_motion: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut inputs = Vec::new();
        let mut subscriptions = Vec::new();
        for (index, label) in [
            "File or folder name",
            "Extensions, e.g. .pdf, .png",
            "Modified since (YYYY-MM-DD)",
            "Minimum file size",
            "Maximum file size",
            "Saved search name",
        ]
        .into_iter()
        .enumerate()
        {
            let input = cx.new(|cx| FindInput::new_labeled(String::new(), label, cx));
            let subscription =
                cx.subscribe_in(&input, window, move |this, entity, event, window, cx| {
                    if this.inputs.get(index) != Some(entity) {
                        return;
                    }
                    if index == 5 {
                        match event {
                            FindEvent::Changed(value) => {
                                this.preset_name = value.clone();
                                this.preset_message = None;
                            }
                            FindEvent::Done => this.save_preset(cx),
                            FindEvent::Dismiss => {
                                this.presets_open = false;
                                #[cfg(target_os = "linux")]
                                this.all_presets.close();
                            }
                            FindEvent::Active => {}
                        }
                        cx.notify();
                        return;
                    }
                    match event {
                        FindEvent::Changed(value) => {
                            this.draft.fields[index] = value.clone();
                            if index == 2 {
                                this.date_issue = None;
                            }
                            this.invalidate();
                        }
                        FindEvent::Done if index == 2 => {
                            this.date_issue = local_midnight(&this.draft.fields[2]).err();
                        }
                        FindEvent::Done => this.run(window, cx),
                        FindEvent::Dismiss => {
                            if !this.dismiss_calendar(window, cx) {
                                cx.emit(SearchViewEvent::Close);
                            }
                        }
                        FindEvent::Active => {}
                    }
                    cx.notify();
                });
            inputs.push(input);
            subscriptions.push(subscription);
        }
        subscriptions.push(cx.observe_window_activation(window, |this, window, _| {
            if !window.is_window_active() {
                this.cancel_result_press();
                #[cfg(target_os = "linux")]
                this.all_presets.reset_review();
            }
        }));
        subscriptions.push(cx.observe_window_bounds(window, |this, _, _| {
            this.cancel_result_press();
            #[cfg(target_os = "linux")]
            this.all_presets.reset_review();
        }));
        subscriptions.push(cx.observe_window_visibility(window, |this, _, _, _| {
            this.cancel_result_press();
            #[cfg(target_os = "linux")]
            this.all_presets.reset_review();
        }));
        Self {
            scope,
            indexed,
            inputs,
            _subscriptions: subscriptions,
            draft: Draft::default(),
            type_segments: segments::TypeSegments::new(reduce_motion, cx),
            clear_filters_focus: cx.focus_handle().tab_stop(false),
            calendar: None,
            date_anchor: Default::default(),
            date_issue: None,
            gate: RunGate::default(),
            searching: false,
            result: None,
            result_scroll: Default::default(),
            result_press: None,
            applied: String::new(),
            applied_query: String::new(),
            error: None,
            submitted: None,
            presets_open: false,
            preset_store: SavedSearchStore::for_user(profile_home),
            presets_loaded: false,
            presets_busy: false,
            presets: None,
            preset_name: String::new(),
            removing_preset: None,
            preset_message: None,
            #[cfg(target_os = "linux")]
            all_presets: AllPresets::default(),
        }
    }

    pub fn focus_query(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs[0].read(cx).focus.clone().focus(window, cx);
    }

    pub(super) fn reveal_revision(&self) -> Option<u64> {
        self.result
            .as_ref()
            .filter(|batch| !self.searching && self.gate.accepts(batch.revision()))
            .map(result_controls::Batch::revision)
    }

    pub(super) fn report_reveal_failure(&mut self, cx: &mut Context<Self>) {
        self.error = Some("This search result changed or is hidden in its folder.".into());
        cx.notify();
    }

    fn invalidate(&mut self) {
        #[cfg(target_os = "linux")]
        self.all_presets.reset_review();
        self.cancel_result_press();
        self.gate.cancel();
        self.searching = false;
        self.error = None;
    }

    fn clear_filters_available(&self) -> bool {
        self.calendar.is_none() && !self.searching && !self.presets_open
    }

    fn clear_filter_draft(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let owned = match event {
            ClickEvent::Keyboard(_) => self.clear_filters_focus.is_focused(window),
            ClickEvent::Mouse(mouse) => {
                mouse.down.button == gpui::MouseButton::Left
                    && mouse.up.button == gpui::MouseButton::Left
                    && !mouse.down.first_mouse
                    && !mouse.down.modifiers.modified()
            }
            ClickEvent::Touch(_) => false,
        };
        if !window.is_window_active()
            || !owned
            || event.modifiers().modified()
            || !self.clear_filters_available()
        {
            return;
        }
        // A held/repeated activation must remain here after the first clear.
        // The button stays mounted even when pristine; no implicit query
        // focus or routing into a search/result action on a later key event.
        self.clear_filters_focus.focus(window, cx);
        if !self.draft.clear_filters() {
            return;
        }
        for input in &self.inputs[1..=4] {
            input.update(cx, |input, cx| input.replace_value(String::new(), cx));
        }
        self.type_segments.reset();
        self.date_issue = None;
        // Same as an ordinary draft edit: previous results may remain
        // painted, but no longer carry a current reveal receipt.
        // The previous submitted preset is not rebuilt from this draft.
        self.invalidate();
        cx.notify();
    }

    fn change_mode(&mut self, mode: SearchMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.mode != mode {
            self.calendar = None;
            self.invalidate();
            self.draft.mode = mode;
            self.type_segments.reset();
            if mode == SearchMode::Contents {
                self.draft.kind = Kind::Files;
            }
            self.result = None;
            self.submitted = None;
            self.applied.clear();
            self.applied_query.clear();
            self.preset_message = None;
            self.removing_preset = None;
            self.presets_open = false;
            self.inputs[0].update(cx, |input, cx| input.set_label(query_label(mode), cx));
            self.focus_query(window, cx);
            cx.notify();
        }
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.is_some() {
            return;
        }
        self.return_result_focus_to_query(window, cx);
        self.preset_message = None;
        self.presets_open = false;
        self.removing_preset = None;
        self.invalidate();
        let (filters, description) = match self.draft.prepare() {
            Ok(prepared) => prepared,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let submitted = self.draft.clone();
        let query = self.draft.fields[0].clone();
        let folder = self.scope.to_string_lossy().into_owned();
        let hidden = self.draft.hidden;
        let mode = self.draft.mode;
        let indexed = self.indexed;
        let (revision, token) = self.gate.start();
        self.searching = true;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            if indexed {
                indexed_search::search(&query, Some(filters), &token).map(ViewResult::Indexed)
            } else {
                search_with_mode(&folder, mode, &query, hidden, Some(filters), &token)
                    .map(ViewResult::Scoped)
            }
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
                        view.result = Some(result_controls::Batch::new(revision, result, cx));
                        view.result_scroll = Default::default();
                        view.submitted = (!view.indexed).then_some(submitted);
                        view.error = None;
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_presets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.return_result_focus_to_query(window, cx);
        self.cancel_result_press();
        self.presets_open = !self.presets_open;
        #[cfg(target_os = "linux")]
        self.all_presets.close();
        self.removing_preset = None;
        cx.notify();
        if !self.presets_open || self.presets_loaded || self.presets_busy {
            return;
        }
        let Some(store) = self.preset_store.clone() else {
            self.preset_message = Some("Saved searches are unavailable.".into());
            return;
        };
        self.presets_busy = true;
        let task = cx
            .background_executor()
            .spawn(async move { store.load::<Draft>() });
        cx.spawn(async move |view, cx| {
            let outcome = task.await;
            let _ = view.update(cx, |view, cx| {
                view.presets_busy = false;
                match outcome {
                    Ok(records) => {
                        view.presets = records;
                        view.presets_loaded = true;
                    }
                    Err(_) => {
                        view.preset_message = Some("Saved searches could not be read.".into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_preset(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if self.all_presets.open {
            return;
        }
        if self.presets_busy
            || !self.presets_loaded
            || self.searching
            || self.removing_preset.is_some()
        {
            return;
        }
        let Some(draft) = self.submitted.clone() else {
            return;
        };
        let Some(store) = self.preset_store.clone() else {
            return;
        };
        let before = self.presets.clone();
        let mut after = before.clone().unwrap_or_default();
        if let Err(message) = after.add(self.scope.clone(), &self.preset_name, draft) {
            self.preset_message = Some(message);
            cx.notify();
            return;
        }
        self.persist_presets(store, before, after, "Search saved.", cx);
    }

    fn ask_remove_preset(&mut self, name: String, cx: &mut Context<Self>) {
        if !self.presets_busy && self.presets_loaded && self.presets_open {
            self.preset_message = None;
            self.removing_preset = Some(name);
            cx.notify();
        }
    }

    fn remove_preset(&mut self, cx: &mut Context<Self>) {
        if self.presets_busy || !self.presets_open || !self.presets_loaded {
            return;
        }
        let Some(name) = self.removing_preset.take() else {
            return;
        };
        let Some(store) = self.preset_store.clone() else {
            return;
        };
        let before = self.presets.clone();
        let Some(mut after) = before.clone() else {
            return;
        };
        if after.remove(&self.scope, &name) {
            self.persist_presets(store, before, after, "Saved search removed.", cx);
        } else {
            self.preset_message = Some("That saved search is no longer available.".into());
            cx.notify();
        }
    }

    fn persist_presets(
        &mut self,
        store: SavedSearchStore,
        before: Option<Presets<Draft>>,
        after: Presets<Draft>,
        success: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.presets_busy = true;
        self.preset_message = None;
        let task = cx
            .background_executor()
            .spawn(async move { (store.save(before.as_ref(), &after), after) });
        cx.spawn(async move |view, cx| {
            let (outcome, after) = task.await;
            let _ = view.update(cx, |view, cx| {
                view.presets_busy = false;
                if outcome.is_ok() {
                    view.presets = Some(after);
                    view.preset_message = Some(success.into());
                } else {
                    view.preset_message =
                        Some("Couldn’t change saved searches. Reopen Search to reload.".into());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_preset(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.presets_busy || self.removing_preset.is_some() {
            return;
        }
        let Some(draft) = self
            .presets
            .as_ref()
            .and_then(|records| records.in_folder(&self.scope).nth(index))
            .map(|entry| entry.draft.clone())
        else {
            return;
        };
        self.invalidate();
        self.result = None;
        self.applied.clear();
        self.applied_query.clear();
        self.submitted = None;
        for (i, value) in draft.fields.iter().enumerate() {
            self.inputs[i].update(cx, |input, cx| input.replace_value(value.clone(), cx));
        }
        self.inputs[0].update(cx, |input, cx| input.set_label(query_label(draft.mode), cx));
        self.draft = draft;
        self.type_segments.reset();
        self.calendar = None;
        self.date_issue = None;
        self.presets_open = false;
        self.preset_message = Some("Loaded. Select Search to run it.".into());
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn open_all_presets(&mut self, cx: &mut Context<Self>) {
        if self.indexed
            || !self.presets_open
            || self.presets_busy
            || self.removing_preset.is_some()
            || self.searching
        {
            return;
        }
        let Some(store) = self.preset_store.clone() else {
            return;
        };
        self.all_presets.close();
        self.all_presets.open = true;
        let revision = self.all_presets.revision;
        self.presets_busy = true;
        self.preset_message = None;
        let task = cx
            .background_executor()
            .spawn(async move { store.load_bound::<Draft>() });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.presets_busy = false;
                if view.presets_open
                    && view.all_presets.open
                    && view.all_presets.revision == revision
                {
                    match result {
                        Ok(roster) => {
                            view.presets = roster.as_ref().map(|r| r.data().clone());
                            view.all_presets.roster = roster;
                            view.presets_loaded = true;
                            if view.all_presets.roster.is_none() {
                                view.preset_message = Some("No saved searches.".into());
                            }
                        }
                        Err(_) => {
                            view.preset_message = Some("Saved searches could not be read.".into())
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    pub(super) fn commit_roster_remove(&mut self, revision: u64, cx: &mut Context<Self>) {
        if self.indexed
            || self.searching
            || self.presets_busy
            || !self.presets_open
            || !self.all_presets.open
            || self.all_presets.revision != revision
        {
            return;
        }
        let (Some(store), Some(roster), Some(target)) = (
            self.preset_store.clone(),
            self.all_presets.roster.take(),
            self.all_presets.review.take(),
        ) else {
            return;
        };
        self.all_presets.reset_review();
        self.presets_busy = true;
        self.preset_message = None;
        let task = cx
            .background_executor()
            .spawn(async move { store.remove_bound(&roster, &target) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.presets_busy = false;
                match result {
                    Ok(after) => {
                        view.presets = Some(after);
                        view.preset_message = Some(
                            "Saved search removed. Refresh the list to manage another.".into(),
                        );
                    }
                    Err(_) => {
                        view.presets = None;
                        view.presets_loaded = false;
                        view.preset_message = Some(
                            "Couldn’t remove the saved search. Refresh the list and review again."
                                .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn all_preset_panel(&self, cx: &Context<Self>) -> gpui::Div {
        let palette = crate::workspace_palette::get(cx);
        let revision = self.all_presets.revision;
        let rows = self
            .all_presets
            .roster
            .as_ref()
            .map(|r| r.data().entries())
            .unwrap_or(&[]);
        let review = self.all_presets.review.as_ref();
        let editable = !self.presets_busy && !self.searching && review.is_none();
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Self::button(cx, "presets-current-folder", "This folder").on_click(
                            cx.listener(|this, _, _, cx| {
                                if !this.presets_busy {
                                    this.all_presets.close();
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child("All folders"),
                    )
                    .when(editable && self.all_presets.roster.is_none(), |bar| {
                        bar.child(
                            Self::button(cx, "presets-refresh-roster", "Refresh list")
                                .on_click(cx.listener(|this, _, _, cx| this.open_all_presets(cx))),
                        )
                    }),
            )
            .when(self.presets_busy, |body| body.child("Working…"))
            .when_some(review, |body, target| {
                body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .child(format!("Remove “{}” from saved searches?", target.name)),
                        )
                        .child(div().text_xs().child(target.root.display().to_string()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child("Files won’t change."),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    Self::button(cx, "cancel-roster-removal", "Cancel").on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.all_presets.reset_review();
                                            cx.notify();
                                        }),
                                    ),
                                )
                                .child(
                                    Self::button(
                                        cx,
                                        format!("confirm-roster-{revision}"),
                                        "Remove saved search",
                                    )
                                    .text_color(rgb(palette.warning()))
                                    .on_click(cx.listener(
                                        move |this, event, window, cx| {
                                            if plain_preset_click(event, window)
                                                && this.all_presets.revision == revision
                                                && this.all_presets.review.is_some()
                                            {
                                                cx.emit(SearchViewEvent::RemoveRosterPreset(
                                                    revision,
                                                ));
                                            }
                                        },
                                    )),
                                ),
                        ),
                )
            })
            .when(editable && self.all_presets.roster.is_some(), |body| {
                body.child(
                    div()
                        .id("all-preset-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows.iter().enumerate().map(|(i, entry)| {
                            let target = entry.clone();
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .border_b_1()
                                .border_color(rgb(palette.line))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().truncate().child(entry.name.clone()))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(rgb(palette.muted))
                                                .child(entry.root.display().to_string()),
                                        ),
                                )
                                .child(
                                    Self::button(
                                        cx,
                                        format!("review-roster-{revision}-{i}"),
                                        "Remove…",
                                    )
                                    .aria_label(format!(
                                        "Remove {} from {}",
                                        entry.name,
                                        entry.root.display()
                                    ))
                                    .on_click(cx.listener(
                                        move |this, event, window, cx| {
                                            if !plain_preset_click(event, window)
                                                || this.presets_busy
                                                || this.searching
                                                || !this.presets_open
                                                || !this.all_presets.open
                                                || this.all_presets.revision != revision
                                                || this.all_presets.review.is_some()
                                            {
                                                return;
                                            }
                                            this.all_presets.reset_review();
                                            this.all_presets.review = Some(target.clone());
                                            cx.notify();
                                        },
                                    )),
                                )
                        })),
                )
            })
    }

    fn preset_panel(&self, cx: &Context<Self>) -> gpui::Div {
        #[cfg(target_os = "linux")]
        if self.all_presets.open {
            return self.all_preset_panel(cx);
        }
        let palette = crate::workspace_palette::get(cx);
        let editing = self.removing_preset.is_some();
        let ready = self.presets_loaded && !self.presets_busy && !editing;
        let rows: Vec<_> = self
            .presets
            .iter()
            .flat_map(|data| data.in_folder(&self.scope))
            .collect();
        let body = div().flex().flex_col();
        #[cfg(target_os = "linux")]
        let body = body.when(ready && !self.searching, |body| {
            body.child(Self::button(cx, "open-all-search-presets", "All folders")
                .on_click(cx.listener(|this, _, _, cx| this.open_all_presets(cx))))
        });
        body
            .when(self.presets_busy, |body| {
                body.child(if self.presets_loaded {
                    "Updating saved searches…"
                } else {
                    "Loading saved searches…"
                })
            })
            .when_some(self.removing_preset.as_ref(), |body, name| {
                body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child(format!(
                                    "Remove “{name}” from saved searches? Files won’t change."
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    Self::button(cx, "cancel-remove-saved-search", "Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.removing_preset = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Self::button(
                                        cx,
                                        "confirm-remove-saved-search",
                                        "Remove saved search",
                                    )
                                    .text_color(rgb(palette.warning()))
                                    .on_click(cx.listener(|this, _, _, cx| this.remove_preset(cx))),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .id("saved-search-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(ready && rows.is_empty(), |list| {
                        list.child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child("No saved searches for this folder."),
                        )
                    })
                    .children(rows.into_iter().enumerate().map(|(index, entry)| {
                        let label = entry.name.clone();
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .border_b_1()
                            .border_color(rgb(palette.line))
                            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                            .when(ready, |row| {
                                row.child(
                                    Self::button(cx, ("load-search", index), "Load")
                                        .aria_label(format!("Load {label}"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.load_preset(index, cx)
                                        })),
                                )
                                .child(
                                    Self::button(cx, ("remove-search", index), "Remove")
                                        .aria_label(format!("Remove {label}"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.ask_remove_preset(label.clone(), cx)
                                        })),
                                )
                            })
                    })),
            )
    }

    fn button(
        cx: &gpui::App,
        id: impl Into<gpui::ElementId>,
        label: impl Into<gpui::SharedString>,
    ) -> gpui::Stateful<gpui::Div> {
        let palette = crate::workspace_palette::get(cx);
        div()
            .id(id)
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(palette.file_hover)))
            .child(label.into())
    }

    fn clear_filters_button(&self, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let palette = crate::workspace_palette::get(cx);
        let enabled = self.clear_filters_available() && self.draft.has_filter_draft();
        Self::button(cx, "clear-search-filters", "Clear filters")
            .role(gpui::Role::Button)
            .track_focus(&self.clear_filters_focus)
            .focus_visible(|style| style.bg(rgb(palette.control_hover)))
            .when(!enabled, |button| {
                button
                    .cursor_default()
                    .text_color(rgb(palette.muted))
                    .aria_description(if self.clear_filters_available() {
                        "No filters to clear"
                    } else {
                        "Clear filters is unavailable here"
                    })
            })
            .on_click(cx.listener(|this, event, window, cx| {
                this.clear_filter_draft(event, window, cx)
            }))
    }

    fn field(&self, cx: &gpui::App, index: usize, label: &'static str) -> gpui::Div {
        let palette = crate::workspace_palette::get(cx);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .child(div().text_xs().text_color(rgb(palette.muted)).child(label))
            .child(self.inputs[index].clone())
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::workspace_palette::get(cx);
        let contents = self.draft.mode == SearchMode::Contents;
        let folder_only = self.draft.kind == Kind::Folders;
        let status = if self.searching {
            "Searching…".to_string()
        } else if let Some(error) = &self.error {
            error.clone()
        } else if let Some(batch) = &self.result {
            let result = batch.result();
            format!(
                "{} {} for “{}”{}{}",
                result.count(),
                if result.count() == 1 {
                    "match"
                } else {
                    "matches"
                },
                self.applied_query,
                if result.incomplete() {
                    " · Search incomplete"
                } else {
                    ""
                },
                if self.reveal_revision().is_none() {
                    " · Run Search to refresh"
                } else {
                    ""
                },
            )
        } else {
            if self.indexed {
                "Enter part of an indexed file or folder name.".into()
            } else if contents {
                "Searches supported local text files. Linked folders and nested mounts are skipped."
                    .into()
            } else {
                "Enter a name to search this folder and its subfolders.".into()
            }
        };
        let rows = self.result_rows(window, cx);
        let result_frame = self.result.as_ref().map_or(0, result_controls::Batch::revision);
        let calendar = self.calendar_popup(window, cx);
        div()
            .size_full()
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.cancel_result_press()))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, _| {
                if event.keystroke.key != "enter" || event.keystroke.modifiers.modified() {
                    this.cancel_result_press();
                }
            }))
            .on_modifiers_changed(cx.listener(|this, event: &gpui::ModifiersChangedEvent, _, _| {
                if event.modifiers.modified() {
                    this.cancel_result_press();
                }
            }))
            .on_key_up(cx.listener(Self::search_result_key_up))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.calendar.is_none() {
                    cx.emit(SearchViewEvent::Close);
                    cx.stop_propagation();
                } else if this.search_result_key(event, window, cx)
                    || this.search_draft_key(event, window, cx)
                {
                    cx.stop_propagation();
                } else {
                    this.search_calendar_key(event, window, cx);
                }
            }))
            .bg(rgb(palette.inspector))
            .text_color(rgb(palette.ink))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().text_lg().child(if self.indexed { crate::title_toolbar::indexed_search_label() } else { "Search subfolders" }))
                    .child(div().flex_1())
                    .child(
                        Self::button(cx, "close-search", "Close")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchViewEvent::Close))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                                        .child(if self.indexed {
                        "Uses the operating system’s filename index. Does not scan unindexed folders.".to_owned()
                    } else { self.scope.to_string_lossy().into_owned() }),
            )
            .child(self.field(cx, 0, if contents { "Text" } else { "Name" }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .when(!self.indexed, |row| row.child(
                        div()
                            .id("search-mode")
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette.control_border))
                            .children(
                                [
                                    (SearchMode::Names, "Names"),
                                    (SearchMode::Contents, "Contents"),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(index, (mode, label))| {
                                    Self::button(cx, ("search-mode", index), label)
                                        .role(gpui::Role::Button)
                                        .aria_selected(self.draft.mode == mode)
                                        .when(self.draft.mode == mode, |button| {
                                            button.bg(rgb(palette.accent_soft)).text_color(rgb(palette.accent))
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.change_mode(mode, window, cx)
                                        }))
                                }),
                            ),
                    ))
                    .when(!contents, |row| row.child(self.type_selector(window, cx)))
                    .when(!self.indexed, |row| row.child(
                        Self::button(cx,
                            "search-hidden",
                            if self.draft.hidden {
                                "Hidden: on"
                            } else {
                                "Hidden: off"
                            },
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.return_result_focus_to_query(window, cx);
                            this.draft.hidden = !this.draft.hidden;
                            this.invalidate();
                            cx.notify();
                        })),
                    )),
            )
            .child(self.modified_field(cx))
            .when(!folder_only, |view| {
                view.child(self.field(cx, 1, "Extensions")).child(
                    div()
                        .flex()
                        .gap_2()
                        .min_w_0()
                        .child(div().flex_1().child(self.field(cx, 3, "Minimum file size")))
                        .child(
                            Self::button(cx, "min-unit", self.draft.min_unit.label()).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.return_result_focus_to_query(window, cx);
                                    this.draft.min_unit = this.draft.min_unit.next();
                                    this.invalidate();
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(div().flex_1().child(self.field(cx, 4, "Maximum file size")))
                        .child(
                            Self::button(cx, "max-unit", self.draft.max_unit.label()).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.return_result_focus_to_query(window, cx);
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
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Self::button(cx, "search-run", "Search")
                            .bg(rgb(palette.accent_soft))
                            .text_color(rgb(palette.accent))
                            .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
                    )
                    .child(self.clear_filters_button(cx))
                    .when(!self.indexed, |row| row.child(
                        Self::button(cx,
                            "show-saved-searches",
                            if self.presets_open {
                                "Search results"
                            } else {
                                "Saved searches"
                            },
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_presets(window, cx))),
                    ))
                    .when(self.searching, |v| {
                        v.child(
                            Self::button(cx, "search-cancel", "Cancel").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.invalidate();
                                    this.error = Some("Search cancelled.".into());
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
            .child(div().border_b_1().border_color(rgb(palette.line)))
            .when_some(self.preset_message.clone(), |body, message| {
                body.child(div().text_xs().text_color(rgb(palette.muted)).child(message))
            })
            .when(self.presets_open, |body| body.child(self.preset_panel(cx)))
            .when(!self.presets_open, |body| {
                body.child(
                    div()
                        .text_color(rgb(if self.error.is_some() { palette.accent } else { palette.muted }))
                        .child(status),
                )
                .when(!self.applied.is_empty() && self.result.is_some(), |view| {
                    view.child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(self.applied.clone()),
                    )
                })
                .child(
                    div()
                        .id(("search-results", result_frame))
                        .track_scroll(&self.result_scroll)
                        .on_scroll(cx.listener(|this, _, _, _| this.cancel_result_press()))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows),
                )
            })
            .children(calendar)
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
    fn clearing_filters_only_returns_to_the_current_mode_defaults() {
        for (mode, configured_kind, default_kind) in [
            (SearchMode::Names, Kind::Folders, Kind::Any),
            (SearchMode::Contents, Kind::Files, Kind::Files),
        ] {
            let mut draft = Draft {
                fields: ["report", ".pdf, .png", "2024-06-12", "2.5", "3"].map(String::from),
                kind: configured_kind,
                min_unit: Unit::Kb,
                max_unit: Unit::Gb,
                hidden: true,
                mode,
            };
            let submitted = draft.clone();
            assert!(draft.clear_filters());
            assert_eq!(draft.mode, mode);
            assert_eq!(draft.kind, default_kind);
            assert_eq!(draft.fields, ["report", "", "", "", ""].map(String::from));
            assert_eq!((draft.min_unit, draft.max_unit), (Unit::Mb, Unit::Mb));
            assert!(!draft.hidden);
            assert!(submitted.hidden && submitted.fields[4] == "3");
            let pristine = draft.clone();
            assert!(!draft.clear_filters());
            assert_eq!(draft, pristine);
        }
    }

    #[test]
    fn an_unfilled_nondefault_unit_is_still_a_resettable_draft() {
        let mut draft = Draft {
            max_unit: Unit::Gb,
            ..Default::default()
        };
        assert!(draft.clear_filters());
        assert_eq!(draft, Draft::default());
    }

    #[test]
    fn existing_name_presets_load_without_mode_and_contents_remembers_its_mode() {
        let json = json!({
            "fields": ["report", "", "", "", ""], "kind": "Any",
            "min_unit": "Mb", "max_unit": "Mb", "hidden": false
        });
        let names: Draft = serde_json::from_value(json.clone()).unwrap();
        assert!(names.valid_preset());
        assert_eq!(names.mode, SearchMode::Names);
        assert_eq!(serde_json::to_value(&names).unwrap(), json);
        let contents = Draft {
            kind: Kind::Files,
            mode: SearchMode::Contents,
            ..names
        };
        assert!(contents.valid_preset());
        assert_eq!(serde_json::to_value(&contents).unwrap()["mode"], "contents");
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
