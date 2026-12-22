//! Synthetic-only rotation→Review→explicit Save integration. The Browser
//! fixture remains summary-only. Never export this test confirmation gate or
//! change the existing creation-only publisher to accept arbitrary bytes.
use super::*;
use crate::quick_preview::photo_source::frame::publish::{
    CropSaveOutcome, synthetic_transformed_stage_interlock,
};
use std::{
    io::BufReader,
    os::unix::fs::{MetadataExt, symlink},
    path::Path,
};

const NAME: &str = "Checked rotated copy.png";
const RAW_W: u32 = 140;
const RAW_H: u32 = 100;

fn pixel(x: u32, y: u32) -> [u8; 4] {
    [
        (x * 13 + y * 3) as u8,
        (y * 11 + x) as u8,
        (x * 7 + y * 19 + 53) as u8,
        match (x + 2 * y) % 4 {
            0 => 0,  // Nonzero RGB beneath this transparent alpha.
            1 => 81, // Partial alpha, never premultiplied.
            2 => 162,
            _ => 255,
        },
    ]
}

struct Origin(Arc<()>);

struct SyntheticPhoto {
    f: Fixture,
    epoch: PaintEpoch,
    origin: Origin,
    original: Vec<u8>,
}

struct SyntheticConfirmation {
    reviewed: ReviewedCrop,
    epoch: Arc<AtomicBool>,
    origin: Arc<()>,
    leaf: String,
}

impl SyntheticConfirmation {
    /// By value: no clone, automatic save, or repeat from the same review.
    /// This synthetic scope revokes the *same* cancellation flag observed
    /// down through existing O_TMPFILE staging and the final no-replace link.
    fn confirm(
        self,
        origin: &Origin,
        epoch: &PaintEpoch,
        literal: &str,
    ) -> Result<CropSaveOutcome, String> {
        let (reviewed, current) = self.checked(origin, epoch, literal)?;
        reviewed.apply(&current)
    }

    fn checked(
        self,
        origin: &Origin,
        epoch: &PaintEpoch,
        literal: &str,
    ) -> Result<(ReviewedCrop, Arc<AtomicBool>), String> {
        if !Arc::ptr_eq(&self.origin, &origin.0)
            || !Arc::ptr_eq(&self.epoch, &epoch.0)
            || literal != self.leaf
            || self.reviewed.destination().file_name() != Some(literal.as_ref())
        {
            return Err(NOT_PRESENTED.into());
        }
        current_presentation(&self.epoch)?;
        Ok((self.reviewed, self.epoch))
    }
}

impl SyntheticPhoto {
    fn new() -> Self {
        let rgba: Vec<_> = (0..RAW_H)
            .flat_map(|y| (0..RAW_W).flat_map(move |x| pixel(x, y)))
            .collect();
        let original = png(RAW_W, RAW_H, &rgba, true, false);
        Self {
            f: Fixture::new("Original.png", &original),
            epoch: PaintEpoch::synthetic(),
            origin: Origin(Arc::new(())),
            original,
        }
    }

    fn destination(&self) -> std::path::PathBuf {
        self.f.source.with_file_name(NAME)
    }

    fn directory(&self) -> &Path {
        self.f.source.parent().unwrap()
    }

    fn entries(&self) -> usize {
        fs::read_dir(self.directory()).unwrap().count()
    }

    fn prepare(&self) -> Result<SyntheticConfirmation, String> {
        let original = decode(self.f.prepare()).unwrap();
        // EXIF=6 makes the original's visual grid 100×140; rotate the
        // deliberately non-full old selection (12,19,23,31) once clockwise.
        let draft = PhotoCrop::new(ImageBounds::new(RAW_H, RAW_W).unwrap())
            .set_pixel(Field::Width, 23.)
            .unwrap()
            .set_pixel(Field::Height, 31.)
            .unwrap()
            .set_pixel(Field::Left, 12.)
            .unwrap()
            .set_pixel(Field::Top, 19.)
            .unwrap()
            .transform_by(TransformAction::RotateClockwise);
        let crop = draft.crop();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (90, 12, 31, 23));
        let painted = witness(&original, &self.epoch, draft);
        let ready = FrozenRotation::freeze(&original, &self.epoch, painted, draft)?;
        let reviewed = ready.review(original, NAME, &self.epoch.0)?;
        assert_eq!(reviewed.destination(), self.destination());
        Ok(SyntheticConfirmation {
            reviewed,
            epoch: self.epoch.0.clone(),
            origin: self.origin.0.clone(),
            leaf: NAME.into(),
        })
    }

    fn confirm(&self, prepared: SyntheticConfirmation) -> Result<CropSaveOutcome, String> {
        prepared.confirm(&self.origin, &self.epoch, NAME)
    }
}

