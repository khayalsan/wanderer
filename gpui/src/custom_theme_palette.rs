//! Pure Custom palette derivation. The fitted colors are render tokens, not
//! a substitute for the four original values explicitly supplied by the user.
use super::Palette;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RgbHex(u32);

impl RgbHex {
    /// Match 1.5's six ASCII hex digits with an optional leading '#'.
    pub fn parse(input: &str) -> Option<Self> {
        if !matches!(input.len(), 6 | 7) {
            return None;
        }
        let digits = input.strip_prefix('#').unwrap_or(input);
        if digits.len() != 6 || !digits.as_bytes().iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        u32::from_str_radix(digits, 16).ok().map(Self)
    }

    pub const fn rgb(self) -> u32 {
        self.0
    }
}

impl fmt::Display for RgbHex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06x}", self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorField {
    Workspace,
    Panels,
    Text,
    Accent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomColors {
    pub workspace: RgbHex,
    pub panels: RgbHex,
    pub text: RgbHex,
    pub accent: RgbHex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdjustedColors {
    pub panels: bool,
    pub text: bool,
    pub accent: bool,
}

impl AdjustedColors {
    pub const fn any(self) -> bool {
        self.panels || self.text || self.accent
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomPalette {
    pub palette: Palette,
    pub adjusted: AdjustedColors,
}

impl CustomColors {
    /// No fields are optional, and no invalid color is silently replaced.
    pub fn parse(
        workspace: &str,
        panels: &str,
        text: &str,
        accent: &str,
    ) -> Result<Self, ColorField> {
        Ok(Self {
            workspace: RgbHex::parse(workspace).ok_or(ColorField::Workspace)?,
            panels: RgbHex::parse(panels).ok_or(ColorField::Panels)?,
            text: RgbHex::parse(text).ok_or(ColorField::Text)?,
            accent: RgbHex::parse(accent).ok_or(ColorField::Accent)?,
        })
    }

    /// Match src/customPalette.ts over the roles shared by the two UIs.
    /// GPUI's additional warning text role is contrast-fitted for Custom only.
    pub fn derive(self) -> CustomPalette {
        let canvas = self.workspace.rgb();
        let source_accent = self.accent.rgb();
        let dark = contrast(canvas, 0xffffff) > contrast(canvas, 0x000000);
        let fg = if dark { 0xffffff } else { 0x000000 };
        let panel = fit(self.panels.rgb(), canvas, |color| {
            contrast(color, fg) >= 4.5
        });
        let surface = |base, tint, amount| {
            fit(mix(base, tint, amount), base, |color| {
                contrast(color, fg) >= 4.5
            })
        };
        let backdrop = surface(panel, fg, if dark { 0.03 } else { 0.075 });
        let toolbar = surface(panel, canvas, 0.26);
        let inspector = surface(panel, canvas, 0.48);
        let control = surface(canvas, panel, 0.28);
        let hover = surface(control, fg, 0.08);
        let file_hover = surface(canvas, fg, 0.06);
        let preview = surface(panel, fg, 0.10);
        let selection = surface(canvas, source_accent, 0.24);
        let pressed = surface(control, source_accent, 0.32);
        let surfaces = [
            canvas, panel, backdrop, toolbar, inspector, control, hover, file_hover, preview,
            selection, pressed,
        ]
        .map(luminance);
        let readable = |color, ratio| {
            fit(color, fg, |candidate| {
                let l = luminance(candidate);
                surfaces
                    .iter()
                    .all(|&bg| luminance_contrast(l, bg) >= ratio)
            })
        };
        let ink = readable(self.text.rgb(), 4.5);
        let accent = readable(source_accent, 4.5);
        CustomPalette {
            adjusted: AdjustedColors {
                panels: panel != self.panels.rgb(),
                text: ink != self.text.rgb(),
                accent: accent != source_accent,
            },
            palette: Palette {
                dark,
                ink,
                muted: readable(mix(ink, canvas, 0.3), 4.5),
                subtle: readable(mix(ink, canvas, 0.38), 4.5),
                line: readable(mix(panel, ink, 0.18), 1.3),
                accent,
                accent_soft: selection,
                accent_ink: accent,
                backdrop,
                toolbar,
                sidebar: panel,
                canvas,
                inspector,
                control,
                control_border: readable(mix(panel, ink, 0.35), 3.),
                control_hover: hover,
                control_pressed: pressed,
                switch_bg: readable(mix(canvas, ink, 0.38), 3.),
                file_hover,
                preview,
                symbol: readable(mix(accent, ink, 0.42), 3.),
                folder: readable(
                    mix(accent, if dark { 0x91bfff } else { 0x245f9c }, 0.65),
                    3.,
                ),
                image: readable(mix(accent, if dark { 0xa7dbce } else { 0x21736e }, 0.6), 3.),
                code: readable(mix(accent, ink, 0.5), 3.),
                pdf: readable(if dark { 0xffb3ad } else { 0x983f39 }, 4.5),
                archive: readable(if dark { 0xd6b8e8 } else { 0x76569a }, 3.),
                focus: readable(source_accent, 3.),
                scrim: if dark { 0x00000088 } else { 0x18233488 },
                warning_override: Some(readable(Palette::named_warning(dark), 4.5)),
            },
        }
    }
}

pub(super) fn mix(from: u32, to: u32, amount: f64) -> u32 {
    [16, 8, 0].into_iter().fold(0, |rgb, shift| {
        let start = f64::from((from >> shift) & 255);
        let end = f64::from((to >> shift) & 255);
        rgb | (((start + (end - start) * amount).round() as u32) << shift)
    })
}

fn luminance(rgb: u32) -> f64 {
    let [r, g, b] = [16, 8, 0].map(|shift| {
        let c = f64::from((rgb >> shift) & 255) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

fn luminance_contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub(super) fn contrast(a: u32, b: u32) -> f64 {
    luminance_contrast(luminance(a), luminance(b))
}

/// Only keep passing rounded colors; the endpoint already passes. This
/// bounded search matches the 1.5 implementation across its shared roles.
fn fit(start: u32, endpoint: u32, passes: impl Fn(u32) -> bool) -> u32 {
    if passes(start) {
        return start;
    }
    debug_assert!(passes(endpoint));
    let (mut low, mut high) = (0., 1.);
    let mut best = endpoint;
    for _ in 0..9 {
        let amount = (low + high) / 2.;
        let color = mix(start, endpoint, amount);
        if passes(color) {
            high = amount;
            best = color;
        } else {
            low = amount;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_six_ascii_digits_only_and_all_fields_required() {
        for (input, canonical, rgb) in [
            ("#A0bF01", "#a0bf01", 0xa0bf01),
            ("000000", "#000000", 0),
            ("FFFFFF", "#ffffff", 0xffffff),
        ] {
            let value = RgbHex::parse(input).unwrap();
            assert_eq!(value.to_string(), canonical);
            assert_eq!(value.rgb(), rgb);
        }
        for invalid in [
            "",
            " #123456",
            "#123456 ",
            "abc",
            "##12345",
            "1234567",
            "#12345678",
            "0x1234",
            "+12345",
            "abcdef\n",
            "＃123",
            "#１２ab",
            "éabcd",
            "inherit",
            "url()",
            "12345g",
            "#12\0aef",
            &"A".repeat(65536),
        ] {
            assert_eq!(RgbHex::parse(invalid), None, "{:.16?}", invalid);
        }
        assert_eq!(
            CustomColors::parse("", "123456", "123456", "123456"),
            Err(ColorField::Workspace)
        );
        assert_eq!(
            CustomColors::parse("123456", "", "123456", "123456"),
            Err(ColorField::Panels)
        );
        assert_eq!(
            CustomColors::parse("123456", "123456", "", "123456"),
            Err(ColorField::Text)
        );
        assert_eq!(
            CustomColors::parse("123456", "123456", "123456", ""),
            Err(ColorField::Accent)
        );
    }

    fn shared_roles(p: Palette) -> [u32; 27] {
        [
            p.ink,
            p.muted,
            p.subtle,
            p.line,
            p.accent,
            p.accent_soft,
            p.accent_ink,
            p.backdrop,
            p.toolbar,
            p.sidebar,
            p.canvas,
            p.inspector,
            p.control,
            p.control_border,
            p.control_hover,
            p.control_pressed,
            p.switch_bg,
            p.file_hover,
            p.preview,
            p.symbol,
            p.folder,
            p.image,
            p.code,
            p.pdf,
            p.archive,
            p.focus,
            p.scrim,
        ]
    }

    #[test]
    fn exact_1_5_role_snapshots() {
        // Derived with the actual ref v1.5.0 src/customPalette.ts, not with this module.
        for (inputs, dark, adjusted, expected) in [
            (
                ["#f8fafc", "#e9eff5", "#202733", "#34678b"],
                false,
                [false, false, true],
                [
                    0x202733, 0x4f535b, 0x505359, 0xa9aeb4, 0x2c5776, 0xc9d7e1, 0x2c5776, 0xd8dde3,
                    0xedf2f7, 0xe9eff5, 0xf8fafc, 0xf0f4f8, 0xf4f7fa, 0x6a6e73, 0xe0e3e6, 0xb7c9d6,
                    0x6c6e72, 0xe9ebed, 0xd2d7dd, 0x27435a, 0x275c8f, 0x256871, 0x263f55, 0x8b3934,
                    0x76569a, 0x34678b, 0x18233488,
                ],
            ),
            (
                ["#101b24", "#17333b", "#dfeef4", "#64dccf"],
                true,
                [false, false, true],
                [
                    0xdfeef4, 0xc4cdd1, 0xc5cdd0, 0x556c72, 0x6bded1, 0x24494d, 0x6bded1, 0x1e3941,
                    0x152d35, 0x17333b, 0x101b24, 0x142730, 0x12222a, 0x9aa9ae, 0x25343b, 0x2c5e5f,
                    0xa1a8ac, 0x1e2931, 0x2e474f, 0x9ce5e0, 0x84caef, 0x8fdccf, 0xa5e6e3, 0xffbab4,
                    0xd6b8e8, 0x64dccf, 0x00000088,
                ],
            ),
            (
                ["#101b24", "#fafafa", "#192022", "#16312a"],
                true,
                [true, true, true],
                [
                    0xffffff, 0xffffff, 0xffffff, 0x8b8f94, 0xffffff, 0x112025, 0xffffff, 0x71777d,
                    0x585f66, 0x71777d, 0x101b24, 0x424b52, 0x2b353d, 0xd1d3d5, 0x3c454d, 0x243437,
                    0xd0d3d4, 0x1e2931, 0x71777d, 0xffffff, 0xb8d5ff, 0xcae9e2, 0xffffff, 0xffffff,
                    0xe1cbee, 0xced4d2, 0x00000088,
                ],
            ),
            (
                ["#757575", "#ffffff", "#757575", "#ff0000"],
                true,
                [true, true, true],
                [
                    0xfefefe, 0xfefefe, 0xfefefe, 0x8e8e8e, 0xfffefe, 0x965959, 0xfffefe, 0x767676,
                    0x767676, 0x767676, 0x757575, 0x767676, 0x757575, 0xd2d2d2, 0x767676, 0xa15050,
                    0xd2d2d2, 0x767676, 0x767676, 0xfffefe, 0xb8d5ff, 0xcae9e1, 0xfffefe, 0xfffefd,
                    0xe1caee, 0xffc4c4, 0x00000088,
                ],
            ),
            (
                ["#767676", "#000000", "#767676", "#ff0000"],
                false,
                [true, true, true],
                [
                    0x010101, 0x010101, 0x010101, 0x606060, 0x040000, 0x7a7373, 0x040000, 0x757575,
                    0x757575, 0x757575, 0x767676, 0x757575, 0x767676, 0x2c2c2c, 0x757575, 0x7a7373,
                    0x2c2c2c, 0x757575, 0x757575, 0x030000, 0x122d4a, 0x0f312f, 0x030101, 0x010101,
                    0x342644, 0x610000, 0x18233488,
                ],
            ),
            (
                ["#ffffff", "#ffffff", "#000000", "#000000"],
                false,
                [false, false, false],
                [
                    0x000000, 0x414141, 0x414141, 0x979797, 0x000000, 0xc2c2c2, 0x000000, 0xececec,
                    0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0x5b5b5b, 0xebebeb, 0xadadad,
                    0x5b5b5b, 0xf0f0f0, 0xe6e6e6, 0x000000, 0x173e65, 0x144542, 0x000000, 0x6e2d29,
                    0x6c4e8c, 0x000000, 0x18233488,
                ],
            ),
            (
                ["#000000", "#000000", "#ffffff", "#ffffff"],
                true,
                [false, false, false],
                [
                    0xffffff, 0xc5c5c5, 0xc5c5c5, 0x636363, 0xffffff, 0x3d3d3d, 0xffffff, 0x080808,
                    0x000000, 0x000000, 0x000000, 0x000000, 0x000000, 0xa1a1a1, 0x141414, 0x525252,
                    0xa1a1a1, 0x0f0f0f, 0x1a1a1a, 0xffffff, 0xb8d5ff, 0xcae9e2, 0xffffff, 0xffb3ad,
                    0xd6b8e8, 0xffffff, 0x00000088,
                ],
            ),
        ] {
            let [w, p, t, a] = inputs;
            let raw = CustomColors::parse(w, p, t, a).unwrap();
            let result = raw.derive();
            assert_eq!(result.palette.dark, dark, "{inputs:?}");
            assert_eq!(
                [
                    result.adjusted.panels,
                    result.adjusted.text,
                    result.adjusted.accent
                ],
                adjusted,
                "{inputs:?}"
            );
            assert_eq!(result.adjusted.any(), adjusted.into_iter().any(|v| v));
            assert_eq!(shared_roles(result.palette), expected, "{inputs:?}");
            assert_eq!(result.palette.danger(), result.palette.pdf);
            assert_eq!(raw.panels.to_string(), p);
            assert_eq!(raw.text.to_string(), t);
            assert_eq!(raw.accent.to_string(), a);
        }
    }

    fn contrast_contract(colors: CustomColors) {
        let p = colors.derive().palette;
        assert_eq!(p.canvas, colors.workspace.rgb());
        for bg in [
            p.canvas,
            p.sidebar,
            p.backdrop,
            p.toolbar,
            p.inspector,
            p.control,
            p.control_hover,
            p.file_hover,
            p.preview,
            p.accent_soft,
            p.control_pressed,
        ] {
            for (ratio, roles) in [
                (
                    4.5,
                    &[
                        p.ink,
                        p.muted,
                        p.subtle,
                        p.accent,
                        p.accent_ink,
                        p.pdf,
                        p.danger(),
                        p.warning(),
                    ][..],
                ),
                (
                    3.,
                    &[
                        p.control_border,
                        p.switch_bg,
                        p.symbol,
                        p.folder,
                        p.image,
                        p.code,
                        p.archive,
                        p.focus,
                    ][..],
                ),
                (1.3, &[p.line][..]),
            ] {
                for &fg in roles {
                    assert!(
                        contrast(fg, bg) >= ratio,
                        "{colors:?}: {fg:06x} on {bg:06x} needs {ratio}"
                    );
                }
            }
        }
    }

    #[test]
    fn readable_custom_roles_across_thresholds_and_synthetic_colors() {
        for ch in 0..=255 {
            let gray = ch * 0x010101;
            contrast_contract(CustomColors {
                workspace: RgbHex(gray),
                panels: RgbHex(gray ^ 0xffffff),
                text: RgbHex(gray),
                accent: RgbHex(0xff0000),
            });
        }
        let mut random = 0x12345678u32;
        let mut color = || {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            RgbHex(random >> 8)
        };
        for _ in 0..512 {
            contrast_contract(CustomColors {
                workspace: color(),
                panels: color(),
                text: color(),
                accent: color(),
            });
        }
    }

    #[test]
    fn threshold_warning_is_fitted_only_for_custom() {
        use crate::theme_palette::ThemeChoice;
        let p = CustomColors::parse("#757575", "#ffffff", "#757575", "#ff0000")
            .unwrap()
            .derive()
            .palette;
        assert!(contrast(Palette::named_warning(p.dark), p.sidebar) < 4.5);
        assert!(contrast(p.warning(), p.sidebar) >= 4.5);
        for theme in ThemeChoice::ALL {
            if let Some(p) = theme.preset(true) {
                assert_eq!(p.warning_override, None);
                assert_eq!(p.warning(), if p.dark { 0xe9bb82 } else { 0x744300 });
            }
        }
        assert!(!ThemeChoice::Custom.is_available());
    }
}
