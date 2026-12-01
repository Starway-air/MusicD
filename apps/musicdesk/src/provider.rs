use anyhow::{Context, Result, bail};
use futures_util::future::join_all;
use reqwest::{Client, StatusCode, Url, header::RETRY_AFTER};
use serde_json::Value;
use tokio::time::{Duration, sleep};

use crate::domain::{
    DownloadDescriptor, DownloadErrorCode, LyricCandidate, QualityStatus, SizeSource, Song,
    TrackQualityOption, is_effect_quality, native_quality, qualities_for, quality_rank,
};

static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
static API_REQUESTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

const API_ROOT: &str = "https://api.chksz.com";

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

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ResolvedQualityInfo {
    pub requested_quality: String,
    pub actual_quality: String,
    pub downgraded: bool,
    pub bitrate: Option<u64>,
    pub sample_rate: Option<u64>,
    pub bit_depth: Option<u64>,
    pub codec: Option<String>,
}

#[derive(Debug)]
struct SourceError {
    status: Option<StatusCode>,
    message: String,
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SourceError {}

fn classify_quality_failure(error: &anyhow::Error) -> (QualityStatus, DownloadErrorCode) {
    use DownloadErrorCode as Code;
    use QualityStatus as Status;
    if error.downcast_ref::<QualityUnavailable>().is_some() {
        return (Status::Unavailable, Code::QualityUnavailable);
    }
    let status = error
        .downcast_ref::<SourceError>()
        .and_then(|source| source.status);
    let message = error.to_string().to_ascii_lowercase();
    let contains = |terms: &[&str]| terms.iter().any(|term| message.contains(term));
    if status == Some(StatusCode::UNAUTHORIZED)
        || contains(&[
            "请登录",
            "先登录",
            "未登录",
            "登录失效",
            "登录过期",
            "需要登录",
            "login required",
        ])
    {
        (Status::LoginRequired, Code::AuthOrVipRequired)
    } else if contains(&["会员", "vip required", "vip only", "requires vip"])
        && !contains(&["非会员", "无需会员", "不需要会员"])
    {
        (Status::VipRequired, Code::AuthOrVipRequired)
    } else if contains(&[
        "未发行",
        "未发布",
        "尚未上线",
        "unreleased",
        "not yet released",
    ]) {
        (Status::Unreleased, Code::QualityUnavailable)
    } else if contains(&[
        "不提供所选音质",
        "不支持所选音质",
        "音质不可用",
        "音质不存在",
        "无该音质",
        "版权限制",
        "已下架",
        "歌曲不存在",
        "quality unavailable",
        "quality not available",
    ]) {
        (Status::Unavailable, Code::QualityUnavailable)
    } else if status
        .is_some_and(|status| status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS)
        || error.downcast_ref::<reqwest::Error>().is_some_and(|error| {
            error.is_timeout() || error.is_connect() || error.is_body() || error.is_request()
        })
    {
        (Status::Unknown, Code::NetworkError)
    } else {
        (Status::Unknown, Code::Unknown)
    }
}

fn response_quality(json: &Value) -> ResolvedQualityInfo {
    ResolvedQualityInfo {
        bitrate: find_number(json, &["bitrate", "br"])
            .filter(|value| *value > 0)
            .map(|value| if value < 10000 { value * 1000 } else { value }),
        sample_rate: find_number(json, &["sampleRate", "sample_rate", "samplerate", "sr"])
            .filter(|value| *value > 0),
        bit_depth: find_number(json, &["bitDepth", "bit_depth", "bitsPerSample"])
            .filter(|value| *value > 0),
        codec: find_string(json, &["codec", "audioCodec", "audio_codec"]),
        ..Default::default()
    }
}

fn fallback_tiers(song: &Song, native: &str, allow_downgrade: bool) -> Vec<String> {
    let mut tiers = vec![native.to_owned()];
    if allow_downgrade {
        let ceiling = quality_rank(native).unwrap_or(5);
        let mut lower: Vec<_> = song
            .qualities()
            .into_iter()
            .filter_map(|option| Some((quality_rank(&option.id)?, option.id.into_owned())))
            .filter(|(rank, _)| *rank < ceiling)
            .collect();
        lower.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.0));
        tiers.extend(lower.into_iter().map(|(_, id)| id));
    }
    tiers
}

