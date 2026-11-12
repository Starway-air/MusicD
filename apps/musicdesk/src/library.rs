use anyhow::{Context, Result, bail};
use lofty::{
    config::{ParseOptions, WriteOptions},
    file::{AudioFile, BoundTaggedFile, TaggedFileExt},
    probe::Probe,
    tag::{Accessor, ItemKey, Tag},
};
use std::{
    fs::OpenOptions,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default)]
pub struct TrackMetadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub lyrics: String,
    pub genre: String,
    pub year: String,
    pub track_number: String,
}

#[derive(Clone, Debug)]
pub struct LibraryTrack {
    pub path: PathBuf,
    pub metadata: TrackMetadata,
    pub duration_seconds: u64,
    pub writable: bool,
}

pub fn read_track(path: &Path) -> Result<LibraryTrack> {
    let tagged_file = Probe::open(path)?.read().context("无法读取音频标签")?;
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag());
    let metadata = tag
        .map(|tag| TrackMetadata {
            title: tag
                .title()
                .map(|value| value.into_owned())
                .unwrap_or_default(),
            artist: tag
                .artist()
                .map(|value| value.into_owned())
                .unwrap_or_default(),
            album: tag
                .album()
                .map(|value| value.into_owned())
                .unwrap_or_default(),
            album_artist: tag
                .get_string(ItemKey::AlbumArtist)
                .map(str::to_owned)
                .unwrap_or_default(),
            lyrics: tag
                .get_string(ItemKey::UnsyncLyrics)
                .or_else(|| tag.get_string(ItemKey::Lyrics))
                .map(str::to_owned)
                .unwrap_or_default(),
            genre: tag
                .genre()
                .map(|value| value.into_owned())
                .unwrap_or_default(),
            year: tag
                .get_string(ItemKey::Year)
                .map(str::to_owned)
                .unwrap_or_default(),
            track_number: tag
                .track()
                .map(|number| number.to_string())
                .unwrap_or_default(),
        })
        .unwrap_or_default();
    Ok(LibraryTrack {
        path: path.to_owned(),
        metadata,
        duration_seconds: tagged_file.properties().duration().as_secs(),
        writable: true,
    })
}

pub fn scan_directory(path: &Path) -> Vec<LibraryTrack> {
    let mut tracks = Vec::new();
    let Ok(entries) = std::fs::read_dir(path) else {
        return tracks;
    };
    for entry in entries.flatten() {
        let file = entry.path();
        if file.is_dir() {
            tracks.extend(scan_directory(&file));
        } else if crate::domain::supported_audio_path(&file) {
            match read_track(&file) {
                Ok(track) => tracks.push(track),
                Err(_) => tracks.push(LibraryTrack {
                    path: file,
                    metadata: TrackMetadata::default(),
                    duration_seconds: 0,
                    writable: false,
                }),
            }
        }
    }
    tracks
}

pub fn write_selected_fields(
    path: &Path,
    metadata: &TrackMetadata,
    fields: &[MetadataField],
) -> Result<()> {
    if fields.is_empty() {
        bail!("至少选择一个要写入的标签字段");
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .context("无法打开音频文件")?;
    let mut tagged_file =
        BoundTaggedFile::read_from(file, ParseOptions::new()).context("该音频格式无法读取标签")?;
    let tag_type = tagged_file.primary_tag_type();
    if tagged_file.primary_tag().is_none() {
        tagged_file.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged_file
        .primary_tag_mut()
        .context("该音频格式不支持写入标签")?;
    for field in fields {
        match field {
            MetadataField::Title => {
                tag.set_title(metadata.title.clone());
            }
            MetadataField::Artist => {
                tag.set_artist(metadata.artist.clone());
            }
            MetadataField::Album => {
                tag.set_album(metadata.album.clone());
            }
            MetadataField::AlbumArtist => {
                tag.insert_text(ItemKey::AlbumArtist, metadata.album_artist.clone());
            }
            MetadataField::Lyrics => {
                tag.remove_key(ItemKey::UnsyncLyrics);
                tag.remove_key(ItemKey::Lyrics);
                if !metadata.lyrics.trim().is_empty() {
                    tag.insert_text(ItemKey::UnsyncLyrics, metadata.lyrics.clone());
                }
            }
            MetadataField::Genre => {
                tag.set_genre(metadata.genre.clone());
            }
            MetadataField::Year => {
                tag.insert_text(ItemKey::Year, metadata.year.clone());
            }
            MetadataField::TrackNumber => {
                if let Ok(number) = metadata.track_number.parse::<u32>() {
                    tag.set_track(number);
                } else {
                    tag.remove_track();
                }
            }
        }
    }
    tagged_file
        .save(WriteOptions::default())
        .context("保存标签失败")?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Lyrics,
    Genre,
    Year,
    TrackNumber,
}

pub fn sidecar_lrc_path(audio_path: &Path) -> PathBuf {
    audio_path.with_extension("lrc")
}
