# MusicDesk 架构

用户可见流程见 [ui-workflows.md](ui-workflows.md)，歌词/来源细节见 [lyrics-and-sources.md](lyrics-and-sources.md)，工作台动作边界见 [workbench-scripts.md](workbench-scripts.md)。本页描述当前源码，不代表未实现的设计已经交付。

## 技术边界

MusicD 是 Rust 2024 单一 Cargo workspace，应用位于 `apps/musicdesk`，使用 GPUI 0.3.0 与 gpui-component 1.0.0。GPUI、Windows 后端、D3D11 renderer 和组件库通过 `vendor/` 本地补丁固定，`gpui_platform::application()` 负责平台启动。发布工作流生成 Windows x64 安装版和便携版，以及 macOS arm64 和 x86_64 的 DMG 和应用压缩包。

| 领域 | 实现 |
| --- | --- |
| UI 与任务 | GPUI 0.3 页面和共享组件；Tokio 负责异步任务，文件扫描、标签处理和媒体解码放入 blocking worker。Windows 窗口通过 `backdrop.rs` 同步 DWM Acrylic/Mica 材质、深浅色和圆角。 |
| 音频下载 | Reqwest 流式/分段多连接下载（支持 1–16 自定义连接、2 MB 阈值、ETag 可选与自动回退）及 `data:audio/*`（上限 192 MiB）协议落盘、共享队列、命名模板与目录归档、进度、取消、重试与并发限制。 |
| 音频试听 | `audition.rs` 在独立 `musicdesk-audio` 线程按 `AppSettings::audio_output_device`（默认或指定输出设备）串行开关 `lyrics::Playback` 与鼓点校准采样流。本地曲库和歌词工作台共用同一音频流，在线试听使用自动回收的临时缓存。 |
| 软件更新 | `update.rs` 解析平台清单并校验下载。`update/ui.rs` 管理检查、取消、进度和重启。Windows 便携版与安装版可按 EXE 指纹使用 WBD1，保留原有完整包路径。macOS 仍下载完整 ZIP。 |
| 标签 | Lofty 读写常见音频格式；匹配与手动编辑共用字段映射和覆盖规则。 |
| 歌词 | Rust 来源路由和格式解析；支持逐字/逐行、翻译/音译、内嵌或 sidecar 保存及打轴播放。 |
| 来源插件 | QuickJS 在独立应用 worker 中兼容 LX（含 `pdone/lx-music-source` 社区音源）、Lyrico 与 Folium 2 音源类 ZIP；Folium 当前映射 `search@1`、`songs@1`、`playback.audio@1`、`lyrics@1`，不加载普通 Folium UI 模组；软件不内置任何音乐搜索源（原 ChKSz 已转为独立外部插件 `plugins/chksz-music-source.js`）。 |
| 曲库后台 | notify 文件事件、稳定性检查、缓存与恢复扫描；只用于已配置的曲库目录。 |
| 系统集成 | Windows 原生文件对话框、Shell helper（文本/日志无关联时回退 `notepad.exe`）和托盘；Shell 调用与 GPUI 进程隔离。 |
| 歌词工具 | roxmltree 保留和编辑 TTML 结构；rodio 用于歌词预览/打轴与全局轻量试听；FFT 与简繁转换按需执行。 |

曲库索引和工作台使用独立 SQLite 数据库。普通设置、匹配记录和插件目录使用 JSON 等文件。来源密钥、模型服务密钥和插件用户参数保存在系统凭据库。

## 模块地图

路径相对 `apps/musicdesk/src/`：

