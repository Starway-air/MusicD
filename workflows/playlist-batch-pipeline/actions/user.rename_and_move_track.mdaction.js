/**
 * @musicdesk-action
 * @id user.rename_and_move_track
 * @name 自定义命名与归档移动
 * @version 1.2.0
 * @target audio_file
 * @category object_action
 * @group 整理归档
 * @description 读取匹配后的最新音频标签与音质，按自定义命名模板重命名并移动到目标文件夹，可选按歌手/专辑建目录及同步移动同名 .lrc/.ttml 外挂歌词。
 * @inputs [
 *   {
 *     "id": "target_dir",
 *     "label": "目标保存文件夹",
 *     "kind": "folder",
 *     "required": true,
 *     "default_value": null,
 *     "placeholder": "选择最终整理保存的文件夹",
 *     "choices": []
 *   },
 *   {
 *     "id": "filename_template",
 *     "label": "自定义文件名模板",
 *     "kind": "text",
 *     "required": false,
 *     "default_value": "{artist} - {title}",
 *     "placeholder": "可用 {title} {artist} {album} {year} {track_pad} {quality} {ext}",
 *     "choices": []
 *   },
 *   {
 *     "id": "folder_layout",
 *     "label": "目标目录结构",
 *     "kind": "choice",
 *     "required": false,
 *     "default_value": "flat",
 *     "placeholder": null,
 *     "choices": [
 *       "flat",
 *       "by_artist",
 *       "by_artist_album"
 *     ]
 *   },
 *   {
 *     "id": "move_sidecar_lyrics",
 *     "label": "同步移动同名外挂歌词",
 *     "kind": "boolean",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "true",
 *     "placeholder": "移动音频时一并重命名并移动同目录 .lrc / .ttml",
 *     "choices": []
 *   },
 *   {
 *     "id": "conflict_policy",
 *     "label": "重名冲突处理",
 *     "kind": "choice",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "auto_suffix",
 *     "placeholder": null,
 *     "choices": [
 *       "auto_suffix",
 *       "skip",
 *       "overwrite"
 *     ]
 *   }
 * ]
 * @outputs [
 *   {
 *     "id": "destination",
 *     "kind": "file"
 *   },
 *   {
 *     "id": "sidecar_destination",
 *     "kind": "text"
 *   },
 *   {
 *     "id": "moved",
 *     "kind": "boolean"
 *   }
 * ]
 * @output_labels {
 *   "destination": "最终音频路径",
 *   "moved": "是否执行移动",
 *   "sidecar_destination": "同步歌词路径"
 * }
 * @capabilities ["tags_read","fs_read","fs_write","move","path"]
 */
