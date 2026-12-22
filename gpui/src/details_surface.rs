//! Paint-only 1.5 Places, Tree, and inspector washes, scoped to dark Islands.
use gpui::{
    BorderStyle, Bounds, ContentMask, Corners, Styled, canvas, linear_color_stop, linear_gradient,
    px, quad, rgb, size, transparent_black,
};
use wanderer_gpui::theme_palette::Palette;

const FADE_HEIGHT: f32 = 155.;

fn luminance(color: u32) -> f64 {
    let channel = |shift: u32| {
        let s = f64::from((color >> shift) & 0xff) / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn wash_top(islands: bool, palette: Palette) -> Option<u32> {
    wash_top_on(islands, palette, palette.inspector)
}

fn wash_top_on(islands: bool, palette: Palette, base: u32) -> Option<u32> {
    if !islands || !palette.dark {
        return None;
    }
    let channel = |shift: u32| {
        let base = (base >> shift) & 0xff;
        let accent = (palette.accent >> shift) & 0xff;
        ((93 * base + 7 * accent + 50) / 100) << shift
    };
    let top = channel(16) | channel(8) | channel(0);
    if top == base {
        return None;
    }
    // The sRGB transfer function is convex. Luminance within the
    // interpolated ramp cannot exceed its brighter endpoint.
    let brightest = luminance(top).max(luminance(base));
    let readable = |color, threshold| (luminance(color) + 0.05) / (brightest + 0.05) >= threshold;
    ([palette.ink, palette.muted, palette.subtle]
        .into_iter()
        .all(|c| readable(c, 4.5))
        && [palette.symbol, palette.focus]
            .into_iter()
            .all(|c| readable(c, 3.)))
    .then_some(top)
}

pub(super) fn wash(islands: bool, palette: Palette) -> Option<impl gpui::IntoElement> {
    let top = wash_top(islands, palette)?;
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                // The absolute canvas is inside the 1px panel border. Match
                // the existing rounded-xl inner top corners, not its shadow.
                let radius = (window.rem_size() * 0.75 - px(1.)).max(px(0.));
                let height = px(FADE_HEIGHT);
                if bounds.size.width < radius * 2. || bounds.size.height < height + radius {
                    return;
                }
                // Keep the solid base below the fade: GPUI dithers even
                // clamped gradient stops on a taller quad.
                window.paint_quad(quad(
                    Bounds {
                        origin: bounds.origin,
                        size: size(bounds.size.width, height),
                    },
                    Corners {
                        top_left: radius,
                        top_right: radius,
                        ..Default::default()
                    },
                    linear_gradient(
                        180.,
                        linear_color_stop(rgb(top), 0.),
                        linear_color_stop(rgb(palette.inspector), 1.),
                    ),
                    0.,
                    transparent_black(),
                    BorderStyle::default(),
                ));
            },
        )
        .absolute()
        .inset_0(),
    )
}

const PLACES_FADE: f32 = 190.;
const PLACES_DX: f32 = 0.342_020_15;
const PLACES_DY: f32 = 0.939_692_6;

// Locked GPUI WGPU/D3D11 aspect-scales the direction and projects
// on the dominant extent. Undo that aspect term to match CSS 160°.
fn places_ramp(width: f32) -> Option<(f32, f32, f32, f32)> {
    if !width.is_finite() || width <= 0. {
        return None;
    }
    let height = (6. * width).max(2. * PLACES_FADE);
    if !height.is_finite() {
        return None;
    }
    let fraction = width / height;
    let angle = 90. + (PLACES_DY * fraction).atan2(PLACES_DX).to_degrees();
    let start = 0.5 - (PLACES_DX * fraction + PLACES_DY) / 2.;
    let end = start + PLACES_FADE / height;
    Some((height, angle, start, end))
}

