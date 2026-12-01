/**
 * @musicdesk-action
 * @id user.playlist_extract_pro
 * @name 歌单链接智能解析
 * @version 1.2.0
 * @target playlist
 * @category global_action
 * @group 歌单采集
 * @description 支持网易云 / QQ 音乐歌单网页链接、分享文案短链及本地 TXT / M3U 歌单，清洗并去重输出带序号的曲目列表（保留平台 ID、时长与歌单名）。
 * @inputs [
 *   {
 *     "id": "url",
 *     "label": "歌单链接或本地路径",
 *     "kind": "text",
 *     "required": true,
 *     "default_value": null,
 *     "placeholder": "粘贴网易云/QQ歌单链接、App 分享文案，或本地 .txt / .m3u 路径",
 *     "choices": []
 *   },
 *   {
 *     "id": "limit",
 *     "label": "最多提取曲目数",
 *     "kind": "number",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "100",
 *     "placeholder": "1–500",
 *     "choices": [],
 *     "validation": {
 *       "min": 1,
 *       "max": 500,
 *       "integer_only": true
 *     }
 *   },
 *   {
 *     "id": "dedupe",
 *     "label": "自动去除重复曲目",
 *     "kind": "boolean",
 *     "required": false,
 *     "advanced": true,
 *     "default_value": "true",
 *     "placeholder": null,
 *     "choices": []
 *   }
 * ]
 * @outputs [
 *   {
 *     "id": "tracks",
 *     "kind": "json"
 *   },
 *   {
 *     "id": "total",
 *     "kind": "number"
 *   },
 *   {
 *     "id": "playlist_title",
 *     "kind": "text"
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
 *   "message": "预览提示",
 *   "playlist_title": "歌单名称",
 *   "summary": "解析摘要",
 *   "total": "曲目总数",
 *   "tracks": "提取的曲目列表"
 * }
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

  const shareTitleMatch = rawInput.match(/《([^》]{1,120})》/);
  const shareHintTitle = shareTitleMatch ? ctx.utils.normalizeText(shareTitleMatch[1], "trim_collapse") : "";

  let resolvedTarget = target;
  let playlistTitle = "";

  const isHttp = /^https?:\/\//i.test(target);
  if (isHttp) {
    resolvedTarget = target.replace(/music\.163\.com\/#\/+/i, "music.163.com/");

    const neteaseIdMatch = resolvedTarget.match(/163\.com\/(?:.*\/)?playlist\?(?:[^#]*&)?id=(\d+)/i)
      || resolvedTarget.match(/163\.com\/playlist\/(\d+)/i);
    const qqIdMatch = resolvedTarget.match(/y\.qq\.com\/n\/ryqq(?:_v2)?\/playlist\/(\d+)/i)
      || resolvedTarget.match(/y\.qq\.com\/.*?(?:[?&#](?:id|disstid)=)(\d+)/i);

    if (neteaseIdMatch) {
      playlistTitle = shareHintTitle || ("网易云歌单 #" + neteaseIdMatch[1]);
    } else if (qqIdMatch) {
      resolvedTarget = "https://y.qq.com/n/ryqq/playlist/" + qqIdMatch[1];
      playlistTitle = shareHintTitle || ("QQ音乐歌单 #" + qqIdMatch[1]);
    } else {
      ctx.reportProgress("正在追踪歌单短链重定向…");
      const browserHeaders = {
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
        "Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        "Accept-Language": "zh-CN,zh;q=0.9"
      };
      try {
        let html = "";
        let finalUrl = "";
        if (ctx.http && typeof ctx.http.request === "function") {
          const resp = ctx.http.request("GET", resolvedTarget, { headers: browserHeaders, timeoutSeconds: 15 });
          if (resp) {
            if (typeof resp.url === "string") finalUrl = resp.url;
            if (resp.ok && typeof resp.text === "string") html = resp.text;
          }
        }
        if (!html && !finalUrl) {
          html = ctx.http.getText(resolvedTarget, browserHeaders);
        }

        const probeText = (finalUrl ? finalUrl + "\n" : "") + html;
        const initialTitleMatch = html.match(/"detail"\s*:\s*\{[^}]*?"id"\s*:\s*\d+[^}]*?"title"\s*:\s*"([^"\\]*(?:\\.[^"\\]*)*)"/i)
          || html.match(/"@type"\s*:\s*"MusicPlaylist"[^}]*?"name"\s*:\s*"([^"\\]*(?:\\.[^"\\]*)*)"/i);
        if (initialTitleMatch && initialTitleMatch[1]) {
          try {
            playlistTitle = ctx.utils.normalizeText(JSON.parse("\"" + initialTitleMatch[1] + "\""), "trim_collapse");
          } catch (_) {
            playlistTitle = ctx.utils.normalizeText(initialTitleMatch[1], "trim_collapse");
          }
        }

        if (!playlistTitle) {
          const titleMatch = html.match(/<title[^>]*>([\s\S]*?)<\/title>/i);
          if (titleMatch && titleMatch[1]) {
            const rawTitle = ctx.utils.normalizeText(
              titleMatch[1].replace(/\s*[-–—|_]\s*(网易云音乐|QQ音乐).*$/i, ""),
              "trim_collapse"
            );
            if (rawTitle && !/^QQ音乐[-—\s]*千万正版/i.test(rawTitle)) {
              playlistTitle = rawTitle;
            }
          }
        }

        const redirectedNetease = probeText.match(/(?:music\.163\.com\/(?:#\/|m\/)?playlist\?(?:[^"'\s<>]*&)?id=|playlistId["']?\s*[:=]\s*["']?)(\d{5,})/i);
        const redirectedQq = probeText.match(/y\.qq\.com\/n\/ryqq(?:_v2)?\/playlist\/(\d{5,})/i)
          || probeText.match(/i\d*\.y\.qq\.com\/[^\s"'<>]*?[?&](?:id|disstid)=(\d{5,})/i)
          || probeText.match(/"detail"\s*:\s*\{\s*"id"\s*:\s*(\d{5,})/i)
          || probeText.match(/(?:disstid)["']?\s*[:=]\s*["']?(\d{5,})/i);

        if (redirectedNetease) {
          resolvedTarget = "https://music.163.com/playlist?id=" + redirectedNetease[1];
          if (!playlistTitle) playlistTitle = shareHintTitle || ("网易云歌单 #" + redirectedNetease[1]);
        } else if (redirectedQq) {
          resolvedTarget = "https://y.qq.com/n/ryqq/playlist/" + redirectedQq[1];
          if (!playlistTitle) playlistTitle = shareHintTitle || ("QQ音乐歌单 #" + redirectedQq[1]);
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

  if (!playlistTitle && shareHintTitle) {
    playlistTitle = shareHintTitle;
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
    const extra = {};
    if (t.id !== undefined && t.id !== null && t.id !== "") extra.id = String(t.id);
    if (t.platform) extra.platform = String(t.platform);
    const duration = Number(t.duration_seconds || t.durationSeconds);
    if (duration > 0) extra.duration_seconds = Math.round(duration);
    normalized.push(Object.assign({ title, artist, album }, extra));
  }

  const finalList = shouldDedupe
    ? ctx.utils.uniqueBy(normalized, (t) => (t.title + "::" + t.artist).toLowerCase())
    : normalized;

  if (finalList.length === 0) {
    throw new Error("歌单解析结果为空");
  }

  if (!playlistTitle) {
    playlistTitle = "在线歌单";
  }

  const tracks = finalList.map((t, idx) => Object.assign({}, t, {
    position: idx + 1,
    playlist_title: playlistTitle
  }));

  const previewLines = tracks.slice(0, 8).map((t) =>
    t.position + ". " + t.title + (t.artist ? " - " + t.artist : "")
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
    summary,
    message: summary
  };
}
