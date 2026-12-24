#![allow(dead_code)]
use super::themes::{PRESETS, ThemePalette, theme_palette};
use crate::{backdrop::GlassScope, settings::ThemePreset};
use gpui::{Background, Hsla, Pixels, linear_color_stop, linear_gradient, px, rgb, rgba};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
pub const HEADER_H: f32 = 48.;
static PRESET: AtomicU8 = AtomicU8::new(0);

pub fn set_theme_preset(preset: ThemePreset) {
    PRESET.store(
        PRESETS.iter().position(|p| *p == preset).unwrap_or(0) as u8,
        Ordering::Relaxed,
    );
}
pub fn theme_preset() -> ThemePreset {
    PRESETS[PRESET.load(Ordering::Relaxed) as usize]
}
fn current() -> &'static ThemePalette {
    theme_palette(theme_preset(), is_dark())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Glass {
    scope: GlassScope,
    sidebar: u8,
    canvas: u8,
}
impl Glass {
    const fn pack(self) -> u32 {
        let scope = match self.scope {
            GlassScope::FullWindow => 0,
            GlassScope::SidebarOnly => 1,
            GlassScope::Off => 2,
        };
        scope | (self.sidebar as u32) << 8 | (self.canvas as u32) << 16
    }
    fn unpack(bits: u32) -> Self {
        Self {
            scope: match bits & 255 {
                0 => GlassScope::FullWindow,
                1 => GlassScope::SidebarOnly,
                _ => GlassScope::Off,
            },
            sidebar: ((bits >> 8) as u8).min(100),
            canvas: ((bits >> 16) as u8).min(100),
        }
    }
    fn stops(self) -> [f32; 2] {
        let a = f32::from(self.sidebar) / 100.;
        let delta = 0.04_f32.min(a).min(1. - a);
        [a + delta, a - delta]
    }
    // Fold a light base into the existing root gradient. The canvas inherits it
    // from the root, so neither cards nor child controls need another backdrop.
    fn sidebar_stop(p: &ThemePalette, dark: bool, opacity: f32) -> Hsla {
        let tint = rgb(p.sidebar_tint);
        if dark {
            return Hsla::from(tint).opacity(opacity);
        }
        const LIGHT_BASE: f32 = 0.58;
        let alpha = LIGHT_BASE + (1. - LIGHT_BASE) * opacity;
        tint.blend(rgba(0xffffffaa)).alpha(alpha).into()
    }
    fn background(self, p: &ThemePalette, dark: bool) -> Hsla {
        if self.scope == GlassScope::FullWindow {
            let tint = rgb(p.canvas_tint);
            let tint = if dark {
                tint
            } else {
                tint.blend(rgba(0xffffff80))
            };
            tint.alpha(f32::from(self.canvas) / 100.).into()
        } else {
            rgb(p.canvas).into()
        }
    }
}
static GLASS: AtomicU32 = AtomicU32::new(
    Glass {
        scope: GlassScope::FullWindow,
        sidebar: 28,
        canvas: 64,
    }
    .pack(),
);
fn glass() -> Glass {
    Glass::unpack(GLASS.load(Ordering::Relaxed))
}
pub fn set_glass_config(scope: GlassScope, sidebar_opacity: u8, canvas_opacity: u8) {
    GLASS.store(
        Glass {
            scope,
            sidebar: sidebar_opacity,
            canvas: canvas_opacity,
        }
        .pack(),
        Ordering::Relaxed,
    );
}
pub fn glass_scope() -> GlassScope {
    glass().scope
}
pub fn sidebar_opacity() -> u8 {
    glass().sidebar
}
pub fn canvas_opacity() -> u8 {
    glass().canvas
}
pub fn sidebar_glass_bg() -> Background {
    let g = glass();
    let dark = is_dark();
    let p = theme_palette(theme_preset(), dark);
    if g.scope == GlassScope::Off {
        return rgb(p.sidebar_tint).into();
    }
    let [top, bottom] = g.stops();
    linear_gradient(
        180.,
        linear_color_stop(Glass::sidebar_stop(p, dark, top), 0.),
        linear_color_stop(Glass::sidebar_stop(p, dark, bottom), 1.),
    )
}
pub fn canvas_glass_bg() -> Hsla {
    let dark = is_dark();
    glass().background(theme_palette(theme_preset(), dark), dark)
}
/// Keep native component inputs, menus and selections on the application palette.
pub fn apply_component_theme(cx: &mut gpui::App) {
    let theme = gpui_component::Theme::global_mut(cx);
    theme.scrollbar_mode = gpui_component::scroll::ScrollbarMode::Always;
    let colors = &mut theme.colors;
    // The root sits underneath both independently tinted surfaces.
    colors.background = gpui::transparent_black();
    colors.foreground = ink();
    colors.muted_foreground = muted();
    colors.border = line();
    colors.input = border_strong();
    colors.ring = accent();
    colors.primary = accent();
    colors.primary_foreground = accent_fg();
    colors.accent = accent_soft();
    colors.accent_foreground = ink();
    colors.selection = accent().opacity(0.28);
    colors.popover = elevated_glass_bg();
    colors.popover_foreground = ink();
    colors.list_hover = control_hover_bg();
    colors.list_active = accent_soft();
    colors.list_active_border = accent_line();
}

