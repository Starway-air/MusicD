# 当前交接状态

最后核对：2026-11-15。项目规则见 [AGENTS.md](../AGENTS.md)，架构见 [architecture.md](architecture.md)。本文件只保留当前代码状态、验证边界和接手时的下一步；不累计旧版本流水。

## 当前状态

- 已推送代码提交：`7707072`（`Improve workbench and action editor UX`），分支 `main`。GitHub Actions 的最终状态未在本次核对中确认。
- 本地代码已实现：曲库文件夹分组固定与接替、工作台文件分组/排序/滚动、流程和步骤拖动重排、双击编辑、按选中步骤前后插入、动作 schema 表单、独立动作库、动作包/流程包导入导出与冲突审阅、TTML 内容列居中布局。
- 工作台现有生产执行器只支持模板重命名、复制和移动。文件夹导入是快照；没有自动触发、目录跟踪、取消、逐文件进度和运行历史。
- 动作库可以编辑自定义动作定义和源码，并在隔离 worker 运行 JSON 样例；自定义源码不能用于生产工作流。内置动作的执行代码由 Rust 提供，界面只编辑允许覆盖的名称、目标和参数元数据，不能编辑执行实现。
- 本轮统一了界面视觉层（未提交）：`ui.rs` 新增 `tokens`（画布/卡片/悬停/描边/三级文字/强调/危险色）与 `metrics`（控件高 28/32/34、圆角 8/12/14、页面留白 24、状态栏 40），并新增 `page_header`、`page_header_parts`、`status_bar`、`empty_state`、`toggle_button`、`control_track`、`track_segment`。搜索、队列、曲库、工作台、标签编辑、歌词工作台改用同一页面骨架；缺失的 `grip`、`pencil`、`settings-2` 图标已补入资源清单（此前这些按钮渲染为空白）。
- 搜索页修复：右侧详情面板标题按面板宽度换行（3 行截断）、音质按钮只显示档位名并在下方单行显示“档位 · 格式 · 大小”、列表行宽显式等于视口减面板宽度，长标题两行截断，窄窗口不再被面板挤掉来源列。
- 工作台文件行只显示一次文件名；文件夹/文件行字号统一到 13px，路径仅在不同于文件名时以 11px 次要行显示。
- 二级界面（未提交）：新增 `modal_scrim`、`dialog_panel`、`dialog_header`、`dialog_footer`、`dialog_entrance`，并应用到曲库文件夹弹窗、匹配/封面候选、打轴校准、封面预览、流程编辑器、动作库、动作包与流程包导入审阅。动作库补回底部“运行样例 / 校验并保存”（此前重构时曾落在正文行内），左侧动作列表改为 13/11px 两行并去掉多余铅笔图标；候选行加匹配度徽标；文件夹弹窗在无目录时显示空状态，新增“完成”关闭。
- 动效：弹窗 150ms 淡入 + 8px 上移；提示条 120ms 淡入 + 4px 位移，保留原有 300ms 淡出。
- P0.1（未提交前置状态）：六个模态浮层（文件夹弹窗、候选、封面预览、校准、流程编辑器、动作库）从布尔字段改为 `overlays::OverlayStack`；Escape 先按栈顶关闭（匹配进行中不可关闭），再走一次性瞬态层判定；`overlays.rs` 配 3 个栈单测。文件夹弹窗、匹配候选、封面预览、打轴校准已改由根节点按栈顺序统一绘制（`render_overlays`），遮罩点击调用同一条顶层关闭路径；流程编辑器与动作库因为依赖页面内的步骤/流程局部状态，仍留在工作台页内绘制。焦点陷阱尚未实现，端到端按键验收留给交互验收阶段。
- P0.2（进行中）：新增 `ui::list_viewport`，把“相对容器 + 平滑滚动区域 + 可选置顶覆盖层 + 滚动条 + 探针”的列表装配收进一处；搜索页、曲库页（含文件夹置顶条）、工作台文件/流程（含置顶分组条）与 TTML 结构树已迁移；候选列表仍用组件自带的滚动条，等它需要平滑滚动时再并入。
- P0.3（完成）：新增 `task::TaskScope`（代次 + 取消令牌 + 票根），搜索与候选查询改为“开始即换票、回传校验票根”，异步侧用令牌在 await 后跳过过期结果；关闭候选弹窗会取消进行中的查询。批量自动匹配仍用独立的 `match_cancel`，因为它有单独的“停止匹配”按钮和更长的生命周期。3 个作用域单测固定“换票即失效、取消不改票、新票新令牌”。
- P1.1a（完成）：新增 `sources.rs`，下载来源从 `[bool; 3]` + `[usize; 3]` 两套数组改为 `DownloadSources`（每个来源一条 `Policy { enabled, priority }`，含稳定标签与平台键）。旧配置在 `load_settings` 里由 `migrate_legacy_sources` 读入并只写新形状；搜索排序、来源 chips、插件来源页与 `source_enabled` 全部改读策略。标签与歌词两类 11 项来源随后也迁到同一 `SourceSet<11>`（`Policy { enabled, priority }`），`tag_source_order`/`lyric_source_order` 字段被删除，顺序改由 priority 派生；`load_settings` 一次性迁移旧数组并补齐短数组的默认值，保存只写新形状。封面能力复用标签策略（`builtin_cover_enabled` 过滤）。
- P1.2a（完成）：新增 `index.rs`，用 SQLite（`rusqlite` bundled）缓存已读标签：键为路径 + (size, mtime)，命中且指纹一致时直接用缓存元数据，文件改动则回退读盘；每次扫描结束清理已消失文件的记录，删除数据库可安全重建。扫描器通过 `Scanner::new(Option<SharedIndex>)` 接入，索引文件放在数据目录（调试时跟随测试数据目录）。列表仍用内存视图，分页查询与 FTS 留到需要时。
- P2.1a（完成）：歌词撤销从“整段源码快照栈（50 份）”改为 `edit_journal` 的区间操作日志：每次 `replace_lyric_source` 记录最小 diff（公共前后缀 + 单段替换），撤销回滚该区间、重做再应用；历史上限 200，遇到文本不匹配（外部改动）拒绝执行而不是写坏内容。多字节文本只在字符边界切分，有单测覆盖。结构化 AST 第一层（P2.1b-1）已做：`lyrics::Line` 增加稳定 `LineId`，解析时统一编号，`Document::carry_ids_from` 在改词后按“时间戳 + 文本”把旧 ID 交给未变的行、编辑器改原文后选中不再跳到别的句子上；`line_id`/`line_index` 提供双向查找。P2.1b-2 已做：逐词光标所属行也用 `LineId` 记录（`lyric_word_line`），换行/换句时把词下标夹到新行范围内，撤销/重做重解析时先 `carry_ids_from` 再按 ID 找回原行。TTML 节点身份仍按原文区间，是明确的未完成项。
- P2.2（完成）：新增 `workbench_actions.rs`，`ActionExecutor` trait + 注册表（重命名/移动/复制三个内置执行器），预览与执行共用同一入口，未接入的动作仍报“动作尚未接入执行器”；执行器状态提示改由注册表判断。每次流程执行追加一行 `workbench-runs.jsonl`（时间、流程 ID/名称、文件数、成功/失败数、前 5 条错误），便于回溯批量操作。
- 2026-11-15 P2 交付复核：`verify-ui-layout.ps1` 修了三处——设置页等 `settings-control:*` 探针就绪（原先只等 `window`，冷启动会误判“未对齐”）、对齐检查只对使用 `ui::row` 的页面强制（插件页是卡片，缺探针时明确告警而不是假失败）、成功结束时 `exit 0`。随后全量探针：820×560 共 35 页通过（含 `lyrics-workflows`、`library-shortcuts` 两项交互全绿），1280×800/侧栏 360 共 11 页通过。Release 42,418,176 bytes，SHA256 见上（比 P0 增加约 1.7 MB，来自 bundled SQLite）。
- 设置-插件页对齐探针（2026-11-16 补齐）：debug 夹具通过 `plugins::seed_test_plugin` 注入两个包（示例插件包 / 备用插件包），页面上出现两条 `ui::row` 包行，`settings-control:*` 探针右缘一致，验收脚本把 `settings-plugins` 纳入必须产生探针的页面。原来的“插件页无行”缺口不再存在；空插件页（无探针）仍走告警分支。
- 2026-11-15 曲库文件夹弹窗修复：9 个文件夹时面板高 558px、顶出窗口 7px 且正文无法滚动（`scrollable` 直接承担 `flex_1`，组件要求 100% 高度把页脚挤出可视区）。改为「受限视口 + 内层滚动」并把弹窗高度上限收到 480px；同一弹窗按父目录分组，组头可点击展开/收起（`group_library_folders` + `library_folder_groups_collapsed`）。验证：`library-folders-dialog` 与新增 `library-folders-collapsed` 夹具在 820×560、1280×800/360 下探针通过；`fix-folders-grouped2.png`、`fix-folders-collapsed2.png`、`fix-folders-single.png` 为视觉证据；新增 2 个分组单测。
- 2026-11-15 曲库交互修复（`5d636e7` 之后的第二轮）：①“管理音乐文件夹”改为**每个导入文件夹一节**（此前误按父目录分组，用户导入的文件夹被塞进父目录下）——节头是文件夹名+完整路径+移除按钮，点击展开/收起该文件夹的两个开关；②自动匹配进度改为页首显示“自动匹配 完成/总数 · 成功数”+“停止匹配”，不再占用工具栏导致曲库卡片被页脚裁切；③默认匹配并发 2 → 4，并在「下载」设置页补上“同时匹配歌曲数”选择（1/2/3/4/6/8）；④`download` 的取消测试在失败时输出残留文件名，便于定位偶发的 Windows 句柄时序问题（本轮 30+ 次运行中复现 1 次，尚未根因）。
- 2026-11-16 匹配体验：①自动匹配改为“按来源分批（每批 4 个）+ 高置信度（≥0.95）提前结束”，提前结束时丢弃剩余来源请求；②匹配中的进度提示改为底部“自动匹配”按钮位置的加载动画（三个脉冲点）+ 计数 + 停止；③结束后弹出“匹配完成”弹窗列出成功/失败/总数与前 50 条失败原因；④候选排序过滤掉没有标题的占位行，封面搜索不再列出没有封面地址的结果，自动匹配取不到封面时明确报“该来源没有可用封面”，不再静默留空。
- 2026-11-16 偶发失败根因：`cancelled_segmented_download_cleans_partial_file` / `verify_ranges` 的断言在数下载目录里的“文件个数”，而下载目录位于 `%TEMP%` 下，外部进程（杀软实时扫描/索引器一类）会在同一目录短暂创建 0 字节的 `CANCEL-ARTIST.MP3.PART.tmp`（大小写与我们的 `cancel-artist.mp3.part` 不同，几毫秒后自行消失），于是被误判为残留/多出文件。实测捕获：`is_dir=false len=0 created=+300ms`，且断言后立即枚举该目录已为空。修复：断言改为只校验真正的契约——`*.part` 必须为空、成功时目标文件存在、取消时不得留下完成文件；生产代码的临时文件清理改为 `remove_partial`（NotFound 直接返回，其余瞬时错误最多重试 5 次、20ms 起递增），避免外部句柄未关闭时一次删除失败就永久残留。验证：`--test-threads=16` 连跑 150 次全量测试 **0 失败**（修复前约每 60 次出现 1–2 次）。
- 真实设备交互验收（2026-11-16）：新增 `scripts/verify-ui-interaction.ps1` 与 debug 夹具 `overlay-stack`（三层：LibraryFolders/MatchPicker/MatchReport）。脚本用 `keybd_event` 连发三次 Escape，应用在 `dismiss_top_layer` 里追加 `esc-trace.jsonl`，实测顺序为 `match-picker → library-folders → none`；随后用 `mouse_event` 从 `sidebar-resize` 探针位置拖动 80 逻辑像素，`settings.json` 的 `sidebar_width` 由 240 变为 318 并持久化。结论：Escape 逐层关闭与侧栏拖拽在真实输入下有效（几何探针只能证明布局，这份脚本证明输入路径）。
- 曲库索引分页与 FTS（2026-11-16，③a）：`library-index.sqlite` 增加 FTS5 `tracks_fts`（trigram 分词，中文子串可搜），写入/清理时同步维护；新增 `LibraryIndex::page(offset, limit)`（按标题排序，供分页视图）与 `search(query, limit)`（≥3 字符走 trigram，短查询回退 LIKE，文件名命中单独用 LIKE 合并以保持原筛选语义）。曲库筛选已接入：曲目数 ≥200 且索引可用时，输入变化后在后台线程查 FTS，结果作为筛选集合；小于 200 或查询未就绪时仍用内存子串扫描，避免抖动。7 个索引单测覆盖分页边界、CJK 子串、文件名命中、更新与清理后的索引同步。分页消费（③b）：启动时先取索引第 0 页（500 条）填充曲库，扫描完成后用真实扫描结果替换；扫描失败时保留缓存行作为离线视图。`IndexedTrack` 增加 `writable`/`has_cover`，缓存行不会伪造封面字节。映射函数有单测（`index_hydration_tests`）。
- TTML 节点身份（2026-11-16，④a）：`ttml_editor::Entry` 增加 `key`（类型|开始|结束|文本，重复时加序号）与 `path`（从 body 起的元素子节点下标路径）。分组/注音编辑与结构动作在应用前记录 `(key, path)`，重解析后先按 key 找回、再按 path 兜底，选中不再因为节点移动/时间修改而跳到别的节点。单测覆盖“移动后 key 跟随、path 改变”与“改时间后 path 不变、key 失效”。结构化歌词 AST（编辑不重解析）仍未做。
- 结构化撤销（2026-11-16，④b-1）：`edit_journal` 的每条记录在文本区间之外带上 `LineAnchor`（编辑时选中行的 `time_ms` + 文本）。撤销/重做返回该步骤，编辑器优先按锚点在重解析后的文档里找回原句并恢复选中（找不到再退回 `LineId`，最后是下标夹紧）。这样撤销不再只是“文本对了、选中跑了”。8 个日志单测（新增锚点往返）。
- 结构化编辑（2026-11-16，④b-2）：逐句/逐词编辑现在以 `lyric_document` 为权威——`flush_lyric_inputs` 原位修改行/词后，`sync_lyric_document` 只更新源码文本（`replace_lyric_source_keeping_document`），**不再重解析**，因此稳定行 ID、当前行/词选中不再被重建；原文模式与 TTML 结构动作仍走整篇解析路径（安全回退）。全量探针 38 页 820×560 通过（含 lyrics-workflows 6 项交互、library-shortcuts 4 项交互）。至此四项收尾完成：①插件页对齐探针、②真实输入验收、③分页+FTS、④行/词/节点身份 + 结构化撤销 + 文档权威编辑；明确未做的是“源码文本按行增量替换”（仍整篇渲染，属性能优化而非正确性问题）。
- 源码文本按行替换（2026-11-16）：确认现有实现已满足——TTML 文档保留原模板并按 `<p>` 区间反向打补丁，未修改行保持原始标记；新增单测 `ttml_patching_touches_only_the_edited_line`。`InputState` 没有公开区间替换 API，整串写入的剩余成本无法在不 fork 组件的前提下消除，已记入 design-review。曲库按需加载的改造计划写入 design-review「后续性能项」，因涉及扫描/列表/选择/编辑/匹配的跨模块重构，留待单独一轮。
- 元数据按需加载（2026-11-16）：扫描改为 `library::read_track_summary`（不读歌词、扩展标签与 sidecar LRC），曲库列表只保留轻量摘要；选中歌曲时 `load_full_track_metadata` 用 `spawn_in` 异步读全量并回填内存行、歌词文档、歌词输入与扩展标签输入，只在对应输入仍为空时填入，避免覆盖用户正在编辑的内容。新增单测证明摘要不含 sidecar 歌词、全量读取包含。附带修复：下载测试的临时目录名原来用 100ns 时间戳，并行测试会撞名并互相 `remove_dir_all`，这是 `verify_ranges` 偶发 “file must exist” 的真正根因；改为进程内原子计数器后 `--test-threads=16` 连跑 80 次 0 失败。
- 来源筛选下拉（2026-11-16）：新增 `source_filter`（`SourceFilter` + `ToggleSourceFilter` 动作 + 内置/插件源选项）。音乐搜索页原来一排来源开关换成“来源 可见/总数”勾选下拉；手动匹配弹窗标题栏加“筛选来源”，候选列表由 `match_candidates_all` 按筛选重建（`refresh_visible_candidates`）。筛选只影响视图，不改真实查询来源（查询开关仍在设置页）。搜索排序对插件源放宽了内置平台开关判断。新增夹具 `search-filter` / `candidates-filter` 验证隐藏一个来源后搜索结果 2/3、候选 10/11；`cargo test` 183 通过；探针 6 页通过。注意：下拉菜单项的实际点击未做自动化（只验证了“已应用筛选”的渲染与动作处理逻辑），需要人工点一次确认菜单展开与勾选。
- 来源筛选交互打磨（2026-11-16）：废弃会“点一次就关闭”的 `popup_menu`，改为原位展开的勾选卡片（`ui::source_filter_trigger` + `source_filter_panel`，需要时由页面持有开合状态）：紧凑触发按钮显示「来源 可见/总数」，面板常开、可连续勾选；选项只列设置里已开启的来源；「全部来源」实现全选/全不选（全选状态再点则清空，全空再点恢复）。真实鼠标验证：点击触发按钮展开、点 QQ 取消后保持展开且计数变为 2/3、点「全部来源」两次分别恢复全选与清空（0/3、结果 0 首）。顺手修复 `search_order` 内置来源排序依赖全局插件目录的问题——现在内置来源只按设置顺序排序，插件歌曲才查目录，消除了并行测试因插件目录状态导致的偶发断言失败。
- 曲库路径列表 + SQL 分页 + 页缓存（2026-11-16）：`library_tracks: Vec<LibraryTrack>` 拆成 `library_paths`（有序路径，全量）、`library_cache`（LRU 上限 600，选中行不被淘汰）、`library_cache_order`、`library_loading`、`library_view_generation`、`library_view_signature`、`library_fallback`（索引不可用时兜底全量摘要）。索引层新增 `query_paths(filter, sort, descending, grouped, limit)`，把 Filename/Title/Artist/Album/Duration/ModifiedTime/Format 排序与按文件夹分组下沉到 SQL；4 个单测逐项对照内存排序、过滤（标题/歌手/专辑/文件名）、分组与 limit。扫描在有索引时只写 SQLite，内存仅保留首页 200 行；滚动按可视窗口请求一页，缺行显示“加载中…”占位并异步填充；单曲操作（编辑/手动匹配/播放/右键）按路径从缓存或索引/磁盘解析，批量自动匹配缺行时后台分块加载。探针：library、library-lazy（占位路径）、library-list、library-grouped、library-shortcuts（交互 10/160/编辑器命令）、library-actions（交互）、tags、lyrics-words、lyrics-workflows 全过；`cargo test` 188 通过；新增缓存上限单测（700 行淘汰到 600 且保留选中行）。说明：SQL 过滤用 instr 子串而非 FTS 索引（FTS 表与单测保留）；大库内存只做了代码层面保证（缓存上限单测），未做真实 10 万首基准。
- 曲库索引 v5 + 10 万首基准（2026-11-16）：`tracks` 新增持久化排序列 `title/artist/album/title_lc/artist_lc/album_lc/name_lc/ext_lc/folder/title_key` 与覆盖索引，`query_paths`/`page` 不再对每行算 `json_extract`+`lower`；新增 `query_path_list`（只取 path）供视图重建，刷新与启动 hydration 都改用它。FTS 行改为按 `tracks.rowid` 维护，修复每次 store 用未索引 `path` 删 FTS 行导致的 O(n²)（10 万首扫描会卡死）；`prune` 先删 FTS 再删 tracks 行。新增 v2→v5 迁移测试（旧库升级不掉行、FTS 可搜、过滤可用）与 10 万首手动基准。基准结果：路径列表 80ms、子串过滤 183ms、`page(0,200)` 1.9ms、200 次缓存命中 70ms；`cargo test` 189 通过/5 ignored（含基准）；探针 library/library-lazy/library-list/library-grouped/library-shortcuts/library-actions/library-menu/tags/lyrics-words/candidates/search 全过。限制：过滤仍是 `instr` 全列扫描而非 FTS（FTS 查询 5000 条约 666ms，未用于列表）；基准是合成数据、单机结果，且未测真实用户库升级后的启动耗时。
- 动作模型改为“定义驱动执行”（2026-11-16）：`CustomAction` 新增 `ActionImplementation`（`rename`/`move`/`copy`/`unsupported`），预览与执行经过 `resolve_step` 用动作定义 + 步骤参数 + 流程输入解析模板后再调用执行器；动作状态、导入校验和实现哈希都改为基于声明式实现。新增 5 个单测：自定义动作模板决定目标、改定义即改行为、`{input:}` 运行期替换、无执行器动作被阻止、必填参数校验。`cargo test` 193 通过。限制：动作库界面仍在编辑旧版 JSON/源码，尚未接入新实现字段；流程运行期输入弹窗与三分类（无输入/选文件/运行时输入）尚未接线；布局分区、流程列表独立滚动与拖动排序仍未完成。
- 动作库结构化编辑器（2026-11-16）：动作库改为“执行实现”下拉（重命名/移动/复制）+ 实现模板输入 + 参数表单（标识/显示名/类型/默认值/提示/必填/选项）；移除源码框、样例输入与“运行样例”按钮，避免可编辑代码却不生效。内置动作展示只读实现说明并支持恢复默认。流程编辑器弹窗高度从 660 收到 620，修复 1100×700 下越界 11px。探针 workbench、workbench-actions、workbench-scroll、workbench-editor、workbench-action-review、workbench-flow-review 在 820×560 与 1100×700 通过；`cargo test` 193。截图 `target/ui-shots/action-library-v2.png`。
- 工作台分区与运行前对话框（2026-11-16）：流程列表改为独立滚动（面板高度随窗口、列表 300/140px）；流程行保留“运行”在删除左侧、单击选中、双击编辑、整行拖动排序。新增 `Workflow.requires_files` 与 `runtime_inputs`，运行按钮改为两步：先弹出运行对话框（运行期输入表单 / 预览），再确认执行；执行前重新计划并检查并发冲突，不覆盖已有文件。新增夹具 `workbench-run`（运行期输入 + 预览），截图 `target/ui-shots/workbench-run-dialog2.png`；探针 workbench/run/editor/scroll/actions 在 820×560 与 1100×700 全过；`cargo test` 193。限制：运行期输入编辑器尚未接入界面（流程包中的输入可运行），流程面板仍保留内联编辑器（与双击弹出的编辑器重复）。
- 运行期输入编辑界面（2026-11-16）：流程编辑器新增“运行期输入”列表，可增删参数、编辑标识/显示名、类型下拉（文字/数字/布尔/选项）、必填、默认值与提示；保存流程时写入 `runtime_inputs` 并用 `validate_workflow` 校验。双击流程/新建流程都会载入输入表单；动作选择与删除通过根级动作处理器生效。夹具 `workbench-editor` 增加一个运行期输入用于截图（`target/ui-shots/workbench-editor-inputs.png`）。探针 workbench-editor/run/scroll/workbench 在 820×560 与 1100×700 全过；`cargo test` 194。
- 运行链路端到端修复与验收（2026-11-16）：真实鼠标链路验证“双击流程→编辑器”“点运行→输入/预览对话框”“预览变更→预览列表”；验收暴露并修复两处执行缺陷：内置动作未进入运行动作表（预览全部报“动作未注册”）、模板嵌套引用只替换一层（内置模板→步骤模板→运行期输入）。现有递归替换 + 内置动作合并；新增单测 `builtin_templates_can_reference_flow_inputs_through_step_parameters` 和 `builtin_rename_with_flow_input_executes_on_disk`（真实落盘：song.mp3 → song-live.mp3）。`cargo test` 196；新增夹具 `workbench-run-e2e` 与运行/预览按钮探针。限制：确认执行按钮的自动点击仍不稳定（坐标时机），落盘执行由单测覆盖。
- 运行链路完整验收通过（2026-11-16）：真实鼠标完成“运行 → 运行对话框 → 预览变更 → 执行”，运行日志记录 `files=24, succeeded=24, failed=0`，24 个文件全部重命名落盘；此前修复的两个执行缺陷（内置动作未合并、模板嵌套只替换一层）由该链路与单测共同覆盖。新增 `workbench-run-ready` 探针用于稳定等待预览完成。全量探针 workbench 系列 8 页 + library/search/tags 在 820×560 通过；`cargo test` 196。遗留：流程面板中的旧内联编辑器代码尚未删除（仅弹窗打开时渲染，实际不可见）；动作/流程导入审阅尚未显示“执行实现”一行。
- 脚本动作设计器与执行（2026-11-16）：`ActionImplementation::Script` 保存可编辑 JS，QuickJS 沙箱按文件运行并返回 `rename/copy/move/skip` 指令，宿主校验路径后落盘；参数新增多选（子集校验 + chip 选择），流程参数支持文件/目录原生选择器；动作编辑器新增脚本区与三段注释模板（切换类型自动填充），并修复动作库编辑器宽度塌陷（嵌套滚动容器 `size_full` → `w_full/h_full`，此前名称与参数显示为空白）。端到端验收：真实鼠标运行脚本动作流程，24 个文件全部改名为 `*-script`，运行日志 `files=24, succeeded=24, failed=0`。`cargo test` 198；探针 workbench-actions/editor/workbench/run/library 在 820×560 通过。限制：脚本按文件各起一个宿主进程（大库预览较慢）；动作库编辑器仍是单页长表单，尚未做成“分块折叠”的独立步骤页；旧 v1 脚本动作不自动转换。
- 脚本动作补全（2026-11-16）：旧 v1 `code` 动作提供“转为脚本动作”入口（填入旧源码或三段模板，保存后才变为可执行）；运行对话框按参数定义渲染多选 chip（截图 `target/ui-shots/run-dialog-multi.png`：后缀文本框 + 人声/伴奏/现场 chip），文件/目录参数带原生选择器。`cargo test` 198；探针 workbench-action-review/actions/run/editor 在 820×560 通过。限制：动作库编辑器仍是一条长表单（未拆成“基本信息/参数/脚本/预览”分页）；脚本每文件起一次宿主进程，大库预览偏慢。
- 动作设计器分块（2026-11-16）：动作库编辑器改为编号设计区——① 基本信息（标题/目标）、② 执行实现（脚本或模板 + 内置说明 + 旧动作转换）、③ 自定义参数（表单定义与预览）、④ 表单预览（保存后流程编辑器将生成的控件清单）；脚本区使用 ①②③ 注释模板（读参数 → 算目标 → 返回指令）。截图 `target/ui-shots/action-blocks.png`。`cargo test` 198；探针 workbench-actions/editor/run/workbench 在 1100×700 通过。
- 设计复盘见 [design-review.md](design-review.md)：列出会推翻的十项实现（巨型状态、布尔浮层、索引数组建模、列表装配重复、异步无作用域、歌词整串模型、曲库无索引、动作执行器、拖拽交互、验收方式）与 P0/P1/P2 路线。已落地其中最小一步：`layout.rs` 的 Escape 改由 `OverlayPresence` + `top_overlay()` 单一有序判定，并加单元测试；浮层状态本身仍是布尔字段，栈化留给 P0。
- TTML 分组/注音工具（未提交）：结构树 48px → 40px，行内改节点图标 + `div/p/span` 类别徽标 + 声部/角色 + 居中文本 + 右对齐时间段（`开始 – 结束`），选中强调底色、悬停浅底色；操作按钮收进一条分段轨道，“应用字段修改”移到标题行右侧；字段面板改为最多三列、每个输入有边框字段壳，并显式绑定内容宽度，避免右侧字段被裁。注音行的第二行不再重复显示声部。
- 流程编辑器（未提交）：步骤行 44px（拖动把手 + 序号方标 + 13px 动作名 + 上/下/移除），选中行强调底色与描边；拖动落点用强调色描边；“前插入/后插入”收成一行并可在窄窗口缩短；参数面板字段名改到输入框上方、输入带字段壳、“保存步骤参数”右对齐；`WorkbenchDragPreview` 改为圆角卡片 + 强调描边 + 计数图标。窄窗口隐藏上移/下移按钮（保留整行拖动），并恢复名称与并行度同排以满足步骤列表 ≥100px 的验收约束。
- TTML 布局探针验证行与内容列几何中心；本轮补了 150% DPI 下的整窗截图（`target/ui-shots/`），但流程拖动、末项滚动、动作复原仍是真实鼠标验收缺口。弹窗入场动画只能通过截图确认终态，动画过程没有逐帧采样证据。

