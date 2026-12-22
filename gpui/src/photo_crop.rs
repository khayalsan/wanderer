//! Pixel geometry for a photograph whose visual orientation is already known.
//! No image data, file actions, rendering or metadata interpretation.
#[path = "photo_crop_locked.rs"]
pub mod locked;

const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u64 = 16_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

/// A validated source grid. Crop geometry cannot enlarge it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageBounds(ImageSize);

impl ImageBounds {
    /// Stay within the existing GPUI Quick Preview geometry envelope. The
    /// caller must supply the dimensions of the already oriented image, not
    /// the raw JPEG header when its display orientation differs.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        (width > 0
            && height > 0
            && width <= MAX_SIDE
            && height <= MAX_SIDE
            && u64::from(width) * u64::from(height) <= MAX_PIXELS)
            .then_some(Self(ImageSize { width, height }))
    }
}

/// Integer edges in the current, transformed image coordinate system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Point {
    pub x: u32,
    pub y: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Delta {
    pub x: i64,
    pub y: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Handle {
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Field {
    Left,
    Top,
    Width,
    Height,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransformAction {
    RotateClockwise,
    FlipHorizontal,
    FlipVertical,
}

/// Paint clockwise rotation first, then flip on the transformed screen axes.
/// This is relative to the caller's original visual image (no EXIF assumption).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Transform {
    pub turns: u8,
    pub flip_x: bool,
    pub flip_y: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AspectRatio(u32, u32);

pub const CROP_RATIOS: [AspectRatio; 9] = [
    AspectRatio(1, 1),
    AspectRatio(1, 2),
    AspectRatio(2, 1),
    AspectRatio(2, 3),
    AspectRatio(3, 2),
    AspectRatio(3, 4),
    AspectRatio(4, 3),
    AspectRatio(9, 16),
    AspectRatio(16, 9),
];

impl AspectRatio {
    pub fn preset(width: u32, height: u32) -> Option<Self> {
        CROP_RATIOS.into_iter().find(|&r| r == Self(width, height))
    }

    pub fn parts(self) -> (u32, u32) {
        (self.0, self.1)
    }
}

/// One immutable crop draft, including its pending transform and aspect.
/// For a pointer gesture call move/draw/resize repeatedly on the same
/// gesture-start snapshot with deltas in image pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhotoCrop {
    original: ImageBounds,
    transform: Transform,
    crop: Crop,
    aspect: Option<AspectRatio>,
}

impl PhotoCrop {
    pub fn new(original: ImageBounds) -> Self {
        let ImageSize { width, height } = original.0;
        Self {
            original,
            transform: Transform::default(),
            crop: Crop {
                x: 0,
                y: 0,
                width,
                height,
            },
            aspect: None,
        }
    }

    pub fn reset(self) -> Self {
        Self::new(self.original)
    }

    /// Dimensions of the caller's original, already visually oriented pixel grid.
    pub fn source_size(self) -> ImageSize {
        self.original.0
    }

    pub fn crop(self) -> Crop {
        self.crop
    }

    pub fn transform(self) -> Transform {
        self.transform
    }

    /// The checked Crop scene uses one equivalent tuple for each orientation.
    /// Mirrors act on the final screen axes: both flips equal a half-turn,
    /// and removing a half-turn swaps which one-axis reflection is used.
    /// No crop geometry changes under this equivalent representation.
    #[cfg(all(target_os = "linux", feature = "ui"))]
    pub(crate) fn canonical_checked_pose(mut self) -> Option<Self> {
        let Transform {
            turns,
            flip_x,
            flip_y,
        } = self.transform;
        self.transform = match (turns, flip_x, flip_y) {
            (4.., _, _) => return None,
            (_, true, true) => Transform {
                turns: (turns + 2) % 4,
                flip_x: false,
                flip_y: false,
            },
            (2..=3, true, false) | (2..=3, false, true) => Transform {
                turns: turns - 2,
                flip_x: flip_y,
                flip_y: flip_x,
            },
            _ => self.transform,
        };
        Some(self)
    }

    pub fn aspect(self) -> Option<AspectRatio> {
        self.aspect
    }

    pub fn oriented_size(self) -> ImageSize {
        let ImageSize { width, height } = self.original.0;
        if self.transform.turns % 2 == 0 {
            ImageSize { width, height }
        } else {
            ImageSize {
                width: height,
                height: width,
            }
        }
    }

    pub fn transform_by(mut self, action: TransformAction) -> Self {
        let Crop {
            x,
            y,
            width,
            height,
        } = self.crop;
        let size = self.oriented_size();
        match action {
            TransformAction::RotateClockwise => {
                self.transform = Transform {
                    turns: (self.transform.turns + 1) % 4,
                    flip_x: self.transform.flip_y,
                    flip_y: self.transform.flip_x,
                };
                self.crop = Crop {
                    x: size.height - y - height,
                    y: x,
                    width: height,
                    height: width,
                };
                self.aspect = self.aspect.map(|r| AspectRatio(r.1, r.0));
            }
            TransformAction::FlipHorizontal => {
                self.transform.flip_x = !self.transform.flip_x;
                self.crop.x = size.width - x - width;
            }
            TransformAction::FlipVertical => {
                self.transform.flip_y = !self.transform.flip_y;
                self.crop.y = size.height - y - height;
            }
        }
        self
    }

    pub fn choose_aspect(mut self, aspect: Option<AspectRatio>) -> Option<Self> {
        if let Some(ratio) = aspect {
            let image = self.oriented_size();
            let start = FloatRect::from(self.crop);
            let (rw, rh) = ratio.parts();
            let scale = (start.w / f64::from(rw))
                .min(start.h / f64::from(rh))
                .floor();
            let (w, h) = scaled_ratio(
                Constraint::exact(ratio),
                scale,
                f64::from(image.width),
                f64::from(image.height),
            )?;
            self.crop = bounded(
                FloatRect {
                    x: start.x + (start.w - w) / 2.,
                    y: start.y + (start.h - h) / 2.,
                    w,
                    h,
                },
                image,
            );
        }
        self.aspect = aspect;
        Some(self)
    }

    /// A nonfinite value is refused; finite offsets/dimensions are snapped
    /// and clamped as in 1.5. Exact ratio dimensions may shift an edge in
    /// order to remain entirely inside the oriented image.
    pub fn set_pixel(mut self, field: Field, value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        let image = self.oriented_size();
        let mut r = FloatRect::from(self.crop);
        match (field, self.aspect) {
            (Field::Left, _) => r.x = value,
            (Field::Top, _) => r.y = value,
            (Field::Width | Field::Height, Some(ratio)) => {
                let factor = if field == Field::Width {
                    ratio.0
                } else {
                    ratio.1
                };
                (r.w, r.h) = scaled_ratio(
                    Constraint::exact(ratio),
                    value / f64::from(factor),
                    f64::from(image.width),
                    f64::from(image.height),
                )?;
            }
            (Field::Width, None) => r.w = value,
            (Field::Height, None) => r.h = value,
        }
        self.crop = bounded(r, image);
        Some(self)
    }

    pub fn move_by(mut self, delta: Delta) -> Self {
        let mut r = FloatRect::from(self.crop);
        r.x += delta.x as f64;
        r.y += delta.y as f64;
        self.crop = bounded(r, self.oriented_size());
        self
    }

    /// No movement, an out-of-bounds anchor, or a quadrant too small for the
    /// chosen exact ratio produces no new crop.
    pub fn draw(mut self, anchor: Point, delta: Delta, shift: bool) -> Option<Self> {
        let image = self.oriented_size();
        if anchor.x > image.width || anchor.y > image.height || delta == (Delta { x: 0, y: 0 }) {
            return None;
        }
        let west = delta.x < 0 || (delta.x == 0 && anchor.x == image.width);
        let north = delta.y < 0 || (delta.y == 0 && anchor.y == image.height);
        let max_w = f64::from(if west {
            anchor.x
        } else {
            image.width - anchor.x
        });
        let max_h = f64::from(if north {
            anchor.y
        } else {
            image.height - anchor.y
        });
        if max_w < 1. || max_h < 1. {
            return None;
        }
        let w = (delta.x as f64).abs();
        let h = (delta.y as f64).abs();
        let (w, h) = if let Some(ratio) = self.constraint(shift) {
            projected_ratio(ratio, w, h, max_w, max_h, true, true)?
        } else {
            (w.clamp(1., max_w), h.clamp(1., max_h))
        };
        self.crop = bounded(
            FloatRect {
                x: f64::from(anchor.x) - if west { w } else { 0. },
                y: f64::from(anchor.y) - if north { h } else { 0. },
                w,
                h,
            },
            image,
        );
        Some(self)
    }

    pub fn resize(mut self, handle: Handle, delta: Delta, shift: bool) -> Self {
        use Handle::*;
        let west = matches!(handle, NorthWest | SouthWest | West);
        let east = matches!(handle, NorthEast | SouthEast | East);
        let north = matches!(handle, NorthWest | NorthEast | North);
        let south = matches!(handle, SouthWest | SouthEast | South);
        let image = self.oriented_size();
        let start = FloatRect::from(self.crop);
        let iw = f64::from(image.width);
        let ih = f64::from(image.height);
        let right = start.x + start.w;
        let bottom = start.y + start.h;
        let cx = start.x + start.w / 2.;
        let cy = start.y + start.h / 2.;
        let max_w = if west {
            right
        } else if east {
            iw - start.x
        } else {
            (2. * cx.min(iw - cx)).floor()
        };
        let max_h = if north {
            bottom
        } else if south {
            ih - start.y
        } else {
            (2. * cy.min(ih - cy)).floor()
        };
        let dx = delta.x as f64;
        let dy = delta.y as f64;
        let w = start.w
            + if west {
                -dx
            } else if east {
                dx
            } else {
                0.
            };
        let h = start.h
            + if north {
                -dy
            } else if south {
                dy
            } else {
                0.
            };
        let (w, h) = if let Some(ratio) = self.constraint(shift) {
            let Some(size) =
                projected_ratio(ratio, w, h, max_w, max_h, west || east, north || south)
            else {
                return self;
            };
            size
        } else {
            (w.clamp(1., max_w), h.clamp(1., max_h))
        };
        self.crop = bounded(
            FloatRect {
                x: if west {
                    right - w
                } else if east {
                    start.x
                } else {
                    cx - w / 2.
                },
                y: if north {
                    bottom - h
                } else if south {
                    start.y
                } else {
                    cy - h / 2.
                },
                w,
                h,
            },
            image,
        );
        self
    }

    fn constraint(self, shift: bool) -> Option<Constraint> {
        self.aspect.map(Constraint::exact).or_else(|| {
            shift.then_some(Constraint {
                ratio: AspectRatio(self.crop.width, self.crop.height),
                exact: false,
            })
        })
    }

    /// Map the point into the closed rectangle of the oriented image,
    /// including its far edge. The viewport is the actual image content
    /// rectangle, not the whole pane or a letterboxed outer container.
    pub fn map_point(self, view: Viewport, x: f64, y: f64) -> Option<Point> {
        let size = self.oriented_size();
        Some(Point {
            x: map_axis(view.left, view.width, size.width, x)?,
            y: map_axis(view.top, view.height, size.height, y)?,
        })
    }
}

/// A non-empty, finite screen-space rectangle with representable edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl Viewport {
    pub fn new(left: f64, top: f64, width: f64, height: f64) -> Option<Self> {
        let right = left + width;
        let bottom = top + height;
        (left.is_finite()
            && top.is_finite()
            && width > 0.
            && height > 0.
            && right.is_finite()
            && bottom.is_finite()
            && left < right
            && top < bottom)
            .then_some(Self {
                left,
                top,
                width,
                height,
            })
    }
}

fn map_axis(start: f64, extent: f64, pixels: u32, at: f64) -> Option<u32> {
    if !at.is_finite() {
        return None;
    }
    if at <= start {
        return Some(0);
    }
    if at >= start + extent {
        return Some(pixels);
    }
    let offset = at - start;
    let pixels = f64::from(pixels);
    let numerator = offset * pixels;
    let value = if numerator.is_finite() {
        numerator / extent
    } else {
        offset / extent * pixels
    };
    Some(round_pixel(value).clamp(0., pixels) as u32)
}

struct FloatRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl From<Crop> for FloatRect {
    fn from(r: Crop) -> Self {
        Self {
            x: f64::from(r.x),
            y: f64::from(r.y),
            w: f64::from(r.width),
            h: f64::from(r.height),
        }
    }
}

// JS Math.round ties toward positive infinity. All emitted coordinates are
// subsequently clamped, so negative zero is immaterial.
fn round_pixel(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.
    } else {
        floor
    }
}

