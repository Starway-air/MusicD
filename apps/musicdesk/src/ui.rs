//! Window chrome and settings primitives adapted from quiet-md (MIT).
//! See licenses/quiet-md-MIT.txt. Icons are Lucide (ISC), embedded in the exe.

use crate::{theme_color, theme_rgba};
use gpui::{prelude::*, *};
use std::borrow::Cow;

pub const HEADER_H: f32 = 48.;
pub const SIDEBAR_W: f32 = 240.;

macro_rules! embedded_icons {
    ($($name:literal),+ $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $((concat!("icons/", $name, ".svg"), include_bytes!(concat!("../assets/icons/", $name, ".svg")))),+
        ];
    };
}

embedded_icons!(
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
    "music-2",
    "folder",
    "check",
    "chevron-right",
    "key-round",
    "monitor",
    "sun",
    "moon",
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

pub fn icon_button(id: &'static str, name: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .size(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|style| style.bg(theme_rgba(0x0000000d, 0xffffff14)))
        .child(icon(name, 17., theme_color(0x5d6064, 0xb8babc)))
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
        .h(px(30.))
        .pl(px(6.))
        .pr(px(4.))
        .flex()
        .items_center()
        .rounded(px(9.))
        .text_size(px(13.))
        .line_height(px(20.))
        .cursor_pointer()
        .text_color(theme_color(0x55575b, 0xb8babc))
        .when(active, |d| {
            d.bg(theme_rgba(0x0000000e, 0xffffff14))
                .text_color(theme_color(0x25272b, 0xf1f2f3))
        })
        .hover(|style| style.bg(theme_rgba(0x0000000b, 0xffffff0d)))
        .child(
            div()
                .size(px(20.))
                .mr(px(9.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(name, 18., theme_color(0x66696e, 0xb8babc))),
        )
        .child(label)
}

pub fn group(title: Option<&'static str>, rows: Vec<AnyElement>) -> Div {
    let count = rows.len();
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(title.map(|title| {
            div()
                .px(px(4.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme_color(0x737477, 0x9c9fa0))
                .child(title)
        }))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(12.))
                .border_1()
                .border_color(theme_rgba(0x00000010, 0xffffff14))
                .bg(theme_color(0xffffff, 0x222326))
                .overflow_hidden()
                .children(rows.into_iter().enumerate().map(move |(i, row)| {
                    div()
                        .w_full()
                        .when(i + 1 < count, |d| {
                            d.border_b_1()
                                .border_color(theme_rgba(0x0000000b, 0xffffff0c))
                        })
                        .child(row)
                })),
        )
}

pub fn row(title: impl Into<SharedString>, desc: Option<String>, control: impl IntoElement) -> Div {
    div()
        .w_full()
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
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .child(title.into()),
                )
                .children(desc.map(|text| {
                    div()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(theme_color(0x85878c, 0x929599))
                        .child(text)
                })),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(control),
        )
}

pub fn switch(id: &'static str, on: bool) -> Stateful<Div> {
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
        .when(on, |d| d.bg(rgb(0x3a85f7)).justify_end())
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

pub fn button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(28.))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .cursor_pointer()
        .bg(theme_color(0xffffff, 0x303136))
        .border_1()
        .border_color(theme_rgba(0x00000018, 0xffffff18))
        .shadow_sm()
        .hover(|style| style.bg(theme_color(0xf6f6f7, 0x3a3b40)))
        .text_size(px(13.))
        .line_height(px(18.))
        .child(label)
}
