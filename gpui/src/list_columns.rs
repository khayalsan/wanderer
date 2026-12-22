//! A wide List may show an extra modified-date column. The caller supplies
//! actual pane content width after existing insets, so a stacked or narrow
//! pane need not add the column just because its window is wide.
use chrono::{Datelike, Local, TimeZone, Utc};

use crate::pane_zoom::Zoom;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModifiedColumn {
    width: f32,
}

impl ModifiedColumn {
    /// Keep the 1.5 nominal date width. Scale this lane and the protected
    /// filename budget at larger type sizes, without making tiny type add it
    /// in a narrow pane. Fixed cost includes the existing measured Size,
    /// icon, paddings and gaps, not the current filename's rendered width.
    pub fn fit(content_width: f32, fixed_cost: f32, extra_gap: f32, zoom: Zoom) -> Option<Self> {
        if [content_width, fixed_cost, extra_gap]
            .into_iter()
            .any(|n| !n.is_finite() || n < 0.)
        {
            return None;
        }
        let width = zoom.pixels(133.).max(133.);
        let min_name = zoom.pixels(180.).max(180.);
        // Subtract the largest fixed cost first. Adding a small lane width
        // to a huge threshold could round it away before the comparison.
        let room = f64::from(content_width)
            - f64::from(fixed_cost.max(extra_gap))
            - f64::from(fixed_cost.min(extra_gap));
        (room >= f64::from(width) + f64::from(min_name)).then_some(Self { width })
    }

    pub fn width(self) -> f32 {
        self.width
    }
}

/// Receives the checked snapshot's epoch seconds. Formatting does not query
/// the file. No locale/Intl matching is inferred from the local time zone.
pub fn modified_label(seconds: Option<u64>) -> String {
    label_in(seconds, &Local).unwrap_or_else(|| "—".into())
}

fn label_in<Tz: TimeZone>(seconds: Option<u64>, timezone: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    Some(
        local_modified(seconds, timezone)?
            .format("%b %-d, %Y")
            .to_string(),
    )
}

/// Compare pairs can differ within one local day or minute. Keep seconds
/// visible and omit unknown timestamps rather than fabricating a value.
pub fn comparison_modified_label(seconds: Option<u64>) -> Option<(String, String)> {
    comparison_label_in(seconds, &Local)
}

fn comparison_label_in<Tz: TimeZone>(
    seconds: Option<u64>,
    timezone: &Tz,
) -> Option<(String, String)>
where
    Tz::Offset: std::fmt::Display,
{
    let local = local_modified(seconds, timezone)?;
    Some((
        local.format("%b %-d, %Y").to_string(),
        local.format("%H:%M:%S").to_string(),
    ))
}

fn local_modified<Tz: TimeZone>(
    seconds: Option<u64>,
    timezone: &Tz,
) -> Option<chrono::DateTime<Tz>> {
    let seconds: i64 = seconds?.try_into().ok()?;
    let utc = Utc.timestamp_opt(seconds, 0).single()?;
    if utc.year() > 9999 {
        return None;
    }
    let local = utc.with_timezone(timezone);
    if local.year() > 9999 {
        return None;
    }
    Some(local)
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, TimeZone};

    use super::*;

    #[test]
    fn exact_fit_reserves_size_icon_padding_name_and_one_new_gap() {
        let normal = Zoom::default();
        assert_eq!(
            ModifiedColumn::fit(481., 160., 8., normal).unwrap().width(),
            133.
        );
        assert_eq!(
            ModifiedColumn::fit(481_f32.next_down(), 160., 8., normal),
            None
        );
        let larger = normal.step(true);
        assert_eq!(ModifiedColumn::fit(481., 160., 8., larger), None);
        assert_eq!(
            ModifiedColumn::fit(600., 160., 8., larger).unwrap().width(),
            153.
        );
        assert_eq!(
            ModifiedColumn::fit(481., 160., 8., normal.step(false))
                .unwrap()
                .width(),
            133.
        );
    }

    #[test]
    fn invalid_or_too_narrow_measurements_do_not_hide_existing_columns() {
        let normal = Zoom::default();
        for (w, fixed, gap) in [
            (f32::INFINITY, 160., 8.),
            (481., f32::NAN, 8.),
            (481., 160., -1.),
            (0., 160., 8.),
            (481., 520., 8.),
            (f32::MAX, f32::MAX, 8.),
            (f32::MAX, 8., f32::MAX),
        ] {
            assert_eq!(ModifiedColumn::fit(w, fixed, gap, normal), None);
        }
    }

    #[test]
    fn dates_follow_the_local_day_and_handle_missing_and_out_of_range_values() {
        let east = FixedOffset::east_opt(4 * 3600).unwrap();
        let west = FixedOffset::west_opt(5 * 3600).unwrap();
        let time = Utc
            .with_ymd_and_hms(2026, 12, 21, 20, 0, 0)
            .unwrap()
            .timestamp() as u64;
        assert_eq!(label_in(Some(time), &east).as_deref(), Some("Dec 22, 2026"));
        assert_eq!(label_in(Some(time), &west).as_deref(), Some("Dec 21, 2026"));
        assert_eq!(label_in(Some(0), &west).as_deref(), Some("Dec 31, 1969"));
        assert_eq!(modified_label(None), "—");
        assert_eq!(modified_label(Some(u64::MAX)), "—");
        let boundary = Utc
            .with_ymd_and_hms(9999, 12, 31, 23, 59, 59)
            .unwrap()
            .timestamp() as u64;
        assert_eq!(label_in(Some(boundary), &east), None);
    }

    #[test]
    fn comparison_labels_show_the_local_day_and_second_without_guessing() {
        let east = FixedOffset::east_opt(4 * 3600).unwrap();
        let west = FixedOffset::west_opt(5 * 3600).unwrap();
        let first = Utc
            .with_ymd_and_hms(2026, 12, 21, 20, 0, 1)
            .unwrap()
            .timestamp() as u64;
        assert_eq!(
            comparison_label_in(Some(first), &east),
            Some(("Dec 22, 2026".into(), "00:00:01".into()))
        );
        assert_eq!(
            comparison_label_in(Some(first + 1), &east),
            Some(("Dec 22, 2026".into(), "00:00:02".into()))
        );
        assert_eq!(
            comparison_label_in(Some(first), &west),
            Some(("Dec 21, 2026".into(), "15:00:01".into()))
        );
        let boundary = Utc
            .with_ymd_and_hms(9999, 12, 31, 23, 59, 59)
            .unwrap()
            .timestamp() as u64;
        assert_eq!(comparison_label_in(Some(boundary), &east), None);
        assert_eq!(comparison_modified_label(None), None);
        assert_eq!(comparison_modified_label(Some(u64::MAX)), None);
    }
}
