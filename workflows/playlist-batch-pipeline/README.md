# 歌单链接批量下载、匹配与归档（工作台动作与流程包）

本目录为 MusicDesk 自动化工作台设计并打磨的首个完整自动化流程包，实现从**歌单网页链接**到**曲目筛选、多线程分段下载、并发标签歌词封面匹配、自定义命名与文件夹归档**的全链路处理。

## 文件清单

| 文件 | 用途 | 导入入口 |
| --- | --- | --- |
| [playlist-batch-pipeline.mdflow.json](playlist-batch-pipeline.mdflow.json) | 完整流程包（含流程编排 + 3 个自定义动作） | 工作台首页右上角「导入流程」 |
| [playlist-batch-actions.mdactions.json](playlist-batch-actions.mdactions.json) | 3 个可复用自定义动作批量包（保留分组与 `target`） | 动作库右上角「导入动作」 |
| [actions/user.playlist_extract_pro.mdaction.js](actions/user.playlist_extract_pro.mdaction.js) | 动作 1：歌单链接智能解析 | 单文件源码参考 |
| [actions/user.playlist_select_tracks.mdaction.js](actions/user.playlist_select_tracks.mdaction.js) | 动作 2：歌单曲目筛选与勾选（默认全选） | 单文件源码参考 |
| [actions/user.rename_and_move_track.mdaction.js](actions/user.rename_and_move_track.mdaction.js) | 动作 3：自定义命名与归档移动（含外挂歌词同步） | 单文件源码参考 |
| [SOFTWARE_FEEDBACK.md](SOFTWARE_FEEDBACK.md) | 本次设计过程中发现的软件现存问题与改进建议清单 | 提交给软件开发 |

> [!TIP]
> 导入建议：直接通过工作台首页的「导入流程」导入 [playlist-batch-pipeline.mdflow.json](playlist-batch-pipeline.mdflow.json) 即可一键安装流程及全部依赖动作；若只需单独复用动作，请导入 [playlist-batch-actions.mdactions.json](playlist-batch-actions.mdactions.json)（`.mdactions.json` 可完整保留 `playlist` 目标类型与分组）。

---

## 流程架构与并行流水线设计

```text
[1. 歌单链接智能解析]  (user.playlist_extract_pro)
         │  outputs.tracks (JSON)
         ▼
[2. 歌单曲目筛选勾选]  (user.playlist_select_tracks · 默认全选)
         │  outputs.tracks (JSON)
         ▼
[3. 批量并发分段下载]  (musicdesk.download_tracks · 8 曲并发 × 设置内 1–16 连接分段下载)
         │  downloaded_paths -> 暂存目录 {target_dir}/_musicdesk_staging
         ▼
[4. 并发自动标签匹配]  (musicdesk.auto_match · 8 线程并发写入标签、内嵌/LRC 歌词与封面)
         │  就地补全全部 22 项元数据，确保下游拿到完整标签
         ▼
[5. 自定义命名与归档]  (user.rename_and_move_track · 8 组 QuickJS 并行批处理)
            └─ 读取新标签按自定义模板重命名 + 原子移动至目标目录 + 同步移动 .lrc/.ttml
```

### 为什么这样设计最稳且最快？

1. **绕开 QuickJS 30 秒单步超时**：批量下载与批量自动匹配采用工作台原生执行器（`musicdesk.download_tracks` 与 `musicdesk.auto_match`），不受 QuickJS worker 28/30 秒超时限制，大歌单也能稳定跑完并展示实时进度 `completed / total`。
2. **三重并发加速**：
   - 下载阶段：每步并发 `8` 首（可在流程图右侧调整 `1–32`），每首自动启用设置里的多连接分段下载（推荐在「设置 → 下载」中将单曲连接数设为 `4–8`）。
   - 匹配阶段：多线程并发请求标签、歌词与封面来源并写入音频。
   - 整理阶段：工作台自动将文件分块派发给多个常驻 QuickJS worker 并行完成重命名、冲突处理与同盘原子移动（`MoveFileExW`）。
3. **先匹配标签、再命名移动**：确保 `{artist}`、`{title}`、`{album}`、`{year}`、`{track_pad}`、`{quality}` 等模板变量读取的是刚匹配补全后的完整元数据，而不是下载源自带的残缺名字；同时连同同名 `.lrc` / `.ttml` 歌词一起同步重命名并移动。

---

## 运行参数说明

| 参数 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `歌单网页链接 / 分享文案 / 本地路径` | 是 | — | 支持网易云/QQ音乐公开歌单链接、`163cn.tv` 等分享文案、或本地 `.txt` / `.m3u` |
| `最终保存文件夹` | 是 | — | 整理完成后的音频与外挂歌词最终存放目录（下载暂存在其下的 `_musicdesk_staging`） |
| `自定义下载文件名模板` | 否 | `{artist} - {title}` | 支持 `{title}`、`{artist}`、`{album}`、`{album_artist}`、`{year}`、`{track}`、`{track_pad}`、`{disc}`、`{genre}`、`{quality}`、`{ext}`、`{format}`、`{stem}` |
| `目标目录结构` | 否 | `flat` | `flat`（平铺）、`by_artist`（按歌手建子目录）、`by_artist_album`（按歌手/专辑建子目录） |
| `期望下载音质` | 是 | `lossless` | 支持 `jymaster`、`hires`、`lossless`、`320k`、`128k`（不可用时自动降档） |
| `优先搜索平台` | 否 | `auto` | `auto`（全部启用插件聚合）、`netease`、`qq`、`kugou` |
| `默认全选歌单曲目` | 否 | `true` | 默认全选提取出的所有歌曲 |
| `仅保留序号` | 否 | `""` | 选填，如 `1-10, 15, 20-25`（填了则只保留这些序号） |
| `排除序号` | 否 | `""` | 选填，如 `3, 7-9`（适合默认全选后剔除个别曲目） |
| `排除关键词` | 否 | `""` | 选填，逗号分隔，如 `伴奏, Instrumental, Live` |
| `最多提取曲目数` | 否 | `100` | `1–500` 整数 |
| `标签写入策略` | 是 | `blank_only` | `blank_only`（仅补全空白字段）或 `overwrite_all`（覆盖已有标签） |
| `同时生成并同步同名 .lrc 歌词` | 否 | `true` | 自动匹配时写入 `.lrc` 并随音频一起重命名移动到最终目录 |

---

## 使用前前置条件与当前软件限制

1. **音乐搜索源插件**：MusicDesk 本体不内置音乐搜索源，运行前请先在「设置 → 插件」导入并启用至少一个 `musicUrl` 插件（如仓库自带的 `plugins/chksz-music-source.js` 或兼容 LX 音源）及相应凭据。
2. **多连接数配置**：当前 `musicdesk.download_tracks` 复用「设置 → 下载 → 分段下载连接数（1–16）」全局配置，建议运行前在设置中调至 `4–8`。
3. **关于“勾选部分歌曲”的当前限制**：工作台运行弹窗目前不支持在步骤 1 解析完成后动态弹出复选框列表，因此本流程先以「默认全选 + 序号/关键词筛选 + 可选 `[x]` 勾选清单文件」作为现阶段可运行方案；相关交互需求已记录在 [SOFTWARE_FEEDBACK.md](SOFTWARE_FEEDBACK.md) 中供软件侧补齐。
