use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::{Client, Url, header::CONTENT_LENGTH};
use std::{
    path::{Component, Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    fs::{self, OpenOptions},
    io::{AsyncSeekExt, AsyncWriteExt},
};

use crate::{
    domain::{
        DEFAULT_DOWNLOAD_TEMPLATE, DownloadDescriptor, DownloadErrorCode, DownloadOutcome,
        DownloadStatus, SizeSelectionPolicy, SizeSource, Song, TrackQualityOption,
        download_relative_path, native_quality, quality_rank,
    },
    provider::ChkszProvider,
    settings::DownloadFolderMode,
};

#[cfg(test)]
use crate::domain::safe_filename;

type Naming = (String, DownloadFolderMode);

fn relative_path(descriptor: &DownloadDescriptor, quality: &str, naming: &Naming) -> PathBuf {
    download_relative_path(
        &descriptor.song,
        &descriptor.format,
        quality,
        &naming.0,
        naming.1,
    )
}

type DownloadFailure = (DownloadErrorCode, String);

struct StagedDownload {
    destination: PathBuf,
    temporary: PathBuf,
    bytes: u64,
}

impl StagedDownload {
    async fn publish(self) -> Result<PathBuf> {
        if let Err(error) = fs::rename(&self.temporary, &self.destination).await {
            remove_partial(&self.temporary).await;
            return Err(error).context("保存下载文件失败");
        }
        Ok(self.destination.clone())
    }
}

impl Drop for StagedDownload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.temporary);
    }
}

struct SizedVersion {
    option: TrackQualityOption,
    descriptor: DownloadDescriptor,
}

impl DownloadOutcome {
    fn new(song: &Song, requested_quality: &str) -> Self {
        Self {
            ok: false,
            status: DownloadStatus::Failed,
            error_code: None,
            error: None,
            path: None,
            platform: song.platform.into(),
            provider_id: song.provider_id.into(),
            song_id: song.id.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            requested_quality: requested_quality.into(),
            actual_quality: None,
            downgraded: false,
            format: None,
            bitrate: None,
            sample_rate: None,
            bit_depth: None,
            actual_bytes: None,
            estimated_bytes: None,
            size_source: SizeSource::Unknown,
            reused: false,
            skipped: false,
            candidates_checked: Vec::new(),
        }
    }

    fn saved(&mut self, path: PathBuf, bytes: u64, reused: bool) {
        self.ok = true;
        self.status = if reused {
            DownloadStatus::Reused
        } else if self.downgraded {
            DownloadStatus::Downgraded
        } else {
            DownloadStatus::Downloaded
        };
        self.reused = reused;
        self.format = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_owned);
        self.path = Some(path);
        self.actual_bytes = Some(bytes);
        self.size_source = SizeSource::FileStat;
    }
}

fn cancelled() -> DownloadFailure {
    (DownloadErrorCode::Cancelled, "已取消".into())
}

async fn while_active<T>(
    cancel: &AtomicBool,
    future: impl Future<Output = T>,
) -> std::result::Result<T, DownloadFailure> {
    tokio::pin!(future);
    let mut poll = tokio::time::interval(Duration::from_millis(150));
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        tokio::select! {
            result = &mut future => return Ok(result),
            _ = poll.tick() => {},
        }
    }
}

fn transfer_failure(error: anyhow::Error, cancel: &AtomicBool) -> DownloadFailure {
    if cancel.load(Ordering::Relaxed) {
        return cancelled();
    }
    let code = if error.downcast_ref::<std::io::Error>().is_some() {
        DownloadErrorCode::DiskWriteError
    } else if error
        .downcast_ref::<reqwest::Error>()
        .and_then(reqwest::Error::status)
        .is_some_and(|status| matches!(status.as_u16(), 401 | 403))
    {
        DownloadErrorCode::AuthOrVipRequired
    } else {
        DownloadErrorCode::NetworkError
    };
    (code, error.to_string())
}

