use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime},
};
use tokio::{fs, io::AsyncWriteExt, sync::oneshot};

const MAX_AUDIO_BYTES: u64 = 192 * 1024 * 1024;
const CACHE_SIZE: usize = 3;

#[derive(Clone, Debug)]
pub struct AuditionTrack {
    pub key: String,
    pub title: String,
    pub artist: String,
    #[allow(dead_code)]
    pub album: String,
    pub source_label: String,
    #[allow(dead_code)]
    pub cover_url: Option<String>,
    pub duration_hint_ms: Option<u64>,
    pub local_path: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuditionLoopMode {
    #[default]
    ListLoop,
    SingleLoop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuditionStatus {
    Idle,
    Loading,
    Playing,
    Paused,
    Error(String),
}

#[derive(Clone, Debug)]
pub struct AuditionSnapshot {
    pub status: AuditionStatus,
    pub track: Option<AuditionTrack>,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub volume: f32,
    pub finished: bool,
}

pub struct AuditionPlayback {
    pub sink: Arc<rodio::Sink>,
    pub duration_ms: u64,
}

struct PlayingTrack {
    playback: AuditionPlayback,
    track: AuditionTrack,
    duration_ms: Option<u64>,
}

pub type AudioLoad = oneshot::Receiver<Result<AuditionPlayback>>;

enum AudioSource {
    Local(PathBuf),
    Cached(CachedFile),
    Samples,
}

enum AudioCommand {
    Open {
        source: Option<AudioSource>,
        seek_ms: Option<u64>,
        device: Option<String>,
        cancel: Arc<AtomicBool>,
        reply: oneshot::Sender<Result<AuditionPlayback>>,
    },
    OpenSamples {
        samples: Vec<f32>,
        rate: u32,
        device: Option<String>,
        cancel: Arc<AtomicBool>,
        reply: oneshot::Sender<Result<AuditionPlayback>>,
    },
    Stop,
}

fn audio_worker(commands: mpsc::Receiver<AudioCommand>) {
    let mut active: Option<(crate::lyrics::Playback, AudioSource)> = None;
    while let Ok(command) = commands.recv() {
        match command {
            AudioCommand::Stop => {
                active = None;
            }
            AudioCommand::Open {
                source,
                seek_ms,
                device,
                cancel,
                reply,
            } => {
                if cancel.load(Ordering::Relaxed) || reply.is_closed() {
                    continue;
                }
                let previous = active.take();
                let source = source.or_else(|| {
                    previous.and_then(|(_, prev)| match prev {
                        AudioSource::Samples => None,
                        other => Some(other),
                    })
                });
                let Some(source) = source else {
                    let _ = reply.send(Err(anyhow::anyhow!("当前没有可重播的试听歌曲")));
                    continue;
                };
                let path = match &source {
                    AudioSource::Local(path) => path,
                    AudioSource::Cached(file) => &file.0,
                    AudioSource::Samples => {
                        let _ = reply.send(Err(anyhow::anyhow!("当前没有可重播的试听歌曲")));
                        continue;
                    }
                };
                let result = crate::lyrics::Playback::open_with_device(path, device.as_deref())
                    .context("无法打开试听音频");
                match result {
                    Ok(playback) if !cancel.load(Ordering::Relaxed) && !reply.is_closed() => {
                        if let Some(ms) = seek_ms {
                            let target = if playback.duration_ms > 0 {
                                ms.min(playback.duration_ms)
                            } else {
                                ms
                            };
                            if let Err(error) =
                                playback.sink.try_seek(Duration::from_millis(target))
                            {
                                let _ =
                                    reply.send(Err(anyhow::anyhow!("无法跳转到指定位置：{error}")));
                                continue;
                            }
                        }
                        let loaded = AuditionPlayback {
                            sink: playback.sink.clone(),
                            duration_ms: playback.duration_ms,
                        };
                        if !cancel.load(Ordering::Relaxed) && reply.send(Ok(loaded)).is_ok() {
                            active = Some((playback, source));
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        let _ = reply.send(Err(error));
                    }
                }
            }
            AudioCommand::OpenSamples {
                samples,
                rate,
                device,
                cancel,
                reply,
            } => {
                if cancel.load(Ordering::Relaxed) || reply.is_closed() {
                    continue;
                }
                let _ = active.take();
                let result =
                    crate::lyrics::Playback::samples_with_device(samples, rate, device.as_deref());
                match result {
                    Ok(playback) if !cancel.load(Ordering::Relaxed) && !reply.is_closed() => {
                        let loaded = AuditionPlayback {
                            sink: playback.sink.clone(),
                            duration_ms: playback.duration_ms,
                        };
                        if !cancel.load(Ordering::Relaxed) && reply.send(Ok(loaded)).is_ok() {
                            active = Some((playback, AudioSource::Samples));
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        let _ = reply.send(Err(error));
                    }
                }
            }
        }
    }
}

pub struct AuditionPlayer {
    worker: Option<mpsc::Sender<AudioCommand>>,
    playing: Option<PlayingTrack>,
    loading: Option<AuditionTrack>,
    error: Option<String>,
    volume: f32,
    last_nonzero_volume: f32,
    speed: f32,
    output_device: Option<String>,
}

impl AuditionPlayer {
    pub fn new() -> Self {
        Self {
            worker: None,
            playing: None,
            loading: None,
            error: None,
            volume: 1.0,
            last_nonzero_volume: 1.0,
            speed: 1.0,
            output_device: None,
        }
    }

    pub fn set_output_device(&mut self, device: Option<String>) {
        self.output_device = device
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
    }

    pub fn output_device(&self) -> Option<&str> {
        self.output_device.as_deref()
    }

    pub fn begin_loading(&mut self, track: AuditionTrack) {
        self.stop();
        self.loading = Some(track);
    }

    pub fn open_local(
        &mut self,
        path: PathBuf,
        seek_ms: Option<u64>,
        cancel: Arc<AtomicBool>,
    ) -> Result<AudioLoad> {
        self.open(Some(AudioSource::Local(path)), seek_ms, cancel)
    }

    pub fn open_cached(&mut self, path: PathBuf, cancel: Arc<AtomicBool>) -> Result<AudioLoad> {
        anyhow::ensure!(
            path.parent() == Some(cache_dir().as_path()) && cache_name(&path),
            "试听缓存路径无效"
        );
        self.open(Some(AudioSource::Cached(CachedFile(path))), None, cancel)
    }

    pub fn open_samples(
        &mut self,
        samples: Vec<f32>,
        rate: u32,
        cancel: Arc<AtomicBool>,
    ) -> Result<AudioLoad> {
        self.loading = None;
        if let Some(playing) = self.playing.take() {
            playing.playback.sink.stop();
        }
        self.error = None;
        self.ensure_worker()?;
        let (reply, result) = oneshot::channel();
        self.worker
            .as_ref()
            .expect("audio worker initialized")
            .send(AudioCommand::OpenSamples {
                samples,
                rate,
                device: self.output_device.clone(),
                cancel,
                reply,
            })
            .map_err(|_| anyhow::anyhow!("音频后台线程已退出"))?;
        Ok(result)
    }

    fn ensure_worker(&mut self) -> Result<()> {
        if self.worker.is_none() {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("musicdesk-audio".into())
                .spawn(move || audio_worker(rx))
                .context("无法启动音频后台线程")?;
            self.worker = Some(tx);
        }
        Ok(())
    }

    fn open(
        &mut self,
        source: Option<AudioSource>,
        seek_ms: Option<u64>,
        cancel: Arc<AtomicBool>,
    ) -> Result<AudioLoad> {
        self.ensure_worker()?;
        let (reply, result) = oneshot::channel();
        self.worker
            .as_ref()
            .expect("audio worker initialized")
            .send(AudioCommand::Open {
                source,
                seek_ms,
                device: self.output_device.clone(),
                cancel,
                reply,
            })
            .map_err(|_| anyhow::anyhow!("音频后台线程已退出"))?;
        Ok(result)
    }

    pub fn finish_loading(&mut self, result: Result<AuditionPlayback>) -> Result<()> {
        let track = self.loading.take().context("试听加载已取消")?;
        match result {
            Ok(playback) => {
                playback.sink.set_volume(self.volume);
                playback.sink.set_speed(self.speed);
                playback.sink.play();
                let duration_ms = Some(playback.duration_ms)
                    .filter(|duration| *duration > 0)
                    .or(track.duration_hint_ms);
                self.playing = Some(PlayingTrack {
                    playback,
                    track,
                    duration_ms,
                });
                Ok(())
            }
            Err(error) => {
                self.stop();
                self.error = Some(error.to_string());
                Err(error)
            }
        }
    }

    /// Returns a reference to the active local playback stream iff it belongs to `path`
    /// and is NOT an online temporary cache file.
    pub fn playback_for_local(&self, path: &Path) -> Option<&AuditionPlayback> {
        let playing = self.playing.as_ref()?;
        if playing.track.local_path.as_deref() != Some(path) {
            return None;
        }
        Some(&playing.playback)
    }

    pub fn matches_local(&self, path: &Path) -> bool {
        self.playback_for_local(path).is_some()
            || self
                .loading
                .as_ref()
                .and_then(|track| track.local_path.as_deref())
                == Some(path)
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.clamp(0.25, 4.0);
            if let Some(playing) = &self.playing {
                playing.playback.sink.set_speed(self.speed);
            }
        }
    }

    pub fn toggle_mute(&mut self) -> f32 {
        if self.volume > 0.005 {
            self.last_nonzero_volume = self.volume;
            self.set_volume(0.0);
        } else {
            let restored = self.last_nonzero_volume.clamp(0.1, 1.0);
            self.set_volume(restored);
        }
        self.volume
    }

    pub fn toggle_pause(&mut self) {
        if let Some(playing) = &self.playing {
            if playing.playback.sink.is_paused() {
                playing.playback.sink.play();
            } else {
                playing.playback.sink.pause();
            }
        }
    }

    pub fn pause(&mut self) {
        if let Some(playing) = &self.playing {
            playing.playback.sink.pause();
        }
    }

    pub fn stop(&mut self) {
        self.loading = None;
        if let Some(playing) = self.playing.take() {
            playing.playback.sink.stop();
        }
        if let Some(worker) = &self.worker {
            let _ = worker.send(AudioCommand::Stop);
        }
        self.error = None;
    }

    pub fn replay_current(&mut self, cancel: Arc<AtomicBool>) -> Result<AudioLoad> {
        let playing = self.playing.take().context("当前没有可重播的试听歌曲")?;
        playing.playback.sink.stop();
        self.loading = Some(playing.track);
        self.open(None, None, cancel)
    }

    pub fn seek_ms(&mut self, ms: u64) -> Result<()> {
        let playing = self.playing.as_ref().context("当前没有试听歌曲")?;
        let seek = playing.duration_ms.map_or(ms, |duration| ms.min(duration));
        playing
            .playback
            .sink
            .try_seek(Duration::from_millis(seek))
            .map_err(|error| anyhow::anyhow!("当前音频无法跳转到指定位置：{error}"))
    }

    pub fn set_volume(&mut self, volume: f32) {
        if volume.is_finite() {
            self.volume = volume.clamp(0.0, 1.0);
            if self.volume > 0.005 {
                self.last_nonzero_volume = self.volume;
            }
            if let Some(playing) = &self.playing {
                playing.playback.sink.set_volume(self.volume);
            }
        }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn snapshot(&self) -> AuditionSnapshot {
        if let Some(track) = &self.loading {
            return AuditionSnapshot {
                status: AuditionStatus::Loading,
                track: Some(track.clone()),
                position_ms: 0,
                duration_ms: track.duration_hint_ms,
                volume: self.volume(),
                finished: false,
            };
        }
        let Some(playing) = &self.playing else {
            return AuditionSnapshot {
                status: self
                    .error
                    .clone()
                    .map_or(AuditionStatus::Idle, AuditionStatus::Error),
                track: None,
                position_ms: 0,
                duration_ms: None,
                volume: self.volume(),
                finished: false,
            };
        };
        let sink = &playing.playback.sink;
        let finished = sink.empty();
        AuditionSnapshot {
            status: if finished {
                AuditionStatus::Idle
            } else if sink.is_paused() {
                AuditionStatus::Paused
            } else {
                AuditionStatus::Playing
            },
            track: Some(playing.track.clone()),
            position_ms: if finished {
                playing.duration_ms.unwrap_or_default()
            } else {
                sink.get_pos().as_millis() as u64
            },
            duration_ms: playing.duration_ms,
            volume: self.volume(),
            finished,
        }
    }
}

impl Drop for AuditionPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct CachedFile(PathBuf);

impl Drop for CachedFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn cache_dir() -> PathBuf {
    std::env::temp_dir().join("musicdesk-audition")
}

fn cache_name(path: &Path) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| {
            let mut fields = stem
                .strip_prefix("audition-")
                .unwrap_or_default()
                .split('-');
            (0..3).all(|_| {
                fields.next().is_some_and(|part| {
                    !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
                })
            }) && fields.next().is_none()
        })
}

async fn trim_cache(dir: &Path, keep: &Path) {
    let Ok(mut entries) = fs::read_dir(dir).await else {
        return;
    };
    let mut cache = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path != keep
            && cache_name(&path)
            && let Ok(info) = entry.metadata().await
            && info.is_file()
        {
            cache.push((info.modified().unwrap_or(SystemTime::UNIX_EPOCH), path));
        }
    }
    cache.sort_unstable_by(|left, right| right.cmp(left));
    for (_, path) in cache.into_iter().skip(CACHE_SIZE - 1) {
        let _ = fs::remove_file(path).await;
    }
}

pub async fn fetch_stream_to_temp(
    url: &str,
    format_hint: &str,
    cancel: Arc<AtomicBool>,
) -> Result<PathBuf> {
    if cancel.load(Ordering::Relaxed) {
        bail!("已取消试听加载");
    }
    if let Some(data_url) = url.strip_prefix("data:") {
        let (metadata, data) = data_url.split_once(',').context("试听 data URL 无效")?;
        if !metadata.starts_with("audio/") {
            bail!("试听 data URL 不是音频内容")
        }
        let bytes = if metadata.split(';').any(|part| part == "base64") {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(data))?
        } else {
            let mut decoded = Vec::with_capacity(data.len());
            let encoded = data.as_bytes();
            let mut index = 0;
            while index < encoded.len() {
                if encoded[index] == b'%' {
                    let hex = std::str::from_utf8(
                        encoded
                            .get(index + 1..index + 3)
                            .context("试听 data URL 转义无效")?,
                    )?;
                    decoded.push(u8::from_str_radix(hex, 16)?);
                    index += 3;
                } else {
                    decoded.push(encoded[index]);
                    index += 1;
                }
                if decoded.len() as u64 > MAX_AUDIO_BYTES {
                    bail!("试听音频文件过大")
                }
            }
            decoded
        };
        if bytes.is_empty() || bytes.len() as u64 > MAX_AUDIO_BYTES {
            bail!("试听音频文件为空或过大")
        }
        let format = format_hint
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let format = match format.as_str() {
            "flac" | "wav" | "m4a" | "mp4" | "ogg" | "opus" | "aac" | "mp3" => format,
            _ => "mp3".into(),
        };
        let dir = cache_dir();
        fs::create_dir_all(&dir).await?;
        static DATA_SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let sequence = DATA_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let path = dir.join(format!(
            "audition-{}-{stamp}-{sequence}.{format}",
            std::process::id()
        ));
        fs::write(&path, bytes).await?;
        trim_cache(&dir, &path).await;
        return Ok(path);
    }
    let url = reqwest::Url::parse(url).context("试听链接无效")?;
    if !matches!(url.scheme(), "https" | "http") {
        bail!("试听链接必须使用 HTTP 或 HTTPS");
    }
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    let client = if let Some(client) = CLIENT.get() {
        client.clone()
    } else {
        let client = reqwest::Client::builder()
            .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(180))
            .build()?;
        CLIENT.get_or_init(|| client).clone()
    };
    let mut poll = tokio::time::interval(Duration::from_millis(150));
    let request = client.get(url).send();
    tokio::pin!(request);
    let response = loop {
        tokio::select! {
            response = &mut request => break response.map_err(reqwest::Error::without_url)?.error_for_status().map_err(reqwest::Error::without_url)?,
            _ = poll.tick() => if cancel.load(Ordering::Relaxed) { bail!("已取消试听加载"); }
        }
    };
    if response
        .content_length()
        .is_some_and(|length| length > MAX_AUDIO_BYTES)
    {
        bail!("试听音频文件过大");
    }
    let format = format_hint
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let format = match format.as_str() {
        "flac" | "wav" | "m4a" | "mp4" | "ogg" | "opus" | "aac" | "mp3" => format.as_str(),
        _ => "mp3",
    };
    let dir = cache_dir();
    fs::create_dir_all(&dir).await?;
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_nanos();
    let path = dir.join(format!(
        "audition-{}-{stamp}-{sequence}.{format}",
        std::process::id()
    ));
    let temp = path.with_extension(format!("{format}.part"));
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .await?;
    let partial = CachedFile(temp);
    let result = async {
        let mut chunks = response.bytes_stream();
        let mut downloaded = 0;
        while !cancel.load(Ordering::Relaxed) {
            let next =
                tokio::select! { value = chunks.next() => value, _ = poll.tick() => continue };
            let Some(chunk) = next else { break };
            let chunk = chunk.map_err(reqwest::Error::without_url)?;
            downloaded += chunk.len() as u64;
            if downloaded > MAX_AUDIO_BYTES {
                bail!("试听音频文件过大");
            }
            output.write_all(&chunk).await?;
        }
        if cancel.load(Ordering::Relaxed) {
            bail!("已取消试听加载");
        }
        if downloaded == 0 {
            bail!("试听来源返回空音频文件");
        }
        output.flush().await?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    drop(output);
    result?;
    fs::rename(&partial.0, &path).await?;
    trim_cache(&dir, &path).await;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::{
        AuditionLoopMode, AuditionPlayer, AuditionStatus, AuditionTrack, cache_name,
        fetch_stream_to_temp,
    };
    use std::path::Path;
    use std::sync::{Arc, atomic::AtomicBool};

    #[tokio::test]
    async fn folium_data_audio_url_is_materialized_in_the_managed_cache() {
        let path = fetch_stream_to_temp(
            "data:audio/wav;base64,UklGRg==",
            "wav",
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert_eq!(tokio::fs::read(&path).await.unwrap(), b"RIFF");
        tokio::fs::remove_file(path).await.unwrap();
    }

    #[test]
    fn missing_audio_reports_failure_from_the_worker_and_can_retry() {
        let mut player = AuditionPlayer::new();
        let path = std::env::temp_dir().join(format!(
            "musicdesk-missing-audio-{}.wav",
            std::process::id()
        ));
        let track = AuditionTrack {
            key: "test".into(),
            title: "missing".into(),
            artist: String::new(),
            album: String::new(),
            source_label: String::new(),
            cover_url: None,
            duration_hint_ms: None,
            local_path: Some(path.clone()),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        for _ in 0..2 {
            player.begin_loading(track.clone());
            let reply = player
                .open_local(path.clone(), None, Arc::new(AtomicBool::new(false)))
                .unwrap();
            assert_eq!(player.snapshot().status, AuditionStatus::Loading);
            let result = runtime.block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(3), reply)
                    .await
                    .expect("audio worker should respond")
                    .unwrap()
            });
            assert_eq!(
                result
                    .as_ref()
                    .err()
                    .unwrap()
                    .downcast_ref::<std::io::Error>()
                    .unwrap()
                    .kind(),
                std::io::ErrorKind::NotFound
            );
            assert!(player.finish_loading(result).is_err());
            assert!(matches!(player.snapshot().status, AuditionStatus::Error(_)));
        }
    }

    #[test]
    fn idle_snapshot_and_volume_have_no_audio_device_dependency() {
        let mut player = AuditionPlayer::new();
        assert_eq!(AuditionLoopMode::default(), AuditionLoopMode::ListLoop);
        player.set_volume(2.0);
        assert_eq!(player.volume(), 1.0);
        player.set_volume(-1.0);
        player.set_volume(f32::NAN);
        assert_eq!(player.snapshot().volume, 0.0);
        assert_eq!(player.snapshot().status, AuditionStatus::Idle);
        assert!(player.seek_ms(10).is_err());
        assert!(
            player
                .replay_current(Arc::new(AtomicBool::new(false)))
                .is_err()
        );
        player.set_volume(0.65);
        assert!((player.toggle_mute() - 0.0).abs() < 1e-5);
        assert!((player.toggle_mute() - 0.65).abs() < 1e-5);
        player.set_speed(1.25);
        assert!(player.playback_for_local(Path::new("x.mp3")).is_none());
    }

    #[test]
    fn cache_cleanup_recognizes_only_managed_audio_names() {
        assert!(cache_name(Path::new("audition-12-123456-1.flac")));
        assert!(!cache_name(Path::new("audition-12-123456-1.flac.part")));
        assert!(!cache_name(Path::new("user-song.mp3")));
    }

    #[test]
    fn output_device_setter_normalizes_blank_values() {
        let mut player = AuditionPlayer::new();
        assert_eq!(player.output_device(), None);
        player.set_output_device(Some("  Speakers (USB)  ".into()));
        assert_eq!(player.output_device(), Some("Speakers (USB)"));
        player.set_output_device(Some("   ".into()));
        assert_eq!(player.output_device(), None);
    }
}