| 模块 | 职责 |
| --- | --- |
| `main.rs`, `layout.rs`, `ordering.rs` | 应用状态、窗口和页面路由，以及可复用的单选、Ctrl/Shift 多选、拖拽排序与批量置顶逻辑。 |
| `ui.rs`, `ui/components.rs`, `ui/overlays.rs`, `ui/motion.rs` | `ui.rs` 为业务页提供统一入口和调试布局探针。组件层定义导航、按钮、表单、选择控件和卡片。浮层与动画模块负责遮罩、提示和过渡。多行表单统一用 `TextareaState`，回车提交的搜索框、数字和敏感字段保留单行输入。 |
| `ui/themes.rs`, `ui/tokens.rs`, `preferences/appearance.rs`, `settings.rs` | 主题预设、玻璃表面与原生组件颜色共用当前调色板。外观页修改设置并刷新窗口。拖动滑条时实时预览，最后一次变化后 220 毫秒保存。旧版侧栏开关和不透明度在读取设置时归一化。 |
| `lifecycle.rs`, `tray.rs` | 关窗、菜单退出和托盘退出共用保存和清理逻辑。Windows 沿用原生托盘的打开与退出菜单。隐藏后暂停试听、校准与界面动效，恢复时按现有设置重新启用动效。托盘不可用时正常关窗退出。 |
| `ui/chrome.rs`, `backdrop.rs` | 窗控只提供图标、交互区域和平台映射。Windows 后端管理最大化、还原和可访问性生命周期，`backdrop.rs` 同步 DWM 材质和深浅色。Windows 按版本和系统设置选择 DWM、旧版云母、兼容模糊或纯色。实际结果保存在 `active_backdrop`，预览和渲染均使用该结果，用户设置保留原值。 |
| `workspace.rs`, `library_workspace.rs`, `tag_workspace.rs`, `preferences.rs` | 搜索/队列、曲库、标签编辑、设置页面。 |
| `overlays.rs` | 模态浮层栈（曲库文件夹/工作台工作文件夹/候选/封面/校准/MatchReport）：唯一顺序来源，Escape 与遮罩点击都关栈顶，页面无关的浮层由根节点 `render_overlays` 统一绘制。 |
| `task.rs` | 可取消任务作用域：代次票根 + 取消令牌，搜索与候选查询用它丢弃过期回传。 |
| `sources.rs` | 来源身份与能力策略：`SourceSet<N>`（`Policy { enabled, priority }`），下载 3 项、标签/歌词各 11 项；旧数组由设置加载时一次性迁移。 |
| `index.rs` | 曲库 SQLite 索引（schema v6）。文件指纹与元数据保存在 `tracks`，排序使用持久化列。FTS5 trigram 覆盖完整路径、标题、歌手和专辑，触发器按 `tracks.rowid` 同步增删改。 |
| `edit_journal.rs` | 歌词撤销/重做的区间操作日志（最小 diff），只在 UTF-8 字符边界替换。 |
| `atomic_file.rs`, `version.rs` | `atomic_file::write_atomic` 以同目录临时文件 + `sync_all` + rename 替换设置、外挂歌词与 AI 历史等本地状态；`version` 是更新检查（`is_newer`/`is_valid`）与扩展包、插件、流程导入冲突（`requires_override`）共用的唯一版本排序实现。 |
| `workbench_actions.rs` | 内置步骤执行器注册表（重命名/移动/复制）；动作定义中的声明式实现或脚本决定调用哪个执行器。脚本在 QuickJS 沙箱中计算，返回指令后由宿主校验并落盘。 |
| `domain.rs`, `provider.rs`, `search_order.rs`, `download.rs` | 搜索与下载领域模型（含 `Cow<'static, str>` 动态音质）、插件来源聚合、排序、队列与自定义多连接分段下载。 |
| `audition.rs` | 本地与在线试听共用的音频控制器，管理缓存与单个后台音频流。 |
| `update.rs`, `update/`, `delta.rs`, `examples/delta_gen.rs` | 应用内更新状态、下载与替换、WBD1 单文件编码和恢复。生成器与客户端共享格式和验证逻辑。 |
| `packages/market.rs`, `packages/market_ui.rs` | 按来源缓存目录并校验下载，负责浏览与版本状态，安装交由统一导入流程。 |
| `matching.rs`, `tag_sources.rs`, `extra_sources.rs`, `plugins/` | 标签/歌词/封面候选、内置来源、插件生命周期与 worker。 |
| `packages/` (`backup.rs`, `format.rs`, `manager.rs`, `ui.rs`) | 批量 ZIP 备份、统一扩展包格式（`.mdpkg` / 混合 `.zip` / 第三方与旧格式嗅探）、`packages.json` 归属与修改检测、跨存储原子导入、订阅更新与依赖感知卸载，以及导入、导出与设置界面。 |
| `workbench.rs`, `workbench/`, `code_editor.rs` | 工作集与流程模型（`workbench.rs`）、首页/运行历史（`home.rs`）、流程图/列表编辑器（`flow_editor.rs`）、动作库与源码同步（`action_catalog.rs`/`action_source.rs`）、宿主 API（`host_api.rs`）、校验与系统执行（`input_defaults.rs`/`input_validation.rs`/`system_actions.rs`）、执行计划/日志与向导（`run_plan.rs`/`run_view.rs`）、草稿/SQLite 存储（`draft.rs`/`storage.rs`）与 AI 助手（`assistant.rs`）；`code_editor.rs` 提供纯 Rust 零外部语法依赖的 VS Code 风格代码编辑器与只读代码块视图（支持 JS/JSDoc/JSON/通用代码深浅色多色语法高亮、固定行号栏、彩虹括号、括号匹配、`Ctrl+F` 查找、撤销重做、原生 IME 及双轴滚动条）。 |
| `lyrics.rs`, `lyric_workspace.rs`, `lyric_advanced.rs`, `ttml_editor.rs` | 歌词模型、编辑器、TTML 结构和注音编辑。 |
| `lyric_timeline.rs`, `audio_analysis.rs`, `calibration.rs`, `syllables.rs` | 时间轴、波形/频谱、延迟校准、离线英语音节拆分。 |
| `library.rs`, `selection.rs`, `thumbnails.rs`, `watcher.rs` | 音频标签访问（`read_track` 全量 / `read_track_summary` 列表摘要）、列表选择、封面缩略图和曲库变化跟踪。曲库列表不再持有全量元数据：`MusicDesk` 用 `library_paths`（有序路径）+ `library_cache`（最多 600 行的页窗口）+ `library_fallback`（索引不可用时的内存兜底）；可见范围内的缺行显示占位并在后台加载。 |
| `folder_dialog.rs`, `file_actions.rs` | 原生目录对话框、打开/定位文件、Windows OLE `CF_HDROP` 外部文件拖出。外部拖出通过单次 `GWLP_WNDPROC` 子类化派发 `WM_APP + 0x71`，保证 `SHDoDragDrop` 在无 GPUI `RefCell` 重入上下文下运行。 |
| `smoke.rs` | 仅 debug 编译的隔离场景与 UI 验收动作。 |

