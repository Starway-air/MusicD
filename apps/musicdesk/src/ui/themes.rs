//! RGB colors are 0xRRGGBB. Overlays use 0xRRGGBBAA.
use crate::settings::ThemePreset;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub accent: u32,
    pub positive: u32,
    pub warning: u32,
    pub danger: u32,
    pub ai_accent: u32,
    pub ink: u32,
    pub muted: u32,
    pub canvas: u32,
    pub surface: u32,
    pub surface_elevated: u32,
    pub sidebar_tint: u32,
    pub canvas_tint: u32,
    pub border_rgba: u32,
    pub border_strong_rgba: u32,
    pub hover_rgba: u32,
    pub subtle_rgba: u32,
    pub radius_card: f32,
    pub radius_control: f32,
}

const fn palette(
    colors: [u32; 12],
    radius_card: f32,
    radius_control: f32,
    dark: bool,
) -> ThemePalette {
    let [
        accent,
        positive,
        warning,
        danger,
        ai_accent,
        ink,
        muted,
        canvas,
        surface,
        surface_elevated,
        sidebar_tint,
        canvas_tint,
    ] = colors;
    // Derive translucent strokes from each theme's foreground hue.
    let base = ink << 8;
    ThemePalette {
        accent,
        positive,
        warning,
        danger,
        ai_accent,
        ink,
        muted,
        canvas,
        surface,
        surface_elevated,
        sidebar_tint,
        canvas_tint,
        border_rgba: base | if dark { 0x1c } else { 0x18 },
        border_strong_rgba: base | if dark { 0x40 } else { 0x36 },
        hover_rgba: base | if dark { 0x1b } else { 0x14 },
        subtle_rgba: base | if dark { 0x10 } else { 0x0b },
        radius_card,
        radius_control,
    }
}

macro_rules! palettes {
    ($($name:ident => ($card:expr, $control:expr, $light:expr, $dark:expr)),+ $(,)?) => {
        pub(crate) const PRESETS: [ThemePreset;12] = [$(ThemePreset::$name),+];
        pub fn theme_palette(preset:ThemePreset, dark:bool) -> &'static ThemePalette {
            match preset {
                $(ThemePreset::$name => {
                    const PAIR: [ThemePalette;2] = [palette($light,$card,$control,false),palette($dark,$card,$control,true)];
                    &PAIR[dark as usize]
                }),+
            }
        }
    }
}

