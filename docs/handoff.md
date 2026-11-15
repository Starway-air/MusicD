# MusicDesk 最新交接状态

最后更新：2026-11-15。规则入口：[AGENTS.md](../AGENTS.md)；模块与数据流：[architecture.md](architecture.md)。本轮修正 TTML 结构树文字列高度约束，并扩充探针检查文字列与整行的垂直中心；已完成工作台/动作库界面重排与开源交互参考核对。格式、测试、Clippy、Debug/Release build 和两个尺寸的相关布局探针均通过。真实鼠标验收未完成。动作库仍不能修改内置动作的 Rust 执行实现，自定义源码也只可跑无文件/网络能力的 JSON 样例，工作流执行代码尚未完全可编辑/扩展。当前 Git 状态及提交基线以本节“Git 与移机状态”和实时命令为准；Windows Actions 未触发。

## 2026-11-15 TTML 文字垂直对齐探针修正与工作台重设计交接

- TTML 结构树主歌词/注音居中内容列从继承父行 `h_full()` 改为明确 `48px`；新增整行探针，布局脚本现在同时核对行、内容列高度及两者垂直中心。该探针验证的是布局几何，不代表真实文字字形基线或视觉截图已经验收。
- 工作台本轮实现文件区紧凑 40px 行高、分组缩进/固定标题、完整排序选择、两行工具栏、独立流程滚动、流程及步骤整行拖动、双击编辑、步骤前后插入、schema 参数控件、预览扩展和动作库编辑/复原。参考 Node-RED、n8n、Picard 与 beets 的公开交互文档；具体来源见 `workbench-scripts.md`。采用线性步骤列表与选中步骤配置面板，以匹配当前逐文件顺序执行模型。
- 重要未完成项：内置动作的执行逻辑由 Rust 固定，动作库不提供源码编辑；其参数 ID/类型也被执行器约束。自定义动作源码仅可在隔离 QuickJS worker 中运行无文件/网络能力的 JSON 样例，不能在生产工作流执行。不得将源码字段/样例测试描述成已支持生产脚本执行。
- 尚未完成真实鼠标/截图验收。布局探针只覆盖报告中的边界/尺寸/垂直几何，不验证拖动命中、流程滚动末项、完整预览交互、动作库逐项编辑与恢复行为。
- 验证通过：`cargo fmt --all -- --check`、`cargo test -p musicdesk --locked`（144 通过、0 失败、4 忽略）、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、Debug 与隔离 Release build、`git diff --check`。`lyrics-structure`、`workbench-scroll`、`workbench-actions`、`workbench-editor` 布局探针在 `820x560`/侧栏240和 `1280x800`/侧栏360均通过，证据位于 `target/ui-layout-acceptance/final-redesign-820/` 与 `final-redesign-1280/`。TTML 探针测得窗口内容列中心与整行中心偏差不超过 1px。
- 隔离 Release 产物：`target/workbench-redesign-release/release/musicdesk.exe`，40,744,448 bytes，SHA256 `8EC0F7B53438D7BF276F96E4E4C58977CFD90B61D50CFAA2AAE69931D6DE0807`。产物留在 `target/`，未复制到 `dist/`；没有提交、推送或触发远端 CI。工作区修改必须保留。

## 2026-11-15 工作台紧凑行高与动作库滚动复验

- 工作台目录行、文件行和固定分组标题改为 40px；文件内容相对目录标题缩进 28px。曲库带封面的分组行仍为 80px。流程列表使用独立虚拟滚动视口；文件预览渲染全部结果与完整可换行路径；流程/步骤整行注册拖动，执行/删除/步骤操作按钮阻止拖动事件。
- 动作库含内置与自定义动作；内置动作支持改名称、目标、参数定义，保存覆盖并可恢复默认。内置参数 ID 和类型仍受 Rust 执行器约束；内置脚本编辑与自定义脚本的生产执行均未接入，不能把样例运行描述为工作流执行。
- 验证：`cargo fmt --all -- --check`、`cargo test -p musicdesk --locked`（143 通过、0 失败、4 忽略）、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、Debug `cargo build -p musicdesk --locked`、隔离 Release build 均通过。布局探针 `workbench-scroll` 与 `workbench-actions` 在 `820x560`/侧栏240及 `1280x800`/侧栏360均通过；证据位于 `target/ui-layout-acceptance/workbench-usability-820/` 与 `workbench-usability-1280/`。动作库滚动视口改为独立几何检查，尺寸阈值兼容紧凑窗口；脚本不再把被滚动裁切的列表子行误判为窗口外控件。
- 布局脚本只检查边界、行高、缩进和动作库视口尺寸，不验证流程滚动到末项、整行拖动命中区、完整预览交互、内置动作复原或动作参数逐项编辑；这些仍待真实界面验收。本轮未关闭 PID 53184 的 `target/release/musicdesk.exe` 或 PID 33420 的 `target/workbench-release/release/musicdesk.exe`。
- 新 Release 产物：`target/workbench-usability-release/release/musicdesk.exe`，40,666,112 bytes，SHA256 `9BDF62BFFFB964BABD50C62F5AD2056FB7B5A1EE6AD7B5EFF15961FFA65A39D0`；保留在 `target/`，未复制到 `dist/`。
- 受影响文件：`apps/musicdesk/src/workbench.rs`、`apps/musicdesk/src/workspace.rs`、`scripts/verify-ui-layout.ps1`、`docs/architecture.md`、`docs/ui-workflows.md`、`docs/handoff.md`。Git 修改未提交/推送。

## 2026-11-15 歌词导出名称与 TTML 树文字对齐

- 歌词工作台导出默认文件名使用选中歌曲文件名主体，并按所选格式添加 `.lrc`、`.elrc`、`.ttml` 或 `.spl`；无选中歌曲时仍用 `lyrics.*`。TTML 分组/注音树的主歌词与注音文字在内容列内居中，属性列和树形层级不变。
- 验证：`cargo fmt --all -- --check`、`cargo test -p musicdesk --locked`（142 通过、0 失败、4 忽略）、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、`git diff --check` 均通过。未做真实 Windows 保存对话框鼠标验收或截图视觉验收。
- 影响文件：`apps/musicdesk/src/lyric_workspace.rs`、`apps/musicdesk/src/lyric_advanced.rs`、`docs/ui-workflows.md`、`docs/handoff.md`。工作区其余既有未提交修改保留。

## 2026-11-15 工作台文件排序、流程滚动与拖动重排（早期记录，行高结论已被后续取代）

