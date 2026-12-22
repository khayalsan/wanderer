//! Paint-only 1.5 inspector wash, scoped to dark Islands.
use gpui::{
    BorderStyle, Bounds, Corners, Styled, canvas, linear_color_stop, linear_gradient, px, quad,
    rgb, size, transparent_black,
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
    if !islands || !palette.dark {
        return None;
    }
    let channel = |shift: u32| {
        let base = (palette.inspector >> shift) & 0xff;
        let accent = (palette.accent >> shift) & 0xff;
        ((93 * base + 7 * accent + 50) / 100) << shift
    };
    let top = channel(16) | channel(8) | channel(0);
    if top == palette.inspector {
        return None;
    }
    // The sRGB transfer function is convex. Luminance within the
    // interpolated ramp cannot exceed its brighter endpoint.
    let brightest = luminance(top).max(luminance(palette.inspector));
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
}