// Accent, success, warning, danger, AI | ink, muted | canvas, card, popup | sidebar, canvas tint.
palettes! {
    QuietFrost => (12., 7.,
        [0x215ec9, 0x087963, 0x905006, 0xbb363c, 0x6355c8, 0x25272b, 0x596476, 0xf1f4f9, 0xf7f9fc, 0xffffff, 0xe8eef8, 0xf4f7fb],
        [0x87b6ff, 0x6cdec3, 0xffc36b, 0xff9395, 0xb1a5ff, 0xf1f2f3, 0xa3adbd, 0x191c21, 0x202329, 0x2b2f37, 0x12151c, 0x1c2028]),
    FluentAcrylic => (10., 6.,
        [0x005da8, 0x006b43, 0x875000, 0xb42332, 0x7044ae, 0x182335, 0x506073, 0xf0f5fa, 0xf8fbff, 0xffffff, 0xdceaf9, 0xeef6ff],
        [0x60cdff, 0x70dfa9, 0xffd283, 0xff99a4, 0xd2aeff, 0xf3f8ff, 0xaabbd0, 0x151f2b, 0x1c2936, 0x263545, 0x102034, 0x16293e]),
    MacSonoma => (14., 9.,
        [0x005abd, 0x006b40, 0x8a4900, 0xbd2434, 0x8339bf, 0x22212a, 0x605d70, 0xf5f4fa, 0xfcfbff, 0xffffff, 0xe7e1f5, 0xfaf7ff],
        [0x76baff, 0x79e692, 0xffca68, 0xff9692, 0xd7a6ff, 0xfaf7ff, 0xbdb8ca, 0x1e1c25, 0x272530, 0x33303e, 0x201931, 0x272235]),
    LinearObsidian => (10., 6.,
        [0x5049b4, 0x126858, 0x805414, 0xb42b44, 0x6942bd, 0x20212a, 0x585b6b, 0xf5f5f8, 0xfafafd, 0xffffff, 0xe8e8f0, 0xf7f7fb],
        [0xabaaff, 0x64d8b4, 0xf1c07c, 0xff8e9b, 0xc5a3ff, 0xeeeef2, 0xa6a6b5, 0x101114, 0x191a20, 0x24252e, 0x101018, 0x17171e]),
    RaycastEmber => (12., 8.,
        [0xbc2c24, 0x00704c, 0x944508, 0xc11c44, 0x8634a3, 0x2d2024, 0x695960, 0xfbf5f4, 0xfffafa, 0xffffff, 0xf8e5df, 0xfff4ef],
        [0xff8977, 0x66daa9, 0xffb86e, 0xff86a5, 0xe997ff, 0xfff3ef, 0xbfaeae, 0x191516, 0x251f20, 0x342a2b, 0x251619, 0x23191a]),
    NordicAurora => (12., 8.,
        [0x26628b, 0x216854, 0x845218, 0xa32f45, 0x70438a, 0x273349, 0x516078, 0xeceff4, 0xf4f7fb, 0xfcfdff, 0xdce5f0, 0xeef4fb],
        [0x88c0d0, 0xa3d693, 0xebcb8b, 0xff9ba9, 0xd5abda, 0xeceff4, 0xbcc9de, 0x262e3e, 0x2e3749, 0x394459, 0x222d41, 0x29354a]),
    Catppuccin => (14., 9.,
        [0x284ebe, 0x21662d, 0x8b4702, 0xbc164e, 0x7730bc, 0x34354a, 0x58596e, 0xeff1f5, 0xf6f7fb, 0xffffff, 0xe3deef, 0xf5f0ff],
        [0x89b4fa, 0xa6e3a1, 0xf9e2af, 0xf38ba8, 0xcba6f7, 0xcdd6f4, 0xbac2de, 0x1e1e2e, 0x252539, 0x313244, 0x181825, 0x222136]),
    TokyoNight => (10., 7.,
        [0x2956a1, 0x276233, 0x854704, 0xb01b4a, 0x7138a0, 0x242940, 0x505d77, 0xeef1fa, 0xf6f8ff, 0xffffff, 0xdde3f7, 0xecf1ff],
        [0x7aa2f7, 0x9ece6a, 0xe0af68, 0xf7768e, 0xbb9af7, 0xc0caf5, 0xa9b5da, 0x16161e, 0x1a1b26, 0x24283b, 0x131628, 0x1c2035]),
    SolarizedPaper => (10., 6.,
        [0x116697, 0x546300, 0x855300, 0xb32c26, 0x604cad, 0x073642, 0x4e6063, 0xfdf6e3, 0xfff9eb, 0xfffdf6, 0xeee8d5, 0xfff6df],
        [0x69c6fa, 0xb4cf58, 0xf0c55b, 0xff9080, 0xb6adff, 0xfdf6e3, 0xa0babb, 0x002b36, 0x073642, 0x10404c, 0x002530, 0x00303c]),
    RosePine => (14., 8.,
        [0x804472, 0x216367, 0x8b4b10, 0xac3056, 0x664c90, 0x393349, 0x685d71, 0xfaf4ed, 0xfffaf3, 0xfffdf9, 0xf2e5e1, 0xfff5ed],
        [0xebbcba, 0x9ccfd8, 0xf6c177, 0xeb80a0, 0xc4a7e7, 0xe0def4, 0xb5afcb, 0x191724, 0x1f1d2e, 0x26233a, 0x191526, 0x221c32]),
    MonochromeInk => (10., 6.,
        [0x252525, 0x285647, 0x6f501e, 0x903435, 0x53456b, 0x151515, 0x565656, 0xf5f5f5, 0xfafafa, 0xffffff, 0xe5e5e5, 0xf7f7f7],
        [0xededed, 0xbcd5c9, 0xdecaa4, 0xe5adad, 0xc8badc, 0xf7f7f7, 0xb3b3b3, 0x121212, 0x1d1d1d, 0x292929, 0x101010, 0x191919]),
    EmeraldGlass => (13., 9.,
        [0x006654, 0x196432, 0x855100, 0xb52a47, 0x5350aa, 0x112e29, 0x45635c, 0xedf7f3, 0xf6fcfa, 0xfcfffe, 0xd4eee5, 0xebfff7],
        [0x5de4bf, 0xa2e983, 0xffce79, 0xff97a7, 0xa7b6ff, 0xeafff8, 0xa3c6bc, 0x0e201d, 0x142d28, 0x1e3c35, 0x08221d, 0x102c25]),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(rgb: u32) -> f64 {
        let channel = |shift: u32| {
            let c = f64::from((rgb >> shift) & 255) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    #[test]
    fn all_palettes_have_readable_text_and_valid_tokens() {
        assert_eq!(PRESETS.len(), 12);
        for (index, preset) in PRESETS.into_iter().enumerate() {
            assert!(!PRESETS[..index].contains(&preset));
            for dark in [false, true] {
                let p = theme_palette(preset, dark);
                assert!((10. ..=14.).contains(&p.radius_card));
                assert!((6. ..=9.).contains(&p.radius_control));
                assert!(p.sidebar_tint <= 0xffffff && p.canvas_tint <= 0xffffff);
                assert!(p.subtle_rgba as u8 > 0 && (p.subtle_rgba as u8) < p.hover_rgba as u8);
                assert!(
                    p.border_rgba as u8 > 0 && (p.border_rgba as u8) < p.border_strong_rgba as u8
                );
                for fg in [
                    p.ink,
                    p.muted,
                    p.accent,
                    p.positive,
                    p.danger,
                    p.warning,
                    p.ai_accent,
                ] {
                    for bg in [p.canvas, p.surface, p.surface_elevated] {
                        assert!(fg <= 0xffffff && bg <= 0xffffff);
                        let (a, b) = (luminance(fg), luminance(bg));
                        let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                        assert!(
                            contrast >= 4.5,
                            "{preset:?} dark={dark} {fg:06X}/{bg:06X}: {contrast}"
                        );
                    }
                }
            }
        }
    }
}
