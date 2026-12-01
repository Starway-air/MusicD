# 当前交接状态

最后核对日期为 2026-12-01。项目规则见 [AGENTS.md](../AGENTS.md)，工作台定义和宿主 API 文档见 [workbench-scripts.md](workbench-scripts.md)，界面约定见 [ui-workflows.md](ui-workflows.md)。

## 音频输出二级设置页与批量导出 UI 修复 · 2026-12-01

- **音频输出设备二级设置页**：`apps/musicdesk/src/preferences.rs` 新增 `SettingsPage::AudioOutputs`（父页为 `General`，进入即刷新系统音频输出设备列表）；「设置 → 通用」精简为 `ui::navigation_row` 入口显示当前选中设备并跳转；同步更新 `apps/musicdesk/src/lyric_advanced.rs`、`apps/musicdesk/src/main.rs` 的引导路径文案与 [ui-workflows.md](ui-workflows.md)。
- **批量导出扩展包与复选控件修复**：
  - `apps/musicdesk/src/ui.rs` 修复 `ui::check_toggle` 在 `title.is_empty()` 时的多余间距与空文本占位，渲染为居中 `28×28` 勾选按钮。
  - `apps/musicdesk/src/packages/ui.rs` 优化 `render_bulk_export_dialog`：跳过 0 项空分组标题、支持整行点击切换并去除嵌套复选框冗余包装、统一头部控制栏/分组对齐、空状态居中并调整空态弹窗高度上限。