fn bounded(r: FloatRect, size: ImageSize) -> Crop {
    let width = round_pixel(r.w).clamp(1., f64::from(size.width)) as u32;
    let height = round_pixel(r.h).clamp(1., f64::from(size.height)) as u32;
    Crop {
        x: round_pixel(r.x).clamp(0., f64::from(size.width - width)) as u32,
        y: round_pixel(r.y).clamp(0., f64::from(size.height - height)) as u32,
        width,
        height,
    }
}

#[derive(Clone, Copy)]
struct Constraint {
    ratio: AspectRatio,
    exact: bool,
}

impl Constraint {
    fn exact(ratio: AspectRatio) -> Self {
        Self { ratio, exact: true }
    }
}

fn scaled_ratio(constraint: Constraint, scale: f64, max_w: f64, max_h: f64) -> Option<(f64, f64)> {
    if max_w < 1. || max_h < 1. {
        return None;
    }
    let (rw, rh) = (f64::from(constraint.ratio.0), f64::from(constraint.ratio.1));
    let max_scale = (max_w / rw).min(max_h / rh);
    if constraint.exact {
        let units = max_scale.floor();
        if units < 1. {
            return None;
        }
        let steps = round_pixel(scale).clamp(1., units);
        return Some((steps * rw, steps * rh));
    }
    // A Shift aspect is continuous before rounding. Forcing integer
    // multiples of the original crop would make many drags appear frozen.
    let fitted = scale.min(max_scale);
    Some((
        round_pixel(fitted * rw).clamp(1., max_w),
        round_pixel(fitted * rh).clamp(1., max_h),
    ))
}

