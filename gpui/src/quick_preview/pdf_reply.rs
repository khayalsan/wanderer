//! Dormant parent-side admission for one inert PDF page reply. No I/O or rendering.
//!
//! A candidate success envelope consists of four version bytes (`WPR1`), a
//! little-endian `u64` request epoch, then four little-endian `u32` fields:
//! zero-based page index, width, height, and bytes per row. The remainder is
//! exactly tightly packed RGBA8 (four bytes per pixel), without padding or
//! trailing messages. This shape does not authenticate or isolate a renderer;
//! a future transport must independently bound reads before allocating.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const MAGIC: &[u8; 4] = b"WPR1";
const HEADER_BYTES: usize = 28;
const MAX_EDGE: u32 = 3_200;
const MAX_PIXELS: u32 = 4_000_000;
const BYTES_PER_PIXEL: u32 = 4;

pub const MAX_REPLY_BYTES: usize = HEADER_BYTES + MAX_PIXELS as usize * BYTES_PER_PIXEL as usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CannotBegin {
    Busy,
    EpochExhausted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejected {
    NoSuchRequest,
    Cancelled,
    InvalidHeader,
    WrongRequest,
    InvalidDimensions,
    InvalidStride,
    InvalidLength,
}

/// A trusted parent reservation. The child may echo the epoch and page, but
/// cannot manufacture a parent ticket by returning those numbers.
pub struct Request {
    epoch: u64,
    page_index: u32,
    live: Arc<AtomicBool>,
}

impl Request {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn page_index(&self) -> u32 {
        self.page_index
    }

    pub fn is_cancelled(&self) -> bool {
        !self.live.load(Ordering::Relaxed)
    }
}

/// Borrowed checked bytes only; no decoder or allocation.
pub struct Raster<'a> {
    width: u32,
    height: u32,
    row_bytes: u32,
    rgba8: &'a [u8],
}

impl<'a> Raster<'a> {
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn row_bytes(&self) -> u32 {
        self.row_bytes
    }

    pub fn rgba8(&self) -> &'a [u8] {
        self.rgba8
    }
}

#[derive(Default)]
pub struct PageReplies {
    last_epoch: u64,
    reserved: Option<Arc<AtomicBool>>,
}

impl PageReplies {
    /// The parent has already selected the current document and page. This
    /// slot does not open a document, infer its page count, or keep a queue.
    pub fn begin(&mut self, page_index: u32) -> Result<Request, CannotBegin> {
        if self.reserved.is_some() {
            return Err(CannotBegin::Busy);
        }
        let epoch = self
            .last_epoch
            .checked_add(1)
            .ok_or(CannotBegin::EpochExhausted)?;
        let live = Arc::new(AtomicBool::new(true));
        self.last_epoch = epoch;
        self.reserved = Some(live.clone());
        Ok(Request {
            epoch,
            page_index,
            live,
        })
    }

    /// Call on close, navigation, or losing the exact source/page scope.
    /// Cancelling never reports that work has stopped or frees the slot.
    pub fn cancel(&mut self) {
        if let Some(live) = &self.reserved {
            live.store(false, Ordering::Relaxed);
        }
    }

    /// Call from the trusted parent's completion after the exact job actually
    /// settled (success or failure, not just a message from the worker).
    /// `None` represents a settled job with no reply to admit. A returned
    /// raster is not UI authority: recheck modal/document/page scope and
    /// retire old published pixels independently before displaying it.
    pub fn settle<'a>(
        &mut self,
        request: &Request,
        envelope: Option<&'a [u8]>,
    ) -> Result<Option<Raster<'a>>, Rejected> {
        if !self
            .reserved
            .as_ref()
            .is_some_and(|live| Arc::ptr_eq(live, &request.live))
        {
            return Err(Rejected::NoSuchRequest);
        }
        self.reserved.take();
        if request.is_cancelled() {
            return Err(Rejected::Cancelled);
        }
        envelope.map(|frame| admit(request, frame)).transpose()
    }
}

