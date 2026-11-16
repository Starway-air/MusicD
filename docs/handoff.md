# 当前交接状态

最后核对：2026-11-16。项目规则见 [AGENTS.md](../AGENTS.md)，架构见 [architecture.md](architecture.md)，工作台动作模型见 [workbench-scripts.md](workbench-scripts.md)，UI 行为见 [ui-workflows.md](ui-workflows.md)。

本文件只保留**当前**代码状态、验证证据、已知限制和接手下一步；历史流水与已被取代的结论不再保留。

## 当前基线

- 分支 `main`，本地最新提交 `6961bc2`（`Structure the action designer into numbered blocks`）。
- 该提交及之前的工作**只在本地提交，未推送远端**；GitHub Actions 状态未核对。
- 工作区干净（`git status --short` 无输出）。

## 已完成能力（与本次交接相关）

- **工作台**：工作文件与自动化流程分区；文件导入/文件夹导入/排序在文件区标题行，新建/导入/导出/动作库在流程区标题行。文件与流程列表各自独立滚动；流程行单击选择、双击编辑、整行拖动排序，行内“运行”在删除左侧。
- **流程编辑**：步骤整行拖动、选中项前/后插入、功能按声明生成参数控件；运行期输入可增删改（标识、显示名、类型、必填、默认值、提示）。
- **运行链路**：运行按钮 → 运行对话框（先填运行期输入，再显示逐文件预览）→ 执行前重新计划、检查并发冲突与已存在目标，不覆盖文件。
- **动作库**：内置 + 自定义动作统一列表；动作定义包含标题、作用目标、实现（重命名/移动/复制/脚本）、参数表单（文本/数字/布尔/单选/多选/文件/目录，含标签、必填、默认值、提示）与实现哈希；内置动作只读实现、可恢复默认；旧 `code` 动作可转为脚本动作。
- **脚本动作（生产执行）**：QuickJS 沙箱按文件执行 `run(ctx, item, input)`，返回 `rename/copy/move/skip` 指令；宿主校验路径后落盘。脚本无文件/网络能力。
- **曲库**：`library_paths` + 页缓存（上限 600，选中行不淘汰）；索引 schema v5 持久化排序列与覆盖索引；`query_path_list` 只取路径；FTS 按 `tracks.rowid` 维护；10 万首合成基准见下。
- **搜索来源筛选**：搜索页与匹配弹窗使用原位展开的勾选卡片，只列设置中已启用来源；「全部来源」支持全选/全不选。
- 其余仍在有效的结构：`overlays::OverlayStack`、`task::TaskScope`、`edit_journal`（区间撤销 + 行锚点）、TTML 原文区间补丁、来源 `SourceSet<N>` 策略。

## 验证证据（当前基线）

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy -p musicdesk --all-targets --locked -- -D warnings` | 通过 |
| `cargo test -p musicdesk --locked` | **198 passed / 0 failed / 5 ignored** |
| Debug 构建 | 成功 |
| Release 构建 | 成功，`target/release/musicdesk.exe` 42,713,600 bytes，SHA256 `DDB22D7CC8A640B1F00FEE4BC3770F914FEA9A09AD568EA5B7598203434B38F2` |

- 最近一轮探针：`workbench-actions`、`workbench-editor`、`workbench-run`、`workbench` 在 820×560 与 1100×700 通过；`workbench-action-review`、`workbench-scroll`、`library` 在 820×560 通过。更早的 38 页全量矩阵发生在动作库/工作台布局改动之前，**不能当作当前基线的证据**。
- 脚本动作端到端：真实鼠标“运行 → 运行对话框 → 预览 → 执行”，运行日志 `files=24, succeeded=24, failed=0`，磁盘核实 24 个文件改名为 `*-script`。
- 内置动作端到端（更早一轮）：24 个文件按运行期输入重命名，日志同样 24/24。
- 曲库 10 万首合成基准（`#[ignore]`）：全量路径列表 80ms、子串过滤 183ms、`page(0,200)` 1.9ms、200 次缓存命中 70ms。
- 5 个 ignored 用例包含 10 万首基准与需要外部环境的用例；CI 未运行。

## 已知限制（不要当成已完成）

1. 脚本动作**每个文件起一个宿主进程**，大库预览/执行会慢；批量宿主未实现。
2. 动作库的四个编号区是同一页的分块，不是分页 Tab；“脚本分块”是模板注释，不是四个独立输入框。
3. 流程面板里还留有一段旧内联编辑器代码（只在弹窗打开时渲染、实际不可见），属于未清理死代码。
4. 动作/流程导入审阅没有显示“执行实现/可执行状态”一行。
5. 流程整行拖动、步骤拖动只有单测（`workflow_and_step_reordering_move_to_the_dropped_row`）与代码路径，没有真实鼠标拖拽验收。
6. 运行对话框的多选 chip、文件/目录选择器只验证了布局与渲染，没有逐个真实点击验收；“执行”按钮的自动点击依赖 `workbench-run-ready` 探针，其余按钮仍是坐标点击。
7. 导入/导出的脚本动作没有做跨机器端到端验证；旧 v1 动作不会自动转换。
8. 工作台没有目录监视、自动/定时触发、逐文件进度/取消、运行历史浏览界面（只写 `workbench-runs.jsonl`）。
9. 曲库列表过滤仍是 `instr` 全列扫描（FTS 表保留但未用于列表），10 万首基准是合成数据、单机结果。
10. Release 只验证了构建成功与启动（以及隔离数据下的 debug 界面验收），没有做发布版安装/长时间运行验证。

## 最近改动的文件

- 工作台/动作：`apps/musicdesk/src/workbench.rs`、`workbench_actions.rs`、`scripts/verify-ui-layout.ps1`、`smoke.rs`（夹具 `workbench-actions`、`workbench-editor`、`workbench-run`、`workbench-run-e2e`、`workbench-script-e2e`、`workbench-scroll`）。
- 曲库/索引：`library_workspace.rs`、`library.rs`、`index.rs`、`actions.rs`。
- 搜索筛选：`source_filter.rs`、`workspace.rs`、`tag_workspace.rs`、`layout.rs`。
- 文档：`architecture.md`、`ui-workflows.md`、`workbench-scripts.md`、`design-review.md`、本文件。

## 接手下一步（按优先级）

1. **清理流程面板旧内联编辑器**：确认无状态依赖后删除，减少布局高度与误导。
2. **脚本批量宿主**：一次进程执行多文件，保留超时/内存/输出限制；当前逐文件进程仅为可用实现。
3. **动作库分页/分块**：把四个编号区做成独立 Tab（基本信息/参数表单/执行脚本/表单预览），脚本三段可拆成独立输入后组合。
4. **导入审阅补“执行实现/可执行状态”**，并对 v1 动作给出明确的转换提示。
5. **真实鼠标验收**：流程/步骤拖动、运行对话框多选与文件选择、动作库转换按钮。
6. 视需要补运行历史 UI 与取消/进度。

## 接手前先跑

```powershell
$env:GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.22621.0\x64\fxc.exe'  # 按本机 SDK 调整
cargo fmt --all -- --check
cargo clippy -p musicdesk --all-targets --locked -- -D warnings
cargo test -p musicdesk --locked
cargo build -p musicdesk
pwsh -NoProfile -Command "& '.\scripts\verify-ui-layout.ps1' -Pages @('workbench','workbench-actions','workbench-editor','workbench-run','library') -Size '820x560'"
```

若只改文档，不需要重新编译；逻辑改动按 `AGENTS.md` 更新本文件与相关文档，并说明验证范围。
