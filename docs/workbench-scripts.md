# MusicDesk 工作台动作脚本与宿主 API 开发指南

本文档面向动作脚本开发者与自动化流程作者，完整说明 `.mdaction.js` 动作文件规范、端口对接契约、宿主 API（`ctx.*` v2）、沙箱安全边界与实用脚本示例。

## 1. 设计参考与许可边界

工作台的可视化节点画布、强类型端口与动态参数表单模型参考了以下开源项目（MIT / Apache-2.0 等宽松许可）的公开设计理念，未直接复制任何第三方源码或 GPL 实现：

- **节点连线与自由画布**：参考 Node-RED（Apache-2.0）的事件流节点盒布局与上下游端口连线直觉；
- **声明式工作流与运行期输入**：参考 Kestra（Apache-2.0）的流程任务编排与可复核计划模型；
- **强类型参数表单与输出 Schema**：参考 Activepieces 动作定义的动态表单渲染与上游输出绑定模型。

---

## 2. 单文件动作规范（`.mdaction.js`）

每个可导出/可分享的动作都可以表示为一个 `.mdaction.js` 文件：顶部为 `/** @musicdesk-action ... */` 元数据注释块，随后是标准 JavaScript 执行函数 `async function run(ctx, item, input)`（或同步函数 `function run(...)`）。UI 表单编辑与源码编辑器实时双向同步。

### 2.1 头部元数据字段

`@inputs`、`@outputs`、`@output_labels` 和 `@capabilities` 接受历史单行 JSON，也接受逐行带 `*` 前缀的多行 JSON。导出的长 JSON 使用多行格式。动作设计器的「按脚本整理排版」按 `run` 内的点访问、静态字符串下标和对象解构排序。不能安全识别的脚本会保留原稿。

```js
/** @musicdesk-action
 * @id user.export_lrc_sidecar
 * @name 批量导出同目录 LRC 歌词
 * @version 1.0.0
 * @description 读取音频内嵌歌词，可选转换为简体后写入同名 .lrc 文件
 * @capabilities ["tags_read", "lyrics", "fs_write"]
 * @inputs [
 *   {"id":"overwrite","label":"覆盖已有 LRC","kind":"boolean","required":false,"default_value":"false","placeholder":"默认仅补全缺少 LRC 的歌曲"},
 *   {"id":"to_simplified","label":"转换为简体中文","kind":"boolean","required":false,"default_value":"true"}
 * ]
 * @outputs [
 *   {"id":"lrc_path","label":"生成的 LRC 路径","kind":"file"}
 * ]
 */
```

支持的元数据标签：

| 标签 | 必填 | 说明 |
| --- | --- | --- |
| `@id` | 是 | 全局唯一动作标识（内置为 `musicdesk.*`，推荐自定义前缀 `user.*`） |
| `@name` | 是 | 界面展示名称 |
| `@version` | 否 | 语义化版本号，默认 `1.0.0`（保留手动填写的版本号，不强制覆盖） |
| `@group` | 否 | 自定义分组名称，与动作库分组管理及批量导入保留分组双向同步 |
| `@target` | 否 | 动作目标。可用 `audio_file`、`music_library`、`playlist`、`workflow`、`system`。独立导入旧文件时默认 `audio_file` |
| `@category` | 否 | 动作类别。可用 `trigger`、`filter`、`object_action`、`global_action`、`verify`。独立导入旧文件时默认 `object_action` |
| `@description` | 否 | 动作功能与适用场景说明 |
| `@capabilities` | 否 | JSON 字符串数组，声明所需宿主能力 |
| `@inputs` | 否 | JSON 数组，定义动作可接收参数与输入端口 |
| `@outputs` | 否 | JSON 数组，定义可供下游节点对接的输出端口 |
| `@output_labels` | 否 | 可选 JSON 对象，自定义 `{ "output_id": "中文标签" }` |

### 2.2 输入参数类型（`kind`）与自适应控件

流程编辑器会根据 `@inputs` 中每一项的 `kind` 自动生成对应的表单控件，并在端口检验时用于类型兼容判断。动作与流程界面统一使用 9 类核心通用类型（历史流程中的 `url`、`track_list`、`audio_file_list` 仅保留反序列化向后兼容，加载与展示时自动归并到 `text` / `json`）：

| `kind` | 表单控件形态 | 典型 JS 取值类型 |
| --- | --- | --- |
| `text` | 单行文本框（可承接普通文字、链接、模板） | `string` |
| `number` | 数字输入（按整数/浮点校验） | `number` |
| `boolean` | 复选 / 开关控件 | `boolean` |
| `choice` | 下拉选择菜单（须提供 `choices`） | `string` |
| `multi_choice` | 多选标签组（须提供 `choices`） | `string[]` |
| `file` | 路径框 + 选择文件按钮（可选 `choices` 作为扩展名过滤列表，如 `["txt","m3u"]`） | `string` |
| `folder` | 路径框 + 选择目录按钮 | `string` |
| `json` | JSON 结构化输入 / 上游连线（可承接对象、数组、曲目列表或文件列表） | 任意 JSON 值 |
| `arguments` | 命令参数文本或 JSON 字符串数组 | `string` 或 `string[]` |

