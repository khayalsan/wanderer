//! Native palette roles, copied from the 1.5 App.css and ThemePresets.css.
//! These are shared surface/icon tokens, not a recreation of CSS gradients.
#[path = "custom_theme_palette.rs"]
mod custom;
pub use custom::{AdjustedColors, ColorField, CustomColors, CustomPalette, RgbHex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub ink: u32,
    pub muted: u32,
    pub subtle: u32,
    pub line: u32,
    pub accent: u32,
    pub accent_soft: u32,
    pub accent_ink: u32,
    pub backdrop: u32,
    pub toolbar: u32,
    pub sidebar: u32,
    pub canvas: u32,
    pub inspector: u32,
    pub control: u32,
    pub control_border: u32,
    pub control_hover: u32,
    pub control_pressed: u32,
    pub switch_bg: u32,
    pub file_hover: u32,
    pub preview: u32,
    pub symbol: u32,
    pub folder: u32,
    pub image: u32,
    pub code: u32,
    pub pdf: u32,
    pub archive: u32,
    pub focus: u32,
    /// RRGGBBAA (all other fields are RRGGBB).
    pub scrim: u32,
    warning_override: Option<u32>,
}
impl Palette {
    /// The Sort and Types popup surface uses a quiet canvas tint only when
    /// the actual rounded RGB preserves existing row, label and marker contrast.
    /// Custom's fitted control and hover colors already satisfy these roles;
    /// an extra interpolation after fitting need not.
    pub fn picker_surface(self) -> u32 {
        let mixed = custom::mix(self.control, self.canvas, 0.36);
        let readable = [self.ink, self.muted, self.accent_ink].into_iter()
            .all(|fg| custom::contrast(fg, mixed) >= 4.5)
            && [self.focus, self.accent].into_iter()
                .all(|fg| custom::contrast(fg, mixed) >= 3.);
        if readable { mixed } else { self.control }
    }

    /// Use readable warning text on both low- and high-luminance surfaces.
    pub const fn warning(self) -> u32 {
        match self.warning_override {
            Some(color) => color,
            None => Self::named_warning(self.dark),
        }
    }

    const fn named_warning(dark: bool) -> u32 {
        if dark { 0xe9bb82 } else { 0x744300 }
    }

    /// Built-in media and danger roles share the PDF icon color in
    /// every named preset; base themes also use PDF red for file-menu danger.
    pub const fn danger(self) -> u32 {
        self.pdf
    }
}

macro_rules! themes {
    ($($variant:ident, $id:literal, $label:literal, $colors:expr;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ThemeChoice {
            System,
            $($variant,)+
            Custom,
        }
        impl ThemeChoice {
            /// The stable order used by Wanderer 1.5.
            pub const ALL: [Self; 20] = [
                Self::System, $(Self::$variant,)+ Self::Custom
            ];
            pub const fn id(self) -> &'static str {
                match self {
                    Self::System => "system",
                    $(Self::$variant => $id,)+
                    Self::Custom => "custom",
                }
            }
            pub const fn label(self) -> &'static str {
                match self {
                    Self::System => "System",
                    $(Self::$variant => $label,)+
                    Self::Custom => "Custom",
                }
            }
            pub fn from_id(id: &str) -> Option<Self> {
                Self::ALL.into_iter().find(|theme| theme.id() == id)
            }
            pub const fn is_available(self) -> bool {
                !matches!(self, Self::Custom)
            }
            /// Resolve System using native window appearance. Custom is a
            /// persisted 1.5 ID, not a built-in palette.
            pub const fn preset(self, system_dark: bool) -> Option<Palette> {
                match self {
                    Self::System if system_dark => Self::Dark.preset(false),
                    Self::System => Self::Light.preset(false),
                    Self::Custom => None,
                    $(Self::$variant => Some($colors),)+
                }
            }
        }
    };
}

impl Default for ThemeChoice {
    fn default() -> Self {
        // Retain GPUI's existing appearance until a user chooses another.
        Self::Obsidian
    }
}

