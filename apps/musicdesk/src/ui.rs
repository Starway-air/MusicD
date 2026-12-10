//! Window chrome and settings primitives adapted from quiet-md (MIT).
//! See licenses/quiet-md-MIT.txt. Icons are Lucide (ISC), embedded in the exe.

use crate::{theme_color, theme_rgba};
use gpui::{prelude::*, *};
use gpui_component::{Selectable, StyledExt, popup_menu::PopupMenuExt, tooltip::Tooltip};
use std::borrow::Cow;

pub const HEADER_H: f32 = 48.;

static ANIMATIONS_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn animations_enabled() -> bool {
    ANIMATIONS_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_animations_enabled(enabled: bool) {
    ANIMATIONS_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// Semantic palette. Every surface in the app resolves through these so the
/// light and dark themes stay one design instead of a set of near-duplicate grays.
pub mod tokens {
    use super::{theme_color, theme_rgba};
    use gpui::Rgba;

    /// Page background behind cards.
    pub fn canvas() -> Rgba {
        theme_color(0xffffff, 0x1c1c1e)
    }
    /// Cards, dialogs and popovers.
    pub fn raised() -> Rgba {
        theme_color(0xffffff, 0x222326)
    }
    /// Hover fills, inputs and zebra rows.
    pub fn subtle() -> Rgba {
        theme_color(0xf5f6f8, 0x27282c)
    }
    /// Pressed/selected neutral fill.
    pub fn inset() -> Rgba {
        theme_color(0xeef0f2, 0x2e3034)
    }
    pub fn text() -> Rgba {
        theme_color(0x202124, 0xf2f3f4)
    }
    pub fn text_secondary() -> Rgba {
        theme_color(0x6b6e73, 0xa3a6aa)
    }
    pub fn text_tertiary() -> Rgba {
        theme_color(0x8d9096, 0x7f838a)
    }
    pub fn border() -> Rgba {
        theme_rgba(0x00000014, 0xffffff16)
    }
    pub fn border_soft() -> Rgba {
        theme_rgba(0x0000000d, 0xffffff10)
    }
    pub fn accent() -> Rgba {
        theme_color(0x3a85f7, 0x8ab4ff)
    }
    pub fn accent_fg() -> Rgba {
        theme_color(0xffffff, 0x15181e)
    }
    pub fn accent_soft() -> Rgba {
        theme_color(0xeaf1fd, 0x1e2a3c)
    }
    pub fn accent_line() -> Rgba {
        theme_color(0xcbdcf8, 0x2f4460)
    }
    pub fn danger() -> Rgba {
        theme_color(0xd85656, 0xf0736f)
    }
    pub fn success() -> Rgba {
        theme_color(0x2b9c73, 0x49c08c)
    }
}

/// Shared geometry so controls, cards and page chrome line up.
pub mod metrics {
    pub const RADIUS_CONTROL: f32 = 8.;
    pub const RADIUS_CARD: f32 = 12.;
    pub const RADIUS_DIALOG: f32 = 14.;
    /// Standard secondary control (buttons, inputs, dropdown triggers, segmented tracks).
    pub const CONTROL_H: f32 = 32.;
    /// Compact icon-only control and dense toolbar triggers.
    pub const CONTROL_H_SM: f32 = 28.;
    /// Primary call to action aligned with standard controls.
    pub const PRIMARY_H: f32 = 32.;
    /// Horizontal page gutter.
    pub const GUTTER: f32 = 24.;
    /// Trailing space reserved for overlaid scrollbars so controls stay clickable.
    pub const SCROLLBAR_GUTTER: f32 = 18.;
    /// Fixed footer/status bar height.
    pub const FOOTER_H: f32 = 40.;
}

macro_rules! embedded_icons {
    ($($name:literal),+ $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $((concat!("icons/", $name, ".svg"), include_bytes!(concat!("../assets/icons/", $name, ".svg")))),+
        ];
    };
}

embedded_icons!(
    "list-start",
    "list-end",
    "blocks",
    "scan-search",
    "audio-lines",
    "file-input",
    "file-output",
    "undo-2",
    "redo-2",
    "plus",
    "trash-2",
    "mic-vocal",
    "whole-word",
    "rewind",
    "fast-forward",
    "move-horizontal",
    "replace",
    "play",
    "pause",
    "skip-back",
    "skip-forward",
    "timer",
    "gauge",
    "minus",
    "maximize",
    "copy",
    "x",
    "panel-left-close",
    "panel-left-open",
    "home",
    "search",
    "download",
    "library",
    "settings",
    "sliders-horizontal",
    "palette",
    "plug",
    "tags",
    "info",
    "arrow-left",
    "arrow-up",
    "arrow-down",
    "music-2",
    "folder",
    "check",
    "chevron-right",
    "key-round",
    "monitor",
    "sun",
    "moon",
    "file-audio",
    "folder-open",
    "image",
    "layout-grid",
    "list",
    "list-checks",
    "refresh-cw",
    "ellipsis",
    "square-pen",
    "arrow-down-up",
    "arrow-down-a-z",
    "grip",
    "pencil",
    "settings-2",
    "save",
    "image-plus",
    "sparkles",
    "repeat",
    "repeat-1",
    "volume-2",
    "volume-1",
    "volume-x",
    "eye",
    "eye-off",
    "zap",
    "square",
    "chevron-down",
    "chevron-up",
    "crosshair",
    "file-text",
    "ban",
    "package",
    "package-plus",
    "unlink",
);

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon-128.png");

/// Cached embedded application icon for `img(ui::app_icon_image())`.
pub fn app_icon_image() -> std::sync::Arc<Image> {
    static ICON: std::sync::OnceLock<std::sync::Arc<Image>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON_PNG.to_vec()))
    })
    .clone()
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "app-icon.png" {
            return Ok(Some(Cow::Borrowed(APP_ICON_PNG)));
        }
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut items: Vec<SharedString> = ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect();
        if "app-icon.png".starts_with(path) {
            items.push(SharedString::from("app-icon.png"));
        }
        Ok(items)
    }
}

pub fn icon(name: &str, size: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

pub trait TitleBarExt: InteractiveElement + Sized {
    fn title_bar(self) -> Self {
        if cfg!(target_os = "windows") {
            return self.occlude().window_control_area(WindowControlArea::Drag);
        }
        self.on_mouse_down(MouseButton::Left, |event, window, _| {
            match event.click_count {
                1 => window.start_window_move(),
                2 => window.titlebar_double_click(),
                _ => {}
            }
        })
    }

    fn no_drag(self) -> Self {
        self.occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
}

impl<E: InteractiveElement> TitleBarExt for E {}

pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    icon_button_active(id, name, label, false)
}

/// Sidebar toggle button that shows the MusicDesk app icon at rest and morphs
/// into the panel-toggle glyph on hover.
pub fn app_icon_hover_button(
    id: impl Into<ElementId>,
    hover_glyph: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .group("app-icon-hover-btn")
        .no_drag()
        .relative()
        .size(px(metrics::CONTROL_H_SM))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(metrics::RADIUS_CONTROL))
        .cursor_pointer()
        .hover(|style| style.bg(tokens::subtle()))
        .active(|style| style.bg(tokens::inset()))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(1.0)
                .group_hover("app-icon-hover-btn", |s| s.opacity(0.0))
                .child(
                    img(app_icon_image())
                        .size(px(18.))
                        .rounded(px(4.))
                        .object_fit(ObjectFit::Contain),
                ),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.0)
                .group_hover("app-icon-hover-btn", |s| s.opacity(1.0))
                .child(icon(hover_glyph, 16., tokens::text_secondary())),
        )
        .tooltip(move |_, cx| {
            let text = label.clone();
            cx.new(|_| gpui_component::tooltip::Tooltip::new(text))
                .into()
        })
}

