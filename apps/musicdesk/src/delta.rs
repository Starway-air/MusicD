//! Single-executable subset of the starter WBD1 format. The only accepted entry
//! is musicdesk.exe. No path in a downloaded patch is ever used for file I/O.

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

const EXE: &[u8] = b"musicdesk.exe";
const MAGIC: &[u8; 4] = b"WBD1";
const CODEC_RAW: u8 = 0;
const CODEC_LZMS: u8 = 1;

const OP_COPY: u8 = 1;
const OP_DIFF: u8 = 2;
const OP_INSERT: u8 = 3;

const MAX_DECOMPRESSED_BYTES: usize = 512 * 1024 * 1024;

const WINDOW: usize = 16;
const INDEX_STRIDE: usize = 8;
const TABLE_BITS: usize = 20; // 1M slots = 4 MiB compact hash table
const TABLE_SIZE: usize = 1 << TABLE_BITS;

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256_bytes(data))
}

#[inline]
fn hash_window(slice: &[u8]) -> usize {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in slice {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    ((h >> 32) ^ h) as usize & (TABLE_SIZE - 1)
}

fn encode_ops(old: &[u8], new: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        old.len() <= u32::MAX as usize && new.len() <= u32::MAX as usize,
        "单个文件超过 4 GiB，不支持增量差分"
    );
    let mut ops = Vec::with_capacity((new.len() / 8).max(64));
    let mut literal = Vec::new();
    let flush_literal = |lit: &mut Vec<u8>, out: &mut Vec<u8>| {
        if lit.is_empty() {
            return;
        }
        out.push(OP_INSERT);
        out.extend_from_slice(&(lit.len() as u32).to_le_bytes());
        out.extend_from_slice(lit);
        lit.clear();
    };

    if old.len() < WINDOW {
        literal.extend_from_slice(new);
        flush_literal(&mut literal, &mut ops);
        return Ok(ops);
    }

    // Store (offset + 1) so 0 means an empty bucket.
    let mut table = vec![0u32; TABLE_SIZE];
    let mut off = 0usize;
    while off + WINDOW <= old.len() {
        let slot = hash_window(&old[off..off + WINDOW]);
        table[slot] = (off + 1) as u32;
        off += INDEX_STRIDE;
    }

    let mut pos = 0usize;
    while pos < new.len() {
        if pos + WINDOW <= new.len() {
            let slot = hash_window(&new[pos..pos + WINDOW]);
            let entry = table[slot];
            if entry != 0 {
                let candidate = (entry - 1) as usize;
                if candidate + WINDOW <= old.len()
                    && old[candidate..candidate + WINDOW] == new[pos..pos + WINDOW]
                {
                    flush_literal(&mut literal, &mut ops);
                    let mut len = WINDOW;
                    while candidate + len < old.len()
                        && pos + len < new.len()
                        && old[candidate + len] == new[pos + len]
                    {
                        len += 1;
                    }
                    // Emit exact copy span first.
                    ops.push(OP_COPY);
                    ops.extend_from_slice(&(candidate as u32).to_le_bytes());
                    ops.extend_from_slice(&(len as u32).to_le_bytes());
                    pos += len;

                    // Try extending across small local byte mutations (e.g. PE relative offsets).
                    let mut d_old = candidate + len;
                    let mut d_pos = pos;
                    loop {
                        let avail =
                            (old.len().saturating_sub(d_old)).min(new.len().saturating_sub(d_pos));
                        let probe = avail.min(32);
                        if probe < 8 {
                            break;
                        }
                        let mut matches = 0usize;
                        for i in 0..probe {
                            if old[d_old + i] == new[d_pos + i] {
                                matches += 1;
                            }
                        }
                        if matches * 2 < probe {
                            break;
                        }
                        // Extend while the trailing window still shows >= 50% similarity.
                        let mut d_len = 0usize;
                        while d_old + d_len < old.len() && d_pos + d_len < new.len() {
                            let step = (old.len() - (d_old + d_len))
                                .min(new.len() - (d_pos + d_len))
                                .min(32);
                            let mut same = 0usize;
                            for i in 0..step {
                                if old[d_old + d_len + i] == new[d_pos + d_len + i] {
                                    same += 1;
                                }
                            }
                            if same == step && step >= WINDOW {
                                // Hand back to fast exact COPY matching.
                                break;
                            }
                            if same * 2 < step {
                                break;
                            }
                            d_len += step;
                        }
                        if d_len == 0 {
                            break;
                        }
                        ops.push(OP_DIFF);
                        ops.extend_from_slice(&(d_old as u32).to_le_bytes());
                        ops.extend_from_slice(&(d_len as u32).to_le_bytes());
                        ops.reserve(d_len);
                        for i in 0..d_len {
                            ops.push(new[d_pos + i].wrapping_sub(old[d_old + i]));
                        }
                        d_old += d_len;
                        d_pos += d_len;
                        pos = d_pos;
                        if d_old + WINDOW <= old.len()
                            && d_pos + WINDOW <= new.len()
                            && old[d_old..d_old + WINDOW] == new[d_pos..d_pos + WINDOW]
                        {
                            break;
                        }
                    }
                    continue;
                }
            }
        }
        literal.push(new[pos]);
        pos += 1;
    }
    flush_literal(&mut literal, &mut ops);
    Ok(ops)
}