#[test]
fn transformed_save_creates_exact_private_sibling_only_after_explicit_confirmation() {
    let photo = SyntheticPhoto::new();
    let before = fs::metadata(&photo.f.source).unwrap();
    let prepared = photo.prepare().unwrap();
    assert!(!photo.destination().exists());
    assert_eq!(photo.entries(), 1);
    assert_eq!(
        photo.confirm(prepared).unwrap(),
        CropSaveOutcome::Created(photo.destination())
    );

    let path = photo.destination();
    let meta = fs::symlink_metadata(&path).unwrap();
    assert!(meta.is_file());
    assert_eq!(meta.nlink(), 1);
    assert_eq!(meta.mode() & 0o7777, 0o600);
    assert_eq!(meta.uid(), before.uid());
    assert_eq!(meta.dev(), before.dev());
    assert_ne!(meta.ino(), before.ino());

    let mut png = png::Decoder::new(BufReader::new(fs::File::open(&path).unwrap()))
        .read_info()
        .unwrap();
    assert_eq!(png.info().color_type, png::ColorType::Rgba);
    assert_eq!(png.info().bit_depth, png::BitDepth::Eight);
    assert!(png.info().exif_metadata.is_none());
    let mut bytes = vec![0; png.output_buffer_size().unwrap()];
    let output = png.next_frame(&mut bytes).unwrap();
    assert_eq!((output.width, output.height), (31, 23));
    assert_eq!(output.buffer_size(), bytes.len());
    png.finish().unwrap();

    // Independent raw-space oracle for EXIF clockwise + explicit clockwise.
    let expected: Vec<_> = (12..35)
        .flat_map(|y| (90..121).flat_map(move |x| pixel(RAW_W - 1 - x, RAW_H - 1 - y)))
        .collect();
    assert_eq!(bytes, expected);
    assert!(
        bytes
            .chunks_exact(4)
            .any(|p| p[3] == 0 && p[..3] != [0, 0, 0])
    );
    assert!(
        bytes
            .chunks_exact(4)
            .any(|p| p[3] == 81 && p[..3] != [0, 0, 0])
    );
    assert_eq!(fs::read(&photo.f.source).unwrap(), photo.original);
    let after = fs::metadata(&photo.f.source).unwrap();
    let snapshot = |m: &fs::Metadata| {
        (
            m.dev(),
            m.ino(),
            m.nlink(),
            m.mode(),
            m.size(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    };
    assert_eq!(snapshot(&before), snapshot(&after));
    assert_eq!(photo.entries(), 2);

    // The first receipt was consumed. A new Review of the occupied name
    // cannot provide a replacement permit either.
    let published = fs::read(&path).unwrap();
    assert!(photo.prepare().is_err());
    assert_eq!(fs::read(&path).unwrap(), published);
}

#[test]
fn transformed_save_abandonment_cancellation_and_wrong_confirmation_create_nothing() {
    let photo = SyntheticPhoto::new();
    let other_origin = Origin(Arc::new(()));
    let other_epoch = PaintEpoch::synthetic();
    drop(photo.prepare().unwrap()); // Review dismissed without Save.
    assert_eq!(photo.entries(), 1);
    for (origin, epoch, name) in [
        (&other_origin, &photo.epoch, NAME),
        (&photo.origin, &other_epoch, NAME),
        (&photo.origin, &photo.epoch, "Different.png"),
        (&photo.origin, &photo.epoch, "./Checked rotated copy.png"),
    ] {
        let pending = photo.prepare().unwrap();
        assert!(pending.confirm(origin, epoch, name).is_err());
        assert_eq!(photo.entries(), 1);
    }
    let pending = photo.prepare().unwrap();
    photo.epoch.invalidate();
    assert!(photo.confirm(pending).is_err());
    assert_eq!(photo.entries(), 1);
    assert_eq!(fs::read(&photo.f.source).unwrap(), photo.original);
}

#[test]
fn transformed_save_never_replaces_a_late_file_or_dangling_sibling_link() {
    let photo = SyntheticPhoto::new();
    let path = photo.destination();
    let pending = photo.prepare().unwrap();
    // Deterministic race witness: another actor occupies a name accepted
    // by Review before explicit confirmation. Do not remove or replace it.
    assert!(!path.exists());
    fs::write(&path, b"synthetic late occupant").unwrap();
    let identity = fs::metadata(&path).unwrap().ino();
    assert!(photo.confirm(pending).is_err());
    assert_eq!(fs::metadata(&path).unwrap().ino(), identity);
    assert_eq!(fs::read(&path).unwrap(), b"synthetic late occupant");
    assert_eq!(photo.entries(), 2);
    assert_eq!(fs::read(&photo.f.source).unwrap(), photo.original);

    let photo = SyntheticPhoto::new();
    let path = photo.destination();
    let missing = photo.directory().join("Missing.png");
    let pending = photo.prepare().unwrap();
    symlink(&missing, &path).unwrap();
    let link_id = fs::symlink_metadata(&path).unwrap().ino();
    assert!(photo.confirm(pending).is_err());
    assert_eq!(fs::symlink_metadata(&path).unwrap().ino(), link_id);
    assert_eq!(fs::read_link(&path).unwrap(), missing);
    assert!(!missing.exists());
    assert_eq!(photo.entries(), 2);
}

#[test]
fn transformed_save_refuses_replaced_original_and_moved_parent() {
    let photo = SyntheticPhoto::new();
    let pending = photo.prepare().unwrap();
    let moved = photo.f.source.with_file_name("Moved original.png");
    fs::rename(&photo.f.source, &moved).unwrap();
    fs::write(&photo.f.source, &photo.original).unwrap();
    assert_ne!(
        fs::metadata(&photo.f.source).unwrap().ino(),
        fs::metadata(&moved).unwrap().ino()
    );
    assert!(photo.confirm(pending).is_err());
    assert_eq!(fs::read(&moved).unwrap(), photo.original);
    assert_eq!(fs::read(&photo.f.source).unwrap(), photo.original);
    assert!(!photo.destination().exists());
    assert_eq!(photo.entries(), 2);

    let photo = SyntheticPhoto::new();
    let pending = photo.prepare().unwrap();
    let moved_parent = photo.directory().with_file_name("Moved parent");
    fs::rename(photo.directory(), &moved_parent).unwrap();
    fs::create_dir(photo.directory()).unwrap();
    fs::write(&photo.f.source, &photo.original).unwrap();
    assert!(photo.confirm(pending).is_err());
    assert_eq!(
        fs::read(moved_parent.join("Original.png")).unwrap(),
        photo.original
    );
    assert_eq!(fs::read(&photo.f.source).unwrap(), photo.original);
    assert!(!photo.destination().exists());
    assert!(!moved_parent.join(NAME).exists());
    assert_eq!(photo.entries(), 1);
    assert_eq!(fs::read_dir(moved_parent).unwrap().count(), 1);
}

#[test]
fn transformed_save_interlocks_after_anonymous_staging_but_before_link() {
    for cancel_after_stage in [true, false] {
        let photo = SyntheticPhoto::new();
        let prepared = photo.prepare().unwrap();
        assert_eq!(photo.entries(), 1);
        let (reviewed, current) = prepared.checked(&photo.origin, &photo.epoch, NAME).unwrap();
        synthetic_transformed_stage_interlock(reviewed, &current, cancel_after_stage);
        assert_eq!(photo.entries(), if cancel_after_stage { 1 } else { 2 });
        assert_eq!(fs::read(&photo.f.source).unwrap(), photo.original);
    }
}