themes! {
    Light, "light", "Light", Palette {
        dark: false,
        ink: 0x202733,
        muted: 0x5e6878,
        subtle: 0x697483,
        line: 0xe2e6ec,
        accent: 0x405f9e,
        accent_soft: 0xe6edfa,
        accent_ink: 0x294f90,
        backdrop: 0xe7eaf0,
        toolbar: 0xf8f9fb,
        sidebar: 0xf0f2f5,
        canvas: 0xffffff,
        inspector: 0xfafbfc,
        control: 0xffffff,
        control_border: 0xdbe1e9,
        control_hover: 0xe8ecf2,
        control_pressed: 0xe4eaf6,
        switch_bg: 0xb0bac8,
        file_hover: 0xf2f4f8,
        preview: 0xeef1f6,
        symbol: 0x7085a8,
        folder: 0x557bb6,
        image: 0x6b82a7,
        code: 0x697b94,
        pdf: 0xa5625d,
        archive: 0x80658e,
        focus: 0x526fb0,
        scrim: 0x202b3d70,
        warning_override: None,
    };
    Dark, "dark", "Dark", Palette {
        dark: true,
        ink: 0xe6eaf1,
        muted: 0xb1bccb,
        subtle: 0xa8b5c6,
        line: 0x3d4857,
        accent: 0xb5c8f4,
        accent_soft: 0x35496c,
        accent_ink: 0xd5e1ff,
        backdrop: 0x141b25,
        toolbar: 0x232b36,
        sidebar: 0x242c38,
        canvas: 0x1c222c,
        inspector: 0x222a35,
        control: 0x2e3845,
        control_border: 0x556274,
        control_hover: 0x354252,
        control_pressed: 0x405474,
        switch_bg: 0x677689,
        file_hover: 0x293646,
        preview: 0x2d394a,
        symbol: 0xa4b8d3,
        folder: 0x9cbaec,
        image: 0xafc0d9,
        code: 0xadbed1,
        pdf: 0xd8a19b,
        archive: 0xc1a6d2,
        focus: 0xafc7fa,
        scrim: 0x050b13a6,
        warning_override: None,
    };
    Linen, "linen", "Linen", Palette {
        dark: false,
        ink: 0x302b24,
        muted: 0x665d50,
        subtle: 0x6c6254,
        line: 0xdfd4c2,
        accent: 0x74511e,
        accent_soft: 0xead9b8,
        accent_ink: 0x5d401b,
        backdrop: 0xe7dfd1,
        toolbar: 0xf4eee5,
        sidebar: 0xeee6d9,
        canvas: 0xfffaf1,
        inspector: 0xf7f0e5,
        control: 0xfffaf1,
        control_border: 0xd7c8b2,
        control_hover: 0xe9ddca,
        control_pressed: 0xe6d4b2,
        switch_bg: 0xa89a83,
        file_hover: 0xf3eada,
        preview: 0xeae0d0,
        symbol: 0x866b4d,
        folder: 0x9b692d,
        image: 0x827052,
        code: 0x716b59,
        pdf: 0x9e594a,
        archive: 0x7b657d,
        focus: 0x86602b,
        scrim: 0x30281975,
        warning_override: None,
    };
    Lagoon, "lagoon", "Lagoon", Palette {
        dark: true,
        ink: 0xe8f4f0,
        muted: 0xb1cbc9,
        subtle: 0xaac6c5,
        line: 0x35565b,
        accent: 0x8bdfd0,
        accent_soft: 0x28545a,
        accent_ink: 0xc8f6eb,
        backdrop: 0x0c2024,
        toolbar: 0x173136,
        sidebar: 0x1b393e,
        canvas: 0x102a2e,
        inspector: 0x19353a,
        control: 0x224147,
        control_border: 0x507075,
        control_hover: 0x2b5157,
        control_pressed: 0x315f62,
        switch_bg: 0x6a8b8c,
        file_hover: 0x1c3b41,
        preview: 0x25484e,
        symbol: 0x99cbc6,
        folder: 0x9ce1d1,
        image: 0xa2d0cf,
        code: 0xa9cbbe,
        pdf: 0xe2aaa0,
        archive: 0xc5b6d9,
        focus: 0xa1ebda,
        scrim: 0x06161ac2,
        warning_override: None,
    };
    CatppuccinLatte, "catppuccin-latte", "Catppuccin Latte", Palette {
        dark: false,
        ink: 0x4c4f69,
        muted: 0x565970,
        subtle: 0x5c5f77,
        line: 0xc4c9d7,
        accent: 0x7530c6,
        accent_soft: 0xe7dcf6,
        accent_ink: 0x54238b,
        backdrop: 0xdce0e8,
        toolbar: 0xeff1f5,
        sidebar: 0xe6e9ef,
        canvas: 0xf7f8fb,
        inspector: 0xeff1f5,
        control: 0xf7f8fb,
        control_border: 0x8a8fa5,
        control_hover: 0xe8ebf2,
        control_pressed: 0xe2d8f3,
        switch_bg: 0x80869d,
        file_hover: 0xedeff5,
        preview: 0xe6e9ef,
        symbol: 0x626a89,
        folder: 0x235ca7,
        image: 0x177568,
        code: 0x4f5d85,
        pdf: 0xa71e45,
        archive: 0x7132a9,
        focus: 0x7530c6,
        scrim: 0x25244070,
        warning_override: None,
    };
    CatppuccinFrappe, "catppuccin-frappe", "Catppuccin Frappé", Palette {
        dark: true,
        ink: 0xc6d0f5,
        muted: 0xbdc7eb,
        subtle: 0xbac3e6,
        line: 0x51576d,
        accent: 0x81c8be,
        accent_soft: 0x3b555c,
        accent_ink: 0xb8e9e1,
        backdrop: 0x232634,
        toolbar: 0x292c3c,
        sidebar: 0x34384b,
        canvas: 0x303446,
        inspector: 0x35394e,
        control: 0x3b4055,
        control_border: 0x7f87a5,
        control_hover: 0x454b62,
        control_pressed: 0x414f60,
        switch_bg: 0x848da9,
        file_hover: 0x3a3f54,
        preview: 0x3d4359,
        symbol: 0xb5bfe2,
        folder: 0x8caaee,
        image: 0x81c8be,
        code: 0xa6d189,
        pdf: 0xffb8ba,
        archive: 0xca9ee6,
        focus: 0xa4dfd6,
        scrim: 0x131623ac,
        warning_override: None,
    };
    CatppuccinMacchiato, "catppuccin-macchiato", "Catppuccin Macchiato", Palette {
        dark: true,
        ink: 0xcad3f5,
        muted: 0xc0c9eb,
        subtle: 0xbbc5e8,
        line: 0x494d64,
        accent: 0x8aadf4,
        accent_soft: 0x3c5075,
        accent_ink: 0xd3e2ff,
        backdrop: 0x181926,
        toolbar: 0x24273a,
        sidebar: 0x2b3046,
        canvas: 0x24273a,
        inspector: 0x2a2e43,
        control: 0x333950,
        control_border: 0x7682a6,
        control_hover: 0x3e4662,
        control_pressed: 0x414f71,
        switch_bg: 0x7984a7,
        file_hover: 0x30364d,
        preview: 0x363a4f,
        symbol: 0xb8c0e0,
        folder: 0x8aadf4,
        image: 0x8bd5ca,
        code: 0xa6da95,
        pdf: 0xffb2be,
        archive: 0xc6a0f6,
        focus: 0xa4c0fc,
        scrim: 0x11121eae,
        warning_override: None,
    };
    CatppuccinMocha, "catppuccin-mocha", "Catppuccin Mocha", Palette {
        dark: true,
        ink: 0xcdd6f4,
        muted: 0xbac2de,
        subtle: 0xaeb7d5,
        line: 0x45475a,
        accent: 0xcba6f7,
        accent_soft: 0x473957,
        accent_ink: 0xe9d9fc,
        backdrop: 0x11111b,
        toolbar: 0x181825,
        sidebar: 0x28283a,
        canvas: 0x1e1e2e,
        inspector: 0x242436,
        control: 0x303046,
        control_border: 0x777b98,
        control_hover: 0x3a3b54,
        control_pressed: 0x453953,
        switch_bg: 0x7d819d,
        file_hover: 0x2c2c41,
        preview: 0x313244,
        symbol: 0xbac2de,
        folder: 0x89b4fa,
        image: 0x94e2d5,
        code: 0xa6e3a1,
        pdf: 0xf38ba8,
        archive: 0xcba6f7,
        focus: 0xd7baf7,
        scrim: 0x101019bc,
        warning_override: None,
    };
    Nord, "nord", "Nord", Palette {
        dark: true,
        ink: 0xeceff4,
        muted: 0xd8dee9,
        subtle: 0xc7d2e4,
        line: 0x4c566a,
        accent: 0x88c0d0,
        accent_soft: 0x3d5669,
        accent_ink: 0xccebf2,
        backdrop: 0x262c38,
        toolbar: 0x303746,
        sidebar: 0x363e50,
        canvas: 0x2e3440,
        inspector: 0x343c4c,
        control: 0x3b4252,
        control_border: 0x7887a1,
        control_hover: 0x434c5e,
        control_pressed: 0x415469,
        switch_bg: 0x8190a8,
        file_hover: 0x394252,
        preview: 0x3b4557,
        symbol: 0xb8c8df,
        folder: 0x9dbedf,
        image: 0x8fbcbb,
        code: 0xa3be8c,
        pdf: 0xffc0c6,
        archive: 0xd0b2cb,
        focus: 0xa6d4e0,
        scrim: 0x181d28b0,
        warning_override: None,
    };
    Ember, "ember", "Ember", Palette {
        dark: true,
        ink: 0xfaeadc,
        muted: 0xdcc3b2,
        subtle: 0xd0b5a4,
        line: 0x57463e,
        accent: 0xf1b383,
        accent_soft: 0x584132,
        accent_ink: 0xffe1c7,
        backdrop: 0x1b1716,
        toolbar: 0x2b2220,
        sidebar: 0x322824,
        canvas: 0x251e1d,
        inspector: 0x2e2522,
        control: 0x392d29,
        control_border: 0x90786c,
        control_hover: 0x483731,
        control_pressed: 0x514036,
        switch_bg: 0x9b7c6d,
        file_hover: 0x362a25,
        preview: 0x3d302b,
        symbol: 0xd2b7a6,
        folder: 0xedb684,
        image: 0xc1c18f,
        code: 0xb6c6a5,
        pdf: 0xf3a499,
        archive: 0xe1b8ca,
        focus: 0xffd1aa,
        scrim: 0x15100fbc,
        warning_override: None,
    };
    Obsidian, "obsidian", "Obsidian", OBSIDIAN;
    ObsidianEmerald, "obsidian-emerald", "Obsidian Emerald", Palette {
        accent: 0x79bca2,
        accent_soft: 0x20382f,
        accent_ink: 0xd0f1e4,
        control_pressed: 0x244137,
        folder: 0xa1d1bb,
        focus: 0x9de0c4,
        ..OBSIDIAN
    };
    ObsidianAmber, "obsidian-amber", "Obsidian Amber", Palette {
        accent: 0xd6aa6e,
        accent_soft: 0x3c2d1e,
        accent_ink: 0xf9e7cd,
        control_pressed: 0x483724,
        folder: 0xe7c18c,
        focus: 0xefc991,
        ..OBSIDIAN
    };
    ObsidianViolet, "obsidian-violet", "Obsidian Violet", Palette {
        accent: 0xb59bdd,
        accent_soft: 0x322742,
        accent_ink: 0xeaddf8,
        control_pressed: 0x3b2e4d,
        folder: 0xc1abec,
        focus: 0xd5bcfa,
        ..OBSIDIAN
    };
    ObsidianRose, "obsidian-rose", "Obsidian Rose", Palette {
        accent: 0xd59aae,
        accent_soft: 0x3b272f,
        accent_ink: 0xf6e1e9,
        control_pressed: 0x463039,
        folder: 0xe7afc1,
        focus: 0xf0bace,
        ..OBSIDIAN
    };
    Dracula, "dracula", "Dracula", Palette {
        dark: true,
        ink: 0xf8f8f2,
        muted: 0xd0d1e5,
        subtle: 0xbdc1dc,
        line: 0x49516c,
        accent: 0xbd93f9,
        accent_soft: 0x473960,
        accent_ink: 0xe8d8ff,
        backdrop: 0x191a21,
        toolbar: 0x22232e,
        sidebar: 0x2c2e3c,
        canvas: 0x282a36,
        inspector: 0x2e3040,
        control: 0x353749,
        control_border: 0x7780a1,
        control_hover: 0x404459,
        control_pressed: 0x4c3f68,
        switch_bg: 0x8189a6,
        file_hover: 0x343648,
        preview: 0x353849,
        symbol: 0xc3c7df,
        folder: 0xbd93f9,
        image: 0x8be9fd,
        code: 0x50fa7b,
        pdf: 0xff9b9b,
        archive: 0xff79c6,
        focus: 0xd7b7ff,
        scrim: 0x14141ebc,
        warning_override: None,
    };
    TokyoNight, "tokyo-night", "Tokyo Night", Palette {
        dark: true,
        ink: 0xc0caf5,
        muted: 0xb1bce5,
        subtle: 0xa2add9,
        line: 0x3a4563,
        accent: 0x7aa2f7,
        accent_soft: 0x303f62,
        accent_ink: 0xcfdeff,
        backdrop: 0x101117,
        toolbar: 0x16161e,
        sidebar: 0x202230,
        canvas: 0x1a1b26,
        inspector: 0x212433,
        control: 0x282e42,
        control_border: 0x69779f,
        control_hover: 0x343f59,
        control_pressed: 0x344873,
        switch_bg: 0x737fa3,
        file_hover: 0x282e44,
        preview: 0x282d3f,
        symbol: 0xb5bee4,
        folder: 0x89aaf9,
        image: 0x7dcfff,
        code: 0x9ece6a,
        pdf: 0xffa5b5,
        archive: 0xbb9af7,
        focus: 0xb3cbff,
        scrim: 0x0e101abd,
        warning_override: None,
    };
    GruvboxDark, "gruvbox-dark", "Gruvbox Dark", Palette {
        dark: true,
        ink: 0xebdbb2,
        muted: 0xd5c4a1,
        subtle: 0xc8b593,
        line: 0x504945,
        accent: 0xfabd2f,
        accent_soft: 0x514024,
        accent_ink: 0xffe1a6,
        backdrop: 0x151616,
        toolbar: 0x1d2021,
        sidebar: 0x282828,
        canvas: 0x1d2021,
        inspector: 0x292828,
        control: 0x32302f,
        control_border: 0x7f7368,
        control_hover: 0x403a36,
        control_pressed: 0x51402d,
        switch_bg: 0x8c7b69,
        file_hover: 0x32302f,
        preview: 0x302d2b,
        symbol: 0xd5c4a1,
        folder: 0xfabd2f,
        image: 0x8ec07c,
        code: 0xb8bb26,
        pdf: 0xfb9986,
        archive: 0xd3869b,
        focus: 0xffd478,
        scrim: 0x151412b8,
        warning_override: None,
    };
}

