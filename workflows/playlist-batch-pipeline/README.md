# 歌单链接批量下载、匹配与归档（工作台动作与流程包 v1.2.0）

本目录为 MusicDesk 自动化工作台设计并持续同步升级的核心自动化流程包，实现从**歌单网页链接 / App 分享短链**到**候选预筛选与逐首复选框选歌、逐曲流式多连接并发下载、并发 22 项标签/歌词/封面匹配、自定义命名与文件夹归档**的全链路流水线处理。

## 文件清单

| 文件 | 用途 | 导入入口 |
| --- | --- | --- |
| [playlist-batch-pipeline.mdpkg.json](playlist-batch-pipeline.mdpkg.json) | 统一扩展包（`musicdesk-package` v1，含流程 `1.2.0` + 3 个动作 `1.2.0`） | 顶部栏统一「导入」按钮 |
| [playlist-batch-pipeline.mdflow.json](playlist-batch-pipeline.mdflow.json) | 完整流程包（含流程编排 + 3 个自定义动作 `1.2.0`） | 顶部栏「导入」或工作台「导入流程」 |
| [playlist-batch-actions.mdactions.json](playlist-batch-actions.mdactions.json) | 3 个可复用自定义动作批量包（`1.2.0`） | 顶部栏「导入」或动作库「导入动作」 |
| [actions/user.playlist_extract_pro.mdaction.js](actions/user.playlist_extract_pro.mdaction.js) | 动作 1：歌单链接智能解析（`@target playlist` · `@category global_action`） | 单文件导入或源码参考 |
| [actions/user.playlist_select_tracks.mdaction.js](actions/user.playlist_select_tracks.mdaction.js) | 动作 2：歌单曲目预筛选（`@target playlist` · `@category filter`） | 单文件导入或源码参考 |
| [actions/user.rename_and_move_track.mdaction.js](actions/user.rename_and_move_track.mdaction.js) | 动作 3：自定义命名与归档移动（`@target audio_file` · `@category object_action`） | 单文件导入或源码参考 |
| [SOFTWARE_FEEDBACK.md](SOFTWARE_FEEDBACK.md) | 初版设计时发现的软件问题及后续版本修复状态对照表 | 研发追踪参考 |

> [!TIP]
> 推荐使用窗口顶部栏右侧的统一「导入」入口直接选择 [playlist-batch-pipeline.mdpkg.json](playlist-batch-pipeline.mdpkg.json) 或 [playlist-batch-pipeline.mdflow.json](playlist-batch-pipeline.mdflow.json)，即可一键安装/升级流程与全部依赖动作。

---

## 流程架构与流式并行流水线

```text
[1. 歌单链接智能解析]  (user.playlist_extract_pro v1.2.0)
         │  outputs.tracks (保留平台 ID、时长、曲序与歌单名)
         ▼
[2. 歌单曲目预筛选]    (user.playlist_select_tracks v1.2.0 · 可选关键词/序号过滤)
         │  outputs.tracks -> 运行向导预览页「筛选歌曲」二级页默认全选、支持逐首勾选
         ▼
[3. 批量并发分段下载]  (musicdesk.download_tracks · 8 曲并发 × 单曲 1–16 连接分段加速)
         │  每首下载落盘即刻经有界通道流式送入下游（无需等待整张歌单全部下完）
         ▼
[4. 并发自动标签匹配]  (musicdesk.auto_match · 8 线程并发写入 22 项标签、内嵌/LRC 歌词与封面)
         │  就地补全完整元数据，确保下游读取最新标签
         ▼
[5. 自定义命名与归档]  (user.rename_and_move_track v1.2.0 · 常驻 QuickJS 批处理)
            └─ 读取新标签按自定义模板重命名 + 原子移动至目标目录 + 同步移动 .lrc/.ttml
```

### 核心特性

1. **短链与分享文案直贴即用**：支持直接粘贴带中文标题的网易云 / QQ 音乐 App 分享文案（如 `c6.y.qq.com`、`163cn.tv` 短链）、标准歌单链接或本地 `.txt` / `.m3u` 文件。
2. **默认全选 + 交互式逐首勾选**：运行向导进入「操作预览」后，点击「筛选歌曲」即可看到预筛选后的全部候选歌曲（默认全选，支持搜索过滤、全选/清空与手动取消勾选）。
3. **真正的边下边匹配边归档**：下载阶段单曲落盘后立即投递给下游自动匹配与重命名归档池，同时单曲支持 `1–16` 多连接分段下载加速。
4. **一般 / 高级参数分层自适应排版**：常用参数（歌单链接、保存目录、音质、标签策略、命名模板、目录结构、LRC 同步、排除关键词）直接展示；低频参数（保留关键词、序号范围、提取上限、单曲连接数、指定插件/子音源）自动归入可折叠「高级配置」。

---

## 运行参数说明

### 一般配置

| 参数 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `歌单网页链接 / 分享文案 / 本地路径` | 是 | — | 支持网易云/QQ音乐公开歌单链接、分享文案短链，或本地 `.txt` / `.m3u` |
| `最终保存文件夹` | 是 | — | 整理完成后的音频与外挂歌词最终存放目录（下载暂存在其下的 `_musicdesk_staging`） |
| `期望下载音质` | 是 | `lossless` | `jymaster`、`hires`、`lossless`、`320k`、`128k`（不可用时自动降档） |
| `标签写入策略` | 是 | `blank_only` | `blank_only`（仅补全空白字段）或 `overwrite_all`（覆盖已有标签） |
| `自定义归档文件名模板` | 否 | `{artist} - {title}` | 支持 `{title}`、`{artist}`、`{album}`、`{album_artist}`、`{year}`、`{track}`、`{track_pad}`、`{disc}`、`{genre}`、`{quality}`、`{ext}`、`{format}`、`{stem}` |
| `目标目录结构` | 否 | `flat` | `flat`（平铺）、`by_artist`（按歌手建子目录）、`by_artist_album`（按歌手/专辑建子目录） |
| `同时生成并同步同名 .lrc 歌词` | 否 | `true` | 自动匹配时写入 `.lrc` 并随音频一起重命名移动到最终目录 |
| `排除关键词` | 否 | `""` | 选填，逗号分隔，如 `伴奏, Instrumental, Live` |

### 高级配置（默认折叠）

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| `仅保留关键词` | `""` | 多个关键词用逗号分隔，匹配歌名/歌手/专辑 |
| `仅保留序号` / `排除序号` | `""` | 如 `1-10, 15, 20-25` 或 `3, 7-9` |
| `最多提取曲目数` | `100` | `1–500` 整数 |
| `单曲下载连接数` | `4` | `1–16`，覆盖本次批量下载的单曲分段连接数 |
| `优先搜索平台或插件源` | `auto` | 支持 `auto`、`netease`、`qq`、`kugou`、`folium` 或具体 `插件ID` / `插件ID:子源` |
