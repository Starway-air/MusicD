use super::run_plan::PlaylistTrack;
use anyhow::Context;
use serde_json::Value;
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn extended_playlist_platform(url: &reqwest::Url) -> Option<&'static str> {
    let host = url.host_str()?.to_ascii_lowercase();
    if host == "kugou.com" || host.ends_with(".kugou.com") {
        Some("kugou")
    } else if host == "kuwo.cn" || host.ends_with(".kuwo.cn") {
        Some("kuwo")
    } else if host == "music.apple.com" {
        Some("apple")
    } else if host == "open.spotify.com" {
        Some("spotify")
    } else {
        None
    }
}

pub(super) async fn parse_extended_playlist(
    url: &reqwest::Url,
    client: &reqwest::Client,
    limit: usize,
) -> anyhow::Result<Option<Vec<PlaylistTrack>>> {
    let Some(platform) = extended_playlist_platform(url) else {
        return Ok(None);
    };
    let tracks = match platform {
        "spotify" => {
            let id = playlist_id(url, "playlist").context("无法从 Spotify 链接提取歌单 ID")?;
            let embed = format!("https://open.spotify.com/embed/playlist/{id}");
            let html = client
                .get(embed)
                .timeout(REQUEST_TIMEOUT)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            parse_spotify_embed_html(&html, limit)
        }
        "apple" => {
            let html = client
                .get(url.clone())
                .timeout(REQUEST_TIMEOUT)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            parse_apple_music_html(&html, limit)
        }
        "kuwo" => {
            let id = kuwo_playlist_id(url).context("无法从酷我链接提取歌单 ID")?;
            let api = format!(
                "https://m.kuwo.cn/newh5app/api/mobile/v1/music/playlist/{id}?pn=1&rn={limit}"
            );
            let body: Value = client
                .get(api)
                .header("Referer", "https://m.kuwo.cn/")
                .timeout(REQUEST_TIMEOUT)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            parse_kuwo_playlist_json(&body, limit)
        }
        "kugou" => {
            let html = client
                .get(url.clone())
                .timeout(REQUEST_TIMEOUT)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            let mut tracks = parse_kugou_playlist_html(&html, limit);
            if tracks.is_empty()
                && let Some(id) = kugou_playlist_id(url)
            {
                let api = format!("https://www.kugou.com/yy/special/single/{}?json=true", id);
                let body: Value = client
                    .get(api)
                    .timeout(REQUEST_TIMEOUT)
                    .send()
                    .await?
                    .error_for_status()?
                    .json()
                    .await?;
                tracks = parse_kugou_playlist_json(&body, limit);
            }
            tracks
        }
        _ => return Ok(None),
    };
    Ok(Some(tracks))
}

pub(crate) fn parse_spotify_embed_html(html: &str, limit: usize) -> Vec<PlaylistTrack> {
    let Some(data) = script_json_by_id(html, "__NEXT_DATA__") else {
        return Vec::new();
    };
    let entity = &data["props"]["pageProps"]["state"]["data"]["entity"];
    let playlist_title = entity["name"].as_str().map(str::to_owned);
    entity["trackList"]
        .as_array()
        .into_iter()
        .flatten()
        .take(limit)
        .enumerate()
        .filter_map(|(index, item)| {
            let title = string_at(item, &["title"])?;
            Some(PlaylistTrack {
                title,
                artist: string_at(item, &["subtitle"]).unwrap_or_default(),
                album: String::new(),
                id: item["uri"]
                    .as_str()
                    .map(|uri| uri.rsplit(':').next().unwrap_or(uri).to_owned()),
                platform: Some("spotify".into()),
                duration_seconds: item["duration"].as_u64().map(|ms| ms / 1000),
                position: Some(index + 1),
                playlist_title: playlist_title.clone(),
            })
        })
        .collect()
}