pub fn icon_button_active(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let fg = if active {
        tokens::accent()
    } else {
        tokens::text_secondary()
    };
    let bg = if active {
        tokens::accent_soft()
    } else {
        gpui::transparent_black().into()
    };
    div()
        .id(id)
        .no_drag()
        .size(px(metrics::CONTROL_H_SM))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(metrics::RADIUS_CONTROL))
        .border_1()
        .border_color(if active {
            tokens::accent_line()
        } else {
            gpui::transparent_black().into()
        })
        .bg(bg)
        .cursor_pointer()
        .hover(|style| {
            style.bg(if active {
                tokens::accent_soft()
            } else {
                tokens::subtle()
            })
        })
        .active(|style| style.bg(tokens::inset()))
        .child(icon(name, 16., fg))
        .tooltip(move |_, cx| {
            let text = label.clone();
            cx.new(|_| gpui_component::tooltip::Tooltip::new(text))
                .into()
        })
}

/// Primary accent-filled icon button (`28x28` default, `CONTROL_H_SM`), with clear disabled state.
pub fn icon_button_primary(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let fg = if enabled {
        tokens::accent_fg()
    } else {
        tokens::text_tertiary()
    };
    div()
        .id(id)
        .no_drag()
        .size(px(metrics::CONTROL_H_SM))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(metrics::RADIUS_CONTROL))
        .bg(if enabled {
            tokens::accent()
        } else {
            tokens::subtle()
        })
        .when(!enabled, |d| {
            d.border_1().border_color(tokens::border_soft())
        })
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.opacity(0.9)))
        .when(!enabled, |d| d.cursor_default())
        .child(icon(name, 16., fg))
        .tooltip(move |_, cx| {
            let text = label.clone();
            cx.new(|_| gpui_component::tooltip::Tooltip::new(text))
                .into()
        })
}

/// Restrained danger-tinted icon button (`28x28` default) for stop/disable/destructive triggers.
pub fn icon_button_danger(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .no_drag()
        .size(px(metrics::CONTROL_H_SM))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(metrics::RADIUS_CONTROL))
        .border_1()
        .border_color(tokens::border_soft())
        .bg(gpui::transparent_black())
        .cursor_pointer()
        .hover(|s| s.bg(tokens::subtle()).border_color(tokens::danger()))
        .active(|s| s.bg(tokens::inset()))
        .child(icon(name, 16., tokens::danger()))
        .tooltip(move |_, cx| {
            let text = label.clone();
            cx.new(|_| gpui_component::tooltip::Tooltip::new(text))
                .into()
        })
}

pub const WINDOW_CONTROLS_INSET: f32 = 158.;
pub const MACOS_TRAFFIC_LIGHT_INSET: f32 = 82.;

pub fn window_controls(window: &Window) -> Option<Div> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let button = |id: &'static str, area: WindowControlArea, name: &'static str| {
        div()
            .id(id)
            .size(px(28.))
            .mx(px(7.))
            .rounded(px(8.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .occlude()
            .when(cfg!(target_os = "windows"), |d| d.window_control_area(area))
            .when(cfg!(target_os = "linux"), |d| {
                d.no_drag().on_click(move |_, window, cx| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    WindowControlArea::Close => window.remove_window(),
                    WindowControlArea::Drag => {
                        let _ = cx;
                    }
                })
            })
            .hover(move |style| {
                if area == WindowControlArea::Close {
                    style.bg(theme_rgba(0xe5484d18, 0xe5484d40))
                } else {
                    style.bg(theme_rgba(0x0000000d, 0xffffff14))
                }
            })
            .child(icon(name, 17., theme_color(0x5d6064, 0xb8babc)))
    };
    Some(
        div()
            .absolute()
            .top_0()
            .right(px(7.))
            .h(px(HEADER_H))
            .flex()
            .items_center()
            .title_bar()
            .child(
                div()
                    .relative()
                    .mx(px(12.))
                    .w(px(1.))
                    .h(px(18.))
                    .bg(theme_rgba(0x00000010, 0xffffff18))
                    .children(layout_probe("window-controls-divider")),
            )
            .child(button("window-minimize", WindowControlArea::Min, "minus"))
            .child(button(
                "window-maximize",
                WindowControlArea::Max,
                if window.is_maximized() {
                    "copy"
                } else {
                    "maximize"
                },
            ))
            .child(button("window-close", WindowControlArea::Close, "x")),
    )
}

pub fn nav_item(
    id: impl Into<ElementId>,
    name: &'static str,
    label: &'static str,
    active: bool,
    glass: bool,
) -> Stateful<Div> {
    let fg = if active {
        if glass {
            theme_color(0x16181c, 0xf6f7f9)
        } else {
            tokens::text()
        }
    } else if glass {
        theme_color(0x3a3d45, 0xc7cbd4)
    } else {
        tokens::text_secondary()
    };
    div()
        .id(id)
        .h(px(32.))
        .pl(px(8.))
        .pr(px(6.))
        .flex()
        .items_center()
        .rounded(px(metrics::RADIUS_CONTROL))
        .border_1()
        .border_color(if glass && active {
            theme_rgba(0xffffffe0, 0xffffff24)
        } else {
            gpui::transparent_black().into()
        })
        .text_size(px(13.))
        .line_height(px(20.))
        .when(active, |d| d.font_weight(FontWeight::MEDIUM))
        .cursor_pointer()
        .text_color(fg)
        .when(active, |d| {
            d.bg(if glass {
                theme_rgba(0xffffffcc, 0xffffff20)
            } else {
                tokens::inset()
            })
        })
        .hover(move |style| {
            style.bg(if glass {
                if active {
                    theme_rgba(0xffffffd8, 0xffffff26)
                } else {
                    theme_rgba(0xffffff6c, 0xffffff12)
                }
            } else {
                tokens::subtle()
            })
        })
        .child(
            div()
                .size(px(20.))
                .mr(px(10.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(name, 17., fg)),
        )
        .child(label)
}

/// Toggle-styled icon button for toolbar filters and view switches.
pub fn toggle_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: &'static str,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .size(px(metrics::CONTROL_H_SM))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(metrics::RADIUS_CONTROL))
        .cursor_pointer()
        .when(active, |d| d.bg(tokens::accent_soft()))
        .hover(|style| style.bg(tokens::subtle()))
        .child(icon(
            name,
            17.,
            if active {
                tokens::accent()
            } else {
                tokens::text_secondary()
            },
        ))
        .tooltip(move |_, cx| {
            cx.new(|_| gpui_component::tooltip::Tooltip::new(label))
                .into()
        })
}

/// Neutral inset that groups related toggle buttons into one control.
pub fn control_track() -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(9.))
        .border_1()
        .border_color(tokens::border_soft())
        .bg(tokens::subtle())
}

/// Field shell for a text input that sits inside a form (not a settings card row).
pub fn field(child: impl IntoElement) -> Div {
    div()
        .min_w_0()
        .rounded(px(metrics::RADIUS_CONTROL))
        .border_1()
        .border_color(tokens::border_soft())
        .bg(tokens::subtle())
        .px(px(10.))
        .py(px(2.))
        .child(child)
}

/// One page intro: title, optional subtitle and right-aligned actions.
/// Every workspace page opens with this so the chrome lines up across pages.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: Option<String>,
    actions: Vec<AnyElement>,
) -> Div {
    page_header_parts(Vec::new(), title, subtitle, actions)
}

/// Same intro with optional leading controls (for example a back button).
pub fn page_header_parts(
    leading: Vec<AnyElement>,
    title: impl Into<SharedString>,
    subtitle: Option<String>,
    actions: Vec<AnyElement>,
) -> Div {
    div()
        .w_full()
        .flex_none()
        .px(px(metrics::GUTTER))
        .pt(px(20.))
        .pb(px(14.))
        .flex()
        .items_center()
        .gap(px(12.))
        .children(leading)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(27.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(title.into()),
                )
                .children(subtitle.map(|text| {
                    div()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(tokens::text_secondary())
                        .truncate()
                        .child(text)
                })),
        )
        .children(actions)
}

