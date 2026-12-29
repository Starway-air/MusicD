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
    pub extra: std::collections::BTreeMap<String, String>,
    pub has_cover: bool,
    pub cover: Option<std::sync::Arc<Vec<u8>>>,
}

#[derive(Clone, Debug)]
pub struct LibraryTrack {
    pub path: PathBuf,
    pub metadata: TrackMetadata,
    pub duration_seconds: u64,
    pub writable: bool,
    pub modified_time: u64,
    pub created_time: u64,
}

/// Filesystem timestamps (modified, created) used for both reads and index hits.
pub fn file_times(path: &Path) -> (u64, u64) {
    let info = std::fs::metadata(path).ok();
    let timestamp = |time: Option<std::time::SystemTime>| {
        time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64)
    };
    (
        timestamp(info.as_ref().and_then(|m| m.modified().ok())),
        timestamp(info.as_ref().and_then(|m| m.created().ok())),
    )
}

/// Reads only what the library list needs (no lyrics, no extended tags).
///
/// Lyrics can be several kilobytes per file; keeping them for the whole library
/// in memory is what this summary mode avoids. The editor loads the full track
/// on demand.
pub fn read_track_summary(path: &Path) -> Result<LibraryTrack> {
    read_track_impl(path, false)
}

pub fn read_track(path: &Path) -> Result<LibraryTrack> {
    read_track_impl(path, true)
}

fn read_track_impl(path: &Path, full: bool) -> Result<LibraryTrack> {
    let tagged_file = Probe::open(path)?.read().context("无法读取音频标签")?;
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag());
    let mut metadata = tag
        .map(|tag| TrackMetadata {
            extra: if full {
                MetadataField::ALL
                    .into_iter()
                    .filter_map(|f| {
                        f.extra_key().and_then(|key| {
                            tag.get_string(f.item_key()?)
                                .map(|v| (key.to_owned(), v.to_owned()))
                        })
                    })
                    .collect()
            } else {
                Default::default()
            },
            has_cover: !tag.pictures().is_empty(),
            cover: None,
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
            lyrics: if full {
                tag.get_string(ItemKey::Lyrics)
                    .or_else(|| tag.get_string(ItemKey::UnsyncLyrics))
                    .map(str::to_owned)
                    .unwrap_or_default()
            } else {
                String::new()
            },
            genre: tag
                .genre()
                .map(|value| value.into_owned())
                .unwrap_or_default(),
            year: tag
                .get_string(ItemKey::Year)
                .or_else(|| {
                    tag.get_string(ItemKey::RecordingDate)
                        .and_then(|date| date.get(..4))
                })
                .map(str::to_owned)
                .unwrap_or_default(),
            track_number: tag
                .track()
                .map(|number| number.to_string())
                .unwrap_or_default(),
        })
        .unwrap_or_default();
    if full && metadata.lyrics.is_empty() {
        metadata.lyrics = std::fs::read_to_string(sidecar_lrc_path(path)).unwrap_or_default();
    }
    let info = std::fs::metadata(path).ok();
    let timestamp = |time: Option<std::time::SystemTime>| {
        time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64)
    };
    Ok(LibraryTrack {
        path: path.to_owned(),
        metadata,
        duration_seconds: tagged_file.properties().duration().as_secs(),
        created_time: timestamp(info.as_ref().and_then(|m| m.created().ok())),
        modified_time: timestamp(info.as_ref().and_then(|m| m.modified().ok())),
        writable: info.as_ref().is_some_and(|m| !m.permissions().readonly()),
    })
}

