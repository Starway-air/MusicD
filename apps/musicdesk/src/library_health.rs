use crate::library::LibraryTrack;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HealthFilter {
    #[default]
    All,
    MissingCover,
    MissingLyrics,
    MissingArtistOrAlbum,
    Duplicates,
}

impl HealthFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::MissingCover => "缺封面",
            Self::MissingLyrics => "缺歌词",
            Self::MissingArtistOrAlbum => "缺歌手/专辑",
            Self::Duplicates => "重复曲目",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateGroup {
    pub key: String,
    pub keep: PathBuf,
    pub redundant: Vec<PathBuf>,
}

/// Finds tracks with matching normalized titles and artists.
///
/// Tracks whose durations differ from a group's first track by more than eight
/// seconds are placed in a separate group to avoid merging alternate versions.
pub fn find_duplicate_groups(tracks: &[&LibraryTrack]) -> Vec<DuplicateGroup> {
    let mut candidates: HashMap<(String, String), Vec<&LibraryTrack>> = HashMap::new();
    for track in tracks {
        let title = normalized_identity(&track.metadata.title);
        let artist = normalized_identity(&track.metadata.artist);
        if !title.is_empty() && !artist.is_empty() {
            candidates.entry((title, artist)).or_default().push(track);
        }
    }

    let mut groups = Vec::new();
    for ((title, artist), mut matching) in candidates {
        matching.sort_by(|left, right| left.path.cmp(&right.path));
        let mut partitions: Vec<Vec<&LibraryTrack>> = Vec::new();
        for track in matching {
            let partition = partitions.iter_mut().find(|partition| {
                let first_duration = partition[0].duration_seconds;
                first_duration == 0
                    || track.duration_seconds == 0
                    || first_duration.abs_diff(track.duration_seconds) <= 8
            });
            if let Some(partition) = partition {
                partition.push(track);
            } else {
                partitions.push(vec![track]);
            }
        }

        for mut partition in partitions.into_iter().filter(|group| group.len() >= 2) {
            partition.sort_by(|left, right| keep_priority(right, left));
            let keep = partition[0].path.clone();
            let mut redundant: Vec<PathBuf> = partition
                .into_iter()
                .skip(1)
                .map(|track| track.path.clone())
                .collect();
            redundant.sort();
            groups.push(DuplicateGroup {
                key: format!("{title} - {artist}"),
                keep,
                redundant,
            });
        }
    }

    groups.sort_by(|left, right| {
        left.key
            .cmp(&right.key)
            .then_with(|| left.keep.cmp(&right.keep))
    });
    groups
}

fn keep_priority(left: &&LibraryTrack, right: &&LibraryTrack) -> std::cmp::Ordering {
    let left_priority = (
        is_lossless(&left.path),
        std::fs::metadata(&left.path)
            .map(|metadata| metadata.len())
            .unwrap_or_default(),
        left.metadata.has_cover,
        left.modified_time,
    );
    let right_priority = (
        is_lossless(&right.path),
        std::fs::metadata(&right.path)
            .map(|metadata| metadata.len())
            .unwrap_or_default(),
        right.metadata.has_cover,
        right.modified_time,
    );
    left_priority
        .cmp(&right_priority)
        .then_with(|| right.path.cmp(&left.path))
}

fn is_lossless(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "flac" | "wav" | "alac" | "ape" | "aiff"
            )
        })
}

