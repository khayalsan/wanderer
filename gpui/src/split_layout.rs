//! The preferred split survives a temporary narrow-window stack and clamping.
pub const DIVIDER: f32 = 8.;
pub const ACROSS_MIN_WIDTH: f32 = 475.;
const MIN_PANE_WIDTH: f32 = 216.;
const MIN_PANE_HEIGHT: f32 = 134.;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Axis {
    #[default]
    Across,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SplitLayout {
    pub preferred: Axis,
    across: f32,
    down: f32,
}

impl Default for SplitLayout {
    fn default() -> Self {
        Self {
            preferred: Axis::Across,
            across: 0.5,
            down: 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SplitGeometry {
    pub axis: Axis,
    pub extent: f32,
    pub first: f32,
    pub second: f32,
    pub min: f32,
}

impl SplitGeometry {
    pub fn clamp_first(self, position: f32) -> f32 {
        position.clamp(self.min, self.extent - self.min)
    }
}

impl SplitLayout {
    pub fn ratio(self, axis: Axis) -> f32 {
        match axis {
            Axis::Across => self.across,
            Axis::Down => self.down,
        }
    }

    pub fn set_ratio(&mut self, axis: Axis, ratio: f32) {
        match axis {
            Axis::Across => self.across = ratio,
            Axis::Down => self.down = ratio,
        }
    }

    fn axis_and_space(self, width: f32, height: f32) -> (Axis, f32, f32) {
        let axis = if width < ACROSS_MIN_WIDTH {
            Axis::Down
        } else {
            self.preferred
        };
        match axis {
            Axis::Across => (axis, width, MIN_PANE_WIDTH),
            Axis::Down => (axis, height, MIN_PANE_HEIGHT),
        }
    }

    pub(crate) fn fits_both_panes(self, width: f32, height: f32) -> bool {
        let (_, space, min) = self.axis_and_space(width, height);
        space >= min * 2. + DIVIDER
    }

    pub fn geometry(self, width: f32, height: f32) -> SplitGeometry {
        let (axis, space, min) = self.axis_and_space(width, height);
        let extent = (space - DIVIDER).max(0.);
        let min = min.min(extent / 2.);
        let first = (extent * self.ratio(axis)).round().clamp(min, extent - min);
        SplitGeometry {
            axis,
            extent,
            first,
            second: extent - first,
            min,
        }
    }

    pub fn resize(&mut self, geometry: SplitGeometry, position: f32) {
        if geometry.extent > 0. && position.is_finite() {
            self.set_ratio(
                geometry.axis,
                geometry.clamp_first(position) / geometry.extent,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forced_stack_preserves_preferred_axis_and_separate_ratio() {
        let mut state = SplitLayout::default();
        let wide = state.geometry(900., 700.);
        state.resize(wide, 570.);
        let first = state.geometry(900., 700.);
        let stack = state.geometry(450., 700.);
        assert_eq!(stack.axis, Axis::Down);
        assert_eq!(stack.first, 346.);
        state.resize(stack, 300.);
        assert_eq!(state.preferred, Axis::Across);
        assert_eq!(state.geometry(900., 700.).first, first.first);
        assert_eq!(state.geometry(450., 700.).first, 300.);
    }

    #[test]
    fn clamping_does_not_overwrite_the_preferred_ratio() {
        let mut state = SplitLayout::default();
        state.set_ratio(Axis::Across, 0.9);
        let bounded = state.geometry(500., 700.);
        assert_eq!(bounded.second, 216.);
        assert_eq!(bounded.first + bounded.second + DIVIDER, 500.);
        assert_eq!(state.ratio(Axis::Across), 0.9);
        let tiny = state.geometry(300., 180.);
        assert_eq!(tiny.first, tiny.second);
        assert_eq!(tiny.first + tiny.second + DIVIDER, 180.);
    }
}