/// Compare source-reported quality with the requested tier; file size is never evidence.
fn validate_quality(json: &Value, requested: &str, format: &str) -> Result<()> {
    let reported = find_string(json, &["level", "quality", "qualityId", "quality_id"])
        .map(|value| value.to_ascii_lowercase());
    let same_tier = |tier: &str| {
        tier == requested
            || quality_rank(tier).is_some_and(|rank| Some(rank) == quality_rank(requested))
    };
    if let Some(reported) = &reported
        && (quality_rank(reported).is_some() || is_effect_quality(reported))
        && !same_tier(reported)
    {
        return Err(QualityUnavailable(format!("所选音质不可用，来源实际返回 {reported}")).into());
    }
    let format = format.to_ascii_lowercase();
    let lossless = ["flac", "alac", "wav", "aiff"].contains(&format.as_str());
    if quality_rank(requested).is_some_and(|rank| rank >= 3) && !lossless {
        return Err(QualityUnavailable(format!(
            "所选音质不可用，来源实际返回 {}",
            format.to_uppercase()
        ))
        .into());
    }
    let info = response_quality(json);
    let bitrate = info.bitrate;
    if ["exhigh", "320k"].contains(&requested) && !lossless && bitrate.is_some_and(|n| n < 300000) {
        return Err(QualityUnavailable("来源实际返回低于 320 kbps 的音频".into()).into());
    }
    let explicitly_verified = reported.as_deref().is_some_and(same_tier);
    if (is_effect_quality(requested) || quality_rank(requested).is_some_and(|rank| rank >= 4))
        && !explicitly_verified
    {
        let high_resolution = info.sample_rate.is_some_and(|rate| rate > 48000)
            || info.bit_depth.is_some_and(|depth| depth >= 24);
        if quality_rank(requested) != Some(4) || !high_resolution {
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

        let (mut songs, mut failures) =
            match crate::plugins::search_downloads(keyword, enabled).await {
                Ok(songs) => (songs, Vec::new()),
                Err(error) => (Vec::new(), vec![error.to_string()]),
            };
        failures.extend(
            crate::plugins::summaries()
                .plugins
                .iter()
                .filter(|p| p.supports("musicUrl") && p.last_error.is_some())
                .map(|p| format!("{}：来源初始化暂不可用", p.display_name())),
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

    #[allow(dead_code)]
    pub async fn search(&self, platform: &'static str, keyword: &str) -> Result<Vec<Song>> {
        let keyword = keyword.trim();
        if keyword.is_empty() || keyword.chars().count() > 100 {
            bail!("请输入 1 至 100 个字符的歌名或歌手");
        }
        crate::plugins::search_downloads_for_platform(keyword, Some(platform)).await
    }

    pub async fn resolve(&self, song: &Song, quality_id: &str) -> Result<DownloadDescriptor> {
        let native = native_quality(song, quality_id).context("该平台不支持所选音质")?;
        self.resolve_native(song, &native)
            .await
            .map(|(descriptor, _)| descriptor)
    }

    pub async fn resolve_with_fallback(
        &self,
        song: &Song,
        requested_quality: &str,
        allow_downgrade: bool,
    ) -> std::result::Result<(DownloadDescriptor, ResolvedQualityInfo), (DownloadErrorCode, String)>
    {
        let native = native_quality(song, requested_quality).ok_or_else(|| {
            (
                DownloadErrorCode::QualityUnsupported,
                "该平台不支持所选音质".into(),
            )
        })?;
        let tiers = fallback_tiers(song, &native, allow_downgrade);
        let mut first_error = None;
        for tier in tiers {
            match self.resolve_native(song, &tier).await {
                Ok((descriptor, mut info)) => {
                    info.requested_quality = requested_quality.to_owned();
                    info.downgraded = tier != native;
                    return Ok((descriptor, info));
                }
                Err(error) => {
                    let (status, code) = classify_quality_failure(&error);
                    if !matches!(
                        status,
                        QualityStatus::Unavailable | QualityStatus::VipRequired
                    ) {
                        return Err((code, error.to_string()));
                    }
                    first_error.get_or_insert_with(|| (code, error.to_string()));
                }
            }
        }
        Err(first_error.unwrap_or_else(|| (DownloadErrorCode::Unknown, "未能解析下载地址".into())))
    }

    pub async fn inspect_qualities(
        &self,
        song: &Song,
        probe_sizes: bool,
    ) -> Vec<TrackQualityOption> {
        self.inspect_quality_versions(song, probe_sizes)
            .await
            .into_iter()
            .map(|(option, _, _)| option)
            .collect()
    }

    pub(crate) async fn inspect_quality_versions(
        &self,
        song: &Song,
        probe_sizes: bool,
    ) -> Vec<(
        TrackQualityOption,
        Option<DownloadDescriptor>,
        Option<DownloadErrorCode>,
    )> {
        join_all(song.qualities().into_iter().map(|quality| async move {
            let mut option = TrackQualityOption {
                is_effect: is_effect_quality(&quality.id),
                id: quality.id.into_owned(),
                label: quality.label.into_owned(),
                detail: quality.detail.into_owned(),
                status: QualityStatus::Available,
                status_reason: None,
                format: None,
                codec: None,
                bitrate: None,
                sample_rate: None,
                bit_depth: None,
                estimated_bytes: None,
                size_source: SizeSource::Unknown,
            };
            match self.resolve_native(song, &option.id).await {
                Ok((descriptor, info)) => {
                    option.format = Some(descriptor.format.clone());
                    option.codec = info.codec;
                    option.bitrate = info.bitrate;
                    option.sample_rate = info.sample_rate;
                    option.bit_depth = info.bit_depth;
                    if let Some(bytes) = descriptor.size_bytes {
                        option.estimated_bytes = Some(bytes);
                        option.size_source = SizeSource::Api;
                    } else if probe_sizes && let Ok(Some(bytes)) = self.file_size(&descriptor).await
                    {
                        option.estimated_bytes = Some(bytes);
                        option.size_source = SizeSource::HttpRange;
                    }
                    (option, Some(descriptor), None)
                }
                Err(error) => {
                    let (status, code) = classify_quality_failure(&error);
                    option.status = status;
                    option.status_reason = Some(error.to_string());
                    (option, None, Some(code))
                }
            }
        }))
        .await
    }

    async fn resolve_native(
        &self,
        song: &Song,
        quality_id: &str,
    ) -> Result<(DownloadDescriptor, ResolvedQualityInfo)> {
        let mut info = ResolvedQualityInfo {
            actual_quality: quality_id.to_owned(),
            ..Default::default()
        };
        if matches!(song.provider_id, "lx" | "folium") {
            let (descriptor, metadata) =
                crate::plugins::bridge::resolve_with_metadata(song, quality_id).await?;
            if metadata.is_object() {
                info = response_quality(&metadata);
                info.actual_quality = quality_id.to_owned();
                if metadata.get("quality").is_some() || metadata.get("level").is_some() {
                    validate_quality(&metadata, quality_id, &descriptor.format)?;
                }
            }
            return Ok((descriptor, info));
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
        if !self.has_key() {
            return Err(SourceError {
                status: Some(StatusCode::UNAUTHORIZED),
                message: "请在设置中配置 ChKSz API Key".into(),
            }
            .into());
        }
        let json = self.get_json(path, params).await?;
        let url = find_string(&json, &["url", "play_url", "download_url"]).ok_or_else(|| {
            let message = find_string(&json, &["msg", "message", "reason", "error"])
                .map(|message| message.replace(&self.api_key, "[已隐藏]"))
                .unwrap_or_else(|| "来源未返回下载地址，暂不能确认该档音质".into());
            let status = find_number(&json, &["code", "status"])
                .and_then(|code| u16::try_from(code).ok())
                .and_then(|code| StatusCode::from_u16(code).ok());
            SourceError { status, message }
        })?;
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
        info = response_quality(&json);
        info.actual_quality = quality_id.to_owned();
        Ok((
            DownloadDescriptor {
                url,
                format,
                song: enriched,
                size_bytes: find_size(&json),
                embedded_lyrics,
            },
            info,
        ))
    }

    pub async fn file_size(&self, descriptor: &DownloadDescriptor) -> Result<Option<u64>> {
        if descriptor.size_bytes.is_some() {
            return Ok(descriptor.size_bytes);
        }
        let _permit = API_REQUESTS.acquire().await?;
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
                .and_then(|header| header.strip_prefix("bytes 0-0/"))
                .and_then(|total| total.parse::<u64>().ok())
                .filter(|total| *total > 0));
        }
        Ok(response
            .status()
            .is_success()
            .then(|| response.content_length())
            .flatten()
            .filter(|total| *total > 0))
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
            let response = request
                .send()
                .await
                .map_err(reqwest::Error::without_url)
                .context("无法连接 ChKSz 音乐服务")?;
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
            let body = response
                .text()
                .await
                .map_err(reqwest::Error::without_url)
                .context("读取音乐服务响应失败")?;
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
                return Err(SourceError {
                    status: Some(status),
                    message,
                }
                .into());
            }
            return serde_json::from_str(&body).context("音乐服务返回了无法识别的响应");
        }
        bail!("请求音乐服务失败")
    }
}