// Compatibility names used by the existing MusicDesk pages. They resolve
// through the template palette and glass configuration instead of fixed grays.
pub fn raised() -> Hsla {
    surface_elevated()
}

pub fn subtle() -> Hsla {
    surface_subtle()
}

pub fn inset() -> Hsla {
    surface_hover()
}

pub fn text() -> Hsla {
    ink()
}

pub fn text_secondary() -> Hsla {
    muted()
}

pub fn text_tertiary() -> Hsla {
    muted().opacity(if is_dark() { 0.72 } else { 0.82 })
}

pub fn border() -> Hsla {
    line()
}

pub fn border_soft() -> Hsla {
    line().opacity(0.72)
}

pub fn accent_fg() -> Hsla {
    theme_color(0xffffff, 0x15181e)
}

pub fn accent_soft() -> Hsla {
    accent().opacity(if is_dark() { 0.18 } else { 0.10 })
}

pub fn accent_line() -> Hsla {
    accent().opacity(0.42)
}

pub fn success() -> Hsla {
    positive()
}
#[derive(Clone, Copy)]
enum Material {
    Card,
    Border,
    Control,
    Hover,
    Elevated,
}

impl Material {
    fn resolve(self, scope: GlassScope, dark: bool, p: &ThemePalette) -> Hsla {
        if scope != GlassScope::FullWindow {
            return match self {
                Self::Card => rgb(p.surface).into(),
                Self::Border => rgba(p.border_rgba).into(),
                Self::Control => rgb(p.surface_elevated).into(),
                Self::Hover => Hsla::from(rgb(p.surface_elevated)).blend(rgba(p.hover_rgba).into()),
                Self::Elevated => rgb(p.surface_elevated).into(),
            };
        }
        match (self, dark) {
            (Self::Card, false) => rgba(0xffffff58).into(),
            (Self::Card, true) => rgba(0xffffff18).into(),
            (Self::Border, false) => rgba(0x0f172a24).into(),
            (Self::Border, true) => rgba(0xffffff2c).into(),
            (Self::Control, false) => rgba(0xffffff1a).into(),
            (Self::Control, true) => rgba(0xffffff16).into(),
            (Self::Hover, false) => rgba(0x3272d41c).into(),
            (Self::Hover, true) => rgba(0x99bbff25).into(),
            (Self::Elevated, false) => rgba(0xf9fbfff7).into(),
            (Self::Elevated, true) => Hsla::from(rgb(p.surface_elevated)).opacity(0.96),
        }
    }
    fn color(self) -> Hsla {
        let dark = is_dark();
        self.resolve(glass_scope(), dark, theme_palette(theme_preset(), dark))
    }
}
pub fn card_bg() -> Hsla {
    Material::Card.color()
}
pub fn glass_border() -> Hsla {
    Material::Border.color()
}
pub fn control_bg() -> Hsla {
    Material::Control.color()
}
pub fn control_hover_bg() -> Hsla {
    Material::Hover.color()
}
pub fn elevated_glass_bg() -> Hsla {
    Material::Elevated.color()
}
pub fn drawer_glass_bg() -> Hsla {
    let p = current();
    if glass_scope() == GlassScope::FullWindow {
        Hsla::from(rgb(p.canvas)).opacity(if is_dark() { 0.94 } else { 0.92 })
    } else {
        rgb(p.canvas).into()
    }
}

