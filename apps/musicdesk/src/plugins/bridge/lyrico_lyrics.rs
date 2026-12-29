//! Lyrico's compact tuples carry more information than lyrics::Line (notably
//! timed ruby and secondary words). Keep it in the source TTML for the editor.
use super::{AppSettings, Value, lyrics};
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write as _,
};

const TTM: &str = "http://www.w3.org/ns/ttml#metadata";
const TTS: &str = "http://www.w3.org/ns/ttml#styling";
const ITUNES: &str = "http://music.apple.com/lyric-ttml-internal";

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\u{fffe}' | '\u{ffff}' => (),
            _ if ch < ' ' => (),
            _ => out.push(ch),
        }
    }
}

fn attr(out: &mut String, key: &str, value: &str) {
    out.push(' ');
    out.push_str(key);
    out.push_str("=\"");
    escaped(out, value);
    out.push('"');
}

fn language(out: &mut String, value: &Value) {
    if let Some(lang) = value.as_str().filter(|s| {
        s.len() <= 255
            && s.split('-').all(|part| {
                (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
            })
    }) {
        attr(out, "xml:lang", lang);
    }
}

fn millis(value: &Value) -> Option<u64> {
    if let Some(text) = value.as_str().filter(|s| s.len() <= 64) {
        return lyrics::parse_time(text);
    }
    let ms = value.as_f64()?;
    (0.0..=86_400_000.0)
        .contains(&ms)
        .then(|| ms.round() as u64)
}

fn time(out: &mut String, key: &str, ms: Option<u64>) {
    if let Some(ms) = ms {
        let _ = write!(out, " {key}=\"{ms}ms\"");
    }
}

// A null ruby boundary means unspecified. Invalid numbers must not become zero.
fn interval(tuple: &Value) -> Option<(Option<u64>, Option<u64>)> {
    let boundary = |v: &Value| {
        if v.is_null() {
            Some(None)
        } else {
            millis(v).map(Some)
        }
    };
    let start = boundary(tuple.get(0)?)?;
    let end = boundary(tuple.get(1)?)?;
    (!matches!((start, end), (Some(a), Some(b)) if b < a)).then_some((start, end))
}

fn ruby(syllables: &Value) -> String {
    let mut reading = String::new();
    for syllable in items(syllables) {
        let Some((start, end)) = interval(syllable) else {
            continue;
        };
        let Some(text) = syllable[2].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        reading.push_str("<span");
        time(&mut reading, "begin", start);
        time(&mut reading, "end", end);
        reading.push('>');
        escaped(&mut reading, text);
        reading.push_str("</span>");
    }
    reading
}

struct Row<'a> {
    start: u64,
    end: Option<u64>,
    ext: &'a Value,
    content: String,
}

impl<'a> Row<'a> {
    fn parse(tuple: &'a Value, original: bool) -> Option<Self> {
        let (start, end) = interval(tuple)?;
        let start = start?;
        let mut content = String::new();
        let background = original && tuple[3]["ttm:role"] == "x-bg";
        if background {
            content.push_str("<span ttm:role=\"x-bg\">");
        }
        if let Some(text) = tuple[2].as_str() {
            if text.trim().is_empty() {
                return None;
            }
            escaped(&mut content, text);
        } else {
            let mut visible = false;
            for word in items(&tuple[2]) {
                let Some((from, to)) = interval(word) else {
                    continue;
                };
                let Some(text) = word[2].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                let from = from.unwrap_or(start);
                let to = to.or(end).unwrap_or(from);
                if to < from {
                    continue;
                }
                visible |= !text.trim().is_empty();
                content.push_str("<span");
                time(&mut content, "begin", Some(from));
                time(&mut content, "end", Some(to));
                let reading = if original {
                    ruby(&word[3])
                } else {
                    String::new()
                };
                if reading.is_empty() {
                    content.push('>');
                    escaped(&mut content, text);
                } else {
                    // The editor reads a single base/text pair per container.
                    content.push_str(" tts:ruby=\"container\"><span tts:ruby=\"base\">");
                    escaped(&mut content, text);
                    content.push_str("</span><span tts:ruby=\"text\">");
                    content.push_str(&reading);
                    content.push_str("</span>");
                }
                content.push_str("</span>");
            }
            if !visible {
                return None;
            }
        }
        if background {
            content.push_str("</span>");
        }
        Some(Self {
            start,
            end,
            ext: &tuple[3],
            content,
        })
    }