#[cfg(test)]
fn source_name(platform: &str) -> &'static str {
    match platform {
        "netease" => "网易云音乐",
        "qq" => "QQ 音乐",
        _ => "酷狗音乐",
    }
}

#[cfg(test)]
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

#[cfg(test)]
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
        Value::Array(items) => items.iter().find_map(|child| find_value(child, names)),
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
    fn distinguishes_explicit_quality_failures_from_unknown_and_network_errors() {
        use DownloadErrorCode as Code;
        use QualityStatus as Status;
        let classify = |status, message: &str| {
            classify_quality_failure(
                &SourceError {
                    status,
                    message: message.into(),
                }
                .into(),
            )
        };
        assert_eq!(
            classify(Some(StatusCode::UNAUTHORIZED), "API Key 无效"),
            (Status::LoginRequired, Code::AuthOrVipRequired)
        );
        assert_eq!(
            classify(None, "该版本仅限会员"),
            (Status::VipRequired, Code::AuthOrVipRequired)
        );
        assert_eq!(
            classify(None, "该歌曲未发行"),
            (Status::Unreleased, Code::QualityUnavailable)
        );
        assert_eq!(
            classify(None, "没有可验证的音质信息"),
            (Status::Unknown, Code::Unknown)
        );
        assert_eq!(
            classify(Some(StatusCode::SERVICE_UNAVAILABLE), "来源暂不可用"),
            (Status::Unknown, Code::NetworkError)
        );
    }

    #[test]
    fn downgrade_order_uses_native_tiers_and_excludes_effects() {
        let song = map_song("netease", &serde_json::json!({"id": 42, "name": "fixture"})).unwrap();
        assert_eq!(
            fallback_tiers(&song, "jymaster", true),
            ["jymaster", "hires", "lossless", "exhigh", "standard"]
        );
        assert_eq!(fallback_tiers(&song, "exhigh", false), ["exhigh"]);
        let info = response_quality(
            &serde_json::json!({"data":[{"br":320,"sr":96000,"bitDepth":24,"codec":"FLAC"}]}),
        );
        assert_eq!(
            (
                info.bitrate,
                info.sample_rate,
                info.bit_depth,
                info.codec.as_deref()
            ),
            (Some(320000), Some(96000), Some(24), Some("FLAC"))
        );
    }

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
                .map(|item| item.id.as_ref())
                .collect::<Vec<_>>(),
            ["128k", "320k", "flac", "hires", "master"]
        );
        assert_eq!(qualities_for("netease")[0].id, "standard");
    }
}

fn find_size(value: &Value) -> Option<u64> {
    if let Some(items) = value.as_array() {
        return items.iter().find_map(find_size);
    }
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
