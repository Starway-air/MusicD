//! Offline Liang hyphenation using the ISC hyphen en-US patterns (SPW-compatible).
use serde_json::Value;
use std::{io::Read, sync::OnceLock};
fn definition() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut json = String::new();
        flate2::read::GzDecoder::new(&include_bytes!("../assets/en-us.json.gz")[..])
            .read_to_string(&mut json)
            .expect("bundled English patterns");
        serde_json::from_str(&json).expect("bundled English pattern JSON")
    })
}
pub fn split(word: &str) -> Vec<String> {
    if word.chars().count() < 5
        || !word
            .chars()
            .all(|c| c.is_ascii_alphabetic() || c == '\'' || c == '’')
    {
        return vec![word.into()];
    }
    let normalized = word.to_lowercase().replace('’', "'");
    let data = definition();
    let bounds = if let Some(a) = data[2].get(&normalized).and_then(Value::as_array) {
        a.iter()
            .filter_map(Value::as_u64)
            .map(|n| n as usize)
            .collect::<Vec<_>>()
    } else {
        let text = format!(".{normalized}.");
        let mut weights = vec![0u64; normalized.len() + 1];
        for start in 0..text.len().saturating_sub(2) {
            let mut branch = &data[1];
            for c in text[start..].chars() {
                let Some(node) = branch.get(c.to_string()) else {
                    break;
                };
                let index = if node.is_array() {
                    node[1].as_u64()
                } else {
                    node.as_u64()
                };
                if let Some(a) = index.and_then(|n| data[0][n as usize].as_array()) {
                    for (offset, weight) in a.iter().enumerate() {
                        if let Some(w) = weights.get_mut(start.saturating_sub(1) + offset) {
                            *w = (*w).max(weight.as_u64().unwrap_or(0));
                        }
                    }
                }
                branch = if node.is_array() {
                    &node[0]
                } else if node.is_object() {
                    node
                } else {
                    break;
                };
            }
        }
        (2..=normalized.len() - 2)
            .filter(|i| weights[*i] % 2 == 1)
            .collect()
    };
    let chars = word.chars().collect::<Vec<_>>();
    let mut points = vec![0];
    points.extend(bounds.into_iter().filter(|i| *i > 0 && *i < chars.len()));
    points.push(chars.len());
    points
        .windows(2)
        .map(|p| chars[p[0]..p[1]].iter().collect())
        .collect()
}
/// Preserve all characters; whitespace/punctuation attach to the preceding timing token.
pub fn tokenize(text: &str, syllables: bool) -> Vec<String> {
    fn flush(word: &mut String, out: &mut Vec<String>, syllables: bool) {
        if !word.is_empty() {
            if syllables {
                out.extend(split(word));
            } else {
                out.push(word.clone());
            }
            word.clear();
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if c.is_ascii_alphabetic() || c == '\'' || c == '’' {
            word.push(c);
            continue;
        }
        flush(&mut word, &mut out, syllables);
        if (c.is_whitespace() || c.is_ascii_punctuation()) && !out.is_empty() {
            out.last_mut().unwrap().push(c);
        } else {
            out.push(c.to_string());
        }
    }
    flush(&mut word, &mut out, syllables);
    out
}
#[cfg(test)]
mod tests {
    use super::split;
    #[test]
    fn english_patterns_preserve_spelling_and_punctuation() {
        for word in [
            "beautiful",
            "wonderful",
            "international",
            "music",
            "don't",
            "couldn’t",
            "HELLO",
            "风雨",
        ] {
            assert_eq!(split(word).concat(), word);
        }
        assert!(split("international").len() >= 3);
        assert_eq!(split("cat"), ["cat"]);
        assert_eq!(split("wind-rain"), ["wind-rain"]);
    }
}
