use crate::{domain::Song, settings::SearchSort};
pub const SOURCE_NAMES: [&str; 3] = ["网易云音乐", "QQ 音乐", "酷狗音乐"];
pub fn normalized_order(order: [usize; 3]) -> [usize; 3] {
    if (0..3).all(|n| order.contains(&n)) {
        order
    } else {
        [0, 1, 2]
    }
}
pub(crate) fn source_index(platform: &str) -> usize {
    match platform {
        "netease" => 0,
        "qq" => 1,
        _ => 2,
    }
}
fn normalized(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn relevance(song: &Song, query: &str) -> f64 {
    if query.is_empty() {
        return 0.;
    }
    let title = normalized(&song.title);
    let artist = normalized(&song.artist);
    let combined = format!("{title}{artist}");
    let mut score = crate::matching::similarity(query, &combined)
        .max(crate::matching::similarity(query, &title))
        .max(crate::matching::similarity(query, &artist));
    if title == query {
        score += 1.;
    } else if title.contains(query) {
        score += 0.4;
    } else if combined.contains(query) || artist.contains(query) {
        score += 0.2;
    }
    score
}
pub fn ordered_indices(
    songs: &[Song],
    sources: &crate::sources::DownloadSources,
    filter: &crate::source_filter::SourceFilter,
    mode: SearchSort,
    query: &str,
) -> Vec<usize> {
    let has_plugin = songs.iter().any(crate::plugins::is_plugin);
    let unified = has_plugin.then(|| crate::plugins::source_order("musicUrl", &[]));
    ordered_indices_with_policy(
        songs,
        sources,
        filter,
        mode,
        query,
        unified.as_deref(),
        crate::plugins::song_music_enabled,
    )
}

fn ordered_indices_with_policy(
    songs: &[Song],
    sources: &crate::sources::DownloadSources,
    filter: &crate::source_filter::SourceFilter,
    mode: SearchSort,
    query: &str,
    unified: Option<&[String]>,
    plugin_song_enabled: impl Fn(&Song) -> bool,
) -> Vec<usize> {
    let enabled = sources.enabled_array();
    let order = normalized_order(sources.order());
    let query = if mode == SearchSort::Relevance {
        normalized(query)
    } else {
        String::new()
    };
    let mut rows: Vec<_> = songs
        .iter()
        .enumerate()
        .filter_map(|(index, song)| {
            let platform = source_index(song.platform);
            let enabled_ok = if crate::plugins::is_plugin(song) {
                plugin_song_enabled(song)
            } else {
                enabled[platform]
            };
            if !enabled_ok {
                return None;
            }
            let key = crate::source_filter::song_key(song);
            if !filter.visible(&key) {
                return None;
            }
            let rank = match unified {
                Some(keys) => keys.iter().position(|item| item == &key),
                None => order.iter().position(|item| *item == platform),
            }
            .unwrap_or(usize::MAX);
            let text = match mode {
                SearchSort::Title => normalized(&song.title),
                SearchSort::Artist => normalized(&song.artist),
                _ => String::new(),
            };
            let score = if mode == SearchSort::Relevance {
                relevance(song, &query)
            } else {
                0.
            };
            Some((index, score, text, rank))
        })
        .collect();
    rows.sort_unstable_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.2.cmp(&right.2))
            .then(left.3.cmp(&right.3))
            .then(left.0.cmp(&right.0))
    });
    rows.into_iter().map(|(index, ..)| index).collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sources(enabled: [bool; 3], order: [usize; 3]) -> crate::sources::DownloadSources {
        crate::sources::DownloadSources::from_legacy(enabled, order)
    }
    fn song(platform: &'static str, title: &str) -> Song {
        Song {
            provider_id: "test",
            platform,
            source_name: "test",
            id: format!("{platform}{title}"),
            title: title.into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        }
    }
    #[test]
    fn text_sort_uses_source_then_original_order_for_identical_keys() {
        let mut songs = [
            song("qq", "b!"),
            song("netease", "B"),
            song("qq", "A"),
            song("qq", "b"),
        ];
        songs[2].artist = "Zed".into();
        let sort = |mode| {
            ordered_indices(
                &songs,
                &sources([true; 3], [0, 1, 2]),
                &crate::source_filter::SourceFilter::default(),
                mode,
                "b",
            )
        };
        assert_eq!(sort(SearchSort::Title), [2, 1, 0, 3]);
        assert_eq!(sort(SearchSort::Artist), [1, 0, 3, 2]);
        assert_eq!(sort(SearchSort::Source), [1, 0, 2, 3]);
    }

    #[test]
    fn source_order_is_stable_and_disabled_sources_are_hidden() {
        let songs = [
            song("netease", "B"),
            song("qq", "A"),
            song("kugou", "C"),
            song("qq", "D"),
        ];
        assert_eq!(
            ordered_indices(
                &songs,
                &sources([true; 3], [1, 2, 0]),
                &crate::source_filter::SourceFilter::default(),
                SearchSort::Source,
                ""
            ),
            [1, 3, 2, 0]
        );
        assert_eq!(
            ordered_indices(
                &songs,
                &sources([true, false, true], [1, 2, 0]),
                &crate::source_filter::SourceFilter::default(),
                SearchSort::Source,
                ""
            ),
            [2, 0]
        );
        assert_eq!(normalized_order([1, 1, 8]), [0, 1, 2]);
    }
    #[test]
    fn relevance_can_outrank_preferred_source_and_title_sort_is_independent() {
        let songs = [
            song("netease", "Different"),
            song("qq", "Hello"),
            song("kugou", "Hello Live"),
        ];
        assert_eq!(
            ordered_indices(
                &songs,
                &sources([true; 3], [0, 1, 2]),
                &crate::source_filter::SourceFilter::default(),
                SearchSort::Relevance,
                "hello"
            ),
            [1, 2, 0]
        );
        assert_eq!(
            ordered_indices(
                &songs,
                &sources([true; 3], [0, 1, 2]),
                &crate::source_filter::SourceFilter::default(),
                SearchSort::Title,
                ""
            ),
            [0, 1, 2]
        );
    }

    #[test]
    fn lx_sub_source_order_and_filter_are_independent_for_sibling_sources() {
        let lx_song = |platform: &'static str, code: &str, title: &str| Song {
            provider_id: "lx",
            platform,
            source_name: "测试",
            id: serde_json::json!({
                "plugin": "lx.synthetic.only",
                "id": title,
                "platform": platform,
                "sourceCode": code,
            })
            .to_string(),
            title: title.into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_seconds: None,
            cover_url: None,
        };
        let songs = [
            lx_song("netease", "wy", "A"),
            lx_song("custom", "custom_hi", "B"),
            lx_song("kugou", "kg", "C"),
            lx_song("custom", "CUSTOM_HI", "D"),
        ];
        let order = [
            "lx.synthetic.only:custom_hi",
            "lx.synthetic.only:kg",
            "lx.synthetic.only:wy",
        ]
        .map(str::to_owned);
        let indices = |filter: &crate::source_filter::SourceFilter| {
            ordered_indices_with_policy(
                &songs,
                &sources([false; 3], [0, 1, 2]),
                filter,
                SearchSort::Source,
                "",
                Some(&order),
                |_| true,
            )
        };
        let mut filter = crate::source_filter::SourceFilter::default();
        assert_eq!(indices(&filter), [1, 3, 2, 0]);
        filter.toggle("lx.synthetic.only:kg");
        assert_eq!(indices(&filter), [1, 3, 0]);
    }
}