/// Text pill for segmented tracks (mode tabs, value pickers).
pub fn track_segment(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .text_size(px(12.))
        .line_height(px(16.))
        .when(active, |d| {
            d.bg(tokens::raised())
                .border_1()
                .border_color(tokens::border())
                .text_color(tokens::text())
                .font_weight(FontWeight::MEDIUM)
                .shadow_sm()
        })
        .when(!active, |d| {
            d.text_color(tokens::text_secondary()).hover(|s| {
                s.bg(theme_rgba(0x00000008, 0xffffff0d))
                    .text_color(tokens::text())
            })
        })
        .child(text.into())
}

/// Fixed page footer. Left status text, optional trailing controls.
pub fn status_bar(text: impl Into<SharedString>, right: Vec<AnyElement>) -> Div {
    div()
        .w_full()
        .flex_none()
        .h(px(metrics::FOOTER_H))
        .px(px(metrics::GUTTER))
        .flex()
        .items_center()
        .gap(px(12.))
        .border_t_1()
        .border_color(tokens::border_soft())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(tokens::text_secondary())
                .truncate()
                .child(text.into()),
        )
        .children(right)
}

/// Full-window scrim behind a modal. Owns the click blocker and the centering.
pub fn modal_scrim(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.))
        .bg(theme_rgba(0x0000004d, 0x000000aa))
}

/// Panel shell for every modal: raised surface, dialog radius and one shadow.
pub fn dialog_panel() -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .rounded(px(metrics::RADIUS_DIALOG))
        .border_1()
        .border_color(tokens::border())
        .bg(tokens::raised())
        .shadow_lg()
        .overflow_hidden()
}

/// Modal header: 15px title, optional one-line context, close control.
pub fn dialog_header(
    title: impl Into<SharedString>,
    subtitle: Option<String>,
    close: Option<AnyElement>,
) -> Div {
    div()
        .flex_none()
        .px(px(20.))
        .py(px(14.))
        .flex()
        .items_center()
        .gap(px(12.))
        .border_b_1()
        .border_color(tokens::border_soft())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(15.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(title.into()),
                )
                .children(subtitle.map(|text| {
                    div()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(tokens::text_secondary())
                        .truncate()
                        .child(text)
                })),
        )
        .children(close)
}

/// Modal footer: left status text, right-aligned actions.
pub fn dialog_footer(status: Option<String>, actions: Vec<AnyElement>) -> Div {
    div()
        .flex_none()
        .px(px(20.))
        .py(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_t_1()
        .border_color(tokens::border_soft())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(tokens::text_secondary())
                .truncate()
                .child(status.unwrap_or_default()),
        )
        .children(actions)
}

/// Three pulsing dots used where work is in flight and a spinner would rotate too fast.
pub fn loading_dots(size: f32) -> impl IntoElement {
    let animated = animations_enabled();
    div()
        .flex()
        .items_center()
        .gap(px(3.))
        .children((0..3).map(move |index| {
            let dot = div().size(px(size)).rounded_full().bg(tokens::accent());
            if !animated {
                return dot.opacity(0.7).into_any_element();
            }
            dot.with_animation(
                ("loading-dot", index as usize),
                Animation::new(std::time::Duration::from_millis(680 + index as u64 * 160)).repeat(),
                move |dot, delta| {
                    let wave = (delta * std::f32::consts::PI).sin();
                    dot.opacity(0.35 + 0.65 * wave)
                },
            )
            .into_any_element()
        }))
}
/// Fade-and-rise entrance used by every modal panel.
pub fn dialog_entrance<E>(id: impl Into<ElementId>, panel: E) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if !animations_enabled() {
        return panel.into_any_element();
    }
    panel
        .with_animation(
            id,
            Animation::new(std::time::Duration::from_millis(150)).with_easing(ease_out_quint()),
            |panel, delta| {
                panel
                    .relative()
                    .top(px((1. - delta) * 8.))
                    .opacity(0.35 + 0.65 * delta)
            },
        )
        .into_any_element()
}

/// Smooth horizontal slide + fade entrance for drawers/inspectors when animations are enabled.
pub fn slide_panel<E>(
    id: impl Into<ElementId>,
    from_right: bool,
    anim_seq: usize,
    panel: E,
) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if !animations_enabled() {
        return panel.into_any_element();
    }
    let offset = if from_right { 24. } else { -24. };
    let anim_id = ElementId::Name(format!("{:?}:{anim_seq}", id.into()).into());
    panel
        .relative()
        .with_animation(
            anim_id,
            Animation::new(std::time::Duration::from_millis(190)).with_easing(ease_out_quint()),
            move |el, delta| {
                let t = delta.clamp(0., 1.);
                el.opacity(0.35 + 0.65 * t).left(px(offset * (1. - t)))
            },
        )
        .into_any_element()
}

/// A capsule filled to `fraction` from the left, its edge a moving wave (the
/// update pill's download progress). Adapted from quiet.md (MIT).
pub fn wave_fill(fraction: f32, color: Hsla) -> impl IntoElement {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let t = START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f32();
    canvas(
        |bounds, _, _| bounds,
        move |_, b, window, _| {
            if animations_enabled() {
                window.request_animation_frame();
            }
            let f = fraction.clamp(0., 1.);
            if f <= 0. {
                return;
            }
            let (x, y) = (f32::from(b.left()), f32::from(b.top()));
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            let r = h / 2.;
            // The capsule's left and right walls at height v (0 = top).
            let wall = |v: f32| (r * r - (v - r).powi(2)).max(0.).sqrt();
            // A 2pt swell, one crest per pill height, drifting downwards; flat when full.
            let amp = if f >= 1. || !animations_enabled() {
                0.
            } else {
                2.
            };
            let edge = |v: f32| {
                (x + f * w + amp * (std::f32::consts::TAU * v / h - t * 5.).sin())
                    .clamp(x + r - wall(v), x + w - r + wall(v))
            };
            const N: usize = 24;
            let mut path = PathBuilder::fill();
            path.move_to(point(px(edge(0.)), px(y)));
            for i in 1..=N {
                let v = h * i as f32 / N as f32;
                path.line_to(point(px(edge(v)), px(y + v)));
            }
            for i in (0..=N).rev() {
                let v = h * i as f32 / N as f32;
                path.line_to(point(px(x + r - wall(v)), px(y + v)));
            }
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Soft fade + small vertical lift for expandable panels and cards.
pub fn fade_panel<E>(id: impl Into<ElementId>, anim_seq: usize, panel: E) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if !animations_enabled() {
        return panel.into_any_element();
    }
    let anim_id = ElementId::Name(format!("{:?}:{anim_seq}", id.into()).into());
    panel
        .relative()
        .with_animation(
            anim_id,
            Animation::new(std::time::Duration::from_millis(150)).with_easing(ease_out_quint()),
            move |el, delta| {
                let t = delta.clamp(0., 1.);
                el.opacity(0.35 + 0.65 * t).top(px(8. * (1. - t)))
            },
        )
        .into_any_element()
}

/// Full-size flex wrapper with `fade_panel` entrance for `AnyElement` subviews.
pub fn fade_box(id: impl Into<ElementId>, anim_seq: usize, child: impl IntoElement) -> AnyElement {
    fade_panel(
        id,
        anim_seq,
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(child),
    )
}

/// Standard list viewport: relative shell, smooth-scroll motion, optional pinned
/// overlay (sticky headers) and the overlay scrollbar. Keeps every page's list
/// assembly identical instead of copying the same four children per list.
pub fn list_viewport(
    motion: &crate::smooth_scroll::Smooth,
    bar: &gpui_component::scroll::ScrollbarState,
    handle: &gpui::UniformListScrollHandle,
    probe: Option<&'static str>,
    overlay: Option<AnyElement>,
    list: AnyElement,
) -> Div {
    div()
        .relative()
        .size_full()
        .children(probe.and_then(layout_probe))
        .child(list)
        .children(overlay)
        .child(motion.region(crate::smooth_scroll::Target::Uniform(handle.clone())))
        .child(crate::smooth_scroll::vertical_bar(bar, handle))
}

/// Compact trigger for the inline source checklists.
pub fn source_filter_trigger(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    open: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(164.))
        .h(px(metrics::CONTROL_H))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(metrics::RADIUS_CONTROL))
        .border_1()
        .border_color(if open {
            tokens::accent_line()
        } else {
            tokens::border()
        })
        .bg(if open {
            tokens::accent_soft()
        } else {
            tokens::raised()
        })
        .hover(|style| {
            style
                .bg(if open {
                    tokens::accent_soft()
                } else {
                    tokens::subtle()
                })
                .border_color(tokens::accent_line())
        })
        .active(|style| style.bg(tokens::inset()))
        .cursor_pointer()
        .child(icon(
            "sliders-horizontal",
            14.,
            if open {
                tokens::accent()
            } else {
                tokens::text_secondary()
            },
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if open {
                    tokens::accent()
                } else {
                    tokens::text()
                })
                .child(label.into()),
        )
        .child(chevron_indicator(
            open,
            12.,
            if open {
                tokens::accent()
            } else {
                tokens::text_tertiary()
            },
        ))
}