fn decode_ops(old: &[u8], ops: &[u8], target_size: usize) -> Result<Vec<u8>> {
    ensure!(
        target_size <= MAX_DECOMPRESSED_BYTES,
        "目标文件体积超过安全上限"
    );
    let mut out = Vec::with_capacity(target_size);
    let mut cur = 0usize;
    let read_u32 = |data: &[u8], offset: &mut usize| -> Result<u32> {
        let end = offset.checked_add(4).context("补丁指令提前结束")?;
        let slice = data.get(*offset..end).context("补丁指令越界")?;
        *offset = end;
        Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };
    while cur < ops.len() {
        let op = ops[cur];
        cur += 1;
        match op {
            OP_COPY => {
                let old_off = read_u32(ops, &mut cur)? as usize;
                let len = read_u32(ops, &mut cur)? as usize;
                let old_end = old_off.checked_add(len).context("COPY 偏移溢出")?;
                let src = old
                    .get(old_off..old_end)
                    .context("COPY 引用超出旧文件范围")?;
                ensure!(
                    out.len().checked_add(len).is_some_and(|n| n <= target_size),
                    "COPY 超出目标文件长度"
                );
                out.extend_from_slice(src);
            }
            OP_DIFF => {
                let old_off = read_u32(ops, &mut cur)? as usize;
                let len = read_u32(ops, &mut cur)? as usize;
                let old_end = old_off.checked_add(len).context("DIFF 偏移溢出")?;
                let diff_end = cur.checked_add(len).context("DIFF 数据越界")?;
                let src = old
                    .get(old_off..old_end)
                    .context("DIFF 引用超出旧文件范围")?;
                let diffs = ops.get(cur..diff_end).context("DIFF 数据提前结束")?;
                ensure!(
                    out.len().checked_add(len).is_some_and(|n| n <= target_size),
                    "DIFF 超出目标文件长度"
                );
                out.reserve(len);
                for (a, d) in src.iter().zip(diffs.iter()) {
                    out.push(a.wrapping_add(*d));
                }
                cur = diff_end;
            }
            OP_INSERT => {
                let len = read_u32(ops, &mut cur)? as usize;
                let end = cur.checked_add(len).context("INSERT 数据越界")?;
                let slice = ops.get(cur..end).context("INSERT 数据提前结束")?;
                ensure!(
                    out.len().checked_add(len).is_some_and(|n| n <= target_size),
                    "INSERT 超出目标文件长度"
                );
                out.extend_from_slice(slice);
                cur = end;
            }
            other => bail!("未知的补丁指令：0x{other:02X}"),
        }
    }
    ensure!(
        out.len() == target_size,
        "还原后文件长度不匹配（预期 {target_size}，实际 {}）",
        out.len()
    );
    Ok(out)
}

#[cfg(windows)]
mod codec {
    use anyhow::{Context, Result};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Storage::Compression::{
        COMPRESS_ALGORITHM_LZMS, CloseCompressor, CloseDecompressor, Compress, CreateCompressor,
        CreateDecompressor, Decompress,
    };

    pub(super) fn compress_lzms(input: &[u8]) -> Option<Vec<u8>> {
        transform(input, input.len().saturating_add(1024 * 1024), true)
    }