    fn voice(&self) -> &'a str {
        self.ext["ttm:agent"].as_str().unwrap_or_default()
    }

    fn timing(&self, out: &mut String) {
        time(out, "begin", Some(self.start));
        time(out, "end", self.end);
    }
}

// Match simultaneous voices in source order within each agent. Reserve exact
// matches before applying the legacy <100 ms tolerance to the remaining rows.
fn attach(rows: &mut [Row<'_>], track: &Value, role: &str, lang: &Value) {
    let mut pending = BTreeMap::<_, VecDeque<_>>::new();
    for aux in items(track).iter().filter_map(|v| Row::parse(v, false)) {
        pending
            .entry((aux.voice(), aux.start))
            .or_default()
            .push_back(aux);
    }
    if pending.is_empty() {
        return;
    }
    let mut matched = vec![false; rows.len()];
    for tolerance in [0, 99] {
        for (row, done) in rows.iter_mut().zip(&mut matched) {
            if *done || pending.is_empty() {
                continue;
            }
            let start = row.start;
            let key = [row.voice(), ""]
                .into_iter()
                .flat_map(|voice| {
                    pending.range(
                        (voice, start.saturating_sub(tolerance))..=(voice, start + tolerance),
                    )
                })
                .min_by_key(|((voice, t), _)| (t.abs_diff(start), voice.is_empty()))
                .map(|(&key, _)| key);
            let Some(key) = key else { continue };
            let Some(queue) = pending.get_mut(&key) else {
                continue;
            };
            let Some(aux) = queue.pop_front() else {
                continue;
            };
            if queue.is_empty() {
                pending.remove(&key);
            }
            *done = true;
            row.content.push_str("<span");
            attr(&mut row.content, "ttm:role", role);
            language(&mut row.content, lang);
            aux.timing(&mut row.content);
            row.content.push('>');
            row.content.push_str(&aux.content);
            row.content.push_str("</span>");
        }
    }
}

// Only metadata has plugin-defined element/attribute names. Never interpolate
// an arbitrary QName, namespace declaration or lyric paragraph from a plugin.
fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && name != "xmlns"
}

fn qualified_name(name: &str) -> bool {
    match name.split_once(':') {
        Some(("ttm" | "tts" | "itunes" | "xml", local)) => valid_name(local),
        Some(_) => false,
        None => valid_name(name),
    }
}

fn metadata(out: &mut String, nodes: &Value, depth: usize) {
    if depth >= 16 {
        return;
    }
    for node in items(nodes) {
        let Some(name) = node["name"].as_str().filter(|s| qualified_name(s)) else {
            continue;
        };
        if matches!(
            name.rsplit(':').next(),
            Some("tt" | "head" | "body" | "div" | "p")
        ) {
            continue;
        }
        let ns = node["namespace"].as_str().filter(|s| !s.is_empty());
        let (prefix, default_ns) = match ns {
            _ if name.contains(':') => ("", None),
            Some("ttm" | TTM) => ("ttm:", None),
            Some("tts" | TTS) => ("tts:", None),
            Some("itunes" | ITUNES) => ("itunes:", None),
            Some("http://www.w3.org/XML/1998/namespace" | "http://www.w3.org/2000/xmlns/") => {
                continue;
            }
            _ => ("", ns),
        };
        let _ = write!(out, "<{prefix}{name}");
        if let Some(ns) = default_ns {
            attr(out, "xmlns", ns);
        }
        if let Some(attributes) = node["attributes"].as_object() {
            for (key, value) in attributes {
                if qualified_name(key)
                    && let Some(value) = value.as_str()
                {
                    attr(out, key, value);
                }
            }
        }
        out.push('>');
        if let Some(text) = node["text"].as_str() {
            escaped(out, text);
        }
        metadata(out, &node["children"], depth + 1);
        let _ = write!(out, "</{prefix}{name}>");
    }
}