/// Crisp vector chevron indicator (points downward when closed, upward when open).
pub fn chevron_indicator(up: bool, size_px: f32, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let dx = size_px * 0.27;
            let dy = size_px * 0.14;
            let (y_edge, y_tip) = if up {
                (cy + dy, cy - dy)
            } else {
                (cy - dy, cy + dy)
            };
            let mut builder = gpui::PathBuilder::stroke(px(1.5));
            builder.move_to(point(px(cx - dx), px(y_edge)));
            builder.line_to(point(px(cx), px(y_tip)));
            builder.line_to(point(px(cx + dx), px(y_edge)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(size_px))
    .flex_none()
}

/// Unified dropdown / popup-menu trigger matching `ui::tokens` and `ui::metrics`.
#[derive(IntoElement)]
pub struct SelectButton {
    id: ElementId,
    label: Option<SharedString>,
    leading_icon: Option<&'static str>,
    tooltip_text: Option<&'static str>,
    compact: bool,
    icon_only: bool,
    selected: bool,
    style: StyleRefinement,
    interactivity: Interactivity,
}

impl SelectButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        let id = id.into();
        let mut interactivity = Interactivity::default();
        interactivity.element_id = Some(id.clone());
        Self {
            id,
            label: Some(label.into()),
            leading_icon: None,
            tooltip_text: None,
            compact: false,
            icon_only: false,
            selected: false,
            style: StyleRefinement::default(),
            interactivity,
        }
    }

    pub fn icon_only(id: impl Into<ElementId>, glyph: &'static str, tooltip: &'static str) -> Self {
        let id = id.into();
        let mut interactivity = Interactivity::default();
        interactivity.element_id = Some(id.clone());
        Self {
            id,
            label: None,
            leading_icon: Some(glyph),
            tooltip_text: Some(tooltip),
            compact: true,
            icon_only: true,
            selected: false,
            style: StyleRefinement::default(),
            interactivity,
        }
    }

    #[allow(dead_code)]
    pub fn leading_icon(mut self, glyph: &'static str) -> Self {
        self.leading_icon = Some(glyph);
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn tooltip(mut self, tooltip: &'static str) -> Self {
        self.tooltip_text = Some(tooltip);
        self
    }
}

impl Styled for SelectButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for SelectButton {
    fn interactivity(&mut self) -> &mut Interactivity {
        &mut self.interactivity
    }
}

impl Selectable for SelectButton {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl PopupMenuExt for SelectButton {}

impl RenderOnce for SelectButton {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        if self.icon_only {
            let fg = if self.selected {
                tokens::accent()
            } else {
                tokens::text_secondary()
            };
            let mut btn = div()
                .id(self.id)
                .no_drag()
                .size(px(metrics::CONTROL_H_SM))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(metrics::RADIUS_CONTROL))
                .cursor_pointer()
                .when(self.selected, |d| {
                    d.bg(tokens::accent_soft())
                        .border_1()
                        .border_color(tokens::accent_line())
                })
                .hover(|s| {
                    s.bg(if self.selected {
                        tokens::accent_soft()
                    } else {
                        tokens::subtle()
                    })
                })
                .active(|s| s.bg(tokens::inset()))
                .children(self.leading_icon.map(|glyph| icon(glyph, 16., fg)));
            if let Some(tip) = self.tooltip_text {
                btn = btn.tooltip(move |_, cx| cx.new(|_| Tooltip::new(tip)).into());
            }
            return btn.refine_style(&self.style);
        }

        let height = if self.compact {
            metrics::CONTROL_H_SM
        } else {
            metrics::CONTROL_H
        };
        let fg = if self.selected {
            tokens::accent()
        } else {
            tokens::text()
        };
        let icon_fg = if self.selected {
            tokens::accent()
        } else {
            tokens::text_secondary()
        };
        let mut btn = div()
            .id(self.id)
            .no_drag()
            .flex_none()
            .h(px(height))
            .px(px(if self.compact { 9. } else { 10. }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .rounded(px(metrics::RADIUS_CONTROL))
            .border_1()
            .border_color(if self.selected {
                tokens::accent_line()
            } else {
                tokens::border()
            })
            .bg(if self.selected {
                tokens::accent_soft()
            } else {
                tokens::raised()
            })
            .cursor_pointer()
            .hover(|s| {
                s.bg(if self.selected {
                    tokens::accent_soft()
                } else {
                    tokens::subtle()
                })
                .border_color(tokens::accent_line())
            })
            .active(|s| s.bg(tokens::inset()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(self.leading_icon.map(|glyph| icon(glyph, 14., icon_fg)))
                    .children(self.label.map(|text| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(if self.compact { 12. } else { 13. }))
                            .line_height(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .truncate()
                            .child(text)
                    })),
            )
            .child(chevron_indicator(
                self.selected,
                12.,
                if self.selected {
                    tokens::accent()
                } else {
                    tokens::text_tertiary()
                },
            ));
        if let Some(tip) = self.tooltip_text {
            btn = btn.tooltip(move |_, cx| cx.new(|_| Tooltip::new(tip)).into());
        }
        btn.refine_style(&self.style)
    }
}

/// Tracks previous UI mode values across frames to bump animation sequences strictly on transition.
#[derive(Default)]
pub struct TransitionState {
    initialized: bool,
    page: u8,
    pub page_seq: usize,
    wb_page: u8,
    pub wb_page_seq: usize,
    editors: (bool, bool),
    pub editor_seq: usize,
    lyric_mode: u8,
    pub lyric_mode_seq: usize,
    settings_page: u8,
    pub settings_seq: usize,
    action_tab: Option<u8>,
    pub action_tab_seq: usize,
    lib_view: (bool, bool),
    pub lib_view_seq: usize,
    search_filter: bool,
    match_filter: bool,
    lib_menu: bool,
    action_menu: bool,
    pub popover_seq: usize,
}

impl TransitionState {
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        page: u8,
        wb_page: u8,
        editors: (bool, bool),
        lyric_mode: u8,
        settings_page: u8,
        action_tab: Option<u8>,
        lib_view: (bool, bool),
        search_filter: bool,
        match_filter: bool,
        lib_menu: bool,
        action_menu: bool,
    ) {
        if !self.initialized {
            self.initialized = true;
            self.page = page;
            self.wb_page = wb_page;
            self.editors = editors;
            self.lyric_mode = lyric_mode;
            self.settings_page = settings_page;
            self.action_tab = action_tab;
            self.lib_view = lib_view;
            self.search_filter = search_filter;
            self.match_filter = match_filter;
            self.lib_menu = lib_menu;
            self.action_menu = action_menu;
            return;
        }
        if self.page != page {
            self.page = page;
            self.page_seq = self.page_seq.wrapping_add(1);
        }
        if self.wb_page != wb_page {
            self.wb_page = wb_page;
            self.wb_page_seq = self.wb_page_seq.wrapping_add(1);
        }
        if self.editors != editors {
            self.editors = editors;
            self.editor_seq = self.editor_seq.wrapping_add(1);
        }
        if self.lyric_mode != lyric_mode {
            self.lyric_mode = lyric_mode;
            self.lyric_mode_seq = self.lyric_mode_seq.wrapping_add(1);
        }
        if self.settings_page != settings_page {
            self.settings_page = settings_page;
            self.settings_seq = self.settings_seq.wrapping_add(1);
        }
        if self.action_tab != action_tab {
            self.action_tab = action_tab;
            self.action_tab_seq = self.action_tab_seq.wrapping_add(1);
        }
        if self.lib_view != lib_view {
            self.lib_view = lib_view;
            self.lib_view_seq = self.lib_view_seq.wrapping_add(1);
        }
        if (!self.search_filter && search_filter)
            || (!self.match_filter && match_filter)
            || (!self.lib_menu && lib_menu)
            || (!self.action_menu && action_menu)
        {
            self.popover_seq = self.popover_seq.wrapping_add(1);
        }
        self.search_filter = search_filter;
        self.match_filter = match_filter;
        self.lib_menu = lib_menu;
        self.action_menu = action_menu;
    }
}

