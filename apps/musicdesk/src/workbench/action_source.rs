//! Single-file `.mdaction.js` bidirectional sync, adaptive schema form layout,
//! port compatibility checking, and host API documentation.

use super::{
    ActionImplementation, ActionInput, ActionPermission, ActionTarget, CustomAction, InputKind,
    implementation_digest,
};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;

pub(crate) const HOST_API_DOCS: &str = r#"// MusicDesk 动作函数宿主 API v3（在 async function run(ctx, item, input) 中调用）
//
// [1. 运行时与日志]
// ctx.dryRun                         : boolean — true 为预览/测试模式，false 为真实执行（写操作请务必尊重）
// ctx.log(level, msg)                : 记录运行日志 ("info" | "warn" | "error")
// ctx.reportProgress(stageText)      : 记录当前阶段说明文本
//
// [2. 路径与模板助手 ctx.path] (纯本地计算)
// ctx.path.join(...parts)            : 拼接路径
// ctx.path.dirname(path)             : 上级目录
// ctx.path.basename(path)            : 文件名（含扩展名）
// ctx.path.stem(path)                : 文件名（不含扩展名）
// ctx.path.extname(path)             : 扩展名（不含点）
// ctx.path.sanitizeSegment(text)     : 清洗 Windows 非法文件名字符（<>:"/\|?*）
// ctx.path.renderTemplate(tpl, vars) : 展开 "{artist}/{title}.{ext}" 等模板变量
//
// [3. 文件与目录操作 ctx.fs]
// ctx.fs.scanAudio(dir)              -> string[] 递归扫描音频文件路径
// ctx.fs.scanFiles(dir, exts?)       -> string[] 递归扫描文件，可选扩展名过滤 [".lrc", ".ttml"]
// ctx.fs.listDir(dir, recursive?)    -> 元数据数组，最多 2000 条（fs_scan，低风险）
// ctx.fs.exists(path)                -> boolean
// ctx.fs.stat(path)                  -> { exists, isFile, isDir, sizeBytes, modifiedMs, createdMs, fileName, stem, extension, parentDir }
// ctx.fs.fileHash(path)              -> { path, algorithm, hash, sizeBytes }（SHA-256，上限 512 MiB，fs_read）
// ctx.fs.ensureDir(dir)              -> { ok, dir, dryRun }（真实执行时自动创建多级目录）
// ctx.fs.readText(path, maxBytes?)   -> string（读取 UTF-8 文本，默认上限 2 MiB）
// ctx.fs.readLines(path, opts?)      -> string[]（按行读取文本，opts: { skipEmpty?, limit? }，fs_read）
// ctx.fs.writeText(path, text, overwrite?) -> { ok, path, bytes, skipped, dryRun }（默认不覆盖已有文件）
// ctx.fs.appendText(path, content)   -> { ok, path, bytes, dryRun }（追加写入，fs_write）
// ctx.fs.readJson(path)              -> JSON，上限 2 MiB（fs_read）
// ctx.fs.writeJson(path, data, overwrite?) -> { path, bytes, dryRun }（fs_write）
// ctx.fs.readCsv(path, { delimiter?, hasHeader?, limit? }?) -> { headers, rows, totalRows, truncated }（fs_read，低风险）
//     UTF-8/BOM，上限 2 MiB；分隔符为逗号（默认）、分号或制表符；默认含表头，超出表头的列放在 _extra；行数默认 1000，上限 5000。
// ctx.fs.writeCsv(path, rows, { headers?, delimiter?, overwrite? }?) -> { ok, path, rows, bytes, dryRun }（fs_write，中风险）
//     支持数组行和对象行；对象行可推断表头。2 MiB 上限，默认禁止覆盖，预览只记录效果。
// ctx.fs.dirStats(dir, recursive?) -> { dir, fileCount, dirCount, audioCount, totalBytes, truncated, extensions }（fs_scan，低风险）
//     默认递归，最多 20000 条目录项，跳过链接。无扩展名计入空字符串键。
// ctx.fs.findDuplicates(dir, { mode?, extensions?, limitFiles? }?) -> { dir, scannedFiles, groupCount, wastedBytes, groups, truncated, skippedLargeFiles }（fs_read，低风险）
//     默认 hash，按大小分桶后做 SHA-256，跳过大于 256 MiB 的单文件，哈希总量上限 1 GiB；name_size 按小写文件名和大小分组，不验证内容。最多扫描 2000 文件。
// ctx.fs.copyFile(src, dst, overwrite?) / moveFile(src, dst, overwrite?) -> { src, dst, bytes, dryRun }（fs_write 或 copy/move）
// ctx.fs.deleteFile(path)            -> { ok, path, bytes, dryRun }（仅删普通文件，预览只模拟，fs_write）
// ctx.fs.rename(path, pattern) / move(path, dir) / copy(path, dir) -> 返回文件规划指令
//
// [4. 音频标签、属性与曲库 ctx.library]
// ctx.library.readTags(path)         -> { title, artist, album, album_artist, genre, year, track_number, lyrics, has_cover, writable, duration_seconds, size_bytes, extra }
// ctx.library.readAudioInfo(path)    -> { path, extension, fileType, lossless, sizeBytes, durationSeconds, durationMs, audioBitrateKbps, overallBitrateKbps, sampleRateHz, bitDepth, channels, tagCount }
// ctx.library.inspectQuality(path)   -> { path, extension, lossless, sampleRateHz, bitDepth, audioBitrateKbps, channels, durationSeconds, tier, hasCover, hasLyrics, missingCoreFields, writable }（tags_read，低风险）
//     tier 为 hires、lossless、high 或 standard；hasLyrics 检查内嵌歌词及同名 LRC/TTML。
// ctx.library.compareTags(path, candidate) -> { path, score, changedFields, unchangedFields, blankInFile }（tags_read，低风险）
//     candidate 是文本标签字段对象，changedFields 元素为 { field, current, next }；score 是已提供字段的平均相似度（0–1）。
// ctx.library.batchReadTags(paths)   -> { total, count, truncated, items: [{ path, ok, tags?, error? }] }（tags_read，低风险，最多 200 条）
// ctx.library.writeTags(path, fields, overwrite?) -> { ok, updatedFields, skippedFields, dryRun }
//     fields 支持 21 项文本键: title, artist, album, album_artist, genre, year, track_number, lyrics, composer, lyricist, comment, copyright, publisher, language, disc_number, disc_total, track_total, bpm, conductor, isrc, release_date
//     overwrite: "blank_only" (默认) | "overwrite_all"
// ctx.library.clearTags(path, keys)  -> { ok, clearedFields, dryRun }
// ctx.library.hasCover(path)         -> boolean
// ctx.library.exportCover(path, outPath, overwrite?) -> { ok, hasCover, path, bytes, skipped, dryRun }
// ctx.library.embedCover(path, imagePathOrUrl)       -> { ok, bytes, dryRun }
// ctx.library.removeCover(path)      -> { ok, removed, dryRun }（cover 或 tags_write）
// ctx.library.searchLibrary(query, limit?) -> 本地 SQLite 曲目摘要，最多 50 首（tags_read）
// ctx.library.listTracks(options?)   -> { total, offset, limit, tracks }（筛选 query/folder/extension/missingTags/missingCover/missingLyrics，最多 500 条，tags_read）
// ctx.library.libraryStats()         -> { total, lossless, lossy, missingTitle, missingArtist, missingAlbum, missingCover, missingLyrics, totalBytes }（tags_read）
// ctx.library.listFolders()          -> 已配置的曲库目录（fs_scan）
//
// [5. 歌词处理与匹配 ctx.lyrics]
// ctx.lyrics.search(queryOrTrack)    -> { found, text }（字符串关键词或 { title, artist, album, duration_seconds }）
// ctx.lyrics.searchCandidates(queryOrTrack, limit?) -> { count, candidates }（多源歌词候选）
// ctx.lyrics.readSidecarLrc(path)    -> { found, path, text }（读取音频同目录 .lrc/.ttml）
// ctx.lyrics.parse(text)             -> { lineCount, wordCount, isWordSynced, lines: [{ timeMs, endMs, text, translation, romanization, voice }] }
// ctx.lyrics.stats(text)             -> 歌词行数、时间行数、逐字计数、翻译及音译覆盖摘要（无能力要求，低风险）
// ctx.lyrics.stripTimestamps(text)   -> string（提取无时间戳正文，无能力要求，低风险）
// ctx.lyrics.convert(text, format)   -> string（format: "lrc" | "elrc" | "ttml" | "spl" | "plain"）
// ctx.lyrics.shiftTime(text, offsetMs) -> string（整体平移歌词时间轴）
// ctx.lyrics.splitSyllables(text)    -> string[]（英语音节拆分）
// ctx.lyrics.convertChinese(text, toTraditional?) -> string（简繁互转，默认 false 转为简体）
// ctx.lyrics.writeEmbedded(path, text)            -> { ok, bytes, dryRun }
// ctx.lyrics.writeSidecarLrc(path, text, overwrite?) -> { ok, lrcPath, bytes, skipped, dryRun }
//
// [6. 歌单、搜索、音质探测、按大小选版下载与分项自动匹配]
// ctx.playlist.parse(urlOrPath, limit?) -> [{ title, artist, album }]（支持网易云/QQ歌单、M3U 及纯文本 TXT 歌单）
// ctx.playlist.parseText(text, limit?)  -> [{ title, artist, album }]（直接解析文本歌单）
// ctx.playlist.writeM3u(path, files, overwrite?) -> { ok, path, count, dryRun }（导出 M3U8 歌单，fs_write）
// ctx.search.songs(query, limit?, options?) -> [{ provider_id, platform, source_name, id, title, artist, album, duration_seconds, cover_url, qualities }]（options: { platform? }）
// ctx.search.qualities(songOrTarget, options?) -> [{ id, label, detail, is_effect, status, status_reason, format, codec, bitrate, sample_rate, bit_depth, estimated_bytes, size_source }]（options: { probeSizes?: boolean }）
// ctx.search.tags(query, capability?, limit?) -> { count, candidates }（capability: "searchSongs" | "getLyrics" | "searchCovers"）
// ctx.search.covers(query, limit?)      -> { count, candidates }（封面候选）
// ctx.download.song(queryOrTrack, dir, qualityOrOptions?, skipExisting?) -> 结构化 DownloadOutcome
//     qualityOrOptions 可为音质字符串（支持平台原生档位与通用别名）或选项对象：
//     { quality?, platform?, skipExisting?, allowDowngrade?, targetSizeMb?, sizeToleranceMb?, skipIfOutOfRange?, maxProbeDownloads?, allowEffects? }
//     返回 { ok, status, error_code, error, path, platform, song_id, title, artist, album, requested_quality, actual_quality, downgraded, format, actual_bytes, estimated_bytes, size_source, reused, skipped, simulated, dryRun, candidates_checked }
// ctx.download.tracks(tracks, dir, qualityOrOptions?, skipExisting?) -> string[]（多线程并发下载，支持 options.concurrency 1-8，返回成功/复用路径数组）
// ctx.download.tracksDetailed(tracks, dir, qualityOrOptions?, skipExisting?) -> { ok, succeeded, reused, skipped, failed, files, items }（并发下载 + 逐曲结构化报告）
// ctx.match.auto(path, { scope?, overwrite?, embed_lyrics?, save_lrc? }) -> 分项报告
//     { ok, path, effective_scope, overwrite, embed_lyrics, save_lrc, matched_source, matched_score, tags: { status, written_fields, skipped_fields, reason }, lyrics: { status, embedded, sidecar_path, reason }, cover: { status, bytes, reason }, message, dryRun }
// ctx.match.autoBatch(paths, { scope?, overwrite?, embed_lyrics?, save_lrc?, concurrency? }) -> { ok, succeeded, failed, items }（多线程并发匹配）
// ctx.match.fetchMetadata(song, fields?) -> { metadata, warnings }（仅拉取候选元数据/歌词，不写盘）
//
// [7. 网络请求、系统程序、应用配置与工具]
// ctx.http.getText(url, headers?) / getJson(url, headers?) / postJson(url, body, headers?)
// ctx.http.request(method, url, options?) -> { dryRun, status, ok, headers, text, json }（GET/HEAD/POST/PUT/DELETE，http）
// ctx.http.downloadFile(url, dst, overwrite?) -> { ok, path, bytes, dryRun }（上限 20 MiB，http + fs_write）
// ctx.process.run(program, args?, options?) -> { exit_code, stdout, stderr, dryRun }（run_program，高风险，须授权）
// ctx.app.getSettings()              -> 只读脱敏设置（不含 API Key 或密钥）
// ctx.app.listPlugins()              -> { plugins, sourceOrders, disabledSources }
// ctx.app.listSources(capability?)   -> { capabilities: { [capability]: [{ id, name, enabled, platform, priority, builtin, pluginId?, code? }] } }（无能力要求，低风险）
//     capability 可为 musicUrl、searchSongs、getLyrics、searchCovers；省略时列出全部能力，不返回密钥。
// ctx.app.qualitiesFor(platform)     -> 平台原生音质档位定义列表
// ctx.app.supportedAudioExtensions() -> string[]
// ctx.utils.similarity(a, b)         -> number (0..1)
// ctx.utils.safeFilename(title, artist, format) -> string
// ctx.utils.hashText(text)           -> string (SHA-256)
// 以下 ctx.utils API 均不要求能力，风险为低。
// ctx.utils.parseFilename(path)      -> { fileName, stem, ext, trackNumber, discNumber, artist, title }
// ctx.utils.regexMatch(text, pattern, { caseInsensitive?, global? }?) -> { matched, matchText, groups, matches }
// ctx.utils.regexReplace(text, pattern, replacement, { all?, caseInsensitive? }?) -> { text, replacements }
//     正则使用 QuickJS Unicode 语法，输入各项不超过 256 KiB，支持 $1 和 ${name} 替换，有执行时限。
// ctx.utils.normalizeText(text, mode?) -> string，模式为 trim_collapse（默认）、lower、upper、fullwidth_to_halfwidth、strip_brackets。
// ctx.utils.formatDuration(value, isMs?) -> { seconds, ms, text }，默认 value 为秒。
// ctx.utils.parseDuration(text)      -> { ok, seconds, ms }，支持 mm:ss、hh:mm:ss 及 1–3 位毫秒小数。
// ctx.utils.now()                    -> { unixSeconds, unixMs, iso8601, localDate, localTime }
// ctx.utils.chunk(items, size)       -> array[]（按正整数 size 分块）
// ctx.utils.uniqueBy(items, key)     -> array（按字段名或选择函数去重，保留首次出现）
// ctx.utils.groupBy(items, key)      -> object（按字段名或选择函数分组）
//
// [8. 返回约定]
// 单文件步骤返回 { kind: "rename", name } / { kind: "copy"|"move", destination } / { kind: "skip" } / { ok: true, ... }
// 若动作声明了 @outputs 输出端口，直接返回与输出字段一致的 JSON 对象，例如 return { tracks } 或 return { files }。
"#;