图标通过 `ui.rs` 的嵌入清单打包；新增图标需同时更新清单。依赖及资源许可证记录在 `licenses/`。

## 数据流与行为约定

### 界面视觉层

`ui::metrics` 提供 32px 和 28px 两档控件高度。输入框共用 `ui::form_input` 和 `ui::compact_input`，用最小高度和内距协调普通单行输入与自动增长文本框的首行。含标签的表单从上方对齐，工具栏的开关按中心线对齐。隔离调试模式通过 `ui::layout_probe` 原子替换完整测量结果。

曲库的音乐文件夹、工作台的工作文件夹和匹配报告弹窗都有明确的面板高度上限。标题与底栏固定，中间通过 `ui::components::scroll_area` 限制视口，让内容按实际高度排列。滚动回归测试使用长列表，发送 Windows 滚轮消息，核对内容是否到达底部并能回到顶部，同时检查视口边界是否保持不变。

曲库与工作台的分组标题由 `ui::grouped_rows` 在 `uniform_list` 行回调中绘制。GPUI 会先按本帧的内容和视口高度校正滚动位置。回调按首个可见行查找分组，标题离开上沿后复用该行显示标题，只裁剪下一行与标题重叠的内容和鼠标命中区域。这样可保留玻璃背景，避免收起目录或扩大窗口时沿用上一帧的标题。下一组靠近时自然推出前一组。折叠组只绘制普通标题。

点击标题时，`Smooth::hold_group` 停止平滑滚动，滚动距离最多保留到该组起点。列表收缩后，GPUI 再按新范围调整。工作流末尾的拖放区仍通过 `ui::list_viewport` 单独放置。

页面渲染只通过 `ui::tokens` 取颜色、`ui::metrics` 取尺寸（`PRIMARY_H = CONTROL_H = 32` 与 28px 小图标按钮对齐），不在页面里新增十六进制色值或另一套控件高度。所有工作区页面按同一骨架排列：48px 顶栏（页面名）、`page_header`（标题 + 副标题 + 右侧操作）→ 工具栏 → 可滚动内容 → `status_bar`。非必要文字按钮统一为纯图标按钮（`icon_button` / `icon_button_active` / `icon_button_primary` / `icon_button_danger` + 中文 Tooltip），工具栏开关用 `toggle_button` / `icon_button_active`，成组分段用 `control_track` + `track_segment`，单选/多选胶囊用 `choice_chip` / `filter_chip`，布尔控件用 `check_toggle` / `switch`，下拉选择使用 `ui::SelectButton`（及 `SelectButton::icon_only`）；空状态用 `empty_state`；页签/模式/面板过渡由 `ui::TransitionState` 配合 `fade_box`、`fade_panel` 和 `slide_panel` 驱动，受 `AppSettings::animations_enabled` 全局开关控制。竖排内容的可滚动区外层仍需 `flex_1 + min_h_0 + overflow_hidden`，列表行宽显式绑定视口宽度。

### 搜索与下载

软件不内置任何音乐搜索源，搜索与下载由用户导入的兼容 `musicUrl` 插件驱动（未导入时自动隐藏搜索、空下载队列与相关设置）。解析下载链接时在 `plugins::bridge::probe_audio_url` 中前置轻量可用性探测（`Range: bytes=0-15` / `HEAD`），过滤 4xx/5xx 与伪装成音频的 HTML/JSON/XML 响应并回填文件大小，同时驱动进程内 `PluginHealth` 连续失效计数（连续失效 ≥ 3 次在 UI 提醒一键禁用）；搜索后抽检各启用插件首曲可用性并自动隐藏已确认不可播/不可下曲目。下载落盘路径由 `domain::download_relative_path`（模板 + `DownloadFolderMode` 归档，清洗 Windows 非法字符与保留设备名）统一生成，下载队列、`host_api.rs` 与 `workbench/run_plan.rs` 共享同一配置语义；下载成功与后续标签补全失败分开报告。

