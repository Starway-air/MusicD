//! Desktop lifecycle shared by the caption, the application menu and the tray.
use crate::{MusicDesk, layout, settings, ui};
use gpui::{App, Entity, Window};
use std::sync::atomic::Ordering;

pub(super) fn install(view: &Entity<MusicDesk>, window: &mut Window, cx: &mut App) {
    let weak = view.downgrade();
    cx.on_action(move |_: &layout::Quit, cx| {
        let _ = weak.update(cx, |this, _| this.prepare_exit());
        cx.quit();
    });

    #[cfg(windows)]
    let hwnd = install_tray(view, window, cx);

    let weak = view.downgrade();
    window.on_window_should_close(cx, move |_, cx| {
        let close = weak
            .update(cx, |this, _| {
                #[cfg(windows)]
                if this.settings.close_to_tray && this.tray.is_some() {
                    let _ = settings::save_settings(&this.settings);
                    this.background_mode = true;
                    this.sync_motion();
                    this.audition.pause();
                    this.cancel_lyric_calibration();
                    crate::tray::set_visible(hwnd, false);
                    return false;
                }
                this.prepare_exit();
                true
            })
            .unwrap_or(true);
        if close {
            cx.quit();
        }
        close
    });
}

impl MusicDesk {
    fn prepare_exit(&mut self) {
        let _ = settings::save_settings(&self.settings);
        self.cancel_lyric_calibration();
        self.audition.stop();
        self.match_cancel.store(true, Ordering::Relaxed);
        for item in &self.downloads {
            item.cancel.store(true, Ordering::Relaxed);
        }
        #[cfg(windows)]
        {
            self.tray = None;
        }
    }

    pub(super) fn sync_motion(&self) {
        ui::set_animations_enabled(self.settings.animations_enabled && !self.background_mode);
    }
}

#[cfg(windows)]
fn install_tray(view: &Entity<MusicDesk>, window: &mut Window, cx: &mut App) -> usize {
    use crate::tray::{self, Event, Tray};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let hwnd = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as usize,
        _ => return 0,
    };
    let (tray, mut events) = match Tray::new() {
        Ok(pair) => pair,
        Err(error) => {
            view.update(cx, |this, _| {
                this.status = format!("托盘初始化失败：{error}")
            });
            return hwnd;
        }
    };
    view.update(cx, |this, cx| {
        this.tray = Some(tray);
        // Another launch can activate our HWND without using the tray menu.
        cx.observe_window_activation(window, |this, window, cx| {
            if this.background_mode && window.is_window_active() {
                this.background_mode = false;
                this.sync_motion();
                cx.notify();
            }
        })
        .detach();
    });
    let weak = view.downgrade();
    cx.spawn(async move |cx| {
        while let Some(event) = events.recv().await {
            let result = weak.update(cx, |this, cx| match event {
                Event::Show => {
                    this.background_mode = false;
                    this.sync_motion();
                    tray::set_visible(hwnd, true);
                    cx.notify();
                }
                Event::Quit => {
                    this.prepare_exit();
                    cx.quit();
                }
            });
            if result.is_err() || matches!(event, Event::Quit) {
                break;
            }
        }
    })
    .detach();
    hwnd
}