const OBSIDIAN: Palette = Palette {
    dark: true,
    ink: 0xf0f1f4,
    muted: 0xb5b8c4,
    subtle: 0xa5a9b7,
    line: 0x343740,
    accent: 0x9ab8ee,
    accent_soft: 0x26334a,
    accent_ink: 0xd6e5ff,
    backdrop: 0x050506,
    toolbar: 0x101114,
    sidebar: 0x121316,
    canvas: 0x0a0a0c,
    inspector: 0x141519,
    control: 0x1a1c21,
    control_border: 0x666e81,
    control_hover: 0x262932,
    control_pressed: 0x283750,
    switch_bg: 0x6f788c,
    file_hover: 0x1a1d23,
    preview: 0x191b20,
    symbol: 0xafb6c8,
    folder: 0xa8bef0,
    image: 0x91d1c0,
    code: 0xafcb9d,
    pdf: 0xefa3ae,
    archive: 0xc4acea,
    focus: 0xbdd4ff,
    scrim: 0x000000bf,
    warning_override: None,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn roles(p: Palette) -> [(&'static str, u32); 27] {
        [
            ("ink", p.ink),
            ("muted", p.muted),
            ("subtle", p.subtle),
            ("line", p.line),
            ("accent", p.accent),
            ("accent-soft", p.accent_soft),
            ("accent-ink", p.accent_ink),
            ("backdrop", p.backdrop),
            ("toolbar", p.toolbar),
            ("sidebar", p.sidebar),
            ("canvas", p.canvas),
            ("inspector", p.inspector),
            ("control", p.control),
            ("control-border", p.control_border),
            ("control-hover", p.control_hover),
            ("control-pressed", p.control_pressed),
            ("switch-bg", p.switch_bg),
            ("file-hover", p.file_hover),
            ("preview", p.preview),
            ("symbol", p.symbol),
            ("folder", p.folder),
            ("image", p.image),
            ("code", p.code),
            ("pdf", p.pdf),
            ("archive", p.archive),
            ("focus", p.focus),
            ("scrim", p.scrim),
        ]
    }

    fn declarations(css: &str) -> impl Iterator<Item = (&str, &str)> {
        css.split(';')
            .filter_map(|part| part.trim().split_once(':'))
            .map(|(property, value)| (property.trim(), value.trim()))
    }

    fn parse_color(hex: &str) -> u32 {
        let hex = hex.strip_prefix('#').unwrap();
        if hex.len() == 3 {
            u32::from_str_radix(hex, 16)
                .map(|value| {
                    ((value >> 8) & 15) * 0x110000
                        + ((value >> 4) & 15) * 0x1100
                        + (value & 15) * 0x11
                })
                .unwrap()
        } else {
            u32::from_str_radix(hex, 16).unwrap()
        }
    }

    // While the 1.x UI is in this branch, it is the reference for exact roles.
    #[test]
    fn built_in_colors_and_schemes_match_the_legacy_rules() {
        let app = include_str!("../../src/App.css");
        let presets = include_str!("../../src/ThemePresets.css");

        for choice in ThemeChoice::ALL
            .into_iter()
            .filter(|choice| !matches!(choice, ThemeChoice::System | ThemeChoice::Custom))
        {
            let id = choice.id();
            let palette = choice.preset(false).unwrap();
            assert_eq!(Some(palette), choice.preset(true), "{id}");
            let mut expected = BTreeMap::new();

            if matches!(
                choice,
                ThemeChoice::Light | ThemeChoice::Dark | ThemeChoice::Linen | ThemeChoice::Lagoon
            ) {
                let selector = if choice == ThemeChoice::Light {
                    ".app-shell {".to_owned()
                } else {
                    format!(".app-shell[data-palette=\"{id}\"] {{")
                };
                let (body, _) = app
                    .split_once(&selector)
                    .unwrap()
                    .1
                    .split_once('}')
                    .unwrap();
                expected.extend(declarations(body));
            } else {
                let selector = format!("[data-theme-preset=\"{id}\"]");
                for (selectors, body) in presets.split('}').filter_map(|rule| rule.rsplit_once('{'))
                {
                    if selectors
                        .lines()
                        .any(|line| line.trim().trim_end_matches(',') == selector)
                    {
                        expected.extend(declarations(body));
                    }
                }
            }

            assert_eq!(palette.dark, expected["color-scheme"] == "dark", "{id}");
            for (role, actual) in roles(palette) {
                let css_role = format!("--{role}");
                assert_eq!(
                    actual,
                    parse_color(expected[css_role.as_str()]),
                    "{id} {role}"
                );
            }
            assert_eq!(
                palette.danger(),
                parse_color(expected.get("--danger").unwrap_or(&expected["--pdf"])),
                "{id} danger"
            );
        }
    }

    #[test]
    fn stable_ids_round_trip_and_match_the_settings_order() {
        let preset_list = include_str!("../../src/themePresets.ts");
        let ids = preset_list.match_indices("id: \"").map(|(start, prefix)| {
            preset_list[start + prefix.len()..]
                .split_once('"')
                .unwrap()
                .0
        });
        let mut expected = vec!["system", "light", "dark", "linen", "lagoon"];
        expected.extend(ids);
        expected.push("custom");
        assert_eq!(ThemeChoice::ALL.map(ThemeChoice::id).as_slice(), expected);
        for choice in ThemeChoice::ALL {
            assert_eq!(ThemeChoice::from_id(choice.id()), Some(choice));
            assert!(!choice.label().is_empty());
        }
        assert_eq!(ThemeChoice::from_id("not-a-theme"), None);
        assert_eq!(ThemeChoice::default(), ThemeChoice::Obsidian);
    }

    fn assert_picker_readable(palette: Palette, background: u32) {
        for fg in [palette.ink, palette.muted, palette.accent_ink] {
            assert!(custom::contrast(fg, background) >= 4.5,
                "{fg:06x} on {background:06x}");
        }
        for fg in [palette.focus, palette.accent] {
            assert!(custom::contrast(fg, background) >= 3.,
                "{fg:06x} marker on {background:06x}");
        }
    }

    #[test]
    fn batch_rename_warning_is_readable_on_dialog_and_row_surfaces() {
        let mut palettes: Vec<_> = ThemeChoice::ALL
            .into_iter()
            .filter_map(|choice| choice.preset(false))
            .collect();
        for (canvas, panel, text, accent) in [
            ("#bc08ff", "#71da9e", "#80ff7f", "#8468d1"),
            ("#ed206a", "#00ece9", "#728486", "#f8e0b1"),
        ] {
            palettes.push(
                CustomColors::parse(canvas, panel, text, accent)
                    .unwrap()
                    .derive()
                    .palette,
            );
        }
        for palette in palettes {
            for background in [palette.inspector, palette.canvas, palette.control] {
                assert!(
                    custom::contrast(palette.warning(), background) >= 4.5,
                    "warning {:06x} on {:06x}",
                    palette.warning(),
                    background,
                );
            }
        }
        let light = ThemeChoice::Light.preset(false).unwrap();
        assert!(custom::contrast(0xe9bb82, light.inspector) < 4.5);
    }

    #[test]
    fn named_picker_surfaces_keep_the_exact_previous_tint() {
        for choice in ThemeChoice::ALL.into_iter()
            .filter(|choice| !matches!(choice, ThemeChoice::System | ThemeChoice::Custom))
        {
            let palette = choice.preset(false).unwrap();
            let previous = [16, 8, 0].into_iter().fold(0, |rgb, shift| {
                let a = (palette.control >> shift) & 255;
                let b = (palette.canvas >> shift) & 255;
                rgb | (((64 * a + 36 * b + 50) / 100) << shift)
            });
            assert_eq!(palette.picker_surface(), previous, "{}", choice.id());
            assert_picker_readable(palette, previous);
        }
    }

    #[test]
    fn custom_picker_falls_back_to_fitted_control_for_two_rounded_tint_edge_cases() {
        for [canvas, panel, ink, accent] in [
            ["#bc08ff", "#71da9e", "#80ff7f", "#8468d1"],
            ["#ed206a", "#00ece9", "#728486", "#f8e0b1"],
        ] {
            let palette = CustomColors::parse(canvas, panel, ink, accent).unwrap().derive().palette;
            let mixed = custom::mix(palette.control, palette.canvas, 0.36);
            assert_ne!(mixed, palette.control);
            assert!([palette.ink, palette.accent_ink].into_iter()
                .any(|fg| custom::contrast(fg, mixed) < 4.5));
            assert!(custom::contrast(palette.focus, mixed) < 3.);
            assert_eq!(palette.picker_surface(), palette.control);
            assert_picker_readable(palette, palette.picker_surface());
            assert_picker_readable(palette, palette.control_hover);
        }
    }

    #[test]
    fn system_follows_appearance_and_custom_never_guesses_a_palette() {
        assert_eq!(
            ThemeChoice::System.preset(false),
            ThemeChoice::Light.preset(true)
        );
        assert_eq!(
            ThemeChoice::System.preset(true),
            ThemeChoice::Dark.preset(false)
        );
        assert_eq!(ThemeChoice::Custom.preset(true), None);
        assert_eq!(ThemeChoice::Custom.preset(false), None);
    }
}
