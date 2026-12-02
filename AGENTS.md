# MusicD 项目协作与交接规则

适用范围：本仓库。最后核对：2026-12-02。

## 先读什么

本文件是项目级指令的唯一维护入口，文件名使用工具可自动识别的 `AGENTS.md`。不再另建重复正文的 Agent.md 或 CLAUDE.md；若以后需要兼容入口，只链接本文件。

按当前任务读取，不必每次加载所有历史：

| 文件 | 职责 |
| --- | --- |
| [docs/architecture.md](docs/architecture.md) | 当前架构、模块边界、数据流、行为约定、架构决策和未实现能力 |
| [docs/handoff.md](docs/handoff.md) | 当前代码基线、验证证据、限制和接手步骤；交接前必读 |
| [docs/lyrics-and-sources.md](docs/lyrics-and-sources.md) | 标签字段、来源能力、歌词工作台和明确限制 |
| [docs/ui-workflows.md](docs/ui-workflows.md) | 当前搜索、曲库、工作台和歌词界面行为 |
| [docs/architecture.md](docs/architecture.md) 的“自动化工作台” | 当前工作台的数据流、文件执行边界和未接入能力 |
| [docs/workbench-scripts.md](docs/workbench-scripts.md) | 已实现的流程/动作模型、脚本沙箱契约与执行边界 |
| [README.md](README.md) | 面向使用者的功能与启动说明 |
| [.github/workflows/release.yml](.github/workflows/release.yml) | 实际生效的多平台 CI、打包脚本与标签发布流程（Windows / macOS） |

当前用户指令优先于本文件与历史决策。项目事实必须结合源码、工作区状态和实际验证；文档与源码不一致时，定位差异并修正文档，不把“原计划”当作“已完成”。

## 产品方向与已确定选择

- 仓库名 MusicD，程序/包名 MusicDesk / musicdesk。
- 当前唯一有效实现为 Rust + GPUI，Windows 优先，后续考虑 macOS；重视安装体积、批量处理能力和后台占用。
- 主体是音乐搜索、下载、曲库和标签管理；音频播放服务于歌词预览/打轴以及搜索结果/本地曲库的轻量试听（单流联动、顶部细线拖动进度条、两行逐字动画歌词与循环切歌），目前不扩展成完整本地音乐播放器。
- UI 以 quiet.md 为主要参考：全高玻璃侧栏、顶部集成窗控、收起/展开/拖宽、底部设置入口、系统深浅色、简洁图标和统一组件；应用内更新同样参考 quiet.md（GitHub Releases + SHA-256 校验 + 便携 EXE 安全自替换）。
- 旧网页和 C#/.NET/Avalonia 方案已经被替代。Git 中可能仍有它们的删除记录，不恢复，也不重新引入这些运行时。
- **零内置音乐搜索源**：软件本体不内置任何第三方音乐搜索源（原 ChKSz 搜索源已转为独立外部插件 `plugins/chksz-music-source.js`）；未导入启用任何 `musicUrl` 插件时自动隐藏侧栏「音乐搜索」「下载队列（空时）」及设置中「音乐来源」「下载」，默认进入「本地曲库」。
- 自定义来源通过代码插件扩展。当前有 QuickJS 独立 worker，兼容 LX 下载脚本（适配 `pdone/lx-music-source` 等社区音源）、Lyrico 标签/歌词/封面插件及 Folium 2 音源类 ZIP；Folium 当前仅映射 `search@1`、`songs@1`、`playback.audio@1`、`lyrics@1`，普通 UI 模组和其他能力不运行，清单要求未支持能力时必须拒绝导入。正式 Rust 动态 SDK 与全部内置标签/歌词源迁移仍未实现。兼容范围见 architecture.md，不用配置表单冒充任意 API 适配。

## Antigravity × 本机 `codex exec` 协作工作流

本仓库已定型采用 **Antigravity 主导规划/UI/审查验证 + 本机 `codex exec` 并行执行后端模块** 的轻量协作模式（不再依赖 CCCC 守护进程或 ConPTY 频道）：

1. **职责边界**：
   - **Antigravity（架构 / GPUI UI 与动画 / 集成 / 审查 / 验证 / 打包）**：拆解任务、锁定公共 API 契约、实现 GPUI 视觉/布局/交互/动效，独立审查 Codex diff 并完成最终编译、测试、Release 打包与文档同步。
   - **本机 `codex exec`（后端 / 引擎 / 数据模型 / 插件运行时 / 单元测试）**：按明确授权的文件白名单实现独立后端逻辑与回归测试，禁止越界改动清单外文件与 `Cargo.lock`。
2. **零冲突派发规范**：
   - 派发前将需求、严格文件白名单、向后兼容 API 契约与测试要求写入 UTF-8 临时指令文件（位于对话 `scratch/`），避免多行转义或编码损坏。
   - 在 PowerShell 中设置 UTF-8 输入输出编码后以非交互工作区写沙箱调用：
     `Get-Content -Raw -Encoding UTF8 '<prompt.txt>' | codex exec -C 'd:\Code\Agent\MusicD' -s workspace-write --ephemeral -o '<report.md>' -`
   - 明确指示 Codex 在并行编辑阶段不要抢占 `target/` 跑全量编译，由 Antigravity 审查后统一执行全量验证。
