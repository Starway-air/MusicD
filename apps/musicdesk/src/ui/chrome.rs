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
            .children(super::layout_probe("window-controls"))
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

#[cfg(all(test, windows))]
#[::core::prelude::v1::test]
#[ignore = "opens an isolated GPUI window and exercises the native caption button"]
fn live_gpui_maximize_button_uses_work_area() {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{cell::Cell, rc::Rc, time::Duration};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    };

    struct TestFrame;
    impl Render for TestFrame {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .size_full()
                .children(window_controls(window))
        }
    }
    fn bounds(h: HWND) -> [i32; 4] {
        let mut r = RECT::default();
        let mut point = POINT::default();
        // Compare the visible client area, excluding the native resize frame.
        unsafe {
            assert_ne!(GetClientRect(h, &mut r), 0);
            assert_ne!(ClientToScreen(h, &mut point), 0);
        }
        [point.x, point.y, point.x + r.right, point.y + r.bottom]
    }

    // Use the same GPUI HWND, backdrop and Windows non-client click path
    // as the app without starting its tray, global hooks or single instance.
    let complete = Rc::new(Cell::new(false));
    let done = complete.clone();
    gpui_platform::application()
        .with_assets(super::Assets)
        .run(move |cx| {
            let rect = Bounds::centered(None, size(px(820.), px(560.)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(rect)),
                    window_background: WindowBackgroundAppearance::Blurred,
                    focus: false,
                    titlebar: Some(TitlebarOptions {
                        title: Some("Window controls test".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |window, cx| {
                    let RawWindowHandle::Win32(handle) =
                        HasWindowHandle::window_handle(window).unwrap().as_raw()
                    else {
                        unreachable!()
                    };
                    let hwnd = handle.hwnd.get();
                    crate::backdrop::apply_window_backdrop(hwnd, Default::default(), false);
                    cx.spawn(async move |cx| {
                        let timer = |ms| Duration::from_millis(ms);
                        // Let the frame scheduler reach idle before the first native input.
                        cx.background_executor().timer(timer(600)).await;
                        let h = hwnd as HWND;
                        let before = bounds(h);
                        let mut monitor = MONITORINFO {
                            cbSize: size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        unsafe {
                            assert_ne!(
                                GetMonitorInfoW(
                                    MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST),
                                    &mut monitor
                                ),
                                0
                            );
                        }
                        let work = monitor.rcWork;
                        let work = [work.left, work.top, work.right, work.bottom];
                        for (zoomed, expected) in [(true, work), (false, before)] {
                            let r = bounds(h);
                            let dpi = unsafe { GetDpiForWindow(h) } as i32;
                            let x = r[2] - 69 * dpi / 96;
                            let y = r[1] + 24 * dpi / 96;
                            let point = (x as u16 as u32 | ((y as u16 as u32) << 16)) as isize;
                            for msg in [WM_NCLBUTTONDOWN, WM_NCLBUTTONUP] {
                                assert_ne!(
                                    unsafe { PostMessageW(h, msg, HTMAXBUTTON as usize, point) },
                                    0
                                );
                            }
                            for _ in 0..40 {
                                cx.background_executor().timer(timer(30)).await;
                                if (unsafe { IsZoomed(h) } != 0) == zoomed && bounds(h) == expected
                                {
                                    break;
                                }
                            }
                            assert_eq!(unsafe { IsZoomed(h) } != 0, zoomed);
                            assert_eq!(bounds(h), expected);
                            eprintln!(
                                "HTMAXBUTTON zoomed={zoomed} bounds={expected:?} work={work:?}"
                            );
                        }
                        done.set(true);
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                    cx.new(|_| TestFrame)
                },
            );
            cx.spawn(async move |_| {
                opening.await.unwrap();
            })
            .detach();
        });
    assert!(complete.get());
}