流程与步骤并行度范围均为 `1–64`，步骤留空时继承流程默认值。批量下载与逐曲后处理使用有界并发，后处理阶段按其中显式设置的最低并行度运行。

每个 `@inputs` 元素可选填 `advanced`（布尔值，默认 `false`，省略时不序列化以兼容旧文件）与 `validation`。标记为 `advanced: true` 且非“必填无默认值”的项会在流程步骤检查器与运行向导中默认折叠进「高级配置」并应用默认值（遇到校验错误时自动展开）；必填且没有默认值的参数会自动归入一般配置。旧动作省略 `validation` 时沿用原有类型检查。长度按 Unicode 字符计，数值与长度的边界包含端点。

| `InputValidation` 字段 | JSON 类型 | 作用 |
| --- | --- | --- |
| `min`、`max` | `number` | 限制 `number` 类型输入的范围 |
| `integer_only` | `boolean`，默认 `false` | 要求 `number` 类型输入为整数 |
| `min_length`、`max_length` | 非负整数 | 限制 `text`、`file`、`folder` 类型输入的长度 |
| `format` | `{ "kind": string, "value"?: string }` | 检查 `text`、`file`、`folder` 类型输入的格式 |
| `custom_error` | `string` | 覆盖规则失败时的中文提示 |

```js
 * @inputs [{"id":"file_name","label":"文件名","kind":"text","required":true,"validation":{"max_length":120,"format":{"kind":"wildcard","value":"*.flac"},"custom_error":"请输入 FLAC 文件名"}}]
```

`format.kind` 可用 `file_name`、`non_empty`、`prefix`、`suffix` 或 `wildcard`。`file_name` 只接受单个有效 Windows 文件名，`non_empty` 拒绝空白文本。`prefix`、`suffix` 和 `wildcard` 须提供 `value`。通配符 `*` 匹配零个或更多字符，`?` 匹配一个字符，按大小写区分。保存动作前会校验默认值，固定参数、运行输入与绑定解析使用同一套规则。

### 2.3 Windows 系统动作

- `musicdesk.run_program` 接受 `program`、`args`、`working_dir`、`timeout_seconds`。程序可用路径或 Windows `PATH` 中的命令名。命令参数支持双引号文本和字符串数组，以及 `{input:id}` 和 `{param:id}` 展开。超时默认 30 秒，可配置为 1–300 秒。输出端口为 `exit_code`、`stdout`、`stderr`，每路文本最多保留 64 KiB。
- `musicdesk.shutdown` 接受 `mode` 和 `delay_seconds`。模式为 `shutdown`、`reboot`、`sleep` 或 `logoff`。延时默认 60 秒，可配置为 10–86400 秒。Windows 关机或重启倒计时可用 `shutdown /a` 取消。睡眠和注销可在应用内倒计时阶段取消。
- 系统动作的样例和预览只返回计划结果。实际执行前须审查并明确确认当前高风险操作。系统步骤只接收固定值或运行输入。普通文件处理放在系统动作之前，电源步骤位于最后。需要消费外部程序输出时，可连接后续流程级脚本。

---

## 3. 执行入口与上下文参数：`run(ctx, item, input)`

流程执行时，独立 QuickJS 沙箱 worker（`--musicdesk-workbench-action-host`，与来源插件 `--musicdesk-plugin-host` 隔离）会按步骤调用动作的 `run` 函数：

```js
/**
 * @param {HostContext} ctx   宿主注入的 API 与运行环境
 * @param {WorkItem} item     当前工作文件元数据与上游映射输入
 * @param {object} input      当前步骤最终解析后的参数字典
 */
async function run(ctx, item, input) {
  // ...
}
```

### 3.1 `item` 对象结构

- `item.path`: `string` — 当前文件绝对路径（无文件前置步骤可能为空字符串 `""`）
- `item.file_name`: `string` — 含扩展名的文件名（如 `Evening.flac`）
- `item.stem`: `string` — 不含扩展名的文件名（如 `Evening`）
- `item.extension`: `string` — 小写扩展名（不含点，如 `flac`）
- `item.title` / `item.artist` / `item.album`: `string` — 音频核心标签
- `item.duration_seconds`: `number` — 时长（秒）
- `item.size_bytes`: `number` — 文件字节数
- `item.inputs`: `object` — 上游节点通过 `$from` 传来的所有字段值字典

### 3.2 `input` 对象与参数合并规则

`input` 会自动合并下列来源，无需脚本手动解引用：
1. 动作 `@inputs` 中的 `default_value`
2. 流程步骤里用户填写的固定值
3. 运行前弹窗收集的 `{"$input": "表单项ID"}` 或文本模板中的 `{input:标识}`
4. 上游节点连线传递的 `{"$from": {"step": "步骤ID", "output": "输出ID"}}`

### 3.3 返回值约定

动作可以返回以下任意一种结构：