- **UI 验证用例与脚本兼容修复**：`apps/musicdesk/src/smoke.rs` 与 `scripts/verify-ui-layout.ps1` 新增 `settings-audio-outputs` 布局回归用例，并修复验证脚本在 Windows PowerShell 5.1 下长批次文件名 SHA-256 与 UTF-8 JSON 读取兼容问题。
- **全量离线与 UI 验证证据**：
  - `scripts/verify-ui-layout.ps1`（覆盖 `package-bulk-export`、`package-bulk-export-empty`、`package-import`、`package-import-preview`、`settings-general`、`settings-audio-outputs` 于 `820x560` 侧栏 `320` 与 `1280x800` 侧栏 `240`）：12 组全部通过。
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked --offline -j 2`：**379 通过、0 失败、5 忽略**
  - `cargo build -p musicdesk --locked --offline -j 2`（`CARGO_INCREMENTAL=0`）与 `cargo build -p musicdesk --release --locked --offline -j 2`：通过（**0 编译警告**，仅锁定依赖 `proc-macro-error2 v2.0.1` 未来兼容提示；`Cargo.lock` SHA-256 `66C9DC5124E04CB11221AD1E5381B81F4EC06A502AD93EDD05C9D69104E699E` 未改动）
  - 最新便携版产物：`dist/musicdesk-1.0.0-20.exe`，`54,870,528` 字节，SHA-256 为 `78E8466E3F27430B121EAE118F1CCE31E273BDEF78C3A6FC7A355DF73B533922`（未关闭任何运行中进程）。

## Folium 全链路闭环、音频输出设备选择与歌单流程包升级 · 2026-12-01

- **Folium 2 全链路闭环与 `data:` 协议支持**（`apps/musicdesk/src/plugins/{install.rs,engine.rs,host.js,mod.rs,bridge.rs}`、`download.rs`、`matching.rs`）：
  - `unpack_folium` 将 `search@1` 同步映射为 `search`、`searchSongs` 与 `searchCovers`（去重保序），使 Folium 音源完整参与下载搜索、标签候选、封面候选及来源优先级管理；`folium_metadata` 接入 `songs@1` `getSong` 补全专辑歌手、流派、年份/`release_date`、曲号、碟号、ISRC、作曲与作词；`folium_lyrics` 接入 `selected_lyrics` 与 `best_lyrics_ranked` 跨源搜索评分及双语 TTML 合成；修复 `search_downloads_for_platform` 对 `folium` / 插件 ID 筛选误报错，并在 `resolve_folium` 回填探测文件大小与 `PluginHealth` 连续失效计数。
  - `folium_client_script` 按 UTF-8 字符边界跳过注释与字符串字面量再拦截代码级 `import`，兼容 `export default [async] function`、`export [async] function activate` 及 `export default <expr/arrow>`，并在 `host.js` 等待异步 `activate(folium)` 完成后再派发请求。
  - 下载器 `DownloadManager::stage_transfer` 新增 `data:audio/*` 解码与原子落盘（兼容无 padding base64 与百分号编码，上限 192 MiB，支持进度与取消）；封面加载 `fetch_cover_uncached` 新增 `data:image/*` 解码（上限 10 MiB）。
- **可配置音频输出设备与异步非阻塞鼓点校准**（`apps/musicdesk/src/{settings,lyrics,audition,calibration,overlays,main,preferences,lyric_advanced}.rs`）：
  - `AppSettings` 新增 `audio_output_device: Option<String>`（默认 `None` 为系统默认），「设置 → 通用 → 音频播放」新增声卡枚举胶囊选择与刷新按钮（`spawn_blocking` 后台枚举，已断连设备明确提示）。
  - 鼓点校准全面移除主线程同步 `Playback::samples` 与 `OutputStream` 析构，统一经 `AuditionPlayer::open_samples` 在独立 `musicdesk-audio` 线程按所选输出设备异步开流与释放（15 秒超时保护，`Escape`/切歌/退出即时取消并通知后台释放）。
- **歌单批量流程包升级（`v1.2.0`）与 CI 门禁补齐**（`workflows/playlist-batch-pipeline/*`、`packages/format.rs`、`.github/workflows/windows.yml`）：
  - 将 3 个动作源码（`.mdaction.js`）、`.mdactions.json`、`.mdflow.json` 同步升级至 `1.2.0`，补齐 `@target`/`@category`、一般/高级参数分级、步骤单曲连接数 `1–16` 与插件/子源文本筛选，新增原生扩展包 `playlist-batch-pipeline.mdpkg.json` 及端到端一致性回归测试；在 Windows CI 工作流补入 `cargo clippy --workspace --all-targets --locked -- -D warnings`。
- **全量离线验证与交付物**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked --offline -j 2`：**379 通过、0 失败、5 忽略**（新增 8 项回归测试覆盖 `data:audio/*` 下载、`data:image/*` 封面、Folium 语法/全链路、音频输出设备设置、异步校准状态机与流程包一致性）
  - `cargo build -p musicdesk --locked --offline -j 2` 与 `cargo build -p musicdesk --release --locked --offline -j 2`：通过（**0 编译警告**，仅锁定依赖 `proc-macro-error2 v2.0.1` 未来兼容提示；`Cargo.lock` 无改动）
  - 最新便携版产物：`dist/musicdesk-1.0.0-19.exe`，`55,241,216` 字节，SHA-256 为 `23EF22D5465FE0C1070428CB8F0BD3E515755485FFB14CCACCD4310E75F86016`（未关闭任何运行中进程）。
- **尚未验证 / 后续复核**：本轮未在真实交互桌面会话中进行切换声卡后的实际硬件出声、鼓点跟拍实测与外部社区 Folium ZIP 在线拉取，请直接打开 `dist/musicdesk-1.0.0-19.exe` 在「设置 → 通用 → 音频播放」选择可用声卡后体验复核；GitHub Actions 远端 CI 需在后续授权推送后触发验证。

## 播放界面卡死修复 · 2026-12-01

- 独立 Windows 探针在默认 Realtek 扬声器的 `IAudioClient::Initialize` 复现卡住。原试听在 GPUI 线程同步打开文件、解码器、系统设备，释放旧流时还会等待 Windows 音频线程。`audition.rs`、`lyrics.rs`、`main.rs` 和 `lyric_workspace.rs` 改为后台串行管理流，设备加载 15 秒超时，停止或切歌后丢弃旧结果。
- `smoke.rs` 的隔离播放探针从缺失文件报错推进到下一次加载，当前默认输出触发超时并成功写出报告。原生共享模式探针验证 Steam Streaming Speakers、Elgato System 和 Voicemeeter Input 能初始化。Rodio 单独指定 Elgato System 的测试仍在开流阶段超时。证据位于 `target/audition-regression-20261201/`。设备恢复后的实际出声、续播、切歌和歌词定位仍需复验。
- 格式检查、离线严格 Clippy、Debug 与 Release 构建通过。离线测试 366 项通过、0 失败、5 忽略。`Cargo.lock` 无改动。Cargo 报告已锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性提示。
- 修复版 `dist/musicdesk-1.0.0-17.exe`，54,710,272 字节，SHA-256 为 `2030A8753269DCCCCE0313D0BAAE2D6B1C329EA4398C89DC9F02DFC47A8D3DDE`。源码与交接记录保留在未提交的工作区。

## Folium 音源类接入 · 2026-12-01

- 扩展包导入识别 Folium 2 `mod.json` 与 `client.mjs`，多音源按 `sources[]` 独立稳定 ID 安装，并进入统一导入冲突审查。隔离 QuickJS 将 `search@1`、`songs@1`、`playback.audio@1` 与 `lyrics@1` 接入 MusicDesk 搜索、音质解析、播放/下载与歌词管线；Folium `data:audio/*` 地址可写入试听缓存。
- Folium 仅接入音源类，不加载普通 UI 模组。client ESM `import`、Folium `main`/RPC、登录/曲库等其他能力不支持；清单要求未支持能力时明确拒绝导入，不能称为完整 Folium 运行时兼容。
- `cargo fmt --all -- --check`、严格离线 Clippy、离线测试 **371 通过、0 失败、5 忽略**及离线 Release 构建通过；`Cargo.lock` SHA-256 为 `66C9DC5124E04CB11221AD1E5381B81F4EC06A502AD93EDD05C9D69104E699E`，无变动。Cargo 仅报告已锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性提示。
- 新 Release `dist/musicdesk-1.0.0-18.exe`：54,572,032 字节，SHA-256 `862FFF7CAF0A7EB31A7B3D19080C2B0C685F642548977F41E43A558CD849C989`。没有关闭正在运行的程序。当前音频设备流恢复后的实际发声和 Folium 社区包实机导入仍待桌面复核。

## 1.0.0 批量备份与纵向列表 · 2026-11-30

- 顶栏、扩展包设置和工作台首页统一打开「批量导出为 ZIP」。备份保留原包 ID、名称、订阅和更新策略，以及动作当前版本与历史修订。统一导入按原包与独立资产分组，在后台事务中先写动作再校验流程。备份不访问系统凭据库，跳过疑似硬编码凭据的音源并显示明细。
- 修复 `gpui-component` 纵向滚动视口的宽度约束，动作选择器使用固定右侧列，插入前后图标分别朝上和朝下。布局探针覆盖长短混排、固定头尾、操作列和收起侧栏的顶栏按钮间距。
- `scripts/verify-ui-layout.ps1` 在 `820×560` 与 `1280×800` 下各通过 13 项检查，侧栏宽度均为 320px。三个长列表弹窗分别校验 48 行的左右边界，动作选择器额外校验插入与状态列。两种尺寸的 Windows 滚轮消息均使首行动作向上移动 126px，底栏保持固定。完整坐标与交互报告在 `target/backup-layout-final-820x560/` 和 `target/backup-layout-final-1280x800/`。
- `cargo fmt --all -- --check`、离线严格 Clippy、Debug 与 Release 构建通过。离线测试 365 项通过、0 项失败、5 项忽略，包含旧格式兼容和两项备份回导回归。`Cargo.lock` 的 SHA-256 核对一致。Cargo 仍报告锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容提示。
- 便携版 `dist/musicdesk-1.0.0-16.exe` 为 54,542,336 字节，SHA-256 为 `6372AF64E5F5B3E63B594E65CF200D0FE90722523BF66F4D02E12E32BA12C89A`。
- 改动文件包括 `vendor/gpui-component/src/scroll/scrollable.rs`，`apps/musicdesk/assets/icons/{list-start,list-end}.svg`，`apps/musicdesk/src/packages/{backup,format,manager,mod,ui}.rs`，`apps/musicdesk/src/{layout,overlays,library_workspace,workspace,smoke}.rs`，`apps/musicdesk/src/workbench/{action_catalog,flow_editor,home}.rs`，`scripts/verify-ui-layout.ps1`，`AGENTS.md`，`README.md` 与 `docs/{architecture,handoff,ui-workflows}.md`。

## 文本框滚轮与工作台自适应排版 · 2026-11-29

- 锁定版 `gpui-component` 的路径覆盖在文本框原生滚轮回调内判断方向与边界。隔离窗口的真实滚轮输入验证了单行和未溢出 AutoGrow 的透传，也验证了固定高度多行和溢出 AutoGrow 在顶、底边界继续滚动外层。坐标证据位于 `target/adaptive-wheel-evidence/layout-bounds.json`。
- `auto_layout.rs` 和 `flow_editor.rs` 接入依赖拓扑、视口折行、手动坐标避让及高级端口折叠。`action_source.rs`、`run_view.rs`、`flow_editor.rs` 和 `action_catalog.rs` 复用按跨度分配宽度的表单网格。`script_layout.rs` 按静态使用顺序整理参数，只在安全位置重排源码空白。动态计算的属性名不参与排序。
- `cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked --offline -j 2 -- -D warnings`、`cargo test -p musicdesk --locked --offline -j 2`（363 通过、0 失败、5 忽略）与调试构建已通过。Cargo 单独报告原锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性提示。
- `scripts/verify-ui-layout.ps1` 的 8 组检查全部通过。覆盖 `820×560` 和 `1280×800` 窗口及 320px 侧栏，检查流程图与检查器、动作设计器、运行向导和统一导入。完整坐标报告位于 `target/adaptive-ui-820/` 与 `target/adaptive-ui-1280/`。桌面截图未显示控件，本轮使用应用返回的坐标与实际滚轮输入做验证。
- 最终离线 Release 构建通过，`Cargo.lock` 无差异。便携版产物为 `dist/musicdesk-1.0.0-adaptive-layout.exe`，大小为 `54,201,856` 字节，SHA-256 为 `055471A78828B12DF4AB7E8A1450FE665229E947A0BE3F0260E27E4881823329`。

## 扩展包交互修复 · 2026-11-29

- 插件详情删除单个来源前检查所有工作台流程的显式引用。确认后清理来源、包内归属与系统凭据。单插件包订阅策略同步写入目录和注册表。更换地址时，旧地址的在途包更新失效。
- 导入、卸载和单项删除警告共用可滚动弹窗及关闭清理逻辑。顶栏导入入口紧邻窗控，待处理订阅可从导入弹窗直达扩展包管理。
- 全量验证通过（`CARGO_INCREMENTAL=0`）：`cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`（0 警告）、`cargo test -p musicdesk --locked -j 2`（**355 通过、0 失败、5 忽略**）、`cargo build -p musicdesk --release --locked -j 2`（0 编译警告）。Cargo 仍报告锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性提示。`Cargo.lock` 无变动。
- `scripts/verify-ui-layout.ps1` 覆盖 12 组布局场景（含 `820×560` 与 `1100×700` 窗口尺寸、长列表、固定头尾、顶栏间距和 `Escape` 清理），结果位于 `target/ui-package-layout-20261129/` 与 `target/ui-package-layout-wide-20261129/`。隔离窗口实测导入预览滚轮、遮罩关闭和顶栏重新打开。凭据清理通过现有系统凭据接口执行，本轮未删除真实用户凭据。
- 便携版 Release 产物：`dist/musicdesk-1.0.0-15.exe`，`54,074,368` 字节，SHA-256 为 `0D1686A48369F5E2E37558994DB9AD1743ADF1F43608D6BB756FA1DDB283691E`。

## 统一扩展包导入与管理 + 一般/高级配置分级 · 2026-11-29

- **统一扩展包格式与管理引擎**（`apps/musicdesk/src/packages/{mod,format,manager,ui}.rs`、`overlays.rs`、`layout.rs`、`preferences.rs`、`main.rs`）：
  - 引入原生 `.mdpkg`（`.mdpkg.json` / `.mdpkg.zip`）统一格式，同时完整兼容混合 `.zip`（递归限深 ≤ 2 + 防路径穿越与防压缩炸弹）及既有第三方/旧格式（LX `.js`、Lyrico `.zip`/`catalog.json`、`.mdaction.js`、`.mdactions.json`、`.mdflow.json`）；支持从扩展包详情一键导出脱敏 `.mdpkg.zip`（自动剥离敏感凭据字段）。
  - 在窗口顶栏（最小化/最大化/关闭按钮左侧）新增统一导入按钮（`package-plus`，存在订阅冲突或上游移除提醒时显示强调色徽标），并保留设置「扩展包」（原「插件」改名）、动作库与工作台首页旧入口，统一唤起居中两阶段导入弹窗（`Overlay::UnifiedImport`：支持文件选择、剪贴板粘贴、订阅 URL 与分组审阅、逐项勾选、版本/跨包接管确认与高级导入选项）。
  - 归属与本地修改哈希维护在独立 `packages.json`（兼容旧 `catalog.json` 自动迁移），订阅自动调度与手动同步统一走 `packages::update_due_packages` / `update_package`：本地已修改资产默认跳过覆盖并标为冲突由用户决定（强制覆盖或脱离管理），上游移除资产标为「上游已移除」供清理或保留；卸载扩展包或删除自定义动作前检测外部流程引用（`Overlay::PackageUninstall`），提供「保留被外部引用的资产」与「全部强制删除」两种模式。动作库卡片与流程列表展示可点击的「来自：扩展包名」归属徽标。
- **全应用「一般 / 高级配置」分级**（`apps/musicdesk/src/ui.rs`、`preferences.rs`、`plugins/ui.rs`、`workbench.rs`、`workbench/{action_source,assistant,draft,input_validation,storage,run_view,flow_editor,action_catalog}.rs`）：
  - 为 `ActionInput` 新增可选 `advanced: bool` 字段（向后兼容旧文件省略序列化，`is_advanced_input` 强制必填无默认项留在一般配置），为全部内置动作与 3 套内置流程模板标注合理的一般/高级分级与安全默认值；新增可复用 `ui::advanced_toggle_row` 与 `ui::advanced_section`（默认收起并展示已自定义计数与异常徽标，遇校验错误自动展开）。
  - 覆盖工作台运行向导、流程步骤检查器（含 `review_output`、步骤并行度与高级参数及「恢复高级默认」）、流程运行期输入编辑器、动作设计器（参数「高级项」开关与折叠「输入校验规则（高级）」）、下载设置（并发/连接数/匹配并发）、插件参数（`advanced: true` 字段与高级 JSON）、统一导入选项与扩展包订阅详情。
- **验证与交付物**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（0 警告）
  - `cargo test -p musicdesk --locked -j 2`：**353 通过、0 失败、5 忽略**（含 13 项 `packages::*` 格式/事务/订阅/卸载测试与 9 项一般/高级配置回归测试）
  - `cargo build -p musicdesk --locked -j 2` 与 `cargo build -p musicdesk --release --locked -j 2`：通过（0 编译警告；`Cargo.lock` 无变动）
  - 便携版 Release 产物：`dist/musicdesk-1.0.0-14.exe`，`53,933,568` 字节，SHA-256 为 `15FA72F6EFB1A5734BE1536712A53E87E96CCA214B44061F7981CC770E174E18`。
- **尚未验证**：本轮未在真实交互桌面会话中进行实机鼠标点检（顶栏导入按钮、两阶段弹窗拖拽/窄窗布局、卸载依赖弹窗与高级折叠交互），请直接启动 `dist/musicdesk-1.0.0-14.exe` 体验确认。

## 歌单选曲、动作输出确认与导入更新 · 2026-11-29

- 运行向导将逐曲勾选移入「筛选歌曲」二级页。流程级脚本可开启 `review_output`，在实际执行后编辑 JSON 或勾选下载曲目，再将确认值交给下游。
- 试听栏将同时间的普通歌词合为正文、翻译和罗马音，保留 TTML 的声部结构。
- 流程、动作与音源以稳定 ID 做版本更新，同版本或较低版本存在差异时提供「强制覆盖」。旧流程按 `1.0.0` 读取。
- 隔离数据下实测 820×560（侧栏 320px）和最大化窗口，覆盖预览选曲、编辑输出、下游读取确认值、取消后续下载和试听栏三行歌词。
- 格式检查、Clippy、Debug 和 Release 构建通过。335 项测试通过，5 项忽略。便携版 `dist/musicdesk-1.0.0-13.exe` 为 52,129,792 字节，SHA-256 为 `94A5AC4C2B15509AA734BE183D376EA68C536C05CA33C007F06839AD50E0D2B0`。

## 工作台歌单流程与错误复制 · 2026-11-28

- 歌单下载在预览里默认全选，曲目变化后重新确认。下载和逐曲处理可重叠，单曲按编排顺序执行，依赖新标签的目标路径在运行时重新计算。内置文件操作同步处理同名 `.lrc` 和 `.ttml`。
- 原生下载和脚本支持步骤级模板与 1–16 连接、插件及子音源筛选。歌单解析支持分享文案和短链，保留曲目 ID、时长、顺序与歌单名。独立动作源码保留目标与类别，宿主试跑支持尚未建立的目标子目录。
- 运行错误卡片可直接复制步骤、文件路径和完整原因。在 820×560、320px 展开侧栏和最大化窗口实际检查了失败卡片，实点复制并读回剪贴板。
- 格式检查、Clippy 与离线测试通过，331 项通过、5 项忽略。使用反馈中的 QQ 短链确认了真实重定向和歌单接口响应。线上插件的整条下载、匹配和归档流程仍需用已启用的实际音源验收。
- Debug 与 Release 构建通过。便携版为 `dist/musicdesk-1.0.0-12.exe`，52,344,832 字节，SHA-256 为 `2CB355D7CFD9B5FC100C4BE63F5B2E66A4364F6A9B325809DDFEC19CF9B52149`。

## 1.0.0 来源管理改为右键置顶与批量启停菜单（阶段 14）· 2026-11-28

按用户反馈重构下载/标签/歌词/封面四类统一来源管理交互：

- **移除顶部批量操作栏、全选按钮、行内左侧复选框与重复置顶图标**（`apps/musicdesk/src/plugins/ui.rs`、`ui.rs`）：
  - 在 `render_unified_sources` 中移除 `ui::reorder_toolbar`（不再显示顶部「全选/上移/下移/置顶」工具行）、每行左侧复选框（直接用高亮行底色标示选中态）与行内重复置顶图标，行尾保留精简的「提高优先级 / 降低优先级 / 开关」控件；`ui::reorder_toolbar` 保留于 `ui.rs`（加 `#[allow(dead_code)]`）备查。
- **支持 `Ctrl`/`Shift`/`Ctrl+A` 多选与右键上下文菜单**（`apps/musicdesk/src/plugins/{ui.rs, mod.rs}`、`library_workspace.rs`、`main.rs`、`layout.rs`、`overlays.rs`、`preferences.rs`）：
  - 支持左键单选、`Ctrl+左键` 增减选、`Shift+左键` 连选与 **`Ctrl+A`（macOS `Cmd+A`）全选**（通过 `select_all_sources_for_page` 接入 `SelectLibraryAll`，在歌词来源页 `lrcshare_input` 聚焦时让位文本全选），以及直接在任意行上**右键**：右键已选中项时完整保留当前多选集合，右键未选中项时切换为单选该项；
  - 菜单挂载于窗口根层 `deferred(anchored().snap_to_window_with_margin(px(12.)))`（支持点击外部、`Escape`、切换设置子页及退出设置自动关闭），按单选/多选动态提供：**置顶 / 批量置顶（保持相对顺序）**、**上移 / 上移选中项**、**下移 / 下移选中项**、**启用 / 批量启用**、**关闭 / 批量关闭**（自动合并保存 `settings.json` 与 `catalog.json`，同步覆盖内置 11 源、封面源、LX 子音源 `pid:code` 及整插件能力）与多选时的**取消选中**。
- **全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**324 通过、0 失败、5 忽略**
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；仅锁定依赖 `proc-macro-error2 v2.0.1` 存在未来版本兼容性提示）
  - `Cargo.lock` 无变动。
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-11.exe`
  - 大小：`51,882,496` 字节
  - SHA256：`6E5EE53099E95CD6218A2230303435F55F09B1A0C0CEDAB382AAAF116FC34EE3`
- **尚未验证 / 环境局限**：
  - 本轮未在有交互桌面会话下实机验证四类来源页的 `Ctrl+A` 全选、`Shift`/`Ctrl` 多选与右键置顶/批量启用/关闭，待打开 `dist/musicdesk-1.0.0-11.exe` 实机体验确认。

## 1.0.0 全应用文案精简提纯与交接文档对齐（阶段 13）· 2026-11-28

本轮在阶段 12 纯图标化改造基础上，全面遍历软件内所有页面文案并同步更新全套项目与交接文档，便于下一接手模型直接上工：

- **全应用文案精简与口径统一**（`apps/musicdesk/src/{workspace,library_workspace,tag_workspace,lyric_workspace,lyric_advanced,preferences,plugins/ui,workbench}.rs`、`workbench/{home,action_catalog,flow_editor,run_view,assistant}.rs`）：
  - **页面标题与副标题直白化**：将搜索/队列/曲库标题统一为「音乐搜索」「下载队列」「本地曲库」（替换原先口号式大标题），精简歌词工作台、动作设计器、流程编辑与工作台首页副标题，去掉冗余复述；
  - **设置行与弹窗文案精简**：逐条收短常规/外观/来源/下载/标签与歌词/插件/AI 模型/关于页的行副标题与空状态说明，去除反复出现的修饰语、多余括号说明及与图标按钮过时对应的文字引导（如校准弹窗去重「4 拍/16 拍」重复提示、流程图空白态同步为「点击下方『+』添加节点」、工作文件夹同步为「点击下方『+』添加目录」、运行预览/日志折叠行改为简洁「文件流转中间步骤」「执行日志与报错明细」）。
- **文档与架构对齐**（`AGENTS.md`、`docs/{architecture,ui-workflows,handoff}.md`）：
  - 在 `AGENTS.md` #30 补充非必要按钮纯图标化（`ui::{icon_button, icon_button_active, icon_button_primary, icon_button_danger}` + 中文 Tooltip）及统一选择/下拉控件约束；
  - 修正 `docs/architecture.md` 模块地图（补入 `ordering.rs` 与 `workbench/` 子模块说明）、视觉层描述及 AI 助手工具数（核对 `workbench_ai_tools()` 实有 **26 个** OpenAI Tool Calling 工具，修正原过时「19 个」标注）；
  - 同步更新 `docs/ui-workflows.md` 中全部已纯图标化的按钮描述（文件夹确认、不可用曲目过滤、失效横幅操作、队列清空、曲库匹配停止、流程加步/选择器、运行日志工具栏）及末尾引用至最新产物。
- **全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**324 通过、0 失败、5 忽略**
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；仅锁定依赖 `proc-macro-error2 v2.0.1` 存在未来版本兼容性提示）
  - `Cargo.lock` 无变动。
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-9.exe`
  - 大小：`51,859,968` 字节
  - SHA256：`E14E0DFD2DCB6D27DBF628FEED8E5D8054A22EDA0249BCB4C70C1581DF0CD265`
- **交接清单与 Git 状态**：
  - 当前分支 `main`，全部修改保留在工作区（未提交/未推送），包含历史累计未提交源码改动、`apps/musicdesk/assets/icons/` 新增 SVG、`plugins/` 与全套已同步 `docs/`；`Cargo.lock` 未改动（`git status` 显示行尾提醒但无依赖变更）。
  - 下一模型接手建议：先跑实机交互桌面点检（验证 `dist/musicdesk-1.0.0-9.exe` 各页纯图标按钮 Tooltip、`820×560` 窄窗与深浅双色），如有真机缺陷按 [AGENTS.md](../AGENTS.md) 约定使用 `codex exec` + Antigravity 协同修复。

## 1.0.0 全应用 UI 控件统一、排版打磨与非必要按钮纯图标化（阶段 12）· 2026-11-28

本轮由 Antigravity 独立遍历全部 GPUI 页面、弹窗、工具栏与设置页，完成统一设计语言与非必要按钮纯图标化改造：

- **补充 9 枚 Lucide ISC 图标与统一基础按钮原语**（`apps/musicdesk/assets/icons/{ban,chevron-down,chevron-up,crosshair,eye-off,eye,file-text,square,zap}.svg`、`apps/musicdesk/src/ui.rs`）：
  - 注册全部 9 枚新增图标至 `ui::embedded_icons!`；
  - 将 `ui::icon_button` 与 `ui::icon_button_active` 提示文本参数扩展为 `impl Into<SharedString>`（兼容动态计数/名称提示），统一加入透明 1px 占位边框消除激活态切换抖动；新增 `ui::icon_button_primary`（强调色主操作图标按钮，使用 `tokens::accent_fg()` 保证深浅色高对比）与 `ui::icon_button_danger`（克制危险色轮廓，用于停用/停止/清理/清除密钥）；统一 `ui::button` 添加 `.no_drag()`、`tokens::text()` 与 `FontWeight::MEDIUM`；
  - 升级可复用 `ui::reorder_toolbar`：将「全选/取消全选」与「置顶」按钮统一为 28×28 纯图标组（`list-checks` / `arrow-up` / `arrow-down` / `list-start`），配合左侧计数文案保持语义清晰。
- **主工作区、曲库、标签与歌词页面纯图标化**（`apps/musicdesk/src/{workspace,library_workspace,tag_workspace,lyric_advanced}.rs`）：
  - 搜索页：搜索提交（`search`）、过滤不可用曲目（`eye-off`/`eye`）、失效音源禁用/忽略（`ban`/`x`）、试听详情（`play`/`pause`）、来源筛选全选/组切换（`list-checks`）与下载队列清空按钮（`trash-2`）全部统一为纯图标按钮并配完整中文悬浮提示；将下载音质胶囊 `workspace::chip` 统一委托给 `ui::choice_chip`；
  - 曲库与标签页：批量匹配停止按钮（`square`）、报告/目录弹窗完成按钮（`check`）、标签匹配候选全选（`list-checks`）与搜索（`search`）、歌词编辑入口（`audio-lines`）、大图缩放重置（`maximize` 配独立百分比读数）全部转为纯图标；
  - 歌词高级工具：TTML 结构「应用字段修改」（`check`）与延迟校准「开始/停止测量」（`play`/`square`）统一为纯图标按钮。
- **设置页与插件管理页统一**（`apps/musicdesk/src/{preferences,plugins/ui}.rs`）：
  - 侧栏收起时的设置分页栏统一改用 `ui::control_track()` + `ui::track_segment`；
  - 下载文件名占位符芯片统一为 `ui::choice_chip`，保存模板/添加曲库文件夹/展开开源许可/检查重试取消更新（`save`、`plus`、`chevron-up`/`chevron-down`、`refresh-cw`/`x`）统一为纯图标（仅保留「下载更新」「重启并更新」等主引导 CTA 文本）；
  - 插件导入/订阅按钮（`download`）、导入包/插件重命名保存取消（`check`/`x`）、敏感凭据显隐（`eye`/`eye-off`）、高级 JSON 折叠（`chevron-down`/`chevron-up`）、子音源全开/全关（`list-checks`/`ban`）与失效横幅操作（`ban`/`x`）全部纯图标化，插件「保存设置」统一升格为 `ui::primary_button`。
- **工作台各页面与 AI 助手 UI 统一**（`apps/musicdesk/src/workbench.rs`、`workbench/{home,action_catalog,flow_editor,run_view,assistant}.rs`）：
  - 流程与运行历史：添加步骤按钮（`plus` / `list-start` / `list-end`）、工作文件夹管理页脚（`plus`/`refresh-cw`/`check`）、运行历史展开/清空（`chevron-down`/`chevron-up`、`trash-2`，保留二次确认双按钮）、流程配置校验切换牌（`info` + `chevron-up`/`chevron-down` 替换 Unicode 箭头）与定位按钮（`crosshair`）、编辑器预览执行（`play`）及移除动作选择器弹窗冗余底栏「关闭」按钮；
  - 运行向导与日志：`run-select` 下拉框改用统一 `ui::SelectButton`；展开中间步骤/执行日志（`chevron-up`/`chevron-down`）、复制报错/打开日志目录/打开日志文件/定位出错步骤/加载更多（`copy`/`folder-open`/`file-text`/`crosshair`/`ellipsis`）全面纯图标化；
  - 动作库与 AI 助手：动作设计器分组芯片与 AI 常用服务商预设芯片统一为 `ui::choice_chip`；AI 模型的切换新增（`plus`）、密钥明文切换（`eye`/`eye-off`）、测试连接（`zap`/`refresh-cw`）、清除密钥（`key-round`）、历史抽屉清空（`trash-2`）、取消编辑（`x`）、停止生成（`square`）与发送（`arrow-up`/`check`）全面转为纯图标。
- **全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**324 通过、0 失败、5 忽略**
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；仅锁定依赖 `proc-macro-error2 v2.0.1` 存在未来版本兼容性提示）
  - `Cargo.lock` 无变动，`git diff --check` 退出码 0。
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-8.exe`
  - 大小：`51,870,208` 字节
  - SHA256：`A80A448F271A037C8BFABD9D28CC750A1D7DF7446D88AF71B8FBCEC59B52C17D`
- **尚未验证 / 环境局限**：
  - 本轮未在可见交互桌面上开启图形窗口实机点检全部页面按钮悬浮提示与窄窗（`820×560`）排版观感，待用户打开 `dist/musicdesk-1.0.0-8.exe` 实机体验确认。

## 1.0.0 长文本输入换行滚动、AI 模型设置重构、来源拖拽多选置顶、滚动条留白与历史清理及宿主/AI API 扩展（阶段 11）· 2026-11-28

本轮继续以 **Antigravity × 本机 `codex exec`** 协同完成 6 项系统级体验升级与接口大幅扩展（`codex exec` 独立完成 `ordering.rs` 与 4 个工作台后端/AI/文档源码文件及单测；Antigravity 完成全应用 GPUI 组件抽取、输入框/AI 设置/来源排序/滚动条留白/历史清理与 JS 包装接线、工作台草稿 `workflow_id`/`steps[].enabled` 补齐、全量审查及 `--locked` 编译打包）：

- **长文本输入框自动换行与滚动修复**（`apps/musicdesk/src/ui.rs`、`main.rs`、`workbench.rs`、`workbench/draft.rs`、`workbench/action_catalog.rs`、`workbench/assistant.rs`、`plugins/ui.rs`、`tag_workspace.rs`）：
  - 根因定位：`gpui-component 0.3.1` 的 `SingleLine` `InputState` 在 `element.rs` 中恒将 `scroll_size.width` 置为 `0`，导致 `update_scroll_offset` 每次都将 `offset.x` 夹紧回 `0`，长文本超出编辑框后无法水平滚到末尾继续输入。
  - 方案：在 `ui.rs` 新增 `ui::wrapped_input`（基于 `InputMode::AutoGrow` 自动换行并纵向滚动）与 `ui::normalize_wrapped_single_line`（单行逻辑字段自动折叠误输/粘贴的换行符），将动作简介（`2..5` 行）、动作/步骤/运行向导文本参数、AI 配置名/地址/模型、插件名称/订阅地址/非密表单字段、文件名模板、标签及歌词文本输入框统一升级，同时解除 `tag_workspace::tag_input` 与包重命名框的固定 `.h(...)` 限制（改用 `.min_h`），保留回车提交型搜索框的单行提交行为。
- **AI 模型设置界面重构**（`apps/musicdesk/src/workbench/assistant.rs`、`main.rs`）：
  - 以 `ui::group` 结构化卡片展示已配置模型，明确标示「当前默认」「正在编辑」「已存密钥 / 无密钥」徽标与模型/地址摘要，支持直接设为默认、编辑、移除及空状态引导；
  - 新增「OpenAI / DeepSeek / Ollama 本地 / OpenRouter / 硅基流动」一键预设模板芯片、API 密钥明文显隐切换（`set_masked`）、测试连接加载态与保存即时 Toast 反馈。
- **来源优先级拖拽排序 + 单选/多选置顶与可复用排序体系**（`apps/musicdesk/src/ordering.rs`、`ui.rs`、`plugins/ui.rs`、`main.rs`）：
  - 新建通用排序与多选模块 `ordering.rs`（`move_selected_to_top`、`move_selected_step`、`reorder_at`、`reorder_by_key`、`reorder_to_end`、`apply_list_click`）及 `ui.rs` 通用控件（`ui::OrderDragItem`、`ui::OrderDragPreview`、`ui::reorder_toolbar`、`ui::reorder_tail_drop_zone`）。
  - 覆盖下载、标签、歌词、封面全部 4 个来源优先级管理页：支持单击、Ctrl/Cmd 增减、Shift 连选、全选/取消全选、批量上移/下移、单选/多选批量「置顶」（保持相对顺序）、行内快捷置顶，以及参考工作台流程的整行拖拽与拖至末尾置底。
- **全页面滚动条遮挡排查与留白修复**（`apps/musicdesk/src/ui.rs`、`workspace.rs`、`tag_workspace.rs`、`library_workspace.rs`、`workbench.rs`、`workbench/{action_catalog,assistant,flow_editor,home,run_view}.rs`）：
  - 定义 `ui::metrics::SCROLLBAR_GUTTER`（`18px`），全面审计 `.scrollable(ScrollbarAxis::Vertical)` 与 `smooth_scroll::vertical_bar` 覆盖式滚动条区域，为搜索列表/详情、下载队列、标签草稿、曲库匹配报告/文件夹弹窗、动作源码 API 参考、流程步骤检查器/运行输入/动作选择器、运行向导/日志、运行历史流程行及 AI 对话流/历史抽屉统一预留右侧防遮挡留白。
- **历史记录与日志清空支持**（`apps/musicdesk/src/workbench/run_plan.rs`、`workbench/home.rs`、`workbench/assistant.rs`、`workspace.rs`）：
  - 新增 `run_plan::clear_run_history` / `clear_run_history_at`，在「工作台 → 运行历史」页首提供带二次确认的「清空历史 / 确认清空全部」操作；
  - 在「智能体助手」历史对话抽屉提供带二次确认的 `clear_all_sessions`（「清空全部 / 确认清空」）；
  - 在「下载队列」页首提供「清空已完成/失败」快捷清理。
- **动作宿主 API 与 AI 助手后端工具大幅扩展**（`apps/musicdesk/src/workbench/{host_api,action_source,assistant,draft}.rs`、`workbench.rs`、`action_catalog.rs`）：
  - **宿主 API（+15 项原生宿主接口 + 5 项纯 JS 便捷接口）**：新增 `ctx.fs.{readCsv, writeCsv, dirStats, findDuplicates}`、`ctx.library.{inspectQuality, compareTags, batchReadTags}`、`ctx.lyrics.{stats, stripTimestamps}`、`ctx.app.listSources`、`ctx.utils.{parseFilename, regexMatch, regexReplace, normalizeText, formatDuration, parseDuration, now, chunk, uniqueBy, groupBy}`，均受权限声明、`dryRun` 与体积/步数/超时保护，并同步更新 `HOST_API_DOCS`、`host_api_catalog()`、快捷代码片段与 `docs/workbench-scripts.md`。
  - **AI 助手工具（由 19 项增至 26 项）**：新增 `inspect_audio_file`、`library_stats`、`list_plugins_and_sources`、`inspect_workflow_issues`、`patch_workflow_step`、`search_host_apis`、`check_lyrics_quality`，并在 `draft.rs` 补齐 `Proposal::workflow_id` 与 `ProposedStep::enabled` 应用支持。
- **最终全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**324 通过、0 失败、5 忽略**（较阶段 10 新增 13 项单元测试，覆盖 `ordering.rs` 排序与多选、`clear_run_history_at`、新增 `host_api` CSV/目录统计/去重/品质/标签对比/文件名与正则时长工具、AI 助手新增工具与草稿修补）
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；仅锁定依赖 `proc-macro-error2 v2.0.1` 存在未来版本兼容性提示）
  - `Cargo.lock` 无变动。
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-7.exe`
  - 大小：`51,909,120` 字节
  - SHA256：`6B0BCF0B211EF8AF430044E42E4AA75B4B88C16E8C42E2A16D5E7E2ABCFD8350`
- **尚未验证 / 环境局限**：
  - 本轮未在可见桌面执行长文本自动换行滚动、来源拖拽/多选置顶、AI 模型设置页预设与历史清空按钮的实际鼠标与深浅双色目视验收，待用户打开 `dist/musicdesk-1.0.0-7.exe` 实机体验；
  - 真实外部 AI 模型端点在 `patch_workflow_step` 与新增工具下的多轮实网调用未在离线单测中连接外部 API。

## 1.0.0 全应用控件体系统一、匹配源一致性与动作选择器重塑（阶段 10）· 2026-11-28

本轮继续以 **Antigravity × 本机 `codex exec`** 协同完成全应用 UI 控件统一、音量与滚屏微调、添加动作弹窗重塑以及三大自动匹配来源路径一致性验证与补全：

- **紧凑竖向音量弹卡与更舒缓的滚屏速率**（`apps/musicdesk/src/main.rs`、`ui.rs`）：
  - 竖向音量弹卡去掉底部多余分隔线与重复喇叭按钮（触发图标本身支持左键展开/收起、右键快速静音/取消静音与滚轮 `±5%` 微调），整体缩小至 `44px` 宽 × `88px` 高紧凑卡片，视觉更轻量贴合。
  - 将 `ui::marquee_offset` 横向滚屏速率由 `40px/s` 放慢为 `22px/s`、首尾停顿由 `0.7s` 延至 `1.0s`，阅读长歌名与歌手信息更从容。
- **全应用统一「多选一 / 多选多 / 勾选开启 / 开关」控件家族与暗色对比度修复**（`ui.rs`、`preferences.rs`、`lyric_workspace.rs`、`workbench.rs`、`workbench/{action_catalog,flow_editor,run_view,input_defaults,assistant}.rs`）：
  - 在 `ui.rs` 新增 `ui::choice_chip`（单选圆点胶囊，专用于「多选一」可换行选项组）、`ui::check_toggle`（边框勾选按钮，统一替换全仓库 10+ 处样式割裂的 `gpui_component::checkbox::Checkbox`）与 `ui::tokens::accent_fg()`（修复暗色主题下浅蓝强调底搭 `rgb(0xffffff)` 的对比度缺陷），升级 `ui::filter_chip`（多选多方框胶囊）、`ui::checkbox`、`ui::switch`（`36×20px` 带明晰描边）及 `ui::control_track`/`ui::track_segment` 边框层次，并移除已淘汰的裸 `ui::segment`。
  - 统一改造范围覆盖：工作台动作库筛选浮层与格式校验单选、运行向导「使用工作文件 / 布尔开关 / 单选 / 多选多 / 高风险授权勾选」、步骤参数布尔与多选、动作输入默认值多选、导入动作「保留原分组」、设置页分页与命名/目录单选、歌词工作台输出格式/声部/句词轴轨道与「跟随播放」勾选开关，以及流程节点徽标与 AI「正在编辑」徽标前景色。
- **「添加动作到流程」弹窗全面焕新**（`apps/musicdesk/src/workbench/flow_editor.rs`）：
  - 顶部采用微区隔 `subtle` 筛选栏：第一行整合搜索框与「搜索范围」4 枚 `ui::filter_chip`（多选多）；第二行整合「分组筛选」`ui::choice_chip`（多选一圆点胶囊），彻底解决原先 `track_segment` 裸字无边框浮空的问题；
  - 列表卡片由 `raised` 套 `raised` 隐身背景改为 `subtle()` 卡片 + 清晰描边与悬停强调高亮，明确区分 `text()` 动作标题、`accent_soft` 分组与执行类型徽标、`text_tertiary()` 标识与端口计数、`text_secondary()` 说明，并补齐右下角「关闭」按钮与遮罩点击关闭一致行为。
- **三大自动匹配入口与后续插件来源一致性**（`apps/musicdesk/src/matching.rs`，由 `codex exec` 实现并经 Antigravity 审查恢复流式早停）：
  - **一致性审计与补全**：本地手动/自动匹配（`search_candidates`/`best_candidate`）、工作台动作（`auto_match_detailed`）与下载后自动补全（`tag_download`）现完全共用同一套 `searchSongs`/`getLyrics`/`searchCovers` 内置 11 源 + ChKSz + 动态外部插件清单与优先级顺序。修复 `matching::tag_download` 在用户勾选扩展标签字段（年份、流派、ISRC 等）或基础标签有缺漏（如空专辑）时不再跳过 `searchSongs` 检索，可直接命中后续导入的 Lyrico 等标签插件；统一 `matching::rank` 与 `best_candidate` 复用 `known_artist`/`search_query`/`title_similarity`/`artist_similarity`，并保持 `best_candidate` 的 `EARLY_EXIT_SCORE >= 0.95` 流式早停性能设计。
- **最终全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**311 通过、0 失败、5 忽略**（较阶段 9 新增 3 项离线回归测试验证 `rank` 标题括号/多歌手与「未知歌手」归一化、`tag_download` 接入 `searchSongs` 插件扩展字段补全及仅空白/覆盖策略、离线降级保留基础身份标签）
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**）
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-6.exe`
  - 大小：`51,068,416` 字节
  - SHA256：`8C303B54B93B676D6B24446FDB7865A1C782A7B63B282491C9501CA3AFA7AF2C`
- **尚未验证 / 环境局限**：
  - 本轮未在可见桌面进行深浅双色真机点按/悬停所有升级后控件、「添加动作到流程」弹窗实际观感及滚屏速率目视验收，待用户打开 `dist/musicdesk-1.0.0-6.exe` 实机体验；
  - 真实外部插件与在线接口下的下载后扩展标签实网请求未在离线环境中触发。

## 1.0.0 竖向音量弹卡、分组来源筛选、空间受限文本滚屏与下载自动匹配根治（阶段 9）· 2026-11-28

本轮继续以 **Antigravity × 本机 `codex exec`** 协同完成 4 项用户反馈的体验精修与关键匹配修复（`codex exec` 独立修改 `tag_sources.rs` 与 `matching.rs` 并补全 5 项回归单测，Antigravity 完成全套 GPUI UI/动效、独立审查与验证打包）：

- **试听栏竖向悬浮音量弹卡**（`apps/musicdesk/src/ui.rs`、`main.rs`、`overlays.rs`）：
  - 试听栏常态仅保留纯喇叭图标按钮，点击后在图标正上方居中弹出圆角悬浮卡片（带下指尖角 `popover_down_caret`）：内置自下而上强调色填充的竖向滑条与带 `+` 圆形滑块（支持点按定位 + 窗口级 `deferred(4).occlude()` `ResizeUpDown` 拖拽遮罩实时调音，且拖拽期间保护 `on_mouse_down_out` 不误关）、实时百分比数字、细分隔线与底部静音/取消静音纯图标开关；图标与弹卡均支持滚轮 `±5%` 微调，`Escape` 与外部点击收起。
- **分组式来源筛选浮层**（`apps/musicdesk/src/ui.rs`、`workspace.rs`、`tag_workspace.rs`）：
  - 新增 `ui::grouped_source_filter_panel`、`ui::SourceFilterSection` 与 `ui::filter_chip`，为筛选浮层提供固定顶栏（含可见计数徽标与全选/全不选）+ 限高纵向滚动分组区。
  - 搜索页筛选按所属插件分组卡片展示各子音源并支持组内多子音源一键「全选/取消」，独立来源归入末尾分组；手动匹配候选弹窗分为「内置来源」与「已安装插件」两组，彻底消除原先扁平折行拥挤堆积的观感。
- **空间受限曲目信息自适应滚屏与全提示**（`apps/musicdesk/src/ui.rs`、`main.rs`、`workspace.rs`、`library_workspace.rs`、`tag_workspace.rs`）：
  - 新增通用组件 `ui::overflow_text`（双 `canvas` 实测容器与真实非折行文本宽度 + `marquee_offset` 停顿-匀速往返平滑滚动）：常态整齐省略号截断，仅在溢出时于悬停（或试听栏播放中）平滑往返滚屏展示完整标题/歌手/来源，并可挂载完整悬浮提示。已统一接入试听栏曲目区、搜索结果行与详情侧栏、下载队列、本地曲库宫格与列表及匹配/封面候选视图。
- **根治下载歌曲自动匹配提示「已启用来源没有匹配的同步歌词 / 来源未提供图片」**（`apps/musicdesk/src/tag_sources.rs`、`matching.rs`，由 `codex exec` 实现）：
  - **歌词查找修复**：修复 `tag_sources::best` 错误按 `song.platform == platform` 跳过搜索、把 LX 音源插件的 JSON `id` 或本地曲库空 `id` 直接当作网易云/QQ/酷狗原生 ID 查询的缺陷；新增 `has_native_id`/`is_reusable_native_song`/`chksz_lyric_song`，仅允许真实 `public-tags` 原生 ID（且非酷狗）免搜复用，对其余 `lx`/`local`/自定义源统一用清洗后 `song_search_query` 执行搜索，并引入 `song_match_score`（兼容括号版本与多歌手分隔符、拒绝对不上 >15s 时长错曲）从高分候选前 3 条依次尝试 `has_synchronized_text` 有效同步歌词。
  - **封面兜底修复**：修复 `matching::candidate_cover` 仅依赖严苛的 `cover_identity`（要求非空一致专辑且不检查 `cover_url`）导致缺专辑的 LX 歌曲全部失配的缺陷；新增 `extract_lx_native_id` 优先匹配 LX JSON 中的真实平台原生 ID，过滤空图链，支持无专辑歌曲按 `song_match_score` 排序后多 URL 连续重试，在首张图链损坏或返回 HTML 时自动接续下一候选。
- **最终全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**308 通过、0 失败、5 忽略**（较阶段 8 新增 6 项单元测试，包括 `ui::tests::marquee_offset_pauses_scrolls_and_returns_smoothly` 与 `tag_sources` / `matching` 的 5 项离线回归测试覆盖 LX JSON ID/酷狗免搜限制、标题括号与歌手分隔符排序、无时间词过滤、LX 原生 ID 提取及本地 HTTP 坏图回退重试）
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；Cargo 仅提示锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性）
  - `Cargo.lock` 无变动。
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-5.exe`
  - 大小：`51,077,120` 字节
  - SHA256：`B2B122ADDCCB3BB8DE29BAFFAFDD8CF44BF242513BBFF88EDB4DFA977389C3D3`
- **尚未验证 / 环境局限**：
  - 本轮未在可见桌面进行真机鼠标悬停/拖动竖向音量弹卡、分组筛选卡片交互与播放跑马灯流畅度的实机目视验收，待用户打开 `dist/musicdesk-1.0.0-5.exe` 实机确认；
  - 真实在线 LX 音源下载后自动匹配与在线歌词/封面接口连通性未在离线单测环境中实时请求。

## 1.0.0 试听栏体验精修、歌词滚动根治、多子音源独立开关与 `codex exec` 协作定型（阶段 8）· 2026-11-28

本轮正式切换并固化 **Antigravity × 本机 `codex exec`** 无冲突协作模式（不再依赖 CCCC 守护进程）：由 Antigravity 统筹架构拆单、完成 GPUI 试听栏/歌词工作台滚动修复与插件子音源 UI、审查全部 diff 并执行独立验证打包，由本机 `codex exec` 独立完成 5 个 LX 多子音源后端文件与 11 项回归测试：

- **试听栏纯图标控件与可自由拖动音量滑条**（`apps/musicdesk/assets/icons/{repeat,repeat-1,volume-2,volume-1,volume-x}.svg`、`ui.rs`、`audition.rs`、`layout.rs`、`main.rs`）：
  - 新增并嵌入 5 枚 Lucide 图标，将循环模式改为纯图标按钮（`repeat` / `repeat-1` 切换列表/单曲循环并带提示），音量改为纯图标静音开关（`volume-x` / `volume-1` / `volume-2`，静音恢复记忆上次非零音量）+ 紧邻的连续可拖动滑条（`canvas` 实测滑轨边界 + 窗口级 `deferred(4).occlude()` 拖拽覆盖层，松手/离窗自动复位，实时调节音频流音量）。
- **修复试听栏第二行歌词变省略号**（`apps/musicdesk/src/main.rs`）：
  - 根因：`audition-lyrics-slot` 以横向 `flex()` 包裹 `flex_col().items_center()` 且 `audition_marquee` 对未溢出分支套用 `.truncate()`，在 Taffy 布局下把副行压成 `"..."`。
  - 修复：歌词槽外层改为 `flex_col` 拉伸整宽并用 `canvas` 实时测量实际槽宽；修正 CJK/大写字符宽估，`audition_marquee` 未溢出或开启动效时使用 `flex().justify_center()` + `whitespace_nowrap()`，超出时平滑水平滚动，彻底消除误现省略号。
- **进入歌词工作台后试听栏保持常驻并与工作台完全同步**（`apps/musicdesk/src/audition.rs`、`main.rs`、`lyric_workspace.rs`、`lyric_timeline.rs`、`lyric_advanced.rs`、`actions.rs`、`tag_workspace.rs`）：
  - 移除冗余的独立 `self.playback` 字段，将本地试听与歌词工作台统一到单一 `AuditionPlayer` 音频流（`playback_for_local` 严格限定仅绑定本地无缓存轨，入工作台套用 `lyric_speed`、离开复位 `1.0×`）。
  - 取消歌词工作台播放时隐藏试听栏的限制：试听栏常驻底部并实时跟随当前曲目与歌词编辑，在试听栏拖动进度条、暂停/续播、调节音量或单曲循环均与歌词工作台高亮、波形光标和自动跟随双向实时同步，并合并为单一 32ms 驱动循环。
- **根治歌词工作台重播回顶动画鬼畜与上方空白行缺陷**（`apps/musicdesk/src/smooth_scroll.rs`、`lyric_workspace.rs`、`actions.rs`、`main.rs`、`tag_workspace.rs`）：
  - **上方空白行根因**：`smooth_scroll::Smooth::reveal` 在行未测量时向 `ListState::scroll_to` 传入负值 `offset_in_item = -viewport.height/2 + 21px`，GPUI `List` 仅从 `item_ix` 向下绘制导致当前播放行上方整片空白，直到下一行测量后触发 `set_offset_from_scrollbar` 才补齐。
  - **重播回顶抖动根因**：重播从尾行回到行 0 时每 33ms 重复请求平滑滚动跨越数十个未测量行，`ListState` 边滚边测行高导致偏移跳变反复打断重启 `Smooth::frame`。
  - **修复**：新增非负锚点函数 `safe_anchor_offset(index, viewport_h)`（向上预留若干行、`offset_in_item` 恒为 `0`）+ 首帧一次精确居中微调；远距跳转、重播回顶、从试听栏跳转与切换模式统一走 `request_snap`，且 `ListState::reset` 恢复前夹紧非负偏移并停止在途动画；切换至「逐句」且开启跟随播放时直接定位当前播放行不再先闪回第 0 行。同时核查全仓库其余 `uniform_list`（搜索/曲库/结构树/候选/工作台），确认无同类负偏移缺陷。
- **ChKSz 及全部 LX 多源插件独立子音源开关与鲁棒性扩充**（`apps/musicdesk/src/plugins/{mod.rs,bridge.rs,install.rs,ui.rs,engine.rs}`、`source_filter.rs`、`search_order.rs`、`workspace.rs`、`main.rs`、`smoke.rs`）：
  - 后端由 `codex exec` 独立实现：`Plugin::disabled_sub_sources`（默认空兼容旧 `catalog.json`，跨重导/订阅更新自动保留）、`declared_sub_sources()`（标准 `wy`/`tx`/`kg`/`kw`/`mg` 按固定顺序 + 任意自定义子音源键字典序，容忍混合大小写、`qualities`/`qualitys` 别名、非对象/`null`/无 `musicUrl` 的畸形条目）、`source_order("musicUrl", &[])` 子音源展开与旧裸 `plugin.id` 排序原地迁移、标准与自定义子音源搜索/解析拦截，以及按 `plugin_id:code` 隔离的健康度追踪（单子音源连续失效 ≥ 3 次仅提醒并支持一键仅禁用该子音源，不误伤同插件其他音源）。
  - 前端 UI：插件详情页新增「子音源开关」分组（含全部开启/全部关闭快捷操作与逐子音源独立开关、能力/音质摘要）；「设置 → 音乐来源」按子音源独立展示开关与上下优先级排序；搜索页来源筛选与抽检按子音源粒度独立工作。
- **最终全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**302 通过、0 失败、5 忽略**（较阶段 7 新增 12 项单元测试，覆盖 `safe_anchor_offset`、`AuditionPlayer` 静音/倍速、ChKSz 与自定义/畸形 LX 子音源解析与独立开关、旧排序迁移、重导/更新保留、子音源级健康度隔离与筛选排序）
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；Cargo 仅提示锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性）
  - `Cargo.lock` 无变动。
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-4.exe`
  - 大小：`50,938,880` 字节
  - SHA256：`1EF912DDFAE02DDEEE71DC4CA05B342596ED077E31E8724C062BF6EC63F73C96`
- **尚未验证 / 环境局限**：
  - 本轮未在可见桌面执行真机鼠标拖动音量条、试听栏歌词观感、歌词工作台从试听栏跳转/切换逐句与重播回顶的实际目视/听觉验收，待用户打开 `dist/musicdesk-1.0.0-4.exe` 实机确认；
  - 真实在线 ChKSz 服务与个人 API Key 下关闭/开启单个子音源的实际联网搜索未在离线环境中触发。

## 1.0.0 试听联动、歌词防跳、窄窗自动滚动、下载命名与 ChKSz 凭据全链路修复（阶段 7）· 2026-11-27

本轮由 `antigravity-1`（Foreman / 规划、集成验收与打包）、`codex-1`（任务 `T010`，后端核心修复与全链路实测）与 `codex-2`（任务 `T011`，UI 联动、窄窗自动滚动与布局探针）三方零冲突协同完成：

- **歌词跳转 Bug 彻底修复**（`apps/musicdesk/src/lyrics.rs`、`main.rs`、`lyric_workspace.rs`）：
  - 根治 `lyrics::playing_line` 对无 `end_ms` 逐行歌词永不过期导致逐字句放完进入间奏后闪跳回开头作曲介绍的缺陷（按时间轴最新起始时间与逐字末词结束边界综合判定，并完整保留 TTML 并行声部支持与主声部优先级）。
  - 新增 `lyrics::display_line_state(lines, position)`，明确区分片头与句间空隙/尾奏，彻底消除试听栏在间奏时误回跳第 0 句的缺陷；同时修复 ELRC/SPL 末词缺结束标记、空行间奏与同起点并行声部边界。
- **试听 ↔ 歌词工作台无缝联动**（`apps/musicdesk/src/audition.rs`、`main.rs`、`lyric_workspace.rs`、`layout.rs`）：
  - `AuditionPlayer` 复用 `lyrics::Playback` 并通过所有权直接移交同一 `rodio` 音频流（不重开流、无卡顿、精确保持采样位置与播放/暂停态，且仅允许本地无缓存轨移交，自动处理工作台倍速与试听音量同步）。
  - 本地曲试听栏新增一键「在歌词工作台打开」入口；工作台编辑/导入/保存同一本地曲歌词时实时同步刷新试听栏歌词；离开工作台若仍在播则自动将音频流交回底部试听栏无缝续播。
- **小窗口歌词自动滚动 + 全项目窄窗遮挡排查修复**（`apps/musicdesk/src/main.rs`、`workspace.rs`、`lyric_workspace.rs`、`plugins/ui.rs`、`preferences.rs`、`smoke.rs`）：
  - 试听栏逐字行超出槽宽时随当前演唱字平滑水平滚动，普通行与翻译/下一句按句内播放进度（带首尾缓冲）自动滚动，彻底消除窄窗硬裁切。
  - 修复 `820×560`（侧栏展开 320px，主区 ~498.7px）下的搜索页过滤按钮挤压（加 `flex_wrap`）、试听栏窄宽列收紧、插件重命名行固定宽度溢出与页面视口裁剪问题，并在 `smoke.rs` 补充阶段 7B 调试夹具实测几何坐标通过。
- **下载文件命名配置与目录归档**（`apps/musicdesk/src/settings.rs`、`domain.rs`、`download.rs`、`preferences.rs`、`main.rs`、`actions.rs`、`workbench.rs`、`workbench/run_plan.rs`）：
  - 新增 `DownloadFolderMode`（`Flat` / `ByArtist` / `ByArtistAlbum`）、`download_filename_template`（默认 `{title}-{artist}` 兼容旧配置）、5 档常用预设、`{title}`/`{artist}`/`{album}`/`{quality}`/`{source}`/`{format}` 占位符安全清洗（含 Windows 保留名 `CON`/`NUL`/`COM1..9` 与路径穿越防护），并统一同步到下载队列、工作台脚本宿主与内置流程下载管理器（预检同步展示同一模板与归档路径）。
- **ChKSz 插件 `apiKey` 保存失败根因修复与全链路验证**（`apps/musicdesk/src/plugins/{mod.rs,install.rs,bridge.rs,ui.rs}`、`plugins/chksz-music-source.js`）：
  - 修复 `plugins::config_for` 在旧配置为 `null` 时静默吞掉已保存凭据的缺陷；新增 `plugins::save_plugin_config` 执行凭据库写入 + 立即读回校验，并映射 `keyring::Error`（含 Windows Credential Blob 2,560 字节超限等）为脱敏具体诊断，不再笼统报「保存失败」。
  - 插件详情页按 `manifest["configFields"]` 渲染原生表单输入项（密码字段默认遮罩并支持显隐切换，保留可折叠高级 JSON 视图，同字段保存以表单为准），避免手写 JSON 引号出错。
  - **实测证据**：本机 Windows `keyring` 隔离 ID 写入/读回/删除实测通过（正常体积 JSON 正常读写，超长输入触发 2,560 字节限制并返回脱敏错误；历史实机触发的具体异常条件尚待新版本细化报错确认）；本地 mock HTTP 服务端到端验证 `plugins/chksz-music-source.js` 的 `inspect` → Windows 凭据读写 → `search` → `musicUrl` → `probe_audio_url` 206 范围探测与 401 脱敏全通，且外部 Release `--musicdesk-plugin-host` 进程实测 `inspect` 通过。
- **最终全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**290 通过、0 失败、5 忽略**（新增 5 项回归测试覆盖混合歌词防跳、末词/并行声部边界、下载命名模板清洗与归档、Windows 凭据与 ChKSz 全链路模拟等）
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**）
  - 布局几何探针证据：`target/ui-stage7b-820x560/results-820x560-sidebar320-batch-dc536c5f182d.json`（主区 498.7px，试听歌词槽 164.7px，关闭按钮 x=786.7..810.7px，搜索过滤芯片换行、来源按钮右界 796.7px，下载命名与插件表单横向边界 354.7..788px）与 `target/ui-stage7b-1180x720/results-1180x720-sidebar320-batch-dc536c5f182d.json`，两档 5 个带数据夹具全部通过。
- **最新 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-3.exe`
  - 大小：`50,819,584` 字节
  - SHA256：`E603BDA9BB0DC73CEE4AF1D71DB0999C8B1620AEF56EC795AA3AA37B73DDDA3A`
- **尚未验证 / 环境局限**：
  - 当前 CCCC PTY 环境的 computer-use 原生管道不可用（Windows error 2），桌面实机鼠标点击、试听栏跑马灯观感与真实音频发声/所有权交接听感待用户实机确认；
  - 真实在线 ChKSz 服务与个人 API Key 查询未在离线验收中调用。

## 1.0.0 试听体验升级、插件列表重命名与音源可用性过滤（阶段 6）· 2026-11-27

本轮按用户实机反馈完成 5 项体验升级（`T008` 与 `T009` 均由 `antigravity-1` 合并落地，`codex-1` 确认零冲突）：

- **试听栏全面升级**（`apps/musicdesk/src/audition.rs`、`main.rs`、`layout.rs`）：
  - **顶部悬停变粗可拖拽进度条**：移至试听栏顶部边缘，平时呈 `2.5px` 细线，悬停或拖动时增粗至 `6px` 并浮现拖动圆点；挂载窗口级 `deferred(...).with_priority(4).occlude()` 拖拽覆盖层支持任意位置点击与鼠标拖拽实时预览时间戳并在松开后精准 `seek_ms`。
  - **两行逐字动画歌词**：试听栏中间新增两行歌词展示（主行 `13px` 半粗并支持逐字 `words` 进度高亮，副行 `11px` 浅色；有翻译时展示「正文 + 翻译」，无翻译时展示「当前句 + 下一句」，切句带 240ms `ease_out_quint` 交替上移淡入动画；本地曲库优先读内嵌/同目录 `.lrc`，缺失或在线试听时后台自动拉取）。
  - **循环播放与上一首/下一首**：`audition.rs` 新增 `AuditionLoopMode`（`ListLoop` 默认 / `SingleLoop`）与 `replay_current()`（播完重开解码器无缝重播）；UI 按当前可见搜索结果或本地曲库维护试听队列并提供「上一首」「暂停/播放」「下一首」「列表循环/单曲循环」按钮。
- **插件列表直接重命名与消除 `latest.js` 撞名**（`apps/musicdesk/src/plugins/{mod.rs,install.rs,ui.rs}`）：
  - 导入单文件 LX 脚本时若文件名/URL 末段为 `latest.js`/`index.js`/`source.js`/`main.js`/`plugin.js` 等通用名，自动改用 `@name`（或倒数第二段目录名如 `changqing`）作为包名；历史遗留 `latest.js` 在 `Plugin::group_name()` 中自动回退到插件真实显示名（保留多插件 Lyrico 订阅组名兼容）。
  - 新增 `plugins::rename_package(group_key, new_name)`，并在插件主列表行与导入包详情页提供内联重命名编辑（单插件组同步 `custom_name` 保持列表/来源/搜索页名称一致）。
- **提前过滤不可播/不可下曲目与连续失效音源提醒禁用**（`apps/musicdesk/src/plugins/{mod.rs,bridge.rs,ui.rs}`、`actions.rs`、`workspace.rs`、`main.rs`）：
  - 新增 `plugins::bridge::probe_audio_url`：在 `resolve_with_metadata` 返回下载链接后以共享客户端发起轻量 `Range: bytes=0-15`（不支持时回退 `HEAD`）探测，拒绝非 2xx/206、HTML/JSON/XML/纯文本错误页与伪装错误正文（归类为 `QualityUnavailable`），并从 `Content-Range`/`Content-Length` 直接回填文件大小。
  - 搜索完成后后台轻量抽检各已启用插件首曲可用性（最多 4 并发、至多 2 档音质）；`inspect_qualities` 与在线试听全档位失败时自动标记曲目不可用，搜索页默认自动隐藏并在工具栏展示「已过滤 N 首不可用」切换按钮。
  - 新增 `PluginHealth` 连续失效计数（`record_plugin_success`/`record_plugin_failure`/`unhealthy_plugins`/`reset_plugin_health`/`disable_plugin`）；某音源连续失效 ≥ 3 次时在搜索页与插件页顶部展示醒目提醒横幅并提供「立即禁用」与「暂不提醒」按钮。
- **全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（**0 警告**）
  - `cargo test -p musicdesk --locked -j 2`：**285 通过、0 失败、5 忽略**（新增 4 项回归测试覆盖 `probe_audio_url` 206/404/HTML/JSON 判定、通用包名去 `latest.js`、`PluginHealth` 连续失败/恢复与 `AuditionLoopMode`/`replay_current`）
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**）
- **最新 Release 产物**（未中断可能运行中的 `dist/musicdesk-1.0.0.exe`，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0-2.exe`
  - 大小：`50,723,840` 字节
  - SHA256：`460229EB0091BB94C92F619548B8BDB1B3088F84D9E077E0876E68CF1F11602F`
- **尚未验证**：
  - 本机实机桌面交互与音频发声测试（顶线悬停变粗拖拽、两行逐字动画歌词与交替效果、列表/单曲循环自动切歌、插件主列表直接重命名、真实社区音源失效横幅触发与一键禁用、以及 `820×560` 最小窗口排版）。

## 1.0.0 正式发布准备（阶段 5）· 2026-11-27

本轮由 `codex-1`（任务 `T006`，核心后端）与 `antigravity-1`（任务 `T007`，AI 沙箱验证、UI/交互改造、集成验收与 1.0.0 发布打包）协同完成：

- **工作台报错日志与动作库体验修复**：
  - 修复流程报错后点击「打开日志文件」失败的问题：`file_actions.rs` 在 Windows 上遇到无文件关联（`SE_ERR_NOASSOC` / 31）或 `.jsonl`/`.log`/`.txt` 文本日志无法由默认关联打开时自动回退调用 `notepad.exe`，并修正了此前误报「请检查 Windows 默认播放器」的提示；`run_view.rs` 保证点击打开前确保日志文件存在。
  - 修复动作库多选右键仍按单选操作的缺陷：`action_catalog.rs` 多选右键完整保留多选集合，切换为批量菜单（已选计数头、批量设置分组、批量导出、批量恢复内置默认、批量删除自定义动作、取消全部选中）。
- **AI 助手 120 轮 + 真实沙箱验证环境**：
  - `workbench/assistant.rs` 将工具调用轮次上限由 24 放宽至 **120 轮**（`PROMPT_LIMIT` 提至 64 KiB，`RESPONSE_LIMIT` 提至 1 MiB）。
  - `save_action` 立即在 QuickJS worker 中执行语法编译检查；新增 **`verify_action_sandbox`**（在真实临时沙箱目录中构造音频/歌单/歌词/JSON 样例文件执行 `dryRun` 并校验返回值结构与全部声明输出端口）与 **`verify_workflow_sandbox`**（端到端执行静态校验 + `RunPlan::prepare` 真实预检与 `$from` 传递校验），并在系统提示词中强制要求 AI 写完动作与流程后必须先通过沙箱自测再向用户交付。
- **自定义多连接下载与自定义并行线程数**：
  - `download.rs` 放宽每曲下载连接数至 **1–16**、同时下载并发数至 **1–32**，分段下载阈值由 8 MB 降至 **2 MB** 并将 ETag/Last-Modified 校验器改为可选（避免主流音乐 CDN 省略 ETag 时无法触发多连接）。
  - 设置与工作台 UI 支持快捷档位 + 自定义数字输入：每曲下载连接数（1–16，默认 4）、同时下载/匹配歌曲数（1–32）、工作台默认并行线程数（1–64，且步骤检查器支持单步 1–64 覆盖）。
- **全局歌曲试听功能**：
  - 新增 `apps/musicdesk/src/audition.rs`（基于 `rodio` + 临时目录自动回收），支持**搜索结果在线试听**与**本地曲库试听**。
  - 搜索结果行、下载详情面板、本地曲库列表行/宫格卡片与右键菜单均新增「试听」入口；主区底部新增紧凑试听迷你条（播放/暂停、进度条与 ±10s 跳转、音量切换、关闭），且与歌词工作台播放及托盘最小化/退出清理互斥协同。
- **插件系统升级、适配 `pdone/lx-music-source` 与去内置音乐搜索源**：
  - 修复 `changqing/latest.js` 部分搜索歌曲点击无效果：`workspace.rs` 详情面板改按歌曲所属插件启用态判断（不再被旧内置 3 源开关误拦截），并按 `bridge::supported_qualities` 动态展示插件声明的全部音质（覆盖 `128k`/`192k`/`320k`/`flac`/`flac24bit`/`24bit`/`hires`/`atmos`/`atmos_plus`/`master` 等）。
  - 升级插件运行时：`install.rs`/`engine.rs` 剥离 UTF-8 BOM；`host.js` 使用 IIFE 隔离内部变量（消除与插件顶层 `const cache` 等重声明冲突），补齐 `global`/`self`/安全空壳 `process`、`lx.request` 对象体与大小写不敏感头、`aesDecrypt`、咪咕 `mg` 平台与 `search` 插件动作能力。
  - 支持插件自定义显示名称（`Plugin::custom_name`、`rename_plugin`，更新时自动保留，可一键恢复原名），优化插件管理页概览卡片、平台/音质摘要与空状态引导。
  - 将原内置 ChKSz 音乐搜索源转化为仓库根目录独立外部插件 **`plugins/chksz-music-source.js`**（不内置进程序二进制）；程序本身不再内置任何音乐搜索源，未导入启用任何 `musicUrl` 插件时自动隐藏侧栏「音乐搜索」「下载队列（空时）」及设置中「音乐来源」「下载」，默认进入「本地曲库」。
- **参考 `quiet.md` 实现软件更新 + 版本升至 `1.0.0`**：
  - 新增 `apps/musicdesk/src/update.rs`（支持 GitHub Releases API 与 `update-windows-x64.json` 清单检查、SemVer 比较、PE 头与 SHA-256 校验、Windows 隐藏 PowerShell 等待退出安全替换并回滚保护），同步升级 `.github/workflows/windows.yml` 发布 `musicdesk.exe` + `.sha256` + `update-windows-x64.json`。
  - 参考 `quiet.md` 在启动 10 秒后与每 12 小时静默检查更新，侧栏出现「更新 vX.Y.Z」徽标，设置→关于页支持自动更新开关、手动检查、实时进度下载、更新日志预览与一键「重启并更新」。
  - 版本号由 `0.1.0` 升级至 **`1.0.0`**（仅同步更新 `Cargo.toml` 与 `Cargo.lock` 中 `musicdesk` 本地包版本，零新增外部 crate 依赖）。
- **最终全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（0 警告）
  - `cargo test -p musicdesk --locked -j 2`：**281 通过、0 失败、5 忽略**
  - `cargo build -p musicdesk --locked -j 2` & `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；Cargo 仅提示锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性）
- **`pdone/lx-music-source` 实测兼容性验证**（使用新构建的 `dist/musicdesk-1.0.0.exe --musicdesk-plugin-host` 实测 19 个安全社区脚本 + `plugins/chksz-music-source.js`，共 20 项）：
  - **17 / 20 通过 `inspect`**：`changqing`、`feichangdao`、`fish`、`flower`、`grass`、`helloworld`、`huanyin`、`huibq`、`hyw`、`ikun`、`jiexiang`、`qdy`、`qingliang`、`suyin`、`xinglan`、`yuningxi` 以及外置 `plugins/chksz-music-source.js` 全部通过（较改造前新增 `feichangdao`/`helloworld`/`huanyin`/`suyin` 四款）。
  - **3 项未在 10s `inspect` 内通过**：`juhe.js`（其上游 `api.music.lerd.dpdns.org/init.conf` 启动请求未返回有效初始化配置）、`xinghai.js`（启动阶段串行探测多个域名耗时超过 10s 脚本测试超时）、`sixyin.js`（高度混淆打包依赖额外宿主环境，初始化失败）。
- **最新 1.0.0 Release 产物**（未中断可能运行中的旧版，输出全新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-1.0.0.exe`
  - 大小：`50,274,816` 字节
  - SHA256：`71E6B6E3FCD310D23F2A5B8C2AE1A5609365C11A03FCEFA3058D2C39C7546C50`
- **尚未验证**：
  - 本机桌面实机鼠标/声音输出/截图交互验收（试听条真实发声与进度跳转、无插件首次启动自动隐藏、动作库多选右键与 `820×560` 最小窗口布局）。
  - 真实 GitHub Release 标签发布后的端到端在线更新替换流程，以及使用真实 ChKSz 凭据导入 `plugins/chksz-music-source.js` 的在线搜索/下载测试。

## 工作台阶段 4 · 2026-11-27

本轮由 `codex-1`（任务 `T004`，核心后端与系统能力）与 `antigravity-1`（任务 `T005`，工作台 UI/引擎/宿主 API/性能与集成）协同完成：

- **工作台缺陷修复与运行弹窗改造**：
  - 彻底清理历史残留参数类型（`TrackList`/`AudioFileList`/`Url`），动作库、内置动作、AI 助手提示词统一到 9 类核心类型（`Text`/`Number`/`Boolean`/`Select`/`MultiSelect`/`File`/`Folder`/`Arguments`/`Json`），`workbench::storage::load()` 自动升级迁移旧持久化定义与失效的 `Unsupported` 系统内置动作副本。
  - 修复「运行外部程序」（`musicdesk.run_program`）与「系统关机/重启/睡眠/注销」（`musicdesk.shutdown`）被误判为「未接入执行器」的问题：动作状态统一为 `可执行 · 外部程序（需授权）` / `可执行 · 系统电源（需授权）`，`action_catalog.rs` 改用 `action_block_reason(action).is_none()` 判断可执行性。
  - 修复运行历史与运行结果页打开日志目录报「文件已被移动或删除」的缺陷：新增 `file_actions::open_directory`，日志目录改用 `reveal`/`open_directory`，并新增「打开日志文件」按钮。
  - 将流程运行视图从整页覆盖改回居中模态弹窗（复用 `ui::modal_scrim` + `ui::dialog_panel`，固定头尾、正文滚动、非执行态可点击遮罩关闭，适配 `820×560` 最小窗口）。
- **内置动作全面升级、内置流程模板与全量宿主 API**：
  - 审阅并升级全部 10 个内置动作（如 `parse_playlist` 原生支持纯 TXT/带序号/M3U；`download_tracks` 支持平台原生音质/别名、目标大小选版、试下载与降档策略；`filter_audio` 新增流派/年份/体积/封面/歌词/大于小于筛选），首页新增「从内置模板新建」下拉入口（提供 3 套开箱即用的内置流程模板）。
  - 全面开放脚本宿主 API（`workbench-scripts.md` v3）：新增 `ctx.search.{qualities,covers}`、`ctx.download.{inspectQualities,tracksDetailed}`、`ctx.match.{autoBatch,fetchMetadata}`、`ctx.playlist.{parseText,writeM3u}`、`ctx.lyrics.{searchCandidates,readSidecarLrc,shiftTime,splitSyllables}`、`ctx.fs.{readLines,fileHash,appendText,deleteFile}`、`ctx.library.{readAudioInfo,removeCover,listTracks,libraryStats}`、`ctx.http.{request,downloadFile}`、`ctx.app.{getSettings,listPlugins,qualitiesFor,supportedAudioExtensions}`、`ctx.utils.{similarity,safeFilename,hashText}`，全部受 `dry_run`、路径授权、体积/超时与安全门禁约束。
- **步骤级并行与执行性能优化**：
  - 为 `WorkflowStep` 新增独立 `parallelism` 配置（编辑页检查器、AI 草案与流程 JSON 持久化均支持），`DownloadTracks` 改为基于 `futures_util::stream::iter(...).buffer_unordered(concurrency)` 的真并发批量下载，`AutoMatch` 共享单个 `Arc<ChkszProvider>` 并发执行。
  - 复用 `OnceLock` 全局 Tokio 运行时（不再每次 JS 宿主调用新建/销毁 runtime）、缓存凭据库 API Key、并发预解析预检文件上下文、按工作线程分片批处理逐文件自定义脚本（避免每文件拉起一个 QuickJS 子进程），并将共享 `API_REQUESTS` 信号量由 4 提升至 8。
- **MusicDesk AI 开发反馈（P0 / P1 / P2）全部落地**：
  - **P0 按曲目查询可下载版本 & 原生音质映射**：`domain.rs`/`provider.rs` 新增 `TrackQualityOption`/`QualityStatus`/`SizeSource`/`normalize_quality_for_platform`/`inspect_qualities`/`resolve_with_fallback`，返回平台原始档位、显示名、可用状态（`available`/`unavailable`/`login_required`/`vip_required`/`unreleased`/`unknown`）、独立音效标记 `is_effect`（区分鲸云音效/沉浸环绕声）、编码/采样率/位深与预计字节数，修正网易云请求 `320k`/`192k`/`128k` 的原生档位映射。
  - **P0 逐曲结构化下载结果 & 上游空结果优雅跳过**：新增 `DownloadOutcome`/`DownloadStatus`/`DownloadErrorCode`，返回请求档位、实际交付档位、降档标记、落盘格式、实测字节数、是否复用与稳定错误码；上游全失败时下游明确显示「上游无可用文件，已跳过」，部分成功批次继续处理已有文件。
  - **P1 按目标大小选版**：`DownloadManager::download_with_policy` 支持目标大小 MB ± 容差 MB、大小未知时的试下载预算（自动清理未选中临时文件）、超出范围保留最接近或跳过，以及「跳过已有文件」校验现有文件大小是否符合目标策略。
  - **P1 标签/歌词/封面分项写入状态**：`matching.rs` 新增 `auto_match_detailed` / `AutoMatchDetailedReport`，分别报告标签、歌词、封面的写入状态（`written`/`kept_existing`/`not_found`/`disabled`/`failed`）与生效范围。
  - **P2 沙箱预览区分与运行时动作版本**：预览明确标识「沙箱预览 · 模拟路径」，运行记录保留步骤动作版本、步骤并行度、实际交付档位及大小来源。
- **受影响文件**：
  - `apps/musicdesk/src/domain.rs`、`provider.rs`、`download.rs`、`matching.rs`、`file_actions.rs`、`layout.rs`、`workbench.rs`，以及 `apps/musicdesk/src/workbench/` 下的 `storage.rs`、`action_catalog.rs`、`action_source.rs`、`host_api.rs`、`run_plan.rs`、`run_view.rs`、`flow_editor.rs`、`home.rs`、`draft.rs`、`assistant.rs`；同步更新 `docs/workbench-scripts.md`、`docs/ui-workflows.md`、`docs/handoff.md`。
- **最终全量离线验证**（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH='D:\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'`）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（0 警告）
  - `cargo test -p musicdesk --locked -j 2`：**270 通过、0 失败、5 忽略**（较阶段 3 新增 10 项单元测试，覆盖音质版本查询/映射、目标大小选版、分项匹配报告、`open_directory`、旧版持久化迁移、扩展宿主 API 沙箱约束与 TXT 歌单解析）
  - `cargo build -p musicdesk --locked -j 2`：通过（0 警告）
  - `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**；Cargo 仅提示锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性）
  - `Cargo.lock` 无变动。
- **最新 Release 产物**（未中断用户可能运行中的旧版，输出新文件名）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-20261127-5.exe`
  - 大小：`49,320,448` 字节
  - SHA256：`1AA2FE8D61B7BE6DE5794C1D8A20F538FE90CA8F9CA163D30DBC3243FD7BF927`
- **尚未验证**：
  - 本机桌面实机鼠标/键盘/截图交互验收（居中运行弹窗在 `820×560` 与宽窗口下的排版、资源管理器实际打开日志目录/文件、步骤并行度与模板新建交互）。
  - 使用真实 ChKSz 凭据/在线平台账号的在线版本查询、目标大小试下载与真实大模型多轮工具调用。

## 工作台阶段 1–3 · 2026-11-27

- 运行预检在后台生成操作和冲突明细。运行结果与历史详情可展开日志、复制错误、定位步骤并打开日志目录。工作文件列表仅在自然组头滚出后吸顶，筛选浮层跟随触发按钮，AI 表格与代码块区分横向和竖向滚轮。
- 动作编辑器和 `@inputs` 双向同步自定义校验。固定参数、运行输入和绑定解析共用规则，流程编辑器和预览可定位问题，源码检查在沙箱 worker 中只编译。
- Windows 外部程序和电源执行器已接入。权限审查展示已解析的操作，执行前复核高风险授权。系统步骤的参数须在审查时确定，电源步骤须位于最后。关机和重启交给系统倒计时，睡眠和注销使用可取消的应用倒计时。
- 阶段 3 扩展脚本目录、文件、JSON、曲库、POST 与进程接口。脚本进程复用原生执行器，按步骤核对具体命令授权。助手新增流程静态校验、历史摘要、详情日志、曲库查询和 API 目录。
- 阶段 3 源码涉及 `apps/musicdesk/Cargo.toml`、`src/index.rs`、`src/workbench.rs`，以及 `src/workbench/` 下的 `action_catalog.rs`、`action_source.rs`、`assistant.rs`、`draft.rs`、`host_api.rs`、`run_plan.rs`、`system_actions.rs`。同步更新 README、架构、交接、交互和脚本文档。
- 最终全量离线验证（`CARGO_INCREMENTAL=0` + `GPUI_FXC_PATH`）：`cargo fmt --all -- --check`、`cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`、`cargo test -p musicdesk --locked -j 2`（**260 通过、0 失败、5 忽略**）、`cargo build -p musicdesk --locked -j 2` 与 `cargo build -p musicdesk --release --locked -j 2`（**0 编译警告**）全部通过；Cargo 仅提示锁定依赖 `proc-macro-error2 v2.0.1` 的未来兼容性。电源用例仅验证预览与授权门禁，POST 用例用本地监听端口确认预览未发请求。
- 已打包最新 Release 产物至 **`dist/musicdesk-20261127-4.exe`**（与 `target/release/musicdesk.exe` 同步）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-20261127-4.exe`
  - 大小：`48,094,208` 字节
  - SHA256：`C7A0389992FDD2327D9D413FC3FDA09BDFCC4E7030F640A64605CDE0D8C3A977`
- 工作区保留本轮与前序修改，`Cargo.lock` 无变动。Computer Use 原生管道返回 `os error 2`，桌面实机交互与最小窗口布局待实机验收。

## 基线和改动范围

分支为 `main`，本轮全部改动仍在工作区内，未提交或推送。未运行远端 CI。

本轮在已完成纯 Rust VS Code 风格代码编辑器与 AI 对话界面修复的基础上，开展了**全项目静态/逻辑/UI/安全性深度排查**并完成全部高优先级与潜在缺陷修复：

- **代码编辑器与文本安全**（`apps/musicdesk/src/code_editor.rs`）：
  - 修复模板字符串与引号字符串内紧跟多字节 UTF-8 字符的反斜杠转义切分崩溃与模板尾段重复高亮；修复 Unicode 大小写折叠下 `Ctrl+F` 字节偏移错位崩溃（精确映射回原文 UTF-8 偏移）并修正首次回车选中第 1 处匹配。
  - 修复未聚焦时误吞按键、查找框回车冒泡、`Ctrl+A` / `Escape` 与外层快捷键冲突、Windows IME 组合输入撤回粒度及只读自动高度/滚动条状态同步；新增窗口级鼠标拖拽跟踪防止拖出编辑器外卡死选择。
- **自动化工作台、执行引擎与 AI 助手**（`workbench.rs`、`workbench/run_plan.rs`、`workbench/draft.rs`、`workbench/assistant.rs`、`workbench/flow_editor.rs`、`workbench/home.rs`、`workbench/action_catalog.rs`、`workbench/input_defaults.rs`、`workbench/run_view.rs`）：
  - **执行与运行历史**：修复 `RunHistoryEntry` 与 `append_run_log` 字段名不一致导致运行历史无法读取的问题；补齐逐文件与整流程自定义脚本步骤在真实运行阶段（`dry_run = false`）的执行；修复歌单下载与工作台自动匹配未读取系统凭据库 API Key、未遵守 `skip_existing`、未向下游透传 `flow_inputs` 且吞掉下游准备错误的问题；为本地歌单增加 4 MiB 上限并以 URL 主机名严格校验网易云/QQ 歌单链接。
  - **QuickJS 沙箱与稳定性**：为 QuickJS 增加 28 秒执行中断保护、请求体积前置校验与 `ChildGuard` 析构清理孤儿进程；用原子递增序列修复 Windows 紧循环下 `new_id()` 碰撞；修复草稿拼装失败时未回滚自定义动作变更的问题；修复编辑源码时的同步反馈环、保留手动 `@version` 与 `File` 扩展名过滤校验。
  - **AI 助手与流程图/分栏 UI**：将智能体工具执行移入 `spawn_blocking` 并增加 24 轮安全上限、向模型暴露畸形工具 JSON 参数、校验 `delete_action` 存在性与 `force` 参数、修复 `save_action` 摘要哈希顺序；全面隔离动态 Markdown/代码/表格/思考/工具芯片的 `ElementId`（防会话切换渲染陈旧或同帧冲突）；升级实时进度卡片按轮次展示；修复流程图端口点击冒泡、拖拽卡死、窄窗口检查器/动作选择弹窗高度、首页与源码分栏拖宽误差及多选参数 `ElementId` 冲突；Escape 统一收起悬浮菜单/筛选/分组/选择弹窗与 AI 编辑态。
- **核心曲库、搜索、筛选、标签、歌词、插件与系统集成**（`library_workspace.rs`、`actions.rs`、`source_filter.rs`、`workspace.rs`、`tag_workspace.rs`、`ui.rs`、`index.rs`、`search_order.rs`、`file_actions.rs`、`lyrics.rs`、`lyric_workspace.rs`、`lyric_advanced.rs`、`library.rs`、`thumbnails.rs`、`plugins/bridge.rs`、`plugins/engine.rs`、`plugins/install.rs`、`plugins/ui.rs`、`preferences.rs`、`overlays.rs`、`main.rs`）：
  - **曲库与索引（P0）**：修复外部拖入音频文件写入 `library_fallback` 导致整个 SQLite 曲库被掩盖的缺陷；修复 OLE 拖出后自拖放与次次点击吞没问题；扫描器与 UI 共享同一 `LibraryIndex` 并在改标签、自动匹配、清空全部文件夹后同步更新/清理 SQLite 索引；修复 `LibraryIndex::page` 丢弃 `writable`/`has_cover` 标记、分组视图分页加载错行、切换宫格未取消分组及右键菜单出界；`library_track_mut` 加上 `#[cfg(debug_assertions)]` 消除 Release 构建最后 1 条编译警告。
  - **搜索、候选与来源筛选（P0）**：修复手动匹配候选过滤误用 3 源 `source_filter::song_key` 导致 11 个内置标签源中 8 个被折叠到酷狗的缺陷（改用 `plugins::song_source_key`）；修复封面来源过滤误读标签开关的问题；修复搜索/匹配筛选浮层触发按钮点击竞态、超出 320px 溢出、全选勾选态不准及关闭候选弹窗后残留状态；修复纯插件下载场景被内置开关拦截与混排排序尺度不统一。
  - **歌词、标签、封面与插件**：防御歌词极端时间戳整数溢出与嵌套 `<p>` TTML 越界 panic；清空歌词后不再残留空 TTML；允许在有时间校验提示时仍可切换歌词标签页（保存/导出/转换仍严格拦截），禁止预览模式误按 Delete 删行；修复鼓点校准弹窗布局错位与补偿值未夹紧同步；标签年份/音轨首尾空白统一 `trim`，插件元数据提取 4 位年份并保留完整 `release_date` 与 TTML 结构；远程封面瞬时加载失败不再永久缓存 `None`；修复 `file_actions` OLE `enum_skip` 溢出、`GlobalFree` 泄漏与 `ORIG_PROCS` 零句柄风险；修复插件 `http` 参数越界与 `xml` 重叠补丁崩溃、非订阅插件无法保存 JSON 参数、订阅输入框窄窗溢出与重导丢失 `package_id`；修复设置页 `Plugins` 快捷 tab ID、文件夹 `auto_match` 开关互相覆盖、切歌取消旧候选及退出清理托盘/任务。

- **文档与防回归约束同步**：已将本轮排查总结的 12 条高频易回归点（GPUI 浮层触发竞态、动态 `ElementId` 作用域、拖拽覆盖层与快捷键边界、UTF-8/Unicode 查找安全、SQLite 共享句柄与 `library_fallback` 隔离、OLE 拖出态清理、3 源 vs 11 源身份映射、歌词防溢出、双 QuickJS worker 分工与 Release 零警告约定）同步写入 [AGENTS.md](../AGENTS.md)、[architecture.md](architecture.md)、[ui-workflows.md](ui-workflows.md)、[workbench-scripts.md](workbench-scripts.md) 与 [lyrics-and-sources.md](lyrics-and-sources.md)，并修正 `workbench-scripts.md` 中过期的 worker 启动参数及输入类型表。

## 验证与产物

前序修复的本机验证与旧版发行产物记录：
- `cargo fmt --all -- --check`：通过
- `cargo clippy -p musicdesk --all-targets --locked -j 2 -- -D warnings`：通过（0 警告）
- `cargo test -p musicdesk --locked -j 2`：**237 项通过，0 项失败，5 项显式/手工测试忽略**（较上版新增 5 项回归测试：`code_editor::tests::unicode_case_folding_find_maps_original_byte_offsets`、`lyrics::imported_format_tests::parse_time_rejects_huge_overflow_values_and_nested_p_ttml_renders_safely`、`index::tests::page_reads_persisted_writable_and_cover_flags`、`source_filter::tests::all_visible_ignores_stale_hidden_keys_outside_current_options`、`workbench::run_plan::tests::run_history_entry_accepts_canonical_and_legacy_keys_and_ids_are_unique`）
- `cargo build -p musicdesk --locked -j 2`：通过
- `cargo build -p musicdesk --release --locked -j 2`：通过（**0 编译警告**）。检测到旧版 `dist\musicdesk-20261127.exe`（PID 28060）正在运行，按规则未中断该进程，已输出全新 Release 产物至 **`dist/musicdesk-20261127-3.exe`**（与 `target/release/musicdesk.exe` 同步）：
  - 路径：`D:\Code\Agent\MusicD\dist\musicdesk-20261127-3.exe`
  - 大小：`47,404,544` 字节
  - SHA256：`22659D6FB5750F845BD999DB52F32376322D8148DEAA57925F5B9C459169A829`

尚未验证：
- 本机桌面实机鼠标/键盘/截图验收：代码编辑器 IME 组合输入与跨边界拖拽选词、曲库双向拖放（特别是拖出至资源管理器与外部拖入不掩盖原曲库）、搜索/手动匹配来源筛选浮层与 11 源候选过滤、工作台流程运行真实脚本步骤与 AI 多会话切换渲染、鼓点校准弹窗竖排布局以及 `820×560` 最小窗口布局。
- 真实在线大模型多轮工具调用、真实在线歌单解析/下载与外部播放器标签兼容性。

## 限制与后续

- 如需使用原 ChKSz 搜索源，请在「设置 → 扩展包」手动导入 **`plugins/chksz-music-source.js`**，在插件详情填写并保存个人 API Key。
- 离线验收限制：本轮未在有桌面会话条件下实机目视巡检来源管理右键菜单、全部页面纯图标 Tooltip、窄窗 `820×560` 与真实在线 API/大模型多轮调用；工作台仍不包含文件系统目录监视与 OS 级定时触发器。
