//! Dormant Linux crop foundation. The only constructor consumes the exact
//! raster read by PreparedSource and decodes it with the existing fixed
//! PNG/JPEG GPUI path. It cannot pair a receipt with caller-supplied pixels.
//! This module does not install a preview handler, populate the app cache,
//! reread source bytes, or authorize a write.
use super::{PreparedSource, SourceReceipt};
use crate::{
    image_preview,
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
    use crate::workspace_paths_linux as paths;
    use std::{borrow::Cow, fs, path::PathBuf};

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
        assert_eq!(bound.revalidate(), Ok(()));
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
        assert_eq!(bound.revalidate(), Ok(()));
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
}
