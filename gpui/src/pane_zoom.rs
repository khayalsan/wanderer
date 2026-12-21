//! Row anchoring across discrete zoom levels in virtualized file panes.
use crate::folder_view::Layout;

const LEVELS: [u16; 6] = [75, 85, 100, 115, 130, 150];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Zoom(usize);

impl Default for Zoom {
    fn default() -> Self {
        Self(2)
    }
}

impl Zoom {
    pub fn percent(self) -> u16 {
        LEVELS[self.0]
    }

    pub fn step(self, up: bool) -> Self {
        Self(if up {
            (self.0 + 1).min(LEVELS.len() - 1)
        } else {
            self.0.saturating_sub(1)
        })
    }

    pub fn pixels(self, normal: f32) -> f32 {
        (normal * f32::from(self.percent()) / 100.).round()
    }

    pub fn geometry(self, layout: Layout, width: f32) -> Geometry {
        let tile_width = self.pixels(112.);
        Geometry {
            columns: if layout == Layout::Grid {
                ((width / tile_width) as usize).max(1)
            } else {
                1
            },
            tile_width,
            row_height: self.pixels(if layout == Layout::Grid { 97. } else { 36. }),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Geometry {
    pub columns: usize,
    pub tile_width: f32,
    pub row_height: f32,
}

pub fn anchored_scroll(
    old: Geometry,
    new: Geometry,
    count: usize,
    scroll: f32,
    size: f32,
    pointer_x: f32,
    pointer_y: f32,
) -> f32 {
    if count == 0 {
        return 0.;
    }
    let position = (scroll + pointer_y).max(0.);
    let row = ((position / old.row_height) as usize).min((count - 1) / old.columns);
    let column = ((pointer_x / old.tile_width) as usize).min(old.columns - 1);
    let index = (row * old.columns + column).min(count - 1);
    let fraction = (position / old.row_height - row as f32).clamp(0., 1.);
    let wanted = ((index / new.columns) as f32 + fraction) * new.row_height - pointer_y;
    wanted.clamp(
        0.,
        (count.div_ceil(new.columns) as f32 * new.row_height - size).max(0.),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hovered_column_selects_the_anchor_after_grid_reflow() {
        let zoom = Zoom::default();
        let old = zoom.geometry(Layout::Grid, 350.);
        let new = zoom.step(true).geometry(Layout::Grid, 350.);
        assert_eq!((old.columns, new.columns), (3, 2));
        let old_scroll = 970.;
        let pointer_y = 145.5; // Row 11, halfway down.
        let slot = 11 * old.columns + 2; // Column 2 under the pointer, not the row start.
        let next = anchored_scroll(old, new, 150, old_scroll, 580., 260., pointer_y);
        assert_eq!(
            (slot / new.columns) as f32 * new.row_height + 0.5 * new.row_height - next,
            pointer_y
        );
    }

    #[test]
    fn zoom_and_scroll_clamp_at_content_limits() {
        let zoom = Zoom::default();
        let min = (0..10).fold(zoom, |value, _| value.step(false));
        let max = (0..10).fold(zoom, |value, _| value.step(true));
        assert_eq!((min.percent(), max.percent()), (75, 150));
        let old = max.geometry(Layout::List, 320.);
        let new = min.geometry(Layout::List, 320.);
        assert_eq!(anchored_scroll(old, new, 0, 1200., 500., 10., 260.), 0.);
        assert_eq!(anchored_scroll(old, new, 5, 0., 500., 10., 260.), 0.);
        assert_eq!(anchored_scroll(old, new, 31, 1174., 500., 10., 495.), 337.);
    }
}
