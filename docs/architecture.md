# MusicDesk 架构

项目规则见 [AGENTS.md](../AGENTS.md)，用户可见流程见 [ui-workflows.md](ui-workflows.md)，歌词/来源细节见 [lyrics-and-sources.md](lyrics-and-sources.md)，工作台动作边界见 [workbench-scripts.md](workbench-scripts.md)。本页描述当前源码，不代表未实现的设计已经交付。

## 技术边界

MusicD 是 Rust 2024 单一 Cargo workspace，应用位于 `apps/musicdesk`，使用 GPUI 构建 Windows x64 桌面程序。当前交付形式为便携 EXE。

| 领域 | 实现 |
| --- | --- |
| UI 与任务 | GPUI 页面和共享组件；Tokio 负责异步任务，文件扫描、标签处理和媒体解码放入 blocking worker。 |
| 音频下载 | Reqwest 流式/分段多连接下载（支持 1–16 自定义连接、2 MB 阈值、ETag 可选与自动回退）、共享队列、命名模板与目录归档、进度、取消、重试与并发限制。 |
| 音频试听 | `audition.rs` 复用 `lyrics::Playback` 提供本地曲库与搜索结果的轻量试听（在线流缓存至临时目录并自动回收；本地曲与歌词工作台直接移交同一 `rodio` 音频流所有权实现零卡顿联动）。 |
| 软件更新 | `update.rs` 参考 `quiet.md` 实现自动/手动检查 GitHub Releases / `update-windows-x64.json` 清单、SHA-256 校验下载与 Windows 便携 EXE 安全替换重启。 |
| 标签 | Lofty 读写常见音频格式；匹配与手动编辑共用字段映射和覆盖规则。 |
| 歌词 | Rust 来源路由和格式解析；支持逐字/逐行、翻译/音译、内嵌或 sidecar 保存及打轴播放。 |
| 来源插件 | QuickJS 在独立应用 worker 中兼容 LX（含 `pdone/lx-music-source` 社区音源）与 Lyrico 协议；软件不内置任何音乐搜索源（原 ChKSz 已转为独立外部插件 `plugins/chksz-music-source.js`）。 |
| 曲库后台 | notify 文件事件、稳定性检查、缓存与恢复扫描；只用于已配置的曲库目录。 |
| 系统集成 | Windows 原生文件对话框、Shell helper（文本/日志无关联时回退 `notepad.exe`）和托盘；Shell 调用与 GPUI 进程隔离。 |
| 歌词工具 | roxmltree 保留和编辑 TTML 结构；rodio 用于歌词预览/打轴与全局轻量试听；FFT 与简繁转换按需执行。 |

曲库索引和工作台使用独立 SQLite 数据库。普通设置、匹配记录和插件目录使用 JSON 等文件。来源密钥、模型服务密钥和插件用户参数保存在系统凭据库。

## 模块地图

路径相对 `apps/musicdesk/src/`：