pub(crate) fn parse_apple_music_html(html: &str, limit: usize) -> Vec<PlaylistTrack> {
    for data in script_json_values_by_type(html, "application/ld+json") {
        let playlist = find_music_playlist(&data).unwrap_or(&data);
        let playlist_title = playlist["name"].as_str().map(str::to_owned);
        let tracks = playlist["track"]
            .as_array()
            .into_iter()
            .flatten()
            .take(limit)
            .enumerate()
            .filter_map(|(index, item)| {
                let title = string_at(item, &["name"])?;
                Some(PlaylistTrack {
                    title,
                    artist: item["byArtist"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    album: item["inAlbum"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    id: item["url"].as_str().map(str::to_owned),
                    platform: Some("apple".into()),
                    duration_seconds: item["duration"].as_str().and_then(parse_iso8601_duration),
                    position: Some(index + 1),
                    playlist_title: playlist_title.clone(),
                })
            })
            .collect::<Vec<_>>();
        if !tracks.is_empty() {
            return tracks;
        }
    }
    Vec::new()
}

pub(crate) fn parse_kuwo_playlist_json(body: &Value, limit: usize) -> Vec<PlaylistTrack> {
    let data = body.get("data").unwrap_or(body);
    let playlist_title = first_string(data, &["name", "playlistName", "title"]);
    let tracks = data["musicList"]
        .as_array()
        .or_else(|| data["musiclist"].as_array());
    tracks
        .into_iter()
        .flatten()
        .take(limit)
        .enumerate()
        .filter_map(|(index, item)| {
            let title = first_string(item, &["name", "musicName", "songName"])?;
            Some(PlaylistTrack {
                title,
                artist: first_string(item, &["artist", "artistName", "singer"]).unwrap_or_default(),
                album: first_string(item, &["album", "albumName"]).unwrap_or_default(),
                id: first_id(item, &["rid", "musicrid", "id", "musicId"]),
                platform: Some("kuwo".into()),
                duration_seconds: duration_from_value(
                    item,
                    &["duration", "songTimeMinutes", "time"],
                ),
                position: Some(index + 1),
                playlist_title: playlist_title.clone(),
            })
        })
        .collect()
}

pub(crate) fn parse_kugou_playlist_json(body: &Value, limit: usize) -> Vec<PlaylistTrack> {
    let playlist_title = find_string_recursive(body, &["specialname", "name", "title"]);
    let Some(list) = find_track_array(body) else {
        return Vec::new();
    };
    list.iter()
        .take(limit)
        .enumerate()
        .filter_map(|(index, item)| {
            let title = first_string(item, &["filename", "songname", "name", "title"])?;
            Some(PlaylistTrack {
                title,
                artist: first_string(item, &["singername", "artist", "singer"]).unwrap_or_default(),
                album: first_string(item, &["album_name", "albumname", "album"])
                    .unwrap_or_default(),
                id: first_id(item, &["hash", "audio_id", "songid", "id"]),
                platform: Some("kugou".into()),
                duration_seconds: duration_from_value(item, &["duration", "timelength", "time"]),
                position: Some(index + 1),
                playlist_title: playlist_title.clone(),
            })
        })
        .collect()
}

fn parse_kugou_playlist_html(html: &str, limit: usize) -> Vec<PlaylistTrack> {
    for script in script_contents(html) {
        if let Ok(value) = serde_json::from_str::<Value>(script)
            && let tracks = parse_kugou_playlist_json(&value, limit)
            && !tracks.is_empty()
        {
            return tracks;
        }
    }
    for start in html.match_indices('{').map(|(index, _)| index) {
        if let Some(json) = balanced_json_object(&html[start..])
            && let Ok(value) = serde_json::from_str::<Value>(json)
        {
            let tracks = parse_kugou_playlist_json(&value, limit);
            if !tracks.is_empty() {
                return tracks;
            }
        }
    }
    Vec::new()
}

fn balanced_json_object(source: &str) -> Option<&str> {
    let mut depth = 0_usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, character) in source.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        match character {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&source[..index + character.len_utf8()]);
                }
            }
            _ => {}
        }
    }
    None
}

fn playlist_id(url: &reqwest::Url, category: &str) -> Option<String> {
    let segments = url.path_segments()?.collect::<Vec<_>>();
    let index = segments.iter().position(|part| *part == category)?;
    segments
        .get(index + 1)
        .filter(|id| valid_id(id))
        .map(|id| (*id).to_owned())
}

