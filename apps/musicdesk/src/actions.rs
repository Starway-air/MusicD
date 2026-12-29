use crate::{library::MetadataField, workspace::QualityPreview, *};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
/// Result of one batch auto-match, shown in a modal after the run.
#[derive(Clone, Debug, Default)]
pub(crate) struct MatchReport {
    pub total: usize,
    pub success: usize,
    pub failed: usize,
    pub messages: Vec<String>,
}
enum DownloadEvent {
    Progress(u64, Option<u64>),
    Phase(String),
    Saved(PathBuf),
    Complete(Result<(PathBuf, Option<String>, Option<u64>), String>),
}
/// Converts one index page row back into the in-memory track shape.
pub(crate) fn indexed_track_from_row(row: crate::index::IndexedTrack) -> library::LibraryTrack {
    library::LibraryTrack {
        path: row.path,
        metadata: library::TrackMetadata {
            title: row.title,
            artist: row.artist,
            album: row.album,
            has_cover: row.has_cover,
            ..Default::default()
        },
        duration_seconds: row.duration_seconds,
        writable: row.writable,
        modified_time: 0,
        created_time: 0,
    }
}
impl MusicDesk {
    pub(crate) fn preview_quality(&mut self, song: Song, quality: String, cx: &mut Context<Self>) {
        self.quality_by_song.insert(song.key(), quality.clone());
        let cache_key = format!("{}:{quality}", song.key());
        if let Some(QualityPreview::Ready {
            descriptor,
            size: None,
            size_loading: false,
            ..
        }) = self.previews.get(&cache_key)
        {
            let descriptor = descriptor.as_ref().clone();
            self.load_quality_size(cache_key, descriptor, cx);
            return;
        }
        if matches!(
            self.previews.get(&cache_key),
            Some(
                QualityPreview::Loading
                    | QualityPreview::Ready { .. }
                    | QualityPreview::Unavailable(_)
            )
        ) {
            cx.notify();
            return;
        }
        let key = self.api_key.clone().unwrap_or_default();
        self.previews
            .insert(cache_key.clone(), QualityPreview::Loading);
        let ticket = self.search_scope.ticket();
        let scope_token = self.search_scope.token();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        self.runtime.spawn(async move {
            let result = async {
                let provider = ChkszProvider::new(key)?;
                let descriptor = provider.resolve(&song, &quality).await?;
                let _ = tx.send(Ok((descriptor.clone(), descriptor.size_bytes, true)));
                let size = provider.file_size(&descriptor).await.unwrap_or(None);
                Ok::<_, anyhow::Error>((descriptor, size, false))
            }
            .await
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            while let Some(result) = rx.recv().await {
                if scope_token.cancelled() {
                    break;
                }
                if this
                    .update(cx, |this, cx| {
                        if !this.search_scope.is_current(ticket) {
                            return;
                        }
                        this.previews.insert(
                            cache_key.clone(),
                            match result {
                                Ok((descriptor, size, size_loading)) => QualityPreview::Ready {
                                    descriptor: Box::new(descriptor),
                                    size,
                                    size_loading,
                                    at: Instant::now(),
                                },
                                Err(e) => QualityPreview::Error(e),
                            },
                        );
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn load_quality_size(
        &mut self,
        cache_key: String,
        descriptor: domain::DownloadDescriptor,
        cx: &mut Context<Self>,
    ) {
        let key = self.api_key.clone().unwrap_or_default();
        if let Some(QualityPreview::Ready { size_loading, .. }) = self.previews.get_mut(&cache_key)
        {
            *size_loading = true;
        }
        let ticket = self.search_scope.ticket();
        let task = self
            .runtime
            .spawn(async move { ChkszProvider::new(key)?.file_size(&descriptor).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if !this.search_scope.is_current(ticket) {
                    return;
                }
                if let Some(QualityPreview::Ready {
                    size, size_loading, ..
                }) = this.previews.get_mut(&cache_key)
                {
                    *size = result.ok().and_then(Result::ok).flatten();
                    *size_loading = false;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn inspect_qualities(&mut self, song: Song, cx: &mut Context<Self>) {
        let key = self.api_key.clone().unwrap_or_default();
        let mut pending: Vec<_> = plugins::bridge::supported_qualities(&song)
            .into_iter()
            .filter(|q| {
                !matches!(
                    self.previews.get(&format!("{}:{}", song.key(), q.id)),
                    Some(
                        QualityPreview::Loading
                            | QualityPreview::Ready { .. }
                            | QualityPreview::Unavailable(_)
                    )
                )
            })
            .map(|q| q.id.into_owned())
            .collect();
        let preferred = self
            .quality_by_song
            .get(&song.key())
            .cloned()
            .unwrap_or_else(|| default_quality(&song));
        pending.sort_by_key(|q| usize::from(q != &preferred));
        for quality in &pending {
            self.previews
                .insert(format!("{}:{quality}", song.key()), QualityPreview::Loading);
        }
        let selected = self
            .quality_by_song
            .get(&song.key())
            .cloned()
            .unwrap_or_else(|| default_quality(&song));
        if let Some(QualityPreview::Ready {
            descriptor,
            size: None,
            size_loading: false,
            ..
        }) = self.previews.get(&format!("{}:{selected}", song.key()))
        {
            let descriptor = descriptor.as_ref().clone();
            self.load_quality_size(format!("{}:{selected}", song.key()), descriptor, cx);
        }
        if pending.is_empty() {
            cx.notify();
            return;
        }
        let ticket = self.search_scope.ticket();
        let task_song = song.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        self.runtime.spawn(async move {
            use futures_util::{StreamExt, stream};
            let provider = match ChkszProvider::new(key) {
                Ok(provider) => provider,
                Err(error) => {
                    for q in pending {
                        let _ = tx.send((q, QualityPreview::Error(error.to_string())));
                    }
                    return;
                }
            };
            let provider = &provider;
            let song = &task_song;
            let mut tasks = stream::iter(pending)
                .map(|q| async move {
                    let state = match provider.resolve(song, &q).await {
                        Ok(descriptor) => QualityPreview::Ready {
                            size: descriptor.size_bytes,
                            descriptor: Box::new(descriptor),
                            size_loading: false,
                            at: Instant::now(),
                        },
                        Err(error)
                            if error
                                .downcast_ref::<provider::QualityUnavailable>()
                                .is_some() =>
                        {
                            QualityPreview::Unavailable(error.to_string())
                        }
                        Err(error) => QualityPreview::Error(error.to_string()),
                    };
                    (q, state)
                })
                .buffer_unordered(2);
            while let Some(result) = tasks.next().await {
                if tx.send(result).is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some((quality, state)) = rx.recv().await {
                if this
                    .update(cx, |this, cx| {
                        if !this.search_scope.is_current(ticket) {
                            return;
                        }
                        let cache_key = format!("{}:{quality}", song.key());
                        this.previews.insert(cache_key.clone(), state);
                        let supported = plugins::bridge::supported_qualities(&song);
                        let any_ready = supported.iter().any(|q| {
                            matches!(
                                this.previews.get(&format!("{}:{}", song.key(), q.id)),
                                Some(QualityPreview::Ready { .. })
                            )
                        });
                        if any_ready {
                            this.unplayable_songs.remove(&song.key());
                        } else if !supported.is_empty()
                            && supported.iter().all(|q| {
                                matches!(
                                    this.previews.get(&format!("{}:{}", song.key(), q.id)),
                                    Some(QualityPreview::Unavailable(_) | QualityPreview::Error(_))
                                )
                            })
                        {
                            this.unplayable_songs.insert(song.key());
                        }
                        let current = this
                            .quality_by_song
                            .get(&song.key())
                            .cloned()
                            .unwrap_or_else(|| default_quality(&song));
                        let previous_quality = current.clone();
                        // Keep the requested tier until its check finishes, then select a verified fallback.
                        if matches!(
                            this.previews.get(&format!("{}:{current}", song.key())),
                            Some(QualityPreview::Unavailable(_) | QualityPreview::Error(_))
                        ) && let Some(q) = song.qualities().iter().find(|q| {
                            matches!(
                                this.previews.get(&format!("{}:{}", song.key(), q.id)),
                                Some(QualityPreview::Ready { .. })
                            )
                        }) {
                            this.quality_by_song
                                .insert(song.key(), q.id.as_ref().to_owned());
                        }
                        let current = this
                            .quality_by_song
                            .get(&song.key())
                            .cloned()
                            .unwrap_or_else(|| default_quality(&song));
                        let current_key = format!("{}:{current}", song.key());
                        if (current == quality || current != previous_quality)
                            && this
                                .selected_search
                                .and_then(|i| this.results.get(i))
                                .is_some_and(|s| s.key() == song.key())
                            && let Some(QualityPreview::Ready {
                                descriptor,
                                size: None,
                                size_loading: false,
                                ..
                            }) = this.previews.get(&current_key)
                        {
                            let descriptor = descriptor.as_ref().clone();
                            this.load_quality_size(current_key, descriptor, cx);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn download_song(&mut self, song: Song, quality: String, cx: &mut Context<Self>) {
        let key = self.api_key.clone().unwrap_or_default();
        let cached = match self.previews.get(&format!("{}:{quality}", song.key())) {
            Some(QualityPreview::Ready { descriptor, at, .. })
                if at.elapsed() < Duration::from_secs(120) =>
            {
                Some(descriptor.as_ref().clone())
            }
            _ => None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.downloads.push(download::QueueItem {
            song: song.clone(),
            quality: quality.clone(),
            status: "等待下载".into(),
            transferring: false,
            received: 0,
            total: None,
            done: false,
            failed: false,
            cancel: cancel.clone(),
            path: None,
        });
        self.persist_download_queue();
        let index = self.downloads.len() - 1;
        let settings = self.settings.clone();
        let manager = self.download_manager.clone();
        manager.configure(settings.download_concurrency, settings.download_connections);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        self.runtime.spawn(async move {
            let result = async {
                let _permit = manager.acquire(&cancel).await?;
                let provider = ChkszProvider::new(key)?;
                let _ = tx.send(DownloadEvent::Phase("解析下载地址".into()));
                let descriptor = if let Some(cached) = cached {
                    cached
                } else {
                    provider.resolve(&song, &quality).await?
                };
                if cancel.load(Ordering::Relaxed) {
                    anyhow::bail!("已取消");
                }
                let _ = tx.send(DownloadEvent::Phase("下载中".into()));
                let path = manager
                    .transfer_with_quality(
                        &descriptor,
                        &settings.download_directory,
                        &quality,
                        &cancel,
                        |received, total| {
                            let _ = tx.send(DownloadEvent::Progress(received, total));
                        },
                    )
                    .await?;
                let _ = tx.send(DownloadEvent::Saved(path.clone()));
                let status = if settings.auto_tag_downloads {
                    let _ = tx.send(DownloadEvent::Phase("下载完成 · 正在补全标签".into()));
                    Some(
                        match matching::tag_download(&provider, &descriptor, &path, &settings).await
                        {
                            Ok(report) => report,
                            Err(e) => format!("音频已保存 · 标签补全失败：{e}"),
                        },
                    )
                } else {
                    Some("已完成 · 自动补全未开启".into())
                };
                let final_size = tokio::fs::metadata(&path).await.ok().map(|m| m.len());
                Ok::<_, anyhow::Error>((path, status, final_size))
            }
            .await
            .map_err(|e| e.to_string());
            let _ = tx.send(DownloadEvent::Complete(result));
        });
        cx.spawn(async move |this, cx| {
            while let Some(event) = rx.recv().await {
                if this
                    .update(cx, |this, cx| {
                        let Some(item) = this.downloads.get_mut(index) else {
                            return;
                        };
                        match event {
                            DownloadEvent::Progress(received, total) => {
                                item.received = received;
                                item.total = total;
                            }
                            DownloadEvent::Phase(phase) => {
                                item.transferring = phase == "下载中";
                                item.status = phase;
                            }
                            DownloadEvent::Saved(path) => {
                                item.transferring = false;
                                item.path = Some(path);
                            }
                            DownloadEvent::Complete(result) => {
                                item.transferring = false;
                                item.done = true;
                                match result {
                                    Ok((path, warning, final_size)) => {
                                        if let Some(bytes) = final_size {
                                            item.received = bytes;
                                            item.total = Some(bytes);
                                        }
                                        item.path = Some(path);
                                        item.status = warning.unwrap_or_else(|| "已完成".into());
                                    }
                                    Err(e) => {
                                        item.failed = true;
                                        item.status = e;
                                    }
                                }
                                this.persist_download_queue();
                            }
                        }
                        if !this.background_mode {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        self.show_toast("已加入下载队列", false, cx);
        cx.notify();
    }

    pub(crate) fn persist_download_queue(&self) {
        let dir = self.settings.download_directory.clone();
        let pending: Vec<crate::queue_store::PersistedQueueItem> = self
            .downloads
            .iter()
            .filter(|item| !item.done || item.failed)
            .map(|item| {
                crate::queue_store::PersistedQueueItem::from_song(
                    &item.song,
                    item.quality.clone(),
                    item.quality.clone(),
                    dir.clone(),
                    item.status.clone(),
                )
            })
            .collect();
        let _ = crate::queue_store::save_pending_queue(&pending);
    }

    pub(crate) fn restore_download_queue(&mut self, cx: &mut Context<Self>) {
        let saved = crate::queue_store::load_pending_queue();
        if saved.is_empty() {
            return;
        }
        let count = saved.len();
        for entry in saved {
            self.downloads.push(download::QueueItem {
                song: entry.to_song(),
                quality: entry.quality,
                status: "上次未完成 · 点击重试".into(),
                transferring: false,
                received: 0,
                total: None,
                done: true,
                failed: true,
                cancel: Arc::new(AtomicBool::new(false)),
                path: None,
            });
        }
        self.show_toast(&format!("已恢复 {count} 项上次未完成下载任务"), false, cx);
        cx.notify();
    }
    pub(crate) fn show_toast(&mut self, message: &str, error: bool, cx: &mut Context<Self>) {
        self.toast_generation += 1;
        let generation = self.toast_generation;
        self.toast = Some(message.into());
        self.toast_error = error;
        self.toast_started = Instant::now();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast_generation == generation {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn open_download(&mut self, index: usize, folder: bool, cx: &mut Context<Self>) {
        let Some(path) = self
            .downloads
            .get(index)
            .and_then(|item| item.path.as_ref())
        else {
            return;
        };
        if !path.is_file() {
            self.status = "文件已被移动或删除".into();
            cx.notify();
            return;
        }
        let path = path.clone();
        let task = self.runtime.spawn_blocking(move || {
            if folder {
                crate::file_actions::reveal(&path)
            } else {
                crate::file_actions::open(&path)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            #[cfg(debug_assertions)]
            if let Some(dir) = std::env::var_os("MUSICDESK_TEST_DATA_DIR") {
                let _ = std::fs::write(
                    std::path::PathBuf::from(dir).join("open-result.json"),
                    serde_json::json!({"success":matches!(&result,Ok(Ok(())))}).to_string(),
                );
            }
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result.unwrap_or_else(|e| Err(e.into())) {
                    this.show_toast(&format!("无法打开：{error}"), true, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn import_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library_busy || self.matching_busy {
            return;
        }
        self.choose_directory(true, window, cx);
    }
    pub(crate) fn choose_directory(
        &mut self,
        library: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_dialog_open {
            return;
        }
        self.folder_dialog_open = true;
        let dialog = folder_dialog::build(window);
        cx.spawn(async move |this, cx| {
            let directory = dialog.pick_folder().await;
            let _ = this.update(cx, |this, cx| {
                this.folder_dialog_open = false;
                if let Some(directory) = directory {
                    if library {
                        let path = directory.path().to_owned();
                        if !this
                            .settings
                            .library_folders
                            .iter()
                            .any(|folder| folder.path == path)
                        {
                            this.settings.library_folders.push(settings::LibraryFolder {
                                path,
                                auto_scan: true,
                                auto_match: this.settings.auto_tag_new_files,
                            });
                        }
                        this.settings.sync_library_folder_fields();
                        this.selected_paths.clear();
                        this.selected_library_path = None;
                        this.editor_open = false;
                        this.scan_library(cx);
                    } else {
                        this.settings.download_directory = directory.path().to_owned();
                    }
                    this.persist_preferences(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// Opening an older index can rebuild the entire FTS table. Keep the
    /// window responsive and defer file drops until both consumers share it.
    pub(crate) fn finish_library_startup(
        &mut self,
        opening: tokio::task::JoinHandle<Option<crate::index::SharedIndex>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let index = opening.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.library_scanner = std::sync::Arc::new(std::sync::Mutex::new(
                    watcher::Scanner::new(index.clone()),
                ));
                this.library_index = index;
                this.library_busy = false;
                let pending = this.library_opening_drops.take().unwrap_or_default();
                this.start_library_watch(cx);
                if !pending.is_empty() {
                    this.library_import_external(pending, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fills the library from the SQLite page cache while the real scan runs, so
    /// a cold start does not show an empty library. Only the path list and the
    /// first cached page stay in memory; the scan replaces them.
    pub(crate) fn hydrate_library_from_index(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.library_index.clone() else {
            return;
        };
        if !self.library_query.is_empty() || self.library_filter_timer.is_some() {
            self.refresh_library_view(cx);
            return;
        }
        let ticket = self.library_view_scope.ticket();
        let generation = self.library_view_generation;
        let sort = self.settings.library_sort;
        let descending = self.settings.library_sort_descending;
        let grouped = self.settings.library_group_by_folder;
        let task = self.runtime.spawn_blocking(move || {
            let index = index.lock().ok()?;
            let paths = index
                .query_path_list(None, sort, descending, grouped, 1_000_000)
                .ok()?;
            let page = index.page(0, library_workspace::LIBRARY_PAGE_SIZE).ok()?;
            Some((paths, page))
        });
        cx.spawn(async move |this, cx| {
            let Ok(Some((paths, page))) = task.await else {
                return;
            };
            if paths.is_empty() && page.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if generation != this.library_view_generation
                    || !this.library_view_scope.is_current(ticket)
                    || !this.library_paths.is_empty()
                    || !this.library_fallback.is_empty()
                {
                    return;
                }
                this.set_library_paths(paths);
                for row in page {
                    this.insert_library_cache(indexed_track_from_row(row));
                }
                this.library_view_signature = Some(this.current_library_view_signature());
                this.status = "显示上次扫描的曲库缓存，正在重新扫描…".into();
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn scan_library(&mut self, cx: &mut Context<Self>) {
        if self.library_busy || self.matching_busy {
            // Folder edits can arrive while the old directory snapshot is in use.
            // Coalesce them and scan the latest set once the worker is free.
            self.library_rescan_pending = true;
            return;
        }
        self.library_rescan_pending = false;
        let directories = self
            .settings
            .library_folders
            .iter()
            .map(|folder| folder.path.clone())
            .collect::<Vec<_>>();
        if directories.is_empty() {
            self.library_fallback.clear();
            self.library_view_scope.cancel();
            self.library_view_fetch = library_workspace::ViewFetch::Idle;
            self.library_view_generation = self.library_view_generation.wrapping_add(1);
            self.set_library_paths(Vec::new());
            self.library_cache.clear();
            self.library_cache_order.clear();
            self.library_loading.clear();
            self.selected_paths.clear();
            self.selected_library_path = None;
            self.editor_open = false;
            self.lyric_editor_open = false;
            self.stop_lyric_playback();
            self.library_view_signature = Some(self.current_library_view_signature());
            let index = self.library_index.clone();
            self.runtime.spawn_blocking(move || {
                crate::index::prune_missing(index.as_ref(), &std::collections::HashSet::new());
            });
            cx.notify();
            return;
        }
        self.library_busy = true;
        let scanner = self.library_scanner.clone();
        let task = self.runtime.spawn_blocking(move || {
            scanner
                .lock()
                .map_err(|_| anyhow::anyhow!("扫描缓存不可用"))?
                .scan_many(&directories)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.library_busy = false;
                if this.library_rescan_pending {
                    this.scan_library(cx);
                    return;
                }
                match result {
                    Ok(Ok((tracks, stable_paths))) => {
                        let alive: std::collections::HashSet<_> =
                            tracks.iter().map(|track| track.path.clone()).collect();
                        this.selected_paths.retain(|path| alive.contains(path));
                        if this
                            .selected_library_path
                            .as_ref()
                            .is_some_and(|path| !alive.contains(path))
                        {
                            this.selected_library_path = None;
                            this.editor_open = false;
                            this.stop_lyric_playback();
                        }
                        let ledger = watcher::Ledger::load();
                        let pending: Vec<_> = if !this.editor_open {
                            tracks
                                .iter()
                                .filter(|t| {
                                    t.writable
                                        && !this
                                            .downloads
                                            .iter()
                                            .any(|d| !d.done && d.path.as_ref() == Some(&t.path))
                                        && stable_paths.contains(&t.path)
                                        && ledger.needs_match(&t.path)
                                        && this.settings.library_folders.iter().any(|folder| {
                                            folder.auto_match && t.path.starts_with(&folder.path)
                                        })
                                        && this.watch_attempts.get(&t.path).is_none_or(|at| {
                                            at.elapsed() >= Duration::from_secs(300)
                                        })
                                })
                                .cloned()
                                .collect()
                        } else {
                            Vec::new()
                        };
                        if this.library_index.is_some() {
                            // The scanner already wrote every summary to SQLite;
                            // keep only the first page of summaries in memory and
                            // let the ordered query rebuild the path list.
                            this.library_fallback.clear();
                            let seeded: Vec<_> = tracks
                                .into_iter()
                                .take(library_workspace::LIBRARY_PAGE_SIZE)
                                .collect();
                            for track in seeded {
                                this.insert_library_cache(track);
                            }
                            this.invalidate_library_view();
                            this.refresh_library_view(cx);
                        } else {
                            this.set_library_tracks(tracks);
                        }
                        if !pending.is_empty() {
                            this.run_auto_match(pending, true, cx);
                        } else {
                            cx.notify();
                        }
                    }
                    Ok(Err(e)) => this.show_toast(&e.to_string(), true, cx),
                    Err(_) => this.show_toast("扫描任务退出", true, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn start_library_watch(&mut self, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        let fixture = std::env::var_os("MUSICDESK_TEST_DATA_DIR").is_some();
        #[cfg(not(debug_assertions))]
        let fixture = false;
        if !fixture {
            if !self.settings.library_folders.is_empty() {
                self.hydrate_library_from_index(cx);
            }
            self.scan_library(cx);
        }
        cx.spawn(async move |this, cx| {
            let mut delay = Duration::from_secs(2);
            loop {
                cx.background_executor().timer(delay).await;
                match this.update(cx, |this, cx| {
                    if !fixture
                        && !this.folder_dialog_open
                        && !this.library_busy
                        && !this.matching_busy
                        && !this.editor_open
                        && (this.library_rescan_pending || {
                            let active = this
                                .settings
                                .library_folders
                                .iter()
                                .filter(|folder| folder.auto_scan)
                                .map(|folder| folder.path.clone())
                                .collect::<Vec<_>>();
                            this.directory_watch.retain(|path, _| active.contains(path));
                            active.iter().any(|path| {
                                this.directory_watch
                                    .entry(path.clone())
                                    .or_default()
                                    .poll(Some(path), true)
                            })
                        })
                    {
                        this.scan_library(cx);
                    }
                    Duration::from_secs(2)
                }) {
                    Ok(next) => delay = next,
                    Err(_) => break,
                }
            }
        })
        .detach();
    }
    /// Loads any missing summaries off the UI thread, then starts auto-match.
    ///
    /// Batch actions know their target set as paths; only writable files are
    /// matched, and the per-file summaries are fetched in one background chunk.
    pub(crate) fn run_auto_match_paths(
        &mut self,
        paths: Vec<PathBuf>,
        watch: bool,
        cx: &mut Context<Self>,
    ) {
        if self.matching_busy || paths.is_empty() {
            return;
        }
        let mut ready = Vec::new();
        let mut missing = Vec::new();
        for path in paths {
            match self.library_track(&path) {
                Some(track) => {
                    if track.writable {
                        ready.push(track.clone());
                    }
                }
                None => missing.push(path),
            }
        }
        if missing.is_empty() {
            self.run_auto_match(ready, watch, cx);
            return;
        }
        let index = self.library_index.clone();
        self.matching_busy = true;
        self.status = "正在读取歌曲信息…".into();
        let task = self.runtime.spawn_blocking(move || {
            missing
                .into_iter()
                .map(|path| library_workspace::load_library_summary(index.clone(), path))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let Ok(tracks) = task.await else {
                let _ = this.update(cx, |this, cx| {
                    this.matching_busy = false;
                    this.show_toast("无法读取歌曲信息", true, cx);
                });
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.matching_busy = false;
                for track in tracks {
                    if track.writable {
                        ready.push(track.clone());
                    }
                    this.insert_library_cache(track);
                }
                this.run_auto_match(ready, watch, cx);
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn run_auto_match(
        &mut self,
        tracks: Vec<library::LibraryTrack>,
        watch: bool,
        cx: &mut Context<Self>,
    ) {
        if self.matching_busy || tracks.is_empty() {
            return;
        }
        let key = self.api_key.clone().unwrap_or_default();
        self.editor_open = false;
        self.lyric_editor_open = false;
        self.stop_lyric_playback();
        self.matching_busy = true;
        if watch {
            for track in &tracks {
                self.watch_attempts
                    .insert(track.path.clone(), Instant::now());
            }
        }
        self.match_cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.match_cancel.clone();
        let refresh_paths: Vec<_> = tracks.iter().map(|t| t.path.clone()).collect();
        let settings = self.settings.clone();
        let total = tracks.len();
        self.match_done = 0;
        self.match_total = total;
        self.match_success = 0;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        self.runtime.spawn(async move {
            let mut ledger = watcher::Ledger::load();
            let mut success = 0;
            let mut messages = Vec::new();
            match ChkszProvider::new(key) {
                Ok(provider) => {
                    use futures_util::{StreamExt, stream};
                    let provider = &provider;
                    let settings = &settings;
                    let cancel = &cancel;
                    let mut work = stream::iter(tracks)
                        .map(|track| async move {
                            if cancel.load(Ordering::Relaxed) {
                                return (track, Err(anyhow::anyhow!("已取消")));
                            }
                            let result = matching::auto_match(provider, &track, settings).await;
                            (track, result)
                        })
                        .buffer_unordered(settings.match_concurrency.clamp(1, 8));
                    let mut completed = 0;
                    while let Some((track, result)) = work.next().await {
                        completed += 1;
                        match result {
                            Ok(warning) => {
                                success += 1;
                                if let Some(warning) = warning {
                                    messages.push(format!("{}：{warning}", track.path.display()));
                                } else {
                                    ledger.record(&track.path);
                                }
                            }
                            Err(e) => messages.push(format!("{}：{e}", track.path.display())),
                        }
                        let _ = tx.send((
                            false,
                            format!("已匹配 {completed}/{total} 首 · 成功 {success} 首"),
                            completed,
                            success,
                            Vec::new(),
                        ));
                    }
                    if cancel.load(Ordering::Relaxed) {
                        messages.push("任务已取消，已结束正在执行的匹配".into());
                    }
                    if let Err(e) = ledger.save() {
                        messages.push(format!("处理记录保存失败：{e}"));
                    }
                }
                Err(e) => messages.push(e.to_string()),
            }
            let summary = format!(
                "已完成 {success}/{total} 首{}",
                if messages.is_empty() {
                    String::new()
                } else {
                    format!("\n{}", messages.join("\n"))
                }
            );
            let _ = tx.send((true, summary, total, success, messages.clone()));
        });
        cx.spawn(async move |this, cx| {
            while let Some((done, message, completed, success, details)) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.watch_report = message;
                    this.match_done = completed;
                    this.match_success = success;
                    this.matching_busy = !done;
                    if done {
                        this.status = "标签匹配任务完成".into();
                        this.match_report = Some(MatchReport {
                            total: this.match_total,
                            success,
                            failed: this.match_total.saturating_sub(success),
                            messages: details.clone(),
                        });
                        this.open_overlay(crate::overlays::Overlay::MatchReport, cx);
                        // Reload edited metadata; avoid launching the same failed watch job immediately.
                        let paths = refresh_paths.clone();
                        let index = this.library_index.clone();
                        let task = this.runtime.spawn_blocking(move || {
                            paths
                                .iter()
                                .filter_map(|p| {
                                    let track = library::read_track(p).ok()?;
                                    if let Ok(meta) = std::fs::metadata(p) {
                                        let modified = meta
                                            .modified()
                                            .ok()
                                            .and_then(|t| {
                                                t.duration_since(std::time::UNIX_EPOCH).ok()
                                            })
                                            .map(|d| d.as_nanos())
                                            .unwrap_or(0);
                                        crate::index::store_track(
                                            index.as_ref(),
                                            p,
                                            meta.len(),
                                            modified,
                                            &track,
                                        );
                                    }
                                    Some(track)
                                })
                                .collect::<Vec<_>>()
                        });
                        cx.spawn(async move |this, cx| {
                            if let Ok(tracks) = task.await {
                                let _ = this.update(cx, |this, cx| {
                                    for updated in tracks {
                                        this.insert_library_cache(updated);
                                    }
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }
                    if !this.background_mode {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn find_candidates(&mut self, cx: &mut Context<Self>) {
        if self.matching_busy {
            return;
        }
        let Some(path) = self.selected_library_path.clone() else {
            self.status = "先选择一首歌曲".into();
            cx.notify();
            return;
        };
        let Some(track) = self.library_track(&path).cloned() else {
            self.request_library_page_paths(vec![path], cx);
            return;
        };
        let key = self.api_key.clone().unwrap_or_default();
        let mut settings = self.settings.clone();
        settings.plugin_match_capability = Some(
            match self.match_scope {
                workspace::MatchScope::Single(8) => "searchCovers",
                workspace::MatchScope::Single(3) => "getLyrics",
                _ => "searchSongs",
            }
            .into(),
        );
        // The lyric-only picker uses lyric settings; tag/cover matching remains independent.
        if self.match_scope == workspace::MatchScope::Single(3) {
            settings.tag_sources = settings.lyric_sources.clone();
            settings.tag_sources.set_enabled(7, false);
        }
        let cover_scope = self.match_scope == workspace::MatchScope::Single(8);
        self.candidate_searching = true;
        let (ticket, token) = self.candidate_scope.begin();
        self.candidate_path = Some(path.clone());
        self.match_candidates.clear();
        self.match_candidates_all.clear();
        self.thumbnail_cache.retain_some();
        self.chosen_candidate = None;
        let keyword = self.match_query.read(cx).value().to_string();
        let keyword = if keyword.trim().is_empty() {
            let (title, artist) = matching::identity(&track);
            format!("{title} {artist}")
        } else {
            keyword
        };
        let scope = self.match_scope;
        let sort_settings = settings.clone();
        let lyric_target = (scope == workspace::MatchScope::Single(3)).then(|| {
            let (title, artist) = matching::identity(&track);
            crate::domain::Song {
                provider_id: "local",
                platform: "local",
                source_name: "本地曲库",
                id: String::new(),
                title,
                artist,
                album: track.metadata.album.clone(),
                cover_url: None,
                duration_seconds: Some(track.duration_seconds),
            }
        });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let task = self.runtime.spawn(async move {
            let provider = ChkszProvider::new(key)?;
            matching::search_candidates_for_song(
                &provider,
                &keyword,
                &settings,
                Some(tx),
                lyric_target.as_ref(),
            )
            .await
        });
        cx.spawn(async move |this, cx| {
            while let Some(rows) = rx.recv().await {
                if token.cancelled() {
                    break;
                }
                let batch = matching::rank(&track, rows);
                let _ = this.update(cx, |this, cx| {
                    if !this.candidate_scope.is_current(ticket)
                        || this.selected_library_path.as_ref() != Some(&path)
                        || this.match_scope != scope
                        || this.candidate_path.as_ref() != Some(&path)
                    {
                        return;
                    }
                    for c in batch {
                        // A cover-only search must not list rows that cannot show a cover.
                        if (cover_scope && c.song.cover_url.is_none())
                            || (scope == workspace::MatchScope::Single(3)
                                && c.song.provider_id == "chksz"
                                && c.song.platform != "netease")
                        {
                            continue;
                        }
                        if !this
                            .match_candidates_all
                            .iter()
                            .any(|old| old.song.key() == c.song.key())
                        {
                            this.match_candidates_all.push(c);
                        }
                    }
                    let cap = sort_settings
                        .plugin_match_capability
                        .as_deref()
                        .unwrap_or("searchSongs");
                    matching::sort_by_source_priority(
                        &mut this.match_candidates_all,
                        cap,
                        &sort_settings,
                    );
                    this.refresh_visible_candidates();
                    this.status = format!(
                        "已找到 {} 个候选 · 其余来源搜索中…",
                        this.match_candidates.len()
                    );
                    cx.notify();
                });
            }
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if !this.candidate_scope.is_current(ticket)
                    || this.selected_library_path.as_ref() != Some(&path)
                    || this.match_scope != scope
                {
                    return;
                }
                this.candidate_searching = false;
                this.status = if this.match_candidates.is_empty() {
                    match result {
                        Ok(Err(e)) => e.to_string(),
                        _ => "没有找到匹配候选".into(),
                    }
                } else {
                    format!("找到 {} 个候选，选择后预览", this.match_candidates.len())
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    /// Rebuilds the visible candidate list from the sources the user is looking at.
    pub(crate) fn refresh_visible_candidates(&mut self) {
        let filter = self.match_source_filter.clone();
        self.match_candidates = self
            .match_candidates_all
            .iter()
            .filter(|candidate| filter.visible(&crate::plugins::song_source_key(&candidate.song)))
            .cloned()
            .collect();
    }
    pub(crate) fn choose_candidate(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.matching_busy {
            return;
        }
        let Some(candidate) = self.match_candidates.get(index).cloned() else {
            return;
        };
        let Some(path) = self.selected_library_path.clone() else {
            return;
        };
        if self.candidate_path.as_ref() != Some(&path) {
            return;
        }
        let key = self.api_key.clone().unwrap_or_default();
        let mut settings = self.settings.clone();
        if self.match_scope == workspace::MatchScope::Single(8) {
            settings.plugin_match_capability = Some("searchCovers".into());
        }
        let requested_mask = self.match_scope.mask(&self.settings);
        let exact_lyrics = self.match_scope == workspace::MatchScope::Single(3);
        let source_label = format!(
            "{} · {}",
            candidate.song.source_label(),
            candidate.song.title
        );
        let requested: Vec<_> = library::MetadataField::ALL
            .into_iter()
            .zip(requested_mask)
            .filter_map(|(f, on)| on.then_some(f))
            .collect();
        if requested.is_empty() {
            self.status = "先选择要匹配的字段".into();
            cx.notify();
            return;
        }
        self.matching_busy = true;
        self.chosen_candidate = None;
        let task = self.runtime.spawn(async move {
            let provider = ChkszProvider::new(key)?;
            if exact_lyrics {
                let lyrics =
                    crate::tag_sources::selected_lyrics(&candidate.song, &settings, &provider)
                        .await?;
                return Ok((
                    library::TrackMetadata {
                        lyrics,
                        ..Default::default()
                    },
                    Vec::new(),
                ));
            }
            matching::candidate_metadata(&provider, &candidate.song, &requested, &settings).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.matching_busy = false;
                if this.selected_library_path.as_ref() != Some(&path) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Ok((metadata, warnings))) => {
                        let mut effective = requested_mask;
                        if this.match_scope == workspace::MatchScope::Configured
                            && !this.settings.overwrite_existing_tags
                            && let Some(current) = this.library_track(&path)
                        {
                            for (i, f) in MetadataField::ALL.into_iter().enumerate() {
                                effective[i] &= f.value(&current.metadata).trim().is_empty();
                            }
                        }
                        let staged = matching::stage_candidate(
                            &metadata,
                            effective,
                            &source_label,
                            &mut this.library_fields,
                            &mut this.field_sources,
                        );
                        for (i, field) in MetadataField::ALL.into_iter().enumerate() {
                            if staged.contains(&field) {
                                this.draft_matched_values[i] =
                                    Some(field.value(&metadata).to_owned());
                                this.draft_force_fields[i] =
                                    matches!(this.match_scope, workspace::MatchScope::Single(_));
                            }
                        }
                        for (field, input) in [
                            (MetadataField::Title, this.title_input.clone()),
                            (MetadataField::Artist, this.artist_input.clone()),
                            (MetadataField::Album, this.album_input.clone()),
                            (MetadataField::Lyrics, this.lyrics_input.clone()),
                            (MetadataField::AlbumArtist, this.extra_tag_inputs[0].clone()),
                            (MetadataField::Genre, this.extra_tag_inputs[1].clone()),
                            (MetadataField::Year, this.extra_tag_inputs[2].clone()),
                            (MetadataField::TrackNumber, this.extra_tag_inputs[3].clone()),
                        ]
                        .into_iter()
                        .chain(
                            MetadataField::EXTRA_INPUTS
                                .into_iter()
                                .zip(this.extra_tag_inputs.iter().cloned()),
                        ) {
                            if staged.contains(&field) {
                                input.update(cx, |state, cx| {
                                    state.set_value(field.value(&metadata).to_owned(), window, cx)
                                });
                            }
                        }
                        if staged.contains(&MetadataField::Cover) {
                            this.set_draft_cover(metadata.cover);
                        }
                        this.chosen_candidate = Some(index);
                        this.show_candidates = false;
                        this.match_source_menu_open = false;
                        this.close_overlay(crate::overlays::Overlay::MatchPicker, cx);
                        this.status = if staged.is_empty() {
                            "按设置保留已有标签，或此候选没有可用字段；可以直接手动编辑。".into()
                        } else if warnings.is_empty() {
                            "候选已载入；检查待写入字段后保存。来源缺失的值已保留。".into()
                        } else {
                            format!("候选部分载入；{}。缺失字段保留原值。", warnings.join("；"))
                        };
                    }
                    Ok(Err(e)) => this.status = e.to_string(),
                    Err(_) => this.status = "候选载入任务退出".into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn apply_library_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.matching_busy {
            return;
        }
        let paths: Vec<_> = self.selected_paths.iter().cloned().collect();
        if paths.is_empty() {
            self.status = "先勾选至少一首歌曲".into();
            cx.notify();
            return;
        }
        let metadata = self.draft_metadata(cx);
        let mask = if self.lyric_editor_open {
            self.library_fields
        } else {
            self.draft_field_mask(cx)
        };
        let fields: Vec<_> = MetadataField::ALL
            .into_iter()
            .zip(mask)
            .filter_map(|(f, on)| on.then_some(f))
            .collect();
        if fields.is_empty() {
            self.status = "请勾选要修改的标签字段".into();
            cx.notify();
            return;
        }
        if fields.contains(&MetadataField::Lyrics)
            && !metadata.lyrics.is_empty()
            && let Err(e) = lyrics::validate_source(&metadata.lyrics)
        {
            self.status = e.to_string();
            cx.notify();
            return;
        }
        let settings = self.settings.clone();
        let mut configured = Vec::new();
        let mut direct = Vec::new();
        for (i, field) in MetadataField::ALL
            .into_iter()
            .enumerate()
            .filter(|(_, f)| fields.contains(f))
        {
            if self.field_sources[i].is_some()
                && !self.draft_force_fields[i]
                && self.draft_matched_values[i].as_deref() == Some(field.value(&metadata))
            {
                configured.push(field)
            } else {
                direct.push(field)
            }
        }
        let submitted = metadata.clone();
        let index = self.library_index.clone();
        self.matching_busy = true;
        let task = self.runtime.spawn_blocking(move || {
            let mut updated = Vec::new();
            let mut skipped = 0;
            let mut errors = Vec::new();
            let mut ledger = watcher::Ledger::load();
            for path in paths {
                let result = matching::write_mixed_metadata(
                    &path,
                    &metadata,
                    &configured,
                    &direct,
                    &settings,
                );
                match result {
                    Ok(0) => {
                        skipped += 1;
                    }
                    Ok(_) => {
                        ledger.record(&path);
                        if let Ok(track) = library::read_track(&path) {
                            if let Ok(meta) = std::fs::metadata(&path) {
                                let modified = meta
                                    .modified()
                                    .ok()
                                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                    .map(|d| d.as_nanos())
                                    .unwrap_or(0);
                                crate::index::store_track(
                                    index.as_ref(),
                                    &path,
                                    meta.len(),
                                    modified,
                                    &track,
                                );
                            }
                            let saved_cover =
                                mask[8].then(|| library::read_cover(&path).ok()).flatten();
                            updated.push((track, saved_cover));
                        }
                    }
                    Err(e) => errors.push(format!("{}：{e}", path.display())),
                }
            }
            let _ = ledger.save();
            (updated, skipped, errors)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.matching_busy = false;
                match result {
                    Ok((updated, skipped, errors)) => {
                        this.watch_report = format!(
                            "已写入 {} 首歌曲 · {} 首保留 · {} 首失败{}",
                            updated.len(),
                            skipped,
                            errors.len(),
                            if errors.is_empty() {
                                String::new()
                            } else {
                                format!("\n{}", errors.join("\n"))
                            }
                        );
                        for (track, saved_cover) in updated {
                            if this.selected_library_path.as_ref() == Some(&track.path)
                                && (mask[6] || mask[21])
                            {
                                // Year and full date share a timestamp in ID3v2/MP4.
                                // Reflect its read-back value without losing edits made during saving.
                                for (input, field) in this
                                    .extra_tag_inputs
                                    .iter()
                                    .zip(MetadataField::EXTRA_INPUTS)
                                {
                                    if matches!(
                                        field,
                                        MetadataField::Year | MetadataField::ReleaseDate
                                    ) && input.read(cx).value().as_str()
                                        == field.value(&submitted)
                                    {
                                        input.update(cx, |input, cx| {
                                            input.set_value(
                                                field.value(&track.metadata).to_owned(),
                                                window,
                                                cx,
                                            )
                                        });
                                    }
                                }
                            }
                            if let Some(cover) = saved_cover
                                && this.selected_library_path.as_ref() == Some(&track.path)
                            {
                                this.draft_original_cover = cover;
                            }
                            this.insert_library_cache(track);
                        }
                        if errors.is_empty() {
                            for (i, saved) in mask.into_iter().enumerate() {
                                if saved {
                                    this.library_fields[i] = false;
                                    this.field_sources[i] = None;
                                    this.draft_matched_values[i] = None;
                                    this.draft_force_fields[i] = false;
                                }
                            }
                        }
                        this.status = this.watch_report.clone();
                    }
                    Err(_) => this.status = "写入任务退出".into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn save_lyric_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_audition_lyric_document();
        if self.matching_busy {
            return;
        }
        let fields = self.library_fields;
        let matched = self.editor_matching;
        self.library_fields = [false; 22];
        self.library_fields[3] = true;
        self.editor_matching = false;
        let source = self.field_sources[3].take();
        self.apply_library_fields(window, cx);
        self.field_sources[3] = source;
        self.library_fields = fields;
        self.editor_matching = matched;
    }
    pub(crate) fn lyric_select_line(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lyric_select_line_inner(index, true, window, cx);
    }
    pub(crate) fn lyric_select_line_without_scroll(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lyric_select_line_inner(index, false, window, cx);
    }
    fn lyric_select_line_inner(
        &mut self,
        index: usize,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line) = self.lyric_document.lines.get(index) else {
            return;
        };
        self.lyric_line = index;
        self.lyric_line_id = Some(line.id);
        self.lyric_word = self
            .lyric_document
            .clamp_word(self.lyric_line, self.lyric_word);
        if self.lyric_word_line.is_some_and(|id| id != line.id) {
            self.lyric_word = 0;
        }
        self.lyric_word_line = Some(line.id);
        for (input, value) in [
            (
                &self.lyric_end,
                line.end_ms.map(lyrics::format_time).unwrap_or_default(),
            ),
            (&self.lyric_translation, line.translation.clone()),
            (&self.lyric_romanization, line.romanization.clone()),
            (&self.lyric_voice, line.voice.clone()),
        ] {
            input.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        if reveal {
            self.scrollers.lyrics.scroll_to_reveal_item(index);
        }
        self.lyric_time.update(cx, |state, cx| {
            state.set_value(
                line.time_ms.map(lyrics::format_time).unwrap_or_default(),
                window,
                cx,
            )
        });
        self.lyric_text.update(cx, |state, cx| {
            state.set_value(line.text.clone(), window, cx)
        });
        self.lyric_word_select(self.lyric_word, window, cx);
        cx.notify();
    }
}

impl MusicDesk {
    /// Updates the raw source after an in-place document edit without reparsing:
    /// the edited `lyric_document` stays authoritative and keeps its line ids.
    pub(crate) fn replace_lyric_source_keeping_document(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_audition_lyric_document();
        let previous = self.lyrics_input.read(cx).value().to_string();
        if previous == text {
            return;
        }
        *self.scrollers.lyric_layout.borrow_mut() = None;
        let anchor =
            self.lyric_document
                .lines
                .get(self.lyric_line)
                .map(|line| edit_journal::LineAnchor {
                    time_ms: line.time_ms,
                    text: line.text.clone(),
                });
        self.lyric_journal.record(&previous, &text, anchor);
        self.lyrics_input
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }
    pub(crate) fn replace_lyric_source(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.lyrics_input.read(cx).value().to_string();
        if previous == text {
            return;
        }
        *self.scrollers.lyric_layout.borrow_mut() = None;
        let anchor =
            self.lyric_document
                .lines
                .get(self.lyric_line)
                .map(|line| edit_journal::LineAnchor {
                    time_ms: line.time_ms,
                    text: line.text.clone(),
                });
        self.lyric_journal.record(&previous, &text, anchor);
        let mut document = lyrics::Document::parse(&text);
        document.carry_ids_from(&self.lyric_document);
        self.lyric_document = document;
        self.sync_audition_lyric_document();
        self.lyric_line = self
            .lyric_line_id
            .and_then(|id| self.lyric_document.line_index(id))
            .unwrap_or_else(|| {
                self.lyric_line
                    .min(self.lyric_document.lines.len().saturating_sub(1))
            });
        self.lyric_line_id = self.lyric_document.line_id(self.lyric_line);
        self.lyric_word = self
            .lyric_document
            .clamp_word(self.lyric_line, self.lyric_word);
        self.lyric_word_line = self.lyric_line_id;
        self.lyrics_input
            .update(cx, |s, cx| s.set_value(text, window, cx));
    }
    pub(crate) fn undo_lyric_edit(
        &mut self,
        redo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut text = self.lyrics_input.read(cx).value().to_string();
        let step = if redo {
            self.lyric_journal.redo(&mut text)
        } else {
            self.lyric_journal.undo(&mut text)
        };
        let Some(step) = step else {
            return;
        };
        *self.scrollers.lyric_layout.borrow_mut() = None;
        let previous_document = std::mem::take(&mut self.lyric_document);
        self.lyric_document = lyrics::Document::parse(&text);
        self.lyric_document.carry_ids_from(&previous_document);
        self.sync_audition_lyric_document();
        self.lyric_converted = false;
        self.lyric_capture_last = None;
        self.lyrics_input
            .update(cx, |s, cx| s.set_value(text, window, cx));
        // Prefer the sentence the edit was made on: undo restores text in which
        // the line still carries the recorded time and wording.
        let anchor_line = step.anchor().and_then(|anchor| {
            self.lyric_document
                .lines
                .iter()
                .position(|line| line.time_ms == anchor.time_ms && line.text == anchor.text)
        });
        let target_line = anchor_line
            .or_else(|| {
                self.lyric_line_id
                    .and_then(|id| self.lyric_document.line_index(id))
            })
            .unwrap_or_else(|| {
                self.lyric_line
                    .min(self.lyric_document.lines.len().saturating_sub(1))
            });
        self.lyric_select_line(target_line, window, cx);
        self.lyric_word_select(self.lyric_word, window, cx);
        if self.lyric_mode == lyrics::Mode::Structure {
            self.lyric_structure_select(self.lyric_structure_node, window, cx);
        }
        cx.notify();
    }
    pub(crate) fn finish_lyric_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((line, word)) = self.lyric_capture_last.take() else {
            return;
        };
        let Some(p) = self.lyric_playback() else {
            return;
        };
        let time = (p.sink.get_pos().as_millis() as u64)
            .saturating_add_signed(-((self.lyric_latency as f32 * self.lyric_speed) as i64));
        if let Some(l) = self.lyric_document.lines.get_mut(line) {
            if let Some(index) = word {
                if let Some(w) = l.words.get_mut(index) {
                    w.end = time.max(w.start);
                }
                if index + 1 == l.words.len() {
                    l.end_ms = Some(time.max(l.time_ms.unwrap_or(0)));
                }
            } else {
                l.end_ms = Some(time.max(l.time_ms.unwrap_or(0)));
            }
        }
        self.sync_lyric_document(window, cx);
        self.lyric_select_line(self.lyric_line, window, cx);
        self.lyric_word_select(self.lyric_word, window, cx);
    }
    pub(crate) fn stamp_current_lyric(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(playback) = self.lyric_playback() else {
            self.status = "请先播放本地音频".into();
            cx.notify();
            return;
        };
        let time = (playback.sink.get_pos().as_millis() as u64)
            .saturating_add_signed(-((self.lyric_latency as f32 * self.lyric_speed) as i64));
        self.finish_lyric_capture(window, cx);
        if self.lyric_word_capture {
            self.lyric_capture_last = Some((self.lyric_line, Some(self.lyric_word)));
            self.lyric_document.prepare_words(self.lyric_line);
            if let Some(l) = self.lyric_document.lines.get_mut(self.lyric_line)
                && let Some(w) = l.words.get_mut(self.lyric_word)
            {
                w.start = time;
                w.end = w.end.max(time);
                if self.lyric_word > 0 {
                    l.words[self.lyric_word - 1].end = time;
                }
                if self.lyric_word == 0 {
                    l.time_ms = Some(time);
                }
                self.lyric_word += 1;
                if self.lyric_word >= l.words.len() {
                    l.end_ms = Some(time.max(l.words.last().unwrap().end));
                    self.lyric_word = 0;
                    self.lyric_line =
                        (self.lyric_line + 1).min(self.lyric_document.lines.len() - 1);
                }
            }
            self.sync_lyric_document(window, cx);
            self.lyric_select_line(self.lyric_line, window, cx);
            self.lyric_word_select(self.lyric_word, window, cx);
        } else {
            self.lyric_capture_last = Some((self.lyric_line, None));
            if let Some(l) = self.lyric_document.lines.get_mut(self.lyric_line) {
                let delta = time as i64 - l.time_ms.unwrap_or(time) as i64;
                for w in &mut l.words {
                    w.start = w.start.saturating_add_signed(delta);
                    w.end = w.end.saturating_add_signed(delta);
                }
                l.time_ms = Some(time);
            }
            self.sync_lyric_document(window, cx);
            self.lyric_select_line(
                (self.lyric_line + 1).min(self.lyric_document.lines.len().saturating_sub(1)),
                window,
                cx,
            );
        }
    }
}

#[cfg(test)]
mod index_hydration_tests {
    use super::indexed_track_from_row;
    use crate::index::IndexedTrack;
    use std::path::PathBuf;

    #[test]
    fn an_index_row_becomes_a_read_only_track_with_its_flags() {
        let row = IndexedTrack {
            path: PathBuf::from("D:/Music/夜航.mp3"),
            title: "夜航".into(),
            artist: "远山与风".into(),
            album: "玻璃窗外的音乐".into(),
            duration_seconds: 213,
            writable: true,
            has_cover: true,
        };
        let track = indexed_track_from_row(row);
        assert_eq!(track.metadata.title, "夜航");
        assert_eq!(track.metadata.artist, "远山与风");
        assert_eq!(track.duration_seconds, 213);
        assert!(track.writable);
        assert!(track.metadata.has_cover);
        assert!(
            track.metadata.cover.is_none(),
            "cached rows carry no image bytes"
        );
    }
}
