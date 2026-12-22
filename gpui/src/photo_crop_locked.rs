//! Exact integer geometry for an editor-only aspect lock. This carries no
//! file, pixel, paint, transform-generation or Review authority.
use super::{
    AspectRatio, Crop, Delta, Field, Handle, ImageBounds, ImageSize, PhotoCrop, Point, Transform,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OutsideLock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LockedCrop {
    grid: ImageBounds,
    ratio: AspectRatio,
    crop: Crop,
}

impl LockedCrop {
    /// Adopt already exact dimensions without fitting, rounding or moving
    /// them. In particular, invalid editor text cannot manufacture a crop.
    pub fn new(grid: ImageBounds, ratio: AspectRatio, crop: Crop) -> Option<Self> {
        let (w, h) = ratio.parts();
        (AspectRatio::preset(w, h) == Some(ratio)
            && crop.width > 0
            && crop.height > 0
            && crop.width % w == 0
            && crop.height % h == 0
            && crop.width / w == crop.height / h
            && crop.x.checked_add(crop.width)? <= grid.0.width
            && crop.y.checked_add(crop.height)? <= grid.0.height)
            .then_some(Self { grid, ratio, crop })
    }

    /// Intentional preset selection retains the reference centered-fit
    /// behavior. Subsequent locked edits never slide or clamp the anchors.
    pub fn fit(before: PhotoCrop, ratio: AspectRatio) -> Option<Self> {
        let (w, h) = ratio.parts();
        if AspectRatio::preset(w, h) != Some(ratio) {
            return None;
        }
        let size = before.oriented_size();
        Self::new(
            ImageBounds::new(size.width, size.height)?,
            ratio,
            before.choose_aspect(Some(ratio))?.crop(),
        )
    }

    pub fn bounds(self) -> Crop {
        self.crop
    }

    pub fn ratio(self) -> AspectRatio {
        self.ratio
    }

    /// Numeric size edits snap to nearest whole ratio unit while preserving
    /// top-left; offset edits preserve both dimensions. Either an invalid
    /// raw driven value or an invalid resulting paired edge is refused.
    pub fn edit(self, field: Field, value: u32) -> Result<Self, OutsideLock> {
        let mut crop = self.crop;
        match field {
            Field::Left => crop.x = value,
            Field::Top => crop.y = value,
            Field::Width | Field::Height => {
                let horizontal = field == Field::Width;
                let raw_limit = if horizontal {
                    self.grid.0.width - crop.x
                } else {
                    self.grid.0.height - crop.y
                };
                if value == 0 || value > raw_limit {
                    return Err(OutsideLock);
                }
                let size = projected(
                    self.ratio,
                    horizontal.then_some(value),
                    (!horizontal).then_some(value),
                )?
                .ok_or(OutsideLock)?;
                crop.width = size.width;
                crop.height = size.height;
            }
        }
        Self::new(self.grid, self.ratio, crop).ok_or(OutsideLock)
    }

    /// Draw into one quadrant with a fixed starting point. An endpoint
    /// outside the picture is rejected even if projection would fit.
    pub fn draw(self, start: Point, delta: Delta) -> Result<Option<Self>, OutsideLock> {
        let iw = self.grid.0.width;
        let ih = self.grid.0.height;
        if start.x > iw || start.y > ih {
            return Err(OutsideLock);
        }
        let end_x = moved(start.x, delta.x, iw)?;
        let end_y = moved(start.y, delta.y, ih)?;
        if (end_x, end_y) == (start.x, start.y) {
            return Ok(None);
        }
        let horizontal = if end_x < start.x || end_x == iw && end_x == start.x {
            Anchor::End(start.x)
        } else {
            Anchor::Start(start.x)
        };
        let vertical = if end_y < start.y || end_y == ih && end_y == start.y {
            Anchor::End(start.y)
        } else {
            Anchor::Start(start.y)
        };
        let Some(size) = projected(
            self.ratio,
            Some(start.x.abs_diff(end_x)),
            Some(start.y.abs_diff(end_y)),
        )?
        else {
            return Ok(None);
        };
        self.place(horizontal, vertical, size)
    }

    /// Corners keep both opposite edges. A side keeps its opposite edge
    /// and centers the paired axis to the nearest pixel (ties toward the
    /// positive coordinate). No cross-over, clamp or frame-edge snap.
    pub fn resize(self, handle: Handle, delta: Delta) -> Result<Option<Self>, OutsideLock> {
        use Handle::*;
        let horizontal = if matches!(handle, NorthWest | West | SouthWest) {
            Edge::Min
        } else if matches!(handle, NorthEast | East | SouthEast) {
            Edge::Max
        } else {
            Edge::Center
        };
        let vertical = if matches!(handle, NorthWest | North | NorthEast) {
            Edge::Min
        } else if matches!(handle, SouthWest | South | SouthEast) {
            Edge::Max
        } else {
            Edge::Center
        };
        if (horizontal == Edge::Center || delta.x == 0)
            && (vertical == Edge::Center || delta.y == 0)
        {
            return Ok(None);
        }
        let (x, w) = anchored_axis(
            self.crop.x,
            self.crop.width,
            self.grid.0.width,
            horizontal,
            delta.x,
        )?;
        let (y, h) = anchored_axis(
            self.crop.y,
            self.crop.height,
            self.grid.0.height,
            vertical,
            delta.y,
        )?;
        let Some(size) = projected(self.ratio, w, h)? else {
            return Ok(None);
        };
        self.place(x, y, size)
    }

    fn place(self, x: Anchor, y: Anchor, size: ImageSize) -> Result<Option<Self>, OutsideLock> {
        let crop = Crop {
            x: x.place(size.width, self.grid.0.width)?,
            y: y.place(size.height, self.grid.0.height)?,
            width: size.width,
            height: size.height,
        };
        let next = Self::new(self.grid, self.ratio, crop).ok_or(OutsideLock)?;
        Ok((next != self).then_some(next))
    }
}

/// Read-only label for a checked transformed viewport. A reflected
/// diagonal still swaps axes; a half-turn or pure mirror does not.
pub fn visual_ratio(ratio: AspectRatio, pose: Transform) -> Option<AspectRatio> {
    let (w, h) = ratio.parts();
    match pose.turns {
        0 | 2 => AspectRatio::preset(w, h),
        1 | 3 => AspectRatio::preset(h, w),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Min,
    Max,
    Center,
}

enum Anchor {
    Start(u32),
    End(u32),
    Center(u32),
}

impl Anchor {
    fn place(self, extent: u32, limit: u32) -> Result<u32, OutsideLock> {
        let start = match self {
            Self::Start(start) => start,
            Self::End(end) => end.checked_sub(extent).ok_or(OutsideLock)?,
            Self::Center(twice_center) => {
                let twice_start = twice_center.checked_sub(extent).ok_or(OutsideLock)?;
                if twice_center.checked_add(extent).ok_or(OutsideLock)? > 2 * limit {
                    return Err(OutsideLock);
                }
                twice_start.div_ceil(2)
            }
        };
        if start.checked_add(extent).ok_or(OutsideLock)? > limit {
            return Err(OutsideLock);
        }
        Ok(start)
    }
}

fn moved(pos: u32, delta: i64, limit: u32) -> Result<u32, OutsideLock> {
    let pos = i64::from(pos).checked_add(delta).ok_or(OutsideLock)?;
    u32::try_from(pos)
        .ok()
        .filter(|&x| x <= limit)
        .ok_or(OutsideLock)
}

fn anchored_axis(
    start: u32,
    extent: u32,
    limit: u32,
    edge: Edge,
    delta: i64,
) -> Result<(Anchor, Option<u32>), OutsideLock> {
    let end = start + extent;
    match edge {
        Edge::Min => {
            let moved = moved(start, delta, limit)?;
            let raw = end
                .checked_sub(moved)
                .filter(|&w| w > 0)
                .ok_or(OutsideLock)?;
            Ok((Anchor::End(end), Some(raw)))
        }
        Edge::Max => {
            let moved = moved(end, delta, limit)?;
            let raw = moved
                .checked_sub(start)
                .filter(|&w| w > 0)
                .ok_or(OutsideLock)?;
            Ok((Anchor::Start(start), Some(raw)))
        }
        Edge::Center => Ok((Anchor::Center(2 * start + extent), None)),
    }
}

// Integer projection onto the ratio's diagonal (or its one driven axis),
// rounded to the nearest whole ratio unit with positive half ties.
fn projected(
    ratio: AspectRatio,
    w: Option<u32>,
    h: Option<u32>,
) -> Result<Option<ImageSize>, OutsideLock> {
    let (rw, rh) = ratio.parts();
    let (x, y) = (u64::from(rw), u64::from(rh));
    let (numerator, denominator) = match (w, h) {
        (Some(w), Some(h)) => (u64::from(w) * x + u64::from(h) * y, x * x + y * y),
        (Some(w), None) => (u64::from(w), x),
        (None, Some(h)) => (u64::from(h), y),
        (None, None) => return Ok(None),
    };
    // AspectRatio exposed by this crate is always a nonzero bounded preset.
    let units = (numerator + denominator / 2)
        .checked_div(denominator)
        .ok_or(OutsideLock)?;
    if units == 0 {
        return Ok(None);
    }
    Ok(Some(ImageSize {
        width: u32::try_from(units * x).map_err(|_| OutsideLock)?,
        height: u32::try_from(units * y).map_err(|_| OutsideLock)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::CROP_RATIOS;
    use super::*;

    const fn crop(x: u32, y: u32, width: u32, height: u32) -> Crop {
        Crop {
            x,
            y,
            width,
            height,
        }
    }

    const fn delta(x: i64, y: i64) -> Delta {
        Delta { x, y }
    }

    fn grid() -> ImageBounds {
        ImageBounds::new(100, 140).unwrap()
    }

    fn locked() -> LockedCrop {
        LockedCrop::new(
            grid(),
            AspectRatio::preset(4, 3).unwrap(),
            crop(23, 19, 24, 18),
        )
        .unwrap()
    }

    #[test]
    fn preset_center_fit_then_exact_numeric_edits_keep_anchor() {
        let old = PhotoCrop::new(grid())
            .set_pixel(Field::Width, 23.)
            .unwrap()
            .set_pixel(Field::Height, 31.)
            .unwrap()
            .set_pixel(Field::Left, 12.)
            .unwrap()
            .set_pixel(Field::Top, 19.)
            .unwrap();
        let fit = LockedCrop::fit(old, AspectRatio::preset(4, 3).unwrap()).unwrap();
        assert_eq!(fit.bounds(), crop(14, 27, 20, 15));
        assert_eq!(old.crop(), crop(12, 19, 23, 31));
        assert_eq!(
            fit.edit(Field::Width, 27).unwrap().bounds(),
            crop(14, 27, 28, 21)
        );
        assert_eq!(
            fit.edit(Field::Height, 19).unwrap().bounds(),
            crop(14, 27, 24, 18)
        );
        assert_eq!(
            fit.edit(Field::Left, 80).unwrap().bounds(),
            crop(80, 27, 20, 15)
        );
        assert!(fit.edit(Field::Left, 81).is_err());
        assert!(fit.edit(Field::Width, 87).is_err());
        assert!(fit.edit(Field::Width, 0).is_err());
        assert!(fit.edit(Field::Width, 1).is_err());
        let near_end = fit.edit(Field::Top, 125).unwrap();
        assert!(near_end.edit(Field::Width, 28).is_err()); // paired height overflows
    }

    #[test]
    fn all_eight_handles_fix_the_opposite_edges_or_center_the_paired_axis() {
        use Handle::*;
        for (handle, drag, expected) in [
            (NorthWest, delta(-8, -6), crop(15, 13, 32, 24)),
            (North, delta(65, -6), crop(19, 13, 32, 24)),
            (NorthEast, delta(8, -6), crop(23, 13, 32, 24)),
            (East, delta(8, 55), crop(23, 16, 32, 24)),
            (SouthEast, delta(8, 6), crop(23, 19, 32, 24)),
            (South, delta(65, 6), crop(19, 19, 32, 24)),
            (SouthWest, delta(-8, 6), crop(15, 19, 32, 24)),
            (West, delta(-8, 55), crop(15, 16, 32, 24)),
        ] {
            assert_eq!(
                locked().resize(handle, drag).unwrap().unwrap().bounds(),
                expected,
                "{handle:?}"
            );
        }
        assert_eq!(locked().resize(East, delta(0, 99)), Ok(None));
        assert_eq!(locked().resize(North, delta(99, 0)), Ok(None));
        let odd =
            LockedCrop::new(grid(), AspectRatio::preset(3, 2).unwrap(), crop(2, 5, 9, 6)).unwrap();
        assert_eq!(
            odd.resize(South, delta(0, 2)).unwrap().unwrap().bounds(),
            crop(1, 5, 12, 8)
        );
    }

    #[test]
    fn every_draw_quadrant_retains_the_exact_anchor_and_aspect() {
        let origin = Point { x: 45, y: 50 };
        for (d, expected) in [
            (delta(8, 6), crop(45, 50, 8, 6)),
            (delta(-8, 6), crop(37, 50, 8, 6)),
            (delta(8, -6), crop(45, 44, 8, 6)),
            (delta(-8, -6), crop(37, 44, 8, 6)),
        ] {
            assert_eq!(
                locked().draw(origin, d).unwrap().unwrap().bounds(),
                expected
            );
        }
        assert_eq!(locked().draw(origin, delta(0, 0)), Ok(None));
        assert_eq!(locked().draw(origin, delta(1, 0)), Ok(None));
        assert_eq!(
            locked()
                .draw(Point { x: 100, y: 70 }, delta(0, 8))
                .unwrap()
                .unwrap()
                .bounds(),
            crop(96, 70, 4, 3)
        );
    }

    #[test]
    fn no_clamp_or_snap_for_crossovers_outside_edges_or_paired_overflow() {
        use Handle::*;
        for (handle, d) in [
            (NorthWest, delta(24, -12)), // requested edge meets its opposite corner
            (SouthEast, delta(-30, 18)), // one axis crosses even if other expands
            (East, delta(54, 0)),        // driving edge itself leaves frame
            (West, delta(i64::MIN, 0)),
            (South, delta(0, i64::MAX)),
        ] {
            assert_eq!(locked().resize(handle, d), Err(OutsideLock), "{handle:?}");
        }
        let near_right = LockedCrop::new(
            grid(),
            AspectRatio::preset(4, 3).unwrap(),
            crop(22, 19, 24, 18),
        )
        .unwrap();
        // Raw width 78 ends exactly at the frame edge; projecting to the
        // nearest 80-pixel multiple would move beyond it, not clamp to 76.
        assert_eq!(near_right.resize(East, delta(54, 0)), Err(OutsideLock));
        let near_top = LockedCrop::new(
            grid(),
            AspectRatio::preset(4, 3).unwrap(),
            crop(5, 1, 20, 15),
        )
        .unwrap();
        assert_eq!(near_top.resize(East, delta(20, 0)), Err(OutsideLock));
        assert_eq!(
            locked().draw(Point { x: 98, y: 40 }, delta(3, 1)),
            Err(OutsideLock)
        );
        assert_eq!(
            locked().draw(Point { x: 101, y: 4 }, delta(-2, 3)),
            Err(OutsideLock)
        );
        assert_eq!(
            locked().draw(Point { x: 1, y: 10 }, delta(0, i64::MAX)),
            Err(OutsideLock)
        );
    }

    #[test]
    fn tiny_grids_impossible_presets_and_invalid_submissions_refuse() {
        let bounds = ImageBounds::new(1, 2).unwrap();
        let wide = AspectRatio::preset(16, 9).unwrap();
        assert!(LockedCrop::fit(PhotoCrop::new(bounds), wide).is_none());
        assert!(LockedCrop::new(bounds, wide, crop(0, 0, 1, 2)).is_none());
        let ratio = AspectRatio::preset(1, 2).unwrap();
        assert!(LockedCrop::new(bounds, ratio, crop(0, 0, 0, 2)).is_none());
        assert!(LockedCrop::new(bounds, ratio, crop(u32::MAX, 0, 1, 2)).is_none());
        assert_eq!(
            LockedCrop::fit(PhotoCrop::new(bounds), ratio)
                .unwrap()
                .bounds(),
            crop(0, 0, 1, 2)
        );
    }

    #[test]
    fn all_supported_ratios_follow_only_the_display_axis_swap() {
        for ratio in CROP_RATIOS {
            let (w, h) = ratio.parts();
            for turns in 0..=3 {
                for (flip_x, flip_y) in [(false, false), (true, false), (false, true)] {
                    let pose = Transform {
                        turns,
                        flip_x,
                        flip_y,
                    };
                    assert_eq!(
                        visual_ratio(ratio, pose).unwrap().parts(),
                        if turns % 2 == 0 { (w, h) } else { (h, w) }
                    );
                }
            }
            assert!(
                visual_ratio(
                    ratio,
                    Transform {
                        turns: 4,
                        flip_x: false,
                        flip_y: false
                    }
                )
                .is_none()
            );
        }
    }
}
