# 设计复盘：我会推翻哪些实现

最后核对：2026-11-15。基线提交 `b7cec3c`。本文只记录“现状问题 → 更好的结构 → 迁移代价”，不是已交付功能的说明；已实现部分见 [handoff.md](handoff.md)。

判断标准只有四条：

1. 状态是否可枚举、可测试，而不是靠约定维持一致；
2. 新增一个来源、字段、页面或动作时，需要改几处；
3. 大曲库、长列表、慢网络下是否仍然成立；
4. 失败与取消是否有一处统一处理，而不是每个功能各写一遍。

## 1. 单一巨型状态：`MusicDesk`

**现状**：`main.rs` 的 `MusicDesk` 定义了一百多个字段，涵盖搜索、下载队列、曲库、标签编辑、歌词工作台、工作台、插件、设置和十几个界面开关。所有页面方法都是 `&mut self`。

**为什么不好**：字段靠前缀（`workbench_*`、`lyric_*`）区分语义；同一份状态被多个页面共享，导致借用冲突只能靠复制字段解决；状态不变量（例如“编辑标签时不能同时打开歌词工作台”）没有类型约束；任何页面改动都可能影响其它页面。

**更好的结构**：按领域拆分状态与行为，`MusicDesk` 退化为路由与共享设施。

```text
app/
  router.rs        Page + 当前页面子状态
  runtime.rs       Tokio runtime、凭据、设置持久化
  overlays.rs      浮层栈（见第 2 节）
search/{state,view}.rs
queue/{state,exec,view}.rs
library/{state,scan,view}.rs
tags/{state,view}.rs
lyrics/{model,parse,ttml,timeline,view}.rs
workbench/{model,exec,pack,view}.rs
prefs/{model,view}.rs
```

每个子模块暴露 `State`（纯数据）、`Action`（枚举）、`apply(&mut State, Action)`、`view(&State, ...)`。视图不再直接改字段，而是派发 `Action`，于是“标签编辑器只能开在曲库页”这类规则写在 `apply` 里，可单测。

**代价**：一次大搬迁。建议按字段归组分批：先搬 `workbench`（自成体系），再搬 `lyrics`，最后 `library` + `tags`。每批只做“移动 + 改可见性”，行为不变，用现有 144 个测试和布局探针兜底。

## 2. 浮层用布尔值 + 手写 Escape 顺序

**现状**：`library_folders_dialog_open`、`match_picker_open`、`cover_viewer`、`lyric_calibration_open`、`workbench_editor_open`、`workbench_action_editor_open`，加上两个待确认导入的 `Option`；`layout.rs` 里的 Escape 处理是一串 if-else，z 序靠 `deferred(...).with_priority(n)` 的数字。

**为什么不好**：新增浮层时容易漏掉某一处关闭路径；无法表达“不可关闭”（例如匹配进行中）；无法统一 Tab 焦点陷阱；priority 数字没有唯一来源。

**更好的结构**：

```rust
enum Overlay {
    LibraryFolders,
    MatchPicker,
    CoverViewer,
    Calibration,
    WorkflowEditor,
    ActionLibrary,
    ImportReview(ImportKind),
}
struct OverlayStack { stack: Vec<Overlay> }
impl OverlayStack {
    fn push(&mut self, overlay: Overlay);
    fn pop(&mut self, overlay: Overlay);
    fn top(&self) -> Option<Overlay>;
    fn dismissible(&self, overlay: Overlay) -> bool; // 匹配进行中为 false
}
```

Escape / 点击遮罩 / 关闭按钮都只调用 `stack.pop_top()`；渲染按栈顺序遍历，局部状态（例如“正在匹配”）决定 `dismissible`。本轮已先把 Escape 的判定收成一个 `top_overlay()` 纯函数（见第 11 节），布尔字段本身留待下一步替换。

**代价**：中。需要把 6 个布尔与 2 个 `Option` 的读写点逐一改成栈操作；之后每个新浮层只加一个枚举项。

## 3. 来源与字段用“定长索引数组”建模

**现状**：`lyric_sources: [bool; 11]`、`tag_sources: [bool; 11]`、`lyric_source_order: [usize; 11]`、`tag_source_order`、`match_fields: [bool; 22]`、下载来源 `[bool; 3]`。字段含义由常量索引决定，文档专门写了一条“旧索引保持兼容”。

