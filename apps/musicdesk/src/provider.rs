use anyhow::{Context, Result, bail};
use futures_util::future::join_all;
use reqwest::{Client, StatusCode, Url, header::RETRY_AFTER};
use serde_json::Value;
use tokio::time::{Duration, sleep};

use crate::domain::{DownloadDescriptor, LyricCandidate, Song, qualities_for};

static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
static API_REQUESTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

const API_ROOT: &str = "https://api.chksz.com";
const PLATFORMS: [&str; 3] = ["netease", "qq", "kugou"];

#[derive(Clone)]
pub struct ChkszProvider {
    client: Client,
    api_key: String,
}

#[derive(Debug)]
pub struct QualityUnavailable(pub String);
impl std::fmt::Display for QualityUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for QualityUnavailable {}

/// Compare source-reported quality with the requested tier; file size is never evidence.
fn validate_quality(json: &Value, requested: &str, format: &str) -> Result<()> {
    let reported = find_string(json, &["level", "quality", "qualityId", "quality_id"])
        .map(|value| value.to_ascii_lowercase());
    let aliases = |tier: &str| {
        match tier {
            "standard" => "128k",
            "exhigh" => "320k",
            "lossless" => "flac",
            "jymaster" => "master",
            _ => tier,
        }
        .to_owned()
    };
    if let Some(reported) = &reported
        && qualities_for("netease")
            .iter()
            .chain(qualities_for("qq"))
            .any(|q| q.id == reported)
        && aliases(reported) != aliases(requested)
    {
        return Err(QualityUnavailable(format!("所选音质不可用，来源实际返回 {reported}")).into());
    }
    let format = format.to_ascii_lowercase();
    let lossless = ["flac", "alac", "wav", "aiff"].contains(&format.as_str());
    if ["lossless", "flac", "hires", "master", "jymaster"].contains(&requested) && !lossless {
        return Err(QualityUnavailable(format!(
            "所选音质不可用，来源实际返回 {}",
            format.to_uppercase()
        ))
        .into());
    }
    let bitrate =
        find_number(json, &["bitrate", "br"]).map(|n| if n < 10000 { n * 1000 } else { n });
    if ["exhigh", "320k"].contains(&requested) && !lossless && bitrate.is_some_and(|n| n < 300000) {
        return Err(QualityUnavailable("来源实际返回低于 320 kbps 的音频".into()).into());
    }
    let explicitly_verified = reported
        .as_deref()
        .is_some_and(|r| aliases(r) == aliases(requested));
    if ["hires", "master", "jymaster", "jyeffect", "sky"].contains(&requested)
        && !explicitly_verified
    {
        let high_resolution = find_number(json, &["sampleRate", "sample_rate", "samplerate"])
            .is_some_and(|n| n > 48000)
            || find_number(json, &["bitDepth", "bit_depth", "bitsPerSample"])
                .is_some_and(|n| n >= 24);
        if requested != "hires" || !high_resolution {
            bail!("来源未提供可验证的音质信息，暂不能确认该档音质");
        }
    }
    if ["exhigh", "320k"].contains(&requested)
        && !lossless
        && bitrate.is_none()
        && !explicitly_verified
    {
        bail!("来源未提供码率，暂不能确认 320 kbps 音质");
    }
    Ok(())
}

