//! Structured lyric editing, lossless raw text and a local audio clock.
use anyhow::{Result, bail};
use std::{fs::File, path::Path};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Preview,
    Lines,
    Words,
    Raw,
    Timing,
    Structure,
    Calibration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimingMark {
    Start,
    Connect,
    End,
}
/// SPW-style down-edge capture: F anchors, G connects, H closes and advances.
/// First/last word boundaries are smart: a new line never inherits a forced connection.
pub(crate) fn mark_word(
    lines: &mut [Line],
    cursor: (usize, usize),
    started: Option<(usize, usize)>,
    mark: TimingMark,
    time: u64,
) -> Result<(Option<(usize, usize)>, bool)> {
    let (li, wi) = cursor;
    let line = lines.get(li).ok_or_else(|| anyhow::anyhow!("没有当前句"))?;
    let word = line
        .words
        .get(wi)
        .ok_or_else(|| anyhow::anyhow!("请先分词并选择当前词"))?;
    let anchor = mark == TimingMark::Start
        || (mark == TimingMark::Connect && wi == 0 && started != Some(cursor));
    if !anchor && time < word.start {
        bail!("词尾早于词首，请先用 F 重新记录词首");
    }
    let last = wi + 1 == line.words.len();
    let next = if !last {
        Some((li, wi + 1))
    } else {
        lines
            .iter()
            .enumerate()
            .skip(li + 1)
            .find(|(_, l)| !l.words.is_empty())
            .map(|(i, _)| (i, 0))
    };
    let line = &mut lines[li];
    if anchor {
        if wi == 0 {
            for w in &mut line.words {
                w.start = w.start.max(time);
                w.end = w.end.max(w.start);
            }
        }
        let word = &mut line.words[wi];
        word.start = time;
        word.end = word.end.max(time);
    } else {
        line.words[wi].end = time;
        if mark == TimingMark::Connect && !last {
            let w = &mut line.words[wi + 1];
            w.start = time;
            w.end = w.end.max(time);
        }
    }
    line.time_ms = line.words.first().map(|w| w.start);
    line.end_ms = line.words.iter().map(|w| w.end).max();
    Ok((
        if anchor { Some(cursor) } else { next },
        anchor || (mark == TimingMark::Connect && !last),
    ))
}
/// Select by playback time rather than document order (TTML may contain parallel groups).
pub(crate) fn playing_line(lines: &[Line], position: u64) -> Option<usize> {
    let latest = lines
        .iter()
        .filter_map(|line| line.time_ms.filter(|&start| start <= position))
        .max()?;
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            line_has_lyrics(line)
                && line.time_ms.is_some_and(|start| {
                    start <= position
                        && match line.end_ms {
                            Some(end) => position < end,
                            None => {
                                start == latest
                                    && line.words.last().is_none_or(|word| {
                                        word.end <= word.start || position < word.end
                                    })
                            }
                        }
                })
        })
        .max_by_key(|(_, line)| (line.time_ms, !line.background, line.voice != "v2"))
        .map(|(index, _)| index)
}

pub(crate) fn display_line_state(
    lines: &[Line],
    position: u64,
) -> Option<(usize, bool, Option<usize>)> {
    let visible = || {
        lines.iter().enumerate().filter_map(|(index, line)| {
            Some((index, line, line.time_ms?)).filter(|(_, line, _)| line_has_lyrics(line))
        })
    };
    let active = playing_line(lines, position);
    let current = active.or_else(|| {
        visible()
            .filter(|(_, _, start)| *start <= position)
            .max_by_key(|(_, line, start)| (*start, !line.background, line.voice != "v2"))
            .map(|(index, _, _)| index)
    })?;
    let start = lines[current].time_ms?;
    let next = visible()
        .filter(|(_, _, time)| *time > start)
        .min_by_key(|(_, line, time)| (*time, line.background, line.voice == "v2"))
        .map(|(index, _, _)| index);
    Some((current, active.is_some(), next))
}

fn line_has_lyrics(line: &Line) -> bool {
    !line.text.trim().is_empty() || line.words.iter().any(|word| !word.text.trim().is_empty())
}

pub(crate) fn audition_lines(document: &Document) -> Vec<Line> {
    if document.original_ttml.is_some() {
        return document.lines.clone();
    }
    let mut grouped: Vec<Line> = Vec::with_capacity(document.lines.len());
    let mut indices = std::collections::HashMap::new();
    for line in &document.lines {
        if let Some(start) = line.time_ms
            && !line.background
            && line.voice.is_empty()
            && line_has_lyrics(line)
        {
            let index = *indices.entry(start).or_insert(grouped.len());
            if let Some(primary) = grouped.get_mut(index)
                && line.words.is_empty()
                && line.end_ms.is_none()
                && line.translation.is_empty()
                && line.romanization.is_empty()
            {
                let text = line.text.trim();
                if [
                    primary.text.as_str(),
                    &primary.translation,
                    &primary.romanization,
                ]
                .iter()
                .any(|previous| previous.trim() == text)
                {
                    continue;
                }
                if primary.translation.trim().is_empty() {
                    primary.translation = text.to_owned();
                    continue;
                }
                if primary.romanization.trim().is_empty() {
                    primary.romanization = text.to_owned();
                }
                continue;
            }
        }
        grouped.push(line.clone());
    }
    grouped
}
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Word {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

#[cfg(test)]
#[test]
fn playback_keeps_the_latest_line_through_instrumental_gaps() {
    let document = Document::parse(
        "[00:01.00]作曲：例\n[00:15.00]<00:15.00>唱<00:18.50>\n[00:20.00]\n[00:25.00]<00:25.00>续<00:28.00>",
    );
    let lines = &document.lines;
    assert_eq!(display_line_state(lines, 999), None);
    assert_eq!(display_line_state(lines, 14999), Some((0, true, Some(1))));
    assert_eq!(display_line_state(lines, 15000), Some((1, true, Some(3))));
    assert_eq!(playing_line(lines, 18600), None);
    assert_eq!(display_line_state(lines, 18600), Some((1, false, Some(3))));
    assert_eq!(display_line_state(lines, 21000), Some((1, false, Some(3))));
    assert_eq!(display_line_state(lines, 30000), Some((3, false, None)));
}

#[cfg(test)]
#[test]
fn tail_word_and_coincident_voices_respect_the_next_distinct_timestamp() {
    let document = Document::parse("[00:01.00]<00:01.00>首<00:02.00>尾\n[00:05.00]下一句");
    assert_eq!(document.lines[0].words[1].end, 5000);
    assert_eq!(playing_line(&document.lines, 4000), Some(0));
    assert_eq!(playing_line(&document.lines, 5000), Some(1));

    let lines = vec![
        Line {
            time_ms: Some(5000),
            text: "下一句".into(),
            ..Default::default()
        },
        Line {
            time_ms: Some(1000),
            text: "主唱".into(),
            ..Default::default()
        },
        Line {
            time_ms: Some(1000),
            end_ms: Some(6000),
            text: "背景".into(),
            background: true,
            ..Default::default()
        },
    ];
    assert_eq!(display_line_state(&lines, 2000), Some((1, true, Some(0))));
    assert_eq!(playing_line(&lines, 5000), Some(0));
    assert_eq!(playing_line(&lines[..=2], 5999), Some(0));
}
/// Stable identity of a lyric line inside the current document.
///
/// Ids are assigned when a document is parsed and carried over across reparses
/// for lines that kept their timestamp and text, so selection can follow the
/// line instead of the array index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LineId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Line {
    pub id: LineId,
    pub time_ms: Option<u64>,
    pub text: String,
    pub end_ms: Option<u64>,
    pub words: Vec<Word>,
    pub translation: String,
    pub romanization: String,
    pub voice: String,
    pub background: bool,
}
#[derive(Clone, Debug)]
pub struct Document {
    pub headers: Vec<String>,
    pub lines: Vec<Line>,
    pub word_sync: bool,
    pub original_ttml: Option<String>,
    next_line_id: u64,
    pub original_lines: Vec<Line>,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            headers: Vec::new(),
            lines: Vec::new(),
            word_sync: false,
            original_ttml: None,
            next_line_id: 1,
            original_lines: Vec::new(),
        }
    }
}

impl Document {
    /// Assigns fresh ids to every line and resets the counter.
    pub fn renumber(&mut self) {
        for (index, line) in self.lines.iter_mut().enumerate() {
            line.id = LineId(index as u64 + 1);
        }
        // The TTML pass-through compares against this snapshot, so its ids must
        // match or an untouched document would look edited.
        for (index, line) in self.original_lines.iter_mut().enumerate() {
            line.id = LineId(index as u64 + 1);
        }
        self.next_line_id = self.lines.len() as u64 + 1;
    }

    pub fn line_id(&self, index: usize) -> Option<LineId> {
        self.lines.get(index).map(|line| line.id)
    }