- 当时版本的工作台文件和目录行曾统一为 80px；后续复核按用户要求恢复为 40px，只有曲库含封面的分组行保留 80px。文件内容缩进、固定组标题、排序下拉和后台元数据读取行为继续有效。
- 自动化流程列表有独立固定高度的滚动视口；单击流程只选择，双击打开编辑弹窗。流程柄拖动到另一行可调整流程顺序，编辑器内动作柄拖动可调整步骤顺序；拖动顺序作为工作流保存与执行顺序。`MUSICDESK_TEST_DATA_DIR` 同时隔离工作台测试状态文件。
- 验证通过：`cargo fmt --all -- --check`、`cargo test -p musicdesk --locked`（142 通过、0 失败、4 忽略）、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、Debug build、隔离 Release build、`git diff --check`。布局探针 `workbench-scroll` 在 `820x560` / 侧栏 240 与 `1280x800` / 侧栏 360 均通过；报告位于 `target/ui-layout-acceptance/workbench-scroll-820/` 和 `workbench-scroll-1280/`。
- 真实 Debug 窗口验收：32 个流程滚动到第 6 项；流程重排后前四项为“示例流程 01、02、00、03”；双击“示例流程 02”打开编辑弹窗；添加复制动作并拖动后，顺序从重命名/复制变为复制/重命名。验收数据位于 `target/ui-layout-acceptance/workbench-scroll-820/`。应用测试入口已将工作台 JSON 写入此隔离目录；真实用户配置 `C:\Users\rigone\AppData\Local\MusicDesk\MusicDesk\data\workbench.json` 与 `actions.json` 的时间戳未变化。用户运行的 `target/release/musicdesk.exe` 未触碰。
- Release 产物：`target/workbench-release/release/musicdesk.exe`，40,591,872 bytes，SHA256 `420CC5FD7C451801061C32F69405DA11123082AFFE6578E9D33ACA5EED55AAEE`；未复制到 `dist/`，Windows Actions 未触发。
- 受影响文件：`apps/musicdesk/src/{workbench,main,layout,smoke}.rs`、`scripts/verify-ui-layout.ps1`、`README.md`、`docs/{architecture,ui-workflows,handoff}.md`。保持当前未提交工作区，未提交或推送。

## 2026-11-15 工作台分组、流程冲突与设置滚动

- 工作台按导入目录分组、文件类型排序、拖放导入和选择集执行；曲库目录分组支持展开/收起。新建或点击流程列表项会打开流程编辑弹窗，含名称/并行度、步骤顺序、动作菜单、参数与目标文件夹；步骤体滚动、底部保存区固定。此记录建立时动作设计器等能力尚未实现，后续状态见本节“动作编辑器与步骤插入”及“动作库与流程 schema”。
- 多流程可并行；仅当两流程含相同动作 ID 且规范化文件对象有交集时询问是否继续。路径键统一分隔符、Windows 忽略大小写，以哈希集合比较；不同动作或不同文件不弹窗。实际写入仍用独占创建拒绝既存目标。未来动作需声明资源范围和并发策略，后台触发策略见 architecture.md。
- 验证：`cargo fmt --all -- --check` 通过；`cargo test --workspace --locked` 130 通过、0 失败、4 忽略；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`git diff --cached --check` 通过。Windows Release 构建交由本次推送触发的 Actions 验证，尚无结果。
- 工作流编辑器布局探针在 `820x560` 和 `1280x800` 均通过，包含 19 个步骤的长列表；证据 `target/ui-layout-acceptance/results-820x560-sidebar240-workbench-editor.json` 与 `results-1280x800-sidebar240-workbench-editor.json`。本轮真实 Windows 窗口已检查打开、选中步骤、弹窗内滚动及取消；未保存截图文件。调试构建通过；本轮没有生成/交付新版 EXE。
- 本次积累的 Rust/GPUI 实现、旧网页与 Avalonia 原型删除记录均已包含在提交 `7e0191c` 并推送到 `origin/main`；没有生成或交付新版 EXE。
- 本轮工作台代码主要在 `apps/musicdesk/src/workbench.rs`，应用状态/接线在 `apps/musicdesk/src/main.rs`，曲库分组切换在 `apps/musicdesk/src/library_workspace.rs`；本次文档同步涉及 `AGENTS.md`、`README.md`、`docs/architecture.md`、`docs/handoff.md`、`docs/ui-workflows.md`。

## 2026-11-15 工作台控制分组与曲库文件夹弹窗（本地未提交）