pub fn write_selected_fields(
    path: &Path,
    metadata: &TrackMetadata,
    fields: &[MetadataField],
) -> Result<()> {
    if fields.is_empty() {
        bail!("至少选择一个要写入的标签字段");
    }
    if fields.contains(&MetadataField::TrackNumber)
        && !metadata.track_number.trim().is_empty()
        && metadata.track_number.trim().parse::<u32>().is_err()
    {
        bail!("音轨序号应为非负整数，留空可清除");
    }
    let year_trimmed = metadata.year.trim();
    if fields.contains(&MetadataField::Year)
        && !year_trimmed.is_empty()
        && (year_trimmed.len() != 4 || !year_trimmed.bytes().all(|b| b.is_ascii_digit()))
    {
        bail!("年份应为四位数字，留空可清除");
    }
    if fields.contains(&MetadataField::Cover) && metadata.cover.is_none() {
        bail!("请先选择或匹配封面图片");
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
        if let (Some(key), Some(item)) = (field.extra_key(), field.item_key()) {
            let value = metadata.extra.get(key).cloned().unwrap_or_default();
            tag.remove_key(item);
            if !value.trim().is_empty() && !tag.insert_text(item, value) {
                bail!(
                    "该格式不支持写入字段：{}",
                    MetadataField::LABELS
                        [MetadataField::ALL.iter().position(|f| f == field).unwrap()]
                );
            }
            continue;
        }
        match field {
            MetadataField::Cover => {
                if let Some(bytes) = &metadata.cover {
                    let mut picture = lofty::picture::Picture::from_reader(
                        &mut std::io::Cursor::new(bytes.as_slice()),
                    )
                    .context("封面必须是有效的 JPEG 或 PNG 图片")?;
                    picture.set_pic_type(lofty::picture::PictureType::CoverFront);
                    tag.remove_picture_type(lofty::picture::PictureType::CoverFront);
                    tag.push_picture(picture);
                }
            }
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
                let value = crate::lyrics::embedded_lrc(&metadata.lyrics);
                if !value.trim().is_empty() {
                    let key = if ItemKey::Lyrics.map_key(tag_type).is_some() {
                        ItemKey::Lyrics
                    } else {
                        ItemKey::UnsyncLyrics
                    };
                    tag.insert_text(key, value);
                }
            }
            MetadataField::Genre => {
                tag.set_genre(metadata.genre.clone());
            }
            MetadataField::Year => {
                if ItemKey::Year.map_key(tag_type).is_some() {
                    tag.insert_text(ItemKey::Year, metadata.year.clone());
                } else {
                    // ID3v2/MP4 store the year in the recording timestamp.
                    let suffix = tag
                        .get_string(ItemKey::RecordingDate)
                        .and_then(|date| date.get(4..))
                        .unwrap_or_default()
                        .to_owned();
                    tag.remove_key(ItemKey::RecordingDate);
                    if !year_trimmed.is_empty() {
                        tag.insert_text(
                            ItemKey::RecordingDate,
                            format!("{}{}", year_trimmed, suffix),
                        );
                    }
                }
            }
            _ if field.extra_key().is_some() => unreachable!(),
            MetadataField::TrackNumber => {
                if let Ok(number) = metadata.track_number.trim().parse::<u32>() {
                    tag.set_track(number);
                } else {
                    tag.remove_track();
                }
            }
            _ => unreachable!("extra fields handled above"),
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
    Cover,
    Composer,
    Lyricist,
    Comment,
    Copyright,
    Publisher,
    Language,
    DiscNumber,
    DiscTotal,
    TrackTotal,
    Bpm,
    Conductor,
    Isrc,
    ReleaseDate,
}
impl MetadataField {
    pub const COUNT: usize = 22;
    pub const EXTRA_INPUTS: [Self; 17] = [
        Self::AlbumArtist,
        Self::Genre,
        Self::Year,
        Self::TrackNumber,
        Self::Composer,
        Self::Lyricist,
        Self::Comment,
        Self::Copyright,
        Self::Publisher,
        Self::Language,
        Self::DiscNumber,
        Self::DiscTotal,
        Self::TrackTotal,
        Self::Bpm,
        Self::Conductor,
        Self::Isrc,
        Self::ReleaseDate,
    ];
    pub const ALL: [Self; 22] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Lyrics,
        Self::AlbumArtist,
        Self::Genre,
        Self::Year,
        Self::TrackNumber,
        Self::Cover,
        Self::Composer,
        Self::Lyricist,
        Self::Comment,
        Self::Copyright,
        Self::Publisher,
        Self::Language,
        Self::DiscNumber,
        Self::DiscTotal,
        Self::TrackTotal,
        Self::Bpm,
        Self::Conductor,
        Self::Isrc,
        Self::ReleaseDate,
    ];
    pub const LABELS: [&'static str; 22] = [
        "歌曲名",
        "歌手",
        "专辑",
        "歌词",
        "专辑歌手",
        "流派",
        "年份",
        "音轨序号",
        "封面",
        "作曲",
        "作词",
        "备注",
        "版权",
        "发行方",
        "语言",
        "碟号",
        "总碟数",
        "总曲数",
        "BPM",
        "指挥",
        "ISRC",
        "发行日期",
    ];
    pub fn extra_key(self) -> Option<&'static str> {
        match self {
            Self::Composer => Some("composer"),
            Self::Lyricist => Some("lyricist"),
            Self::Comment => Some("comment"),
            Self::Copyright => Some("copyright"),
            Self::Publisher => Some("publisher"),
            Self::Language => Some("language"),
            Self::DiscNumber => Some("disc_number"),
            Self::DiscTotal => Some("disc_total"),
            Self::TrackTotal => Some("track_total"),
            Self::Bpm => Some("bpm"),
            Self::Conductor => Some("conductor"),
            Self::Isrc => Some("isrc"),
            Self::ReleaseDate => Some("release_date"),
            _ => None,
        }
    }
    pub fn item_key(self) -> Option<ItemKey> {
        match self {
            Self::Composer => Some(ItemKey::Composer),
            Self::Lyricist => Some(ItemKey::Lyricist),
            Self::Comment => Some(ItemKey::Comment),
            Self::Copyright => Some(ItemKey::CopyrightMessage),
            Self::Publisher => Some(ItemKey::Publisher),
            Self::Language => Some(ItemKey::Language),
            Self::DiscNumber => Some(ItemKey::DiscNumber),
            Self::DiscTotal => Some(ItemKey::DiscTotal),
            Self::TrackTotal => Some(ItemKey::TrackTotal),
            Self::Bpm => Some(ItemKey::Bpm),
            Self::Conductor => Some(ItemKey::Conductor),
            Self::Isrc => Some(ItemKey::Isrc),
            Self::ReleaseDate => Some(ItemKey::RecordingDate),
            _ => None,
        }
    }
    pub fn value(self, metadata: &TrackMetadata) -> &str {
        match self {
            Self::Composer => metadata
                .extra
                .get("composer")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Lyricist => metadata
                .extra
                .get("lyricist")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Comment => metadata
                .extra
                .get("comment")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Copyright => metadata
                .extra
                .get("copyright")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Publisher => metadata
                .extra
                .get("publisher")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Language => metadata
                .extra
                .get("language")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::DiscNumber => metadata
                .extra
                .get("disc_number")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::DiscTotal => metadata
                .extra
                .get("disc_total")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::TrackTotal => metadata
                .extra
                .get("track_total")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Bpm => metadata
                .extra
                .get("bpm")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Conductor => metadata
                .extra
                .get("conductor")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Isrc => metadata
                .extra
                .get("isrc")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::ReleaseDate => metadata
                .extra
                .get("release_date")
                .map(String::as_str)
                .unwrap_or_default(),
            Self::Title => &metadata.title,
            Self::Artist => &metadata.artist,
            Self::Album => &metadata.album,
            Self::Lyrics => &metadata.lyrics,
            Self::AlbumArtist => &metadata.album_artist,
            Self::Genre => &metadata.genre,
            Self::Year => &metadata.year,
            Self::TrackNumber => &metadata.track_number,
            Self::Cover => {
                if metadata.has_cover || metadata.cover.is_some() {
                    "已有封面"
                } else {
                    ""
                }
            }
        }
    }
}
pub fn read_cover(path: &Path) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
    let file = Probe::open(path)?.read()?;
    Ok(file
        .primary_tag()
        .or_else(|| file.first_tag())
        .and_then(|tag| {
            tag.pictures()
                .iter()
                .find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront)
                .or_else(|| tag.pictures().first())
        })
        .filter(|p| p.data().len() <= 10 * 1024 * 1024)
        .map(|p| std::sync::Arc::new(p.data().to_vec())))
}

