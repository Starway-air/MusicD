use super::*;
use crate::{
    domain::{AudioQuality, DownloadDescriptor, Song, lx_quality, quality_rank},
    library::TrackMetadata,
    lyrics,
    settings::AppSettings,
};
pub fn is_plugin(song: &Song) -> bool {
    matches!(
        song.provider_id,
        "lyrico" | "lx" | "folium" | "native" | "http"
    )
}
fn payload(song: &Song) -> Result<Value> {
    Ok(serde_json::from_str(&song.id)?)
}
fn plugin(song: &Song) -> Result<Plugin> {
    let data = payload(song)?;
    installed(data["plugin"].as_str().unwrap_or_default()).context("来源未启用或已移除")
}
fn platform(id: &str) -> (&'static str, &'static str) {
    if id.contains("netease") {
        ("netease", "插件 · 网易云")
    } else if id.contains("qq") {
        ("qq", "插件 · QQ")
    } else if id.contains("kugou") {
        ("kugou", "插件 · 酷狗")
    } else if id.contains("apple") {
        ("apple", "插件 · Apple")
    } else if id.contains("musicbrainz") {
        ("musicbrainz", "插件 · MusicBrainz")
    } else if id.contains("soda") {
        ("soda", "插件 · 汽水")
    } else {
        ("lrcshare", "插件来源")
    }
}
mod lyrico_songs;

