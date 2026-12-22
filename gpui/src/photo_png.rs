//! Pure single cropped pixel plane → PNG bytes. No image decoder, metadata,
//! file/clipboard/rendering APIs, saving, or publishing.
//!
//! A caller loans <=64,000,000 input bytes; result length/requested capacity
//! are <=64 MiB. RGBA is borrowed a row at a time; BGRA has one swizzle row
//! <=16,384 bytes, not a second plane. The pinned PNG stream additionally
//! holds three scanlines, fixed chunk storage, and bounded DEFLATE state.
//! Geometric growth can transiently hold the old and new output allocations;
//! the result cap is not a process memory budget. A later caller must account
//! for any retained source/decoded frames or atlas memory, avoid parallel
//! encodes of the same draft, and discard obsolete results by identity.
use crate::{
    photo_crop::{ImageBounds, ImageSize},
    photo_pixels::{Layout, Pixels, Plane},
};
use std::{
    cell::Cell,
    io::{self, Write},
};

const CHANNELS: usize = 4;
const CHUNK_BYTES: usize = 16 * 1024;
pub const MAX_PNG_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AlphaMode {
    Straight,
    Premultiplied,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PngError {
    InvalidDimensions,
    ByteCountMismatch,
    UnsupportedAlpha,
    OutputTooLarge,
    AllocationUnavailable,
    EncodeFailed,
    Cancelled,
}

/// Encode validated crop pixels. The caller must declare the source's alpha
/// convention; no byte test can infer it. PNG uses straight alpha: deliberately
/// reject premultiplied input rather than silently unpremultiplying it. RGB
/// bytes are retained even at alpha zero. No ICC or source metadata is
/// inferred or copied. Cancellation returns an error with no partial bytes.
pub fn encode_png(
    cropped: &Pixels,
    alpha: AlphaMode,
    is_cancelled: impl FnMut() -> bool,
) -> Result<Vec<u8>, PngError> {
    encode_png_limited(cropped, alpha, MAX_PNG_BYTES, is_cancelled)
}

// Keep the low-budget caller on the same limited streaming path; the core
// clamps this request to MAX_PNG_BYTES, so it can never loosen the cap.
pub(crate) fn encode_png_limited(
    cropped: &Pixels,
    alpha: AlphaMode,
    max_bytes: usize,
    is_cancelled: impl FnMut() -> bool,
) -> Result<Vec<u8>, PngError> {
    encode(
        Plane {
            size: cropped.size(),
            layout: cropped.layout(),
            bytes: cropped.as_bytes(),
        },
        alpha,
        max_bytes,
        is_cancelled,
    )
}

fn validate(size: ImageSize, source_len: usize) -> Result<usize, PngError> {
    if ImageBounds::new(size.width, size.height).is_none() {
        return Err(PngError::InvalidDimensions);
    }
    let row = (size.width as usize)
        .checked_mul(CHANNELS)
        .ok_or(PngError::InvalidDimensions)?;
    let expected = row
        .checked_mul(size.height as usize)
        .ok_or(PngError::InvalidDimensions)?;
    if source_len != expected {
        return Err(PngError::ByteCountMismatch);
    }
    Ok(row)
}

fn check_cancel(
    state: &Cell<Option<PngError>>,
    is_cancelled: &mut impl FnMut() -> bool,
) -> io::Result<()> {
    if is_cancelled() {
        // Encoder Drop may attempt final writes; disarm the sink first.
        state.set(Some(PngError::Cancelled));
        Err(io::Error::from(io::ErrorKind::Interrupted))
    } else {
        Ok(())
    }
}

fn encode(
    source: Plane<'_>,
    alpha: AlphaMode,
    limit: usize,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Vec<u8>, PngError> {
    let row = validate(source.size, source.bytes.len())?;
    if alpha != AlphaMode::Straight {
        return Err(PngError::UnsupportedAlpha);
    }
    let state = Cell::new(None);
    check_cancel(&state, &mut is_cancelled).map_err(|_| PngError::Cancelled)?;
    let mut output = LimitedWriter {
        bytes: Vec::new(),
        limit: limit.min(MAX_PNG_BYTES),
        state: &state,
    };
    let mut swizzle = Vec::new();
    if source.layout == Layout::Bgra8 {
        swizzle
            .try_reserve_exact(row)
            .map_err(|_| PngError::AllocationUnavailable)?;
        swizzle.resize(row, 0);
    }
    let encoded = (|| -> Result<(), png::EncodingError> {
        let mut encoder = png::Encoder::new(&mut output, source.size.width, source.size.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_deflate_compression(png::DeflateCompression::Level(1));
        encoder.set_filter(png::Filter::Sub);
        // In png 0.18.1 the streaming writer's initial frame does not
        // increment the ordinary Writer frame counter. Use its byte-count
        // check in StreamWriter::finish for our single exact plane, not the
        // legacy multi-image sequence check. No second frame API is used.
        let mut writer = encoder.write_header()?;
        {
            let mut stream = writer.stream_writer_with_size(CHUNK_BYTES)?;
            for input in source.bytes.chunks_exact(row) {
                check_cancel(&state, &mut is_cancelled)?;
                match source.layout {
                    Layout::Rgba8 => stream.write_all(input)?,
                    Layout::Bgra8 => {
                        for (dst, src) in swizzle
                            .chunks_exact_mut(CHANNELS)
                            .zip(input.chunks_exact(CHANNELS))
                        {
                            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
                        }
                        stream.write_all(&swizzle)?;
                    }
                }
            }
            check_cancel(&state, &mut is_cancelled)?;
            stream.finish()?;
        }
        // StreamWriter::finish checks the data count; Writer::finish writes
        // IEND and flushes the same cap.
        // No byte vector leaves this function if finalization fails.
        writer.finish()
    })();
    if let Some(error) = state.get() {
        return Err(error);
    }
    encoded.map_err(|_| PngError::EncodeFailed)?;
    check_cancel(&state, &mut is_cancelled).map_err(|_| PngError::Cancelled)?;
    Ok(output.bytes)
}

struct LimitedWriter<'a> {
    bytes: Vec<u8>,
    limit: usize,
    state: &'a Cell<Option<PngError>>,
}

impl Write for LimitedWriter<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.state.get().is_some() {
            return Err(io::Error::from(io::ErrorKind::Other));
        }
        let len = self.bytes.len();
        let Some(end) = len.checked_add(data.len()).filter(|&end| end <= self.limit) else {
            self.state.set(Some(PngError::OutputTooLarge));
            return Err(io::Error::from(io::ErrorKind::Other));
        };
        let capacity = self.bytes.capacity();
        if end > capacity {
            let next = capacity.saturating_mul(2).max(256).max(end).min(self.limit);
            if self.bytes.try_reserve_exact(next - len).is_err() {
                self.state.set(Some(PngError::AllocationUnavailable));
                return Err(io::Error::from(io::ErrorKind::Other));
            }
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.state.get().is_some() {
            Err(io::Error::from(io::ErrorKind::Other))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        photo_crop::{Field, PhotoCrop, TransformAction},
        photo_pixels::transform_crop,
    };
    use std::io::Cursor;

    const SIZE: ImageSize = ImageSize {
        width: 3,
        height: 2,
    };
    const RGBA: [[u8; 4]; 6] = [
        [251, 57, 33, 0],
        [13, 88, 209, 1],
        [24, 95, 244, 63],
        [193, 174, 50, 127],
        [149, 231, 62, 128],
        [2, 200, 238, 255],
    ];

    fn fixture_rgba() -> Vec<u8> {
        RGBA.into_iter().flatten().collect()
    }

    fn plane(bytes: &[u8], layout: Layout) -> Plane<'_> {
        Plane {
            size: SIZE,
            layout,
            bytes,
        }
    }

    fn decode(bytes: &[u8], size: ImageSize) -> Vec<u8> {
        // Decoder exists solely in synthetic tests; production accepts held
        // crop pixels and never opens or decodes an image.
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let info = reader.info();
        assert_eq!(info.width, size.width);
        assert_eq!(info.height, size.height);
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        assert!(info.animation_control.is_none());
        let mut samples = vec![0; reader.output_buffer_size().unwrap()];
        let output = reader.next_frame(&mut samples).unwrap();
        samples.truncate(output.buffer_size());
        samples
    }

    fn chunk_types(mut bytes: &[u8]) -> Vec<[u8; 4]> {
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        bytes = &bytes[8..];
        let mut kinds = Vec::new();
        while !bytes.is_empty() {
            let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            let kind: [u8; 4] = bytes[4..8].try_into().unwrap();
            kinds.push(kind);
            bytes = &bytes[12 + length..];
            if kind == *b"IEND" {
                assert_eq!(length, 0);
                assert!(bytes.is_empty());
            }
        }
        kinds
    }

    #[test]
    fn asymmetric_cropped_rgba_and_bgra_roundtrip_to_identical_png_and_alpha() {
        let rgba = fixture_rgba();
        let bgra: Vec<_> = RGBA
            .into_iter()
            .flat_map(|[r, g, b, a]| [b, g, r, a])
            .collect();
        let originals = [rgba.clone(), bgra.clone()];
        let draft = PhotoCrop::new(ImageBounds::new(3, 2).unwrap())
            .set_pixel(Field::Width, 2.)
            .unwrap()
            .set_pixel(Field::Left, 1.)
            .unwrap()
            .transform_by(TransformAction::RotateClockwise)
            .transform_by(TransformAction::FlipHorizontal);
        let first = transform_crop(plane(&rgba, Layout::Rgba8), draft, || false).unwrap();
        let second = transform_crop(plane(&bgra, Layout::Bgra8), draft, || false).unwrap();
        let png = encode_png(&first, AlphaMode::Straight, || false).unwrap();
        let same = encode_png(&second, AlphaMode::Straight, || false).unwrap();
        assert_eq!(png, same);
        assert_eq!(
            png,
            encode_png(&first, AlphaMode::Straight, || false).unwrap()
        );
        let expected: Vec<_> = [RGBA[1], RGBA[4], RGBA[2], RGBA[5]]
            .into_iter()
            .flatten()
            .collect();
        assert_eq!(
            decode(
                &png,
                ImageSize {
                    width: 2,
                    height: 2
                }
            ),
            expected
        );
        assert_eq!([rgba, bgra], originals);
        let kinds = chunk_types(&png);
        assert_eq!(kinds.first(), Some(b"IHDR"));
        assert_eq!(kinds.last(), Some(b"IEND"));
        assert!(
            kinds.len() > 2
                && kinds[1..kinds.len() - 1]
                    .iter()
                    .all(|kind| *kind == *b"IDAT")
        );
    }

    #[test]
    fn rgb_under_zero_alpha_is_retained_and_premultiplied_is_refused() {
        let input = fixture_rgba();
        let crop = transform_crop(
            plane(&input, Layout::Rgba8),
            PhotoCrop::new(ImageBounds::new(3, 2).unwrap()),
            || false,
        )
        .unwrap();
        assert_eq!(
            encode_png(&crop, AlphaMode::Premultiplied, || panic!(
                "input refused first"
            )),
            Err(PngError::UnsupportedAlpha)
        );
        let encoded = encode_png(&crop, AlphaMode::Straight, || false).unwrap();
        let decoded = decode(&encoded, SIZE);
        assert_eq!(decoded, input);
        assert_eq!(&decoded[..4], [251, 57, 33, 0]);
    }

    #[test]
    fn invalid_or_padded_source_and_oversized_dimensions_fail_before_work() {
        let fresh = || panic!("malformed data should fail before polling/allocating");
        for size in [
            ImageSize {
                width: 0,
                height: 1,
            },
            ImageSize {
                width: 1,
                height: 0,
            },
            ImageSize {
                width: 4097,
                height: 1,
            },
            ImageSize {
                width: 4096,
                height: 4096,
            },
            ImageSize {
                width: u32::MAX,
                height: u32::MAX,
            },
        ] {
            assert_eq!(
                encode(
                    Plane {
                        size,
                        layout: Layout::Rgba8,
                        bytes: &[]
                    },
                    AlphaMode::Straight,
                    MAX_PNG_BYTES,
                    fresh
                ),
                Err(PngError::InvalidDimensions)
            );
        }
        for wrong in [0, 4, 23, 25, 48] {
            assert_eq!(
                encode(
                    plane(&[0; 48][..wrong], Layout::Bgra8),
                    AlphaMode::Straight,
                    MAX_PNG_BYTES,
                    fresh
                ),
                Err(PngError::ByteCountMismatch)
            );
        }
        assert_eq!(
            validate(
                ImageSize {
                    width: 4000,
                    height: 4000
                },
                64_000_000
            ),
            Ok(16_000)
        );
        assert_eq!(
            validate(
                ImageSize {
                    width: 4000,
                    height: 4000
                },
                usize::MAX
            ),
            Err(PngError::ByteCountMismatch)
        );
    }

    #[test]
    fn lower_cap_on_validated_pixels_refuses_final_iend() {
        let rgba = fixture_rgba();
        let draft = PhotoCrop::new(ImageBounds::new(SIZE.width, SIZE.height).unwrap());
        let cropped = transform_crop(plane(&rgba, Layout::Rgba8), draft, || false).unwrap();
        let expected = encode_png(&cropped, AlphaMode::Straight, || false).unwrap();
        assert_eq!(
            encode_png_limited(&cropped, AlphaMode::Straight, expected.len() - 1, || false),
            Err(PngError::OutputTooLarge),
        );
        assert_eq!(
            encode_png_limited(&cropped, AlphaMode::Straight, expected.len(), || false).unwrap(),
            expected,
        );
    }

    #[test]
    fn cap_refuses_header_chunks_or_final_iend_without_returning_partial_data() {
        let raw = fixture_rgba();
        let p = plane(&raw, Layout::Rgba8);
        let full = encode(p, AlphaMode::Straight, MAX_PNG_BYTES, || false).unwrap();
        for limit in [0, 8, 32, full.len() - 12, full.len() - 1] {
            assert_eq!(
                encode(p, AlphaMode::Straight, limit, || false),
                Err(PngError::OutputTooLarge),
                "limit {limit}"
            );
        }
        let exact = encode(p, AlphaMode::Straight, full.len(), || false).unwrap();
        assert_eq!(exact, full);

        let state = Cell::new(None);
        let mut w = LimitedWriter {
            bytes: Vec::new(),
            limit: 300,
            state: &state,
        };
        w.write_all(&[1; 255]).unwrap();
        w.write_all(&[2; 45]).unwrap();
        assert_eq!(w.bytes.len(), 300);
        assert!(w.write_all(&[3]).is_err());
        assert!(w.write_all(&[4]).is_err());
        assert_eq!(state.get(), Some(PngError::OutputTooLarge));
        assert_eq!((w.bytes.len(), w.bytes[299]), (300, 2));
    }

    #[test]
    fn cancellation_before_work_during_scanlines_and_at_finish_drops_everything() {
        let raw = fixture_rgba();
        for stop in [1, 2, 3, 4, 5] {
            let calls = Cell::new(0);
            assert_eq!(
                encode(
                    plane(&raw, Layout::Rgba8),
                    AlphaMode::Straight,
                    MAX_PNG_BYTES,
                    || {
                        calls.set(calls.get() + 1);
                        calls.get() == stop
                    }
                ),
                Err(PngError::Cancelled),
                "stop {stop}"
            );
            assert_eq!(calls.get(), stop);
            assert_eq!(raw, fixture_rgba());
        }
    }

    #[test]
    fn high_entropy_pattern_streams_multiple_idat_chunks_without_metadata() {
        let size = ImageSize {
            width: 131,
            height: 93,
        };
        let mut state = 0x34567890u32;
        let bytes: Vec<_> = (0..size.width * size.height * 4)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let p = Plane {
            size,
            layout: Layout::Rgba8,
            bytes: &bytes,
        };
        let png = encode(p, AlphaMode::Straight, MAX_PNG_BYTES, || false).unwrap();
        let kinds = chunk_types(&png);
        assert_eq!(kinds.first(), Some(b"IHDR"));
        assert_eq!(kinds.last(), Some(b"IEND"));
        assert!(
            kinds[1..kinds.len() - 1]
                .iter()
                .all(|kind| *kind == *b"IDAT")
        );
        assert!(kinds.len() > 3);
        assert_eq!(decode(&png, size), bytes);
        assert_eq!(
            encode(p, AlphaMode::Straight, CHUNK_BYTES, || false),
            Err(PngError::OutputTooLarge)
        );
    }
}