3. **强制审查与独立验证门禁**：
   - Codex 完成后，Antigravity 须核查 `git diff --stat` 与关键源码，确认无越界改动、无依赖变更、向后兼容无破坏，再接入前端调用点。
   - 由 Antigravity 统一运行 `cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`、`cargo test -p musicdesk --locked -j 2`、`cargo build -p musicdesk --locked -j 2` 与 `cargo build -p musicdesk --release --locked -j 2`（要求零告警），并输出新文件名 Release 产物。
4. **文档同步**：交付前按「维护与交接要求」同步更新 `AGENTS.md` 与 `docs/`。

## 代码修改约定

- 中文沟通，先说明影响和结果；改动持续推进到检查、验证及可交付状态，不仅给方案。
- 先检查 `git status --short` 和相关 diff，保护用户及前序任务的改动。若存在未提交修改、未跟踪源码及历史目录删除，不能当作干净起点；最近代码基线见 handoff.md，仍需现场复核 Git 状态。
- 不使用 `git add -A` 扫入无关历史修改；仅在任务授权时提交/推送明确范围，不擅自恢复文件或改远端可见性。
- 使用现有 `ui.rs`、布局组件、选择逻辑和匹配写入入口；避免每个页面各写一套设置、按钮、覆盖策略。
- 不在 GPUI render/事件线程执行网络、整库扫描、音频写入或图片解码；沿用 Tokio、blocking worker 与 `cx.spawn` 回传状态。
- 下载/匹配并发、API 请求上限、图片加载上限不是同一个“线程数”；新增任务沿用共享池，不能为每次设置变更新建一套并发池。
- 正常开发不打印、提交或写入日志中的 API Key。密钥保存在系统凭据库，设置 JSON 不存密钥；离线验收使用隔离配置，真实 Key 查询另按任务范围处理。
- 不强制结束用户运行中的旧版。EXE 被占用时输出新文件名；清楚告诉用户打开哪个版本。
- `target/`、`dist/` 为本地产物，保持 Git 忽略；只清理本次确认属于任务且不再需要的文件。Windows 删除前核对绝对路径，自动审批拒绝后不得换工具绕过。

## 功能与 UI 不变量