/// Keep the modal legible over text, but let it inherit the selected canvas tint.
pub fn dialog_bg() -> Background {
    let glass = glass();
    let surface = surface_elevated();
    if glass.scope != GlassScope::FullWindow {
        return surface.into();
    }
    let tint = surface.blend(accent().opacity(if is_dark() { 0.055 } else { 0.045 }));
    // Keep text legible over dense lists while retaining a slight glass tint.
    let alpha = 0.95 + f32::from(glass.canvas) * 0.0003;
    linear_gradient(
        150.,
        linear_color_stop(tint.opacity(alpha), 0.),
        linear_color_stop(surface.opacity(alpha + 0.02), 1.),
    )
}

pub fn scrim_bg() -> Hsla {
    Hsla::from(rgb(0x081020)).opacity(if is_dark() { 0.42 } else { 0.28 })
}

pub fn radius_card() -> Pixels {
    px(current().radius_card)
}
pub fn radius_control() -> Pixels {
    px(current().radius_control)
}
pub fn accent() -> Hsla {
    rgb(current().accent).into()
}
pub fn positive() -> Hsla {
    rgb(current().positive).into()
}
pub fn danger() -> Hsla {
    rgb(current().danger).into()
}
pub fn muted() -> Hsla {
    rgb(current().muted).into()
}
pub fn line() -> Hsla {
    rgba(current().border_rgba).into()
}
pub fn ink() -> Hsla {
    rgb(current().ink).into()
}
pub fn warning() -> Hsla {
    rgb(current().warning).into()
}
pub fn surface() -> Hsla {
    rgb(current().surface).into()
}
pub fn surface_elevated() -> Hsla {
    rgb(current().surface_elevated).into()
}
pub fn surface_subtle() -> Hsla {
    rgba(current().subtle_rgba).into()
}
pub fn border_strong() -> Hsla {
    rgba(current().border_strong_rgba).into()
}
pub fn canvas() -> Hsla {
    rgb(current().canvas).into()
}
pub fn surface_hover() -> Hsla {
    if glass_scope() == GlassScope::FullWindow {
        theme_rgba(0x3272d413, 0x99bbff1f)
    } else {
        rgba(current().hover_rgba).into()
    }
}
pub fn ai_accent() -> Hsla {
    rgb(current().ai_accent).into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Positive,
    Warning,
    Danger,
    Ai,
}

impl Tone {
    pub fn fg(self) -> Hsla {
        match self {
            Self::Neutral => ink(),
            Self::Accent => accent(),
            Self::Positive => positive(),
            Self::Warning => warning(),
            Self::Danger => danger(),
            Self::Ai => ai_accent(),
        }
    }

    pub fn bg(self) -> Hsla {
        if self == Self::Neutral {
            surface_subtle()
        } else {
            self.fg().opacity(if is_dark() { 0.13 } else { 0.08 })
        }
    }

    pub fn border(self) -> Hsla {
        if self == Self::Neutral {
            line()
        } else {
            self.fg().opacity(0.24)
        }
    }
}

static ANIMATIONS_ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_animations_enabled(enabled: bool) {
    ANIMATIONS_ENABLED.store(
        enabled && crate::backdrop::system_animations_enabled(),
        Ordering::Relaxed,
    );
}

pub fn animations_enabled() -> bool {
    ANIMATIONS_ENABLED.load(Ordering::Relaxed)
}

pub fn is_dark() -> bool {
    crate::DARK_MODE.load(Ordering::Relaxed)
}

pub fn theme_color(light: u32, dark: u32) -> Hsla {
    rgb(if is_dark() { dark } else { light }).into()
}

