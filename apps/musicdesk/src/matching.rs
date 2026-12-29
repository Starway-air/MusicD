//! Candidate ranking and field-selective writes; no source code copied from taggers.
use crate::{
    domain::Song,
    library::{self, LibraryTrack, MetadataField, TrackMetadata},
    provider::ChkszProvider,
    settings::AppSettings,
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Debug)]
pub struct Candidate {
    pub song: Song,
    pub score: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchItemStatus {
    Written,
    KeptExisting,
    NotFound,
    Disabled,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AutoMatchDetailedReport {
    pub ok: bool,
    pub effective_scope: String,
    pub overwrite: String,
    pub embed_lyrics: bool,
    pub save_lrc: bool,
    pub matched_source: Option<String>,
    pub matched_title: Option<String>,
    pub matched_artist: Option<String>,
    pub matched_score: Option<f64>,
    pub tags_status: MatchItemStatus,
    pub tags_written_fields: Vec<String>,
    pub tags_skipped_fields: Vec<String>,
    pub tags_reason: Option<String>,
    pub lyrics_status: MatchItemStatus,
    pub lyrics_embedded: bool,
    pub lyrics_sidecar_path: Option<String>,
    pub lyrics_reason: Option<String>,
    pub cover_status: MatchItemStatus,
    pub cover_bytes: Option<usize>,
    pub cover_reason: Option<String>,
    pub message: String,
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

const MIN_MATCH_SCORE: f64 = 0.75;
const ARTIST_SEPARATORS: [char; 6] = ['/', '、', ',', '，', '&', '＆'];

fn known_artist(artist: &str) -> &str {
    match artist.trim() {
        "未知歌手" => "",
        artist => artist,
    }
}

pub(crate) fn song_search_query(song: &Song) -> String {
    search_query(&song.title, &song.artist)
}

fn search_query(title: &str, artist: &str) -> String {
    let artist = known_artist(artist)
        .split(ARTIST_SEPARATORS)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if artist.is_empty() {
        title.trim().to_owned()
    } else {
        format!("{} {artist}", title.trim())
    }
}

fn normalize_candidate_query(keyword: &str) -> String {
    let keyword = keyword
        .split(ARTIST_SEPARATORS)
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    match keyword.rsplit_once(' ') {
        Some((title, artist)) if known_artist(artist).is_empty() => title.to_owned(),
        _ => keyword,
    }
}

fn core_title(mut title: &str) -> &str {
    title = title.trim();
    while let Some((core, suffix)) = title.rsplit_once(['(', '（']) {
        if !suffix.ends_with([')', '）']) || core.trim().is_empty() {
            break;
        }
        title = core.trim_end();
    }
    title
}

fn title_similarity(left: &str, right: &str) -> f64 {
    let score = similarity(left, right);
    if score >= 0.95 {
        return score;
    }
    score.max(0.95 * similarity(core_title(left), core_title(right)))
}

fn artist_similarity(left: &str, right: &str) -> f64 {
    let names = |artists: &str| {
        let mut names: Vec<_> = artists
            .split(ARTIST_SEPARATORS)
            .map(normalized)
            .filter(|name| !name.is_empty())
            .collect();
        names.sort_unstable();
        names
    };
    let left_names = names(left);
    if !left_names.is_empty() && left_names == names(right) {
        1.
    } else {
        similarity(left, right)
    }
}

fn weighted_match_score(
    title: f64,
    artist: Option<f64>,
    duration_delta: Option<u64>,
    album: f64,
) -> f64 {
    let mut score = title * if artist.is_some() { 0.60 } else { 0.85 };
    if let Some(artist) = artist {
        score += artist * 0.25;
    }
    if let Some(delta) = duration_delta {
        score += (1. - delta as f64 / 15.).max(0.) * 0.1;
    }
    score + album * 0.05
}

pub(crate) fn song_match_score(song: &Song, candidate: &Song) -> Option<f64> {
    let title = title_similarity(&song.title, &candidate.title);
    let artist = known_artist(&song.artist);
    let artist = (!artist.is_empty()).then(|| artist_similarity(artist, &candidate.artist));
    let duration_delta = song
        .duration_seconds
        .zip(candidate.duration_seconds)
        .filter(|(left, right)| *left > 0 && *right > 0)
        .map(|(left, right)| left.abs_diff(right));
    if title < 0.85
        || artist.is_some_and(|score| score < 0.6)
        || duration_delta.is_some_and(|delta| delta > 15)
    {
        return None;
    }
    let score = weighted_match_score(
        title,
        artist,
        duration_delta,
        title_similarity(&song.album, &candidate.album),
    );
    (score >= MIN_MATCH_SCORE).then_some(score)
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
    let artist = known_artist(&artist);
    let mut candidates: Vec<_> = songs
        .into_iter()
        // Sources occasionally return placeholder rows without a title; they
        // cannot be written anywhere and only make the picker look blank.
        .filter(|song| !song.title.trim().is_empty())
        .map(|song| {
            let score = weighted_match_score(
                title_similarity(&title, &song.title),
                (!artist.is_empty()).then(|| artist_similarity(artist, &song.artist)),
                song.duration_seconds
                    .filter(|duration| *duration > 0 && track.duration_seconds > 0)
                    .map(|duration| duration.abs_diff(track.duration_seconds)),
                title_similarity(&track.metadata.album, &song.album),
            );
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
    search_candidates_for_song(provider, keyword, settings, updates, None).await
}

pub(crate) async fn search_candidates_for_song(
    provider: &ChkszProvider,
    keyword: &str,
    settings: &AppSettings,
    updates: Option<tokio::sync::mpsc::UnboundedSender<Vec<Song>>>,
    target: Option<&Song>,
) -> Result<Vec<Song>> {
    let keyword = normalize_candidate_query(keyword);
    let keyword = keyword.as_str();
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
                crate::plugins::bridge::search_tags_for_song(keyword, cap, updates.clone(), target)
                    .await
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
    if crate::plugins::is_plugin(song) && matches!(song.provider_id, "lyrico" | "native" | "http") {
        metadata = crate::plugins::metadata(song)?;
    } else if song.provider_id == "folium" {
        metadata = crate::plugins::bridge::folium_metadata(song).await?;
    }
    let mut warnings = Vec::new();
    if !matches!(song.provider_id, "lyrico" | "folium" | "native" | "http")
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
    candidate_resources(
        provider,
        song,
        fields,
        settings,
        &mut metadata,
        &mut warnings,
    )
    .await;
    Ok((metadata, warnings))
}

async fn candidate_resources(
    provider: &ChkszProvider,
    song: &Song,
    fields: &[MetadataField],
    settings: &AppSettings,
    metadata: &mut TrackMetadata,
    warnings: &mut Vec<String>,
) {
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

pub(crate) fn extract_lx_native_id(song: &Song) -> Option<(String, String)> {
    if song.provider_id != "lx" {
        return None;
    }
    let payload = serde_json::from_str::<serde_json::Value>(&song.id).ok()?;
    let platform = payload["platform"].as_str()?.trim();
    let id = crate::tag_sources::text(&payload, "id");
    let id = id.trim();
    if platform.is_empty() || id.is_empty() || id.starts_with('{') {
        return None;
    }
    Some((platform.to_owned(), id.to_owned()))
}

fn select_cover_candidates(
    song: &Song,
    mut candidates: Vec<Song>,
    attempted_url: Option<&str>,
) -> Vec<String> {
    candidates.retain(|candidate| {
        candidate
            .cover_url
            .as_deref()
            .map(str::trim)
            .is_some_and(|url| !url.is_empty() && Some(url) != attempted_url)
    });
    let native_id = extract_lx_native_id(song);
    let exact = candidates.iter().find(|candidate| {
        (!song.id.trim().is_empty()
            && candidate.platform == song.platform
            && candidate.id == song.id)
            || native_id.as_ref().is_some_and(|(platform, id)| {
                candidate.platform == platform.as_str() && candidate.id == *id
            })
    });
    let primary = exact.or_else(|| cover_identity(song, &candidates));
    let mut urls: Vec<_> = primary
        .and_then(|candidate| candidate.cover_url.as_deref())
        .map(str::trim)
        .into_iter()
        .collect();
    let mut ranked: Vec<_> = candidates
        .iter()
        .filter_map(|candidate| {
            let url = candidate.cover_url.as_deref()?.trim();
            song_match_score(song, candidate).map(|score| (url, score))
        })
        .collect();
    ranked.sort_by(|left, right| right.1.total_cmp(&left.1));
    let limit = urls.len() + 3;
    for (url, _) in ranked {
        if !urls.contains(&url) {
            urls.push(url);
            if urls.len() == limit {
                break;
            }
        }
    }
    urls.into_iter().map(str::to_owned).collect()
}

async fn fetch_cover_candidates(
    song: &Song,
    candidates: Vec<Song>,
    attempted_url: Option<&str>,
) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
    let mut first_error = None;
    for url in select_cover_candidates(song, candidates, attempted_url) {
        match fetch_cover(Some(&url)).await {
            Ok(Some(bytes)) => return Ok(Some(bytes)),
            Ok(None) => (),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(None), Err)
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
    let original_url = song
        .cover_url
        .as_deref()
        .map(str::trim)
        .filter(|_| crate::plugins::cover_enabled(song));
    let original = match fetch_cover(original_url).await {
        Ok(Some(bytes)) => return Ok(Some(bytes)),
        result => result,
    };
    let mut settings = settings.clone();
    settings.plugin_match_capability = Some("searchCovers".into());
    let rows = search_candidates(provider, &song_search_query(song), &settings).await;
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) if error.to_string().starts_with("没有找到匹配候选") => return original,
        Err(error) => return Err(error),
    };
    match fetch_cover_candidates(song, rows, original_url).await {
        Ok(None) => original,
        result => result,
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
    use anyhow::Context;
    use futures_util::StreamExt;
    const LIMIT: usize = 10 * 1024 * 1024;
    let bytes = if let Some(data_url) = url.strip_prefix("data:") {
        let (metadata, data) = data_url.split_once(',').context("封面 data URL 无效")?;
        if !metadata.starts_with("image/") {
            bail!("封面 data URL 不是图片内容");
        }
        let decoded = if metadata.split(';').any(|part| part == "base64") {
            use base64::Engine;
            let compact = data.trim();
            if compact.len() / 4 * 3 > LIMIT + 3 {
                bail!("封面超过 10 MiB");
            }
            base64::engine::general_purpose::STANDARD
                .decode(compact)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(compact))
                .context("封面 data URL base64 解码失败")?
        } else {
            let mut out = Vec::with_capacity(data.len().min(LIMIT));
            let encoded = data.as_bytes();
            let mut index = 0;
            while index < encoded.len() {
                if encoded[index] == b'%' {
                    let hex = std::str::from_utf8(
                        encoded
                            .get(index + 1..index + 3)
                            .context("封面 data URL 转义无效")?,
                    )?;
                    out.push(u8::from_str_radix(hex, 16)?);
                    index += 3;
                } else {
                    out.push(encoded[index]);
                    index += 1;
                }
                if out.len() > LIMIT {
                    bail!("封面超过 10 MiB");
                }
            }
            out
        };
        if decoded.is_empty() || decoded.len() > LIMIT {
            bail!("封面为空或超过 10 MiB");
        }
        decoded
    } else {
        let url = reqwest::Url::parse(url)?;
        if !matches!(url.scheme(), "http" | "https") {
            bail!("封面地址协议不支持");
        }
        let response = crate::http::client()
            .get(url)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?;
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
        bytes
    };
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
    write_matched_fields(path, incoming, requested, settings).map(|fields| fields.len())
}

fn write_matched_fields(
    path: &Path,
    incoming: &TrackMetadata,
    requested: &[MetadataField],
    settings: &AppSettings,
) -> Result<Vec<MetadataField>> {
    let current = library::read_track(path)?.metadata;
    let fields = eligible_fields(
        &current,
        incoming,
        requested,
        settings.overwrite_existing_tags,
    );
    if !fields.is_empty() {
        write_metadata(path, incoming, &fields, settings)?;
    }
    Ok(fields)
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
/// Finish a saved download in two stages: identity tags first, remote tags and resources second.
/// A failed supplemental source never turns a successfully saved audio file into a failed download.
pub async fn tag_download(
    provider: &ChkszProvider,
    descriptor: &crate::domain::DownloadDescriptor,
    path: &Path,
    settings: &AppSettings,
) -> Result<String> {
    tag_download_with_candidate(provider, descriptor, path, settings, |track| async move {
        let mut settings = settings.clone();
        settings.plugin_match_capability = None;
        best_candidate(provider, &track, &settings).await
    })
    .await
}

async fn tag_download_with_candidate<Lookup>(
    provider: &ChkszProvider,
    descriptor: &crate::domain::DownloadDescriptor,
    path: &Path,
    settings: &AppSettings,
    lookup: impl FnOnce(LibraryTrack) -> Lookup,
) -> Result<String>
where
    Lookup: std::future::Future<Output = Result<Candidate>>,
{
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
    let mut written = if base.is_empty() {
        Vec::new()
    } else {
        write_download_stage(path, initial.clone(), base.clone(), settings).await?
    };
    let resources: Vec<_> = requested
        .into_iter()
        .filter(|f| matches!(f, MetadataField::Cover | MetadataField::Lyrics))
        .collect();
    let mut warnings = Vec::new();
    if !base.is_empty() {
        let saved = path.to_owned();
        let mut track = tokio::task::spawn_blocking(move || library::read_track(&saved)).await??;
        let tag_fields: Vec<_> = base
            .into_iter()
            .filter(|field| {
                settings.overwrite_existing_tags || field.value(&track.metadata).trim().is_empty()
            })
            .collect();
        if tag_fields.iter().any(|field| {
            !is_identity_field(*field) || field.value(&track.metadata).trim().is_empty()
        }) {
            let current = track.metadata.clone();
            if track.metadata.title.trim().is_empty() {
                track.metadata.title = initial.title;
            }
            if track.metadata.artist.trim().is_empty() {
                track.metadata.artist = initial.artist;
            }
            if track.metadata.album.trim().is_empty() {
                track.metadata.album = initial.album;
            }
            if let Some(duration) = descriptor.song.duration_seconds.filter(|value| *value > 0) {
                track.duration_seconds = duration;
            }
            let (incoming, issues) = match lookup(track).await {
                Ok(best) if best.score >= MIN_MATCH_SCORE => {
                    candidate_metadata(provider, &best.song, &tag_fields, settings)
                        .await
                        .unwrap_or_else(|error| {
                            (TrackMetadata::default(), vec![format!("附加标签：{error}")])
                        })
                }
                _ => (TrackMetadata::default(), Vec::new()),
            };
            if tag_fields.iter().any(|field| {
                !is_identity_field(*field)
                    && field.value(&current).trim().is_empty()
                    && field.value(&incoming).trim().is_empty()
            }) {
                warnings.push(
                    issues
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| "附加标签：未找到可补全的标签".into()),
                );
            }
            if tag_fields
                .iter()
                .any(|field| !field.value(&incoming).trim().is_empty())
            {
                for field in write_download_stage(path, incoming, tag_fields, settings).await? {
                    if !written.contains(&field) {
                        written.push(field);
                    }
                }
            }
        }
    }
    let mut written_count = written.len();
    if !resources.is_empty() {
        let mut incoming = TrackMetadata::default();
        let mut issues = Vec::new();
        candidate_resources(
            provider,
            &descriptor.song,
            &resources,
            settings,
            &mut incoming,
            &mut issues,
        )
        .await;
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
        let path = path.to_owned();
        let settings = settings.clone();
        written_count += tokio::task::spawn_blocking(move || {
            write_matched_metadata(&path, &incoming, &resources, &settings)
        })
        .await??;
        warnings.extend(issues);
    }
    let summary = if written_count == 0 {
        "已完成 · 按设置保留已有标签".into()
    } else {
        format!("已完成 · 已补全 {written_count} 项标签")
    };
    Ok(if warnings.is_empty() {
        summary
    } else {
        format!("{summary} · {}", warnings.join("；"))
    })
}

fn is_identity_field(field: MetadataField) -> bool {
    matches!(
        field,
        MetadataField::Title | MetadataField::Artist | MetadataField::Album
    )
}

async fn write_download_stage(
    path: &Path,
    metadata: TrackMetadata,
    fields: Vec<MetadataField>,
    settings: &AppSettings,
) -> Result<Vec<MetadataField>> {
    let path = path.to_owned();
    let settings = settings.clone();
    tokio::task::spawn_blocking(move || write_matched_fields(&path, &metadata, &fields, &settings))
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
    let mut processed_metadata;
    let effective_metadata = if fields.contains(&MetadataField::Lyrics)
        && !metadata.lyrics.trim().is_empty()
        && (settings.lyric_auto_simplify || settings.lyric_strip_credits)
    {
        processed_metadata = metadata.clone();
        processed_metadata.lyrics = crate::lyric_postprocess::postprocess_lyrics(
            &metadata.lyrics,
            &crate::lyric_postprocess::LyricPostprocessOptions {
                traditional_to_simplified: settings.lyric_auto_simplify,
                strip_credit_headers: settings.lyric_strip_credits,
            },
        );
        &processed_metadata
    } else {
        metadata
    };
    let embedded: Vec<_> = fields
        .iter()
        .copied()
        .filter(|f| *f != MetadataField::Lyrics || settings.embed_lyrics)
        .collect();
    if !embedded.is_empty() {
        library::write_selected_fields(path, effective_metadata, &embedded)?;
    }
    if fields.contains(&MetadataField::Lyrics) && settings.save_sidecar_lrc {
        write_sidecar(
            &library::sidecar_lrc_path(path),
            &effective_metadata.lyrics,
            settings,
        )?;
    }
    Ok(())
}
fn write_sidecar(path: &Path, lyrics: &str, settings: &AppSettings) -> Result<()> {
    let text = if settings.lyric_prefer_word {
        crate::lyrics::sidecar_text(lyrics)
    } else {
        crate::lyrics::embedded_lrc(lyrics)
    };
    crate::atomic_file::write_atomic(path, text.as_bytes())?;
    Ok(())
}
pub async fn auto_match(
    provider: &ChkszProvider,
    track: &LibraryTrack,
    settings: &AppSettings,
) -> Result<Option<String>> {
    let _span = crate::profile::span("matching", "auto_match");
    let (report, hard_failure) = match_details(provider, track, settings, "default").await?;
    if hard_failure {
        bail!("{}", report.message);
    }
    let warnings: Vec<_> = [
        report.tags_reason,
        report.lyrics_reason,
        report.cover_reason,
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(if warnings.is_empty() {
        report.matched_title.is_none().then_some(report.message)
    } else {
        Some(warnings.join("；"))
    })
}

pub async fn auto_match_detailed(
    provider: &ChkszProvider,
    track: &LibraryTrack,
    settings: &AppSettings,
    scope_label: &str,
) -> Result<AutoMatchDetailedReport> {
    let _span = crate::profile::span("matching", "auto_match_detailed");
    match_details(provider, track, settings, scope_label)
        .await
        .map(|(report, _)| report)
}

async fn match_details(
    provider: &ChkszProvider,
    track: &LibraryTrack,
    settings: &AppSettings,
    scope_label: &str,
) -> Result<(AutoMatchDetailedReport, bool)> {
    let requested: Vec<_> = MetadataField::ALL
        .into_iter()
        .zip(settings.match_fields)
        .filter_map(|(field, enabled)| enabled.then_some(field))
        .filter(|field| {
            *field != MetadataField::Lyrics || settings.embed_lyrics || settings.save_sidecar_lrc
        })
        .collect();
    let mut report = AutoMatchDetailedReport {
        ok: true,
        effective_scope: scope_label.into(),
        overwrite: if settings.overwrite_existing_tags {
            "overwrite"
        } else {
            "only_empty"
        }
        .into(),
        embed_lyrics: settings.embed_lyrics,
        save_lrc: settings.save_sidecar_lrc,
        matched_source: None,
        matched_title: None,
        matched_artist: None,
        matched_score: None,
        tags_status: MatchItemStatus::Disabled,
        tags_written_fields: Vec::new(),
        tags_skipped_fields: Vec::new(),
        tags_reason: None,
        lyrics_status: MatchItemStatus::Disabled,
        lyrics_embedded: false,
        lyrics_sidecar_path: None,
        lyrics_reason: None,
        cover_status: MatchItemStatus::Disabled,
        cover_bytes: None,
        cover_reason: None,
        message: "没有需要补全的可写字段，按设置保留".into(),
    };
    if requested.is_empty() {
        return Ok((report, false));
    }
    let needed = {
        let path = track.path.clone();
        let fields = requested.clone();
        let settings = settings.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let current = library::read_track(&path)?.metadata;
            let lyrics = lyric_destinations(&path, &fields, &settings);
            Ok(fields
                .into_iter()
                .filter(|field| match field {
                    MetadataField::Lyrics => {
                        matches!(lyrics.0, Ok(true)) || matches!(lyrics.1, Ok(true))
                    }
                    _ => {
                        settings.overwrite_existing_tags || field.value(&current).trim().is_empty()
                    }
                })
                .collect::<Vec<_>>())
        })
        .await??
    };
    let mut incoming = TrackMetadata::default();
    let mut warnings = Vec::new();
    let mut lookup_failure = None;
    if !needed.is_empty() {
        match best_candidate(provider, track, settings).await {
            Ok(best) if best.score >= MIN_MATCH_SCORE => {
                report.matched_source = Some(best.song.source_label());
                report.matched_title = Some(best.song.title.clone());
                report.matched_artist = Some(best.song.artist.clone());
                report.matched_score = Some(best.score);
                match candidate_metadata(provider, &best.song, &needed, settings).await {
                    Ok((metadata, issues)) => {
                        incoming = metadata;
                        warnings = issues;
                    }
                    Err(error) => {
                        lookup_failure = Some((MatchItemStatus::Failed, error.to_string()))
                    }
                }
            }
            Ok(_) => {
                lookup_failure = Some((
                    MatchItemStatus::NotFound,
                    "没有足够可信的候选，请手动选择".into(),
                ))
            }
            Err(error) => lookup_failure = Some((MatchItemStatus::NotFound, error.to_string())),
        }
    }
    let path = track.path.clone();
    let settings = settings.clone();
    tokio::task::spawn_blocking(move || -> Result<_> {
        let mut hard_failure = lookup_failure.is_some();
        let current = library::read_track(&path)?.metadata;
        let tags: Vec<_> = requested
            .iter()
            .copied()
            .filter(|field| !matches!(field, MetadataField::Lyrics | MetadataField::Cover))
            .collect();
        let writable =
            eligible_fields(&current, &incoming, &tags, settings.overwrite_existing_tags);
        let problem = |prefix: &str| {
            warnings
                .iter()
                .find(|warning| warning.starts_with(prefix))
                .cloned()
        };
        let unavailable = |warning: Option<String>, message: &str| {
            lookup_failure.clone().unwrap_or_else(|| match warning {
                Some(reason) => (MatchItemStatus::Failed, reason),
                None => (MatchItemStatus::NotFound, message.into()),
            })
        };
        if !tags.is_empty() {
            report.tags_skipped_fields = tags
                .iter()
                .copied()
                .filter(|field| !writable.contains(field))
                .map(tag_name)
                .collect();
            if writable.is_empty() {
                if !settings.overwrite_existing_tags
                    && tags
                        .iter()
                        .all(|field| !field.value(&current).trim().is_empty())
                {
                    report.tags_status = MatchItemStatus::KeptExisting;
                } else {
                    let (status, reason) =
                        unavailable(problem("附加标签："), "来源未提供待补全的标签");
                    report.tags_status = status;
                    report.tags_reason = Some(reason);
                }
            } else {
                match write_metadata(&path, &incoming, &writable, &settings) {
                    Ok(()) => {
                        report.tags_status = MatchItemStatus::Written;
                        report.tags_written_fields = writable.into_iter().map(tag_name).collect();
                        report.tags_reason = problem("附加标签：");
                    }
                    Err(error) => {
                        hard_failure = true;
                        report.tags_status = MatchItemStatus::Failed;
                        report.tags_skipped_fields = tags.into_iter().map(tag_name).collect();
                        report.tags_reason = Some(format!("标签：{error}"));
                    }
                }
            }
        }
        if requested.contains(&MetadataField::Lyrics) {
            let (embed, sidecar) = lyric_destinations(&path, &requested, &settings);
            if matches!(embed, Ok(false)) && matches!(sidecar, Ok(false)) {
                report.lyrics_status = MatchItemStatus::KeptExisting;
            } else {
                if !incoming.lyrics.trim().is_empty() {
                    write_matched_lyrics(&path, &incoming, &settings, embed, sidecar, &mut report);
                    hard_failure |= report.lyrics_status == MatchItemStatus::Failed;
                } else if embed.is_err() || sidecar.is_err() {
                    hard_failure = true;
                    report.lyrics_status = MatchItemStatus::Failed;
                    report.lyrics_reason =
                        Some(embed.err().or_else(|| sidecar.err()).unwrap().to_string());
                } else {
                    let warning = problem("歌词：")
                        .filter(|reason| !reason.contains("已启用来源没有匹配的同步歌词"));
                    let (status, reason) = unavailable(warning, "已启用来源没有匹配的同步歌词");
                    report.lyrics_status = status;
                    report.lyrics_reason = Some(reason);
                }
            }
        }
        if requested.contains(&MetadataField::Cover) {
            if !settings.overwrite_existing_tags && current.has_cover {
                report.cover_status = MatchItemStatus::KeptExisting;
            } else if let Some(bytes) = &incoming.cover {
                match write_metadata(&path, &incoming, &[MetadataField::Cover], &settings) {
                    Ok(()) => {
                        report.cover_status = MatchItemStatus::Written;
                        report.cover_bytes = Some(bytes.len());
                    }
                    Err(error) => {
                        hard_failure = true;
                        report.cover_status = MatchItemStatus::Failed;
                        report.cover_reason = Some(format!("封面：{error}"));
                    }
                }
            } else {
                let (status, reason) = unavailable(problem("封面："), "来源未提供匹配的封面");
                report.cover_status = status;
                report.cover_reason = Some(reason);
            }
        }
        let reasons = [
            &report.tags_reason,
            &report.lyrics_reason,
            &report.cover_reason,
        ];
        let problems: Vec<_> = reasons.into_iter().filter_map(Option::as_deref).collect();
        report.ok = lookup_failure.is_none()
            && ![
                &report.tags_status,
                &report.lyrics_status,
                &report.cover_status,
            ]
            .contains(&&MatchItemStatus::Failed);
        if !problems.is_empty() {
            report.message = problems.join("；");
        } else if report.matched_title.is_some() {
            report.message = "匹配处理完成".into();
        }
        Ok((report, hard_failure))
    })
    .await?
}

fn tag_name(field: MetadataField) -> String {
    let name = match field {
        MetadataField::Title => "title",
        MetadataField::Artist => "artist",
        MetadataField::Album => "album",
        MetadataField::AlbumArtist => "album_artist",
        MetadataField::Genre => "genre",
        MetadataField::Year => "year",
        MetadataField::TrackNumber => "track_number",
        MetadataField::Lyrics => "lyrics",
        MetadataField::Cover => "cover",
        field => field.extra_key().unwrap_or_default(),
    };
    name.into()
}

fn lyric_destinations(
    path: &Path,
    requested: &[MetadataField],
    settings: &AppSettings,
) -> (Result<bool>, Result<bool>) {
    use lofty::{file::TaggedFileExt, probe::Probe, tag::ItemKey};
    if !requested.contains(&MetadataField::Lyrics) {
        return (Ok(false), Ok(false));
    }
    let embed = (|| -> Result<bool> {
        if !settings.embed_lyrics || settings.overwrite_existing_tags {
            return Ok(settings.embed_lyrics);
        }
        let audio = Probe::open(path)?.read()?;
        let present = audio
            .primary_tag()
            .or_else(|| audio.first_tag())
            .is_some_and(|tag| {
                [ItemKey::Lyrics, ItemKey::UnsyncLyrics]
                    .into_iter()
                    .any(|key| {
                        tag.get_string(key)
                            .is_some_and(|text| !text.trim().is_empty())
                    })
            });
        Ok(!present)
    })();
    let sidecar = if !settings.save_sidecar_lrc || settings.overwrite_existing_tags {
        Ok(settings.save_sidecar_lrc)
    } else {
        match std::fs::read(library::sidecar_lrc_path(path)) {
            Ok(bytes) => Ok(std::str::from_utf8(&bytes).is_ok_and(|text| text.trim().is_empty())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(error.into()),
        }
    };
    (embed, sidecar)
}

fn write_matched_lyrics(
    path: &Path,
    incoming: &TrackMetadata,
    settings: &AppSettings,
    embed: Result<bool>,
    sidecar: Result<bool>,
    report: &mut AutoMatchDetailedReport,
) {
    let mut errors = Vec::new();
    match embed.and_then(|needed| {
        if needed {
            library::write_selected_fields(path, incoming, &[MetadataField::Lyrics])?;
        }
        Ok(needed)
    }) {
        Ok(written) => report.lyrics_embedded = written,
        Err(error) => errors.push(format!("内嵌歌词：{error}")),
    }
    let sidecar_path = library::sidecar_lrc_path(path);
    match sidecar.and_then(|needed| {
        if needed {
            write_sidecar(&sidecar_path, &incoming.lyrics, settings)?;
        }
        Ok(needed)
    }) {
        Ok(true) => report.lyrics_sidecar_path = Some(sidecar_path.to_string_lossy().into_owned()),
        Ok(false) => {}
        Err(error) => errors.push(format!("LRC：{error}")),
    }
    report.lyrics_status = if errors.is_empty() {
        MatchItemStatus::Written
    } else {
        MatchItemStatus::Failed
    };
    report.lyrics_reason = (!errors.is_empty()).then(|| errors.join("；"));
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
    let keyword = search_query(&title, &artist);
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
    fn rank_and_best_candidate_normalize_title_variants_and_artist_separators() {
        let mut track = LibraryTrack {
            path: "song.flac".into(),
            metadata: TrackMetadata {
                title: " 晴天 ".into(),
                artist: "甲 / 乙".into(),
                ..Default::default()
            },
            duration_seconds: 200,
            writable: true,
            modified_time: 0,
            created_time: 0,
        };
        let live = Song {
            provider_id: "public-tags",
            platform: "netease",
            source_name: "网易云",
            id: "live".into(),
            title: "晴天 (Live)".into(),
            artist: "乙、甲".into(),
            album: String::new(),
            duration_seconds: Some(200),
            cover_url: None,
        };
        let wrong_artist = Song {
            id: "other".into(),
            title: "晴天".into(),
            artist: "丙".into(),
            ..live.clone()
        };
        let (title, artist) = identity(&track);
        for separator in ARTIST_SEPARATORS {
            let artist = format!("甲 {separator} 乙");
            let manual = format!("{title} {artist}");
            assert_eq!(search_query(&title, &artist), "晴天 甲 乙");
            assert_eq!(normalize_candidate_query(&manual), "晴天 甲 乙");
        }
        assert_eq!(search_query(&title, &artist), "晴天 甲 乙");

        let rows = rank(&track, vec![wrong_artist.clone(), live.clone()]);
        assert_eq!(rows[0].song.id, "live");
        assert!((rows[0].score - (0.95 * 0.60 + 0.25 + 0.10)).abs() < 1e-9);
        assert!(rows[1].score < MIN_MATCH_SCORE);

        track.metadata.artist = " 未知歌手 ".into();
        let (title, artist) = identity(&track);
        assert_eq!(search_query(&title, &artist), "晴天");
        assert_eq!(
            normalize_candidate_query(&format!("{title} {artist}")),
            "晴天"
        );
        let rows = rank(&track, vec![live, wrong_artist]);
        assert_eq!(rows[0].song.id, "other");
        assert!((rows[0].score - (0.85 + 0.10)).abs() < 1e-9);
        assert!((rows[1].score - (0.95 * 0.85 + 0.10)).abs() < 1e-9);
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
            "[00:01.00]word"
        );
        settings.embed_lyrics = false;
        assert!(write_metadata(&path, &metadata, &[MetadataField::Lyrics], &settings).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;

    #[tokio::test]
    async fn detailed_match_reports_local_fields_kept_without_searching() {
        let dir = directory();
        let path = dir.join("song.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/tone.mp3")).unwrap();
        library::write_selected_fields(
            &path,
            &TrackMetadata {
                title: "Existing".into(),
                ..Default::default()
            },
            &[MetadataField::Title],
        )
        .unwrap();
        let lrc = library::sidecar_lrc_path(&path);
        std::fs::write(&lrc, "[00:01.00]existing").unwrap();
        let mut fields = [false; 22];
        fields[0] = true;
        fields[3] = true;
        let mut settings = AppSettings {
            match_fields: fields,
            embed_lyrics: false,
            save_sidecar_lrc: true,
            overwrite_existing_tags: false,
            ..Default::default()
        };
        let track = library::read_track(&path).unwrap();
        let report = auto_match_detailed(
            &ChkszProvider::new(String::new()).unwrap(),
            &track,
            &settings,
            "fixture",
        )
        .await
        .unwrap();
        assert!(report.ok);
        assert_eq!(report.effective_scope, "fixture");
        assert_eq!(report.tags_status, MatchItemStatus::KeptExisting);
        assert_eq!(report.tags_skipped_fields, ["title"]);
        assert_eq!(report.lyrics_status, MatchItemStatus::KeptExisting);
        assert_eq!(report.cover_status, MatchItemStatus::Disabled);
        assert!(report.matched_score.is_none());
        settings.embed_lyrics = true;
        let (embed, sidecar) = lyric_destinations(&path, &[MetadataField::Lyrics], &settings);
        assert!(embed.unwrap());
        assert!(!sidecar.unwrap());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&lrc).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    fn directory() -> std::path::PathBuf {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "musicdesk-policy-{}-{}-{seq}",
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
    pub(super) fn server(body: Vec<u8>, length: usize) -> (String, std::thread::JoinHandle<()>) {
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

    fn lx_song() -> Song {
        Song {
            provider_id: "lx",
            platform: "netease",
            source_name: "网易云",
            id: r#"{"plugin":"lx.test","id":"12345","platform":"netease"}"#.into(),
            title: "晴天".into(),
            artist: "甲 / 乙".into(),
            album: String::new(),
            duration_seconds: Some(200),
            cover_url: None,
        }
    }

    #[test]
    fn extract_lx_native_id_uses_the_payload_and_ignores_plain_or_invalid_ids() {
        let mut song = lx_song();
        assert_eq!(
            extract_lx_native_id(&song),
            Some(("netease".into(), "12345".into()))
        );
        song.provider_id = "public-tags";
        assert_eq!(extract_lx_native_id(&song), None);
        song.provider_id = "lx";
        for id in ["12345", "{", r#"{"platform":"netease","id":" "}"#] {
            song.id = id.into();
            assert_eq!(extract_lx_native_id(&song), None);
        }
    }

    #[tokio::test]
    async fn lx_cover_fallback_skips_missing_images_and_retries_after_bad_exact_image() {
        let song = lx_song();
        let bytes = include_bytes!("../tests/fixtures/cover.png").to_vec();
        let (good_url, good_server) = super::cover_fetch_tests::server(bytes.clone(), bytes.len());
        let failure = b"<html>missing image</html>".to_vec();
        let failure_len = failure.len();
        let (bad_url, bad_server) = super::cover_fetch_tests::server(failure, failure_len);
        let exact_without_cover = Song {
            provider_id: "public-tags",
            id: "12345".into(),
            cover_url: Some("  ".into()),
            ..song.clone()
        };
        let exact_with_bad_cover = Song {
            title: "平台显示标题".into(),
            cover_url: Some(bad_url.clone()),
            ..exact_without_cover.clone()
        };
        let fallback = Song {
            provider_id: "public-tags",
            platform: "qq",
            id: "qq-mid".into(),
            title: "晴天（Live）".into(),
            artist: "乙、甲".into(),
            album: "《晴天》".into(),
            cover_url: Some(good_url.clone()),
            ..song.clone()
        };
        let wrong_recording = Song {
            duration_seconds: Some(216),
            cover_url: Some("http://example.invalid/wrong.jpg".into()),
            ..fallback.clone()
        };
        let rows = vec![
            exact_without_cover,
            wrong_recording,
            fallback,
            exact_with_bad_cover,
        ];
        assert_eq!(
            select_cover_candidates(&song, rows.clone(), None),
            [bad_url, good_url]
        );
        assert_eq!(
            fetch_cover_candidates(&song, rows, None)
                .await
                .unwrap()
                .unwrap()
                .as_ref(),
            &bytes
        );
        bad_server.join().unwrap();
        good_server.join().unwrap();
    }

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
    #[tokio::test]
    async fn tag_download_enriches_extra_fields_from_installed_search_songs_plugin() {
        let provider = ChkszProvider::new(String::new()).unwrap();
        let requested = [
            MetadataField::Title,
            MetadataField::Artist,
            MetadataField::Album,
            MetadataField::Year,
            MetadataField::Genre,
        ];
        for overwrite in [false, true] {
            let (path, mut descriptor) = fixture();
            descriptor.song.album.clear();
            descriptor.song.duration_seconds = Some(200);
            library::write_selected_fields(
                &path,
                &TrackMetadata {
                    genre: "本地流派".into(),
                    ..Default::default()
                },
                &[MetadataField::Genre],
            )
            .unwrap();
            let settings = AppSettings {
                match_fields: MetadataField::ALL.map(|field| requested.contains(&field)),
                overwrite_existing_tags: overwrite,
                ..Default::default()
            };
            let plugin_song = Song {
                provider_id: "lyrico",
                id: serde_json::json!({
                    "v": 1,
                    "plugin": "fixture.search-songs",
                    "song": {"fields": {
                        "date": "2024-09-12",
                        "genre": "插件流派",
                        "composer": "未请求的作曲"
                    }}
                })
                .to_string(),
                title: "歌曲名 (Live)".into(),
                album: "插件专辑".into(),
                ..descriptor.song.clone()
            };
            let status = tag_download_with_candidate(
                &provider,
                &descriptor,
                &path,
                &settings,
                |track| async move {
                    assert_eq!(track.metadata.title, "歌曲名");
                    assert!(track.metadata.album.is_empty());
                    assert_eq!(track.duration_seconds, 200);
                    Ok(rank(&track, vec![plugin_song]).remove(0))
                },
            )
            .await
            .unwrap();
            assert_eq!(
                status,
                format!("已完成 · 已补全 {} 项标签", if overwrite { 5 } else { 4 })
            );
            let read = library::read_track(&path).unwrap().metadata;
            assert_eq!(
                read.title,
                if overwrite {
                    "歌曲名 (Live)"
                } else {
                    "歌曲名"
                }
            );
            assert_eq!(read.album, "插件专辑");
            assert_eq!(read.year, "2024");
            assert_eq!(
                read.genre,
                if overwrite {
                    "插件流派"
                } else {
                    "本地流派"
                }
            );
            assert!(MetadataField::Composer.value(&read).is_empty());
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }
    #[tokio::test]
    async fn tag_download_keeps_identity_and_reports_missing_extra_fields_offline() {
        let (path, descriptor) = fixture();
        let provider = ChkszProvider::new(String::new()).unwrap();
        let settings = AppSettings {
            match_fields: MetadataField::ALL
                .map(|field| is_identity_field(field) || field == MetadataField::Year),
            ..Default::default()
        };
        let status = tag_download_with_candidate(
            &provider,
            &descriptor,
            &path,
            &settings,
            |track| async move {
                assert_eq!(track.metadata.title, "歌曲名");
                bail!("offline")
            },
        )
        .await
        .unwrap();
        assert!(status.contains("已补全 3 项标签"), "{status}");
        assert!(status.contains("附加标签："), "{status}");
        let read = library::read_track(&path).unwrap().metadata;
        assert_eq!(read.title, "歌曲名");
        assert_eq!(read.artist, "歌手");
        assert_eq!(read.album, "专辑");
        assert!(read.year.is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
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

    #[tokio::test]
    async fn data_image_cover_url_decodes_valid_png_and_rejects_non_image() {
        use base64::Engine;
        let image = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let png = bytes.into_inner();
        let url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        let decoded = super::fetch_cover_uncached(&url).await.unwrap().unwrap();
        assert_eq!(decoded.as_slice(), png.as_slice());
        assert!(
            super::fetch_cover_uncached("data:text/plain;base64,SGVsbG8=")
                .await
                .is_err()
        );
    }
}
