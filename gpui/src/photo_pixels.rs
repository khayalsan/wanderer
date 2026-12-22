//! Exact, in-memory pixel placement from the caller's already visually
//! oriented raster. Nothing here decodes, normalizes channels, renders or
//! authorizes reads, writes, clipboard, or an encoded output.
//!
//! One source plane and one result payload fit the existing preview envelope:
//! <=4096 per side, <=16,000,000 pixels (64,000,000 bytes) per plane,
//! <=128,000,000 bytes together. No intermediate plane, resampling, clone of
//! the input, atlas memory, or encoded payload. This is a per-invocation
//! logical bound, not a process memory guarantee; a caller must separately
//! budget decoder/atlas/other Arc memory, use one active worker and held
//! result per preview, cancel obsolete jobs, and discard stale completions.
//! There is no archive or multi-frame path; callers must not fan this out
//! across frames/members and mistake this single-plane check for a total cap.
use crate::photo_crop::{Crop, ImageBounds, ImageSize, PhotoCrop, Transform};

const CHANNELS: usize = 4;
const MAX_LIVE_PIXEL_BYTES: usize = 128_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    Rgba8,
    Bgra8,
}

/// A single tightly packed 8-bit plane. No row padding, palette, or hidden
/// trailing frames. Channel order is a label, not a request to convert it.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub size: ImageSize,
    pub layout: Layout,
    pub bytes: &'a [u8],
}

/// Single transformed crop plane with exactly the source channel/alpha
/// convention unchanged, including any caller-supplied premultiplication.
#[derive(Debug, Eq, PartialEq)]
pub struct Pixels {
    size: ImageSize,
    layout: Layout,
    bytes: Vec<u8>,
}

