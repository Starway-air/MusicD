#![allow(dead_code)]

use crate::{domain::Song, settings::AppSettings};

pub const BUILTIN_COUNT: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinSourceDescriptor {
    pub index: usize,
    pub id: &'static str,
    pub platform: &'static str,
    pub name: &'static str,
    pub supports_search_songs: bool,
    pub supports_lyrics: bool,
    pub supports_covers: bool,
    pub requires_api_key: bool,
}

impl BuiltinSourceDescriptor {
    pub fn capabilities(&self) -> Vec<&'static str> {
        let mut capabilities = Vec::with_capacity(3);
        if self.supports_search_songs {
            capabilities.push("searchSongs");
        }
        if self.supports_lyrics {
            capabilities.push("getLyrics");
        }
        if self.supports_covers {
            capabilities.push("searchCovers");
        }
        capabilities
    }
}

static BUILTINS: [BuiltinSourceDescriptor; BUILTIN_COUNT] = [
    BuiltinSourceDescriptor {
        index: 0,
        id: "builtin:0",
        platform: "netease",
        name: "网易云",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: true,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 1,
        id: "builtin:1",
        platform: "qq",
        name: "QQ 音乐",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: true,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 2,
        id: "builtin:2",
        platform: "kugou",
        name: "酷狗",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: true,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 3,
        id: "builtin:3",
        platform: "lrclib",
        name: "LRCLIB",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: false,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 4,
        id: "builtin:4",
        platform: "chksz",
        name: "ChKSz",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: true,
        requires_api_key: true,
    },
    BuiltinSourceDescriptor {
        index: 5,
        id: "builtin:5",
        platform: "kuwo",
        name: "酷我",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: true,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 6,
        id: "builtin:6",
        platform: "apple",
        name: "Apple Music / iTunes",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: true,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 7,
        id: "builtin:7",
        platform: "musicbrainz",
        name: "MusicBrainz",
        supports_search_songs: true,
        supports_lyrics: false,
        supports_covers: true,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 8,
        id: "builtin:8",
        platform: "soda",
        name: "汽水音乐",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: true,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 9,
        id: "builtin:9",
        platform: "amll",
        name: "AMLL TTML DB",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: false,
        requires_api_key: false,
    },
    BuiltinSourceDescriptor {
        index: 10,
        id: "builtin:10",
        platform: "lrcshare",
        name: "LrcShare",
        supports_search_songs: true,
        supports_lyrics: true,
        supports_covers: false,
        requires_api_key: true,
    },
];

pub fn all() -> &'static [BuiltinSourceDescriptor] {
    &BUILTINS
}

pub fn by_index(index: usize) -> Option<&'static BuiltinSourceDescriptor> {
    BUILTINS.get(index)
}

pub fn by_id(id: &str) -> Option<&'static BuiltinSourceDescriptor> {
    let index = id.strip_prefix("builtin:")?.parse::<usize>().ok()?;
    let descriptor = by_index(index)?;
    (descriptor.id == id).then_some(descriptor)
}

pub fn by_platform(platform: &str) -> Option<&'static BuiltinSourceDescriptor> {
    BUILTINS
        .iter()
        .find(|descriptor| descriptor.platform == platform)
}

pub fn for_capability(capability: &str) -> Vec<&'static BuiltinSourceDescriptor> {
    BUILTINS
        .iter()
        .filter(|descriptor| match capability {
            "searchSongs" => descriptor.supports_search_songs,
            "getLyrics" => descriptor.supports_lyrics,
            "searchCovers" => descriptor.supports_covers,
            _ => false,
        })
        .collect()
}

pub fn enabled_for_capability(
    capability: &str,
    settings: &AppSettings,
) -> Vec<&'static BuiltinSourceDescriptor> {
    for_capability(capability)
        .into_iter()
        .filter(|descriptor| match capability {
            "searchSongs" => settings.tag_sources.enabled(descriptor.index),
            "getLyrics" => settings.lyric_sources.enabled(descriptor.index),
            "searchCovers" => crate::plugins::builtin_cover_enabled(descriptor.index),
            _ => false,
        })
        .collect()
}

