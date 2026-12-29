//! Normalize Lyrico public song fields, retaining private context only for the
//! originating plugin. A lyric-only result references its candidate by content,
//! so reordering a refreshed response cannot silently select a different lyric.
use super::{AppSettings, Plugin, Song, Value, decode_lyrics, json, map_song, request_song};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

pub(super) fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => (!s.trim().is_empty()).then(|| s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(parts) => {
            let s = parts
                .iter()
                .filter_map(|p| p.as_str().or_else(|| p["name"].as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("/");
            (!s.is_empty()).then_some(s)
        }
        _ => None,
    }
}

pub(super) fn normalize(row: &mut Value) {
    if !row.is_object() {
        return;
    }
    for (name, aliases, field) in [
        ("id", &["id", "songId", "trackId"][..], ""),
        ("title", &["title", "name", "songName"][..], "title"),
        ("artist", &["artist", "artists", "singer"][..], "artist"),
        ("album", &["album", "albumName"][..], "album"),
        (
            "picUrl",
            &["picUrl", "coverUrl", "cover_url", "artworkUrl", "url"][..],
            "cover_url",
        ),
        (
            "date",
            &["date", "releaseDate", "release_date", "year"][..],
            "date",
        ),
        (
            "trackNumber",
            &["trackNumber", "track_number"][..],
            "track_number",
        ),
        (
            "album_artist",
            &["album_artist", "albumArtist"][..],
            "album_artist",
        ),
    ] {
        if let Some(v) = aliases.iter().find_map(|key| text(&row[*key])).or_else(|| {
            (!field.is_empty())
                .then(|| text(&row["fields"][field]))
                .flatten()
        }) {
            row[name] = Value::String(v);
        }
    }
    if let Some(duration) = ["duration", "durationMs", "duration_ms"]
        .iter()
        .filter_map(|key| {
            row[*key]
                .as_u64()
                .or_else(|| row[*key].as_str()?.parse().ok())
        })
        .find(|v| *v > 0)
    {
        row["duration"] = duration.into();
    }
    if let Some(private) = row.get_mut("internal") {
        if let Some(map) = private.as_object_mut() {
            let mut count = 0;
            map.retain(|key, v| {
                if count >= 64 || key.chars().count() > 64 {
                    return false;
                }
                let len = v
                    .as_str()
                    .map_or_else(|| v.to_string().chars().count(), |s| s.chars().count());
                if len > 4096 {
                    return false;
                }
                count += 1;
                true
            });
        } else {
            *private = Value::Null;
        }
    }
}

pub(super) fn rows(value: Value) -> Vec<Value> {
    let mut value = match value {
        Value::String(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        x => x,
    };
    if let Value::Array(rows) = value {
        return rows;
    }
    for key in ["items", "results", "songs", "data"] {
        if let Some(Value::Array(rows)) = value.get_mut(key) {
            return std::mem::take(rows);
        }
    }
    Vec::new()
}

pub(super) fn best_match(plugin: &Plugin, song: &Song, reply: Value) -> Result<Value> {
    rows(reply)
        .into_iter()
        .take(50)
        .filter_map(|row| map_song(plugin, row))
        .filter_map(|candidate| {
            crate::matching::song_match_score(song, &candidate).map(|score| (score, candidate))
        })
        .reduce(|first, next| if next.0 > first.0 { next } else { first })
        .map(|(_, matched)| request_song(&matched, &plugin.id))
        .context("该歌词来源没有匹配的歌曲")
}

fn digest(candidate: &Value) -> String {
    hex::encode(Sha256::digest(candidate.to_string().as_bytes()))
}

pub(super) fn choices(plugin: &Plugin, local: &Value, reply: &Value) -> Vec<Song> {
    super::candidates(reply)
        .iter()
        .take(20)
        .filter(|c| !c.is_null())
        .filter_map(|candidate| {
            let tags = &candidate["tags"];
            let get =
                |tag: &str, fallback: &str| text(&tags[tag]).or_else(|| text(&local[fallback]));
            let mut song = map_song(
                plugin,
                json!({"title":get("ti","title"),"artist":get("ar","artist"),
            "album":get("al","album"),"duration":local["duration"]}),
            )?;
            song.id =
                json!({"v":1,"plugin":plugin.id,"song":local,"lyricSelection":digest(candidate)})
                    .to_string();
            Some(song)
        })
        .collect()
}

pub(super) fn selected(reply: &Value, id: &str, settings: &AppSettings) -> Result<String> {
    super::candidates(reply)
        .iter()
        .take(20)
        .find(|candidate| digest(candidate) == id)
        .context("该歌词候选已变化，请重新搜索")
        .and_then(|candidate| decode_lyrics(candidate, settings).context("插件未返回可识别的歌词"))
}