| 模块 | 职责 |
| --- | --- |
| `main.rs`, `layout.rs`, `ui.rs`, `ordering.rs` | 应用状态、窗口和页面路由；`ui.rs` 提供设计 token（`tokens`/`metrics`）、纯图标与表单控件、页首/状态栏/空状态/排序栏组件及 debug 布局探针；`ordering.rs` 提供可复用单选/Ctrl/Shift 多选、拖拽排序与批量置顶纯逻辑。 |
| `workspace.rs`, `library_workspace.rs`, `tag_workspace.rs`, `preferences.rs` | 搜索/队列、曲库、标签编辑、设置页面。 |
| `overlays.rs` | 模态浮层栈（曲库文件夹/工作台工作文件夹/候选/封面/校准/MatchReport）：唯一顺序来源，Escape 与遮罩点击都关栈顶，页面无关的浮层由根节点 `render_overlays` 统一绘制。 |
| `task.rs` | 可取消任务作用域：代次票根 + 取消令牌，搜索与候选查询用它丢弃过期回传。 |
| `sources.rs` | 来源身份与能力策略：`SourceSet<N>`（`Policy { enabled, priority }`），下载 3 项、标签/歌词各 11 项；旧数组由设置加载时一次性迁移。 |
| `index.rs` | 曲库 SQLite 索引（schema v5）：路径 + (size, mtime) 指纹、元数据 JSON、持久化排序列（`title_key`/`name_lc`/`ext_lc`/`folder` 等）与覆盖索引；`query_path_list` 只返回有序路径，`page` 供首页缓存，FTS 按 `tracks.rowid` 维护。 |
| `edit_journal.rs` | 歌词撤销/重做的区间操作日志（最小 diff），只在 UTF-8 字符边界替换。 |
| `workbench_actions.rs` | 内置步骤执行器注册表（重命名/移动/复制）；动作定义中的声明式实现或脚本决定调用哪个执行器。脚本在 QuickJS 沙箱中计算，返回指令后由宿主校验并落盘。 |
| `domain.rs`, `provider.rs`, `search_order.rs`, `download.rs` | 搜索与下载领域模型（含 `Cow<'static, str>` 动态音质）、插件来源聚合、排序、队列与自定义多连接分段下载。 |
| `audition.rs`, `update.rs` | 全局轻量歌曲试听引擎（本地/在线临时缓冲）与参考 `quiet.md` 的 GitHub Releases 更新检查、校验及自替换启动器。 |
| `matching.rs`, `tag_sources.rs`, `extra_sources.rs`, `plugins/` | 标签/歌词/封面候选、内置来源、插件生命周期与 worker。 |
| `workbench.rs`, `workbench/`, `code_editor.rs` | 工作集与流程模型（`workbench.rs`）、首页/运行历史（`home.rs`）、流程图/列表编辑器（`flow_editor.rs`）、动作库与源码同步（`action_catalog.rs`/`action_source.rs`）、宿主 API（`host_api.rs`）、校验与系统执行（`input_defaults.rs`/`input_validation.rs`/`system_actions.rs`）、执行计划/日志与向导（`run_plan.rs`/`run_view.rs`）、草稿/SQLite 存储（`draft.rs`/`storage.rs`）与 AI 助手（`assistant.rs`）；`code_editor.rs` 提供纯 Rust 零外部语法依赖的 VS Code 风格代码编辑器与只读代码块视图（支持 JS/JSDoc/JSON/通用代码深浅色多色语法高亮、固定行号栏、彩虹括号、括号匹配、`Ctrl+F` 查找、撤销重做、原生 IME 及双轴滚动条）。 |
| `lyrics.rs`, `lyric_workspace.rs`, `lyric_advanced.rs`, `ttml_editor.rs` | 歌词模型、编辑器、TTML 结构和注音编辑。 |
| `lyric_timeline.rs`, `audio_analysis.rs`, `calibration.rs`, `syllables.rs` | 时间轴、波形/频谱、延迟校准、离线英语音节拆分。 |
| `library.rs`, `selection.rs`, `thumbnails.rs`, `watcher.rs` | 音频标签访问（`read_track` 全量 / `read_track_summary` 列表摘要）、列表选择、封面缩略图和曲库变化跟踪。曲库列表不再持有全量元数据：`MusicDesk` 用 `library_paths`（有序路径）+ `library_cache`（最多 600 行的页窗口）+ `library_fallback`（索引不可用时的内存兜底）；可见范围内的缺行显示占位并在后台加载。 |
| `folder_dialog.rs`, `file_actions.rs`, `tray.rs` | 原生目录对话框、打开/定位文件、Windows OLE `CF_HDROP` 外部文件拖出与系统托盘。外部拖出通过单次 `GWLP_WNDPROC` 子类化派发 `WM_APP + 0x71`，保证 `SHDoDragDrop` 在无 GPUI `RefCell` 重入上下文下运行。 |
| `smoke.rs` | 仅 debug 编译的隔离场景与 UI 验收动作。 |

图标通过 `ui.rs` 的嵌入清单打包；新增图标需同时更新清单。依赖及资源许可证记录在 `licenses/`。

## 数据流与行为约定

### 界面视觉层

