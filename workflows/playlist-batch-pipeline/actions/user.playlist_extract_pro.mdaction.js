/**
 * @musicdesk-action
 * @id user.playlist_extract_pro
 * @name 歌单链接智能解析
 * @version 1.0.0
 * @group 歌单采集
 * @description 支持网易云 / QQ 音乐歌单网页链接、分享文案短链及本地 TXT / M3U 歌单，清洗并去重输出带序号的曲目列表。
 * @inputs [{"id":"url","label":"歌单链接或本地路径","kind":"text","required":true,"default_value":null,"placeholder":"粘贴网易云/QQ歌单链接、App 分享文案，或本地 .txt / .m3u 路径","choices":[]},{"id":"limit","label":"最多提取曲目数","kind":"number","required":false,"default_value":"100","placeholder":"1–500","choices":[],"validation":{"min":1,"max":500,"integer_only":true}},{"id":"dedupe","label":"自动去除重复曲目","kind":"boolean","required":false,"default_value":"true","placeholder":null,"choices":[]}]
 * @outputs [{"id":"tracks","label":"提取的曲目列表","kind":"json"},{"id":"total","label":"曲目总数","kind":"number"},{"id":"playlist_title","label":"歌单名称","kind":"text"},{"id":"summary","label":"解析摘要","kind":"text"}]
 * @output_labels {"playlist_title":"歌单名称","summary":"解析摘要","total":"曲目总数","tracks":"提取的曲目列表"}
 * @capabilities ["parse_playlist","http","fs_read","path"]
 */
async function run(ctx, item, input) {
  const rawInput = String(input.url || "").trim();
  if (!rawInput) {
    throw new Error("请输入歌单网页链接、分享文案或本地歌单文件路径");
  }

  const limit = Math.min(500, Math.max(1, Math.floor(Number(input.limit || 100))));
  const shouldDedupe = input.dedupe !== false;

  // 从 App 分享文案中提取首条 HTTP(S) 链接；若不是链接则按本地路径处理
  let target = rawInput;
  const urlMatch = rawInput.match(/https?:\/\/[^\s"'<>]+/i);
  if (urlMatch) {
    target = urlMatch[0].replace(/[)\]）】。，,.;；!！?？]+$/g, "");
  }

  let resolvedTarget = target;
  let playlistTitle = "";

  const isHttp = /^https?:\/\//i.test(target);
  if (isHttp) {
    // 兼容网易云 #/playlist?id=... 锚点写法
    resolvedTarget = target.replace(/music\.163\.com\/#\/+/i, "music.163.com/");

    const neteaseIdMatch = resolvedTarget.match(/163\.com\/(?:.*\/)?playlist\?(?:[^#]*&)?id=(\d+)/i)
      || resolvedTarget.match(/163\.com\/playlist\/(\d+)/i);
    const qqIdMatch = resolvedTarget.match(/y\.qq\.com\/n\/ryqq\/playlist\/(\d+)/i)
      || resolvedTarget.match(/y\.qq\.com\/.*(?:id|disstid)=(\d+)/i);

    if (neteaseIdMatch) {
      playlistTitle = "网易云歌单 #" + neteaseIdMatch[1];
    } else if (qqIdMatch) {
      playlistTitle = "QQ音乐歌单 #" + qqIdMatch[1];
    } else {
      // 处理 163cn.tv / c6.y.qq.com 等短链或重定向分享页
      ctx.reportProgress("正在追踪歌单短链重定向…");
      try {
        const html = ctx.http.getText(resolvedTarget);
        const titleMatch = html.match(/<title[^>]*>([\s\S]*?)<\/title>/i);
        if (titleMatch && titleMatch[1]) {
          playlistTitle = ctx.utils.normalizeText(
            titleMatch[1].replace(/\s*[-–—|_]\s*(网易云音乐|QQ音乐).*$/i, ""),
            "trim_collapse"
          );
        }
        const redirectedNetease = html.match(/(?:music\.163\.com\/(?:#\/)?playlist\?(?:[^"'\s<>]*&)?id=|playlistId["']?\s*[:=]\s*["']?)(\d{5,})/i);
        const redirectedQq = html.match(/(?:y\.qq\.com\/n\/ryqq\/playlist\/|disstid["']?\s*[:=]\s*["']?)(\d{5,})/i);
        if (redirectedNetease) {
          resolvedTarget = "https://music.163.com/playlist?id=" + redirectedNetease[1];
          if (!playlistTitle) playlistTitle = "网易云歌单 #" + redirectedNetease[1];
        } else if (redirectedQq) {
          resolvedTarget = "https://y.qq.com/n/ryqq/playlist/" + redirectedQq[1];
          if (!playlistTitle) playlistTitle = "QQ音乐歌单 #" + redirectedQq[1];
        }
      } catch (err) {
        ctx.log("warn", "短链追踪失败，尝试直接解析原始链接：" + String(err && err.message ? err.message : err));
      }
    }
  } else {
    if (!ctx.fs.exists(resolvedTarget)) {
      throw new Error("未找到本地歌单文件：" + resolvedTarget);
    }
    playlistTitle = ctx.path.stem(resolvedTarget) || "本地歌单";
  }

  ctx.reportProgress("正在提取歌单曲目（上限 " + limit + " 首）…");
  const rawTracks = ctx.playlist.parse(resolvedTarget, limit);
  if (!Array.isArray(rawTracks) || rawTracks.length === 0) {
    throw new Error("未能从该链接或文件中提取到任何曲目，请确认歌单为公开状态或链接有效");
  }

  const normalized = [];
  for (let i = 0; i < rawTracks.length; i++) {
    const t = rawTracks[i] || {};
    const title = ctx.utils.normalizeText(String(t.title || ""), "trim_collapse");
    const artist = ctx.utils.normalizeText(String(t.artist || ""), "trim_collapse");
    const album = ctx.utils.normalizeText(String(t.album || ""), "trim_collapse");
    if (!title) continue;
    normalized.push({ title, artist, album });
  }

  const finalList = shouldDedupe
    ? ctx.utils.uniqueBy(normalized, (t) => (t.title + "::" + t.artist).toLowerCase())
    : normalized;

  if (finalList.length === 0) {
    throw new Error("歌单解析结果为空");
  }

  const tracks = finalList.map((t, idx) => ({
    index: idx + 1,
    title: t.title,
    artist: t.artist,
    album: t.album
  }));

  if (!playlistTitle) {
    playlistTitle = "在线歌单";
  }

  const previewLines = tracks.slice(0, 8).map((t) =>
    t.index + ". " + t.title + (t.artist ? " - " + t.artist : "")
  );
  if (tracks.length > 8) {
    previewLines.push("… 其余 " + (tracks.length - 8) + " 首");
  }

  const summary = "「" + playlistTitle + "」共提取 " + tracks.length + " 首曲目"
    + (normalized.length > tracks.length ? "（已去重 " + (normalized.length - tracks.length) + " 首）" : "");

  ctx.log("info", summary + "\n" + previewLines.join("\n"));

  return {
    tracks,
    total: tracks.length,
    playlist_title: playlistTitle,
    summary
  };
}
