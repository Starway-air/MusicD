//! Independent clients for public metadata/lyric protocols, informed by LDDC and Music Tag Web.
use crate::{
    domain::{LyricCandidate, Song},
    matching,
    provider::ChkszProvider,
    settings::AppSettings,
};
use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::StreamExt;
use md5::{Digest, Md5};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::Read,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
type ResponseCache = HashMap<String, (Instant, Value)>;
fn cache() -> &'static Mutex<ResponseCache> {
    static CACHE: OnceLock<Mutex<ResponseCache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}
pub const SOURCES: [&str; 11] = [
    "网易云",
    "QQ 音乐",
    "酷狗",
    "LRCLIB",
    "ChKSz",
    "酷我",
    "Apple Music / iTunes",
    "MusicBrainz",
    "汽水音乐",
    "AMLL TTML DB",
    "LrcShare",
];
pub const PLATFORMS: [&str; 11] = [
    "netease",
    "qq",
    "kugou",
    "lrclib",
    "chksz",
    "kuwo",
    "apple",
    "musicbrainz",
    "soda",
    "amll",
    "lrcshare",
];
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("MusicDesk/0.1 (desktop tagger)")
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("tag HTTP client")
    })
}
static REQUESTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
pub(crate) async fn get(url: &str, query: &[(&str, String)]) -> Result<Value> {
    let key = format!("{url}:{}", serde_json::to_string(query)?);
    if let Some(value) = cache().lock().ok().and_then(|c| {
        c.get(&key)
            .filter(|(time, _)| time.elapsed() < Duration::from_secs(300))
            .map(|(_, v)| v.clone())
    }) {
        return Ok(value);
    }
    let _permit = REQUESTS.acquire().await?;
    let mut params = query.to_vec();
    let mut request = client().get(url).header("Referer", "https://y.qq.com/");
    if url.starts_with("https://lyrics.kugou.com/") {
        params.extend([("appid", "3116".into()), ("clientver", "11070".into())]);
        params.sort_by_key(|(k, _)| *k);
        const SALT: &str = "LnT6xpN3khm36zse0QzvmgTZ3waWdRSA";
        let canonical = params
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<String>();
        let signature = format!("{:x}", Md5::digest(format!("{SALT}{canonical}{SALT}")));
        params.push(("signature", signature));
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis()
            .to_string();
        request = request
            .header("User-Agent", "Android14-1070-11070-201-0-Lyric-wifi")
            .header("KG-Rec", "1")
            .header("KG-RC", "1")
            .header("KG-CLIENTTIMEMS", &time)
            .header("mid", format!("{:x}", Md5::digest(time)));
    }
    if url.contains("qishui.com") {
        request = request.header(
            "User-Agent",
            "com.luna.music/100198030 (Linux; U; Android 15; zh_CN_#Hans;tt-ok/3.12.13.19)",
        );
    }
    if url.contains("douyin.com") {
        request = request.header("User-Agent","Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 Version/16.6 Mobile/15E148 Safari/604.1");
    }
    if url.contains("kuwo") {
        request = request.header("Referer", "https://kuwo.cn");
    }
    let r = request.query(&params).send().await?.error_for_status()?;
    const LIMIT: usize = 2 * 1024 * 1024;
    if r.content_length().is_some_and(|n| n > LIMIT as u64) {
        bail!("来源响应过大")
    }
    let mut bytes = Vec::new();
    let mut chunks = r.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        if bytes.len() + chunk.len() > LIMIT {
            bail!("来源响应过大")
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes)?;
    if value["status"].as_i64() == Some(301) {
        bail!("来源限频，请稍后重试");
    }
    if let Ok(mut cache) = cache().lock() {
        if cache.len() >= 32 {
            cache.clear()
        }
        cache.insert(key, (Instant::now(), value.clone()));
    }
    Ok(value)
}