## 验证与产物

已推送代码提交 `7707072` 已通过 `cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、`cargo test -p musicdesk --locked`（177 passed、0 failed、4 ignored）、Debug 与隔离 Release 构建、`git diff --check`。

本轮 UI 统一改动（未提交）已通过：

- `cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、`cargo test -p musicdesk --locked`：177 passed、0 failed、4 ignored
- `cargo build -p musicdesk`
- `scripts/verify-ui-layout.ps1`：`library`、`settings-sources`、`queue`、`workbench`、`lyrics-structure` 在 `820x560`/侧栏 240 通过；`library`、`library-grouped`、`settings-general`、`workbench-scroll`、`lyrics-wrapped`、`tags` 在 `1280x800`/侧栏 360 通过
- 二级界面探针：`candidates`、`library-folders-dialog`、`workbench-editor`、`workbench-actions`、`workbench-action-review`、`workbench-flow-review`、`lyrics-calibration` 在 `820x560` 通过；`candidates`、`cover-candidates`、`workbench-editor`、`workbench-actions`、`tags`、`library-menu` 在 `1280x800`/侧栏 360 通过
- TTML 与流程编辑器探针：`lyrics-structure`、`lyrics-ruby`、`workbench-editor`、`workbench-scroll`、`workbench-actions` 在 `820x560` 通过；`lyrics-structure`、`lyrics-ruby`、`workbench-editor`、`workbench-actions`、`tags` 在 `1280x800`/侧栏 360 通过
- 整窗截图（`PrintWindow`，150% 缩放）：`target/ui-shots/final-search-narrow.png`、`final-search-wide.png`、`dark-*.png`、`light-*.png` 覆盖五个主页面；`fin-*.png` 覆盖文件夹弹窗、候选、动作库、校准、插件页、标签编辑与导入审阅，`fin-light-folders.png` 为浅色弹窗；`f5-structure.png`、`f5-ruby.png`、`f5-structure-light.png`、`f5-editor.png` 覆盖 TTML 工具与流程编辑器的深/浅色终态

