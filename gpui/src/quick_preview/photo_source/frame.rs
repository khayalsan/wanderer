//! Dormant Linux crop foundation. The only constructor consumes the exact
//! raster read by PreparedSource and decodes it with the existing fixed
//! PNG/JPEG GPUI path. It cannot pair a receipt with caller-supplied pixels.
//! This module does not install a preview handler, populate the app cache,
//! reread source bytes, or authorize a write.
use super::{PreparedSource, SourceReceipt};
pub(in crate::quick_preview) mod publish;
use crate::{
    image_preview,
    photo_crop::{ImageSize, PhotoCrop},
    photo_pixels::{Layout, PixelError, Plane, transform_crop},
    photo_png::{AlphaMode, PngError, encode_png_limited},
    quick_preview::{
        Data,
        details_photo::{MAX_PIXELS, MAX_SIDE, cheap_png_metadata},
    },
};
use gpui::{Image, ImageFormat, RenderImage, SvgRenderer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const UNSUPPORTED: &str = "Crop requires one supported PNG or JPEG frame.";
const TOO_LARGE: &str = "This photo is too large to crop.";
const STOPPED: &str = "Photo decoding stopped.";
const DECODE: &str = "This photo could not be decoded.";
const CROP_STOPPED: &str = "Photo crop stopped.";
const INVALID_CROP: &str = "This crop does not match the photo.";
const CROP_FAILED: &str = "This crop could not be prepared.";
const MAX_PROPOSAL_BYTES: usize = 20 * 1024 * 1024;

fn checkpoint(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(STOPPED.into())
    } else {
        Ok(())
    }
}