1. **文件规划指令**（由工作台统一执行重命名/移动/复制预览与冲突拦截，绝不覆盖已有目标）：
   - 重命名：`{ kind: "rename", name: "新文件名.flac" }`（或 `{ kind: "rename", template: "{artist} - {title}.{ext}" }`）
   - 移动：`{ kind: "move", destination: "D:\\Music\\Archive" }`（或使用 `template`）
   - 复制：`{ kind: "copy", destination: "D:\\Music\\Backup" }`
   - 跳过：`{ kind: "skip" }`
2. **输出端口数据对象**（供下游 `$from` 读取）：
   - 例如 `{ tracks: [...] }`、`{ files: [...] }`、`{ lrc_path: "..." }`
3. **无工作文件的完成状态**：
   - 例如 `{ ok: true, count: 12 }`

---

## 4. 宿主 API 完整参考（`ctx.*` v2）

> [!IMPORTANT]
> 所有会修改磁盘或写入网络数据的 API 都会严格尊重 `ctx.dryRun`。在“预览执行”或动作测试阶段 `ctx.dryRun === true`，写操作不会真正修改文件，而是返回模拟结果以便安全预览。

### 4.1 运行状态、日志与进度

| 方法 / 属性 | 签名 | 说明 |
| --- | --- | --- |
| `ctx.dryRun` | `boolean` | `true` 表示预览 / 测试模式；`false` 表示真实执行 |
| `ctx.log(level, msg)` | `(string, any) => void` | 记录日志，`level` 支持 `"info" \| "warn" \| "error"`，用于排障与测试回显 |
| `ctx.reportProgress(stageText)` | `(string) => void` | 向执行日记/日志记录当前阶段描述 |

---

### 4.2 路径与模板助手 `ctx.path`（本地计算，无需额外权限）

| 方法 | 参数 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `ctx.path.join(...parts)` | `...string[]` | `string` | 拼接路径分段（自动规范化空白分隔） |
| `ctx.path.dirname(path)` | `string` | `string` | 返回父级目录路径 |
| `ctx.path.basename(path)` | `string` | `string` | 返回含扩展名的文件名 |
| `ctx.path.stem(path)` | `string` | `string` | 返回不含扩展名的文件名 |
| `ctx.path.extname(path)` | `string` | `string` | 返回小写扩展名（不含 `.`） |
| `ctx.path.sanitizeSegment(text)` | `string` | `string` | 清理 Windows 非法路径字符 `<>:"/\|?*` 及首尾点/空格 |
| `ctx.path.renderTemplate(tpl, vars?)` | `(string, object?)` | `string` | 展开模板变量（可用变量见下表），未提供的变量自动从当前 `item` 继承 |

`renderTemplate` 默认可用变量：`{title}`、`{artist}`、`{album}`、`{album_artist}`、`{track}`、`{ext}`、`{filename}`、`{format}`、`{size_bucket}`、`{duration_bucket}`、`{year}`，以及你在 `vars` 中自定义传入的任意键（例如 `{quality}`）。

---

### 4.3 文件系统与规划 `ctx.fs`

| 方法 | 参数 | 返回值 | `dryRun` 行为 |
| --- | --- | --- | --- |
| `ctx.fs.scanAudio(dir)` | `dir: string` | `string[]` | 只读，递归扫描目录中的受支持音频文件 |
| `ctx.fs.scanFiles(dir, exts?)` | `dir: string, exts?: string[]` | `string[]` | 只读，递归扫描文件；`exts` 如 `[".lrc", ".ttml"]` 可忽略大小写与前导点 |
| `ctx.fs.exists(path)` | `path: string` | `boolean` | 检查绝对路径是否存在 |
| `ctx.fs.stat(path)` | `path: string` | `FileStat` | 返回 `{ exists, isFile, isDir, sizeBytes, modifiedMs, createdMs, fileName, stem, extension, parentDir }` |
| `ctx.fs.listDir(dir, recursive?)` | `(string, boolean?)` | `{ path, name, kind, size_bytes, modified_seconds }[]` | `fs_scan`。默认只列当前层，递归时跳过链接目录。最多 2000 条，超过上限报错 |
| `ctx.fs.ensureDir(dir)` | `dir: string` | `{ ok, dir, dryRun }` | 预览模式跳过创建；真实执行时递归 `create_dir_all` |
| `ctx.fs.readText(path, maxBytes?)` | `path: string, maxBytes?: number` | `string` | 读取 UTF-8 文本（默认且最高 2 MiB） |
| `ctx.fs.writeText(path, text, overwrite?)` | `(string, string, boolean?)` | `{ ok, path, bytes, skipped, dryRun }` | 预览不写入；真实写入时**默认 `overwrite = false` 不覆盖已有文件**，写入上限 2 MiB |
| `ctx.fs.readJson(path)` | `(string)` | JSON 值 | `fs_read`。只读解析，最多 2 MiB |
| `ctx.fs.writeJson(path, data, overwrite?)` | `(string, any, boolean?)` | `{ path, bytes, dryRun }` | `fs_write`。序列化后最多 2 MiB，预览只记录目标 |
| `ctx.fs.copyFile(src, dst, overwrite?)` | `(string, string, boolean?)` | `{ src, dst, bytes, dryRun }` | `copy` 或 `fs_write`。预览只校验并记录源和目标 |
| `ctx.fs.moveFile(src, dst, overwrite?)` | `(string, string, boolean?)` | `{ src, dst, bytes, dryRun }` | `move` 或 `fs_write`。预览只校验并记录源和目标 |
| `ctx.fs.readLines(path, opts?)` | `(string, { skipEmpty?, limit? }?)` | `string[]` | `fs_read`。按行读取 UTF-8 文本，上限 2 MiB |
| `ctx.fs.fileHash(path)` | `string` | `{ path, algorithm, hash, sizeBytes }` | `fs_read`。计算普通文件 SHA-256 哈希（上限 512 MiB） |
| `ctx.fs.appendText(path, text)` | `(string, string)` | `{ ok, path, bytes, dryRun }` | `fs_write`。追加文本（上限 2 MiB），预览只模拟 |
| `ctx.fs.deleteFile(path)` | `string` | `{ ok, path, bytes, dryRun }` | `fs_write`。仅删除普通文件，预览只模拟并进入权限审查 |
| `ctx.fs.rename(path, pattern)` | `(string, string)` | `RenameDirective` | 返回 `{ kind: "rename", template: pattern }` 由工作台执行冲突校验与预览 |
| `ctx.fs.move(path, dir)` | `(string, string)` | `MoveDirective` | 返回 `{ kind: "move", template: dir }` |
| `ctx.fs.copy(path, dir)` | `(string, string)` | `CopyDirective` | 返回 `{ kind: "copy", template: dir }` |

