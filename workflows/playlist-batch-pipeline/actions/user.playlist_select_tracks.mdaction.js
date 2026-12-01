/**
 * @musicdesk-action
 * @id user.playlist_select_tracks
 * @name 歌单曲目预筛选
 * @version 1.2.0
 * @target playlist
 * @category filter
 * @group 歌单采集
 * @description 按可选条件（关键词、序号、勾选清单）对歌单做预筛选，输出候选曲目；运行预览的「筛选歌曲」二级页会把候选曲目逐首列出并默认全选，供手动勾选。
 * @inputs [
 *   {
 *     "id": "tracks",
 *     "label": "上游曲目列表",
 *     "kind": "json",
 *     "required": true,
 *     "default_value": null,
 *     "placeholder": "连接「歌单链接智能解析」输出的 tracks",
 *     "choices": []
 *   },
 *   {
 *     "id": "include_keywords",
 *     "label": "仅保留关键词（可选）",
 *     "kind": "text",
 *     "required": false,
 *     "default_value": "",
 *     "placeholder": "多个关键词用逗号分隔，匹配歌名/歌手/专辑；留空不过滤",
 *     "choices": []
 *   },
 *   {
 *     "id": "exclude_keywords",
 *     "label": "排除关键词（可选）",
 *     "kind": "text",
 *     "required": false,
 *     "default_value": "",
 *     "placeholder": "如 伴奏, Instrumental, Live, DJ版；留空不过滤",
 *     "choices": []
 *   },
 *   {
 *     "id": "include_indices",
 *     "label": "仅保留序号（可选）",
 *     "kind": "text",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "",
 *     "placeholder": "如 1-10, 15；留空表示全部",
 *     "choices": []
 *   },
 *   {
 *     "id": "exclude_indices",
 *     "label": "排除序号（可选）",
 *     "kind": "text",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "",
 *     "placeholder": "如 3, 7-9",
 *     "choices": []
 *   },
 *   {
 *     "id": "checklist_file",
 *     "label": "读取勾选清单文件（可选）",
 *     "kind": "file",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "",
 *     "placeholder": "可选 .txt 清单文件（仅保留 [x] 勾选行）",
 *     "choices": [
 *       "txt"
 *     ]
 *   },
 *   {
 *     "id": "export_checklist_path",
 *     "label": "导出候选清单路径（可选）",
 *     "kind": "text",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "",
 *     "placeholder": "填入 .txt 绝对路径可导出带 [x]/[ ] 的候选清单",
 *     "choices": []
 *   }
 * ]
 * @outputs [
 *   {
 *     "id": "tracks",
 *     "kind": "json"
 *   },
 *   {
 *     "id": "selected_count",
 *     "kind": "number"
 *   },
 *   {
 *     "id": "excluded_count",
 *     "kind": "number"
 *   },
 *   {
 *     "id": "summary",
 *     "kind": "text"
 *   },
 *   {
 *     "id": "message",
 *     "kind": "text"
 *   }
 * ]
 * @output_labels {
 *   "excluded_count": "预筛除数量",
 *   "message": "预览提示",
 *   "selected_count": "候选数量",
 *   "summary": "筛选摘要",
 *   "tracks": "候选曲目列表"
 * }
 * @capabilities ["fs_read","fs_write","path"]
 */
