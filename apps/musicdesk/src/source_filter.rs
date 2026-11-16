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
        .map(|plugin| (plugin.id, plugin.name))
        .collect()
}

/// Sources that can return downloaded songs: built-ins plus musicUrl plugins.
/// Only sources enabled in settings are offered, so the filter mirrors what can
/// actually be queried.
pub(crate) fn download_options(settings: &crate::settings::AppSettings) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = (0..crate::sources::DOWNLOAD_SOURCE_COUNT)
        .filter(|index| settings.download_sources.enabled(*index))
        .map(|index| {
            (
                plugins::builtin_key(index),
                crate::sources::download_label(index).to_owned(),
            )
        })
        .collect();
    options.extend(plugin_options("musicUrl"));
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
        "searchCovers" => settings.tag_sources.enabled(index) && COVER_SOURCES.contains(&index),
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
    if plugins::is_plugin(song) {
        plugins::song_source_key(song)
    } else {
        plugins::builtin_key(crate::search_order::source_index(song.platform))
    }
}

#[cfg(test)]
mod tests {
    use super::SourceFilter;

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
}