页面渲染只通过 `ui::tokens` 取颜色、`ui::metrics` 取尺寸（`PRIMARY_H = CONTROL_H = 32` 与 28px 小图标按钮对齐），不在页面里新增十六进制色值或另一套控件高度。所有工作区页面按同一骨架排列：48px 顶栏（页面名）、`page_header`（标题 + 副标题 + 右侧操作）→ 工具栏 → 可滚动内容 → `status_bar`。非必要文字按钮统一为纯图标按钮（`icon_button` / `icon_button_active` / `icon_button_primary` / `icon_button_danger` + 中文 Tooltip），工具栏开关用 `toggle_button` / `icon_button_active`，成组分段用 `control_track` + `track_segment`，单选/多选胶囊用 `choice_chip` / `filter_chip`，布尔控件用 `check_toggle` / `switch`，下拉选择使用 `ui::SelectButton`（及 `SelectButton::icon_only`）；空状态用 `empty_state`；页签/模式/面板过渡由 `ui::TransitionState` 配合 `fade_box`、`fade_panel` 和 `slide_panel` 驱动，受 `AppSettings::animations_enabled` 全局开关控制。竖排内容的可滚动区外层仍需 `flex_1 + min_h_0 + overflow_hidden`，列表行宽显式绑定视口宽度。

### 搜索与下载

软件不内置任何音乐搜索源，搜索与下载由用户导入的兼容 `musicUrl` 插件驱动（未导入时自动隐藏搜索、空下载队列与相关设置）。解析下载链接时在 `plugins::bridge::probe_audio_url` 中前置轻量可用性探测（`Range: bytes=0-15` / `HEAD`），过滤 4xx/5xx 与伪装成音频的 HTML/JSON/XML 响应并回填文件大小，同时驱动进程内 `PluginHealth` 连续失效计数（连续失效 ≥ 3 次在 UI 提醒一键禁用）；搜索后抽检各启用插件首曲可用性并自动隐藏已确认不可播/不可下曲目。下载落盘路径由 `domain::download_relative_path`（模板 + `DownloadFolderMode` 归档，清洗 Windows 非法字符与保留设备名）统一生成，下载队列、`host_api.rs` 与 `workbench/run_plan.rs` 共享同一配置语义；下载成功与后续标签补全失败分开报告。

### 曲库与标签

曲库扫描配置独立于工作台导入。匹配、下载后补全和手动编辑共用字段映射及写入规则。自动匹配只写选择的字段；空候选不清除现有值；“仅空白”在写入前重新读取文件并逐字段判断。歌词写入音频标签时通过 `lyrics::embedded_lrc` 统一转为通用 `[mm:ss.xx]` LRC 并优先使用 `ItemKey::Lyrics`（ID3v2 回落 `USLT`），内部预览与 sidecar 仍保留 TTML/逐字结构。音频文件和歌词 sidecar 不是一个原子事务。扫描器与 UI 共用同一 `LibraryIndex` 句柄；手动改标签、批量自动匹配、外部拖入及清空全部目录均同步更新或清理 SQLite 索引，`LibraryIndex::page` 按库中持久化值恢复 `writable` 与 `has_cover` 标记。

### 歌词

歌词工作台保留预览、逐句/逐词、原文、打轴四个主入口；分组/注音及校准从工具进入。TTML 通过原文区间补丁编辑，格式转换前检查并提示信息损失。`lyrics::playing_line` 按时间轴最新起点与显式/逐字末词边界综合判定（防止无 `end_ms` 的片头逐行介绍在逐字句间奏空隙回跳），试听栏通过 `lyrics::display_line_state` 区分片头与句间/尾奏停留并支持窄窗自动滚动。本地试听与歌词工作台共用同一 `lyrics::Playback` 音频流，支持无损所有权移交与歌词草稿实时同步；播放跟随不得覆盖当前编辑选择或未提交输入。详细格式与字段行为见 [lyrics-and-sources.md](lyrics-and-sources.md)。

### 自动化工作台

`workbench/home.rs` 管理首页、运行历史和共享 AI 抽屉。`flow_editor.rs` 提供带可拖动布局和端口连线的流程图、列表模式和自适应参数表单。`action_catalog.rs` 与 `action_source.rs` 管理动作、快捷片段和 `.mdaction.js` 双向同步。源码编辑和 AI 只读代码块复用纯 Rust `CodeEditorState`。AI 的表格与代码块单独处理横向滚动，动态控件按会话隔离 `ElementId`。`draft.rs`、`storage.rs` 与 `run_plan.rs` 分别管理草稿、SQLite 持久化与执行计划。

流程按 `action.id` 解析动作，动作修改即时对引用流程生效。逐文件和整流程脚本均在独立 `--musicdesk-workbench-action-host` QuickJS worker 中执行。`host_api.rs` 对新增的文件、曲库查询、POST 和进程接口检查动作声明，并收集预览操作明细。文件写入和 POST 在预览中只返回模拟结果，曲库读取使用只读 SQLite 连接。`run_plan.rs` 将预检明细加入权限审查，把已确认的脚本进程调用按步骤绑定至执行授权。worker 超时或取消时由宿主回收。接口限制见 [工作台宿主 API 与脚本契约](workbench-scripts.md)。

