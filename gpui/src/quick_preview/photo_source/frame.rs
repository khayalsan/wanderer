//! Linux crop foundation. A bound frame is tied to the exact checked raster
//! via the fixed PNG/JPEG GPUI path, never to externally supplied pixels.
//! A frame or proposal alone grants no authority to publish.
use super::{PreparedSource, SourceReceipt};
pub(in crate::quick_preview) mod opener;
#[allow(
    dead_code,
    reason = "dormant until a checked transformed viewport is integrated"
)]
mod projection;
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

struct Admission {
    dimensions: (u32, u32),
    format: ImageFormat,
}

impl Admission {
    fn check(
        data: &Data,
        format: image_preview::Format,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        checkpoint(cancel)?;
        let Data::Raster { bytes, png } = data else {
            return Err(UNSUPPORTED.into());
        };
        if bytes.len() as u64 > image_preview::MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        let (mime, probe) = format;
        if *png != (mime == "image/png") {
            return Err(UNSUPPORTED.into());
        }
        let (width, height) = probe(bytes).ok_or(UNSUPPORTED)?;
        if !within_frame_budget(width, height) {
            return Err(TOO_LARGE.into());
        }
        let format = if *png {
            // Refuse compressed ancillary metadata before invoking GPUI's codec.
            cheap_png_metadata(bytes, cancel)?;
            ImageFormat::Png
        } else {
            ImageFormat::Jpeg
        };
        checkpoint(cancel)?;
        Ok(Self {
            dimensions: (width, height),
            format,
        })
    }

    fn accepts(&self, frame: &RenderImage) -> bool {
        if frame.frame_count() != 1 {
            return false;
        }
        let size = frame.size(0);
        let (Ok(width), Ok(height)) = (u32::try_from(size.width.0), u32::try_from(size.height.0))
        else {
            return false;
        };
        let (original_width, original_height) = self.dimensions;
        within_frame_budget(width, height)
            && ((width, height) == self.dimensions
                || (width, height) == (original_height, original_width))
            && frame.as_bytes(0).map(|bytes| bytes.len())
                == Some(width as usize * height as usize * 4)
    }
}