- 工作台不再把导入、排序、流程管理和执行操作堆在顶部工具栏：文件导入与排序下拉移到“工作文件”标题行，流程新建/导入/导出、动作库和预览移到“自动化流程”标题行；每条流程提供独立执行按钮，位于删除左侧。排序下拉保留现有“文件类型 / 路径”两种工作区排序。
- 曲库标题栏移除了独立的添加文件夹按钮；“管理音乐文件夹”在曲库页内打开弹窗，添加入口及已有的移除、自动扫描、自动匹配设置都集中在弹窗中。设置页不再包含音乐文件夹入口；Esc 可关闭弹窗。
- 验证：`cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、`cargo test -p musicdesk --locked`（137 通过、0 失败、4 忽略）、`cargo build -p musicdesk --locked`、`git diff --check` 通过。布局探针 `workbench-controls` 与 `library-folders-dialog` 在 `820x560` / `1280x800`、侧栏请求 360 均通过；证据位于 `target/ui-layout-acceptance/workbench-library-controls-820/` 与 `target/ui-layout-acceptance/workbench-library-controls-1280/`。没有做真实鼠标截图验收。
- 受影响文件：`apps/musicdesk/src/workbench.rs`、`apps/musicdesk/src/library_workspace.rs`、`apps/musicdesk/src/preferences.rs`、`apps/musicdesk/src/layout.rs`、`apps/musicdesk/src/main.rs`、`apps/musicdesk/src/smoke.rs`、`scripts/verify-ui-layout.ps1`、`docs/architecture.md`、`docs/ui-workflows.md`、`docs/handoff.md`。所有修改保留在当前未提交工作区，没有生成 release EXE。

## 2026-11-15 曲库分组标题固定与缩进（本地未提交）

- 分组模式文件夹行与歌曲行统一为 80px，歌曲项左侧额外缩进 28px。列表顶端固定显示当前最上方行所属分组；滚动时切换，固定标题仍可点击折叠分组。固定状态依据等高虚拟列表滚动偏移在行渲染闭包外计算。
- 新增分组归属映射回归测试及 `library-grouped` 布局探针检查：固定标题高度和视口边界、歌曲相对列表左侧的缩进。验证通过：`cargo fmt --all -- --check`、`cargo test -p musicdesk --locked`（138 通过、0 失败、4 忽略）、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、`cargo build -p musicdesk --locked`；布局探针在 `820x560` / `1280x800`、侧栏请求 360 均通过，证据位于 `target/ui-layout-acceptance/library-sticky-820/` 与 `target/ui-layout-acceptance/library-sticky-1280/`。这是布局探针验证，未做真实鼠标截图验收。
- 影响文件：`apps/musicdesk/src/library_workspace.rs`、`apps/musicdesk/src/smoke.rs`、`scripts/verify-ui-layout.ps1`、`docs/architecture.md`、`docs/ui-workflows.md`、`docs/handoff.md`。未生成 EXE；本工作区之前的所有未提交改动继续保留。

### 固定标题交互与滚动接替修正

- 固定标题左键按下会直接折叠/展开对应文件夹，并停止事件传递，避免操作被底层滚动列表吞掉或穿透。下一文件夹标题接近列表顶端时，当前固定标题按连续滚动偏移向上退出；新标题到顶时接替。
- `sticky_folder_tracks_the_top_visible_group` 增加中间位移与交接边界断言。完整验证通过：`cargo fmt --all -- --check`、`cargo test -p musicdesk --locked`（140 通过、4 忽略）、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、Debug/Release 构建、`git diff --check`。`library-grouped` 布局探针在 `820x560` / 侧栏240与 `1280x800` / 侧栏360通过，报告位于 `target/ui-layout-acceptance/library-sticky-interaction-820/` 与 `library-sticky-interaction-1280/`。
- 隔离 Debug 窗口真实鼠标验收：点击固定的“专辑组-00”后该组折叠，顶部切换为可见的“专辑组-02”；滚动到组间接替时观察到旧标题向上退出、新标题从下方进入并完成交接。测试数据在 `target/ui-layout-acceptance/library-sticky-interaction/`。本轮仅关闭自己启动的 Debug 验收进程；用户已有 Release 进程未操作。
- 最新 Release 构建 `target/release/musicdesk.exe`：40,400,384 bytes，SHA256 `BBDAE38B48DAE528394B8BB4DF9B777173A16E4C2CA8678661812A196717EF76`。仅在 `target/`，未复制到 `dist/`。

## 2026-11-15 动作编辑器与步骤插入（本地未提交）

- 自动化流程的动作列表显示安装动作的真实名称；选择动作可修改名称、源码和可配置参数。参数定义 UI 支持 ID、显示名、类型下拉、必填、默认值、文本输入提示、枚举选项；流程中枚举以菜单下拉选择、布尔以勾选控件，提示作为文本输入 placeholder。`.mdaction.zip` / 流程 JSON 继续携带 schema，`placeholder` 缺省兼容旧文件。
- 添加步骤按选中步骤提供“选中项前添加”“选中项后添加”；没有选中步骤时只有“添加到末尾”。新步骤会自动选中并创建参数字段。保存动作会将新 schema 与所有引用步骤对齐，移除删除字段，修复无效类型/选项值，流程版本同步到新动作版本；动作 ID 不允许编辑变更。
- 回归覆盖步骤插入边界、参数默认值/提示和旧格式兼容。最终验证：`cargo fmt --all -- --check`、`cargo test -p musicdesk --locked`（140 通过、0 失败、4 忽略）、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、Debug/Release `cargo build -p musicdesk --locked` 与 `git diff --check` 均通过。Release 构建产物 `target/release/musicdesk.exe` 为 40,390,144 bytes，SHA256 `C0B310F0BE57C28C0B8F15CCB34DE0A30E73596CAC469BFB7647A835270AD0D0`；未复制为 `dist/` 交付包。流程编辑器和动作库布局探针在 `820x560` / `1280x800` 均通过；报告位于 `target/ui-layout-acceptance/action-editor-final-820/` 与 `action-editor-final-1280/`。真实鼠标/截图验收尚未执行。
- 影响文件：`apps/musicdesk/src/workbench.rs`、`apps/musicdesk/src/main.rs`、`apps/musicdesk/src/layout.rs`、`apps/musicdesk/src/smoke.rs`、`docs/architecture.md`、`docs/ui-workflows.md`、`docs/workbench-scripts.md`、`docs/handoff.md`。既有未提交工作一并保留。

## 2026-11-15 动作库与流程 schema（本地未提交）

- 动作定义补齐类别、输入/输出、资源范围、并发策略、幂等/错误策略、权限、版本锁定和源码 SHA-256 校验。`actions.json` 独立存储动作，旧 `workbench.json` 内嵌动作可迁移。动作库支持编辑 JSON 定义/源码及 `.mdaction.zip` 独立导入导出；流程步骤按 schema 生成文字、数字、布尔、枚举、文件和目录控件，保存/导入校验类型、必填与声明字段。流程包继续保持 JSON v1 兼容。
- 独立 `.mdaction.zip` 导入会展示版本和权限差异，并要求确认后才新增/替换。流程包新增审阅弹窗，显示待安装动作的版本、许可证和权限；包内重复动作 ID 或与已安装内容冲突会在确认前整包拒绝，确认后才写入动作和流程，取消不写入。新增导入预检回归覆盖重复 ID、冲突及相同动作复用。动作库提供独立 QuickJS 样例 worker，限制内存/栈/请求/响应及 6 秒父进程超时，不暴露 Node、文件、网络或系统能力；样例只验证纯 JSON 计算，不是生产工作流执行器。动作输出会按声明字段/类型验证。自定义工作流执行、取消/进度/运行记录和后台触发仍未实现。
- 验证：流程包审阅修改后，`cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked -- -D warnings`、`cargo test -p musicdesk --locked`（137 通过、0 失败、4 忽略）、`cargo build -p musicdesk --locked`、`git diff --check` 均通过。布局探针 `workbench-flow-review` 在 `820x560` 和 `1280x800`、侧栏请求 360 均通过，报告为 `target/ui-layout-acceptance/flow-review-820/results-820x560-sidebar360-workbench-flow-review.json` 与 `target/ui-layout-acceptance/flow-review-1280/results-1280x800-sidebar360-workbench-flow-review.json`。本轮新跑的流程编辑器和动作库探针也通过，见上方“动作编辑器与步骤插入”。真实鼠标动作包/流程包确认与取消验收尚未执行。
- 修改文件：前序 `apps/musicdesk/src/workbench.rs`、`apps/musicdesk/src/main.rs`、`apps/musicdesk/src/layout.rs`、`apps/musicdesk/src/smoke.rs`、`scripts/verify-ui-layout.ps1`、`README.md`、`docs/architecture.md`、`docs/ui-workflows.md`、`docs/workbench-scripts.md`、`docs/handoff.md`，并在该阶段加强相关代码与布局脚本。此段是动作库初版完成时的历史状态；Release 产物及后续验证以本文件顶部最新交接条目为准。
- 下一步：流程包的权限确认补齐后，仍须实现生产动作 worker 的文件/元数据宿主合同和逐对象结果，再接取消、进度、运行记录；只有宿主明确支持且权限被声明的能力才开放。随后做文件触发/定时触发。

## 新对话建议从这里继续

先读本节、[architecture.md](architecture.md) 的“自动化工作台后续自动化模型”和“自动化工作台首阶段”，再读 [workbench-scripts.md](workbench-scripts.md)。当前代码的下一步建议按依赖顺序推进：

1. 动作模型、独立 `actions.json`、`.mdaction.zip`、权限差异确认和 schema 控件已有本地实现，验证结果见上。流程包现在也会先预检并审阅待安装动作权限；尚未验证真实鼠标确认/取消。
2. 把当前仅支持样例运行的独立 worker 接入工作流对象动作，明确文件/元数据读写合同和中间对象/结果；默认拒绝未支持权限，不复用来源插件 worker 作为沙箱。
3. 增加取消/进度、逐对象结果和运行记录；尚未接入的类别在预览/执行前明确阻止。
4. 再实现文件事件触发（稳定性、防抖、去重）和低频定时触发；空闲不扫描整目录，后台冲突按资源与队列策略处理。
5. 每阶段补迁移、并发/重试/覆盖测试和最小窗口 UI 验收；保留手动流程现有 `create_new` 禁止覆盖合同。

这些是建议顺序，不是已实现能力。新对话开始前先检查 `git status --short` 和 [GitHub Actions](https://github.com/Starway-air/MusicD/actions) 的 Windows 构建结果。当前仓库已推送至 `7e0191c`；本次没有生成新的发布包，最近可交付便携 EXE 仍是上文记录的 v15。

## 工作台分类路径模板（源码未发布）

- 移动/复制目标现在接受标签与文件属性模板，可按格式、文件大小档位、时长档位及歌手/专辑等字段分目录；重命名继续使用相同字段系统。模板错误、未知字段、相对目标和 `..` 会在预览阶段拒绝。目录分档阈值见 architecture.md。
- EXE：[MusicDesk-20261114-workbench-categorize-v15.exe](../dist/MusicDesk-20261114-workbench-categorize-v15.exe)，39,469,568 bytes（37.64 MiB），SHA256 `81EBE4FE1E15A2C8DEACB41169EE6DC5A8D71CC725B1238FC744B708868AC5E3`。
- 验证：`cargo fmt --all -- --check` 通过；`cargo clippy -p musicdesk --all-targets --locked -- -D warnings` 通过；`cargo test -p musicdesk --locked` 128 通过、0 失败、4 忽略；Windows release build 通过。工作台布局探针在 `820x560` 与 `1280x800`、侧栏360px通过，证据 `target/ui-layout-acceptance/results-820x560-sidebar360-workbench.json` 与 `results-1280x800-sidebar360-workbench.json`。
- 未验证项：没有进行真实鼠标截图验收、用户音频写入或在线来源测试；本次动作仅处理现有标签和路径，不触发网络服务。
- 参考 [beets path formats](https://beets.readthedocs.io/en/stable/reference/pathformat.html) 的标签模板整理方式；实现为原生 Rust 模板解析，没有复制 GPL 项目代码。

## v13 自动化工作台首阶段（2026-11-14，初始记录）

- 已实现：工作台文件快照、流程选择/命名、步骤添加/排序/删除、1–32 文件并行度、模板参数、目标文件夹选择、目标预览和执行；动作包括元数据模板重命名、复制、移动。JSON v1 流程包保留导入/导出。
- 文件目标预检覆盖批内重复、已有文件、无效路径；执行前重新预检，使用独占目标创建并同步完成后才移除移动源。
- 验证：`cargo fmt --all` 通过；`cargo check -p musicdesk --locked` 通过；`cargo test -p musicdesk --locked workbench::tests` 5 项通过。完整测试、Clippy、release 构建与 UI 布局/鼠标验收尚未运行。
- 初始限制：目录导入目前是快照，`WorkspaceFolder.monitor` 未连接；当时也未支持分类路径模板（现由上方源码改动补齐）。标签匹配、外部程序、关机、自定义动作编辑/执行、取消和逐文件进度仍待实现。非已接入动作在预览时报错。工作流出错时全批预检拒绝执行；执行中逐文件失败会报告，但其它已启动文件仍会完成。
- 当前没有生成新 EXE；此前 v12 仍是工作目录里最近的可运行版本。

## v12 当前交付与验证（2026-11-14）

- 历史产物 `MusicDesk-20261114-current-v12.exe`（38,924,288 bytes，SHA256 `CBEAA1350412D3C3463C754233AF6CCEEF0E8DF3FF9D422BC0A928ABD2011CF0`）当前已不在本机 `dist/`；不要把这条历史版本记录当成本机仍有该文件。
- 搜索/下载：平台与插件搜索并发；音质大小探测使用短时限 Range 元数据请求，超时不阻止音质选择或入队。流式候选按用户配置的来源顺序稳定合并，不因慢来源倒置优先级；仅封面编辑预览与搜索宫格显示原图分辨率。
- 插件：订阅地址可编辑；更新进行中显示禁用原因；本地重新导入低版本会要求确认覆盖。失败原因、已有更新保留和插件密钥存储规则继续有效。
- 曲库：多个文件夹、逐文件夹自动扫描/自动匹配及按目录分组；旧单目录配置迁移至列表并继续写回兼容字段。扫描器统一使用 `scan_many`。
- 验证：`cargo fmt --all -- --check` 通过；`cargo clippy -p musicdesk --all-targets --locked -- -D warnings` 通过；`cargo test -p musicdesk --locked` 119通过、0失败、4忽略；Windows release build 通过。布局探针在820×560、侧栏360px下的 library、library-list、settings-general、settings-sources 四场景通过，记录在 `target/ui-layout-acceptance/results-820x560-sidebar360-library-library-list-settings-general-settings-sources.json`。
- 限制：未在本轮做真实鼠标/截图验收、在线来源或真实Key性能测试；布局探针只证明指定窗口边界。自动化工作台（导入空间、自动化流程编辑/执行、自定义动作脚本、流程和功能包导入导出）仍未实现，不计入本 EXE 功能。
- 修复：Clippy 指出 `Scanner::scan` 包装函数在生产配置下未使用；移除包装并令扫描器回归覆盖多根目录入口。未提交或推送；工作区仍有此前大量未提交源码与旧实现删除记录。

## v11 当前交付与验证（2026-11-14）

- 产物：[MusicDesk-20261114-workspace-v11.exe](../dist/MusicDesk-20261114-workspace-v11.exe)，38,795,776 bytes（37.00 MiB），SHA256：90ECBDE1DAC04963C1F4F46F10FFDC039B73839FC6CDDC1F8278FEB72BA8F72F。便携EXE，未覆盖用户运行的旧版。
- 完成：长词打轴卡片明确宽高、整卡换行，超长单词悬浮全文；句前/句后插入采用独立图标。歌词/封面手动候选并发分批显示，首批可点，追加不打乱已显示顺序；自动匹配保留全局评分。公共与插件歌词不再串行等待。插件歌词/封面搜索关闭无关标签详情获取，标签搜索保留详情字段。
- 封面：URL合并并发/短缓存、失败可重试、共享缩略图，兼容WebP/GIF转换PNG；当前封面右下角和搜索宫格显示原图像素尺寸。显式封面选择失败不再触发全来源回搜；近期插件歌词按设置短期缓存。
- 插件：按导入包分组并进入二级页，整包启停/更新/卸载、自动更新与间隔，以及子插件独立设置。更新保留归属和能力策略；HTTP状态/超时/JSON/校验等原因可见，敏感请求参数不输出。来源页包含包名、插件名、ID、版本；音乐来源与插件采用不同图标。旧本地导入无法追溯ZIP边界时归历史组；同ID仍覆盖更新既有项，不支持重复安装同ID的两个版本。
- 检查：fmt check、Clippy all-targets -D warnings、122项测试（118通过、0失败、4忽略）、debug/release locked build通过。唯一编译提示仍为既有proc-macro-error2未来不兼容。新增旧catalog包字段迁移、诊断脱敏、无歌曲ID封面别名回归。
- 布局：820×560和1440×900，侧栏请求360，每个尺寸12场景，共24通过；包含包/插件/来源页、标签编辑、封面候选、歌词预览/逐句/打轴/长词。长词断言检查首尾词卡均在所属行内、相邻行不重叠。探针位于边框内，脚本对封面与无边框身份列采用2px/3px边框与DPI容差；不以改容差掩盖内容溢出。证据：target/plugin-v11/layout/results-*-sidebar360-batch-6bada1b78e1c.json。
- 独立探针：快/慢/错误三个来源，首批153ms、后批1612ms，错误源未阻塞；两个并发WebP请求仅1次HTTP访问，共享原图，640×480正确转换；HTTP503更新保留脚本并显示具体原因；本地ZIP两项重名不同ID导入，包ID相同。证据 target/plugin-v11/{regression-results,cover-webp-result,zip-import-result}.json。
- 真实在线：Always Online封面插件查询本次首批673ms、累计95项、总约8.4s；实际QQ封面1200×1200、469071字节，345ms，双请求复用。证据 live-stream-result.json、live-cover-result.json。网络时间不是性能承诺，未使用用户ChKSz Key，也未对用户文件写标签或整曲下载。
- 真鼠标与截图（computer-use）：宽窗长英文/中文多行打轴词卡无重叠；插件整行中间点击进包页；包级开关确实将所有子项置为false；最小窗口封面宫格能显示真实图片与1200×1200，选中后编辑预览加载正确且尺寸保留。证据 target/plugin-v11/{lyrics-wrapped-wide,plugin-package-wide,cover-grid-minimum,cover-selected-minimum}.png。测试仅涉及隔离配置与合成曲库；最终截图未重测TTML工具、播放听感和v10的Esc/滚轮缩放限制。
- 发布worker：交付EXE执行独立插件搜索返回1项、退出0；大小/哈希见 release-result.json，总验收摘要 acceptance-summary.json。源码/文档/图标改动未提交或推送；工作区仍有前序大量Rust修改与旧实现删除。target、dist和隔离配置处于Git忽略范围。
- 清理：本轮HTTP夹具服务与自建窗口15752、59876均关闭，未创建额外debugEXE副本；证据夹具保留在target/plugin-v11，未触碰历史被拒绝删除目录。后续重点：Rust SDK/内置来源迁移、插件动态参数表单、安装器/macOS仍待实现。

## v10 历史交付与验证（2026-11-14）

- 历史产物 `MusicDesk-20261114-sources-v10.exe`（37,998,592 bytes，SHA256 `10CEA5635D0A94B48A108C0CDE3A4A4819929C67960AF8280276071E5D416189`）当前已不在本机 `dist/`；不要把这条历史版本记录当成本机仍有该文件。
- 插件为独立设置分类，支持本地多选、每行一个地址批量导入、剪贴板；每项总启用、单项更新、订阅间隔、参数、移除。能力自动进入下载/标签/歌词/封面来源页，与内置项同列表独立开关和排序。既有开关/参数保留，更新不重置来源策略。能力页可就地恢复被整体停用的插件，其余能力政策保留。
- 标签、歌词和封面使用政策独立；标签同分排名、歌词同格式优先级和下载结果排序读取统一的 capability source_orders。封面候选不再借用标签开关；配置匹配缺图可搜索启用封面源。首版内置来源仍保留，正式 Rust SDK/全面插件化/动态参数表单仍待实现。
- 歌词导入支持 JSON/转义换行、连续LRC、QRC XML/词后缀与snake_case原文字段；已有SPL尾时间戳不被误拆行。TTML缩进和空注音不再占歌词行。补当前句前新增；跟随按视口/行中心对齐，尾部虚拟留白，保持用户选中/输入与滚轮暂停。
- 标签页封面双击弹窗，25%–800%按钮缩放与Ctrl/Command滚轮缩放，画布滚动和Esc关闭。共用现有草稿图片，无整库原图缓存。设置切页重置滚动位置，避免二级页从中间开始。
- 修改范围：plugins/{mod,install,bridge,ui}.rs、preferences.rs、matching.rs、tag_sources.rs、search_order.rs、lyrics.rs、lyric_workspace.rs、smooth_scroll.rs、tag_workspace.rs、main.rs、layout.rs、workspace.rs、actions.rs；debug smoke场景与布局脚本；AGENTS与架构/来源/UI/README。
- 布局检查：scripts/verify-ui-layout.ps1 在820×560与1440×900、侧栏请求360下各13场景，共26项通过（插件/详情、四来源页、保存灰态、歌词预览/逐句/打轴/长句/结构/注音）。证据 target/ui-layout-acceptance/results-*-sidebar360-batch-4ea71221d943.json，摘要 target/plugin-v10/acceptance-summary.json。这是布局与应用内动作证据，不是截图。
- 最终检查：cargo fmt --all -- --check；cargo clippy -p musicdesk --all-targets --locked -- -D warnings；cargo test -p musicdesk --locked（119项，115通过，0失败，4忽略）；debug/release locked build全部通过。新增覆盖来源顺序去重/迁移、共享订阅单项更新及失败保留、紧凑/转义LRC、TTML缩进、QRC wrapper，已有SPL和标签写入回归继续通过。
- 在线隔离：Always Online实际网易返回应用解析为54行/54词，QQ51行/357词，汽水46行/315词；酷狗此次空结果。证据 target/plugin-v10/*（公开样本、不含用户凭据）。独立release worker搜索返回2项，退出0，证据release-worker.json。没有用户原始异常歌词，不能宣称与用户那一份逐字复现，也未重新下载整首歌曲或写用户曲库。
- 真鼠标（computer-use技能）：820×560/侧栏320，独立插件分类、来源整行导航、标签插件开关只禁用searchSongs（保持getLyrics/searchCovers）、封面双击弹出及按钮100%→125%已验证。初次测试发现Esc路由遗漏并已修正。后续新窗口截图接口返回foreground window did not report a process id，最终Esc/滚轮缩放、TTML和居中跟随未完成新截图鼠标复核，不将布局探针冒充截图。
- 居中探针：独立前台debug场景lyrics-center的第88句距视口中心0.34px，target/plugin-v10/center-layout.json。隐藏窗口异步跟随场景不会稳定重绘；不计入批量通过数。开发中发现List逐行闭包内查询ListState会RefCell重入，已提前捕获视口消除；新进程长列表场景存活并输出居中边界。
- 清理：本轮87,357,440-byte临时debug验收副本 target/MusicDesk-v10-visual.exe 的删除被自动审批以 blocked by policy 拒绝，未绕过，已停止运行并保持Git忽略。此前被拒绝的历史参考目录未触碰。
- Git：main，仍有前序大量未提交/未跟踪Rust源码及旧网页/Avalonia删除记录；本轮未提交/推送，未恢复历史实现。target和dist及隔离插件catalog均已确认Git忽略。
- 下一步：若Always Online原始异常仍在，拿该版本原文验证；恢复computer-use后复核最终Esc/滚轮/TTML截图；扩展动态参数表单及内置源迁移。当前在线解析成功不能保证所有第三方下载服务长期可用。

## 当前目标与完成状态

当前有效产品为 Rust + GPUI 的 Windows 音乐下载与标签管理应用。v12 在 v11 基础上完成搜索探测优化、候选来源优先顺序、插件订阅与本地版本覆盖体验、多曲库目录配置；v11 完成分批匹配、封面缓存与尺寸、插件导入包管理和长词布局（见上）；v10 完成插件分类独立、按能力统一来源管理、歌词导入兼容/居中与封面预览；v9 完成打轴高亮几何补修、TTML工具滚动/紧凑布局、总时长、设置整行导航、独立背景人声、工具歌词头清理，以及 JavaScript 来源插件首版。

- 主唱左/对唱右互斥；背景人声独立，切换声部不会清除。逐词卡片固定字重、时间戳不换行；播放显示当前/总时长。
- TTML树行48px，属性表单响应式高度与独立平滑滚动；输入框滚轮可传外层。设置下载位置/音乐来源/保存方式等统一整行导航。
- QuickJS独立worker，不捆绑Node/Python；支持LX musicUrl与Lyrico标签/歌词/封面协议。本地JS/ZIP、网络订阅、剪贴板；来源启停/优先级/能力开关、用户参数系统凭据库、自动更新1–8760小时、坏更新保留旧代码。
- 五个指定LX raw地址均实际订阅导入；Lyrico源码ZIP与正式发布ZIP均导入七项。指定catalog.json当前404，已限定回退到同仓库正式整包。Reqwest显式开启系统代理，修复浏览器可达而应用raw订阅直连超时。
- 原有内置来源仍保留，正式Rust动态SDK、全部来源插件化/无插件隐藏功能、咪咕搜索、动态参数表单尚未完成；不能宣称完整Node兼容或所有源在线可用。

以下为v8继续有效的界面能力：

- 歌词列表由固定高度 uniform list 改为变高虚拟 ListState：普通短句最小42px，空译文/音译不留占位；时间和序号置顶，打轴词块自动换行。模式、宽度、句/词轴开关或文档变化后重测。
- 搜索、曲库、歌词共享按帧指数收敛的滚动；滚动条固定视口右侧，拖动/键盘定位接管动画，滚轮后短暂暂停播放跟随。空闲不安排动画帧。
- 歌词详情、标签草稿与设置表单共用滚轮 Capture，鼠标位于单行输入框仍滚动外层；歌词原文保持自身文本滚动。
- 鼓点输入校准改工作台弹窗，按钮/判定文案明确；关闭或Esc停止音频并返回原模式。

以下为继续有效的已有能力：

- 标签与歌词来源独立启用/排序，11 项来源都可配置，AMLL/LrcShare 标签源默认关闭；歌词专用候选查询遵守歌词来源配置。同分标签候选按来源优先级排列。
- 歌词工作台四个主入口：预览、逐句、原文、打轴。逐词卡片并入逐句详情；分组/注音和延迟校准从工具入口进入。共享内容框，窄窗口上下布局，带频谱的最小窗口仍显示完整普通词卡片；长句词组纵向滚动查看。
- 预览/逐句/打轴可切换播放跟随，当前行和词分别高亮；双击行/词定位并播放。跟随不改变编辑选中与未提交输入；波形/频谱时间窗居中播放点且保留缩放。
- 参考 SPW Lyrics 的智能词轴 F/G/H 行为；首词首次 G 只锚定，随后闭合连接，句末保留间隙；停止/结束禁用录入。句词待提交编辑整体校验，无效词轴不部分写入译文。
- 工具栏分播放/录入两组，平移框 88px，提供提前/延后。播放结束停止高频轮询，空闲回到低频。
- 标签页保存修改按真实差异、只读、覆盖策略、歌词保存方式和有效性灰态禁用；输入改回原值即禁用，保存后重新比较实际文件。封面基线在 blocking worker 回读。
- 实际保存验收发现年份旧实现未写入 ID3v2/MP4，已修复 RecordingDate 映射及年月日精度保留，关联年份/日期回读刷新且保护保存期间的新输入。四位年份/音轨序号无效时禁用保存。
- 下载、标签、歌词来源二级入口整行点击，含文字与空白区；统一设置 group 使用纵向 flex 和 min-width:0，解决控件对齐但整体溢出窗口问题。
- 沿用 22 项 MetadataField、五格式读写、校准/英语音节/TTML 结构工具；与参考插件的具体边界见 [lyrics-and-sources.md](lyrics-and-sources.md)。

v9受影响模块：新增 plugins/{mod,engine,host.js,install,bridge,ui}；调整main/provider/domain/actions/matching/tag_sources/settings、lyric_workspace/lyrics/lyric_advanced/workspace/preferences/ui/tag_workspace/smoke；Cargo依赖与锁、QuickJS/rquickjs许可。文档同步architecture、ui-workflows、lyrics-and-sources、README与AGENTS。原smooth_scroll及旧布局改动仍在工作区。

## 本地交付物

最新便携版：[MusicDesk-20261114-workbench-categorize-v15.exe](../dist/MusicDesk-20261114-workbench-categorize-v15.exe)。本机 `dist/` 当前还保留 v11；v10 与 v12 历史产物已不存在。`dist/` 被 Git 忽略，克隆后不会自动获得这些文件。

| 属性 | 值 |
| --- | --- |
| 大小 | 39,469,568 bytes（37.64 MiB） |
| SHA256 | 81EBE4FE1E15A2C8DEACB41169EE6DC5A8D71CC725B1238FC744B708868AC5E3 |
| 类型 | Windows x64 便携 EXE；无安装/卸载向导 |

v15 release构建与复制后已核对源/目标SHA256。v15 不包含后续工作区改动；最新工作区 Release 产物及路径见本文件顶部本轮记录。不要强制结束用户运行版本。

## 验证与证据边界

### v9 本轮验证（2026-11-13至14）

- fmt检查、clippy all-targets且-D warnings、debug/release构建通过；113项测试中109 passed、0 failed、4 ignored（3在线诊断、1硬件播放）。新增独立背景人声TTML回读、工具头清理、LX回调/Promise、Lyrico宿主、AES/XML命名空间、死循环中断/错误恢复、禁用能力、跨插件ID隔离、单词行词轴和坏更新保留偏好的回归。依赖future-incompatibility提示仍在。
- 820×560（请求侧栏360，实际320）和1440×900（侧栏360）各11个相关场景通过：lyrics-preview、lyrics、lyrics-timing、lyrics-wrapped、lyrics-structure、lyrics-ruby、settings、settings-sources、settings-plugins、settings-plugin-details、search。探针报告在target/ui-layout-acceptance/results-*-sidebar360-batch-*.json；最终汇总v9-acceptance-summary.json标明本轮文件。
- 真实@oai/sky鼠标/截图：背景开启后由主唱切到对唱仍保持开启；悬停歌词与TTML时间输入框滚轮能滚动表单；点击设置音乐来源和插件行中间进入；优先级按钮只换序不进详情。10秒合成静音音频中双击2秒词，在2.014秒观察当前词高亮且三个时间戳/词卡不挤压，总时长正确10秒；TTML工具树及表单紧凑排列、表单滚轮通过。截图仅在工具会话输出，无独立PNG；不等于人工听感验收。
- 独立worker真实在线：七项Lyrico封面搜索均返回结果；网易/QQ/酷狗/汽水返回歌词，Apple/LrcShare对测试曲返回空列表（无用户Key）。Huibq曾解析成功且Range取16字节返回206 audio/mpeg；恢复系统代理后复测三项解析均失败，故不能保证当前线路可下载。六音/Flower/Huibq初始化通过；LX官方与Juhe初始化失败，Juhe配置端点曾返回429，其他失败原因未完全确认。
- 网络订阅与更新：Lyrico正式整包回退实际imported7；五个指定raw均imported1。回环HTTP夹具先导入v1、提供坏脚本更新，确认旧代码保留且有错误状态；再提供v2，updated1且恢复。结果target/plugin-v9/update-regression.json。ZIP路径越界/体积、禁用能力、超时恢复有单元回归。剪贴板UI使用同一import入口，未通过真实系统剪贴板导入执行下载脚本。
- 隔离证据target/plugin-v9、plugin-v9-network、plugin-v9-update、plugin-v9-lx与ui-layout-acceptance；catalog含完整来源脚本，诊断只看摘要，不能整文件输出或提交。无真实用户曲库/Key操作，插件凭据测试命名空间独立。尚未完整在线跑“插件搜索→加入队列→音频全部下载→自动标签→重启回读”；原下载/写入离线回归通过。

### v8 历史验证（不替代v9在线/插件验收）

- fmt、clippy all-targets（-D warnings）、debug/release 构建通过。97项测试中94 passed、0 failed、3 ignored（2在线诊断，1音频硬件）。新增滚动双向单调收敛测试；原写入/保存/来源/词轴等回归通过。依赖 proc-macro-error2 的 future-incompatibility 提示仍在。
- 两组布局：820×560（请求侧栏360，实际320）与1440×900（侧栏240）各20场景，共40通过，覆盖歌词四模式与高级工具/换行/跟随/工作流、保存状态、设置和来源、搜索、曲库两视图。补入句/词轴布局缓存键后另重跑两尺寸8场景；最终补齐撤销/换曲失效处理后，再跑最小窗口工作流（含undo/redo）、预览、换行和校准4场景。布局与真实鼠标验收是不同证据。
- 真实 computer-use @oai/sky：最小窗口短句预览完整7行；18词打轴分成多行并滚到第18词；搜索双向滚动，曲库列表/宫格滚动；歌词时间、标签歌手、API输入框悬停滚轮均带动外层表单；滚动条位于视口右边，暂停后拖回顶部且首次滚轮继续有效；校准入口/关闭/Esc返回原模式通过。
- 使用45秒静音合成音频验证播放跟随，在14.861s和30.640s观察对应行/词高亮与视口跟随；不等于人工听感或本轮重新测量硬件延迟。
- 原生滚轮初验发现 request_animation_frame 在输入阶段触发 GPUI 断言，改为 refresh + on_next_frame 后复验通过。亚像素控件边缘允许1px以内取整误差，仍检查对齐和窗口边界。
- 全部使用 target/ui-native-v8* 隔离数据和测试音频，未读写用户曲库、未使用真实Key或重新验证在线服务。截图在工具输出内观察，没有独立PNG。v7的保存/写入/来源和文件交互证据只作历史参考。

证据位于被忽略的 target/ui-layout-acceptance：results-820x560-sidebar360-batch-5e57b2602644.json、results-1440x900-sidebar240-batch-5e57b2602644.json为40场景坐标与动作结果。8场景报告以 lyrics-preview-lyrics-timing-lyrics-wrapped-lyrics-calibration 后缀命名；最终4场景报告为 results-820x560-sidebar360-lyrics-workflows-lyrics-preview-lyrics-wrapped-lyrics-calibration.json。汇总见 v8-acceptance-summary.json。target/ui-native-v8 包含已修复崩溃的诊断，后续fixed/final/play目录用于通过后的鼠标验收。

可复现：仓库根目录设置 GPUI_FXC_PATH=D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe，执行 cargo fmt --all -- --check、cargo clippy -p musicdesk --all-targets --locked -- -D warnings、cargo test -p musicdesk --locked、cargo build -p musicdesk --locked、cargo build -p musicdesk --release --locked。布局调用 scripts/verify-ui-layout.ps1，Pages 为 lyrics-preview、lyrics、lyrics-words、lyrics-timing、lyrics-wrapped、lyrics-waveform、lyrics-follow、lyrics-raw、lyrics-structure、lyrics-ruby、lyrics-calibration、lyrics-workflows、settings、settings-sources、settings-tag-sources、settings-lyric-sources、tags-save、library、library-list、search。脚本只结束自己创建的进程；release 不响应 debug 隔离配置。

## Git 与移机状态

当前分支为 `main`，HEAD `a0aa700`；本轮没有提交或推送，也未触发远端 CI。`origin` 为 https://github.com/Starway-air/MusicD.git；本轮没有检查远端最新状态。

当前 `git status --short` 显示 15 个已修改文件：`README.md`、`apps/musicdesk/src/{layout,library_workspace,lyric_advanced,lyric_workspace,main,preferences,smoke,workbench,workspace}.rs`、`docs/{architecture,handoff,ui-workflows,workbench-scripts}.md`、`scripts/verify-ui-layout.ps1`；没有未跟踪文件。源码和文档改动均未提交，远端尚不包含这些功能。`target/` 与 `dist/` 保持忽略；不要恢复或覆盖用户已有修改。

交接前运行 git status --short 和相关 diff，按当前真实状态更新本节；上述快照不能替代检查。不要恢复旧实现、盲目 git add -A，或清理尚未提交的新源码。target/、dist/ 不上传；配置和凭据不从工作目录打包。

推荐移机工作流：在 Mac 或 Windows 编辑源码并提交，Windows 本机或 GitHub Actions 编译 Windows EXE；使用同一分支同步，避免复制 target。Mac 本地 GPUI 构建不能直接作为 Windows 发布包，macOS 依赖和运行行为还需单独验证。

当前 windows.yml 在 main/master push、PR、手动触发和 v* 标签时运行，执行 fmt、workspace test、Windows MSVC release；查找 SDK x64 fxc，上传 musicdesk-windows-x64 artifact（14 天），v* 标签附加发布 EXE。当前 CI 没有 clippy 检查步骤、UI 验收、macOS job 或安装器；不要把本机通过写成远端已通过。

本机工具位置仅供诊断：Visual Studio 在 D:/Visual Studio/Community，Windows SDK 在 D:/Windows Kits，ffmpeg 在 D:/ffmpeg/bin/ffmpeg.exe。ffmpeg 用于夹具/检查，不是应用运行依赖；其他机器无需照搬目录。

## 已知限制与后续工作

| 状态 | 内容与完成判据 |
| --- | --- |
| 部分验收 | v9通过两尺寸布局与真实声部/高亮/设置/TTML鼠标验收；真实在线结果见上方。文件打开/定位及人工听感未在v9重复 |
| 待验收 | 使用用户授权的真实 Key 验证搜索、实际音质、下载后标签、各歌词源、封面和错误恢复；离线测试不能替代 |
| 已实现首版 / 待扩展 | QuickJS独立worker、LX/Lyrico兼容、导入/启停/凭据/订阅更新；待实现Rust动态SDK、内置源迁移及无来源隐藏入口、咪咕搜索与动态参数表单 |
| 待实现 | EXE 安装/卸载向导、发布签名与更新策略；当前只交付便携 EXE |
| 待实现 | macOS 构建、平台交互验收与 CI |
| 已实现 | v6 鼓点输入延迟校准、英语音节拆分、TTML 树形分组与注音编辑；时钟/MAD、字词时间保留、命名空间与读音回归通过 |
| 待实现 | 自动空拍判定、艺术家图片专用标签、同专辑整组确认写入及宿主联动；完整 TTML2 排版/帧时基不在当前保证范围 |
| 当前限制 | 队列不跨重启持久化，无跨重启断点续传；音频与 sidecar 不是联合事务 |
| 已实现首阶段 / 待扩展 | 工作台文件快照、目录分组、拖放/批量选择、文件类型排序、流程 JSON v1 与编辑弹窗；支持标签化重命名、复制/移动和分类路径预览/执行。仍待目录变更跟踪与后台触发、标签匹配/外部程序等动作执行器、独立动作设计/包管理、schema 参数表单、取消/逐对象进度及运行记录 |
| 演进建议 | actions.rs 与单 crate 职责较大，随具体功能拆模块；不要为整理文档立即大重构 |

公开来源协议会变更，新增源要补限流、大小/超时、候选排名、歌词转换及失败回退验证。应用不能承诺来源永远可用或所有格式都能写入全部标签。

## 清理与 Git 边界

本轮临时回环HTTP服务已关闭；合成音频、来源包和回归结果保留作复现证据，均在target忽略目录。未生成额外debug EXE副本，不尝试重删此前被自动审批拒绝的历史目录。

v9与v7清理记录仅作为历史审计，不代表当前进程/文件状态。2026-11-15复核：PID73600 未运行，`target/debug/musicdesk-ui-v7.exe` 与 `musicdesk-ui-v7-final.exe` 均不存在；本轮构建的 `target/debug/musicdesk.exe` 已通过界面检查后关闭。`target/references` 仍存在于 Git 忽略目录，没有删除。target/ 与 dist/ 保持忽略；未提交/推送，用户运行中的旧版未被结束或覆盖。

## 下次交接更新模板

更新本文件相应章节，替换过期状态，不追加整段聊天流水：

- 日期、当前目标、完成项与尚未完成项。
- 受影响模块、改变的行为合同和关键决策链接。
- 本次实际运行的验证、结果、证据位置与未验证范围；引用旧结果时注明来源。
- 交付物路径、版本、大小与 SHA256；本机和远端状态分别说明。
- 当前 Git 状态、未提交内容和接手时必须保护的文件。
- 已知问题、阻塞条件与下一步可检查的完成判据。
