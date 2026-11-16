# MusicDesk 架构

项目规则见 [AGENTS.md](../AGENTS.md)，用户可见流程见 [ui-workflows.md](ui-workflows.md)，歌词/来源细节见 [lyrics-and-sources.md](lyrics-and-sources.md)，工作台动作边界见 [workbench-scripts.md](workbench-scripts.md)。本页描述当前源码，不代表未实现的设计已经交付。

## 技术边界

MusicD 是 Rust 2024 单一 Cargo workspace，应用位于 `apps/musicdesk`，使用 GPUI 构建 Windows x64 桌面程序。当前交付形式为便携 EXE。

| 领域 | 实现 |
| --- | --- |
| UI 与任务 | GPUI 页面和共享组件；Tokio 负责异步任务，文件扫描、标签处理和媒体解码放入 blocking worker。 |
| 音频下载 | Reqwest 流式/分段下载、共享队列、进度、取消、重试与并发限制。 |
| 标签 | Lofty 读写常见音频格式；匹配与手动编辑共用字段映射和覆盖规则。 |
| 歌词 | Rust 来源路由和格式解析；支持逐字/逐行、翻译/音译、内嵌或 sidecar 保存及打轴播放。 |
| 来源插件 | QuickJS 在独立应用 worker 中兼容 LX 与 Lyrico 协议；不是完整 Node.js，也不是 OS 级安全沙箱。 |
| 曲库后台 | notify 文件事件、稳定性检查、缓存与恢复扫描；只用于已配置的曲库目录。 |
| 系统集成 | Windows 原生文件对话框、Shell helper 和托盘；Shell 调用与 GPUI 进程隔离。 |
| 歌词工具 | roxmltree 保留和编辑 TTML 结构；rodio 仅用于歌词预览/打轴；FFT 与简繁转换按需执行。 |

没有数据库。普通设置、匹配记录、插件目录和工作台状态分别使用 JSON 等文件；API Key 与插件用户参数放在系统凭据库。旧 Avalonia 和网页方案不属于当前实现。

## 模块地图

路径相对 `apps/musicdesk/src/`：

| 模块 | 职责 |
| --- | --- |
| `main.rs`, `layout.rs`, `ui.rs` | 应用状态、窗口和页面路由；`ui.rs` 提供设计 token（`tokens`/`metrics`）、共用控件、页首/状态栏/空状态组件和 debug 布局探针。 |
| `workspace.rs`, `library_workspace.rs`, `tag_workspace.rs`, `preferences.rs` | 搜索/队列、曲库、标签编辑、设置页面。 |
| `overlays.rs` | 模态浮层栈（文件夹弹窗/候选/封面/校准/流程编辑器/动作库）：唯一顺序来源，Escape 与遮罩点击都关栈顶，页面无关的浮层由根节点 `render_overlays` 统一绘制。 |
| `task.rs` | 可取消任务作用域：代次票根 + 取消令牌，搜索与候选查询用它丢弃过期回传。 |
| `sources.rs` | 来源身份与能力策略：`SourceSet<N>`（`Policy { enabled, priority }`），下载 3 项、标签/歌词各 11 项；旧数组由设置加载时一次性迁移。 |
| `index.rs` | 曲库 SQLite 索引（schema v5）：路径 + (size, mtime) 指纹、元数据 JSON、持久化排序列（`title_key`/`name_lc`/`ext_lc`/`folder` 等）与覆盖索引；`query_path_list` 只返回有序路径，`page` 供首页缓存，FTS 按 `tracks.rowid` 维护。 |
| `edit_journal.rs` | 歌词撤销/重做的区间操作日志（最小 diff），只在 UTF-8 字符边界替换。 |
| `workbench_actions.rs` | 内置步骤执行器注册表（重命名/移动/复制）；动作定义中的声明式实现或脚本决定调用哪个执行器。脚本在 QuickJS 沙箱中计算，返回指令后由宿主校验并落盘。 |
| `domain.rs`, `provider.rs`, `search_order.rs`, `download.rs` | 搜索与下载领域模型、来源调用、排序、队列与文件下载。 |
| `matching.rs`, `tag_sources.rs`, `extra_sources.rs`, `plugins/` | 标签/歌词/封面候选、内置来源、插件生命周期与 worker。 |
| `workbench.rs` | 工作集、流程和动作定义、导入导出、预览编排、`workbench-runs.jsonl` 执行记录。 |
| `lyrics.rs`, `lyric_workspace.rs`, `lyric_advanced.rs`, `ttml_editor.rs` | 歌词模型、编辑器、TTML 结构和注音编辑。 |
| `lyric_timeline.rs`, `audio_analysis.rs`, `calibration.rs`, `syllables.rs` | 时间轴、波形/频谱、延迟校准、离线英语音节拆分。 |
| `library.rs`, `selection.rs`, `thumbnails.rs`, `watcher.rs` | 音频标签访问（`read_track` 全量 / `read_track_summary` 列表摘要）、列表选择、封面缩略图和曲库变化跟踪。曲库列表不再持有全量元数据：`MusicDesk` 用 `library_paths`（有序路径）+ `library_cache`（最多 600 行的页窗口）+ `library_fallback`（索引不可用时的内存兜底）；可见范围内的缺行显示占位并在后台加载。 |
| `folder_dialog.rs`, `file_actions.rs`, `tray.rs` | 原生目录对话框、打开/定位文件和系统托盘。 |
| `smoke.rs` | 仅 debug 编译的隔离场景与 UI 验收动作。 |