pub(super) fn places_wash(islands: bool, palette: Palette) -> Option<impl gpui::IntoElement> {
    if !cfg!(any(target_os = "linux", target_os = "windows")) {
        return None;
    }
    let top = wash_top_on(islands, palette, palette.sidebar)?;
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let radius = (window.rem_size() * 0.75 - px(1.)).max(px(0.));
                let band = px((PLACES_FADE / PLACES_DY).ceil());
                if bounds.size.width < radius * 2. || bounds.size.height < band + radius {
                    return;
                }
                let Some((height, angle, start, end)) = places_ramp(f32::from(bounds.size.width))
                else {
                    return;
                };
                // The virtual quad keeps the projection exact; only paint
                // its visible band, preserving the solid panel below it.
                let band = Bounds::new(bounds.origin, size(bounds.size.width, band));
                window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
                    window.paint_quad(quad(
                        Bounds::new(bounds.origin, size(bounds.size.width, px(height))),
                        Corners {
                            top_left: radius,
                            top_right: radius,
                            ..Default::default()
                        },
                        linear_gradient(
                            angle,
                            linear_color_stop(rgb(top), start),
                            linear_color_stop(rgb(palette.sidebar), end),
                        ),
                        0.,
                        transparent_black(),
                        BorderStyle::default(),
                    ));
                });
            },
        )
        .absolute()
        .inset_0(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use wanderer_gpui::theme_palette::ThemeChoice;

    #[test]
    fn only_dark_islands_uses_the_inspector_accent_wash() {
        let obsidian = ThemeChoice::Obsidian.preset(true).unwrap();
        assert_eq!(wash_top(true, obsidian), Some(0x1d2028));
        assert_eq!(wash_top(false, obsidian), None);
        assert_eq!(
            wash_top(true, ThemeChoice::Light.preset(false).unwrap()),
            None
        );
    }

    #[test]
    fn preserves_a_near_threshold_legible_palette_without_washing_it() {
        let mut palette = ThemeChoice::Obsidian.preset(true).unwrap();
        palette.inspector = 0x747474;
        palette.accent = 0xffffff;
        palette.ink = 0xffffff;
        palette.muted = 0xffffff;
        palette.subtle = 0xffffff;
        palette.symbol = 0xffffff;
        palette.focus = 0xffffff;
        assert!(1.05 / (luminance(palette.inspector) + 0.05) > 4.5);
        assert_eq!(wash_top(true, palette), None);
    }

    #[test]
    fn places_ramp_matches_css_projection_at_different_widths() {
        let css = 160.0_f32.to_radians();
        assert!(places_ramp(0.).is_none());
        assert!(places_ramp(f32::NAN).is_none());
        for width in [60., 172., 228., 320., 520., 900.] {
            let (height, angle, start, end) = places_ramp(width).unwrap();
            assert!(0. <= start && start < end && end <= 1.);
            let angle = (angle - 90.).to_radians();
            let vx = angle.cos() * width / height;
            let vy = angle.sin();
            assert!(vy.abs() > vx.abs());
            for x in [0., width / 2., width] {
                for y in [0., 40., 100., 190., 203.] {
                    let projected =
                        ((x - width / 2.) * vx + (y - height / 2.) * vy) / (vx.hypot(vy) * height);
                    let gpu = ((0.5 + projected - start) / (end - start)).clamp(0., 1.);
                    let css = ((x * css.sin() - y * css.cos()) / PLACES_FADE).clamp(0., 1.);
                    assert!((gpu - css).abs() < 0.000_02);
                }
            }
        }
    }

    #[test]
    fn places_uses_its_own_base_and_only_washes_dark_islands() {
        let dark = ThemeChoice::Obsidian.preset(true).unwrap();
        let light = ThemeChoice::Light.preset(false).unwrap();
        assert_eq!(wash_top_on(true, dark, dark.sidebar), Some(0x1c1f25));
        assert_eq!(wash_top_on(false, dark, dark.sidebar), None);
        assert_eq!(wash_top_on(true, light, light.sidebar), None);
        assert_eq!(wash_top(true, dark), Some(0x1d2028));
    }
}