async function run(ctx, item, input) {
  if (!item || !item.path) {
    return { destination: "", sidecar_destination: "", moved: false };
  }

  const targetRoot = String(input.target_dir || "").trim();
  if (!targetRoot) {
    throw new Error("请指定目标保存文件夹");
  }
  if (/(^|[\\/])\.\.([\\/]|$)/.test(targetRoot)) {
    throw new Error("目标路径不能包含上级跳转 ..：" + targetRoot);
  }

  const sanitizeSegment = (raw, fallback) => {
    let cleaned = String(raw || "")
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, "_")
      .replace(/\s+/g, " ")
      .trim()
      .replace(/[. ]+$/g, "");
    if (!cleaned) cleaned = fallback || "";
    if (!cleaned) return "";
    const head = cleaned.split(".")[0].trim().toUpperCase();
    if (/^(CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|COM[1-9]|LPT[1-9])$/.test(head)) {
      cleaned = "_" + cleaned;
    }
    return cleaned;
  };

  const normPath = (p) => String(p || "").replace(/\\/g, "/").replace(/\/+$/g, "");
  const normKey = (p) => normPath(p).toLowerCase();

  const fileExists = ctx.fs.exists(item.path);
  const tags = fileExists ? (ctx.library.readTags(item.path) || {}) : {};
  let audioInfo = null;
  if (fileExists) {
    try {
      audioInfo = ctx.library.readAudioInfo(item.path);
    } catch (_) {
      audioInfo = null;
    }
  }

  const ext = String((audioInfo && audioInfo.extension) || item.extension || ctx.path.extname(item.path) || "mp3")
    .trim()
    .replace(/^\./, "")
    .toLowerCase();

  const srcStem = ctx.path.stem(item.path) || item.stem || "audio";
  const srcDir = ctx.path.dirname(item.path);

  const title = String(tags.title || item.title || srcStem).trim();
  const artist = String(tags.artist || item.artist || "未知歌手").trim();
  const album = String(tags.album || item.album || "").trim();
  const albumArtist = String(tags.album_artist || artist || "未知歌手").trim();
  const year = String(tags.year || "").trim();
  const genre = String(tags.genre || "").trim();
  const rawTrack = String(tags.track_number || "").trim();
  const trackNumMatch = rawTrack.match(/\d+/);
  const track = trackNumMatch ? String(Number(trackNumMatch[0])) : "";
  const trackPad = track ? track.padStart(2, "0") : "";
  const disc = tags.extra && tags.extra.disc_number ? String(tags.extra.disc_number).trim() : "";

  let quality = ext.toUpperCase();
  if (audioInfo) {
    if (audioInfo.lossless) {
      quality = (Number(audioInfo.sampleRateHz || 0) >= 96000 || Number(audioInfo.bitDepth || 0) >= 24)
        ? "Hi-Res"
        : "Lossless";
    } else if (Number(audioInfo.audioBitrateKbps || 0) >= 300) {
      quality = "320k";
    } else if (Number(audioInfo.audioBitrateKbps || 0) >= 180) {
      quality = "192k";
    } else if (Number(audioInfo.audioBitrateKbps || 0) > 0) {
      quality = String(audioInfo.audioBitrateKbps) + "k";
    }
  }

  const vars = {
    title,
    artist,
    album,
    album_artist: albumArtist,
    year,
    genre,
    track,
    track_pad: trackPad,
    disc,
    ext,
    format: ext,
    quality,
    stem: srcStem
  };

  let tpl = String(input.filename_template || "{artist} - {title}").trim();
  if (!tpl) tpl = "{artist} - {title}";

  let rendered = tpl.replace(/\{([a-zA-Z0-9_]+)\}/g, (_, key) => {
    const val = Object.prototype.hasOwnProperty.call(vars, key) ? vars[key] : "";
    return sanitizeSegment(val, "");
  });

  rendered = rendered
    .replace(/\[\s*\]/g, "")
    .replace(/\(\s*\)/g, "")
    .replace(/【\s*】/g, "")
    .replace(/\s{2,}/g, " ")
    .replace(/^[\s.\-_—]+|[\s.\-_—]+$/g, "")
    .trim();

  const extSuffix = "." + ext;
  let finalStem = rendered;
  if (finalStem.toLowerCase().endsWith(extSuffix)) {
    finalStem = finalStem.slice(0, -extSuffix.length);
  }
  finalStem = sanitizeSegment(finalStem, sanitizeSegment(srcStem, "track"));

  const layout = String(input.folder_layout || "flat").trim();
  let dstDir = normPath(targetRoot);
  if (layout === "by_artist") {
    dstDir = ctx.path.join(dstDir, sanitizeSegment(artist, "未知歌手"));
  } else if (layout === "by_artist_album") {
    dstDir = ctx.path.join(
      dstDir,
      sanitizeSegment(artist, "未知歌手"),
      sanitizeSegment(album || "未知专辑", "未知专辑")
    );
  }

  const moveSidecar = input.move_sidecar_lyrics !== false;
  const conflictPolicy = String(input.conflict_policy || "auto_suffix").trim();
  let chosenStem = finalStem;
  let dst = ctx.path.join(dstDir, chosenStem + extSuffix);

  if (normKey(item.path) === normKey(dst)) {
    ctx.log("info", "已在目标位置，跳过移动：" + dst);
    return { destination: dst, sidecar_destination: "", moved: false };
  }

  let overwrite = false;
  if (ctx.fs.exists(dst)) {
    if (conflictPolicy === "skip") {
      ctx.log("warn", "目标已存在，按策略跳过：" + dst);
      return { destination: dst, sidecar_destination: "", moved: false };
    }
    if (conflictPolicy === "overwrite") {
      overwrite = true;
    } else {
      let suffix = 2;
      while (suffix < 1000) {
        const candidateStem = finalStem + " (" + suffix + ")";
        const candidatePath = ctx.path.join(dstDir, candidateStem + extSuffix);
        if (!ctx.fs.exists(candidatePath)) {
          chosenStem = candidateStem;
          dst = candidatePath;
          break;
        }
        suffix++;
      }
      if (ctx.fs.exists(dst)) {
        throw new Error("目标目录同名文件过多，无法分配新文件名：" + dst);
      }
    }
  }

  let sidecarDst = "";
  const sidecarCandidates = ["lrc", "ttml"];
  const foundSidecars = [];
  if (moveSidecar && srcDir) {
    for (let i = 0; i < sidecarCandidates.length; i++) {
      const candidateExt = sidecarCandidates[i];
      const candidatePath = ctx.path.join(srcDir, srcStem + "." + candidateExt);
      if (ctx.fs.exists(candidatePath)) {
        const targetPath = ctx.path.join(dstDir, chosenStem + "." + candidateExt);
        foundSidecars.push({ src: candidatePath, dst: targetPath, ext: candidateExt });
      }
    }
    if (foundSidecars.length > 0) {
      sidecarDst = foundSidecars[0].dst;
    }
  }

  if (ctx.dryRun) {
    if (fileExists) {
      ctx.fs.ensureDir(dstDir);
      ctx.fs.moveFile(item.path, dst, overwrite);
      for (let i = 0; i < foundSidecars.length; i++) {
        const sc = foundSidecars[i];
        if (normKey(sc.src) !== normKey(sc.dst) && (overwrite || !ctx.fs.exists(sc.dst))) {
          ctx.fs.moveFile(sc.src, sc.dst, overwrite);
        }
      }
    }
    const sidecarSummary = foundSidecars.length > 0
      ? "（含歌词 " + foundSidecars.map((s) => s.ext).join("/") + "）"
      : "";
    ctx.log("info", "[预览] " + (item.file_name || srcStem + extSuffix) + " -> " + dst + sidecarSummary);
    return {
      destination: dst,
      sidecar_destination: sidecarDst,
      moved: true
    };
  }

  ctx.fs.ensureDir(dstDir);
  ctx.fs.moveFile(item.path, dst, overwrite);

  const movedSidecars = [];
  for (let i = 0; i < foundSidecars.length; i++) {
    const sc = foundSidecars[i];
    if (normKey(sc.src) === normKey(sc.dst)) {
      movedSidecars.push(sc.dst);
      continue;
    }
    try {
      const sidecarAllowOverwrite = overwrite || !ctx.fs.exists(sc.dst);
      if (sidecarAllowOverwrite) {
        ctx.fs.moveFile(sc.src, sc.dst, overwrite);
        movedSidecars.push(sc.dst);
      } else {
        ctx.log("warn", "外挂歌词目标已存在，保留原文件：" + sc.dst);
      }
    } catch (err) {
      ctx.log("warn", "移动外挂歌词失败（音频已完成移动）：" + String(err && err.message ? err.message : err));
    }
  }
  sidecarDst = movedSidecars.length > 0 ? movedSidecars[0] : "";

  ctx.log("info", "已归档：" + dst);
  return {
    destination: dst,
    sidecar_destination: sidecarDst,
    moved: true
  };
}
