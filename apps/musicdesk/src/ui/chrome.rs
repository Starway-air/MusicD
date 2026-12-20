//! Window caption controls. Keep native hit testing separate from toolbar actions.
use super::{components::icon, template_tokens::*};
use gpui::{prelude::*, *};

const BUTTON_WIDTH: f32 = 46.;
pub const WINDOW_CONTROLS_INSET: f32 = 3. * BUTTON_WIDTH + 12.;
pub const MACOS_TRAFFIC_LIGHT_INSET: f32 = 82.;

// Rasterize each complete glyph once. Individual one-pixel div borders
// can lose opposite edges when the screen uses fractional scaling.
fn caption_button(id: &'static str, area: WindowControlArea, glyph: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .w(px(BUTTON_WIDTH))
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(cfg!(windows), |button| button.window_control_area(area))
        .when(!cfg!(windows), |button| {
            button.on_click(move |_, window, _| match area {
                WindowControlArea::Min => window.minimize_window(),
                WindowControlArea::Max => window.zoom_window(),
                WindowControlArea::Close => window.remove_window(),
                WindowControlArea::Drag => {}
            })
        })
        .when(area == WindowControlArea::Close, |d| {
            d.group("window-close-control")
        })
        .hover(move |style| {
            if area == WindowControlArea::Close {
                style.bg(rgb(0xe81123))
            } else {
                style.bg(theme_rgba(0x0000000f, 0xffffff12))
            }
        })
        .child(
            icon(glyph, 14., ink()).when(area == WindowControlArea::Close, |icon| {
                icon.group_hover("window-close-control", |s| s.text_color(rgb(0xffffff)))
            }),
        )
}

pub fn window_controls(window: &Window) -> Option<Div> {
    if cfg!(target_os = "macos") {
        return None;
    }
    Some(
        div()
            .occlude()
            .absolute()
            .top_0()
            .right_0()
            .h(px(HEADER_H))
            .flex()
            .items_center()
            .child(caption_button(
                "window-minimize",
                WindowControlArea::Min,
                "caption-minimize",
            ))
            .child(caption_button(
                "window-maximize",
                WindowControlArea::Max,
                if window.is_maximized() {
                    "caption-restore"
                } else {
                    "caption-maximize"
                },
            ))
            .child(caption_button(
                "window-close",
                WindowControlArea::Close,
                "x",
            )),
    )
}