### 曲库与标签

窗口打开后在 blocking worker 创建索引并迁移，迁移完成前暂存拖入的文件。扫描器与 UI 共用同一 SQLite 句柄。迁移在同一事务中重建全文表和触发器，最后写入 schema 版本。打开失败时继续支持内存曲库。

曲库输入框保留编辑中的文字，停输 180 ms 或按回车时提交查询。渲染签名、内存筛选和索引查询都只读已提交的文字。每次编辑取消上一次查询，任务取得数据库锁后再次检查取消标记，异步结果回传前核对代次。至少三个字符使用 FTS5 短语匹配，短词走 `instr` 字面查找。`%` 与 `_` 按普通字符处理。

曲库目录列表是扫描设置的来源。添加、移除目录或切换自动匹配后，`AppSettings::sync_library_folder_fields` 让兼容字段与首个目录及所有目录的自动匹配开关保持一致。扫描或匹配期间重复请求刷新会合并为一次。扫描结束时如有待处理请求，丢弃旧目录快照并按最新设置重新扫描。匹配期间的请求由现有目录检查任务在空闲时处理。

曲库普通列表和宫格按可见行号计算曲目区间。文件夹分组缓存标题起始行和组内路径索引，通过二分查找定位吸顶标题。路径替换统一走 `set_library_paths`，折叠变化时清空分组缓存。预取只复制未缓存且未在加载的路径。冷启动索引回填和异步排序都检查视图代次，避免旧结果覆盖新筛选。

曲库扫描配置独立于工作台导入。匹配、下载后补全和手动编辑共用字段映射及写入规则。自动匹配只写选择的字段；空候选不清除现有值；“仅空白”在写入前重新读取文件并逐字段判断。歌词写入音频标签时通过 `lyrics::embedded_lrc` 统一转为通用 `[mm:ss.xx]` LRC 并优先使用 `ItemKey::Lyrics`（ID3v2 回落 `USLT`），内部预览与 sidecar 仍保留 TTML/逐字结构。音频文件和歌词 sidecar 不是一个原子事务，但每个 sidecar 文件自身经 `atomic_file::write_atomic` 整体替换。扫描器与 UI 共用同一 `LibraryIndex` 句柄；手动改标签、批量自动匹配、外部拖入及清空全部目录均同步更新或清理 SQLite 索引，`LibraryIndex::page` 按库中持久化值恢复 `writable` 与 `has_cover` 标记。标签源搜索以滑动窗口（`tag_sources::for_each_bounded`）保持最多 4 个并发请求，单个慢源不再让后续来源等待整批结束。

### 歌词

歌词工作台保留预览、逐句/逐词、原文、打轴四个主入口；分组/注音及校准从工具进入。TTML 通过原文区间补丁编辑，格式转换前检查并提示信息损失。`lyrics::playing_line` 按时间轴最新起点与显式/逐字末词边界综合判定（防止无 `end_ms` 的片头逐行介绍在逐字句间奏空隙回跳），试听栏通过 `lyrics::display_line_state` 区分片头与句间/尾奏停留并支持窄窗自动滚动。`lyrics::audition_lines` 为试听生成展示副本，将重复时间的普通歌词归入翻译和罗马音，并保留结构化 TTML 声部。本地试听与歌词工作台共享后台音频流的控制句柄与位置，歌词草稿实时同步。播放跟随不得覆盖当前编辑选择或未提交输入。详细格式与字段行为见 [lyrics-and-sources.md](lyrics-and-sources.md)。

### 自动化工作台

`WorkFileRows` 共享展示行、组标题位置和可见文件顺序，Shift 连选与渲染使用同一份顺序。资产增删、工作台状态替换、折叠、排序变化时重建缓存。按大小或修改时间排序时，后台元数据返回会触发重排。文件大小尚未加载时显示“大小未知”。

`auto_layout.rs` 合并显式边和参数数据引用，将依赖分层并按视口折行。`script_layout.rs` 静态读取动作 `run` 中的参数使用方式。`action_source.rs` 根据这些提示和参数类型计算共享表单网格，由向导、步骤检查器和动作设计器共同渲染。

`workbench/home.rs` 管理首页、运行历史和共享 AI 抽屉。`flow_editor.rs` 提供带可拖动布局和端口连线的流程图、列表模式和自适应参数表单。`action_catalog.rs` 与 `action_source.rs` 管理动作、快捷片段和 `.mdaction.js` 双向同步。源码编辑和 AI 只读代码块复用纯 Rust `CodeEditorState`。AI 的表格与代码块单独处理横向滚动，动态控件按会话隔离 `ElementId`。`draft.rs`、`storage.rs` 与 `run_plan.rs` 分别管理草稿、SQLite 持久化与执行计划。