截图来自隔离测试数据目录（`MUSICDESK_TEST_DATA_DIR` + `MUSICDESK_TEST_PAGE`），不访问真实音乐目录或在线来源。布局探针与截图都只能证明所渲染的几何和外观，不代替真实鼠标操作、真实用户目录或第三方服务验证。

隔离 Windows Release 产物（本轮 UI 改动之后构建）：`target/release/musicdesk.exe`，42,713,600 bytes，SHA256 `DDB22D7CC8A640B1F00FEE4BC3770F914FEA9A09AD568EA5B7598203434B38F2`。此前记录的 `target/workbench-redesign-release/release/musicdesk.exe`（SHA256 `8EC0F7B5…0807`）早于本轮界面改动，只作为旧基线保留。产物位于 Git 忽略目录，不随仓库克隆或提交传递。Release 构建不含 debug fixture，因此截图与隔离数据验收都用 debug 构建；Release 只验证了构建成功与启动后空状态渲染。

`AGENTS.md`、`README.md` 与 `docs/*.md` 仍有未提交修改（上一轮文档清理 + 本轮 UI 说明）；应用源码 8 个文件与 3 个新增 SVG 图标同样未提交。

## 接手建议

1. 先确认动作库期望的“编辑内置动作代码”是否指可编辑并热替换实现。当前内置动作执行器是 Rust 代码，现有动作清单源码字段不能改变它的行为。
2. 若继续扩展自定义动作，先实现独立生产 worker 与明确的文件/标签能力合同，再开放流程执行；不能把 JSON 样例运行误报为生产执行。
3. 补足真实 UI 验收：流程列表滚动至末项、整行拖动命中、动作顺序保存、预览长路径、动作编辑/恢复，以及 TTML 文字垂直视觉位置。
4. 视觉层后续改动请继续走 `ui::tokens` / `ui::metrics` 和共享页面组件，不要在页面里新增十六进制颜色或另一套控件高度；新增图标必须同时加入 `assets/icons/` 与 `ui.rs` 的嵌入清单。
5. 有代码修改时按 `AGENTS.md` 更新本页、运行与改动相称的检查，并明确本机和 CI 分别验证了什么。