`assistant.rs` 通过 `spawn_blocking` 执行 26 个 OpenAI Tool Calling 工具，最多运行 120 轮。除静态校验、运行历史、曲库查询、音频/歌词诊断、单步局部修补（`patch_workflow_step`）、插件来源快照、宿主 API 搜索与目录外，还提供 `verify_action_sandbox` 与 `verify_workflow_sandbox` 真实临时沙箱验证工具，在保存动作时立即执行 QuickJS 语法编译检查并要求端到端试跑通过后再交付。对话按轮记录 `AgentRoundTrace`，支持编辑已发消息，多会话持久化至 `workbench-ai-history.json`。运行记录写入 `workbench-runs.jsonl`，运行视图与助手共享日志解码并兼容旧记录。

`input_validation.rs` 共享动作参数类型、范围、长度和格式规则。动作定义、固定参数、运行表单及绑定解析使用同一套校验。源码面板使用沙箱 worker 编译检查 JavaScript，编译阶段无脚本副作用。`run_plan.rs` 汇总启用步骤的权限和已解析的目标，重建计划时比较审查内容，高风险执行器再次验证当前运行授权。`system_actions.rs` 在 Windows 后台启动外部程序，使用 Job Object 回收超时、取消或退出后的进程树，并分别限制标准输出与标准错误缓冲。电源步骤放在流程末尾，关机和重启由 Windows 管理倒计时，睡眠和注销在应用内倒计时。高风险动作的参数可来自固定值或运行输入，审查时必须确定。后续流程级脚本可接收外部程序输出。

## 配置与系统边界

| 数据 | 存储 |
| --- | --- |
| 普通设置、曲库记录、工作台数据 | `ProjectDirs` 对应的用户数据目录。 |
| API Key、插件参数 | 系统凭据库，不写入普通配置 JSON。 |
| AMLL 索引 | 用户缓存目录，可在刷新失败时沿用旧缓存。 |
| 构建与临时验收 | `target/`、`dist/`，由 Git 忽略。 |

新增设置字段需有默认值和旧配置兼容。Windows 文件选择与 Shell 操作应通过 `folder_dialog` / `file_actions`，避免在 GPUI 事件线程直接调用不兼容的系统接口。异步搜索、候选、封面和文件操作回传时要校验歌曲、路径或查询代次，防止旧结果覆盖新状态。

GPUI 可滚动容器需先受外层 `flex_1 + min_h_0 + overflow_hidden` 约束。长列表使用虚拟化；封面按需解码并限制并发/缓存，远程封面瞬时失败不得永久缓存为 `None`。不要在 render 线程扫描文件、请求网络、写标签或解码图片/音频。

关键实现边界（变更时须守住，详见 [AGENTS.md](../AGENTS.md) 的「已知易回归点」）：
- **双 QuickJS worker 分工**：来源插件（LX/Lyrico）走 `--musicdesk-plugin-host`，工作台脚本动作走 `--musicdesk-workbench-action-host`；两者均要求前置体积校验、超时中断保护与异常退出回收，严禁回归主线程。
- **曲库单句柄与 fallback 隔离**：`MusicDesk` 与 `watcher::Scanner` 共用同一 `LibraryIndex` 句柄；索引可用时外部拖入、改标签、自动匹配与清空目录直接同步 SQLite，绝不向 `library_fallback` 写入单条记录掩盖索引视图。
- **3 源 vs 11 源身份映射与去内置搜索源**：音乐下载搜索完全由插件提供，详情面板按所属插件状态与 `bridge::supported_qualities` 判定（严禁沿用旧内置 3 源开关）；标签/歌词/封面内置 11 源统一使用 `plugins::song_source_key` 与 `plugins::builtin_cover_enabled`，不可混用。
- **单音频流所有权转移**：`AuditionPlayer` 直接持有 `lyrics::Playback`，本地试听与歌词工作台切换时转移所有权并显式同步倍速与音量，杜绝双流重叠与重开卡顿。
- **插件凭据写入读回校验**：插件 `configFields` 由原生表单承载，保存统一走 `plugins::save_plugin_config`（写入+读回校验+脱敏报错），`config_for` 先将非对象旧配置归一为 `{}` 再合并凭据库数据。
- **代码高亮零外部语法依赖**：锁定的 `gpui-component 0.3.1` 未启用 `tree-sitter-languages`，JS/JSDoc/JSON 及代码块高亮统一复用纯 Rust `code_editor::CodeEditorState`，保持 `--locked` 离线可构建与 Release 零警告（测试/夹具辅助项加 `#[cfg(debug_assertions)]`）。