`writeJson`、`copyFile` 和 `moveFile` 的目标父目录须已存在。默认 `overwrite = false`，已有目标会报错。`overwrite = true` 显式允许替换普通文件，权限审查会显示覆盖选项。

---

### 4.4 音频标签与封面 `ctx.library`

| 方法 | 参数 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `ctx.library.readTags(path)` | `path: string` | `TagInfo` | 读取完整标签：`title, artist, album, album_artist, genre, year, track_number, lyrics, has_cover, writable, duration_seconds, size_bytes, extra`（22 项扩展字段键值表） |
| `ctx.library.searchLibrary(query, limit?)` | `(string, number?)` | `{ path, title, artist, album, duration_seconds }[]` | `tags_read`。通过只读 SQLite 连接匹配标题、歌手、专辑或文件名。默认 20 条，最多 50 条 |
| `ctx.library.listFolders()` | `()` | 曲库目录配置数组 | `fs_scan`。读取用户设置中的目录配置 |
| `ctx.library.writeTags(path, fields, overwrite?)` | `(string, object, "blank_only" \| "overwrite_all")` | `{ ok, updatedFields, skippedFields, dryRun }` | 默认 `"blank_only"` 仅填补空白标签字段；`dryRun` 下不修改音频文件 |
| `ctx.library.clearTags(path, keys)` | `(string, string[])` | `{ ok, clearedFields, dryRun }` | 清空指定标签键列表（如 `["comment", "lyrics"]`） |
| `ctx.library.hasCover(path)` | `path: string` | `boolean` | 判断音频是否包含内嵌封面 |
| `ctx.library.exportCover(path, outPath, overwrite?)` | `(string, string, boolean?)` | `{ ok, hasCover, path, bytes, skipped, dryRun }` | 导出内嵌封面到图片文件，默认 `overwrite = false` |
| `ctx.library.readAudioInfo(path)` | `string` | `AudioInfo` | `tags_read`。返回 `extension, fileType, lossless, sizeBytes, durationSeconds, durationMs, audioBitrateKbps, overallBitrateKbps, sampleRateHz, bitDepth, channels, tagCount` |
| `ctx.library.removeCover(path)` | `string` | `{ ok, removed, dryRun }` | `cover` 或 `tags_write`。移除音频内嵌封面，预览只模拟 |
| `ctx.library.listTracks(options?)` | `{ query?, folder?, extension?, missingTags?, missingCover?, missingLyrics?, limit?, offset? }` | `{ total, offset, limit, tracks }` | `tags_read`。分页筛选本地 SQLite 曲库，每次最多 500 条 |
| `ctx.library.libraryStats()` | `()` | `LibraryStats` | `tags_read`。统计总曲目数、无损/有损数、缺失标签/封面/歌词数与总字节数 |
| `ctx.library.embedCover(path, imagePathOrUrl)` | `(string, string)` | `{ ok, bytes, dryRun }` | 从本地图片路径或 `http(s)://` URL 下载并内嵌封面（上限 10 MiB） |

`fields` / `keys` 支持的标签键名（与 `MetadataField` 22 项中的可写文本键保持一致）：
`title`, `artist`, `album`, `album_artist`, `genre`, `year`, `track_number`, `lyrics`, `composer`, `lyricist`, `comment`, `copyright`, `publisher`, `language`, `disc_number`, `disc_total`, `track_total`, `bpm`, `conductor`, `isrc`, `release_date`。

