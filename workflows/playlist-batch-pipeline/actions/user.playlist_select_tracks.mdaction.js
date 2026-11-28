/**
 * @musicdesk-action
 * @id user.playlist_select_tracks
 * @name 歌单曲目筛选与勾选
 * @version 1.0.0
 * @group 歌单采集
 * @description 支持默认全选后按序号范围、关键词或外置 [x] 勾选清单筛选歌单部分曲目，并可选导出可编辑的勾选清单。
 * @inputs [{"id":"tracks","label":"上游曲目列表","kind":"json","required":true,"default_value":null,"placeholder":"连接「歌单链接智能解析」输出的 tracks","choices":[]},{"id":"select_all","label":"默认全选全部曲目","kind":"boolean","required":false,"default_value":"true","placeholder":"开启后默认选中全部曲目，再按排除条件剔除","choices":[]},{"id":"include_indices","label":"仅保留序号（可选）","kind":"text","required":false,"default_value":"","placeholder":"如 1-10, 15, 20-25；留空表示按默认全选","choices":[]},{"id":"exclude_indices","label":"排除序号（可选）","kind":"text","required":false,"default_value":"","placeholder":"如 3, 7-9；适合默认全选后剔除几首","choices":[]},{"id":"include_keywords","label":"仅保留关键词（可选）","kind":"text","required":false,"default_value":"","placeholder":"多个关键词用逗号分隔，匹配歌名/歌手/专辑","choices":[]},{"id":"exclude_keywords","label":"排除关键词（可选）","kind":"text","required":false,"default_value":"","placeholder":"如 伴奏, Instrumental, Live, DJ版","choices":[]},{"id":"checklist_file","label":"读取勾选清单文件（可选）","kind":"file","required":false,"default_value":"","placeholder":"可选 .txt 清单文件（仅下载 [x] 勾选行）","choices":["txt"]},{"id":"export_checklist_path","label":"导出勾选清单路径（可选）","kind":"text","required":false,"default_value":"","placeholder":"填入 .txt 绝对路径可导出带 [x]/[ ] 的勾选清单","choices":[]}]
 * @outputs [{"id":"tracks","label":"已选曲目列表","kind":"json"},{"id":"selected_count","label":"已选数量","kind":"number"},{"id":"excluded_count","label":"排除数量","kind":"number"},{"id":"summary","label":"选择摘要","kind":"text"}]
 * @output_labels {"excluded_count":"排除数量","selected_count":"已选数量","summary":"选择摘要","tracks":"已选曲目列表"}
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

  const normalized = sourceTracks.map((t, i) => ({
    index: Number(t && t.index) > 0 ? Number(t.index) : i + 1,
    title: String((t && t.title) || "").trim(),
    artist: String((t && t.artist) || "").trim(),
    album: String((t && t.album) || "").trim()
  })).filter((t) => t.title.length > 0);

  const parseIndexExpr = (expr) => {
    const set = new Set();
    const text = String(expr || "").trim();
    if (!text) return set;
    const parts = text.split(/[,，;\s]+/).filter(Boolean);
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i].trim();
      const range = part.match(/^(\d+)\s*(?:-|\.\.)\s*(\d+)$/);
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

  const checklistPath = String(input.checklist_file || "").trim();
  const exportPath = String(input.export_checklist_path || "").trim();
  const selectAll = input.select_all !== false;
  const includeIdxText = String(input.include_indices || "").trim();
  const excludeIdxText = String(input.exclude_indices || "").trim();
  const includeKws = parseKeywords(input.include_keywords);
  const excludeKws = parseKeywords(input.exclude_keywords);

  let selected = [];

  if (checklistPath) {
    if (!ctx.fs.exists(checklistPath)) {
      throw new Error("勾选清单文件不存在：" + checklistPath);
    }
    const lines = ctx.fs.readLines(checklistPath, { skipEmpty: true, limit: 5000 });
    const checkedIndices = new Set();
    const checkedKeys = new Set();

    for (let i = 0; i < lines.length; i++) {
      const line = lines[i].trim();
      if (!line || line.startsWith("#")) continue;
      const m = line.match(/^\[(x|X|√|✔|\s)\]\s*(.+)$/);
      if (!m) continue;
      const mark = m[1].trim();
      if (!mark) continue; // 未勾选 [ ]
      const rest = m[2].trim();
      const idxMatch = rest.match(/^(\d+)\s*[.、)\]]\s*(.+)$/);
      if (idxMatch) {
        checkedIndices.add(Number(idxMatch[1]));
      } else {
        checkedKeys.add(ctx.utils.normalizeText(rest, "lower"));
      }
    }

    selected = normalized.filter((t) => {
      if (checkedIndices.has(t.index)) return true;
      const key = ctx.utils.normalizeText(t.title + (t.artist ? " - " + t.artist : ""), "lower");
      return checkedKeys.has(key);
    });
  } else {
    const includeSet = parseIndexExpr(includeIdxText);
    const excludeSet = parseIndexExpr(excludeIdxText);

    if (!selectAll && includeSet.size === 0 && includeKws.length === 0) {
      throw new Error("已关闭默认全选且未指定保留序号或保留关键词，请在运行参数中启用默认全选或填入筛选条件");
    }

    selected = normalized.filter((t) => {
      if (includeSet.size > 0 && !includeSet.has(t.index)) {
        return false;
      }
      if (excludeSet.has(t.index)) {
        return false;
      }
      const haystack = ctx.utils.normalizeText(
        t.title + " " + t.artist + " " + t.album,
        "lower"
      );
      if (includeKws.length > 0 && !includeKws.some((kw) => haystack.includes(kw))) {
        return false;
      }
      if (excludeKws.length > 0 && excludeKws.some((kw) => haystack.includes(kw))) {
        return false;
      }
      return true;
    });
  }

  if (exportPath) {
    const selectedIndices = new Set(selected.map((t) => t.index));
    const header = [
      "# MusicDesk 歌单勾选清单（将 [x] 改为 [ ] 即可取消下载该曲目）",
      "# 生成时间: " + ctx.utils.now().iso8601,
      ""
    ];
    const body = normalized.map((t) => {
      const box = selectedIndices.has(t.index) ? "[x]" : "[ ]";
      const pad = String(t.index).padStart(3, "0");
      const meta = t.title + (t.artist ? " - " + t.artist : "") + (t.album ? " (" + t.album + ")" : "");
      return box + " " + pad + ". " + meta;
    });
    ctx.fs.writeText(exportPath, header.concat(body).join("\n") + "\n", true);
  }

  if (selected.length === 0) {
    throw new Error("筛选后没有剩余曲目（原歌单共 " + normalized.length + " 首），请放宽条件或检查勾选清单");
  }

  const excludedCount = normalized.length - selected.length;
  const tracks = selected.map((t) => ({
    title: t.title,
    artist: t.artist,
    album: t.album
  }));

  const preview = selected.slice(0, 10).map((t) =>
    "[x] " + t.index + ". " + t.title + (t.artist ? " - " + t.artist : "")
  );
  if (selected.length > 10) {
    preview.push("… 其余 " + (selected.length - 10) + " 首已选中");
  }

  const summary = "已选中 " + tracks.length + " / " + normalized.length + " 首曲目"
    + (excludedCount > 0 ? "（已排除 " + excludedCount + " 首）" : "（全选）");

  ctx.log("info", summary + "\n" + preview.join("\n"));

  return {
    tracks,
    selected_count: tracks.length,
    excluded_count: excludedCount,
    summary
  };
}