pub(crate) fn text(v: &Value, key: &str) -> String {
    v[key]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v[key].as_u64().map(|n| n.to_string()).unwrap_or_default())
}
pub(crate) fn names(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["name"].as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default()
}
pub async fn search(source: usize, keyword: &str) -> Result<Vec<Song>> {
    if source >= 5 {
        return crate::extra_sources::search(source, keyword).await;
    }
    let mut songs: Vec<Song> = match source {
        0 => {
            let v = get(
                "https://music.163.com/api/search/get",
                &[
                    ("s", keyword.into()),
                    ("type", "1".into()),
                    ("limit", "20".into()),
                ],
            )
            .await?;
            v["result"]["songs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| Song {
                    provider_id: "public-tags",
                    platform: "netease",
                    source_name: "网易云",
                    id: text(x, "id"),
                    title: text(x, "name"),
                    artist: names(&x["artists"]),
                    album: text(&x["album"], "name"),
                    duration_seconds: x["duration"].as_u64().map(|n| n / 1000),
                    cover_url: x["album"]["picUrl"].as_str().map(str::to_owned),
                })
                .collect()
        }
        1 => {
            let v = get(
                "https://c.y.qq.com/soso/fcgi-bin/client_search_cp",
                &[
                    ("w", keyword.into()),
                    ("format", "json".into()),
                    ("n", "20".into()),
                    ("p", "1".into()),
                ],
            )
            .await?;
            v["data"]["song"]["list"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| {
                    let mid = text(x, "albummid");
                    Song {
                        provider_id: "public-tags",
                        platform: "qq",
                        source_name: "QQ 音乐",
                        id: text(x, "songmid"),
                        title: text(x, "songname"),
                        artist: names(&x["singer"]),
                        album: text(x, "albumname"),
                        duration_seconds: x["interval"].as_u64(),
                        cover_url: (!mid.is_empty()).then(|| {
                            format!("https://y.qq.com/music/photo_new/T002R300x300M000{mid}.jpg")
                        }),
                    }
                })
                .collect()
        }
        2 => {
            let v = get(
                "https://mobiles.kugou.com/api/v3/search/song",
                &[
                    ("keyword", keyword.into()),
                    ("page", "1".into()),
                    ("pagesize", "20".into()),
                    ("format", "json".into()),
                ],
            )
            .await?;
            v["data"]["info"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| {
                    crate::extra_sources::remember_kugou(x);
                    Song {
                        provider_id: "public-tags",
                        platform: "kugou",
                        source_name: "酷狗",
                        id: text(x, "hash"),
                        title: text(x, "songname"),
                        artist: text(x, "singername"),
                        album: text(x, "album_name"),
                        duration_seconds: x["duration"].as_u64(),
                        cover_url: x["trans_param"]["union_cover"]
                            .as_str()
                            .map(|u| u.replace("{size}", "240").replace("http://", "https://")),
                    }
                })
                .collect()
        }
        3 => {
            let v = get("https://lrclib.net/api/search", &[("q", keyword.into())]).await?;
            v.as_array()
                .into_iter()
                .flatten()
                .take(20)
                .map(|x| Song {
                    provider_id: "public-tags",
                    platform: "lrclib",
                    source_name: "LRCLIB",
                    id: text(x, "id"),
                    title: text(x, "trackName"),
                    artist: text(x, "artistName"),
                    album: text(x, "albumName"),
                    duration_seconds: x["duration"].as_f64().map(|n| n as u64),
                    cover_url: None,
                })
                .collect()
        }
        _ => Vec::new(),
    };
    if source == 0 && !songs.is_empty() {
        let ids = format!(
            "[{}]",
            songs
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        if let Ok(detail) = get("https://music.163.com/api/song/detail", &[("ids", ids)]).await {
            for item in detail["songs"].as_array().into_iter().flatten() {
                if let Some(song) = songs.iter_mut().find(|s| s.id == text(item, "id")) {
                    song.cover_url = item["album"]["picUrl"].as_str().map(str::to_owned);
                }
            }
        }
    }
    Ok(songs)
}
/// How many tag sources are queried at the same time.
pub const SOURCE_BATCH: usize = 4;

pub async fn search_all(keyword: &str, settings: &AppSettings) -> Result<Vec<Song>> {
    search_all_stream(keyword, settings, None).await
}
pub async fn search_all_stream(
    keyword: &str,
    settings: &AppSettings,
    updates: Option<tokio::sync::mpsc::UnboundedSender<Vec<Song>>>,
) -> Result<Vec<Song>> {
    let mut songs = Vec::new();
    let mut success = false;
    // Keep the same concurrency ceiling as before, but do not make a whole
    // batch wait for its slowest source: a slow source must not gate the
    // sources that are still queued behind it.
    let indices = (0..SOURCES.len())
        .filter(|i| *i != 4)
        .filter(|i| settings.tag_sources.enabled(*i))
        .collect::<Vec<_>>();
    for_each_bounded(
        indices,
        SOURCE_BATCH,
        |index| search(index, keyword),
        |result| {
            let Ok(rows) = result else { return };
            if let Some(tx) = &updates {
                let _ = tx.send(rows.clone());
            }
            success = true;
            songs.extend(rows);
        },
    )
    .await;
    if !success {
        bail!("已启用的标签来源暂不可用，请检查网络或来源设置")
    }
    Ok(songs)
}