**为什么不好**：加一个来源要同时改数组长度、反序列化、UI 列表和迁移；索引与语义分离，`[usize; 11]` 的顺序数组要自己维护唯一性（`deserialize_order` 就在做这件事）；插件来源已经用稳定 ID，内置来源却用索引，两套身份。

**更好的结构**：

```rust
struct SourceId(&'static str); // "builtin:netease"、"plugin:xxx/youtube"
enum Capability { Download, Tag, Lyric, Cover }
struct Policy { enabled: bool, priority: u16 }
type Policies = BTreeMap<(SourceId, Capability), Policy>;
```

加载时把旧数组一次性迁移成带 ID 的 map，之后所有排序只是 `sort_by_key(priority)`。新增来源 = 注册一个 `SourceId`，不动设置结构。

**代价**：中，但迁移可以只在反序列化处做一次，UI 层会立刻受益（不再有“第 10 个来源是否默认关闭”这类特判）。

## 4. 每个列表页各写一套滚动装配

**现状**：搜索、曲库、工作台文件、工作台流程、候选、TTML 树各自手写 `uniform_list` + `track_scroll` + `smooth_scroll::region` + `vertical_bar` + `layout_probe` + `FitList`，并且各自想办法约束行宽。

**为什么不好**：本轮修的“长标题把下载面板挤出窗口”“窄窗口来源列被裁”就是这个模式的直接后果——行宽与视口没有单一来源；新增列表要复制 30 行装配代码。

**更好的结构**：

```rust
pub struct ListSpec<'a> {
    pub id: &'a str,
    pub row_height: f32,
    pub scroller: &'a ScrollerPair, // handle + bar + motion
    pub probe: Option<&'a str>,
}
pub fn virtual_list<T>(spec: ListSpec, rows: Vec<T>, row: impl Fn(&T) -> AnyElement) -> impl IntoElement;
```

`ScrollerPair` 内部保证“外层 `flex_1 + min_h_0 + overflow_hidden`、行宽 = 视口宽度、探针挂在行容器上”。页面只写行内容。

**代价**：中。建议先改搜索页与曲库页（这两处最容易再现宽度 bug），其余页面分批跟进。

## 5. 异步任务没有作用域与统一取消

**现状**：每个功能自己写 `generation` 计数与 `Arc<AtomicBool>` 取消；回传时手写“代次是否仍匹配”的判断；页面切换后没有统一清理。

**为什么不好**：同一段逻辑重复十几处，漏一处就是旧结果覆盖新状态；取消粒度和生命周期没有统一表达。

**更好的结构**：

```rust
struct TaskScope { generation: u64, cancel: CancellationToken }
impl TaskScope {
    fn spawn<T>(&self, key: Key, fut: impl Future<Output = T>) -> TaskHandle<T>;
}
```

`TaskHandle` 完成时自动校验 `key` 仍属于当前作用域；`scope.cancel()` 一次性停掉页面级任务。UI 层只保留 `scope.spawn(...)` 与结果分支。

**代价**：中。可以按页面逐步替换，先做搜索与候选（这两处代次逻辑最密）。

## 6. 歌词文档模型与撤销

**现状**：`Document::parse(text)` / `render(Output)` 以整串文本为中枢；撤销保存整串文本快照；TTML 通过原文区间补丁修改。

**为什么不好**：大文档每次编辑都序列化一次；节点身份不稳定，所以 TTML 编辑器只能用字符串区间定位；撤销是内存快照，无法表达“合并/拆分句子”这类语义操作。

**更好的结构**：结构化 AST + 操作日志。

```rust
struct Doc { lines: Vec<Line>, meta: Meta }
struct Line { id: LineId, start: Ms, end: Ms, voice: Voice, words: Vec<Word>, ruby: Vec<Ruby> }
enum Op { SetTime{..}, SplitWord{..}, MergeWords{..}, SetText{..}, WrapGroup{..}, UnwrapGroup{..} }
```

撤销存 `Op` 的逆操作；TTML 编辑器直接操作 `Line`/`Group` 节点，保存时一次序列化。注音、分组、声部天然结构化，不再依赖属性字符串。

**代价**：大（涉及 lyrics/ttml/qrc/lyric_timeline 四个模块），建议在现有测试全绿的前提下单独开分支。