---

### 4.5 歌词搜索、解析与格式转换 `ctx.lyrics`

| 方法 | 参数 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `ctx.lyrics.search(queryOrTrack)` | `string \| object` | `{ found, text }` | 传入关键词字符串或 `{ title, artist, album, duration_seconds }` 搜索最佳匹配歌词 |
| `ctx.lyrics.parse(text)` | `string` | `ParsedLyrics` | 解析 LRC / 增强 LRC / TTML / SPL，返回 `{ lineCount, wordCount, isWordSynced, lines: [{ timeMs, endMs, text, translation, romanization, voice }] }` |
| `ctx.lyrics.convert(text, format)` | `(string, string)` | `string` | 格式转换：`format` 可选 `"lrc" \| "elrc" \| "ttml" \| "spl" \| "plain"` |
| `ctx.lyrics.convertChinese(text, toTraditional?)` | `(string, boolean?)` | `string` | 简繁转换，`toTraditional` 默认 `false`（转为简体） |
| `ctx.lyrics.writeEmbedded(path, text)` | `(string, string)` | `{ ok, bytes, dryRun }` | 将给定歌词（或从 TTML/ELRC 自动转成标准内嵌 LRC）写入音频标签 |
| `ctx.lyrics.searchCandidates(queryOrTrack, limit?)` | `(string \| object, number?)` | `{ count, candidates }` | 返回多源歌词候选列表 |
| `ctx.lyrics.readSidecarLrc(path)` | `string` | `{ found, path, text }` | 读取音频同目录的 `.lrc` / `.ttml` 外挂歌词 |
| `ctx.lyrics.shiftTime(text, offsetMs)` | `(string, number)` | `string` | 整体平移歌词时间轴（毫秒） |
| `ctx.lyrics.splitSyllables(text)` | `string` | `string[]` | 调用 ISC 连字模式拆分英语音节 |
| `ctx.lyrics.writeSidecarLrc(path, text, overwrite?)` | `(string, string, boolean?)` | `{ ok, lrcPath, bytes, skipped, dryRun }` | 在音频同目录写入同名 `.lrc` 歌词文件，默认 `overwrite = false` |

---

### 4.6 歌单、搜索、音质探测、选版下载与分项自动匹配

| 方法 | 参数 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `ctx.playlist.parse(urlOrPath, limit?)` | `(string, number?)` | `Track[]` | 解析网易云 / QQ 音乐公开歌单、M3U 及本地纯文本 TXT 歌单（支持 `歌名 - 歌手` 与编号行） |
| `ctx.playlist.parseText(text, limit?)` | `(string, number?)` | `Track[]` | 直接从文本解析曲目列表 |
| `ctx.playlist.writeM3u(path, files, overwrite?)` | `(string, string[], boolean?)` | `{ ok, path, count, dryRun }` | 将本地音频路径写入 `.m3u8` 播放列表 |
| `ctx.search.songs(query, limit?, options?)` | `(string, number?, { platform? }?)` | `Song[]` | 搜索线上曲目候选（含 `provider_id, platform, source_name, id, title, artist, album, duration_seconds, cover_url, qualities`） |
| `ctx.search.qualities(songOrTarget, options?)` | `(object \| string, { probeSizes? }?)` | `TrackQualityOption[]` | 按平台与曲目 ID 查询该曲目全部原生音质档位（含 `is_effect` 音效标记、`status`、码率/采样率/位深与 `estimated_bytes` / `size_source`） |
| `ctx.search.tags(query, capability?, limit?)` | `(string, string?, number?)` | `{ count, candidates }` | 按能力查询标签/歌词/封面候选；`capability` 可选 `"searchSongs"`（默认）、`"getLyrics"`、`"searchCovers"` |
| `ctx.search.covers(query, limit?)` | `(string, number?)` | `{ count, candidates }` | 专门查询封面图片候选 |
| `ctx.download.song(queryOrTrack, dir, qualityOrOptions?, skipExisting?)` | `(string \| object, string, string \| object?, boolean?)` | `DownloadOutcome` | 支持平台原生音质映射、自动降档与按目标大小选版（`targetSizeMb / sizeToleranceMb / skipIfOutOfRange / maxProbeDownloads / allowEffects`），返回实际档位、降档标志、落盘格式、实测字节数、`size_source`、`simulated` 与结构化 `error_code` |
| `ctx.download.tracks(tracks, dir, qualityOrOptions?, skipExisting?)` | `(Track[], string, string \| object?, boolean?)` | `string[]` | 多线程并发批量下载（支持 `options.concurrency`，默认按设置并发），返回成功/复用文件路径列表 |
| `ctx.download.tracksDetailed(tracks, dir, qualityOrOptions?, skipExisting?)` | `(Track[], string, string \| object?, boolean?)` | `{ ok, succeeded, reused, skipped, failed, files, items }` | 并发批量下载并返回逐曲结构化 `DownloadOutcome` 报告 |