/// Runs `make` over `items` with at most `limit` futures in flight, reporting
/// each result as soon as it finishes.
///
/// Fixed-size batches keep the concurrency ceiling but make the slowest item of
/// a chunk gate every item of the next chunk. A sliding window keeps both
/// properties callers care about: bounded concurrency and no head-of-line
/// blocking.
async fn for_each_bounded<T, Fut, R>(
    items: Vec<T>,
    limit: usize,
    mut make: impl FnMut(T) -> Fut,
    mut on_result: impl FnMut(R),
) where
    Fut: std::future::Future<Output = R>,
{
    let mut jobs = futures_util::stream::iter(items)
        .map(&mut make)
        .buffer_unordered(limit.max(1));
    while let Some(result) = jobs.next().await {
        on_result(result);
    }
}
#[derive(Clone, Default)]
pub struct Bundle {
    pub original: String,
    pub line: String,
    pub translation: String,
    pub romanization: String,
}
fn decode(s: &str) -> String {
    STANDARD
        .decode(s)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
}
pub async fn lyrics(song: &Song) -> Result<Bundle> {
    if PLATFORMS[5..].contains(&song.platform) {
        return crate::extra_sources::lyrics(song).await;
    }
    match song.platform {
        "netease" => {
            let v = get(
                "https://music.163.com/api/song/lyric/v1",
                &[
                    ("id", song.id.clone()),
                    ("lv", "-1".into()),
                    ("yv", "-1".into()),
                    ("tv", "-1".into()),
                    ("rv", "-1".into()),
                    ("kv", "-1".into()),
                ],
            )
            .await?;
            Ok(Bundle {
                original: text(&v["yrc"], "lyric"),
                line: text(&v["lrc"], "lyric"),
                translation: text(&v["tlyric"], "lyric"),
                romanization: text(&v["romalrc"], "lyric"),
            })
        }
        "qq" => {
            if let Ok(bundle) = crate::extra_sources::qq_word_lyrics(song).await {
                return Ok(bundle);
            }
            let v = get(
                "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg",
                &[
                    ("songmid", song.id.clone()),
                    ("format", "json".into()),
                    ("g_tk", "5381".into()),
                    ("nobase64", "1".into()),
                ],
            )
            .await?;
            let parse = |k| {
                let t = text(&v, k);
                if t.contains('[') || t.contains('\n') {
                    t
                } else {
                    decode(&t)
                }
            };
            Ok(Bundle {
                line: parse("lyric"),
                translation: parse("trans"),
                ..Default::default()
            })
        }
        "kugou" => {
            let v = get(
                "https://lyrics.kugou.com/v1/search",
                &[
                    ("keyword", format!("{} - {}", song.artist, song.title)),
                    ("hash", song.id.clone()),
                    (
                        "duration",
                        (song.duration_seconds.unwrap_or(0) * 1000).to_string(),
                    ),
                    ("ver", "1".into()),
                    ("man", "no".into()),
                    ("lrctxt", "1".into()),
                    ("client", "mobi".into()),
                ],
            )
            .await?;
            let candidate = v["candidates"]
                .as_array()
                .and_then(|a| {
                    a.iter().find(|x| {
                        matching::similarity(&text(x, "song"), &song.title) >= 0.75
                            && (song.artist.is_empty()
                                || matching::similarity(&text(x, "singer"), &song.artist) >= 0.5)
                    })
                })
                .ok_or_else(|| anyhow::anyhow!("没有对应歌词"))?;
            let r = get(
                "https://lyrics.kugou.com/download",
                &[
                    ("id", text(candidate, "id")),
                    ("accesskey", text(candidate, "accesskey")),
                    ("fmt", "krc".into()),
                    ("charset", "utf8".into()),
                    ("client", "pc".into()),
                    ("ver", "1".into()),
                ],
            )
            .await?;
            let bytes = STANDARD.decode(text(&r, "content"))?;
            if r["contenttype"].as_u64() == Some(2) {
                return Ok(Bundle {
                    line: String::from_utf8(bytes)?,
                    ..Default::default()
                });
            }
            krc_bundle(&bytes)
        }
        "lrclib" => {
            let v = get(&format!("https://lrclib.net/api/get/{}", song.id), &[]).await?;
            Ok(Bundle {
                line: text(&v, "syncedLyrics"),
                ..Default::default()
            })
        }
        _ => Ok(Bundle::default()),
    }
}
pub(crate) fn krc_bundle(bytes: &[u8]) -> Result<Bundle> {
    if !bytes.starts_with(b"krc1") {
        bail!("无效 KRC 数据")
    }
    const KEY: [u8; 16] = [
        64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
    ];
    let decoded: Vec<_> = bytes[4..]
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % 16])
        .collect();
    let mut raw = String::new();
    flate2::read::ZlibDecoder::new(decoded.as_slice())
        .take(4 * 1024 * 1024)
        .read_to_string(&mut raw)?;
    let mut output = Vec::new();
    let mut translation = Vec::new();
    let mut romanization = Vec::new();
    for line in raw.lines() {
        if let Some(encoded) = line
            .strip_prefix("[language:")
            .and_then(|s| s.strip_suffix(']'))
        {
            if let Ok(v) = serde_json::from_str::<Value>(&decode(encoded)) {
                for block in v["content"].as_array().into_iter().flatten() {
                    let dest = if block["type"].as_u64() == Some(1) {
                        &mut translation
                    } else {
                        &mut romanization
                    };
                    for row in block["lyricContent"].as_array().into_iter().flatten() {
                        dest.push(
                            row.as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .collect::<Vec<_>>()
                                        .join("")
                                })
                                .unwrap_or_default(),
                        )
                    }
                }
            }
            continue;
        }
        let Some(close) = line.find(']') else {
            continue;
        };
        let Some((start, duration)) = line.get(1..close).and_then(|s| s.split_once(',')) else {
            continue;
        };
        let (Ok(start), Ok(duration)) = (start.parse::<u64>(), duration.parse::<u64>()) else {
            continue;
        };
        let mut rest = &line[close + 1..];
        let mut content = String::new();
        while let Some(after) = rest.strip_prefix('<') {
            let Some(end) = after.find('>') else { break };
            let token = &after[..end];
            let tail = &after[end + 1..];
            let next = tail.find('<').unwrap_or(tail.len());
            let word = &tail[..next];
            if let Some(offset) = token.split(',').next().and_then(|v| v.parse::<u64>().ok()) {
                content.push_str(&format!("<{}>{word}", stamp(start + offset)))
            }
            rest = &tail[next..];
        }
        content.push_str(&format!("<{}>", stamp(start.saturating_add(duration))));
        output.push(format!("[{}]{content}", stamp(start)));
    }
    let aux = |rows: Vec<String>| {
        rows.into_iter()
            .zip(output.iter())
            .map(|(text, original)| {
                format!(
                    "{}{}",
                    original
                        .split(']')
                        .next()
                        .unwrap_or("[00:00.000")
                        .to_owned()
                        + "]",
                    text
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(Bundle {
        original: output.join("\n"),
        translation: aux(translation),
        romanization: aux(romanization),
        ..Default::default()
    })
}
fn stamp(ms: u64) -> String {
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
fn clean_track(text: &str) -> String {
    text.lines()
        .filter_map(|line| {
            if line.starts_with('{') {
                let v: Value = serde_json::from_str(line).ok()?;
                let t = v["t"].as_u64()?;
                let words = v["c"]
                    .as_array()?
                    .iter()
                    .filter_map(|v| v["tx"].as_str())
                    .collect::<String>();
                return Some(format!("[{}]{words}", stamp(t)));
            }
            Some(line.to_owned())
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn compose(bundle: &Bundle, settings: &AppSettings) -> String {
    let base = if settings.lyric_prefer_word && !bundle.original.trim().is_empty() {
        &bundle.original
    } else if !bundle.line.trim().is_empty() {
        &bundle.line
    } else {
        &bundle.original
    };
    if base.trim().is_empty() {
        return String::new();
    }
    if base.trim_start().starts_with('<')
        && let Ok(mut doc) = crate::lyrics::parse_ttml(base)
    {
        for l in &mut doc.lines {
            if !settings.lyric_translation {
                l.translation.clear();
            }
            if !settings.lyric_romanization {
                l.romanization.clear();
            }
        }
        return if settings.lyric_prefer_word {
            doc.render(crate::lyrics::Output::Ttml)
        } else {
            doc.render_lines()
        };
    }
    let base = clean_track(base);
    let auxiliary = [
        (settings.lyric_translation, &bundle.translation),
        (settings.lyric_romanization, &bundle.romanization),
    ];
    if !auxiliary
        .iter()
        .any(|(enabled, t)| *enabled && !t.trim().is_empty())
    {
        return base;
    }
    let mut doc = crate::lyrics::Document::parse(&base);
    for (kind, (enabled, track)) in auxiliary.into_iter().enumerate() {
        if !enabled || track.trim().is_empty() {
            continue;
        }
        let secondary = crate::lyrics::Document::parse(&clean_track(track));
        for line in &mut doc.lines {
            if let Some(time) = line.time_ms {
                let closest = secondary
                    .lines
                    .iter()
                    .filter_map(|l| l.time_ms)
                    .min_by_key(|t| t.abs_diff(time))
                    .filter(|t| t.abs_diff(time) <= 250);
                let texts = secondary
                    .lines
                    .iter()
                    .filter(|l| closest.is_some() && l.time_ms == closest)
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" / ");
                if kind == 0 {
                    line.translation = texts;
                } else {
                    line.romanization = texts;
                }
            }
        }
    }
    if doc.word_sync && settings.lyric_prefer_word {
        doc.render(crate::lyrics::Output::Ttml)
    } else {
        doc.render_lines()
    }
}

pub async fn selected_lyrics(
    song: &Song,
    settings: &AppSettings,
    provider: &crate::provider::ChkszProvider,
) -> Result<String> {
    if song.provider_id == "lyrico" {
        return crate::plugins::selected_lyrics(song, settings).await;
    }
    if song.provider_id == "chksz" {
        let b = chksz_bundle(provider.lyrics(song).await?);
        let text = compose(&b, settings);
        if text.is_empty() {
            bail!("此候选没有可用歌词")
        }
        return Ok(text);
    }
    let b = lyrics(song).await?;
    let text = compose(&b, settings);
    if text.is_empty() {
        bail!("此候选没有可用的同步歌词")
    }
    Ok(text)
}

fn chksz_bundle(rows: Vec<LyricCandidate>) -> Bundle {
    let mut bundle = Bundle::default();
    for row in rows {
        if row.translated {
            bundle.translation = row.text;
        } else if row.word_synchronized {
            bundle.original = row.text;
        } else {
            bundle.line = row.text;
        }
    }
    bundle
}

fn has_native_id(song: &Song) -> bool {
    let id = song.id.trim();
    !id.is_empty() && !id.starts_with('{')
}

fn is_reusable_native_song(song: &Song, source: usize) -> bool {
    source != 2
        && song.provider_id == "public-tags"
        && PLATFORMS.get(source) == Some(&song.platform)
        && has_native_id(song)
}

fn chksz_lyric_song(song: &Song) -> Option<Song> {
    if song.platform != "netease" {
        return None;
    }
    if let Some((platform, id)) = matching::extract_lx_native_id(song)
        && platform == "netease"
    {
        return Some(Song { id, ..song.clone() });
    }
    (matches!(song.provider_id, "chksz" | "public-tags") && has_native_id(song))
        .then(|| song.clone())
}

fn rank_lyric_candidates(song: &Song, candidates: Vec<Song>) -> Vec<Song> {
    let mut ranked: Vec<_> = candidates
        .into_iter()
        .filter(has_native_id)
        .filter_map(|candidate| {
            matching::song_match_score(song, &candidate).map(|score| (candidate, score))
        })
        .collect();
    ranked.sort_by(|left, right| right.1.total_cmp(&left.1));
    ranked.into_iter().map(|(candidate, _)| candidate).collect()
}

fn has_synchronized_text(text: &str) -> bool {
    crate::lyrics::Document::parse(text)
        .lines
        .iter()
        .any(|line| line.time_ms.is_some() && !line.text.trim().is_empty())
}

async fn fetch_synchronized_lyrics(
    song: &Song,
    settings: &AppSettings,
    chksz: Option<&ChkszProvider>,
) -> Option<String> {
    let bundle = match chksz {
        Some(provider) => chksz_bundle(provider.lyrics(song).await.ok()?),
        None => lyrics(song).await.ok()?,
    };
    let text = compose(&bundle, settings);
    has_synchronized_text(&text).then_some(text)
}

async fn best_from_source(
    source: usize,
    song: &Song,
    query: &str,
    settings: &AppSettings,
    provider: Option<&ChkszProvider>,
) -> Option<String> {
    let (search_source, chksz, native) = if source == 4 {
        (0, Some(provider?), chksz_lyric_song(song))
    } else {
        (
            source,
            None,
            is_reusable_native_song(song, source).then(|| song.clone()),
        )
    };
    if let Some(native) = &native
        && let Some(text) = fetch_synchronized_lyrics(native, settings, chksz).await
    {
        return Some(text);
    }
    let mut rows = search(search_source, query).await.ok()?;
    if let Some(native) = &native {
        rows.retain(|candidate| candidate.id != native.id);
    }
    for candidate in rank_lyric_candidates(song, rows).into_iter().take(3) {
        if let Some(text) = fetch_synchronized_lyrics(&candidate, settings, chksz).await {
            return Some(text);
        }
    }
    None
}

/// Format preference takes priority, then source order. Auxiliary tracks never replace original.
pub async fn best(
    song: &Song,
    settings: &AppSettings,
    provider: Option<&crate::provider::ChkszProvider>,
) -> Result<String> {
    let query = matching::song_search_query(song);
    let jobs = settings
        .lyric_sources
        .order()
        .into_iter()
        .filter(|i| *i < SOURCES.len() && *i != 7 && settings.lyric_sources.enabled(*i))
        .map(|source| {
            let query = &query;
            async move {
                best_from_source(source, song, query, settings, provider)
                    .await
                    .map(|text| (source, text))
            }
        });
    let (plugin, public) = tokio::join!(
        crate::plugins::best_lyrics_ranked(song, settings),
        futures_util::future::join_all(jobs)
    );
    let plugin = plugin.ok();
    let mut best_rank = plugin.as_ref().map_or(usize::MAX, |(_, r)| *r);
    let mut best = plugin.map(|(t, _)| t);
    let mut best_word = best
        .as_ref()
        .is_some_and(|t| crate::lyrics::Document::parse(t).word_sync);
    for (source, text) in public.into_iter().flatten() {
        let rank = crate::plugins::source_rank(
            "getLyrics",
            &settings.lyric_sources.order(),
            &crate::plugins::builtin_key(source),
        );
        let word = crate::lyrics::Document::parse(&text).word_sync;
        if best.is_none()
            || (settings.lyric_prefer_word && word && !best_word)
            || (!settings.lyric_prefer_word && !word && best_word)
            || (word == best_word && rank < best_rank)
        {
            best = Some(text);
            best_word = word;
            best_rank = rank;
        }
    }
    best.ok_or_else(|| anyhow::anyhow!("已启用来源没有匹配的同步歌词"))
}
pub async fn enrich_metadata(
    song: &Song,
    m: crate::library::TrackMetadata,
) -> Result<crate::library::TrackMetadata> {
    crate::extra_sources::metadata(song, m).await
}
pub(crate) async fn kugou_detail_request(
    path: &str,
    tid: &str,
    id_key: &str,
    id: u64,
    fields: &str,
) -> Result<Value> {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs()
        .to_string();
    let mid = format!("{:x}", Md5::digest(&time));
    let mut params = vec![
        ("dfid", "-".to_owned()),
        ("mid", mid.clone()),
        ("uuid", "-".into()),
        ("appid", "1005".into()),
        ("clientver", "20489".into()),
        ("clienttime", time.clone()),
    ];
    params.sort_by_key(|(k, _)| *k);
    let mut entity = serde_json::Map::new();
    entity.insert(id_key.into(), id.into());
    let mut body = serde_json::json!({"data":[entity],"fields":fields});
    if path == "albums" {
        body["is_buy"] = 0.into();
    }
    let body = body.to_string();
    let canonical = params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<String>();
    const SALT: &str = "OIlwieks28dk2k092lksi2UIkp";
    params.push((
        "signature",
        format!(
            "{:x}",
            Md5::digest(format!("{SALT}{canonical}{body}{SALT}"))
        ),
    ));
    let _permit = REQUESTS.acquire().await?;
    let r = client()
        .post(format!("https://gateway.kugou.com/kmr/v2/{path}"))
        .query(&params)
        .header("Content-Type", "application/json")
        .header("x-router", "openapi.kugou.com")
        .header("KG-TID", tid)
        .header("dfid", "-")
        .header("mid", mid)
        .header("clienttime", time)
        .header(
            "User-Agent",
            "Android15-1070-11083-46-0-DiscoveryDRADProtocol-wifi",
        )
        .body(body)
        .send()
        .await?
        .error_for_status()?;
    let v: Value = serde_json::from_str(&bounded_text(r, 2 * 1024 * 1024).await?)?;
    if v["error_code"].as_i64().is_some_and(|n| n != 0) {
        bail!("酷狗详情请求失败");
    }
    Ok(v)
}
pub(crate) async fn get_text(url: &str, limit: usize) -> Result<String> {
    let permit = REQUESTS.acquire().await?;
    let mut request = client().get(url).header("Referer", "https://y.qq.com/");
    if url.contains("douyin.com") {
        request=request.header("User-Agent","Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 Version/16.6 Mobile/15E148 Safari/604.1");
    }
    let response = request
        .timeout(Duration::from_secs(
            if url.contains("raw.githubusercontent.com") {
                4
            } else {
                12
            },
        ))
        .send()
        .await;
    let result = match response {
        Ok(r) => match r.error_for_status() {
            Ok(r) => bounded_text(r, limit).await,
            Err(e) => Err(e.into()),
        },
        Err(e) => Err(e.into()),
    };
    drop(permit);
    if result.is_ok() {
        return result;
    }
    if let Some(path) =
        url.strip_prefix("https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/")
    {
        if path.contains("..") {
            bail!("无效 AMLL 路径");
        }
        let value = get(
            &format!("https://api.github.com/repos/amll-dev/amll-ttml-db/contents/{path}"),
            &[],
        )
        .await?;
        let data = if let Some(c) = value["content"].as_str().filter(|s| !s.is_empty()) {
            c.to_owned()
        } else {
            let sha = value["sha"]
                .as_str()
                .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(|| anyhow::anyhow!("AMLL API 缺少内容"))?;
            let permit = REQUESTS.acquire().await?;
            let r = client()
                .get(format!(
                    "https://api.github.com/repos/amll-dev/amll-ttml-db/git/blobs/{sha}"
                ))
                .timeout(Duration::from_secs(60))
                .send()
                .await?
                .error_for_status()?;
            let raw = bounded_text(r, limit.saturating_mul(2)).await?;
            drop(permit);
            let v: Value = serde_json::from_str(&raw)?;
            v["content"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("AMLL blob 缺少内容"))?
                .to_owned()
        };
        let bytes = STANDARD.decode(data.lines().collect::<String>())?;
        if bytes.len() > limit {
            bail!("AMLL 响应过大");
        }
        return Ok(String::from_utf8(bytes)?);
    }
    result
}

async fn bounded_text(r: reqwest::Response, limit: usize) -> Result<String> {
    if r.content_length().is_some_and(|n| n > limit as u64) {
        bail!("来源响应过大");
    }
    let mut bytes = Vec::new();
    let mut chunks = r.bytes_stream();
    while let Some(c) = chunks.next().await {
        let c = c?;
        if bytes.len() + c.len() > limit {
            bail!("来源响应过大");
        }
        bytes.extend_from_slice(&c);
    }
    Ok(String::from_utf8(bytes)?)
}
pub(crate) async fn get_authenticated(
    url: &str,
    q: &[(&str, String)],
    key: &str,
    session: Option<&str>,
) -> Result<Value> {
    let parsed = reqwest::Url::parse(url)?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("api.lrcshare.com") {
        bail!("无效凭据目标");
    }
    let _permit = REQUESTS.acquire().await?;
    // Credentials must never follow a server redirect to another host.
    static AUTH: OnceLock<reqwest::Client> = OnceLock::new();
    let auth = AUTH.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("MusicDesk/0.1 (desktop tagger)")
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(12))
            .build()
            .expect("TLS client")
    });
    let mut request = auth.get(parsed).header("X-API-Key", key).query(q);
    if let Some(session) = session {
        request = request.header("X-LrcShare-Session", session);
    }
    let r = request.send().await?.error_for_status()?;
    let value: Value = serde_json::from_str(&bounded_text(r, 2 * 1024 * 1024).await?)?;
    if value["code"].as_i64().is_some_and(|code| code != 200) {
        bail!("LrcShare 拒绝请求，请检查自己的凭据或稍后重试");
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public_song() -> Song {
        Song {
            provider_id: "public-tags",
            platform: "netease",
            source_name: "网易云",
            id: "12345".into(),
            title: "晴天".into(),
            artist: "甲 / 乙".into(),
            album: String::new(),
            duration_seconds: Some(200),
            cover_url: None,
        }
    }

    #[test]
    fn only_native_public_ids_can_bypass_lyrics_search_except_kugou() {
        let mut song = public_song();
        assert!(is_reusable_native_song(&song, 0));
        assert!(!is_reusable_native_song(&song, 1));
        song.platform = "qq";
        song.id = "qq-mid".into();
        assert!(is_reusable_native_song(&song, 1));
        song.platform = "kugou";
        song.id = "kugou-hash".into();
        assert!(!is_reusable_native_song(&song, 2));

        song.platform = "netease";
        song.id = r#"  {"plugin":"lx.test","id":"12345","platform":"netease"}"#.into();
        assert!(!is_reusable_native_song(&song, 0));
        song.provider_id = "lx";
        assert!(!is_reusable_native_song(&song, 0));
        assert_eq!(chksz_lyric_song(&song).unwrap().id, "12345");
        song.id = "12345".into();
        assert!(!is_reusable_native_song(&song, 0));
        assert!(chksz_lyric_song(&song).is_none());
        song.provider_id = "local";
        song.id.clear();
        assert!(!is_reusable_native_song(&song, 0));
        assert!(chksz_lyric_song(&song).is_none());
        song.provider_id = "public-tags";
        assert!(!is_reusable_native_song(&song, 0));
    }

    #[test]
    fn lyrics_ranking_accepts_title_suffix_and_artist_separators_and_rejects_wrong_duration() {
        let song = public_song();
        let variant = Song {
            id: "variant".into(),
            title: "晴天 (Live)".into(),
            artist: "乙、甲".into(),
            ..song.clone()
        };
        let wrong_duration = Song {
            id: "wrong-duration".into(),
            duration_seconds: Some(216),
            ..song.clone()
        };
        let wrong_artist = Song {
            id: "wrong-artist".into(),
            artist: "丙".into(),
            ..song.clone()
        };
        let rows = rank_lyric_candidates(
            &song,
            vec![variant, wrong_duration, wrong_artist, song.clone()],
        );
        let ids: Vec<_> = rows.iter().map(|candidate| candidate.id.as_str()).collect();
        assert_eq!(ids, ["12345", "variant"]);
        assert_eq!(matching::song_search_query(&song), "晴天 甲 乙");
        let unknown_artist = Song {
            artist: " 未知歌手 ".into(),
            ..song.clone()
        };
        assert_eq!(matching::song_search_query(&unknown_artist), "晴天");
        assert!(matching::song_match_score(&unknown_artist, &song).is_some());
    }

    #[test]
    fn untimed_or_empty_lyrics_do_not_stop_the_candidate_search() {
        assert!(!has_synchronized_text(""));
        assert!(!has_synchronized_text("lyrics without timing"));
        assert!(!has_synchronized_text("[00:01.000]"));
        assert!(has_synchronized_text("[00:01.000]可用歌词"));
    }

    #[test]
    fn auxiliary_tracks_are_optional_and_word_format_is_configurable() {
        let b = Bundle {
            original: "[0,100](0,100,0)word".into(),
            line: "[00:00.00]line".into(),
            translation: "[00:00.00]翻译".into(),
            romanization: "[00:00.00]roma".into(),
        };
        let mut s = AppSettings::default();
        assert!(compose(&b, &s).contains("word"));
        assert!(compose(&b, &s).contains("翻译"));
        assert!(!compose(&b, &s).contains("roma"));
        s.lyric_prefer_word = false;
        s.lyric_translation = false;
        s.lyric_romanization = true;
        let t = compose(&b, &s);
        assert!(t.contains("line"));
        assert!(!t.contains("翻译"));
        assert!(t.contains("roma"));
    }
    #[test]
    fn translated_word_lyrics_have_a_monotonic_timeline_and_preserve_words() {
        let b = Bundle {
            original: "[1000,500](1000,500,0)一\n[3000,500](3000,500,0)二".into(),
            translation: "[00:01.000]one\n[00:03.000]two".into(),
            ..Default::default()
        };
        let out = compose(&b, &AppSettings::default());
        let d = crate::lyrics::Document::parse(&out);
        assert_eq!(d.lines[0].words[0].start, 1000);
        assert_eq!(d.lines[0].words[0].end, 1500);
        assert_eq!(d.lines[0].translation, "one");
        assert_eq!(d.lines.len(), 2);
        assert!(crate::lyrics::validate_source(&out).is_ok());
    }
    #[test]
    fn krc_payload_round_trips_with_word_timing() {
        use std::io::Write;
        let raw = b"[1000,1000]<0,400,0>one<400,600,0>two";
        let mut zip = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        zip.write_all(raw).unwrap();
        let compressed = zip.finish().unwrap();
        let key = [
            64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
        ];
        let mut bytes = b"krc1".to_vec();
        bytes.extend(compressed.iter().enumerate().map(|(i, b)| b ^ key[i % 16]));
        let b = krc_bundle(&bytes).unwrap();
        assert_eq!(
            b.original,
            "[00:01.000]<00:01.000>one<00:01.400>two<00:02.000>"
        );
        assert!(crate::lyrics::validate_source(&b.original).is_ok());
    }
    #[tokio::test]
    #[ignore = "explicit online protocol check; no API key, downloads or writes"]
    async fn public_protocol_smoke() {
        for (source, name) in SOURCES.iter().enumerate().take(4) {
            let query = if source == 3 {
                "Coldplay Yellow"
            } else {
                "路口 张震岳"
            };
            let songs = search(source, query).await.unwrap();
            assert!(
                !songs.is_empty(),
                "{} search returned no songs",
                SOURCES[source]
            );
            let chosen = songs
                .iter()
                .find(|s| s.title == "路口")
                .unwrap_or(&songs[0]);
            let bundle = lyrics(chosen).await.unwrap();
            let text = compose(&bundle, &AppSettings::default());
            assert!(!text.is_empty(), "{} no lyric", SOURCES[source]);
            crate::lyrics::validate_source(&text).unwrap();
            eprintln!(
                "{}: {} candidates, cover={}, word={}",
                name,
                songs.len(),
                chosen.cover_url.is_some(),
                crate::lyrics::Document::parse(&text).word_sync
            );
        }
    }
    #[test]
    fn auxiliary_track_without_original_is_not_a_match() {
        assert!(
            compose(
                &Bundle {
                    translation: "translated".into(),
                    ..Default::default()
                },
                &AppSettings::default()
            )
            .is_empty()
        );
    }

    #[tokio::test]
    async fn bounded_fanout_keeps_the_ceiling_without_batching() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let finished = Arc::new(Mutex::new(Vec::new()));
        let (active_in, peak_in, finished_in) = (active.clone(), peak.clone(), finished.clone());
        let items = vec![(0u64, 120u64), (1, 5), (2, 5), (3, 5)];
        for_each_bounded(
            items,
            2,
            move |(id, delay)| {
                let active = active_in.clone();
                let peak = peak_in.clone();
                async move {
                    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(current, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    id
                }
            },
            move |id| finished_in.lock().unwrap().push(id),
        )
        .await;
        assert!(peak.load(Ordering::SeqCst) <= 2);
        let finished = finished.lock().unwrap().clone();
        let position = |id: u64| finished.iter().position(|item| *item == id).unwrap();
        assert!(position(2) < position(0), "completion order: {finished:?}");
    }
}
