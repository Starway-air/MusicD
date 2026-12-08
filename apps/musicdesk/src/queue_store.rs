//! Persistence for unfinished download queue items across app restarts.

use crate::domain::Song;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_PERSISTED_ITEMS: usize = 500;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedQueueItem {
    pub provider_id: String,
    pub platform: String,
    pub source_name: String,
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(default)]
    pub duration_seconds: Option<u64>,
    #[serde(default)]
    pub cover_url: Option<String>,
    pub quality: String,
    pub quality_label: String,
    pub output_dir: PathBuf,
    pub status: String,
}

fn static_provider_id(raw: &str) -> &'static str {
    match raw {
        "lx" => "lx",
        "folium" => "folium",
        "native" => "native",
        "http" => "http",
        "lyrico" => "lyrico",
        "chksz" => "chksz",
        _ => "lx",
    }
}

fn static_platform(raw: &str) -> &'static str {
    match raw {
        "netease" => "netease",
        "qq" => "qq",
        "kugou" => "kugou",
        "kuwo" => "kuwo",
        "migu" => "migu",
        "apple" => "apple",
        "musicbrainz" => "musicbrainz",
        "lrclib" => "lrclib",
        "amll" => "amll",
        _ => "netease",
    }
}

fn static_source_name(raw: &str) -> &'static str {
    match raw {
        "网易云音乐" => "网易云音乐",
        "QQ 音乐" => "QQ 音乐",
        "酷狗音乐" => "酷狗音乐",
        "酷我音乐" => "酷我音乐",
        "咪咕音乐" => "咪咕音乐",
        "插件来源" => "插件来源",
        _ => "插件来源",
    }
}

impl PersistedQueueItem {
    pub fn from_song(
        song: &Song,
        quality: String,
        quality_label: String,
        output_dir: PathBuf,
        status: String,
    ) -> Self {
        Self {
            provider_id: song.provider_id.to_owned(),
            platform: song.platform.to_owned(),
            source_name: song.source_name.to_owned(),
            song_id: song.id.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            duration_seconds: song.duration_seconds,
            cover_url: song.cover_url.clone(),
            quality,
            quality_label,
            output_dir,
            status,
        }
    }

    pub fn into_song(&self) -> Song {
        Song {
            provider_id: static_provider_id(&self.provider_id),
            platform: static_platform(&self.platform),
            source_name: static_source_name(&self.source_name),
            id: self.song_id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            duration_seconds: self.duration_seconds,
            cover_url: self.cover_url.clone(),
        }
    }
}

pub fn queue_store_path() -> PathBuf {
    crate::settings::settings_path().with_file_name("download-queue.json")
}

pub fn save_pending_queue_at(path: &Path, items: &[PersistedQueueItem]) -> Result<()> {
    if items.is_empty() {
        match std::fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        }
    }
    let slice = &items[..items.len().min(MAX_PERSISTED_ITEMS)];
    let bytes = serde_json::to_vec_pretty(slice)?;
    crate::atomic_file::write_atomic(path, &bytes)?;
    Ok(())
}

pub fn save_pending_queue(items: &[PersistedQueueItem]) -> Result<()> {
    save_pending_queue_at(&queue_store_path(), items)
}

pub fn load_pending_queue_at(path: &Path) -> Vec<PersistedQueueItem> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<PersistedQueueItem>>(&bytes).ok())
        .unwrap_or_default()
}

pub fn load_pending_queue() -> Vec<PersistedQueueItem> {
    load_pending_queue_at(&queue_store_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_clears_when_empty() {
        let dir =
            std::env::temp_dir().join(format!("musicdesk-queue-store-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("download-queue.json");
        let song = Song {
            provider_id: "lx",
            platform: "netease",
            source_name: "网易云音乐",
            id: "12345".into(),
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
            duration_seconds: Some(269),
            cover_url: None,
        };
        let item = PersistedQueueItem::from_song(
            &song,
            "lossless".into(),
            "无损".into(),
            dir.clone(),
            "等待中".into(),
        );
        save_pending_queue_at(&path, std::slice::from_ref(&item)).unwrap();
        let loaded = load_pending_queue_at(&path);
        assert_eq!(loaded, vec![item]);
        assert_eq!(loaded[0].into_song(), song);

        save_pending_queue_at(&path, &[]).unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_json_returns_empty_vec() {
        let dir =
            std::env::temp_dir().join(format!("musicdesk-queue-corrupt-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("download-queue.json");
        std::fs::write(&path, b"{not valid json").unwrap();
        assert!(load_pending_queue_at(&path).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
