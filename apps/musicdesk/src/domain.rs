use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioQuality {
    pub id: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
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
    pub fn qualities(&self) -> &'static [AudioQuality] {
        if self.provider_id == "lx" {
            return LX_QUALITIES;
        }
        qualities_for(self.platform)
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

pub fn qualities_for(platform: &str) -> &'static [AudioQuality] {
    const NETEASE: &[AudioQuality] = &[
        AudioQuality {
            id: "standard",
            label: "标准",
            detail: "128 kbps",
        },
        AudioQuality {
            id: "exhigh",
            label: "极高",
            detail: "320 kbps",
        },
        AudioQuality {
            id: "lossless",
            label: "无损",
            detail: "FLAC",
        },
        AudioQuality {
            id: "hires",
            label: "Hi-Res",
            detail: "高解析",
        },
        AudioQuality {
            id: "jyeffect",
            label: "鲸云音效",
            detail: "空间音效",
        },
        AudioQuality {
            id: "sky",
            label: "沉浸环绕",
            detail: "空间音频",
        },
        AudioQuality {
            id: "jymaster",
            label: "母带",
            detail: "Master",
        },
    ];
    const SHARED: &[AudioQuality] = &[
        AudioQuality {
            id: "128k",
            label: "标准",
            detail: "128 kbps",
        },
        AudioQuality {
            id: "320k",
            label: "高品质",
            detail: "320 kbps",
        },
        AudioQuality {
            id: "flac",
            label: "无损",
            detail: "FLAC",
        },
        AudioQuality {
            id: "hires",
            label: "Hi-Res",
            detail: "高解析",
        },
        AudioQuality {
            id: "master",
            label: "母带",
            detail: "Master",
        },
    ];
    if platform == "netease" {
        NETEASE
    } else {
        SHARED
    }
}

pub const LX_QUALITIES: &[AudioQuality] = &[
    AudioQuality {
        id: "128k",
        label: "标准",
        detail: "128 kbps",
    },
    AudioQuality {
        id: "320k",
        label: "极高",
        detail: "320 kbps",
    },
    AudioQuality {
        id: "flac",
        label: "无损",
        detail: "FLAC",
    },
    AudioQuality {
        id: "flac24bit",
        label: "Hi-Res",
        detail: "24-bit FLAC",
    },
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