## 关键架构决策

| 日期 | 问题 | 选择 | 原因 | 代价与限制 | 状态 |
| --- | --- | --- | --- | --- | --- |
| 2026-11-27 | 正式面向新用户发布时，内置第三方搜索源存在合规与失效风险 | 移除全部内置音乐搜索源，原 ChKSz 转为外置 `plugins/chksz-music-source.js`，无搜索插件时隐藏搜索/空队列/下载设置 | 软件聚焦曲库、标签、歌词与插件宿主，降低打包维护负担与空壳界面困惑 | 新用户需主动导入兼容 LX/ChKSz 插件才能使用搜索与下载 | 已实施 |
| 2026-11-27 | 本地试听与歌词工作台各自管理 `rodio` 音频流，切换时中断或 `open + seek` 有明显停顿 | `AuditionPlayer` 复用 `lyrics::Playback`，通过所有权直接移交同一音频流 | 零重开延迟、精确保留采样位置与播放/暂停态、由类型系统保证单流互斥 | 仅本地无缓存轨道支持移交；网络试听仍持有临时缓存文件 | 已实施 |
| 2026-11-27 | 部分社区 LX 音源搜索返回死链或 404/HTML/JSON 假链，反复试听/下载浪费时间 | 解析后前置 `Range: bytes=0-15`（回退 `HEAD`）轻探测 + 搜索首曲轻抽检 + `PluginHealth` 连续失效 ≥ 3 次提醒禁用 | 提前过滤伪装错误页并顺带拿到文件大小，把不可用音源显性化给用户一键禁用 | 每次解析增加一次轻量 HTTP 往返；依赖源站对 Range/HEAD 的基本支持 | 已实施 |
| 2026-11-27 | 插件参数仅提供原始 JSON 框且吞掉保存错误，用户配置 ChKSz API Key 极易出错且难定位 | 按 `configFields` 渲染原生表单（含密码遮罩）+ `save_plugin_config` 写入后读回校验并脱敏展示具体错误 | 消除手写 JSON 引号门槛，暴露 Windows 凭据库限制（如 2,560 字节 Blob 上限）与真实故障 | 仍保留可折叠高级 JSON 供无 schema 插件使用；不承诺离线验证在线 Key 有效性 | 已实施 |
| 2026-11-27 | 内置 AI 编写自定义动作和流程常出现运行时报错，用户体验差 | 放宽至 120 轮、`save_action` 即时编译检查，新增 `verify_action_sandbox` / `verify_workflow_sandbox` 隔离试跑自测 | 在交付给用户前暴露脚本语法、输出端口缺失、`$from` 绑定与权限预检问题 | 沙箱使用样例文件与 `dry_run`，不能替代真实在线网络 API 实测 | 已实施 |
| 2026-11-27 | 下载文件命名写死 `{title}-{artist}.{format}`，且队列与工作台各自持有 `DownloadManager` | 引入 `download_filename_template` + `DownloadFolderMode`，并统一注入队列、`host_api.rs` 与 `workbench/run_plan.rs` | 满足常见曲库命名与按歌手/专辑归档需求，保证所有下载入口与预检路径一致 | 命名模板仅限受控字段与 Windows 安全字符清洗，不支持任意脚本表达式 | 已实施 |

## 当前未交付能力

- 工作台导入目录监视、自动/定时触发与动作级系统安全沙箱隔离（QuickJS 当前以独立应用 worker 进程隔离，提供只读/可控宿主能力调用，并非 OS 级沙箱）。
- 完整 Rust 动态来源插件 SDK、所有内置来源迁移和任意协议表单适配。
- macOS/Linux 整套构建和交互验收、系统安装器与发布代码签名。

不要把接口草案、布局探针或在线单次样本写成这些能力已经完成的证据。最新可复现验证与当前交接状态见 [handoff.md](handoff.md)。