fn normalized_identity(value: &str) -> String {
    let value = strip_quality_suffixes(value.trim());
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn strip_quality_suffixes(value: &str) -> &str {
    let mut end = value.trim_end();
    loop {
        let Some(opening) = end.rfind(|character| matches!(character, '[' | '(')) else {
            break;
        };
        let closing = end[opening..].chars().next_back().unwrap_or_default();
        if !matches!(
            (end.as_bytes()[opening], closing),
            (b'[', ']') | (b'(', ')')
        ) {
            break;
        }
        let marker = end[opening + 1..end.len() - 1].trim();
        if !is_quality_marker(marker) {
            break;
        }
        end = value[..opening].trim_end();
    }
    end
}

fn is_quality_marker(marker: &str) -> bool {
    let marker = marker.trim().to_ascii_lowercase();
    matches!(
        marker.as_str(),
        "flac" | "wav" | "alac" | "ape" | "aiff" | "hi-res" | "hi res" | "mqa"
    ) || marker.ends_with("k") && marker[..marker.len() - 1].parse::<u32>().is_ok()
}

pub fn duplicate_path_set(groups: &[DuplicateGroup]) -> HashSet<PathBuf> {
    groups
        .iter()
        .flat_map(|group| std::iter::once(&group.keep).chain(group.redundant.iter()))
        .cloned()
        .collect()
}

pub fn matches_health_filter(
    track: &LibraryTrack,
    filter: HealthFilter,
    duplicate_paths: &HashSet<PathBuf>,
) -> bool {
    match filter {
        HealthFilter::All => true,
        HealthFilter::MissingCover => !track.metadata.has_cover,
        HealthFilter::MissingLyrics => {
            track.metadata.lyrics.trim().is_empty() && !has_sidecar_lyrics(&track.path)
        }
        HealthFilter::MissingArtistOrAlbum => {
            track.metadata.artist.trim().is_empty() || track.metadata.album.trim().is_empty()
        }
        HealthFilter::Duplicates => duplicate_paths.contains(&track.path),
    }
}

fn has_sidecar_lyrics(audio_path: &Path) -> bool {
    let Some(directory) = audio_path.parent() else {
        return false;
    };
    let directory = if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    };
    let Some(stem) = audio_path.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    std::fs::read_dir(directory).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            path.file_stem()
                .and_then(|sidecar_stem| sidecar_stem.to_str())
                .is_some_and(|sidecar_stem| sidecar_stem.eq_ignore_ascii_case(stem))
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        matches!(extension.to_ascii_lowercase().as_str(), "lrc" | "ttml")
                    })
        })
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedFilenameTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub track_number: Option<u32>,
}

