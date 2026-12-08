//! Optional post-processing for matched lyrics: Traditional-to-Simplified conversion
//! and stripping credit header lines (lyricist/composer/arranger/etc.).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LyricPostprocessOptions {
    pub traditional_to_simplified: bool,
    pub strip_credit_headers: bool,
}

const CREDIT_PREFIXES: &[&str] = &[
    "作词",
    "作詞",
    "作曲",
    "编曲",
    "編曲",
    "制作人",
    "製作人",
    "混音",
    "母带",
    "母帶",
    "录音",
    "錄音",
    "和声",
    "和聲",
    "监制",
    "監製",
    "出品",
    "发行",
    "發行",
    "词",
    "詞",
    "曲",
    "lyricist",
    "composer",
    "arranger",
    "producer",
    "mixed by",
    "mastered by",
    "op",
    "sp",
];

fn strip_leading_timestamps(mut line: &str) -> &str {
    loop {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix('[')
            && let Some(end) = rest.find(']')
        {
            let tag = &rest[..end];
            if tag.chars().next().is_some_and(|c| c.is_ascii_digit()) && tag.contains(':') {
                line = &rest[end + 1..];
                continue;
            }
        }
        if let Some(rest) = trimmed.strip_prefix('<')
            && let Some(end) = rest.find('>')
        {
            let tag = &rest[..end];
            if tag.chars().next().is_some_and(|c| c.is_ascii_digit()) && tag.contains(':') {
                line = &rest[end + 1..];
                continue;
            }
        }
        return trimmed;
    }
}

fn is_credit_line(line: &str) -> bool {
    let body = strip_leading_timestamps(line).trim();
    if body.is_empty() || body.chars().count() > 80 {
        return false;
    }
    let lower = body.to_lowercase();
    for prefix in CREDIT_PREFIXES {
        if let Some(after) = lower.strip_prefix(prefix) {
            let trimmed_after = after.trim_start();
            if trimmed_after.starts_with(':')
                || trimmed_after.starts_with('：')
                || trimmed_after.starts_with('/')
                || trimmed_after.starts_with('／')
            {
                return true;
            }
        }
    }
    false
}

pub fn postprocess_lyrics(text: &str, opts: &LyricPostprocessOptions) -> String {
    if text.is_empty() || (!opts.traditional_to_simplified && !opts.strip_credit_headers) {
        return text.to_owned();
    }
    let is_xml = text.trim_start().starts_with('<');
    let mut output = if opts.strip_credit_headers && !is_xml {
        let mut kept = Vec::new();
        for (idx, line) in text.lines().enumerate() {
            if idx < 25 && is_credit_line(line) {
                continue;
            }
            kept.push(line);
        }
        kept.join("\n")
    } else {
        text.to_owned()
    };

    if opts.traditional_to_simplified
        && let Ok(converted) = crate::lyrics::convert_chinese(&output, false)
    {
        output = converted;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_lrc_credit_headers_and_preserves_body() {
        let raw = "[00:00.00]作词：方文山\n[00:01.00]作曲：周杰伦\n[00:02.00]Lyricist: Vincent Fang\n[00:12.34]故事的小黄花\n[00:15.00]从出生那年就飘着";
        let out = postprocess_lyrics(
            raw,
            &LyricPostprocessOptions {
                traditional_to_simplified: false,
                strip_credit_headers: true,
            },
        );
        assert!(!out.contains("作词"));
        assert!(!out.contains("作曲"));
        assert!(!out.contains("Lyricist"));
        assert!(out.contains("故事的小黄花"));
        assert!(out.contains("从出生那年就飘着"));
    }

    #[test]
    fn converts_traditional_to_simplified_and_keeps_ttml_tags() {
        let ttml = "<tt xmlns=\"http://www.w3.org/ns/ttml\"><body><div><p begin=\"00:01.00\" end=\"00:03.00\">音樂與夢想</p></div></body></tt>";
        let out = postprocess_lyrics(
            ttml,
            &LyricPostprocessOptions {
                traditional_to_simplified: true,
                strip_credit_headers: true,
            },
        );
        assert!(out.contains("<p begin=\"00:01.00\" end=\"00:03.00\">"));
        assert!(out.contains("音乐"));
        assert!(out.contains("梦想"));
    }
}
