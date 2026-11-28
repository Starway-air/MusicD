//! Per-view source visibility filters.
//!
//! Search results and match candidates can come from many sources; instead of
//! toggling sources on and off (which changes what is actually queried), these
//! filters only hide sources in the current view. The popup menus are built from
//! the same option lists, so new built-ins or plugins show up automatically.

use crate::plugins;
use std::collections::HashSet;

/// `scope`: 0 = music search, 1 = match candidates. An empty `key` resets.
#[derive(Clone, PartialEq, Eq, Hash, gpui::Action)]
#[action(no_json)]
pub(crate) struct ToggleSourceFilter {
    pub scope: u8,
    pub key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SourceFilter {
    hidden: HashSet<String>,
}

impl SourceFilter {
    pub(crate) fn visible(&self, key: &str) -> bool {
        !self.hidden.contains(key)
    }

    pub(crate) fn toggle(&mut self, key: &str) {
        if !self.hidden.remove(key) {
            self.hidden.insert(key.to_owned());
        }
    }

    pub(crate) fn reset(&mut self) {
        self.hidden.clear();
    }

    pub(crate) fn any_hidden(&self) -> bool {
        !self.hidden.is_empty()
    }

    /// True when every offered key is currently visible.
    pub(crate) fn all_visible<'a>(&self, keys: impl Iterator<Item = &'a str>) -> bool {
        keys.into_iter().all(|key| !self.hidden.contains(key))
    }

    /// Hides every offered key (the "uncheck all" half of the select-all item).
    pub(crate) fn hide_all(&mut self, keys: impl IntoIterator<Item = String>) {
        self.hidden = keys.into_iter().collect();
    }
}

fn plugin_options(capability: &str) -> Vec<(String, String)> {
    plugins::summaries()
        .plugins
        .into_iter()
        .filter(|plugin| plugin.enabled && plugin.supports(capability))
        .map(|plugin| {
            let label = plugin.display_name().to_owned();
            (plugin.id, label)
        })
        .collect()
}

/// Sources that can return downloaded songs: user-imported musicUrl plugins only.
pub(crate) fn download_options(_settings: &crate::settings::AppSettings) -> Vec<(String, String)> {
    download_options_from(&plugins::summaries().plugins)
}

fn download_options_from(list: &[plugins::Plugin]) -> Vec<(String, String)> {
    let mut options = Vec::new();
    for plugin in list.iter().filter(|plugin| plugin.supports("musicUrl")) {
        let name = plugin.display_name().to_owned();
        if plugin.kind == plugins::Kind::Lx {
            let subs = plugin.declared_sub_sources();
            if !subs.is_empty() {
                for sub in subs.into_iter().filter(|sub| sub.enabled) {
                    options.push((
                        plugins::sub_source_key(&plugin.id, &sub.code),
                        format!("{name} · {}", sub.label),
                    ));
                }
                continue;
            }
        }
        options.push((plugin.id.clone(), name));
    }
    options
}

