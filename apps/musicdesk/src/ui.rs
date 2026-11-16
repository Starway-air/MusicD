//! Window chrome and settings primitives adapted from quiet-md (MIT).
//! See licenses/quiet-md-MIT.txt. Icons are Lucide (ISC), embedded in the exe.

use crate::{theme_color, theme_rgba};
use gpui::{prelude::*, *};
use std::borrow::Cow;

pub const HEADER_H: f32 = 48.;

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
    /// Standard secondary control (buttons, inputs, segmented tracks).
    pub const CONTROL_H: f32 = 32.;
    /// Compact icon-only control.
    pub const CONTROL_H_SM: f32 = 28.;
    /// Primary call to action.
    pub const PRIMARY_H: f32 = 34.;
    /// Horizontal page gutter.
    pub const GUTTER: f32 = 24.;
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
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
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
    label: &'static str,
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
        .hover(|style| style.bg(tokens::subtle()))
        .active(|style| style.bg(tokens::inset()))
        .child(icon(name, 17., tokens::text_secondary()))
        .tooltip(move |_, cx| {
            cx.new(|_| gpui_component::tooltip::Tooltip::new(label))
                .into()
        })
}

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
                    .mx(px(12.))
                    .w(px(1.))
                    .h(px(18.))
                    .bg(theme_rgba(0x00000010, 0xffffff18)),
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
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(32.))
        .pl(px(8.))
        .pr(px(6.))
        .flex()
        .items_center()
        .rounded(px(metrics::RADIUS_CONTROL))
        .text_size(px(13.))
        .line_height(px(20.))
        .cursor_pointer()
        .text_color(if active {
            tokens::text()
        } else {
            tokens::text_secondary()
        })
        .when(active, |d| d.bg(tokens::inset()))
        .hover(|style| style.bg(tokens::subtle()))
        .child(
            div()
                .size(px(20.))
                .mr(px(10.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(
                    name,
                    17.,
                    if active {
                        tokens::text()
                    } else {
                        tokens::text_secondary()
                    },
                )),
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
        .p(px(2.))
        .rounded(px(10.))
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
                .text_color(tokens::text())
                .font_weight(FontWeight::MEDIUM)
                .shadow_sm()
        })
        .when(!active, |d| {
            d.text_color(tokens::text_secondary())
                .hover(|s| s.text_color(tokens::text()))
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
    div()
        .flex()
        .items_center()
        .gap(px(3.))
        .children((0..3).map(move |index| {
            div()
                .size(px(size))
                .rounded_full()
                .bg(tokens::accent())
                .with_animation(
                    ("loading-dot", index as usize),
                    Animation::new(std::time::Duration::from_millis(680 + index as u64 * 160))
                        .repeat(),
                    move |dot, delta| {
                        let wave = (delta * std::f32::consts::PI).sin();
                        dot.opacity(0.35 + 0.65 * wave)
                    },
                )
        }))
}
/// Fade-and-rise entrance used by every modal panel.
pub fn dialog_entrance<E>(id: impl Into<ElementId>, panel: E) -> AnimationElement<E>
where
    E: IntoElement + Styled + 'static,
{
    panel.with_animation(
        id,
        Animation::new(std::time::Duration::from_millis(150)).with_easing(ease_out_quint()),
        |panel, delta| {
            panel
                .relative()
                .top(px((1. - delta) * 8.))
                .opacity(0.35 + 0.65 * delta)
        },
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
        .h(px(30.))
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
        .hover(|style| style.bg(tokens::subtle()))
        .cursor_pointer()
        .child(icon("sliders-horizontal", 14., tokens::text_secondary()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .child(label.into()),
        )
        .child(icon(
            if open { "arrow-up" } else { "arrow-down" },
            13.,
            tokens::text_tertiary(),
        ))
}

/// Card wrapping a source checklist; the caller owns the open state so clicks
/// inside the list never close it.
pub fn source_filter_panel(rows: Vec<AnyElement>) -> Div {
    div()
        .w_full()
        .rounded(px(metrics::RADIUS_CARD))
        .border_1()
        .border_color(tokens::border_soft())
        .bg(tokens::raised())
        .shadow_sm()
        .p(px(10.))
        .child(div().flex().flex_wrap().gap(px(4.)).children(rows))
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
                .px(px(4.))
                .text_size(px(13.))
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
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .border_color(if checked {
                    tokens::accent()
                } else {
                    tokens::border()
                })
                .when(checked, |d| {
                    d.bg(tokens::accent()).child(icon("check", 14., white()))
                }),
        )
        .child(div().text_size(px(13.)).child(title.into()))
}
pub fn switch(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(32.))
        .h(px(19.))
        .p(px(2.))
        .rounded_full()
        .cursor_pointer()
        .flex()
        .items_center()
        .when(on, |d| d.bg(tokens::accent()).justify_end())
        .when(!on, |d| {
            d.bg(theme_rgba(0x00000029, 0xffffff32)).justify_start()
        })
        .child(
            div()
                .size(px(15.))
                .rounded_full()
                .bg(gpui::white())
                .shadow_sm(),
        )
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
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
    // 120ms fade in, hold, 300ms fade out.
    let (opacity, rise) = if elapsed < 0.12 {
        window.request_animation_frame();
        let progress = elapsed / 0.12;
        (progress, (1. - progress) * -4.)
    } else if elapsed > 2.7 {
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

pub fn icon_text_button(
    id: impl Into<ElementId>,
    name: &'static str,
    text: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded(px(6.))
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .hover(|s| s.bg(tokens::subtle()))
        .child(icon(name, 14., tokens::text_secondary()))
        .child(text.into())
}

pub fn segment(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded(px(6.))
        .flex_none()
        .cursor_pointer()
        .text_size(px(12.))
        .when(active, |d| d.bg(tokens::inset()))
        .hover(|s| s.bg(tokens::subtle()))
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
