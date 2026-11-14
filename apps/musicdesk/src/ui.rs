//! Window chrome and settings primitives adapted from quiet-md (MIT).
//! See licenses/quiet-md-MIT.txt. Icons are Lucide (ISC), embedded in the exe.

use crate::{theme_color, theme_rgba};
use gpui::{prelude::*, *};
use std::borrow::Cow;

pub const HEADER_H: f32 = 48.;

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
        .min_w_0()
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
                .min_w_0()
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
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .when(i + 1 < count, |d| {
                            d.border_b_1()
                                .border_color(theme_rgba(0x0000000b, 0xffffff0c))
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
                    rgb(0x3a85f7)
                } else {
                    theme_color(0xb7bbc2, 0x666970)
                })
                .when(checked, |d| {
                    d.bg(rgb(0x3a85f7)).child(icon("check", 14., white()))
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

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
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
        .h(px(36.))
        .px(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .rounded(px(9.))
        .when(enabled, |d| d.cursor_pointer())
        .when(!enabled, |d| d.cursor_default())
        .bg(if enabled {
            theme_color(0x303238, 0xe1e3e8)
        } else {
            theme_color(0xe7e8eb, 0x35373c)
        })
        .text_color(if enabled {
            theme_color(0xffffff, 0x25272b)
        } else {
            theme_color(0x979ba3, 0x737780)
        })
        .when(enabled, |d| {
            d.hover(|s| s.bg(theme_color(0x45474e, 0xf4f5f7)))
        })
        .text_size(px(13.))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .child(icon(
            name,
            16.,
            if enabled {
                theme_color(0xffffff, 0x25272b)
            } else {
                theme_color(0x979ba3, 0x737780)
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
    let opacity = if elapsed > 2.7 {
        window.request_animation_frame();
        (3. - elapsed) / 0.3
    } else {
        1.
    };
    let card = div()
        .flex()
        .items_center()
        .gap_2()
        .max_w(window.viewport_size().width - px(48.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(12.))
        .bg(theme_color(0xffffff, 0x27282c))
        .border_1()
        .border_color(theme_rgba(0x00000014, 0xffffff1c))
        .shadow_md()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(theme_color(0x25272b, 0xf1f2f3))
        .child(
            div()
                .size(px(16.))
                .flex_none()
                .rounded_full()
                .bg(if error { rgb(0xd85656) } else { rgb(0x2b9c73) })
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
        .hover(|s| s.bg(crate::theme_rgba(0x0000000c, 0xffffff10)))
        .child(icon(name, 14., crate::theme_color(0x55575b, 0xb8babc)))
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
        .when(active, |d| d.bg(crate::theme_rgba(0x00000012, 0xffffff18)))
        .hover(|s| s.bg(crate::theme_rgba(0x0000000c, 0xffffff10)))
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
