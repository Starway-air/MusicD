use anyhow::{Context, Result, bail};
use futures_util::future::join_all;
use reqwest::{Client, StatusCode, Url, header::RETRY_AFTER};
use serde_json::Value;
use tokio::time::{Duration, sleep};

use crate::domain::{DownloadDescriptor, LyricCandidate, Song, qualities_for};

const API_ROOT: &str = "https://api.chksz.com";
const PLATFORMS: [&str; 3] = ["netease", "qq", "kugou"];

#[derive(Clone)]
pub struct ChkszProvider {
    client: Client,
    api_key: String,
}

impl ChkszProvider {
    pub fn new(api_key: String) -> Result<Self> {
        let client = Client::builder()
            .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(45))
            .build()?;
        Ok(Self { client, api_key })
    }

    pub async fn search_all(&self, keyword: &str) -> Result<(Vec<Song>, Vec<String>)> {
        let keyword = keyword.trim();
        if keyword.is_empty() || keyword.chars().count() > 100 {
            bail!("请输入 1 至 100 个字符的歌名或歌手");
        }

        let results = join_all(PLATFORMS.into_iter().map(|platform| async move {
            self.search(platform, keyword)
                .await
                .map_err(|error| format!("{}: {error}", source_name(platform)))
        }))
        .await;

        let mut songs = Vec::new();
        let mut failures = Vec::new();
        for result in results {
            match result {
                Ok(items) => songs.extend(items),
                Err(error) => failures.push(error),
            }
        }
        songs.sort_by(|left, right| {
            left.platform
                .cmp(right.platform)
                .then_with(|| left.title.cmp(&right.title))
        });
        songs.dedup_by(|left, right| left.platform == right.platform && left.id == right.id);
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
            .context("该歌曲暂不提供所选音质")?;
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
        let mut enriched = song.clone();
        enriched.title =
            find_string(&json, &["name", "songname", "title"]).unwrap_or(enriched.title);
        enriched.artist =
            find_string(&json, &["singer", "artist", "artists"]).unwrap_or(enriched.artist);
        enriched.album = find_string(&json, &["album", "albumname"]).unwrap_or(enriched.album);
        enriched.cover_url = find_string(&json, &["cover", "pic", "picUrl"]).or(enriched.cover_url);
        let embedded_lyrics = find_string(
            &json,
            &["yrc", "yrcContent", "wordLyric", "lrc", "lyric", "lyrics"],
        );
        Ok(DownloadDescriptor {
            url,
            format,
            song: enriched,
            embedded_lyrics,
        })
    }

    pub async fn lyrics(&self, song: &Song) -> Result<Vec<LyricCandidate>> {
        if song.platform != "netease" {
            return Ok(Vec::new());
        }
        let json = self
            .get_json("/api/163_lyric", vec![("id", song.id.clone())])
            .await?;
        let mut result = Vec::new();
        if let Some(text) = find_string(&json, &["yrc", "yrcContent", "wordLyric"]) {
            if !text.trim().is_empty() {
                result.push(LyricCandidate {
                    text,
                    word_synchronized: true,
                    translated: false,
                });
            }
        }
        if let Some(text) = find_string(&json, &["lrc", "lyric", "lyrics"]) {
            if !text.trim().is_empty() {
                result.push(LyricCandidate {
                    text,
                    word_synchronized: false,
                    translated: false,
                });
            }
        }
        if let Some(text) = find_string(&json, &["tlyric", "translatedLyric"]) {
            if !text.trim().is_empty() {
                result.push(LyricCandidate {
                    text,
                    word_synchronized: false,
                    translated: true,
                });
            }
        }
        Ok(result)
    }

    async fn get_json(&self, path: &str, params: Vec<(&str, String)>) -> Result<Value> {
        let url = format!("{API_ROOT}{path}");
        for attempt in 0..2 {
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
