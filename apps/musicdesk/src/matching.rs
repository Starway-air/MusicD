//! Candidate ranking and field-selective writes; no source code copied from taggers.
use crate::{
    domain::Song,
    library::{self, LibraryTrack, MetadataField, TrackMetadata},
    provider::ChkszProvider,
    settings::AppSettings,
};
use anyhow::{Result, bail};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Debug)]
pub struct Candidate {
    pub song: Song,
    pub score: f64,
}

pub fn sort_by_source_priority(candidates: &mut [Candidate], cap: &str, settings: &AppSettings) {
    let builtins = if cap == "getLyrics" {
        &settings.lyric_sources.order()
    } else {
        &settings.tag_sources.order()
    };
    let order = crate::plugins::source_order(cap, builtins);
    candidates.sort_by(|left, right| {
        let rank = |song: &Song| {
            let key = crate::plugins::song_source_key(song);
            order
                .iter()
                .position(|candidate| candidate == &key)
                .unwrap_or(usize::MAX)
        };
        rank(&left.song)
            .cmp(&rank(&right.song))
            .then_with(|| right.score.total_cmp(&left.score))
    });
}
fn normalized(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
pub(crate) fn similarity(a: &str, b: &str) -> f64 {
    let a = normalized(a);
    let b = normalized(b);
    if a.is_empty() || b.is_empty() {
        return 0.;
    }
    if a == b {
        return 1.;
    }
    let grams = |s: &str| {
        let c: Vec<_> = s.chars().collect();
        if c.len() == 1 {
            return BTreeSet::from([s.to_owned()]);
        }
        c.windows(2)
            .map(|w| w.iter().collect::<String>())
            .collect::<BTreeSet<_>>()
    };
    let x = grams(&a);
    let y = grams(&b);
    2. * x.intersection(&y).count() as f64 / (x.len() + y.len()) as f64
}
pub fn identity(track: &LibraryTrack) -> (String, String) {
    if !track.metadata.title.trim().is_empty() {
        return (track.metadata.title.clone(), track.metadata.artist.clone());
    }
    let stem = track
        .path
        .file_stem()
        .and_then(|x| x.to_str())
        .unwrap_or_default();
    stem.rsplit_once('-')
        .map(|(title, artist)| (title.trim().into(), artist.trim().into()))
        .unwrap_or((stem.into(), String::new()))
}
pub fn rank(track: &LibraryTrack, songs: Vec<Song>) -> Vec<Candidate> {
    let (title, artist) = identity(track);
    let mut candidates: Vec<_> = songs
        .into_iter()
        // Sources occasionally return placeholder rows without a title; they
        // cannot be written anywhere and only make the picker look blank.
        .filter(|song| !song.title.trim().is_empty())
        .map(|song| {
            let mut score =
                similarity(&title, &song.title) * if artist.is_empty() { 0.85 } else { 0.60 };
            if !artist.is_empty() {
                score += similarity(&artist, &song.artist) * 0.25;
            }
            if let Some(duration) = song.duration_seconds
                && track.duration_seconds > 0
            {
                score +=
                    (1. - duration.abs_diff(track.duration_seconds) as f64 / 15.).max(0.) * 0.1;
            }
            if !track.metadata.album.is_empty() {
                score += similarity(&track.metadata.album, &song.album) * 0.05;
            }
            Candidate { song, score }
        })
        .collect();
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    candidates
}
pub async fn search_candidates(
    provider: &ChkszProvider,
    keyword: &str,
    settings: &AppSettings,
) -> Result<Vec<Song>> {
    search_candidates_stream(provider, keyword, settings, None).await
}
pub async fn search_candidates_stream(
    provider: &ChkszProvider,
    keyword: &str,
    settings: &AppSettings,
    updates: Option<tokio::sync::mpsc::UnboundedSender<Vec<Song>>>,
) -> Result<Vec<Song>> {
    let mut scoped = settings.clone();
    let cap = settings
        .plugin_match_capability
        .as_deref()
        .unwrap_or("searchSongs");
    if cap == "searchCovers" {
        for index in 0..crate::tag_sources::SOURCES.len() {
            let enabled = [0, 1, 2, 4, 5, 6, 7, 8].contains(&index)
                && crate::plugins::builtin_cover_enabled(index);
            scoped.tag_sources.set_enabled(index, enabled);
        }
    } else if cap == "getLyrics" {
        scoped.tag_sources = settings.lyric_sources.clone();
    }
    let settings = &scoped;
    let (public, custom, plugins) = tokio::join!(
        async {
            if updates.is_some() {
                crate::tag_sources::search_all_stream(keyword, settings, updates.clone()).await
            } else {
                crate::tag_sources::search_all(keyword, settings).await
            }
        },
        async {
            if provider.has_key() && settings.tag_sources.enabled(4) {
                let result = provider.search_all(keyword).await.map(|r| r.0);
                if let (Some(tx), Ok(rows)) = (&updates, &result) {
                    let _ = tx.send(rows.clone());
                }
                result
            } else {
                Ok(Vec::new())
            }
        },
        async {
            if updates.is_some() {
                crate::plugins::bridge::search_tags_stream(keyword, cap, updates.clone()).await
            } else {
                crate::plugins::search_tags(keyword, cap).await
            }
        }
    );
    let mut songs = plugins.unwrap_or_default();
    songs.extend(public.unwrap_or_default());
    songs.extend(custom.unwrap_or_default());
    if songs.is_empty() {
        bail!("没有找到匹配候选，请调整关键词或检查来源设置")
    }
    let order = crate::plugins::source_order(cap, &settings.tag_sources.order());
    songs.sort_by_key(|song| {
        order
            .iter()
            .position(|key| key == &crate::plugins::song_source_key(song))
            .unwrap_or(usize::MAX)
    });
    Ok(songs)
}
/// Fetch only the requested resources; a missing remote value never clears a tag.
pub async fn candidate_metadata(
    provider: &ChkszProvider,
    song: &Song,
    fields: &[MetadataField],
    settings: &AppSettings,
) -> Result<(TrackMetadata, Vec<String>)> {
    let mut metadata = TrackMetadata {
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: song.album.clone(),
        ..Default::default()
    };
    if crate::plugins::is_plugin(song) && song.provider_id == "lyrico" {
        metadata = crate::plugins::metadata(song)?;
    }
    let mut warnings = Vec::new();
    if song.provider_id != "lyrico"
        && fields.iter().any(|f| {
            !matches!(
                f,
                MetadataField::Title
                    | MetadataField::Artist
                    | MetadataField::Album
                    | MetadataField::Lyrics
                    | MetadataField::Cover
            )
        })
    {
        match crate::tag_sources::enrich_metadata(song, metadata.clone()).await {
            Ok(enriched) => metadata = enriched,
            Err(e) => warnings.push(format!("附加标签：{e}")),
        }
    }
    let (lyric, cover) = tokio::join!(
        async {
            if fields.contains(&MetadataField::Lyrics) {
                best_matching_lyrics(provider, song, settings).await
            } else {
                Ok(String::new())
            }
        },
        async {
            if fields.contains(&MetadataField::Cover) {
                candidate_cover(provider, song, settings).await
            } else {
                Ok(None)
            }
        }
    );
    match lyric {
        Ok(value) => metadata.lyrics = crate::lyrics::clean_import(&value),
        Err(e) => warnings.push(format!("歌词：{e}")),
    }
    match cover {
        Ok(value) => {
            metadata.has_cover = value.is_some();
            metadata.cover = value;
        }
        Err(e) => warnings.push(format!("封面：{e}")),
    }
    Ok((metadata, warnings))
}
fn cover_identity<'a>(song: &Song, candidates: &'a [Song]) -> Option<&'a Song> {
    candidates
        .iter()
        .find(|c| !song.id.is_empty() && c.platform == song.platform && c.id == song.id)
        .or_else(|| {
            candidates.iter().find(|c| {
                similarity(&c.title, &song.title) >= 0.95
                    && !song.artist.is_empty()
                    && similarity(&c.artist, &song.artist) >= 0.9
                    && !song.album.is_empty()
                    && similarity(&c.album, &song.album) >= 0.9
                    && !c
                        .duration_seconds
                        .zip(song.duration_seconds)
                        .is_some_and(|(a, b)| a.abs_diff(b) > 5)
            })
        })
}
/// Download APIs often omit album artwork. Resolve the same track in its public metadata source.
async fn candidate_cover(
    provider: &ChkszProvider,
    song: &Song,
    settings: &AppSettings,
) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
    // A manual choice must not trigger another all-source search if its image fails.
    if settings.plugin_match_capability.as_deref() == Some("searchCovers") {
        return fetch_cover(song.cover_url.as_deref()).await;
    }
    if crate::plugins::cover_enabled(song)
        && let Ok(Some(bytes)) = fetch_cover(song.cover_url.as_deref()).await
    {
        return Ok(Some(bytes));
    }
    let mut settings = settings.clone();
    settings.plugin_match_capability = Some("searchCovers".into());
    let rows = search_candidates(
        provider,
        &format!("{} {}", song.title, song.artist),
        &settings,
    )
    .await?;
    let Some(found) = cover_identity(song, &rows) else {
        bail!("未找到相同歌曲的封面，请手动选择");
    };
    match fetch_cover(found.cover_url.as_deref()).await? {
        Some(bytes) => Ok(Some(bytes)),
        None => bail!("该来源没有可用封面，请手动选择"),
    }
}
pub async fn fetch_cover(url: Option<&str>) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
    let Some(url) = url.filter(|u| !u.is_empty()) else {
        return Ok(None);
    };
    type Cell = std::sync::Arc<
        tokio::sync::OnceCell<std::result::Result<Option<std::sync::Arc<Vec<u8>>>, String>>,
    >;
    type Cache = std::collections::HashMap<String, (std::time::Instant, Cell)>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Cache>> = std::sync::OnceLock::new();
    let cell = {
        let mut cache = CACHE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.retain(|_, (t, _)| t.elapsed() < std::time::Duration::from_secs(120));
        if !cache.contains_key(url)
            && cache.len() >= 4
            && let Some(key) = cache
                .iter()
                .min_by_key(|(_, (t, _))| *t)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&key);
        }
        cache
            .entry(url.to_owned())
            .or_insert_with(|| (std::time::Instant::now(), Default::default()))
            .1
            .clone()
    };
    let result = cell
        .get_or_init(|| async { fetch_cover_uncached(url).await.map_err(|e| e.to_string()) })
        .await
        .clone()
        .map_err(anyhow::Error::msg);
    if result.is_err() {
        let mut cache = CACHE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache
            .get(url)
            .is_some_and(|(_, current)| std::sync::Arc::ptr_eq(current, &cell))
        {
            cache.remove(url);
        }
    }
    result
}
async fn fetch_cover_uncached(url: &str) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
    use futures_util::StreamExt;
    let url = reqwest::Url::parse(url)?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("封面地址协议不支持");
    }
    static COVER_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = match COVER_CLIENT.get() {
        Some(client) => client.clone(),
        None => {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
                .build()?;
            let _ = COVER_CLIENT.set(client.clone());
            client
        }
    };
    let response = client.get(url).send().await?.error_for_status()?;
    const LIMIT: usize = 10 * 1024 * 1024;
    if response.content_length().is_some_and(|n| n > LIMIT as u64) {
        bail!("封面超过 10 MiB");
    }
    let mut bytes = Vec::new();
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        if bytes.len() + chunk.len() > LIMIT {
            bail!("封面超过 10 MiB");
        }
        bytes.extend_from_slice(&chunk);
    }
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut reader =
            image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        if matches!(
            reader.format(),
            Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
        ) {
            reader.into_dimensions()?;
            return Ok(bytes);
        }
        let image = reader.decode()?;
        let mut output = std::io::Cursor::new(Vec::new());
        image.write_to(&mut output, image::ImageFormat::Png)?;
        if output.get_ref().len() > 10 * 1024 * 1024 {
            bail!("转换后的封面超过 10 MiB");
        }
        Ok(output.into_inner())
    })
    .await??;
    Ok(Some(std::sync::Arc::new(bytes)))
}
/// Accumulate only present candidate values, retaining each field's chosen source.
pub fn stage_candidate(
    incoming: &TrackMetadata,
    requested: [bool; 22],
    source: &str,
    selected: &mut [bool; 22],
    sources: &mut [Option<String>; 22],
) -> Vec<MetadataField> {
    MetadataField::ALL
        .into_iter()
        .enumerate()
        .filter_map(|(i, field)| {
            let present = if field == MetadataField::Cover {
                incoming.cover.is_some()
            } else {
                !field.value(incoming).trim().is_empty()
            };
            if !requested[i] || !present {
                return None;
            }
            selected[i] = true;
            sources[i] = Some(source.to_owned());
            Some(field)
        })
        .collect()
}
/// Filter independently for every destination, including the current contents of sidecars.
pub fn eligible_fields(
    current: &TrackMetadata,
    incoming: &TrackMetadata,
    requested: &[MetadataField],
    overwrite: bool,
) -> Vec<MetadataField> {
    requested
        .iter()
        .copied()
        .filter(|f| {
            !f.value(incoming).trim().is_empty()
                && (overwrite || f.value(current).trim().is_empty())
        })
        .collect()
}
pub fn write_matched_metadata(
    path: &Path,
    incoming: &TrackMetadata,
    requested: &[MetadataField],
    settings: &AppSettings,
) -> Result<usize> {
    let current = library::read_track(path)?.metadata;
    let fields = eligible_fields(
        &current,
        incoming,
        requested,
        settings.overwrite_existing_tags,
    );
    if fields.is_empty() {
        return Ok(0);
    }
    write_metadata(path, incoming, &fields, settings)?;
    Ok(fields.len())
}
/// Resolve configured and explicit edits together, checking the file again immediately before writing.
pub fn write_mixed_metadata(
    path: &Path,
    incoming: &TrackMetadata,
    configured: &[MetadataField],
    direct: &[MetadataField],
    settings: &AppSettings,
) -> Result<usize> {
    let current = library::read_track(path)?.metadata;
    let mut fields = eligible_fields(
        &current,
        incoming,
        configured,
        settings.overwrite_existing_tags,
    );
    for field in direct {
        if !fields.contains(field) {
            fields.push(*field)
        }
    }
    if fields.is_empty() {
        return Ok(0);
    }
    write_metadata(path, incoming, &fields, settings)?;
    Ok(fields.len())
}
/// Finish a saved download in two stages: identity tags first, remote artwork/lyrics second.
/// A failed supplemental source never turns a successfully saved audio file into a failed download.
pub async fn tag_download(
    provider: &ChkszProvider,
    descriptor: &crate::domain::DownloadDescriptor,
    path: &Path,
    settings: &AppSettings,
) -> Result<String> {
    let requested: Vec<_> = MetadataField::ALL
        .into_iter()
        .zip(settings.match_fields)
        .filter_map(|(field, on)| {
            (on && (field != MetadataField::Lyrics
                || settings.embed_lyrics
                || settings.save_sidecar_lrc))
                .then_some(field)
        })
        .collect();
    if requested.is_empty() {
        return Ok("已完成 · 未选择补全字段".into());
    }
    let base: Vec<_> = requested
        .iter()
        .copied()
        .filter(|f| !matches!(f, MetadataField::Cover | MetadataField::Lyrics))
        .collect();
    let initial = TrackMetadata {
        title: descriptor.song.title.clone(),
        artist: descriptor.song.artist.clone(),
        album: descriptor.song.album.clone(),
        ..Default::default()
    };
    let mut written = write_download_stage(path, initial, base, settings).await?;
    let resources: Vec<_> = requested
        .into_iter()
        .filter(|f| matches!(f, MetadataField::Cover | MetadataField::Lyrics))
        .collect();
    let mut warnings = Vec::new();
    if !resources.is_empty() {
        let (mut incoming, mut issues) =
            candidate_metadata(provider, &descriptor.song, &resources, settings).await?;
        if resources.contains(&MetadataField::Lyrics)
            && incoming.lyrics.trim().is_empty()
            && let Some(text) = descriptor
                .embedded_lyrics
                .as_ref()
                .filter(|s| !s.trim().is_empty())
        {
            incoming.lyrics = crate::lyrics::clean_import(text);
            issues.retain(|s| !s.starts_with("歌词："));
        }
        if resources.contains(&MetadataField::Cover)
            && incoming.cover.is_none()
            && !issues.iter().any(|s| s.starts_with("封面："))
        {
            issues.push("封面：来源未提供图片".into());
        }
        written += write_download_stage(path, incoming, resources, settings).await?;
        warnings.extend(issues);
    }
    let summary = if written == 0 {
        "已完成 · 按设置保留已有标签".into()
    } else {
        format!("已完成 · 已补全 {written} 项标签")
    };
    Ok(if warnings.is_empty() {
        summary
    } else {
        format!("{summary} · {}", warnings.join("；"))
    })
}
async fn write_download_stage(
    path: &Path,
    metadata: TrackMetadata,
    fields: Vec<MetadataField>,
    settings: &AppSettings,
) -> Result<usize> {
    let path = path.to_owned();
    let settings = settings.clone();
    tokio::task::spawn_blocking(move || {
        write_matched_metadata(&path, &metadata, &fields, &settings)
    })
    .await?
}
pub async fn best_matching_lyrics(
    provider: &ChkszProvider,
    song: &Song,
    settings: &AppSettings,
) -> Result<String> {
    crate::tag_sources::best(song, settings, provider.has_key().then_some(provider))
        .await
        .map(|text| crate::lyrics::clean_import(&text))
}
pub fn write_metadata(
    path: &Path,
    metadata: &TrackMetadata,
    fields: &[MetadataField],
    settings: &AppSettings,
) -> Result<()> {
    if fields.is_empty() {
        bail!("请选择至少一个标签字段");
    }
    if fields.contains(&MetadataField::Lyrics)
        && !settings.embed_lyrics
        && !settings.save_sidecar_lrc
    {
        bail!("请先在设置中开启至少一种歌词保存方式");
    }
    let embedded: Vec<_> = fields
        .iter()
        .copied()
        .filter(|f| *f != MetadataField::Lyrics || settings.embed_lyrics)
        .collect();
    if !embedded.is_empty() {
        library::write_selected_fields(path, metadata, &embedded)?;
    }
    if fields.contains(&MetadataField::Lyrics) && settings.save_sidecar_lrc {
        std::fs::write(
            library::sidecar_lrc_path(path),
            crate::lyrics::sidecar_text(&metadata.lyrics),
        )?;
    }
    Ok(())
}
pub async fn auto_match(
    provider: &ChkszProvider,
    track: &LibraryTrack,
    settings: &AppSettings,
) -> Result<Option<String>> {
    let requested: Vec<_> = MetadataField::ALL
        .into_iter()
        .zip(settings.match_fields)
        .filter_map(|(f, on)| on.then_some(f))
        .collect();
    let needed: Vec<_> = requested
        .into_iter()
        .filter(|f| {
            (*f != MetadataField::Lyrics || settings.embed_lyrics || settings.save_sidecar_lrc)
                && (settings.overwrite_existing_tags || f.value(&track.metadata).trim().is_empty())
        })
        .collect();
    if needed.is_empty() {
        return Ok(Some("没有需要补全的可写字段，按设置保留".into()));
    }
    let best = best_candidate(provider, track, settings).await?;
    if best.score < 0.75 {
        bail!("没有足够可信的候选，请手动选择");
    }
    let (metadata, warnings) = candidate_metadata(provider, &best.song, &needed, settings).await?;
    let warning = (!warnings.is_empty()).then(|| warnings.join("；"));
    let path = track.path.clone();
    let settings = settings.clone();
    tokio::task::spawn_blocking(move || {
        write_matched_metadata(&path, &metadata, &needed, &settings)
    })
    .await??;
    Ok(warning)
}