pub fn theme_rgba(light: u32, dark: u32) -> Hsla {
    rgba(if is_dark() { dark } else { light }).into()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum MotionSpeed {
    Snappy,
    #[default]
    Normal,
    Gentle,
}
static SPEED: AtomicU8 = AtomicU8::new(MotionSpeed::Normal as u8);
pub fn set_motion_speed(speed: MotionSpeed) {
    SPEED.store(speed as u8, Ordering::Relaxed);
}
pub fn motion_speed() -> MotionSpeed {
    match SPEED.load(Ordering::Relaxed) {
        0 => MotionSpeed::Snappy,
        2 => MotionSpeed::Gentle,
        _ => MotionSpeed::Normal,
    }
}
impl MotionSpeed {
    fn scale(self, ms: u64) -> u64 {
        let factor = match self {
            Self::Snappy => 75,
            Self::Normal => 100,
            Self::Gentle => 135,
        };
        ((ms as u128 * factor + 50) / 100).min(u64::MAX as u128) as u64
    }
}
pub fn scale_duration(ms: u64) -> u64 {
    motion_speed().scale(ms)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glass_percentages_are_bounded_and_independent() {
        for scope in [
            GlassScope::FullWindow,
            GlassScope::SidebarOnly,
            GlassScope::Off,
        ] {
            for sidebar in 0..=u8::MAX {
                let canvas = u8::MAX - sidebar;
                let g = Glass::unpack(
                    Glass {
                        scope,
                        sidebar,
                        canvas,
                    }
                    .pack(),
                );
                assert_eq!(
                    g,
                    Glass {
                        scope,
                        sidebar: sidebar.min(100),
                        canvas: canvas.min(100)
                    }
                );
                let [top, bottom] = g.stops();
                assert!((0. ..=1.).contains(&bottom) && (bottom..=1.).contains(&top));
                assert!(((top + bottom) / 2. - f32::from(g.sidebar) / 100.).abs() < 1e-6);
                for dark in [false, true] {
                    let bg = g.background(theme_palette(ThemePreset::QuietFrost, dark), dark);
                    assert_eq!(
                        bg.a,
                        if scope == GlassScope::FullWindow {
                            f32::from(g.canvas) / 100.
                        } else {
                            1.
                        }
                    );
                }
            }
        }
    }
    #[test]
    fn light_glass_keeps_a_bright_base_and_responds_to_the_backdrop() {
        let g = Glass {
            scope: GlassScope::FullWindow,
            sidebar: 8,
            canvas: 20,
        };
        for preset in PRESETS {
            let light = theme_palette(preset, false);
            let dark = theme_palette(preset, true);
            let canvas = gpui::Rgba::from(g.background(light, false));
            let mut previous = 0.;
            for percent in 8..=90 {
                let a = percent as f32 / 100.;
                let stop = Glass::sidebar_stop(light, false, a);
                assert!(stop.a > previous && stop.a < 1.);
                previous = stop.a;
                assert_eq!(Glass::sidebar_stop(dark, true, a).a, a);
            }
            for a in g.stops() {
                let tint = gpui::Rgba::from(Glass::sidebar_stop(light, false, a));
                let gray = rgb(0x929292).blend(tint);
                let main = gray.blend(canvas);
                assert!(gray.r.min(gray.g).min(gray.b) > 0.77, "{preset:?}");
                assert!(main.r.min(main.g).min(main.b) > 0.80, "{preset:?}");
                let over_black = rgb(0).blend(tint).blend(canvas);
                let over_white = rgb(0xffffff).blend(tint).blend(canvas);
                assert!(over_white.r - over_black.r > 0.24);
            }
        }
    }
    #[test]
    fn glass_materials_follow_scope_and_theme() {
        use Material::*;
        for dark in [false, true] {
            let p = theme_palette(PRESETS[0], dark);
            let full = |m: Material| m.resolve(GlassScope::FullWindow, dark, p);
            assert_eq!(
                full(Border),
                Hsla::from(rgba(if dark { 0xffffff2c } else { 0x0f172a24 }))
            );
            assert_eq!(
                full(Control),
                Hsla::from(rgba(if dark { 0xffffff16 } else { 0xffffff1a }))
            );
            assert_eq!(
                full(Hover),
                Hsla::from(rgba(if dark { 0x99bbff25 } else { 0x3272d41c }))
            );
            assert_eq!(full(Card).a, if dark { 24. / 255. } else { 88. / 255. });
            assert_eq!(full(Elevated).a, if dark { 0.96 } else { 247. / 255. });
            // Overlapping controls must leave at least half the canvas visible at rest.
            assert!((1. - full(Card).a) * (1. - full(Control).a) > 0.5);
            assert!(full(Hover).a < 0.16 && full(Hover).s > 0.3);
            for scope in [GlassScope::Off, GlassScope::SidebarOnly] {
                assert_eq!(Card.resolve(scope, dark, p), Hsla::from(rgb(p.surface)));
                for m in [Control, Hover, Elevated] {
                    assert_eq!(m.resolve(scope, dark, p).a, 1.);
                }
            }
        }
    }
    #[test]
    fn motion_speed_scaling() {
        assert_eq!(MotionSpeed::Snappy.scale(100), 75);
        assert_eq!(MotionSpeed::default().scale(100), 100);
        assert_eq!(MotionSpeed::Gentle.scale(100), 135);
        assert_eq!(MotionSpeed::Gentle.scale(0), 0);
        assert_eq!(MotionSpeed::Gentle.scale(u64::MAX), u64::MAX);
    }
}
