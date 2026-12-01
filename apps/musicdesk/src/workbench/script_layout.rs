use anyhow::{Result, bail};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Usage {
    order: Vec<String>,
    wide: HashSet<String>,
}

impl Usage {
    pub fn is_wide(&self, key: &str) -> bool {
        self.wide.contains(key)
    }

    pub fn position(&self, key: &str) -> usize {
        self.order
            .iter()
            .position(|value| value == key)
            .unwrap_or(usize::MAX)
    }

    fn record(&mut self, key: &str, wide: bool) {
        if self.position(key) == usize::MAX {
            self.order.push(key.to_owned());
        }
        if wide {
            self.wide.insert(key.to_owned());
        }
    }
}

#[derive(Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    start: usize,
    end: usize,
}

fn identifier(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '$' | '\u{200c}' | '\u{200d}')
}

fn quoted_end(source: &str, start: usize, quote: u8, nesting: usize) -> Option<usize> {
    if nesting >= 32 {
        return None;
    }
    let bytes = source.as_bytes();
    let mut cursor = start + 1;
    let mut in_class = false;
    while let Some(&byte) = bytes.get(cursor) {
        match byte {
            b'\\' => cursor += 2,
            b'[' if quote == b'/' => {
                in_class = true;
                cursor += 1;
            }
            b']' if quote == b'/' => {
                in_class = false;
                cursor += 1;
            }
            end if end == quote && !in_class => return Some(cursor + 1),
            b'$' if quote == b'`' && bytes.get(cursor + 1) == Some(&b'{') => {
                let mut depth = 1;
                cursor += 2;
                while depth > 0 {
                    match *bytes.get(cursor)? {
                        b'{' => {
                            depth += 1;
                            cursor += 1;
                        }
                        b'}' => {
                            depth -= 1;
                            cursor += 1;
                        }
                        delimiter @ (b'\'' | b'"' | b'`') => {
                            cursor = quoted_end(source, cursor, delimiter, nesting + 1)?;
                        }
                        b'/' if bytes.get(cursor + 1) == Some(&b'/') => {
                            cursor += source[cursor..].find(['\r', '\n'])?;
                        }
                        b'/' if bytes.get(cursor + 1) == Some(&b'*') => {
                            cursor += 2 + source[cursor + 2..].find("*/")? + 2;
                        }
                        b'/' => return None,
                        _ => cursor += 1,
                    }
                }
            }
            b'\r' | b'\n' if quote == b'/' => return None,
            _ => cursor += 1,
        }
    }
    None
}

fn tokenize(source: &str) -> Result<Vec<Token<'_>>> {
    let mut tokens: Vec<Token<'_>> = Vec::new();
    let mut cursor = 0;
    while cursor < source.len() {
        let tail = &source[cursor..];
        let character = tail.chars().next().unwrap_or_default();
        let start = cursor;
        cursor += character.len_utf8();
        if character.is_whitespace() {
            continue;
        }
        if tail.starts_with("//") {
            cursor = start
                + tail
                    .find(['\r', '\n', '\u{2028}', '\u{2029}'])
                    .unwrap_or(tail.len());
            continue;
        }
        if let Some(comment) = tail.strip_prefix("/*") {
            let Some(end) = comment.find("*/") else {
                bail!("块注释未结束")
            };
            cursor = start + end + 4;
            continue;
        }
        let regex = character == '/'
            && tokens.last().is_none_or(|previous| {
                matches!(
                    previous.text,
                    "(" | "["
                        | "{"
                        | "="
                        | ":"
                        | ","
                        | ";"
                        | "!"
                        | "?"
                        | "&&"
                        | "||"
                        | "=>"
                        | "return"
                        | "case"
                        | "throw"
                )
            });
        if matches!(character, '\'' | '"' | '`') || regex {
            let Some(end) = quoted_end(source, start, character as u8, 0) else {
                bail!("存在未结束或无法安全整理的字符串、模板或正则字面量");
            };
            cursor = end;
        } else if identifier(character) {
            cursor += source[cursor..]
                .chars()
                .take_while(|&ch| identifier(ch))
                .map(char::len_utf8)
                .sum::<usize>();
        } else if let Some(operator) = ["...", "?.", "=>", "==", "!=", "&&", "||", "??"]
            .into_iter()
            .find(|operator| tail.starts_with(operator))
        {
            cursor = start + operator.len();
        }
        tokens.push(Token {
            text: &source[start..cursor],
            start,
            end: cursor,
        });
    }
    Ok(tokens)
}