    pub(super) fn decompress_lzms(input: &[u8], limit: usize) -> Result<Vec<u8>> {
        transform(input, limit, false).context("LZMS 解压失败或体积超限")
    }

    fn transform(input: &[u8], limit: usize, encode: bool) -> Option<Vec<u8>> {
        // Both Windows APIs use the same two-call sizing convention. The
        // reported compression capacity can exceed the actual number written.
        let create = if encode {
            CreateCompressor
        } else {
            CreateDecompressor
        };
        let run = if encode { Compress } else { Decompress };
        let close = if encode {
            CloseCompressor
        } else {
            CloseDecompressor
        };
        let mut handle = null_mut();
        // SAFETY: the input is live across both synchronous calls. Only the
        // second call writes, into an initialized buffer of the advertised size.
        unsafe {
            if create(COMPRESS_ALGORITHM_LZMS, null(), &mut handle) == 0 {
                return None;
            }
            let mut needed = 0usize;
            run(
                handle,
                input.as_ptr().cast(),
                input.len(),
                null_mut(),
                0,
                &mut needed,
            );
            let result = if needed == 0 || needed > limit {
                None
            } else {
                let mut bytes = vec![0u8; needed];
                let mut size = 0usize;
                let ok = run(
                    handle,
                    input.as_ptr().cast(),
                    input.len(),
                    bytes.as_mut_ptr().cast(),
                    bytes.len(),
                    &mut size,
                );
                bytes.truncate(size);
                (ok != 0 && size > 0 && size <= needed).then_some(bytes)
            };
            close(handle);
            result
        }
    }
}

#[cfg(not(windows))]
mod codec {
    use anyhow::{Result, bail};
    pub(super) fn compress_lzms(_input: &[u8]) -> Option<Vec<u8>> {
        None
    }
    pub(super) fn decompress_lzms(_input: &[u8], _limit: usize) -> Result<Vec<u8>> {
        bail!("LZMS 仅在 Windows 上受支持")
    }
}

/// Produce a patch compatible with the template, independent of local file names.
pub fn create_patch(old: &[u8], new: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        old.len() <= MAX_DECOMPRESSED_BYTES && new.len() <= MAX_DECOMPRESSED_BYTES,
        "文件体积超过更新上限"
    );
    let ops = encode_ops(old, new)?;
    let mut body = Vec::with_capacity(ops.len() + 100);
    body.extend_from_slice(&(EXE.len() as u16).to_le_bytes());
    body.extend_from_slice(EXE);
    body.extend_from_slice(&sha256_bytes(old));
    body.extend_from_slice(&sha256_bytes(new));
    body.extend_from_slice(&(new.len() as u64).to_le_bytes());
    body.extend_from_slice(&(ops.len() as u64).to_le_bytes());
    body.extend_from_slice(&ops);
    drop(ops);
    ensure!(body.len() <= MAX_DECOMPRESSED_BYTES, "补丁体积超限");
    let (codec, payload) = match codec::compress_lzms(&body) {
        Some(data) if data.len() < body.len() => (CODEC_LZMS, data),
        _ => (CODEC_RAW, body),
    };
    let mut out = Vec::with_capacity(7 + payload.len());
    out.extend_from_slice(MAGIC);
    out.push(codec);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Rebuild in memory. The caller supplies the independent release size and