fn kuwo_playlist_id(url: &reqwest::Url) -> Option<String> {
    url.query_pairs()
        .find_map(|(key, value)| (key == "pid" && valid_id(&value)).then(|| value.into_owned()))
        .or_else(|| {
            let segments = url.path_segments()?.collect::<Vec<_>>();
            let index = segments
                .iter()
                .position(|part| *part == "playlist_detail")?;
            segments
                .get(index + 1)
                .filter(|id| valid_id(id))
                .map(|id| (*id).to_owned())
        })
}

fn kugou_playlist_id(url: &reqwest::Url) -> Option<String> {
    url.query_pairs()
        .find_map(|(key, value)| {
            (key == "global_collection_id" && valid_id(&value)).then(|| value.into_owned())
        })
        .or_else(|| playlist_id(url, "single"))
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "-_".contains(ch))
}

fn parse_iso8601_duration(value: &str) -> Option<u64> {
    let mut rest = value.strip_prefix("PT")?;
    let mut total = 0_u64;
    let mut number = String::new();
    while let Some((index, unit)) = rest.char_indices().find(|(_, ch)| ch.is_ascii_alphabetic()) {
        number.push_str(&rest[..index]);
        let amount = number.parse::<u64>().ok()?;
        let multiplier = match unit {
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.checked_add(amount.checked_mul(multiplier)?)?;
        number.clear();
        rest = &rest[index + unit.len_utf8()..];
    }
    (rest.is_empty() && number.is_empty() && total > 0).then_some(total)
}

fn duration_from_value(item: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|key| {
        item[*key]
            .as_u64()
            .map(|value| if value > 1000 { value / 1000 } else { value })
            .or_else(|| item[*key].as_str()?.parse::<u64>().ok())
    })
}

fn first_string(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        value[*key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
}

fn string_at(value: &Value, keys: &[&str]) -> Option<String> {
    first_string(value, keys)
}

fn first_id(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        value[*key]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .or_else(|| value[*key].as_u64().map(|id| id.to_string()))
    })
}

fn find_string_recursive(value: &Value, keys: &[&str]) -> Option<String> {
    if let Some(found) = first_string(value, keys) {
        return Some(found);
    }
    match value {
        Value::Array(items) => items
            .iter()
            .find_map(|item| find_string_recursive(item, keys)),
        Value::Object(items) => items
            .values()
            .find_map(|item| find_string_recursive(item, keys)),
        _ => None,
    }
}

fn find_track_array(value: &Value) -> Option<&Vec<Value>> {
    match value {
        Value::Object(items) => {
            for key in ["list", "songs", "data"] {
                if let Some(array) = items.get(key).and_then(Value::as_array)
                    && array.iter().any(|item| {
                        first_string(item, &["filename", "songname", "name", "title"]).is_some()
                    })
                {
                    return Some(array);
                }
            }
            items.values().find_map(find_track_array)
        }
        Value::Array(items) => items.iter().find_map(find_track_array),
        _ => None,
    }
}

fn find_music_playlist(value: &Value) -> Option<&Value> {
    match value {
        Value::Object(object) => {
            if object.get("@type").and_then(Value::as_str) == Some("MusicPlaylist") {
                return Some(value);
            }
            object.values().find_map(find_music_playlist)
        }
        Value::Array(items) => items.iter().find_map(find_music_playlist),
        _ => None,
    }
}

fn script_contents(html: &str) -> Vec<&str> {
    let mut scripts = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.to_ascii_lowercase().find("<script") {
        rest = &rest[open..];
        let Some(start) = rest.find('>') else { break };
        rest = &rest[start + 1..];
        let Some(end) = rest.to_ascii_lowercase().find("</script>") else {
            break;
        };
        scripts.push(rest[..end].trim());
        rest = &rest[end + 9..];
    }
    scripts
}

fn script_json_by_id(html: &str, id: &str) -> Option<Value> {
    let needle = format!("id=\"{}\"", id.to_ascii_lowercase());
    script_contents(html)
        .into_iter()
        .zip(script_open_tags(html))
        .find_map(|(content, tag)| {
            tag.contains(&needle)
                .then_some(content)
                .and_then(|content| serde_json::from_str(content).ok())
        })
}