impl ChkszProvider {
    pub fn has_key(&self) -> bool {
        !self.api_key.is_empty()
    }
    pub fn new(api_key: String) -> Result<Self> {
        let client = if let Some(client) = CLIENT.get() {
            client.clone()
        } else {
            let client = Client::builder()
                .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(12))
                .timeout(Duration::from_secs(45))
                .build()?;
            let _ = CLIENT.set(client.clone());
            client
        };
        Ok(Self { client, api_key })
    }

    pub async fn search_all(&self, keyword: &str) -> Result<(Vec<Song>, Vec<String>)> {
        self.search_enabled(keyword, [true; 3]).await
    }

    pub async fn search_enabled(
        &self,
        keyword: &str,
        enabled: [bool; 3],
    ) -> Result<(Vec<Song>, Vec<String>)> {
        let keyword = keyword.trim();
        if keyword.is_empty() || keyword.chars().count() > 100 {
            bail!("请输入 1 至 100 个字符的歌名或歌手");
        }

        let (plugin_result, results) = tokio::join!(
            crate::plugins::search_downloads(keyword, enabled),
            join_all(
                PLATFORMS
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| enabled[*i] && self.has_key())
                    .map(|(_, platform)| async move {
                        self.search(platform, keyword)
                            .await
                            .map_err(|error| format!("{}: {error}", source_name(platform)))
                    }),
            )
        );
        let mut plugin_songs = plugin_result.unwrap_or_default();

        let mut songs = Vec::new();
        let mut failures = Vec::new();
        for result in results {
            match result {
                Ok(items) => songs.extend(items),
                Err(error) => failures.push(error),
            }
        }
        songs.append(&mut plugin_songs);
        failures.extend(
            crate::plugins::catalog()
                .plugins
                .iter()
                .filter(|p| p.supports("musicUrl") && p.last_error.is_some())
                .map(|p| format!("{}：来源初始化暂不可用", p.name)),
        );
        songs.sort_by(|left, right| {
            left.platform
                .cmp(right.platform)
                .then_with(|| left.title.cmp(&right.title))
        });
        songs.dedup_by(|left, right| {
            left.provider_id == right.provider_id
                && left.platform == right.platform
                && left.id == right.id
        });
        Ok((songs, failures))
    }

    pub async fn search(&self, platform: &'static str, keyword: &str) -> Result<Vec<Song>> {
        let (path, params) = match platform {
            "netease" => (
                "/api/163_search",
                vec![
                    ("keyword", keyword.to_owned()),
                    ("limit", "30".into()),
                    ("offset", "0".into()),
                ],
            ),
            "qq" => (
                "/api/qq_music",
                vec![("msg", keyword.to_owned()), ("num", "30".into())],
            ),
            "kugou" => ("/api/kugou_music", vec![("msg", keyword.to_owned())]),
            _ => bail!("不支持的音乐平台"),
        };
        let json = self.get_json(path, params).await?;
        let rows = find_array(&json, &["list", "songs", "result", "data"])
            .context("接口没有返回歌曲列表")?;
        let songs = rows
            .iter()
            .filter_map(|item| map_song(platform, item))
            .collect::<Vec<_>>();
        Ok(songs)
    }

    pub async fn resolve(&self, song: &Song, quality_id: &str) -> Result<DownloadDescriptor> {
        if song.provider_id == "lx" {
            return crate::plugins::resolve(song, quality_id).await;
        }
        if !qualities_for(song.platform)
            .iter()
            .any(|quality| quality.id == quality_id)
        {
            bail!("该平台不支持所选音质");
        }
        let (path, params) = match song.platform {
            "netease" => (
                "/api/163_music",
                vec![
                    ("id", song.id.clone()),
                    ("level", quality_id.into()),
                    ("type", "json".into()),
                ],
            ),
            "qq" => (
                "/api/qq_music",
                vec![("mid", song.id.clone()), ("size", quality_id.into())],
            ),
            "kugou" => (
                "/api/kugou_music",
                vec![("id", song.id.clone()), ("size", quality_id.into())],
            ),
            _ => bail!("不支持的音乐平台"),
        };
        let json = self.get_json(path, params).await?;
        let url = find_string(&json, &["url", "play_url", "download_url"])
            .ok_or_else(|| QualityUnavailable("该歌曲暂不提供所选音质".into()))?;
        let parsed = Url::parse(&url).context("音乐源返回了无效下载地址")?;
        if !matches!(parsed.scheme(), "http" | "https") {
            bail!("下载地址必须使用 HTTP 或 HTTPS");
        }
        let format = find_string(&json, &["format", "type"])
            .or_else(|| {
                parsed
                    .path_segments()
                    .and_then(Iterator::last)
                    .and_then(|name| name.rsplit_once('.').map(|(_, ext)| ext.to_owned()))
            })
            .unwrap_or_else(|| "mp3".into());
        validate_quality(&json, quality_id, &format)?;
        let mut enriched = song.clone();
        enriched.title =
            find_string(&json, &["name", "songname", "title"]).unwrap_or(enriched.title);
        enriched.artist =
            find_string(&json, &["singer", "artist", "artists"]).unwrap_or(enriched.artist);
        enriched.album = find_string(&json, &["album", "albumname"]).unwrap_or(enriched.album);
        enriched.cover_url = find_string(&json, &["cover", "pic", "picUrl"]).or(enriched.cover_url);
        let embedded_lyrics = find_lyric(
            &json,
            &["yrc", "yrcContent", "wordLyric", "lrc", "lyric", "lyrics"],
        );
        Ok(DownloadDescriptor {
            url,
            format,
            song: enriched,
            size_bytes: find_size(&json),
            embedded_lyrics,
        })
    }

    pub async fn file_size(&self, descriptor: &DownloadDescriptor) -> Result<Option<u64>> {
        if descriptor.size_bytes.is_some() {
            return Ok(descriptor.size_bytes);
        }
        // A single bounded range request avoids waiting through both a slow HEAD and fallback.
        let response = self
            .client
            .get(&descriptor.url)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .timeout(std::time::Duration::from_millis(1500))
            .send()
            .await?;
        if response.status() == reqwest::StatusCode::PARTIAL_CONTENT {
            return Ok(response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|h| h.to_str().ok())
                .and_then(|h| h.rsplit_once('/'))
                .and_then(|(_, total)| total.parse().ok()));
        }
        Ok(response
            .status()
            .is_success()
            .then(|| response.content_length())
            .flatten())
    }

    pub async fn lyrics(&self, song: &Song) -> Result<Vec<LyricCandidate>> {
        if song.platform != "netease" {
            return Ok(Vec::new());
        }
        let json = self
            .get_json("/api/163_lyric", vec![("id", song.id.clone())])
            .await?;
        let mut result = Vec::new();
        if let Some(text) = find_lyric(&json, &["yrc", "yrcContent", "wordLyric"])
            && !text.trim().is_empty()
        {
            let word_synchronized = crate::domain::looks_word_synchronized(&text);
            result.push(LyricCandidate {
                text,
                word_synchronized,
                translated: false,
            });
        }
        if let Some(text) = find_lyric(&json, &["lrc", "lyric", "lyrics"])
            && !text.trim().is_empty()
        {
            result.push(LyricCandidate {
                text,
                word_synchronized: false,
                translated: false,
            });
        }
        if let Some(text) = find_lyric(&json, &["tlyric", "translatedLyric"])
            && !text.trim().is_empty()
        {
            result.push(LyricCandidate {
                text,
                word_synchronized: false,
                translated: true,
            });
        }
        Ok(result)
    }

    async fn get_json(&self, path: &str, params: Vec<(&str, String)>) -> Result<Value> {
        let url = format!("{API_ROOT}{path}");
        for attempt in 0..2 {
            let permit = API_REQUESTS.acquire().await?;
            let request = self
                .client
                .get(&url)
                .query(&params)
                .query(&[("apikey", &self.api_key)]);
            let response = request.send().await.context("无法连接 ChKSz 音乐服务")?;
            if response.status() == StatusCode::TOO_MANY_REQUESTS && attempt == 0 {
                let delay = response
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|header| header.to_str().ok())
                    .and_then(|text| text.parse::<u64>().ok())
                    .map(Duration::from_secs)
                    .unwrap_or(Duration::from_secs(2))
                    .min(Duration::from_secs(30));
                drop(permit);
                sleep(delay).await;
                continue;
            }
            let status = response.status();
            let body = response.text().await.context("读取音乐服务响应失败")?;
            if !status.is_success() {
                let message = serde_json::from_str::<Value>(&body)
                    .ok()
                    .and_then(|json| find_string(&json, &["msg", "message"]))
                    .unwrap_or_else(|| "请求音乐服务失败".into())
                    .replace(&self.api_key, "[已隐藏]");
                let message = match status.as_u16() {
                    401 => "API Key 无效，请检查设置".to_owned(),
                    402 => "API 额度已用完".to_owned(),
                    429 => "请求过于频繁，请稍后再试".to_owned(),
                    503 => "音乐服务暂不可用".to_owned(),
                    _ => format!("{message}（HTTP {}）", status.as_u16()),
                };
                bail!("{message}");
            }
            return serde_json::from_str(&body).context("音乐服务返回了无法识别的响应");
        }
        bail!("请求音乐服务失败")
    }
}