`Track` 保留 `title`、`artist`、`album`，在线解析还能提供 `id`、`platform`、`duration_seconds`、`position` 和 `playlist_title`。原生批量下载与脚本下载的来源参数都支持平台、插件 ID 和 `插件ID:子音源`。内置动作通过 `filename_template` 和 `connections` 覆盖下载设置，脚本在下载选项中使用 `filenameTemplate` 和 `connections`，连接数范围为 `1–16`。显式传入 `tracks: []` 时跳过下载。
| `ctx.match.auto(path, options?)` | `(string, { scope?, overwrite?, embed_lyrics?, save_lrc? })` | `AutoMatchReport` | 分别报告 `tags`、`lyrics`、`cover` 三项写入状态（`written / kept_existing / not_found / disabled / failed`）、生效范围与缺失原因 |
| `ctx.match.autoBatch(paths, options?)` | `(string[], { scope?, overwrite?, embed_lyrics?, save_lrc?, concurrency? })` | `{ ok, succeeded, failed, items }` | 多线程并发自动匹配并返回逐曲分项报告 |
| `ctx.match.fetchMetadata(song, fields?)` | `(object, string[]?)` | `{ metadata, warnings }` | 仅拉取候选标签/歌词元数据，不写入音频文件 |

---

### 4.7 网络请求、应用配置与工具助手

| 方法 | 参数 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `ctx.http.getText(url, headers?)` | `(string, Record<string, string>?)` | `string` | 发起 HTTP/HTTPS GET 请求（20 秒超时、上限 2 MiB） |
| `ctx.http.getJson(url, headers?)` | `(string, Record<string, string>?)` | `any` | 发起 GET 请求并自动解析 JSON 响应 |
| `ctx.http.postJson(url, body, headers?)` | `(string, any, Record<string, string>?)` | `{ dryRun, status, data }` | `http`。仅接受 HTTP/HTTPS，禁止 URL 内嵌凭据和跟随重定向。超时 20 秒，请求和响应分别限 2 MiB。预览不发送请求，`status` 和 `data` 为 `null` |
| `ctx.http.request(method, url, options?)` | `(string, string, { headers?, body?, json?, timeoutSeconds?, followRedirects? }?)` | `{ dryRun, status, ok, url, headers, text, json }` | `http`。`url` 提供最终响应地址。GET/HEAD 默认跟随重定向，可用 `followRedirects: false` 查看初始响应。写请求预览只模拟 |
| `ctx.http.downloadFile(url, dst, overwrite?)` | `(string, string, boolean?)` | `{ ok, path, bytes, dryRun }` | `http` + `fs_write`。下载远程文件到本地（上限 20 MiB），默认不覆盖已有目标 |
| `ctx.app.getSettings()` | `()` | `object` | 读取脱敏后的应用配置（下载目录、并发数、来源开关与匹配字段，不含 API Key 或密钥） |
| `ctx.app.listPlugins()` | `()` | `{ plugins, sourceOrders, disabledSources }` | 列出已安装的来源插件摘要与能力顺序 |
| `ctx.app.qualitiesFor(platform)` | `string` | `QualityDef[]` | 列出平台原生音质档位定义及 `isEffect` 标记 |
| `ctx.app.supportedAudioExtensions()` | `()` | `string[]` | 返回支持的音频扩展名列表 |
| `ctx.utils.similarity(a, b)` | `(string, string)` | `number` | 计算两段文本的音乐元数据匹配相似度（0–1） |
| `ctx.utils.safeFilename(title, artist, format)` | `(string, string, string)` | `string` | 生成符合 Windows 规范的音频文件名 |
| `ctx.utils.hashText(text)` | `string` | `string` | 计算文本 SHA-256 摘要 |

### 4.8 外部程序 `ctx.process`

`ctx.process.run(program, args?, options?)` 需要 `run_program`。`args` 接受双引号参数文本或字符串数组。`options` 可设置 `working_dir` 和 `timeout_seconds`，默认 30 秒，范围 1–300 秒。预览解析程序与参数，返回 `dryRun: true`、`preview`、空输出及 `exit_code: null`。真实执行返回 `exit_code`、`stdout`、`stderr` 和 `message`，每路输出最多保留 64 KiB。Windows 使用 Job Object 回收进程树。

脚本真实启动的程序、参数、工作目录和超时须与同一步骤已明确授权的预览一致。依赖真实下载结果或前序原生系统动作结果的脚本无法预检外部命令，在这些位置使用 `run_program` 会被拦截。

---

## 5. 能力权限声明（`@capabilities`）

自定义动作应在 `@capabilities`（或 `required_capabilities`）中准确声明所使用的能力标签；未在宿主能力清单中的未知能力会导致流程创建/执行前安全拦截：

`rename`, `copy`, `move`, `skip`, `directory_snapshot`, `parse_playlist`, `download_tracks`, `auto_match`, `filter_audio`, `fs_scan`, `fs_read`, `fs_write`, `tags_read`, `tags_write`, `lyrics`, `cover`, `search`, `http`, `path`, `run_program`, `shutdown`。

