//! Bounded, append-only receipts for reviewed file batches. Never replay them.
//! The future caller creates and locks the app-private file without following
//! links, and makes the directory entry durable before moving anything.

use serde::{Deserialize, Serialize};
use std::{fs::File, io::{Read, Seek, SeekFrom, Write}};

const MAX_LOG: usize = 8 * 1024 * 1024;
const MAX_LINE: usize = 64 * 1024;
pub(crate) const MAX_BATCH_ITEMS: u32 = 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Identity {
    pub volume: String,
    pub serial: u64,
    pub file_id: [u8; 16],
    pub created: i64,
}
impl Identity {
    fn valid(&self) -> bool {
        !self.volume.is_empty() && self.volume.len() <= 64 && self.file_id != [0; 16]
    }
    pub(super) fn same_volume(&self, other: &Self) -> bool {
        self.volume.eq_ignore_ascii_case(&other.volume) && self.serial == other.serial
    }
    pub(super) fn same_object(&self, other: &Self) -> bool {
        self.same_volume(other) && self.file_id == other.file_id && self.created == other.created
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Revision {
    pub identity: Identity,
    pub size: u64,
    pub change_time: i64,
    pub last_write: i64,
    // A directory's own timestamps do not establish that its subtree is unchanged.
    pub fingerprint: Option<String>,
}
impl Revision {
    fn valid(&self) -> bool { self.identity.valid() && self.fingerprint.as_deref().is_none_or(is_digest) }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MoveIntent {
    pub source: Revision,
    pub source_parent: Identity,
    pub destination_parent: Identity,
    pub source_display: String,
    pub destination_display: String,
}
impl MoveIntent {
    fn valid(&self) -> bool {
        self.source.valid() && self.source_parent.valid() && self.destination_parent.valid()
            && self.source.identity.same_volume(&self.source_parent)
            && self.source.identity.same_volume(&self.destination_parent)
            && bounded(&self.source_display, 33_000) && bounded(&self.destination_display, 33_000)
            && self.source_display != self.destination_display
    }
}
fn is_digest(value: &str) -> bool { value.len() == 64 && value.bytes().all(|c| c.is_ascii_hexdigit()) }
fn bounded(value: &str, max: usize) -> bool { !value.is_empty() && value.len() <= max }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Event {
    Begin { version: u8, plan_digest: String, count: u32 },
    Intent { index: u32, item: MoveIntent },
    Moved { index: u32, destination: Revision },
    Failed { index: u32, reason: String },
    Finish,
    UndoIntent { index: u32 },
    Undone { index: u32, source: Revision },
    UndoFailed { index: u32, reason: String },
}

#[derive(Clone, Debug)]
pub(crate) struct Receipt {
    pub index: u32,
    pub planned: MoveIntent,
    pub at_destination: Revision,
    pub undone: bool,
}

#[derive(Clone, Default)]
struct State {
    count: u32,
    next_item: u32,
    digest: Option<String>,
    finished: bool,
    intent: Option<(u32, MoveIntent)>,
    undo: Option<u32>,
    moved: Vec<Receipt>,
}
impl State {
    fn apply(&mut self, event: &Event) -> Result<(), &'static str> {
        match event {
            Event::Begin { version: 1, plan_digest, count } if self.digest.is_none()
                && (1..=MAX_BATCH_ITEMS).contains(count) && is_digest(plan_digest) => {
                self.count = *count;
                self.digest = Some(plan_digest.clone());
            }
            Event::Intent { index, item } if self.digest.is_some() && !self.finished
                && self.intent.is_none() && *index == self.next_item && *index < self.count
                && item.valid() => { self.intent = Some((*index, item.clone())); }
            Event::Moved { index, destination } if self.intent.as_ref().is_some_and(|(i, intent)| {
                i == index && destination.valid() && intent.source.identity.same_object(&destination.identity)
            }) => {
                let (_, planned) = self.intent.take().ok_or("Missing move intent")?;
                self.moved.push(Receipt { index: *index, planned, at_destination: destination.clone(), undone: false });
                self.next_item += 1;
            }
            Event::Failed { index, reason } if self.intent.as_ref().is_some_and(|(i, _)| i == index)
                && bounded(reason, 1024) => { self.intent = None; self.next_item += 1; }
            Event::Finish if self.digest.is_some() && !self.finished && self.intent.is_none() => {
                // Remaining planned indices are explicitly unattempted.
                self.finished = true;
            }
            Event::UndoIntent { index } if self.finished && self.undo.is_none()
                && self.moved.iter().any(|r| r.index == *index && !r.undone) => { self.undo = Some(*index); }
            Event::Undone { index, source } if self.undo == Some(*index) && source.valid() => {
                let receipt = self.moved.iter_mut().find(|r| r.index == *index && !r.undone
                    && r.at_destination.identity.same_object(&source.identity)).ok_or("Undo identity mismatch")?;
                receipt.undone = true;
                self.undo = None;
            }
            Event::UndoFailed { index, reason } if self.undo == Some(*index) && bounded(reason, 1024) => {
                self.undo = None;
            }
            _ => return Err("Operation journal has an unexpected record"),
        }
        Ok(())
    }
    fn complete_checkpoint(&self) -> bool { self.finished && self.intent.is_none() && self.undo.is_none() }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame { seq: u32, operation: Event }

pub(crate) struct Journal {
    file: File,
    next: u32,
    len: usize,
    state: State,
    poisoned: bool,
}
impl Journal {
    /// Takes an empty, newly created and locked file. The caller must make its
    /// directory entry durable before applying the first filesystem intent.
    pub(crate) fn begin(file: File, plan_digest: String, count: u32) -> Result<Self, String> {
        if file.metadata().map_err(|_| "Operation journal is unavailable")?.len() != 0 {
            return Err("Expected a new operation journal".into());
        }
        let mut log = Self { file, next: 0, len: 0, state: State::default(), poisoned: false };
        log.append(Event::Begin { version: 1, plan_digest, count })?;
        Ok(log)
    }

    /// Read every frame before opening an undo batch on this locked file.
    /// The digest comes from checked backend state, never from the renderer.
    pub(crate) fn reopen(mut file: File, checked_digest: &str) -> Result<Self, String> {
        let (state, next, len) = parse(&mut file)?;
        if !state.complete_checkpoint() || state.digest.as_deref() != Some(checked_digest) {
            return Err("This operation needs review before Undo".into());
        }
        file.seek(SeekFrom::End(0)).map_err(|_| "Operation journal is unavailable")?;
        Ok(Self { file, next, len, state, poisoned: false })
    }

    pub(crate) fn frame_count(&self) -> u32 { self.next }

    pub(crate) fn append(&mut self, operation: Event) -> Result<(), String> {
        if self.poisoned { return Err("This operation needs review before continuing".into()); }
        let mut updated = self.state.clone();
        updated.apply(&operation)?;
        // Never start a physical move with too little room to record its
        // outcome and finish the receipt. If I/O itself fails, leave the
        // intent unpaired and never present it as safe to undo.
        let reserve = if matches!(&operation, Event::Intent { .. } | Event::UndoIntent { .. }) { MAX_LINE } else { 0 };
        let mut line = serde_json::to_vec(&Frame { seq: self.next, operation }).map_err(|_| "Could not encode operation journal")?;
        if line.len() >= MAX_LINE || self.len.saturating_add(line.len() + 1 + reserve) > MAX_LOG {
            return Err("Operation journal limit reached".into());
        }
        line.push(b'\n');
        // Any partial write or sync failure makes the result ambiguous.
        self.poisoned = true;
        self.file.write_all(&line).and_then(|_| self.file.sync_all())
            .map_err(|_| "Operation journal could not be saved; review before continuing")?;
        self.poisoned = false;
        self.state = updated;
        self.len += line.len();
        self.next += 1;
        Ok(())
    }

    /// Receipts are data, not permission to undo. Before each undo first
    /// revalidate both parents, held item identity/revision, and vacant name.
    pub(crate) fn receipts(&self) -> Result<&[Receipt], String> {
        if self.poisoned || !self.state.complete_checkpoint() {
            return Err("This operation needs review before Undo".into());
        }
        Ok(&self.state.moved)
    }
}

fn parse(file: &mut File) -> Result<(State, u32, usize), String> {
    file.seek(SeekFrom::Start(0)).map_err(|_| "Operation journal could not be read")?;
    let mut bytes = Vec::new();
    Read::take(&mut *file, (MAX_LOG + 1) as u64).read_to_end(&mut bytes)
        .map_err(|_| "Operation journal could not be read")?;
    if bytes.is_empty() || bytes.len() > MAX_LOG { return Err("Operation journal is empty or oversized".into()); }
    let mut state = State::default();
    let mut seq = 0;
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        if line.len() > MAX_LINE || line.last() != Some(&b'\n') {
            return Err("Operation journal has an incomplete record".into());
        }
        let frame: Frame = serde_json::from_slice(&line[..line.len() - 1]).map_err(|_| "Invalid operation journal record")?;
        if frame.seq != seq { return Err("Operation journal has a sequence gap".into()); }
        state.apply(&frame.operation)?;
        seq += 1;
    }
    Ok((state, seq, bytes.len()))
}