fn source_name(platform: &str) -> &'static str {
    match platform {
        "netease" => "网易云音乐",
        "qq" => "QQ 音乐",
        _ => "酷狗音乐",
    }
}

fn map_song(platform: &'static str, row: &Value) -> Option<Song> {
    let id = find_string(row, &["id", "mid", "songid", "songmid"])?;
    let title = find_string(row, &["name", "songname", "title"])?;
    let artist =
        find_string(row, &["singer", "artist", "artists"]).unwrap_or_else(|| "未知歌手".into());
    let album = find_string(row, &["albumname"])
        .or_else(|| {
            find_value(row, &["album"]).and_then(|value| find_string(value, &["name", "title"]))
        })
        .unwrap_or_default();
    let cover_url = find_string(row, &["cover", "pic", "picUrl"]);
    let duration_seconds = find_number(row, &["duration", "interval", "dt"])
        .map(|value| if value > 10000 { value / 1000 } else { value });
    Some(Song {
        provider_id: "chksz",
        platform,
        source_name: source_name(platform),
        id,
        title,
        artist,
        album,
        duration_seconds,
        cover_url,
    })
}

fn find_array<'a>(node: &'a Value, names: &[&str]) -> Option<&'a Vec<Value>> {
    match node {
        Value::Array(array) => Some(array),
        Value::Object(object) => {
            for name in names {
                if let Some(Value::Array(array)) = object.get(*name) {
                    return Some(array);
                }
            }
            object.values().find_map(|child| find_array(child, names))
        }
        _ => None,
    }
}