pub fn filter_popover(corner: Corner, panel: AnyElement) -> Div {
    let mut anchor = div().absolute().size_0().top(relative(1.));
    anchor = match corner {
        Corner::TopRight | Corner::BottomRight => anchor.right_0(),
        Corner::TopLeft | Corner::BottomLeft => anchor.left_0(),
    };
    anchor.child(
        deferred(
            anchored()
                .anchor(corner)
                .offset(point(px(0.), px(4.)))
                .snap_to_window_with_margin(px(12.))
                .child(panel),
        )
        .with_priority(3),
    )
}

/// Downward-pointing caret triangle to visually tether floating popovers above bottom bar controls.
pub fn popover_down_caret() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let top = f32::from(bounds.origin.y);
            let half = 6.0_f32;
            let h = 6.0_f32;
            let mut fill = gpui::PathBuilder::fill();
            fill.move_to(point(px(cx - half), px(top)));
            fill.line_to(point(px(cx + half), px(top)));
            fill.line_to(point(px(cx), px(top + h)));
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, tokens::raised());
            }
            let mut stroke = gpui::PathBuilder::stroke(px(1.));
            stroke.move_to(point(px(cx - half), px(top)));
            stroke.line_to(point(px(cx), px(top + h)));
            stroke.line_to(point(px(cx + half), px(top)));
            if let Ok(path) = stroke.build() {
                window.paint_path(path, tokens::border());
            }
        },
    )
    .w(px(14.))
    .h(px(7.))
    .flex_none()
}

pub fn horizontal_wheel_delta(event: &ScrollWheelEvent) -> Option<Pixels> {
    let delta = event.delta.pixel_delta(px(28.));
    if event.modifiers.shift {
        Some(if delta.x.is_zero() { delta.y } else { delta.x })
    } else if delta.x.abs() > delta.y.abs() {
        Some(delta.x)
    } else {
        None
    }
}

/// Computes ping-pong horizontal scroll offset in pixels for overflowing text.
pub fn marquee_offset(overflow: f32, elapsed_secs: f32) -> f32 {
    if overflow <= 1.0 {
        return 0.;
    }
    const SPEED_PX_PER_SEC: f32 = 22.0;
    const PAUSE_SECS: f32 = 1.0;
    let travel = (overflow / SPEED_PX_PER_SEC).max(0.8);
    let cycle = (PAUSE_SECS + travel) * 2.0;
    let t = elapsed_secs.max(0.).rem_euclid(cycle);
    if t < PAUSE_SECS {
        0.
    } else if t < PAUSE_SECS + travel {
        overflow * ((t - PAUSE_SECS) / travel)
    } else if t < PAUSE_SECS * 2.0 + travel {
        overflow
    } else {
        overflow * (1.0 - (t - (PAUSE_SECS * 2.0 + travel)) / travel)
    }
}

fn marquee_hash(id: &ElementId, text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    text.hash(&mut h);
    h.finish()
}

#[derive(Default)]
struct OverflowCache {
    widths: std::collections::HashMap<u64, (f32, f32)>,
    hovered: Option<(u64, std::time::Instant)>,
}

thread_local! {
    static OVERFLOW_CACHE: std::cell::RefCell<OverflowCache> =
        std::cell::RefCell::new(OverflowCache::default());
}

fn overflow_metrics(key: u64) -> (f32, f32, Option<f32>) {
    OVERFLOW_CACHE.with(|cell| {
        let state = cell.borrow();
        let (outer, inner) = state.widths.get(&key).copied().unwrap_or((0., 0.));
        let hovered_secs = state
            .hovered
            .filter(|(id, _)| *id == key)
            .map(|(_, started)| started.elapsed().as_secs_f32());
        (outer, inner, hovered_secs)
    })
}

fn record_overflow_width(key: u64, outer: Option<f32>, inner: Option<f32>) {
    OVERFLOW_CACHE.with(|cell| {
        let mut state = cell.borrow_mut();
        if state.widths.len() > 512 {
            state.widths.clear();
        }
        let entry = state.widths.entry(key).or_insert((0., 0.));
        if let Some(w) = outer {
            entry.0 = w;
        }
        if let Some(w) = inner {
            entry.1 = w;
        }
    });
}

fn set_hovered_marquee(key: u64, hovered: bool) {
    OVERFLOW_CACHE.with(|cell| {
        let mut state = cell.borrow_mut();
        if hovered {
            if state.hovered.is_none_or(|(id, _)| id != key) {
                state.hovered = Some((key, std::time::Instant::now()));
            }
        } else if state.hovered.is_some_and(|(id, _)| id == key) {
            state.hovered = None;
        }
    });
}