fn projected_ratio(
    c: Constraint,
    w: f64,
    h: f64,
    max_w: f64,
    max_h: f64,
    horizontal: bool,
    vertical: bool,
) -> Option<(f64, f64)> {
    let (rw, rh) = (f64::from(c.ratio.0), f64::from(c.ratio.1));
    let scale = if horizontal && vertical {
        (w * rw + h * rh) / (rw * rw + rh * rh)
    } else if horizontal {
        w / rw
    } else {
        h / rh
    };
    scaled_ratio(c, scale.max(0.), max_w, max_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(target_os = "linux", feature = "ui"))]
    #[test]
    fn checked_poses_collapse_all_aliases_and_preserve_every_action_and_rectangle() {
        use TransformAction::{FlipHorizontal as H, FlipVertical as V, RotateClockwise as R};
        use std::collections::BTreeSet;

        // Literal display pixels and independent row/column operations.
        // A selection marks an off-centre vertical 1×2 rectangle on 3×4.
        let pixels: Vec<Vec<u8>> =
            vec![vec![0, 1, 2], vec![3, 4, 5], vec![6, 7, 8], vec![9, 10, 11]];
        let apply = |p: &[Vec<u8>], action| -> Vec<Vec<u8>> {
            match action {
                R => (0..p[0].len())
                    .map(|x| p.iter().rev().map(|row| row[x]).collect())
                    .collect(),
                H => p
                    .iter()
                    .map(|row| row.iter().rev().copied().collect())
                    .collect(),
                V => p.iter().rev().cloned().collect(),
            }
        };
        let render = |t: Transform| -> Vec<Vec<u8>> {
            let mut displayed = pixels.clone();
            for _ in 0..t.turns {
                displayed = apply(&displayed, R);
            }
            if t.flip_x {
                displayed = apply(&displayed, H);
            }
            if t.flip_y {
                displayed = apply(&displayed, V);
            }
            displayed
        };
        let rect = |p: &[Vec<u8>]| -> Crop {
            let at = |token| {
                p.iter()
                    .enumerate()
                    .find_map(|(y, row)| {
                        row.iter()
                            .position(|&v| v == token)
                            .map(|x| (x as u32, y as u32))
                    })
                    .unwrap()
            };
            let (ax, ay) = at(4);
            let (bx, by) = at(7);
            Crop {
                x: ax.min(bx),
                y: ay.min(by),
                width: ax.abs_diff(bx) + 1,
                height: ay.abs_diff(by) + 1,
            }
        };
        let base = PhotoCrop::new(ImageBounds::new(3, 4).unwrap())
            .set_pixel(Field::Width, 1.)
            .unwrap()
            .set_pixel(Field::Height, 2.)
            .unwrap()
            .set_pixel(Field::Left, 1.)
            .unwrap()
            .set_pixel(Field::Top, 1.)
            .unwrap();
        assert_eq!(base.crop(), rect(&pixels));
        let mut seen = BTreeSet::new();
        for turns in 0..4 {
            for flip_x in [false, true] {
                for flip_y in [false, true] {
                    let transform = Transform {
                        turns,
                        flip_x,
                        flip_y,
                    };
                    let expected = render(transform);
                    let alias = PhotoCrop {
                        transform,
                        crop: rect(&expected),
                        ..base
                    };
                    let canonical = alias.canonical_checked_pose().unwrap();
                    assert_eq!(canonical.crop(), alias.crop());
                    assert_eq!(render(canonical.transform()), expected);
                    let pose = canonical.transform();
                    if !seen.insert((pose.turns, pose.flip_x, pose.flip_y)) {
                        continue;
                    }
                    for action in [R, H, V] {
                        let expected = apply(&expected, action);
                        let actual = canonical
                            .transform_by(action)
                            .canonical_checked_pose()
                            .unwrap();
                        assert_eq!(render(actual.transform()), expected);
                        assert_eq!(actual.crop(), rect(&expected));
                        if actual.transform() == Transform::default() {
                            assert_eq!(actual, base);
                        }
                    }
                }
            }
        }
        assert_eq!(seen.len(), 8);
        assert_ne!(apply(&apply(&pixels, R), H), apply(&apply(&pixels, H), R));
        let invalid = PhotoCrop {
            transform: Transform {
                turns: 4,
                flip_x: false,
                flip_y: false,
            },
            ..base
        };
        assert!(invalid.canonical_checked_pose().is_none());
    }

    // Results from v1.5.0 src/photoEdit.ts, not from the Rust model.
    #[rustfmt::skip]
    const STEP: [[[u32; 4]; 3]; 8] = [
        [[30,15,21,34],[22,26,29,23],[18,27,32,18]],
        [[17,15,34,34],[13,15,43,34],[10,18,48,27]],
        [[17,15,47,34],[17,13,45,36],[18,18,48,27]],
        [[17,22,47,27],[17,17,47,37],[18,23,48,27]],
        [[17,22,47,20],[17,22,39,31],[18,27,32,18]],
        [[17,22,34,20],[22,22,25,20],[26,27,16,9]],
        [[30,22,21,20],[28,22,23,18],[34,27,16,9]],
        [[30,22,21,27],[30,27,21,17],[34,32,16,9]],
    ];

    #[rustfmt::skip]
    const OVERSHOOT: [[[u32; 4]; 3]; 8] = [
        [[0,48,51,1],[0,8,51,41],[2,18,48,27]],
        [[17,48,34,1],[34,48,1,1],[26,36,16,9]],
        [[17,48,1,1],[17,48,1,1],[18,36,16,9]],
        [[17,22,1,27],[17,35,1,1],[18,32,16,9]],
        [[17,22,1,69],[17,22,1,1],[18,27,16,9]],
        [[17,22,34,69],[0,22,68,54],[2,27,64,36]],
        [[0,22,51,69],[0,22,51,41],[2,27,48,27]],
        [[0,22,51,27],[0,15,51,41],[2,23,48,27]],
    ];

    #[rustfmt::skip]
    const DRAW: [((u32,u32,i64,i64),[Option<[u32;4]>;3]); 7] = [
        ((120,76,-50,-51),[Some([70,25,50,51]),Some([64,32,56,44]),Some([56,40,64,36])]),
        ((137,91,0,-12),[Some([136,79,1,12]),Some([131,86,6,5]),Some([121,82,16,9])]),
        ((0,0,17,5),[Some([0,0,17,5]),Some([0,0,13,10]),Some([0,0,16,9])]),
        ((6,3,-9,20),[Some([0,3,6,20]),Some([0,3,6,5]),None]),
        ((0,42,-13,18),[None,None,None]),
        ((128,78,72,92),[Some([128,78,9,13]),Some([128,78,9,7]),None]),
        ((8,7,69,-13),[Some([8,0,69,7]),Some([8,0,9,7]),None]),
    ];

    #[rustfmt::skip]
    const DIMENSIONS: [(Field,f64,[u32;4],[u32;4]); 6] = [
        (Field::Width, 77.5, [17,22,78,27], [18,27,80,45]),
        (Field::Height, 0.1, [17,22,34,1], [18,27,16,9]),
        (Field::Width, -71., [17,22,1,27], [18,27,16,9]),
        (Field::Height, 1000., [17,0,34,91], [9,19,128,72]),
        (Field::Height, 36., [17,22,34,36], [18,27,64,36]),
        (Field::Width, 8., [17,22,8,27], [18,27,16,9]),
    ];

    #[rustfmt::skip]
    const ORIENTED: [(TransformAction, u8, bool, bool, [u32;2], [u32;4]); 9] = [
        (TransformAction::FlipHorizontal, 0, true, false, [137,91], [87,27,32,18]),
        (TransformAction::RotateClockwise, 1, false, true, [91,137], [46,87,18,32]),
        (TransformAction::RotateClockwise, 2, true, false, [137,91], [18,46,32,18]),
        (TransformAction::FlipVertical, 2, true, true, [137,91], [18,27,32,18]),
        (TransformAction::RotateClockwise, 3, true, true, [91,137], [46,18,18,32]),
        (TransformAction::RotateClockwise, 0, true, true, [137,91], [87,46,32,18]),
        (TransformAction::FlipHorizontal, 0, false, true, [137,91], [18,46,32,18]),
        (TransformAction::FlipVertical, 0, false, false, [137,91], [18,27,32,18]),
        (TransformAction::RotateClockwise, 1, false, false, [91,137], [46,18,18,32]),
    ];

    const HANDLES: [Handle; 8] = [
        Handle::NorthWest,
        Handle::North,
        Handle::NorthEast,
        Handle::East,
        Handle::SouthEast,
        Handle::South,
        Handle::SouthWest,
        Handle::West,
    ];

    fn fixture() -> PhotoCrop {
        PhotoCrop::new(ImageBounds::new(137, 91).unwrap())
            .set_pixel(Field::Width, 34.)
            .unwrap()
            .set_pixel(Field::Height, 27.)
            .unwrap()
            .set_pixel(Field::Left, 17.)
            .unwrap()
            .set_pixel(Field::Top, 22.)
            .unwrap()
    }

    fn flat(c: Crop) -> [u32; 4] {
        [c.x, c.y, c.width, c.height]
    }

    #[test]
    fn reference_all_handles_keep_anchor_rules_for_free_shift_and_exact_presets() {
        let free = fixture();
        let exact = free.choose_aspect(AspectRatio::preset(16, 9)).unwrap();
        assert_eq!(flat(exact.crop()), [18, 27, 32, 18]);
        for (delta, oracle) in [
            (Delta { x: 13, y: -7 }, STEP),
            (Delta { x: -183, y: 125 }, OVERSHOOT),
        ] {
            for (i, handle) in HANDLES.into_iter().enumerate() {
                let actual = [
                    free.resize(handle, delta, false),
                    free.resize(handle, delta, true),
                    exact.resize(handle, delta, false),
                ];
                assert_eq!(
                    actual.map(|d| flat(d.crop())),
                    oracle[i],
                    "{handle:?} {delta:?}"
                );
                assert_eq!(
                    exact.resize(handle, delta, true),
                    actual[2],
                    "preset outranks Shift"
                );
            }
        }
    }

    #[test]
    fn reference_draw_and_pixel_snapping_preserve_exact_aspect() {
        let free = fixture();
        let exact = free.choose_aspect(AspectRatio::preset(16, 9)).unwrap();
        for ((x, y, dx, dy), oracle) in DRAW {
            let at = Point { x, y };
            let delta = Delta { x: dx, y: dy };
            let actual = [
                free.draw(at, delta, false),
                free.draw(at, delta, true),
                exact.draw(at, delta, true),
            ];
            assert_eq!(
                actual.map(|d| d.map(|d| flat(d.crop()))),
                oracle,
                "{at:?} {delta:?}"
            );
        }
        for (axis, value, free_oracle, exact_oracle) in DIMENSIONS {
            assert_eq!(
                flat(free.set_pixel(axis, value).unwrap().crop()),
                free_oracle
            );
            assert_eq!(
                flat(exact.set_pixel(axis, value).unwrap().crop()),
                exact_oracle
            );
        }
        assert_eq!(
            flat(exact.set_pixel(Field::Left, 999.).unwrap().crop()),
            [105, 27, 32, 18]
        );
        assert_eq!(
            flat(exact.move_by(Delta { x: -5, y: 500 }).crop()),
            [13, 73, 32, 18]
        );
        assert_eq!(exact.choose_aspect(None).unwrap().crop(), exact.crop());
        assert_eq!(
            free.draw(Point { x: 137, y: 91 }, Delta { x: 0, y: 0 }, false),
            None
        );
    }

    #[test]
    fn reference_oriented_grid_and_final_axis_flips() {
        let mut current = fixture().choose_aspect(AspectRatio::preset(16, 9)).unwrap();
        let initial = current;
        for (action, turns, flip_x, flip_y, size, crop) in ORIENTED {
            current = current.transform_by(action);
            assert_eq!(
                current.transform(),
                Transform {
                    turns,
                    flip_x,
                    flip_y
                }
            );
            let ImageSize { width, height } = current.oriented_size();
            assert_eq!([width, height], size);
            assert_eq!(flat(current.crop()), crop);
            assert_eq!(
                current.aspect().unwrap().parts(),
                if turns % 2 == 0 { (16, 9) } else { (9, 16) }
            );
        }
        assert_eq!(
            current.reset(),
            PhotoCrop::new(ImageBounds::new(137, 91).unwrap())
        );
        for action in [
            TransformAction::RotateClockwise,
            TransformAction::FlipHorizontal,
            TransformAction::FlipVertical,
        ] {
            let count = if action == TransformAction::RotateClockwise {
                4
            } else {
                2
            };
            assert_eq!(
                (0..count).fold(initial, |draft, _| draft.transform_by(action)),
                initial
            );
        }
    }

    #[test]
    fn picture_dimensions_and_viewports_fail_closed_and_use_final_oriented_edges() {
        for (w, h) in [
            (0, 0),
            (0, 1),
            (1, 0),
            (4097, 1),
            (4096, 4096),
            (u32::MAX, u32::MAX),
        ] {
            assert_eq!(ImageBounds::new(w, h), None);
        }
        assert!(ImageBounds::new(4000, 4000).is_some());
        assert_eq!(ImageBounds::new(4000, 4001), None);
        assert!(ImageBounds::new(1, 4096).is_some());
        for (x, y, w, h) in [
            (0., 0., 0., 1.),
            (0., 0., -1., 1.),
            (0., 0., 1., f64::INFINITY),
            (f64::NAN, 0., 1., 1.),
            (f64::MAX, 0., 1., 1.),
            (f64::MAX, 0., f64::MAX, 1.),
        ] {
            assert_eq!(Viewport::new(x, y, w, h), None);
        }
        let base = PhotoCrop::new(ImageBounds::new(120, 60).unwrap());
        let rotated = base.transform_by(TransformAction::RotateClockwise);
        let view = Viewport::new(-40., 30., 80., 200.).unwrap();
        // Exact Math.round/clamp mapping from PhotoEditor.tsx's point()
        // with oriented dimensions, including half-pixel ties.
        for ((x, y), (px, py)) in [
            ((-40., 30.), (0, 0)),
            ((40., 230.), (60, 120)),
            ((0., 130.), (30, 60)),
            ((-38., 30.99), (2, 1)),
            ((-10., 200.), (23, 102)),
            ((-f64::MAX, f64::MAX), (0, 120)),
        ] {
            assert_eq!(rotated.map_point(view, x, y), Some(Point { x: px, y: py }));
        }
        assert_eq!(rotated.map_point(view, f64::NAN, 0.), None);
        assert_eq!(rotated.map_point(view, 0., f64::INFINITY), None);
        let huge = Viewport::new(-f64::MAX, 0., f64::MAX, 100.).unwrap();
        assert_eq!(
            rotated.map_point(huge, -f64::MAX / 2., 50.),
            Some(Point { x: 30, y: 60 })
        );
        let small = Viewport::new(0., 0., f64::MIN_POSITIVE, 1.).unwrap();
        assert_eq!(
            rotated.map_point(small, f64::MIN_POSITIVE / 2., 0.5),
            Some(Point { x: 30, y: 60 })
        );
    }

    fn assert_contained(draft: PhotoCrop) {
        let r = draft.crop();
        let image = draft.oriented_size();
        assert!(r.width > 0 && r.height > 0);
        assert!(
            r.x + r.width <= image.width && r.y + r.height <= image.height,
            "{draft:?}"
        );
        if let Some(ratio) = draft.aspect() {
            assert_eq!(r.width * ratio.1, r.height * ratio.0, "{draft:?}");
        }
    }

    #[test]
    fn extreme_and_tiny_edits_never_emit_empty_overflowing_or_inexact_crops() {
        let d = PhotoCrop::new(ImageBounds::new(1, 1).unwrap());
        assert!(d.choose_aspect(AspectRatio::preset(1, 2)).is_none());
        assert_eq!(AspectRatio::preset(u32::MAX, 1), None);
        for (w, h) in [(1, 1), (1, 4096), (4096, 1), (4000, 4000), (137, 91)] {
            let base = PhotoCrop::new(ImageBounds::new(w, h).unwrap());
            for ratio in std::iter::once(None).chain(CROP_RATIOS.into_iter().map(Some)) {
                let Some(d) = base.choose_aspect(ratio) else {
                    continue;
                };
                for field in [Field::Left, Field::Top, Field::Width, Field::Height] {
                    for value in [-f64::MAX, -0.5, 0., 0.49999999999999994, 0.5, 1.5, f64::MAX] {
                        assert_contained(d.set_pixel(field, value).unwrap());
                    }
                    for value in [f64::NAN, f64::INFINITY, -f64::INFINITY] {
                        assert_eq!(d.set_pixel(field, value), None);
                    }
                }
                for delta in [
                    Delta {
                        x: i64::MAX,
                        y: i64::MIN,
                    },
                    Delta {
                        x: i64::MIN,
                        y: i64::MAX,
                    },
                    Delta { x: 0, y: 0 },
                ] {
                    assert_contained(d.move_by(delta));
                    for handle in HANDLES {
                        assert_contained(d.resize(handle, delta, false));
                        assert_contained(d.resize(handle, delta, true));
                    }
                    for anchor in [
                        Point { x: 0, y: 0 },
                        Point { x: w, y: h },
                        Point { x: w / 2, y: h / 2 },
                        Point {
                            x: u32::MAX,
                            y: u32::MAX,
                        },
                    ] {
                        for draft in [d.draw(anchor, delta, false), d.draw(anchor, delta, true)]
                            .into_iter()
                            .flatten()
                        {
                            assert_contained(draft);
                        }
                    }
                }
            }
        }
        // In arbitrary Shift ratios, whole multiples would freeze this
        // 34x27 edge drag; reference initialization and bounds don't do so.
        let ref_crop = fixture();
        assert_eq!(
            [
                ref_crop
                    .resize(Handle::East, Delta { x: 4, y: 0 }, true)
                    .crop()
                    .width,
                ref_crop
                    .resize(Handle::East, Delta { x: 4, y: 0 }, true)
                    .crop()
                    .height
            ],
            [38, 30]
        );
    }
}