fn decode_image(
    source: &Image,
    renderer: SvgRenderer,
    cancel: &AtomicBool,
) -> Result<Arc<RenderImage>, String> {
    checkpoint(cancel)?;
    let result = source.to_image_data(renderer).map_err(|_| DECODE.into());
    // The decoder is synchronous; suppress a result observed after cancellation.
    checkpoint(cancel)?;
    result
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
        let format = image_preview::format(&self.0.source).ok_or(UNSUPPORTED)?;
        let (data, receipt) = self.read()?;
        let admission = Admission::check(&data, format, cancel)?;
        let Data::Raster { bytes, .. } = data else {
            return Err(UNSUPPORTED.into());
        };
        let frame = decode_image(
            &Image::from_bytes(admission.format, bytes),
            renderer,
            cancel,
        )?;
        if !admission.accepts(&frame) {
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
    mod native_vault;
    mod rotated_scene;
    use super::*;
    use crate::{
        photo_crop::{Field, ImageBounds, TransformAction},
        workspace_paths_linux as paths,
    };
    use std::{borrow::Cow, fs, io::Cursor, path::PathBuf};

    pub(super) fn png(
        width: u32,
        height: u32,
        pixels: &[u8],
        orientation: bool,
        compressed: bool,
    ) -> Vec<u8> {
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

    pub(super) struct Fixture {
        _root: tempfile::TempDir,
        home: PathBuf,
        pub(super) source: PathBuf,
    }

    impl Fixture {
        pub(super) fn new(leaf: &str, bytes: &[u8]) -> Self {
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

        pub(super) fn prepare(&self) -> PreparedSource {
            PreparedSource::bind(
                &self.home,
                &self.source,
                &paths::regular_file(&self.source).unwrap(),
            )
            .unwrap()
        }
    }

    pub(super) fn decode(prepared: PreparedSource) -> Result<BoundFrame, String> {
        prepared.decode_frame(SvgRenderer::new(Arc::new(())), &AtomicBool::new(false))
    }

    fn observed_row(fixture: &Fixture) -> crate::navigation::Row {
        let metadata = fs::metadata(&fixture.source).unwrap();
        crate::navigation::Row {
            kind: crate::navigation::Kind::File,
            name: fixture.source.file_name().unwrap().to_str().unwrap().into(),
            path: fixture.source.clone(),
            size: Some(metadata.len()),
            modified: Some(
                metadata
                    .modified()
                    .unwrap()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        }
    }

    fn opened(fixture: &Fixture, row: &crate::navigation::Row) -> opener::OpenerPhoto {
        crate::quick_preview::RASTER_READS.with(|reads| reads.set(0));
        let result = opener::read_opener_photo(
            &fixture.home,
            row,
            SvgRenderer::new(Arc::new(())),
            &AtomicBool::new(false),
        )
        .unwrap();
        crate::quick_preview::RASTER_READS.with(|reads| assert_eq!(reads.get(), 1));
        result
    }

    pub(super) fn decode_proposal(proposal: &CropProposal) -> Vec<u8> {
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
        let opener::OpenerPhoto::Checked(checked) = opened(&fixture, &observed_row(&fixture))
        else {
            panic!("strict opener image");
        };
        let image = checked.image();
        assert_eq!((image.size(0).width.0, image.size(0).height.0), (3, 2));
        assert_eq!(image.as_bytes(0).unwrap(), expected);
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
        let opener::OpenerPhoto::Checked(checked) = opened(&fixture, &observed_row(&fixture))
        else {
            panic!("strict JPEG opener image");
        };
        let image = checked.image();
        assert_eq!((image.size(0).width.0, image.size(0).height.0), (8, 12));
        assert_eq!(image.as_bytes(0).unwrap(), bgra);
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
    fn exact_original_projection_matches_png_proposal_at_every_transform() {
        use crate::photo_crop::Transform;

        // The decoder first applies EXIF=6 to this asymmetric 3×2 photo.
        let raw = [
            [11, 21, 31, 0],
            [12, 22, 32, 99],
            [13, 23, 33, 255],
            [14, 24, 34, 26],
            [15, 25, 35, 0],
            [16, 26, 36, 243],
        ];
        let source = png(3, 2, raw.as_flattened(), true, false);
        let f = Fixture::new("Original.png", &source);
        let original = decode(f.prepare()).unwrap();
        let to_bgra = |[r, g, b, a]: [u8; 4]| [b, g, r, a];
        let mut oriented = vec![
            vec![raw[3], raw[0]],
            vec![raw[4], raw[1]],
            vec![raw[5], raw[2]],
        ];
        let original_bgra: Vec<_> = oriented
            .iter()
            .flatten()
            .copied()
            .flat_map(to_bgra)
            .collect();
        let base = PhotoCrop::new(ImageBounds::new(2, 3).unwrap());
        let mut rotated = base;
        crate::quick_preview::RASTER_READS.with(|reads| reads.set(0));
        for turns in 0..4 {
            for flip_x in [false, true] {
                for flip_y in [false, true] {
                    let projection = Transform {
                        turns,
                        flip_x,
                        flip_y,
                    };
                    let mut displayed = oriented.clone();
                    let mut draft = rotated;
                    if flip_x {
                        displayed.iter_mut().for_each(|row| row.reverse());
                        draft = draft.transform_by(TransformAction::FlipHorizontal);
                    }
                    if flip_y {
                        displayed.reverse();
                        draft = draft.transform_by(TransformAction::FlipVertical);
                    }

                    let (generation, request) = original.request_projection(projection);
                    let projected = original.project_full(request).unwrap();
                    let pixels = original.projection_pixels(&generation, &projected).unwrap();
                    assert_eq!(pixels.layout(), Layout::Bgra8);
                    assert_eq!(
                        pixels.size(),
                        ImageSize {
                            width: displayed[0].len() as u32,
                            height: displayed.len() as u32,
                        }
                    );
                    let bgra: Vec<_> = displayed
                        .iter()
                        .flatten()
                        .copied()
                        .flat_map(to_bgra)
                        .collect();
                    assert_eq!(pixels.as_bytes(), bgra);
                    assert_eq!(original.frame().as_bytes(0), Some(original_bgra.as_slice()));

                    // Materialize only the exact lower-right subrectangle.
                    // The independent pixel oracle above controls both color and geometry.
                    let proposal = decode(f.prepare())
                        .unwrap()
                        .propose_crop(
                            draft
                                .set_pixel(Field::Width, f64::from(pixels.size().width - 1))
                                .unwrap()
                                .set_pixel(Field::Height, f64::from(pixels.size().height - 1))
                                .unwrap()
                                .set_pixel(Field::Left, 1.)
                                .unwrap()
                                .set_pixel(Field::Top, 1.)
                                .unwrap(),
                            &AtomicBool::new(false),
                        )
                        .unwrap();
                    let rgba: Vec<_> = displayed
                        .iter()
                        .skip(1)
                        .flat_map(|row| row.iter().skip(1))
                        .copied()
                        .flatten()
                        .collect();
                    assert_eq!(decode_proposal(&proposal), rgba);
                }
            }
            // Independent matrix oracle: transpose columns as reversed rows.
            oriented = (0..oriented[0].len())
                .map(|x| oriented.iter().rev().map(|row| row[x]).collect())
                .collect();
            rotated = rotated.transform_by(TransformAction::RotateClockwise);
        }
        // Exactly the sixteen fixture-only original proposal decodes. The
        // projection/adoption layer did not reread the file contents.
        crate::quick_preview::RASTER_READS.with(|reads| assert_eq!(reads.get(), 16));
        assert_eq!(fs::read(&f.source).unwrap(), source);
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn generation_rejects_aba_cancellation_and_other_same_size_frames() {
        use crate::photo_crop::Transform;

        let bytes = png(2, 1, &[10, 30, 50, 0, 11, 22, 33, 0], false, false);
        let f = Fixture::new("Original.png", &bytes);
        let original = decode(f.prepare()).unwrap();
        // Even a distinct sealed read of the exact same inode and bytes is
        // not the same accepted original frame.
        let other = decode(f.prepare()).unwrap();
        let t = Transform {
            turns: 1,
            flip_x: false,
            flip_y: false,
        };
        let (a1, request) = original.request_projection(t);
        let first = original.project_full(request).unwrap();

        let (b, request) = original.request_projection(Transform::default());
        assert!(other.project_full(request).is_err());
        let (a2, request) = original.request_projection(t);
        let second = original.project_full(request).unwrap();
        assert!(original.projection_pixels(&a2, &first).is_err());
        assert!(original.projection_pixels(&a1, &second).is_err());
        assert!(original.projection_pixels(&b, &first).is_err());
        assert!(other.projection_pixels(&a2, &second).is_err());
        assert!(original.projection_pixels(&a2, &second).is_ok());

        a2.cancel();
        assert!(matches!(original.projection_pixels(&a2, &second),
            Err(ref err) if err == CROP_STOPPED));
        let (abandoned, request) = original.request_projection(t);
        drop(abandoned);
        assert!(matches!(original.project_full(request), Err(ref err) if err == CROP_STOPPED));
        let (_unsupported, request) = original.request_projection(Transform { turns: 4, ..t });
        assert!(matches!(original.project_full(request), Err(ref err) if err == INVALID_CROP));
    }

    #[test]
    fn projection_rechecks_original_before_work_and_before_adoption() {
        use crate::photo_crop::Transform;

        let source = png(2, 1, &[12, 34, 56, 0, 13, 36, 58, 0], false, false);
        let f = Fixture::new("Original.png", &source);
        let original = decode(f.prepare()).unwrap();
        let (generation, request) = original.request_projection(Transform::default());
        let projected = original.project_full(request).unwrap();
        let (_late, request) = original.request_projection(Transform::default());

        fs::rename(&f.source, f.source.with_file_name("Moved.png")).unwrap();
        fs::write(&f.source, &source).unwrap();
        assert!(original.project_full(request).is_err());
        assert!(original.projection_pixels(&generation, &projected).is_err());
        assert_eq!(fs::read(&f.source).unwrap(), source);
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 2);
    }

    #[test]
    fn projection_preserves_checked_limits_at_exact_frame_boundary() {
        use crate::photo_crop::Transform;

        let rgba = vec![0; 2000 * 2000 * 4];
        let f = Fixture::new("Exact.png", &png(2000, 2000, &rgba, false, false));
        let original = decode(f.prepare()).unwrap();
        let (generation, request) = original.request_projection(Transform {
            turns: 1,
            flip_x: true,
            flip_y: true,
        });
        let result = original.project_full(request).unwrap();
        let pixels = original.projection_pixels(&generation, &result).unwrap();
        assert_eq!(pixels.as_bytes().len(), 16_000_000);
        assert_eq!(
            pixels.size(),
            ImageSize {
                width: 2000,
                height: 2000
            }
        );

        for (width, height) in [(2049, 1), (2000, 2001)] {
            let f = Fixture::new(
                "Over.png",
                &png(
                    width,
                    height,
                    &vec![0; width as usize * height as usize * 4],
                    false,
                    false,
                ),
            );
            assert!(matches!(decode(f.prepare()), Err(ref err) if err == TOO_LARGE));
        }
    }

    #[test]
    fn render_projection_takes_the_exact_bgra_allocation_without_a_new_source() {
        use crate::photo_crop::Transform;

        let source = png(
            3,
            1,
            &[11, 21, 31, 0, 12, 22, 32, 99, 13, 23, 33, 255],
            false,
            false,
        );
        let f = Fixture::new("Original.png", &source);
        let original = decode(f.prepare()).unwrap();
        let (generation, request) = original.request_projection(Transform {
            turns: 1,
            flip_x: false,
            flip_y: true,
        });
        let first = original.project_full(request).unwrap();
        let expected = &[33, 23, 13, 255, 32, 22, 12, 99, 31, 21, 11, 0];
        let pixels = original.projection_pixels(&generation, &first).unwrap();
        assert_eq!(pixels.as_bytes(), expected);
        let allocation = pixels.as_bytes().as_ptr();
        let rendered = original.take_projection_render(&generation, first).unwrap();
        let image = original
            .projection_render_image(&generation, &rendered)
            .unwrap();
        assert_eq!(image.frame_count(), 1);
        assert_eq!((image.size(0).width.0, image.size(0).height.0), (1, 3));
        let wrapped = image.as_bytes(0).unwrap();
        assert_eq!(wrapped.as_ptr(), allocation);
        assert_eq!(wrapped, expected);
        assert!(!Arc::ptr_eq(image, original.frame()));
        assert_eq!(
            original.frame().as_bytes(0).unwrap(),
            &[31, 21, 11, 0, 32, 22, 12, 99, 33, 23, 13, 255]
        );
        assert_eq!(fs::read(&f.source).unwrap(), source);
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn render_projection_refuses_cancellation_stale_generation_and_other_frames() {
        use crate::photo_crop::Transform;

        let source = png(1, 1, &[11, 21, 31, 0], false, false);
        let f = Fixture::new("Original.png", &source);
        let original = decode(f.prepare()).unwrap();
        let other = decode(f.prepare()).unwrap();
        let transform = Transform {
            turns: 1,
            flip_x: false,
            flip_y: false,
        };
        let request = || original.request_projection(transform);

        let (first, job) = request();
        let projected = original.project_full(job).unwrap();
        let (second, job) = request();
        assert!(original.take_projection_render(&second, projected).is_err());
        let projected = original.project_full(job).unwrap();
        assert!(other.take_projection_render(&second, projected).is_err());

        let (generation, job) = request();
        let projected = original.project_full(job).unwrap();
        generation.cancel();
        assert!(
            original
                .take_projection_render(&generation, projected)
                .is_err()
        );

        let (generation, job) = request();
        let projected = original.project_full(job).unwrap();
        let rendered = original
            .take_projection_render(&generation, projected)
            .unwrap();
        assert!(
            original
                .projection_render_image(&generation, &rendered)
                .is_ok()
        );
        assert!(original.projection_render_image(&first, &rendered).is_err());
        assert!(
            other
                .projection_render_image(&generation, &rendered)
                .is_err()
        );

        let (stale, job) = request();
        let projected = original.project_full(job).unwrap();
        fs::rename(&f.source, f.source.with_file_name("Moved.png")).unwrap();
        fs::write(&f.source, &source).unwrap();
        assert!(original.take_projection_render(&stale, projected).is_err());
        assert!(
            original
                .projection_render_image(&generation, &rendered)
                .is_err()
        );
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

    #[test]
    fn opener_fallback_preserves_exact_checked_bytes_with_no_second_read() {
        for (name, bytes) in [
            (
                "Too wide.png",
                png(2049, 1, &vec![0; 2049 * 4], false, false),
            ),
            (
                "Compressed metadata.png",
                png(1, 1, &[3, 11, 59, 255], false, true),
            ),
        ] {
            let f = Fixture::new(name, &bytes);
            assert!(matches!(
                opened(&f, &observed_row(&f)),
                opener::OpenerPhoto::Ordinary(Data::Raster { bytes: actual, png:true }) if actual == bytes
            ));
            assert_eq!(fs::read(&f.source).unwrap(), bytes);
            assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
        }

        let bytes = png(1, 1, &[3, 11, 59, 255], false, false);
        let mut f = Fixture::new("Outside Home.png", &bytes);
        create_outside_scope(&mut f);
        assert!(matches!(
            opened(&f, &observed_row(&f)),
            opener::OpenerPhoto::Ordinary(Data::Raster { bytes: actual, png:true }) if actual == bytes
        ));
    }

    fn create_outside_scope(f: &mut Fixture) {
        let elsewhere = f._root.path().join("Other");
        fs::create_dir(&elsewhere).unwrap();
        f.home = elsewhere;
    }

    #[test]
    fn opener_cancellation_or_stale_row_cannot_read_or_upgrade() {
        let bytes = png(1, 1, &[3, 11, 59, 255], false, false);
        let f = Fixture::new("Original.png", &bytes);
        let mut row = observed_row(&f);
        let start = |row: &crate::navigation::Row, cancel| {
            opener::read_opener_photo(
                &f.home,
                row,
                SvgRenderer::new(Arc::new(())),
                &AtomicBool::new(cancel),
            )
        };
        crate::quick_preview::RASTER_READS.with(|reads| reads.set(0));
        assert!(matches!(start(&row, true), Err(error) if error == STOPPED));
        row.size = row.size.map(|len| len + 1);
        assert!(matches!(start(&row, false), Err(error) if error.contains("changed")));
        crate::quick_preview::RASTER_READS.with(|reads| assert_eq!(reads.get(), 0));
        assert_eq!(fs::read(&f.source).unwrap(), bytes);
        assert_eq!(fs::read_dir(f.source.parent().unwrap()).unwrap().count(), 1);
    }
}