## P0–P2 收尾状态（2026-11-15）

| 计划项 | 状态 | 提交 |
| --- | --- | --- |
| P0.1 浮层栈 | 完成 | `3ed0cef`、`d116e4a` |
| P0.2 `ui::list_viewport` | 完成（候选列表保留组件滚动条） | `0446b8d`、`ffdc054` |
| P0.3 `TaskScope` | 完成（批量匹配仍用独立 cancel） | `96e9240` |
| P1.1 来源注册表 | 完成（下载 3 + 标签/歌词 11） | `37c71ad`、`9463760` |
| P1.2 曲库 SQLite 索引 | 完成（标签缓存；分页/FTS 未做） | `0df4f15` |
| P2.1 歌词 AST | **部分**：撤销改区间日志、行/词稳定 ID；结构化 AST 与 TTML 节点身份未做 | `e7284d2`、`b30c7fb`、`384017b` |
| P2.2 动作执行器注册表 | 完成 | `b8d3436` |

未完成项（需单独排期，不应视作已交付）：
1. 结构化歌词 AST：编辑不再全量重解析、`Op::Line{…}` 结构化撤销；
2. TTML 节点稳定身份：目前仍按原文区间补丁；
3. 曲库列表分页查询与 FTS 搜索；
4. 设置-插件页没有 `settings-control:*` 对齐探针；
5. 端到端交互验收（真实鼠标拖拽、连按 Escape 关闭多层）仍是几何/单测证据，未做真实设备验收。