| 风险 | 操作示例 | 运行前处理 |
| --- | --- | --- |
| 低 | `fs_scan`、`fs_read`、`tags_read` | 只读查询，列入审查清单 |
| 中 | `fs_write`、`copy`、`move`、`rename`、`http`、`tags_write` | 打开权限审查，列出预检得到的写入、移动目标与 POST 站点等明细 |
| 高 | `run_program`、`shutdown` | 用户须核对具体操作并勾选授权。重建计划发现审查内容变化时，原授权失效 |

运行视图汇总所有启用步骤的权限。新增宿主调用会在 worker 中检查声明。`shutdown` 是原生系统动作使用的权限，脚本进程接口为 `ctx.process.run`。

---

## 6. 沙箱安全边界与执行约束

- 所有工作台脚本动作均在独立子进程 `musicdesk.exe --musicdesk-workbench-action-host` 中的 QuickJS 运行时执行，绝不在 UI 主线程运行。
- 宿主在启动 worker 前校验请求大小。QuickJS 内存上限为 64 MiB，脚本执行预算为 28 秒。正式运行时，宿主批量下载、自动匹配与已授权外部程序的等待时间单独计时。声明批量下载或自动匹配能力的动作整个 worker 最长运行 15 分钟，超时或取消时由宿主回收。
- 预览与沙箱测试阶段传 `ctx.dryRun === true`；正式运行阶段对**逐文件脚本步骤**与**整流程脚本步骤**均传 `ctx.dryRun === false` 真实执行，并向歌单下载与自动匹配步骤透传系统凭据库 API Key 及运行期 `flow_inputs`。
- 本地歌单文件读取受 4 MiB 上限保护。网易云与 QQ 音乐分享文案可直接传入，解析受支持域名之间的短链重定向后提取歌单 ID。
- 参数输入 `input` 会按 `@inputs` Schema 校验与类型还原；模板中的 `{input:...}` 与 `$from` 上游输出均在宿主层显式检验端口兼容性后注入；运行日志 `workbench-runs.jsonl` 同时兼容标准键（`timestamp`、`workflow_id`、`workflow_name`）与历史键（`at`、`flow_id`、`flow_name`）。

---

## 7. AI 助手工具

助手工具在后台执行。现有动作目录、样例调试和流程草稿工具之外，新增五个只读查询工具。

| 工具 | 参数 | 返回内容 |
| --- | --- | --- |
| `validate_workflow` | `id` 或 `draft`，可选 `runtime_inputs` | 静态校验问题、启用步骤的权限分级和显式授权要求。检查参数规则、必填项、`$from` 端口类型及顺序 |
| `list_run_history` | 可选 `workflow_id`、`limit` | 最近运行摘要及用于查日志的 `run_id` |
| `get_run_log` | `run_id`，可选 `offset`、`limit`、`errors_only` | 分页的结构化日志以及步骤、路径、报错和截断标记 |
| `search_library` | `query`，可选 `limit` | 当前曲库的只读摘要，最多 50 条 |
| `list_host_apis` | 无 | 当前宿主 API 的签名、参数说明、权限与风险等级 |
| `search_host_apis` | `query` | 按关键词筛选匹配的宿主 API 列表（节省上下文） |
| `inspect_audio_file` | `path` | 读取本地音频的标签、音质属性（采样率/位深/码率/无损）、封面与内嵌/同名歌词概要 |
| `library_stats` | 无 | 返回本地 SQLite 曲库统计汇总与缺失标题/歌手/专辑/封面/歌词计数 |
| `list_plugins_and_sources` | 可选 `capability` | 查询已导入插件、子音源开关、按能力优先级顺序及健康告警（脱敏不含密钥） |
| `inspect_workflow_issues` | 可选 `workflow_id` | 检查指定流程或当前草稿的静态参数、缺失输入、动作阻塞与端口兼容问题 |
| `patch_workflow_step` | `step_id`，可选 `workflow_id`、`enabled`、`parallelism`、`parameters`、`merge_parameters` | 精细修改单步启停、并行度或参数并暂存草稿（无需重写整条流程图） |
| `check_lyrics_quality` | `text` 或 `path` | 检查歌词文本或音频/歌词文件的格式、行数、逐字计数、时间轴单调性与翻译覆盖率 |

> 另：阶段 11 新增的宿主 API（`ctx.fs.{readCsv, writeCsv, dirStats, findDuplicates}`、`ctx.library.{inspectQuality, compareTags, batchReadTags}`、`ctx.lyrics.{stats, stripTimestamps}`、`ctx.app.listSources`、`ctx.utils.{parseFilename, regexMatch, regexReplace, normalizeText, formatDuration, parseDuration, now, chunk, uniqueBy, groupBy}`）已完整同步至代码内嵌 `HOST_API_DOCS`、`host_api_catalog()` 及动作编辑器快捷片段。