pub(super) fn host_api_catalog() -> serde_json::Value {
    let apis = [
        ("ctx.dryRun", "boolean", "预览或样例模式标志", "", "low"),
        (
            "ctx.log",
            "(level, msg)",
            "记录 info、warn 或 error 日志",
            "",
            "low",
        ),
        (
            "ctx.reportProgress",
            "(stageText)",
            "记录阶段说明",
            "",
            "low",
        ),
        ("ctx.path.join", "(...parts)", "拼接路径", "path", "low"),
        ("ctx.path.dirname", "(path)", "父目录", "path", "low"),
        (
            "ctx.path.basename",
            "(path)",
            "文件名及扩展名",
            "path",
            "low",
        ),
        ("ctx.path.stem", "(path)", "文件主名", "path", "low"),
        ("ctx.path.extname", "(path)", "扩展名", "path", "low"),
        (
            "ctx.path.sanitizeSegment",
            "(text)",
            "清洗 Windows 文件名字符",
            "path",
            "low",
        ),
        (
            "ctx.path.renderTemplate",
            "(tpl, vars)",
            "按对象展开模板变量",
            "path",
            "low",
        ),
        (
            "ctx.fs.scanAudio",
            "(dir)",
            "递归列举音频路径",
            "fs_scan",
            "low",
        ),
        (
            "ctx.fs.scanFiles",
            "(dir, extensions?)",
            "递归列举文件及可选扩展名过滤",
            "fs_scan",
            "low",
        ),
        (
            "ctx.fs.listDir",
            "(dir, recursive?)",
            "列举文件和目录元数据，最多 2000 条",
            "fs_scan",
            "low",
        ),
        ("ctx.fs.exists", "(path)", "检查路径存在", "fs_read", "low"),
        ("ctx.fs.stat", "(path)", "读取文件元数据", "fs_read", "low"),
        (
            "ctx.fs.ensureDir",
            "(dir)",
            "创建多级目录，预览只模拟",
            "fs_write",
            "medium",
        ),
        (
            "ctx.fs.readText",
            "(path, maxBytes?)",
            "读取 UTF-8 文本，默认上限 2 MiB",
            "fs_read",
            "low",
        ),
        (
            "ctx.fs.writeText",
            "(path, content, overwrite?)",
            "写入文本，默认保留已有目标",
            "fs_write",
            "medium",
        ),
        (
            "ctx.fs.readJson",
            "(path)",
            "解析最多 2 MiB 的 JSON 文件",
            "fs_read",
            "low",
        ),
        (
            "ctx.fs.writeJson",
            "(path, data, overwrite?)",
            "写入最多 2 MiB 的 JSON，预览只模拟",
            "fs_write",
            "medium",
        ),
        (
            "ctx.fs.copyFile",
            "(src, dst, overwrite?)",
            "按完整目标路径复制，默认保留已有目标",
            "fs_write|copy",
            "medium",
        ),
        (
            "ctx.fs.moveFile",
            "(src, dst, overwrite?)",
            "按完整目标路径移动，默认保留已有目标",
            "fs_write|move",
            "medium",
        ),
        (
            "ctx.fs.rename",
            "(path, pattern)",
            "生成重命名规划指令",
            "rename",
            "medium",
        ),
        (
            "ctx.fs.copy",
            "(path, dir)",
            "生成复制规划指令",
            "copy",
            "medium",
        ),
        (
            "ctx.fs.move",
            "(path, dir)",
            "生成移动规划指令",
            "move",
            "medium",
        ),
        (
            "ctx.library.readTags",
            "(path)",
            "读取标签、属性和封面标记",
            "tags_read",
            "low",
        ),
        (
            "ctx.library.writeTags",
            "(path, fields, overwrite?)",
            "按 blank_only 或 overwrite_all 写标签",
            "tags_write",
            "medium",
        ),
        (
            "ctx.library.clearTags",
            "(path, keys)",
            "清除指定字段",
            "tags_write",
            "medium",
        ),
        (
            "ctx.library.hasCover",
            "(path)",
            "检查封面",
            "tags_read",
            "low",
        ),
        (
            "ctx.library.exportCover",
            "(path, outPath, overwrite?)",
            "导出封面",
            "cover",
            "medium",
        ),
        (
            "ctx.library.embedCover",
            "(path, image)",
            "将本地或远程封面写入文件",
            "cover",
            "medium",
        ),
        (
            "ctx.library.searchLibrary",
            "(query, limit?)",
            "按标题、歌手、专辑或文件名检索本地索引，最多 50 条",
            "tags_read",
            "low",
        ),
        (
            "ctx.library.listFolders",
            "()",
            "列出本地曲库目录配置",
            "fs_scan",
            "low",
        ),
        (
            "ctx.lyrics.search",
            "(query)",
            "按关键词或曲目匹配歌词",
            "lyrics",
            "medium",
        ),
        (
            "ctx.lyrics.parse",
            "(text)",
            "解析歌词文本及时间信息",
            "lyrics",
            "low",
        ),
        (
            "ctx.lyrics.convert",
            "(text, format)",
            "转换为 lrc、elrc、ttml、spl 或 plain",
            "lyrics",
            "low",
        ),
        (
            "ctx.lyrics.convertChinese",
            "(text, toTraditional?)",
            "转换中文简繁体",
            "lyrics",
            "low",
        ),
        (
            "ctx.lyrics.writeEmbedded",
            "(path, text)",
            "写入内嵌歌词",
            "lyrics",
            "medium",
        ),
        (
            "ctx.lyrics.writeSidecarLrc",
            "(path, text, overwrite?)",
            "写入同名 LRC",
            "lyrics",
            "medium",
        ),
        (
            "ctx.playlist.parse",
            "(url, limit?)",
            "解析在线歌单或本地 M3U",
            "parse_playlist",
            "medium",
        ),
        (
            "ctx.search.songs",
            "(query, limit?)",
            "查询在线曲目",
            "search",
            "medium",
        ),
        (
            "ctx.search.tags",
            "(query, capability?)",
            "查找标签、歌词或封面候选",
            "search",
            "medium",
        ),
        (
            "ctx.download.tracks",
            "(tracks, outputDir, quality?, skipExisting?)",
            "批量下载到指定目录",
            "download_tracks",
            "medium",
        ),
        (
            "ctx.download.song",
            "(query, outputDir, quality?, skipExisting?)",
            "下载单首曲目",
            "download_tracks",
            "medium",
        ),
        (
            "ctx.match.auto",
            "(path, options?)",
            "按覆盖规则自动匹配和写入标签",
            "auto_match",
            "medium",
        ),
        (
            "ctx.http.getText",
            "(url, headers?)",
            "GET 文本响应，上限 2 MiB",
            "http",
            "medium",
        ),
        (
            "ctx.http.getJson",
            "(url, headers?)",
            "GET 并解析 JSON 响应",
            "http",
            "medium",
        ),
        (
            "ctx.http.postJson",
            "(url, body, headers?)",
            "HTTP(S) POST，20 秒，请求和响应各 2 MiB，预览只模拟",
            "http",
            "medium",
        ),
        (
            "ctx.fs.readLines",
            "(path, options?)",
            "按行读取 UTF-8 文本，支持 skipEmpty、limit，上限 2 MiB",
            "fs_read",
            "low",
        ),
        (
            "ctx.fs.fileHash",
            "(path)",
            "计算普通文件 SHA-256 哈希，上限 512 MiB",
            "fs_read",
            "low",
        ),
        (
            "ctx.fs.appendText",
            "(path, content)",
            "追加文本到文件，上限 2 MiB，预览只模拟",
            "fs_write",
            "medium",
        ),
        (
            "ctx.fs.deleteFile",
            "(path)",
            "删除普通文件，预览只模拟并列入权限审查",
            "fs_write",
            "medium",
        ),
        (
            "ctx.library.readAudioInfo",
            "(path)",
            "读取音频编码、采样率、位深、码率、声道、时长与无损标记",
            "tags_read",
            "low",
        ),
        (
            "ctx.library.removeCover",
            "(path)",
            "移除音频内嵌封面，预览只模拟",
            "cover|tags_write",
            "medium",
        ),
        (
            "ctx.library.listTracks",
            "(options?)",
            "分页查询本地曲库索引，支持 query/folder/extension/missingTags/missingCover/missingLyrics，最多 500 条",
            "tags_read",
            "low",
        ),
        (
            "ctx.library.libraryStats",
            "()",
            "统计本地曲库总数、无损/有损数、缺标签/封面/歌词数与总字节数",
            "tags_read",
            "low",
        ),
        (
            "ctx.lyrics.searchCandidates",
            "(query, limit?)",
            "返回多源歌词候选列表",
            "lyrics",
            "medium",
        ),
        (
            "ctx.lyrics.readSidecarLrc",
            "(path)",
            "读取音频同目录外挂 .lrc/.ttml 歌词文件",
            "fs_read|lyrics",
            "low",
        ),
        (
            "ctx.lyrics.shiftTime",
            "(text, offsetMs)",
            "整体平移歌词时间轴（毫秒）",
            "lyrics",
            "low",
        ),
        (
            "ctx.lyrics.splitSyllables",
            "(text)",
            "按 ISC 连字规则拆分英语音节",
            "lyrics",
            "low",
        ),
        (
            "ctx.playlist.parseText",
            "(text, limit?)",
            "从纯文本或 M3U 文本解析曲目列表",
            "parse_playlist",
            "low",
        ),
        (
            "ctx.playlist.writeM3u",
            "(path, files, overwrite?)",
            "将音频路径列表写入 M3U8 播放列表",
            "fs_write",
            "medium",
        ),
        (
            "ctx.search.qualities",
            "(songOrTarget, options?)",
            "按平台与曲目 ID 查询所有原生档位可用状态、音效标记、码率/采样率/位深与预计字节数",
            "search",
            "medium",
        ),
        (
            "ctx.search.covers",
            "(query, limit?)",
            "专门查询封面图片候选列表",
            "search",
            "medium",
        ),
        (
            "ctx.download.tracksDetailed",
            "(tracks, outputDir, qualityOrOptions?, skipExisting?)",
            "多线程并发批量下载并返回逐曲结构化结果、实际档位、实测大小与错误码",
            "download_tracks",
            "medium",
        ),
        (
            "ctx.match.autoBatch",
            "(paths, options?)",
            "多线程并发自动匹配多首歌曲并返回每首的标签/歌词/封面分项写入状态",
            "auto_match",
            "medium",
        ),
        (
            "ctx.match.fetchMetadata",
            "(song, fields?)",
            "仅拉取指定候选的标签与歌词元数据，不写入音频文件",
            "search",
            "medium",
        ),
        (
            "ctx.http.request",
            "(method, url, options?)",
            "发起 GET/HEAD/POST/PUT/DELETE 请求，支持 headers/body/json/timeoutSeconds，写请求预览只模拟",
            "http",
            "medium",
        ),
        (
            "ctx.http.downloadFile",
            "(url, dst, overwrite?)",
            "下载 HTTP(S) 文件到本地（上限 20 MiB），默认不覆盖已有文件，预览只模拟",
            "http|fs_write",
            "medium",
        ),
        (
            "ctx.app.getSettings",
            "()",
            "读取脱敏后的应用配置（下载目录、并发数、来源配置等，绝不含 API Key）",
            "",
            "low",
        ),
        (
            "ctx.app.listPlugins",
            "()",
            "列出已安装的来源插件摘要、能力与来源优先级顺序",
            "",
            "low",
        ),
        (
            "ctx.app.qualitiesFor",
            "(platform)",
            "返回平台原生音质档位与音效标记列表",
            "",
            "low",
        ),
        (
            "ctx.app.supportedAudioExtensions",
            "()",
            "返回受支持的音频扩展名列表",
            "",
            "low",
        ),
        (
            "ctx.utils.similarity",
            "(a, b)",
            "计算两个字符串的音乐元数据匹配相似度（0–1）",
            "",
            "low",
        ),
        (
            "ctx.utils.safeFilename",
            "(title, artist, format)",
            "按 MusicDesk 规则生成安全的 Windows 音频文件名",
            "",
            "low",
        ),
        (
            "ctx.utils.hashText",
            "(text)",
            "计算字符串 SHA-256 十六进制摘要",
            "",
            "low",
        ),
        (
            "ctx.process.run",
            "(program, args?, options?)",
            "args 为文本或字符串数组，options 使用 working_dir 和 timeout_seconds（1–300，默认 30），仅执行已授权的预览命令",
            "run_program",
            "high",
        ),
        (
            "ctx.fs.readCsv",
            "(path, options?)",
            "options: { delimiter?, hasHeader?, limit? }。默认逗号、含表头、1000 行；上限 2 MiB/5000 行，返回 headers、rows、totalRows、truncated",
            "fs_read",
            "low",
        ),
        (
            "ctx.fs.writeCsv",
            "(path, rows, options?)",
            "options: { headers?, delimiter?, overwrite? }。支持数组/对象行和引号转义，默认禁止覆盖，预览只记录写入计划",
            "fs_write",
            "medium",
        ),
        (
            "ctx.fs.dirStats",
            "(dir, recursive?)",
            "默认递归，统计目录、文件、音频、容量和扩展名分布，最多 20000 个条目",
            "fs_scan",
            "low",
        ),
        (
            "ctx.fs.findDuplicates",
            "(dir, options?)",
            "options: { mode?: hash | name_size, extensions?, limitFiles? }；最多扫描 2000 文件，返回重复分组和估计冗余容量",
            "fs_read",
            "low",
        ),
        (
            "ctx.library.inspectQuality",
            "(path)",
            "读取音频属性、音质等级、封面、歌词、核心标签缺失和可写状态",
            "tags_read",
            "low",
        ),
        (
            "ctx.library.compareTags",
            "(path, candidate)",
            "candidate 为文本标签字典。返回相似度及变更、相同、原值为空字段",
            "tags_read",
            "low",
        ),
        (
            "ctx.library.batchReadTags",
            "(paths)",
            "最多读取 200 条路径，逐项返回 tags 或 error",
            "tags_read",
            "low",
        ),
        (
            "ctx.app.listSources",
            "(capability?)",
            "musicUrl、searchSongs、getLyrics 或 searchCovers；按能力和优先级返回内置及插件来源的脱敏摘要",
            "",
            "low",
        ),
        (
            "ctx.utils.parseFilename",
            "(path)",
            "从音乐文件名提取碟号、曲号、歌手及标题",
            "",
            "low",
        ),
        (
            "ctx.utils.regexMatch",
            "(text, pattern, options?)",
            "options: { caseInsensitive?, global? }。有执行时限和输入大小上限，返回首个匹配、捕获和匹配列表",
            "",
            "low",
        ),
        (
            "ctx.utils.regexReplace",
            "(text, pattern, replacement, options?)",
            "options: { all?, caseInsensitive? }。支持捕获组替换，返回文本及替换次数",
            "",
            "low",
        ),
        (
            "ctx.utils.normalizeText",
            "(text, mode?)",
            "trim_collapse、lower、upper、fullwidth_to_halfwidth 或 strip_brackets",
            "",
            "low",
        ),
        (
            "ctx.utils.formatDuration",
            "(value, isMs?)",
            "默认传入秒，返回 seconds、ms 和 mm:ss 或 hh:mm:ss",
            "",
            "low",
        ),
        (
            "ctx.utils.parseDuration",
            "(text)",
            "解析 mm:ss、hh:mm:ss 和毫秒小数，返回 ok、seconds、ms",
            "",
            "low",
        ),
        (
            "ctx.utils.now",
            "()",
            "返回 Unix 秒/毫秒、带时区的 ISO 8601 和本地日期时间",
            "",
            "low",
        ),
        (
            "ctx.utils.chunk",
            "(items, size)",
            "将数组按正整数 size 分组为连续的小数组",
            "",
            "low",
        ),
        (
            "ctx.utils.uniqueBy",
            "(items, key)",
            "按字段名或选择函数去重，保留每组首项",
            "",
            "low",
        ),
        (
            "ctx.utils.groupBy",
            "(items, key)",
            "按字段名或选择函数分组，返回对象",
            "",
            "low",
        ),
        (
            "ctx.lyrics.stats",
            "(text)",
            "统计行数、时间行与逐字数、翻译与音译覆盖",
            "",
            "low",
        ),
        (
            "ctx.lyrics.stripTimestamps",
            "(text)",
            "移除歌词时间戳，返回正文文本",
            "",
            "low",
        ),
    ];
    serde_json::json!(apis.into_iter().map(|(name, signature, parameters, capabilities, risk)| serde_json::json!({
        "name": name, "signature": format!("{name}{signature}"), "parameters": parameters,
        "capabilities": capabilities.split('|').filter(|value| !value.is_empty()).collect::<Vec<_>>(), "risk": risk,
    })).collect::<Vec<_>>())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PortCompatibility {
    Exact,
    MapItems,
    Coerce,
    Incompatible(&'static str),
}

impl PortCompatibility {
    pub(crate) fn is_usable(self) -> bool {
        !matches!(self, Self::Incompatible(_))
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Exact => "类型匹配",
            Self::MapItems => "逐项映射",
            Self::Coerce => "自动转换",
            Self::Incompatible(reason) => reason,
        }
    }
}

/// Checks whether connecting `from_kind` output port to `to_kind` input port is valid.
pub(crate) fn check_port_compatibility(
    from_kind: InputKind,
    to_kind: InputKind,
) -> PortCompatibility {
    if from_kind == to_kind {
        return PortCompatibility::Exact;
    }
    match (from_kind, to_kind) {
        (InputKind::AudioFileList, InputKind::File)
        | (InputKind::TrackList, InputKind::Text)
        | (InputKind::MultiChoice, InputKind::Text) => PortCompatibility::MapItems,
        (InputKind::Json, InputKind::Folder | InputKind::Number | InputKind::Boolean) => {
            PortCompatibility::Incompatible("JSON 对象与目标端口类型不兼容")
        }
        (
            InputKind::File
            | InputKind::Folder
            | InputKind::Url
            | InputKind::Number
            | InputKind::Choice,
            InputKind::Text,
        )
        | (InputKind::Text, InputKind::Url | InputKind::Folder | InputKind::File)
        | (InputKind::File, InputKind::AudioFileList)
        | (InputKind::Json, _)
        | (_, InputKind::Json) => PortCompatibility::Coerce,
        (InputKind::AudioFileList, InputKind::Text) => PortCompatibility::Coerce,
        (InputKind::Boolean, InputKind::Folder | InputKind::File | InputKind::Number) => {
            PortCompatibility::Incompatible("布尔值不能直接接入文件/目录/数字端口")
        }
        (InputKind::Number, InputKind::Folder | InputKind::File | InputKind::TrackList) => {
            PortCompatibility::Incompatible("数字不能接入文件/目录/曲目列表端口")
        }
        (InputKind::TrackList, InputKind::Folder | InputKind::Number | InputKind::Boolean) => {
            PortCompatibility::Incompatible("曲目列表与目标端口类型不兼容")
        }
        (InputKind::AudioFileList, InputKind::Folder | InputKind::Number | InputKind::Boolean) => {
            PortCompatibility::Incompatible("音频文件列表与目标端口类型不兼容")
        }
        _ => PortCompatibility::Incompatible("上下游端口类型不兼容"),
    }
}

/// Computes adaptive form grid layout: returns rows of `(field_index, span_columns)`
/// and total columns based on actual parameter types and available viewport width.
#[derive(Clone, Debug)]
pub(crate) struct AdaptiveFieldCell {
    pub index: usize,
    pub span: usize,
}

#[cfg(test)]
fn compute_adaptive_layout(
    inputs: &[ActionInput],
    available_width: f32,
) -> (usize, Vec<Vec<AdaptiveFieldCell>>) {
    adaptive_layout(inputs.iter().map(|input| (input, false)), available_width)
}

pub(super) fn adaptive_layout<'a>(
    inputs: impl IntoIterator<Item = (&'a ActionInput, bool)>,
    available_width: f32,
) -> (usize, Vec<Vec<AdaptiveFieldCell>>) {
    let columns = if available_width >= 750. {
        3
    } else if available_width >= 490. {
        2
    } else {
        1
    };
    let mut rows: Vec<Vec<AdaptiveFieldCell>> = Vec::new();
    let mut current_row: Vec<AdaptiveFieldCell> = Vec::new();
    let mut used = 0usize;

    let fill = |row: &mut Vec<AdaptiveFieldCell>, unused: usize| {
        if let Some(cell) = row.iter_mut().max_by_key(|cell| cell.span) {
            cell.span += unused;
        }
    };
    for (index, (input, wide_context)) in inputs.into_iter().enumerate() {
        let text_width = |text: &str| {
            text.chars()
                .map(|ch| if ch.is_ascii() { 1 } else { 2 })
                .sum::<usize>()
        };
        let long_text = [input.placeholder.as_deref(), input.default_value.as_deref()]
            .into_iter()
            .flatten()
            .any(|text| text_width(text) > 32 || text.contains(['\r', '\n']));
        let semantic = input.id.to_ascii_lowercase();
        let structured = [
            "pattern", "template", "path", "regex", "regexp", "目录", "路径", "正则", "模板",
        ]
        .into_iter()
        .any(|hint| semantic.contains(hint) || input.label.contains(hint));
        let choices_width = input
            .choices
            .iter()
            .map(|choice| text_width(choice) + 5)
            .sum::<usize>();
        let preferred = match input.kind.canonical() {
            InputKind::Json | InputKind::Arguments => columns,
            InputKind::MultiChoice if choices_width > 60 || input.choices.len() > 6 => columns,
            InputKind::MultiChoice | InputKind::File | InputKind::Folder => 2,
            InputKind::Choice
                if input.choices.len() > 8
                    || choices_width > 85
                    || input.choices.iter().any(|choice| text_width(choice) > 28) =>
            {
                2
            }
            InputKind::Text if long_text && structured => columns,
            InputKind::Text if long_text || structured => 2,
            _ if wide_context || text_width(&input.label) > 30 => 2,
            _ => 1,
        };
        let span = preferred.min(columns);
        if used + span > columns && !current_row.is_empty() {
            fill(&mut current_row, columns - used);
            rows.push(std::mem::take(&mut current_row));
            used = 0;
        }
        current_row.push(AdaptiveFieldCell { index, span });
        used += span;
        if used >= columns {
            rows.push(std::mem::take(&mut current_row));
            used = 0;
        }
    }
    if !current_row.is_empty() {
        fill(&mut current_row, columns - used);
        rows.push(current_row);
    }
    (columns, rows)
}

pub(super) fn adaptive_rows(
    rows: Vec<Vec<AdaptiveFieldCell>>,
    mut field: impl FnMut(usize) -> gpui::AnyElement,
) -> Vec<gpui::AnyElement> {
    use gpui::{IntoElement, ParentElement, Styled, div, px};

    rows.into_iter()
        .map(|row| {
            div()
                .w_full()
                .flex()
                .gap_2()
                .children(row.into_iter().map(|cell| {
                    let mut slot = div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .flex_basis(px((cell.span - 1) as f32 * 8.));
                    slot.style().flex_grow = Some(cell.span as f32);
                    slot.child(field(cell.index))
                }))
                .into_any_element()
        })
        .collect()
}

/// Generates the runnable JS function body corresponding to a built-in or custom action.
pub(crate) fn effective_script_body(action: &CustomAction) -> String {
    match &action.implementation {
        ActionImplementation::Script { source } if !source.trim().is_empty() => source.clone(),
        ActionImplementation::Rename { pattern } => format!(
            "async function run(ctx, item, input) {{\n  const pattern = input.pattern || {};\n  return {{ kind: \"rename\", template: pattern }};\n}}",
            serde_json::to_string(pattern).unwrap_or_else(|_| "\"{title}-{artist}.{ext}\"".into())
        ),
        ActionImplementation::Move { destination } => format!(
            "async function run(ctx, item, input) {{\n  const dir = input.destination || {};\n  return {{ kind: \"move\", template: dir }};\n}}",
            serde_json::to_string(destination).unwrap_or_else(|_| "\"\"".into())
        ),
        ActionImplementation::Copy { destination } => format!(
            "async function run(ctx, item, input) {{\n  const dir = input.destination || {};\n  return {{ kind: \"copy\", template: dir }};\n}}",
            serde_json::to_string(destination).unwrap_or_else(|_| "\"\"".into())
        ),
        ActionImplementation::DirectorySnapshot => {
            "async function run(ctx, item, input) {\n  const files = ctx.fs.scanAudio(input.directory);\n  return { files };\n}".into()
        }
        ActionImplementation::ParsePlaylist => {
            "async function run(ctx, item, input) {\n  const tracks = ctx.playlist.parse(input.url, Number(input.limit || 50));\n  return { tracks };\n}".into()
        }
        ActionImplementation::DownloadTracks => {
            "async function run(ctx, item, input) {\n  const tracks = input.tracks || (item && item.tracks) || [];\n  const files = ctx.download.tracks(tracks, input.output_dir, input.quality || \"320k\", input.skip_existing !== false);\n  return { files };\n}".into()
        }
        ActionImplementation::AutoMatch => {
            "async function run(ctx, item, input) {\n  return ctx.match.auto(item.path, {\n    scope: input.scope || \"all\",\n    overwrite: input.overwrite || \"blank_only\",\n    embed_lyrics: input.embed_lyrics !== false,\n    save_lrc: Boolean(input.save_lrc)\n  });\n}".into()
        }
        ActionImplementation::FilterAudio => {
            "async function run(ctx, item, input) {\n  const tags = ctx.library.readTags(item.path);\n  const field = input.field || \"artist\";\n  const val = String(tags[field] || item[field] || \"\").toLowerCase();\n  const target = String(input.value || \"\").toLowerCase();\n  if (input.operator === \"empty\") return { matched: val.trim() === \"\" };\n  if (input.operator === \"not_empty\") return { matched: val.trim() !== \"\" };\n  if (input.operator === \"equals\") return { matched: val === target };\n  return { matched: val.includes(target) };\n}".into()
        }
        ActionImplementation::RunProgram | ActionImplementation::PowerOperation => {
            "async function run(ctx, item, input) {\n  throw new Error(\"此系统动作由 MusicDesk 原生执行器处理\");\n}".into()
        }
        ActionImplementation::Unsupported => {
            if action.code.trim().is_empty() {
                super::script_template()
            } else {
                action.code.clone()
            }
        }
        ActionImplementation::Script { .. } => super::script_template(),
    }
}

pub(super) fn script_input_usage(action: &CustomAction) -> super::script_layout::Usage {
    let body = effective_script_body(action);
    if body.len() > super::ACTION_SOURCE_LIMIT {
        return Default::default();
    }
    super::script_layout::analyze(&body).unwrap_or_default()
}

fn metadata_json<T: serde::Serialize + ?Sized>(value: &T) -> String {
    let compact = serde_json::to_string(value).unwrap_or_else(|_| "null".into());
    let json = if compact.chars().count() > 70 {
        serde_json::to_string_pretty(value).unwrap_or(compact)
    } else {
        compact
    };
    json.replace("*/", "*\\u002f").replace('\n', "\n * ")
}

/// Renders a complete single-file `.mdaction.js` representation whose metadata
/// stays 1:1 synchronized with the UI editor.
pub(crate) fn render_action_source(action: &CustomAction) -> String {
    let inputs_json = metadata_json(&action.inputs);
    let outputs_json = metadata_json(&action.outputs);
    let caps_json = metadata_json(action.required_capabilities.as_deref().unwrap_or(&[]));
    let output_labels_json = metadata_json(&action.output_labels);
    let comment_text = |text: &str| text.replace(['\r', '\n'], " ").replace("*/", "*\\u002f");
    let desc = comment_text(&action.description);
    let group_line = if action.group.trim().is_empty() {
        String::new()
    } else {
        format!(" * @group {}\n", comment_text(action.group.trim()))
    };
    let body = effective_script_body(action);
    let target = serde_json::to_value(action.target).unwrap_or_default();
    let category = serde_json::to_value(action.category).unwrap_or_default();
    format!(
        "/**\n * @musicdesk-action\n * @id {}\n * @name {}\n * @version {}\n * @target {}\n * @category {}\n{} * @description {}\n * @inputs {}\n * @outputs {}\n * @output_labels {}\n * @capabilities {}\n */\n{}\n",
        comment_text(action.id.trim()),
        comment_text(action.name.trim()),
        comment_text(action.version.trim()),
        target.as_str().unwrap_or("audio_file"),
        category.as_str().unwrap_or("object_action"),
        group_line,
        desc.trim(),
        inputs_json,
        outputs_json,
        output_labels_json,
        caps_json,
        body.trim()
    )
}

/// Parses a single-file `.mdaction.js` document back into a `CustomAction`.
pub(crate) fn parse_action_source(
    source: &str,
    fallback: Option<&CustomAction>,
) -> Result<CustomAction> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        bail!("动作源码不能为空");
    }
    let mut base = fallback.cloned().unwrap_or_else(|| CustomAction {
        id: "user.custom_action".into(),
        name: "自定义动作".into(),
        version: "1.0.0".into(),
        description: String::new(),
        group: String::new(),
        target: ActionTarget::AudioFile,
        license: "MIT".into(),
        category: super::ActionCategory::ObjectAction,
        inputs: Vec::new(),
        outputs: Vec::new(),
        output_labels: BTreeMap::new(),
        resource_scope: super::ResourceScope::PerFile,
        concurrency_policy: super::ConcurrencyPolicy::SerializeByResource,
        idempotent: false,
        error_policy: super::ErrorPolicy::Stop,
        permissions: vec![ActionPermission::FileRead],
        implementation_hash: String::new(),
        required_capabilities: None,
        code: String::new(),
        implementation: ActionImplementation::Unsupported,
    });

    let mut header_range = None;
    if let Some(comment_start) = trimmed.find("/**")
        && let Some(comment_end_rel) = trimmed[comment_start..].find("*/")
    {
        let comment_end = comment_start + comment_end_rel;
        let header = &trimmed[comment_start + 3..comment_end];
        if header.lines().any(|line| {
            line.trim()
                .trim_start_matches('*')
                .split_whitespace()
                .next()
                == Some("@musicdesk-action")
        }) {
            let mut tags = Vec::<(&str, String)>::new();
            for raw_line in header.lines() {
                let line = raw_line.trim().trim_start_matches('*').trim();
                if let Some(tag) = line.strip_prefix('@') {
                    let end = tag.find(char::is_whitespace).unwrap_or(tag.len());
                    tags.push((&tag[..end], tag[end..].trim().to_owned()));
                } else if let Some(("inputs" | "outputs" | "output_labels" | "capabilities", json)) =
                    tags.last_mut()
                    && !line.is_empty()
                {
                    json.push('\n');
                    json.push_str(line);
                }
            }
            for (tag, value) in tags {
                let rest = value.trim();
                if tag == "id" && !rest.is_empty() {
                    base.id = rest.trim().to_string();
                } else if tag == "name" && !rest.is_empty() {
                    base.name = rest.replace("*\\u002f", "*/");
                } else if tag == "version" && !rest.is_empty() {
                    base.version = rest.trim().to_string();
                } else if tag == "target" && !rest.is_empty() {
                    base.target =
                        serde_json::from_value(serde_json::Value::String(rest.trim().into()))
                            .context("@target 无效")?;
                } else if tag == "category" && !rest.is_empty() {
                    base.category =
                        serde_json::from_value(serde_json::Value::String(rest.trim().into()))
                            .context("@category 无效")?;
                } else if tag == "group" {
                    base.group = rest.replace("*\\u002f", "*/");
                } else if tag == "description" {
                    base.description = rest.replace("*\\u002f", "*/");
                } else if tag == "inputs" {
                    base.inputs =
                        serde_json::from_str(rest.trim()).context("@inputs JSON 格式无效")?;
                    super::validate_input_schema(&base.inputs).context("@inputs 参数定义无效")?;
                } else if tag == "outputs" {
                    base.outputs =
                        serde_json::from_str(rest.trim()).context("@outputs JSON 格式无效")?;
                } else if tag == "output_labels" {
                    base.output_labels = serde_json::from_str(rest.trim())
                        .context("@output_labels JSON 格式无效")?;
                } else if tag == "capabilities" {
                    let caps: Vec<String> =
                        serde_json::from_str(rest.trim()).context("@capabilities JSON 格式无效")?;
                    base.required_capabilities = Some(caps);
                }
            }
            header_range = Some(comment_start..comment_end + 2);
        }
    }

    let body = if let Some(range) = header_range {
        let mut body = trimmed.to_owned();
        body.replace_range(range, "\n");
        body.trim().to_owned()
    } else {
        trimmed.to_owned()
    };
    if body.is_empty() {
        bail!("动作函数体不能为空，请提供 run(ctx, item, input)");
    }

    // If the parsed source still matches the factory built-in source verbatim, keep native implementation;
    // otherwise switch cleanly to Script so user edits actually execute!
    let factory_same = fallback
        .and_then(|f| super::builtin_action_definition(&f.id))
        .is_some_and(|factory| effective_script_body(&factory).trim() == body.trim());
    if factory_same && let Some(factory) = super::builtin_action_definition(&base.id) {
        base.implementation = factory.implementation;
        base.code = factory.code;
    } else {
        base.code = body.clone();
        base.implementation = ActionImplementation::Script { source: body };
    }
    base.implementation_hash = implementation_digest(&base.code, &base.implementation);
    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::super::ActionOutput;
    use super::*;

    #[test]
    fn advanced_inputs_roundtrip_through_mdaction_source() {
        let legacy_source = r#"/**
 * @musicdesk-action
 * @inputs [{"id":"limit","label":"条数上限","kind":"number","required":false,"default_value":"50"}]
 */
 function run(ctx, item, input) { return {}; }"#;
        let mut action = parse_action_source(legacy_source, None).unwrap();
        assert!(!action.inputs[0].advanced);
        assert!(!render_action_source(&action).contains("\"advanced\""));

        action.inputs[0].advanced = true;
        let source = render_action_source(&action);
        assert!(source.contains("\"advanced\": true"));
        assert_eq!(
            parse_action_source(&source, None).unwrap().inputs,
            action.inputs
        );
    }

    #[test]
    fn input_validation_roundtrips_through_source_metadata() {
        let mut action = super::super::builtin_action_definition("musicdesk.run_program").unwrap();
        action.inputs[0].validation = Some(super::super::input_validation::InputValidation {
            min_length: Some(3),
            custom_error: Some("避免 */ 截断注释".into()),
            ..Default::default()
        });
        let source = render_action_source(&action);
        let parsed = parse_action_source(&source, Some(&action)).unwrap();
        assert_eq!(parsed.inputs, action.inputs);
        assert_eq!(parsed.implementation, action.implementation);
        assert!(
            parse_action_source(
                &source.replace("\"min_length\": 3", "\"min_length\": -1"),
                Some(&action)
            )
            .is_err()
        );
    }

    #[test]
    fn action_source_roundtrips_metadata_and_script_body() {
        let mut action =
            super::super::builtin_action_definition("musicdesk.parse_playlist").unwrap();
        action.outputs.push(ActionOutput {
            id: "tracks".into(),
            kind: InputKind::TrackList,
        });
        action
            .output_labels
            .insert("tracks".into(), "解析出的曲目".into());

        let source = render_action_source(&action);
        assert!(source.contains("@id musicdesk.parse_playlist"));
        assert!(source.contains("@outputs"));
        let parsed = parse_action_source(&source, Some(&action)).unwrap();
        assert_eq!(parsed.id, action.id);
        assert_eq!(parsed.name, action.name);
        assert_eq!(parsed.inputs, action.inputs);
        assert_eq!(parsed.outputs, action.outputs);
        assert_eq!(parsed.output_labels, action.output_labels);
    }

    #[test]
    fn port_compatibility_handles_exact_map_and_incompatible() {
        assert_eq!(
            check_port_compatibility(InputKind::TrackList, InputKind::TrackList),
            PortCompatibility::Exact
        );
        assert_eq!(
            check_port_compatibility(InputKind::AudioFileList, InputKind::File),
            PortCompatibility::MapItems
        );
        assert!(!check_port_compatibility(InputKind::Boolean, InputKind::Folder).is_usable());
    }

    #[test]
    fn adaptive_layout_scales_columns_with_width_and_field_kinds() {
        let inputs = vec![
            ActionInput {
                id: "flag".into(),
                label: "启用".into(),
                kind: InputKind::Boolean,
                required: false,
                advanced: false,
                default_value: None,
                placeholder: None,
                validation: None,
                choices: Vec::new(),
            },
            ActionInput {
                id: "limit".into(),
                label: "数量".into(),
                kind: InputKind::Number,
                required: false,
                advanced: false,
                default_value: None,
                placeholder: None,
                validation: None,
                choices: Vec::new(),
            },
            ActionInput {
                id: "dir".into(),
                label: "目录".into(),
                kind: InputKind::Folder,
                required: true,
                advanced: false,
                default_value: None,
                placeholder: None,
                validation: None,
                choices: Vec::new(),
            },
        ];
        let (cols_wide, rows_wide) = compute_adaptive_layout(&inputs, 920.);
        assert_eq!(cols_wide, 3);
        assert_eq!(rows_wide.len(), 2);
        assert_eq!(rows_wide[0].len(), 2);
        assert_eq!(rows_wide[1][0].span, 3);

        let (cols_narrow, rows_narrow) = compute_adaptive_layout(&inputs, 420.);
        assert_eq!(cols_narrow, 1);
        assert_eq!(rows_narrow.len(), 3);
    }

    #[test]
    fn action_group_roundtrips_through_mdaction_source_and_batch_bundle() {
        let mut action = super::super::builtin_action_definition("musicdesk.rename_file").unwrap();
        action.id = "user.grouped_demo".into();
        action.name = "分组示例".into();
        action.group = "文件整理".into();
        let src = render_action_source(&action);
        assert!(src.contains("@group 文件整理"));
        let parsed = parse_action_source(&src, None).unwrap();
        assert_eq!(parsed.group, "文件整理");
        assert_eq!(parsed.id, "user.grouped_demo");

        let bundle = super::super::ActionBatchBundle {
            format_version: super::super::ACTION_PACKAGE_FORMAT_VERSION,
            actions: vec![parsed.clone()],
        };
        let encoded = serde_json::to_vec(&bundle).unwrap();
        let decoded: super::super::ActionBatchBundle = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.actions.len(), 1);
        assert_eq!(decoded.actions[0].group, "文件整理");
    }

    #[test]
    fn metadata_roundtrips_pretty_and_legacy_json_with_comment_delimiters() {
        let mut action = super::super::builtin_action_definition("musicdesk.rename_file").unwrap();
        action.inputs[0].placeholder = Some("模板 */ 匹配 😀".into());
        action.outputs = (0..5)
            .map(|index| super::super::ActionOutput {
                id: format!("output_{index}"),
                kind: InputKind::Text,
            })
            .collect();
        action
            .output_labels
            .insert("output_1".into(), "文件 */ 标题".into());
        let pretty = render_action_source(&action);
        assert!(pretty.contains("@inputs [\n *   {"));
        assert!(pretty.contains("@outputs [\n *   {"));
        let old = format!(
            "/**\n * @musicdesk-action\n * @inputs {}\n * @outputs {}\n * @output_labels {}\n */\n{}",
            serde_json::to_string(&action.inputs)
                .unwrap()
                .replace("*/", "*\\u002f"),
            serde_json::to_string(&action.outputs).unwrap(),
            serde_json::to_string(&action.output_labels)
                .unwrap()
                .replace("*/", "*\\u002f"),
            effective_script_body(&action)
        );
        for source in [&pretty, &old] {
            let parsed = parse_action_source(source, Some(&action)).unwrap();
            assert_eq!(parsed.inputs, action.inputs);
            assert_eq!(parsed.outputs, action.outputs);
            assert_eq!(parsed.output_labels, action.output_labels);
        }
    }

    #[test]
    fn grids_fill_each_row_with_weighted_control_groups() {
        let template = super::super::builtin_action_definition("musicdesk.rename_file")
            .unwrap()
            .inputs[0]
            .clone();
        let kinds = [
            InputKind::Number,
            InputKind::Text,
            InputKind::MultiChoice,
            InputKind::Boolean,
            InputKind::Json,
            InputKind::Arguments,
            InputKind::Folder,
            InputKind::Choice,
        ];
        let fields: Vec<_> = kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ActionInput {
                id: format!("field_{index}"),
                label: "字段".into(),
                kind,
                required: false,
                advanced: index >= 4,
                placeholder: (index == 1)
                    .then(|| "长期保存的自定义文本值，多于一列的可读空间".into()),
                choices: if matches!(kind, InputKind::Choice | InputKind::MultiChoice) {
                    (0..10)
                        .map(|choice| format!("这是一个很长的选项 {choice}"))
                        .collect()
                } else {
                    Vec::new()
                },
                ..template.clone()
            })
            .collect();
        for width in [420., 520., 900.] {
            for advanced in [false, true] {
                let group: Vec<_> = fields
                    .iter()
                    .filter(|input| super::super::is_advanced_input(input) == advanced)
                    .collect();
                let (columns, rows) =
                    super::adaptive_layout(group.iter().map(|input| (*input, false)), width);
                assert_eq!(rows.iter().flatten().count(), group.len());
                assert!(
                    rows.iter()
                        .all(|row| row.iter().map(|cell| cell.span).sum::<usize>() == columns)
                );
                if width == 900. && !advanced {
                    assert_eq!(
                        rows[0].iter().map(|cell| cell.span).collect::<Vec<_>>(),
                        [1, 2]
                    );
                    assert_eq!(rows[1][0].span, 3);
                }
            }
        }
        assert!(compute_adaptive_layout(&[], 900.).1.is_empty());
    }
}
#[cfg(test)]
#[test]
fn standalone_action_source_preserves_global_target_and_category() {
    let source = "/**\n * @musicdesk-action\n * @target workflow\n * @category global_action\n */\nfunction run() { return {}; }";
    let action = parse_action_source(source, None).unwrap();
    assert_eq!(action.target, ActionTarget::Workflow);
    assert_eq!(action.category, super::ActionCategory::GlobalAction);
    let exported = render_action_source(&action);
    assert_eq!(
        parse_action_source(&exported, None).unwrap().target,
        action.target
    );
    assert_eq!(
        parse_action_source(&exported, None).unwrap().category,
        action.category
    );
    assert!(
        parse_action_source(&source.replace("@target workflow", "@target typo"), None).is_err()
    );
}