fn head(out: &mut String, value: &Value) {
    if items(&value["agents"]).is_empty() && items(&value["metadata"]).is_empty() {
        return;
    }
    out.push_str("<head><metadata>");
    for agent in items(&value["agents"]) {
        let Some(id) = agent["id"].as_str().filter(|id| valid_name(id)) else {
            continue;
        };
        out.push_str("<ttm:agent");
        attr(out, "xml:id", id);
        if let Some(kind) = agent["type"].as_str() {
            attr(out, "type", kind);
        }
        out.push('>');
        if let Some(name) = agent["name"].as_str() {
            out.push_str("<ttm:name>");
            escaped(out, name);
            out.push_str("</ttm:name>");
        }
        out.push_str("</ttm:agent>");
    }
    metadata(out, &value["metadata"], 0);
    out.push_str("</metadata></head>");
}

pub(super) fn structured(value: &Value, settings: &AppSettings) -> Option<String> {
    let tuples = value["original"]
        .as_array()
        .or_else(|| value["lines"].as_array())?;
    let mut rows: Vec<_> = tuples.iter().filter_map(|v| Row::parse(v, true)).collect();
    if rows.is_empty() {
        return None;
    }
    if settings.lyric_translation {
        attach(
            &mut rows,
            &value["translated"],
            "x-translation",
            &value["translatedLang"],
        );
    }
    if settings.lyric_romanization {
        attach(
            &mut rows,
            &value["romanization"],
            "x-roman",
            &value["romanizationLang"],
        );
    }
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><tt xmlns=\"http://www.w3.org/ns/ttml\" xmlns:ttm=\"{TTM}\" xmlns:tts=\"{TTS}\" xmlns:itunes=\"{ITUNES}\""
    );
    language(&mut out, &value["language"]);
    if let Some(timing @ ("Word" | "Line")) = value["timing"].as_str() {
        attr(&mut out, "itunes:timing", timing);
    }
    out.push('>');
    head(&mut out, value);
    out.push_str("<body");
    time(&mut out, "dur", millis(&value["bodyDur"]));
    out.push('>');
    let mut part = None;
    for (index, row) in rows.iter().enumerate() {
        let ext = row.ext;
        let begin = millis(&ext["divBegin"]);
        let end = millis(&ext["divEnd"]);
        let next = ext["itunes:song-part"].as_str();
        if index == 0 || begin.is_some() || end.is_some() || (next.is_some() && next != part) {
            if index > 0 {
                out.push_str("</div>");
            }
            part = next;
            out.push_str("<div");
            if let Some(name) = part {
                attr(&mut out, "itunes:song-part", name);
            }
            if !matches!((begin, end), (Some(a), Some(b)) if b < a) {
                time(&mut out, "begin", begin);
                time(&mut out, "end", end);
            }
            out.push('>');
        }
        let _ = write!(out, "<p itunes:key=\"L{}\"", index + 1);
        row.timing(&mut out);
        if !row.voice().is_empty() {
            attr(&mut out, "ttm:agent", row.voice());
        }
        out.push('>');
        out.push_str(&row.content);
        out.push_str("</p>");
    }
    out.push_str("</div></body></tt>");
    // Apply the same XML, size and text interpretation as the lyric editor.
    let doc = lyrics::parse_ttml(&out).ok()?;
    doc.lines
        .iter()
        .any(|line| !line.text.trim().is_empty())
        .then_some(out)
}

#[cfg(test)]
mod tests {
    use super::super::decode_lyrics;
    use super::{AppSettings, ITUNES, TTM, TTS, lyrics};
    use roxmltree::Document;
    use serde_json::json;

    const XML: &str = "http://www.w3.org/XML/1998/namespace";