pub fn parse_tags_from_filename(path: &Path) -> ParsedFilenameTags {
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return ParsedFilenameTags::default();
    };
    let mut name = strip_quality_suffixes(stem).trim().to_owned();
    let mut tags = ParsedFilenameTags::default();

    let digit_count = name.bytes().take_while(u8::is_ascii_digit).count();
    if digit_count > 0 {
        let separator_start = digit_count;
        let separator_end = name[separator_start..]
            .char_indices()
            .find_map(|(offset, character)| (!character.is_whitespace()).then_some(offset))
            .map(|offset| separator_start + offset)
            .unwrap_or(name.len());
        let separator = name[separator_end..].chars().next();
        if separator.is_some_and(|character| matches!(character, '.' | '-' | '_' | '、')) {
            let number = name[..digit_count].parse::<u32>().ok();
            let content_start = separator_end + separator.unwrap_or_default().len_utf8();
            name = name[content_start..].trim().to_owned();
            tags.track_number = number;
        }
    }

    let split = [" - ", " – ", " — "].into_iter().find_map(|separator| {
        name.find(separator)
            .map(|position| (position, separator.len()))
    });
    if let Some((split, separator_len)) = split {
        let artist = name[..split].trim();
        let title = name[split + separator_len..].trim();
        if !artist.is_empty() && !title.is_empty() {
            tags.artist = Some(artist.to_owned());
            tags.title = Some(title.to_owned());
        }
    }
    if tags.title.is_none() && !name.trim().is_empty() {
        tags.title = Some(name.trim().to_owned());
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::TrackMetadata;
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "musicdesk-library-health-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn track(path: PathBuf, title: &str, artist: &str, duration: u64) -> LibraryTrack {
        LibraryTrack {
            path,
            metadata: TrackMetadata {
                title: title.to_owned(),
                artist: artist.to_owned(),
                ..Default::default()
            },
            duration_seconds: duration,
            writable: true,
            modified_time: 0,
            created_time: 0,
        }
    }

    #[test]
    fn duplicate_retention_prefers_lossless_then_size_cover_and_modified_time() {
        let dir = TempDir::new();
        let mp3_path = dir.path("song.mp3");
        let flac_path = dir.path("song.flac");
        fs::write(&mp3_path, vec![0; 4096]).unwrap();
        fs::write(&flac_path, vec![0; 8]).unwrap();
        let mut mp3 = track(mp3_path, "Song", "Artist", 180);
        let flac = track(flac_path.clone(), " song [FLAC] ", "artist", 182);
        mp3.metadata.has_cover = true;

        let groups = find_duplicate_groups(&[&mp3, &flac]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].keep, flac_path);
        assert_eq!(groups[0].redundant, vec![mp3.path.clone()]);
        assert_eq!(duplicate_path_set(&groups).len(), 2);
    }

    #[test]
    fn duration_difference_splits_versions() {
        let dir = TempDir::new();
        let first = track(dir.path("a-first.mp3"), "Live Song", "Artist", 180);
        let close = track(dir.path("b-close.mp3"), "live song", "artist", 188);
        let different = track(dir.path("z-different.mp3"), "Live Song", "Artist", 189);
        let groups = find_duplicate_groups(&[&first, &close, &different]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].redundant.len(), 1);
        assert_eq!(groups[0].keep, first.path);
        assert_eq!(groups[0].redundant[0], close.path);
    }

    #[test]
    fn health_filters_include_sidecar_and_metadata_cases() {
        let dir = TempDir::new();
        let audio_path = dir.path("track.mp3");
        fs::write(dir.path("TRACK.LRC"), "[00:01.00]lyrics").unwrap();
        let mut item = track(audio_path.clone(), "Track", " ", 0);
        item.metadata.album = "Album".to_owned();
        assert!(matches_health_filter(
            &item,
            HealthFilter::MissingCover,
            &HashSet::new()
        ));
        assert!(!matches_health_filter(
            &item,
            HealthFilter::MissingLyrics,
            &HashSet::new()
        ));
        assert!(matches_health_filter(
            &item,
            HealthFilter::MissingArtistOrAlbum,
            &HashSet::new()
        ));
        assert!(matches_health_filter(
            &item,
            HealthFilter::All,
            &HashSet::new()
        ));
        assert_eq!(HealthFilter::Duplicates.label(), "重复曲目");
    }

    #[test]
    fn filename_parser_handles_artist_track_number_and_quality_suffixes() {
        let cases = [
            (
                "01. 周杰伦 - 晴天.flac",
                Some("周杰伦"),
                Some("晴天"),
                Some(1),
            ),
            (
                "01 - 周杰伦 - 晴天.mp3",
                Some("周杰伦"),
                Some("晴天"),
                Some(1),
            ),
            (
                "周杰伦 - 晴天 [FLAC].flac",
                Some("周杰伦"),
                Some("晴天"),
                None,
            ),
            ("02. 晴天.mp3", None, Some("晴天"), Some(2)),
            ("晴天 [Hi-Res] (320k) [MQA].mp3", None, Some("晴天"), None),
            ("no-extension", None, Some("no-extension"), None),
            ("   .flac", None, None, None),
        ];

        for (filename, artist, title, track_number) in cases {
            let parsed = parse_tags_from_filename(Path::new(filename));
            assert_eq!(parsed.artist.as_deref(), artist, "{filename}");
            assert_eq!(parsed.title.as_deref(), title, "{filename}");
            assert_eq!(parsed.track_number, track_number, "{filename}");
        }
    }

    #[test]
    fn live_version_suffix_is_preserved_while_quality_suffix_is_ignored() {
        assert_eq!(normalized_identity("Song (Live)"), "song (live)");
        assert_eq!(normalized_identity("Song [FLAC] (320k)"), "song");
    }
}