/// Space-aware single-line text: truncates cleanly at rest, glides horizontally
/// on hover (or when `always_scroll_secs` is `Some` for active playback), and
/// optionally surfaces the full string in a tooltip when truncated.
pub fn overflow_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    font_size: f32,
    weight: FontWeight,
    color: Rgba,
    always_scroll_secs: Option<f32>,
    show_tooltip: bool,
) -> Stateful<Div> {
    let id: ElementId = id.into();
    let text: SharedString = text.into();
    let key = marquee_hash(&id, &text);
    let (outer_w, inner_w, hovered_secs) = overflow_metrics(key);
    let overflow = if outer_w > 4. && inner_w > outer_w + 2. {
        inner_w - outer_w
    } else {
        0.
    };
    let animated = animations_enabled();
    let active_elapsed = if animated && overflow > 1. {
        hovered_secs.or(always_scroll_secs)
    } else {
        None
    };
    let offset = active_elapsed
        .map(|secs| marquee_offset(overflow, secs))
        .unwrap_or(0.);
    let line_h = (font_size + 5.).round();
    let mut row = div()
        .id(id)
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .relative()
        .text_size(px(font_size))
        .line_height(px(line_h))
        .font_weight(weight)
        .text_color(color)
        .on_hover(move |hovered, window, _| {
            set_hovered_marquee(key, *hovered);
            if *hovered && animations_enabled() {
                window.refresh();
            }
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    record_overflow_width(key, Some(f32::from(bounds.size.width)), None);
                },
                move |_, _, window, _| {
                    if animations_enabled() && active_elapsed.is_some() && overflow > 1. {
                        window.request_animation_frame();
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .child(
                    div()
                        .when(active_elapsed.is_none(), |d| {
                            d.min_w_0().max_w_full().truncate()
                        })
                        .when(active_elapsed.is_some(), |d| {
                            d.flex_none().whitespace_nowrap().ml(px(-offset))
                        })
                        .child(text.clone()),
                ),
        )
        // Hidden zero-height full-width probe so `inner_w` reflects actual unwrapped text width.
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h(px(0.))
                .opacity(0.)
                .whitespace_nowrap()
                .text_size(px(font_size))
                .font_weight(weight)
                .child(text.clone())
                .child(
                    canvas(
                        move |bounds, _, _| {
                            record_overflow_width(key, None, Some(f32::from(bounds.size.width)));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
        );
    if show_tooltip && overflow > 1. {
        let tip = text.clone();
        row = row.tooltip(move |_, cx| cx.new(|_| Tooltip::new(tip.clone())).into());
    }
    row
}

pub struct SourceFilterSection {
    pub title: String,
    pub subtitle: Option<String>,
    pub header_action: Option<AnyElement>,
    pub rows: Vec<AnyElement>,
}

/// Structured floating source filter card with fixed header, select-all control,
/// and grouped plugin/built-in sections inside the scroll body.
pub fn grouped_source_filter_panel(
    id: &'static str,
    summary: String,
    all_checked: bool,
    on_toggle_all: AnyElement,
    sections: Vec<SourceFilterSection>,
) -> Div {
    let empty_sections = sections.is_empty();
    div()
        .w_full()
        .rounded(px(metrics::RADIUS_CARD))
        .border_1()
        .border_color(tokens::border())
        .bg(tokens::raised())
        .shadow_lg()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_none()
                .px(px(12.))
                .py(px(9.))
                .border_b_1()
                .border_color(tokens::border_soft())
                .bg(tokens::subtle())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens::text())
                                .child("来源筛选"),
                        )
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(if all_checked {
                                    tokens::accent_soft()
                                } else {
                                    tokens::inset()
                                })
                                .text_size(px(11.))
                                .text_color(if all_checked {
                                    tokens::accent()
                                } else {
                                    tokens::text_secondary()
                                })
                                .child(summary),
                        ),
                )
                .child(on_toggle_all),
        )
        .child(
            div()
                .id(id)
                .max_h(px(330.))
                .overflow_y_scroll()
                .p(px(10.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .when(empty_sections, |d| {
                    d.child(
                        div()
                            .py(px(12.))
                            .text_center()
                            .text_size(px(12.))
                            .text_color(tokens::text_tertiary())
                            .child("暂无已启用的来源"),
                    )
                })
                .children(sections.into_iter().enumerate().map(|(si, section)| {
                    div()
                        .id(("filter-section", si))
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .px(px(4.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens::text_secondary())
                                        .child(section.title),
                                )
                                .when_some(section.subtitle, |d, sub| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .text_size(px(11.))
                                            .text_color(tokens::text_tertiary())
                                            .child(sub),
                                    )
                                })
                                .children(section.header_action),
                        )
                        .child(
                            div()
                                .w_full()
                                .p(px(6.))
                                .rounded(px(metrics::RADIUS_CONTROL))
                                .bg(tokens::subtle())
                                .border_1()
                                .border_color(tokens::border_soft())
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .children(section.rows),
                        )
                })),
        )
}