    pub fn line_index(&self, id: LineId) -> Option<usize> {
        self.lines.iter().position(|line| line.id == id)
    }

    /// Number of timed words on one line (0 when the line has none).
    pub fn word_count(&self, line: usize) -> usize {
        self.lines.get(line).map_or(0, |line| line.words.len())
    }

    /// Keeps a word cursor inside one line after the text changed.
    pub fn clamp_word(&self, line: usize, word: usize) -> usize {
        let count = self.word_count(line);
        if count == 0 { 0 } else { word.min(count - 1) }
    }
    /// Carries ids of lines that kept their timestamp and text across a reparse.
    pub fn carry_ids_from(&mut self, previous: &Document) {
        let available: Vec<(LineId, Option<u64>, &str)> = previous
            .lines
            .iter()
            .map(|line| (line.id, line.time_ms, line.text.as_str()))
            .collect();
        let mut used = std::collections::HashSet::new();
        for line in &mut self.lines {
            let found = available.iter().position(|(id, time, text)| {
                *time == line.time_ms && *text == line.text && !used.contains(id)
            });
            match found {
                Some(position) => {
                    let (id, _, _) = available[position];
                    used.insert(id);
                    line.id = id;
                }
                None => line.id = LineId(0),
            }
        }
        let mut next = previous.next_line_id.max(1);
        for line in &mut self.lines {
            if line.id == LineId(0) {
                line.id = LineId(next);
                next += 1;
            }
        }
        self.next_line_id = next;
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Output {
    Lrc,
    #[default]
    Enhanced,
    Ttml,
    Spl,
}
impl Document {
    pub fn parse(text: &str) -> Self {
        let mut document = Self::parse_untracked(text);
        document.renumber();
        document
    }

    /// Ids are assigned by `parse`; this keeps the parsing body unchanged.
    fn parse_untracked(text: &str) -> Self {
        let normalized = normalize_import(text);
        let text = normalized.as_str();
        let legacy_qrc = text.contains("LyricContent=")
            || text.lines().any(|l| {
                l.starts_with('[')
                    && l.find(']')
                        .is_some_and(|i| l[1..i].contains(',') && !l[i + 1..].starts_with('('))
                    && l.contains('(')
            });
        if legacy_qrc
            && let Ok(decoded) = crate::qrc::normalize(text)
            && decoded != text
        {
            return Self::parse(&decoded);
        }
        if text.trim_start().starts_with('<') && text.contains("<tt") {
            return parse_ttml(text).unwrap_or_default();
        }
        if text.contains("-->") || text.lines().any(|l| l.starts_with("Dialogue:")) {
            return parse_subtitles(text);
        }
        let mut doc = Self::default();
        let mut multi = false;
        for raw in text.lines().filter(|line| !is_tool_header(line)) {
            let mut line = raw.trim_end_matches('\r');
            if let Some(close) = line.find(']')
                && line.starts_with('[')
                && let Some((start, dur)) = line[1..close].split_once(',')
                && let (Ok(start), Ok(dur)) = (start.parse::<u64>(), dur.parse::<u64>())
            {
                let mut words = Vec::new();
                let mut rest = &line[close + 1..];
                while rest.starts_with('(') {
                    let Some(end) = rest.find(')') else {
                        break;
                    };
                    let nums: Vec<_> = rest[1..end].split(',').collect();
                    rest = &rest[end + 1..];
                    let next = rest.find('(').unwrap_or(rest.len());
                    if let (Some(t), Some(d)) = (
                        nums.first().and_then(|n| n.parse::<u64>().ok()),
                        nums.get(1).and_then(|n| n.parse::<u64>().ok()),
                    ) {
                        words.push(Word {
                            start: t,
                            end: t.saturating_add(d),
                            text: rest[..next].into(),
                        });
                    }
                    rest = &rest[next..];
                }
                doc.word_sync = true;
                doc.lines.push(Line {
                    time_ms: Some(start),
                    end_ms: Some(start.saturating_add(dur)),
                    text: words.iter().map(|w| w.text.as_str()).collect(),
                    words,
                    ..Default::default()
                });
                continue;
            }
            let mut stamps = Vec::new();
            while line.starts_with('[') {
                let Some(end) = line.find(']') else {
                    break;
                };
                let Some(t) = parse_time(&line[..=end]) else {
                    break;
                };
                stamps.push(t);
                line = &line[end + 1..];
            }
            if stamps.is_empty()
                && line.starts_with('[')
                && line.ends_with(']')
                && line.contains(':')
            {
                doc.headers.push(line.into());
                continue;
            }
            let normalized = normalize_inline_brackets(line);
            let line = normalized.as_str();
            let mut words = Vec::new();
            let mut content = String::new();
            let mut rest = line;
            let mut end_ms = None;
            while let Some(open) = rest.find('<') {
                content.push_str(&rest[..open]);
                let Some(close) = rest[open..].find('>').map(|i| open + i) else {
                    break;
                };
                let Some(time) = parse_time(&rest[open + 1..close]) else {
                    break;
                };
                if words.is_empty()
                    && open > 0
                    && let Some(start) = stamps.first()
                {
                    words.push(Word {
                        start: *start,
                        end: time,
                        text: rest[..open].into(),
                    });
                }
                rest = &rest[close + 1..];
                let next = rest.find('<').unwrap_or(rest.len());
                let text = &rest[..next];
                if let Some(last) = words.last_mut() {
                    let last: &mut Word = last;
                    last.end = time;
                }
                if text.is_empty() {
                    end_ms = Some(time);
                } else {
                    words.push(Word {
                        start: time,
                        end: time,
                        text: text.into(),
                    });
                    content.push_str(text);
                }
                rest = &rest[next..];
            }
            if words.is_empty() {
                content = line.into();
            } else {
                doc.word_sync = true;
                content.push_str(rest);
            }
            multi |= stamps.len() > 1;
            if stamps.is_empty() {
                stamps.push(u64::MAX);
            }
            for time in stamps {
                doc.lines.push(Line {
                    time_ms: (time != u64::MAX).then_some(time),
                    text: content.clone(),
                    words: words.clone(),
                    end_ms,
                    ..Default::default()
                });
            }
        }
        if multi {
            doc.lines.sort_by_key(|l| l.time_ms.unwrap_or(u64::MAX));
        }
        let mut starts = doc
            .lines
            .iter()
            .filter_map(|line| line.time_ms)
            .collect::<Vec<_>>();
        starts.sort_unstable();
        for line in &mut doc.lines {
            let Some(word) = line.words.last_mut().filter(|word| word.end <= word.start) else {
                continue;
            };
            let next = starts.get(starts.partition_point(|&start| start <= word.start));
            if let Some(&end) = next {
                word.end = end;
            }
        }
        doc
    }
    pub fn losses(&self, format: Output) -> Vec<&'static str> {
        if format == Output::Ttml {
            return Vec::new();
        }
        let mut out = Vec::new();
        if format == Output::Lrc && self.lines.iter().any(|l| !l.words.is_empty()) {
            out.push("逐词时间将转换成逐句时间");
        }
        if self
            .lines
            .iter()
            .any(|l| l.background || !l.voice.is_empty())
        {
            out.push("对唱声部与背景人声将作为普通歌词行保存");
        }
        if self.original_ttml.is_some() {
            out.push("TTML 注音、分组及扩展元数据无法写入此格式");
        }
        out
    }
    pub fn validate(&self) -> Result<()> {
        let mut last = None;
        for line in &self.lines {
            if let Some(time) = line.time_ms {
                if self.original_ttml.is_none() && last.is_some_and(|prev| time < prev) {
                    bail!("句子时间顺序有误，请先排序或修正时间轴");
                }
                last = Some(time);
                if line.end_ms.is_some_and(|end| end < time) {
                    bail!("句末不能早于句首");
                }
            }
            let mut prev = None;
            for w in &line.words {
                if w.end < w.start
                    || (self.original_ttml.is_none() && prev.is_some_and(|p| w.start < p))
                {
                    bail!("逐字时间顺序有误");
                }
                prev = Some(w.start);
            }
        }
        Ok(())
    }
    pub fn serialize_lines(&self) -> Result<String> {
        self.validate()?;
        Ok(self.render_lines())
    }
    pub fn render_lines(&self) -> String {
        self.render(Output::Lrc)
    }
    pub fn render(&self, format: Output) -> String {
        if format == Output::Ttml {
            return self.render_ttml();
        }
        let mut rows = self.headers.clone();
        let mut lines = self.lines.iter().collect::<Vec<_>>();
        lines.sort_by_key(|l| l.time_ms.unwrap_or(0));
        for l in lines {
            let stamp = l
                .time_ms
                .map(|ms| {
                    if format == Output::Lrc {
                        format_lrc_time(ms)
                    } else {
                        format_time(ms)
                    }
                })
                .unwrap_or_default();
            let text = if matches!(format, Output::Enhanced | Output::Spl) && !l.words.is_empty() {
                if format == Output::Spl {
                    format!(
                        "{}{}{}",
                        stamp,
                        l.words
                            .iter()
                            .map(|w| format!(
                                "<{}>{}",
                                format_time(w.start).trim_matches(['[', ']']),
                                w.text
                            ))
                            .collect::<String>(),
                        l.end_ms
                            .or_else(|| l.words.last().map(|w| w.end))
                            .map(format_time)
                            .unwrap_or_default()
                    )
                } else {
                    format!(
                        "{}{}{}",
                        stamp,
                        l.words
                            .iter()
                            .map(|w| format!(
                                "<{}>{}",
                                format_time(w.start).trim_matches(['[', ']']),
                                w.text
                            ))
                            .collect::<String>(),
                        l.end_ms
                            .or_else(|| l.words.last().map(|w| w.end))
                            .map(|t| format!("<{}>", format_time(t).trim_matches(['[', ']'])))
                            .unwrap_or_default()
                    )
                }
            } else {
                format!("{stamp}{}", l.text)
            };
            rows.push(text);
            for secondary in [&l.translation, &l.romanization] {
                if !secondary.is_empty() {
                    rows.push(format!("{stamp}{secondary}"));
                }
            }
        }
        rows.join("\n")
    }
    fn render_ttml(&self) -> String {
        if let Some(template) = &self.original_ttml
            && let Ok(xml) = roxmltree::Document::parse(template)
        {
            let nodes: Vec<_> = xml.descendants().filter(|n| n.has_tag_name("p")).collect();
            let has_nested_p = nodes
                .windows(2)
                .any(|pair| pair[1].range().start < pair[0].range().end);
            if !has_nested_p && nodes.len() == self.lines.len() {
                let mut result = template.clone();
                for (i, node) in nodes.iter().copied().enumerate().rev() {
                    if self.original_lines.get(i) != self.lines.get(i) {
                        if let Some(original) = self
                            .original_lines
                            .iter()
                            .position(|l| Some(l) == self.lines.get(i))
                            && let Some(orig_node) = nodes.get(original)
                        {
                            result.replace_range(node.range(), &template[orig_node.range()]);
                            continue;
                        }
                        if let Some(base) = self.original_lines.get(i)
                            && let Some(patched) =
                                patch_ttml_times(template, node, base, &self.lines[i]).or_else(
                                    || {
                                        patch_ttml_words(template, node, base, &self.lines[i])
                                            .or_else(|| {
                                                patch_ttml_segmentation(
                                                    template,
                                                    node,
                                                    base,
                                                    &self.lines[i],
                                                )
                                            })
                                    },
                                )
                        {
                            result.replace_range(node.range(), &patched);
                            continue;
                        }
                        let mut replacement = self.clone();
                        replacement.original_ttml = None;
                        replacement.original_lines.clear();
                        replacement.lines = vec![self.lines[i].clone()];
                        let standalone = replacement.render_ttml();
                        if let Ok(doc) = roxmltree::Document::parse(&standalone)
                            && let Some(p) = doc.descendants().find(|n| n.has_tag_name("p"))
                        {
                            let p = standalone[p.range()].replacen(
                                "<p",
                                "<p xmlns:ttm=\"http://www.w3.org/ns/ttml#metadata\"",
                                1,
                            );
                            result.replace_range(node.range(), &p);
                        }
                    }
                }
                return result;
            }
            // A structural change may regroup paragraphs, but never discards the source head/root.
            if let Some(body) = xml.descendants().find(|n| n.has_tag_name("body")) {
                let mut plain = self.clone();
                plain.original_ttml = None;
                plain.original_lines.clear();
                let generated = plain.render_ttml();
                if let Ok(xml2) = roxmltree::Document::parse(&generated) {
                    let generated_rows: Vec<_> =
                        xml2.descendants().filter(|n| n.has_tag_name("p")).collect();
                    let mut content = String::from(
                        "<body xmlns:ttm=\"http://www.w3.org/ns/ttml#metadata\"><div>",
                    );
                    for (i, line) in self.lines.iter().enumerate() {
                        if let Some(original) = self.original_lines.iter().position(|l| l == line)
                            && let Some(orig_node) = nodes.get(original)
                        {
                            content.push_str(&template[orig_node.range()]);
                        } else if let Some(p) = generated_rows.get(i) {
                            content.push_str(&generated[p.range()]);
                        }
                    }
                    content.push_str("</div></body>");
                    let mut output = template.clone();
                    output.replace_range(body.range(), &content);
                    return output;
                }
            }
        }
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><tt xmlns=\"http://www.w3.org/ns/ttml\" xmlns:ttm=\"http://www.w3.org/ns/ttml#metadata\" xmlns:itunes=\"http://music.apple.com/lyric-ttml-internal\" xmlns:md=\"urn:musicdesk:lyrics\">",
        );
        if !self.headers.is_empty() {
            out.push_str("<head><metadata>");
            for header in &self.headers {
                out.push_str(&format!("<md:header>{}</md:header>", escape(header)));
            }
            out.push_str("</metadata></head>");
        }
        out.push_str("<body><div>");
        for l in &self.lines {
            let timing = l
                .time_ms
                .map(|t| format!(" begin=\"{}\"", xml_time(t)))
                .unwrap_or_default();
            let end = l
                .end_ms
                .map(|t| format!(" end=\"{}\"", xml_time(t)))
                .unwrap_or_default();
            let voice = if l.voice.is_empty() {
                String::new()
            } else {
                format!(" ttm:agent=\"{}\"", escape(&l.voice))
            };
            out.push_str(&format!("<p{timing}{end}{voice}>"));
            if l.background {
                out.push_str("<span ttm:role=\"x-bg\">");
            }
            if l.words.is_empty() {
                out.push_str(&escape(&l.text));
            } else {
                for w in &l.words {
                    out.push_str(&format!(
                        "<span begin=\"{}\" end=\"{}\">{}</span>",
                        xml_time(w.start),
                        xml_time(w.end),
                        escape(&w.text)
                    ));
                }
            }
            if l.background {
                out.push_str("</span>");
            }
            for (role, text) in [
                ("x-translation", &l.translation),
                ("x-roman", &l.romanization),
            ] {
                if !text.is_empty() {
                    out.push_str(&format!(
                        "<span ttm:role=\"{role}\">{}</span>",
                        escape(text)
                    ));
                }
            }
            out.push_str("</p>");
        }
        out.push_str("</div></body></tt>");
        out
    }
    pub fn shift(&mut self, indices: &[usize], delta: i64) {
        for i in indices {
            if let Some(l) = self.lines.get_mut(*i) {
                let shift = |t: u64| t.saturating_add_signed(delta);
                l.time_ms = l.time_ms.map(shift);
                l.end_ms = l.end_ms.map(shift);
                for w in &mut l.words {
                    w.start = shift(w.start);
                    w.end = shift(w.end);
                }
            }
        }
    }
    pub fn split_word(&mut self, line: usize, word: usize) -> bool {
        let Some(l) = self.lines.get_mut(line) else {
            return false;
        };
        let Some(w) = l.words.get(word) else {
            return false;
        };
        let count = w.text.chars().count();
        if count < 2 {
            return false;
        }
        let offset = w.text.char_indices().nth(count / 2).unwrap().0;
        let mid = w.start + w.end.saturating_sub(w.start) / 2;
        let second = Word {
            start: mid,
            end: w.end,
            text: w.text[offset..].into(),
        };
        l.words[word].text.truncate(offset);
        l.words[word].end = mid;
        l.words.insert(word + 1, second);
        true
    }
    pub fn merge_word(&mut self, line: usize, word: usize) -> bool {
        let Some(l) = self.lines.get_mut(line) else {
            return false;
        };
        if word + 1 >= l.words.len() {
            return false;
        }
        let next = l.words.remove(word + 1);
        l.words[word].text.push_str(&next.text);
        l.words[word].end = l.words[word].end.max(next.end);
        true
    }
    pub fn prepare_syllables(&mut self, index: usize) {
        self.prepare_words(index);
        if let Some(line) = self.lines.get_mut(index) {
            line.words = line
                .words
                .iter()
                .flat_map(|word| {
                    let parts = crate::syllables::tokenize(&word.text, true);
                    let total = word.text.chars().count().max(1) as u128;
                    let duration = word.end.saturating_sub(word.start) as u128;
                    let mut consumed = 0u128;
                    parts.into_iter().map(move |text| {
                        let start = word
                            .start
                            .saturating_add((duration * consumed / total) as u64);
                        consumed += text.chars().count() as u128;
                        Word {
                            start,
                            end: word
                                .start
                                .saturating_add((duration * consumed / total) as u64),
                            text,
                        }
                    })
                })
                .collect();
        }
    }
    pub fn prepare_words(&mut self, index: usize) {
        if let Some(l) = self.lines.get_mut(index) {
            if !l.words.is_empty() {
                return;
            }
            let tokens = crate::syllables::tokenize(&l.text, false);
            let start = l.time_ms.unwrap_or(0);
            let duration = l
                .end_ms
                .unwrap_or(start.saturating_add(3000))
                .saturating_sub(start) as u128;
            let count = tokens.len().max(1) as u128;
            l.words = tokens
                .into_iter()
                .enumerate()
                .map(|(i, text)| Word {
                    start: start.saturating_add((duration * i as u128 / count) as u64),
                    end: start.saturating_add((duration * (i as u128 + 1) / count) as u64),
                    text,
                })
                .collect();
            self.word_sync = true;
        }
    }
}
fn normalize_inline_brackets(line: &str) -> String {
    let mut result = String::new();
    let mut rest = line;
    while let Some(i) = rest.find('[') {
        result.push_str(&rest[..i]);
        let Some(end) = rest[i..].find(']').map(|n| i + n) else {
            result.push_str(&rest[i..]);
            return result;
        };
        if parse_time(&rest[i..=end]).is_some() {
            result.push('<');
            result.push_str(&rest[i + 1..end]);
            result.push('>');
        } else {
            result.push_str(&rest[i..=end]);
        }
        rest = &rest[end + 1..];
    }
    result.push_str(rest);
    result
}
fn parse_subtitles(source: &str) -> Document {
    let mut d = Document::default();
    if source.lines().any(|l| l.starts_with("Dialogue:")) {
        for line in source.lines().filter_map(|l| l.strip_prefix("Dialogue:")) {
            let p: Vec<_> = line.splitn(10, ',').collect();
            if p.len() != 10 {
                continue;
            }
            let mut text = String::new();
            let mut markup = false;
            for c in p[9].chars() {
                match c {
                    '{' => markup = true,
                    '}' => markup = false,
                    _ if !markup => text.push(c),
                    _ => {}
                }
            }
            d.lines.push(Line {
                time_ms: parse_time(p[1]),
                end_ms: parse_time(p[2]),
                text: text.replace("\\N", " ").replace("\\n", " "),
                ..Default::default()
            });
        }
    } else {
        let normalized = source.replace("\r\n", "\n");
        for block in normalized.split("\n\n") {
            let rows: Vec<_> = block.lines().collect();
            if let Some(i) = rows.iter().position(|r| r.contains("-->")) {
                let (a, b) = rows[i].split_once("-->").unwrap();
                d.lines.push(Line {
                    time_ms: parse_time(&a.trim().replace(',', ".")),
                    end_ms: parse_time(&b.trim().replace(',', ".")),
                    text: rows[i + 1..].join(" "),
                    ..Default::default()
                });
            }
        }
    }
    d
}
fn patch_ttml_times(
    source: &str,
    node: roxmltree::Node<'_, '_>,
    old: &Line,
    new: &Line,
) -> Option<String> {
    if old.text != new.text
        || old.translation != new.translation
        || old.romanization != new.romanization
        || old.voice != new.voice
        || old.background != new.background
        || old.words.len() != new.words.len()
        || old
            .words
            .iter()
            .zip(&new.words)
            .any(|(a, b)| a.text != b.text)
    {
        return None;
    }
    let delta_i128 = i128::from(new.time_ms?) - i128::from(old.time_ms?);
    let delta = i64::try_from(delta_i128).ok()?;
    if old.words.iter().zip(&new.words).any(|(a, b)| {
        a.start.saturating_add_signed(delta) != b.start
            || a.end.saturating_add_signed(delta) != b.end
    }) {
        return None;
    }
    let range = node.range();
    let mut edits = Vec::new();
    for n in node.descendants() {
        for attr in n
            .attributes()
            .filter(|a| matches!(a.name(), "begin" | "end"))
        {
            let time = parse_time(attr.value())?;
            let target = if n == node && attr.name() == "end" {
                new.end_ms.unwrap_or(time.saturating_add_signed(delta))
            } else {
                time.saturating_add_signed(delta)
            };
            edits.push((attr.range_value(), xml_time(target)));
        }
    }
    let mut result = source[range.clone()].to_owned();
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    for (r, value) in edits {
        result.replace_range(r.start - range.start..r.end - range.start, &value);
    }
    Some(result)
}
fn ruby_annotation(node: roxmltree::Node<'_, '_>) -> bool {
    node.ancestors().any(|n| {
        n.attributes().any(|a| {
            a.name() == "ruby" && matches!(a.value(), "text" | "textContainer" | "delimiter")
        })
    })
}
fn patch_ttml_words(
    source: &str,
    node: roxmltree::Node<'_, '_>,
    old: &Line,
    new: &Line,
) -> Option<String> {
    if old.translation != new.translation
        || old.romanization != new.romanization
        || old.voice != new.voice
        || old.background != new.background
        || old.words.len() != new.words.len()
        || old.words.is_empty()
    {
        return None;
    }
    let mut edits = std::collections::BTreeMap::<usize, (std::ops::Range<usize>, String)>::new();
    let mut timing = std::collections::HashMap::new();
    let mut i = 0;
    for n in node
        .descendants()
        .filter(|n| n.is_text() && !ruby_annotation(*n))
    {
        let secondary = n.ancestors().any(|n| {
            n.attributes()
                .any(|a| a.name() == "role" && matches!(a.value(), "x-translation" | "x-roman"))
        });
        if secondary
            || n.text()
                .is_some_and(|t| t.trim().is_empty() && t.contains(['\n', '\r', '\t']))
        {
            continue;
        }
        let timed = n
            .ancestors()
            .take_while(|n| !n.has_tag_name("p"))
            .find(|n| n.is_element() && n.attribute("begin").is_some());
        if let Some(timed) = timed {
            let w = new.words.get(i)?;
            if let Some(previous) = timing.insert(timed.id(), (w.start, w.end))
                && previous != (w.start, w.end)
            {
                return None;
            }
            for (key, value) in [("begin", w.start), ("end", w.end)] {
                let a = timed.attributes().find(|a| a.name() == key)?;
                edits.insert(a.range_value().start, (a.range_value(), xml_time(value)));
            }
            if w.text != old.words[i].text {
                edits.insert(n.range().start, (n.range(), escape(&w.text)));
            }
            i += 1;
        }
    }
    if i != new.words.len() {
        return None;
    }
    for (key, value, old_value) in [
        ("begin", new.time_ms, old.time_ms),
        ("end", new.end_ms, old.end_ms),
    ] {
        if value != old_value {
            let a = node.attributes().find(|a| a.name() == key)?;
            edits.insert(a.range_value().start, (a.range_value(), xml_time(value?)));
        }
    }
    let range = node.range();
    let mut output = source[range.clone()].to_owned();
    for (_, (r, value)) in edits.into_iter().rev() {
        output.replace_range(r.start - range.start..r.end - range.start, &value);
    }
    Some(output)
}
/// Retokenize text inside existing timed/ruby nodes, retaining surrounding XML and annotations.
fn patch_ttml_segmentation(
    source: &str,
    node: roxmltree::Node<'_, '_>,
    old: &Line,
    new: &Line,
) -> Option<String> {
    if old.text != new.text
        || old.translation != new.translation
        || old.romanization != new.romanization
        || old.voice != new.voice
        || old.background != new.background
        || old.time_ms != new.time_ms
        || old.end_ms != new.end_ms
        || new.words.is_empty()
    {
        return None;
    }
    if new
        .words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<String>()
        != old.text
    {
        return None;
    }
    let texts = node
        .descendants()
        .filter(|n| n.is_text() && !ruby_annotation(*n))
        .filter(|n| {
            !n.ancestors().any(|a| {
                a.attributes()
                    .any(|v| v.name() == "role" && matches!(v.value(), "x-translation" | "x-roman"))
            })
        })
        .collect::<Vec<_>>();
    if texts.iter().filter_map(|n| n.text()).collect::<String>() != old.text {
        return None;
    }
    let mut offset = 0;
    let words = new
        .words
        .iter()
        .map(|w| {
            let start = offset;
            offset += w.text.len();
            (start..offset, w)
        })
        .collect::<Vec<_>>();
    let mut cursor = 0;
    let mut edits = Vec::new();
    for n in texts {
        let text = n.text()?;
        let from = cursor;
        let to = from + text.len();
        cursor = to;
        let mut replacement = String::new();
        for (r, w) in &words {
            let a = from.max(r.start);
            let b = to.min(r.end);
            if a >= b {
                continue;
            }
            let total = w.text.chars().count().max(1) as u64;
            let duration = w.end.saturating_sub(w.start);
            let begin = w.start + duration * w.text[..a - r.start].chars().count() as u64 / total;
            let end = w.start + duration * w.text[..b - r.start].chars().count() as u64 / total;
            replacement.push_str(&format!(
                "<span xmlns=\"http://www.w3.org/ns/ttml\" begin=\"{}\" end=\"{}\">{}</span>",
                xml_time(begin),
                xml_time(end),
                escape(&w.text[a - r.start..b - r.start])
            ));
        }
        edits.push((n.range(), replacement));
    }
    let range = node.range();
    let mut output = source[range.clone()].to_owned();
    for (r, v) in edits.into_iter().rev() {
        output.replace_range(r.start - range.start..r.end - range.start, &v);
    }
    Some(output)
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn xml_time(ms: u64) -> String {
    format!(
        "{}:{:02}:{:02}.{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
pub fn parse_ttml(source: &str) -> Result<Document> {
    if source.len() > 2 * 1024 * 1024 {
        bail!("TTML 不能超过 2 MiB");
    }
    let xml = roxmltree::Document::parse(source)?;
    let mut out = Document {
        headers: xml
            .descendants()
            .filter(|n| n.has_tag_name(("urn:musicdesk:lyrics", "header")))
            .filter_map(|n| n.text().map(str::to_owned))
            .collect(),
        ..Default::default()
    };
    for p in xml.descendants().filter(|n| n.has_tag_name("p")) {
        let mut l = Line {
            time_ms: p.attribute("begin").and_then(parse_time),
            end_ms: p.attribute("end").and_then(parse_time),
            voice: p
                .attributes()
                .find(|a| a.name() == "agent")
                .map(|a| a.value().to_owned())
                .unwrap_or_default(),
            ..Default::default()
        };
        for n in p
            .descendants()
            .filter(|n| n.is_text() && !ruby_annotation(*n))
        {
            let text = n.text().unwrap_or_default();
            // Pretty-printed XML indentation is not a lyric or a timed word.
            if text.trim().is_empty() && text.contains(['\n', '\r', '\t']) {
                continue;
            }
            let secondary = n.ancestors().find_map(|n| {
                n.attributes()
                    .find(|a| a.name() == "role")
                    .map(|a| a.value())
            });
            match secondary {
                Some("x-translation") => l.translation.push_str(text),
                Some("x-roman") => l.romanization.push_str(text),
                _ => {
                    l.background |= secondary == Some("x-bg");
                    l.text.push_str(text);
                    let timed = n
                        .ancestors()
                        .take_while(|n| !n.has_tag_name("p"))
                        .find(|n| n.is_element() && n.attribute("begin").is_some());
                    if let Some(parent) = timed
                        && let Some(start) = parent.attribute("begin").and_then(parse_time)
                    {
                        l.words.push(Word {
                            start,
                            end: parent
                                .attribute("end")
                                .and_then(parse_time)
                                .unwrap_or(start),
                            text: text.into(),
                        });
                    }
                }
            }
        }
        out.word_sync |= !l.words.is_empty();
        out.lines.push(l);
    }
    if out.lines.is_empty() {
        bail!("TTML 没有可编辑的歌词句");
    }
    out.original_ttml = Some(source.to_owned());
    out.original_lines = out.lines.clone();
    Ok(out)
}
pub fn parse_time(value: &str) -> Option<u64> {
    const MAX_LYRIC_MS: u64 = 86_400_000;
    let s = value.trim().trim_matches(['[', ']', '<', '>']);
    let parsed = if let Some(ms) = s.strip_suffix("ms") {
        ms.parse().ok()?
    } else if let Some(sec) = s.strip_suffix('s') {
        let t = sec.parse::<f64>().ok()?;
        if !t.is_finite() || t < 0. || t > (MAX_LYRIC_MS as f64) / 1000. {
            return None;
        }
        (t * 1000.).round() as u64
    } else if !s.contains(':') {
        s.parse().ok()?
    } else {
        let parts: Vec<_> = s.split(':').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        let (seconds, fraction) = parts
            .last()?
            .split_once('.')
            .unwrap_or((parts.last()?, "0"));
        let sec = seconds.parse::<u64>().ok()?;
        if sec >= 60 || fraction.len() > 3 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let min = parts[parts.len() - 2].parse::<u64>().ok()?;
        if parts.len() == 3 && min >= 60 {
            return None;
        }
        let hour = if parts.len() == 3 {
            parts[0].parse::<u64>().ok()?
        } else {
            0
        };
        hour.checked_mul(3_600_000)?
            .checked_add(min.checked_mul(60_000)?)?
            .checked_add(
                sec * 1000 + fraction.parse::<u64>().ok()? * 10u64.pow(3 - fraction.len() as u32),
            )?
    };
    (parsed <= MAX_LYRIC_MS).then_some(parsed)
}
pub fn format_time(ms: u64) -> String {
    format!("[{:02}:{:02}.{:03}]", ms / 60000, ms / 1000 % 60, ms % 1000)
}

/// Standard two-digit centisecond LRC timestamp (`[mm:ss.xx]`) compatible with external players.
pub fn format_lrc_time(ms: u64) -> String {
    format!(
        "[{:02}:{:02}.{:02}]",
        ms / 60000,
        ms / 1000 % 60,
        (ms % 1000) / 10
    )
}

/// Convert rich lyric formats (TTML, QRC, YRC, Enhanced LRC, subtitles) into
/// standard line-level LRC suitable for embedding into audio file tags.
pub fn embedded_lrc(source: &str) -> String {
    let cleaned = clean_import(source);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let is_rich = trimmed.starts_with('<')
        || trimmed.contains("<tt")
        || trimmed.contains("LyricContent=")
        || trimmed.contains("-->")
        || trimmed.lines().any(|l| {
            let l = l.trim();
            l.starts_with("Dialogue:")
                || l.starts_with('{')
                || (l.starts_with('[')
                    && l.find(']')
                        .is_some_and(|i| l[1..i].contains(',') && l[i + 1..].contains('(')))
                || (l.contains('<') && l.contains('>'))
        });
    if !is_rich {
        return cleaned;
    }
    let doc = Document::parse(&cleaned);
    if doc.lines.is_empty() {
        return cleaned;
    }
    doc.render(Output::Lrc)
}
pub fn list_output_devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let Ok(devices) = rodio::cpal::default_host().output_devices() else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for device in devices {
        let Ok(name) = device.name() else { continue };
        let trimmed = name.trim();
        if !trimmed.is_empty() && !names.iter().any(|existing: &String| existing == trimmed) {
            names.push(trimmed.to_owned());
        }
    }
    names
}

fn open_output_stream(device_name: Option<&str>) -> Result<rodio::OutputStream> {
    use anyhow::Context;
    let target = device_name.map(str::trim).filter(|name| !name.is_empty());
    if let Some(target) = target {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let devices = rodio::cpal::default_host()
            .output_devices()
            .context("无法枚举音频输出设备")?;
        for device in devices {
            if let Ok(name) = device.name()
                && name.trim() == target
            {
                return Ok(rodio::OutputStreamBuilder::from_device(device)?.open_stream()?);
            }
        }
        bail!("未找到指定的音频输出设备：{target}");
    }
    Ok(rodio::OutputStreamBuilder::open_default_stream()?)
}

pub struct Playback {
    _stream: rodio::OutputStream,
    pub sink: std::sync::Arc<rodio::Sink>,
    pub duration_ms: u64,
}
impl Playback {
    #[cfg(test)]
    pub fn samples(samples: Vec<f32>, rate: u32) -> Result<Self> {
        Self::samples_with_device(samples, rate, None)
    }
    pub fn samples_with_device(
        samples: Vec<f32>,
        rate: u32,
        device_name: Option<&str>,
    ) -> Result<Self> {
        let stream = open_output_stream(device_name)?;
        let sink = rodio::Sink::connect_new(stream.mixer());
        let duration_ms = samples.len() as u64 * 1000 / u64::from(rate.max(1));
        sink.append(rodio::buffer::SamplesBuffer::new(1, rate, samples));
        Ok(Self {
            _stream: stream,
            sink: sink.into(),
            duration_ms,
        })
    }
    pub fn open_with_device(path: &Path, device_name: Option<&str>) -> Result<Self> {
        use rodio::Source;
        let decoder = rodio::Decoder::try_from(File::open(path)?)?;
        let duration_ms = decoder
            .total_duration()
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let stream = open_output_stream(device_name)?;
        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.pause();
        sink.append(decoder);
        Ok(Self {
            _stream: stream,
            sink: sink.into(),
            duration_ms,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audition_groups_repeated_timestamps_without_editing_source() {
        let document = Document::parse(
            "[00:01.00]原文\n[00:02.00]下一句\n[00:01.00]Translation\n[00:01.00]yuan wen\n[00:02.00]Next",
        );
        let display = audition_lines(&document);
        assert_eq!(document.lines.len(), 5);
        assert_eq!(display.len(), 2);
        let (current, active, next) = display_line_state(&display, 1_500).unwrap();
        assert!(active);
        assert_eq!(display[current].text, "原文");
        assert_eq!(display[current].translation, "Translation");
        assert_eq!(display[current].romanization, "yuan wen");
        let next = &display[next.unwrap()];
        assert_eq!(next.text, "下一句");
        assert_eq!(next.translation, "Next");
        assert!(next.romanization.is_empty());
    }

    #[test]
    fn audition_preserves_ttml_parallel_voices() {
        let doc = Document::parse(
            r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s" end="2s">Lead</p><p begin="1s" end="3s">Other</p></div></body></tt>"#,
        );
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(audition_lines(&doc), doc.lines);
    }
    #[test]
    fn preserves_headers_and_multistamp_lines() {
        let d = Document::parse("[ar:Artist]\n[offset:-100]\n[00:01.20][00:03.456]hello");
        assert_eq!(d.lines.len(), 2);
        assert_eq!(d.lines[0].time_ms, Some(1200));
        assert!(d.serialize_lines().unwrap().contains("[offset:-100]"));
    }
    #[test]
    fn word_sync_requires_explicit_conversion() {
        let d = Document::parse("[1000,2000](1000,400,0)你(1400,500,0)好");
        assert!(d.word_sync);
        assert_eq!(d.lines[0].text, "你好");
        assert!(Document::parse("[00:01.000]<00:01.000>你<00:01.500>好").word_sync);
    }
    #[test]
    fn validates_time_and_prevents_inverted_axis() {
        assert_eq!(parse_time("[00:60.00]"), None);
        assert_eq!(parse_time("01:02.345"), Some(62345));
        assert!(
            Document::parse("[00:03]a\n[00:01]b")
                .serialize_lines()
                .is_err()
        );
    }
}

/// Convert YRC word offsets to enhanced LRC for interoperable .lrc sidecars.
/// Existing LRC/ELRC and metadata lines pass through untouched.
pub fn sidecar_text(source: &str) -> String {
    if source.trim_start().starts_with('<')
        && let Ok(doc) = parse_ttml(source)
    {
        return doc.render(Output::Enhanced);
    }
    source
        .lines()
        .map(|line| {
            if !line.starts_with('[') {
                return line.to_owned();
            }
            let Some(close) = line.find(']') else {
                return line.to_owned();
            };
            let Some((start, duration)) = line[1..close].split_once(',') else {
                return line.to_owned();
            };
            let (Ok(start), Ok(_)) = (start.parse::<u64>(), duration.parse::<u64>()) else {
                return line.to_owned();
            };
            let mut rest = &line[close + 1..];
            let mut result = format_time(start);
            let mut end = None;
            while let Some(token_end) = rest.find(')') {
                if !rest.starts_with('(') {
                    return line.to_owned();
                }
                let parts: Vec<_> = rest[1..token_end].split(',').collect();
                if parts.len() < 2 {
                    return line.to_owned();
                }
                let (Ok(time), Ok(length)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>())
                else {
                    return line.to_owned();
                };
                rest = &rest[token_end + 1..];
                let next = rest.find('(').unwrap_or(rest.len());
                result.push_str(&format!(
                    "<{}>{}",
                    format_time(time).trim_matches(['[', ']']),
                    &rest[..next]
                ));
                end = Some(time.saturating_add(length));
                rest = &rest[next..];
            }
            if !rest.is_empty() {
                return line.to_owned();
            }
            if let Some(time) = end {
                result.push_str(&format!("<{}>", format_time(time).trim_matches(['[', ']'])));
            }
            result
        })
        .collect::<Vec<_>>()
        .join("\n")
}
#[cfg(test)]
mod sidecar_tests {
    #[test]
    fn yrc_to_elrc_keeps_word_timestamps() {
        let result = super::sidecar_text("[1000,2000](1000,400,0)你(1400,600,0)好");
        assert_eq!(result, "[00:01.000]<00:01.000>你<00:01.400>好<00:02.000>");
        assert!(super::Document::parse(&result).word_sync);
        assert_eq!(
            super::sidecar_text("[ar:Artist]\n[00:01.00]hello"),
            "[ar:Artist]\n[00:01.00]hello"
        );
    }

    #[test]
    fn embedded_lrc_normalizes_rich_formats_to_standard_lrc() {
        let ttml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><div><p begin="1.25s" end="3s"><span begin="1.25s" end="2s">你</span><span begin="2s" end="3s">好</span><span ttm:role="x-translation">Hello</span></p></div></body></tt>"#;
        let out = super::embedded_lrc(ttml);
        assert_eq!(out, "[00:01.25]你好\n[00:01.25]Hello");
        let yrc = "[1000,2000](1000,400,0)你(1400,600,0)好";
        assert_eq!(super::embedded_lrc(yrc), "[00:01.00]你好");
        let plain = "[00:01.000]hello";
        assert_eq!(super::embedded_lrc(plain), "[00:01.000]hello");
    }
}

pub fn convert_chinese(source: &str, traditional: bool) -> Result<String> {
    use ferrous_opencc::{OpenCC, config::BuiltinConfig};
    let converter = OpenCC::from_config(if traditional {
        BuiltinConfig::S2t
    } else {
        BuiltinConfig::T2s
    })?;
    if source.trim_start().starts_with('<') {
        let xml = roxmltree::Document::parse(source)?;
        let mut edits = xml
            .descendants()
            .filter(|n| n.is_text() && n.ancestors().any(|a| a.has_tag_name("p")))
            .map(|n| {
                (
                    n.range(),
                    escape(&converter.convert(n.text().unwrap_or_default())),
                )
            })
            .collect::<Vec<_>>();
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut output = source.to_owned();
        for (range, text) in edits {
            output.replace_range(range, &text);
        }
        Ok(output)
    } else {
        Ok(converter.convert(source))
    }
}
pub fn validate_source(text: &str) -> Result<()> {
    if text.trim_start().starts_with('<') {
        return parse_ttml(text)?.validate();
    }
    for (index, line) in text.lines().enumerate() {
        let mut rest = line;
        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let token = &rest[1..close];
            if token.chars().next().is_some_and(|c| c.is_ascii_digit())
                && token.contains(':')
                && parse_time(token).is_none()
            {
                bail!("第 {} 行时间戳无效，应为 mm:ss.mmm", index + 1);
            }
            rest = &rest[close + 1..];
        }
    }
    Document::parse(text).serialize_lines()?;
    Ok(())
}
#[cfg(test)]
mod validation_tests {
    #[test]
    fn multi_stamps_can_be_interleaved_with_other_lines() {
        assert!(super::validate_source("[00:01.00][00:03.00]repeat\n[00:02.00]middle").is_ok());
    }
    #[test]
    fn malformed_timing_is_rejected() {
        assert!(super::validate_source("[00:72.00]bad").is_err());
        assert!(super::validate_source("[ar:Artist]\nplain lyrics").is_ok());
    }
}

#[cfg(test)]
mod structured_tests {
    use super::{Document, Output, parse_time, parse_ttml, sidecar_text};
    #[test]
    fn background_is_independent_of_lead_or_duet() {
        for voice in ["v1", "v2"] {
            let mut d = Document::parse("[00:01.000]hello");
            d.lines[0].voice = voice.into();
            d.lines[0].background = true;
            let actual = Document::parse(&d.render(Output::Ttml));
            assert_eq!(actual.lines[0].voice, voice);
            assert!(actual.lines[0].background);
            d.lines[0].background = false;
            let actual = Document::parse(&d.render(Output::Ttml));
            assert_eq!(actual.lines[0].voice, voice);
            assert!(!actual.lines[0].background);
        }
    }
    #[test]
    fn edits_and_offsets_preserve_word_timing_and_secondary_tracks() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><custom>keep</custom></metadata></head><body><div><p begin="1.000s" end="3s" ttm:agent="v2"><span begin="1s" end="2s">你</span><span begin="2s" end="3s">好</span><span ttm:role="x-translation">Hello</span><span ttm:role="x-roman">ni hao</span></p></div></body></tt>"#;
        let mut d = parse_ttml(xml).unwrap();
        assert_eq!(d.render(Output::Ttml), xml);
        assert_eq!(d.lines[0].words.len(), 2);
        d.shift(&[0], 250);
        let edited = d.render(Output::Ttml);
        assert!(edited.contains("<custom>keep</custom>"));
        let roundtrip = parse_ttml(&edited).unwrap();
        assert_eq!(roundtrip.lines[0].words[0].start, 1250);
        assert_eq!(roundtrip.lines[0].translation, "Hello");
        assert_eq!(roundtrip.lines[0].voice, "v2");
        assert!(sidecar_text(&edited).contains("<00:01.250>"));
        assert!(!d.render(Output::Lrc).contains("<00:"));
    }
    #[test]
    fn enhanced_lrc_and_spl_roundtrip_every_word() {
        let d = Document::parse("[1000,2000](1000,400,0)你(1400,1600,0)好");
        for format in [Output::Enhanced, Output::Spl, Output::Ttml] {
            let text = d.render(format);
            let actual = Document::parse(&text);
            assert_eq!(actual.lines[0].words, d.lines[0].words);
            assert_eq!(actual.lines[0].text, "你好");
        }
    }
    #[test]
    fn offsets_never_underflow_and_preparation_preserves_existing_words() {
        let mut d = Document::parse("[00:00.050]hello world");
        d.prepare_words(0);
        let original = d.lines[0].words.clone();
        d.prepare_words(0);
        assert_eq!(original, d.lines[0].words);
        d.shift(&[0], -100);
        assert_eq!(d.lines[0].time_ms, Some(0));
        assert_eq!(d.lines[0].words[0].start, 0);
        assert_eq!(parse_time("01:02:03.456"), Some(3723456));
        assert_eq!(parse_time("1250"), Some(1250));
        assert!(parse_ttml("<tt>broken").is_err());
    }
}

#[cfg(test)]
mod workbench_regressions {
    use super::*;
    #[test]
    fn plain_ttml_line_does_not_become_word_timing_after_a_save() {
        let d = Document::parse("[00:01.000]hello world");
        let d = Document::parse(&d.render(Output::Ttml));
        assert!(d.lines[0].words.is_empty());
        assert_eq!(d.lines[0].text, "hello world");
    }
    #[test]
    fn subtitles_and_spl_preserve_text_and_end_time() {
        let srt = Document::parse("1\n00:01:02,300 --> 00:01:04,500\nhello\nworld\n\n");
        assert_eq!(srt.lines[0].time_ms, Some(62300));
        assert_eq!(srt.lines[0].end_ms, Some(64500));
        assert_eq!(srt.lines[0].text, "hello world");
        let ass = Document::parse(
            "Dialogue: 0,0:00:01.20,0:00:02.50,Default,,0,0,0,,{\\i1}hello\\Nworld",
        );
        assert_eq!(ass.lines[0].text, "hello world");
        assert_eq!(ass.lines[0].end_ms, Some(2500));
        let spl = Document::parse("[00:01.000]你[00:01.400]好[00:02.000]");
        assert_eq!(spl.lines[0].words.len(), 2);
        assert_eq!(spl.lines[0].words[1].end, 2000);
        assert_eq!(
            Document::parse(&spl.render(Output::Spl)).lines[0].words,
            spl.lines[0].words
        );
    }
    #[test]
    fn word_cursors_are_clamped_to_the_current_line() {
        let document = Document::parse("[1000,3000](1000,1000,0)风(2000,1000,0)穿");
        assert_eq!(document.word_count(0), 2);
        assert_eq!(document.clamp_word(0, 5), 1);
        assert_eq!(document.clamp_word(0, 1), 1);
        assert_eq!(document.clamp_word(9, 3), 0, "a missing line has no words");
    }

    #[test]
    fn parsed_lines_get_unique_ids_and_can_be_looked_up() {
        let document = Document::parse("[00:01.000]第一句\n[00:02.000]第二句");
        assert_eq!(document.line_id(0), Some(LineId(1)));
        assert_eq!(document.line_id(1), Some(LineId(2)));
        assert_eq!(document.line_index(LineId(2)), Some(1));
        assert_eq!(document.line_index(LineId(99)), None);
    }

    #[test]
    fn carrying_ids_follows_the_same_line_across_an_insertion() {
        let previous = Document::parse("[00:01.000]甲\n[00:02.000]乙");
        let old_second = previous.line_id(1).unwrap();
        let mut next = Document::parse("[00:00.500]新\n[00:01.000]甲\n[00:02.000]乙");
        next.carry_ids_from(&previous);
        assert_eq!(next.line_index(old_second), Some(2));
        let unique: std::collections::HashSet<_> = next.lines.iter().map(|l| l.id).collect();
        assert_eq!(unique.len(), next.lines.len(), "ids stay unique");
    }

    #[test]
    fn carrying_ids_renews_a_line_whose_text_changed() {
        let previous = Document::parse("[00:01.000]甲\n[00:02.000]乙");
        let old_second = previous.line_id(1).unwrap();
        let mut edited = Document::parse("[00:01.000]甲\n[00:02.000]乙（改）");
        edited.carry_ids_from(&previous);
        assert_ne!(edited.line_id(1), Some(old_second));
        assert_eq!(edited.line_id(0), previous.line_id(0));
    }
    #[test]
    fn splitting_and_joining_a_word_keeps_sentence_and_timings() {
        let mut d = Document::parse("[1000,1000](1000,1000,0)你好");
        let before = d.lines[0].clone();
        assert!(d.split_word(0, 0));
        assert_eq!(d.lines[0].words[1].start, 1500);
        assert!(!d.split_word(0, 0));
        assert!(d.merge_word(0, 0));
        assert_eq!(before, d.lines[0]);
        assert!(!d.merge_word(0, 0));
    }
    #[test]
    fn pure_time_shift_preserves_nested_ruby_and_metadata() {
        let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata>retain me</metadata></head><body><div><p begin="1s" end="2s"><span begin="1s" end="2s"><span custom="annotation">字</span></span></p></div></body></tt>"#;
        let mut d = parse_ttml(xml).unwrap();
        d.shift(&[0], 100);
        let text = d.render(Output::Ttml);
        assert!(text.contains("custom=\"annotation\""));
        assert!(text.contains("retain me"));
        let result = parse_ttml(&text).unwrap();
        assert_eq!(result.lines[0].words[0].start, 1100);
        assert!(!d.losses(Output::Lrc).is_empty());
        assert!(d.losses(Output::Ttml).is_empty());
    }
}

#[cfg(test)]
mod chinese_tests {
    #[test]
    fn chinese_conversion_keeps_markup_and_every_timestamp() {
        let raw = r#"<tt><body><div><p begin="1s"><span begin="1s" end="2s">音乐</span></p></div></body></tt>"#;
        let converted = super::convert_chinese(raw, true).unwrap();
        assert!(converted.contains("音樂"));
        assert!(converted.contains(r#"begin="1s" end="2s""#));
        assert_eq!(super::convert_chinese(&converted, false).unwrap(), raw);
    }
}

#[cfg(test)]
mod ttml_preservation_tests {
    use super::*;
    #[test]
    fn edits_keep_ruby_and_structural_edits_keep_source_metadata() {
        let xml = r#"<tt xmlns:tts="http://www.w3.org/ns/ttml#styling"><head><metadata><custom>retain</custom></metadata></head><body><div><p begin="1s" end="2s"><span begin="1s" end="2s" custom="keep"><span tts:ruby="base">字</span><span tts:ruby="text">zi</span></span></p></div></body></tt>"#;
        let mut d = parse_ttml(xml).unwrap();
        assert_eq!(d.lines[0].text, "字");
        d.lines[0].words[0].end = 1800;
        let output = d.render(Output::Ttml);
        assert!(output.contains(r#"tts:ruby="text">zi"#));
        assert!(output.contains(r#"custom="keep""#));
        assert_eq!(parse_ttml(&output).unwrap().lines[0].words[0].end, 1800);
        d.lines.push(Line {
            text: "new line".into(),
            ..Default::default()
        });
        let output = d.render(Output::Ttml);
        assert!(output.contains("<custom>retain</custom>"));
        assert_eq!(parse_ttml(&output).unwrap().lines.len(), 2);
    }
    #[test]
    fn lrc_headers_survive_a_structured_edit() {
        let d = Document::parse("[ar:歌手]\n[00:01.000]歌词");
        let roundtrip = Document::parse(&d.render(Output::Ttml));
        assert_eq!(d.headers, roundtrip.headers);
    }
}

#[cfg(test)]
mod advanced_regressions {
    use super::{Document, Output};
    #[test]
    fn english_syllables_keep_spelling_and_existing_interval() {
        let mut d =
            Document::parse("[00:01.000]<00:01.000>beautiful <00:02.000>international<00:04.000>");
        d.prepare_syllables(0);
        let line = &d.lines[0];
        assert_eq!(
            line.words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<String>(),
            "beautiful international"
        );
        assert!(line.words.len() > 4);
        assert_eq!(line.words.first().unwrap().start, 1000);
        assert_eq!(line.words.last().unwrap().end, 4000);
        assert!(line.words.windows(2).all(|w| w[0].end == w[1].start));
        let parsed = Document::parse(&d.render(Output::Ttml));
        assert_eq!(parsed.lines[0].words, line.words);
        let mut single = Document::parse("[00:01.000]international");
        single.prepare_words(0);
        assert_eq!(single.lines[0].words.len(), 1);
    }
    #[test]
    fn ttml_patching_touches_only_the_edited_line() {
        let source = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s" end="2s">甲</p><p begin="3s" end="4s">乙</p></div></body></tt>"#;
        let mut document = Document::parse(source);
        let before = document.render(Output::Ttml);
        document.lines[1].text = "乙改".into();
        let after = document.render(Output::Ttml);
        let untouched = r#"<p begin="1s" end="2s">甲</p>"#;
        assert!(before.contains(untouched));
        assert!(
            after.contains(untouched),
            "an untouched line keeps its original markup instead of being re-rendered"
        );
        assert!(after.contains("乙改"), "the edited line is patched");
    }
    #[test]
    fn ttml_parallel_groups_keep_document_order_and_export_chronologically() {
        let source = r#"<tt><body><div><p begin="3s" end="4s">A</p></div><div><p begin="1s" end="2s">B</p></div></body></tt>"#;
        let d = Document::parse(source);
        assert!(d.validate().is_ok());
        assert_eq!(d.render(Output::Ttml), source);
        let lrc = d.render(Output::Lrc);
        assert!(lrc.find('B').unwrap() < lrc.find('A').unwrap());
    }
}

#[cfg(test)]
mod ruby_segmentation_regressions {
    #[test]
    fn splitting_english_inside_ruby_preserves_reading_group_and_custom_data() {
        use super::{Document, Output};
        let source = r#"<tt xmlns:s="http://www.w3.org/ns/ttml#styling"><head><metadata><custom>keep</custom></metadata></head><body><div custom="verse"><p begin="1s" end="4s"><span begin="1s" end="4s"><span s:ruby="container"><span s:ruby="base">international</span><span s:ruby="text">reading</span></span></span></p></div></body></tt>"#;
        let mut d = Document::parse(source);
        d.prepare_syllables(0);
        let output = d.render(Output::Ttml);
        assert!(output.contains("s:ruby=\"text\">reading"));
        assert!(output.contains("custom=\"verse\""));
        assert!(output.contains("<custom>keep</custom>"));
        let parsed = Document::parse(&output);
        assert_eq!(parsed.lines[0].text, "international");
        assert!(parsed.lines[0].words.len() > 2);
        assert_eq!(parsed.lines[0].words.first().unwrap().start, 1000);
        assert_eq!(parsed.lines[0].words.last().unwrap().end, 4000);
    }
}

#[cfg(test)]
mod playback_timing_tests {
    use super::{Line, TimingMark, Word, mark_word, playing_line};
    fn lines() -> Vec<Line> {
        vec![
            Line {
                time_ms: Some(1000),
                end_ms: Some(3000),
                words: vec![
                    Word {
                        start: 1000,
                        end: 2000,
                        text: "a".into(),
                    },
                    Word {
                        start: 2000,
                        end: 3000,
                        text: "b".into(),
                    },
                ],
                ..Default::default()
            },
            Line {
                time_ms: Some(5000),
                end_ms: Some(6000),
                words: vec![Word {
                    start: 5000,
                    end: 6000,
                    text: "c".into(),
                }],
                ..Default::default()
            },
        ]
    }
    #[test]
    fn smart_connect_starts_first_connects_middle_and_leaves_line_gap() {
        let mut l = lines();
        let (next, started) = mark_word(&mut l, (0, 0), None, TimingMark::Connect, 1200).unwrap();
        assert_eq!(next, Some((0, 0)));
        assert!(started);
        assert_eq!(l[0].words[0].start, 1200);
        let (next, started) = mark_word(&mut l, (0, 0), next, TimingMark::Connect, 2300).unwrap();
        assert_eq!(next, Some((0, 1)));
        assert!(started);
        assert_eq!(l[0].words[0].end, 2300);
        assert_eq!(l[0].words[1].start, 2300);
        let (next, started) = mark_word(&mut l, (0, 1), next, TimingMark::Connect, 3400).unwrap();
        assert_eq!(next, Some((1, 0)));
        assert!(!started);
        assert_eq!(l[1].words[0].start, 5000);
        let (next, _) = mark_word(&mut l, (1, 0), None, TimingMark::Start, 5500).unwrap();
        assert_eq!(next, Some((1, 0)));
        let (next, _) = mark_word(&mut l, (1, 0), next, TimingMark::End, 6200).unwrap();
        assert_eq!(next, None);
        assert_eq!(l[1].end_ms, Some(6200));
    }
    #[test]
    fn invalid_tail_does_not_mutate_and_parallel_lines_use_time_order() {
        let mut l = lines();
        let before = l.clone();
        assert!(mark_word(&mut l, (0, 0), None, TimingMark::End, 500).is_err());
        assert_eq!(l, before);
        l.swap(0, 1);
        assert_eq!(playing_line(&l, 1500), Some(1));
        assert_eq!(playing_line(&l, 4000), None);
        assert_eq!(playing_line(&l, 5500), Some(0));
    }
}

/// Remove generator fingerprints only; identity, offset and timing are retained.
pub fn clean_import(text: &str) -> String {
    normalize_import(text)
        .lines()
        .filter(|line| !is_tool_header(line))
        .collect::<Vec<_>>()
        .join("\n")
}
fn is_tool_header(line: &str) -> bool {
    let line = line.trim().to_ascii_lowercase();
    ["[tool:", "[re:", "[ve:"]
        .iter()
        .any(|key| line.starts_with(key) && line.ends_with(']'))
}
#[cfg(test)]
mod import_cleanup_tests {
    #[test]
    fn removes_generator_without_touching_identity_offset_or_times() {
        let input =
            "[ti:title]\n[ar:artist]\n[offset:-10]\n[tool:LDDC v0.9.2]\n[00:01.00]tool: is a lyric";
        let clean = super::clean_import(input);
        assert!(!clean.contains("LDDC"));
        assert!(clean.contains("[offset:-10]"));
        assert!(clean.contains("[00:01.00]tool: is a lyric"));
    }
}

/// Accept JSON-escaped payloads and compact LRC emitted without physical newlines.
/// Word timestamps (<...> / inline [...]) remain inside their sentence.
fn normalize_import(text: &str) -> String {
    let mut text = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    if let Ok(serde_json::Value::String(decoded)) = serde_json::from_str::<serde_json::Value>(&text)
    {
        text = decoded;
    } else if !text.contains('\n') && text.contains("\\n") {
        text = text.replace("\\r\\n", "\n").replace("\\n", "\n");
    }
    if !text.trim_start().starts_with('<')
        && !text.contains('\n')
        && !text.contains('<')
        && !text.trim_end().ends_with(']')
    {
        let mut out = String::with_capacity(text.len());
        for (i, ch) in text.char_indices() {
            if ch == '['
                && i > 0
                && !out.ends_with(']')
                && let Some(end) = text[i..].find(']')
                && parse_time(&text[i + 1..i + end]).is_some()
            {
                out.push('\n');
            }
            out.push(ch);
        }
        text = out;
    }
    text
}
#[cfg(test)]
mod imported_format_tests {
    use super::Document;
    #[test]
    fn compact_and_escaped_lrc_produce_separate_lines() {
        for text in [
            "[00:01.00]Always[00:02.00]Online",
            "[00:01.00]Always\\n[00:02.00]Online",
            "\"[00:01.00]Always\\n[00:02.00]Online\"",
        ] {
            assert_eq!(Document::parse(text).lines.len(), 2);
        }
    }
    #[test]
    fn pretty_ttml_ignores_indentation_but_keeps_word_spaces() {
        let d = Document::parse(
            r#"<tt><body><div><p begin="1s" end="3s">
          <span begin="1s" end="2s">Always </span>
          <span begin="2s" end="3s">Online</span>
        </p></div></body></tt>"#,
        );
        assert_eq!(d.lines[0].text, "Always Online");
        assert_eq!(d.lines[0].words.len(), 2);
    }
    #[test]
    fn parse_time_rejects_huge_overflow_values_and_nested_p_ttml_renders_safely() {
        assert_eq!(super::parse_time("9999999999999999999ms"), None);
        assert_eq!(super::parse_time("100000s"), None);
        assert_eq!(super::parse_time("01:02.500"), Some(62_500));
        let nested = r#"<tt><body><div><p begin="1s" end="4s">Outer<p begin="2s" end="3s">Inner</p></p></div></body></tt>"#;
        let mut doc = Document::parse(nested);
        if let Some(first) = doc.lines.first_mut() {
            first.text.push_str(" edited");
        }
        let rendered = doc.render(super::Output::Ttml);
        assert!(rendered.contains("Outer"));
    }
}

#[cfg(test)]
mod qrc_import_tests {
    use super::Document;
    #[test]
    fn qrc_xml_and_word_suffixes_become_real_timed_words() {
        let d = Document::parse(
            r#"<QrcInfos><LyricInfo><Lyric_1 LyricContent="[1000,1000]Always(1000,400) Online(1400,600)&#10;[3000,500]Next(3000,500)"/></LyricInfo></QrcInfos>"#,
        );
        assert_eq!(d.lines.len(), 2);
        assert_eq!(d.lines[0].words.len(), 2);
        assert_eq!(d.lines[0].words[1].end, 2000);
    }
}