- 音质参数使用所选平台原生值；确认不可用的音质直接隐藏。尚未确认/暂时出错不等于不存在，不根据文件大小猜音质。
- 解析音质与获取文件大小解耦；大小未知时显示未知，不阻塞已确认歌曲入队。
- 音频已保存后的标签错误不应把音频下载报告成丢失。下载后补全、批量匹配、新文件匹配共用字段与覆盖规则，并明确报告处理结果。
- 配置匹配仅写选中字段；空候选不清除原值；“仅空白”逐文件逐字段判断，写入前重读；用户明确的手动修改、单独歌词/封面替换按对应操作处理。
- 歌词来源/顺序/格式偏好/翻译/罗马音集中设置；嵌入与 LRC 两个开关独立。逐字歌词重写整句前需要明确转换，改词保留词轴；原文编辑保留扩展数据。
- 当前 MetadataField 为 22 项，来源为 11 项；旧索引保持兼容。增加字段要同步读写、草稿、匹配掩码、来源标记、设置迁移与格式验证，禁止只加输入框。
- 鼓点校准使用真实音频采样时钟，准备 4 拍、采集 16 拍，以中位数/MAD 剔除离群；至少 12 次跟拍才给建议，用户确认后保存补偿，不用 UI 定时器推算拍点。
- 英语音节使用随 EXE 分发的 ISC 连字模式数据；拆分保留文字与原词时间范围，初始时间分配不是声学强制对齐。
- 歌词工作台只保留预览/逐句/原文/打轴四个主入口；逐词字段并入逐句详情，分组/注音与校准走工具入口。播放跟随不更改编辑选中集或未提交输入，双击行/词按音频时间定位；打轴沿用 SPW 的 F/G/H 首/连续/尾行为。
- 插件设置管理安装/订阅/总启停/单项更新；能力页管理使用与优先级，catalog.source_orders 按 musicUrl/searchSongs/getLyrics/searchCovers 分开存。内置源使用 builtin:旧索引，插件用稳定 ID；更新必须保留策略，单项更新不影响同包其他项。UI 用无脚本 summaries，禁止逐帧复制完整脚本库。
- 标签候选与歌词来源设置独立；自动与手动标签候选共用 tag_sources/tag_source_order，匹配度优先、同分按来源顺序。来源管理入口整行可点；保存按钮只有存在可写差异时启用，禁用态须为真正灰色并去除点击行为。
- 歌词居中跟随使用 ListState 的实际视口和行边界；尾部虚拟留白允许尾句居中。不要在 List 的逐行测量闭包内读取 ListState（RefCell 可重入崩溃），所需视口数据在创建 list 前捕获。
- 歌词各模式共用同一个内容框；固定序号/时间/尾列宽度，行高按内容测量（普通短句最小42px），打轴词块自动换行，不能把列表挤宽；模式/宽度/句词轴切换与文档变化后须重测。
- 声部为主唱（左，v1）/对唱（右，v2）互斥选择，背景人声为独立布尔值，可与任一声部同时开启；切换声部不能清除背景人声。
- 插件代码只能在独立 `--musicdesk-plugin-host` worker 中执行；保留内存/栈/时间/网络大小限制与共享并发上限。插件参数存系统凭据库，隔离验收使用独立凭据命名空间；更新失败保留旧版，移除或重新订阅后的旧请求不能恢复来源。
- TTML 分组与注音修改沿用 ttml_editor.rs 的原文区间补丁；跨父节点移动需带上原命名空间，撤销/导入/格式转换后同步当前节点输入。
- TTML 是结构化编辑工作格式；纯平移与逐词细改保留原节点，格式降级先提示损失。保存/导出/Ctrl+S 统一通过时间校验；未提交的有效输入先应用。
- QRC 采用 SPW Lyrics 的 MIT 实现并保留许可；SPW Tag Workbench 为 GPL，仅参考协议与行为。来源凭据由用户提供，不提取其他插件发布凭据。
- 波形/频谱与简繁转换按需在 blocking worker 执行；AMLL 索引在独立后台任务加载，失败不能阻塞其他源。
- 列表/宫格复用选中集、Ctrl/Command+A、Ctrl/Command 增减与 Shift 连选；输入框拥有焦点时全选文本，不能全选曲库。多选时隐藏单曲专属操作。
- 设置行的开关/选择项靠右，字段开关多列换行；来源管理放二级页，避免来源增加后挤满一级设置。
- 最小窗口 820×560 逻辑像素；检查侧栏最大展开时的 500px 主区域。保存/下载底栏固定，内容区域独立滚动，不允许按钮被长内容挤出窗口；含动态芯片的工具栏须允许换行，小窗口下试听栏长歌词启用平滑水平自动滚动而非硬截断。
- **试听栏与歌词工作台规范**：试听进度条置于试听栏顶部边缘（常态极细线，悬停/拖动平滑变粗并浮现圆点，支持任意点击与窗口级拖拽实时预览）；循环按钮与音量按钮使用纯图标（`repeat`/`repeat-1` 与 `volume-2`/`volume-1`/`volume-x`），试听栏平时仅保留纯音量图标（右键可快速静音/取消静音），左键点击在按钮上方居中弹出小巧竖向悬浮音量卡（底部向上填充的竖向滑条 + `+` 拖块 + 百分比 + 下指小三角，无重复底部喇叭图标，支持窗口级 `ResizeUpDown` 拖拽遮罩与滚轮 ±5% 微调，静音恢复记忆上次非零音量）；曲目信息与受限列表标题接入 `ui::overflow_text`（播放/悬停以从容可读速率平滑横向往返滚动并附带完整信息提示）；中央展示两行动画歌词（主行大/副行小，有翻译示「正文+翻译」、无翻译示「当前句+下一句」，支持逐字高亮、切句交替动画与窄窗自动滚动，实测槽宽且不得把第二行压成省略号）；默认循环播放（列表循环/单曲循环）+ 上一首/下一首；本地试听与歌词工作台共用单一 `AuditionPlayer` 音频流，进入歌词工作台播放后试听栏保持常驻显示并双向实时同步进度/播放/倍速/音量/歌词编辑改动。
- **下载命名、并发与多连接**：下载设置提供命名预设、自定义模板、占位符点击插入、`Flat`/`ByArtist`/`ByArtistAlbum` 目录归档与实时路径预览（自动清洗 Windows 非法字符、保留设备名与路径穿越）；支持自定义每曲 1–16 连接分段下载（2 MB 阈值、ETag 可选）、1–32 同时下载/匹配并发及 1–64 工作台全局/单步并行线程数。命名与连接配置须跨下载队列、工作台脚本宿主与内置流程一致生效。
- **插件命名、表单配置、多子音源独立开关与音源健康过滤**：导入 `latest.js`/`index.js`/`source.js`/`main.js`/`plugin.js` 等通用名脚本时自动以 `@name` 或上级目录作为包名，并在插件主列表页直接提供原地重命名；声明 `configFields` 的插件必须渲染原生表单输入（敏感字段默认遮罩并支持显隐切换，保留可折叠高级 JSON），保存须执行系统凭据库写入+读回校验并展示脱敏具体错误；LX 多平台插件（如 ChKSz 及社区 `pdone/lx-music-source` 与任意自定义 `sources` 声明）按 `plugin_id:code` 粒度提供独立子音源开关、优先级排序、搜索筛选与容错解析（持久化于 `disabled_sub_sources`，跨重导/更新自动保留，旧裸 `plugin_id` 排序自动原地展开）。解析音频链接时前置 `Range: bytes=0-15`（回退 `HEAD`）轻探测拒绝 4xx/5xx 与 HTML/JSON 假页面；搜索后按子音源抽检并自动隐藏已确认不可用曲目（可切换查看），连续失效 ≥ 3 次的子音源/音源在搜索页与插件页弹出提醒横幅并提供一键仅禁用该失效子音源。
- **工作台交互与 AI 自测闭环**：点击运行以居中模态弹窗打开运行向导（不切换整页）；动作库多选右键须完整保留多选集合并展示批量菜单；内置 AI 助手支持 120 轮工具调用并配备真实隔离沙箱工具（`verify_action_sandbox` / `verify_workflow_sandbox`），编写动作/流程后先通过编译与沙箱自测再交付。
- 长列表使用虚拟化，封面按需加载并限额缓存；不把整库原始封面长期放入内存。创建时间是文件系统时间，不能标成首次导入时间。
- 工作台与曲库扫描配置分离；未接入目录监视时导入文件夹只能称为快照。工作流执行前重建计划，任何重复或已存在目标都必须阻止覆盖；跨文件并行、单文件内步骤顺序执行。未实现的自定义动作必须显示为未支持，不能空跑或假报成功。
- 歌单下载预览默认全选。重建计划时曲目列表变化须重新确认，显式空曲目列表须跳过下载。逐曲后处理遵守编排顺序，依赖标签的文件操作须在写入前重读并重新检查目标，内置重命名和移动同步处理同名外挂歌词。运行失败卡片提供「复制错误详情」，定位操作按错误步骤是否可用展示。
- quiet.md 的 MIT 代码可复用并保留声明；Lucide 图标保留 ISC 声明。LDDC、Music Tag Web、Picard 等用于协议/行为参考，不能把未审核的 GPL 实现复制到当前 MIT 项目。