/// Radio-style pill for single-choice ("多选一") controls and wrap-able option groups.
pub fn choice_chip(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let title: SharedString = title.into();
    div()
        .id(id)
        .flex_none()
        .min_h(px(28.))
        .px(px(10.))
        .py(px(4.))
        .rounded(px(8.))
        .border_1()
        .border_color(if selected {
            tokens::accent_line()
        } else {
            tokens::border()
        })
        .bg(if selected {
            tokens::accent_soft()
        } else {
            tokens::subtle()
        })
        .hover(|s| {
            s.bg(if selected {
                tokens::accent_soft()
            } else {
                tokens::inset()
            })
            .border_color(if selected {
                tokens::accent_line()
            } else {
                theme_rgba(0x00000028, 0xffffff2e)
            })
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .size(px(14.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(if selected {
                    tokens::accent()
                } else {
                    theme_rgba(0x00000038, 0xffffff40)
                })
                .bg(if selected {
                    tokens::accent()
                } else {
                    tokens::canvas()
                })
                .flex()
                .items_center()
                .justify_center()
                .when(selected, |d| {
                    d.child(div().size(px(5.)).rounded_full().bg(tokens::accent_fg()))
                }),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .font_weight(if selected {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if selected {
                    tokens::accent()
                } else {
                    tokens::text()
                })
                .child(title),
        )
}

/// Compact pill-style checkbox item for multi-choice ("多选多") and grouped source filters.
pub fn filter_chip(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    let title: SharedString = title.into();
    div()
        .id(id)
        .flex_none()
        .min_h(px(28.))
        .px(px(10.))
        .py(px(4.))
        .rounded(px(8.))
        .border_1()
        .border_color(if checked {
            tokens::accent_line()
        } else {
            tokens::border()
        })
        .bg(if checked {
            tokens::accent_soft()
        } else {
            tokens::subtle()
        })
        .hover(|s| {
            s.bg(if checked {
                tokens::accent_soft()
            } else {
                tokens::inset()
            })
            .border_color(if checked {
                tokens::accent_line()
            } else {
                theme_rgba(0x00000028, 0xffffff2e)
            })
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .size(px(14.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .border_color(if checked {
                    tokens::accent()
                } else {
                    theme_rgba(0x00000038, 0xffffff40)
                })
                .bg(if checked {
                    tokens::accent()
                } else {
                    tokens::canvas()
                })
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |d| {
                    d.child(icon("check", 10.5, tokens::accent_fg()))
                }),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .font_weight(if checked {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if checked {
                    tokens::accent()
                } else {
                    tokens::text()
                })
                .child(title),
        )
}

/// Crisp bordered check-toggle button ("勾选开启") unifying boolean toggles across forms and modals.
pub fn check_toggle(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    let title: SharedString = title.into();
    let checkbox = div()
        .size(px(15.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .border_color(if checked {
            tokens::accent()
        } else {
            theme_rgba(0x00000038, 0xffffff40)
        })
        .bg(if checked {
            tokens::accent()
        } else {
            tokens::canvas()
        })
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |d| {
            d.child(icon("check", 11., tokens::accent_fg()))
        });
    if title.is_empty() {
        return div()
            .id(id)
            .flex_none()
            .size(px(metrics::CONTROL_H_SM))
            .rounded(px(metrics::RADIUS_CONTROL))
            .border_1()
            .border_color(if checked {
                tokens::accent_line()
            } else {
                tokens::border()
            })
            .bg(if checked {
                tokens::accent_soft()
            } else {
                tokens::subtle()
            })
            .hover(|s| {
                s.bg(if checked {
                    tokens::accent_soft()
                } else {
                    tokens::inset()
                })
                .border_color(if checked {
                    tokens::accent_line()
                } else {
                    theme_rgba(0x00000028, 0xffffff2e)
                })
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .child(checkbox);
    }
    div()
        .id(id)
        .flex_none()
        .min_h(px(30.))
        .px(px(10.))
        .py(px(4.))
        .rounded(px(metrics::RADIUS_CONTROL))
        .border_1()
        .border_color(if checked {
            tokens::accent_line()
        } else {
            tokens::border()
        })
        .bg(if checked {
            tokens::accent_soft()
        } else {
            tokens::subtle()
        })
        .hover(|s| {
            s.bg(if checked {
                tokens::accent_soft()
            } else {
                tokens::inset()
            })
            .border_color(if checked {
                tokens::accent_line()
            } else {
                theme_rgba(0x00000028, 0xffffff2e)
            })
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(checkbox)
        .child(
            div()
                .text_size(px(12.5))
                .line_height(px(18.))
                .font_weight(if checked {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if checked {
                    tokens::accent()
                } else {
                    tokens::text()
                })
                .child(title),
        )
}
/// Empty-state block: restrained glyph in a soft disc, one line, one hint.
pub fn empty_state(glyph: &'static str, title: &'static str, desc: &'static str) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .p(px(24.))
        .child(
            div()
                .size(px(56.))
                .flex_none()
                .rounded_full()
                .bg(tokens::subtle())
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, 24., tokens::text_tertiary())),
        )
        .child(
            div()
                .mt(px(8.))
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(tokens::text_secondary())
                .text_center()
                .child(desc),
        )
}

pub fn group(title: Option<&'static str>, rows: Vec<AnyElement>) -> Div {
    let count = rows.len();
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(title.map(|title| {
            div()
                .w_full()
                .px(px(4.))
                .text_size(px(13.))
                .line_height(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens::text_secondary())
                .child(title)
        }))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .rounded(px(metrics::RADIUS_CARD))
                .border_1()
                .border_color(tokens::border_soft())
                .bg(tokens::raised())
                .overflow_hidden()
                .children(rows.into_iter().enumerate().map(move |(i, row)| {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .when(i + 1 < count, |d| {
                            d.border_b_1().border_color(tokens::border_soft())
                        })
                        .child(row)
                })),
        )
}

pub fn row(title: impl Into<SharedString>, desc: Option<String>, control: impl IntoElement) -> Div {
    let title: SharedString = title.into();
    let probe = format!("settings-control:{title}");
    div()
        .w_full()
        .min_w_0()
        .min_h(px(54.))
        .px(px(16.))
        .py(px(12.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(20.))
        .child(
            div()
                .flex_1()
                .flex_basis(px(0.))
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(13.)).line_height(px(20.)).child(title))
                .children(desc.map(|text| {
                    div()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(tokens::text_secondary())
                        .child(text)
                })),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.))
                .relative()
                .children(layout_probe(probe))
                .child(control),
        )
}

pub fn checkbox(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .min_h(px(30.))
        .px(px(6.))
        .py(px(2.))
        .rounded(px(6.))
        .hover(|s| s.bg(tokens::subtle()))
        .flex()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .child(
            div()
                .size(px(15.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .border_color(if checked {
                    tokens::accent()
                } else {
                    theme_rgba(0x00000038, 0xffffff40)
                })
                .bg(if checked {
                    tokens::accent()
                } else {
                    tokens::canvas()
                })
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |d| {
                    d.child(icon("check", 11., tokens::accent_fg()))
                }),
        )
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(if checked {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if checked {
                    tokens::text()
                } else {
                    tokens::text_secondary()
                })
                .child(title.into()),
        )
}
pub fn switch(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .flex()
        .items_center()
        .when(on, |d| {
            d.bg(tokens::accent())
                .border_color(tokens::accent())
                .justify_end()
        })
        .when(!on, |d| {
            d.bg(theme_rgba(0x0000001e, 0xffffff24))
                .border_color(theme_rgba(0x00000026, 0xffffff32))
                .hover(|s| s.bg(theme_rgba(0x0000002a, 0xffffff32)))
                .justify_start()
        })
        .child(
            div()
                .size(px(14.))
                .rounded_full()
                .bg(gpui::white())
                .shadow_sm(),
        )
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .flex_none()
        .h(px(metrics::CONTROL_H))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(px(metrics::RADIUS_CONTROL))
        .cursor_pointer()
        .bg(tokens::raised())
        .border_1()
        .border_color(tokens::border())
        .hover(|style| style.bg(tokens::subtle()))
        .active(|style| style.bg(tokens::inset()))
        .text_size(px(13.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens::text())
        .child(label.into())
}

/// Consistent restrained primary action, with a stable hit target and leading glyph.
pub fn primary_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    primary_button_state(id, name, label, true)
}

pub fn primary_button_state(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .flex_none()
        .h(px(metrics::PRIMARY_H))
        .px(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .rounded(px(metrics::RADIUS_CONTROL))
        .when(enabled, |d| d.cursor_pointer())
        .when(!enabled, |d| d.cursor_default())
        .bg(if enabled {
            tokens::accent()
        } else {
            tokens::subtle()
        })
        .text_color(if enabled {
            theme_color(0xffffff, 0x1a1b1e)
        } else {
            tokens::text_tertiary()
        })
        .when(enabled, |d| d.hover(|s| s.opacity(0.9)))
        .text_size(px(13.))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .child(icon(
            name,
            16.,
            if enabled {
                theme_color(0xffffff, 0x1a1b1e)
            } else {
                tokens::text_tertiary()
            },
        ))
        .child(label.into())
}

/// quiet-md's MIT toast geometry: centered card, status circle and short tail fade.
pub fn toast(
    message: SharedString,
    error: bool,
    started: std::time::Instant,
    window: &mut Window,
) -> Option<AnyElement> {
    let elapsed = started.elapsed().as_secs_f32();
    if elapsed >= 3. {
        return None;
    }
    let animated = animations_enabled();
    // 120ms fade in, hold, 300ms fade out when animations are enabled.
    let (opacity, rise) = if animated && elapsed < 0.12 {
        window.request_animation_frame();
        let progress = elapsed / 0.12;
        (progress, (1. - progress) * -4.)
    } else if animated && elapsed > 2.7 {
        window.request_animation_frame();
        ((3. - elapsed) / 0.3, 0.)
    } else {
        (1., 0.)
    };
    let card = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .max_w(window.viewport_size().width - px(48.))
        .px(px(14.))
        .py(px(10.))
        .mt(px(rise))
        .rounded(px(metrics::RADIUS_CARD))
        .bg(tokens::raised())
        .border_1()
        .border_color(tokens::border())
        .shadow_md()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(tokens::text())
        .child(
            div()
                .size(px(16.))
                .flex_none()
                .rounded_full()
                .bg(if error {
                    tokens::danger()
                } else {
                    tokens::success()
                })
                .flex()
                .items_center()
                .justify_center()
                .child(icon(if error { "x" } else { "check" }, 10., white())),
        )
        .child(div().min_w_0().child(message));
    Some(
        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Window)
                .position(point(px(0.), px(32.)))
                .child(
                    div()
                        .w(window.viewport_size().width)
                        .flex()
                        .justify_center()
                        .opacity(opacity)
                        .child(card),
                ),
        )
        .with_priority(20)
        .into_any_element(),
    )
}

/// Optional debug-only layout evidence. Never enabled for a normal user session.
pub fn layout_probe(name: impl Into<String>) -> Option<AnyElement> {
    #[cfg(debug_assertions)]
    {
        let directory = std::env::var_os("MUSICDESK_TEST_DATA_DIR")?;
        let name = name.into();
        let path = std::path::PathBuf::from(directory).join("layout-bounds.json");
        Some(canvas(move |bounds,_,_| {
            static RECORDS:std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeMap<String,serde_json::Value>>>=std::sync::OnceLock::new();
            let Ok(mut records)=RECORDS.get_or_init(Default::default).lock() else {return};
            records.insert(name.clone(),serde_json::json!({"x":f32::from(bounds.origin.x),"y":f32::from(bounds.origin.y),"width":f32::from(bounds.size.width),"height":f32::from(bounds.size.height)}));
            if let Ok(bytes)=serde_json::to_vec(&*records) {let _=std::fs::write(&path,bytes);}
        },|_,_,_,_|{}).absolute().size_full().top_0().left_0().into_any_element())
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = name;
        None
    }
}

#[allow(dead_code)]
pub fn icon_text_button(
    id: impl Into<ElementId>,
    name: &'static str,
    text: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(metrics::CONTROL_H_SM))
        .px(px(10.))
        .rounded(px(metrics::RADIUS_CONTROL))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(tokens::text_secondary())
        .cursor_pointer()
        .hover(|s| s.bg(tokens::subtle()).text_color(tokens::text()))
        .active(|s| s.bg(tokens::inset()))
        .child(icon(name, 14., tokens::text_secondary()))
        .child(text.into())
}

/// Navigation rows own their entire hit area; the chevron is decorative.
pub fn navigation_row(
    id: &'static str,
    title: impl Into<SharedString>,
    desc: Option<String>,
) -> Stateful<Div> {
    row(
        title,
        desc,
        icon("chevron-right", 17., theme_color(0x85878c, 0x929599)),
    )
    .id(id)
    .cursor_pointer()
    .hover(|d| d.bg(theme_rgba(0x00000006, 0xffffff08)))
}

/// Auto-growing wrapped `InputState` (`min_rows..=max_rows`).
///
/// In `gpui-component 0.3.1`, `SingleLine` inputs keep `scroll_size.width = 0`
/// and clamp `offset.x` to 0, preventing horizontal scrolling past box width.
/// Using `AutoGrow` ensures long text wraps visibly across rows and scrolls cleanly.
pub fn wrapped_input(
    window: &mut Window,
    cx: &mut App,
    min_rows: usize,
    max_rows: usize,
    placeholder: impl Into<SharedString>,
) -> Entity<gpui_component::input::InputState> {
    let placeholder: SharedString = placeholder.into();
    let min_rows = min_rows.max(1);
    let max_rows = max_rows.max(min_rows);
    cx.new(|cx| {
        gpui_component::input::InputState::new(window, cx)
            .auto_grow(min_rows, max_rows)
            .placeholder(placeholder)
    })
}

/// Removes CR/LF line breaks inserted by paste or Enter for logically single-line fields.
pub fn normalize_wrapped_single_line(
    entity: &Entity<gpui_component::input::InputState>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let current = entity.read(cx).value().to_string();
    if !current.contains(['\r', '\n']) {
        return false;
    }
    let cleaned = current.replace("\r\n", " ").replace(['\r', '\n'], " ");
    entity.update(cx, |state, cx| {
        state.set_value(cleaned, window, cx);
    });
    true
}

/// Generic drag payload for any reorderable list in the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderDragItem {
    pub scope: &'static str,
    pub key: String,
}

/// Floating drag preview chip for reorderable rows.
pub struct OrderDragPreview(pub SharedString);

impl Render for OrderDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(metrics::RADIUS_CONTROL))
            .bg(tokens::raised())
            .border_1()
            .border_color(tokens::accent_line())
            .shadow_md()
            .opacity(0.96)
            .child(icon("grip", 14., tokens::accent()))
            .child(
                div()
                    .max_w(px(240.))
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .child(self.0.clone()),
            )
    }
}

/// Reusable selection-and-reorder action bar: Select All/Clear, Move Up/Down, Pin to Top ("置顶").
#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn reorder_toolbar(
    id_prefix: &'static str,
    total_count: usize,
    selected_count: usize,
    can_move_up: bool,
    can_move_down: bool,
    can_pin_top: bool,
    on_toggle_select_all: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_move_up: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_move_down: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_pin_top: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let all_selected = total_count > 0 && selected_count >= total_count;
    let status_text = if selected_count > 0 {
        format!("已选 {selected_count} / {total_count} 项 · 可拖动排序或批量操作")
    } else {
        format!("共 {total_count} 项 · 单击选择 / Ctrl 增减 / Shift 连选 · 拖拽行可排序")
    };
    div()
        .w_full()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(metrics::RADIUS_CARD))
        .bg(tokens::subtle())
        .border_1()
        .border_color(tokens::border_soft())
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w(px(180.))
                .text_size(px(12.))
                .text_color(if selected_count > 0 {
                    tokens::accent()
                } else {
                    tokens::text_secondary()
                })
                .child(status_text),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(
                    icon_button_active(
                        ElementId::Name(format!("{id_prefix}-select-all").into()),
                        "list-checks",
                        if all_selected {
                            "取消全选"
                        } else {
                            "全选全部"
                        },
                        all_selected,
                    )
                    .when(total_count == 0, |d| d.opacity(0.35).cursor_default())
                    .when(total_count > 0, |d| d.on_click(on_toggle_select_all)),
                )
                .child(
                    icon_button(
                        ElementId::Name(format!("{id_prefix}-move-up").into()),
                        "arrow-up",
                        "上移选中项",
                    )
                    .when(!can_move_up, |d| d.opacity(0.35).cursor_default())
                    .when(can_move_up, |d| d.on_click(on_move_up)),
                )
                .child(
                    icon_button(
                        ElementId::Name(format!("{id_prefix}-move-down").into()),
                        "arrow-down",
                        "下移选中项",
                    )
                    .when(!can_move_down, |d| d.opacity(0.35).cursor_default())
                    .when(can_move_down, |d| d.on_click(on_move_down)),
                )
                .child(
                    icon_button_primary(
                        ElementId::Name(format!("{id_prefix}-pin-top").into()),
                        "list-start",
                        if selected_count > 1 {
                            format!("置顶选中的 {selected_count} 项")
                        } else {
                            "置顶选中项".into()
                        },
                        can_pin_top,
                    )
                    .when(can_pin_top, |d| d.on_click(on_pin_top)),
                ),
        )
}