/// Sources that can return tag/lyric/cover candidates, limited to the ones the
/// current settings have enabled for that capability.
pub(crate) fn tag_options(
    capability: &str,
    settings: &crate::settings::AppSettings,
) -> Vec<(String, String)> {
    const COVER_SOURCES: [usize; 8] = [0, 1, 2, 4, 5, 6, 7, 8];
    let enabled = |index: usize| match capability {
        "getLyrics" => settings.lyric_sources.enabled(index),
        "searchCovers" => plugins::builtin_cover_enabled(index) && COVER_SOURCES.contains(&index),
        _ => settings.tag_sources.enabled(index),
    };
    let mut options: Vec<(String, String)> = (0..crate::tag_sources::SOURCES.len())
        .filter(|index| enabled(*index))
        .map(|index| {
            (
                plugins::builtin_key(index),
                crate::tag_sources::SOURCES[index].to_owned(),
            )
        })
        .collect();
    options.extend(plugin_options(capability));
    options
}
/// Stable key used to match a song against the option list.
pub(crate) fn song_key(song: &crate::domain::Song) -> String {
    if song.provider_id == "lx" {
        plugins::song_download_source_key(song)
    } else if plugins::is_plugin(song) {
        plugins::song_source_key(song)
    } else {
        plugins::builtin_key(crate::search_order::source_index(song.platform))
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceFilter, download_options_from, song_key};
    use crate::domain::Song;
    use crate::plugins::{Kind, Plugin};
    use serde_json::json;

    #[test]
    fn toggling_hides_and_restores_a_source() {
        let mut filter = SourceFilter::default();
        assert!(filter.visible("builtin:0"));
        filter.toggle("builtin:0");
        assert!(!filter.visible("builtin:0"));
        assert!(filter.any_hidden());
        filter.toggle("builtin:0");
        assert!(filter.visible("builtin:0"));
        assert!(!filter.any_hidden());
    }

    #[test]
    fn reset_clears_every_hidden_source() {
        let mut filter = SourceFilter::default();
        filter.toggle("builtin:1");
        filter.toggle("custom.plugin");
        assert!(!filter.visible("builtin:1"));
        assert!(!filter.visible("custom.plugin"));
        filter.reset();
        assert!(filter.visible("builtin:1"));
        assert!(filter.visible("custom.plugin"));
    }

    #[test]
    fn all_visible_ignores_stale_hidden_keys_outside_current_options() {
        let mut filter = SourceFilter::default();
        filter.toggle("removed.plugin");
        assert!(filter.any_hidden());
        assert!(filter.all_visible(["builtin:0", "builtin:1"].into_iter()));
        filter.toggle("builtin:1");
        assert!(!filter.all_visible(["builtin:0", "builtin:1"].into_iter()));
    }

    #[test]
    fn download_options_fall_back_to_uninspected_plugin_and_hide_disabled_sources() {
        let mut plugin = chksz_plugin();
        plugin.sources = serde_json::Value::Null;
        assert_eq!(
            download_options_from(std::slice::from_ref(&plugin)),
            [(plugin.id.clone(), plugin.display_name().to_owned())]
        );
        plugin.sources = json!({"wy": {"actions": ["musicUrl"]}});
        plugin.set_all_sub_sources_enabled(false);
        assert!(download_options_from(&[plugin]).is_empty());
    }

    fn chksz_plugin() -> Plugin {
        Plugin {
            id: "lx.chksz".into(),
            name: "ChKSz 音源".into(),
            custom_name: None,
            version: "1.0.0".into(),
            kind: Kind::Lx,
            enabled: true,
            capabilities: vec!["musicUrl".into(), "search".into()],
            disabled_capabilities: Vec::new(),
            disabled_sub_sources: vec!["kg".into()],
            sources: json!({
                "wy": {"actions": ["search", "musicUrl"], "qualitys": ["flac"]},
                "tx": {"actions": ["search", "musicUrl"], "qualitys": ["flac"]},
                "kg": {"actions": ["search", "musicUrl"], "qualitys": ["320k"]},
                "custom_hi": {"name": "自定义无损", "actions": ["search", "musicUrl"], "qualities": ["flac"]}
            }),
            config: json!({}),
            manifest: json!({}),
            script: String::new(),
            subscription: None,
            auto_update: false,
            interval_hours: 24,
            checked_at: 0,
            updated_at: 0,
            last_error: None,
            package_id: String::new(),
            package_name: String::new(),
        }
    }

    #[test]
    fn download_options_and_song_key_operate_per_lx_sub_source() {
        let options = download_options_from(&[chksz_plugin()]);
        assert_eq!(
            options,
            vec![
                (
                    "lx.chksz:wy".to_owned(),
                    "ChKSz 音源 · 网易云音乐".to_owned()
                ),
                ("lx.chksz:tx".to_owned(), "ChKSz 音源 · QQ 音乐".to_owned()),
                (
                    "lx.chksz:custom_hi".to_owned(),
                    "ChKSz 音源 · 自定义无损".to_owned()
                ),
            ]
        );
        let wy_song = Song {
            provider_id: "lx",
            platform: "netease",
            source_name: "网易云音乐",
            id: json!({"plugin": "lx.chksz", "id": "1", "platform": "netease", "sourceCode": "wy"})
                .to_string(),
            title: "Song A".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        let custom_song = Song {
            provider_id: "lx",
            platform: "custom",
            source_name: "插件音源",
            id: json!({"plugin": "lx.chksz", "id": "2", "platform": "custom", "sourceCode": "CUSTOM_HI", "sourceLabel": "自定义无损"})
                .to_string(),
            title: "Song B".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        assert_eq!(song_key(&wy_song), "lx.chksz:wy");
        assert_eq!(song_key(&custom_song), "lx.chksz:custom_hi");
        let mut filter = SourceFilter::default();
        filter.toggle("lx.chksz:wy");
        assert!(!filter.visible(&song_key(&wy_song)));
        assert!(filter.visible(&song_key(&custom_song)));
    }
}