新增插件归入导入包，更新保留 package_id/package_name 与能力策略；旧 catalog 字段必须默认迁移。来源页标明包名、插件名和稳定 ID，同名不等于同身份。手动候选分批追加并校验查询代次，首批可选，不等待其他来源；自动匹配仍全局评分。封面尺寸来自原图，render 中不解码，失败不得缓存成永久不可用。

## 已知易回归点

- 歌单预览只显示选中数量，具体勾选集中在「筛选歌曲」二级页。流程级脚本启用 `review_output` 后，后续脚本只接收用户确认的输出。已用于文件或系统预检的字段保持锁定，下载曲目只允许从预检列表选择。
- 流程、动作与来源插件导入使用稳定 ID 和版本比较。更高版本可原位更新。同版本或较低版本存在内容差异时须提供「强制覆盖」。旧流程包缺少 `version` 时按 `1.0.0` 处理。

1. Windows 文件对话框必须经过 `folder_dialog::build(window)`。直接 `rfd.set_parent(window)` 会走 GPUI 未实现的 DisplayHandle 路径，曾导致选择文件夹闪退。
2. Windows 打开/定位文件必须经过 `file_actions` 的隔离 helper。不要把 ShellExecuteW 或可能泵消息的 Shell 调用放回 GPUI 进程；定位使用 PIDL，不能恢复拼接 Explorer /select 参数。
3. GPUI Component Scrollable 自身请求 100% 高度。外部先约束 `flex_1 + min_h_0 + overflow_hidden`，再放滚动内容；编辑滚动内容须铺满实际主区域宽度，避免窄窗口缩成内容宽度。
4. 新图标除了放入 assets，还要注册到 `ui.rs` 的嵌入清单，否则发布版缺图。
5. 异步搜索/候选/封面回传前检查当前歌曲、查询代次或路径，避免旧响应覆盖用户新的选择。
6. GPUI 测试模块避免 `use super::*` 间接引入 GPUI 的 `test` 宏；发生测试宏递归时改为显式导入。
7. `request_animation_frame` 需要绘制上下文，不能直接在滚轮或其它输入回调调用；共享滚动使用 `refresh + on_next_frame`。滚动条置于视口右侧绝对定位容器。后台/隐藏窗口的 `on_next_frame` 不保证触发。验收动作沿用 `smoke.rs` 中的异步事件循环调度并等待完成标记。
8. **浮层触发按钮竞态与溢出**：带 `on_mouse_down_out` 的悬浮面板（来源筛选、右键/筛选浮层等），其触发按钮必须用 `on_mouse_down(MouseButton::Left, ...)` + `cx.stop_propagation()` 切换开关，不可用 `on_click`（否则点击已展开按钮会在 mousedown 关闭、mouseup 重开）；选项浮层须限高并允许纵向滚动（如 `max_h(px(320.)).overflow_y_scroll()`），右键菜单须加 `.snap_to_window_with_margin(...)`。
9. **动态控件与 Markdown `ElementId` 作用域**：会话、步骤或循环内动态生成的 `TextView::markdown`、代码块、表格、多选按钮与工具芯片，其 `ElementId` 必须包含外层唯一作用域（如会话/步骤/参数 ID），禁止仅用局部下标，防止切换会话渲染陈旧或同帧冲突。
10. **拖拽覆盖层、事件冒泡与全局快捷键**：分栏/流程图拖拽覆盖层必须使用 `deferred(...).with_priority(4)` + `.occlude()`，并在 `on_mouse_move` 中遇到 `pressed_button != Some(MouseButton::Left)` 自动复位；子节点端口与按钮须 `cx.stop_propagation()` 防触发父节点拖拽。`SelectLibraryAll`（`Ctrl+A`）与 `CloseSettings`（`Escape`）必须先让位给顶层弹窗、浮层菜单、编辑态及聚焦输入框（含 `CodeEditorState` 与查找框）。
11. **UTF-8 切片与区间补丁安全**：编辑器词法高亮、查找和 XML/TTML 补丁禁止假设单字节字符或把 `to_lowercase()` 字节偏移直接切原串；转义推进按 `char` 边界计算，大小写折叠查找须映射回原文 UTF-8 偏移，区间补丁按起点降序应用时须跳过重叠或嵌套范围（如嵌套 `<p>`）。
12. **语法高亮与离线 `--locked` 约束**：锁定的 `gpui-component 0.3.1` 未启用 `tree-sitter-languages`（默认仅内置 JSON），JS/JSDoc 与代码块高亮走零外部依赖的纯 Rust `code_editor::CodeEditorState`，不要随意改动 `Cargo.lock` 引入需联网拉取的语法包。
13. **曲库 SQLite 共享句柄与 `library_fallback` 边界**：UI 与 `watcher::Scanner` 必须共享同一个 `LibraryIndex` 句柄；外部拖入、手动改标签、批量自动匹配和清空全部文件夹须同步更新/清理索引。`library_fallback` 仅用于索引不可用时的兜底——**索引可用时严禁向 `library_fallback` 写入单条记录**（`refresh_library_view` 见其非空即切换为 fallback 视图，会掩盖整座曲库）；`LibraryIndex::page` 必须读取真实 `writable` 和 `has_cover` 列。
14. **Windows OLE 外部拖出与 Win32 内存/句柄**：`SHDoDragDrop` 模态循环会消耗 mouseup，GPUI 不会收到 `on_mouse_up`；拖出标志 `library_drag_active` 须在 `on_drop` 抑制自拖放并复位，且在 `on_mouse_move` 发现 `pressed_button != Left` 时清除，防止吞掉下一次点击。Win32 COM 实现中 `GlobalLock` 返回 null 须先 `GlobalFree`，`SetWindowLongPtrW` 返回 0 不入 `ORIG_PROCS`，`IEnumFORMATETC::Skip` 用饱和加法防溢出。
15. **去内置搜索源、11 源身份映射与纯插件排序**：下载搜索已不再内置音乐搜索源（全部来自 `musicUrl` 插件），搜索详情与音质列表必须按歌曲所属插件启用态及 `bridge::supported_qualities` 判定，严禁被旧内置 3 源开关 `source_enabled(song.platform)` 误拦截；标签/歌词/封面内置 11 源统一用 `plugins::song_source_key`（不与旧 3 源 `source_filter::song_key` 混用，否则会把 8 个标签源折叠到酷狗），封面筛选看 `plugins::builtin_cover_enabled`；搜索结果统一按 `catalog.source_orders["musicUrl"]` 排序。
16. **歌词时间边界、标签清洗与插件细节**：`parse_time` 须设上限（`<= 86_400_000ms`），平移与词轴均分用 `u128`/`i128` 防溢出；空歌词渲染为 `""`；歌词模式切换遇到时间顺序提示不阻断切页（保存/导出/转换仍严格校验），预览模式忽略 `Delete`/`Backspace`。年份和音轨校验及写入前统一 `trim`，插件年份提取前 4 位数字并把完整日期存 `release_date`；非订阅插件保存参数不得强校验 `plugin_interval`，插件重导保留 `package_id`/`package_name`（旧通用名 `latest.js` 允许被智能包名升级），插件宿主 `http` 回调须用 `.get()` 安全取参。
17. **工作台脚本 worker、真实执行与 AI 工具**：工作台 QuickJS worker 为 `--musicdesk-workbench-action-host`（与来源插件 `--musicdesk-plugin-host` 区分），须前置校验请求体积、启用 28 秒执行中断并用 `ChildGuard` 析构查杀防孤儿进程；真实运行（`dry_run = false`）须同时执行逐文件与整流程自定义脚本步骤，歌单下载/自动匹配读取凭据库 API Key 并透传 `flow_inputs`；AI 工具在 `spawn_blocking` 中运行、设 120 轮上限并将畸形 JSON 参数回传模型，保存动作即跑 QuickJS 语法编译检查，交付前须经 `verify_action_sandbox`/`verify_workflow_sandbox` 试跑校验，草稿拼装失败回滚自定义动作变更；`new_id()` 须结合原子递增序列防紧循环碰撞；`workbench-runs.jsonl` 同时兼容标准与历史字段名。
18. **封面瞬时失败、多目录策略与退出清理**：远程封面瞬时加载失败不得写入 `thumbnail_cache = None`；单目录切换 `auto_match` 后全局 `auto_tag_new_files` 应取全部目录的 `any`；切歌时取消旧 `candidate_scope` 并清空旧候选；最小化到托盘停止校准音频，正常退出须停止播放/校准、取消进行中的下载与匹配并释放托盘。
19. **Release 零警告检查**：仅供 debug 夹具或测试使用的内部函数须标注 `#[cfg(debug_assertions)]` 或 `#[cfg(test)]`，避免 `--all-targets` 无告警而 `cargo build --release` 报 `dead_code`。
20. **混合歌词跳转与间奏防回跳**：`lyrics::playing_line` 不得让无 `end_ms` 的逐行歌词（如片头作曲/作词介绍）在后续有 `end_ms` 的逐字句结束后重新胜出导致闪跳；试听栏必须使用 `lyrics::display_line_state` 区分片头与句间空隙/尾奏，禁止在 `playing_line == None` 时直接回落 `lines[0]`；ELRC/SPL 末词缺结束标记须按句末/下句时间补全，同时保持 TTML 并行声部与主/背景声部优先级。
21. **单音频流统一管理、可配置输出设备与异步鼓点校准**：`AuditionPlayer` 的后台 `musicdesk-audio` 线程串行打开文件/校准采样与设备、初始化解码器并释放 `rodio` 音频流，支持 `AppSettings::audio_output_device`（`None` 为系统默认，设置页异步枚举可用输出设备，指定设备缺失时明确报错不静默回退）；严禁在 GPUI 主线程同步枚举声卡、创建 `Playback` 或析构 `OutputStream`（含鼓点校准 `start_lyric_calibration` 与关闭/取消校准均须通过 `open_samples` 与后台线程释放）。GPUI 保持异步加载（15 秒超时），切歌或停止后丢弃迟到结果。本地试听与歌词工作台共用同一播放控制句柄，`playback_for_local` 仅绑定本地无缓存轨。进入工作台套用 `lyric_speed`、离开复位 `1.0×`，试听栏保持常驻并与工作台进度、播放、音量和歌词编辑双向同步。
22. **插件凭据读写校验、旧空配置与报错脱敏**：插件参数保存统一经 `plugins::save_plugin_config` 执行「写入系统凭据库 + 立即读回校验」，将 `keyring::Error`（含 Windows Credential Blob 2,560 字节限制等）映射为脱敏具体原因展示给用户，禁止吞错成笼统「保存失败」；`config_for` 在旧 `plugin.config` 非 JSON Object（如 `null`）时必须先归一为 `{}` 再合并凭据库字段。
23. **多 `DownloadManager` 命名与连接配置一致性**：UI 队列 `MusicDesk.download_manager`、工作台脚本宿主 `host_api.rs` 与内置流程 `workbench/run_plan.rs` 各自持有下载管理器；新增下载连接数、命名模板或目录归档等设置时必须同步注入所有入口与预检路径预测，避免队列与工作台结果不一致。
24. **Windows 日志打开与社区插件宿主兼容**：Windows 上 `.jsonl`/`.log` 无默认关联会导致 `ShellExecuteW` 返回 `31 (SE_ERR_NOASSOC)`，`file_actions` 对无关联或文本日志须自动回退 `notepad.exe`；`plugins/host.js` 内部变量须包进 IIFE 防与插件顶层 `const cache` 等重声明冲突，导入与执行均剥离 UTF-8 BOM 并仅暴露只读安全空壳 `process`；向 `windows_subsystem = "windows"` 产物验证 `--musicdesk-plugin-host` 时须使用显式关闭 stdin 的子进程调用。
25. **窄窗防挤压与隐藏窗口探针边界**：含动态芯片/按钮的工具栏（如搜索栏出现「已过滤 N 首不可用」、插件包重命名行、下载命名设置）须加 `flex_wrap()` 或自适应宽度夹紧；后台隐藏窗口的 `layout_probe` 不会持续推进 `fade_panel` 过渡帧，验证静态几何时须在隔离配置关闭动效并种入真实插件/歌曲夹具（避免搜索页无插件回退曲库产生假绿结果）。
26. **GPUI `ListState::scroll_to` 禁止负 `offset_in_item` 与回顶抖动防护**：GPUI `List` 仅从 `item_ix` 向下绘制，传入负 `offset_in_item` 会导致当前播放行上方整片空白直到下一行触发重算；远距定位/从试听栏跳转/切换模式须用 `smooth_scroll::safe_anchor_offset` 向上预留若干行且 `offset_in_item = 0`（随后首帧微调居中）；重播回顶或跨越多屏跳转走 `request_snap` 防止逐行测量漂移导致鬼畜抖动，且 `ListState::reset` 恢复 `logical_scroll_top` 前须夹紧非负偏移并停止在途平滑动画。
27. **试听栏副行歌词防省略号坍塌**：试听栏歌词槽外层使用 `flex_col` 拉伸整宽并用 `canvas` 实测可用槽宽；`audition_marquee` 在开启动效或文本未溢出时采用 `flex().justify_center()` + `whitespace_nowrap()`，避免 `.truncate()` 在居中 flex 容器中把第二行歌词压成省略号。
28. **LX 多子音源独立策略与容错**：LX 插件 `sources` 须兼容标准 5 平台与任意自定义键名、混合大小写键名及非对象/无 `musicUrl` 畸形条目；子音源开关存于 `Plugin::disabled_sub_sources` 并在重导与订阅更新时保留；`source_order("musicUrl", &[])` 自动展开子音源并原地迁移旧裸 `plugin_id` 顺序；健康度按 `plugin_id:code` 隔离追踪，禁用失效子音源不得误杀同插件其他正常子音源。
29. **下载后自动匹配禁用误短路插件 JSON ID**：`tag_sources::best` 仅允许真实 `public-tags` 原生非空/非 JSON ID（且非酷狗）跳过搜索，LX 下载曲目（`provider_id == "lx"`，`id` 为 JSON 载荷）、本地曲目（`provider_id == "local"`）及酷狗必须走 `song_search_query` 检索并经 `rank_lyric_candidates` + 最多前 3 条候选用 `has_synchronized_text` 重试，ChKSz 路径仅在提取出真实网易云原生 ID 时直接直查；`matching::candidate_cover` 须过滤空/空白图链、支持 LX 原生 ID 精确匹配与无专辑情况下的 `song_match_score` 评分兜底，并在首张图链返回坏图/HTML 时依次重试候选图片。
30. **竖向音量弹卡拖拽锁、统一选择控件、纯图标按钮与暗色前景色**：竖向音量弹出卡的 `on_mouse_down_out` 在 `audition_volume_dragging == true` 时不得提前关闭卡片；空间受限单行文本优先复用 `ui::overflow_text`（`marquee_offset` 平滑往返滚动），来源筛选弹窗经 `ui::grouped_source_filter_panel` 分组呈现；全应用不再使用外库 `gpui_component::checkbox::Checkbox` 或裸 `ui::segment`——单选使用 `ui::choice_chip`（圆点胶囊）或成对 `ui::control_track` + `ui::track_segment`，多选使用 `ui::filter_chip`（方框复选胶囊），布尔勾选开关使用 `ui::check_toggle` 与 `ui::switch`，下拉触发使用 `ui::SelectButton`；非必要按钮（工具栏、行内动作、展开/收起、密码显隐、复制/打开、定位、搜索、停止、清空、添加等）统一使用 `ui::{icon_button, icon_button_active, icon_button_primary, icon_button_danger}` 配中文 Tooltip（不带冗余文本），仅在关键提交、二次确认或语义易混淆处保留简明文字；强调色底（`ui::tokens::accent()`）上的图标与文字统一使用 `ui::tokens::accent_fg()`（暗色下深字衬浅蓝），禁止硬编码 `rgb(0xffffff)`。
31. **下载补全与手动/工作台自动匹配来源一致性**：`matching::tag_download` 阶段 2 在请求扩展字段或存在空缺基础标签时须走与 `best_candidate` / `auto_match_detailed` 相同的 `searchSongs` 检索（覆盖全部启用内置来源与外部插件，且 `best_candidate` 保持 `EARLY_EXIT_SCORE >= 0.95` 流式早停），`matching::rank` 与 `best_candidate` 共用 `known_artist` / `search_query` / `title_similarity` / `artist_similarity` 归一化逻辑。
32. **长文本表单防截断、换行清洗与 `SingleLine` 输入坑**：`gpui-component 0.3.1` 的 `InputMode::SingleLine` 恒将 `scroll_size.width` 置 0 并把 `offset.x` 夹紧回 `0`，导致长文本超出输入框后无法滚到末尾继续输入（且 `.pattern()`/`.validate()` 仅限 `SingleLine` 带 `debug_assert`）。表单文本输入（动作简介/ID/分组、参数输入、AI 模型配置、插件订阅地址/名称、文件名模板、标签及歌词文本）须统一通过 `ui::wrapped_input`（`AutoGrow` 换行+垂直滚动）并避免外层强行 `.h(32./34.)`（改用 `.min_h`），逻辑单行字段在 `InputEvent::Change` 或读取前经 `ui::normalize_wrapped_single_line` 清洗 `\r`/`\n`；回车触发提交的搜索框保持 `SingleLine`（或监听 `\n` 清洗并触发提交）。
33. **通用排序体系、`SCROLLBAR_GUTTER` 留白与历史清理**：需要排序的列表统一复用 `ordering`（`move_selected_to_top` / `move_selected_step` / `reorder_by_key` / `reorder_to_end` / `apply_list_click`）与 `ui::{OrderDragItem, reorder_tail_drop_zone}`；来源管理页移除顶部批量工具栏、全选按钮与行内左侧复选框，支持整行拖拽及 `Ctrl` / `Shift` / `Ctrl+A` 多选（输入框聚焦时让位文本全选）后的**右键菜单**置顶/批量置顶、上下移与批量启用/关闭（行内控件 `on_mouse_down` `cx.stop_propagation()` 防干扰选择与拖拽）；凡使用 `.scrollable(ScrollbarAxis::Vertical)` 或 `smooth_scroll::vertical_bar` 的滚动容器与列表行必须预留 `ui::metrics::SCROLLBAR_GUTTER`（`18px`+）右侧内边距防止遮挡尾部开关与按钮；工作台 `Proposal`/`ProposedStep` 须识别 `workflow_id` 与 `steps[].enabled` 以完整承接 AI `patch_workflow_step` 工具输出。
34. **统一扩展包（`.mdpkg`）与「一般 / 高级配置」分级规范**：所有导入入口（窗口顶栏窗控左侧 `header-unified-import` 入口，以及保留在设置「扩展包」、动作库、工作台首页的导入按钮）统一打开 `Overlay::UnifiedImport`，支持原生 `.mdpkg`（`.mdpkg.json` / `.mdpkg.zip`）、混合 `.zip` 及历史第三方格式（LX `.js`、Lyrico `.zip`/`catalog.json`、`.mdaction.js`、`.mdactions.json`、`.mdflow.json`）内容嗅探、两阶段预览确认、跨存储原子提交与订阅自动同步；扩展包归属与本地修改哈希保存在与 `settings.json` 同级的 `packages.json`（不污染 `CustomAction`/`Workflow` 导出格式），订阅更新默认不覆盖本地已修改项并标出冲突，删除扩展包或关联动作前须检测外部流程依赖并提示保护或强制删除；表单与设置按「一般 / 高级配置」分级（复用 `ui::advanced_toggle_row` / `ui::advanced_section` 与 `ActionInput.advanced` / `is_advanced_input`，必填且无默认值的项强制归入一般配置），高级配置默认折叠并应用默认值、有校验错误时自动展开并展示已自定义计数与「恢复默认」。
35. **扩展包弹窗与单插件操作**。统一导入、整包卸载和单项删除警告使用 `ui::modal_scrim` 与受限面板，中间独立滚动，头部和底栏固定。通过 `close_overlay` 清除预览和待确认状态。删除单个来源插件须检查所有流程的显式引用，共用 `Overlay::PackageUninstall` 列出受影响的流程和步骤数。插件详情编辑单插件包订阅时同步写 `catalog.json` 与 `packages.json`，换地址使旧地址的在途包更新失效。共享订阅归扩展包详情管理。

