//! The tray lives on GPUI's Windows event loop; events wake async tasks without polling.
#[cfg(target_os = "windows")]
mod platform {
    use anyhow::Result;
    use tray_icon::{
        MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };
    pub enum Event {
        Show,
        Quit,
    }
    pub struct Tray {
        _icon: TrayIcon,
    }
    impl Tray {
        pub fn new() -> Result<(Self, tokio::sync::mpsc::UnboundedReceiver<Event>)> {
            let menu = Menu::new();
            let show = MenuItem::new("打开 MusicDesk", true, None);
            let quit = MenuItem::new("退出 MusicDesk", true, None);
            menu.append_items(&[&show, &quit])?;
            let icon = load_tray_icon()?;
            let icon = TrayIconBuilder::new()
                .with_tooltip("MusicDesk · 音乐下载与标签管理")
                .with_menu(Box::new(menu))
                .with_icon(icon)
                .with_menu_on_left_click(false)
                .build()?;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let clicks = tx.clone();
            TrayIconEvent::set_event_handler(Some(move |event| {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) {
                    let _ = clicks.send(Event::Show);
                }
            }));
            let show_id = show.id().clone();
            let quit_id = quit.id().clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                if event.id == show_id {
                    let _ = tx.send(Event::Show);
                }
                if event.id == quit_id {
                    let _ = tx.send(Event::Quit);
                }
            }));
            Ok((Self { _icon: icon }, rx))
        }
    }
    fn load_tray_icon() -> Result<tray_icon::Icon> {
        const ICON_PNG: &[u8] = include_bytes!("../assets/app-icon-128.png");
        if let Ok(decoded) = image::load_from_memory(ICON_PNG) {
            let resized = decoded.resize_exact(32, 32, image::imageops::FilterType::Lanczos3);
            let rgba = resized.to_rgba8();
            if let Ok(icon) = tray_icon::Icon::from_rgba(rgba.into_raw(), 32, 32) {
                return Ok(icon);
            }
        }
        let mut rgba = vec![0; 32 * 32 * 4];
        for y in 0..32 {
            for x in 0..32 {
                let i = (y * 32 + x) * 4;
                let note = ((18..21).contains(&x) && (7..24).contains(&y))
                    || ((19..26).contains(&x) && (7..11).contains(&y))
                    || ((11..20).contains(&x) && (21..27).contains(&y));
                rgba[i..i + 4].copy_from_slice(if note {
                    &[255, 255, 255, 255]
                } else {
                    &[58, 133, 247, 255]
                });
            }
        }
        Ok(tray_icon::Icon::from_rgba(rgba, 32, 32)?)
    }

    pub fn set_visible(handle: usize, visible: bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        // The handle is captured from this application's live GPUI window on the UI thread.
        unsafe {
            ShowWindow(handle as _, if visible { SW_SHOW } else { SW_HIDE });
            if visible {
                SetForegroundWindow(handle as _);
            }
        }
    }
}
#[cfg(target_os = "windows")]
pub use platform::*;