impl Drop for PageReplies {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn field<const N: usize>(header: &[u8], offset: usize) -> Result<[u8; N], Rejected> {
    header
        .get(offset..offset + N)
        .and_then(|value| value.try_into().ok())
        .ok_or(Rejected::InvalidHeader)
}

fn admit<'a>(request: &Request, frame: &'a [u8]) -> Result<Raster<'a>, Rejected> {
    let (header, rgba8) = frame
        .split_at_checked(HEADER_BYTES)
        .ok_or(Rejected::InvalidHeader)?;
    if &field::<4>(header, 0)? != MAGIC {
        return Err(Rejected::InvalidHeader);
    }
    if u64::from_le_bytes(field(header, 4)?) != request.epoch
        || u32::from_le_bytes(field(header, 12)?) != request.page_index
    {
        return Err(Rejected::WrongRequest);
    }
    let width = u32::from_le_bytes(field(header, 16)?);
    let height = u32::from_le_bytes(field(header, 20)?);
    let row_bytes = u32::from_le_bytes(field(header, 24)?);
    if !(1..=MAX_EDGE).contains(&width)
        || !(1..=MAX_EDGE).contains(&height)
        || width
            .checked_mul(height)
            .is_none_or(|pixels| pixels > MAX_PIXELS)
    {
        return Err(Rejected::InvalidDimensions);
    }
    if width.checked_mul(BYTES_PER_PIXEL) != Some(row_bytes) {
        return Err(Rejected::InvalidStride);
    }
    let expected = row_bytes
        .checked_mul(height)
        .and_then(|length| usize::try_from(length).ok())
        .ok_or(Rejected::InvalidLength)?;
    if rgba8.len() != expected {
        return Err(Rejected::InvalidLength);
    }
    Ok(Raster {
        width,
        height,
        row_bytes,
        rgba8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(epoch: u64, page: u32, width: u32, height: u32, stride: u32) -> Vec<u8> {
        let mut header = Vec::from(*MAGIC);
        header.extend_from_slice(&epoch.to_le_bytes());
        for field in [page, width, height, stride] {
            header.extend_from_slice(&field.to_le_bytes());
        }
        assert_eq!(header.len(), HEADER_BYTES);
        header
    }

    fn sample(request: &Request) -> Vec<u8> {
        let mut frame = envelope(request.epoch(), request.page_index(), 2, 1, 8);
        frame.extend_from_slice(&[1, 2, 3, 255, 9, 8, 7, 6]);
        frame
    }

    #[test]
    fn reply_returns_exact_inert_borrow_and_can_only_be_settled_once() {
        let mut replies = PageReplies::default();
        let request = replies.begin(4).unwrap();
        let frame = sample(&request);
        let result = replies.settle(&request, Some(&frame)).unwrap().unwrap();
        assert_eq!(result.dimensions(), (2, 1));
        assert_eq!(result.row_bytes(), 8);
        assert_eq!(result.rgba8(), &frame[HEADER_BYTES..]);
        assert!(std::ptr::eq(result.rgba8(), &frame[HEADER_BYTES..]));
        assert_eq!(
            replies.settle(&request, Some(&frame)).err(),
            Some(Rejected::NoSuchRequest)
        );
    }

    fn reject_bad_envelope(make: impl FnOnce(&Request) -> Vec<u8>, expected: Rejected) {
        let mut replies = PageReplies::default();
        let request = replies.begin(9).unwrap();
        assert_eq!(
            replies.settle(&request, Some(&make(&request))).err(),
            Some(expected)
        );
        assert!(replies.begin(9).is_ok());
    }

    #[test]
    fn rejects_wrong_version_context_and_truncated_or_trailing_bytes() {
        reject_bad_envelope(
            |job| sample(job)[..HEADER_BYTES - 1].to_vec(),
            Rejected::InvalidHeader,
        );
        reject_bad_envelope(
            |job| {
                let mut frame = sample(job);
                frame[3] = b'2';
                frame
            },
            Rejected::InvalidHeader,
        );
        reject_bad_envelope(
            |job| envelope(job.epoch() + 1, job.page_index(), 1, 1, 4),
            Rejected::WrongRequest,
        );
        reject_bad_envelope(
            |job| envelope(job.epoch(), job.page_index() + 1, 1, 1, 4),
            Rejected::WrongRequest,
        );
        reject_bad_envelope(
            |job| {
                let mut frame = sample(job);
                frame.pop();
                frame
            },
            Rejected::InvalidLength,
        );
        reject_bad_envelope(
            |job| {
                let mut frame = sample(job);
                frame.push(0);
                frame
            },
            Rejected::InvalidLength,
        );
    }

    #[test]
    fn validates_both_dimension_caps_checked_shape_and_tightly_packed_stride() {
        for (width, height, stride) in [
            (0, 1, 0),
            (1, 0, 4),
            (MAX_EDGE + 1, 1, 12_804),
            (1, MAX_EDGE + 1, 4),
            (3_200, 1_251, 12_800),
            (u32::MAX, u32::MAX, u32::MAX),
        ] {
            reject_bad_envelope(
                |job| envelope(job.epoch(), job.page_index(), width, height, stride),
                Rejected::InvalidDimensions,
            );
        }
        for stride in [0, 7, 9, u32::MAX] {
            reject_bad_envelope(
                |job| envelope(job.epoch(), job.page_index(), 2, 1, stride),
                Rejected::InvalidStride,
            );
        }

        let mut replies = PageReplies::default();
        let request = replies.begin(2).unwrap();
        let mut frame = envelope(request.epoch(), 2, 3_200, 1_250, 12_800);
        frame.resize(MAX_REPLY_BYTES, 0);
        let raster = replies.settle(&request, Some(&frame)).unwrap().unwrap();
        assert_eq!(raster.dimensions(), (3_200, 1_250));
        assert_eq!(raster.rgba8().len(), 16_000_000);
    }

    #[test]
    fn cancellation_does_not_free_capacity_and_old_ticket_or_frame_cannot_replay() {
        let mut replies = PageReplies::default();
        let old = replies.begin(3).unwrap();
        let old_frame = sample(&old);
        replies.cancel();
        assert!(old.is_cancelled());
        assert_eq!(replies.begin(3).err(), Some(CannotBegin::Busy));
        assert_eq!(
            replies.settle(&old, Some(&old_frame)).err(),
            Some(Rejected::Cancelled)
        );

        let current = replies.begin(3).unwrap();
        assert_ne!(old.epoch(), current.epoch());
        assert!(!current.is_cancelled());
        assert_eq!(
            replies.settle(&old, Some(&old_frame)).err(),
            Some(Rejected::NoSuchRequest)
        );
        assert_eq!(replies.begin(3).err(), Some(CannotBegin::Busy));
        assert_eq!(
            replies.settle(&current, Some(&old_frame)).err(),
            Some(Rejected::WrongRequest)
        );
        assert!(replies.begin(3).is_ok());
    }

    #[test]
    fn foreign_owner_cannot_settle_same_epoch_and_page_but_own_failure_releases() {
        let mut left = PageReplies::default();
        let mut right = PageReplies::default();
        let left_job = left.begin(3).unwrap();
        let right_job = right.begin(3).unwrap();
        assert_eq!(left_job.epoch(), right_job.epoch());
        assert_eq!(
            left.settle(&right_job, Some(&sample(&left_job))).err(),
            Some(Rejected::NoSuchRequest)
        );
        assert_eq!(left.begin(3).err(), Some(CannotBegin::Busy));
        assert!(left.settle(&left_job, None).unwrap().is_none());
        assert!(left.begin(3).is_ok());
        assert!(right.settle(&right_job, Some(&sample(&right_job))).is_ok());
    }

    #[test]
    fn exhausted_epochs_never_wrap_and_drop_revokes_running_ticket() {
        let mut replies = PageReplies {
            last_epoch: u64::MAX - 1,
            reserved: None,
        };
        let request = replies.begin(0).unwrap();
        assert_eq!(request.epoch(), u64::MAX);
        assert!(replies.settle(&request, None).unwrap().is_none());
        assert_eq!(replies.begin(0).err(), Some(CannotBegin::EpochExhausted));

        let open = {
            let mut transient = PageReplies::default();
            transient.begin(0).unwrap()
        };
        assert!(open.is_cancelled());
    }
}