36. **文本框滚轮与工作台自动排版**。仓库内 `gpui-component 0.3.1` 通过 Cargo 路径覆盖修正输入控件本身。文本框只处理自身仍能滚动的方向，单行、未溢出和边界滚轮继续冒泡。工作台向导、检查器和动作布局预览共用按跨度分配宽度的表单网格。流程图合并显式边与 `$from` 引用，自适应分层且保留手动坐标，已连线和正在连接的兼容高级端口始终可见。`.mdaction.js` 的 JSON 元数据同时支持单行和带 JSDoc 前缀的多行格式。
37. **Folium 2 音源全管线与 `data:` 协议边界**：Folium `search@1` 同时映射 `search`、`searchSongs` 与 `searchCovers`（参与下载搜索、标签候选、封面候选与来源排序），`songs@1` `getSong` 用于候选详情补全，`lyrics@1` 同时接入在线/直选与跨源歌词排序（`best_lyrics_ranked`）；`folium_client_script` 按 UTF-8 字符边界跳过注释与字符串后再拦截真实 `import`，并在 `host.js` 等待异步 `activate(folium)` 完成后再派发请求；下载器（`data:audio/*`，上限 192 MiB）与封面加载（`data:image/*`，上限 10 MiB）均支持 `data:` URI 解码与原子落盘。
38. **原子落盘与版本比较单一实现**：设置 JSON、外挂 LRC、AI 历史等本地状态写入必须走 `crate::atomic_file::write_atomic`（同目录临时文件 → `write_all` + `sync_all` → rename，失败清理临时文件并保留旧内容），禁止裸 `fs::write` 覆盖；版本排序只允许 `crate::version`（更新检查 `is_newer`/`is_valid`、导入冲突 `requires_override`），不允许再写第二套 semver 解析。标签来源搜索使用滑动窗口 `tag_sources::for_each_bounded`，保持并发上限的同时不得恢复“整批等待屏障”。
39. **CI 必须保留 vendor 补丁**：`.cargo/config.toml` 的 `paths = ["vendor/gpui-component"]` 与 `vendor/gpui-component` 必须入库；`windows.yml` 在 checkout 后断言二者存在且路径正确，缺失即失败，避免远端构建出未打补丁的滚动/输入行为。Release 使用 `[profile.release]`（thin LTO、`codegen-units = 1`、`strip = "symbols"`），调整 profile 必须重新记录体积与构建耗时，并保持 Release 零警告。

