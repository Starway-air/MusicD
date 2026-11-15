//! Range-based TTML tree editing. Unknown namespaces, attributes and head metadata survive.
use anyhow::{Context, Result, bail};
use roxmltree::{Document, Node};
use std::ops::Range;
const STYLE: &str = "http://www.w3.org/ns/ttml#styling";
const META: &str = "http://www.w3.org/ns/ttml#metadata";
const ITUNES: &str = "http://music.apple.com/lyric-ttml-internal";
pub const LABELS: [&str; 9] = [
    "开始时间",
    "结束时间",
    "声部",
    "角色",
    "段落名称",
    "注音位置",
    "节点文本 / 注音原字",
    "注音读音",
    "时间容器（par / seq）",
];
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: usize,
    /// Content-derived identity: survives moves and follows the node across a
    /// reparse; falls back to `path` when the node's own text/time changed.
    pub key: String,
    /// Structural position (element-child indices from the body) used as the
    /// secondary identity when `key` changed because the node itself was edited.
    pub path: String,
    pub depth: usize,
    pub kind: String,
    pub text: String,
    pub fields: [String; 9],
    pub ruby: bool,
    pub editable_text: bool,
}
fn nodes<'a>(d: &'a Document<'a>) -> Vec<Node<'a, 'a>> {
    d.descendants()
        .filter(|n| {
            n.is_element()
                && matches!(n.tag_name().name(), "div" | "p" | "span")
                && n.ancestors().any(|a| a.has_tag_name("body"))
        })
        .collect()
}
fn attribute(n: Node<'_, '_>, key: &str) -> String {
    n.attributes()
        .find(|a| a.name() == key)
        .map(|a| a.value().to_string())
        .unwrap_or_default()
}
fn role(n: Node<'_, '_>, value: &str) -> bool {
    n.attributes()
        .any(|a| a.name() == "ruby" && a.value() == value)
}
fn text(n: Node<'_, '_>) -> String {
    n.descendants()
        .filter(|x| x.is_text())
        .filter_map(|x| x.text())
        .collect()
}
fn node_path(n: Node<'_, '_>) -> String {
    let mut parts = Vec::new();
    let mut current = Some(n);
    while let Some(node) = current {
        if node.has_tag_name("body") {
            break;
        }
        let mut index = 0;
        let mut sibling = node.prev_sibling();
        while let Some(previous) = sibling {
            if previous.is_element() {
                index += 1;
            }
            sibling = previous.prev_sibling();
        }
        parts.push(index);
        current = node.parent_element();
    }
    parts.reverse();
    parts
        .iter()
        .map(|index| index.to_string())
        .collect::<Vec<_>>()
        .join(".")
}

/// Appends a suffix when several nodes share the same kind/time/text.
fn unique_key(base: String, seen: &mut std::collections::HashMap<String, usize>) -> String {
    let count = seen.entry(base.clone()).or_insert(0);
    *count += 1;
    if *count == 1 {
        base
    } else {
        format!("{base}#{count}")
    }
}

