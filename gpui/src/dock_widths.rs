//! Effective widths are derived without mutating the user's preferences.
use crate::split_layout::{ACROSS_MIN_WIDTH, DIVIDER};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Dock {
    Places,
    Details,
}

impl Dock {
    pub const ALL: [Self; 2] = [Self::Places, Self::Details];

    const fn index(self) -> usize {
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

/// Requested, transient dock visibility. A requested dock may still be
/// absent from fitted geometry if the viewport cannot display it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DockVisibility([bool; 2]);

impl DockVisibility {
    pub const ALL: Self = Self([true, true]);
    pub const NONE: Self = Self([false, false]);

    pub const fn requested(self, dock: Dock) -> bool {
        self.0[dock.index()]
    }

    pub const fn with(mut self, dock: Dock, requested: bool) -> Self {
        self.0[dock.index()] = requested;
        self
    }

    pub const fn is_all(self) -> bool {
        self.0[0] && self.0[1]
    }
}

impl Default for DockVisibility {
    fn default() -> Self {
        Self::ALL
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
        self.frame_masked(available, split, DockVisibility::ALL)
    }

    /// Give space only to requested docks, without changing their saved
    /// widths. The resulting widths and grip limits describe the fitted
    /// layout, so a missing effective width can also mean auto-hidden.
    pub fn frame_masked(
        self,
        available: f32,
        split: bool,
        visibility: DockVisibility,
    ) -> DockFrame {
        let available = if available.is_finite() && available >= 0. {
            available
        } else {
            0.
        };
        let reserve = if split { ACROSS_MIN_WIDTH } else { SINGLE_MIN };
        let mut surplus = (available - reserve).max(0.);
        let mut widths = [None; 2];
        // First budget both minimums and both grips, then restore preferred widths.
        // Giving Places first claim keeps its navigation usable longest.
        for dock in Dock::ALL {
            if !visibility.requested(dock) {
                continue;
            }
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
    fn all_requested_matches_the_pre_mask_width_budget_exactly() {
        let expected = |widths: DockWidths, available: f32, split: bool| {
            // Two-phase production budget from before manual visibility.
            let reserve = if split { ACROSS_MIN_WIDTH } else { SINGLE_MIN };
            let mut surplus = (available - reserve).max(0.);
            let mut effective = [None, None];
            for dock in Dock::ALL {
                let slot = dock.min() + DIVIDER;
                if surplus < slot {
                    break;
                }
                surplus -= slot;
                effective[dock.index()] = Some(dock.min());
            }
            for dock in Dock::ALL {
                if let Some(width) = &mut effective[dock.index()] {
                    let extra = (widths.preferred(dock) - *width).min(surplus);
                    *width += extra;
                    surplus -= extra;
                }
            }
            let occupied = effective.iter().flatten().map(|w| w + DIVIDER).sum::<f32>();
            (effective, available - occupied)
        };
        for split in [false, true] {
            for widths in [
                DockWidths::default(),
                DockWidths([144., 420.]),
                DockWidths([313., 192.]),
            ] {
                for viewport in 0..=1600 {
                    for fraction in [0., 0.25, 0.75] {
                        let width = viewport as f32 + fraction;
                        let old = expected(widths, width, split);
                        let masked = widths.frame_masked(width, split, DockVisibility::ALL);
                        assert_eq!((masked.widths, masked.center), old, "{width}, {split}");
                    }
                }
            }
        }
    }

    #[test]
    fn manual_mask_and_effective_auto_hiding_are_independent() {
        let widths = DockWidths([284., 232.]);
        let details_requested = DockVisibility::ALL.with(Dock::Places, false);
        assert!(!details_requested.requested(Dock::Places));
        assert!(details_requested.requested(Dock::Details));
        assert!(!details_requested.is_all());
        for split in [false, true] {
            let reserve = if split { ACROSS_MIN_WIDTH } else { SINGLE_MIN };
            let tight = reserve + 176.;
            // With both requested, Places gets the scarce budget. Hide it
            // deliberately and honor Details without altering either width.
            let fitted = widths.frame_masked(tight, split, DockVisibility::default());
            assert!(DockVisibility::default().requested(Dock::Details));
            assert_eq!(fitted.width(Dock::Places), Some(168.));
            assert_eq!(fitted.width(Dock::Details), None);
            let masked = widths.frame_masked(tight, split, details_requested);
            assert_eq!(masked.width(Dock::Places), None);
            assert_eq!(masked.max(Dock::Places), None);
            assert_eq!(masked.width(Dock::Details), Some(168.));
            assert_eq!(masked.max(Dock::Details), Some(168.));
            assert_eq!(masked.center, reserve);

            let wide = widths.frame_masked(1200., split, details_requested);
            assert_eq!(wide.width(Dock::Places), None);
            assert_eq!(wide.width(Dock::Details), Some(232.));
            let tight_again = widths.frame_masked(reserve + 100., split, details_requested);
            assert!(details_requested.requested(Dock::Details));
            assert_eq!(tight_again.width(Dock::Details), None);
            assert_eq!(
                widths
                    .frame_masked(1200., split, details_requested.with(Dock::Places, true))
                    .widths,
                [Some(284.), Some(232.)]
            );
            let empty = widths.frame_masked(1200., split, DockVisibility::NONE);
            assert_eq!(empty.center, 1200.);
            assert_eq!(empty.widths, [None, None]);
        }
    }

    #[test]
    fn invalid_width_has_no_dock_geometry_or_grips_for_any_mask() {
        let widths = DockWidths::default();
        for invalid in [f32::NEG_INFINITY, f32::INFINITY, f32::NAN, -1.] {
            for mask in [
                DockVisibility::ALL,
                DockVisibility::NONE,
                DockVisibility::ALL.with(Dock::Details, false),
            ] {
                for split in [false, true] {
                    let frame = widths.frame_masked(invalid, split, mask);
                    assert_eq!(frame.center, 0.);
                    assert_eq!(frame.widths, [None, None]);
                    assert!(Dock::ALL.into_iter().all(|dock| frame.max(dock).is_none()));
                }
            }
        }
    }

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