impl Pixels {
    pub fn size(&self) -> ImageSize {
        self.size
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PixelError {
    InvalidDimensions,
    SourceGridMismatch,
    ByteCountMismatch,
    InvalidCrop,
    BudgetExceeded,
    AllocationUnavailable,
    Cancelled,
}

struct Plan {
    source_w: usize,
    source_h: usize,
    rotated_w: usize,
    rotated_h: usize,
    crop: Crop,
    output: ImageSize,
    output_bytes: usize,
    transform: Transform,
}

fn byte_count(size: ImageSize) -> Option<usize> {
    usize::try_from(size.width)
        .ok()?
        .checked_mul(usize::try_from(size.height).ok()?)?
        .checked_mul(CHANNELS)
}

impl Plan {
    fn checked(size: ImageSize, source_len: usize, draft: PhotoCrop) -> Result<Self, PixelError> {
        if ImageBounds::new(size.width, size.height).is_none() {
            return Err(PixelError::InvalidDimensions);
        }
        if size != draft.source_size() {
            return Err(PixelError::SourceGridMismatch);
        }
        let source_bytes = byte_count(size).ok_or(PixelError::BudgetExceeded)?;
        if source_len != source_bytes {
            return Err(PixelError::ByteCountMismatch);
        }
        let rotated = draft.oriented_size();
        let crop = draft.crop();
        if crop.width == 0
            || crop.height == 0
            || crop
                .x
                .checked_add(crop.width)
                .is_none_or(|right| right > rotated.width)
            || crop
                .y
                .checked_add(crop.height)
                .is_none_or(|bottom| bottom > rotated.height)
        {
            return Err(PixelError::InvalidCrop);
        }
        let output = ImageSize {
            width: crop.width,
            height: crop.height,
        };
        let output_bytes = byte_count(output).ok_or(PixelError::BudgetExceeded)?;
        if source_bytes
            .checked_add(output_bytes)
            .is_none_or(|bytes| bytes > MAX_LIVE_PIXEL_BYTES)
        {
            return Err(PixelError::BudgetExceeded);
        }
        let transform = draft.transform();
        if transform.turns >= 4 {
            return Err(PixelError::InvalidCrop);
        }
        Ok(Self {
            // Each axis has already been checked against the crop/preview limits.
            source_w: size.width as usize,
            source_h: size.height as usize,
            rotated_w: rotated.width as usize,
            rotated_h: rotated.height as usize,
            crop,
            output,
            output_bytes,
            transform,
        })
    }

    fn source_index(&self, x: usize, y: usize) -> usize {
        // Crop from final-axis coordinates. Undo flips before undoing the
        // clockwise rotation, matching 1.5 paintPhoto's transform order.
        let x = if self.transform.flip_x {
            self.rotated_w - 1 - x
        } else {
            x
        };
        let y = if self.transform.flip_y {
            self.rotated_h - 1 - y
        } else {
            y
        };
        let (sx, sy) = match self.transform.turns {
            0 => (x, y),
            1 => (y, self.source_h - 1 - x),
            2 => (self.source_w - 1 - x, self.source_h - 1 - y),
            3 => (self.source_w - 1 - y, x),
            _ => unreachable!("transform checked at entry"),
        };
        (sy * self.source_w + sx) * CHANNELS
    }
}

/// Copy the requested crop through a lossless index permutation. The caller's
/// source buffer is borrowed, and every payload length is validated before
/// allocating. Cancellation is observed before allocation, between output
/// rows, and once before return. A cancelled operation returns no partial
/// pixels. This function publishes no result beyond its returned buffer.
pub fn transform_crop(
    source: Plane<'_>,
    draft: PhotoCrop,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Pixels, PixelError> {
    let p = Plan::checked(source.size, source.bytes.len(), draft)?;
    if is_cancelled() {
        return Err(PixelError::Cancelled);
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(p.output_bytes)
        .map_err(|_| PixelError::AllocationUnavailable)?;
    let x0 = p.crop.x as usize;
    let y0 = p.crop.y as usize;
    let width = p.output.width as usize;
    let height = p.output.height as usize;
    for dy in 0..height {
        if is_cancelled() {
            return Err(PixelError::Cancelled);
        }
        let y = y0 + dy;
        if p.transform.turns == 0 && !p.transform.flip_x {
            // With these orientations a requested row remains contiguous.
            let start = p.source_index(x0, y);
            bytes.extend_from_slice(&source.bytes[start..start + width * CHANNELS]);
        } else {
            for dx in 0..width {
                let at = p.source_index(x0 + dx, y);
                bytes.extend_from_slice(&source.bytes[at..at + CHANNELS]);
            }
        }
    }
    if is_cancelled() {
        return Err(PixelError::Cancelled);
    }
    debug_assert_eq!(bytes.len(), p.output_bytes);
    Ok(Pixels {
        size: p.output,
        layout: source.layout,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo_crop::{Field, TransformAction};
    use std::cell::Cell;

    const SOURCE: ImageSize = ImageSize {
        width: 5,
        height: 3,
    };

    // Unique values in every channel and alpha; generated from a 5x3
    // mathematical row matrix by independently rotating rows/columns.
    fn source_bytes() -> Vec<u8> {
        coded_pixels(1..=15)
    }

    fn coded_pixels(ids: impl IntoIterator<Item = u8>) -> Vec<u8> {
        ids.into_iter()
            .flat_map(|id| [id, 3 * id + 19, 250 - 11 * id, 17 * id])
            .collect()
    }

    fn start() -> PhotoCrop {
        PhotoCrop::new(ImageBounds::new(SOURCE.width, SOURCE.height).unwrap())
    }

    fn plane(bytes: &[u8], layout: Layout) -> Plane<'_> {
        Plane {
            size: SOURCE,
            bytes,
            layout,
        }
    }

    // Four clockwise orientations, each then in default/X/Y/X+Y order.
    // Generate from independent forward row/column operations, not source_index().
    #[rustfmt::skip]
    const ORACLE: [[[u8; 15]; 4]; 4] = [
        [
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            [5, 4, 3, 2, 1, 10, 9, 8, 7, 6, 15, 14, 13, 12, 11],
            [11, 12, 13, 14, 15, 6, 7, 8, 9, 10, 1, 2, 3, 4, 5],
            [15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1],
        ],
        [
            [11, 6, 1, 12, 7, 2, 13, 8, 3, 14, 9, 4, 15, 10, 5],
            [1, 6, 11, 2, 7, 12, 3, 8, 13, 4, 9, 14, 5, 10, 15],
            [15, 10, 5, 14, 9, 4, 13, 8, 3, 12, 7, 2, 11, 6, 1],
            [5, 10, 15, 4, 9, 14, 3, 8, 13, 2, 7, 12, 1, 6, 11],
        ],
        [
            [15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1],
            [11, 12, 13, 14, 15, 6, 7, 8, 9, 10, 1, 2, 3, 4, 5],
            [5, 4, 3, 2, 1, 10, 9, 8, 7, 6, 15, 14, 13, 12, 11],
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        ],
        [
            [5, 10, 15, 4, 9, 14, 3, 8, 13, 2, 7, 12, 1, 6, 11],
            [15, 10, 5, 14, 9, 4, 13, 8, 3, 12, 7, 2, 11, 6, 1],
            [1, 6, 11, 2, 7, 12, 3, 8, 13, 4, 9, 14, 5, 10, 15],
            [11, 6, 1, 12, 7, 2, 13, 8, 3, 14, 9, 4, 15, 10, 5],
        ],
    ];

    #[test]
    fn matches_asymmetric_oracle_for_all_rotations_both_flips_and_channel_labels() {
        let src = source_bytes();
        let mut draft = start();
        for groups in ORACLE {
            for (i, expected) in groups.into_iter().enumerate() {
                let mut transformed = draft;
                if i & 1 != 0 {
                    transformed = transformed.transform_by(TransformAction::FlipHorizontal);
                }
                if i & 2 != 0 {
                    transformed = transformed.transform_by(TransformAction::FlipVertical);
                }
                let size = transformed.oriented_size();
                for layout in [Layout::Rgba8, Layout::Bgra8] {
                    let full = transform_crop(plane(&src, layout), transformed, || false).unwrap();
                    assert_eq!(full.size(), size);
                    assert_eq!(full.layout(), layout);
                    assert_eq!(full.as_bytes(), coded_pixels(expected));
                    assert_eq!(src, source_bytes());

                    // Crop in final, not source, axes; independently index
                    // the golden transformed rows for the inner rectangle.
                    let subset = transformed
                        .set_pixel(Field::Width, f64::from(size.width - 2))
                        .unwrap()
                        .set_pixel(Field::Height, f64::from(size.height - 2))
                        .unwrap()
                        .set_pixel(Field::Left, 1.)
                        .unwrap()
                        .set_pixel(Field::Top, 1.)
                        .unwrap();
                    let w = size.width as usize;
                    let h = size.height as usize;
                    let result = transform_crop(plane(&src, layout), subset, || false).unwrap();
                    assert_eq!(
                        result.size(),
                        ImageSize {
                            width: size.width - 2,
                            height: size.height - 2
                        }
                    );
                    let rows = expected.chunks_exact(w).skip(1).take(h - 2);
                    let pixels = rows.flat_map(|row| row[1..w - 1].iter().copied());
                    assert_eq!(result.into_bytes(), coded_pixels(pixels));
                }
            }
            draft = draft.transform_by(TransformAction::RotateClockwise);
        }
    }

    #[test]
    fn flipping_before_rotation_does_not_flip_the_wrong_final_axis() {
        let src = source_bytes();
        let d = start()
            .transform_by(TransformAction::FlipHorizontal)
            .transform_by(TransformAction::RotateClockwise);
        let result = transform_crop(plane(&src, Layout::Bgra8), d, || false).unwrap();
        assert_eq!(
            result.size(),
            ImageSize {
                width: 3,
                height: 5
            }
        );
        assert_eq!(
            result.as_bytes(),
            coded_pixels([15, 10, 5, 14, 9, 4, 13, 8, 3, 12, 7, 2, 11, 6, 1])
        );
        // Opposite corner after the combined transform, 1px crop.
        let single = d
            .set_pixel(Field::Width, 1.)
            .unwrap()
            .set_pixel(Field::Height, 1.)
            .unwrap()
            .set_pixel(Field::Left, 2.)
            .unwrap()
            .set_pixel(Field::Top, 4.)
            .unwrap();
        let picked = transform_crop(plane(&src, Layout::Rgba8), single, || false).unwrap();
        assert_eq!(
            picked.size(),
            ImageSize {
                width: 1,
                height: 1
            }
        );
        assert_eq!(picked.as_bytes(), coded_pixels([1]));
    }

    #[test]
    fn rejects_zero_mismatch_extra_truncated_and_extreme_sizes_before_work() {
        let src = source_bytes();
        let bad_source = [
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
        ];
        for size in bad_source {
            let source = Plane {
                size,
                layout: Layout::Rgba8,
                bytes: &[],
            };
            assert_eq!(
                transform_crop(source, start(), || panic!("validation before any work")),
                Err(PixelError::InvalidDimensions)
            );
        }
        let rotated = start().transform_by(TransformAction::RotateClockwise);
        let wrong_grid = Plane {
            size: rotated.oriented_size(),
            layout: Layout::Bgra8,
            bytes: &src,
        };
        assert_eq!(
            transform_crop(wrong_grid, rotated, || panic!("validation before any work")),
            Err(PixelError::SourceGridMismatch)
        );
        let mut extra = src.clone();
        extra.extend_from_slice(&[0; 4]);
        for invalid in [&src[..0], &src[..59], &extra[..61], &extra[..64]] {
            assert_eq!(
                transform_crop(plane(invalid, Layout::Rgba8), start(), || panic!(
                    "validation before any work"
                )),
                Err(PixelError::ByteCountMismatch)
            );
        }
        assert_eq!(
            byte_count(ImageSize {
                width: u32::MAX,
                height: u32::MAX
            }),
            None
        );
        assert!(Plan::checked(SOURCE, usize::MAX, start()).is_err());
    }

    #[test]
    fn full_legacy_boundary_validates_without_allocating_a_large_fixture() {
        let size = ImageSize {
            width: 4_000,
            height: 4_000,
        };
        let d = PhotoCrop::new(ImageBounds::new(size.width, size.height).unwrap());
        let bytes = 64_000_000;
        let plan = Plan::checked(size, bytes, d).unwrap();
        assert_eq!(plan.output_bytes, bytes);
        assert_eq!(plan.output_bytes + bytes, MAX_LIVE_PIXEL_BYTES);
        assert!(matches!(
            Plan::checked(size, bytes + 4, d),
            Err(PixelError::ByteCountMismatch)
        ));
        assert!(ImageBounds::new(size.width, size.height + 1).is_none());
        assert!(ImageBounds::new(4_096, 1).is_some());
    }

    #[test]
    fn cancellation_at_start_during_rows_or_final_check_never_returns_partial_data() {
        let src = source_bytes();
        let original = src.clone();
        let d = start().transform_by(TransformAction::RotateClockwise);
        // Initial check, five row boundaries, and final check.
        for limit in [1, 3, 7] {
            let checks = Cell::new(0);
            let result = transform_crop(plane(&src, Layout::Bgra8), d, || {
                checks.set(checks.get() + 1);
                checks.get() == limit
            });
            assert_eq!(result, Err(PixelError::Cancelled));
            assert_eq!(checks.get(), limit);
            assert_eq!(src, original);
        }
        assert!(transform_crop(plane(&src, Layout::Bgra8), d, || false).is_ok());
    }
}
