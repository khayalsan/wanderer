//! Dormant Linux thumbnail decoder. An explicit job nominates one ordinary
//! displayed row; this module does not schedule jobs, cache results or render.
//! Uses thumbnail-only metadata-first source admission and Details' static raster gates.

use crate::navigation::Row;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use std::{
    io::Cursor,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    browse as browse_stamp,
    details_photo::{self, MAX_PIXELS, MAX_SIDE},
    image_preview,
};

mod source;

pub const MAX_THUMBNAIL_SIDE: u32 = 96;
const STOPPED: &str = "Thumbnail decoding stopped.";
const UNSUPPORTED: &str = "This file is not available for a local thumbnail.";
const INVALID: &str = "This PNG or JPEG could not be decoded as a thumbnail.";

pub struct Thumbnail {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl std::fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbnail")
            .field("dimensions", &self.dimensions())
            .finish_non_exhaustive()
    }
}

impl Thumbnail {
    /// Dimensions after embedded orientation and scaling; never enlarged.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Tightly packed top-to-bottom, left-to-right straight RGBA8, with no
    /// premultiplication or renderer-specific channel swapping.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

fn checkpoint(stopped: impl FnOnce() -> bool) -> Result<(), String> {
    if stopped() {
        Err(STOPPED.into())
    } else {
        Ok(())
    }
}

fn supported_path(row: &Row) -> bool {
    details_photo::candidate(row)
        && !row.name.starts_with('.')
        && row
            .path
            .to_str()
            .and_then(|path| path.strip_prefix('/'))
            .is_some_and(|path| {
                !path.chars().any(char::is_control)
                    && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
            })
}

/// Checks one ordinary direct child of the caller's exact committed folder,
/// before and after its read, decode and scale. It does not infer the folder
/// from the row. The encoded input, original dimensions and ancillary
/// metadata use Details' existing bounds (4 MiB, 2,048 per side, 4 MP).
///
/// The caller still owns viewport/selection generation checks and worker
/// limits. A listing row is not historical file identity. This checks the
/// object held from the first checked open through the job; it does not pin
/// the pathname after return or mint any file-operation authority.
pub fn load(folder: &Path, row: &Row, cancel: &AtomicBool) -> Result<Thumbnail, String> {
    load_checked(folder, row, cancel, || Ok(()))
}

fn load_checked(
    folder: &Path,
    row: &Row,
    cancel: &AtomicBool,
    before_final_identity_check: impl FnOnce() -> Result<(), String>,
) -> Result<Thumbnail, String> {
    let stopped = || cancel.load(Ordering::Relaxed);
    checkpoint(stopped)?;
    if !supported_path(row) {
        return Err(UNSUPPORTED.into());
    }

    let format = image_preview::format(&row.path).ok_or(UNSUPPORTED)?;
    let expected = row.size.ok_or(UNSUPPORTED)? as usize;
    let thumbnail = source::read(folder, row, cancel, |held| {
        let bytes = details_photo::checked_bytes(held, expected, format, cancel)?;
        let oriented = decode(bytes, format.0 == "image/png", stopped)?;
        let output = shrink(oriented, stopped)?;
        before_final_identity_check()?;
        checkpoint(stopped)?;
        Ok(output)
    })?;
    checkpoint(stopped)?;
    Ok(thumbnail)
}

fn budget(width: u32, height: u32) -> bool {
    width != 0
        && height != 0
        && width <= MAX_SIDE
        && height <= MAX_SIDE
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

fn decode(bytes: Vec<u8>, png: bool, stopped: impl Fn() -> bool) -> Result<RgbaImage, String> {
    checkpoint(&stopped)?;
    let format = if png {
        ImageFormat::Png
    } else {
        ImageFormat::Jpeg
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    // The codec's allocation limit is best-effort, not a process cap. The
    // independent dimensions and input length remain hard admission bounds.
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| INVALID)?;
    let (width, height) = decoder.dimensions();
    if !budget(width, height) {
        return Err(INVALID.into());
    }
    let orientation = decoder.orientation().map_err(|_| INVALID)?;
    checkpoint(&stopped)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
    // This bounded codec is synchronous; suppress its result even if it
    // could not be interrupted internally.
    checkpoint(&stopped)?;
    image.apply_orientation(orientation);
    checkpoint(&stopped)?;
    if !budget(image.width(), image.height()) {
        return Err(INVALID.into());
    }
    let rgba = image.into_rgba8();
    checkpoint(stopped)?;
    Ok(rgba)
}

fn shrink(input: RgbaImage, stopped: impl Fn() -> bool) -> Result<Thumbnail, String> {
    checkpoint(&stopped)?;
    let (w, h) = input.dimensions();
    if !budget(w, h) {
        return Err(INVALID.into());
    }
    let side = w.max(h);
    if side <= MAX_THUMBNAIL_SIDE {
        return Ok(Thumbnail {
            width: w,
            height: h,
            rgba: input.into_raw(),
        });
    }
    let fit = |n: u32| ((n * MAX_THUMBNAIL_SIDE + side / 2) / side).max(1);
    let (width, height) = (fit(w), fit(h));
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        checkpoint(&stopped)?;
        let (top, bottom) = (y * h, (y + 1) * h);
        for x in 0..width {
            let (left, right) = (x * w, (x + 1) * w);
            let mut coverage = 0u64;
            let mut alpha = 0u64;
            let mut rgb = [0u64; 3];
            let mut hidden_rgb = [0u64; 3];
            // Area resampling in an integer grid. Alpha-weight visible RGB
            // before averaging so hidden colors cannot fringe opaque edges.
            // If the entire covered area is transparent, retain its average
            // hidden RGB just as the exact-size path retains original bytes.
            for sy in top / height..bottom.div_ceil(height) {
                let dy = bottom.min((sy + 1) * height) - top.max(sy * height);
                for sx in left / width..right.div_ceil(width) {
                    let dx = right.min((sx + 1) * width) - left.max(sx * width);
                    let weight = u64::from(dx * dy);
                    let pixel = input.get_pixel(sx, sy).0;
                    let opacity = weight * u64::from(pixel[3]);
                    coverage += weight;
                    alpha += opacity;
                    for channel in 0..3 {
                        rgb[channel] += opacity * u64::from(pixel[channel]);
                        hidden_rgb[channel] += weight * u64::from(pixel[channel]);
                    }
                }
            }
            let average = |value, weight| ((value + weight / 2) / weight) as u8;
            for channel in 0..3 {
                rgba.push(if alpha == 0 {
                    average(hidden_rgb[channel], coverage)
                } else {
                    average(rgb[channel], alpha)
                });
            }
            rgba.push(average(alpha, coverage));
        }
    }
    checkpoint(stopped)?;
    Ok(Thumbnail {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::Kind;
    use image::{ExtendedColorType, Rgba, codecs::jpeg::JpegEncoder};
    use std::{
        borrow::Cow,
        cell::Cell,
        fs,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
        time::UNIX_EPOCH,
    };

    const EXIF_CW: &[u8] = &[
        b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];

    fn png(w: u32, h: u32, data: &[u8], orientation: bool, compressed: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut info = png::Info::with_size(w, h);
        info.color_type = png::ColorType::Rgba;
        info.bit_depth = png::BitDepth::Eight;
        if orientation {
            info.exif_metadata = Some(Cow::Borrowed(EXIF_CW));
        }
        let mut encoder = png::Encoder::with_info(&mut bytes, info).unwrap();
        if compressed {
            encoder
                .add_ztxt_chunk("Test".into(), "Synthetic compressed metadata".into())
                .unwrap();
        }
        {
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(data).unwrap();
            writer.finish().unwrap();
        }
        bytes
    }

    fn install(path: &Path, bytes: &[u8]) -> Row {
        fs::write(path, bytes).unwrap();
        let meta = fs::metadata(path).unwrap();
        Row {
            name: path.file_name().unwrap().to_str().unwrap().into(),
            path: path.to_owned(),
            kind: Kind::File,
            size: Some(meta.len()),
            modified: Some(
                meta.modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        }
    }

    fn pixel(frame: &Thumbnail, x: u32, y: u32) -> &[u8] {
        let i = ((y * frame.width + x) * 4) as usize;
        &frame.rgba[i..i + 4]
    }

    #[test]
    fn small_png_rotates_once_and_preserves_straight_rgba_even_under_zero_alpha() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Synthetic.PNG");
        let input = [
            [1, 2, 3, 0],
            [4, 5, 6, 8],
            [11, 12, 13, 14],
            [15, 16, 17, 18],
            [21, 22, 23, 24],
            [25, 26, 27, 28],
        ];
        let encoded = png(2, 3, input.as_flattened(), true, false);
        let row = install(&source, &encoded);
        let frame = load(root.path(), &row, &AtomicBool::new(false)).unwrap();
        assert_eq!(frame.dimensions(), (3, 2));
        assert_eq!(
            frame.rgba(),
            [input[4], input[2], input[0], input[5], input[3], input[1],].as_flattened()
        );
        assert_eq!(fs::read(source).unwrap(), encoded);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn jpeg_rotates_before_choosing_thumbnail_dimensions_and_sampling() {
        let mut data = Vec::new();
        for _ in 0..48 {
            for x in 0..192 {
                data.extend_from_slice(if x < 96 {
                    &[236, 16, 24]
                } else {
                    &[12, 24, 238]
                });
            }
        }
        let mut compressed = Vec::new();
        JpegEncoder::new_with_quality(&mut compressed, 95)
            .encode(&data, 192, 48, ExtendedColorType::Rgb8)
            .unwrap();
        assert_eq!(&compressed[..2], &[0xff, 0xd8]);
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1];
        bytes.extend_from_slice(&((2 + 6 + EXIF_CW.len()) as u16).to_be_bytes());
        bytes.extend_from_slice(b"Exif\0\0");
        bytes.extend_from_slice(EXIF_CW);
        bytes.extend_from_slice(&compressed[2..]);
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Synthetic.JPG");
        let row = install(&source, &bytes);
        let frame = load(root.path(), &row, &AtomicBool::new(false)).unwrap();
        assert_eq!(frame.dimensions(), (24, 96));
        assert_eq!(frame.rgba().len(), 24 * 96 * 4);
        let top = pixel(&frame, 12, 12);
        let bottom = pixel(&frame, 12, 82);
        assert!(top[0] > 210 && top[2] < 50 && top[3] == 255);
        assert!(bottom[2] > 210 && bottom[0] < 50 && bottom[3] == 255);
        assert_eq!(fs::read(source).unwrap(), bytes);
    }

    #[test]
    fn reduction_preserves_straight_color_without_transparent_fringes() {
        let image = RgbaImage::from_fn(192, 1, |x, _| {
            Rgba(match x {
                0 => [255, 17, 0, 0],
                1 => [0, 0, 255, 255],
                2 => [10, 25, 40, 0],
                3 => [20, 35, 60, 0],
                4 => [180, 10, 10, 64],
                5 => [0, 50, 130, 192],
                _ => [0; 4],
            })
        });
        let frame = shrink(image, || false).unwrap();
        assert_eq!(frame.dimensions(), (96, 1));
        assert_eq!(pixel(&frame, 0, 0), [0, 0, 255, 128]);
        assert_eq!(pixel(&frame, 1, 0), [15, 30, 50, 0]);
        assert_eq!(pixel(&frame, 2, 0), [45, 40, 100, 128]);
        let constant = [6, 100, 93, 123];
        let odd = shrink(RgbaImage::from_pixel(491, 307, Rgba(constant)), || false).unwrap();
        assert_eq!(odd.dimensions(), (96, 60));
        assert!(odd.rgba().chunks_exact(4).all(|item| item == constant));
    }

    #[test]
    fn cancelled_during_reduction_or_before_return_never_releases_pixels() {
        let scans = Cell::new(0);
        let result = shrink(RgbaImage::from_pixel(200, 200, Rgba([1; 4])), || {
            scans.set(scans.get() + 1);
            scans.get() == 7
        });
        assert_eq!(result.unwrap_err(), STOPPED);
        assert_eq!(scans.get(), 7);

        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Synthetic.png");
        let row = install(&source, &png(1, 1, &[1, 2, 3, 4], false, false));
        let stop = AtomicBool::new(true);
        assert_eq!(load(root.path(), &row, &stop).unwrap_err(), STOPPED);
        stop.store(false, Ordering::Relaxed);
        assert_eq!(
            load_checked(root.path(), &row, &stop, || {
                stop.store(true, Ordering::Relaxed);
                Ok(())
            })
            .unwrap_err(),
            STOPPED
        );
    }

    #[test]
    fn a_same_byte_and_mtime_replacement_after_scaling_cannot_commit() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Synthetic.png");
        let moved = root.path().join("Original.png");
        let encoded = png(1, 1, &[4, 5, 6, 7], false, false);
        let row = install(&source, &encoded);
        let time = fs::metadata(&source).unwrap().modified().unwrap();
        let result = load_checked(root.path(), &row, &AtomicBool::new(false), || {
            fs::rename(&source, &moved).unwrap();
            let mut replacement = fs::File::create_new(&source).unwrap();
            use std::io::Write as _;
            replacement.write_all(&encoded).unwrap();
            replacement
                .set_times(fs::FileTimes::new().set_modified(time))
                .unwrap();
            assert_eq!(replacement.metadata().unwrap().modified().unwrap(), time);
            Ok(())
        });
        assert!(result.unwrap_err().contains("changed"));
        assert_eq!(fs::read(source).unwrap(), encoded);
        assert_eq!(fs::read(moved).unwrap(), encoded);
    }

    #[test]
    fn refuses_nonordinary_names_metadata_and_over_budget_dimensions() {
        let root = tempfile::tempdir().unwrap();
        let ordinary = root.path().join("Synthetic.png");
        let encoded = png(1, 1, &[4, 5, 6, 7], false, false);
        let stop = AtomicBool::new(false);
        let row = install(&ordinary, &encoded);
        let link = ordinary.with_file_name("Alias.png");
        symlink(&ordinary, &link).unwrap();
        let alias = Row {
            path: link.clone(),
            name: "Alias.png".into(),
            ..row.clone()
        };
        assert!(load(root.path(), &alias, &stop).is_err());
        fs::remove_file(&link).unwrap();
        fs::hard_link(&ordinary, &link).unwrap();
        assert!(load(root.path(), &row, &stop).is_err());
        fs::remove_file(link).unwrap();

        let noncanonical = Row {
            path: PathBuf::from(format!("{}/./Synthetic.png", root.path().display())),
            ..row.clone()
        };
        assert!(!supported_path(&noncanonical));
        assert!(!supported_path(&Row {
            modified: None,
            ..row
        }));
        let too_wide = ordinary.with_file_name("Wide.png");
        let row = install(&too_wide, &png(2049, 1, &vec![0; 2049 * 4], false, false));
        assert!(
            load(root.path(), &row, &stop)
                .unwrap_err()
                .contains("too large")
        );
        let row = install(&ordinary, &png(1, 1, &[4, 5, 6, 7], false, true));
        assert!(
            load(root.path(), &row, &stop)
                .unwrap_err()
                .contains("metadata unsupported")
        );
    }
}