/// Tail drop zone for dragging any item to the end of a sortable list.
pub fn reorder_tail_drop_zone(
    id: impl Into<ElementId>,
    on_drop: impl Fn(&OrderDragItem, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .h(px(28.))
        .rounded(px(metrics::RADIUS_CONTROL))
        .border_1()
        .border_color(gpui::transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .text_color(tokens::text_tertiary())
        .drag_over::<OrderDragItem>(|d, _, _, _| {
            d.border_color(tokens::accent()).bg(tokens::accent_soft())
        })
        .on_drop(on_drop)
        .child("拖到此处移至末尾")
}

/// Collapsible header button for "高级配置" sections across forms and settings.
pub fn advanced_toggle_row(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    summary: impl Into<SharedString>,
    customized_count: usize,
    has_error: bool,
    expanded: bool,
) -> Stateful<Div> {
    let title: SharedString = title.into();
    let summary: SharedString = summary.into();
    div()
        .id(id)
        .w_full()
        .px(px(12.))
        .py(px(9.))
        .cursor_pointer()
        .hover(|s| s.bg(tokens::subtle()))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .child(icon(
                    if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    14.,
                    tokens::text_secondary(),
                ))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens::text())
                        .child(title),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(has_error, |d| {
                    d.child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(99.))
                            .bg(theme_rgba(0xd856561a, 0xf0736f24))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::danger())
                            .child("待检查"),
                    )
                })
                .when(!has_error && customized_count > 0, |d| {
                    d.child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(99.))
                            .bg(tokens::accent_soft())
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::accent())
                            .child(format!("已自定义 {customized_count} 项")),
                    )
                })
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(tokens::text_tertiary())
                        .child(summary),
                ),
        )
}

/// Framed container wrapping an `advanced_toggle_row` and optional expanded body.
pub fn advanced_section(header: impl IntoElement, expanded: bool, body: Vec<AnyElement>) -> Div {
    div()
        .w_full()
        .rounded(px(metrics::RADIUS_CARD))
        .border_1()
        .border_color(tokens::border_soft())
        .bg(tokens::raised())
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header)
        .when(expanded, |d| {
            d.child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(tokens::border_soft())
                    .px(px(12.))
                    .py(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(body),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::{TransitionState, marquee_offset};

    #[test]
    fn marquee_offset_pauses_scrolls_and_returns_smoothly() {
        assert_eq!(marquee_offset(0., 1.5), 0.);
        assert_eq!(marquee_offset(80., 0.5), 0.);
        let mid = marquee_offset(80., 2.5);
        assert!(mid > 0. && mid < 80.);
        assert_eq!(marquee_offset(80., 5.0), 80.);
        let returning = marquee_offset(80., 7.0);
        assert!(returning > 0. && returning < 80.);
    }

    #[test]
    fn transition_state_only_advances_when_selected_view_changes() {
        let mut t = TransitionState::default();
        t.sync(
            0,
            0,
            (false, false),
            0,
            0,
            None,
            (true, false),
            false,
            false,
            false,
            false,
        );
        assert_eq!(t.page_seq, 0);
        t.sync(
            0,
            0,
            (false, false),
            0,
            0,
            None,
            (true, false),
            false,
            false,
            false,
            false,
        );
        assert_eq!(t.page_seq, 0);
        t.sync(
            3,
            1,
            (true, false),
            2,
            4,
            Some(1),
            (false, false),
            true,
            false,
            false,
            false,
        );
        assert_eq!(t.page_seq, 1);
        assert_eq!(t.wb_page_seq, 1);
        assert_eq!(t.editor_seq, 1);
        assert_eq!(t.lyric_mode_seq, 1);
        assert_eq!(t.settings_seq, 1);
        assert_eq!(t.action_tab_seq, 1);
        assert_eq!(t.lib_view_seq, 1);
        assert_eq!(t.popover_seq, 1);
    }
}