async fn existing_download(
    directory: &Path,
    relative: &Path,
) -> std::result::Result<Option<(PathBuf, u64)>, DownloadFailure> {
    let Some(parent) = download_parent(directory, relative, false)
        .await
        .map_err(existing_failure)?
    else {
        return Ok(None);
    };
    let path = parent.join(relative.file_name().unwrap_or_default());
    match fs::symlink_metadata(&path).await {
        Ok(info) => Ok((info.is_file() && info.len() > 0).then_some((path, info.len()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err((
            DownloadErrorCode::DiskWriteError,
            format!("无法读取已有下载文件：{error}"),
        )),
    }
}

fn existing_failure(error: std::io::Error) -> DownloadFailure {
    (
        DownloadErrorCode::DiskWriteError,
        format!("无法读取已有下载文件：{error}"),
    )
}

async fn existing_in_range(
    directory: &Path,
    versions: &[SizedVersion],
    policy: &SizeSelectionPolicy,
    naming: &Naming,
) -> std::result::Result<Option<(PathBuf, u64)>, DownloadFailure> {
    let mut directories = std::collections::HashMap::<PathBuf, Vec<String>>::new();
    for version in versions {
        let relative = relative_path(&version.descriptor, &version.option.id, naming);
        if let Some(parent) = download_parent(directory, &relative, false)
            .await
            .map_err(existing_failure)?
        {
            directories.entry(parent).or_default().push(
                relative
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    let mut best = None;
    for (parent, names) in directories {
        let mut entries = fs::read_dir(parent).await.map_err(existing_failure)?;
        while let Some(entry) = entries.next_entry().await.map_err(existing_failure)? {
            let name = entry.file_name();
            if !name
                .to_str()
                .is_some_and(|name| names.iter().any(|base| same_download_name(name, base)))
            {
                continue;
            }
            let info = match fs::symlink_metadata(entry.path()).await {
                Ok(info) => info,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(existing_failure(error)),
            };
            let bytes = info.len();
            let distance = bytes.abs_diff(policy.target_bytes);
            if info.is_file()
                && bytes > 0
                && distance <= policy.tolerance_bytes
                && best.as_ref().is_none_or(|(_, other): &(PathBuf, u64)| {
                    distance < other.abs_diff(policy.target_bytes)
                })
            {
                best = Some((entry.path(), bytes));
                if distance == 0 {
                    return Ok(best);
                }
            }
        }
    }
    Ok(best)
}

fn same_download_name(name: &str, base: &str) -> bool {
    if name == base {
        return true;
    }
    let name = Path::new(name);
    let base = Path::new(base);
    name.extension() == base.extension()
        && name
            .file_stem()
            .and_then(|stem| stem.to_str())
            .zip(base.file_stem().and_then(|stem| stem.to_str()))
            .and_then(|(stem, base)| stem.strip_prefix(base))
            .and_then(|suffix| suffix.strip_prefix(" ("))
            .and_then(|suffix| suffix.strip_suffix(')'))
            .and_then(|number| number.parse::<u32>().ok())
            .is_some_and(|number| number >= 2)
}

async fn commit_download(
    outcome: &mut DownloadOutcome,
    staged: StagedDownload,
    cancel: &AtomicBool,
) -> std::result::Result<(), DownloadFailure> {
    if cancel.load(Ordering::Relaxed) {
        return Err(cancelled());
    }
    let bytes = staged.bytes;
    let path = staged
        .publish()
        .await
        .map_err(|error| transfer_failure(error, cancel))?;
    outcome.saved(path, bytes, false);
    Ok(())
}

#[derive(Clone)]
pub struct DownloadManager {
    client: Client,
    limit: Arc<AtomicUsize>,
    active: Arc<AtomicUsize>,
    connections: Arc<AtomicUsize>,
    naming: Arc<RwLock<Naming>>,
}

impl DownloadManager {
    pub fn new(max_parallel: usize) -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(12))
                .build()?,
            limit: Arc::new(AtomicUsize::new(max_parallel.clamp(1, 64))),
            active: Arc::new(AtomicUsize::new(0)),
            connections: Arc::new(AtomicUsize::new(1)),
            naming: Arc::new(RwLock::new((
                DEFAULT_DOWNLOAD_TEMPLATE.into(),
                DownloadFolderMode::Flat,
            ))),
        })
    }

    pub fn configure(&self, parallel: usize, connections: usize) {
        self.limit.store(parallel.clamp(1, 64), Ordering::Relaxed);
        self.connections
            .store(connections.clamp(1, 16), Ordering::Relaxed);
    }
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::Relaxed)
    }

    pub fn set_naming(&self, template: String, folder_mode: DownloadFolderMode) {
        *self
            .naming
            .write()
            .unwrap_or_else(|error| error.into_inner()) = (template, folder_mode);
    }

    fn naming(&self) -> Naming {
        self.naming
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn download_with_policy(
        &self,
        provider: &ChkszProvider,
        song: &Song,
        directory: &Path,
        requested_quality: &str,
        skip_existing: bool,
        allow_downgrade: bool,
        size_policy: Option<&SizeSelectionPolicy>,
        cancel: &AtomicBool,
    ) -> DownloadOutcome {
        let mut outcome = DownloadOutcome::new(song, requested_quality);
        let result = async {
            let _permit = self.acquire(cancel).await.map_err(|_| cancelled())?;
            if let Some(policy) = size_policy {
                let inspected =
                    while_active(cancel, provider.inspect_quality_versions(song, true)).await?;
                let mut versions = Vec::new();
                let mut failure = None;
                for (option, descriptor, code) in inspected {
                    if !option.is_effect || policy.allow_effects {
                        if let Some(descriptor) = descriptor {
                            versions.push(SizedVersion {
                                option: option.clone(),
                                descriptor,
                            });
                        } else if let Some(
                            code @ (DownloadErrorCode::AuthOrVipRequired
                            | DownloadErrorCode::NetworkError
                            | DownloadErrorCode::Unknown),
                        ) = code
                        {
                            failure.get_or_insert_with(|| {
                                (code, option.status_reason.clone().unwrap_or_default())
                            });
                        }
                    }
                    outcome.candidates_checked.push(option);
                }
                if versions.is_empty() {
                    return Err(failure.unwrap_or((
                        DownloadErrorCode::QualityUnavailable,
                        "该曲目没有符合音效设置的可用音质".into(),
                    )));
                }
                return self
                    .download_by_size(
                        versions,
                        directory,
                        skip_existing,
                        policy,
                        cancel,
                        &mut outcome,
                    )
                    .await;
            }
            let (descriptor, info) = while_active(
                cancel,
                provider.resolve_with_fallback(song, requested_quality, allow_downgrade),
            )
            .await??;
            let relative = relative_path(&descriptor, &info.actual_quality, &self.naming());
            if skip_existing
                && let Some((path, bytes)) = existing_download(directory, &relative).await?
            {
                if cancel.load(Ordering::Relaxed) {
                    return Err(cancelled());
                }
                outcome.saved(path, bytes, true);
                return Ok(());
            }
            outcome.actual_quality = Some(info.actual_quality);
            outcome.downgraded = info.downgraded;
            outcome.bitrate = info.bitrate;
            outcome.sample_rate = info.sample_rate;
            outcome.bit_depth = info.bit_depth;
            outcome.estimated_bytes = descriptor.size_bytes;
            let staged = self
                .stage_transfer(&descriptor, directory, &relative, cancel, |_, _| {})
                .await
                .map_err(|error| transfer_failure(error, cancel))?;
            commit_download(&mut outcome, staged, cancel).await
        }
        .await;
        if let Err((code, message)) = result {
            if code == DownloadErrorCode::SizeOutOfRange
                && size_policy.is_some_and(|policy| policy.skip_if_out_of_range)
            {
                outcome.skipped = true;
                outcome.status = DownloadStatus::Skipped;
            }
            outcome.error_code = Some(code);
            outcome.error = Some(message);
        }
        outcome
    }

    async fn download_by_size(
        &self,
        mut versions: Vec<SizedVersion>,
        directory: &Path,
        skip_existing: bool,
        policy: &SizeSelectionPolicy,
        cancel: &AtomicBool,
        outcome: &mut DownloadOutcome,
    ) -> std::result::Result<(), DownloadFailure> {
        let distance = |bytes: u64| bytes.abs_diff(policy.target_bytes);
        let within_range = |bytes| distance(bytes) <= policy.tolerance_bytes;
        let naming = self.naming();
        if skip_existing
            && let Some((path, bytes)) = while_active(
                cancel,
                existing_in_range(directory, &versions, policy, &naming),
            )
            .await??
        {
            outcome.saved(path, bytes, true);
            return Ok(());
        }
        versions.sort_by_key(|version| {
            (
                version.option.estimated_bytes.is_none(),
                version.option.estimated_bytes.map_or(0, distance),
                version.option.is_effect,
            )
        });
        let (known, unknown) = versions
            .split_at(versions.partition_point(|version| version.option.estimated_bytes.is_some()));
        let (near, far) =
            known.split_at(known.partition_point(|version| {
                version.option.estimated_bytes.is_some_and(within_range)
            }));
        let mut measured: Option<(&SizedVersion, StagedDownload)> = None;
        let mut transfer_error = None;
        let candidates = near
            .iter()
            .chain(unknown.iter().take(policy.max_probe_downloads))
            .chain(far.iter().filter(|_| !policy.skip_if_out_of_range));
        for version in candidates {
            if let (Some(bytes), Some((_, best))) = (version.option.estimated_bytes, &measured)
                && !within_range(bytes)
                && distance(bytes) >= distance(best.bytes)
            {
                break;
            }
            let relative = relative_path(&version.descriptor, &version.option.id, &naming);
            let staged = match self
                .stage_transfer(&version.descriptor, directory, &relative, cancel, |_, _| {})
                .await
            {
                Ok(staged) => staged,
                Err(error) => {
                    let failure = transfer_failure(error, cancel);
                    if matches!(
                        failure.0,
                        DownloadErrorCode::Cancelled | DownloadErrorCode::DiskWriteError
                    ) {
                        return Err(failure);
                    }
                    transfer_error = Some(failure);
                    continue;
                }
            };
            if version.option.estimated_bytes.is_none()
                && let Some(candidate) = outcome
                    .candidates_checked
                    .iter_mut()
                    .find(|option| option.id == version.option.id)
            {
                candidate.estimated_bytes = Some(staged.bytes);
                candidate.size_source = SizeSource::FileStat;
            }
            let distance_now = distance(staged.bytes);
            if measured.as_ref().is_none_or(|(other, best)| {
                (distance_now, version.option.is_effect)
                    < (distance(best.bytes), other.option.is_effect)
            }) {
                measured = Some((version, staged));
            }
            if distance_now == 0
                || (version.option.estimated_bytes.is_some()
                    && distance_now <= policy.tolerance_bytes)
            {
                break;
            }
        }
        let size_note = |bytes| {
            format!(
                "最接近的版本为 {}，超出目标 {} ± {} 的范围",
                size_text(bytes),
                size_text(policy.target_bytes),
                size_text(policy.tolerance_bytes)
            )
        };
        let Some((version, staged)) = measured else {
            if let Some(error) = transfer_error {
                return Err(error);
            }
            return Err(
                match known
                    .first()
                    .and_then(|version| version.option.estimated_bytes)
                {
                    Some(bytes) => (DownloadErrorCode::SizeOutOfRange, size_note(bytes)),
                    None => (
                        DownloadErrorCode::Unknown,
                        "候选版本大小未知，试下载预算不足".into(),
                    ),
                },
            );
        };
        if !within_range(staged.bytes) {
            let message = size_note(staged.bytes);
            if policy.skip_if_out_of_range {
                return Err(transfer_error.unwrap_or((DownloadErrorCode::SizeOutOfRange, message)));
            }
            outcome.error = Some(format!("{message}，已保留该版本"));
        }
        let song = &version.descriptor.song;
        let requested = native_quality(song, &outcome.requested_quality);
        outcome.downgraded = requested
            .as_deref()
            .and_then(quality_rank)
            .zip(quality_rank(&version.option.id))
            .is_some_and(|(requested, actual)| actual < requested);
        outcome.actual_quality = Some(version.option.id.clone());
        outcome.bitrate = version.option.bitrate;
        outcome.sample_rate = version.option.sample_rate;
        outcome.bit_depth = version.option.bit_depth;
        outcome.estimated_bytes = version.option.estimated_bytes;
        commit_download(outcome, staged, cancel).await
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
    #[cfg(test)]
    pub async fn transfer(
        &self,
        descriptor: &DownloadDescriptor,
        directory: &Path,
        cancel: &std::sync::atomic::AtomicBool,
        on_progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<PathBuf> {
        self.transfer_with_quality(descriptor, directory, "", cancel, on_progress)
            .await
    }

    pub async fn transfer_with_quality(
        &self,
        descriptor: &DownloadDescriptor,
        directory: &Path,
        quality: &str,
        cancel: &AtomicBool,
        on_progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<PathBuf> {
        let relative = relative_path(descriptor, quality, &self.naming());
        self.stage_transfer(descriptor, directory, &relative, cancel, on_progress)
            .await?
            .publish()
            .await
    }

    fn decode_data_audio(data_url: &str) -> Result<Vec<u8>> {
        const MAX_DATA_AUDIO_BYTES: usize = 192 * 1024 * 1024;
        let (metadata, data) = data_url.split_once(',').context("下载 data URL 无效")?;
        if !metadata.starts_with("audio/") {
            bail!("下载 data URL 不是音频内容");
        }
        let bytes = if metadata.split(';').any(|part| part == "base64") {
            use base64::Engine;
            let compact = data.trim();
            if compact.len() / 4 * 3 > MAX_DATA_AUDIO_BYTES + 3 {
                bail!("下载音频文件过大");
            }
            base64::engine::general_purpose::STANDARD
                .decode(compact)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(compact))
                .context("下载 data URL base64 解码失败")?
        } else {
            let mut decoded = Vec::with_capacity(data.len().min(MAX_DATA_AUDIO_BYTES));
            let encoded = data.as_bytes();
            let mut index = 0;
            while index < encoded.len() {
                if encoded[index] == b'%' {
                    let hex = std::str::from_utf8(
                        encoded
                            .get(index + 1..index + 3)
                            .context("下载 data URL 转义无效")?,
                    )?;
                    decoded.push(u8::from_str_radix(hex, 16)?);
                    index += 3;
                } else {
                    decoded.push(encoded[index]);
                    index += 1;
                }
                if decoded.len() > MAX_DATA_AUDIO_BYTES {
                    bail!("下载音频文件过大");
                }
            }
            decoded
        };
        if bytes.is_empty() || bytes.len() > MAX_DATA_AUDIO_BYTES {
            bail!("下载音频文件为空或过大");
        }
        Ok(bytes)
    }

    async fn stage_transfer(
        &self,
        descriptor: &DownloadDescriptor,
        directory: &Path,
        relative: &Path,
        cancel: &AtomicBool,
        on_progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<StagedDownload> {
        let mut cancel_poll = tokio::time::interval(Duration::from_millis(150));
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            bail!("已取消");
        }
        let data_audio = descriptor.url.strip_prefix("data:");
        let parsed_url = if data_audio.is_none() {
            let url = Url::parse(&descriptor.url).context("下载链接无效")?;
            if !matches!(url.scheme(), "https" | "http") {
                bail!("下载链接必须使用 HTTP 或 HTTPS");
            }
            Some(url)
        } else {
            None
        };
        let parent = download_parent(directory, relative, true)
            .await
            .context("创建下载目录失败")?
            .context("下载目录不存在")?;
        let file_name = relative
            .file_name()
            .and_then(|name| name.to_str())
            .context("下载文件名无效")?;
        let (destination, temporary, mut output) = reserve_path(&parent, file_name).await?;

        if let Some(data_url) = data_audio {
            let result = async {
                if cancel.load(Ordering::Relaxed) {
                    bail!("已取消");
                }
                let bytes = Self::decode_data_audio(data_url)?;
                if cancel.load(Ordering::Relaxed) {
                    bail!("已取消");
                }
                output.write_all(&bytes).await.context("写入下载文件失败")?;
                let total = bytes.len() as u64;
                on_progress(total, Some(total));
                Ok::<_, anyhow::Error>(())
            }
            .await;
            let flushed = output.flush().await;
            drop(output);
            let result = result.and(flushed.map_err(anyhow::Error::from));
            if let Err(error) = result {
                remove_partial(&temporary).await;
                return Err(error);
            }
            let bytes = match fs::metadata(&temporary).await {
                Ok(info) => info.len(),
                Err(error) => {
                    remove_partial(&temporary).await;
                    return Err(error).context("无法读取下载文件大小");
                }
            };
            return Ok(StagedDownload {
                destination,
                temporary,
                bytes,
            });
        }

        let url = parsed_url.expect("non-data URL validated above");
        let result = async {
            let mut response = self.full_response(url.clone(), cancel).await?;
            let total = response
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|header| header.to_str().ok())
                .and_then(|length| length.parse::<u64>().ok());
            let connections = self.connections();
            let validator = response
                .headers()
                .get(reqwest::header::ETAG)
                .filter(|v| !v.as_bytes().starts_with(b"W/"))
                .or_else(|| response.headers().get(reqwest::header::LAST_MODIFIED))
                .cloned();
            if connections > 1
                && total.is_some_and(|n| n >= 2 * 1024 * 1024)
                && response
                    .headers()
                    .get(reqwest::header::ACCEPT_RANGES)
                    .is_some_and(|v| v == "bytes")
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
        let bytes = match fs::metadata(&temporary).await {
            Ok(info) => info.len(),
            Err(error) => {
                remove_partial(&temporary).await;
                return Err(error).context("无法读取下载文件大小");
            }
        };
        Ok(StagedDownload {
            destination,
            temporary,
            bytes,
        })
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
        validator: Option<reqwest::header::HeaderValue>,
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
                    let boundary = |segment| (u128::from(total) * segment as u128 / connections as u128) as u64;
                    let start = boundary(index);
                    let end = boundary(index + 1) - 1;
                    let mut request = self.client.get(url).header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                        .header(reqwest::header::ACCEPT_ENCODING, "identity").timeout(Duration::from_secs(600));
                    if let Some(validator) = &validator { request = request.header(reqwest::header::IF_RANGE, validator); }
                    let request = request.send();
                    tokio::pin!(request);
                    let mut poll = tokio::time::interval(Duration::from_millis(150));
                    let response = loop { tokio::select! {
                        result = &mut request => break result.map_err(|e| e.without_url())?,
                        _ = poll.tick() => if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) { bail!("分段已停止"); }
                    }};
                    let expected = format!("bytes {start}-{end}/{total}");
                    if response.status() != reqwest::StatusCode::PARTIAL_CONTENT
                        || response.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v| v.to_str().ok()) != Some(expected.as_str())
                        || validator.as_ref().is_some_and(|validator| {
                            response.headers().get(reqwest::header::ETAG) != Some(validator)
                                && response.headers().get(reqwest::header::LAST_MODIFIED) != Some(validator)
                        })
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
async fn download_parent(
    root: &Path,
    relative: &Path,
    create: bool,
) -> std::io::Result<Option<PathBuf>> {
    if relative.file_name().is_none()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "下载路径无效",
        ));
    }
    if create {
        fs::create_dir_all(root).await?;
    }
    let canonical_root = match fs::canonicalize(root).await {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !create => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut parent = root.to_owned();
    for component in relative.parent().into_iter().flat_map(Path::components) {
        parent.push(component);
        if create {
            match fs::create_dir(&parent).await {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        let canonical = match fs::canonicalize(&parent).await {
            Ok(path) => path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !create => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if !canonical.starts_with(&canonical_root) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "下载子目录指向下载目录之外",
            ));
        }
    }
    Ok(Some(parent))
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
    let extension = source.extension().and_then(|value| value.to_str());
    for suffix in 1..u32::MAX {
        let name = if suffix == 1 {
            file_name.to_owned()
        } else if let Some(extension) = extension {
            format!("{stem} ({suffix}).{extension}")
        } else {
            format!("{stem} ({suffix})")
        };
        let destination = directory.join(name);
        match fs::symlink_metadata(&destination).await {
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
        let temporary = destination
            .with_extension(extension.map_or_else(|| "part".into(), |ext| format!("{ext}.part")));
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

    fn sized_version(id: &str, url: String, estimate: Option<u64>) -> SizedVersion {
        SizedVersion {
            option: TrackQualityOption {
                id: id.into(),
                label: id.into(),
                detail: String::new(),
                is_effect: false,
                status: crate::domain::QualityStatus::Available,
                status_reason: None,
                format: Some("mp3".into()),
                codec: None,
                bitrate: None,
                sample_rate: None,
                bit_depth: None,
                estimated_bytes: estimate,
                size_source: if estimate.is_some() {
                    SizeSource::Api
                } else {
                    SizeSource::Unknown
                },
            },
            descriptor: DownloadDescriptor {
                url,
                format: "mp3".into(),
                embedded_lyrics: None,
                size_bytes: estimate,
                song: Song {
                    provider_id: "chksz",
                    platform: "netease",
                    source_name: "fixture",
                    id: "1".into(),
                    title: "Track".into(),
                    artist: "Artist".into(),
                    album: String::new(),
                    duration_seconds: None,
                    cover_url: None,
                },
            },
        }
    }

    #[tokio::test]
    async fn size_policy_keeps_only_the_closest_trial_and_reuses_numbered_download() {
        use tokio::{io::AsyncReadExt, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for bytes in [20, 31] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).await.unwrap() > 0);
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {bytes}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                socket.write_all(&[0; 31][..bytes]).await.unwrap();
            }
        });
        let versions = || {
            vec![
                sized_version("standard", format!("http://{address}/first"), None),
                sized_version("exhigh", format!("http://{address}/second"), None),
                sized_version("lossless", "http://127.0.0.1:1/unused".into(), None),
            ]
        };
        let variants = versions();
        let mut outcome = DownloadOutcome::new(&variants[0].descriptor.song, "lossless");
        outcome.candidates_checked = variants
            .iter()
            .map(|version| version.option.clone())
            .collect();
        let directory = unique_temp_dir("musicdesk-size-trial");
        let album_directory = directory.join("Artist").join("未知专辑");
        fs::create_dir_all(&album_directory).await.unwrap();
        let stale = album_directory.join("Track [exhigh].mp3");
        fs::write(&stale, [0; 7]).await.unwrap();
        let policy = SizeSelectionPolicy {
            target_bytes: 30,
            tolerance_bytes: 2,
            skip_if_out_of_range: true,
            max_probe_downloads: 2,
            allow_effects: false,
        };
        let manager = DownloadManager::new(1).unwrap();
        manager.set_naming(
            "{title} [{quality}]".into(),
            DownloadFolderMode::ByArtistAlbum,
        );
        let cancel = AtomicBool::new(false);
        manager
            .download_by_size(variants, &directory, true, &policy, &cancel, &mut outcome)
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(outcome.status, DownloadStatus::Downgraded);
        assert_eq!(outcome.actual_bytes, Some(31));
        assert_eq!(outcome.actual_quality.as_deref(), Some("exhigh"));
        assert_eq!(outcome.candidates_checked[0].estimated_bytes, Some(20));
        assert_eq!(outcome.candidates_checked[1].estimated_bytes, Some(31));
        assert_eq!(outcome.candidates_checked[2].estimated_bytes, None);
        let saved = outcome.path.unwrap();
        assert_eq!(saved, album_directory.join("Track [exhigh] (2).mp3"));
        assert_eq!(fs::metadata(&saved).await.unwrap().len(), 31);
        assert_eq!(fs::metadata(&stale).await.unwrap().len(), 7);
        assert_eq!(std::fs::read_dir(&album_directory).unwrap().count(), 2);
        let variants = versions();
        let mut reused = DownloadOutcome::new(&variants[0].descriptor.song, "lossless");
        manager
            .download_by_size(variants, &directory, true, &policy, &cancel, &mut reused)
            .await
            .unwrap();
        assert_eq!(reused.status, DownloadStatus::Reused);
        assert_eq!(reused.path.as_ref(), Some(&saved));
        assert_eq!(reused.actual_quality, None);
        fs::remove_file(&saved).await.unwrap();
        fs::remove_file(&stale).await.unwrap();
        fs::remove_dir(&album_directory).await.unwrap();
        fs::remove_dir(directory.join("Artist")).await.unwrap();
        fs::remove_dir(&directory).await.unwrap();
    }

    #[tokio::test]
    async fn size_policy_does_not_transfer_confirmed_out_of_range_versions_when_skipping() {
        let version = sized_version("standard", "http://127.0.0.1:1/unused".into(), Some(100));
        let mut outcome = DownloadOutcome::new(&version.descriptor.song, "standard");
        let directory = unique_temp_dir("musicdesk-size-skip");
        let policy = SizeSelectionPolicy {
            target_bytes: 30,
            tolerance_bytes: 5,
            skip_if_out_of_range: true,
            max_probe_downloads: 1,
            allow_effects: false,
        };
        let error = DownloadManager::new(1)
            .unwrap()
            .download_by_size(
                vec![version],
                &directory,
                false,
                &policy,
                &AtomicBool::new(false),
                &mut outcome,
            )
            .await
            .unwrap_err();
        assert_eq!(error.0, DownloadErrorCode::SizeOutOfRange);
        assert!(!directory.exists());
    }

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
        has_validator: bool,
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
                    let total = 2 * 1024 * 1024u64;
                    let range = request
                        .lines()
                        .find_map(|line| line.strip_prefix("range: bytes="))
                        .and_then(|v| v.trim().split_once('-'))
                        .map(|(a, b)| (a.parse::<u64>().unwrap(), b.parse::<u64>().unwrap()));
                    if range.is_some() {
                        observed.fetch_add(1, Ordering::Relaxed);
                        assert_eq!(request.contains("if-range:"), has_validator);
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
                    let etag = if has_validator {
                        "ETag: \"test-audio\"\r\n"
                    } else {
                        ""
                    };
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{accept}{etag}{content_range}Connection: close\r\n\r\n",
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
    async fn verify_ranges(broken: bool, advertised: bool, short: bool, has_validator: bool) {
        let (url, ranges, server) = range_server(broken, advertised, short, has_validator).await;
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
        assert_eq!(bytes.len(), 2 * 1024 * 1024);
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
        verify_ranges(false, true, false, true).await;
    }
    #[tokio::test]
    async fn segmented_download_without_validator_reassembles_exact_bytes() {
        verify_ranges(false, true, false, false).await;
    }
    #[tokio::test]
    async fn invalid_range_responses_fall_back_without_corrupting_file() {
        verify_ranges(true, true, false, false).await;
    }
    #[tokio::test]
    async fn server_without_ranges_uses_one_connection() {
        verify_ranges(false, false, false, true).await;
    }
    #[tokio::test]
    async fn incomplete_segments_are_drained_before_full_download_fallback() {
        verify_ranges(false, true, true, true).await;
    }
    #[tokio::test]
    async fn cancelled_segmented_download_cleans_partial_file() {
        let (url, _, server) = range_server(false, true, false, true).await;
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

    #[tokio::test]
    async fn data_audio_url_downloads_rejects_invalid_and_respects_cancel() {
        let manager = DownloadManager::new(1).unwrap();
        let dir = unique_temp_dir("musicdesk-data-audio");
        let song = Song {
            provider_id: "folium",
            platform: "custom",
            source_name: "Folium 音源",
            id: "1".into(),
            title: "DataTrack".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        let valid = DownloadDescriptor {
            url: "data:audio/wav;base64,UklGRg==".into(),
            format: "wav".into(),
            song: song.clone(),
            embedded_lyrics: None,
            size_bytes: None,
        };
        let progress = std::sync::Mutex::new(Vec::new());
        let path = manager
            .download(&valid, &dir, &AtomicBool::new(false), |done, total| {
                progress.lock().unwrap().push((done, total));
            })
            .await
            .unwrap();
        assert_eq!(fs::read(&path).await.unwrap(), b"RIFF");
        assert_eq!(progress.lock().unwrap().last(), Some(&(4, Some(4))));

        let invalid_mime = DownloadDescriptor {
            url: "data:text/plain;base64,SGVsbG8=".into(),
            ..valid.clone()
        };
        assert!(
            manager
                .download(&invalid_mime, &dir, &AtomicBool::new(false), |_, _| {})
                .await
                .is_err()
        );

        let empty_payload = DownloadDescriptor {
            url: "data:audio/wav;base64,".into(),
            ..valid.clone()
        };
        assert!(
            manager
                .download(&empty_payload, &dir, &AtomicBool::new(false), |_, _| {})
                .await
                .is_err()
        );

        let cancelled = AtomicBool::new(true);
        assert!(
            manager
                .download(&valid, &dir, &cancelled, |_, _| {})
                .await
                .is_err()
        );
        assert!(partial_files(&dir).is_empty());
        fs::remove_dir_all(dir).await.unwrap();
    }
}