    #[test]
    fn api5_ruby_keeps_each_optional_boundary_out_of_the_main_text() {
        let result = decode_lyrics(
            &json!([{"type":"structured","original":[]}, {
                "type":"structured", "language":"ja", "timing":"Word", "bodyDur":"3s",
                "original":[[100,1000,[[150,800,"A<&",[
                    [null,300,"R1"], [300,600,"R2&"], [600,null,"R3"], [null,null,"R4"]
                ]], [800,950,"B"]]]]
            }]),
            &AppSettings::default(),
        )
        .unwrap();
        let doc = lyrics::Document::parse(&result);
        assert_eq!(doc.lines[0].text, "A<&B");
        assert_eq!(doc.lines[0].words.len(), 2);
        assert_eq!(doc.lines[0].words[0].start, 150);
        assert_eq!(doc.lines[0].words[0].end, 800);
        assert_eq!(doc.render(lyrics::Output::Ttml), result);
        let xml = Document::parse(&result).unwrap();
        let root = xml.root_element();
        assert_eq!(root.attribute((XML, "lang")), Some("ja"));
        assert_eq!(root.attribute((ITUNES, "timing")), Some("Word"));
        let body = root
            .children()
            .find(|node| node.has_tag_name("body"))
            .unwrap();
        assert_eq!(
            body.attribute("dur").and_then(lyrics::parse_time),
            Some(3000)
        );
        let reading = body
            .descendants()
            .find(|node| node.attribute((TTS, "ruby")) == Some("text"))
            .unwrap();
        let syllables: Vec<_> = reading
            .children()
            .filter(|node| node.is_element())
            .map(|node| {
                (
                    node.attribute("begin").and_then(lyrics::parse_time),
                    node.attribute("end").and_then(lyrics::parse_time),
                    node.text().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            syllables,
            [
                (None, Some(300), "R1"),
                (Some(300), Some(600), "R2&"),
                (Some(600), None, "R3"),
                (None, None, "R4")
            ]
        );
    }

    #[test]
    fn api5_sections_agents_and_metadata_are_scoped_and_escaped() {
        let value = json!({
            "timing":"Line",
            "agents":[{"id":"v1","type":"person","name":"A & <B>"},{"id":"v2"}],
            "metadata":[
                {"name":"title","namespace":"ttm","text":"<T>"},
                {"name":"data","namespace":"urn:fixture","attributes":{"key":"\"/><bad/>", "xmlns:ttm":"urn:bad", "bad name":"X"},
                 "children":[{"name":"item","text":"</item><bad/>"}]},
                {"name":"x/><bad/"}, {"name":"p", "text":"X"}
            ],
            "original":[
                [0,500,"A",{"ttm:agent":"v1","divBegin":"0","divEnd":"1000","itunes:song-part":"A&\"B"}],
                [0,700,"B",{"ttm:agent":"v2","ttm:role":"x-bg"}],
                [1000,2000,"C",{"itunes:song-part":"C","divBegin":1000,"divEnd":2000}]
            ]
        });
        let result = decode_lyrics(&value, &AppSettings::default()).unwrap();
        let doc = lyrics::parse_ttml(&result).unwrap();
        assert_eq!(doc.lines.len(), 3);
        assert_eq!(doc.lines[0].voice, "v1");
        assert_eq!(doc.lines[1].voice, "v2");
        assert!(doc.lines[1].background);
        let xml = Document::parse(&result).unwrap();
        assert!(!xml.descendants().any(|n| n.has_tag_name("bad")));
        let agent = xml
            .descendants()
            .find(|n| n.has_tag_name((TTM, "agent")))
            .unwrap();
        assert_eq!(agent.attribute((XML, "id")), Some("v1"));
        assert_eq!(agent.attribute("type"), Some("person"));
        assert_eq!(agent.first_element_child().unwrap().text(), Some("A & <B>"));
        assert!(
            xml.descendants()
                .any(|n| n.has_tag_name((TTM, "title")) && n.text() == Some("<T>"))
        );
        let data = xml
            .descendants()
            .find(|n| n.has_tag_name(("urn:fixture", "data")))
            .unwrap();
        assert_eq!(data.attribute("key"), Some("\"/><bad/>"));
        assert_eq!(
            data.first_element_child().unwrap().text(),
            Some("</item><bad/>")
        );
        let groups: Vec<_> = xml
            .descendants()
            .filter(|n| n.has_tag_name("div"))
            .collect();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].attribute((ITUNES, "song-part")), Some("A&\"B"));
        assert_eq!(
            groups[0].attribute("end").and_then(lyrics::parse_time),
            Some(1000)
        );
        assert_eq!(
            groups[0].children().filter(|n| n.has_tag_name("p")).count(),
            2
        );
        let keys: Vec<_> = xml
            .descendants()
            .filter(|n| n.has_tag_name("p"))
            .map(|n| n.attribute((ITUNES, "key")).unwrap())
            .collect();
        assert_eq!(keys, ["L1", "L2", "L3"]);
    }

