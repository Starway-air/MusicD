use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{fs, io::AsyncWriteExt};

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

struct PlayingTrack {
    playback: crate::lyrics::Playback,
    track: AuditionTrack,
    path: PathBuf,
    duration_ms: Option<u64>,
    cached: Option<CachedFile>,
}

pub struct AuditionPlayer {
    playing: Option<PlayingTrack>,
    loading: Option<AuditionTrack>,
    error: Option<String>,
    volume: f32,
    last_nonzero_volume: f32,
    speed: f32,
}

impl AuditionPlayer {
    pub fn new() -> Self {
        Self {
            playing: None,
            loading: None,
            error: None,
            volume: 1.0,
            last_nonzero_volume: 1.0,
            speed: 1.0,
        }
    }

    pub fn play_local(&mut self, mut track: AuditionTrack, path: PathBuf) -> Result<()> {
        if track.local_path.as_deref() != Some(path.as_path()) {
            track.local_path = Some(path.clone());
        }
        self.play(track, &path, None)
    }

    pub fn begin_loading(&mut self, track: AuditionTrack) {
        self.stop();
        self.loading = Some(track);
    }

    pub fn play_cached_file(&mut self, track: AuditionTrack, temp_file: PathBuf) -> Result<()> {
        let managed = temp_file.parent() == Some(cache_dir().as_path()) && cache_name(&temp_file);
        self.play(
            track,
            &temp_file,
            managed.then(|| CachedFile(temp_file.clone())),
        )
    }

    fn play(
        &mut self,
        track: AuditionTrack,
        path: &Path,
        cached: Option<CachedFile>,
    ) -> Result<()> {
        self.begin_loading(track.clone());
        let result = crate::lyrics::Playback::open(path).context("无法打开试听音频");
        self.loading = None;
        match result {
            Ok(playback) => {
                playback.sink.set_volume(self.volume);
                playback.sink.set_speed(self.speed);
                self.playing = Some(PlayingTrack::new(
                    playback,
                    track,
                    path.to_path_buf(),
                    cached,
                ));
                Ok(())
            }
            Err(error) => {
                self.error = Some(error.to_string());
                Err(error)
            }
        }
    }

    /// Returns a reference to the active local playback stream iff it belongs to `path`
    /// and is NOT an online temporary cache file.
    pub fn playback_for_local(&self, path: &Path) -> Option<&crate::lyrics::Playback> {
        let playing = self.playing.as_ref()?;
        if playing.cached.is_some() || playing.track.local_path.as_deref() != Some(path) {
            return None;
        }
        Some(&playing.playback)
    }

    pub fn stop_if_local(&mut self, path: &Path) {
        if self.playback_for_local(path).is_some() {
            self.stop();
        }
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
            let cached = playing.cached;
            drop(playing.playback);
            drop(cached);
        }
        self.error = None;
    }

    pub fn replay_current(&mut self) -> Result<()> {
        let playing = self.playing.take().context("当前没有可重播的试听歌曲")?;
        let PlayingTrack {
            playback,
            track,
            path,
            cached,
            ..
        } = playing;
        playback.sink.stop();
        drop(playback);
        self.play(track, &path, cached)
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

impl PlayingTrack {
    fn new(
        playback: crate::lyrics::Playback,
        track: AuditionTrack,
        path: PathBuf,
        cached: Option<CachedFile>,
    ) -> Self {
        let duration_ms = Some(playback.duration_ms)
            .filter(|duration| *duration > 0)
            .or(track.duration_hint_ms);
        Self {
            playback,
            track,
            path,
            duration_ms,
            cached,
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
    use super::{AuditionLoopMode, AuditionPlayer, AuditionStatus, cache_name};
    use std::path::Path;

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
        assert!(player.replay_current().is_err());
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
}
