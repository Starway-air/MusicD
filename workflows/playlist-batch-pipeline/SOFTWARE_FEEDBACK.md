# MusicDesk 工作台自动化开发反馈清单

> 记录时间：2026-11-28  
> 调研背景：在不修改软件源码的前提下，为 MusicDesk 设计并打磨首个核心自动化流程（「歌单网页链接提取 → 用户选歌 → 多线程多连接下载 → 标签/歌词/封面匹配 → 自定义命名并移动归档」）时，通过核对工作台引擎、宿主 API 与编辑器源码发现以下现存缺陷与能力缺口，整理如下供软件开发团队统一修复完善。

---

## P0 · 核心流程阻塞与体验缺口

### 1. 缺少“运行中途交互式曲目勾选”机制（动态 Checkbox 选歌节点）
- **源码定位**：[run_view.rs](../../apps/musicdesk/src/workbench/run_view.rs#L32-L44)、[workbench.rs](../../apps/musicdesk/src/workbench.rs#L5272-L5301)、[workbench.rs](../../apps/musicdesk/src/workbench.rs#L7860-L7871)
- **现状说明**：
  - 当前 `RunDialog` 仅有「运行输入 → 操作预览 → 执行结果」三阶段，且全部 `runtime_inputs` 只能在运行开始前静态填写。
  - `InputKind::MultiChoice` 必须在动作/流程定义期写死 `choices`（上限 64 项），无法在「歌单解析」完成后把实时解析出的歌单曲目渲染为带默认全选复选框的列表，让用户勾选部分歌曲后再继续下载。
- **影响**：目前只能用序号表达式、关键词过滤或外部 `[x]` 文本清单代替，无法实现直观的一键默认全选 + 手动取消勾选体验。
- **建议修复**：
  1. 在 `RunPlan` / `RunDialog` 引入可交互的“中途确认/选歌”阶段（或直接在「操作预览」阶段为 `plan.playlist_tracks` 渲染带复选框的曲目列表，默认全选），允许用户取消勾选不需要的曲目后再点击「执行」；
  2. 或在宿主层提供交互式确认协议（如 `InteractiveSelection` 暂停态）。

### 2. 下载与下游匹配/移动之间缺少“逐曲流式流水线（Streaming Pipeline）”
- **源码定位**：[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L1592-L1829)
- **现状说明**：
  - `execute_regular` 使用 `buffer_unordered(concurrency)` 等待**全部**歌曲下载完毕收集 `downloaded_paths` 后，才构建 `downstream_steps` 的 `sub_plan` 统一开始标签匹配与后续移动。
  - `sub_plan` 内部同样存在阶段栅栏（先跑完所有非脚本动作，再分批执行脚本动作）。
- **影响**：单曲下载完成后无法立刻进入标签匹配与移动归档（无法“边下边匹配边归档”），总耗时等于三阶段串行叠加，未能充分发挥流水线并发优势。
- **建议修复**：将 `download_stage -> downstream_steps` 改造为基于异步通道（`tokio::sync::mpsc` / bounded channel）的逐曲流水线：每首歌曲下载落盘后立即投递给匹配 worker 池，匹配完成立即进入重命名/移动 worker 池，真正实现全流程流水线并发。

### 3. `execute_non_script` 忽略步骤编排顺序，先执行“重命名/移动”再执行“自动匹配”
- **源码定位**：[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L1350-L1463)、[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L2146-L2186)
- **现状说明**：
  - 在 `prepare_file` 中，内置 `AutoMatch` 被放入 `file.auto_matches`，而内置 `Rename`/`Move`/`Copy` 被放入 `file.operations`，且在**匹配尚未执行前**就用旧的 `metadata_cache` 计算了目标文件名与目录！
  - 执行时 `execute_non_script` 固定先循环 `self.operations`（第 2146 行），再循环 `self.auto_matches`（第 2176 行），完全无视用户在流程图中把「自动匹配」排在「重命名/移动」之前的顺序。
- **影响**：用户按直觉编排 `[下载 → 自动匹配 → 重命名 → 移动]` 时，内置重命名/移动实际会先用未匹配的残缺标签改名并移走文件。
- **建议修复**：按 `flow.steps` 的实际顺序执行，或在 `AutoMatch` 完成后重新读取最新标签再计算 `Rename` / `Move` 目标路径。

---

## P1 · 动作脚本与宿主能力缺陷

### 4. `.mdaction.js` 源码格式未序列化与解析 `@target` / `@category`
- **源码定位**：[action_source.rs](../../apps/musicdesk/src/workbench/action_source.rs#L960-L1084)、[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L1042-L1049)
- **现状说明**：
  - `render_action_source` 不输出 `@target`，`parse_action_source` 也不解析 `@target`，一律默认 `ActionTarget::AudioFile`。
  - 但 `RunPlan::prepare_inner` 明确要求无工作文件前置流程脚本必须是 `!matches!(action.target, AudioFile | MusicLibrary)`。
- **影响**：独立导出或导入 `.mdaction.js` 的歌单解析/筛选等全局动作，会退化成 `audio_file` 目标而在无工作文件流程中无法运行（目前只能靠 `.mdactions.json` / `.mdflow.json` 保留 `target`）。
- **建议修复**：在 `.mdaction.js` 头部注解增加 `@target` 与 `@category` 字段的读写支持。

### 5. `ctx.fs.moveFile` / `copyFile` 在 `dryRun = true` 时校验目标父目录必须存在，与 `ctx.fs.ensureDir` 冲突
- **源码定位**：[host_api.rs](../../apps/musicdesk/src/workbench/host_api.rs#L267-L339)、[workbench.rs](../../apps/musicdesk/src/workbench.rs#L6232-L6242)
- **现状说明**：
  - `ctx.fs.ensureDir` 在 `dryRun = true` 时正确地不创建真实目录；
  - 但 `ctx.fs.moveFile` / `copyFile` 在 `dryRun = true` 时仍会调用 `destination()` -> `parent.canonicalize()`（`host_api.rs:277`），若目标是新建子目录（如按歌手/专辑建目录），预览/沙箱会直接报错「目标目录不存在或不可访问」。
- **影响**：脚本无法在 `dryRun = true` 下连续模拟 `ensureDir` + `moveFile`，只能自行跳过 `dryRun` 下的 `moveFile` 调用。
- **建议修复**：在 `dryRun = true` 分支下允许目标父目录尚未存在（仅校验最近已存在祖先目录合法性与文件名合法性），或在当前会话 `effects` 中记录已预览的 `ensureDir`。

### 6. QuickJS 脚本动作存在 28 秒 JS 执行与 30 秒进程硬超时，与 `ctx.download.tracks` / `ctx.match.autoBatch` 冲突
- **源码定位**：[workbench.rs](../../apps/musicdesk/src/workbench.rs#L7046-L7050)、[workbench.rs](../../apps/musicdesk/src/workbench.rs#L7403-L7407)、[workbench.rs](../../apps/musicdesk/src/workbench.rs#L7489)
- **现状说明**：普通脚本动作固定 28s JS 中断与 30s worker 超时（即使 `ctx.download.tracks` 和 `ctx.match.autoBatch` 本身在 Rust Tokio 中并发执行大批量网络任务）。
- **影响**：在自定义脚本中直接批量下载/匹配较长歌单极易触发 30 秒被强杀。
- **建议修复**：区分脚本自身纯 JS 计算时间与阻塞等待宿主网络/下载/匹配 API 的时间，或在宿主批量 API 执行期间允许更长的超时预算并上报实时进度。

### 7. `musicdesk.download_tracks` 与内置文件操作的功能缺口
- **源码定位**：[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L926-L935)、[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L1067-L1074)、[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L1612-L1616)、[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L2146-L2175)
- **具体问题**：
  1. **无法步骤级自定义命名模板与连接数**：`download_stage` 强制读取全局 `app_settings.download_filename_template` 与 `app_settings.download_connections`，步骤参数和 `ctx.download.tracks` 均无法按流程覆盖命名模板或单曲连接数（1–16）。
  2. **空过滤结果回退 Bug**：`run_plan.rs:932` 与 `1070` 使用 `!items.is_empty()` / `!parsed.is_empty()` 判断是否覆盖 `plan.playlist_tracks`。当上游筛选步骤返回空数组 `[]` 时，引擎会悄悄回退使用更早步骤未筛选的旧歌单继续下载！
  3. **内置 `rename_file` / `move_file` 不同步外挂歌词**：生成 `.lrc` / `.ttml` 后使用内置重命名/移动，仅移动音频本身，外挂歌词会遗留在原目录。
  4. **单曲文件名自定义需在下载后或通过插件命名**：目前若想“直接按自定义模板下载落盘并避免先下到暂存目录再重命名”，需要 `musicdesk.download_tracks` 原生接收可选 `filename_template` 与 `connections` 参数。

---

## P2 · 一致性、信息保真度与预览细节

### 8. 流程与步骤并行度校验上限不一致（UI 64 vs 后端校验 32）
- **源码定位**：[flow_editor.rs](../../apps/musicdesk/src/workbench/flow_editor.rs#L222)、[settings.rs](../../apps/musicdesk/src/settings.rs#L232) vs [workbench.rs](../../apps/musicdesk/src/workbench.rs#L7903)、[workbench.rs](../../apps/musicdesk/src/workbench.rs#L7923)
- **现状说明**：设置与流程编辑器提示并行度范围为 `1–64`，但 `validate_workflow` 与编辑器步骤保存检查仍限制在 `1..=32`，填写 `33–64` 会在校验/导出/导入时报错。
- **建议修复**：统一前后端上限（均设为 `64` 或均设为 `32`）。

### 9. 歌单解析信息丢失与下载预览路径未复用命名配置
- **源码定位**：[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L155-L159)、[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L1142)、[run_plan.rs](../../apps/musicdesk/src/workbench/run_plan.rs#L1804)、[workbench.rs](../../apps/musicdesk/src/workbench.rs#L5819-L5840)
- **具体问题**：
  1. `PlaylistTrack` 仅保留 `title`、`artist`、`album`，丢弃了原平台的歌曲 ID、时长、曲序以及歌单标题，导致下载阶段只能重新按关键词搜歌匹配，偶发重名翻唱误匹配。
  2. `RunPlan::prepare_inner` 第 1142 行预览下载路径硬编码为 `"{} - {}.mp3"`，未复用第 162 行已有的 `track.preview_path(...)`（导致预览显示与实际设置的命名模板/目录归档模式不一致）。
  3. `download_one_track`（`workbench.rs:5819`）仅按 `[bool; 3]` 传入 `netease/qq/kugou` 平台开关，无法指定插件或子音源，且选曲评分未综合时长与专辑。
  4. `sub_plan.execute_with_progress(..., None)`（`run_plan.rs:1804`）未传递外层 `grant`，若下载后紧接系统命令步骤会被权限检查拦截。