pub fn entries(source: &str) -> Result<Vec<Entry>> {
    let d = Document::parse(source)?;
    let mut seen = std::collections::HashMap::new();
    Ok(nodes(&d)
        .into_iter()
        .enumerate()
        .map(|(id, n)| {
            let ruby = role(n, "container");
            let editable_text = n.has_tag_name("span") && !n.children().any(|c| c.is_element());
            let base = n.descendants().find(|x| role(*x, "base"));
            let reading = n.descendants().find(|x| role(*x, "text"));
            let kind = n.tag_name().name().to_string();
            let key = unique_key(
                format!(
                    "{kind}|{}|{}|{}",
                    attribute(n, "begin"),
                    attribute(n, "end"),
                    text(n).chars().take(40).collect::<String>()
                ),
                &mut seen,
            );
            Entry {
                id,
                key,
                path: node_path(n),
                depth: n
                    .ancestors()
                    .filter(|a| matches!(a.tag_name().name(), "div" | "p" | "span"))
                    .count()
                    .saturating_sub(1),
                kind: n.tag_name().name().into(),
                text: text(n).chars().take(100).collect(),
                fields: [
                    attribute(n, "begin"),
                    attribute(n, "end"),
                    attribute(n, "agent"),
                    attribute(n, "role"),
                    attribute(n, "song-part"),
                    attribute(n, "rubyPosition"),
                    base.map(text).unwrap_or_else(|| {
                        if editable_text {
                            text(n)
                        } else {
                            String::new()
                        }
                    }),
                    reading.map(text).unwrap_or_default(),
                    attribute(n, "timeContainer"),
                ],
                ruby,
                editable_text,
            }
        })
        .collect())
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn inner(source: &str, n: Node<'_, '_>) -> Result<Range<usize>> {
    let r = n.range();
    let raw = &source[r.clone()];
    if raw.ends_with("/>") {
        bail!("此空节点没有可编辑内容");
    }
    Ok(r.start + raw.find('>').context("缺少开始标签")? + 1
        ..r.start + raw.rfind("</").context("缺少结束标签")?)
}
/// Carry namespace bindings when moving out of the scope that declared them.
fn fragment(source: &str, node: Node<'_, '_>) -> String {
    let mut raw = source[node.range()].to_owned();
    let Some(end) = raw.find('>') else {
        return raw;
    };
    let opening = &raw[..end];
    let mut attrs = String::new();
    for ns in node.namespaces() {
        let key = ns
            .name()
            .map(|p| format!("xmlns:{p}"))
            .unwrap_or_else(|| "xmlns".into());
        let declared = opening.match_indices(&key).any(|(i, _)| {
            i > 0
                && opening.as_bytes()[i - 1].is_ascii_whitespace()
                && opening[i + key.len()..].trim_start().starts_with('=')
        });
        if !declared && ns.name() != Some("xml") {
            attrs.push_str(&format!(" {key}=\"{}\"", escape(ns.uri())));
        }
    }
    let at = end - usize::from(raw.as_bytes()[end - 1] == b'/');
    raw.insert_str(at, &attrs);
    raw
}
fn content_patch(source: &str, node: Node<'_, '_>, value: &str) -> Result<(Range<usize>, String)> {
    let texts = node
        .descendants()
        .filter(|n| n.is_text())
        .collect::<Vec<_>>();
    if texts.len() > 1 {
        bail!("此节点含多个子节点，请选择单个词节点编辑，避免丢失内部时间和排版");
    }
    if let Some(t) = texts.first() {
        return Ok((t.range(), escape(value)));
    }
    let raw = &source[node.range()];
    if let Some(open) = raw.strip_suffix("/>") {
        let name = raw[1..]
            .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .next()
            .context("空节点标签无效")?;
        return Ok((node.range(), format!("{open}>{}</{name}>", escape(value))));
    }
    Ok((inner(source, node)?, escape(value)))
}
fn splice(source: &str, mut changes: Vec<(Range<usize>, String)>) -> Result<String> {
    changes.sort_by_key(|c| c.0.start);
    if changes.windows(2).any(|w| w[0].0.end > w[1].0.start) {
        bail!("重叠的节点修改");
    }
    let mut out = source.to_owned();
    for (r, v) in changes.into_iter().rev() {
        out.replace_range(r, &v);
    }
    Document::parse(&out).context("修改后的 TTML 无效")?;
    Ok(out)
}
fn namespace(source: &str) -> Result<String> {
    let d = Document::parse(source)?;
    let root = d.root_element();
    let mut attrs = String::new();
    for (prefix, uri) in [("mdtts", STYLE), ("mdttm", META), ("mditunes", ITUNES)] {
        match root.lookup_namespace_uri(Some(prefix)) {
            Some(existing) if existing != uri => bail!("TTML 命名空间前缀 {prefix} 已被占用"),
            Some(_) => {}
            None => attrs.push_str(&format!(" xmlns:{prefix}=\"{uri}\"")),
        }
    }
    let at = root.range().start + source[root.range()].find('>').context("根节点无效")?;
    let mut out = source.to_owned();
    out.insert_str(at, &attrs);
    Ok(out)
}
fn set_attr(
    source: &str,
    index: usize,
    key: &str,
    ns: Option<(&str, &str)>,
    value: &str,
) -> Result<String> {
    let d = Document::parse(source)?;
    let all = nodes(&d);
    let n = *all.get(index).context("节点已变更，请重新选择")?;
    let a = n
        .attributes()
        .find(|a| a.name() == key && a.namespace() == ns.map(|v| v.1));
    if let Some(a) = a {
        if a.value() == value {
            return Ok(source.into());
        }
        return splice(
            source,
            vec![if value.is_empty() {
                (a.range(), String::new())
            } else {
                (a.range_value(), escape(value))
            }],
        );
    }
    if value.is_empty() {
        return Ok(source.into());
    }
    let raw = &source[n.range()];
    let end = raw.find('>').context("节点无效")?;
    let at = n.range().start + end - usize::from(raw.as_bytes()[end - 1] == b'/');
    let name = ns
        .map(|(prefix, _)| format!("{prefix}:{key}"))
        .unwrap_or_else(|| key.into());
    splice(
        source,
        vec![(at..at, format!(" {name}=\"{}\"", escape(value)))],
    )
}
pub fn apply(source: &str, index: usize, fields: &[String; 9]) -> Result<String> {
    for v in &fields[..2] {
        if !v.is_empty() && crate::lyrics::parse_time(v).is_none() {
            bail!("请输入有效的 TTML 时间（如 00:01.200 或 1.2s）");
        }
    }
    if let (Some(a), Some(b)) = (
        crate::lyrics::parse_time(&fields[0]),
        crate::lyrics::parse_time(&fields[1]),
    ) && b < a
    {
        bail!("结束时间不能早于开始时间");
    }
    if !fields[5].is_empty() && !["before", "after", "outside"].contains(&fields[5].as_str()) {
        bail!("注音位置为 before、after 或 outside");
    }
    if !fields[8].is_empty() && !["par", "seq"].contains(&fields[8].as_str()) {
        bail!("时间容器为 par 或 seq");
    }
    let mut out = namespace(source)?;
    for (i, key, ns) in [
        (8, "timeContainer", None),
        (0, "begin", None),
        (1, "end", None),
        (2, "agent", Some(("mdttm", META))),
        (3, "role", Some(("mdttm", META))),
        (4, "song-part", Some(("mditunes", ITUNES))),
        (5, "rubyPosition", Some(("mdtts", STYLE))),
    ] {
        out = set_attr(&out, index, key, ns, &fields[i])?;
    }
    let d = Document::parse(&out)?;
    let all = nodes(&d);
    let n = *all.get(index).context("节点不存在")?;
    if role(n, "container") {
        let mut changes = Vec::new();
        for (kind, value) in [("base", &fields[6]), ("text", &fields[7])] {
            let node = n
                .descendants()
                .find(|x| role(*x, kind))
                .context("注音容器缺少 base 或 text 子节点")?;
            if text(node) != *value {
                changes.push(content_patch(&out, node, value)?);
            }
        }
        out = splice(&out, changes)?;
    } else if n.has_tag_name("span")
        && !n.children().any(|c| c.is_element())
        && text(n) != fields[6]
    {
        out = splice(&out, vec![content_patch(&out, n, &fields[6])?])?;
    }
    Ok(out)
}
#[derive(Clone, Copy)]
pub enum Action {
    Wrap,
    Ungroup,
    Previous,
    Next,
    Indent,
    Outdent,
    Ruby,
    RemoveRuby,
}
pub fn action(source: &str, index: usize, action: Action) -> Result<String> {
    let source = namespace(source)?;
    let d = Document::parse(&source)?;
    let all = nodes(&d);
    let n = *all.get(index).context("请先选择节点")?;
    let r = n.range();
    let raw = &source[r.clone()];
    let mut edits = Vec::new();
    match action {
        Action::Wrap => {
            if !matches!(n.tag_name().name(), "div" | "p") {
                bail!("请选择段落或分组");
            }
            edits.push((
                r,
                format!("<div xmlns=\"http://www.w3.org/ns/ttml\">{raw}</div>"),
            ));
        }
        Action::Ungroup => {
            if !n.has_tag_name("div") {
                bail!("只能解除 div 分组");
            }
            let content = n
                .children()
                .map(|child| {
                    if child.is_element() {
                        fragment(&source, child)
                    } else {
                        source[child.range()].to_owned()
                    }
                })
                .collect::<String>();
            edits.push((r, content));
        }
        Action::Previous | Action::Next => {
            let sibling = if matches!(action, Action::Previous) {
                n.prev_siblings().skip(1).find(|x| x.is_element())
            } else {
                n.next_siblings().skip(1).find(|x| x.is_element())
            }
            .context("已到同级边界")?;
            let sr = sibling.range();
            edits.push((r, source[sr.clone()].into()));
            edits.push((sr, raw.into()));
        }
        Action::Indent => {
            let prev = n
                .prev_siblings()
                .skip(1)
                .find(|x| x.is_element())
                .filter(|x| x.has_tag_name("div"))
                .context("前一个同级节点需要是 div 分组")?;
            let at = inner(&source, prev)?.end;
            edits.push((r, String::new()));
            edits.push((at..at, fragment(&source, n)));
        }
        Action::Outdent => {
            let parent = n
                .parent_element()
                .filter(|x| x.has_tag_name("div"))
                .context("当前节点不在 div 分组内")?;
            let at = parent.range().end;
            edits.push((r, String::new()));
            edits.push((at..at, fragment(&source, n)));
        }
        Action::Ruby => {
            if role(n, "container") || !matches!(n.tag_name().name(), "p" | "span") {
                bail!("请选择一个句子或词节点添加注音");
            }
            if n.descendants()
                .any(|x| x.id() != n.id() && role(x, "container"))
            {
                bail!("此节点已有注音，请选择原有注音容器编辑");
            }
            let inside = inner(&source, n)?;
            edits.push((inside.clone(),format!("<span xmlns=\"http://www.w3.org/ns/ttml\" mdtts:ruby=\"container\"><span mdtts:ruby=\"base\">{}</span><span mdtts:ruby=\"text\"></span></span>",&source[inside])));
        }
        Action::RemoveRuby => {
            if !role(n, "container") {
                bail!("请选择注音容器");
            }
            let base = n
                .descendants()
                .find(|x| role(*x, "base"))
                .context("缺少原字节点")?;
            edits.push((r, source[inner(&source, base)?].into()));
        }
    }
    splice(&source, edits)
}
#[derive(Clone, Debug)]
pub struct PreviewRun {
    pub text: String,
    pub reading: String,
    pub after: bool,
}
pub fn ruby_previews(source: &str) -> Vec<Vec<PreviewRun>> {
    fn visit(n: Node<'_, '_>, runs: &mut Vec<PreviewRun>) {
        if n.attributes()
            .any(|a| a.name() == "role" && matches!(a.value(), "x-translation" | "x-roman"))
        {
            return;
        }
        if role(n, "text") {
            return;
        }
        if role(n, "container") {
            let base = n
                .descendants()
                .find(|x| role(*x, "base"))
                .map(text)
                .unwrap_or_default();
            let reading = n
                .descendants()
                .find(|x| role(*x, "text"))
                .map(text)
                .unwrap_or_default();
            runs.push(PreviewRun {
                text: base,
                reading,
                after: attribute(n, "rubyPosition") == "after",
            });
            return;
        }
        if n.is_text() {
            if let Some(t) = n.text() {
                runs.push(PreviewRun {
                    text: t.into(),
                    reading: String::new(),
                    after: false,
                });
            }
        } else {
            for child in n.children() {
                visit(child, runs);
            }
        }
    }
    let Ok(doc) = Document::parse(source) else {
        return Vec::new();
    };
    doc.descendants()
        .filter(|n| n.has_tag_name("p"))
        .map(|n| {
            let mut runs = Vec::new();
            visit(n, &mut runs);
            runs
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::{Action, action, apply, entries};
    const XML: &str = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:x="urn:extension"><head><metadata><x:keep>meta</x:keep></metadata></head><body><div x:id="verse"><p begin="1s" end="2s"><span begin="1s" end="2s">Hello</span></p><div><p begin="3s" end="4s">world</p></div></div></body></tt>"#;
    #[test]
    fn grouping_and_reparenting_keep_nested_metadata_and_unknown_attributes() {
        let out = action(XML, 1, Action::Wrap).unwrap();
        assert!(out.contains("x:id=\"verse\""));
        assert!(out.contains("<x:keep>meta</x:keep>"));
        let restored = action(&out, 1, Action::Ungroup).unwrap();
        assert_eq!(
            entries(&restored).unwrap().len(),
            entries(XML).unwrap().len()
        );
        let moved = action(XML, 3, Action::Previous).unwrap();
        assert!(moved.find("world").unwrap() < moved.find("Hello").unwrap());
        let indented = action(&moved, 3, Action::Indent).unwrap();
        assert!(
            entries(&indented)
                .unwrap()
                .iter()
                .any(|e| e.kind == "p" && e.text == "Hello" && e.depth == 2)
        );
        let outdent = action(&indented, 3, Action::Outdent).unwrap();
        assert!(outdent.contains("<x:keep>meta</x:keep>"));
    }
    #[test]
    fn ruby_visual_edits_keep_timing_and_extension_data() {
        let out = action(XML, 2, Action::Ruby).unwrap();
        let rows = entries(&out).unwrap();
        let ruby = rows.iter().find(|e| e.ruby).unwrap();
        let mut fields = ruby.fields.clone();
        fields[7] = "he & lo".into();
        fields[5] = "before".into();
        let edited = apply(&out, ruby.id, &fields).unwrap();
        assert!(edited.contains("he &amp; lo"));
        assert!(edited.contains("begin=\"1s\""));
        assert!(edited.contains("x:id=\"verse\""));
        let clear = action(&edited, ruby.id, Action::RemoveRuby).unwrap();
        assert!(!clear.contains("ruby=\"container\""));
        assert!(clear.contains(">Hello</span>"));
    }
    #[test]
    fn node_identity_follows_a_moved_node_and_keeps_a_path_for_edits() {
        let source = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s" end="2s">甲</p><p begin="3s" end="4s">乙</p></div></body></tt>"#;
        let before = entries(source).unwrap();
        let second = before.iter().find(|entry| entry.text == "乙").unwrap();
        let moved = action(source, second.id, Action::Previous).unwrap();
        let after = entries(&moved).unwrap();
        let followed = after
            .iter()
            .find(|entry| entry.key == second.key)
            .expect("the moved node keeps its identity");
        assert_eq!(followed.text, "乙");
        assert_ne!(followed.path, second.path, "the structural path changed");

        let edited = apply(
            source,
            second.id,
            &[
                "5s".into(),
                "6s".into(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                "乙".into(),
                String::new(),
                String::new(),
            ],
        )
        .unwrap();
        let after_edit = entries(&edited).unwrap();
        let same_path = after_edit
            .iter()
            .find(|entry| entry.path == second.path)
            .expect("a time edit keeps the structural path");
        assert_eq!(same_path.text, "乙");
    }
    #[test]
    fn invalid_time_and_group_operations_do_not_produce_invalid_xml() {
        let mut fields = entries(XML).unwrap()[1].fields.clone();
        fields[1] = "0.1s".into();
        assert!(apply(XML, 1, &fields).is_err());
        assert!(action(XML, 2, Action::Ungroup).is_err());
    }
}

#[cfg(test)]
mod namespace_regressions {
    use super::{Action, action, entries, ruby_previews};
    #[test]
    fn moving_or_unwrapping_keeps_locally_declared_namespaces() {
        let source = r#"<tt><body><div xmlns:v="urn:voice"><p v:flag="yes" begin="1s">text</p></div></body></tt>"#;
        for action_kind in [Action::Outdent, Action::Ungroup] {
            let out = action(
                source,
                usize::from(matches!(action_kind, Action::Outdent)),
                action_kind,
            )
            .unwrap();
            assert!(out.contains("v:flag=\"yes\""));
            assert!(roxmltree::Document::parse(&out).is_ok());
            assert!(entries(&out).unwrap().iter().any(|e| e.kind == "p"));
        }
    }
    #[test]
    fn ruby_previews_do_not_mix_annotations_and_secondary_tracks_into_the_base() {
        let xml = r#"<tt xmlns:s="http://www.w3.org/ns/ttml#styling" xmlns:m="http://www.w3.org/ns/ttml#metadata"><body><div><p><span s:ruby="container" s:rubyPosition="after"><span s:ruby="base">字</span><span s:ruby="text">zi</span></span><span m:role="x-translation">translation</span></p></div></body></tt>"#;
        let runs = ruby_previews(xml);
        assert_eq!(runs[0][0].text, "字");
        assert_eq!(runs[0][0].reading, "zi");
        assert!(runs[0][0].after);
        assert_eq!(runs[0].len(), 1);
    }
}

#[cfg(test)]
mod leaf_regressions {
    #[test]
    fn empty_self_closing_annotation_and_nested_leaf_are_editable() {
        use super::{apply, entries};
        let source = r#"<tt xmlns:s="http://www.w3.org/ns/ttml#styling"><body><div><p begin="1s" end="2s"><span s:ruby="container"><span s:ruby="base"><span begin="1s" end="1.5s">城</span><span begin="1.5s" end="2s">市</span></span><span s:ruby="text"/></span></p></div></body></tt>"#;
        let rows = entries(source).unwrap();
        let ruby = rows.iter().find(|e| e.ruby).unwrap();
        let mut fields = ruby.fields.clone();
        fields[7] = "cheng shi".into();
        let output = apply(source, ruby.id, &fields).unwrap();
        assert!(output.contains(">cheng shi</span>"));
        let rows = entries(&output).unwrap();
        let leaf = rows
            .iter()
            .find(|e| e.editable_text && e.text == "城")
            .unwrap();
        let mut fields = leaf.fields.clone();
        fields[6] = "诚".into();
        let changed = apply(&output, leaf.id, &fields).unwrap();
        assert!(changed.contains(">诚</span>"));
        assert!(changed.contains("begin=\"1s\""));
        assert!(changed.contains("cheng shi"));
    }
}