fn map_song(p: &Plugin, mut row: Value) -> Option<Song> {
    if p.kind == Kind::Lyrico {
        lyrico_songs::normalize(&mut row);
    }
    let title = row["title"]
        .as_str()
        .or_else(|| row["name"].as_str())
        .unwrap_or_default()
        .to_string();
    if title.is_empty() {
        return None;
    };
    let (platform, source_name) = platform(&p.id);
    Some(Song {
        provider_id: provider_id(p.kind.clone()),
        platform,
        source_name,
        id: json!({"v":1,"plugin":p.id,"song":row}).to_string(),
        title,
        artist: row["artist"].as_str().unwrap_or_default().into(),
        album: row["album"].as_str().unwrap_or_default().into(),
        cover_url: row["picUrl"]
            .as_str()
            .or_else(|| row["coverUrl"].as_str())
            .or_else(|| row["cover_url"].as_str())
            .or_else(|| row["artworkUrl"].as_str())
            .or_else(|| row["url"].as_str())
            .or_else(|| row["fields"]["cover_url"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        duration_seconds: row["duration_ms"]
            .as_f64()
            .or_else(|| row["duration"].as_f64())
            .filter(|d| *d > 0.)
            .map(|d| (d / 1000.) as u64),
    })
}

fn provider_id(kind: Kind) -> &'static str {
    match kind {
        Kind::NativeRust => "native",
        Kind::HttpAdapter => "http",
        _ => "lyrico",
    }
}
pub async fn search_tags(keyword: &str, capability: &str) -> Result<Vec<Song>> {
    search_tags_stream(keyword, capability, None).await
}
pub async fn search_tags_stream(
    keyword: &str,
    capability: &str,
    updates: Option<tokio::sync::mpsc::UnboundedSender<Vec<Song>>>,
) -> Result<Vec<Song>> {
    search_tags_for_song(keyword, capability, updates, None).await
}

pub(crate) async fn search_tags_for_song(
    keyword: &str,
    capability: &str,
    updates: Option<tokio::sync::mpsc::UnboundedSender<Vec<Song>>>,
    target: Option<&Song>,
) -> Result<Vec<Song>> {
    use futures_util::StreamExt;
    let plugins = enabled_plugins(capability).into_iter().filter(|p| {
        p.kind == Kind::Lyrico
            || (p.kind == Kind::FoliumSource && p.supports("search"))
            || matches!(p.kind, Kind::NativeRust | Kind::HttpAdapter)
    });
    let mut jobs = plugins
        .map(|p| async move {
            if p.kind == Kind::FoliumSource {
                let source_id = p.sources["localId"].as_str().unwrap_or_default().to_owned();
                let value = invoke(
                    p.clone(),
                    "searchSongs",
                    folium_request(
                        &p,
                        "search@1",
                        "searchSongs",
                        vec![json!(keyword), json!(20), json!(0)],
                    ),
                )
                .await?;
                let rows = value["items"]
                    .as_array()
                    .or_else(|| value.as_array())
                    .cloned()
                    .unwrap_or_default();
                return Ok::<_, anyhow::Error>(
                    rows.into_iter()
                        .take(50)
                        .filter_map(|row| map_folium_song(&p, &source_id, row))
                        .collect::<Vec<_>>(),
                );
            }
            if p.kind == Kind::Lyrico && capability == "getLyrics" && !p.supports("searchSongs") {
                let local = target.map(local_request).unwrap_or_else(||
                    json!({"id":"local-song","title":keyword,"artist":"","album":"","duration":0,"fields":{"title":keyword}}));
                let reply = lyric_response(&p,&local).await?;
                return Ok(lyrico_songs::choices(&p,&local,&reply));
            }
            let method = if capability == "searchCovers" {
                "searchCovers"
            } else {
                "searchSongs"
            };
            let value = invoke(
                p.clone(),
                method,
                json!({"keyword": keyword, "page": 1, "pageSize": 20, "separator": "/", "metadata": capability == "searchSongs", "config": p.config}),
            )
            .await?;
            let rows = lyrico_songs::rows(value);
            Ok::<_, anyhow::Error>(
                rows.into_iter()
                    .filter_map(|mut row| {
                        if !row.is_object() { return None; }
                        if method == "searchCovers"
                            && ["title","name","songName"].iter().all(|key|lyrico_songs::text(&row[*key]).is_none())
                            && lyrico_songs::text(&row["fields"]["title"]).is_none()
                        {
                            row["title"] = json!(keyword);
                        }
                        map_song(&p, row)
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<futures_util::stream::FuturesUnordered<_>>();
    let mut songs = Vec::new();
    while let Some(result) = jobs.next().await {
        if let Ok(rows) = result {
            if let Some(tx) = &updates {
                let _ = tx.send(rows.clone());
            }
            songs.extend(rows);
        }
    }
    Ok(songs)
}

fn folium_value_text(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        let trimmed = text.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if let Some(number) = value.as_u64() {
        return Some(number.to_string());
    }
    if let Some(number) = value.as_i64() {
        return Some(number.to_string());
    }
    if let Some(array) = value.as_array() {
        let parts = array
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item["name"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .collect::<Vec<_>>();
        if !parts.is_empty() {
            return Some(parts.join(" / "));
        }
    }
    None
}

fn apply_folium_song_metadata(result: &mut TrackMetadata, row: &Value) {
    if !row.is_object() {
        return;
    }
    if let Some(title) = folium_value_text(&row["title"]) {
        result.title = title;
    }
    if let Some(artists) =
        folium_value_text(&row["artists"]).or_else(|| folium_value_text(&row["artist"]))
    {
        result.artist = artists;
    }
    if let Some(album) =
        folium_value_text(&row["album"]["name"]).or_else(|| folium_value_text(&row["album"]))
    {
        result.album = album;
    }
    if let Some(album_artist) = folium_value_text(&row["albumArtist"])
        .or_else(|| folium_value_text(&row["album_artist"]))
        .or_else(|| folium_value_text(&row["album"]["artists"]))
        .or_else(|| folium_value_text(&row["album"]["artist"]))
    {
        result.album_artist = album_artist;
    }
    if let Some(genre) =
        folium_value_text(&row["genre"]).or_else(|| folium_value_text(&row["genres"]))
    {
        result.genre = genre;
    }
    if let Some(raw_date) = folium_value_text(&row["releaseDate"])
        .or_else(|| folium_value_text(&row["date"]))
        .or_else(|| folium_value_text(&row["album"]["releaseDate"]))
        .or_else(|| folium_value_text(&row["album"]["date"]))
    {
        let trimmed = raw_date.trim();
        if trimmed.len() >= 4 && trimmed.as_bytes()[..4].iter().all(u8::is_ascii_digit) {
            result.year = trimmed[..4].to_owned();
        }
        result
            .extra
            .insert("release_date".into(), trimmed.to_owned());
    }
    if let Some(track) =
        folium_value_text(&row["trackNumber"]).or_else(|| folium_value_text(&row["track_number"]))
    {
        result.track_number = track;
    }
    for (extra_key, candidates) in [
        ("disc_number", ["discNumber", "disc_number"].as_slice()),
        ("isrc", ["isrc", "ISRC"].as_slice()),
        ("composer", ["composer", "composers"].as_slice()),
        ("lyricist", ["lyricist", "lyricists"].as_slice()),
    ] {
        if let Some(val) = candidates
            .iter()
            .find_map(|key| folium_value_text(&row[*key]))
        {
            result.extra.insert(extra_key.into(), val);
        }
    }
    if let Some(fields) = row["fields"].as_object() {
        for field in crate::library::MetadataField::ALL {
            if let Some(key) = field.extra_key()
                && let Some(val) = fields.get(key).and_then(folium_value_text)
            {
                result.extra.insert(key.into(), val);
            }
        }
    }
}

pub fn metadata(song: &Song) -> Result<TrackMetadata> {
    let d = payload(song)?;
    let r = &d["song"];
    if matches!(song.provider_id, "native" | "http") {
        let mut result = TrackMetadata {
            title: r["title"].as_str().unwrap_or(&song.title).to_owned(),
            artist: r["artist"].as_str().unwrap_or(&song.artist).to_owned(),
            album: r["album"].as_str().unwrap_or(&song.album).to_owned(),
            ..Default::default()
        };
        for (target, candidates) in [
            ("album_artist", &["album_artist", "albumArtist"][..]),
            ("genre", &["genre"][..]),
            ("date", &["date", "year", "release_date"][..]),
            ("track_number", &["track_number", "trackNumber"][..]),
        ] {
            if let Some(value) = candidates
                .iter()
                .find_map(|key| r[*key].as_str().filter(|value| !value.is_empty()))
            {
                match target {
                    "album_artist" => result.album_artist = value.to_owned(),
                    "genre" => result.genre = value.to_owned(),
                    "date" => result.year = value.to_owned(),
                    "track_number" => result.track_number = value.to_owned(),
                    _ => {}
                }
            }
        }
        if let Some(fields) = r["fields"].as_object() {
            for field in crate::library::MetadataField::ALL {
                if let Some(key) = field.extra_key()
                    && let Some(value) = fields.get(key).and_then(Value::as_str)
                    && !value.is_empty()
                {
                    result.extra.insert(key.to_owned(), value.to_owned());
                }
            }
        }
        return Ok(result);
    }
    if song.provider_id == "folium" {
        let mut result = TrackMetadata {
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            ..Default::default()
        };
        apply_folium_song_metadata(&mut result, r);
        return Ok(result);
    }
    let get = |key: &str| {
        lyrico_songs::text(&r["fields"][key])
            .or_else(|| lyrico_songs::text(&r[key]))
            .unwrap_or_default()
    };
    let mut result = TrackMetadata {
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: song.album.clone(),
        album_artist: get("album_artist"),
        genre: get("genre"),
        year: get("date"),
        track_number: get("track_number"),
        ..Default::default()
    };
    if result.year.is_empty() {
        result.year = get("release_date");
    }
    let release_date = result.year.trim().to_owned();
    let raw_year = release_date.as_str();
    result.year = if raw_year.len() >= 4 && raw_year.as_bytes()[..4].iter().all(u8::is_ascii_digit)
    {
        raw_year[..4].to_string()
    } else {
        String::new()
    };
    if result.track_number.is_empty() {
        result.track_number = r["trackNumber"].as_str().unwrap_or_default().into()
    };
    for field in crate::library::MetadataField::ALL {
        if let Some(key) = field.extra_key() {
            let v = if key == "release_date" {
                release_date.clone()
            } else {
                get(key)
            };
            if !v.is_empty() {
                result.extra.insert(key.into(), v);
            }
        }
    }
    Ok(result)
}

pub async fn folium_metadata(song: &Song) -> Result<TrackMetadata> {
    let mut result = metadata(song)?;
    let data = payload(song)?;
    let Ok(plugin) = plugin(song) else {
        return Ok(result);
    };
    if !plugin.enabled || plugin.kind != Kind::FoliumSource || !plugin.supports("songs") {
        return Ok(result);
    }
    let Some(song_id) = folium_value_text(&data["song"]["id"]) else {
        return Ok(result);
    };
    if let Ok(detail) = invoke(
        plugin.clone(),
        "getSong",
        folium_request(&plugin, "songs@1", "getSong", vec![json!(song_id)]),
    )
    .await
    {
        let detail_row = if detail["song"].is_object() {
            &detail["song"]
        } else {
            &detail
        };
        apply_folium_song_metadata(&mut result, detail_row);
    }
    Ok(result)
}
fn local_request(song: &Song) -> Value {
    json!({"id":"local-song","title":song.title,"artist":song.artist,"album":song.album,
           "duration":song.duration_seconds.unwrap_or_default().saturating_mul(1000),
           "fields":{"title":song.title,"artist":song.artist,"album":song.album}})
}

fn own_song(song: &Song, target_plugin: &str) -> Option<Value> {
    payload(song)
        .ok()
        .filter(|data| {
            matches!(song.provider_id, "lyrico" | "native" | "http")
                && data["plugin"] == target_plugin
                && data["song"].is_object()
        })
        .map(|mut data| data["song"].take())
}

fn request_song(song: &Song, target_plugin: &str) -> Value {
    own_song(song, target_plugin).unwrap_or_else(|| local_request(song))
}
pub async fn selected_lyrics(song: &Song, settings: &AppSettings) -> Result<String> {
    let p = plugin(song)?;
    if !p.supports("getLyrics") {
        bail!("此来源未启用歌词能力")
    };
    if p.kind == Kind::FoliumSource {
        return folium_lyrics(p, song, settings).await;
    }
    let request = request_song(song, &p.id);
    if p.kind == Kind::Lyrico
        && let Some(id) = payload(song)?["lyricSelection"].as_str()
    {
        let reply = lyric_response(&p, &request).await?;
        return lyrico_songs::selected(&reply, id, settings);
    }
    lyric_call(p, request, settings).await
}

fn folium_lyric_text(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        let entry = &value[*key];
        if let Some(text) = entry.as_str().filter(|s| !s.trim().is_empty()) {
            return Some(text.to_owned());
        }
        if let Some(text) = entry["text"].as_str().filter(|s| !s.trim().is_empty()) {
            return Some(text.to_owned());
        }
    }
    None
}

fn decode_folium_lyrics(response: &Value, settings: &AppSettings) -> Option<String> {
    let word = folium_lyric_text(response, &["wordByWord", "word_by_word", "verbatim"]);
    let main = folium_lyric_text(response, &["main", "original", "lrc"]);
    let primary = if settings.lyric_prefer_word {
        word.or(main)
    } else {
        main.or(word)
    };
    let Some(primary) = primary else {
        return decode_lyrics(response, settings);
    };
    let translated = settings
        .lyric_translation
        .then(|| folium_lyric_text(response, &["translated", "translation", "tlyric"]))
        .flatten();
    let romanized = settings
        .lyric_romanization
        .then(|| folium_lyric_text(response, &["romanized", "romanization", "romalrc"]))
        .flatten();
    let mut doc = lyrics::Document::parse(&primary);
    if doc.lines.is_empty() {
        return Some(lyrics::clean_import(&primary));
    }
    if !settings.lyric_translation {
        for line in &mut doc.lines {
            line.translation.clear();
        }
    }
    if !settings.lyric_romanization {
        for line in &mut doc.lines {
            line.romanization.clear();
        }
    }
    let mut merged_aux = false;
    if let Some(trans_raw) = translated {
        let trans_doc = lyrics::Document::parse(&trans_raw);
        for line in &mut doc.lines {
            let Some(ts) = line.time_ms else { continue };
            if let Some(matched) = trans_doc.lines.iter().find(|cand| {
                cand.time_ms.is_some_and(|t| t.abs_diff(ts) < 120) && !cand.text.trim().is_empty()
            }) {
                line.translation = matched.text.clone();
                merged_aux = true;
            }
        }
    }
    if let Some(roma_raw) = romanized {
        let roma_doc = lyrics::Document::parse(&roma_raw);
        for line in &mut doc.lines {
            let Some(ts) = line.time_ms else { continue };
            if let Some(matched) = roma_doc.lines.iter().find(|cand| {
                cand.time_ms.is_some_and(|t| t.abs_diff(ts) < 120) && !cand.text.trim().is_empty()
            }) {
                line.romanization = matched.text.clone();
                merged_aux = true;
            }
        }
    }
    if !merged_aux && settings.lyric_translation && settings.lyric_romanization {
        return Some(lyrics::clean_import(&primary));
    }
    let rendered = if merged_aux || doc.original_ttml.is_some() {
        doc.render(lyrics::Output::Ttml)
    } else if doc.word_sync && settings.lyric_prefer_word {
        doc.render(lyrics::Output::Enhanced)
    } else {
        doc.render_lines()
    };
    Some(lyrics::clean_import(&rendered))
}

async fn folium_lyrics(p: Plugin, song: &Song, settings: &AppSettings) -> Result<String> {
    let target_row = if song.provider_id == "folium"
        && let Ok(data) = payload(song)
        && data["plugin"].as_str() == Some(p.id.as_str())
        && data["song"].is_object()
    {
        data["song"].clone()
    } else {
        if !p.supports("search") {
            bail!("Folium 音源未启用搜索能力，无法跨源匹配歌词");
        }
        let query = if song.artist.trim().is_empty() {
            song.title.trim().to_owned()
        } else {
            format!("{} {}", song.title.trim(), song.artist.trim())
        };
        let result = invoke(
            p.clone(),
            "searchSongs",
            folium_request(
                &p,
                "search@1",
                "searchSongs",
                vec![json!(query), json!(5), json!(0)],
            ),
        )
        .await?;
        let rows = result["items"]
            .as_array()
            .or_else(|| result.as_array())
            .cloned()
            .unwrap_or_default();
        let source_id = p.sources["localId"].as_str().unwrap_or_default();
        rows.into_iter()
            .filter_map(|row| {
                let mapped = map_folium_song(&p, source_id, row.clone())?;
                let score = crate::matching::song_match_score(song, &mapped)?;
                Some((score, row))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|(score, _)| *score >= 0.45)
            .map(|(_, row)| row)
            .context("Folium 音源未找到匹配歌词的歌曲")?
    };
    let response = invoke(
        p.clone(),
        "getLyrics",
        folium_request(&p, "lyrics@1", "getLyrics", vec![target_row]),
    )
    .await?;
    decode_folium_lyrics(&response, settings).context("Folium 音源没有返回可识别歌词")
}
fn candidates(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
}

// Cache the response, not the rendered text. Two lyric candidates may share all
// tags but have different timing. The selected candidate is decoded using the
// user's current translation, romanization and format settings.
async fn lyric_response(p: &Plugin, song: &Value) -> Result<std::sync::Arc<Value>> {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    type Cache = std::collections::HashMap<String, (std::time::Instant, Arc<Value>)>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Cache>> = std::sync::OnceLock::new();
    let config = {
        let (id, defaults) = (p.id.clone(), p.config.clone());
        tokio::task::spawn_blocking(move || merged_config(&id, &defaults)).await?
    };
    // Same-version replacements can land in the same second. Include the code and
    // subscription so a cached candidate never crosses package boundaries.
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(&(
        &p.id,
        &p.package_id,
        &p.subscription,
        &p.version,
        p.updated_at,
        song,
        &config,
    ))?);
    digest.update(p.script.as_bytes());
    let key = hex::encode(digest.finalize());
    let cache = CACHE.get_or_init(Default::default);
    if let Some(value) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .filter(|(time, _)| time.elapsed() < std::time::Duration::from_secs(180))
        .map(|(_, value)| value.clone())
    {
        return Ok(value);
    }
    let value = Arc::new(invoke_with_explicit_config(
        p.clone(), "getLyrics",
        json!({"song":song,"page":1,"pageSize":if p.kind==Kind::Lyrico {20} else {5},"config":config}),
    ).await?);
    if !value.is_null()
        && !candidates(&value).is_empty()
        && serde_json::to_vec(value.as_ref())?.len() <= 1024 * 1024
    {
        let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 8
            && let Some(old) = cache
                .iter()
                .min_by_key(|(_, (t, _))| *t)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&old);
        }
        cache.insert(key, (std::time::Instant::now(), value.clone()));
    }
    Ok(value)
}

async fn lyric_call(p: Plugin, song: Value, settings: &AppSettings) -> Result<String> {
    let reply = lyric_response(&p, &song).await?;
    let candidates = candidates(&reply);
    let mut parsed = candidates
        .iter()
        .filter(|c| {
            let title = c["tags"]["ti"].as_str().unwrap_or_default();
            let artist = c["tags"]["ar"].as_str().unwrap_or_default();
            (title.is_empty()
                || song["title"]
                    .as_str()
                    .is_none_or(|s| crate::matching::similarity(title, s) >= 0.8))
                && (artist.is_empty()
                    || song["artist"].as_str().is_none_or(|s| {
                        s.is_empty() || crate::matching::similarity(artist, s) >= 0.6
                    }))
        })
        .filter_map(|c| {
            if matches!(p.kind, Kind::NativeRust | Kind::HttpAdapter) {
                let mut normalized = c.clone();
                if normalized["main"].is_null() {
                    normalized["main"] = normalized["lyric"].clone();
                }
                if normalized["translated"].is_null() {
                    normalized["translated"] = normalized["translation"].clone();
                }
                if normalized["romanized"].is_null() {
                    normalized["romanized"] = normalized["romanization"].clone();
                }
                decode_folium_lyrics(&normalized, settings)
            } else {
                decode_lyrics(c, settings)
            }
        })
        .collect::<Vec<_>>();
    parsed.sort_by_key(|t| lyrics::Document::parse(t).word_sync != settings.lyric_prefer_word);
    parsed.into_iter().next().context("插件未找到歌词")
}
pub async fn best_lyrics_ranked(song: &Song, settings: &AppSettings) -> Result<(String, usize)> {
    let plugins = enabled_plugins("getLyrics")
        .into_iter()
        .filter(|p| {
            matches!(
                p.kind,
                Kind::Lyrico | Kind::FoliumSource | Kind::NativeRust | Kind::HttpAdapter
            )
        })
        .collect::<Vec<_>>();
    let mut plugins = plugins;
    plugins
        .sort_by_key(|p| super::source_rank("getLyrics", &settings.lyric_sources.order(), &p.id));
    let mut best = None;
    for (text, rank) in futures_util::future::join_all(plugins.into_iter().map(|p| async move {
        let rank = super::source_rank("getLyrics", &settings.lyric_sources.order(), &p.id);
        if p.kind == Kind::FoliumSource {
            folium_lyrics(p, song, settings)
                .await
                .map(|text| (text, rank))
        } else {
            let request = if p.kind == Kind::Lyrico && p.supports("searchSongs") {
                if let Some(own) = own_song(song, &p.id) {
                    own
                } else {
                    let keyword = crate::matching::song_search_query(song);
                    let hits = invoke(
                        p.clone(),
                        "searchSongs",
                        json!({"keyword":keyword,"page":1,
                        "pageSize":20,"separator":"/","metadata":false,"config":p.config}),
                    )
                    .await?;
                    lyrico_songs::best_match(&p, song, hits)?
                }
            } else {
                request_song(song, &p.id)
            };
            lyric_call(p, request, settings)
                .await
                .map(|text| (text, rank))
        }
    }))
    .await
    .into_iter()
    .flatten()
    {
        let preferred = lyrics::Document::parse(&text).word_sync == settings.lyric_prefer_word;
        if best.is_none()
            || preferred
                && best.as_ref().is_some_and(|(t, _): &(String, usize)| {
                    lyrics::Document::parse(t).word_sync != settings.lyric_prefer_word
                })
        {
            best = Some((text, rank))
        }
    }
    best.context("已启用插件没有匹配歌词")
}
mod lyrico_lyrics;

pub(crate) fn decode_lyrics(value: &Value, settings: &AppSettings) -> Option<String> {
    if let Some(candidates) = value.as_array() {
        return candidates
            .iter()
            .filter(|candidate| candidate.is_object())
            .find_map(|candidate| decode_lyrics(candidate, settings));
    }
    let clean = |text: &str| {
        let text = lyrics::clean_import(text);
        (!text.trim().is_empty()).then_some(text)
    };
    if let Some(t) = value.as_str() {
        return clean(t);
    }
    for key in ["lyric", "lyrics", "lrc"] {
        if let Some(text) = value[key].as_str().and_then(clean) {
            return Some(text);
        }
    }
    // A native TTML document owns its markup, including unmodelled tracks and metadata.
    for key in ["rawTtml", "raw_ttml"] {
        if let Some(text) = value[key].as_str().and_then(clean)
            && lyrics::parse_ttml(&text)
                .is_ok_and(|doc| doc.lines.iter().any(|line| !line.text.trim().is_empty()))
        {
            return Some(text);
        }
    }
    for key in [
        "rawMultiPersonEnhancedLrc",
        "raw_multi_person_enhanced_lrc",
        "rawEnhancedLrc",
        "raw_enhanced_lrc",
        "rawVerbatimLrc",
        "raw_verbatim_lrc",
        "rawPlainLrc",
        "raw_plain_lrc",
        "plainLrc",
        "plain_lrc",
        "originalLrc",
        "original_lrc",
        "original",
    ] {
        if let Some(t) = value[key].as_str().filter(|t| !t.is_empty()) {
            let mut doc = lyrics::Document::parse(t);
            if !doc.lines.iter().any(|line| !line.text.trim().is_empty()) {
                continue;
            }
            if !settings.lyric_translation {
                for l in &mut doc.lines {
                    l.translation.clear()
                }
            }
            if !settings.lyric_romanization {
                for l in &mut doc.lines {
                    l.romanization.clear()
                }
            }
            return Some(
                if settings.lyric_translation && settings.lyric_romanization {
                    lyrics::clean_import(t)
                } else if doc.original_ttml.is_some() {
                    doc.render(lyrics::Output::Ttml)
                } else if doc.word_sync && settings.lyric_prefer_word {
                    doc.render(lyrics::Output::Enhanced)
                } else {
                    doc.render_lines()
                },
            );
        }
    }
    lyrico_lyrics::structured(value, settings)
}
pub(crate) fn lx_code_for_platform(platform: &str) -> Option<&'static str> {
    LX_PLATFORMS
        .iter()
        .find_map(|(name, code, _, _)| name.eq_ignore_ascii_case(platform).then_some(*code))
}

pub(crate) fn song_lx_code(song: &Song) -> Option<String> {
    if let Ok(data) = payload(song)
        && let Some(code) = data["sourceCode"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(code.to_ascii_lowercase());
    }
    lx_code_for_platform(song.platform).map(str::to_owned)
}

pub async fn search_downloads(keyword: &str, _enabled: [bool; 3]) -> Result<Vec<Song>> {
    search_downloads_for_platform(keyword, None).await
}

pub(crate) async fn search_downloads_for_platform(
    keyword: &str,
    only_platform: Option<&str>,
) -> Result<Vec<Song>> {
    let _span = crate::profile::span("plugin", "search_downloads");
    let folium_plugins = catalog()
        .plugins
        .into_iter()
        .filter(|plugin| {
            plugin.kind == Kind::FoliumSource
                && plugin.supports("search")
                && plugin.supports("musicUrl")
        })
        .collect::<Vec<_>>();
    let adapter_plugins = catalog()
        .plugins
        .into_iter()
        .filter(|plugin| {
            matches!(plugin.kind, Kind::NativeRust | Kind::HttpAdapter)
                && plugin.supports("searchSongs")
                && plugin.supports("musicUrl")
                && only_platform.is_none_or(|selected| {
                    selected.eq_ignore_ascii_case(&plugin.id)
                        || selected.eq_ignore_ascii_case("native")
                            && plugin.kind == Kind::NativeRust
                        || selected.eq_ignore_ascii_case("http") && plugin.kind == Kind::HttpAdapter
                })
        })
        .collect::<Vec<_>>();
    let mut adapter_results = Vec::new();
    let mut adapter_failures = Vec::new();
    for result in futures_util::future::join_all(
        adapter_plugins
            .iter()
            .cloned()
            .map(|plugin| search_adapter(plugin, keyword)),
    )
    .await
    {
        match result {
            Ok(songs) => adapter_results.extend(songs),
            Err(error) => adapter_failures.push(error),
        }
    }
    let folium_platform_match = only_platform.is_some_and(|selected| {
        selected.eq_ignore_ascii_case("folium")
            || folium_plugins
                .iter()
                .any(|plugin| selected.eq_ignore_ascii_case(&plugin.id))
    });
    let adapter_platform_match = only_platform.is_some_and(|selected| {
        adapter_plugins.iter().any(|plugin| {
            selected.eq_ignore_ascii_case(&plugin.id)
                || selected.eq_ignore_ascii_case("native") && plugin.kind == Kind::NativeRust
                || selected.eq_ignore_ascii_case("http") && plugin.kind == Kind::HttpAdapter
        })
    });
    let mut folium_jobs = Vec::new();
    for plugin in folium_plugins {
        if only_platform.is_some_and(|selected| {
            !selected.eq_ignore_ascii_case(&plugin.id) && !selected.eq_ignore_ascii_case("folium")
        }) {
            continue;
        }
        folium_jobs.push(search_folium(plugin, keyword));
    }
    let mut folium_results = Vec::new();
    let mut folium_failures = Vec::new();
    for result in futures_util::future::join_all(folium_jobs).await {
        match result {
            Ok(songs) => folium_results.extend(songs),
            Err(error) => folium_failures.push(error),
        }
    }
    let mut plugins = catalog()
        .plugins
        .into_iter()
        .filter(|p| p.kind == Kind::Lx && p.supports("musicUrl"))
        .collect::<Vec<_>>();
    for p in &mut plugins {
        if (!p.sources.is_object() || p.last_error.is_some())
            && let Ok(value) = invoke(p.clone(), "inspect", json!({"config":null})).await
            && value["sources"].is_object()
        {
            p.sources = value["sources"].clone();
            p.last_error = None;
            let refreshed = p.clone();
            let _ = change(|c| {
                if let Some(p) = c
                    .plugins
                    .iter_mut()
                    .find(|p| p.id == refreshed.id && p.script == refreshed.script)
                {
                    p.sources = refreshed.sources;
                    p.last_error = None
                }
            });
        }
    }
    if let Some(selected) = only_platform {
        let standard_match = lx_code_for_platform(selected).is_some()
            || LX_PLATFORMS
                .iter()
                .any(|(_, code, _, _)| code.eq_ignore_ascii_case(selected));
        let custom_match = plugins.iter().any(|plugin| {
            plugin.declared_sub_sources().iter().any(|sub| {
                selected.eq_ignore_ascii_case(&sub.platform)
                    || selected.eq_ignore_ascii_case(&sub.code)
            })
        });
        if !standard_match && !custom_match && !folium_platform_match && !adapter_platform_match {
            bail!("不支持的音乐平台");
        }
    }
    let mut out = folium_results;
    out.extend(adapter_results);
    let mut failures = Vec::new();
    let mut jobs = Vec::new();
    let mut ran_catalog = false;
    for (platform, code, catalog_index, label) in LX_PLATFORMS {
        if only_platform.is_some_and(|selected| {
            !selected.eq_ignore_ascii_case(platform) && !selected.eq_ignore_ascii_case(code)
        }) {
            continue;
        }
        let mut catalog_plugins = Vec::new();
        for plugin in &plugins {
            if !plugin.sub_source_enabled(code) {
                continue;
            }
            let Some((raw_key, _)) = plugin.music_source_entry(code) else {
                continue;
            };
            if has_lx_action(plugin, raw_key, "search")
                && !plugin
                    .disabled_capabilities
                    .iter()
                    .any(|capability| capability == "search")
            {
                jobs.push(search_lx(plugin.clone(), platform, raw_key, label, keyword));
            } else {
                catalog_plugins.push(plugin);
            }
        }
        if !catalog_plugins.is_empty() {
            ran_catalog = true;
            let results = if let Some(index) = catalog_index {
                crate::tag_sources::search(index, keyword).await
            } else {
                search_migu(keyword).await
            };
            match results {
                Ok(songs) => {
                    for plugin in catalog_plugins {
                        for song in &songs {
                            let mut song = song.clone();
                            song.provider_id = "lx";
                            song.id = json!({
                                "plugin": plugin.id,
                                "id": song.id,
                                "platform": platform,
                                "sourceCode": code,
                            })
                            .to_string();
                            out.push(song);
                        }
                    }
                }
                Err(error) => failures.push(format!("{label}：{}", super::diagnostic(&error))),
            }
        }
    }
    for plugin in &plugins {
        for sub in plugin.declared_sub_sources() {
            if matches!(sub.code.as_str(), "wy" | "tx" | "kg" | "kw" | "mg") {
                continue;
            }
            if only_platform.is_some_and(|sel| {
                !sel.eq_ignore_ascii_case(&sub.platform) && !sel.eq_ignore_ascii_case(&sub.code)
            }) {
                continue;
            }
            if sub.enabled
                && sub.supports_search
                && let Some((raw_key, _)) = plugin.music_source_entry(&sub.code)
            {
                jobs.push(search_lx(
                    plugin.clone(),
                    "custom",
                    raw_key,
                    "插件音源",
                    keyword,
                ));
            }
        }
    }
    if !plugins.is_empty()
        && jobs.is_empty()
        && !ran_catalog
        && out.is_empty()
        && failures.is_empty()
        && only_platform.is_none()
        && !plugins.iter().any(Plugin::has_active_music_source)
    {
        bail!("已启用的音源插件未开启任何子音源，请在「设置 → 音乐来源」中开启");
    }
    for result in futures_util::future::join_all(jobs).await {
        match result {
            Ok(songs) => out.extend(songs),
            Err(message) => failures.push(message),
        }
    }
    out.retain(|song| !song.id.trim().is_empty() && !song.title.trim().is_empty());
    if out.is_empty() && !failures.is_empty() {
        bail!("{}", failures.join("；"));
    }
    if out.is_empty() && !folium_failures.is_empty() {
        bail!("{}", folium_failures.join("；"));
    }
    if out.is_empty() && !adapter_failures.is_empty() {
        bail!("{}", adapter_failures.join("；"));
    }
    Ok(out)
}

async fn search_adapter(plugin: Plugin, keyword: &str) -> std::result::Result<Vec<Song>, String> {
    let value = invoke(
        plugin.clone(),
        "searchSongs",
        json!({"keyword":keyword,"page":1,"pageSize":30,"config":config_for(&plugin)}),
    )
    .await
    .map_err(|error| format!("{}：{}", plugin.display_name(), super::diagnostic(&error)))?;
    let rows = value
        .as_array()
        .or_else(|| {
            ["items", "results", "songs", "data"]
                .into_iter()
                .find_map(|key| value[key].as_array())
        })
        .cloned()
        .unwrap_or_else(|| vec![value]);
    Ok(rows
        .into_iter()
        .filter_map(|row| map_song(&plugin, row))
        .collect())
}

async fn search_folium(plugin: Plugin, keyword: &str) -> std::result::Result<Vec<Song>, String> {
    let source_id = plugin.sources["localId"].as_str().unwrap_or_default();
    let result = invoke(
        plugin.clone(),
        "searchSongs",
        folium_request(
            &plugin,
            "search@1",
            "searchSongs",
            vec![json!(keyword), json!(30), json!(0)],
        ),
    )
    .await
    .map_err(|error| format!("{}：{}", plugin.display_name(), super::diagnostic(&error)))?;
    let rows = result["items"]
        .as_array()
        .or_else(|| result.as_array())
        .context("Folium 音源没有返回歌曲列表")
        .map_err(|error| error.to_string())?;
    Ok(rows
        .iter()
        .take(100)
        .filter_map(|row| map_folium_song(&plugin, source_id, row.clone()))
        .collect())
}

fn map_folium_song(plugin: &Plugin, source_id: &str, row: Value) -> Option<Song> {
    let title = row["title"].as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    let artists = row["artists"]
        .as_array()?
        .iter()
        .filter_map(|artist| artist["name"].as_str())
        .collect::<Vec<_>>()
        .join(" / ");
    let duration_ms = row["durationMs"].as_u64();
    let cover_url = row["album"]["coverUrl"]
        .as_str()
        .or_else(|| row["coverUrl"].as_str())
        .or_else(|| row["picUrl"].as_str())
        .or_else(|| row["artworkUrl"].as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    Some(Song {
        provider_id: "folium",
        platform: "custom",
        source_name: "Folium 音源",
        id: json!({"plugin":plugin.id,"sourceId":source_id,"song":row}).to_string(),
        title: title.to_owned(),
        artist: artists,
        album: row["album"]["name"].as_str().unwrap_or_default().to_owned(),
        duration_seconds: duration_ms.map(|value| value / 1000),
        cover_url,
    })
}

fn folium_request(plugin: &Plugin, capability: &str, method: &str, args: Vec<Value>) -> Value {
    json!({
        "sourceId": plugin.sources["localId"],
        "capability": capability,
        "method": method,
        "args": args,
        "config": config_for(plugin),
    })
}

const LX_PLATFORMS: [(&str, &str, Option<usize>, &str); 5] = [
    ("netease", "wy", Some(0), "网易云音乐"),
    ("qq", "tx", Some(1), "QQ 音乐"),
    ("kugou", "kg", Some(2), "酷狗音乐"),
    ("kuwo", "kw", Some(5), "酷我音乐"),
    ("migu", "mg", None, "咪咕音乐"),
];

fn has_lx_action(plugin: &Plugin, code: &str, action: &str) -> bool {
    plugin
        .source_entry(code)
        .is_some_and(|(_, source)| source_obj_has_action(source, action))
}

pub(super) async fn search_lx(
    plugin: Plugin,
    platform: &'static str,
    code: &str,
    source_name: &'static str,
    keyword: &str,
) -> std::result::Result<Vec<Song>, String> {
    let entry = plugin.music_source_entry(code);
    let raw_key = entry.map_or(code, |(key, _)| key);
    let code = code.trim().to_ascii_lowercase();
    let custom_label =
        (platform == "custom").then(|| sub_source_label(&code, entry.map(|(_, source)| source)));
    let name = plugin.display_name().to_owned();
    let id = plugin.id.clone();
    let display_label = custom_label.as_deref().unwrap_or(source_name);
    let argument = json!({"source": raw_key, "action": "search", "info": {"keyword": keyword, "query": keyword, "page": 1, "limit": 30}, "config": null});
    let rows = invoke(plugin, "search", argument)
        .await
        .map_err(|error| format!("{name} · {display_label}：{error}"))?;
    let Some(rows) = rows
        .as_array()
        .or_else(|| rows["list"].as_array())
        .or_else(|| rows["songs"].as_array())
        .or_else(|| rows["data"].as_array())
    else {
        return Err(format!("{name} · {display_label}：插件未返回歌曲列表"));
    };
    Ok(rows
        .iter()
        .take(100)
        .filter_map(|row| {
            map_lx_result(
                row,
                &id,
                platform,
                &code,
                source_name,
                custom_label.as_deref(),
            )
        })
        .collect())
}

fn text_field(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| match &value[*key] {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

fn map_lx_result(
    row: &Value,
    plugin: &str,
    platform: &'static str,
    code: &str,
    label: &'static str,
    custom_label: Option<&str>,
) -> Option<Song> {
    let id = text_field(
        row,
        &["id", "songmid", "songMid", "songId", "hash", "copyrightId"],
    )?;
    let mut payload = json!({
        "plugin": plugin,
        "id": id,
        "platform": platform,
        "sourceCode": code,
        "musicInfo": row,
    });
    if let Some(custom_label) = custom_label.map(str::trim).filter(|s| !s.is_empty()) {
        payload["sourceLabel"] = json!(custom_label);
    }
    Some(Song {
        provider_id: "lx",
        platform,
        source_name: label,
        id: payload.to_string(),
        title: text_field(row, &["title", "name", "songName"])?,
        artist: text_field(row, &["artist", "singer", "artistName"]).unwrap_or_default(),
        album: text_field(row, &["album", "albumName"]).unwrap_or_default(),
        duration_seconds: row["durationSeconds"]
            .as_u64()
            .or_else(|| row["duration"].as_u64())
            .or_else(|| {
                row["interval"].as_str().and_then(|text| {
                    let (minutes, seconds) = text.split_once(':')?;
                    Some(
                        minutes
                            .parse::<u64>()
                            .ok()?
                            .saturating_mul(60)
                            .saturating_add(seconds.parse().ok()?),
                    )
                })
            }),
        cover_url: text_field(row, &["coverUrl", "cover_url", "cover", "img", "albumPic"]),
    })
}

async fn search_migu(keyword: &str) -> Result<Vec<Song>> {
    let json: Value = crate::http::client()
        .get("https://m.music.migu.cn/migu/remoting/scr_search_tag")
        .header("Referer", "https://m.music.migu.cn/")
        .query(&[
            ("keyword", keyword),
            ("type", "2"),
            ("pgc", "1"),
            ("rows", "30"),
        ])
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let rows = json["musics"]
        .as_array()
        .context("咪咕目录没有返回歌曲列表")?;
    Ok(rows
        .iter()
        .take(30)
        .filter_map(|row| {
            let mut song = map_lx_result(row, "", "migu", "mg", "咪咕音乐", None)?;
            song.id = text_field(row, &["copyrightId", "id", "songId"])?;
            Some(song)
        })
        .collect())
}

pub fn supported_qualities(song: &Song) -> Vec<AudioQuality> {
    if song.provider_id == "folium" {
        let levels = payload(song)
            .ok()
            .and_then(|data| data["plugin"].as_str().map(str::to_owned))
            .and_then(|id| {
                super::catalog()
                    .plugins
                    .into_iter()
                    .find(|plugin| plugin.id == id)
            })
            .and_then(|plugin| plugin.sources["audioQualityLevels"].as_array().cloned())
            .unwrap_or_else(|| vec![json!("standard")]);
        return levels
            .iter()
            .filter_map(Value::as_str)
            .map(lx_quality)
            .collect();
    }
    if matches!(song.provider_id, "native" | "http") {
        return payload(song)
            .ok()
            .and_then(|data| {
                data["song"]["qualities"]
                    .as_array()
                    .or_else(|| data["song"]["qualitys"].as_array())
                    .cloned()
            })
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .map(lx_quality)
            .collect();
    }
    if song.provider_id != "lx" {
        return crate::domain::qualities_for(song.platform).to_vec();
    }
    let Ok(data) = payload(song) else {
        return Vec::new();
    };
    let Some(code) = song_lx_code(song) else {
        return Vec::new();
    };
    super::store()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .plugins
        .iter()
        .find(|plugin| plugin.id == data["plugin"] && plugin.sub_source_enabled(&code))
        .and_then(|plugin| {
            plugin
                .music_source_entry(&code)
                .map(|(_, source)| declared_qualities(source))
        })
        .unwrap_or_default()
}

fn declared_qualities(source: &Value) -> Vec<AudioQuality> {
    source_obj_qualities(source)
        .iter()
        .map(|id| lx_quality(id))
        .collect()
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total) = header.trim().rsplit_once('/')?;
    if total == "*" {
        return None;
    }
    total.trim().parse::<u64>().ok().filter(|&n| n > 0)
}

fn is_non_audio_content_type(content_type: &str) -> bool {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        mime.as_str(),
        "text/html"
            | "application/xhtml+xml"
            | "application/json"
            | "text/json"
            | "application/xml"
            | "text/xml"
            | "text/plain"
            | "application/javascript"
            | "text/javascript"
    )
}

fn looks_like_error_payload(bytes: &[u8]) -> bool {
    let trimmed = bytes
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(32)
        .collect::<Vec<_>>();
    if trimmed.is_empty() {
        return true;
    }
    let lower: Vec<u8> = trimmed.iter().map(|b| b.to_ascii_lowercase()).collect();
    lower.starts_with(b"<!doctype")
        || lower.starts_with(b"<html")
        || lower.starts_with(b"<?xml")
        || lower.starts_with(b"<head")
        || lower.starts_with(b"<body")
        || lower.starts_with(b"{\"")
        || lower.starts_with(b"{\"code")
        || lower.starts_with(b"{\"msg")
        || lower.starts_with(b"{\"err")
        || lower.starts_with(b"{\"status")
}

/// Lightweight real-availability check for plugin-returned audio URLs.
/// Rejects HTTP 4xx/5xx and fake HTML/JSON/XML error responses up front, and
/// extracts total file size from `Content-Range` or `Content-Length` when present.
pub async fn probe_audio_url(url: &str) -> Result<Option<u64>> {
    let client = crate::http::client();
    let parsed = reqwest::Url::parse(url).context("音频链接无效")?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(crate::provider::QualityUnavailable("音频链接协议无效".into()).into());
    }
    let mut used_head = false;
    let mut response = client
        .get(parsed.clone())
        .header(reqwest::header::RANGE, "bytes=0-15")
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    if matches!(
        response.status(),
        reqwest::StatusCode::METHOD_NOT_ALLOWED | reqwest::StatusCode::NOT_IMPLEMENTED
    ) {
        used_head = true;
        response = client
            .head(parsed)
            .timeout(std::time::Duration::from_secs(6))
            .send()
            .await
            .map_err(reqwest::Error::without_url)?;
    }
    let status = response.status();
    if !status.is_success() {
        return Err(crate::provider::QualityUnavailable(format!(
            "音频链接不可用（HTTP {}）",
            status.as_u16()
        ))
        .into());
    }
    if let Some(ct) = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        && is_non_audio_content_type(ct)
    {
        return Err(
            crate::provider::QualityUnavailable("音频链接返回了错误页面而非音频流".into()).into(),
        );
    }
    let range_total = response
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total);
    let content_length = response.content_length().filter(|&n| n > 0);
    let size_bytes = range_total.or_else(|| {
        if status == reqwest::StatusCode::OK {
            content_length
        } else {
            None
        }
    });
    if !used_head {
        use futures_util::StreamExt;
        let mut stream = response.bytes_stream();
        let mut sample = Vec::with_capacity(64);
        while sample.len() < 32 {
            match stream.next().await {
                Some(Ok(chunk)) => {
                    let take = (64 - sample.len()).min(chunk.len());
                    sample.extend_from_slice(&chunk[..take]);
                    if sample.len() >= 16 {
                        break;
                    }
                }
                Some(Err(err)) => return Err(err.without_url().into()),
                None => break,
            }
        }
        if looks_like_error_payload(&sample) {
            return Err(crate::provider::QualityUnavailable(
                "音频链接返回了无效或错误响应内容".into(),
            )
            .into());
        }
    }
    Ok(size_bytes)
}

pub(crate) async fn resolve_with_metadata(
    song: &Song,
    quality: &str,
) -> Result<(DownloadDescriptor, Value)> {
    let plugin = plugin(song)?;
    if plugin.kind == Kind::FoliumSource {
        return resolve_folium(plugin, song, quality).await;
    }
    if matches!(plugin.kind, Kind::NativeRust | Kind::HttpAdapter) {
        return resolve_adapter(plugin, song, quality).await;
    }
    resolve_plugin(plugin, song, quality).await
}

async fn resolve_adapter(
    plugin: Plugin,
    song: &Song,
    quality: &str,
) -> Result<(DownloadDescriptor, Value)> {
    let response = invoke(
        plugin.clone(),
        "musicUrl",
        json!({
            "song": request_song(song, &plugin.id),
            "quality": quality,
            "config": config_for(&plugin),
        }),
    )
    .await?;
    let (mut descriptor, metadata) = descriptor_from_reply(song, quality, response)?;
    let probed_size = probe_audio_url(&descriptor.url).await?;
    if descriptor.size_bytes.is_none() {
        descriptor.size_bytes = probed_size;
    }
    Ok((descriptor, metadata))
}

async fn resolve_folium(
    plugin: Plugin,
    song: &Song,
    quality: &str,
) -> Result<(DownloadDescriptor, Value)> {
    let plugin_id = plugin.id.clone();
    let data = payload(song)?;
    let response = match invoke(
        plugin.clone(),
        "getAudioSource",
        folium_request(
            &plugin,
            "playback.audio@1",
            "getAudioSource",
            vec![data["song"].clone(), json!(quality)],
        ),
    )
    .await
    {
        Ok(value) => value,
        Err(err) => {
            super::record_plugin_failure(&plugin_id, &super::diagnostic(&err));
            return Err(err);
        }
    };
    let Some(url) = response.as_str().or_else(|| response["url"].as_str()) else {
        super::record_plugin_failure(&plugin_id, "Folium 音源没有返回音频地址");
        bail!("Folium 音源没有返回音频地址");
    };
    let parsed = match reqwest::Url::parse(url) {
        Ok(parsed) => parsed,
        Err(err) => {
            super::record_plugin_failure(&plugin_id, &err.to_string());
            return Err(err.into());
        }
    };
    if !matches!(parsed.scheme(), "http" | "https" | "data") {
        super::record_plugin_failure(&plugin_id, "Folium 音源返回了不支持的音频协议");
        bail!("Folium 音源返回了不支持的音频协议")
    }
    let format = response["format"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            url.split_once(':')
                .filter(|(scheme, _)| *scheme == "data")
                .and_then(|(_, media)| media.strip_prefix("audio/"))
                .and_then(|media| media.split([';', ',']).next())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| if quality == "lossless" { "flac" } else { "mp3" }.into());
    let mut descriptor = DownloadDescriptor {
        url: url.to_owned(),
        format,
        song: song.clone(),
        embedded_lyrics: None,
        size_bytes: response["size"].as_u64(),
    };
    if parsed.scheme() != "data" {
        match probe_audio_url(&descriptor.url).await {
            Ok(probed_size) => {
                if descriptor.size_bytes.is_none() {
                    descriptor.size_bytes = probed_size;
                }
            }
            Err(err) => {
                super::record_plugin_failure(&plugin_id, &err.to_string());
                return Err(err);
            }
        }
    }
    super::record_plugin_success(&plugin_id);
    Ok((descriptor, response))
}

pub(super) async fn resolve_plugin(
    plugin: Plugin,
    song: &Song,
    quality: &str,
) -> Result<(DownloadDescriptor, Value)> {
    let plugin_id = plugin.id.clone();
    let code = song_lx_code(song).context("此平台不受 LX 来源支持")?;
    let Some((raw_key, _)) = plugin.music_source_entry(&code).filter(|(_, source)| {
        plugin.sub_source_enabled(&code)
            && source_obj_qualities(source)
                .iter()
                .any(|item| item == quality)
    }) else {
        return Err(crate::provider::QualityUnavailable(
            "此来源或子音源未启用，或不支持所选音质".into(),
        )
        .into());
    };
    let raw_key = raw_key.to_owned();
    let data = payload(song)?;
    let id = data["id"].as_str().context("歌曲 id")?;
    let mut info = json!({"name":song.title,"singer":song.artist,"albumName":song.album,"songmid":id,"songId":id,"hash":id,"copyrightId":id,"interval":song.duration_text(),"source":raw_key,"types":[],"_types":{},"meta":{"songId":id,"hash":id},"duration":song.duration_seconds.unwrap_or(0)});
    if let (Some(defaults), Some(fields)) = (info.as_object_mut(), data["musicInfo"].as_object()) {
        defaults.extend(fields.clone());
    }
    let response = match invoke(
        plugin,
        "musicUrl",
        json!({"source":raw_key,"info":{"type":quality,"musicInfo":info},"config":null}),
    )
    .await
    {
        Ok(value) => value,
        Err(err) => {
            super::record_sub_source_failure(&plugin_id, &code, &super::diagnostic(&err));
            return Err(err);
        }
    };
    let (mut descriptor, reply) = match descriptor_from_reply(song, quality, response) {
        Ok(pair) => pair,
        Err(err) => {
            super::record_sub_source_failure(&plugin_id, &code, &err.to_string());
            return Err(err);
        }
    };
    match probe_audio_url(&descriptor.url).await {
        Ok(probed_size) => {
            if descriptor.size_bytes.is_none() {
                descriptor.size_bytes = probed_size;
            }
            super::record_sub_source_success(&plugin_id, &code);
            Ok((descriptor, reply))
        }
        Err(err) => {
            super::record_sub_source_failure(&plugin_id, &code, &err.to_string());
            Err(err)
        }
    }
}

fn descriptor_from_reply(
    song: &Song,
    quality: &str,
    response: Value,
) -> Result<(DownloadDescriptor, Value)> {
    let url = response
        .as_str()
        .or_else(|| response["url"].as_str())
        .context("插件没有返回下载地址")?;
    let parsed = reqwest::Url::parse(url)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("插件返回了无效下载协议");
    }
    let audio_formats = [
        "mp3", "flac", "m4a", "mp4", "aac", "ogg", "opus", "wav", "alac", "aiff", "wma",
    ];
    let format = text_field(&response, &["format", "type"])
        .or_else(|| {
            parsed
                .path()
                .rsplit_once('.')
                .map(|(_, extension)| extension.to_owned())
        })
        .map(|format| format.trim_start_matches('.').to_ascii_lowercase())
        .filter(|format| audio_formats.contains(&format.as_str()))
        .unwrap_or_else(|| {
            if quality_rank(quality).is_some_and(|rank| rank >= 3) {
                "flac".into()
            } else {
                "mp3".into()
            }
        });
    let size_bytes = ["size", "fileSize", "size_bytes"]
        .into_iter()
        .find_map(|key| {
            response[key]
                .as_u64()
                .or_else(|| response[key].as_str()?.parse().ok())
                .filter(|bytes| *bytes > 0)
        });
    let embedded_lyrics = text_field(&response, &["lyrics", "lrc", "yrc"]);
    Ok((
        DownloadDescriptor {
            url: url.into(),
            format,
            song: song.clone(),
            embedded_lyrics,
            size_bytes,
        },
        response,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lx_declarations_preserve_platform_order_and_unknown_quality_ids() {
        let qualities =
            declared_qualities(&json!({"qualitys":["24bit", "192k", "future-tier", "24bit"]}));
        assert_eq!(
            qualities
                .iter()
                .map(|option| option.id.as_ref())
                .collect::<Vec<_>>(),
            ["24bit", "192k", "future-tier"]
        );
        assert_eq!(qualities[2].label, "future-tier");
        assert_eq!(lx_code_for_platform("migu"), Some("mg"));
    }

    #[tokio::test]
    async fn folium_source_search_and_audio_use_the_shared_song_pipeline() {
        let script = "export default function activate(folium) { folium.sources.register({id:'fixture',capabilities:{'search@1':{searchSongs:async(query)=>({items:[{id:'song-1',title:query,artists:[{name:'Artist'}],album:{name:'Album',coverUrl:'https://covers.invalid/a.png'},durationMs:24000}],total:1,hasMore:false})},'playback.audio@1':{audioQualityLevels:['standard'],getAudioSource:async(song,quality)=>({url:'data:audio/wav;base64,UklGRg==',quality,format:'wav'})}}}); }";
        let mut plugin = super::super::engine::tests::fixture(script, Kind::FoliumSource);
        plugin.id = "folium.bridge-fixture.fixture".into();
        plugin.name = "Folium fixture".into();
        plugin.capabilities = vec!["search".into(), "musicUrl".into()];
        plugin.sources = json!({"localId":"fixture","audioQualityLevels":["standard"]});
        plugin.manifest["foliumModuleId"] = json!("bridge-fixture");
        plugin.manifest["sources"] =
            json!([{"id":"fixture","requires":["search@1","playback.audio@1"]}]);
        let songs = search_folium(plugin.clone(), "Title").await.unwrap();
        assert_eq!(songs[0].provider_id, "folium");
        assert_eq!(songs[0].title, "Title");
        assert_eq!(songs[0].duration_seconds, Some(24));
        let (audio, _) = resolve_folium(plugin, &songs[0], "standard").await.unwrap();
        assert_eq!(audio.url, "data:audio/wav;base64,UklGRg==");
        assert_eq!(audio.format, "wav");
    }

    #[tokio::test]
    async fn resolve_plugin_rejects_disabled_lx_sub_source_before_invocation() {
        let mut plugin = super::super::engine::tests::fixture("invalid script", Kind::Lx);
        plugin.capabilities = vec!["musicUrl".into()];
        plugin.sources = json!({"KG": {"actions": ["musicUrl"], "qualitys": ["320k"]}});
        plugin.disabled_sub_sources = vec!["kg".into()];
        let song = map_lx_result(
            &json!({"id": "1", "title": "Test"}),
            &plugin.id,
            "kugou",
            "KG",
            "酷狗音乐",
            None,
        )
        .unwrap();
        let error = resolve_plugin(plugin, &song, "320k").await.err().unwrap();
        assert!(error.is::<crate::provider::QualityUnavailable>());
    }

    #[test]
    fn custom_lx_song_keeps_source_code_label_and_qualities() {
        let mut plugin = super::super::engine::tests::fixture("", Kind::Lx);
        plugin.id = "custom-lx-bridge-test".into();
        plugin.name = "测试插件".into();
        plugin.capabilities = vec!["musicUrl".into()];
        plugin.sources = json!({
            "CUSTOM_HI": {"name": "自定义无损", "actions": ["search", "musicUrl"], "qualities": ["flac"]}
        });
        let song = map_lx_result(
            &json!({"id": 1, "title": "Test"}),
            &plugin.id,
            "custom",
            " CUSTOM_HI ",
            "插件音源",
            Some(" 自定义无损 "),
        )
        .unwrap();
        seed_test_plugin(plugin);
        assert_eq!(song_lx_code(&song).as_deref(), Some("custom_hi"));
        assert_eq!(source_label(&song), "测试插件 · 自定义无损");
        assert_eq!(
            song_download_source_key(&song),
            "custom-lx-bridge-test:custom_hi"
        );
        assert!(song_music_enabled(&song));
        assert_eq!(supported_qualities(&song)[0].id, "flac");
        let mut legacy = song;
        legacy.platform = "netease";
        legacy.id = json!({"sourceCode": " "}).to_string();
        assert_eq!(song_lx_code(&legacy).as_deref(), Some("wy"));
    }
    #[test]
    fn lyrico_fields_aliases_and_private_context_stay_separate() {
        let p = super::super::engine::tests::fixture("", Kind::Lyrico);
        let row = json!({"trackId":123,"fields":{"title":"标题","album":"专辑","album_artist":"乐队",
            "cover_url":"https://example.invalid/art.png","composer":"作曲"},
            "artists":["甲","乙"],"durationMs":61000,"trackNumber":3,"releaseDate":"2026-12-08",
            "internal":{"lyrics_id":"abc","oversize":"a".repeat(4097)}});
        let song = map_song(&p, row).unwrap();
        assert_eq!(song.artist, "甲/乙");
        assert_eq!(song.duration_seconds, Some(61));
        let same = request_song(&song, &p.id);
        assert_eq!(same["id"], "123");
        assert_eq!(same["internal"]["lyrics_id"], "abc");
        assert!(same["internal"].get("oversize").is_none());
        let other = request_song(&song, "other");
        assert_eq!(other["fields"]["title"], "标题");
        assert!(other.get("internal").is_none());
        let metadata = metadata(&song).unwrap();
        assert_eq!(metadata.track_number, "3");
        assert_eq!(metadata.year, "2026");
        assert_eq!(metadata.extra["release_date"], "2026-12-08");
        assert!(!metadata.extra.contains_key("lyrics_id"));
    }

    #[test]
    fn lyrico_lyrics_only_selection_survives_reordering_but_not_replacement() {
        let p = super::super::engine::tests::fixture("", Kind::Lyrico);
        let local =
            json!({"title":"测试","artist":"甲","album":"本地","id":"local-song","duration":24000});
        let a = json!({"type":"rawPlainLrc","tags":{"ti":"测试","ar":"甲"},"rawPlainLrc":"[00:00.00]fixture-a"});
        let b = json!({"type":"rawPlainLrc","tags":{"ti":"测试","ar":"甲"},"rawPlainLrc":"[00:00.00]fixture-b"});
        let songs = lyrico_songs::choices(&p, &local, &json!([a, b]));
        assert_eq!(songs.len(), 2);
        assert_ne!(songs[0].id, songs[1].id);
        assert!(!songs[1].id.contains("fixture-b"));
        let selected = payload(&songs[1]).unwrap();
        let id = selected["lyricSelection"].as_str().unwrap();
        let settings = AppSettings::default();
        assert!(
            lyrico_songs::selected(&json!([b, a]), id, &settings)
                .unwrap()
                .contains("fixture-b")
        );
        assert!(lyrico_songs::selected(&json!([a]), id, &settings).is_err());
    }

    #[test]
    fn lyrico_lookup_selects_matching_song_before_passing_internal_context() {
        let p = super::super::engine::tests::fixture("", Kind::Lyrico);
        let song = map_song(
            &p,
            json!({"title":"Example","artist":"Artist","duration":180000}),
        )
        .unwrap();
        let reply = json!({"items":[
            {"name":"Example","artist":"Artist","durationMs":20000,"internal":{"id":"bad"}},
            {"songName":"Example","singer":"Artist","durationMs":180000,"internal":{"id":"right"}}
        ]});
        let candidate = lyrico_songs::best_match(&p, &song, reply).unwrap();
        assert_eq!(candidate["internal"]["id"], "right");
        assert!(lyrico_songs::best_match(&p, &song, json!([{"title":"Other"}])).is_err());
    }

    #[test]
    fn cross_provider_lyrics_do_not_reuse_foreign_ids() {
        let p = super::super::engine::tests::fixture("", Kind::Lyrico);
        let song = map_song(&p, json!({"id":"123", "title":"Title", "artist":"Artist"})).unwrap();
        assert_eq!(request_song(&song, &p.id)["id"], "123");
        assert_eq!(request_song(&song, "different-source")["id"], "local-song");
    }
    #[test]
    fn single_word_lines_keep_explicit_word_timing() {
        let text = decode_lyrics(
            &json!({"original":[[1000,2000,[[1000,1800,"Hi"]]]]}),
            &AppSettings::default(),
        )
        .unwrap();
        let doc = lyrics::Document::parse(&text);
        assert!(doc.word_sync);
        assert_eq!(doc.lines[0].words[0].end, 1800);
    }
    #[test]
    fn compact_lyrics_keep_words_and_optional_tracks() {
        let s = AppSettings::default();
        let text=decode_lyrics(&json!({"type":"structured","original":[[1000,2000,[[1000,1500,"he"],[1500,2000,"llo"]],{"ttm:agent":"v2"}]],"translated":[[1000,2000,"你好"]]}),&s).unwrap();
        let d = lyrics::Document::parse(&text);
        assert_eq!(d.lines[0].words.len(), 2);
        assert_eq!(d.lines[0].voice, "v2");
        assert_eq!(d.lines[0].translation, "你好")
    }

    #[tokio::test]
    async fn probe_audio_url_accepts_audio_and_rejects_html_json_404() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 1024];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let resp: Vec<u8> = match path {
                    "/ok.mp3" => {
                        let mut r = b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nContent-Range: bytes 0-15/5242880\r\nContent-Length: 16\r\nConnection: close\r\n\r\n".to_vec();
                        r.extend_from_slice(b"ID3\x03\x00\x00\x00\x00\x00\x00\xff\xfb\x90\x00\x00\x00");
                        r
                    }
                    "/dead.mp3" => {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found".to_vec()
                    }
                    "/html.mp3" => {
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 25\r\nConnection: close\r\n\r\n<!DOCTYPE html><html>err".to_vec()
                    }
                    _ => {
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 26\r\nConnection: close\r\n\r\n{\"code\":403,\"msg\":\"vip\"}  ".to_vec()
                    }
                };
                let _ = socket.write_all(&resp).await;
                let _ = socket.shutdown().await;
            }
        });
        let base = format!("http://{addr}");
        let ok = probe_audio_url(&format!("{base}/ok.mp3")).await.unwrap();
        assert_eq!(ok, Some(5_242_880));

        let dead = probe_audio_url(&format!("{base}/dead.mp3")).await;
        assert!(dead.is_err());
        assert!(
            dead.unwrap_err()
                .downcast_ref::<crate::provider::QualityUnavailable>()
                .is_some()
        );

        let html = probe_audio_url(&format!("{base}/html.mp3")).await;
        assert!(html.is_err());
        assert!(
            html.unwrap_err()
                .downcast_ref::<crate::provider::QualityUnavailable>()
                .is_some()
        );

        let fake_json = probe_audio_url(&format!("{base}/json.mp3")).await;
        assert!(fake_json.is_err());
        assert!(
            fake_json
                .unwrap_err()
                .downcast_ref::<crate::provider::QualityUnavailable>()
                .is_some()
        );

        server.abort();
    }

    #[test]
    fn generic_package_names_fallback_to_display_name() {
        let mut p = super::super::engine::tests::fixture("", Kind::Lx);
        p.name = "长青音源".into();
        p.package_name = "latest.js".into();
        assert_eq!(p.group_name(), "长青音源");
        p.custom_name = Some("我的长青".into());
        assert_eq!(p.group_name(), "我的长青");
        p.package_name = "自定义包名".into();
        assert_eq!(p.group_name(), "自定义包名");
    }

    #[tokio::test]
    async fn folium_full_pipeline_platform_filter_tags_metadata_lyrics_and_health() {
        let script = r#"
export default async function activate(folium) {
  await Promise.resolve();
  folium.sources.register({
    id: 'fixture',
    capabilities: {
      'search@1': {
        searchSongs: async (query) => ({
          items: [{
            id: 'f-1',
            title: 'Test Song',
            artists: [{ name: 'Test Artist' }],
            album: { name: 'Test Album', releaseDate: '2024-05-01' },
            coverUrl: 'data:image/png;base64,iVBORw0KGgo=',
            durationMs: 180000
          }]
        })
      },
      'songs@1': {
        getSong: async (id) => ({
          id,
          title: 'Test Song',
          artists: [{ name: 'Test Artist' }],
          album: { name: 'Test Album', artists: [{ name: 'Album Artist' }] },
          genre: 'Pop',
          releaseDate: '2024-05-01',
          trackNumber: 3,
          discNumber: 1,
          isrc: 'USXXX2400001',
          composer: 'Comp',
          lyricist: 'Lyr'
        })
      },
      'playback.audio@1': {
        audioQualityLevels: ['standard'],
        getAudioSource: async (_song, _q) => { throw new Error('upstream dead'); }
      },
      'lyrics@1': {
        getLyrics: async (_song) => ({
          main: { text: '[00:01.00]Hello world' },
          translated: { text: '[00:01.00]你好世界' }
        })
      }
    }
  });
}
"#;
        let mut plugin = super::super::engine::tests::fixture(script, Kind::FoliumSource);
        plugin.id = "folium.stage19.fixture".into();
        plugin.name = "Stage19 Folium".into();
        plugin.capabilities = vec![
            "search".into(),
            "searchSongs".into(),
            "searchCovers".into(),
            "songs".into(),
            "musicUrl".into(),
            "getLyrics".into(),
        ];
        plugin.sources = json!({"localId":"fixture","audioQualityLevels":["standard"]});
        plugin.manifest["foliumModuleId"] = json!("stage19");
        plugin.manifest["sources"] = json!([{
            "id": "fixture",
            "requires": ["search@1", "songs@1", "playback.audio@1", "lyrics@1"]
        }]);
        seed_test_plugin(plugin.clone());

        let filtered = search_downloads_for_platform("Test Song", Some("folium"))
            .await
            .unwrap();
        assert!(
            filtered
                .iter()
                .any(|s| s.provider_id == "folium" && s.title == "Test Song")
        );

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let tag_hits = search_tags_stream("Test Song", "searchSongs", Some(tx))
            .await
            .unwrap();
        assert!(tag_hits.iter().any(|s| s.provider_id == "folium"));
        assert!(rx.try_recv().is_ok());

        let folium_song = filtered
            .into_iter()
            .find(|s| s.provider_id == "folium")
            .unwrap();
        assert_eq!(
            folium_song.cover_url.as_deref(),
            Some("data:image/png;base64,iVBORw0KGgo=")
        );
        let detailed = folium_metadata(&folium_song).await.unwrap();
        assert_eq!(detailed.album_artist, "Album Artist");
        assert_eq!(detailed.genre, "Pop");
        assert_eq!(detailed.year, "2024");
        assert_eq!(detailed.track_number, "3");
        assert_eq!(
            detailed.extra.get("release_date").map(String::as_str),
            Some("2024-05-01")
        );
        assert_eq!(
            detailed.extra.get("isrc").map(String::as_str),
            Some("USXXX2400001")
        );

        let local_song = Song {
            provider_id: "local",
            platform: "local",
            source_name: "本地",
            id: "local-1".into(),
            title: "Test Song".into(),
            artist: "Test Artist".into(),
            album: "Test Album".into(),
            duration_seconds: Some(180),
            cover_url: None,
        };
        let settings = AppSettings {
            lyric_translation: true,
            lyric_romanization: false,
            ..Default::default()
        };
        let (lyric_text, _) = best_lyrics_ranked(&local_song, &settings).await.unwrap();
        let doc = lyrics::Document::parse(&lyric_text);
        assert_eq!(doc.lines[0].text, "Hello world");
        assert_eq!(doc.lines[0].translation, "你好世界");

        for _ in 0..3 {
            assert!(
                resolve_folium(plugin.clone(), &folium_song, "standard")
                    .await
                    .is_err()
            );
        }
        let unhealthy = super::super::unhealthy_plugins(3);
        assert!(
            unhealthy
                .iter()
                .any(|h| h.plugin_id == plugin.id && h.consecutive_failures >= 3)
        );
        super::super::record_plugin_success(&plugin.id);
    }
}

#[cfg(test)]
mod cover_result_tests {
    use super::map_song;
    use crate::plugins::{Kind, engine::tests::fixture};
    #[test]
    fn cover_aliases_without_song_id_keep_plugin_identity() {
        let mut p = fixture("", Kind::Lyrico);
        p.id = "custom.cover".into();
        for field in ["picUrl", "coverUrl", "cover_url", "artworkUrl"] {
            let mut row = serde_json::json!({"title":"Album", "artist":"Artist"});
            row[field] = "https://example.invalid/cover.webp".into();
            let song = map_song(&p, row).unwrap();
            assert_eq!(
                song.cover_url.as_deref(),
                Some("https://example.invalid/cover.webp")
            );
            assert_eq!(crate::plugins::song_source_key(&song), p.id);
        }
    }
}