pub async fn search_by_id(id: &str, keyword: &str) -> anyhow::Result<Vec<Song>> {
    let descriptor = by_id(id).ok_or_else(|| anyhow::anyhow!("未知内置来源: {id}"))?;
    crate::tag_sources::search(descriptor.index, keyword).await
}

pub fn descriptor_json(desc: &BuiltinSourceDescriptor) -> serde_json::Value {
    serde_json::json!({
        "id": desc.id,
        "name": desc.name,
        "platform": desc.platform,
        "capabilities": desc.capabilities(),
        "builtin": true,
        "requiresApiKey": desc.requires_api_key,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        BUILTIN_COUNT, all, by_id, by_index, by_platform, descriptor_json, for_capability,
    };

    #[test]
    fn descriptors_match_the_legacy_source_tables() {
        assert_eq!(all().len(), BUILTIN_COUNT);
        for (index, descriptor) in all().iter().enumerate() {
            assert_eq!(descriptor.index, index);
            assert_eq!(descriptor.id, format!("builtin:{index}"));
            assert_eq!(descriptor.platform, crate::tag_sources::PLATFORMS[index]);
            assert_eq!(descriptor.name, crate::tag_sources::SOURCES[index]);
        }
    }

    #[test]
    fn lookups_accept_only_canonical_builtin_ids_and_platforms() {
        assert_eq!(by_index(0).map(|source| source.id), Some("builtin:0"));
        assert_eq!(
            by_index(BUILTIN_COUNT - 1).map(|source| source.id),
            Some("builtin:10")
        );
        assert_eq!(by_index(BUILTIN_COUNT), None);
        assert_eq!(by_id("builtin:10").map(|source| source.index), Some(10));
        assert_eq!(by_id("builtin:00"), None);
        assert_eq!(by_id("builtin:11"), None);
        assert_eq!(by_id("builtin:-1"), None);
        assert_eq!(by_id("builtin:x"), None);
        assert_eq!(by_id("builtin:1 "), None);
        assert_eq!(by_id("plugin:1"), None);
        assert_eq!(
            by_platform("musicbrainz").map(|source| source.index),
            Some(7)
        );
        assert_eq!(by_platform("MusicBrainz"), None);
        assert_eq!(by_platform("missing"), None);
    }

    #[test]
    fn capability_queries_match_supported_source_boundaries() {
        assert_eq!(for_capability("searchSongs").len(), BUILTIN_COUNT);
        assert_eq!(for_capability("getLyrics").len(), 10);
        assert!(
            for_capability("getLyrics")
                .iter()
                .all(|source| source.index != 7)
        );
        assert_eq!(
            for_capability("searchCovers")
                .iter()
                .map(|source| source.index)
                .collect::<Vec<_>>(),
            [0, 1, 2, 4, 5, 6, 7, 8]
        );
        assert!(for_capability("unknown").is_empty());
    }

    #[test]
    fn descriptor_json_matches_plugin_manifest_shape() {
        let descriptor = by_id("builtin:4").unwrap();
        let json = descriptor_json(descriptor);
        assert_eq!(json["id"], "builtin:4");
        assert_eq!(json["name"], "ChKSz");
        assert_eq!(json["platform"], "chksz");
        assert_eq!(
            json["capabilities"],
            serde_json::json!(["searchSongs", "getLyrics", "searchCovers"])
        );
        assert_eq!(json["builtin"], serde_json::Value::Bool(true));
        assert_eq!(json["requiresApiKey"], serde_json::Value::Bool(true));

        let descriptor = by_id("builtin:7").unwrap();
        assert_eq!(
            descriptor_json(descriptor)["capabilities"],
            serde_json::json!(["searchSongs", "searchCovers"])
        );
    }
}