## 构建和相称验证

- 批量备份 ZIP 由 `musicdesk-backup.json` 与独立的 `packages/`、`actions/`、`workflows/` 条目组成。统一回导按原包身份分组，独立动作和流程不生成包归属。备份后台任务不得访问系统凭据库。疑似含硬编码凭据的音源须跳过并报告，其余资产继续打包。
- 纵向 `Scrollable` 在 `vendor/gpui-component` 的视口内约束水平宽度，列表行使用 `w_full + min_w_0`，为叠加滚动条预留 `SCROLLBAR_GUTTER`。变更后验证 `workbench-action-picker`、`package-bulk-export` 与 `package-import-preview` 的短长行、固定头尾和操作列。

稳定工具链、Rust 2024、Windows MSVC，锁定依赖以 `Cargo.lock` 为准。在 PowerShell 中从仓库根目录运行：

```powershell
# 本机路径是示例；新机器需先找到自己的 Windows SDK fxc.exe。
$env:GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
cargo fmt --all -- --check
cargo clippy -p musicdesk --all-targets --locked -- -D warnings
cargo test -p musicdesk --locked
cargo build -p musicdesk --locked
cargo build -p musicdesk --release --locked
```

每步检查退出状态，失败先修复，不让后续成功掩盖失败。文档改动只需检查内容、链接和 diff，不为此重新编译；逻辑改动跑相关测试，涉及写入、取消、并发、边界时补真实回归。UI 改动要检查最小窗口、侧栏展开和宽窗口；必要命令见交接记录。

