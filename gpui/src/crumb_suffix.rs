//! Pure placement within remaining navigation space. The caller measures
//! the actual host and reserved command banks; this module moves no controls
//! and treats all resulting indices as presentation, not navigation authority.
use std::ops::Range;

pub const MAX_ANCESTORS: usize = 127;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurrentCrumb {
    Full,
    Ellipsized { width: f32 },
    Hidden,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CrumbSuffix {
    pub ancestors: Range<usize>,
    pub current: CurrentCrumb,
}

/// All measurements are logical pixels including the same rendered item's
/// padding. Ancestors are ordered from root to immediate parent; each gap
/// is between visible items, not at either edge of the track. Current folder
/// gets space first. Never show an older parent if its closer neighbor did
/// not fit. Hidden is a valid result when even the current ellipsis will not
/// fit; retain the separate full Path command. Invalid metrics return None.
pub fn plan(
    room: f32,
    current: f32,
    ancestors: &[f32],
    gap: f32,
    ellipsis: f32,
) -> Option<CrumbSuffix> {
    let positive = |n: f32| n.is_finite() && n > 0.;
    if ancestors.len() > MAX_ANCESTORS
        || !room.is_finite()
        || room < 0.
        || !gap.is_finite()
        || gap < 0.
        || !positive(current)
        || !positive(ellipsis)
        || ancestors.iter().any(|&n| !positive(n))
    {
        return None;
    }
    let end = ancestors.len();
    if current > room {
        return Some(CrumbSuffix {
            ancestors: end..end,
            current: if ellipsis <= room {
                CurrentCrumb::Ellipsized { width: room }
            } else {
                CurrentCrumb::Hidden
            },
        });
    }
    // Keep an upper bound on occupied pixels. A tiny positive width
    // must not round away when added to an extreme finite measurement.
    let add_up = |a: f64, b: f64| {
        let sum = a + b;
        let virtual_b = sum - a;
        let remainder = (a - (sum - virtual_b)) + (b - virtual_b);
        if remainder > 0. { sum.next_up() } else { sum }
    };
    let room = f64::from(room);
    let mut used = f64::from(current);
    let mut start = end;
    while let Some(index) = start.checked_sub(1) {
        let next = add_up(add_up(used, f64::from(gap)), f64::from(ancestors[index]));
        if next > room {
            break;
        }
        used = next;
        start = index;
    }
    Some(CrumbSuffix {
        ancestors: start..end,
        current: CurrentCrumb::Full,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_width_cliffs_keep_the_contiguous_parent_suffix() {
        let parent_widths = [90., 72., 36.];
        let visible = |room| plan(room, 64., &parent_widths, 4., 14.).unwrap();
        assert_eq!(visible(104.).ancestors, 2..3);
        assert_eq!(visible(103.).ancestors, 3..3);
        assert_eq!(visible(180.).ancestors, 1..3);
        assert_eq!(visible(274.).ancestors, 0..3);
        assert_eq!(visible(273.999_97).ancestors, 1..3);
        let no_skipping = plan(119., 64., &[8., 72.], 4., 14.).unwrap();
        assert_eq!(no_skipping.ancestors, 2..2);
    }

    #[test]
    fn may_truncate_current_or_hide_it_but_never_truncate_an_ancestor() {
        let visible = |room| plan(room, 64., &[4.], 0., 14.).unwrap();
        assert_eq!(visible(64.).current, CurrentCrumb::Full);
        assert_eq!(
            visible(14.).current,
            CurrentCrumb::Ellipsized { width: 14. }
        );
        assert_eq!(visible(14.).ancestors, 1..1);
        assert_eq!(visible(0.).current, CurrentCrumb::Hidden);
        assert_eq!(visible(13.999).current, CurrentCrumb::Hidden);
        assert_eq!(plan(200., 64., &[], 0., 12.).unwrap().ancestors, 0..0);
        assert_eq!(
            plan(5., 5., &[], 0., 14.).unwrap().current,
            CurrentCrumb::Full
        );
    }

    #[test]
    fn rejects_invalid_metrics_and_checks_all_bounded_input() {
        assert!(plan(f32::INFINITY, 60., &[], 4., 14.).is_none());
        assert!(plan(-1., 60., &[], 4., 14.).is_none());
        assert!(plan(120., f32::NAN, &[], 4., 14.).is_none());
        assert!(plan(120., 60., &[], -1., 14.).is_none());
        assert!(plan(120., 60., &[], 4., f32::NAN).is_none());
        assert!(plan(60., 60., &[f32::NAN, 20.], 4., 14.).is_none());
        assert!(plan(1_000., 60., &[20.; MAX_ANCESTORS + 1], 4., 14.).is_none());
        assert!(plan(1_000., 60., &[20.; MAX_ANCESTORS], 4., 14.).is_some());
        assert_eq!(
            plan(f32::MAX, 60., &[f32::MAX], 0., 14.).unwrap().ancestors,
            1..1
        );
    }
}