/// digest, so a self-consistent patch for a different executable cannot win.
pub fn apply_patch(
    patch: &[u8],
    old: &[u8],
    base_sha256: &str,
    size: u64,
    expected: &str,
) -> Result<Vec<u8>> {
    ensure!(
        patch.starts_with(MAGIC) && patch.get(5..7) == Some(&[1, 0]),
        "需要仅含一个文件的 WBD1 补丁"
    );
    ensure!(size <= MAX_DECOMPRESSED_BYTES as u64, "目标文件体积超限");
    let limit = (size as usize)
        .saturating_mul(2)
        .saturating_add(4096)
        .min(MAX_DECOMPRESSED_BYTES);
    let body = match patch[4] {
        CODEC_RAW if patch.len() - 7 <= limit => Cow::Borrowed(&patch[7..]),
        CODEC_LZMS => Cow::Owned(codec::decompress_lzms(&patch[7..], limit)?),
        _ => bail!("补丁压缩算法不受支持或体积超限"),
    };
    let mut input = body.as_ref();
    fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
        let (bytes, tail) = input.split_at_checked(len).context("补丁数据提前结束")?;
        *input = tail;
        Ok(bytes)
    }
    let name_len = u16::from_le_bytes(take(&mut input, 2)?.try_into()?) as usize;
    ensure!(
        take(&mut input, name_len)? == EXE,
        "补丁目标文件不在白名单内"
    );
    let base = take(&mut input, 32)?;
    let target = take(&mut input, 32)?;
    let target_size = u64::from_le_bytes(take(&mut input, 8)?.try_into()?);
    let ops_len = u64::from_le_bytes(take(&mut input, 8)?.try_into()?);
    ensure!(ops_len == input.len() as u64, "补丁指令长度无效");
    ensure!(
        target_size == size && hex::encode(target).eq_ignore_ascii_case(expected),
        "补丁目标与完整包不符"
    );
    ensure!(
        hex::encode(base).eq_ignore_ascii_case(base_sha256) && sha256_bytes(old) == base,
        "本地基准文件校验不匹配"
    );
    let rebuilt = decode_ops(old, input, size as usize)?;
    ensure!(
        sha256_bytes(&rebuilt) == target,
        "增量还原 SHA-256 校验失败"
    );
    Ok(rebuilt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mutated_binary_and_reject_mismatches() {
        let old: Vec<u8> = (0u32..32768)
            .flat_map(|i| i.wrapping_mul(2654435761).to_le_bytes())
            .collect();
        let mut new = old.clone();
        for i in (4096..6000).step_by(64) {
            new[i] ^= 1;
        }
        new.splice(20_000..20_000, [0x90; 256]);
        new.drain(80_000..80_128);
        let patch = create_patch(&old, &new).unwrap();
        let original = sha256_hex(&old);
        let hash = sha256_hex(&new);
        let size = new.len() as u64;
        assert!(patch.len() < new.len() / 8);
        assert_eq!(
            apply_patch(&patch, &old, &original, size, &hash).unwrap(),
            new
        );
        assert!(apply_patch(&patch, b"other", &original, size, &hash).is_err());
        assert!(apply_patch(&patch, &old, &original, size, &sha256_hex(&old)).is_err());
        assert!(apply_patch(&patch, &old, &original, size - 1, &hash).is_err());
        assert!(apply_patch(&patch, &old, &hash, size, &hash).is_err());
        for len in 0..8 {
            assert!(apply_patch(&patch[..len], &old, &original, size, &hash).is_err());
        }
    }

    #[test]
    fn handles_lzms_and_rejects_extra_files_and_unsafe_names() {
        let new = b"MusicDesk binary compression fixture ".repeat(2048);
        let patch = create_patch(&[], &new).unwrap();
        let apply = |p: &[u8]| {
            apply_patch(
                p,
                &[],
                &sha256_hex(&[]),
                new.len() as u64,
                &sha256_hex(&new),
            )
        };
        assert_eq!(apply(&patch).unwrap(), new);
        #[cfg(windows)]
        assert_eq!(patch[4], CODEC_LZMS);
        let mut raw = b"WBD1".to_vec();
        raw.extend_from_slice(&[CODEC_RAW, 1, 0]);
        if patch[4] == CODEC_LZMS {
            raw.extend(codec::decompress_lzms(&patch[7..], MAX_DECOMPRESSED_BYTES).unwrap());
        } else {
            raw.extend_from_slice(&patch[7..]);
        }
        assert_eq!(apply(&raw).unwrap(), new);
        raw[5] = 2;
        assert!(apply(&raw).is_err());
        raw[5] = 1;
        raw[9..12].copy_from_slice(b"../");
        assert!(apply(&raw).is_err());
        raw[9..12].copy_from_slice(b"mus");
        *raw.last_mut().unwrap() ^= 1;
        assert!(apply(&raw).is_err());
        raw.push(0);
        assert!(apply(&raw).is_err());
    }

    #[test]
    fn decode_ops_rejects_out_of_bounds_copy() {
        let mut bad = vec![OP_COPY];
        bad.extend_from_slice(&100u32.to_le_bytes());
        bad.extend_from_slice(&50u32.to_le_bytes());
        assert!(decode_ops(b"tiny", &bad, 50).is_err());
    }
}