## 7. 曲库没有持久索引

**现状**：启动扫描目录，`LibraryTrack` 全量常驻内存；标签读盘；封面按需解码但缓存只在内存。

**为什么不好**：十万首级别启动慢、内存高；每次筛选都遍历全量；关掉应用后所有扫描结果丢失。

**更好的结构**：SQLite（`rusqlite` bundled）作为索引，文件系统仍是唯一事实来源。

```sql
tracks(path PRIMARY KEY, mtime, size, format, title, artist, album, duration, has_cover)
folders(path PRIMARY KEY, auto_scan, auto_match)
lyrics_docs(track_path, format, updated_at)
```

启动只做增量（mtime+size 变化才重读标签）；列表分页查询 + FTS；封面缩略图落盘缓存。扫描线程写库，UI 只读快照。

**代价**：中大（新增依赖与迁移），但这是“批量曲库”产品定位的必经之路。

## 8. 工作台动作执行器

**现状**：6 个内置动作硬编码，只有重命名/复制/移动接入执行器；自定义动作只能跑 JSON 样例；没有取消、进度与运行历史。

**为什么不好**：新增一个动作要改 `match`、定义元数据、写执行分支，三处分散；执行器与 UI 同层，无法单独测试；失败只回 `Result`，没有逐文件结果。

**更好的结构**：动作注册表 + 执行器 trait + 运行记录。

```rust
trait ActionExecutor {
    fn plan(&self, ctx: &PlanCtx, item: &Item) -> Result<Plan>;
    fn run(&self, plan: &Plan, cancel: &CancellationToken) -> Result<Outcome>;
}
```

内置动作实现该 trait 并注册到 `HashMap<ActionId, Box<dyn ActionExecutor>>`；自定义动作走独立 worker + 能力授权（合同已在 [workbench-scripts.md](workbench-scripts.md) 写明）；每次运行写 `runs.jsonl`（时间、流程、逐文件结果、错误），UI 读取展示。

**代价**：中。可以先做注册表（把现有 3 个动作搬进去，行为不变），再补自定义动作 worker。

## 9. 拖拽交互

**现状**：每行 `.on_drag` + 一个全局幽灵组件 + `drag_over` 改边框；没有占位、没有边缘自动滚动、没有键盘排序。

**为什么不好**：落点只靠一行描边，长列表里不明确；拖到列表边缘不会滚动；只支持鼠标。

**更好的结构**：`DragPayload` 枚举 + `ReorderController`（占位 gap、边缘自动滚动、列表首尾落点），并提供 `Alt+↑/↓` 键盘排序。

**代价**：小到中。可以先只加占位与自动滚动，键盘排序独立成小步。

## 10. 验收方式

**现状**：debug-only 布局探针 + PowerShell 脚本 + 手工截图。

**为什么不好**：探针只验证几何，不验证交互；截图靠人看，无法在 CI 上跑；状态层几乎没有测试。

**更好的结构**：三层证据。

1. 状态层：`Action`/`apply` 的纯函数单测（跟随第 1 节拆分后自然出现）；
2. 交互层：GPUI 事件循环里派发点击/键盘，断言状态与探针（现有 `smoke.rs` 已具备基础）；
3. 视觉层：CI 上离屏渲染固定场景与基线比对，人只在基线变更时审阅。

**代价**：视觉层需要额外基建，优先做前两层。

## 目标模块地图（收敛后）

```text
apps/musicdesk/src/
  app/{router,runtime,overlays}.rs
  ui/{tokens,metrics,controls,dialog,list,animation}.rs   # 本轮已起步
  search/ queue/ library/ tags/ lyrics/ workbench/ prefs/
  sources/{registry,capability,plugin_host}.rs
  storage/{settings,index,credentials}.rs
```

## 分阶段路线

| 阶段 | 内容 | 风险 | 收益 |
| --- | --- | --- | --- |
| P0 | 浮层栈、`virtual_list`、`TaskScope` | 中 | 消灭三类重复与一类宽度 bug 的根因 |
| P1 | 来源注册表、曲库 SQLite 索引 | 中 | 新来源零改动；大库可用 |
| P2 | 歌词 AST、动作执行器注册表 | 高 | 编辑器可扩展、动作可测试可恢复 |
| 持续 | 状态层单测、交互派发验收、离屏基线 | 低 | 回归可自动发现 |

