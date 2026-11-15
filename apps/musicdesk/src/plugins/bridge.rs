use super::*;
use crate::{
    domain::{DownloadDescriptor, Song},
    library::TrackMetadata,
    lyrics,
    settings::AppSettings,
};
pub fn is_plugin(song: &Song) -> bool {
    matches!(song.provider_id, "lyrico" | "lx")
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
fn map_song(p: &Plugin, row: Value) -> Option<Song> {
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
        provider_id: "lyrico",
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
            .or_else(|| row["fields"]["cover_url"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        duration_seconds: row["duration"]
            .as_f64()
            .filter(|d| *d > 0.)
            .map(|d| (d / 1000.) as u64),
    })
}
pub async fn search_tags(keyword: &str, capability: &str) -> Result<Vec<Song>> {
    search_tags_stream(keyword, capability, None).await
}
pub async fn search_tags_stream(
    keyword: &str,
    capability: &str,
    updates: Option<tokio::sync::mpsc::UnboundedSender<Vec<Song>>>,
) -> Result<Vec<Song>> {
    use futures_util::StreamExt;
    let plugins = enabled_plugins(capability)
        .into_iter()
        .filter(|p| p.kind == Kind::Lyrico);
    let mut jobs = plugins.map(|p| async move {
        let method = if capability == "searchCovers" { "searchCovers" } else { "searchSongs" };
        let value = invoke(p.clone(), method, json!({"keyword": keyword, "page": 1, "pageSize": 20, "separator": "/", "metadata": capability == "searchSongs", "config": p.config})).await?;
        let decoded = value.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
        let value = decoded.as_ref().unwrap_or(&value);
        let rows = value.as_array().or_else(|| ["items", "results", "songs", "data"].into_iter().find_map(|k| value[k].as_array())).cloned().unwrap_or_default();
        Ok::<_,anyhow::Error>(rows.into_iter().filter_map(|row| map_song(&p,row)).collect::<Vec<_>>())
    }).collect::<futures_util::stream::FuturesUnordered<_>>();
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
pub fn metadata(song: &Song) -> Result<TrackMetadata> {
    let d = payload(song)?;
    let r = &d["song"];
    let f = &r["fields"];
    let get = |key: &str| {
        f[key]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or_default()
            .to_string()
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
        result.year = r["date"].as_str().unwrap_or_default().into()
    };
    if result.track_number.is_empty() {
        result.track_number = r["trackNumber"].as_str().unwrap_or_default().into()
    };
    for field in crate::library::MetadataField::ALL {
        if let Some(key) = field.extra_key() {
            let v = if key == "release_date" {
                get("date")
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
fn request_song(song: &Song, target_plugin: &str) -> Value {
    payload(song).ok().filter(|d|song.provider_id=="lyrico" && d["plugin"]==target_plugin).map(|d|d["song"].clone()).unwrap_or_else(||json!({"id":"local-song","title":song.title,"artist":song.artist,"album":song.album,"duration":song.duration_seconds.unwrap_or(0)*1000}))
}
pub async fn selected_lyrics(song: &Song, settings: &AppSettings) -> Result<String> {
    let p = plugin(song)?;
    if !p.supports("getLyrics") {
        bail!("此来源未启用歌词能力")
    };
    let request = request_song(song, &p.id);
    lyric_call(p, request, settings).await
}
async fn lyric_call(p: Plugin, song: Value, settings: &AppSettings) -> Result<String> {
    use sha2::{Digest, Sha256};
    type Cache = std::collections::HashMap<String, (std::time::Instant, String)>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Cache>> = std::sync::OnceLock::new();
    let key = hex::encode(Sha256::digest(
        json!([
            p.id,
            p.version,
            p.updated_at,
            song,
            config_for(&p),
            settings.lyric_prefer_word,
            settings.lyric_translation,
            settings.lyric_romanization
        ])
        .to_string()
        .as_bytes(),
    ));
    if let Some(text) = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .filter(|(time, _)| time.elapsed() < std::time::Duration::from_secs(180))
        .map(|(_, text)| text.clone())
    {
        return Ok(text);
    }
    let text = lyric_call_uncached(p, song, settings).await?;
    if text.len() <= 1024 * 1024 {
        let mut cache = CACHE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 8
            && let Some(old) = cache
                .iter()
                .min_by_key(|(_, (t, _))| *t)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&old);
        }
        cache.insert(key, (std::time::Instant::now(), text.clone()));
    }
    Ok(text)
}
async fn lyric_call_uncached(p: Plugin, song: Value, settings: &AppSettings) -> Result<String> {
    let value = invoke(
        p.clone(),
        "getLyrics",
        json!({"song":song,"page":1,"pageSize":5,"config":p.config}),
    )
    .await?;
    let candidates = value.as_array().cloned().unwrap_or_else(|| vec![value]);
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
        .filter_map(|c| decode_lyrics(c, settings))
        .collect::<Vec<_>>();
    parsed.sort_by_key(|t| lyrics::Document::parse(t).word_sync != settings.lyric_prefer_word);
    parsed.into_iter().next().context("插件未找到歌词")
}
pub async fn best_lyrics_ranked(song: &Song, settings: &AppSettings) -> Result<(String, usize)> {
    let plugins = enabled_plugins("getLyrics")
        .into_iter()
        .filter(|p| p.kind == Kind::Lyrico)
        .collect::<Vec<_>>();
    let mut plugins = plugins;
    plugins
        .sort_by_key(|p| super::source_rank("getLyrics", &settings.lyric_sources.order(), &p.id));
    let mut best = None;
    for (text, rank) in futures_util::future::join_all(plugins.into_iter().map(|p| async move {
        let rank = super::source_rank("getLyrics", &settings.lyric_sources.order(), &p.id);
        let request = request_song(song, &p.id);
        lyric_call(p, request, settings)
            .await
            .map(|text| (text, rank))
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
pub(crate) fn decode_lyrics(value: &Value, settings: &AppSettings) -> Option<String> {
    if let Some(t) = value.as_str() {
        return Some(lyrics::clean_import(t));
    }
    // Raw formats are authoritative; conversion preserves TTML groups and ruby.
    for key in [
        "rawTtml",
        "raw_ttml",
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
        "lrc",
    ] {
        if let Some(t) = value[key].as_str().filter(|t| !t.is_empty()) {
            let mut doc = lyrics::Document::parse(t);
            if doc.lines.is_empty() {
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
                } else {
                    doc.render(lyrics::Output::Ttml)
                },
            );
        }
    }
    let rows = value["original"]
        .as_array()
        .or_else(|| value["lines"].as_array())?;
    let mut doc = lyrics::Document::default();
    for row in rows {
        let a = row.as_array()?;
        let start = a.first()?.as_f64()? as u64;
        let end = a.get(1).and_then(Value::as_f64).map(|v| v as u64);
        let content = a.get(2)?;
        let mut line = lyrics::Line {
            time_ms: Some(start),
            end_ms: end,
            ..Default::default()
        };
        if let Some(words) = content.as_array() {
            for w in words {
                if let Some(w) = w.as_array()
                    && w.len() >= 3
                {
                    line.words.push(lyrics::Word {
                        start: w[0].as_f64().unwrap_or(start as f64) as u64,
                        end: w[1].as_f64().unwrap_or(end.unwrap_or(start) as f64) as u64,
                        text: w[2].as_str().unwrap_or_default().into(),
                    })
                }
            }
            line.text = line.words.iter().map(|w| w.text.as_str()).collect();
        } else {
            line.text = content.as_str().unwrap_or_default().into()
        }
        if let Some(ext) = a.get(3) {
            line.voice = ext["ttm:agent"].as_str().unwrap_or_default().into();
            line.background = ext["ttm:role"] == "x-bg";
        }
        for (key, enabled) in [
            ("translated", settings.lyric_translation),
            ("romanization", settings.lyric_romanization),
        ] {
            if !enabled {
                continue;
            }
            if let Some(aux) = value[key].as_array().and_then(|r| {
                r.iter().find(|r| {
                    r[0].as_f64()
                        .is_some_and(|t| (t as u64).abs_diff(start) < 100)
                })
            }) {
                let text = if let Some(w) = aux[2].as_array() {
                    w.iter().filter_map(|w| w[2].as_str()).collect::<String>()
                } else {
                    aux[2].as_str().unwrap_or_default().into()
                };
                if key == "translated" {
                    line.translation = text
                } else {
                    line.romanization = text
                }
            }
        }
        if !line.text.is_empty() {
            doc.lines.push(line)
        }
    }
    if doc.lines.is_empty() {
        return None;
    }
    doc.word_sync = doc.lines.iter().any(|l| !l.words.is_empty());
    Some(doc.render(lyrics::Output::Ttml))
}
fn lx_code(platform: &str) -> Option<&'static str> {
    match platform {
        "netease" => Some("wy"),
        "qq" => Some("tx"),
        "kugou" => Some("kg"),
        "kuwo" => Some("kw"),
        _ => None,
    }
}
pub async fn search_downloads(keyword: &str, enabled: [bool; 3]) -> Result<Vec<Song>> {
    let mut plugins = catalog()
        .plugins
        .into_iter()
        .filter(|p| p.kind == Kind::Lx && p.supports("musicUrl"))
        .collect::<Vec<_>>();
    for p in &mut plugins {
        if (!p.sources.is_object() || p.last_error.is_some())
            && let Ok(value) = invoke(p.clone(), "inspect", json!({})).await
            && value["sources"].is_object()
        {
            p.sources = value["sources"].clone();
            p.last_error = None;
            let refreshed = p.clone();
            let _ = change(|c| {
                if let Some(p) = c.plugins.iter_mut().find(|p| p.id == refreshed.id) {
                    p.sources = refreshed.sources;
                    p.last_error = None
                }
            });
        }
    }
    let jobs = [0, 1, 2, 5]
        .into_iter()
        .filter(|source| *source >= 3 || enabled[*source])
        .filter_map(|source| {
            let platform = crate::tag_sources::PLATFORMS[source];
            let code = lx_code(platform)?;
            let available = plugins
                .iter()
                .filter(|p| {
                    p.sources[code]["actions"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|a| a == "musicUrl"))
                })
                .cloned()
                .collect::<Vec<_>>();
            if available.is_empty() {
                None
            } else {
                Some(async move {
                    (
                        platform,
                        available,
                        crate::tag_sources::search(source, keyword).await,
                    )
                })
            }
        });
    let mut out = Vec::new();
    for (platform, plugins, result) in futures_util::future::join_all(jobs).await {
        if let Ok(songs) = result {
            for p in plugins {
                for song in &songs {
                    let mut s = song.clone();
                    s.provider_id = "lx";
                    s.id = json!({"plugin":p.id,"id":song.id,"platform":platform}).to_string();
                    out.push(s)
                }
            }
        }
    }
    Ok(out)
}
pub fn quality_supported(song: &Song, quality: &str) -> bool {
    if song.provider_id != "lx" {
        return true;
    }
    let Ok(data) = payload(song) else {
        return false;
    };
    let Some(code) = lx_code(song.platform) else {
        return false;
    };
    super::store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .plugins
        .iter()
        .find(|p| p.id == data["plugin"] && p.supports("musicUrl"))
        .is_some_and(|p| {
            p.sources[code]["qualitys"]
                .as_array()
                .is_some_and(|a| a.iter().any(|q| q == quality))
        })
}
pub async fn resolve(song: &Song, quality: &str) -> Result<DownloadDescriptor> {
    let p = plugin(song)?;
    if !p.supports("musicUrl") || !quality_supported(song, quality) {
        bail!("此来源未启用或不支持所选音质")
    };
    let d = payload(song)?;
    let id = d["id"].as_str().context("歌曲 id")?;
    let info = json!({"name":song.title,"singer":song.artist,"albumName":song.album,"songmid":id,"songId":id,"hash":id,"interval":song.duration_text(),"source":lx_code(song.platform),"types":[],"_types":{},"meta":{"songId":id,"hash":id},"duration":song.duration_seconds.unwrap_or(0)});
    let response = invoke(
        p,
        "musicUrl",
        json!({"source":lx_code(song.platform),"info":{"type":quality,"musicInfo":info}}),
    )
    .await?;
    let url = response
        .as_str()
        .or_else(|| response["url"].as_str())
        .context("插件没有返回下载地址")?;
    let parsed = reqwest::Url::parse(url)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("插件返回了无效下载协议")
    };
    let format = match quality {
        "flac" | "flac24bit" => "flac",
        _ => "mp3",
    };
    Ok(DownloadDescriptor {
        url: url.into(),
        format: format.into(),
        song: song.clone(),
        embedded_lyrics: None,
        size_bytes: None,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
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