图标通过 `ui.rs` 的嵌入清单打包；新增图标需同时更新清单。依赖及资源许可证记录在 `licenses/`。

## 数据流与行为约定

### 界面视觉层

页面渲染只通过 `ui::tokens` 取颜色、`ui::metrics` 取尺寸，不在页面里新增十六进制色值或另一套控件高度。所有工作区页面按同一骨架排列：48px 顶栏（页面名）、`page_header`（标题 + 副标题 + 右侧操作）、工具栏、可滚动内容、`status_bar`。开关类图标按钮用 `toggle_button`，成组放进 `control_track`，文字分段用 `track_segment`；空状态用 `empty_state`。竖排内容的可滚动区外层仍需 `flex_1 + min_h_0 + overflow_hidden`，列表行宽显式绑定视口宽度。

### 搜索与下载

搜索来源按能力配置和排序。音质有效性来自来源解析结果；文件大小独立查询，未知大小不阻塞已确认的下载。下载任务通过共享队列执行，完成后按用户设置补全标签、歌词或封面。下载成功与后续标签补全失败分开报告。

### 曲库与标签

曲库扫描配置独立于工作台导入。匹配、下载后补全和手动编辑共用字段映射及写入规则。自动匹配只写选择的字段；空候选不清除现有值；“仅空白”在写入前重新读取文件并逐字段判断。音频文件和歌词 sidecar 不是一个原子事务。

### 歌词

歌词工作台保留预览、逐句/逐词、原文、打轴四个主入口；分组/注音及校准从工具进入。TTML 通过原文区间补丁编辑，格式转换前检查并提示信息损失。播放跟随不得覆盖当前编辑选择或未提交输入。详细格式与字段行为见 [lyrics-and-sources.md](lyrics-and-sources.md)。

### 自动化工作台

工作台导入音频/歌词生成文件快照，不监听导入目录。流程是顺序步骤；每条步骤的目标由动作定义（重命名模板/移动/复制）或脚本返回的指令决定。执行前重建计划并检查路径、批内重复目标、已有目标与并发冲突；写入采用禁止覆盖的创建方式。

动作定义保存在 `actions.json`，流程保存在 `workbench.json`，加载时兼容旧流程内嵌动作。自定义动作可以是声明式实现（模板）或 QuickJS 脚本；脚本在无文件/网络能力的沙箱中按文件运行，返回 `rename/copy/move/skip` 指令，路径校验、预览与落盘全部由宿主完成。内置动作的执行代码由 Rust 提供，动作库只能编辑名称、目标和参数元数据并恢复默认。目录监视、自动触发、逐文件进度/取消与运行历史界面未实现；每次执行写 `workbench-runs.jsonl`。详见 [workbench-scripts.md](workbench-scripts.md)。

## 配置与系统边界

| 数据 | 存储 |
| --- | --- |
| 普通设置、曲库记录、工作台数据 | `ProjectDirs` 对应的用户数据目录。 |
| API Key、插件参数 | 系统凭据库，不写入普通配置 JSON。 |
| AMLL 索引 | 用户缓存目录，可在刷新失败时沿用旧缓存。 |
| 构建与临时验收 | `target/`、`dist/`，由 Git 忽略。 |

新增设置字段需有默认值和旧配置兼容。Windows 文件选择与 Shell 操作应通过 `folder_dialog` / `file_actions`，避免在 GPUI 事件线程直接调用不兼容的系统接口。异步搜索、候选、封面和文件操作回传时要校验歌曲、路径或查询代次，防止旧结果覆盖新状态。

GPUI 可滚动容器需先受外层 `flex_1 + min_h_0 + overflow_hidden` 约束。长列表使用虚拟化；封面按需解码并限制并发/缓存。不要在 render 线程扫描文件、请求网络、写标签或解码图片/音频。

## 当前未交付能力

- 工作台导入目录监视、自动/定时触发、动作级权限宿主、逐对象进度/取消与运行历史界面；脚本动作当前按文件各起一个宿主进程。
- 完整 Rust 动态来源插件 SDK、所有内置来源迁移和任意协议表单适配。
- macOS/Linux 整套构建和交互验收、安装器、发布签名与应用自动更新。

不要把接口草案、布局探针或在线单次样本写成这些能力已经完成的证据。最新可复现验证与当前交接状态见 [handoff.md](handoff.md)。