历史工具查阅 `workbench-runs.jsonl` 尾部 16 MiB 内最近最多 200 条运行，兼容历史字段名并为旧记录生成查询 ID。每页最多 50 条，单条日志可返回前 2048 个字符。完整错误可在工作台运行历史中查看（支持界面一键清空）。

## 8. 完整实战示例

### 示例 1：读取歌曲标签与时长，按无损/有损自动分目录复制

```js
/** @musicdesk-action
 * @id user.classify_audio_copy
 * @name 按音质分组复制音频
 * @version 1.0.0
 * @description 检查音频扩展名，将无损格式放入 Lossless 子目录，其余放入 Lossy
 * @capabilities copy, tags_read, path
 * @inputs [
 *   {"id":"root_dir","label":"输出根目录","kind":"folder","required":true,"help":"选择归档目标文件夹"}
 * ]
 */
async function run(ctx, item, input) {
  const ext = (item.extension || ctx.path.extname(item.path)).toLowerCase();
  const isLossless = ["flac", "wav", "aiff", "alac", "ape", "dsf", "dff"].includes(ext);
  const bucket = isLossless ? "Lossless" : "Lossy";
  const artist = ctx.path.sanitizeSegment(item.artist || "未知歌手");
  const targetDir = ctx.path.join(input.root_dir, bucket, artist);
  return { kind: "copy", destination: targetDir };
}
```

### 示例 2：歌单解析 -> 批量下载 -> 输出给下游匹配

```js
/** @musicdesk-action
 * @id user.playlist_downloader
 * @name 歌单解析并批量下载
 * @version 1.0.0
 * @description 解析网易云或 QQ 歌单并下载歌曲到目标文件夹，输出本地文件路径列表供后续动作处理
 * @capabilities parse_playlist, download_tracks
 * @inputs [
 *   {"id":"playlist_url","label":"歌单链接或 TXT 路径","kind":"text","required":true},
 *   {"id":"out_dir","label":"保存目录","kind":"folder","required":true},
 *   {"id":"quality","label":"音质偏好","kind":"choice","choices":["jymaster","hires","lossless","320k","128k"],"default_value":"lossless"}
 * ]
 * @outputs [
 *   {"id":"files","label":"已下载音频列表","kind":"json"}
 * ]
 */
async function run(ctx, item, input) {
  ctx.reportProgress("正在解析歌单曲目…");
  const tracks = ctx.playlist.parse(input.playlist_url, 100);
  ctx.log("info", `解析到 ${tracks.length} 首曲目`);
  ctx.reportProgress("正在批量下载音频…");
  const files = ctx.download.tracks(tracks, input.out_dir, input.quality || "lossless", true);
  return { files };
}
```

### 示例 3：搜索歌词 -> 转简体 -> 写入内嵌与同名 `.lrc`

```js
/** @musicdesk-action
 * @id user.fetch_simplified_lyrics
 * @name 补全简体歌词（内嵌+外挂）
 * @version 1.0.0
 * @description 优先检查音频是否已有歌词，缺失时在线搜索并转为简体同时写入音频标签与同名 .lrc
 * @capabilities tags_read, lyrics, fs_write
 * @inputs [
 *   {"id":"save_sidecar","label":"同时生成 .lrc 文件","kind":"boolean","default_value":true},
 *   {"id":"overwrite_lrc","label":"覆盖已有 .lrc","kind":"boolean","default_value":false}
 * ]
 */
async function run(ctx, item, input) {
  if (!item.path) return { kind: "skip" };
  const tags = ctx.library.readTags(item.path);
  let text = (tags.lyrics || "").trim();
  if (!text) {
    const res = ctx.lyrics.search({
      title: tags.title || item.title,
      artist: tags.artist || item.artist,
      album: tags.album || item.album,
      duration_seconds: item.duration_seconds || tags.duration_seconds
    });
    if (!res.found || !res.text) {
      ctx.log("warn", `未找到歌词：${item.file_name}`);
      return { kind: "skip" };
    }
    text = res.text;
  }
  const simplified = ctx.lyrics.convertChinese(text, false);
  const lrc = ctx.lyrics.convert(simplified, "lrc");
  ctx.library.writeTags(item.path, { lyrics: lrc }, "blank_only");
  if (input.save_sidecar !== false) {
    ctx.lyrics.writeSidecarLrc(item.path, lrc, Boolean(input.overwrite_lrc));
  }
  return { kind: "skip" };
}
```
流程包内的 `workflows[].version` 是工作流程的版本号，独立于 `format_version`。旧包省略时按 `1.0.0` 读取。导入时按稳定 ID 更新。动作升级保留此前的修订，强制覆盖同一修订会更新该修订的内容。

流程级脚本步骤可以设置 `review_output: true`。实际执行成功后，运行向导等待用户确认，然后将编辑后的输出交给后续的 `$from` 绑定或脚本的 `item.upstream`。预览与隔离验证直接使用脚本返回值。供内置下载预检的 `tracks` 可在已预检曲目中勾选，已用于文件或系统预检的其他字段使用预检值。逐文件动作目前沿用单文件执行模型。