async function run(ctx, item, input) {
  const sourceTracks = Array.isArray(input.tracks)
    ? input.tracks
    : (item && item.upstream && item.upstream.extract && Array.isArray(item.upstream.extract.tracks)
      ? item.upstream.extract.tracks
      : []);

  if (!Array.isArray(sourceTracks) || sourceTracks.length === 0) {
    throw new Error("上游未提供任何歌单曲目");
  }

  const normalized = sourceTracks.map((t, i) => {
    const src = t && typeof t === "object" ? t : {};
    const position = Number(src.position || src.index) > 0 ? Number(src.position || src.index) : i + 1;
    return {
      position,
      title: String(src.title || "").trim(),
      artist: String(src.artist || "").trim(),
      album: String(src.album || "").trim(),
      id: src.id === undefined || src.id === null || src.id === "" ? null : String(src.id),
      platform: src.platform ? String(src.platform) : null,
      duration_seconds: Number(src.duration_seconds || src.durationSeconds) > 0
        ? Math.round(Number(src.duration_seconds || src.durationSeconds))
        : null,
      playlist_title: src.playlist_title ? String(src.playlist_title) : null
    };
  }).filter((t) => t.title.length > 0);

  const parseIndexExpr = (expr) => {
    const set = new Set();
    const text = String(expr || "").trim();
    if (!text) return set;
    const parts = text.split(/[,，;；\s]+/).filter(Boolean);
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i].trim();
      const range = part.match(/^(\d+)\s*(?:-|~|\.\.)\s*(\d+)$/);
      if (range) {
        let lo = Number(range[1]);
        let hi = Number(range[2]);
        if (lo > hi) {
          const tmp = lo;
          lo = hi;
          hi = tmp;
        }
        for (let n = lo; n <= Math.min(hi, normalized.length + 1000); n++) {
          set.add(n);
        }
      } else if (/^\d+$/.test(part)) {
        set.add(Number(part));
      } else {
        throw new Error("序号表达式格式无效：" + part + "（示例：1-10, 15, 20-25）");
      }
    }
    return set;
  };

  const parseKeywords = (raw) =>
    String(raw || "")
      .split(/[,，|;；\n]+/)
      .map((s) => ctx.utils.normalizeText(s, "lower").trim())
      .filter(Boolean);

  const includeKws = parseKeywords(input.include_keywords);
  const excludeKws = parseKeywords(input.exclude_keywords);
  const includeSet = parseIndexExpr(input.include_indices);
  const excludeSet = parseIndexExpr(input.exclude_indices);
  const checklistPath = String(input.checklist_file || "").trim();
  const exportPath = String(input.export_checklist_path || "").trim();

  let checkedIndices = null;
  let checkedKeys = null;
  if (checklistPath) {
    if (!ctx.fs.exists(checklistPath)) {
      throw new Error("勾选清单文件不存在：" + checklistPath);
    }
    checkedIndices = new Set();
    checkedKeys = new Set();
    const lines = ctx.fs.readLines(checklistPath, { skipEmpty: true, limit: 5000 });
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i].trim();
      if (!line || line.startsWith("#")) continue;
      const m = line.match(/^\[(x|X|√|✔|\s)\]\s*(.+)$/);
      if (!m || !m[1].trim()) continue;
      const rest = m[2].trim();
      const idxMatch = rest.match(/^(\d+)\s*[.、)\]]\s*(.+)$/);
      if (idxMatch) {
        checkedIndices.add(Number(idxMatch[1]));
      } else {
        checkedKeys.add(ctx.utils.normalizeText(rest, "lower"));
      }
    }
  }

  const selected = normalized.filter((t) => {
    if (checkedIndices) {
      const key = ctx.utils.normalizeText(t.title + (t.artist ? " - " + t.artist : ""), "lower");
      if (!checkedIndices.has(t.position) && !checkedKeys.has(key)) return false;
    }
    if (includeSet.size > 0 && !includeSet.has(t.position)) return false;
    if (excludeSet.has(t.position)) return false;
    if (includeKws.length > 0 || excludeKws.length > 0) {
      const haystack = ctx.utils.normalizeText(t.title + " " + t.artist + " " + t.album, "lower");
      if (includeKws.length > 0 && !includeKws.some((kw) => haystack.includes(kw))) return false;
      if (excludeKws.length > 0 && excludeKws.some((kw) => haystack.includes(kw))) return false;
    }
    return true;
  });

  if (exportPath) {
    const selectedPositions = new Set(selected.map((t) => t.position));
    const header = [
      "# MusicDesk 歌单候选清单（[x] 为预筛选保留项，可改为 [ ] 后作为勾选清单再次导入）",
      "# 生成时间: " + ctx.utils.now().iso8601,
      ""
    ];
    const body = normalized.map((t) => {
      const box = selectedPositions.has(t.position) ? "[x]" : "[ ]";
      const pad = String(t.position).padStart(3, "0");
      const meta = t.title + (t.artist ? " - " + t.artist : "") + (t.album ? " (" + t.album + ")" : "");
      return box + " " + pad + ". " + meta;
    });
    ctx.fs.writeText(exportPath, header.concat(body).join("\n") + "\n", true);
  }

  if (selected.length === 0) {
    throw new Error("预筛选后没有剩余曲目（原歌单共 " + normalized.length + " 首），请清空或放宽筛选条件");
  }

  const excludedCount = normalized.length - selected.length;
  const tracks = selected.map((t) => {
    const out = { title: t.title, artist: t.artist, album: t.album, position: t.position };
    if (t.id) out.id = t.id;
    if (t.platform) out.platform = t.platform;
    if (t.duration_seconds) out.duration_seconds = t.duration_seconds;
    if (t.playlist_title) out.playlist_title = t.playlist_title;
    return out;
  });

  const filterUsed = Boolean(checklistPath) || includeSet.size > 0 || excludeSet.size > 0
    || includeKws.length > 0 || excludeKws.length > 0;
  const summary = filterUsed
    ? "预筛选保留 " + tracks.length + " / " + normalized.length + " 首（筛除 " + excludedCount + " 首）"
    : "未设置预筛选条件，候选 " + tracks.length + " 首";
  const message = summary + "，可在运行预览的「筛选歌曲」中逐首勾选要下载的曲目（默认全选）";

  ctx.log("info", message);

  return {
    tracks,
    selected_count: tracks.length,
    excluded_count: excludedCount,
    summary,
    message
  };
}