fn within_frame_budget(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_SIDE
        && height <= MAX_SIDE
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

/// Unpublished, generated PNG bound to its exact original oriented frame.
/// No output path, byte accessor, or publication authority.
pub(in crate::quick_preview) struct CropProposal {
    original: BoundFrame,
    draft: PhotoCrop,
    png: Vec<u8>,
}

impl CropProposal {
    pub(in crate::quick_preview) fn draft(&self) -> PhotoCrop {
        self.draft
    }

    pub(in crate::quick_preview) fn encoded_len(&self) -> usize {
        self.png.len()
    }

    /// Observational only; this result does not authorize any file action.
    pub(in crate::quick_preview) fn revalidate(&self) -> Result<(), String> {
        self.original.revalidate()
    }
}

/// An immutable, direct GPUI frame tied to this one original preview read.
/// Keep the wrapper, rather than a detached Arc or a pathname, for any future
/// crop session. Neither its frame nor revalidation is a publication permit.
pub(in crate::quick_preview) struct BoundFrame {
    receipt: SourceReceipt,
    frame: Arc<RenderImage>,
}

impl BoundFrame {
    pub(in crate::quick_preview) fn frame(&self) -> &Arc<RenderImage> {
        &self.frame
    }

    /// Observational source/parent revalidation only, never data I/O.
    pub(in crate::quick_preview) fn revalidate(&self) -> Result<(), String> {
        self.receipt.revalidate()
    }

    /// Consume the bound frame, not an external pixel or byte payload. The
    /// crop is a checked geometry value in the original visual grid (after
    /// embedded orientation). Nothing is saved and contents are not reread.
    ///
    /// At most one 16 MB held BGRA plane, one 16 MB transformed BGRA plane,
    /// and a 20 MiB encoded result are live logically. The encoder also uses
    /// a swizzle row (<=8192 B), scanlines, chunk/DEFLATE state, and potentially
    /// overlapping old/new output allocations during growth. This is not a
    /// process cap; other frame references, GPU and allocator costs are extra.
    /// The proposal retains only the original and encoded payload, not the
    /// intermediate crop. No worker scheduling or admission is done here.
    pub(in crate::quick_preview) fn propose_crop(
        self,
        draft: PhotoCrop,
        cancel: &AtomicBool,
    ) -> Result<CropProposal, String> {
        let cancelled = || cancel.load(Ordering::Relaxed);
        if cancelled() {
            return Err(CROP_STOPPED.into());
        }
        if self.frame.frame_count() != 1 {
            return Err(INVALID_CROP.into());
        }
        let size = self.frame.size(0);
        let width = u32::try_from(size.width.0).map_err(|_| INVALID_CROP)?;
        let height = u32::try_from(size.height.0).map_err(|_| INVALID_CROP)?;
        let source_size = ImageSize { width, height };
        let crop = draft.crop();
        if !within_frame_budget(width, height) || !within_frame_budget(crop.width, crop.height) {
            return Err(TOO_LARGE.into());
        }
        if draft.source_size() != source_size {
            return Err(INVALID_CROP.into());
        }
        let bytes = self.frame.as_bytes(0).ok_or(INVALID_CROP)?;
        // The held receipt checks the source identity and parent, not bytes.
        self.revalidate()?;
        let cropped = transform_crop(
            Plane {
                size: source_size,
                layout: Layout::Bgra8,
                bytes,
            },
            draft,
            cancelled,
        )
        .map_err(|error| match error {
            PixelError::Cancelled => CROP_STOPPED,
            PixelError::AllocationUnavailable => CROP_FAILED,
            PixelError::BudgetExceeded => TOO_LARGE,
            _ => INVALID_CROP,
        })?;
        // The fixed GPUI source preserved straight alpha, including RGB
        // under zero alpha. The encoder adds no copied source metadata.
        let png = encode_png_limited(&cropped, AlphaMode::Straight, MAX_PROPOSAL_BYTES, cancelled)
            .map_err(|error| match error {
                PngError::Cancelled => CROP_STOPPED,
                PngError::OutputTooLarge => TOO_LARGE,
                _ => CROP_FAILED,
            })?;
        drop(cropped);
        if cancelled() {
            return Err(CROP_STOPPED.into());
        }
        self.revalidate()?;
        // Observes cancellation through this checkpoint. Neither this nor
        // the metadata recheck locks future changes after return.
        if cancelled() {
            return Err(CROP_STOPPED.into());
        }
        Ok(CropProposal {
            original: self,
            draft,
            png,
        })
    }
}

impl PreparedSource {
    /// Consume one original held read and create one direct oriented frame.
    /// Encoded content is at most 4 MiB; the source and returned frame are
    /// bounded to 2048 per side and 4 MP. The returned BGRA plane is at most
    /// 16 MB. These are per-buffer bounds, not a peak-memory guarantee:
    /// codec state, orientation and RGBA conversion may hold extra storage.
    /// There is no cache or automatic admission here. A future caller must
    /// allow only one worker and account for retained frames and GPU storage.
    ///
    /// The existing locked GPUI decoder applies embedded orientation exactly
    /// once, then swaps R/B without premultiplying. There is no user-input
    /// callback or supplied frame; SvgRenderer is unused for these formats.
    pub(in crate::quick_preview) fn decode_frame(
        self,
        renderer: SvgRenderer,
        cancel: &AtomicBool,
    ) -> Result<BoundFrame, String> {
        checkpoint(cancel)?;
        let (mime, probe) = image_preview::format(&self.0.source).ok_or(UNSUPPORTED)?;
        let (data, receipt) = self.read()?;
        let Data::Raster { bytes, png } = data else {
            return Err(UNSUPPORTED.into());
        };
        checkpoint(cancel)?;
        if bytes.len() as u64 > image_preview::MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        if png != (mime == "image/png") {
            return Err(UNSUPPORTED.into());
        }
        let (width, height) = probe(&bytes).ok_or(UNSUPPORTED)?;
        if !within_frame_budget(width, height) {
            return Err(TOO_LARGE.into());
        }
        let format = if png {
            // Reuse the proven Details metadata admission before GPUI's
            // decoder can expand compressed ancillary content.
            cheap_png_metadata(&bytes, cancel)?;
            ImageFormat::Png
        } else {
            ImageFormat::Jpeg
        };
        checkpoint(cancel)?;
        let frame = Image::from_bytes(format, bytes)
            .to_image_data(renderer)
            .map_err(|_| DECODE)?;
        // The decoder itself is synchronous; cancellation suppresses success
        // before/after it, not mid-codec. No frame is retained on failure.
        checkpoint(cancel)?;
        if frame.frame_count() != 1 {
            return Err(UNSUPPORTED.into());
        }
        let size = frame.size(0);
        let post_width = u32::try_from(size.width.0).map_err(|_| UNSUPPORTED)?;
        let post_height = u32::try_from(size.height.0).map_err(|_| UNSUPPORTED)?;
        let actual = (post_width, post_height);
        if !within_frame_budget(post_width, post_height)
            || (actual != (width, height) && actual != (height, width))
            || frame.as_bytes(0).map(|bytes| bytes.len())
                != Some(post_width as usize * post_height as usize * 4)
        {
            return Err(UNSUPPORTED.into());
        }
        // Reject observed replacements during decode as well as read.
        receipt.revalidate()?;
        checkpoint(cancel)?;
        Ok(BoundFrame { receipt, frame })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        photo_crop::{Field, ImageBounds, TransformAction},
        workspace_paths_linux as paths,
    };
    use std::{borrow::Cow, fs, io::Cursor, path::PathBuf};

    fn png(width: u32, height: u32, pixels: &[u8], orientation: bool, compressed: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut info = png::Info::with_size(width, height);
        info.color_type = png::ColorType::Rgba;
        info.bit_depth = png::BitDepth::Eight;
        if orientation {
            // Valid TIFF byte-order and one EXIF Orientation=6 (rotate CW).
            info.exif_metadata = Some(Cow::Borrowed(&[
                0x49, 0x49, 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0,
                0, 0, 0,
            ]));
        }
        let mut encoder = png::Encoder::with_info(&mut out, info).unwrap();
        if compressed {
            encoder
                .add_ztxt_chunk("Comment".into(), "Small benign test note".into())
                .unwrap();
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(pixels).unwrap();
        writer.finish().unwrap();
        out
    }

    struct Fixture {
        _root: tempfile::TempDir,
        home: PathBuf,
        source: PathBuf,
    }

    impl Fixture {
        fn new(leaf: &str, bytes: &[u8]) -> Self {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("Home");
            let folder = home.join("Photos");
            fs::create_dir_all(&folder).unwrap();
            let source = folder.join(leaf);
            fs::write(&source, bytes).unwrap();
            Self {
                _root: root,
                home,
                source,
            }
        }

        fn prepare(&self) -> PreparedSource {
            PreparedSource::bind(
                &self.home,
                &self.source,
                &paths::regular_file(&self.source).unwrap(),
            )
            .unwrap()
        }
    }

    fn decode(prepared: PreparedSource) -> Result<BoundFrame, String> {
        prepared.decode_frame(SvgRenderer::new(Arc::new(())), &AtomicBool::new(false))
    }

    fn decode_proposal(proposal: &CropProposal) -> Vec<u8> {
        let mut reader = png::Decoder::new(Cursor::new(&proposal.png))
            .read_info()
            .unwrap();
        let info = reader.info();
        let crop = proposal.draft().crop();
        assert_eq!((info.width, info.height), (crop.width, crop.height));
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        assert!(info.exif_metadata.is_none());
        assert!(info.animation_control.is_none());
        let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
        assert_eq!(
            reader.next_frame(&mut bytes).unwrap().buffer_size(),
            bytes.len()
        );
        bytes
    }

    #[test]
    fn retains_original_oriented_rgba_in_one_exact_bgra_frame() {
        let rgba: [[u8; 4]; 6] = [
            [31, 11, 57, 0],
            [88, 12, 13, 64],
            [62, 3, 92, 87],
            [91, 49, 9, 211],
            [81, 77, 13, 255],
            [62, 91, 67, 33],
        ];
        let bytes = png(2, 3, rgba.as_flattened(), true, false);
        let fixture = Fixture::new("Oriented.png", &bytes);
        let bound = decode(fixture.prepare()).unwrap();
        let frame = bound.frame();
        assert_eq!(frame.frame_count(), 1);
        assert_eq!((frame.size(0).width.0, frame.size(0).height.0), (3, 2));
        let expected: Vec<_> = [4, 2, 0, 5, 3, 1]
            .into_iter()
            .flat_map(|index| {
                let [r, g, b, a] = rgba[index];
                [b, g, r, a]
            })
            .collect();
        assert_eq!(frame.as_bytes(0).unwrap(), expected);
        let draft = PhotoCrop::new(ImageBounds::new(3, 2).unwrap())
            .transform_by(TransformAction::FlipVertical)
            .set_pixel(Field::Width, 2.)
            .unwrap()
            .set_pixel(Field::Left, 1.)
            .unwrap();
        let proposal = bound.propose_crop(draft, &AtomicBool::new(false)).unwrap();
        assert_eq!(proposal.draft(), draft);
        assert_eq!(proposal.revalidate(), Ok(()));
        assert!((1..=MAX_PROPOSAL_BYTES).contains(&proposal.encoded_len()));
        assert_eq!(
            decode_proposal(&proposal),
            [rgba[3], rgba[1], rgba[2], rgba[0]].concat()
        );
        assert_eq!(fs::read(&fixture.source).unwrap(), bytes);
        assert_eq!(
            fs::read_dir(fixture.source.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn jpeg_uses_the_fixed_decoder_and_applies_embedded_orientation_once() {
        // Synthetic 12×8 red/blue JPEG, EXIF Orientation=6. Embedded hex
        // avoids a runtime encoder, additional crate or fixture-file path.
        let hex = concat!(
            "ffd8ffe000104a46494600010100000100010000ffe100224578696600004d4d002a00000008000101120003",
            "000000010006000000000000ffdb004300020101020101020202020202020203050303030303060404030507",
            "0607070706070708090b0908080a0807070a0d0a0a0b0c0c0c0c07090e0f0d0c0e0b0c0c0cffdb0043010202",
            "02030303060303060c0807080c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c",
            "0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0cffc00011080008000c03011100021101031101ffc40015000101",
            "00000000000000000000000000000708ffc4001a1000010501000000000000000000000000000204073683b3",
            "ffc4001501010100000000000000000000000000000905ffc4001a1100010501000000000000000000000000",
            "000305083783b3ffda000c03010002110311003f008fa4aa4bdcfa24a11aac76edb82a261256b871c7ba4140",
            "ae0519ffd9",
        );
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|start| u8::from_str_radix(&hex[start..start + 2], 16).unwrap())
            .collect();
        let fixture = Fixture::new("Oriented.jpg", &bytes);
        let bound = decode(fixture.prepare()).unwrap();
        let frame = bound.frame();
        assert_eq!(frame.frame_count(), 1);
        assert_eq!((frame.size(0).width.0, frame.size(0).height.0), (8, 12));
        let bgra = frame.as_bytes(0).unwrap();
        let top = &bgra[(1 * 8 + 4) * 4..(1 * 8 + 5) * 4];
        let bottom = &bgra[(10 * 8 + 4) * 4..(10 * 8 + 5) * 4];
        assert!(top[2] > 180 && top[0] < 100 && top[3] == 255, "{top:?}");
        assert!(
            bottom[0] > 180 && bottom[2] < 100 && bottom[3] == 255,
            "{bottom:?}"
        );
        let expected: Vec<_> = [10, 11]
            .into_iter()
            .flat_map(|y| bgra[(y * 8 + 4) * 4..(y * 8 + 7) * 4].chunks_exact(4))
            .flat_map(|px| [px[2], px[1], px[0], px[3]])
            .collect();
        let draft = PhotoCrop::new(ImageBounds::new(8, 12).unwrap())
            .set_pixel(Field::Width, 3.)
            .unwrap()
            .set_pixel(Field::Height, 2.)
            .unwrap()
            .set_pixel(Field::Left, 4.)
            .unwrap()
            .set_pixel(Field::Top, 10.)
            .unwrap();
        let proposal = bound.propose_crop(draft, &AtomicBool::new(false)).unwrap();
        assert_eq!(decode_proposal(&proposal), expected);
        assert_eq!(proposal.revalidate(), Ok(()));
        assert_eq!(fs::read(&fixture.source).unwrap(), bytes);
    }

    #[test]
    fn rejects_both_dimension_limits_and_compressed_png_metadata() {
        for (width, height) in [(2049, 1), (2001, 2000)] {
            let bytes = png(
                width,
                height,
                &vec![0; width as usize * height as usize * 4],
                false,
                false,
            );
            let fixture = Fixture::new("Larger.png", &bytes);
            assert!(matches!(decode(fixture.prepare()), Err(err) if err == TOO_LARGE));
        }
        let bytes = png(1, 1, &[10, 20, 30, 255], false, true);
        let fixture = Fixture::new("Compressed metadata.png", &bytes);
        assert!(matches!(decode(fixture.prepare()), Err(err) if err.contains("unsupported")));
    }

    #[test]
    fn cancellation_and_same_bytes_replacement_cannot_yield_a_new_frame() {
        let bytes = png(1, 1, &[10, 20, 30, 255], false, false);
        let fixture = Fixture::new("Original.png", &bytes);
        let cancelled = fixture
            .prepare()
            .decode_frame(SvgRenderer::new(Arc::new(())), &AtomicBool::new(true));
        assert!(matches!(cancelled, Err(err) if err == STOPPED));

        let bound = decode(fixture.prepare()).unwrap();
        let prepared = fixture.prepare();
        fs::rename(
            &fixture.source,
            fixture.source.with_file_name("Replaced.png"),
        )
        .unwrap();
        fs::write(&fixture.source, &bytes).unwrap();
        assert!(decode(prepared).is_err());
        assert!(bound.revalidate().is_err());
        // The old immutable pixels do not change even when its receipt is stale.
        assert_eq!(bound.frame().as_bytes(0), Some(&[30, 20, 10, 255][..]));
    }

    #[test]
    fn crop_refuses_wrong_grid_cancel_and_replaced_source() {
        let bytes = png(1, 1, &[10, 20, 30, 255], false, false);
        let fixture = Fixture::new("Original.png", &bytes);
        let draft = PhotoCrop::new(ImageBounds::new(1, 1).unwrap());
        let wrong_grid = PhotoCrop::new(ImageBounds::new(1, 2).unwrap());
        let ready = AtomicBool::new(false);
        let cancelled = AtomicBool::new(true);
        let bound = decode(fixture.prepare()).unwrap();
        assert!(matches!(bound.propose_crop(wrong_grid, &ready), Err(err) if err == INVALID_CROP));
        let bound = decode(fixture.prepare()).unwrap();
        assert!(matches!(bound.propose_crop(draft, &cancelled), Err(err) if err == CROP_STOPPED));

        let bound = decode(fixture.prepare()).unwrap();
        let proposed = decode(fixture.prepare())
            .unwrap()
            .propose_crop(draft, &ready)
            .unwrap();
        fs::rename(
            &fixture.source,
            fixture.source.with_file_name("Replaced.png"),
        )
        .unwrap();
        fs::write(&fixture.source, &bytes).unwrap();
        assert!(bound.propose_crop(draft, &ready).is_err());
        assert!(proposed.revalidate().is_err());
        assert_eq!(fs::read(&fixture.source).unwrap(), bytes);
        assert_eq!(
            fs::read_dir(fixture.source.parent().unwrap())
                .unwrap()
                .count(),
            2
        );
    }
}
