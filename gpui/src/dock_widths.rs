//! Effective widths are derived without mutating the user's preferences.
use crate::split_layout::{ACROSS_MIN_WIDTH, DIVIDER};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Dock {
    Places,
    Details,
}

impl Dock {
    pub const ALL: [Self; 2] = [Self::Places, Self::Details];

    fn index(self) -> usize {
        match self {
            Self::Places => 0,
            Self::Details => 1,
        }
    }

    pub fn min(self) -> f32 {
        match self {
            Self::Places => 144.,
            Self::Details => 160.,
        }
    }

    pub fn sign(self) -> f32 {
        match self {
            Self::Places => 1.,
            Self::Details => -1.,
        }
    }
}

const MAX_WIDTH: f32 = 420.;
const SINGLE_MIN: f32 = 416.;

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct DockWidths([f32; 2]);

impl Default for DockWidths {
    fn default() -> Self {
        Self([182., 218.])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DockFrame {
    widths: [Option<f32>; 2],
    available: f32,
    reserve: f32,
    pub center: f32,
}

impl DockFrame {
    pub fn width(self, dock: Dock) -> Option<f32> {
        self.widths[dock.index()]
    }

    pub fn max(self, dock: Dock) -> Option<f32> {
        self.width(dock)?;
        let other = Dock::ALL[1 - dock.index()];
        Some(
            (self.available
                - self.reserve
                - DIVIDER
                - self.width(other).map_or(0., |width| width + DIVIDER))
            .clamp(dock.min(), MAX_WIDTH),
        )
    }
}

impl DockWidths {
    pub(crate) fn valid(self) -> bool {
        Dock::ALL
            .into_iter()
            .all(|dock| (dock.min()..=MAX_WIDTH).contains(&self.preferred(dock)))
    }

    pub fn preferred(self, dock: Dock) -> f32 {
        self.0[dock.index()]
    }

    pub fn set(&mut self, dock: Dock, width: f32) {
        self.0[dock.index()] = width.clamp(dock.min(), MAX_WIDTH);
    }

    pub fn frame(self, available: f32, split: bool) -> DockFrame {
        let reserve = if split { ACROSS_MIN_WIDTH } else { SINGLE_MIN };
        let mut surplus = (available - reserve).max(0.);
        let mut widths = [None; 2];
        // First budget both minimums and both grips, then restore preferred widths.
        // Giving Places first claim keeps its navigation usable longest.
        for dock in Dock::ALL {
            let slot = dock.min() + DIVIDER;
            if surplus < slot {
                break;
            }
            surplus -= slot;
            widths[dock.index()] = Some(dock.min());
        }
        for dock in Dock::ALL {
            if let Some(width) = &mut widths[dock.index()] {
                let extra = (self.preferred(dock) - *width).min(surplus);
                *width += extra;
                surplus -= extra;
            }
        }
        DockFrame {
            widths,
            available,
            reserve,
            center: available
                - widths
                    .into_iter()
                    .flatten()
                    .map(|w| w + DIVIDER)
                    .sum::<f32>(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split_layout::{Axis, SplitLayout};

    #[test]
    fn widening_never_turns_an_across_split_into_a_stack() {
        for preferred in [
            DockWidths::default(),
            DockWidths([MAX_WIDTH, MAX_WIDTH]),
            DockWidths([144., 160.]),
        ] {
            let mut across = false;
            for viewport in 320..=1600 {
                let available = viewport as f32 - 16.;
                let frame = preferred.frame(available, true);
                let next = SplitLayout::default().geometry(frame.center, 640.).axis == Axis::Across;
                assert!(!across || next, "window width: {viewport}");
                across = next;
                for dock in Dock::ALL {
                    if let Some(width) = frame.width(dock) {
                        assert!(width >= dock.min());
                        assert!(width <= frame.max(dock).unwrap());
                        assert!(frame.center >= ACROSS_MIN_WIDTH);
                    }
                }
                let occupied: f32 = Dock::ALL
                    .into_iter()
                    .filter_map(|dock| frame.width(dock))
                    .map(|width| width + DIVIDER)
                    .sum();
                assert_eq!(frame.center + occupied, available);
            }
        }
    }

    #[test]
    fn narrow_widths_do_not_erase_preferences_or_force_a_dock_below_minimum() {
        let mut layout = DockWidths::default();
        layout.set(Dock::Places, 295.);
        layout.set(Dock::Details, 265.);
        let narrow = layout.frame(630., true);
        assert_eq!(narrow.width(Dock::Places), Some(147.));
        assert_eq!(narrow.width(Dock::Details), None);
        let wide = layout.frame(1400., true);
        assert_eq!(wide.width(Dock::Places), Some(295.));
        assert_eq!(wide.width(Dock::Details), Some(265.));
    }

    #[test]
    fn resizing_up_to_effective_max_does_not_take_width_from_the_other_dock() {
        let mut layout = DockWidths::default();
        let before = layout.frame(850., true);
        layout.set(Dock::Details, before.max(Dock::Details).unwrap());
        let after = layout.frame(850., true);
        assert_eq!(after.width(Dock::Places), before.width(Dock::Places));
        assert_eq!(after.center, ACROSS_MIN_WIDTH);
    }
}
