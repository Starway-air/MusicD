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
    let title = normalized(&song.title);
    let artist = normalized(&song.artist);
    let query = normalized(query);
    if query.is_empty() {
        return 0.;
    }
    let combined = format!("{title}{artist}");
    let mut score = crate::matching::similarity(&query, &combined)
        .max(crate::matching::similarity(&query, &title))
        .max(crate::matching::similarity(&query, &artist));
    if title == query {
        score += 1.;
    } else if title.contains(&query) {
        score += 0.4;
    } else if combined.contains(&query) || artist.contains(&query) {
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
    let enabled = sources.enabled_array();
    let order = normalized_order(sources.order());
    // Built-in order comes straight from the user's settings; only plugin songs
    // consult the catalog, which other tests may mutate.
    let rank = |song: &Song| {
        if crate::plugins::is_plugin(song) {
            let unified = crate::plugins::source_order("musicUrl", &order);
            let key = crate::plugins::song_source_key(song);
            unified.iter().position(|k| k == &key).unwrap_or(usize::MAX)
        } else {
            order
                .iter()
                .position(|index| *index == source_index(song.platform))
                .unwrap_or(usize::MAX)
        }
    };
    let mut rows: Vec<_> = songs
        .iter()
        .enumerate()
        .filter(|(_, song)| {
            // Plugin songs carry their own provider; the built-in switch table
            // only describes the three native platforms.
            (crate::plugins::is_plugin(song) || enabled[source_index(song.platform)])
                && filter.visible(&crate::source_filter::song_key(song))
        })
        .map(|(index, song)| (index, relevance(song, query)))
        .collect();
    rows.sort_by(|&(a, score_a), &(b, score_b)| {
        let primary = match mode {
            SearchSort::Source => std::cmp::Ordering::Equal,
            SearchSort::Relevance => score_b.total_cmp(&score_a),
            SearchSort::Title => normalized(&songs[a].title).cmp(&normalized(&songs[b].title)),
            SearchSort::Artist => normalized(&songs[a].artist).cmp(&normalized(&songs[b].artist)),
        };
        primary
            .then_with(|| rank(&songs[a]).cmp(&rank(&songs[b])))
            .then(a.cmp(&b))
    });
    rows.into_iter().map(|(index, _)| index).collect()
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
}
