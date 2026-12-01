use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioQuality {
    pub id: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub detail: Cow<'static, str>,
}

impl AudioQuality {
    const fn native(id: &'static str, label: &'static str, detail: &'static str) -> Self {
        Self {
            id: Cow::Borrowed(id),
            label: Cow::Borrowed(label),
            detail: Cow::Borrowed(detail),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    pub provider_id: &'static str,
    pub platform: &'static str,
    pub source_name: &'static str,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_seconds: Option<u64>,
    pub cover_url: Option<String>,
}

impl Song {
    pub fn source_label(&self) -> String {
        crate::plugins::source_label(self)
    }
    pub fn key(&self) -> String {
        format!("{}:{}:{}", self.provider_id, self.platform, self.id)
    }
    pub fn qualities(&self) -> Vec<AudioQuality> {
        if matches!(self.provider_id, "lx" | "folium") {
            return crate::plugins::bridge::supported_qualities(self);
        }
        qualities_for(self.platform).to_vec()
    }

    pub fn duration_text(&self) -> String {
        self.duration_seconds
            .map(|seconds| format!("{:02}:{:02}", seconds / 60, seconds % 60))
            .unwrap_or_else(|| "--:--".to_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricCandidate {
    pub text: String,
    pub word_synchronized: bool,
    pub translated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadDescriptor {
    pub url: String,
    pub format: String,
    pub song: Song,
    pub embedded_lyrics: Option<String>,
    pub size_bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QualityStatus {
    Available,
    Unavailable,
    LoginRequired,
    VipRequired,
    Unreleased,
    Unknown,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SizeSource {
    Api,
    HttpRange,
    FileStat,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackQualityOption {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub is_effect: bool,
    pub status: QualityStatus,
    pub status_reason: Option<String>,
    pub format: Option<String>,
    pub codec: Option<String>,
    pub bitrate: Option<u64>,
    pub sample_rate: Option<u64>,
    pub bit_depth: Option<u64>,
    pub estimated_bytes: Option<u64>,
    pub size_source: SizeSource,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadErrorCode {
    NoSearchResult,
    QualityUnsupported,
    QualityUnavailable,
    AuthOrVipRequired,
    NetworkError,
    DiskWriteError,
    SizeOutOfRange,
    Cancelled,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Downloaded,
    Reused,
    Downgraded,
    Skipped,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SizeSelectionPolicy {
    pub target_bytes: u64,
    pub tolerance_bytes: u64,
    pub skip_if_out_of_range: bool,
    pub max_probe_downloads: usize,
    pub allow_effects: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadOutcome {
    pub ok: bool,
    pub status: DownloadStatus,
    pub error_code: Option<DownloadErrorCode>,
    pub error: Option<String>,
    pub path: Option<PathBuf>,
    pub platform: String,
    pub provider_id: String,
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub requested_quality: String,
    pub actual_quality: Option<String>,
    pub downgraded: bool,
    pub format: Option<String>,
    pub bitrate: Option<u64>,
    pub sample_rate: Option<u64>,
    pub bit_depth: Option<u64>,
    pub actual_bytes: Option<u64>,
    pub estimated_bytes: Option<u64>,
    pub size_source: SizeSource,
    pub reused: bool,
    pub skipped: bool,
    pub candidates_checked: Vec<TrackQualityOption>,
}

pub fn is_effect_quality(quality_id: &str) -> bool {
    matches!(
        quality_id,
        "jyeffect" | "sky" | "atmos" | "atmos_plus" | "dolby"
    )
}

pub(crate) fn quality_rank(quality_id: &str) -> Option<u8> {
    match quality_id {
        "standard" | "128k" => Some(0),
        "192k" => Some(1),
        "exhigh" | "320k" | "high" => Some(2),
        "lossless" | "flac" => Some(3),
        "hires" | "flac24bit" | "24bit" => Some(4),
        "jymaster" | "master" => Some(5),
        _ => None,
    }
}

pub fn normalize_quality_for_platform(
    platform: &str,
    provider_id: &str,
    requested: &str,
) -> Option<&'static str> {
    let qualities = match (provider_id, platform) {
        ("lx", _) => LX_QUALITIES,
        (_, "netease" | "qq" | "kugou") => qualities_for(platform),
        _ => return None,
    };
    let requested = requested.trim().to_ascii_lowercase();
    let rank = quality_rank(&requested);
    let matched = qualities
        .iter()
        .find(|quality| quality.id == requested)
        .or_else(|| {
            qualities
                .iter()
                .find(|quality| rank.is_some_and(|rank| quality_rank(&quality.id) == Some(rank)))
        })?;
    match matched.id {
        Cow::Borrowed(id) => Some(id),
        Cow::Owned(_) => None,
    }
}

pub(crate) fn native_quality(song: &Song, requested: &str) -> Option<String> {
    if !matches!(song.provider_id, "lx" | "folium") {
        return normalize_quality_for_platform(song.platform, song.provider_id, requested)
            .map(str::to_owned);
    }
    let requested = requested.trim();
    let options = song.qualities();
    options
        .iter()
        .find(|option| option.id.eq_ignore_ascii_case(requested))
        .or_else(|| {
            let normalized = requested.to_ascii_lowercase();
            let rank = quality_rank(&normalized)?;
            options
                .iter()
                .find(|option| quality_rank(&option.id) == Some(rank))
        })
        .map(|option| option.id.to_string())
}

pub(crate) fn lx_quality(id: &str) -> AudioQuality {
    LX_QUALITIES
        .iter()
        .find(|quality| quality.id == id)
        .cloned()
        .unwrap_or_else(|| AudioQuality {
            id: id.to_owned().into(),
            label: id.to_owned().into(),
            detail: Cow::Borrowed("插件声明的音质"),
        })
}

pub fn qualities_for(platform: &str) -> &'static [AudioQuality] {
    const NETEASE: &[AudioQuality] = &[
        AudioQuality::native("standard", "标准", "128 kbps"),
        AudioQuality::native("exhigh", "极高", "320 kbps"),
        AudioQuality::native("lossless", "无损", "FLAC"),
        AudioQuality::native("hires", "Hi-Res", "高解析"),
        AudioQuality::native("jyeffect", "鲸云音效", "空间音效"),
        AudioQuality::native("sky", "沉浸环绕", "空间音频"),
        AudioQuality::native("jymaster", "母带", "Master"),
    ];
    const SHARED: &[AudioQuality] = &[
        AudioQuality::native("128k", "标准", "128 kbps"),
        AudioQuality::native("320k", "高品质", "320 kbps"),
        AudioQuality::native("flac", "无损", "FLAC"),
        AudioQuality::native("hires", "Hi-Res", "高解析"),
        AudioQuality::native("master", "母带", "Master"),
    ];
    if platform == "netease" {
        NETEASE
    } else {
        SHARED
    }
}

pub const LX_QUALITIES: &[AudioQuality] = &[
    AudioQuality::native("128k", "标准", "128 kbps"),
    AudioQuality::native("192k", "较高", "192 kbps"),
    AudioQuality::native("320k", "极高", "320 kbps"),
    AudioQuality::native("flac", "无损", "FLAC"),
    AudioQuality::native("flac24bit", "Hi-Res", "24-bit FLAC"),
    AudioQuality::native("24bit", "24-bit", "高解析"),
    AudioQuality::native("hires", "Hi-Res", "高解析"),
    AudioQuality::native("atmos", "全景声", "Dolby Atmos"),
    AudioQuality::native("atmos_plus", "全景声增强", "Dolby Atmos Plus"),
    AudioQuality::native("master", "母带", "Master"),
    AudioQuality::native("dolby", "杜比", "空间音频"),
    AudioQuality::native("sky", "沉浸环绕", "空间音频"),
    AudioQuality::native("jymaster", "母带", "Master"),
    AudioQuality::native("jyeffect", "鲸云音效", "空间音效"),
    AudioQuality::native("standard", "标准", "128 kbps"),
    AudioQuality::native("exhigh", "极高", "320 kbps"),
    AudioQuality::native("lossless", "无损", "FLAC"),
];

#[cfg(test)]
pub fn best_lyrics(candidates: impl IntoIterator<Item = LyricCandidate>) -> Option<LyricCandidate> {
    candidates
        .into_iter()
        .filter(|candidate| !candidate.text.trim().is_empty())
        .max_by_key(|candidate| (candidate.word_synchronized, !candidate.translated))
}

pub fn looks_word_synchronized(text: &str) -> bool {
    if text.contains("<") && text.contains(">") {
        return true;
    }
    text.lines().take(12).any(|line| {
        let Some(open) = line.find('(') else {
            return false;
        };
        let Some((timing, _)) = line[open + 1..].split_once(')') else {
            return false;
        };
        let mut parts = timing.split(',');
        matches!((parts.next(), parts.next(), parts.next()), (Some(offset), Some(duration), Some(_))
            if offset.parse::<u64>().is_ok() && duration.parse::<u64>().is_ok())
    })
}

pub(crate) const DEFAULT_DOWNLOAD_TEMPLATE: &str = "{title}-{artist}";

pub const FILENAME_PRESETS: &[(&str, &str)] = &[
    ("歌名-歌手（默认）", DEFAULT_DOWNLOAD_TEMPLATE),
    ("歌手 - 歌名", "{artist} - {title}"),
    ("歌名 - 歌手", "{title} - {artist}"),
    ("歌手 - 歌名 [音质]", "{artist} - {title} [{quality}]"),
    ("专辑 - 歌手 - 歌名", "{album} - {artist} - {title}"),
];

fn download_extension(format: &str) -> String {
    let extension = format
        .trim_start_matches('.')
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(10)
        .collect::<String>()
        .to_ascii_lowercase();
    if extension.is_empty() {
        "mp3".into()
    } else {
        extension
    }
}

fn clean_download_component(value: &str, fallback: &str) -> String {
    let value = value.trim().replace("..", "_");
    let mut clean = String::new();
    for ch in value.chars() {
        if clean.len() + ch.len_utf8() > 200 {
            break;
        }
        clean.push(if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
            '_'
        } else {
            ch
        });
    }
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_end_matches([' ', '.']);
    let stem = clean
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if clean.is_empty() {
        fallback.to_owned()
    } else if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }) {
        format!("_{clean}")
    } else {
        clean.to_owned()
    }
}

pub fn format_download_filename(
    song: &Song,
    format: &str,
    quality: &str,
    template: &str,
) -> String {
    let extension = download_extension(format);
    let template = if template.trim().is_empty() {
        DEFAULT_DOWNLOAD_TEMPLATE
    } else {
        template.trim()
    };
    let mut rendered = String::new();
    let mut rest = template;
    let mut missing = false;
    let separator = |ch: char| ch.is_whitespace() || "-_–—,;|./\\".contains(ch);
    while let Some((before, field)) = rest.split_once('{') {
        let Some((name, after)) = field.split_once('}') else {
            break;
        };
        let value = match name {
            "title" => Some(song.title.as_str()),
            "artist" => Some(song.artist.as_str()),
            "album" => Some(song.album.as_str()),
            "quality" => Some(quality),
            "source" => Some(song.source_name),
            "format" => Some(extension.as_str()),
            _ => None,
        };
        let literal = if missing {
            before.trim_start_matches(separator)
        } else {
            before
        };
        if let Some("") = value.map(str::trim) {
            let (literal, after) = match (literal.chars().last(), after.chars().next()) {
                (Some('['), Some(']')) | (Some('('), Some(')')) => {
                    (&literal[..literal.len() - 1], &after[1..])
                }
                _ => (literal, after),
            };
            rendered.push_str(literal);
            let trimmed = rendered.trim_end_matches(separator).len();
            rendered.truncate(trimmed);
            missing = rendered.is_empty();
            rest = after;
        } else {
            rendered.push_str(literal);
            if let Some(value) = value {
                rendered.push_str(value.trim());
            } else {
                rendered.push('{');
                rendered.push_str(name);
                rendered.push('}');
            }
            missing = false;
            rest = after;
        }
    }
    rendered.push_str(if missing {
        rest.trim_start_matches(separator)
    } else {
        rest
    });
    let suffix = format!(".{extension}");
    if let Some(stem) = rendered
        .strip_suffix(&suffix)
        .filter(|_| template.contains("{format}"))
    {
        return format!("{}{suffix}", clean_download_component(stem, "未知歌曲"));
    }
    let filename = clean_download_component(&rendered, "未知歌曲");
    if template.contains("{format}") {
        filename
    } else {
        format!("{filename}{suffix}")
    }
}

pub fn download_relative_path(
    song: &Song,
    format: &str,
    quality: &str,
    template: &str,
    folder_mode: crate::settings::DownloadFolderMode,
) -> PathBuf {
    use crate::settings::DownloadFolderMode;
    let mut path = PathBuf::new();
    if folder_mode != DownloadFolderMode::Flat {
        path.push(clean_download_component(&song.artist, "未知歌手"));
    }
    if folder_mode == DownloadFolderMode::ByArtistAlbum {
        path.push(clean_download_component(&song.album, "未知专辑"));
    }
    path.push(format_download_filename(song, format, quality, template));
    path
}

#[cfg(test)]
#[test]
fn naming_templates_clean_components_and_drop_empty_fields() {
    use crate::settings::DownloadFolderMode;
    let song = Song {
        provider_id: "test",
        platform: "netease",
        source_name: "网易云",
        id: "1".into(),
        title: "歌曲".into(),
        artist: "歌手".into(),
        album: String::new(),
        duration_seconds: None,
        cover_url: None,
    };
    assert_eq!(
        format_download_filename(&song, "FLAC", "", ""),
        "歌曲-歌手.flac"
    );
    assert_eq!(
        format_download_filename(&song, "mp3", "", FILENAME_PRESETS[3].1),
        "歌手 - 歌曲.mp3"
    );
    assert_eq!(
        format_download_filename(&song, "mp3", "", FILENAME_PRESETS[4].1),
        "歌手 - 歌曲.mp3"
    );
    assert_eq!(
        format_download_filename(
            &song,
            "FLAC",
            "lossless",
            "{artist}-{title} [{quality}].{format}"
        ),
        "歌手-歌曲 [lossless].flac"
    );
    assert_eq!(
        download_relative_path(&song, "mp3", "", "", DownloadFolderMode::ByArtistAlbum),
        PathBuf::from("歌手").join("未知专辑").join("歌曲-歌手.mp3")
    );
    assert_eq!(
        format_download_filename(&song, "flac", "", "{title}{album}.{format}"),
        "歌曲.flac"
    );
    let song = Song {
        artist: "LPT1.txt".into(),
        album: "../outside\\..".into(),
        title: "CON".into(),
        ..song
    };
    let path = download_relative_path(
        &song,
        "mp3",
        "",
        "{title}.{format}",
        DownloadFolderMode::ByArtistAlbum,
    );
    assert_eq!(
        path,
        PathBuf::from("_LPT1.txt")
            .join("__outside__")
            .join("_CON.mp3")
    );
    assert_eq!(
        format_download_filename(&song, "../M:P3", "", "{title}.{format}"),
        "_CON.mp3"
    );
}

pub fn safe_filename(song: &Song, format: &str) -> String {
    let clean = |value: &str| {
        let output = value
            .chars()
            .map(|ch| {
                if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches([' ', '.'])
            .to_owned();
        if output.is_empty() {
            "未知歌曲".to_owned()
        } else {
            output
        }
    };
    let ext = format
        .trim_start_matches('.')
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(10)
        .collect::<String>()
        .to_ascii_lowercase();
    format!(
        "{}-{}.{}",
        clean(&song.title),
        clean(&song.artist),
        if ext.is_empty() { "mp3" } else { &ext }
    )
}

pub fn supported_audio_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "mp3" | "flac" | "m4a" | "mp4" | "ogg" | "opus" | "wav" | "aiff" | "aif" | "wma"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_aliases_use_each_sources_native_parameters() {
        assert_eq!(
            normalize_quality_for_platform("netease", "chksz", "128k"),
            Some("standard")
        );
        assert_eq!(
            normalize_quality_for_platform("netease", "chksz", "high"),
            Some("exhigh")
        );
        assert_eq!(
            normalize_quality_for_platform("netease", "chksz", "master"),
            Some("jymaster")
        );
        assert_eq!(
            normalize_quality_for_platform("qq", "chksz", "lossless"),
            Some("flac")
        );
        assert_eq!(
            normalize_quality_for_platform("qq", "lx", "hires"),
            Some("hires")
        );
        assert_eq!(normalize_quality_for_platform("qq", "chksz", "192k"), None);
        assert_eq!(normalize_quality_for_platform("qq", "chksz", "sky"), None);
        assert!(is_effect_quality("sky"));
    }

    #[test]
    fn word_synchronized_lyrics_are_preferred_over_line_lyrics() {
        let line = LyricCandidate {
            text: "[00:01.00]line lyric".into(),
            word_synchronized: false,
            translated: false,
        };
        let word = LyricCandidate {
            text: "[00:01.00](0,500,0)word lyric".into(),
            word_synchronized: true,
            translated: false,
        };
        assert_eq!(best_lyrics([line, word.clone()]), Some(word));
    }

    #[test]
    fn line_lyrics_are_used_when_word_sync_is_missing() {
        let line = LyricCandidate {
            text: "[00:01.00]line lyric".into(),
            word_synchronized: false,
            translated: false,
        };
        assert_eq!(best_lyrics([line.clone()]), Some(line));
    }

    #[test]
    fn detects_netease_word_timing_tokens() {
        assert!(looks_word_synchronized(
            "[00:01.00](0,500,0)逐字歌词\n[00:02.00](500,300,0)"
        ));
        assert!(!looks_word_synchronized("[00:01.00]普通逐行歌词"));
    }

    #[test]
    fn filename_replaces_windows_reserved_characters() {
        let song = Song {
            provider_id: "chksz",
            platform: "netease",
            source_name: "网易云音乐",
            id: "1".into(),
            title: "a/b:c?".into(),
            artist: "<artist>".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        assert_eq!(safe_filename(&song, "FLAC"), "a_b_c_-_artist_.flac");
    }
}