流程按 `action.id` 解析动作，动作修改即时对引用流程生效。逐文件和整流程脚本均在独立 `--musicdesk-workbench-action-host` QuickJS worker 中执行。`host_api.rs` 对新增的文件、曲库查询、POST 和进程接口检查动作声明，并收集预览操作明细。文件写入和 POST 在预览中只返回模拟结果，曲库读取使用只读 SQLite 连接。`run_plan.rs` 将预检明细加入权限审查，把已确认的脚本进程调用按步骤绑定至执行授权。worker 超时或取消时由宿主回收。接口限制见 [工作台宿主 API 与脚本契约](workbench-scripts.md)。

`assistant.rs` 通过 `spawn_blocking` 执行 26 个 OpenAI Tool Calling 工具，最多运行 120 轮。除静态校验、运行历史、曲库查询、音频/歌词诊断、单步局部修补（`patch_workflow_step`）、插件来源快照、宿主 API 搜索与目录外，还提供 `verify_action_sandbox` 与 `verify_workflow_sandbox` 真实临时沙箱验证工具，在保存动作时立即执行 QuickJS 语法编译检查并要求端到端试跑通过后再交付。对话按轮记录 `AgentRoundTrace`，支持编辑已发消息，多会话持久化至 `workbench-ai-history.json`。运行记录写入 `workbench-runs.jsonl`，运行视图与助手共享日志解码并兼容旧记录。

`input_validation.rs` 共享动作参数类型、范围、长度和格式规则。动作定义、固定参数、运行表单及绑定解析使用同一套校验。源码面板使用沙箱 worker 编译检查 JavaScript，编译阶段无脚本副作用。`run_plan.rs` 汇总启用步骤的权限和已解析的目标，重建计划时比较审查内容，高风险执行器再次验证当前运行授权。`system_actions.rs` 在 Windows 后台启动外部程序，使用 Job Object 回收超时、取消或退出后的进程树，并分别限制标准输出与标准错误缓冲。电源步骤放在流程末尾，关机和重启由 Windows 管理倒计时，睡眠和注销在应用内倒计时。高风险动作的参数可来自固定值或运行输入，审查时必须确定。后续流程级脚本可接收外部程序输出。

下载阶段与逐曲处理使用独立的有界并发。音频落盘后即进入文件步骤，单个文件依次执行匹配、脚本与文件操作。依赖匹配新标签的目标在实际写入前重新计算并检查冲突。固定目标和已知外挂歌词在预检时提前检查，运行时仍以独占创建阻止覆盖。下载后的原生系统动作在外层执行计划中继续沿用已确认授权。

### Lyrico 来源宿主

`plugins/lyrico.rs` 分别校验回调 API 和宿主 API，解析配置语言资源及订阅目录。模块源文件以相对路径写入 `Plugin.script` 快照。每个 `--musicdesk-plugin-host` 进程在单独的 QuickJS runtime 中用内存加载器解析入口、静态和动态依赖。普通脚本仍用全局函数。两种入口都校验已声明的回调。UI 的 `summaries()` 保留本地化表单，省去脚本、运行时词典和包含文件清单。

