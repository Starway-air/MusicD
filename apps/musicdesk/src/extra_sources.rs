//! Additional public metadata/lyrics adapters. Protocol references: SPW Lyrics (MIT).
use crate::{
    domain::Song,
    library::TrackMetadata,
    tag_sources::{Bundle, get, names, text},
};
use anyhow::{Result, bail};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
fn details() -> &'static Mutex<HashMap<String, TrackMetadata>> {
    static D: OnceLock<Mutex<HashMap<String, TrackMetadata>>> = OnceLock::new();
    D.get_or_init(Default::default)
}
fn kugou_ids() -> &'static Mutex<HashMap<String, (u64, u64)>> {
    static IDS: OnceLock<Mutex<HashMap<String, (u64, u64)>>> = OnceLock::new();
    IDS.get_or_init(Default::default)
}
pub(crate) fn remember_kugou(x: &Value) {
    let num = |key: &str| {
        x[key]
            .as_u64()
            .or_else(|| x[key].as_str()?.parse().ok())
            .unwrap_or(0)
    };
    let id = text(x, "hash");
    if !id.is_empty()
        && let Ok(mut ids) = kugou_ids().lock()
    {
        if ids.len() > 512 {
            ids.clear();
        }
        ids.insert(id, (num("album_audio_id"), num("album_id")));
    }
}
fn key(s: &Song) -> String {
    format!("{}:{}", s.platform, s.id)
}
fn remember(s: &Song, m: TrackMetadata) {
    if let Ok(mut d) = details().lock() {
        if d.len() > 512 {
            d.clear();
        }
        d.insert(key(s), m);
    }
}
fn values(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| text(x, "name"))
                })
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default()
}
fn extra(m: &mut TrackMetadata, k: &str, v: String) {
    if !v.is_empty() {
        m.extra.insert(k.into(), v);
    }
}
fn make(
    source: usize,
    id: String,
    title: String,
    artist: String,
    album: String,
    duration: Option<u64>,
    cover: Option<String>,
) -> Song {
    Song {
        provider_id: "public-tags",
        platform: crate::tag_sources::PLATFORMS[source],
        source_name: crate::tag_sources::SOURCES[source],
        id,
        title,
        artist,
        album,
        duration_seconds: duration,
        cover_url: cover,
    }
}
pub async fn search(source: usize, query: &str) -> Result<Vec<Song>> {
    let mut out = Vec::new();
    match source {
        5 => {
            let v = get(
                "https://search.kuwo.cn/r.s",
                &[
                    ("all", query.into()),
                    ("ft", "music".into()),
                    ("client", "kt".into()),
                    ("pn", "0".into()),
                    ("rn", "20".into()),
                    ("rformat", "json".into()),
                    ("encoding", "utf8".into()),
                    ("mobi", "1".into()),
                ],
            )
            .await?;
            for x in v["abslist"].as_array().into_iter().flatten() {
                let id = text(x, "MUSICRID").replace("MUSIC_", "");
                let cover = text(x, "web_albumpic_short");
                let s = make(
                    source,
                    id,
                    text(x, "SONGNAME"),
                    text(x, "ARTIST"),
                    text(x, "ALBUM"),
                    x["DURATION"]
                        .as_u64()
                        .or_else(|| x["DURATION"].as_str()?.parse().ok()),
                    (!cover.is_empty()).then(|| {
                        format!(
                            "http://img1.kwcdn.kuwo.cn/star/albumcover/1200/{}",
                            cover
                                .split_once('/')
                                .filter(|(a, _)| a.bytes().all(|b| b.is_ascii_digit()))
                                .map(|(_, b)| b)
                                .unwrap_or(&cover)
                        )
                    }),
                );
                let mut m = TrackMetadata {
                    genre: text(x, "GENRE"),
                    year: text(x, "RELEASEDATE").chars().take(4).collect(),
                    ..Default::default()
                };
                extra(&mut m, "release_date", text(x, "RELEASEDATE"));
                remember(&s, m);
                out.push(s);
            }
        }
        6 => {
            let v = get(
                "https://itunes.apple.com/search",
                &[
                    ("term", query.into()),
                    ("entity", "song".into()),
                    ("country", "us".into()),
                    ("limit", "25".into()),
                ],
            )
            .await?;
            for x in v["results"].as_array().into_iter().flatten() {
                let s = make(
                    source,
                    text(x, "trackId"),
                    text(x, "trackName"),
                    text(x, "artistName"),
                    text(x, "collectionName"),
                    x["trackTimeMillis"].as_u64().map(|n| n / 1000),
                    x["artworkUrl100"]
                        .as_str()
                        .map(|u| u.replace("100x100bb", "1200x1200bb")),
                );
                let mut m = TrackMetadata {
                    genre: text(x, "primaryGenreName"),
                    year: text(x, "releaseDate").chars().take(4).collect(),
                    track_number: text(x, "trackNumber"),
                    album_artist: text(x, "artistName"),
                    ..Default::default()
                };
                for (k, v) in [
                    (
                        "release_date",
                        text(x, "releaseDate")
                            .split('T')
                            .next()
                            .unwrap_or_default()
                            .into(),
                    ),
                    ("disc_number", text(x, "discNumber")),
                    ("disc_total", text(x, "discCount")),
                    ("track_total", text(x, "trackCount")),
                    ("composer", text(x, "composerName")),
                    ("copyright", text(x, "copyright")),
                ] {
                    extra(&mut m, k, v);
                }
                remember(&s, m);
                out.push(s);
            }
        }
        7 => {
            let v = brainz(
                "recording/",
                &[
                    ("fmt", "json".into()),
                    ("limit", "20".into()),
                    ("query", query.into()),
                ],
            )
            .await?;
            for x in v["recordings"].as_array().into_iter().flatten() {
                let rel = &x["releases"][0];
                let artist = x["artist-credit"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|x| text(x, "name"))
                            .collect::<Vec<_>>()
                            .join(" / ")
                    })
                    .unwrap_or_default();
                let release = text(rel, "id");
                let s = make(
                    source,
                    text(x, "id"),
                    text(x, "title"),
                    artist,
                    text(rel, "title"),
                    x["length"].as_u64().map(|n| n / 1000),
                    (!release.is_empty()).then(|| {
                        format!("https://coverartarchive.org/release/{release}/front-500")
                    }),
                );
                let date = text(x, "first-release-date");
                let mut m = TrackMetadata {
                    year: date.chars().take(4).collect(),
                    ..Default::default()
                };
                extra(&mut m, "release_date", date);
                extra(&mut m, "isrc", values(&x["isrcs"]));
                remember(&s, m);
                out.push(s);
            }
        }
        8 => {
            let v = get(
                "https://api.qishui.com/luna/search/track",
                &[
                    ("aid", "386088".into()),
                    ("device_platform", "android".into()),
                    ("app_name", "luna".into()),
                    ("version_code", "100198030".into()),
                    ("version_name", "19.8.0".into()),
                    ("q", query.into()),
                    ("cursor", "0".into()),
                    ("count", "20".into()),
                ],
            )
            .await?;
            for row in v["result_groups"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|g| g["data"].as_array().into_iter().flatten())
            {
                let x = row
                    .get("entity")
                    .and_then(|e| e.get("track"))
                    .or_else(|| row.get("track"))
                    .unwrap_or(row);
                if x["id"].is_null() {
                    continue;
                }
                let s = soda_song(source, x);
                remember(&s, soda_metadata(x));
                out.push(s);
            }
        }
        9 => {
            out = amll_search(query).await?;
        }
        10 => {
            let v = lrcshare(
                "/search",
                &[
                    ("type", "song".into()),
                    ("keyword", query.into()),
                    ("limit", "20".into()),
                    ("offset", "0".into()),
                ],
            )
            .await?;
            let data = v.get("data").unwrap_or(&v);
            for x in data["items"].as_array().into_iter().flatten() {
                let s = make(
                    source,
                    text(x, "id"),
                    text(x, "title"),
                    values(&x["artists"]),
                    text(&x["album"], "name"),
                    None,
                    x["album"]["cover_url"].as_str().map(str::to_owned),
                );
                let mut m = TrackMetadata {
                    genre: values(&x["genres"]),
                    album_artist: values(&x["album"]["artists"]),
                    year: text(&x["album"], "year"),
                    ..Default::default()
                };
                extra(&mut m, "comment", text(x, "comment"));
                remember(&s, m);
                out.push(s);
            }
        }
        _ => bail!("未知标签来源"),
    }
    out.retain(|s| !s.id.is_empty() && !s.title.is_empty());
    Ok(out)
}
fn soda_cover(x: &Value) -> Option<String> {
    let cover = &x["album"]["url_cover"];
    let base = cover["urls"][0].as_str()?;
    if !base.ends_with('/') {
        return Some(base.into());
    }
    let uri = cover["uri"].as_str()?;
    let prefix = cover["template_prefix"].as_str()?;
    if !prefix
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    Some(format!("{base}{uri}~{prefix}-image.image"))
}
fn soda_song(source: usize, x: &Value) -> Song {
    make(
        source,
        text(x, "id"),
        text(x, "name"),
        names(&x["artists"]),
        text(&x["album"], "name"),
        x["duration"].as_u64().map(|n| n / 1000),
        soda_cover(x),
    )
}
fn soda_metadata(x: &Value) -> TrackMetadata {
    let mut m = TrackMetadata::default();
    let team = &x["song_maker_team"];
    extra(&mut m, "composer", values(&team["composers"]));
    extra(&mut m, "lyricist", values(&team["lyricists"]));
    m
}
async fn brainz(path: &str, q: &[(&str, String)]) -> Result<Value> {
    static G: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
    let mut last = G.lock().await;
    if let Some(t) = *last {
        tokio::time::sleep(Duration::from_millis(1100).saturating_sub(t.elapsed())).await;
    }
    *last = Some(Instant::now());
    get(&format!("https://musicbrainz.org/ws/2/{path}"), q).await
}
pub async fn metadata(s: &Song, mut m: TrackMetadata) -> Result<TrackMetadata> {
    if let Some(found) = details().lock().ok().and_then(|d| d.get(&key(s)).cloned()) {
        m.extra = found.extra;
        m.album_artist = found.album_artist;
        m.year = found.year;
        m.track_number = found.track_number;
        m.genre = found.genre;
    }
    if s.platform == "musicbrainz" {
        let v = brainz(
            &format!("recording/{}", s.id),
            &[
                ("fmt", "json".into()),
                ("inc", "work-rels+genres+isrcs".into()),
            ],
        )
        .await?;
        m.genre = names(&v["genres"]);
        extra(&mut m, "isrc", values(&v["isrcs"]));
        if let Some(id) = v["relations"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|r| r["work"]["id"].as_str())
        {
            let work = brainz(
                &format!("work/{id}"),
                &[("fmt", "json".into()), ("inc", "artist-rels".into())],
            )
            .await?;
            for (key, role) in [("composer", "composer"), ("lyricist", "lyricist")] {
                extra(
                    &mut m,
                    key,
                    work["relations"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|r| r["type"] == role || r["type"] == "writer")
                        .map(|r| text(&r["artist"], "name"))
                        .collect::<Vec<_>>()
                        .join(" / "),
                );
            }
        }
    }
    if s.platform == "netease"
        && let Ok(v) = get(
            "https://music.163.com/api/song/detail",
            &[("ids", format!("[{}]", s.id))],
        )
        .await
    {
        let x = &v["songs"][0];
        m.album_artist = names(&x["album"]["artists"]);
        m.track_number = text(x, "position");
        let ms = x["album"]["publishTime"].as_i64();
        if let Some(d) = ms.and_then(chrono::DateTime::from_timestamp_millis) {
            m.year = d.format("%Y").to_string();
            extra(&mut m, "release_date", d.format("%Y-%m-%d").to_string());
        }
    }
    if s.platform == "kugou" {
        let mut ids = kugou_ids()
            .lock()
            .ok()
            .and_then(|d| d.get(&s.id).copied())
            .unwrap_or_default();
        if ids.0 == 0
            && let Ok(v) = get(
                "https://m.kugou.com/app/i/getSongInfo.php",
                &[("cmd", "playInfo".into()), ("hash", s.id.clone())],
            )
            .await
        {
            remember_kugou(
                &serde_json::json!({"hash":s.id,"album_audio_id":v["album_audio_id"],"album_id":v["album_id"]}),
            );
            ids = kugou_ids()
                .lock()
                .ok()
                .and_then(|d| d.get(&s.id).copied())
                .unwrap_or_default();
        }
        if ids.0 > 0 {
            let v = crate::tag_sources::kugou_detail_request(
                "audio",
                "238",
                "entity_id",
                ids.0,
                "base,extra,tags",
            )
            .await?;
            if let Some(x) = v["data"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| x["base"]["album_audio_id"].as_u64() == Some(ids.0))
            {
                extra(&mut m, "language", text(&x["base"], "language"));
                extra(&mut m, "composer", text(&x["extra"], "composer"));
                extra(&mut m, "lyricist", text(&x["extra"], "lyrics"));
                extra(&mut m, "disc_number", text(&x["extra"], "disc"));
                m.track_number = text(&x["extra"], "sort");
            }
        }
        if ids.1 > 0
            && let Ok(v) = crate::tag_sources::kugou_detail_request(
                "albums",
                "255",
                "album_id",
                ids.1,
                "album_id,authors,img",
            )
            .await
            && let Some(a) = v["data"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|a| a["album_id"].as_u64() == Some(ids.1))
        {
            m.album_artist = a["authors"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| text(a, "author_name"))
                .collect::<Vec<_>>()
                .join(" / ");
        }
    }
    if s.platform == "qq" {
        let v = qq_detail(s).await?;
        let data = &v["song"]["data"];
        let info = &data["info"];
        let content = |k: &str| {
            info[k]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| text(x, "value"))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" / ")
        };
        m.genre = content("genre");
        extra(&mut m, "language", content("lan"));
        extra(&mut m, "composer", content("composer"));
        extra(&mut m, "lyricist", content("lyricist"));
        extra(&mut m, "publisher", content("company"));
        let date = text(&data["track_info"], "time_public");
        m.year = date.chars().take(4).collect();
        extra(&mut m, "release_date", date);
        m.track_number = text(&data["track_info"], "index_album");
    }
    if s.platform == "lrcshare" {
        let v = lrcshare(&format!("/song/{}", s.id), &[]).await?;
        let x = v.get("data").unwrap_or(&v);
        m.track_number = text(x, "track");
        m.album_artist = values(&x["album"]["artists"]);
        extra(&mut m, "disc_number", text(x, "disc"));
        extra(&mut m, "composer", values(&x["composer"]));
        extra(&mut m, "lyricist", values(&x["lyricist"]));
        extra(&mut m, "comment", text(x, "comment"));
    }
    if s.platform == "soda" {
        let v = get(
            "https://beta-luna.douyin.com/luna/h5/seo_track",
            &[
                ("track_id", s.id.clone()),
                ("device_platform", "web".into()),
            ],
        )
        .await?;
        let x = &v["seo_track"]["track"];
        let found = soda_metadata(x);
        m.extra.extend(found.extra);
        if let Some(date) = x["publish_time"]
            .as_i64()
            .and_then(|n| chrono::DateTime::from_timestamp(n, 0))
        {
            m.year = date.format("%Y").to_string();
            extra(&mut m, "release_date", date.format("%Y-%m-%d").to_string());
        }
        for tag in x["tags"].as_array().into_iter().flatten() {
            let k = text(&tag["category"], "name").to_lowercase();
            let val = [text(&tag["first"], "name"), text(&tag["second"], "name")]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" / ");
            if k == "genre" {
                m.genre = val;
            } else if ["language", "copyright"].contains(&k.as_str()) {
                extra(&mut m, &k, val);
            }
        }
    }
    Ok(m)
}
pub async fn lyrics(s: &Song) -> Result<Bundle> {
    let raw = match s.platform {
        "kuwo" => {
            let v = kuwo_detail(&s.id).await?;
            v["data"]["lrclist"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| {
                    format!(
                        "{}{}",
                        crate::lyrics::format_time(
                            (text(r, "time").parse::<f64>().unwrap_or(0.) * 1000.) as u64
                        ),
                        text(r, "lineLyric")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        "apple" => {
            let v = get(
                "https://lyrics.paxsenix.org/apple-music/lyrics",
                &[("id", s.id.clone()), ("ttml", "false".into())],
            )
            .await?;
            ["ttmlContent", "ttml", "elrcMultiPerson", "elrc", "lrc"]
                .into_iter()
                .find_map(|k| v[k].as_str().filter(|x| !x.is_empty()))
                .unwrap_or_default()
                .to_owned()
        }
        "soda" => {
            let v = get(
                "https://beta-luna.douyin.com/luna/h5/seo_track",
                &[
                    ("track_id", s.id.clone()),
                    ("device_platform", "web".into()),
                ],
            )
            .await?;
            let nested = &v["seo_track"]["lyric"];
            let lyric = if text(nested, "content").trim().is_empty() {
                &v["lyric"]
            } else {
                nested
            };
            let raw = normalize_soda(&text(lyric, "content"));
            if raw.trim().is_empty() {
                soda_share(&s.id).await?
            } else {
                return Ok(Bundle {
                    original: raw,
                    translation: normalize_soda(&text(&lyric["translations"], "cn")),
                    ..Default::default()
                });
            }
        }
        "amll" => {
            if s.id.contains('/') || s.id.contains("..") {
                bail!("无效 AMLL 文件名");
            }
            crate::tag_sources::get_text(
                &format!(
                    "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/raw-lyrics/{}",
                    s.id
                ),
                2 * 1024 * 1024,
            )
            .await?
        }
        "lrcshare" => {
            let v = lrcshare(&format!("/song/{}", s.id), &[("lyric_lines", "1".into())]).await?;
            let x = v.get("data").unwrap_or(&v);
            if x["lyric_versions"].as_array().is_none_or(|a| a.is_empty())
                && let Ok(full) = lrcshare(&format!("/song/{}", s.id), &[]).await
            {
                let full = full.get("data").unwrap_or(&full);
                if let Some(ttml) = full["lyric_versions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|v| v["ttml_text"].as_str().filter(|s| !s.is_empty()))
                {
                    return Ok(Bundle {
                        original: ttml.into(),
                        ..Default::default()
                    });
                }
            }
            lrcshare_lyrics(x)?
        }
        "musicbrainz" => bail!("MusicBrainz 只提供元数据"),
        _ => bail!("该来源没有歌词接口"),
    };
    if raw.trim().is_empty() {
        bail!("该来源没有返回可用歌词");
    }
    if raw.trim_start().starts_with('<') {
        crate::lyrics::parse_ttml(&raw)?;
    }
    Ok(if crate::lyrics::Document::parse(&raw).word_sync {
        Bundle {
            original: raw,
            ..Default::default()
        }
    } else {
        Bundle {
            line: raw,
            ..Default::default()
        }
    })
}
async fn soda_share(id: &str) -> Result<String> {
    let url = reqwest::Url::parse_with_params(
        "https://music.douyin.com/qishui/share/track",
        &[("track_id", id)],
    )?;
    let page = crate::tag_sources::get_text(url.as_str(), 2 * 1024 * 1024).await?;
    let marker = page
        .find("_ROUTER_DATA")
        .ok_or_else(|| anyhow::anyhow!("汽水分享页没有歌词数据"))?;
    let start = page[marker..]
        .find('{')
        .map(|n| n + marker)
        .ok_or_else(|| anyhow::anyhow!("汽水分享页数据无效"))?;
    let mut stream = serde_json::Deserializer::from_str(&page[start..]).into_iter::<Value>();
    let v = stream
        .next()
        .ok_or_else(|| anyhow::anyhow!("汽水分享页为空"))??;
    let mut d = crate::lyrics::Document::default();
    for row in v["loaderData"]["track_page"]["audioWithLyricsOption"]["lyrics"]["sentences"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let text = row["words"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| text(w, "text"))
            .collect::<String>();
        if !text.trim().is_empty() {
            d.lines.push(crate::lyrics::Line {
                time_ms: row["startMs"].as_u64(),
                end_ms: row["endMs"].as_u64(),
                text,
                ..Default::default()
            });
        }
    }
    if d.lines.is_empty() {
        bail!("汽水暂无可用歌词");
    }
    Ok(d.render(crate::lyrics::Output::Ttml))
}
async fn lrcshare(path: &str, q: &[(&str, String)]) -> Result<Value> {
    let key = tokio::task::spawn_blocking(crate::settings::load_lrcshare_key)
        .await?
        .ok_or_else(|| {
            anyhow::anyhow!("请在设置中填写自己的 LrcShare API Key；公开插件源码不包含发布凭据")
        })?;
    static SESSION: tokio::sync::Mutex<Option<(String, String, Instant)>> =
        tokio::sync::Mutex::const_new(None);
    let mut session = SESSION.lock().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    use md5::{Digest, Md5};
    let identity = format!("{:x}", Md5::digest(key.as_bytes()));
    if session
        .as_ref()
        .is_none_or(|(id, _, time)| id != &identity || time.elapsed() > Duration::from_secs(1800))
    {
        let catalog = crate::tag_sources::get_authenticated(
            "https://api.lrcshare.com/v1/catalog",
            &[],
            &key,
            None,
        )
        .await?;
        let data = catalog.get("data").unwrap_or(&catalog);
        let token = text(data, "session_token");
        if token.is_empty() {
            bail!("LrcShare 未返回会话，请检查自己的 API Key");
        }
        *session = Some((identity, token, Instant::now()));
    }
    crate::tag_sources::get_authenticated(
        &format!("https://api.lrcshare.com/v1{path}"),
        q,
        &key,
        session.as_ref().map(|(_, token, _)| token.as_str()),
    )
    .await
}

#[derive(Default)]
struct AmllIndex {
    rows: Option<std::sync::Arc<Vec<Song>>>,
    refreshed: Option<Instant>,
    attempted: Option<Instant>,
    loading: bool,
    error: Option<String>,
}
fn amll_index() -> &'static Mutex<AmllIndex> {
    static INDEX: OnceLock<Mutex<AmllIndex>> = OnceLock::new();
    INDEX.get_or_init(Default::default)
}
pub fn amll_status() -> String {
    let Ok(index) = amll_index().lock() else {
        return "AMLL 索引忙碌".into();
    };
    if index.loading {
        "AMLL 索引在后台加载，完成后可重新搜索".into()
    } else if index.rows.is_some() {
        "AMLL 索引可用".into()
    } else {
        index
            .error
            .as_ref()
            .map(|_| "AMLL 索引获取失败，可稍后重试")
            .unwrap_or("AMLL 索引待初始化")
            .into()
    }
}
async fn load_amll_index() -> Result<std::sync::Arc<Vec<Song>>> {
    let cache_path = directories::ProjectDirs::from("com", "MusicDesk", "MusicDesk")
        .map(|d| d.cache_dir().join("amll-index.jsonl"));
    let cached = if let Some(p) = &cache_path {
        tokio::fs::read(p)
            .await
            .ok()
            .filter(|b| b.len() <= 32 * 1024 * 1024)
            .and_then(|b| String::from_utf8(b).ok())
    } else {
        None
    };
    let fresh = if let Some(p) = &cache_path {
        tokio::fs::metadata(p)
            .await
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d < Duration::from_secs(21600))
    } else {
        false
    };
    let raw = if let Some(raw) = cached.as_ref().filter(|_| fresh) {
        raw.clone()
    } else {
        match crate::tag_sources::get_text("https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/metadata/raw-lyrics-index.jsonl",32*1024*1024).await {
                Ok(raw)=>{if let Some(p)=&cache_path {if let Some(parent)=p.parent(){let _=tokio::fs::create_dir_all(parent).await;}let _=tokio::fs::write(p,&raw).await;}raw},
                Err(e)=>if let Some(raw)=cached{raw}else{return Err(e);},
            }
    };
    let rows = tokio::task::spawn_blocking(move || {
        raw.lines()
            .filter_map(|l| {
                let v: Value = serde_json::from_str(l).ok()?;
                let field = |name: &str| {
                    v["metadata"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|a| a[0] == name)
                        .map(|a| values(&a[1]))
                        .unwrap_or_default()
                };
                let id = text(&v, "rawLyricFile");
                if id.is_empty() {
                    return None;
                }
                Some(make(
                    9,
                    id,
                    field("musicName"),
                    field("artists"),
                    field("album"),
                    None,
                    None,
                ))
            })
            .collect::<Vec<_>>()
    })
    .await?;

    if rows.is_empty() {
        bail!("AMLL 索引没有可识别的曲目");
    }
    Ok(std::sync::Arc::new(rows))
}
async fn amll_search(query: &str) -> Result<Vec<Song>> {
    let rows = {
        let mut index = amll_index()
            .lock()
            .map_err(|_| anyhow::anyhow!("索引忙碌"))?;
        if !index.loading
            && index
                .refreshed
                .is_none_or(|t| t.elapsed() > Duration::from_secs(21600))
            && index
                .attempted
                .is_none_or(|t| t.elapsed() > Duration::from_secs(60))
        {
            index.loading = true;
            index.attempted = Some(Instant::now());
            tokio::spawn(async {
                let result = load_amll_index().await;
                if let Ok(mut index) = amll_index().lock() {
                    index.loading = false;
                    match result {
                        Ok(rows) => {
                            index.rows = Some(rows);
                            index.refreshed = Some(Instant::now());
                            index.error = None;
                        }
                        Err(e) => index.error = Some(format!("{e:#}")),
                    }
                }
            });
        }
        index.rows.clone()
    };
    let rows = rows.ok_or_else(|| anyhow::anyhow!(amll_status()))?;
    let tokens: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    Ok(rows
        .iter()
        .filter(|s| {
            let hay = format!("{} {} {}", s.title, s.artist, s.album).to_lowercase();
            tokens.iter().all(|t| hay.contains(t))
        })
        .take(25)
        .cloned()
        .collect())
}

async fn qq_detail(s: &Song) -> Result<Value> {
    get("https://u.y.qq.com/cgi-bin/musicu.fcg",&[("data",serde_json::json!({"comm":{"ct":19,"cv":1873},"song":{"module":"music.pf_song_detail_svr","method":"get_song_detail_yqq","param":{"song_type":0,"song_mid":s.id}}}).to_string())]).await
}
pub async fn qq_word_lyrics(s: &Song) -> Result<Bundle> {
    let detail = qq_detail(s).await?;
    let id = text(&detail["song"]["data"]["track_info"], "id");
    if id.is_empty() {
        bail!("QQ music id 缺失");
    }
    let url = format!(
        "https://c.y.qq.com/qqmusic/fcgi-bin/lyric_download.fcg?version=15&miniversion=82&lrctype=4&musicid={id}"
    );
    let xml = crate::tag_sources::get_text(&url, 2 * 1024 * 1024).await?;
    let extract = |name: &str| -> Result<String> {
        let open = format!("<{name}");
        let close = format!("</{name}>");
        let start = xml
            .find(&open)
            .ok_or_else(|| anyhow::anyhow!("QQ 歌词缺失"))?;
        let start = start
            + xml[start..]
                .find('>')
                .ok_or_else(|| anyhow::anyhow!("QQ XML 无效"))?
            + 1;
        let end = start
            + xml[start..]
                .find(&close)
                .ok_or_else(|| anyhow::anyhow!("QQ XML 无效"))?;
        let value = xml[start..end]
            .trim()
            .trim_start_matches("<![CDATA[")
            .trim_end_matches("]]>")
            .trim();
        let raw = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_hexdigit()) {
            crate::qrc::decrypt_hex(value)?
        } else {
            value.to_owned()
        };
        crate::qrc::normalize(&raw)
    };
    let original = extract("content")?;
    if original.trim().is_empty() {
        bail!("QQ 歌词为空");
    }
    Ok(Bundle {
        original,
        translation: extract("contentts").unwrap_or_default(),
        romanization: extract("contentroma").unwrap_or_default(),
        line: String::new(),
    })
}

fn normalize_soda(raw: &str) -> String {
    raw.lines()
        .map(|row| {
            let Some(close) = row.find(']') else {
                return row.to_owned();
            };
            let Some((start, duration)) = row.trim_start_matches('[')[..close - 1].split_once(',')
            else {
                return row.to_owned();
            };
            let Ok(start_ms) = start.parse::<u64>() else {
                return row.into();
            };
            let mut rest = &row[close + 1..];
            let mut out = format!("[{start},{duration}]");
            while rest.starts_with('<') {
                let Some(end) = rest.find('>') else {
                    break;
                };
                let parts: Vec<_> = rest[1..end].split(',').collect();
                if parts.len() < 2 {
                    break;
                }
                let (Ok(offset), Ok(length)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>())
                else {
                    break;
                };
                rest = &rest[end + 1..];
                let next = rest.find('<').unwrap_or(rest.len());
                out.push_str(&format!(
                    "({},{},0){}",
                    start_ms.saturating_add(offset),
                    length,
                    &rest[..next]
                ));
                rest = &rest[next..];
            }
            if out.ends_with(']') {
                row.to_owned()
            } else {
                out
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn lrcshare_lyrics(x: &Value) -> Result<String> {
    if let Some(raw) = x["lyric_versions"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|v| v["ttml_text"].as_str().filter(|s| !s.is_empty()))
    {
        return Ok(raw.into());
    }
    let versions = &x["lyric_lines"]["versions"];
    let original = versions
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["kind"] == "original");
    if let Some(original) = original {
        let mut doc = crate::lyrics::Document::default();
        for row in original["rows"].as_array().into_iter().flatten() {
            let Some(start) = row["time_ms"].as_u64() else {
                continue;
            };
            let raw = text(row, "text");
            let mut rest = raw.as_str();
            let mut words = Vec::new();
            while rest.starts_with('<') {
                let Some(end) = rest.find('>') else {
                    break;
                };
                let (a, b) = rest[1..end].split_once(':').unwrap_or((&rest[1..end], ""));
                let Ok(offset) = a.parse::<u64>() else {
                    break;
                };
                rest = &rest[end + 1..];
                let next = rest.find('<').unwrap_or(rest.len());
                let from = start.saturating_add(offset);
                words.push(crate::lyrics::Word {
                    start: from,
                    end: b
                        .parse::<u64>()
                        .map(|n| from.saturating_add(n))
                        .unwrap_or_else(|_| {
                            let next = rest[next..]
                                .strip_prefix('<')
                                .and_then(|s| s.split(['>', ':']).next())
                                .and_then(|s| s.parse::<u64>().ok())
                                .map(|n| start.saturating_add(n));
                            next.or_else(|| row["end_ms"].as_u64())
                                .unwrap_or(from.saturating_add(3000))
                        }),
                    text: rest[..next].into(),
                });
                rest = &rest[next..];
            }
            let content = if words.is_empty() {
                raw
            } else {
                words.iter().map(|w| w.text.as_str()).collect()
            };
            doc.word_sync |= !words.is_empty();
            let mut l = crate::lyrics::Line {
                time_ms: Some(start),
                end_ms: row["end_ms"].as_u64(),
                text: content,
                words,
                voice: text(row, "agent"),
                background: row["attrs"]["ttm:role"] == "x-bg",
                ..Default::default()
            };
            for (kind, dest) in [
                ("translation", &mut l.translation),
                ("romanization", &mut l.romanization),
            ] {
                *dest = versions
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|v| v["kind"] == kind)
                    .flat_map(|v| v["rows"].as_array().into_iter().flatten())
                    .find(|r| r["time_ms"].as_u64() == Some(start))
                    .map(|r| text(r, "text"))
                    .unwrap_or_default();
            }
            doc.lines.push(l);
        }
        return Ok(doc.render(crate::lyrics::Output::Ttml));
    }
    Ok(["ttml", "lyrics", "lrc"]
        .into_iter()
        .find_map(|k| x[k].as_str())
        .unwrap_or_default()
        .into())
}

async fn kuwo_detail(id: &str) -> Result<Value> {
    static G: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
    let mut last = G.lock().await;
    for attempt in 0..2 {
        if let Some(time) = *last {
            tokio::time::sleep(Duration::from_millis(2500).saturating_sub(time.elapsed())).await;
        }
        *last = Some(Instant::now());
        let v = get(
            "https://m.kuwo.cn/newh5/singles/songinfoandlrc",
            &[("musicId", id.into())],
        )
        .await;
        if let Ok(v) = v
            && v["data"]["lrclist"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        {
            return Ok(v);
        }
        if attempt == 1 {
            bail!("酷我暂未返回歌词，可能是限频或该曲目无歌词");
        }
    }
    bail!("酷我歌词不可用")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn soda_and_lrcshare_word_payloads_keep_original_time() {
        let normalized = normalize_soda("[1000,500]<0,200,0>你<200,300,0>好");
        let d = crate::lyrics::Document::parse(&normalized);
        assert_eq!(d.lines[0].words[1].start, 1200);
        let payload = serde_json::json!({"lyric_lines":{"versions":[{"kind":"original","rows":[{"time_ms":1000,"end_ms":1500,"text":"<0:200>你<200:300>好"}]},{"kind":"translation","rows":[{"time_ms":1000,"text":"Hello"}]}]}});
        let text = lrcshare_lyrics(&payload).unwrap();
        let actual = crate::lyrics::parse_ttml(&text).unwrap();
        assert_eq!(actual.lines[0].words[1].end, 1500);
        assert_eq!(actual.lines[0].translation, "Hello");
        let offsets = serde_json::json!({"lyric_lines":{"versions":[{"kind":"original","rows":[{"time_ms":1000,"end_ms":2000,"text":"<0>你<400>好"}]}]}});
        let d = crate::lyrics::Document::parse(&lrcshare_lyrics(&offsets).unwrap());
        assert_eq!(d.lines[0].words[0].end, 1400);
        assert_eq!(d.lines[0].words[1].end, 2000);
    }

    #[tokio::test]
    #[ignore = "explicit online check; public catalog/lyrics only, no music downloads, no credentials"]
    async fn online_source_diagnostics() {
        for source in [1usize, 2, 5, 6, 7, 8, 9] {
            let query = if source == 7 {
                "Coldplay Yellow"
            } else {
                "周杰伦 晴天"
            };
            match crate::tag_sources::search(source, query).await {
                Ok(songs) => {
                    eprintln!(
                        "{}: {} candidates",
                        crate::tag_sources::SOURCES[source],
                        songs.len()
                    );
                    if let Some(s) = songs.first() {
                        let m = metadata(s, TrackMetadata::default()).await;
                        eprintln!(
                            "  metadata: {}",
                            match &m {
                                Ok(_) => "ok".to_owned(),
                                Err(e) => format!("{e:#}"),
                            }
                        );
                        if source != 7 {
                            match if source == 1 {
                                qq_word_lyrics(s).await
                            } else {
                                crate::tag_sources::lyrics(s).await
                            } {
                                Ok(b) => {
                                    eprintln!("  lyric bytes: {}", b.original.len() + b.line.len())
                                }
                                Err(e) => eprintln!("  lyrics: {e}"),
                            }
                        }
                    }
                }
                Err(e) => eprintln!("{}: {e}", crate::tag_sources::SOURCES[source]),
            }
        }
    }
}
