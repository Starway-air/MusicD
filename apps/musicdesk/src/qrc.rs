//! QQ's historical DES variant. Ported from SPW Lyrics (MIT), Copyright 2026 GaBoron.
//! License: licenses/SPW-Lyrics-MIT.txt. Not used for application credentials.
use anyhow::{Result, bail};
use std::io::Read;
fn bit(b: &[u8], n: usize, shift: usize) -> u32 {
    let i = n / 32 * 4 + 3 - n % 32 / 8;
    (((b[i] >> (7 - n % 8)) & 1) as u32) << shift
}
fn perm(v: u32, n: usize, shift: usize) -> u8 {
    (((v >> (31 - n)) & 1) << shift) as u8
}
fn schedule(key: &[u8], decrypt: bool) -> [[u8; 6]; 16] {
    let mut out = [[0; 6]; 16];
    let mut c = 0u32;
    let mut d = 0u32;
    for i in 0..28 {
        c |= bit(key, PC[i], 31 - i);
        d |= bit(key, PD[i], 31 - i);
    }
    for (r, shift) in SHIFTS.iter().enumerate() {
        c = ((c << shift) | (c >> (28 - shift))) & 0xfffffff0;
        d = ((d << shift) | (d >> (28 - shift))) & 0xfffffff0;
        let target = if decrypt { 15 - r } else { r };
        for i in 0..48 {
            out[target][i / 8] |= if i < 24 {
                perm(c, COMP[i], 7 - i % 8)
            } else {
                perm(d, COMP[i] - 27, 7 - i % 8)
            };
        }
    }
    out
}
fn function(input: u32, key: &[u8; 6]) -> u32 {
    let expansion = [
        31, 0, 1, 2, 3, 4, 3, 4, 5, 6, 7, 8, 7, 8, 9, 10, 11, 12, 11, 12, 13, 14, 15, 16, 15, 16,
        17, 18, 19, 20, 19, 20, 21, 22, 23, 24, 23, 24, 25, 26, 27, 28, 27, 28, 29, 30, 31, 0,
    ];
    let mut large = 0u64;
    for p in expansion {
        large = (large << 1) | ((input >> (31 - p)) & 1) as u64;
    }
    let k = key.iter().fold(0u64, |v, b| (v << 8) | *b as u64);
    large ^= k;
    let mut state = 0u32;
    for (i, sbox) in SBOX.iter().enumerate() {
        let six = ((large >> (42 - 6 * i)) & 63) as usize;
        let index = (six & 0x20) | ((six & 0x1f) >> 1) | ((six & 1) << 4);
        state |= (sbox[index] as u32) << (28 - 4 * i);
    }
    let mut out = 0;
    for (i, p) in P.iter().enumerate() {
        out |= ((state >> (31 - p)) & 1) << (31 - i);
    }
    out
}
fn crypt(input: &[u8; 8], keys: &[[u8; 6]; 16]) -> [u8; 8] {
    let mut l = 0;
    let mut r = 0;
    for i in 0..32 {
        l |= bit(input, LEFT[i], 31 - i);
        r |= bit(input, RIGHT[i], 31 - i);
    }
    for k in keys.iter().take(15) {
        let tmp = r;
        r = function(r, k) ^ l;
        l = tmp;
    }
    l ^= function(r, &keys[15]);
    let mut out = [0; 8];
    for group in 0..8 {
        let base = 7 - group;
        let mut v = 0;
        for pair in 0..4 {
            v |= perm(r, base + pair * 8, 7 - pair * 2);
            v |= perm(l, base + pair * 8, 6 - pair * 2);
        }
        out[[3, 2, 1, 0, 7, 6, 5, 4][group]] = v;
    }
    out
}
pub fn decrypt_hex(hex: &str) -> Result<String> {
    let h = hex.trim();
    if h.len() > 4 * 1024 * 1024
        || !h.len().is_multiple_of(16)
        || !h.bytes().all(|b| b.is_ascii_hexdigit())
    {
        bail!("无效 QRC 数据");
    }
    let bytes = (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let key = b"!@#)(*$%123ZXC!@!@#)(NHL";
    let ks = [
        schedule(&key[16..24], true),
        schedule(&key[8..16], false),
        schedule(&key[0..8], true),
    ];
    let mut decoded = Vec::with_capacity(bytes.len());
    for b in bytes.as_chunks::<8>().0 {
        let mut block: [u8; 8] = *b;
        for k in &ks {
            block = crypt(&block, k);
        }
        decoded.extend_from_slice(&block);
    }
    let mut out = String::new();
    flate2::read::ZlibDecoder::new(decoded.as_slice())
        .take(2 * 1024 * 1024 + 1)
        .read_to_string(&mut out)?;
    if out.len() > 2 * 1024 * 1024 {
        bail!("QRC 解压后过大");
    }
    Ok(out.trim_start_matches('\u{feff}').into())
}
pub fn normalize(raw: &str) -> Result<String> {
    let content = if raw.trim_start().starts_with('<') {
        let doc = roxmltree::Document::parse(raw)?;
        doc.descendants()
            .find_map(|n| n.attribute("LyricContent"))
            .unwrap_or(raw)
            .to_owned()
    } else {
        raw.into()
    };
    let mut rows = Vec::new();
    for row in content.lines() {
        let Some(close) = row.find(']') else {
            continue;
        };
        let Some((start, duration)) = row.trim_start_matches('[')[..close - 1].split_once(',')
        else {
            continue;
        };
        let (Ok(start), Ok(duration)) = (start.parse::<u64>(), duration.parse::<u64>()) else {
            continue;
        };
        let mut rest = &row[close + 1..];
        let mut out = format!("[{start},{duration}]");
        while let Some(open) = rest.find('(') {
            let Some(end) = rest[open..].find(')').map(|n| n + open) else {
                break;
            };
            let Some((a, b)) = rest[open + 1..end].split_once(',') else {
                break;
            };
            if a.parse::<u64>().is_err() || b.parse::<u64>().is_err() {
                break;
            }
            out.push_str(&format!("({a},{b},0){}", &rest[..open]));
            rest = &rest[end + 1..];
        }
        rows.push(out);
    }
    if rows.is_empty() {
        Ok(content)
    } else {
        Ok(rows.join("\n"))
    }
}

const PC: [usize; 28] = [
    56, 48, 40, 32, 24, 16, 8, 0, 57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59,
    51, 43, 35,
];
const PD: [usize; 28] = [
    62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 60, 52, 44, 36, 28, 20, 12, 4,
    27, 19, 11, 3,
];
const COMP: [usize; 48] = [
    13, 16, 10, 23, 0, 4, 2, 27, 14, 5, 20, 9, 22, 18, 11, 3, 25, 7, 15, 6, 26, 19, 12, 1, 40, 51,
    30, 36, 46, 54, 29, 39, 50, 44, 32, 47, 43, 48, 38, 55, 33, 52, 45, 41, 49, 35, 28, 31,
];
const LEFT: [usize; 32] = [
    57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61, 53, 45, 37, 29, 21, 13, 5, 63,
    55, 47, 39, 31, 23, 15, 7,
];
const RIGHT: [usize; 32] = [
    56, 48, 40, 32, 24, 16, 8, 0, 58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62,
    54, 46, 38, 30, 22, 14, 6,
];
const P: [usize; 32] = [
    15, 6, 19, 20, 28, 11, 27, 16, 0, 14, 22, 25, 4, 17, 30, 9, 1, 7, 23, 13, 31, 26, 2, 8, 18, 12,
    29, 5, 21, 10, 3, 24,
];
const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
const SBOX: [[u8; 64]; 8] = [
    [
        14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12,
        11, 9, 5, 3, 8, 4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9,
        1, 7, 5, 11, 3, 14, 10, 0, 6, 13,
    ],
    [
        15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 15, 12, 0, 1,
        10, 6, 9, 11, 5, 0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15,
        4, 2, 11, 6, 7, 12, 0, 5, 14, 9,
    ],
    [
        10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5,
        14, 12, 11, 15, 1, 13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6,
        9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12,
    ],
    [
        7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2,
        12, 1, 10, 14, 9, 10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10,
        10, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14,
    ],
    [
        2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15,
        10, 3, 9, 8, 6, 4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14,
        2, 13, 6, 15, 0, 9, 10, 4, 5, 3,
    ],
    [
        12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13,
        14, 0, 11, 3, 8, 9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5,
        15, 10, 11, 14, 1, 7, 6, 0, 8, 13,
    ],
    [
        4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5,
        12, 2, 15, 8, 6, 1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4,
        10, 7, 9, 5, 0, 15, 14, 2, 3, 12,
    ],
    [
        13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6,
        11, 0, 14, 9, 2, 7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10,
        8, 13, 15, 12, 9, 0, 3, 5, 6, 11,
    ],
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_qrc_word_suffixes_to_editable_timing() {
        let text = normalize("[1000,900]你(1000,400)好(1400,500)").unwrap();
        let doc = crate::lyrics::Document::parse(&text);
        assert_eq!(doc.lines[0].text, "你好");
        assert_eq!(doc.lines[0].words[1].end, 1900);
        assert!(decrypt_hex("g0").is_err());
    }
}