fn pairs(tokens: &[Token<'_>]) -> Result<Vec<usize>> {
    let mut pairs = vec![usize::MAX; tokens.len()];
    let mut stack = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match token.text {
            "(" | "{" | "[" => stack.push(index),
            ")" | "}" | "]" => {
                let Some(open) = stack.pop() else {
                    bail!("脚本括号不匹配")
                };
                if !matches!(
                    (tokens[open].text, token.text),
                    ("(", ")") | ("{", "}") | ("[", "]")
                ) {
                    bail!("脚本括号不匹配");
                }
                pairs[open] = index;
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        bail!("脚本括号未闭合");
    }
    Ok(pairs)
}

fn key(text: &str) -> Option<&str> {
    let value = text
        .strip_prefix('\'')
        .and_then(|value| value.strip_suffix('\''))
        .or_else(|| {
            text.strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
        })
        .unwrap_or(text);
    (!value.is_empty() && value.chars().all(|ch| identifier(ch) || ch == '-')).then_some(value)
}

fn run_bounds(tokens: &[Token<'_>], pairs: &[usize]) -> Result<(usize, usize)> {
    let Some(signature) = tokens
        .windows(3)
        .position(|part| [part[0].text, part[1].text, part[2].text] == ["function", "run", "("])
    else {
        bail!("未找到 run(ctx, item, input) 函数")
    };
    let params = signature + 2;
    let body = pairs[params] + 1;
    if tokens.get(body).is_none_or(|token| token.text != "{") {
        bail!("run 函数体未闭合");
    }
    Ok((params, body))
}

pub(super) fn analyze(source: &str) -> Result<Usage> {
    let tokens = tokenize(source)?;
    let pairs = pairs(&tokens)?;
    let (params, body) = run_bounds(&tokens, &pairs)?;
    let at = |index: usize| tokens.get(index).map_or("", |token| token.text);
    let next = |index: usize| {
        if pairs[index] == usize::MAX {
            index + 1
        } else {
            pairs[index] + 1
        }
    };
    let mut separators = 0;
    let mut cursor = params + 1;
    let mut input = "input";
    while cursor < pairs[params] {
        if at(cursor) == "," {
            separators += 1;
            if separators == 2 {
                input = key(at(cursor + 1)).unwrap_or(input);
                break;
            }
        }
        cursor = next(cursor);
    }
    let mut usage = Usage::default();
    let mut aliases = HashMap::new();
    let wide_method = |index| {
        matches!(at(index), "." | "?.")
            && matches!(
                at(index + 1),
                "split"
                    | "match"
                    | "matchAll"
                    | "replace"
                    | "replaceAll"
                    | "map"
                    | "filter"
                    | "join"
                    | "reduce"
                    | "flatMap"
            )
    };
    let wide_call = |index: usize| {
        index >= 4
            && at(index - 1) == "("
            && (matches!(
                (at(index - 4), at(index - 3), at(index - 2)),
                ("JSON", ".", "parse") | ("Array", ".", "from") | ("Array", ".", "isArray")
            ) || matches!(at(index - 2), "RegExp" | "resolvePath" | "normalizePath")
                || index >= 6
                    && [at(index - 6), at(index - 5), at(index - 4), at(index - 3)]
                        == ["ctx", ".", "fs", "."])
    };
    for (index, &closing) in pairs.iter().enumerate().take(pairs[body]).skip(body + 1) {
        let token = at(index);
        if token == "{"
            && matches!(at(index - 1), "const" | "let" | "var")
            && at(closing + 1) == "="
            && at(closing + 2) == input
            && !matches!(at(closing + 3), "." | "?." | "[")
        {
            let mut property = index + 1;
            while property < closing {
                if let Some(name) = key(at(property)) {
                    let local = if at(property + 1) == ":" {
                        key(at(property + 2))
                    } else {
                        Some(name)
                    };
                    usage.record(name, local.is_none());
                    if let Some(local) = local {
                        aliases.insert(local, name);
                    }
                }
                while property < closing && at(property) != "," {
                    property = next(property);
                }
                property += 1;
            }
        }
        if token == input && !matches!(at(index - 1), "." | "?.") {
            let access = index + 1 + usize::from(at(index + 1) == "?." && at(index + 2) == "[");
            let field = match at(access) {
                "." | "?." => key(at(access + 1)).map(|name| (name, access + 2)),
                "[" if at(access + 2) == "]" && at(access + 1).starts_with(['\'', '"']) => {
                    key(at(access + 1)).map(|name| (name, access + 3))
                }
                _ => None,
            };
            if let Some((name, end)) = field {
                usage.record(name, wide_method(end) || wide_call(index) || at(end) == "[");
                if index >= 3
                    && at(index - 1) == "="
                    && matches!(at(index - 3), "const" | "let" | "var")
                {
                    aliases.insert(at(index - 2), name);
                }
            }
        } else if let Some(&name) = aliases.get(token)
            && !matches!(at(index - 1), "." | "?.")
            && (wide_method(index + 1) || wide_call(index) || at(index + 1) == "[")
        {
            usage.record(name, true);
        }
    }
    Ok(usage)
}

pub(super) fn format_body(source: &str) -> Result<String> {
    let original = tokenize(source)?;
    let matched = pairs(&original)?;
    let (_, body) = run_bounds(&original, &matched)?;
    let ending = matched[body];
    let mut edits = Vec::new();
    let mut depth = 0usize;
    let mut previous = original[body - 1];
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    for (index, &token) in original.iter().enumerate().take(ending + 1).skip(body) {
        if matches!(token.text, "}" | "]" | ")") {
            depth = depth.saturating_sub(1);
        }
        let line_start = source[..token.start]
            .rfind(['\n', '\r', '\u{2028}', '\u{2029}'])
            .map_or(0, |pos| {
                pos + source[pos..].chars().next().unwrap_or('\n').len_utf8()
            });
        let is_indent = |text: &str| text.bytes().all(|byte| matches!(byte, b' ' | b'\t'));
        let indent = "  ".repeat(depth.min(32));
        if index != body
            && line_start >= previous.end
            && is_indent(&source[line_start..token.start])
        {
            edits.push((line_start, token.start, indent));
        } else if index > body
            && (index == body + 1 || index == ending)
            && is_indent(&source[previous.end..token.start])
            && ending > body + 1
        {
            edits.push((previous.end, token.start, format!("{newline}{indent}")));
        }
        if matches!(token.text, "{" | "[" | "(") {
            depth += 1;
        }
        previous = token;
    }
    let mut formatted = source.to_owned();
    for (start, end, replacement) in edits.into_iter().rev() {
        formatted.replace_range(start..end, &replacement);
    }
    if !tokenize(&formatted)?
        .iter()
        .map(|token| token.text)
        .eq(original.iter().map(|token| token.text))
    {
        bail!("整理会改变脚本内容，已保留原稿");
    }
    Ok(formatted)
}

#[cfg(test)]
mod tests {
    use super::{analyze, format_body};

    #[test]
    fn reads_run_fields_and_aliases_without_comment_string_or_regex_false_positives() {
        let source = r#"
function helper(input) { return input.outside; }
async function run(ctx, item, input) {
    // input.skipped
    const matcher = /input\.regex/;
    const text = "input.string";
    const { folder: destination, verbose = false, options: { nested } } = input;
    ctx.fs.list(destination);
    const first = input['选项'];
    const items = input.items;
    items.map(Boolean);
    return JSON.parse(input?.raw);
}"#;
        let usage = analyze(source).unwrap();
        assert_eq!(
            usage.order,
            ["folder", "verbose", "options", "选项", "items", "raw"]
        );
        for key in ["folder", "options", "items", "raw"] {
            assert!(usage.is_wide(key));
        }
    }

    #[test]
    fn preserves_comments_template_bytes_and_automatic_semicolon_insertion() {
        let source = "function run(ctx, item, input) {\n// 保留注释\nconst template = `first\n    ${`嵌套 ${input.name}`}\nlast`;\nif (input.flag) {\nreturn\n{ template };\n}\nreturn template; }";
        let formatted = format_body(source).unwrap();
        assert!(
            formatted.contains("\n  const template = `first\n    ${`嵌套 ${input.name}`}\nlast`;")
        );
        assert!(formatted.contains("\n    return\n    { template };"));
        assert_eq!(format_body(&formatted).unwrap(), formatted);
        crate::workbench::check_action_syntax(&formatted).unwrap();
        assert!(format_body("function run(ctx, item, input) { return input['bad").is_err());
        assert!(analyze("function run(ctx, item, input) {").is_err());
        assert_eq!(
            format_body("function run() { return 4; }").unwrap(),
            "function run() {\n  return 4;\n}"
        );
    }
}