/// A match this confident is accepted without waiting for the remaining sources.
const EARLY_EXIT_SCORE: f64 = 0.95;

/// Streams candidates source by source and stops at the first confident match.
///
/// Dropping the search future cancels the sources still in flight, which is what
/// makes the early exit actually save time.
async fn best_candidate(
    provider: &ChkszProvider,
    track: &LibraryTrack,
    settings: &AppSettings,
) -> Result<Candidate> {
    let (title, artist) = identity(track);
    let keyword = format!("{title} {artist}");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let search = search_candidates_stream(provider, &keyword, settings, Some(tx));
    tokio::pin!(search);
    let mut best: Option<Candidate> = None;
    loop {
        tokio::select! {
            update = rx.recv() => {
                let Some(rows) = update else { break };
                for candidate in rank(track, rows) {
                    if candidate.score >= EARLY_EXIT_SCORE {
                        return Ok(candidate);
                    }
                    if best.as_ref().is_none_or(|current| candidate.score > current.score) {
                        best = Some(candidate);
                    }
                }
            }
            result = &mut search => {
                let rows = result?;
                for candidate in rank(track, rows) {
                    if best.as_ref().is_none_or(|current| candidate.score > current.score) {
                        best = Some(candidate);
                    }
                }
                break;
            }
        }
    }
    best.ok_or_else(|| anyhow::anyhow!("没有足够可信的候选，请手动选择"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn punctuation_and_case_do_not_change_identity() {
        assert_eq!(similarity("Hello, World!", "hello world"), 1.);
        assert_eq!(similarity("", ""), 0.);
    }
    #[test]
    fn wrong_artist_and_duration_rank_lower() {
        let track = LibraryTrack {
            path: "song.flac".into(),
            metadata: TrackMetadata {
                title: "Song".into(),
                artist: "Artist".into(),
                ..Default::default()
            },
            duration_seconds: 200,
            writable: true,
            modified_time: 0,
            created_time: 0,
        };
        let song = Song {
            provider_id: "chksz",
            platform: "netease",
            source_name: "网易云",
            id: "1".into(),
            title: "song".into(),
            artist: "artist".into(),
            album: String::new(),
            duration_seconds: Some(200),
            cover_url: None,
        };
        let mut wrong = song.clone();
        wrong.artist = "Other".into();
        wrong.duration_seconds = Some(300);
        let result = rank(&track, vec![wrong, song]);
        assert!(result[0].score >= 0.9);
        assert!(result[1].score < 0.75);
    }
    #[test]
    fn streamed_candidates_follow_configured_source_priority_before_score() {
        let song = |platform, id: &str, score| Candidate {
            song: Song {
                provider_id: "builtin",
                platform,
                source_name: "source",
                id: id.into(),
                title: "title".into(),
                artist: "artist".into(),
                album: String::new(),
                duration_seconds: None,
                cover_url: None,
            },
            score,
        };
        let mut settings = AppSettings::default();
        settings.tag_sources.swap(0, 1);
        let mut rows = vec![song("netease", "n", 1.0), song("qq", "q", 0.2)];
        sort_by_source_priority(&mut rows, "searchSongs", &settings);
        assert_eq!(rows[0].song.platform, "qq");
        assert_eq!(rows[1].song.platform, "netease");
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;
    #[test]
    fn sidecar_and_embedded_choices_are_independent() {
        let dir = std::env::temp_dir().join(format!(
            "musicdesk-storage-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("song.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        let metadata = TrackMetadata {
            title: "Song".into(),
            lyrics: "[1000,2000](1000,500,0)word".into(),
            ..Default::default()
        };
        let mut settings = AppSettings {
            embed_lyrics: false,
            save_sidecar_lrc: true,
            ..Default::default()
        };
        write_metadata(
            &path,
            &metadata,
            &[MetadataField::Title, MetadataField::Lyrics],
            &settings,
        )
        .unwrap();
        let file = lofty::probe::Probe::open(&path).unwrap().read().unwrap();
        use lofty::{file::TaggedFileExt, tag::ItemKey};
        assert!(
            file.primary_tag()
                .unwrap()
                .get_string(ItemKey::UnsyncLyrics)
                .is_none()
        );
        assert!(
            std::fs::read_to_string(library::sidecar_lrc_path(&path))
                .unwrap()
                .contains("<00:01.000>word")
        );
        settings.embed_lyrics = true;
        settings.save_sidecar_lrc = false;
        write_metadata(&path, &metadata, &[MetadataField::Lyrics], &settings).unwrap();
        assert_eq!(
            library::read_track(&path).unwrap().metadata.lyrics,
            metadata.lyrics
        );
        settings.embed_lyrics = false;
        assert!(write_metadata(&path, &metadata, &[MetadataField::Lyrics], &settings).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    fn directory() -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "musicdesk-policy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    #[test]
    fn empty_only_is_per_field_and_missing_remote_data_never_clears() {
        let current = TrackMetadata {
            title: "Existing".into(),
            artist: "   ".into(),
            lyrics: "[00:01]old".into(),
            has_cover: true,
            ..Default::default()
        };
        let incoming = TrackMetadata {
            title: "New".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            has_cover: true,
            ..Default::default()
        };
        assert_eq!(
            eligible_fields(&current, &incoming, &MetadataField::ALL, false),
            [MetadataField::Artist, MetadataField::Album]
        );
        assert_eq!(
            eligible_fields(&current, &incoming, &MetadataField::ALL, true),
            [
                MetadataField::Title,
                MetadataField::Artist,
                MetadataField::Album,
                MetadataField::Cover
            ]
        );
        assert!(eligible_fields(&current, &incoming, &[MetadataField::Lyrics], true).is_empty());
    }
    #[test]
    fn explicit_lyrics_override_existing_while_configured_title_stays() {
        let dir = directory();
        let path = dir.join("mixed.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        let original = TrackMetadata {
            title: "Preserved".into(),
            lyrics: "[00:01]old".into(),
            ..Default::default()
        };
        library::write_selected_fields(
            &path,
            &original,
            &[MetadataField::Title, MetadataField::Lyrics],
        )
        .unwrap();
        let incoming = TrackMetadata {
            title: "Ignored".into(),
            lyrics: "[00:01]new".into(),
            ..Default::default()
        };
        assert_eq!(
            write_mixed_metadata(
                &path,
                &incoming,
                &[MetadataField::Title],
                &[MetadataField::Lyrics],
                &AppSettings::default()
            )
            .unwrap(),
            1
        );
        let read = library::read_track(&path).unwrap();
        assert_eq!(read.metadata.title, "Preserved");
        assert_eq!(read.metadata.lyrics, "[00:01]new");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn batch_destinations_keep_their_own_existing_values_and_can_opt_into_overwrite() {
        let dir = directory();
        let a = dir.join("a.mp3");
        let b = dir.join("b.mp3");
        for p in [&a, &b] {
            std::fs::write(p, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        }
        let original = TrackMetadata {
            title: "Keep me".into(),
            ..Default::default()
        };
        library::write_selected_fields(&a, &original, &[MetadataField::Title]).unwrap();
        let incoming = TrackMetadata {
            title: "New title".into(),
            artist: "Artist".into(),
            ..Default::default()
        };
        let mut settings = AppSettings::default();
        let fields = [MetadataField::Title, MetadataField::Artist];
        assert_eq!(
            write_matched_metadata(&a, &incoming, &fields, &settings).unwrap(),
            1
        );
        assert_eq!(
            write_matched_metadata(&b, &incoming, &fields, &settings).unwrap(),
            2
        );
        assert_eq!(library::read_track(&a).unwrap().metadata.title, "Keep me");
        assert_eq!(library::read_track(&b).unwrap().metadata.title, "New title");
        assert_eq!(
            write_matched_metadata(&a, &incoming, &fields, &settings).unwrap(),
            0
        );
        settings.overwrite_existing_tags = true;
        write_matched_metadata(&a, &incoming, &fields, &settings).unwrap();
        assert_eq!(library::read_track(&a).unwrap().metadata.title, "New title");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn existing_sidecar_lyrics_are_respected_and_unselected_fields_are_untouched() {
        let dir = directory();
        let p = dir.join("song.mp3");
        std::fs::write(&p, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        std::fs::write(library::sidecar_lrc_path(&p), "[00:01]Original").unwrap();
        let incoming = TrackMetadata {
            title: "Must not be written".into(),
            lyrics: "[00:01]New".into(),
            ..Default::default()
        };
        let settings = AppSettings::default();
        assert_eq!(
            write_matched_metadata(&p, &incoming, &[MetadataField::Lyrics], &settings).unwrap(),
            0
        );
        assert_eq!(
            std::fs::read_to_string(library::sidecar_lrc_path(&p)).unwrap(),
            "[00:01]Original"
        );
        let track = library::read_track(&p).unwrap();
        assert_ne!(track.metadata.title, incoming.title);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn cover_only_round_trips_without_changing_bound_song_fields_in_five_formats() {
        let dir = directory();
        let fixtures: [(&str, &[u8]); 5] = [
            ("mp3", include_bytes!("../tests/fixtures/tone.mp3")),
            ("flac", include_bytes!("../tests/fixtures/tone.flac")),
            ("m4a", include_bytes!("../tests/fixtures/tone.m4a")),
            ("ogg", include_bytes!("../tests/fixtures/tone.ogg")),
            ("opus", include_bytes!("../tests/fixtures/tone.opus")),
        ];
        for (ext, bytes) in fixtures {
            let p = dir.join(format!("song.{ext}"));
            std::fs::write(&p, bytes).unwrap();
            let initial = TrackMetadata {
                title: "Original".into(),
                artist: "Original artist".into(),
                lyrics: "[00:01]Original lyric".into(),
                ..Default::default()
            };
            library::write_selected_fields(
                &p,
                &initial,
                &[
                    MetadataField::Title,
                    MetadataField::Artist,
                    MetadataField::Lyrics,
                ],
            )
            .unwrap();
            let image = std::sync::Arc::new(include_bytes!("../tests/fixtures/cover.png").to_vec());
            let incoming = TrackMetadata {
                title: "Unselected".into(),
                has_cover: true,
                cover: Some(image.clone()),
                ..Default::default()
            };
            let settings = AppSettings::default();
            assert_eq!(
                write_matched_metadata(&p, &incoming, &[MetadataField::Cover], &settings).unwrap(),
                1,
                "{ext}"
            );
            let actual = library::read_track(&p).unwrap();
            assert!(actual.metadata.has_cover, "{ext}");
            assert_eq!(actual.metadata.title, initial.title, "{ext}");
            assert_eq!(actual.metadata.artist, initial.artist, "{ext}");
            assert_eq!(actual.metadata.lyrics, initial.lyrics, "{ext}");
            assert_eq!(
                library::read_cover(&p).unwrap().unwrap().as_ref(),
                image.as_ref(),
                "{ext}"
            );
            assert_eq!(
                write_matched_metadata(&p, &incoming, &[MetadataField::Cover], &settings).unwrap(),
                0,
                "{ext}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod draft_tests {
    use super::*;
    #[test]
    fn different_candidates_can_supply_linked_tags_and_cover_without_erasing_either_source() {
        let mut selected = [false; 22];
        let mut sources = std::array::from_fn(|_| None);
        let linked = TrackMetadata {
            title: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            lyrics: "[00:01]Line".into(),
            ..Default::default()
        };
        let fields = stage_candidate(
            &linked,
            [
                true, true, true, true, false, false, false, false, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false,
            ],
            "Source A",
            &mut selected,
            &mut sources,
        );
        assert_eq!(
            fields,
            [
                MetadataField::Title,
                MetadataField::Artist,
                MetadataField::Album,
                MetadataField::Lyrics
            ]
        );
        let cover = TrackMetadata {
            cover: Some(std::sync::Arc::new(
                include_bytes!("../tests/fixtures/cover.png").to_vec(),
            )),
            ..Default::default()
        };
        let fields = stage_candidate(
            &cover,
            [
                false, false, false, false, false, false, false, false, true, false, false, false,
                false, false, false, false, false, false, false, false, false, false,
            ],
            "Source B",
            &mut selected,
            &mut sources,
        );
        assert_eq!(fields, [MetadataField::Cover]);
        assert_eq!(
            selected,
            [
                true, true, true, true, false, false, false, false, true, false, false, false,
                false, false, false, false, false, false, false, false, false, false
            ]
        );
        assert_eq!(sources[0].as_deref(), Some("Source A"));
        assert_eq!(sources[3].as_deref(), Some("Source A"));
        assert_eq!(sources[8].as_deref(), Some("Source B"));
        assert!(
            stage_candidate(
                &TrackMetadata::default(),
                [true; 22],
                "Missing",
                &mut selected,
                &mut sources
            )
            .is_empty()
        );
        assert_eq!(sources[0].as_deref(), Some("Source A"));
        assert_eq!(sources[8].as_deref(), Some("Source B"));
    }
}

#[cfg(test)]
mod cover_fetch_tests {
    use super::*;
    fn server(body: Vec<u8>, length: usize) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/cover", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut request = [0; 4096];
            let _ = socket.read(&mut request);
            let headers =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            let _ = socket.write_all(headers.as_bytes());
            let _ = socket.write_all(&body);
        });
        (url, thread)
    }
    #[tokio::test]
    async fn public_cover_fetch_validates_bytes_and_size_before_staging() {
        let bytes = include_bytes!("../tests/fixtures/cover.png").to_vec();
        let (url, thread) = server(bytes.clone(), bytes.len());
        assert_eq!(
            fetch_cover(Some(&url)).await.unwrap().unwrap().as_ref(),
            &bytes
        );
        thread.join().unwrap();
        let (url, thread) = server(b"<html>Error</html>".to_vec(), 18);
        assert!(fetch_cover(Some(&url)).await.is_err());
        thread.join().unwrap();
        let (url, thread) = server(Vec::new(), 11 * 1024 * 1024);
        assert!(
            fetch_cover(Some(&url))
                .await
                .unwrap_err()
                .to_string()
                .contains("10 MiB")
        );
        thread.join().unwrap();
        assert!(fetch_cover(Some("file:///cover.png")).await.is_err());
        assert!(fetch_cover(None).await.unwrap().is_none());
    }
}

#[cfg(test)]
mod download_tag_tests {
    use super::*;
    use crate::domain::DownloadDescriptor;
    fn fixture() -> (std::path::PathBuf, DownloadDescriptor) {
        let dir = std::env::temp_dir().join(format!(
            "musicdesk-download-tags-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("中文 song name.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        library::write_selected_fields(
            &path,
            &TrackMetadata::default(),
            &MetadataField::ALL
                .into_iter()
                .filter(|f| *f != MetadataField::Cover)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        (
            path,
            DownloadDescriptor {
                url: "http://example.invalid/audio".into(),
                format: "mp3".into(),
                size_bytes: None,
                embedded_lyrics: Some("[00:01.000]歌曲歌词".into()),
                song: Song {
                    provider_id: "chksz",
                    platform: "netease",
                    source_name: "网易云",
                    id: "test".into(),
                    title: "歌曲名".into(),
                    artist: "歌手".into(),
                    album: "专辑".into(),
                    duration_seconds: None,
                    cover_url: None,
                },
            },
        )
    }
    #[test]
    fn artwork_fallback_requires_exact_id_or_linked_song_identity() {
        let (path, d) = fixture();
        let song = d.song;
        let mut wrong = song.clone();
        wrong.id = "different".into();
        wrong.album = "现场专辑".into();
        assert!(cover_identity(&song, &[wrong.clone()]).is_none());
        let mut same_album = wrong.clone();
        same_album.album = song.album.clone();
        let rows = [wrong, same_album, song.clone()];
        assert_eq!(cover_identity(&song, &rows).unwrap().id, song.id);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[tokio::test]
    async fn saved_download_writes_identity_and_fallback_lyrics_to_audio_and_sidecar() {
        let (path, descriptor) = fixture();
        let mut settings = AppSettings {
            match_fields: [
                true, true, true, true, false, false, false, false, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false,
            ],
            lyric_sources: crate::sources::SourceSet::from_legacy(
                [false; 11],
                std::array::from_fn(|i| i),
            ),
            ..Default::default()
        };
        let provider = ChkszProvider::new(String::new()).unwrap();
        let status = tag_download(&provider, &descriptor, &path, &settings)
            .await
            .unwrap();
        assert!(status.contains("已补全 4 项标签"), "{status}");
        let read = library::read_track(&path).unwrap().metadata;
        assert_eq!(read.title, "歌曲名");
        assert_eq!(read.artist, "歌手");
        assert_eq!(read.album, "专辑");
        assert_eq!(read.lyrics, "[00:01.000]歌曲歌词");
        use lofty::{file::TaggedFileExt, tag::ItemKey};
        let audio = lofty::probe::Probe::open(&path).unwrap().read().unwrap();
        assert_eq!(
            audio
                .primary_tag()
                .unwrap()
                .get_string(ItemKey::UnsyncLyrics),
            Some("[00:01.000]歌曲歌词")
        );
        assert!(
            std::fs::read_to_string(library::sidecar_lrc_path(&path))
                .unwrap()
                .contains("歌曲歌词")
        );
        let mut changed = descriptor.clone();
        changed.song.title = "新歌名".into();
        assert!(
            tag_download(&provider, &changed, &path, &settings)
                .await
                .unwrap()
                .contains("保留已有标签")
        );
        assert_eq!(library::read_track(&path).unwrap().metadata.title, "歌曲名");
        settings.overwrite_existing_tags = true;
        tag_download(&provider, &changed, &path, &settings)
            .await
            .unwrap();
        assert_eq!(library::read_track(&path).unwrap().metadata.title, "新歌名");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[tokio::test]
    async fn cover_stage_does_not_delay_identity_and_writes_a_real_embedded_picture() {
        use std::io::{Read, Write};
        let (path, mut descriptor) = fixture();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        descriptor.song.cover_url =
            Some(format!("http://{}/cover.png", server.local_addr().unwrap()));
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let _ = socket.read(&mut [0; 4096]);
            let _ = seen_tx.send(());
            release_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([50, 100, 150, 255]));
            let mut bytes = std::io::Cursor::new(Vec::new());
            image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            let bytes = bytes.into_inner();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            socket.write_all(&bytes).unwrap();
        });
        let settings = AppSettings {
            match_fields: [
                true, true, true, false, false, false, false, false, true, false, false, false,
                false, false, false, false, false, false, false, false, false, false,
            ],
            ..Default::default()
        };
        let saved = path.clone();
        let task = tokio::spawn(async move {
            tag_download(
                &ChkszProvider::new(String::new()).unwrap(),
                &descriptor,
                &saved,
                &settings,
            )
            .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(library::read_track(&path).unwrap().metadata.title, "歌曲名");
        release_tx.send(()).unwrap();
        assert!(task.await.unwrap().unwrap().contains("已补全 4 项标签"));
        assert!(library::read_cover(&path).unwrap().is_some());
        worker.join().unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