    #[test]
    fn api5_secondary_words_respect_both_switches_and_parallel_voices() {
        let value = json!({
            "original":[[0,500,"A",{"ttm:agent":"v1"}],[0,600,"B",{"ttm:agent":"v2"}]],
            "translatedLang":"zh-Hans", "romanizationLang":"ja-Latn",
            "translated":[[0,600,"T2",{"ttm:agent":"v2"}],[0,500,[[5,80,"T"],[80,350,"1"]]]],
            "romanization":[[0,500,[[70,400,"R1"]]],[0,600,"R2"]]
        });
        for (translation, romanization) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let settings = AppSettings {
                lyric_translation: translation,
                lyric_romanization: romanization,
                ..Default::default()
            };
            let result = decode_lyrics(&value, &settings).unwrap();
            let doc = lyrics::parse_ttml(&result).unwrap();
            assert!(!doc.word_sync);
            assert_eq!(
                doc.lines[0].translation,
                if translation { "T1" } else { "" }
            );
            assert_eq!(
                doc.lines[1].translation,
                if translation { "T2" } else { "" }
            );
            assert_eq!(
                doc.lines[0].romanization,
                if romanization { "R1" } else { "" }
            );
            assert_eq!(
                doc.lines[1].romanization,
                if romanization { "R2" } else { "" }
            );
            let xml = Document::parse(&result).unwrap();
            for (enabled, role, language, start) in [
                (translation, "x-translation", "zh-Hans", 5),
                (romanization, "x-roman", "ja-Latn", 70),
            ] {
                let track = xml
                    .descendants()
                    .find(|n| n.attribute((TTM, "role")) == Some(role));
                assert_eq!(track.is_some(), enabled);
                assert_eq!(result.contains(language), enabled);
                if let Some(track) = track {
                    assert_eq!(track.attribute((XML, "lang")), Some(language));
                    assert_eq!(
                        track
                            .first_element_child()
                            .unwrap()
                            .attribute("begin")
                            .and_then(lyrics::parse_time),
                        Some(start)
                    );
                }
            }
        }
    }

    #[test]
    fn compact_tracks_reserve_exact_rows_before_nearby_matches() {
        let result = decode_lyrics(
            &json!({
                "lines":[[10,40,"A"],[50,90,"B"],[150,190,"C"],[500,null,"D"]],
                "translated":[[50,90,"T2"],[12,40,"T1"],[401,590,"T4"]]
            }),
            &AppSettings::default(),
        )
        .unwrap();
        let doc = lyrics::parse_ttml(&result).unwrap();
        assert_eq!(
            doc.lines
                .iter()
                .map(|l| l.translation.as_str())
                .collect::<Vec<_>>(),
            ["T1", "T2", "", "T4"]
        );
    }

    #[test]
    fn empty_and_malformed_payloads_do_not_create_phantom_lines() {
        let settings = AppSettings::default();
        for value in [
            json!(null),
            json!([]),
            json!(" \n "),
            json!({"rawPlainLrc":"[00:00.00] "}),
            json!({"rawTtml":"<tt><body/></tt>"}),
            json!({"original":[null, [0,1," "], [0,1,[]], [-1,10,"A"], [5,4,"B"], [0,1e100,"C"], [0,2,[[3,1,"D"]]]]}),
        ] {
            assert!(decode_lyrics(&value, &settings).is_none(), "{value}");
        }
        let result = decode_lyrics(&json!({
            "original":[false, ["?",12,"X"], [100,150,[[null,null,"Z\u{0}",[["?",null,"X"]]], [0,1,null]]]],
            "translated":[{},[null,10,"T"]], "romanization":null
        }),&settings).unwrap();
        let doc = lyrics::parse_ttml(&result).unwrap();
        assert_eq!(doc.lines.len(), 1);
        assert_eq!(doc.lines[0].text, "Z");
        assert_eq!(doc.lines[0].words[0].start, 100);
        assert_eq!(doc.lines[0].words[0].end, 150);
        assert!(!result.contains("tts:ruby="));
    }

    #[test]
    fn native_ttml_stays_authoritative_with_unmodelled_extensions() {
        let raw = r#"<tt xmlns:test="urn:fixture"><head><metadata><test:extra/></metadata></head><body><div><p begin="1s" test:key="K">A</p></div></body></tt>"#;
        let value = json!({"type":"rawTtml","rawTtml":raw,"original":[[0,100,"B"]]});
        assert_eq!(
            decode_lyrics(&value, &AppSettings::default()).as_deref(),
            Some(raw)
        );
    }
}