pub fn sidecar_lrc_path(audio_path: &Path) -> PathBuf {
    audio_path.with_extension("lrc")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summaries_skip_sidecar_lyrics_while_full_reads_keep_them() {
        let dir = std::env::temp_dir().join(format!(
            "musicdesk-summary-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        std::fs::write(path.with_extension("lrc"), "[00:01.00]旁白歌词").unwrap();
        let summary = read_track_summary(&path).unwrap();
        assert!(summary.metadata.lyrics.is_empty());
        let full = read_track(&path).unwrap();
        assert!(full.metadata.lyrics.contains("旁白歌词"));
        std::fs::remove_dir_all(dir).ok();
    }
    #[test]
    fn selected_fields_round_trip_across_common_formats() {
        let fixtures: [(&str, &[u8]); 5] = [
            ("mp3", include_bytes!("../tests/fixtures/tone.mp3")),
            ("flac", include_bytes!("../tests/fixtures/tone.flac")),
            ("m4a", include_bytes!("../tests/fixtures/tone.m4a")),
            ("ogg", include_bytes!("../tests/fixtures/tone.ogg")),
            ("opus", include_bytes!("../tests/fixtures/tone.opus")),
        ];
        let dir = std::env::temp_dir().join(format!(
            "musicdesk-tags-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (ext, bytes) in fixtures {
            let path = dir.join(format!("track.{ext}"));
            std::fs::write(&path, bytes).unwrap();
            let original = TrackMetadata {
                title: "Original".into(),
                artist: "Artist".into(),
                album: "Album".into(),
                lyrics: "[00:01.000]hello".into(),
                ..Default::default()
            };
            write_selected_fields(
                &path,
                &original,
                &[
                    MetadataField::Title,
                    MetadataField::Artist,
                    MetadataField::Album,
                    MetadataField::Lyrics,
                ],
            )
            .unwrap_or_else(|e| panic!("{ext}: {e}"));
            let update = TrackMetadata {
                title: "Edited".into(),
                artist: "Must not overwrite".into(),
                lyrics: String::new(),
                ..Default::default()
            };
            write_selected_fields(&path, &update, &[MetadataField::Title]).unwrap();
            let actual = read_track(&path).unwrap();
            assert_eq!(actual.metadata.title, "Edited", "{ext}");
            assert_eq!(actual.metadata.artist, "Artist", "{ext}");
            assert_eq!(actual.metadata.album, "Album", "{ext}");
            assert_eq!(actual.metadata.lyrics, original.lyrics, "{ext}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn unsupported_file_is_not_rewritten() {
        let path =
            std::env::temp_dir().join(format!("musicdesk-unsupported-{}.bin", std::process::id()));
        let original = b"not an audio file";
        std::fs::write(&path, original).unwrap();
        assert!(
            write_selected_fields(&path, &TrackMetadata::default(), &[MetadataField::Title])
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::remove_file(path).unwrap();
    }
}

pub fn sort_indices(
    tracks: &[LibraryTrack],
    rows: &mut [usize],
    sort: crate::settings::LibrarySort,
    descending: bool,
) {
    use crate::settings::LibrarySort;
    let text = |track: &LibraryTrack| match sort {
        LibrarySort::Filename => track
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase(),
        LibrarySort::Title => {
            if track.metadata.title.is_empty() {
                track
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
            } else {
                track.metadata.title.to_lowercase()
            }
        }
        LibrarySort::Artist => track.metadata.artist.to_lowercase(),
        LibrarySort::Album => track.metadata.album.to_lowercase(),
        LibrarySort::Duration | LibrarySort::ModifiedTime => String::new(),
        LibrarySort::Format => track
            .path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase(),
    };
    use std::cmp::Reverse;
    match (sort, descending) {
        (LibrarySort::ModifiedTime, false) => {
            rows.sort_by_key(|&i| (tracks[i].modified_time, &tracks[i].path))
        }
        (LibrarySort::ModifiedTime, true) => {
            rows.sort_by_key(|&i| (Reverse(tracks[i].modified_time), &tracks[i].path))
        }
        (LibrarySort::Duration, false) => {
            rows.sort_by_cached_key(|&i| (tracks[i].duration_seconds, &tracks[i].path))
        }
        (LibrarySort::Duration, true) => {
            rows.sort_by_cached_key(|&i| (Reverse(tracks[i].duration_seconds), &tracks[i].path))
        }
        (_, false) => rows.sort_by_cached_key(|&i| (text(&tracks[i]), &tracks[i].path)),
        (_, true) => rows.sort_by_cached_key(|&i| (Reverse(text(&tracks[i])), &tracks[i].path)),
    }
}
#[cfg(test)]
mod sort_tests {
    use super::*;
    use crate::settings::LibrarySort;
    #[test]
    fn library_sort_preserves_indices_and_sorts_duration_numerically() {
        let tracks = vec![
            LibraryTrack {
                path: "b.mp3".into(),
                metadata: TrackMetadata {
                    title: "A".into(),
                    ..Default::default()
                },
                duration_seconds: 90,
                writable: true,
                modified_time: 300,
                created_time: 0,
            },
            LibraryTrack {
                path: "a.mp3".into(),
                metadata: TrackMetadata {
                    title: "B".into(),
                    ..Default::default()
                },
                duration_seconds: 200,
                writable: true,
                modified_time: 0,
                created_time: 0,
            },
        ];
        let mut rows = vec![0, 1];
        sort_indices(&tracks, &mut rows, LibrarySort::Filename, false);
        assert_eq!(rows, [1, 0]);
        sort_indices(&tracks, &mut rows, LibrarySort::Title, false);
        assert_eq!(rows, [0, 1]);
        sort_indices(&tracks, &mut rows, LibrarySort::Duration, true);
        assert_eq!(rows, [1, 0]);
        sort_indices(&tracks, &mut rows, LibrarySort::ModifiedTime, false);
        assert_eq!(rows, [1, 0]);
        sort_indices(&tracks, &mut rows, LibrarySort::ModifiedTime, true);
        assert_eq!(rows, [0, 1]);
        let mut filtered = vec![0];
        sort_indices(&tracks, &mut filtered, LibrarySort::Duration, true);
        assert_eq!(filtered, [0]);
    }

    #[test]
    fn library_sort_orders_file_types_in_both_directions() {
        let tracks = vec![
            LibraryTrack {
                path: "song.mp3".into(),
                metadata: TrackMetadata::default(),
                duration_seconds: 0,
                writable: true,
                modified_time: 0,
                created_time: 0,
            },
            LibraryTrack {
                path: "song.flac".into(),
                metadata: TrackMetadata::default(),
                duration_seconds: 0,
                writable: true,
                modified_time: 0,
                created_time: 0,
            },
        ];
        let mut rows = vec![0, 1];
        sort_indices(&tracks, &mut rows, LibrarySort::Format, false);
        assert_eq!(rows, [1, 0]);
        sort_indices(&tracks, &mut rows, LibrarySort::Format, true);
        assert_eq!(rows, [0, 1]);
    }
}

#[cfg(test)]
mod extended_tests {
    use super::*;
    #[test]
    fn year_roundtrips_and_preserves_timestamp_precision() {
        let dir = std::env::temp_dir().join(format!("musicdesk-year-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (ext, bytes) in [
            (
                "mp3",
                include_bytes!("../tests/fixtures/tone.mp3").as_slice(),
            ),
            (
                "flac",
                include_bytes!("../tests/fixtures/tone.flac").as_slice(),
            ),
            (
                "m4a",
                include_bytes!("../tests/fixtures/tone.m4a").as_slice(),
            ),
            (
                "ogg",
                include_bytes!("../tests/fixtures/tone.ogg").as_slice(),
            ),
            (
                "opus",
                include_bytes!("../tests/fixtures/tone.opus").as_slice(),
            ),
        ] {
            let path = dir.join(format!("year.{ext}"));
            std::fs::write(&path, bytes).unwrap();
            let mut metadata = TrackMetadata::default();
            metadata
                .extra
                .insert("release_date".into(), "2025-11-13".into());
            write_selected_fields(&path, &metadata, &[MetadataField::ReleaseDate]).unwrap();
            metadata.year = "2026".into();
            write_selected_fields(&path, &metadata, &[MetadataField::Year]).unwrap();
            let actual = read_track(&path).unwrap().metadata;
            assert_eq!(actual.year, "2026", "{ext}");
            assert!(
                MetadataField::ReleaseDate
                    .value(&actual)
                    .ends_with("-11-13"),
                "{ext}"
            );
            let before = std::fs::read(&path).unwrap();
            metadata.year = "invalid".into();
            assert!(write_selected_fields(&path, &metadata, &[MetadataField::Year]).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn extended_fields_roundtrip_without_changing_identity() {
        let dir = std::env::temp_dir().join(format!(
            "musicdesk-extra-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (ext, bytes) in [
            (
                "mp3",
                include_bytes!("../tests/fixtures/tone.mp3").as_slice(),
            ),
            (
                "flac",
                include_bytes!("../tests/fixtures/tone.flac").as_slice(),
            ),
            (
                "m4a",
                include_bytes!("../tests/fixtures/tone.m4a").as_slice(),
            ),
            (
                "ogg",
                include_bytes!("../tests/fixtures/tone.ogg").as_slice(),
            ),
            (
                "opus",
                include_bytes!("../tests/fixtures/tone.opus").as_slice(),
            ),
        ] {
            let p = dir.join(format!("track.{ext}"));
            std::fs::write(&p, bytes).unwrap();
            let original = TrackMetadata {
                title: "Keep title".into(),
                artist: "Keep artist".into(),
                ..Default::default()
            };
            write_selected_fields(
                &p,
                &original,
                &[MetadataField::Title, MetadataField::Artist],
            )
            .unwrap();
            for f in MetadataField::ALL
                .into_iter()
                .filter(|f| f.extra_key().is_some())
            {
                let value = match f {
                    MetadataField::DiscNumber => "2",
                    MetadataField::DiscTotal => "3",
                    MetadataField::TrackTotal => "12",
                    MetadataField::Bpm => "120",
                    MetadataField::ReleaseDate => "2026-11-13",
                    MetadataField::Isrc => "USAAA2600001",
                    MetadataField::Language => "eng",
                    _ => "Example",
                };
                let mut m = TrackMetadata::default();
                m.extra.insert(f.extra_key().unwrap().into(), value.into());
                let before = std::fs::read(&p).unwrap();
                match write_selected_fields(&p, &m, &[f]) {
                    Ok(()) => {
                        let actual = read_track(&p).unwrap();
                        assert_eq!(f.value(&actual.metadata), value, "{ext} {f:?}");
                        assert_eq!(actual.metadata.title, "Keep title");
                        assert_eq!(actual.metadata.artist, "Keep artist");
                    }
                    Err(e) => {
                        assert!(e.to_string().contains("不支持"), "{ext} {f:?}: {e}");
                        assert_eq!(before, std::fs::read(&p).unwrap());
                    }
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
