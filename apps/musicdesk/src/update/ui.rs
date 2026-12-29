//! UI-side update transitions. Only the current check and download may
//! publish state. The network, hashing and patch work run off the GPUI thread.
use crate::{MusicDesk, settings, update};
use gpui::Context;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(crate) struct Updater {
    pub(crate) state: update::UpdateState,
    cancel: Arc<AtomicBool>,
    check_generation: u64,
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl MusicDesk {
    pub(crate) fn start_update_scheduler(&mut self, cx: &mut Context<Self>) {
        if cfg!(windows) && std::env::var("MUSICDESK_UPDATE_ROLLBACK").as_deref() == Ok("1") {
            let reason = "更新未能完成，已重新打开原程序。可在「关于」中重新检查更新。";
            self.updater.state = update::UpdateState::Failed(reason.into());
            self.show_toast(reason, true, cx);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(10))
                .await;
            loop {
                let next_wait_secs = this
                    .update(cx, |this, cx| {
                        if this.settings.auto_update {
                            this.check_app_update(false, cx);
                        }
                        if this.background_mode { 6 * 3600 } else { 3600 }
                    })
                    .ok();
                let Some(wait_secs) = next_wait_secs else {
                    break;
                };
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(wait_secs))
                    .await;
            }
        })
        .detach();
    }

    pub(crate) fn check_app_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(
            self.updater.state,
            update::UpdateState::Checking
                | update::UpdateState::Downloading { .. }
                | update::UpdateState::Ready { .. }
                | update::UpdateState::Installing(_)
                | update::UpdateState::Unsupported
        ) {
            return;
        }
        if manual {
            self.updater.state = update::UpdateState::Checking;
            cx.notify();
        }
        self.updater.check_generation = self.updater.check_generation.wrapping_add(1);
        let generation = self.updater.check_generation;
        let current = env!("CARGO_PKG_VERSION").to_owned();
        let task = self
            .runtime
            .spawn(async move { update::check_latest(&current).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.updater.check_generation != generation
                    || (!manual && !this.settings.auto_update)
                {
                    return;
                }
                match result {
                    Ok(Ok(Some(info))) => {
                        this.updater.state = update::UpdateState::Available(info);
                        // Show the header "更新" pill on automatic check (clicking it starts the
                        // wave-fill download animation); manual check starts downloading right away.
                        if manual {
                            this.download_app_update(cx);
                        }
                    }
                    Ok(Ok(None)) => {
                        if !matches!(this.updater.state, update::UpdateState::Ready { .. }) {
                            this.updater.state = update::UpdateState::Current;
                        }
                    }
                    Ok(Err(err)) => {
                        if manual {
                            this.updater.state = update::UpdateState::Failed(format!("{err:#}"));
                        }
                    }
                    Err(_) => {
                        if manual {
                            this.updater.state =
                                update::UpdateState::Failed("检查更新任务异常退出".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn download_app_update(&mut self, cx: &mut Context<Self>) {
        let update::UpdateState::Available(info) = self.updater.state.clone() else {
            return;
        };
        self.updater.check_generation = self.updater.check_generation.wrapping_add(1);
        let cancel = Arc::new(AtomicBool::new(false));
        self.updater.cancel = cancel.clone();
        let total = info.download_size();
        self.updater.state = update::UpdateState::Downloading {
            info: info.clone(),
            downloaded: 0,
            total,
        };
        let (tx, mut rx) = tokio::sync::watch::channel((0, total));
        let worker_cancel = cancel.clone();
        let task = self.runtime.spawn(async move {
            update::download_release(info, worker_cancel, move |got, total| {
                let _ = tx.send((got, total));
            })
            .await
        });
        let progress_cancel = cancel.clone();
        cx.spawn(async move |this, cx| {
            let mut last_notify = std::time::Instant::now();
            while rx.changed().await.is_ok() {
                let (got, total) = *rx.borrow_and_update();
                if progress_cancel.load(Ordering::Relaxed) {
                    break;
                }
                if got != 0
                    && got < total
                    && last_notify.elapsed() < std::time::Duration::from_millis(100)
                {
                    continue;
                }
                last_notify = std::time::Instant::now();
                let _ = this.update(cx, |this, cx| {
                    if Arc::ptr_eq(&progress_cancel, &this.updater.cancel)
                        && let update::UpdateState::Downloading {
                            info,
                            downloaded,
                            total: expected,
                        } = &mut this.updater.state
                    {
                        if total == info.size {
                            info.delta = None;
                        }
                        *downloaded = got;
                        *expected = total;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if cancel.load(Ordering::Relaxed) {
                if let Ok(Ok((_, path))) = result {
                    cx.background_executor()
                        .spawn(async move {
                            let _ = std::fs::remove_file(path);
                        })
                        .detach();
                }
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if !Arc::ptr_eq(&cancel, &this.updater.cancel) {
                    return;
                }
                this.updater.state = match result {
                    Ok(Ok((info, path))) => update::UpdateState::Ready { info, path },
                    Ok(Err(err)) => update::UpdateState::Failed(format!("{err:#}")),
                    Err(_) => update::UpdateState::Failed("下载任务异常退出".into()),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn cancel_app_update(&mut self, cx: &mut Context<Self>) {
        if let update::UpdateState::Downloading { info, .. } = self.updater.state.clone() {
            self.updater.cancel.store(true, Ordering::Relaxed);
            self.updater.state = update::UpdateState::Available(info);
            cx.notify();
        }
    }

    pub(crate) fn install_app_update(&mut self, cx: &mut Context<Self>) {
        let update::UpdateState::Ready { info, path } = self.updater.state.clone() else {
            return;
        };
        match update::launch_install(&path, &info) {
            Ok(()) => {
                self.stop_audition(cx);
                self.lyric_calibration.stop();
                self.match_cancel.store(true, Ordering::Relaxed);
                for item in &self.downloads {
                    item.cancel.store(true, Ordering::Relaxed);
                }
                let _ = settings::save_settings(&self.settings);
                self.updater.state = update::UpdateState::Installing(info);
                #[cfg(target_os = "windows")]
                {
                    self.tray = None;
                }
                cx.notify();
                // Match quiet.md: defer quit out of the click/entity update, and arm a short
                // watchdog so background threads (Tokio/audio/notify) can never stall exit and
                // leave the detached installer waiting forever.
                cx.defer(|cx| cx.quit());
                let _ = std::thread::Builder::new()
                    .name("update-exit-watchdog".into())
                    .spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(900));
                        std::process::exit(0);
                    });
            }
            Err(err) => {
                self.updater.state = update::UpdateState::Failed(format!("启动更新失败：{err:#}"));
                cx.notify();
            }
        }
    }
}