截图/真实鼠标验收与 `layout_probe` 坐标、应用内动作派发是不同证据。Windows 界面自动化使用当前会话可用的 computer-use 技能；接口不可用时记录缺口，不伪称视觉验收完成。网络来源可变；离线通过不能证明当前在线服务或用户 Key 可用。

## 维护与交接要求

每次功能交付前，根据本次实际变更更新以下记录；没有变化的部分不重复堆日志：

| 变化 | 必须更新 |
| --- | --- |
| 模块边界、存储、来源、关键数据流 | architecture.md 对应部分 |
| 改变已确定技术选择、关键折衷 | architecture.md 决策表，写日期、理由、代价、状态 |
| 功能完成或新限制 | handoff.md 的状态/待办，README 必要描述 |
| 影响 UI 行为或参考来源 | ui-workflows.md 当前约定；只保留仍有复用价值的已验证结果，移除过期验收流水 |
| 验证、交付 EXE、尚未提交工作 | handoff.md：日期、命令/结果、证据位置、产物路径/大小/哈希、未验证项 |
| 构建/CI 变化 | 实际脚本与 README；在 handoff.md 记录本机和远端各验证了什么 |

新决策应写“问题—选择—原因—限制/后续”，不记录聊天流水、过期版本记录或重复现状。没有证据就标“未验证/待实现”，不能把推测写成事实。修正文档时删除已被取代的结论，不留下两个都声称为现行的说明。不要记录密钥、临时凭据或用户歌曲的私密内容。

交接时必须留下：当前目标与完成情况、受影响文件、关键决策、验证结果与局限、交付物、Git 状态、下一步。后续 Agent 在对应任务结束时维护这些文档，这是持续协作规则，无需等待用户再次要求。