fn script_json_values_by_type(html: &str, mime: &str) -> Vec<Value> {
    script_contents(html)
        .into_iter()
        .zip(script_open_tags(html))
        .filter_map(|(content, tag)| {
            tag.contains(mime)
                .then_some(content)
                .and_then(|content| serde_json::from_str(content).ok())
        })
        .collect()
}

fn script_open_tags(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut tags = Vec::new();
    let mut offset = 0;
    while let Some(relative) = lower[offset..].find("<script") {
        let start = offset + relative;
        let Some(end) = html[start..].find('>') else {
            break;
        };
        tags.push(html[start..start + end + 1].to_ascii_lowercase());
        offset = start + end + 1;
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_extended_playlist_hosts() {
        for (url, expected) in [
            ("https://www.kugou.com/special/single/123", Some("kugou")),
            ("https://m.kuwo.cn/playlist_detail/123", Some("kuwo")),
            (
                "https://music.apple.com/us/playlist/test/123",
                Some("apple"),
            ),
            ("https://open.spotify.com/playlist/abc", Some("spotify")),
            ("https://evil-kugou.com/", None),
            ("https://spotify.com/playlist/abc", None),
        ] {
            assert_eq!(
                extended_playlist_platform(&reqwest::Url::parse(url).unwrap()),
                expected
            );
        }
    }

    #[test]
    fn parses_spotify_embed_tracks() {
        let html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Mix","trackList":[{"title":"Song","subtitle":"Artist","duration":93000,"uri":"spotify:track:abc"}]}}}}}}</script>"#;
        let tracks = parse_spotify_embed_html(html, 10);
        assert_eq!(tracks[0].title, "Song");
        assert_eq!(tracks[0].artist, "Artist");
        assert_eq!(tracks[0].id.as_deref(), Some("abc"));
        assert_eq!(tracks[0].duration_seconds, Some(93));
        assert_eq!(tracks[0].playlist_title.as_deref(), Some("Mix"));
    }

    #[test]
    fn parses_apple_music_json_ld_and_duration() {
        let html = r#"<script type="application/ld+json">{"@type":"MusicPlaylist","name":"Favorites","track":[{"name":"Song","byArtist":{"name":"Artist"},"inAlbum":{"name":"Album"},"duration":"PT4M12S"}]}</script>"#;
        let tracks = parse_apple_music_html(html, 10);
        assert_eq!(tracks[0].artist, "Artist");
        assert_eq!(tracks[0].album, "Album");
        assert_eq!(tracks[0].duration_seconds, Some(252));
        assert_eq!(tracks[0].playlist_title.as_deref(), Some("Favorites"));
        assert_eq!(parse_iso8601_duration("PT4M12S"), Some(252));
    }

    #[test]
    fn parses_kuwo_playlist_json() {
        let body = serde_json::json!({"data":{"name":"Kuwo list","musicList":[{"name":"Song","artist":"Artist","album":"Album","rid":42,"duration":180000}]}});
        let tracks = parse_kuwo_playlist_json(&body, 10);
        assert_eq!(tracks[0].id.as_deref(), Some("42"));
        assert_eq!(tracks[0].duration_seconds, Some(180));
        assert_eq!(tracks[0].playlist_title.as_deref(), Some("Kuwo list"));
    }

    #[test]
    fn parses_kugou_playlist_json() {
        let body = serde_json::json!({"data":{"info":{"specialname":"Kugou list"},"list":[{"filename":"Song - Artist","hash":"abc","album_name":"Album","timelength":241000}]}});
        let tracks = parse_kugou_playlist_json(&body, 10);
        assert_eq!(tracks[0].title, "Song - Artist");
        assert_eq!(tracks[0].id.as_deref(), Some("abc"));
        assert_eq!(tracks[0].duration_seconds, Some(241));
        assert_eq!(tracks[0].playlist_title.as_deref(), Some("Kugou list"));
    }
}