`plugins/lyrico_cache.rs` 在调用前生成隔离的缓存快照，成功时合并改变的键。作用域包含插件与包身份、版本、脚本、订阅及配置摘要。缓存有超时和容量限制，不落盘。歌词原始候选另有小型短时缓存，选中时按内容摘要定位，再应用当前歌词偏好。详见[来源文档](lyrics-and-sources.md#lyrico-插件)。

### 扩展分发与版本更新

市场沿用桌面模板的静态 JSON 索引，首次打开才刷新。每个市场地址单独缓存，默认市场另有不含脚本的本地目录。安装任务只复制所需的流程与动作版本，校验大小、SHA-256、内容身份后才进入插件宿主自检和统一导入预览。订阅、自定义名称、启用状态、资产归属与冲突处理仍由原扩展包管理器负责。

应用更新沿用平台清单和 GitHub Releases。Windows 的 `deltas` 是可选字段。客户端对实际运行文件做基准校验，按补丁体积选择可用项，补丁和还原目标分别校验。下载任务取消后不启动回退，迟到结果不能覆盖新任务。安装脚本先在当前程序所在目录暂存并校验哈希，保留旧文件直至新进程通过启动检查。见[分发协议与验收](market-and-updates.md)。

## 配置与系统边界

曲库排序、列表与宫格切换、文件夹分组和侧栏调整统一走 `persist_view_preferences`。连续操作间隔不足 180ms 时合并保存，后台写入仍走原子文件替换。同步保存与后台保存共用写入顺序和写锁，退出、隐藏到托盘时直接保存当前配置，过期后台任务不能覆盖它。纯视图偏好不重配下载和音频。

| 数据 | 存储 |
| --- | --- |
| 普通设置、曲库记录、工作台数据 | `ProjectDirs` 对应的用户数据目录。 |
| 扩展包注册表 | `packages.json`（与 `settings.json` 同级），记录扩展包归属、订阅状态、本地修改基线哈希与上游移除标记。旧 `catalog.json` 插件自动迁移纳入管理，动作和流程独立导出格式保持原样。 |
| API Key、插件参数 | 系统凭据库，不写入普通配置 JSON。 |
| AMLL 索引 | 用户缓存目录，可在刷新失败时沿用旧缓存。 |
| 构建与临时验收 | `target/`、`dist/`，由 Git 忽略。 |

扩展包调度从 `packages.json` 读取订阅地址、自动更新开关和间隔。单插件包在插件详情修改订阅时，通过同一提交更新 `catalog.json` 与 `packages.json`。换地址会让旧地址的在途扩展包更新失效。共享订阅由其所属扩展包统一管理。单插件删除检查现有流程步骤参数中的显式来源引用，包括流程与插件同属一包的情况。确认后一起提交目录和注册表变更，随后清理系统凭据。

批量备份由顶层 `musicdesk-backup.json` 标记格式和版本，按 `packages/*.mdpkg.zip`、`actions/*.mdaction.js`、`workflows/*.mdflow.json` 保存资产。扩展包保留稳定 ID、名称、订阅 URL 和更新策略，动作保留当前版本及历史修订。导出任务读取插件目录快照，不读取系统凭据库。疑似含硬编码凭据的插件自动跳过，含凭据的订阅地址省略并计入报告。写入先完成 ZIP，再经同目录临时文件替换目标。恢复时先提交所选音源和动作，再校验与写入所选流程，允许流程引用来自另一备份分组的动作。独立组不会创建扩展包归属。

新增设置字段需有默认值和旧配置兼容。Windows 文件选择与 Shell 操作应通过 `folder_dialog` / `file_actions`，避免在 GPUI 事件线程直接调用不兼容的系统接口。异步搜索、候选、封面和文件操作回传时要校验歌曲、路径或查询代次，防止旧结果覆盖新状态。

本地状态写入（设置 JSON、外挂 LRC、AI 历史）统一经 `atomic_file::write_atomic`；`plugins::change_catalog`、`packages` 注册表与扫描 ledger 保留各自已有的临时文件 + rename 实现。版本比较只允许 `version.rs`：更新检查使用 `is_newer`/`is_valid`，导入冲突使用 `requires_override`，禁止新增第二套 semver 解析。Release 构建使用 thin LTO、`codegen-units = 1` 与 `strip = "symbols"`，调整 profile 前后都要记录体积与构建耗时。

GPUI 可滚动容器需先受外层 `flex_1 + min_h_0 + overflow_hidden` 约束。长列表使用虚拟化；封面按需解码并限制并发/缓存，远程封面瞬时失败不得永久缓存为 `None`。不要在 render 线程扫描文件、请求网络、写标签或解码图片/音频。

路径覆盖中的 `gpui-component` 纵向 `Scrollable` 在滚动视口处约束水平溢出，内层用 `w_full + min_w_0` 把可用宽度传给列表和卡片。横向与双向模式保留各自滚动方向及共享滚动条句柄。

关键实现边界（变更时须守住，详见 [AGENTS.md](../AGENTS.md) 的「已知易回归点」）：
- **双 QuickJS worker 分工**：来源插件（LX/Lyrico/Folium 音源）走 `--musicdesk-plugin-host`，工作台脚本动作走 `--musicdesk-workbench-action-host`；两者均要求前置体积校验、超时中断保护与异常退出回收，严禁回归主线程。
- **曲库单句柄与 fallback 隔离**：`MusicDesk` 与 `watcher::Scanner` 共用同一 `LibraryIndex` 句柄；索引可用时外部拖入、改标签、自动匹配与清空目录直接同步 SQLite，绝不向 `library_fallback` 写入单条记录掩盖索引视图。
- **3 源 vs 11 源身份映射与去内置搜索源**：音乐下载搜索完全由插件提供，详情面板按所属插件状态与 `bridge::supported_qualities` 判定（严禁沿用旧内置 3 源开关）；标签/歌词/封面内置 11 源统一使用 `plugins::song_source_key` 与 `plugins::builtin_cover_enabled`，不可混用。
- **单音频流与后台加载**：同一个音频线程串行打开、重播和释放 `lyrics::Playback`，GPUI 等待异步结果，并在请求切换后丢弃迟到结果。本地试听进入歌词工作台时复用控制句柄，保持播放位置、音量和暂停状态。
- **插件凭据写入读回校验**：插件 `configFields` 由原生表单承载，保存统一走 `plugins::save_plugin_config`（写入+读回校验+脱敏报错），`config_for` 先将非对象旧配置归一为 `{}` 再合并凭据库数据。
- **代码高亮零外部语法依赖**：锁定的 `gpui-component 1.0.0` 未启用 `tree-sitter-languages`，JS/JSDoc/JSON 及代码块高亮统一复用纯 Rust `code_editor::CodeEditorState`，保持 `--locked` 离线可构建与 Release 零警告（测试/夹具辅助项加 `#[cfg(debug_assertions)]`）。

## 关键架构决策

| 日期 | 问题 | 选择 | 原因 | 代价与限制 | 状态 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-29 | Lyrico 同时存在普通脚本和模块入口 | 使用现有 QuickJS 的内存模块加载器，导入和导出保存完整相对路径 | 支持循环依赖、动态加载和顶层等待，不需要授予文件系统访问权限 | 单模块最多 1 MiB，模块源码合计最多 5 MiB，宿主及回调协议上限各为 5 | 已实现 |
| 2026-12-27 | 大曲库输入和首次迁移影响交互 | 后台迁移、输入防抖、路径和标签统一建 trigram 索引 | 避免重绘触发重复查询，路径匹配无需额外扫描 | 首次升级要重建索引。少于三个字符的查询仍需扫描 | 已实现 |
| 2026-12-27 | 增量包不适配重打包或修改过的 EXE | 模板 WBD1 限定单文件，以版本和实际哈希筛选，保留完整包 | 让安装版和便携版共用补丁并保持旧清单兼容 | 仅 Windows x64，安装附件变更需完整安装 | 已实现 |
| 2026-12-27 | 市场导入可能绕过原有策略 | 市场只分发自包含扩展，校验后复用预览和提交 | 统一处理订阅、冲突、回滚和卸载 | 缓存只供浏览，安装仍需网络 | 已实现 |
| 2026-12-24 | 静止窗口仍持续按显示器刷新率请求绘制 | 同步模板的 Windows `FrameDemand`。帧请求合并唤醒，保留三次后续刷新和 250 ms 空闲检查 | 减少静止时的调度，同时让输入、惯性滚动和设备变化能恢复刷新 | 时长是调度参数，实际占用取决于活动任务与驱动。详见 [vendor 补丁](../vendor/README.md) | 已实施 |
| 2026-12-20 | 自绘标题栏最大化覆盖任务栏，普通窗口重启后逐次变大 | Windows 后端在测量普通窗口前应用无标题栏样式，最大化按显示器 `rcWork` 计算客户区。关闭窗口前释放 AccessKit 适配器 | 保持原生最大化状态和普通窗口尺寸，避免销毁后的窗口句柄被继续查询 | 同步上游 Windows 后端时需保留本地补丁。在不同缩放下按物理客户区验收 | 已实施 |
| 2026-12-20 | 各页面分散定义颜色、按钮、弹窗和表单 | 跟随 `gpui-desktop-starter` 和 WindowBridge，把主题、组件、窗控与外观设置拆分。业务页只组合控件并绑定行为 | 同一处改动可覆盖多页，换肤时输入框、菜单和浮层同步刷新 | 仅侧栏和纯色模式保持主画布及其弹窗不透明 | 已实施 |
| 2026-12-18 | 模板升级后输入、滚动、弹出菜单和启动 API 不再兼容 | 同步 GPUI 0.3.0 与 gpui-component 1.0.0 补丁，改用 `gpui_platform::application()`，迁移窗口、滚动和输入调用 | 与模板保持同一运行时和 CI 依赖 | 需要随上游维护本地补丁和业务兼容入口 | 已实施 |
| 2026-11-27 | 正式面向新用户发布时，内置第三方搜索源存在合规与失效风险 | 移除全部内置音乐搜索源，原 ChKSz 转为外置 `plugins/chksz-music-source.js`，无搜索插件时隐藏搜索/空队列/下载设置 | 软件聚焦曲库、标签、歌词与插件宿主，降低打包维护负担与空壳界面困惑 | 新用户需主动导入兼容 LX/ChKSz 插件才能使用搜索与下载 | 已实施 |
| 2026-12-01 | 界面线程同步打开音频文件与系统设备，关闭音频流还会等待 WASAPI 线程 | 独立音频线程串行管理 `lyrics::Playback`，试听栏和歌词工作台共享控制句柄 | 设备初始化、解码初始化和释放音频流时界面仍可响应 | 音频打开超过 15 秒时提示超时。驱动调用只能等待系统自身返回 | 已实施 |
| 2026-12-02 | 便携版 Release 未启用 LTO 且保留符号表，分发体积偏大 | `[profile.release]` 使用 thin LTO、`codegen-units = 1`、`strip = "symbols"` | 跨 crate 优化与去符号降低体积，不改变 panic 展开语义与运行时行为 | 全量 Release 构建约 18–19 分钟；调整 profile 需重新记录体积与构建耗时 | 已实施 |
| 2026-11-27 | 部分社区 LX 音源搜索返回死链或 404/HTML/JSON 假链，反复试听/下载浪费时间 | 解析后前置 `Range: bytes=0-15`（回退 `HEAD`）轻探测 + 搜索首曲轻抽检 + `PluginHealth` 连续失效 ≥ 3 次提醒禁用 | 提前过滤伪装错误页并顺带拿到文件大小，把不可用音源显性化给用户一键禁用 | 每次解析增加一次轻量 HTTP 往返；依赖源站对 Range/HEAD 的基本支持 | 已实施 |
| 2026-11-27 | 插件参数仅提供原始 JSON 框且吞掉保存错误，用户配置 ChKSz API Key 极易出错且难定位 | 按 `configFields` 渲染原生表单（含密码遮罩）+ `save_plugin_config` 写入后读回校验并脱敏展示具体错误 | 消除手写 JSON 引号门槛，暴露 Windows 凭据库限制（如 2,560 字节 Blob 上限）与真实故障 | 仍保留可折叠高级 JSON 供无 schema 插件使用；不承诺离线验证在线 Key 有效性 | 已实施 |
| 2026-11-29 | 音源插件、动作与流程格式及导入入口分散，不支持组合包与跟随订阅更新，且表单配置项过多影响日常使用 | 新增 `.mdpkg` 统一格式与 `packages/` 引擎（独立 `packages.json` 追踪归属、订阅冲突与卸载依赖）、顶栏统一导入入口、设置「插件」改名「扩展包」，并在工作台/设置/导入引入可折叠「高级配置」分级 | 统一所有扩展资产的导入、订阅更新与安全卸载，兼容历史与第三方格式，保持主界面简洁并在出错时自动展开高级项 | 历史 `catalog.json` 需通过启动/打开页自动同步迁移；订阅默认不静默覆盖用户本地编辑，需手动决定覆盖或脱离管理 | 已实施 |
| 2026-11-27 | 内置 AI 编写自定义动作和流程常出现运行时报错，用户体验差 | 放宽至 120 轮、`save_action` 即时编译检查，新增 `verify_action_sandbox` / `verify_workflow_sandbox` 隔离试跑自测 | 在交付给用户前暴露脚本语法、输出端口缺失、`$from` 绑定与权限预检问题 | 沙箱使用样例文件与 `dry_run`，不能替代真实在线网络 API 实测 | 已实施 |
| 2026-11-27 | 下载文件命名写死 `{title}-{artist}.{format}`，且队列与工作台各自持有 `DownloadManager` | 引入 `download_filename_template` + `DownloadFolderMode`，并统一注入队列、`host_api.rs` 与 `workbench/run_plan.rs` | 满足常见曲库命名与按歌手/专辑归档需求，保证所有下载入口与预检路径一致 | 命名模板仅限受控字段与 Windows 安全字符清洗，不支持任意脚本表达式 | 已实施 |

| 2026-12-03 | 工作台脚本仅有独立进程隔离、缺少 OS 级安全沙箱与目录/定时自动触发，且来源扩展仅支持 JS 引擎 | 阶段一新增 `workbench/os_sandbox.rs`（Windows Job Object / macOS Seatbelt）与 `workbench/triggers.rs`（目录监视、防循环账本与定时触发）；阶段二新增 `crates/musicdesk-plugin-sdk`（C-ABI 动态库 + stdio JSON-RPC 双形态）、`plugins/native.rs`、`plugins/builtin_registry.rs`（11 内置源统一描述符/注册表）与 `plugins/http_adapter.rs`（声明式 HTTP/JSONPath 协议引擎与设置页实时测试）；同步重构应用内更新 UI 对齐 `quiet.md` 并修复重启更新卡死 | 零新增外部依赖保持 `--locked` 离线可构建；同时补齐 OS 沙箱、自动触发、原生插件、声明式 HTTP 协议源与可靠自更新闭环 | 扩展包批量导出目前对原生二进制和自定义 HTTP 规格仍保持最小兼容；商业代码签名与 Linux 验收仍待后续 | 已实施 |

## 当前未交付能力

- Linux 整套构建和交互验收、Windows/Apple 商业发布代码签名与公证证书。
- 声明式 HTTP 协议源的可视化表单新建向导与扩展包 ZIP 内原生二进制/HTTP 规格双向打包（当前支持 JSON 文件导入、设置页表单配置与实时端点测试）。

不要把接口草案、布局探针或在线单次样本写成这些能力已经完成的证据。最新可复现验证与当前交接状态见 [handoff.md](handoff.md)。