fn find_value<'a>(node: &'a Value, names: &[&str]) -> Option<&'a Value> {
    match node {
        Value::Object(object) => {
            for name in names {
                if let Some(value) = object.get(*name).filter(|value| !value.is_null()) {
                    return Some(value);
                }
            }
            object.values().find_map(|child| find_value(child, names))
        }
        _ => None,
    }
}

fn find_string(node: &Value, names: &[&str]) -> Option<String> {
    let value = find_value(node, names)?;
    match value {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Array(items) => {
            let artists = items
                .iter()
                .filter_map(|item| find_string(item, &["name", "title"]))
                .collect::<Vec<_>>();
            (!artists.is_empty()).then(|| artists.join(" / "))
        }
        _ => None,
    }
}

fn find_number(node: &Value, names: &[&str]) -> Option<u64> {
    let value = find_value(node, names)?;
    if let Some(number) = value.as_u64() {
        return Some(number);
    }
    let text = value.as_str()?;
    if let Some((minutes, seconds)) = text.split_once(':') {
        return Some(
            minutes
                .parse::<u64>()
                .ok()?
                .saturating_mul(60)
                .saturating_add(seconds.parse::<u64>().ok()?),
        );
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_nested_netease_search_response() {
        let json: Value = serde_json::from_str(r#"{"result":{"songs":[{"id":42,"name":"晴天","artists":[{"name":"周杰伦"}],"album":{"name":"叶惠美"},"dt":269000}]}}"#).unwrap();
        let row = find_array(&json, &["list", "songs", "data"])
            .unwrap()
            .first()
            .unwrap();
        let song = map_song("netease", row).unwrap();
        assert_eq!(song.id, "42");
        assert_eq!(song.artist, "周杰伦");
        assert_eq!(song.album, "叶惠美");
        assert_eq!(song.duration_text(), "04:29");
    }

    #[test]
    fn quality_validation_rejects_fallback_instead_of_guessing_from_size() {
        use serde_json::json;
        let error = validate_quality(&json!({"bitrate":128000,"size":90000000}), "flac", "mp3")
            .unwrap_err();
        assert!(error.downcast_ref::<QualityUnavailable>().is_some());
        assert!(
            validate_quality(
                &json!({"level":"standard","bitrate":128000}),
                "lossless",
                "mp3"
            )
            .is_err()
        );
        assert!(validate_quality(&json!({"bitrate":128000}), "320k", "mp3").is_err());
        assert!(validate_quality(&json!({"bitrate":320000}), "320k", "mp3").is_ok());
        assert!(validate_quality(&json!({}), "flac", "flac").is_ok());
        assert!(validate_quality(&json!({"level":"lossless"}), "hires", "flac").is_err());
    }
    #[test]
    fn premium_tiers_require_source_metadata_not_just_flac_extension() {
        use serde_json::json;
        assert!(validate_quality(&json!({}), "hires", "flac").is_err());
        assert!(
            validate_quality(&json!({"sampleRate":96000,"bitDepth":24}), "hires", "flac").is_ok()
        );
        assert!(validate_quality(&json!({}), "master", "flac").is_err());
        assert!(validate_quality(&json!({"quality":"master"}), "master", "flac").is_ok());
        assert!(validate_quality(&json!({"level":"jymaster"}), "master", "flac").is_ok());
        assert!(validate_quality(&json!({"level":"sky"}), "sky", "flac").is_ok());
        assert!(validate_quality(&json!({"level":"lossless"}), "sky", "flac").is_err());
    }

    #[test]
    fn shared_sources_keep_native_quality_ids() {
        assert_eq!(
            qualities_for("qq")
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            ["128k", "320k", "flac", "hires", "master"]
        );
        assert_eq!(qualities_for("netease")[0].id, "standard");
    }
}

fn find_size(value: &Value) -> Option<u64> {
    if let Some(obj) = value.as_object() {
        for key in ["size", "fileSize", "filesize", "file_size", "contentLength"] {
            if let Some(value) = obj.get(key)
                && let Some(size) = value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
                    .filter(|n| *n > 0)
            {
                return Some(size);
            }
        }
        for key in ["data", "result", "song"] {
            if let Some(size) = obj.get(key).and_then(find_size) {
                return Some(size);
            }
        }
    }
    None
}

fn find_lyric(node: &Value, names: &[&str]) -> Option<String> {
    let value = find_value(node, names)?;
    match value {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Object(_) => find_string(value, &["lyric", "text", "content"]),
        _ => None,
    }
}
#[cfg(test)]
mod lyric_response_tests {
    #[test]
    fn extracts_nested_lyrics_without_mixing_translation() {
        let json = serde_json::json!({"data":{"yrc":{"lyric":"[1000,2000](1000,500,0)word"},"lrc":{"lyric":"[00:01]line"},"tlyric":{"lyric":"translation"}}});
        assert_eq!(
            super::find_lyric(&json, &["lrc"]),
            Some("[00:01]line".into())
        );
        assert!(super::find_lyric(&json, &["yrc"]).unwrap().contains("word"));
        assert_eq!(
            super::find_lyric(&json, &["tlyric"]),
            Some("translation".into())
        );
    }
    #[test]
    fn size_metadata_accepts_integer_bytes_but_not_quality_names() {
        assert_eq!(
            super::find_size(&serde_json::json!({"size":"flac","data":{"fileSize":28000000}})),
            Some(28000000)
        );
        assert_eq!(super::find_size(&serde_json::json!({"size":"flac"})), None);
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;
    #[tokio::test]
    async fn size_probe_falls_back_to_range_headers_without_reading_audio() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = [0; 4096];
            let n = socket.read(&mut data).await.unwrap();
            let request = String::from_utf8_lossy(&data[..n]);
            assert!(request.starts_with("GET "));
            assert!(request.to_lowercase().contains("range: bytes=0-0"));
            // Body deliberately absent: size lookup must only wait for headers.
            socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-0/123456\r\nContent-Length: 1\r\nConnection: close\r\n\r\n").await.unwrap();
        });
        let descriptor = DownloadDescriptor {
            url: format!("http://{address}/audio"),
            format: "mp3".into(),
            embedded_lyrics: None,
            size_bytes: None,
            song: Song {
                provider_id: "test",
                platform: "test",
                source_name: "test",
                id: "1".into(),
                title: "test".into(),
                artist: "test".into(),
                album: String::new(),
                duration_seconds: None,
                cover_url: None,
            },
        };
        let provider = ChkszProvider::new("not-a-real-key".into()).unwrap();
        assert_eq!(provider.file_size(&descriptor).await.unwrap(), Some(123456));
        let cached = DownloadDescriptor {
            size_bytes: Some(789),
            url: "http://invalid.local".into(),
            ..descriptor
        };
        assert_eq!(provider.file_size(&cached).await.unwrap(), Some(789));
        server.await.unwrap();
    }
}
