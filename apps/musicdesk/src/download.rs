use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::{Client, Url, header::CONTENT_LENGTH};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    fs::{self, OpenOptions},
    io::{AsyncSeekExt, AsyncWriteExt},
};

use crate::domain::{DownloadDescriptor, Song, safe_filename};

#[derive(Clone)]
pub struct DownloadManager {
    client: Client,
    limit: Arc<AtomicUsize>,
    active: Arc<AtomicUsize>,
    connections: Arc<AtomicUsize>,
}

impl DownloadManager {
    pub fn new(max_parallel: usize) -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(12))
                .build()?,
            limit: Arc::new(AtomicUsize::new(max_parallel.clamp(1, 8))),
            active: Arc::new(AtomicUsize::new(0)),
            connections: Arc::new(AtomicUsize::new(1)),
        })
    }

    pub fn configure(&self, parallel: usize, connections: usize) {
        self.limit.store(parallel.clamp(1, 8), Ordering::Relaxed);
        self.connections
            .store(connections.clamp(1, 4), Ordering::Relaxed);
    }
    pub async fn acquire(&self, cancel: &std::sync::atomic::AtomicBool) -> Result<TaskPermit> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                bail!("已取消");
            }
            let active = self.active.load(Ordering::Relaxed);
            if active < self.limit.load(Ordering::Relaxed)
                && self
                    .active
                    .compare_exchange(active, active + 1, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                return Ok(TaskPermit(self.active.clone()));
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }
    #[cfg(test)]
    pub async fn download(
        &self,
        descriptor: &DownloadDescriptor,
        directory: &Path,
        cancel: &std::sync::atomic::AtomicBool,
        on_progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<PathBuf> {
        let _permit = self.acquire(cancel).await?;
        self.transfer(descriptor, directory, cancel, on_progress)
            .await
    }
    pub async fn transfer(
        &self,
        descriptor: &DownloadDescriptor,
        directory: &Path,
        cancel: &std::sync::atomic::AtomicBool,
        on_progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<PathBuf> {
        let mut cancel_poll = tokio::time::interval(Duration::from_millis(150));
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            bail!("已取消");
        }
        let url = Url::parse(&descriptor.url).context("下载链接无效")?;
        if !matches!(url.scheme(), "https" | "http") {
            bail!("下载链接必须使用 HTTP 或 HTTPS");
        }
        fs::create_dir_all(directory)
            .await
            .context("创建下载目录失败")?;
        let file_name = safe_filename(&descriptor.song, &descriptor.format);
        let (destination, temporary, mut output) = reserve_path(directory, &file_name).await?;

        let result = async {
            let mut response = self.full_response(url.clone(), cancel).await?;
            let total = response
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|header| header.to_str().ok())
                .and_then(|length| length.parse::<u64>().ok());
            let connections = self.connections.load(Ordering::Relaxed);
            let validator = response
                .headers()
                .get(reqwest::header::ETAG)
                .filter(|v| !v.as_bytes().starts_with(b"W/"))
                .or_else(|| response.headers().get(reqwest::header::LAST_MODIFIED))
                .cloned();
            if connections > 1
                && total.is_some_and(|n| n >= 8 * 1024 * 1024)
                && response
                    .headers()
                    .get(reqwest::header::ACCEPT_RANGES)
                    .is_some_and(|v| v == "bytes")
                && let Some(validator) = validator
            {
                let total = total.unwrap();
                drop(response);
                output.set_len(total).await?;
                let segmented = self
                    .segmented(
                        &descriptor.url,
                        &temporary,
                        total,
                        connections,
                        validator,
                        cancel,
                        &on_progress,
                    )
                    .await;
                if segmented.is_ok() {
                    if cancel.load(Ordering::Relaxed) {
                        bail!("已取消");
                    }
                    return Ok(());
                }
                if cancel.load(Ordering::Relaxed) {
                    bail!("已取消");
                }
                output.set_len(0).await?;
                output.seek(std::io::SeekFrom::Start(0)).await?;
                response = self.full_response(url, cancel).await?;
            }
            let total = response.content_length();
            on_progress(0, total);
            let mut last_report = std::time::Instant::now();
            let mut stream = response.bytes_stream();
            let mut last_chunk = std::time::Instant::now();
            let mut received = 0_u64;
            loop {
                let chunk = tokio::select! {
                    chunk = stream.next() => chunk,
                    _ = cancel_poll.tick() => {
                        if cancel.load(Ordering::Relaxed) { bail!("已取消"); }
                        if last_chunk.elapsed() >= Duration::from_secs(30) {
                            bail!("下载源长时间没有响应，请重试");
                        }
                        continue;
                    }
                };
                let Some(chunk) = chunk else {
                    break;
                };
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    bail!("已取消");
                }
                let chunk = chunk.context("下载中断，请重试")?;
                last_chunk = std::time::Instant::now();
                output.write_all(&chunk).await.context("写入下载文件失败")?;
                received = received.saturating_add(chunk.len() as u64);
                if last_report.elapsed() >= std::time::Duration::from_millis(100) {
                    on_progress(received, total);
                    last_report = std::time::Instant::now();
                }
            }
            on_progress(received, total);
            if let Some(total) = total
                && total != received
            {
                bail!("下载文件不完整，请重试");
            }
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                bail!("已取消");
            }
            if received == 0 {
                bail!("下载源返回了空文件");
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;

        // Tokio files may still have buffered writes. Finish them and close the Windows
        // handle before either renaming or removing the temporary file.
        let flushed = output.flush().await;
        drop(output);
        let result = result.and(flushed.map_err(anyhow::Error::from));
        if let Err(error) = result {
            remove_partial(&temporary).await;
            return Err(error);
        }
        if let Err(error) = fs::rename(&temporary, &destination).await {
            remove_partial(&temporary).await;
            return Err(error).context("保存下载文件失败");
        }
        Ok(destination)
    }

    async fn full_response(
        &self,
        url: Url,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<reqwest::Response> {
        let request = self
            .client
            .get(url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .timeout(Duration::from_secs(600))
            .send();
        tokio::pin!(request);
        let mut poll = tokio::time::interval(Duration::from_millis(150));
        loop {
            tokio::select! {
                response = &mut request => return response.map_err(|e| e.without_url()).context("连接下载源失败")?
                    .error_for_status().map_err(|e| e.without_url()).context("下载源返回错误"),
                _ = poll.tick() => if cancel.load(Ordering::Relaxed) { bail!("已取消"); }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    async fn segmented(
        &self,
        url: &str,
        path: &Path,
        total: u64,
        connections: usize,
        validator: reqwest::header::HeaderValue,
        cancel: &std::sync::atomic::AtomicBool,
        progress: &(impl Fn(u64, Option<u64>) + Send + Sync),
    ) -> Result<()> {
        use futures_util::stream;
        let received = std::sync::Mutex::new(0u64);
        let aborted = std::sync::atomic::AtomicBool::new(false);
        // Drain every segment before truncating on fallback: outstanding file writes must finish.
        let results: Vec<Result<()>> = stream::iter(0..connections).map(|index| {
            let received = &received;
            let aborted = &aborted;
            let validator = validator.clone();
            async move {
                let result = async {
                    let start = total * index as u64 / connections as u64;
                    let end = total * (index + 1) as u64 / connections as u64 - 1;
                    let request = self.client.get(url).header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                        .header(reqwest::header::IF_RANGE, validator.clone())
                        .header(reqwest::header::ACCEPT_ENCODING, "identity").timeout(Duration::from_secs(600)).send();
                    tokio::pin!(request);
                    let mut poll = tokio::time::interval(Duration::from_millis(150));
                    let response = loop { tokio::select! {
                        result = &mut request => break result.map_err(|e| e.without_url())?,
                        _ = poll.tick() => if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) { bail!("分段已停止"); }
                    }};
                    let expected = format!("bytes {start}-{end}/{total}");
                    if response.status() != reqwest::StatusCode::PARTIAL_CONTENT
                        || response.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v| v.to_str().ok()) != Some(expected.as_str())
                        || !(response.headers().get(reqwest::header::ETAG) == Some(&validator) || response.headers().get(reqwest::header::LAST_MODIFIED) == Some(&validator))
                        || response.headers().get(reqwest::header::CONTENT_ENCODING).is_some_and(|v| v != "identity") {
                        bail!("源站未正确支持分段请求");
                    }
                    let mut file = OpenOptions::new().write(true).open(path).await?;
                    file.seek(std::io::SeekFrom::Start(start)).await?;
                    let transfer = async {
                        let mut stream = response.bytes_stream();
                        let mut bytes = 0;
                        let mut last = std::time::Instant::now();
                        let mut last_chunk = std::time::Instant::now();
                        loop {
                            let next = tokio::select! {
                                chunk = stream.next() => chunk,
                                _ = poll.tick() => {
                                    if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) { bail!("分段已停止"); }
                                    if last_chunk.elapsed() >= Duration::from_secs(30) { bail!("分段连接超时"); }
                                    continue;
                                }
                            };
                            let Some(chunk) = next else { break; };
                            let chunk = chunk.map_err(|e| e.without_url())?;
                            last_chunk = std::time::Instant::now();
                            bytes += chunk.len() as u64;
                            if bytes > end - start + 1 { bail!("分段大小不正确"); }
                            file.write_all(&chunk).await?;
                            let mut current = received.lock().unwrap_or_else(|e| e.into_inner());
                            *current += chunk.len() as u64;
                            if last.elapsed() >= Duration::from_millis(150) { progress(*current, Some(total)); last = std::time::Instant::now(); }
                        }
                        if bytes != end - start + 1 { bail!("分段文件不完整"); }
                        Ok(())
                    }.await;
                    let flushed = file.flush().await;
                    transfer?;
                    flushed?;
                    Ok(())
                }.await;
                if result.is_err() { aborted.store(true, Ordering::Relaxed); }
                result
            }
        }).buffer_unordered(connections).collect().await;
        for result in results {
            result?;
        }

        progress(total, Some(total));
        Ok(())
    }
}

pub struct TaskPermit(Arc<AtomicUsize>);
impl Drop for TaskPermit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Removes a temporary download file, retrying briefly: on Windows the last
/// handle (often an antivirus scanner) can close a moment after our own writes.
async fn remove_partial(path: &Path) {
    for attempt in 0..6 {
        match fs::remove_file(path).await {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 5 => {
                tokio::time::sleep(Duration::from_millis(20 * (attempt + 1))).await;
            }
            Err(_) => return,
        }
    }
}
async fn reserve_path(
    directory: &Path,
    file_name: &str,
) -> Result<(PathBuf, PathBuf, tokio::fs::File)> {
    let source = Path::new(file_name);
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("music");
    let ext = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("mp3");
    for suffix in 1..u32::MAX {
        let name = if suffix == 1 {
            file_name.to_owned()
        } else {
            format!("{stem} ({suffix}).{ext}")
        };
        let destination = directory.join(name);
        if fs::try_exists(&destination).await? {
            continue;
        }
        let temporary = destination.with_extension(format!("{ext}.part"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .await
        {
            Ok(file) => return Ok((destination, temporary, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    bail!("找不到可用的文件名")
}

#[derive(Clone, Debug)]
pub struct QueueItem {
    pub transferring: bool,
    pub song: Song,
    pub quality: String,
    pub status: String,
    pub received: u64,
    pub total: Option<u64>,
    pub done: bool,
    pub failed: bool,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub path: Option<PathBuf>,
}
pub fn active_count(items: &[QueueItem]) -> usize {
    items
        .iter()
        .filter(|item| item.transferring && !item.done && !item.failed)
        .count()
}
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1048576.)
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Song;

    #[tokio::test]
    async fn reserves_unique_sibling_names_without_clobbering() {
        let dir = unique_temp_dir("musicdesk");
        fs::create_dir_all(&dir).await.unwrap();
        let song = Song {
            provider_id: "chksz",
            platform: "qq",
            source_name: "QQ 音乐",
            id: "1".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        let a = reserve_path(&dir, &safe_filename(&song, "mp3"))
            .await
            .unwrap();
        drop(a.2);
        let b = reserve_path(&dir, &safe_filename(&song, "mp3"))
            .await
            .unwrap();
        assert_eq!(b.0.file_name().unwrap(), "Track-Artist (2).mp3");
        drop(b.2);
        fs::remove_dir_all(dir).await.unwrap();
    }

    #[tokio::test]
    async fn download_reports_actual_bytes_and_cleans_cancelled_files() {
        use std::sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        };
        use tokio::{io::AsyncReadExt, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let _ = socket.read(&mut request).await;
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 8192\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                for _ in 0..8 {
                    if socket.write_all(&[1; 1024]).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(35)).await;
                }
            }
        });
        let song = Song {
            provider_id: "test",
            platform: "qq",
            source_name: "test",
            id: "1".into(),
            title: "test".into(),
            artist: "artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        let descriptor = DownloadDescriptor {
            url: format!("http://{address}/audio"),
            format: "mp3".into(),
            song,
            embedded_lyrics: None,
            size_bytes: None,
        };
        let manager = DownloadManager::new(1).unwrap();
        let dir = unique_temp_dir("musicdesk-stream");
        let events = Mutex::new(Vec::new());
        let path = manager
            .download(&descriptor, &dir, &AtomicBool::new(false), |r, t| {
                events.lock().unwrap().push((r, t))
            })
            .await
            .unwrap();
        assert_eq!(fs::metadata(&path).await.unwrap().len(), 8192);
        assert_eq!(events.lock().unwrap().last(), Some(&(8192, Some(8192))));
        assert!(events.lock().unwrap().len() > 2);
        let cancel = AtomicBool::new(false);
        assert!(
            manager
                .download(&descriptor, &dir, &cancel, |r, _| {
                    if r > 0 {
                        cancel.store(true, Ordering::Relaxed);
                    }
                })
                .await
                .is_err()
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        server.await.unwrap();
        fs::remove_dir_all(dir).await.unwrap();
    }

    async fn range_server(
        broken: bool,
        advertised: bool,
        short: bool,
    ) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        use tokio::{io::AsyncReadExt, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let ranges = Arc::new(AtomicUsize::new(0));
        let observed = ranges.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let observed = observed.clone();
                tokio::spawn(async move {
                    let mut request = vec![0u8; 4096];
                    let n = socket.read(&mut request).await.unwrap();
                    let request = String::from_utf8_lossy(&request[..n]).to_lowercase();
                    let total = 8 * 1024 * 1024u64;
                    let range = request
                        .lines()
                        .find_map(|line| line.strip_prefix("range: bytes="))
                        .and_then(|v| v.trim().split_once('-'))
                        .map(|(a, b)| (a.parse::<u64>().unwrap(), b.parse::<u64>().unwrap()));
                    if range.is_some() {
                        observed.fetch_add(1, Ordering::Relaxed);
                    }
                    let (start, end) = if broken {
                        (0, total - 1)
                    } else {
                        range.unwrap_or((0, total - 1))
                    };
                    let status = if range.is_some() && !broken {
                        "206 Partial Content"
                    } else {
                        "200 OK"
                    };
                    let content_range = if range.is_some() && !broken {
                        format!("Content-Range: bytes {start}-{end}/{total}\r\n")
                    } else {
                        String::new()
                    };
                    let accept = if advertised {
                        "Accept-Ranges: bytes\r\n"
                    } else {
                        ""
                    };
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{accept}ETag: \"test-audio\"\r\n{content_range}Connection: close\r\n\r\n",
                        end - start + 1
                    );
                    if socket.write_all(header.as_bytes()).await.is_err() {
                        return;
                    }
                    let body_end = if short && range.is_some() {
                        (start + 1023).min(end)
                    } else {
                        end
                    };
                    let mut offset = start;
                    while offset <= body_end {
                        let length = (body_end - offset + 1).min(65536);
                        let bytes: Vec<u8> =
                            (offset..offset + length).map(|i| (i % 251) as u8).collect();
                        if socket.write_all(&bytes).await.is_err() {
                            return;
                        }
                        offset += length;
                    }
                });
            }
        });
        (format!("http://{address}/audio"), ranges, task)
    }
    async fn verify_ranges(broken: bool, advertised: bool, short: bool) {
        let (url, ranges, server) = range_server(broken, advertised, short).await;
        let manager = DownloadManager::new(2).unwrap();
        manager.configure(2, 4);
        let descriptor = DownloadDescriptor {
            url,
            format: "flac".into(),
            embedded_lyrics: None,
            size_bytes: None,
            song: Song {
                provider_id: "test",
                platform: "test",
                source_name: "test",
                id: "1".into(),
                title: "ranges".into(),
                artist: "artist".into(),
                album: String::new(),
                duration_seconds: None,
                cover_url: None,
            },
        };
        let dir = unique_temp_dir("musicdesk-range");
        let events = std::sync::Mutex::new(Vec::new());
        let path = tokio::time::timeout(
            Duration::from_secs(20),
            manager.download(
                &descriptor,
                &dir,
                &std::sync::atomic::AtomicBool::new(false),
                |r, t| {
                    events.lock().unwrap().push((r, t));
                },
            ),
        )
        .await
        .unwrap()
        .unwrap();
        let bytes = fs::read(&path).await.unwrap();
        assert_eq!(bytes.len(), 8 * 1024 * 1024);
        assert!(bytes.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
        assert_eq!(
            events.lock().unwrap().last(),
            Some(&(bytes.len() as u64, Some(bytes.len() as u64)))
        );
        if advertised {
            assert!(ranges.load(Ordering::Relaxed) > 0);
        } else {
            assert_eq!(ranges.load(Ordering::Relaxed), 0);
        }
        assert!(
            partial_files(&dir).is_empty(),
            "partial files left: {:?}",
            partial_files(&dir)
        );
        assert!(path.is_file(), "the downloaded file must exist");
        server.abort();
        fs::remove_dir_all(dir).await.unwrap();
    }
    #[tokio::test]
    async fn segmented_download_reassembles_exact_bytes() {
        verify_ranges(false, true, false).await;
    }
    #[tokio::test]
    async fn invalid_range_responses_fall_back_without_corrupting_file() {
        verify_ranges(true, true, false).await;
    }
    #[tokio::test]
    async fn server_without_ranges_uses_one_connection() {
        verify_ranges(false, false, false).await;
    }
    #[tokio::test]
    async fn incomplete_segments_are_drained_before_full_download_fallback() {
        verify_ranges(false, true, true).await;
    }
    #[tokio::test]
    async fn cancelled_segmented_download_cleans_partial_file() {
        let (url, _, server) = range_server(false, true, false).await;
        let manager = DownloadManager::new(1).unwrap();
        manager.configure(1, 4);
        let descriptor = DownloadDescriptor {
            url,
            format: "mp3".into(),
            embedded_lyrics: None,
            size_bytes: None,
            song: Song {
                provider_id: "test",
                platform: "test",
                source_name: "test",
                id: "1".into(),
                title: "cancel".into(),
                artist: "artist".into(),
                album: String::new(),
                duration_seconds: None,
                cover_url: None,
            },
        };
        let dir = unique_temp_dir("musicdesk-range-cancel");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        assert!(
            manager
                .download(&descriptor, &dir, &cancel, |r, _| {
                    if r > 0 {
                        cancel.store(true, Ordering::Relaxed);
                    }
                })
                .await
                .is_err()
        );
        // Only our own artifacts matter: other processes (antivirus, indexers)
        // can drop unrelated temporary files into the download directory.
        let partial = partial_files(&dir);
        assert!(
            partial.is_empty(),
            "partial files in {}: {partial:?}",
            dir.display()
        );
        let destination = dir.join(crate::domain::safe_filename(&descriptor.song, "mp3"));
        assert!(
            !destination.exists(),
            "a cancelled download must not keep a finished file"
        );
        server.abort();
        fs::remove_dir_all(dir).await.unwrap();
    }
    #[tokio::test]
    async fn concurrency_changes_do_not_create_a_second_pool() {
        let manager = DownloadManager::new(2).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let a = manager.acquire(&cancel).await.unwrap();
        let b = manager.acquire(&cancel).await.unwrap();
        manager.configure(1, 1);
        drop(a);
        assert!(
            tokio::time::timeout(Duration::from_millis(200), manager.acquire(&cancel))
                .await
                .is_err()
        );
        drop(b);
        let c = manager.acquire(&cancel).await.unwrap();
        manager.configure(2, 1);
        let d = manager.acquire(&cancel).await.unwrap();
        assert_eq!(manager.active.load(Ordering::Relaxed), 2);
        drop((c, d));
        assert_eq!(manager.active.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn sidebar_count_excludes_waiting_tagging_completed_and_failed_items() {
        let song = Song {
            provider_id: "test",
            platform: "qq",
            source_name: "test",
            id: "1".into(),
            title: "test".into(),
            artist: "artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        let task = QueueItem {
            song,
            quality: "flac".into(),
            status: String::new(),
            transferring: false,
            received: 0,
            total: None,
            done: false,
            failed: false,
            cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            path: None,
        };
        let mut tasks = vec![task.clone(), task.clone(), task.clone(), task.clone()];
        tasks[0].transferring = true;
        tasks[1].transferring = true;
        tasks[1].done = true;
        tasks[2].transferring = true;
        tasks[2].failed = true;
        assert_eq!(active_count(&tasks), 1);
        tasks[0].transferring = false;
        assert_eq!(active_count(&tasks), 0);
    }

    /// Names of our own partial downloads (`*.part`), ignoring foreign temp files.
    fn partial_files(dir: &std::path::Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.to_ascii_lowercase().ends_with(".part"))
            .collect()
    }

    /// Unique per test: a timestamp alone repeats inside one 100ns tick, and two
    /// parallel tests sharing a directory delete each other's files.
    fn unique_temp_dir(prefix: &str) -> std::path::PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ))
    }
}