## 我不会动的部分

- **Rust + GPUI + 单二进制**：体积、批量能力与后台占用的取舍已经成立，不引入 Web 运行时或第二个 UI 框架。
- **文件系统是唯一事实来源**：索引只是加速，不取代文件；删除索引必须能重建。
- **插件在独立 worker 执行**：这是安全边界，不因为“体验顺滑”把插件搬回主进程。
- **动作执行禁止覆盖**：宁可失败也不覆盖用户文件，这一点不因 UI 便利让步。

## 本轮已落地的最小一步

第 2 节提到的“Escape 只依赖一个栈顶判定”已经实现：`layout.rs` 里原来 10 段 if-else 改为一次 `top_overlay()` 分支，浮层优先级集中在一个纯函数里，并配了单元测试。这是浮层栈迁移的第一步，布尔字段本身在 P0 再替换。

## 后续性能项（2026-11-16）

### 源码文本按行替换

已确认的现状：从 TTML 解析出的文档保留 `original_ttml`，`render_ttml()` 在该模板上**按 `<p>` 节点区间反向打补丁**，只替换发生变化的行；未修改的行保持原始标记（单测 `ttml_patching_touches_only_the_edited_line` 验证）。LRC/ELRC 没有模板，渲染是逐行拼接，5k 行量级为字符串拼接成本。

残留成本来自 `InputState::set_value` 整串写入——组件只提供 `set_value`/`insert`/`replace`（替换选区），没有公开的区间替换 API；要再降只能 fork 输入组件或自绘文本编辑，收益与风险不成比例。结论：本项按“文本生成按行”关闭，UI 输入层维持现状。

### 曲库按需加载（不全量进内存）

当前 `library_tracks: Vec<LibraryTrack>` 承载扫描结果，约 27 处生产代码依赖它（渲染、筛选、排序、多选、编辑、自动匹配、监听）。目标形态：

1. 扫描只写入 SQLite 索引并把“路径 + 大小 + mtime”放进 `Vec<PathBuf>`（约 40 字节/首），不保留全部元数据；
2. 排序/筛选/分组下沉到 SQL（`ORDER BY`、FTS、`GROUP BY` 父目录），列表拿“有序路径页”；
3. UI 维护 `HashMap<PathBuf, LibraryTrack>` 页缓存（当前可视窗口 + 预取下一页），缺页时后台加载并占位；
4. 编辑/匹配/播放等单曲操作按路径即时 `read_track` 或查索引；
5. 选择集继续用 `HashSet<PathBuf>`（已是路径），不受影响。

风险点：排序键若来自文件名/标签，需保证索引与文件系统一致（已有 size+mtime 指纹）；自动匹配的批量输入要改成“按路径读取”；分组置顶条依赖全量分组信息，需改成 SQL 聚合 + 分页。

验证计划：2000 首夹具下比较内存与首屏时间；分页/筛选/多选/编辑/自动匹配的既有交互探针全绿；索引损坏时可回退全量扫描。

已完成（2026-11-16）：列表改为 `library_paths`（全量有序路径）+ `library_cache`（最近 600 行）+ `library_fallback`（索引不可用时兜底）。排序/筛选/分组下沉到 SQLite（`index::query_paths`，支持 Filename/Title/Artist/Album/Duration/ModifiedTime/Format 与按文件夹分组，并用单测与内存排序逐项对照）。滚动时只为可视窗口附近请求一页（200 条），缺行渲染固定高度占位“加载中…”；选中行不会被缓存淘汰。扫描在有索引时只把摘要写入 SQLite，内存只保留首页。SQL 过滤当前用 `instr` 子串匹配（对 CJK 与文件名都正确）；FTS trigram 表保留并按 rowid 维护，供测试与后续切换。

10 万首合成库基准（`cargo test -p musicdesk --locked large_library_query_benchmark -- --ignored --nocapture`）：全量路径列表（Title 排序、80 万字符路径）**80ms**；子串过滤 183ms（命中 100 行）；文件名过滤 188ms；`page(0,200)` **1.9ms**；200 次按路径缓存命中 70ms；全量带元数据行查询 455ms（列表已不使用，仅首页/兼容用）；trigram FTS 查询 5000 条 666ms。结论：列表保持 path-only 查询；FTS 不作为列表过滤路径。